use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedIcsEvent {
    pub uid: String,
    pub title: String,
    pub date_ymd: String,
    pub start_time: String,
    pub end_time: String,
    pub category: String,
}

pub fn normalize_feed_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Calendar URL cannot be empty".to_string());
    }
    let url = if let Some(rest) = trimmed.strip_prefix("webcal://") {
        format!("https://{}", rest)
    } else if let Some(rest) = trimmed.strip_prefix("webcals://") {
        format!("https://{}", rest)
    } else {
        trimmed.to_string()
    };
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("URL must start with https:// or webcal://".to_string());
    }
    if url.chars().any(|c| matches!(c, '\n' | '\r' | '"')) {
        return Err("URL contains invalid characters".to_string());
    }
    Ok(url)
}

pub fn fetch_ics_text(raw_url: &str) -> Result<String, String> {
    let url = normalize_feed_url(raw_url)?;
    let mut cmd = Command::new("curl");
    cmd.args(["-sSL", "--max-time", "15", &url]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| format!("curl failed: {}", e))?;
    if !out.status.success() {
        return Err("Could not download calendar feed (check URL / network)".to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if !text.contains("BEGIN:VCALENDAR") {
        return Err("URL did not return a valid .ics calendar feed".to_string());
    }
    Ok(text)
}

pub fn parse_ics(text: &str, provider: &str, default_category: &str) -> Vec<ParsedIcsEvent> {
    let unfolded = unfold_ics_lines(text);
    let mut events = Vec::new();
    let mut in_event = false;
    let mut uid = String::new();
    let mut title = String::new();
    let mut dtstart = String::new();
    let mut dtend = String::new();

    for line in unfolded {
        if line == "BEGIN:VEVENT" {
            in_event = true;
            uid.clear();
            title.clear();
            dtstart.clear();
            dtend.clear();
            continue;
        }
        if line == "END:VEVENT" {
            if in_event && !title.is_empty() {
                if let Some((date_ymd, start_time)) = parse_dtstart(&dtstart) {
                    let end_time = if dtend.is_empty() {
                        String::new()
                    } else if let Some((end_date, end_clock)) = parse_dtstart(&dtend) {
                        if end_date == date_ymd && end_clock != "All Day" { end_clock } else { String::new() }
                    } else {
                        String::new()
                    };
                    let cat = classify_category(&title, provider, default_category);
                    let final_uid = if uid.is_empty() {
                        format!("{}_{}", date_ymd, title)
                    } else {
                        uid.clone()
                    };
                    events.push(ParsedIcsEvent {
                        uid: final_uid,
                        title: unescape_ics(&title),
                        date_ymd,
                        start_time,
                        end_time,
                        category: cat,
                    });
                }
            }
            in_event = false;
            continue;
        }
        if !in_event { continue; }

        if let Some((key_raw, val)) = line.split_once(':') {
            let key = key_raw.split(';').next().unwrap_or("").to_uppercase();
            match key.as_str() {
                "UID" => uid = val.trim().to_string(),
                "SUMMARY" => title = val.trim().to_string(),
                "DTSTART" => dtstart = val.trim().to_string(),
                "DTEND" => dtend = val.trim().to_string(),
                _ => {}
            }
        }
    }
    events
}

fn unfold_ics_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if (line.starts_with(' ') || line.starts_with('\t')) && !out.is_empty() {
            if let Some(last) = out.last_mut() {
                last.push_str(&line[1..]);
            }
        } else {
            out.push(line.to_string());
        }
    }
    out
}

fn parse_dtstart(val: &str) -> Option<(String, String)> {
    let clean = val.trim();
    if clean.len() == 8 && clean.chars().all(|c| c.is_ascii_digit()) {
        let d = NaiveDate::parse_from_str(clean, "%Y%m%d").ok()?;
        return Some((d.format("%Y-%m-%d").to_string(), "All Day".to_string()));
    }
    if clean.ends_with('Z') && clean.len() >= 16 {
        let ndt = NaiveDateTime::parse_from_str(&clean[..15], "%Y%m%dT%H%M%S").ok()?;
        let local = Utc.from_utc_datetime(&ndt).with_timezone(&Local);
        return Some((
            local.format("%Y-%m-%d").to_string(),
            local.format("%I:%M %p").to_string(),
        ));
    }
    if clean.len() >= 15 && clean.as_bytes().get(8) == Some(&b'T') {
        let ndt = NaiveDateTime::parse_from_str(&clean[..15], "%Y%m%dT%H%M%S").ok()?;
        return Some((
            ndt.format("%Y-%m-%d").to_string(),
            ndt.format("%I:%M %p").to_string(),
        ));
    }
    None
}

fn classify_category(title: &str, provider: &str, default_cat: &str) -> String {
    let low = title.to_lowercase();
    if ["exam", "midterm", "final", "quiz", "test"].iter().any(|k| low.contains(k)) {
        return "Exams".to_string();
    }
    if provider.eq_ignore_ascii_case("Canvas LMS") {
        return "Canvas".to_string();
    }
    default_cat.to_string()
}

fn unescape_ics(s: &str) -> String {
    s.replace(r"\,", ",").replace(r"\;", ";").replace(r"\n", " ").replace(r"\\", r"\")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canvas_ics_parsing_and_exam_detection() {
        let sample = "\
BEGIN:VCALENDAR\r\n\
BEGIN:VEVENT\r\n\
UID:canvas-1\r\n\
DTSTART:20261210T143000\r\n\
DTEND:20261210T160000\r\n\
SUMMARY:Final Exam - Thermodynamics\r\n\
END:VEVENT\r\n\
BEGIN:VEVENT\r\n\
UID:canvas-2\r\n\
DTSTART;VALUE=DATE:20261214\r\n\
SUMMARY:Chp18 Homework\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

        let parsed = parse_ics(sample, "Canvas LMS", "Canvas");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].date_ymd, "2026-12-10");
        assert_eq!(parsed[0].start_time, "02:30 PM");
        assert_eq!(parsed[0].end_time, "04:00 PM");
        assert_eq!(parsed[0].category, "Exams");
        assert_eq!(parsed[1].date_ymd, "2026-12-14");
        assert_eq!(parsed[1].start_time, "All Day");
        assert_eq!(parsed[1].end_time, "");
        assert_eq!(parsed[1].category, "Canvas");
    }
}
