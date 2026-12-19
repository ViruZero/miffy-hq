// Groq calls for the Classes importer.
//
// Pass 1 extracts course details and dated events from syllabus text with a
// strict JSON schema. Pass 2 (conditional) uses Groq's server-side
// `browser_search` tool to find the university calendar and a missing final
// exam date. `browser_search` cannot be combined with `response_format`, so
// Pass 2 asks for a JSON block in plain text and parses it here.

use chrono::{Datelike, NaiveDate};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

pub const GROQ_CHAT_URL: &str = "https://api.groq.com/openai/v1/chat/completions";
pub const WEB_LOOKUP_MODEL: &str = "openai/gpt-oss-120b";
const MAX_SYLLABUS_CHARS: usize = 30_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedEvent {
    pub title: String,
    /// Always one of "exam", "project", "deadline".
    pub category: String,
    /// Normalized YYYY-MM-DD.
    pub date: String,
    pub time: Option<String>,
    pub is_final: bool,
    /// Extra note stored with the synced Calendar event / Task (e.g. source URL).
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyllabusExtraction {
    pub course_title: String,
    pub school_name: String,
    pub term: String,
    pub meeting_schedule: String,
    pub events: Vec<ExtractedEvent>,
    pub final_date: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebLookup {
    pub semester_end_date: Option<String>,
    pub final_date: Option<String>,
    pub final_time: Option<String>,
    pub source_url: Option<String>,
}

#[derive(Deserialize)]
struct RawSyllabus {
    #[serde(default)]
    course_title: Option<String>,
    #[serde(default)]
    school_name: Option<String>,
    #[serde(default)]
    term: Option<String>,
    #[serde(default)]
    meeting_schedule: Option<String>,
    #[serde(default)]
    events: Option<Vec<RawEvent>>,
    #[serde(default)]
    final_date: Option<String>,
}

#[derive(Deserialize)]
struct RawEvent {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    date: Option<String>,
    #[serde(default)]
    time: Option<String>,
    #[serde(default)]
    is_final: bool,
}

#[derive(Deserialize)]
struct RawWeb {
    #[serde(default)]
    semester_end_date: Option<String>,
    #[serde(default)]
    final_date: Option<String>,
    #[serde(default)]
    final_time: Option<String>,
    #[serde(default)]
    source_url: Option<String>,
}

fn clean_field(raw: &str) -> Option<String> {
    let s = raw.trim().trim_matches(|c| c == '"' || c == '\'');
    if s.is_empty() {
        return None;
    }
    let low = s.to_ascii_lowercase();
    if matches!(low.as_str(), "null" | "none" | "n/a" | "na" | "tbd" | "tba" | "unknown") {
        return None;
    }
    Some(s.to_string())
}

/// Accepts YYYY-MM-DD and a few common written forms, returning YYYY-MM-DD.
/// Vague values ("TBD", "Week 10", ranges) return None.
pub fn validate_date(raw: &str) -> Option<String> {
    let s = raw.trim().trim_matches(|c| c == '.' || c == ',');
    if s.is_empty() {
        return None;
    }
    for fmt in [
        "%Y-%m-%d",
        "%Y/%m/%d",
        "%m/%d/%Y",
        "%m/%d/%y",
        "%B %d, %Y",
        "%b %d, %Y",
        "%B %d %Y",
        "%b %d %Y",
    ] {
        if let Ok(d) = NaiveDate::parse_from_str(s, fmt) {
            return Some(d.format("%Y-%m-%d").to_string());
        }
    }
    None
}

pub fn normalize_category(raw: &str) -> &'static str {
    let low = raw.trim().to_ascii_lowercase();
    match low.as_str() {
        "exam" => return "exam",
        "project" => return "project",
        "deadline" => return "deadline",
        _ => {}
    }
    if low.contains("project")
        || low.contains("paper")
        || low.contains("essay")
        || low.contains("presentation")
        || low.contains("report")
        || low.contains("lab")
    {
        "project"
    } else if low.contains("exam")
        || low.contains("midterm")
        || low.contains("quiz")
        || low.contains("test")
        || low.contains("final")
    {
        "exam"
    } else {
        "deadline"
    }
}

/// Finds the first balanced JSON object in model text (with or without code fences).
pub fn extract_json_object(text: &str) -> Option<Value> {
    let trimmed = text.trim().trim_start_matches('\u{feff}');
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if v.is_object() {
            return Some(v);
        }
    }
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let start = i;
            let mut depth = 0i32;
            let mut in_string = false;
            let mut escaped = false;
            let mut end = None;
            let mut j = i;
            while j < bytes.len() {
                let b = bytes[j];
                if in_string {
                    if escaped {
                        escaped = false;
                    } else if b == b'\\' {
                        escaped = true;
                    } else if b == b'"' {
                        in_string = false;
                    }
                } else {
                    match b {
                        b'"' => in_string = true,
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                j += 1;
            }
            if let Some(end) = end {
                if let Ok(v) = serde_json::from_str::<Value>(&trimmed[start..=end]) {
                    if v.is_object() {
                        return Some(v);
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn find_first_url(text: &str) -> Option<String> {
    let https = text.find("https://");
    let http = text.find("http://");
    let idx = match (https, http) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };
    let rest = &text[idx..];
    let end = rest
        .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')' | ']' | '}' | '<' | '>'))
        .unwrap_or(rest.len());
    let url = rest[..end]
        .trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '`'))
        .to_string();
    if url.len() > 12 {
        Some(url)
    } else {
        None
    }
}

/// Parses and validates the Pass 1 JSON. Invalid or vague dated events are dropped.
pub fn parse_syllabus_extraction(content: &str, fallback_school: &str) -> Result<SyllabusExtraction, String> {
    let value = extract_json_object(content)
        .ok_or_else(|| "Groq returned an unreadable response. Please try again.".to_string())?;
    let raw: RawSyllabus = serde_json::from_value(value)
        .map_err(|_| "Groq returned an invalid syllabus response. Please try again.".to_string())?;

    let course_title = raw
        .course_title
        .as_deref()
        .and_then(clean_field)
        .ok_or_else(|| "Groq could not find a course title in this syllabus.".to_string())?;
    let school_name = raw
        .school_name
        .as_deref()
        .and_then(clean_field)
        .or_else(|| clean_field(fallback_school))
        .unwrap_or_default();
    let term = raw.term.as_deref().and_then(clean_field).unwrap_or_default();
    let meeting_schedule = raw
        .meeting_schedule
        .as_deref()
        .and_then(clean_field)
        .unwrap_or_default();

    let mut events: Vec<ExtractedEvent> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for ev in raw.events.unwrap_or_default() {
        let Some(title) = ev.title.as_deref().and_then(clean_field) else {
            continue;
        };
        let Some(date) = ev.date.as_deref().and_then(validate_date) else {
            continue;
        };
        let category = normalize_category(ev.category.as_deref().unwrap_or("")).to_string();
        let time = ev.time.as_deref().and_then(clean_field);
        let key = format!(
            "{}|{}|{}|{}",
            title.to_lowercase(),
            category,
            date,
            time.as_deref().unwrap_or("").to_lowercase()
        );
        if !seen.insert(key) {
            continue;
        }
        events.push(ExtractedEvent {
            title,
            category,
            date,
            time,
            is_final: ev.is_final,
            notes: String::new(),
        });
    }
    events.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));

    let mut final_date = raw.final_date.as_deref().and_then(validate_date);
    if final_date.is_none() {
        final_date = events.iter().find(|e| e.is_final).map(|e| e.date.clone());
    }

    Ok(SyllabusExtraction {
        course_title,
        school_name,
        term,
        meeting_schedule,
        events,
        final_date,
    })
}

/// Parses the JSON block returned by the Pass 2 browser_search call.
pub fn parse_web_lookup(content: &str) -> Result<WebLookup, String> {
    let value = extract_json_object(content)
        .ok_or_else(|| "Groq web lookup did not return calendar data.".to_string())?;
    let raw: RawWeb = serde_json::from_value(value)
        .map_err(|_| "Groq web lookup returned invalid calendar data.".to_string())?;
    let semester_end_date = raw.semester_end_date.as_deref().and_then(validate_date);
    let final_date = raw.final_date.as_deref().and_then(validate_date);
    let final_time = raw.final_time.as_deref().and_then(clean_field);
    let source_url = raw
        .source_url
        .as_deref()
        .and_then(clean_field)
        .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
        .or_else(|| find_first_url(content));
    Ok(WebLookup {
        semester_end_date,
        final_date,
        final_time,
        source_url,
    })
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

fn shorten(s: &str, max: usize) -> String {
    let single: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if single.chars().count() <= max {
        single
    } else {
        let mut out: String = single.chars().take(max).collect();
        out.push_str("...");
        out
    }
}

fn groq_chat(api_key: &str, payload: &Value, timeout_secs: u64) -> Result<String, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(timeout_secs))
        .build();
    let resp = agent
        .post(GROQ_CHAT_URL)
        .set("Authorization", &format!("Bearer {}", api_key))
        .set("Content-Type", "application/json")
        .send_json(payload.clone());
    let body = match resp {
        Ok(r) => r
            .into_string()
            .map_err(|_| "Groq returned an unreadable response.".to_string())?,
        Err(ureq::Error::Status(code, r)) => {
            let raw = r.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&raw)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/message")
                        .and_then(|m| m.as_str())
                        .map(|s| s.to_string())
                })
                .unwrap_or_else(|| format!("HTTP {}", code));
            return Err(format!("Groq request failed: {}", shorten(&msg, 140)));
        }
        Err(_) => {
            return Err("Could not reach Groq. Check your internet connection and try again.".to_string())
        }
    };
    let v: Value = serde_json::from_str(&body)
        .map_err(|_| "Groq returned an unreadable response.".to_string())?;
    if let Some(msg) = v.pointer("/error/message").and_then(|m| m.as_str()) {
        return Err(format!("Groq request failed: {}", shorten(msg, 140)));
    }
    v.pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| "Groq returned an empty response. Please try again.".to_string())
}

fn syllabus_payload(model: &str, syllabus_text: &str, today: NaiveDate, saved_school: &str) -> Value {
    let schema = json!({
        "type": "object",
        "properties": {
            "course_title": { "type": "string" },
            "school_name": { "type": ["string", "null"] },
            "term": { "type": ["string", "null"] },
            "meeting_schedule": { "type": ["string", "null"] },
            "events": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string" },
                        "category": { "type": "string", "enum": ["exam", "project", "deadline"] },
                        "date": { "type": "string" },
                        "time": { "type": ["string", "null"] },
                        "is_final": { "type": "boolean" }
                    },
                    "required": ["title", "category", "date", "time", "is_final"],
                    "additionalProperties": false
                }
            },
            "final_date": { "type": ["string", "null"] }
        },
        "required": ["course_title", "school_name", "term", "meeting_schedule", "events", "final_date"],
        "additionalProperties": false
    });
    let system = "You extract structured course information from a college syllabus. Return only JSON that matches the schema.\n\
Rules:\n\
- course_title: concise display name, for example \"Mechanics of Solids\".\n\
- school_name: the university or college named in the syllabus header; if none is stated, use the saved school name supplied by the user (or null).\n\
- term: the academic term, for example \"Spring 2027\" (or null).\n\
- meeting_schedule: the class meeting pattern, for example \"MWF 10:00 AM\" (or null).\n\
- events: every graded item that has a real calendar date: exams, quizzes, projects, papers, assignments and deadlines. Each item needs title, category (exactly \"exam\", \"project\" or \"deadline\"), date as YYYY-MM-DD, optional time, and is_final (true only for the final exam or final project). Resolve dates into real calendar dates using the current date and the term. If a date is vague, TBD, a range, or has no actual calendar date, skip that item. Use only dates stated in the syllabus.\n\
- final_date: the date of the final exam or final project if the syllabus states one, otherwise null.";
    let saved = if saved_school.trim().is_empty() { "(none)" } else { saved_school.trim() };
    let user = format!(
        "Current date: {}\nCurrent year: {}\nSaved school name (use only when the syllabus header has no school): {}\n\nSyllabus text:\n{}",
        today.format("%B %d, %Y"),
        today.year(),
        saved,
        truncate_chars(syllabus_text, MAX_SYLLABUS_CHARS)
    );
    json!({
        "model": model,
        "temperature": 0.1,
        "max_tokens": 2048,
        "response_format": {
            "type": "json_schema",
            "json_schema": {
                "name": "syllabus_extraction",
                "strict": true,
                "schema": schema
            }
        },
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ]
    })
}

fn web_lookup_payload(
    school: &str,
    term: &str,
    course_title: &str,
    meeting_schedule: &str,
    today: NaiveDate,
) -> Value {
    let system = "You research university academic calendars with the browser_search tool. Search the web for official dates, then reply with ONLY a JSON object inside a ```json code block (and no other JSON) with these keys:\n\
{\"semester_end_date\": \"YYYY-MM-DD\" or null, \"final_date\": \"YYYY-MM-DD\" or null, \"final_time\": \"10:00 AM\" or null, \"source_url\": \"https://...\" or null}\n\
Rules:\n\
- semester_end_date: the last day of classes for the requested term at that school (the end of the semester, not the end of finals week).\n\
- final_date: the final exam date for this course if the school publishes a final exam schedule or a common exam block that matches the meeting schedule; otherwise null. Do not guess.\n\
- final_time: the final exam start time if known, for example \"10:00 AM\", otherwise null.\n\
- source_url: the official page URL you used.\n\
- Never invent dates. Use null when the page does not give a clear answer.";
    let schedule = if meeting_schedule.trim().is_empty() { "(unknown)" } else { meeting_schedule.trim() };
    let user = format!(
        "School/University: {}\nTerm: {}\nCourse: {}\nMeeting schedule: {}\nToday: {}\nFind the {term} semester end date and, if possible, the final exam date for this course from the university's academic calendar and final exam schedule.",
        school.trim(),
        term.trim(),
        course_title.trim(),
        schedule,
        today.format("%B %d, %Y")
    );
    json!({
        "model": WEB_LOOKUP_MODEL,
        "temperature": 0.1,
        "max_tokens": 1024,
        "tools": [{ "type": "browser_search" }],
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ]
    })
}

/// Pass 1: extract course info and dated events from cleaned syllabus text.
pub fn extract_syllabus(
    api_key: &str,
    model: &str,
    syllabus_text: &str,
    today: NaiveDate,
    saved_school: &str,
) -> Result<SyllabusExtraction, String> {
    if api_key.trim().is_empty() {
        return Err("Add your Groq API key in Settings > Connections to import syllabi.".to_string());
    }
    let model = if model.trim().is_empty() { WEB_LOOKUP_MODEL } else { model.trim() };
    let payload = syllabus_payload(model, syllabus_text, today, saved_school);
    let content = groq_chat(api_key.trim(), &payload, 90)?;
    parse_syllabus_extraction(&content, saved_school)
}

/// Pass 2: conditional web lookup through Groq's `browser_search` tool.
/// Uses the fixed `openai/gpt-oss-120b` model and no `response_format`.
pub fn lookup_school_schedule(
    api_key: &str,
    school: &str,
    term: &str,
    course_title: &str,
    meeting_schedule: &str,
    today: NaiveDate,
) -> Result<WebLookup, String> {
    let payload = web_lookup_payload(school, term, course_title, meeting_schedule, today);
    let content = groq_chat(api_key.trim(), &payload, 120)?;
    parse_web_lookup(&content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_syllabus_and_skips_vague_dates() {
        let content = r#"Here is the extraction:
```json
{
  "course_title": "  Mechanics of Solids ",
  "school_name": null,
  "term": "Spring 2027",
  "meeting_schedule": "MWF 10:00 AM",
  "events": [
    {"title": "Midterm 1", "category": "exam", "date": "2027-02-19", "time": "10:00 AM", "is_final": false},
    {"title": "Homework 1", "category": "assignment", "date": "TBD", "time": null, "is_final": false},
    {"title": "Lab Report", "category": "project", "date": "2027-03-01", "time": null, "is_final": false},
    {"title": "Reading Quiz", "category": "deadline", "date": "Week 4", "time": null, "is_final": false},
    {"title": "Final Project", "category": "project", "date": "May 8, 2027", "time": null, "is_final": true},
    {"title": "Problem Set 2", "category": "deadline", "date": "2027-02-26", "time": null, "is_final": false},
    {"title": "midterm 1", "category": "exam", "date": "2027-02-19", "time": "10:00 AM", "is_final": false}
  ],
  "final_date": null
}
```"#;
        let out = parse_syllabus_extraction(content, "Temple University").unwrap();
        assert_eq!(out.course_title, "Mechanics of Solids");
        assert_eq!(out.school_name, "Temple University");
        assert_eq!(out.term, "Spring 2027");
        assert_eq!(out.meeting_schedule, "MWF 10:00 AM");
        assert_eq!(out.events.len(), 4, "vague dates and duplicates must be dropped: {:?}", out.events);
        assert!(out.events.iter().all(|e| validate_date(&e.date).is_some()));
        let midterm = out.events.iter().find(|e| e.title == "Midterm 1").unwrap();
        assert_eq!(midterm.category, "exam");
        let lab = out.events.iter().find(|e| e.title == "Lab Report").unwrap();
        assert_eq!(lab.category, "project");
        let ps = out.events.iter().find(|e| e.title == "Problem Set 2").unwrap();
        assert_eq!(ps.category, "deadline");
        let final_project = out.events.iter().find(|e| e.title == "Final Project").unwrap();
        assert_eq!(final_project.date, "2027-05-08");
        assert!(final_project.is_final);
        // No explicit final_date: derived from the dated is_final event.
        assert_eq!(out.final_date.as_deref(), Some("2027-05-08"));
    }

    #[test]
    fn keeps_explicit_school_and_final_date() {
        let content = r#"{"course_title":"Thermodynamics","school_name":"Temple University","term":"Fall 2026","meeting_schedule":"TR 2:00 PM","events":[],"final_date":"2026-12-14"}"#;
        let out = parse_syllabus_extraction(content, "Other School").unwrap();
        assert_eq!(out.school_name, "Temple University");
        assert_eq!(out.final_date.as_deref(), Some("2026-12-14"));
        assert!(out.events.is_empty());
    }

    #[test]
    fn rejects_bad_json_and_missing_title() {
        assert!(parse_syllabus_extraction("not json at all", "").is_err());
        assert!(parse_syllabus_extraction(r#"{"course_title": "  ", "events": []}"#, "").is_err());
        let out = parse_syllabus_extraction(r#"{"course_title":"Statics"}"#, "").unwrap();
        assert_eq!(out.course_title, "Statics");
        assert_eq!(out.final_date, None);
        assert!(out.events.is_empty());
    }

    #[test]
    fn validates_and_normalizes_dates() {
        assert_eq!(validate_date("2027-02-19").as_deref(), Some("2027-02-19"));
        assert_eq!(validate_date("2027/2/9").as_deref(), Some("2027-02-09"));
        assert_eq!(validate_date("February 9, 2027").as_deref(), Some("2027-02-09"));
        assert_eq!(validate_date("Feb 9 2027").as_deref(), Some("2027-02-09"));
        assert_eq!(validate_date("02/09/2027").as_deref(), Some("2027-02-09"));
        assert_eq!(validate_date("TBD"), None);
        assert_eq!(validate_date("Week 5"), None);
        assert_eq!(validate_date("2027-13-40"), None);
        assert_eq!(validate_date(""), None);
    }

    #[test]
    fn normalizes_event_categories() {
        assert_eq!(normalize_category("exam"), "exam");
        assert_eq!(normalize_category("Final Exam"), "exam");
        assert_eq!(normalize_category("midterm"), "exam");
        assert_eq!(normalize_category("project"), "project");
        assert_eq!(normalize_category("Final Project"), "project");
        assert_eq!(normalize_category("Research Paper"), "project");
        assert_eq!(normalize_category("deadline"), "deadline");
        assert_eq!(normalize_category("Homework 4"), "deadline");
        assert_eq!(normalize_category("anything else"), "deadline");
    }

    #[test]
    fn extracts_json_blocks_from_prose_and_fences() {
        let v = extract_json_object("Sure!\n```json\n{\"a\": {\"b\": \"brace } in string\"}, \"c\": 1}\n```\nSource: https://example.edu/calendar").unwrap();
        assert_eq!(v.pointer("/a/b").and_then(|x| x.as_str()), Some("brace } in string"));
        assert!(extract_json_object("no object here").is_none());
    }

    #[test]
    fn parses_web_lookup_json_and_source_url() {
        let content = "According to the calendar (https://example.edu/academic-calendar):\n```json\n{\"semester_end_date\": \"May 3, 2027\", \"final_date\": \"2027-05-10\", \"final_time\": \"10:00 AM\", \"source_url\": null}\n```";
        let out = parse_web_lookup(content).unwrap();
        assert_eq!(out.semester_end_date.as_deref(), Some("2027-05-03"));
        assert_eq!(out.final_date.as_deref(), Some("2027-05-10"));
        assert_eq!(out.final_time.as_deref(), Some("10:00 AM"));
        assert_eq!(out.source_url.as_deref(), Some("https://example.edu/academic-calendar"));

        let picked = parse_web_lookup(r#"{"semester_end_date":"2027-05-03","final_date":"TBD","final_time":null,"source_url":"https://example.edu/finals"}"#).unwrap();
        assert_eq!(picked.semester_end_date.as_deref(), Some("2027-05-03"));
        assert_eq!(picked.final_date, None);
        assert_eq!(picked.source_url.as_deref(), Some("https://example.edu/finals"));

        assert!(parse_web_lookup("The model refused to answer.").is_err());
    }

    #[test]
    fn pass_payloads_use_expected_groq_features() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let p1 = syllabus_payload("openai/gpt-oss-120b", "SYLLABUS", today, "Temple University");
        assert_eq!(p1["model"], "openai/gpt-oss-120b");
        assert_eq!(p1["response_format"]["type"], "json_schema");
        assert_eq!(p1["response_format"]["json_schema"]["strict"], true);
        assert!(p1["messages"][1]["content"].as_str().unwrap().contains("Current year: 2026"));
        assert!(p1["messages"][1]["content"].as_str().unwrap().contains("Temple University"));

        // Pass 2 must ask for browser_search and must NOT send response_format.
        let p2 = web_lookup_payload("Temple University", "Spring 2027", "Mechanics of Solids", "MWF 10:00 AM", today);
        assert_eq!(p2["model"], "openai/gpt-oss-120b");
        assert_eq!(p2["tools"][0]["type"], "browser_search");
        assert!(p2.get("response_format").is_none());
        assert!(p2["messages"][1]["content"].as_str().unwrap().contains("Spring 2027"));
    }
}
