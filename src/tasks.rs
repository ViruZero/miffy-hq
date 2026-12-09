use crate::{ExamCardItem, MainWindow, TaskCardItem};
use chrono::{Duration as ChronoDuration, Local, NaiveDate};
use rusqlite::{params, Connection};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Debug)]
struct DbTask {
    id: i64,
    title: String,
    list_name: String,
    due_ymd: String,
    is_exam: bool,
    completed: bool,
}

pub struct TasksController {
    db_path: PathBuf,
    active_filter: String, // "all", "my_day", "next7", or list name ("School", "Personal", "Projects", "Exams")
}

impl TasksController {
    pub fn new(db_path: PathBuf) -> Self {
        let _ = init_tasks_table(&db_path);
        Self { db_path, active_filter: "all".to_string() }
    }

    pub fn set_filter(&mut self, f: &str) { self.active_filter = f.to_string(); }

    pub fn add_task(&mut self, title: &str, bucket: &str, list_hint: &str) {
        let clean = title.trim();
        if clean.is_empty() { return; }
        let today = Local::now().date_naive();
        let due = match bucket {
            "today" => today,
            "tomorrow" => today + ChronoDuration::days(1),
            _ => today + ChronoDuration::days(3),
        };
        let list_name = match list_hint {
            "School" | "Personal" | "Projects" | "Exams" => list_hint,
            _ => match self.active_filter.as_str() {
                "School" | "Personal" | "Projects" | "Exams" => self.active_filter.as_str(),
                _ => "Personal",
            },
        };
        let is_exam = list_name == "Exams" || looks_like_exam(clean);
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute(
                "INSERT INTO tasks (title, list_name, due_ymd, is_exam, completed) VALUES (?1, ?2, ?3, ?4, 0)",
                params![clean, list_name, due.format("%Y-%m-%d").to_string(), if is_exam { 1 } else { 0 }],
            );
        }
    }

    pub fn add_exam(&mut self, title: &str, date_ymd: &str, course: &str) {
        let clean = title.trim();
        if clean.is_empty() { return; }
        let today = Local::now().date_naive();
        let due = NaiveDate::parse_from_str(date_ymd.trim(), "%Y-%m-%d")
            .unwrap_or_else(|_| today + ChronoDuration::days(7));
        let tag = if course.trim().is_empty() { "School" } else { course.trim() };
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute(
                "INSERT INTO tasks (title, list_name, due_ymd, is_exam, completed) VALUES (?1, ?2, ?3, 1, 0)",
                params![clean, tag, due.format("%Y-%m-%d").to_string()],
            );
        }
    }

    pub fn toggle_task(&mut self, id: i64) {
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute("UPDATE tasks SET completed = CASE WHEN completed = 0 THEN 1 ELSE 0 END WHERE id = ?1", params![id]);
        }
    }

    pub fn delete_task(&mut self, id: i64) {
        if id <= 0 { return; }
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute("DELETE FROM tasks WHERE id = ?1", params![id]);
        }
    }

    pub fn apply_to_ui(&self, ui: &MainWindow) {
        let today = Local::now().date_naive();
        let tomorrow = today + ChronoDuration::days(1);
        let next7 = today + ChronoDuration::days(7);

        let all = load_tasks(&self.db_path);
        let mut my_day_cnt = 0i32;
        let mut next7_cnt = 0i32;
        let mut all_open_cnt = 0i32;
        let mut school_cnt = 0i32;
        let mut personal_cnt = 0i32;
        let mut projects_cnt = 0i32;
        let mut exams_cnt = 0i32;

        for t in &all {
            if t.completed { continue; }
            all_open_cnt += 1;
            if let Ok(d) = NaiveDate::parse_from_str(&t.due_ymd, "%Y-%m-%d") {
                if d <= today { my_day_cnt += 1; }
                if d <= next7 { next7_cnt += 1; }
            }
            if t.is_exam || t.list_name == "Exams" { exams_cnt += 1; }
            match t.list_name.as_str() {
                "School" => school_cnt += 1,
                "Projects" => projects_cnt += 1,
                "Personal" => personal_cnt += 1,
                _ => {}
            }
        }

        ui.set_tasks_filter(SharedString::from(self.active_filter.clone()));
        ui.set_tasks_my_day_count(my_day_cnt);
        ui.set_tasks_next7_count(next7_cnt);
        ui.set_tasks_all_count(all_open_cnt);
        ui.set_tasks_school_count(school_cnt);
        ui.set_tasks_personal_count(personal_cnt);
        ui.set_tasks_projects_count(projects_cnt);
        ui.set_tasks_exams_count(exams_cnt);

        let mut col_today = Vec::new();
        let mut col_tomorrow = Vec::new();
        let mut col_upcoming = Vec::new();

        for t in &all {
            let due = NaiveDate::parse_from_str(&t.due_ymd, "%Y-%m-%d").unwrap_or(today);
            let keep = match self.active_filter.as_str() {
                "all" => true,
                "my_day" => due <= today,
                "next7" => due <= next7,
                "Exams" => t.is_exam || t.list_name == "Exams",
                other => t.list_name.eq_ignore_ascii_case(other),
            };
            if !keep { continue; }

            let card = TaskCardItem {
                id: t.id as i32,
                title: t.title.clone().into(),
                list_name: t.list_name.clone().into(),
                due_label: due.format("%b %d").to_string().into(),
                is_exam: t.is_exam,
                completed: t.completed,
            };

            if due <= today {
                col_today.push(card);
            } else if due == tomorrow {
                col_tomorrow.push(card);
            } else {
                col_upcoming.push(card);
            }
        }

        ui.set_tasks_today(ModelRc::from(Rc::new(VecModel::from(col_today))));
        ui.set_tasks_tomorrow(ModelRc::from(Rc::new(VecModel::from(col_tomorrow))));
        ui.set_tasks_upcoming(ModelRc::from(Rc::new(VecModel::from(col_upcoming))));

        // Build Upcoming Exams Radar (manual exams + Canvas/Calendar Exams)
        let mut radar: Vec<(i64, ExamCardItem)> = Vec::new();
        for t in &all {
            if t.completed || !(t.is_exam || t.list_name == "Exams") { continue; }
            if let Ok(d) = NaiveDate::parse_from_str(&t.due_ymd, "%Y-%m-%d") {
                let diff = (d - today).num_days();
                if diff >= -1 {
                    radar.push((diff, make_exam_card(t.id as i32, &t.title, &t.list_name, d, diff, true)));
                }
            }
        }
        for (title, ymd, cat) in load_calendar_exams(&self.db_path) {
            if let Ok(d) = NaiveDate::parse_from_str(&ymd, "%Y-%m-%d") {
                let diff = (d - today).num_days();
                if diff >= 0 && diff <= 45 {
                    let already = radar.iter().any(|(_, e)| e.title.as_str().eq_ignore_ascii_case(&title) && e.date_label.as_str() == d.format("%b %d").to_string());
                    if !already {
                        radar.push((diff, make_exam_card(-1, &title, &cat, d, diff, false)));
                    }
                }
            }
        }
        radar.sort_by_key(|(diff, _)| *diff);
        let exam_items: Vec<ExamCardItem> = radar.into_iter().map(|(_, item)| item).collect();
        ui.set_exam_radar(ModelRc::from(Rc::new(VecModel::from(exam_items))));
    }
}

pub fn wire_callbacks(ui: &MainWindow, ctrl: &Rc<RefCell<TasksController>>) {
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_tasks_set_filter(move |f| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.set_filter(f.as_str()); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_tasks_add(move |t, b, l| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.add_task(t.as_str(), b.as_str(), l.as_str()); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_tasks_add_exam(move |t, d, crs| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.add_exam(t.as_str(), d.as_str(), crs.as_str()); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_tasks_toggle(move |id| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.toggle_task(id as i64); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_tasks_delete(move |id| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.delete_task(id as i64); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_tasks_refresh(move || { if let Some(u) = w.upgrade() { c.borrow().apply_to_ui(&u); } }); }
}

fn make_exam_card(id: i32, title: &str, course: &str, d: NaiveDate, diff: i64, can_delete: bool) -> ExamCardItem {
    let countdown = if diff < 0 { "PAST".to_string() }
        else if diff == 0 { "TODAY".to_string() }
        else if diff == 1 { "TOMORROW".to_string() }
        else { format!("{}d left", diff) };
    ExamCardItem {
        id, title: title.into(), course: course.into(),
        date_label: d.format("%b %d").to_string().into(),
        countdown: countdown.into(),
        is_urgent: diff <= 7,
        can_delete,
    }
}

fn looks_like_exam(title: &str) -> bool {
    let low = title.to_lowercase();
    ["exam", "midterm", "final", "quiz", "test"].iter().any(|k| low.contains(k))
}

fn init_tasks_table(db_path: &Path) -> rusqlite::Result<()> {
    Connection::open(db_path)?.execute_batch(
        "CREATE TABLE IF NOT EXISTS tasks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            title TEXT NOT NULL,
            list_name TEXT NOT NULL DEFAULT 'Personal',
            due_ymd TEXT NOT NULL,
            is_exam INTEGER NOT NULL DEFAULT 0,
            completed INTEGER NOT NULL DEFAULT 0
        );",
    )
}

fn load_tasks(db_path: &Path) -> Vec<DbTask> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut st) = conn.prepare("SELECT id, title, list_name, due_ymd, is_exam, completed FROM tasks ORDER BY completed ASC, due_ymd ASC, id DESC") else { return Vec::new(); };
    st.query_map([], |r| Ok(DbTask {
        id: r.get(0)?, title: r.get(1)?, list_name: r.get(2)?, due_ymd: r.get(3)?,
        is_exam: r.get::<_, i64>(4)? != 0, completed: r.get::<_, i64>(5)? != 0,
    })).map(|rows| rows.flatten().collect()).unwrap_or_default()
}

fn load_calendar_exams(db_path: &Path) -> Vec<(String, String, String)> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut st) = conn.prepare(
        "SELECT title, date_ymd, category FROM calendar_events
         WHERE category = 'Exams' OR lower(title) LIKE '%exam%' OR lower(title) LIKE '%midterm%' OR lower(title) LIKE '%final%' OR lower(title) LIKE '%quiz%'
         ORDER BY date_ymd ASC"
    ) else { return Vec::new(); };
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map(|rows| rows.flatten().collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_exam_keyword_and_countdown() {
        assert!(looks_like_exam("Thermodynamics Midterm 2"));
        assert!(!looks_like_exam("Buy groceries"));
        let d = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let card = make_exam_card(1, "Final Exam", "Thermo", d, 5, true);
        assert_eq!(card.countdown.as_str(), "5d left");
        assert!(card.is_urgent);
    }
}
