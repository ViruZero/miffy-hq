// Classes: local PDF syllabus import, Groq extraction (+ conditional
// browser_search web lookup), Calendar/Task sync, cascade delete and cleanup.

pub mod extract;
pub mod groq;
pub mod store;

use crate::config::{AppConfig, DEFAULT_GROQ_MODEL};
use crate::{ClassItem, MainWindow};
use chrono::Local;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Pass 2 runs only when school + term are known and either the semester end
/// date is not cached yet, or the syllabus has no final date but does list a
/// meeting schedule (so the university final-exam block can be inferred).
pub fn needs_web_lookup(
    school: &str,
    term: &str,
    final_date: Option<&str>,
    meeting_schedule: &str,
    cached_semester_end: Option<&str>,
) -> bool {
    if school.trim().is_empty() || term.trim().is_empty() {
        return false;
    }
    let need_semester = cached_semester_end.is_none();
    let need_final = final_date.is_none() && !meeting_schedule.trim().is_empty();
    need_semester || need_final
}

pub struct ClassesController {
    db_path: PathBuf,
}

impl ClassesController {
    /// Creates the controller and runs the automatic expiration pass that is
    /// also triggered on every app startup.
    pub fn new(db_path: PathBuf) -> Self {
        let _ = store::ensure_schema(&db_path);
        let _ = store::cleanup_expired(&db_path, Local::now().date_naive());
        Self { db_path }
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn apply_to_ui(&self, ui: &MainWindow) {
        let items: Vec<ClassItem> = store::load_classes(&self.db_path)
            .into_iter()
            .map(|c| ClassItem {
                class_id: c.class_id.into(),
                course_title: c.course_title.into(),
            })
            .collect();
        ui.set_classes_list(ModelRc::from(Rc::new(VecModel::from(items))));
    }

    pub fn remove_class(&mut self, class_id: &str) {
        let _ = store::remove_class_cascade(&self.db_path, class_id);
    }
}

/// Result of one PDF import run: an optional warning for the panel's inline
/// line (for example when the optional schedule web lookup fails).
struct ImportRun {
    warning: Option<String>,
}

fn run_import(
    db_path: &Path,
    api_key: &str,
    model: &str,
    saved_school: &str,
    pdf_path: &Path,
) -> Result<ImportRun, String> {
    let text = extract::extract_pdf_text(pdf_path)?;
    let fingerprint = extract::text_fingerprint(&text);
    let today = Local::now().date_naive();
    let extraction = groq::extract_syllabus(api_key, model, &text, today, saved_school)?;
    let school = extraction.school_name.trim();
    let term = extraction.term.trim();
    let cached = store::get_cached_semester_end(db_path, school, term);
    let mut warning = None;
    let web = if needs_web_lookup(
        school,
        term,
        extraction.final_date.as_deref(),
        &extraction.meeting_schedule,
        cached.as_deref(),
    ) {
        // Keep the syllabus data if the optional web lookup fails, but tell the
        // user in the inline line so they can re-import to retry.
        match groq::lookup_school_schedule(
            api_key,
            school,
            term,
            &extraction.course_title,
            &extraction.meeting_schedule,
            today,
        ) {
            Ok(w) => Some(w),
            Err(_) => {
                warning = Some(
                    "Imported, but the university schedule lookup failed. Re-import to retry."
                        .to_string(),
                );
                None
            }
        }
    } else {
        None
    };
    store::import_syllabus_with_hash(
        db_path,
        &extraction,
        web.as_ref(),
        cached.as_deref(),
        Some(&fingerprint),
    )?;
    Ok(ImportRun { warning })
}

#[cfg(windows)]
fn pick_pdf_file() -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let ps = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = 'Select Syllabus PDF'; $d.Filter = 'PDF Syllabus (*.pdf)|*.pdf'; $d.CheckFileExists = $true; $d.Multiselect = $false; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
    let out = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if picked.is_empty() {
        None
    } else {
        Some(PathBuf::from(picked))
    }
}

#[cfg(not(windows))]
fn pick_pdf_file() -> Option<PathBuf> {
    None
}

pub fn wire_callbacks(
    ui: &MainWindow,
    ctrl: &Rc<RefCell<ClassesController>>,
    cfg: &Arc<Mutex<AppConfig>>,
) {
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        ui.on_classes_refresh(move || {
            if let Some(u) = w.upgrade() {
                c.borrow().apply_to_ui(&u);
            }
        });
    }
    {
        let (w, c) = (ui.as_weak(), ctrl.clone());
        ui.on_classes_remove_class(move |class_id| {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().remove_class(class_id.as_str());
                c.borrow().apply_to_ui(&u);
                u.invoke_tasks_refresh();
                u.invoke_cal_select_date(u.get_cal_selected_date());
            }
        });
    }
    {
        let (w, c, cfg) = (ui.as_weak(), ctrl.clone(), cfg.clone());
        ui.on_classes_add_syllabus(move || {
            let Some(u) = w.upgrade() else { return; };
            if u.get_classes_busy() {
                return;
            }
            let (api_key, model, saved_school) = {
                let g = cfg.lock().unwrap();
                let model = if g.assistant.groq_model.trim().is_empty() {
                    DEFAULT_GROQ_MODEL.to_string()
                } else {
                    g.assistant.groq_model.trim().to_string()
                };
                (
                    g.assistant.groq_api_key.trim().to_string(),
                    model,
                    g.classes.school_name.trim().to_string(),
                )
            };
            u.set_classes_error(SharedString::from(""));
            if api_key.is_empty() {
                u.set_classes_error(SharedString::from(
                    "Add your Groq API key in Settings > Connections to import syllabi.",
                ));
                return;
            }
            let db_path = c.borrow().db_path().to_path_buf();
            let w2 = w.clone();
            u.set_classes_busy(true);
            std::thread::spawn(move || {
                // None means the file picker was cancelled: no error, no refresh.
                // The panic guard guarantees the busy state is always released.
                let result: Result<Option<ImportRun>, String> = catch_unwind(AssertUnwindSafe(|| {
                    match pick_pdf_file() {
                        None => Ok(None),
                        Some(path) => run_import(&db_path, &api_key, &model, &saved_school, &path).map(Some),
                    }
                }))
                .unwrap_or_else(|_| Err("Could not read this syllabus. Please try again.".to_string()));
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = w2.upgrade() {
                        u.set_classes_busy(false);
                        match result {
                            Ok(None) => {}
                            Ok(Some(run)) => {
                                u.set_classes_error(SharedString::from(run.warning.unwrap_or_default()));
                                u.invoke_classes_refresh();
                                u.invoke_tasks_refresh();
                                u.invoke_cal_select_date(u.get_cal_selected_date());
                            }
                            Err(msg) => {
                                u.set_classes_error(SharedString::from(msg));
                            }
                        }
                    }
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classes::groq::{ExtractedEvent, SyllabusExtraction};
    use chrono::Duration as ChronoDuration;
    use rusqlite::{params, Connection};

    fn temp_db(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "miffy_classes_mod_{}_{}_{}.db",
            name,
            std::process::id(),
            Local::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn scalar(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn web_lookup_trigger_conditions() {
        // School and term are required.
        assert!(!needs_web_lookup("", "Spring 2027", None, "MWF 10:00 AM", None));
        assert!(!needs_web_lookup("Temple University", "", None, "MWF 10:00 AM", None));
        // (a) No cached semester end -> needed even when the syllabus has a final date.
        assert!(needs_web_lookup("Temple University", "Spring 2027", Some("2027-05-10"), "", None));
        // Cached + final date present -> no lookup, even with a meeting schedule.
        assert!(!needs_web_lookup("Temple University", "Spring 2027", Some("2027-05-10"), "MWF 10:00 AM", Some("2027-05-03")));
        // (b) Cached, but final date missing and a meeting schedule exists -> needed.
        assert!(needs_web_lookup("Temple University", "Spring 2027", None, "MWF 10:00 AM", Some("2027-05-03")));
        // Cached, final missing, no meeting schedule -> not needed.
        assert!(!needs_web_lookup("Temple University", "Spring 2027", None, "", Some("2027-05-03")));
    }

    #[test]
    fn startup_cleanup_expires_classes_and_keeps_manual_items() {
        let db = temp_db("startup");
        store::ensure_schema(&db).unwrap();
        let today = Local::now().date_naive();
        let expired_final = (today - ChronoDuration::days(20)).format("%Y-%m-%d").to_string();
        let live_final = (today + ChronoDuration::days(30)).format("%Y-%m-%d").to_string();

        let make = |title: &str, final_date: &str| SyllabusExtraction {
            course_title: title.to_string(),
            school_name: "Temple University".to_string(),
            term: "Spring 2027".to_string(),
            meeting_schedule: String::new(),
            events: vec![ExtractedEvent {
                title: "Final Exam".to_string(),
                category: "exam".to_string(),
                date: final_date.to_string(),
                time: None,
                is_final: true,
                notes: String::new(),
            }],
            final_date: Some(final_date.to_string()),
        };
        let old = store::import_syllabus(&db, &make("Old Class", &expired_final), None, None).unwrap();
        let live = store::import_syllabus(&db, &make("Live Class", &live_final), None, None).unwrap();
        {
            let conn = Connection::open(&db).unwrap();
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

        // Simulates app startup: the controller constructor runs the cleanup.
        let ctrl = ClassesController::new(db.clone());
        {
            let conn = Connection::open(&db).unwrap();
            assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM classes"), 1);
            let remaining: String = conn.query_row("SELECT course_title FROM classes", [], |r| r.get(0)).unwrap();
            assert_eq!(remaining, "Live Class");
            assert_eq!(scalar(&conn, &format!("SELECT COUNT(*) FROM calendar_events WHERE source_class_id = '{}'", old.class_id)), 0);
            assert_eq!(scalar(&conn, &format!("SELECT COUNT(*) FROM tasks WHERE source_class_id = '{}'", old.class_id)), 0);
            assert_eq!(scalar(&conn, &format!("SELECT COUNT(*) FROM calendar_events WHERE source_class_id = '{}'", live.class_id)), 1);
            assert_eq!(scalar(&conn, &format!("SELECT COUNT(*) FROM tasks WHERE source_class_id = '{}'", live.class_id)), 1);
            // Manual rows are intact.
            assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM calendar_events WHERE title = 'Dentist'"), 1);
            assert_eq!(scalar(&conn, "SELECT COUNT(*) FROM tasks WHERE title = 'Buy milk'"), 1);
            // A second cleanup pass has nothing left to remove.
            let leftover: Option<i64> = conn
                .query_row("SELECT COUNT(*) FROM classes WHERE class_id = ?1", params![old.class_id], |r| r.get(0))
                .ok();
            assert_eq!(leftover, Some(0));
        }
        assert_eq!(ctrl.db_path(), db.as_path());
        // Daily cleanup is idempotent once expired classes are gone.
        assert!(store::cleanup_expired(&db, today).unwrap().is_empty());
        let _ = std::fs::remove_file(&db);
    }
}
