//! Slice 2 Calendar-Integrated Exam Prep Launcher.
//!
//! Reads upcoming exams from the existing Calendar (`calendar_events`) and
//! Classes (`classes`, imported events/tasks) SQLite data in `data/hq.db`.
//! An item matches when it is in the next 14 days and is tagged as an exam
//! (`is_exam`, category "Exams"/"exam", or a final date) or its title contains
//! exam / midterm / final / quiz. Everything here is deterministic and
//! read-only; missing tables simply yield an empty list.

use super::exam::{ExamCourse, ExamHistoryEntry};
use chrono::{Datelike, NaiveDate};
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpcomingExam {
    pub title: String,
    pub course: String,
    pub date: NaiveDate,
    pub days_left: i64,
    /// "Calendar", "Tasks" or "Classes" (syllabus final date).
    pub source: String,
}

impl UpcomingExam {
    pub fn date_label(&self) -> String {
        format!("{} {}", self.date.format("%b"), self.date.day())
    }

    pub fn when_label(&self) -> String {
        match self.days_left {
            0 => "Today".to_string(),
            1 => "Tomorrow".to_string(),
            n => format!("in {} days", n),
        }
    }

    /// Course preset for the Mock Exam runner, if the exam maps to one of the
    /// four deterministic engineering courses.
    pub fn course_enum(&self) -> Option<ExamCourse> {
        detect_exam_course(&format!("{} {}", self.course, self.title))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeakArchetype {
    pub archetype_id: String,
    pub label: String,
    pub misses: usize,
}

/// Map free-text course / exam titles to the closest Notebook exam course.
pub fn detect_exam_course(text: &str) -> Option<ExamCourse> {
    let l = text.to_lowercase();
    if l.contains("thermo") || l.contains("heat transfer") || l.contains("thermal") || l.contains("hvac") {
        return Some(ExamCourse::Thermodynamics);
    }
    if l.contains("dynamic") || l.contains("kinematic") || l.contains("vibration") {
        return Some(ExamCourse::Dynamics);
    }
    if l.contains("mechanics of materials")
        || l.contains("mechanic of material")
        || l.contains("strength of material")
        || l.contains("solid mechanic")
        || l.contains("deformable")
        || l.split_whitespace().any(|w| w == "mom")
    {
        return Some(ExamCourse::MechanicsOfMaterials);
    }
    if l.contains("statics") || l.contains("static equilibrium") {
        return Some(ExamCourse::Statics);
    }
    None
}

pub fn looks_like_exam_title(title: &str) -> bool {
    let l = title.to_lowercase();
    l.contains("exam") || l.contains("midterm") || l.contains("final") || l.contains("quiz")
}

fn is_exam_category(category: &str) -> bool {
    let c = category.trim();
    c.eq_ignore_ascii_case("exams") || c.eq_ignore_ascii_case("exam")
}

pub fn archetype_label(id: &str) -> String {
    match id {
        "mom.beam_shear_moment" => "Beam V & M Diagrams".to_string(),
        "mom.torsion_shaft" => "Torsion Shaft".to_string(),
        "dyn.rod_disk_pendulum" => "Rod-Disk Pendulum".to_string(),
        "thermo.heat_exchanger" => "Heat Exchanger".to_string(),
        other => other.to_string(),
    }
}

fn parse_ymd(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok()
}

fn has_table(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [table],
        |r| r.get::<_, i64>(0),
    )
    .map(|n| n > 0)
    .unwrap_or(false)
}

fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    let Ok(mut stmt) = conn.prepare(&format!("PRAGMA table_info({})", table)) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) else {
        return false;
    };
    let found = rows.flatten().any(|name| name == column);
    found
}

fn title_key(title: &str) -> String {
    let l = title
        .to_lowercase()
        .replace("(verify)", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if l.contains("final") && (l.contains("exam") || l == "final") {
        "final".to_string()
    } else {
        l
    }
}

fn dedupe_key(date: NaiveDate, course: &str, title: &str) -> String {
    let c = course.trim().to_lowercase();
    if c.is_empty() || c == "engineering" {
        format!("{}|{}", date, title_key(title))
    } else {
        format!("{}|{}|{}", date, c, title_key(title))
    }
}

struct ClassInfo {
    course: String,
    final_date: Option<String>,
}

/// Find every exam-like item in the next `window_days` days (inclusive of
/// today), deduplicated and sorted by nearest date first.
pub fn find_upcoming_exams(db_path: &Path, today: NaiveDate, window_days: i64) -> Vec<UpcomingExam> {
    let Ok(conn) = Connection::open(db_path) else {
        return Vec::new();
    };
    let end = today + chrono::Duration::days(window_days.max(0));
    let in_window = |raw: &str| -> Option<NaiveDate> {
        let d = parse_ymd(raw)?;
        if d >= today && d <= end {
            Some(d)
        } else {
            None
        }
    };

    // Classes: linked course titles plus the syllabus final date.
    let mut classes: HashMap<String, ClassInfo> = HashMap::new();
    if has_table(&conn, "classes") {
        if let Ok(mut st) = conn.prepare("SELECT class_id, course_title, final_date FROM classes") {
            if let Ok(rows) = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            }) {
                for (id, course, final_date) in rows.flatten() {
                    classes.insert(id, ClassInfo { course, final_date });
                }
            }
        }
    }

    let mut out: Vec<UpcomingExam> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let push = |title: &str,
                    linked_course: Option<&str>,
                    date: NaiveDate,
                    source: &str,
                    out: &mut Vec<UpcomingExam>,
                    seen: &mut Vec<String>| {
        let title = title.trim();
        if title.is_empty() {
            return;
        }
        let combined = format!("{} {}", linked_course.unwrap_or(""), title);
        let detected = detect_exam_course(&combined);
        let course = match detected {
            Some(c) => c.label().to_string(),
            None => linked_course
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .unwrap_or_else(|| "Engineering".to_string()),
        };
        let key = dedupe_key(date, &course, title);
        if seen.contains(&key) {
            return;
        }
        seen.push(key);
        out.push(UpcomingExam {
            title: title.to_string(),
            course,
            date,
            days_left: (date - today).num_days(),
            source: source.to_string(),
        });
    };

    // 1. Calendar events: category Exams/exam or exam keywords in the title.
    if has_table(&conn, "calendar_events") && has_column(&conn, "calendar_events", "title") {
        let has_class = has_column(&conn, "calendar_events", "source_class_id");
        let has_category = has_column(&conn, "calendar_events", "category");
        let sql = format!(
            "SELECT title, date_ymd, {}, {} FROM calendar_events",
            if has_category { "category" } else { "''" },
            if has_class { "source_class_id" } else { "NULL" }
        );
        if let Ok(mut st) = conn.prepare(&sql) {
            if let Ok(rows) = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            }) {
                for (title, date_raw, category, class_id) in rows.flatten() {
                    let Some(date) = in_window(&date_raw) else { continue };
                    if !(is_exam_category(&category) || looks_like_exam_title(&title)) {
                        continue;
                    }
                    let linked = class_id
                        .as_deref()
                        .and_then(|id| classes.get(id))
                        .map(|c| c.course.as_str());
                    push(&title, linked, date, "Calendar", &mut out, &mut seen);
                }
            }
        }
    }

    // 2. Open tasks flagged as exams (is_exam, "Exams" list, or keywords).
    if has_table(&conn, "tasks") && has_column(&conn, "tasks", "title") {
        let has_class = has_column(&conn, "tasks", "source_class_id");
        let has_completed = has_column(&conn, "tasks", "completed");
        let has_is_exam = has_column(&conn, "tasks", "is_exam");
        let has_list = has_column(&conn, "tasks", "list_name");
        let sql = format!(
            "SELECT title, due_ymd, {}, {}, {}, {} FROM tasks",
            if has_completed { "completed" } else { "0" },
            if has_is_exam { "is_exam" } else { "0" },
            if has_list { "list_name" } else { "''" },
            if has_class { "source_class_id" } else { "NULL" }
        );
        if let Ok(mut st) = conn.prepare(&sql) {
            if let Ok(rows) = st.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            }) {
                for (title, date_raw, completed, is_exam, list_name, class_id) in rows.flatten() {
                    if completed != 0 {
                        continue;
                    }
                    let Some(date) = in_window(&date_raw) else { continue };
                    if !(is_exam != 0
                        || list_name.eq_ignore_ascii_case("exams")
                        || looks_like_exam_title(&title))
                    {
                        continue;
                    }
                    let linked = class_id
                        .as_deref()
                        .and_then(|id| classes.get(id))
                        .map(|c| c.course.as_str());
                    push(&title, linked, date, "Tasks", &mut out, &mut seen);
                }
            }
        }
    }

    // 3. Classes syllabus final dates (covers imported classes whose final
    //    date is known even if no event row exists).
    if has_table(&conn, "classes") {
        for info in classes.values() {
            let Some(raw) = info.final_date.as_deref() else { continue };
            let Some(date) = in_window(raw) else { continue };
            push("Final Exam", Some(info.course.as_str()), date, "Classes", &mut out, &mut seen);
        }
    }

    out.sort_by(|a, b| {
        a.date
            .cmp(&b.date)
            .then_with(|| a.days_left.cmp(&b.days_left))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    out
}

/// Most frequently missed archetype across recent exam history, with a stable
/// alphabetical tie-break so Guided Review always picks the same target.
pub fn weakest_archetype(history: &[ExamHistoryEntry]) -> Option<WeakArchetype> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for entry in history {
        for id in &entry.missed_archetypes {
            if id.trim().is_empty() {
                continue;
            }
            *counts.entry(id.clone()).or_insert(0) += 1;
        }
    }
    let mut ranked: Vec<WeakArchetype> = counts
        .into_iter()
        .map(|(id, misses)| WeakArchetype {
            label: archetype_label(&id),
            archetype_id: id,
            misses,
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.misses
            .cmp(&a.misses)
            .then_with(|| a.archetype_id.cmp(&b.archetype_id))
    });
    ranked.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn temp_db(tag: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!(
            "miffy_prep_{}_{}_{}.db",
            tag,
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn make_schema(db: &Path) {
        let conn = Connection::open(db).unwrap();
        conn.execute_batch(
            "CREATE TABLE calendar_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT, uid TEXT NOT NULL, title TEXT NOT NULL,
                date_ymd TEXT NOT NULL, start_time TEXT NOT NULL, end_time TEXT NOT NULL DEFAULT '',
                category TEXT NOT NULL, source_feed_id INTEGER, source_class_id TEXT, notes TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE tasks (
                id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT NOT NULL, list_name TEXT NOT NULL DEFAULT 'Personal',
                due_ymd TEXT NOT NULL, is_exam INTEGER NOT NULL DEFAULT 0, completed INTEGER NOT NULL DEFAULT 0,
                source_class_id TEXT, notes TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE classes (
                id INTEGER PRIMARY KEY AUTOINCREMENT, class_id TEXT NOT NULL UNIQUE, course_title TEXT NOT NULL,
                school_name TEXT NOT NULL DEFAULT '', term TEXT NOT NULL DEFAULT '', meeting_schedule TEXT NOT NULL DEFAULT '',
                final_date TEXT, semester_end_date TEXT, auto_remove_after TEXT, dedupe_key TEXT NOT NULL DEFAULT '',
                source_hash TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL DEFAULT ''
            );",
        )
        .unwrap();
    }

    fn add_event(conn: &Connection, title: &str, date: &str, category: &str, class_id: Option<&str>, uid: &str) {
        conn.execute(
            "INSERT INTO calendar_events (uid, title, date_ymd, start_time, category, source_class_id)
             VALUES (?1, ?2, ?3, 'All Day', ?4, ?5)",
            params![uid, title, date, category, class_id],
        )
        .unwrap();
    }

    #[test]
    fn course_detection_maps_syllabus_titles() {
        assert_eq!(detect_exam_course("ME 2350 Thermodynamics"), Some(ExamCourse::Thermodynamics));
        assert_eq!(detect_exam_course("Heat Transfer Final"), Some(ExamCourse::Thermodynamics));
        assert_eq!(detect_exam_course("ENGR 211 Dynamics Midterm"), Some(ExamCourse::Dynamics));
        assert_eq!(detect_exam_course("Mechanics of Materials Quiz 3"), Some(ExamCourse::MechanicsOfMaterials));
        assert_eq!(detect_exam_course("MOM 210 Final"), Some(ExamCourse::MechanicsOfMaterials));
        assert_eq!(detect_exam_course("Statics Exam 1"), Some(ExamCourse::Statics));
        assert_eq!(detect_exam_course("MATH 2410 Differential Equations"), None);
        // Dynamics wins over a generic "mechanics" word, and Statics needs its own keyword.
        assert_eq!(detect_exam_course("Engineering Mechanics: Dynamics"), Some(ExamCourse::Dynamics));
        assert_eq!(detect_exam_course("Engineering Mechanics: Statics"), Some(ExamCourse::Statics));
    }

    #[test]
    fn upcoming_exam_matching_merges_calendar_classes_and_tasks() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let db = temp_db("upcoming");
        make_schema(&db);
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "INSERT INTO classes (class_id, course_title, final_date) VALUES ('c1', 'ME 2350 Thermodynamics', '2026-12-29')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO classes (class_id, course_title, final_date) VALUES ('c2', 'ENGR 211 Dynamics', '2026-12-24')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO classes (class_id, course_title, final_date) VALUES ('c3', 'MATH 2410 Differential Equations', NULL)",
            [],
        )
        .unwrap();

        // Matching calendar events.
        add_event(&conn, "Thermodynamics Midterm 1", "2026-12-26", "Exams", Some("c1"), "e1");
        add_event(&conn, "Quiz 2", "2026-12-22", "Classes", None, "e2");
        add_event(&conn, "Thermodynamics Final Exam (Verify)", "2026-12-29", "Exams", Some("c1"), "e3");
        // Non-matching / out-of-window events.
        add_event(&conn, "Study group", "2026-12-20", "Personal", None, "e4");
        add_event(&conn, "Thermodynamics Midterm 0", "2026-12-18", "Exams", Some("c1"), "e5");
        add_event(&conn, "Statics Final Exam", "2027-01-05", "Exams", None, "e6");

        // Matching tasks: one exam task for the Dynamics final (deduped with the
        // class final date), one keyword task with an explicit course list, one
        // completed exam (ignored).
        conn.execute(
            "INSERT INTO tasks (title, list_name, due_ymd, is_exam, completed, source_class_id)
             VALUES ('Dynamics Final Exam', 'ENGR 211 Dynamics', '2026-12-24', 1, 0, 'c2')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tasks (title, list_name, due_ymd, is_exam, completed, source_class_id)
             VALUES ('Statics Quiz 4', 'Statics', '2026-12-21', 0, 0, NULL)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO tasks (title, list_name, due_ymd, is_exam, completed, source_class_id)
             VALUES ('Thermodynamics Quiz 1', 'Exams', '2026-12-23', 1, 1, 'c1')",
            [],
        )
        .unwrap();
        drop(conn);

        let exams = find_upcoming_exams(&db, today, 14);
        let titles: Vec<&str> = exams.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "Statics Quiz 4",
                "Quiz 2",
                "Dynamics Final Exam",
                "Thermodynamics Midterm 1",
                "Thermodynamics Final Exam (Verify)",
            ]
        );
        assert_eq!(exams[0].course, "Statics");
        assert_eq!(exams[0].days_left, 2);
        assert_eq!(exams[0].when_label(), "in 2 days");
        assert_eq!(exams[0].source, "Tasks");
        assert_eq!(exams[1].course, "Engineering");
        assert_eq!(exams[1].when_label(), "in 3 days");
        assert_eq!(exams[2].course, "Dynamics");
        assert_eq!(exams[2].course_enum(), Some(ExamCourse::Dynamics));
        assert_eq!(exams[2].source, "Tasks");
        assert_eq!(exams[2].date_label(), "Dec 24");
        assert_eq!(exams[3].course, "Thermodynamics");
        assert_eq!(exams[3].course_enum(), Some(ExamCourse::Thermodynamics));
        assert_eq!(exams[3].source, "Calendar");
        assert_eq!(exams[4].course, "Thermodynamics");
        // Deduped: the class final date and the calendar "(Verify)" event fold together.
        assert_eq!(
            exams
                .iter()
                .filter(|e| e.course == "Thermodynamics" && e.title.to_lowercase().contains("final"))
                .count(),
            1
        );

        // Empty/missing database is a clean quick-start state, not an error.
        let missing = temp_db("missing");
        assert!(find_upcoming_exams(&missing, today, 14).is_empty());
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn upcoming_exam_includes_today_and_ignores_non_exam_tables() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let db = temp_db("today");
        make_schema(&db);
        let conn = Connection::open(&db).unwrap();
        add_event(&conn, "Statics Final", "2026-12-19", "Exams", None, "t1");
        add_event(&conn, "Final Project Demo", "2026-12-20", "Classes", None, "t2");
        drop(conn);
        let exams = find_upcoming_exams(&db, today, 14);
        assert_eq!(exams.len(), 2);
        assert_eq!(exams[0].title, "Statics Final");
        assert_eq!(exams[0].days_left, 0);
        assert_eq!(exams[0].when_label(), "Today");
        assert_eq!(exams[1].title, "Final Project Demo");
        assert_eq!(exams[1].when_label(), "Tomorrow");
        assert_eq!(exams[1].course, "Engineering");
        assert_eq!(exams[1].course_enum(), None);
        let _ = std::fs::remove_file(&db);
    }

    #[test]
    fn weakest_archetype_ranks_missed_topics_from_history() {
        let entry = |id: i64, missed: &[&str]| ExamHistoryEntry {
            id,
            completed_at: "2026-12-19 10:00".to_string(),
            courses: vec!["Dynamics".to_string()],
            score_pct: 50,
            correct: 2,
            total: 4,
            duration_secs: 300,
            time_limit_secs: 600,
            problem_count: 3,
            missed_archetypes: missed.iter().map(|s| s.to_string()).collect(),
        };
        let history = vec![
            entry(3, &["mom.torsion_shaft", "dyn.rod_disk_pendulum"]),
            entry(2, &["dyn.rod_disk_pendulum"]),
            entry(1, &["thermo.heat_exchanger", "dyn.rod_disk_pendulum"]),
        ];
        let weak = weakest_archetype(&history).unwrap();
        assert_eq!(weak.archetype_id, "dyn.rod_disk_pendulum");
        assert_eq!(weak.label, "Rod-Disk Pendulum");
        assert_eq!(weak.misses, 3);
        assert!(weakest_archetype(&[]).is_none());
    }
}
