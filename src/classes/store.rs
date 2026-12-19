// Persisted local store for imported classes (SQLite in data/hq.db).
//
// A class owns its synced rows in `calendar_events` and `tasks` through the
// nullable `source_class_id` column. Cascade removal only ever deletes rows
// whose `source_class_id` matches the class, so manual events and tasks stay
// untouched.

use super::groq::{normalize_category, validate_date, ExtractedEvent, SyllabusExtraction, WebLookup};
use chrono::{Duration as ChronoDuration, Local, NaiveDate};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRecord {
    pub class_id: String,
    pub course_title: String,
    pub school_name: String,
    pub term: String,
    pub meeting_schedule: String,
    pub final_date: Option<String>,
    pub semester_end_date: Option<String>,
    pub auto_remove_after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOutcome {
    pub class_id: String,
    pub reimported: bool,
    pub event_count: usize,
    pub task_count: usize,
}

/// Expiration rule: final exam/project date + 7 days wins; otherwise semester
/// end + 7 days; otherwise the class has no automatic expiration date.
pub fn compute_auto_remove_after(
    final_date: Option<NaiveDate>,
    semester_end_date: Option<NaiveDate>,
) -> Option<NaiveDate> {
    final_date.or(semester_end_date).map(|d| d + ChronoDuration::days(7))
}

fn parse_ymd(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

fn norm_key(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn dedupe_key(school: &str, course_title: &str, term: &str) -> String {
    format!("{}|{}|{}", norm_key(school), norm_key(course_title), norm_key(term))
}

fn now_stamp() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Creates the Classes tables and adds the tagging columns to the existing
/// Calendar and Task tables when they are missing.
pub fn ensure_schema(db_path: &Path) -> rusqlite::Result<()> {
    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS tasks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            list_name TEXT NOT NULL DEFAULT 'Personal',
            due_ymd TEXT NOT NULL,
            is_exam INTEGER NOT NULL DEFAULT 0,
            completed INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS calendar_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            uid TEXT NOT NULL,
            title TEXT NOT NULL,
            date_ymd TEXT NOT NULL,
            start_time TEXT NOT NULL,
            end_time TEXT NOT NULL DEFAULT '',
            category TEXT NOT NULL,
            source_feed_id INTEGER
        );
        CREATE TABLE IF NOT EXISTS classes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            class_id TEXT NOT NULL UNIQUE,
            course_title TEXT NOT NULL,
            school_name TEXT NOT NULL DEFAULT '',
            term TEXT NOT NULL DEFAULT '',
            meeting_schedule TEXT NOT NULL DEFAULT '',
            final_date TEXT,
            semester_end_date TEXT,
            auto_remove_after TEXT,
            dedupe_key TEXT NOT NULL DEFAULT '',
            source_hash TEXT NOT NULL DEFAULT '',
            created_at TEXT NOT NULL DEFAULT ''
        );
        CREATE TABLE IF NOT EXISTS semester_cache (
            school_key TEXT NOT NULL,
            term_key TEXT NOT NULL,
            school_name TEXT NOT NULL DEFAULT '',
            term TEXT NOT NULL DEFAULT '',
            semester_end_date TEXT NOT NULL,
            source_url TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (school_key, term_key)
        );",
    )?;
    ensure_column(&conn, "tasks", "source_class_id", "TEXT")?;
    ensure_column(&conn, "tasks", "notes", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(&conn, "calendar_events", "source_class_id", "TEXT")?;
    ensure_column(&conn, "calendar_events", "notes", "TEXT NOT NULL DEFAULT ''")?;
    ensure_column(&conn, "classes", "source_hash", "TEXT NOT NULL DEFAULT ''")?;
    Ok(())
}

fn ensure_column(conn: &Connection, table: &str, column: &str, decl: &str) -> rusqlite::Result<()> {
    let mut exists = false;
    {
        let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == column {
                exists = true;
                break;
            }
        }
    }
    if !exists {
        conn.execute_batch(&format!("ALTER TABLE {} ADD COLUMN {} {}", table, column, decl))?;
    }
    Ok(())
}

fn parse_clock_minutes(raw: &str) -> Option<i32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    let (clock, meridiem) = if lower.ends_with("am") {
        (s[..s.len() - 2].trim(), Some(false))
    } else if lower.ends_with("pm") {
        (s[..s.len() - 2].trim(), Some(true))
    } else {
        (s, None)
    };
    let mut parts = clock.split(':');
    let hour: i32 = parts.next()?.trim().parse().ok()?;
    let minute: i32 = parts.next().unwrap_or("0").trim().parse().ok()?;
    if !(0..=59).contains(&minute) {
        return None;
    }
    if let Some(pm) = meridiem {
        if !(1..=12).contains(&hour) {
            return None;
        }
        let h = if hour == 12 { 0 } else { hour };
        return Some((h + if pm { 12 } else { 0 }) * 60 + minute);
    }
    if !(0..=23).contains(&hour) {
        return None;
    }
    Some(hour * 60 + minute)
}

fn format_minutes(minutes: i32) -> String {
    if minutes >= 24 * 60 {
        "24:00".to_string()
    } else {
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    }
}

/// Converts an extracted time (e.g. "10:00 AM", "14:30", "10:00-11:15") into
/// the Calendar's stored start/end format. Unknown or missing times are all-day.
pub fn normalize_event_time(raw: &str) -> (String, String) {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("all day")
        || trimmed.eq_ignore_ascii_case("tbd")
        || trimmed.eq_ignore_ascii_case("tba")
        || trimmed.eq_ignore_ascii_case("n/a")
    {
        return ("All Day".to_string(), String::new());
    }
    // Split ranges like "10:00 AM - 11:15 AM" or "10:00-11:15" before parsing
    // a single clock time (the trailing AM/PM would otherwise confuse it).
    let mut start_raw = trimmed;
    let mut end_raw: Option<&str> = None;
    for sep in [" - ", " \u{2013} ", "\u{2013}", "\u{2014}", " to ", "-"] {
        if let Some((a, b)) = trimmed.split_once(sep) {
            if parse_clock_minutes(a.trim()).is_some() {
                start_raw = a.trim();
                end_raw = Some(b.trim());
                break;
            }
        }
    }
    let Some(start) = parse_clock_minutes(start_raw) else {
        return ("All Day".to_string(), String::new());
    };
    let end = end_raw
        .and_then(parse_clock_minutes)
        .filter(|e| *e > start)
        .unwrap_or_else(|| (start + 60).min(24 * 60));
    let end = end.clamp(start + 15, 24 * 60);
    (format_minutes(start), format_minutes(end))
}

/// Looks up the cached semester end date for (school, term).
pub fn get_cached_semester_end(db_path: &Path, school: &str, term: &str) -> Option<String> {
    let school_key = norm_key(school);
    let term_key = norm_key(term);
    if school_key.is_empty() || term_key.is_empty() {
        return None;
    }
    let conn = Connection::open(db_path).ok()?;
    conn.query_row(
        "SELECT semester_end_date FROM semester_cache WHERE school_key = ?1 AND term_key = ?2",
        params![school_key, term_key],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|d| validate_date(&d))
}

fn upsert_semester_cache(
    conn: &Connection,
    school_key: &str,
    term_key: &str,
    school: &str,
    term: &str,
    semester_end_date: &str,
    source_url: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO semester_cache (school_key, term_key, school_name, term, semester_end_date, source_url, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(school_key, term_key) DO UPDATE SET
            school_name = excluded.school_name,
            term = excluded.term,
            semester_end_date = excluded.semester_end_date,
            source_url = excluded.source_url,
            updated_at = excluded.updated_at",
        params![school_key, term_key, school, term, semester_end_date, source_url, now_stamp()],
    )?;
    Ok(())
}

fn load_classes_conn(conn: &Connection) -> rusqlite::Result<Vec<ClassRecord>> {
    let mut st = conn.prepare(
        "SELECT class_id, course_title, school_name, term, meeting_schedule, final_date, semester_end_date, auto_remove_after
         FROM classes ORDER BY id ASC",
    )?;
    st.query_map([], |r| {
        Ok(ClassRecord {
            class_id: r.get(0)?,
            course_title: r.get(1)?,
            school_name: r.get(2)?,
            term: r.get(3)?,
            meeting_schedule: r.get(4)?,
            final_date: r.get(5)?,
            semester_end_date: r.get(6)?,
            auto_remove_after: r.get(7)?,
        })
    })
    .map(|rows| rows.flatten().collect())
}

pub fn load_classes(db_path: &Path) -> Vec<ClassRecord> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    load_classes_conn(&conn).unwrap_or_default()
}

fn inferred_final_notes(web: &WebLookup) -> String {
    match web.source_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        Some(url) => format!(
            "Final exam date inferred from the university schedule. Source: {}",
            url
        ),
        None => "Final exam date inferred from the university schedule. Verify with your instructor.".to_string(),
    }
}

/// Test helper: imports without a PDF fingerprint (school + title + term dedupe).
#[cfg(test)]
pub fn import_syllabus(
    db_path: &Path,
    extraction: &SyllabusExtraction,
    web: Option<&WebLookup>,
    cached_semester_end: Option<&str>,
) -> Result<ImportOutcome, String> {
    import_syllabus_with_hash(db_path, extraction, web, cached_semester_end, None)
}

/// Like `import_syllabus`, but also records a fingerprint of the cleaned PDF
/// text. A re-import of the same PDF reuses the existing class even if the
/// model words the title differently; without a match, school + title + term
/// is the fallback key so another school's class is never overwritten.
pub fn import_syllabus_with_hash(
    db_path: &Path,
    extraction: &SyllabusExtraction,
    web: Option<&WebLookup>,
    cached_semester_end: Option<&str>,
    source_hash: Option<&str>,
) -> Result<ImportOutcome, String> {
    ensure_schema(db_path).map_err(|e| format!("Could not prepare the classes store: {}", e))?;
    let source_hash = source_hash.unwrap_or("").trim().to_string();
    let course_title = extraction.course_title.trim().to_string();
    if course_title.is_empty() {
        return Err("The syllabus has no course title.".to_string());
    }
    let school_name = extraction.school_name.trim().to_string();
    let term = extraction.term.trim().to_string();
    let meeting_schedule = extraction.meeting_schedule.trim().to_string();

    let cached_sem = cached_semester_end.and_then(validate_date);
    let web_sem = web.and_then(|w| w.semester_end_date.as_deref()).and_then(validate_date);
    let semester_end = cached_sem.clone().or_else(|| web_sem.clone());

    let explicit_final = extraction
        .final_date
        .as_deref()
        .and_then(validate_date)
        .or_else(|| {
            extraction
                .events
                .iter()
                .find(|e| e.is_final)
                .and_then(|e| validate_date(&e.date))
        });
    let inferred_final = if explicit_final.is_none() {
        web.and_then(|w| w.final_date.as_deref()).and_then(validate_date)
    } else {
        None
    };
    let final_date = explicit_final.or_else(|| inferred_final.clone());

    let mut events: Vec<ExtractedEvent> = extraction.events.clone();
    if let Some(fd) = &inferred_final {
        let notes = web.map(inferred_final_notes).unwrap_or_default();
        let time = web.and_then(|w| w.final_time.clone());
        events.push(ExtractedEvent {
            title: "Final Exam (Verify)".to_string(),
            category: "exam".to_string(),
            date: fd.clone(),
            time,
            is_final: true,
            notes,
        });
    }
    // Drop anything without a real date or title, and collapse duplicates.
    let mut clean_events: Vec<ExtractedEvent> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for ev in events {
        let title = ev.title.trim().to_string();
        let Some(date) = validate_date(&ev.date) else { continue; };
        if title.is_empty() {
            continue;
        }
        let category = normalize_category(&ev.category).to_string();
        let key = format!("{}|{}|{}|{}", title.to_lowercase(), category, date, ev.time.clone().unwrap_or_default().to_lowercase());
        if !seen.insert(key) {
            continue;
        }
        clean_events.push(ExtractedEvent {
            title,
            category,
            date,
            time: ev.time.and_then(|t| {
                let t = t.trim().to_string();
                if t.is_empty() { None } else { Some(t) }
            }),
            is_final: ev.is_final,
            notes: ev.notes.trim().to_string(),
        });
    }
    clean_events.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));

    let final_naive = final_date.as_deref().and_then(parse_ymd);
    let sem_naive = semester_end.as_deref().and_then(parse_ymd);
    let auto_remove_after = compute_auto_remove_after(final_naive, sem_naive)
        .map(|d| d.format("%Y-%m-%d").to_string());
    let key = dedupe_key(&school_name, &course_title, &term);

    let mut conn = Connection::open(db_path).map_err(|e| format!("Could not open the classes store: {}", e))?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;

    let mut existing: Option<String> = None;
    if !source_hash.is_empty() {
        existing = tx
            .query_row(
                "SELECT class_id FROM classes WHERE source_hash = ?1 ORDER BY id ASC LIMIT 1",
                params![source_hash],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
    }
    if existing.is_none() {
        existing = tx
            .query_row(
                "SELECT class_id FROM classes WHERE dedupe_key = ?1 ORDER BY id ASC LIMIT 1",
                params![key],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
    }
    let reimported = existing.is_some();
    let class_id = match existing {
        Some(id) => {
            tx.execute("DELETE FROM calendar_events WHERE source_class_id = ?1", params![id])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM tasks WHERE source_class_id = ?1", params![id])
                .map_err(|e| e.to_string())?;
            tx.execute(
                "UPDATE classes SET course_title = ?1, school_name = ?2, term = ?3, meeting_schedule = ?4,
                    final_date = ?5, semester_end_date = ?6, auto_remove_after = ?7, dedupe_key = ?8,
                    source_hash = ?9
                 WHERE class_id = ?10",
                params![
                    course_title,
                    school_name,
                    term,
                    meeting_schedule,
                    final_date,
                    semester_end,
                    auto_remove_after,
                    key,
                    source_hash,
                    id
                ],
            )
            .map_err(|e| e.to_string())?;
            id
        }
        None => {
            let mut new_id = format!("cls_{}", Local::now().timestamp_nanos_opt().unwrap_or(0));
            let mut suffix = 0u32;
            loop {
                let clash: Option<i64> = tx
                    .query_row("SELECT id FROM classes WHERE class_id = ?1", params![new_id], |r| r.get(0))
                    .optional()
                    .map_err(|e| e.to_string())?;
                if clash.is_none() {
                    break;
                }
                suffix += 1;
                new_id = format!("cls_{}_{}", Local::now().timestamp_nanos_opt().unwrap_or(0), suffix);
            }
            tx.execute(
                "INSERT INTO classes (class_id, course_title, school_name, term, meeting_schedule, final_date, semester_end_date, auto_remove_after, dedupe_key, source_hash, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    new_id,
                    course_title,
                    school_name,
                    term,
                    meeting_schedule,
                    final_date,
                    semester_end,
                    auto_remove_after,
                    key,
                    source_hash,
                    now_stamp()
                ],
            )
            .map_err(|e| e.to_string())?;
            new_id
        }
    };

    let mut event_count = 0usize;
    let mut task_count = 0usize;
    for (idx, ev) in clean_events.iter().enumerate() {
        let is_exam = ev.category == "exam";
        let cal_category = if is_exam { "Exams" } else { "Classes" };
        let (start_time, end_time) = normalize_event_time(ev.time.as_deref().unwrap_or(""));
        let uid = format!("class_{}_{}", class_id, idx);
        tx.execute(
            "INSERT INTO calendar_events (uid, title, date_ymd, start_time, end_time, category, source_feed_id, source_class_id, notes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8)",
            params![uid, ev.title, ev.date, start_time, end_time, cal_category, class_id, ev.notes],
        )
        .map_err(|e| e.to_string())?;
        event_count += 1;

        let list_name = match ev.category.as_str() {
            "exam" => {
                if course_title.is_empty() { "School".to_string() } else { course_title.clone() }
            }
            "project" => "Projects".to_string(),
            _ => "School".to_string(),
        };
        tx.execute(
            "INSERT INTO tasks (title, list_name, due_ymd, is_exam, completed, source_class_id, notes)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
            params![ev.title, list_name, ev.date, if is_exam { 1 } else { 0 }, class_id, ev.notes],
        )
        .map_err(|e| e.to_string())?;
        task_count += 1;
    }

    if let Some(w) = web {
        if let Some(sem) = web_sem.as_deref() {
            let school_key = norm_key(&school_name);
            let term_key = norm_key(&term);
            if !school_key.is_empty() && !term_key.is_empty() {
                upsert_semester_cache(
                    &tx,
                    &school_key,
                    &term_key,
                    &school_name,
                    &term,
                    sem,
                    w.source_url.as_deref().unwrap_or(""),
                )
                .map_err(|e| e.to_string())?;
            }
        }
    }

    tx.commit().map_err(|e| e.to_string())?;
    Ok(ImportOutcome {
        class_id,
        reimported,
        event_count,
        task_count,
    })
}

/// Deletes a class record and every Calendar event / Task tagged with its
/// `source_class_id`. Manual items have no class tag and are never touched.
pub fn remove_class_cascade(db_path: &Path, class_id: &str) -> Result<(), String> {
    if class_id.trim().is_empty() {
        return Ok(());
    }
    let mut conn = Connection::open(db_path).map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM calendar_events WHERE source_class_id = ?1", params![class_id])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM tasks WHERE source_class_id = ?1", params![class_id])
        .map_err(|e| e.to_string())?;
    tx.execute("DELETE FROM classes WHERE class_id = ?1", params![class_id])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

fn cached_semester_for(conn: &Connection, school: &str, term: &str) -> Option<NaiveDate> {
    let school_key = norm_key(school);
    let term_key = norm_key(term);
    if school_key.is_empty() || term_key.is_empty() {
        return None;
    }
    conn.query_row(
        "SELECT semester_end_date FROM semester_cache WHERE school_key = ?1 AND term_key = ?2",
        params![school_key, term_key],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .and_then(|d| parse_ymd(&d))
}

fn class_is_expired(conn: &Connection, c: &ClassRecord, today: NaiveDate) -> bool {
    if let Some(auto) = c.auto_remove_after.as_deref().and_then(parse_ymd) {
        if today > auto {
            return true;
        }
    }
    // Term cleanup: every class of a term expires once today is past
    // semester_end_date + 7 days, even if its own auto_remove_after is unset.
    let sem_end = c
        .semester_end_date
        .as_deref()
        .and_then(parse_ymd)
        .or_else(|| cached_semester_for(conn, &c.school_name, &c.term));
    if let Some(sem) = sem_end {
        if today > sem + ChronoDuration::days(7) {
            return true;
        }
    }
    false
}

/// Startup and daily cleanup: cascade-removes every expired class and returns
/// the removed class ids.
pub fn cleanup_expired(db_path: &Path, today: NaiveDate) -> Result<Vec<String>, String> {
    if let Err(e) = ensure_schema(db_path) {
        return Err(e.to_string());
    }
    let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
    let classes = load_classes_conn(&conn).map_err(|e| e.to_string())?;
    let expired: Vec<String> = classes
        .into_iter()
        .filter(|c| class_is_expired(&conn, c, today))
        .map(|c| c.class_id)
        .collect();
    drop(conn);
    for id in &expired {
        remove_class_cascade(db_path, id)?;
    }
    Ok(expired)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_db(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "miffy_classes_{}_{}_{}.db",
            name,
            std::process::id(),
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn extraction(title: &str, term: &str, final_date: Option<&str>, events: Vec<ExtractedEvent>) -> SyllabusExtraction {
        SyllabusExtraction {
            course_title: title.to_string(),
            school_name: "Temple University".to_string(),
            term: term.to_string(),
            meeting_schedule: "MWF 10:00 AM".to_string(),
            events,
            final_date: final_date.map(|s| s.to_string()),
        }
    }

    fn ev(title: &str, category: &str, date: &str, is_final: bool) -> ExtractedEvent {
        ExtractedEvent {
            title: title.to_string(),
            category: category.to_string(),
            date: date.to_string(),
            time: None,
            is_final,
            notes: String::new(),
        }
    }

    fn scalar(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    fn insert_manual_items(db: &Path) {
        let conn = Connection::open(db).unwrap();
        conn.execute(
            "INSERT INTO calendar_events (uid, title, date_ymd, start_time, end_time, category, source_feed_id)
             VALUES ('manual_1', 'Dentist', '2027-02-10', '09:00', '10:00', 'Personal', NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tasks (title, list_name, due_ymd, is_exam, completed)
             VALUES ('Buy milk', 'Personal', '2027-02-10', 0, 0)",
            [],
        )
        .unwrap();
    }

    #[test]
    fn auto_remove_after_priority_prefers_final_then_semester_end() {
        // Final + 7 wins, even when the final is before the semester end...
        assert_eq!(compute_auto_remove_after(Some(d(2027, 5, 1)), Some(d(2027, 5, 20))), Some(d(2027, 5, 8)));
        // ...and when it is after it.
        assert_eq!(compute_auto_remove_after(Some(d(2027, 5, 12)), Some(d(2027, 5, 3))), Some(d(2027, 5, 19)));
        // No final: semester end + 7.
        assert_eq!(compute_auto_remove_after(None, Some(d(2027, 5, 3))), Some(d(2027, 5, 10)));
        // Neither: no automatic removal date.
        assert_eq!(compute_auto_remove_after(None, None), None);
    }

    #[test]
    fn import_syncs_calendar_and_tasks_and_dedupes_reimport() {
        let db = temp_db("sync");
        let events = vec![
            ev("Midterm 1", "exam", "2027-02-19", false),
            ev("Problem Set 1", "deadline", "2027-02-05", false),
            ev("Lab Report", "project", "2027-03-01", false),
            ev("Vague item", "deadline", "TBD", false),
            ev("Final Exam", "exam", "2027-05-10", true),
        ];
        let ext = extraction("Mechanics of Solids", "Spring 2027", None, events);
        let first = import_syllabus(&db, &ext, None, None).unwrap();
        assert!(!first.reimported);
        assert_eq!(first.event_count, 4, "TBD event must be skipped");
        assert_eq!(first.task_count, 4);

        let conn = Connection::open(&db).unwrap();
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM classes"), 1);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM calendar_events WHERE source_class_id IS NOT NULL"), 4);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM tasks WHERE source_class_id IS NOT NULL"), 4);
        let exam_cal_cat: String = conn
            .query_row("SELECT category FROM calendar_events WHERE title = 'Midterm 1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(exam_cal_cat, "Exams");
        let class_cal_cat: String = conn
            .query_row("SELECT category FROM calendar_events WHERE title = 'Problem Set 1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(class_cal_cat, "Classes");
        let exam_task: (String, i64) = conn
            .query_row("SELECT list_name, is_exam FROM tasks WHERE title = 'Midterm 1'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(exam_task, ("Mechanics of Solids".to_string(), 1));
        let project_task: (String, i64) = conn
            .query_row("SELECT list_name, is_exam FROM tasks WHERE title = 'Lab Report'", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(project_task, ("Projects".to_string(), 0));
        let deadline_task: String = conn
            .query_row("SELECT list_name FROM tasks WHERE title = 'Problem Set 1'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(deadline_task, "School");
        let stored: (Option<String>, Option<String>) = conn
            .query_row("SELECT final_date, auto_remove_after FROM classes WHERE class_id = ?1", params![first.class_id], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(stored.0.as_deref(), Some("2027-05-10"));
        assert_eq!(stored.1.as_deref(), Some("2027-05-17"));
        drop(conn);

        // Re-import the same class with a changed event list: no duplicate class,
        // no duplicate events or tasks.
        let events2 = vec![
            ev("Midterm 1", "exam", "2027-02-19", false),
            ev("Problem Set 1", "deadline", "2027-02-05", false),
            ev("Final Exam", "exam", "2027-05-10", true),
        ];
        let ext2 = extraction("Mechanics of Solids", "Spring 2027", None, events2);
        let second = import_syllabus(&db, &ext2, None, None).unwrap();
        assert!(second.reimported);
        assert_eq!(second.class_id, first.class_id);
        assert_eq!(second.event_count, 3);
        let conn = Connection::open(&db).unwrap();
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM classes"), 1);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM calendar_events"), 3);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM tasks"), 3);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM calendar_events WHERE title = 'Lab Report'"), 0);
        drop(conn);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn source_hash_dedupes_reupload_even_when_title_wording_changes() {
        let db = temp_db("hash");
        let ext_a = extraction("Mechanics of Solids", "Spring 2027", None, vec![ev("Midterm 1", "exam", "2027-02-19", false)]);
        let a = import_syllabus_with_hash(&db, &ext_a, None, None, Some("aaaaaaaaaaaaaaaa")).unwrap();
        assert!(!a.reimported);

        // Same PDF fingerprint, slightly different extracted title: replaces the same class.
        let ext_b = extraction("ME 310 - Mechanics of Solids", "Spring 2027", Some("2027-05-10"), vec![ev("Midterm 1", "exam", "2027-02-19", false)]);
        let b = import_syllabus_with_hash(&db, &ext_b, None, None, Some("aaaaaaaaaaaaaaaa")).unwrap();
        assert!(b.reimported);
        assert_eq!(b.class_id, a.class_id);

        // A different PDF for another school with the same course title and term stays separate.
        let mut ext_c = extraction("Mechanics of Solids", "Spring 2027", None, vec![ev("Midterm 1", "exam", "2027-02-19", false)]);
        ext_c.school_name = "Drexel University".to_string();
        let c = import_syllabus_with_hash(&db, &ext_c, None, None, Some("bbbbbbbbbbbbbbbb")).unwrap();
        assert!(!c.reimported);
        assert_ne!(c.class_id, a.class_id);

        let conn = Connection::open(&db).unwrap();
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM classes"), 2);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM calendar_events"), 2);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM tasks"), 2);
        let title: String = conn
            .query_row("SELECT course_title FROM classes WHERE class_id = ?1", params![a.class_id], |r| r.get(0))
            .unwrap();
        assert_eq!(title, "ME 310 - Mechanics of Solids");
        drop(conn);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn cascade_remove_deletes_class_links_but_keeps_manual_and_other_class_items() {
        let db = temp_db("cascade");
        ensure_schema(&db).unwrap();
        insert_manual_items(&db);
        let a = import_syllabus(
            &db,
            &extraction("Statics", "Spring 2027", Some("2027-05-06"), vec![
                ev("Quiz 1", "exam", "2027-02-12", false),
                ev("Homework 1", "deadline", "2027-02-08", false),
            ]),
            None,
            None,
        )
        .unwrap();
        let b = import_syllabus(
            &db,
            &extraction("Dynamics", "Spring 2027", Some("2027-05-07"), vec![ev("Homework 2", "deadline", "2027-02-09", false)]),
            None,
            None,
        )
        .unwrap();

        remove_class_cascade(&db, &a.class_id).unwrap();
        let conn = Connection::open(&db).unwrap();
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM classes"), 1);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM classes WHERE class_id = 'cls_missing'"), 0);
        // Class A's linked rows are gone.
        assert_eq!(scalar(&conn, &format!("SELECT COUNT(*) FROM calendar_events WHERE source_class_id = '{}'", a.class_id)), 0);
        assert_eq!(scalar(&conn, &format!("SELECT COUNT(*) FROM tasks WHERE source_class_id = '{}'", a.class_id)), 0);
        // Class B's linked rows stay.
        assert_eq!(scalar(&conn, &format!("SELECT COUNT(*) FROM calendar_events WHERE source_class_id = '{}'", b.class_id)), 1);
        assert_eq!(scalar(&conn, &format!("SELECT COUNT(*) FROM tasks WHERE source_class_id = '{}'", b.class_id)), 1);
        // Manual items are never touched.
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM calendar_events WHERE title = 'Dentist' AND source_class_id IS NULL"), 1);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM tasks WHERE title = 'Buy milk' AND source_class_id IS NULL"), 1);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM calendar_events"), 2);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM tasks"), 2);
        drop(conn);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn inferred_final_is_marked_verify_with_source_notes_and_caches_semester() {
        let db = temp_db("infer");
        ensure_schema(&db).unwrap();
        let ext = extraction("Mechanics of Solids", "Spring 2027", None, vec![
            ev("Midterm 1", "exam", "2027-02-19", false),
        ]);
        assert_eq!(get_cached_semester_end(&db, "Temple University", "Spring 2027"), None);
        let web = WebLookup {
            semester_end_date: Some("2027-05-03".to_string()),
            final_date: Some("2027-05-12".to_string()),
            final_time: Some("10:00 AM".to_string()),
            source_url: Some("https://example.edu/finals".to_string()),
        };
        let out = import_syllabus(&db, &ext, Some(&web), None).unwrap();
        assert_eq!(out.event_count, 2, "syllabus event + inferred final");
        let conn = Connection::open(&db).unwrap();
        let (title, category, notes, start_time, date): (String, String, String, String, String) = conn
            .query_row(
                "SELECT title, category, notes, start_time, date_ymd FROM calendar_events WHERE source_class_id = ?1 AND title LIKE '%Verify%'",
                params![out.class_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(title, "Final Exam (Verify)");
        assert_eq!(category, "Exams");
        assert!(notes.contains("https://example.edu/finals"));
        assert_eq!(start_time, "10:00");
        assert_eq!(date, "2027-05-12");
        let task: (String, String, i64) = conn
            .query_row(
                "SELECT title, notes, is_exam FROM tasks WHERE source_class_id = ?1 AND title = 'Final Exam (Verify)'",
                params![out.class_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(task.0, "Final Exam (Verify)");
        assert!(task.1.contains("https://example.edu/finals"));
        assert_eq!(task.2, 1);
        let (final_date, sem_end, auto): (Option<String>, Option<String>, Option<String>) = conn
            .query_row("SELECT final_date, semester_end_date, auto_remove_after FROM classes WHERE class_id = ?1", params![out.class_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!(final_date.as_deref(), Some("2027-05-12"));
        assert_eq!(sem_end.as_deref(), Some("2027-05-03"));
        // final + 7 wins over semester end + 7.
        assert_eq!(auto.as_deref(), Some("2027-05-19"));
        drop(conn);
        // Semester end date is now cached for (school, term).
        assert_eq!(get_cached_semester_end(&db, "temple   university", "spring 2027").as_deref(), Some("2027-05-03"));
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn cleanup_expired_removes_only_due_classes_and_links() {
        let db = temp_db("cleanup");
        ensure_schema(&db).unwrap();
        insert_manual_items(&db);
        // Expired by final + 7: final 2027-05-08 -> auto 2027-05-15.
        let expired = import_syllabus(
            &db,
            &extraction("Old Class", "Spring 2027", Some("2027-05-08"), vec![ev("Final Exam", "exam", "2027-05-08", true)]),
            None,
            None,
        )
        .unwrap();
        // Different term (no cached semester end), still live on the boundary
        // day 2027-05-19 because today == auto_remove_after.
        let boundary = import_syllabus(
            &db,
            &extraction("Boundary Class", "Fall 2027", Some("2027-05-12"), vec![ev("Final Exam", "exam", "2027-05-12", true)]),
            None,
            None,
        )
        .unwrap();
        // No final date; semester ends 2027-05-03 so auto = 2027-05-10.
        let web = WebLookup {
            semester_end_date: Some("2027-05-03".to_string()),
            final_date: None,
            final_time: None,
            source_url: None,
        };
        let term_class = import_syllabus(
            &db,
            &extraction("Term Class", "Spring 2027", None, vec![ev("Essay", "project", "2027-04-20", false)]),
            Some(&web),
            None,
        )
        .unwrap();
        // Force the term rule to be the deciding check for this class.
        Connection::open(&db)
            .unwrap()
            .execute("UPDATE classes SET auto_remove_after = NULL WHERE class_id = ?1", params![term_class.class_id])
            .unwrap();

        // Nothing expires on 2027-05-10: the term rule is strictly greater than
        // semester_end + 7, and the other classes are still inside their windows.
        let none = cleanup_expired(&db, d(2027, 5, 10)).unwrap();
        assert!(none.is_empty());

        let removed = cleanup_expired(&db, d(2027, 5, 19)).unwrap();
        assert_eq!(removed.len(), 2);
        assert!(removed.contains(&expired.class_id));
        assert!(removed.contains(&term_class.class_id));
        assert!(!removed.contains(&boundary.class_id));

        let conn = Connection::open(&db).unwrap();
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM classes"), 1);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM calendar_events WHERE source_class_id IS NOT NULL"), 1);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM tasks WHERE source_class_id IS NOT NULL"), 1);
        // Manual rows survive every cleanup pass.
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM calendar_events WHERE title = 'Dentist'"), 1);
        assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM tasks WHERE title = 'Buy milk'"), 1);
        drop(conn);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn normalizes_event_times_for_calendar() {
        assert_eq!(normalize_event_time("10:00 AM"), ("10:00".to_string(), "11:00".to_string()));
        assert_eq!(normalize_event_time("2:30 PM"), ("14:30".to_string(), "15:30".to_string()));
        assert_eq!(normalize_event_time("12:00 AM"), ("00:00".to_string(), "01:00".to_string()));
        assert_eq!(normalize_event_time("12:00 PM"), ("12:00".to_string(), "13:00".to_string()));
        assert_eq!(normalize_event_time("14:15"), ("14:15".to_string(), "15:15".to_string()));
        assert_eq!(normalize_event_time("10:00 AM - 11:15 AM"), ("10:00".to_string(), "11:15".to_string()));
        assert_eq!(normalize_event_time(""), ("All Day".to_string(), String::new()));
        assert_eq!(normalize_event_time("TBD"), ("All Day".to_string(), String::new()));
        assert_eq!(normalize_event_time("morning"), ("All Day".to_string(), String::new()));
    }
}
