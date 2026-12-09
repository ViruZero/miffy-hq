use crate::calendar_sync;
use crate::holidays;
use crate::{CalDayCell, CalEventItem, CalFeedItem, MainWindow};
use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate};
use rusqlite::{params, Connection};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Debug)]
struct DbEvent {
    id: i64,
    title: String,
    date_ymd: String,
    start_time: String,
    category: String,
    is_local: bool,
}

#[derive(Clone, Debug)]
struct DbFeed {
    id: i64,
    provider: String,
    label: String,
    url: String,
    last_synced: String,
}

pub struct CalendarController {
    db_path: PathBuf,
    view_year: i32,
    view_month: u32,
    selected_date: NaiveDate,
    category_filter: String,
    theme_idx: usize,
    sync_status: String,
}

const CAL_THEMES: &[&str] = &["Warm Cream", "Classic White", "Matcha", "Soft Rose", "Midnight"];

impl CalendarController {
    pub fn new(db_path: PathBuf) -> Self {
        let _ = init_calendar_tables(&db_path);
        let today = Local::now().date_naive();
        Self {
            db_path,
            view_year: today.year(),
            view_month: today.month(),
            selected_date: today,
            category_filter: "All".to_string(),
            theme_idx: 0,
            sync_status: "Double-click any date to add an event".to_string(),
        }
    }

    pub fn shift_month(&mut self, delta: i32) {
        let total = self.view_year * 12 + (self.view_month as i32 - 1) + delta;
        self.view_year = total.div_euclid(12);
        self.view_month = (total.rem_euclid(12) + 1) as u32;
    }

    pub fn jump_today(&mut self) {
        let today = Local::now().date_naive();
        self.view_year = today.year();
        self.view_month = today.month();
        self.selected_date = today;
    }

    pub fn select_date(&mut self, ymd: &str) {
        if let Ok(d) = NaiveDate::parse_from_str(ymd, "%Y-%m-%d") {
            self.selected_date = d;
            self.view_year = d.year();
            self.view_month = d.month();
        }
    }

    pub fn set_category_filter(&mut self, cat: &str) { self.category_filter = cat.to_string(); }
    pub fn cycle_theme(&mut self) { self.theme_idx = (self.theme_idx + 1) % CAL_THEMES.len(); }

    pub fn add_local_event(&mut self, title: &str, date_ymd: &str, start_time: &str, category: &str) {
        let clean_title = title.trim();
        if clean_title.is_empty() { return; }
        let d = NaiveDate::parse_from_str(date_ymd.trim(), "%Y-%m-%d").unwrap_or(self.selected_date);
        let time = if start_time.trim().is_empty() { "All Day" } else { start_time.trim() };
        let cat = if category.trim().is_empty() { "Personal" } else { category.trim() };
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute(
                "INSERT INTO calendar_events (uid, title, date_ymd, start_time, category, source_feed_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
                params![format!("local_{}", Local::now().timestamp_nanos_opt().unwrap_or(0)), clean_title, d.format("%Y-%m-%d").to_string(), time, cat],
            );
        }
        self.selected_date = d;
    }

    pub fn delete_event(&mut self, event_id: i64) {
        if event_id <= 0 { return; }
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute("DELETE FROM calendar_events WHERE id = ?1", params![event_id]);
        }
    }

    pub fn add_feed(&mut self, provider: &str, label: &str, raw_url: &str) -> Result<i64, String> {
        let url = calendar_sync::normalize_feed_url(raw_url)?;
        let clean_label = if label.trim().is_empty() { provider.trim() } else { label.trim() };
        let conn = Connection::open(&self.db_path).map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO calendar_feeds (provider, label, url, last_synced) VALUES (?1, ?2, ?3, 'Syncing...')",
            params![provider.trim(), clean_label, url],
        ).map_err(|e| e.to_string())?;
        Ok(conn.last_insert_rowid())
    }

    pub fn delete_feed(&mut self, feed_id: i64) {
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute("DELETE FROM calendar_events WHERE source_feed_id = ?1", params![feed_id]);
            let _ = conn.execute("DELETE FROM calendar_feeds WHERE id = ?1", params![feed_id]);
        }
    }

    pub fn set_sync_status(&mut self, msg: String) { self.sync_status = msg; }

    pub fn apply_to_ui(&self, ui: &MainWindow) {
        let first = NaiveDate::from_ymd_opt(self.view_year, self.view_month, 1).unwrap();
        ui.set_cal_month_title(SharedString::from(first.format("%B %Y").to_string()));
        ui.set_cal_selected_date(SharedString::from(self.selected_date.format("%Y-%m-%d").to_string()));
        ui.set_cal_selected_label(SharedString::from(self.selected_date.format("%a, %b %d").to_string()));
        ui.set_cal_category_filter(SharedString::from(self.category_filter.clone()));
        ui.set_cal_theme_idx(self.theme_idx as i32);
        ui.set_cal_theme_name(SharedString::from(CAL_THEMES[self.theme_idx]));
        ui.set_cal_sync_status(SharedString::from(self.sync_status.clone()));

        let mut all_events = load_all_events(&self.db_path);
        // Inject US Holidays for surrounding years so Dec/Jan grid edges always display holidays
        for yr in [self.view_year - 1, self.view_year, self.view_year + 1] {
            for h in holidays::us_holidays_for_year(yr) {
                all_events.push(DbEvent {
                    id: -1,
                    title: h.title,
                    date_ymd: h.date_ymd,
                    start_time: "Holiday".to_string(),
                    category: "Holidays".to_string(),
                    is_local: false,
                });
            }
        }

        let filtered: Vec<&DbEvent> = all_events.iter()
            .filter(|e| self.category_filter == "All" || e.category.eq_ignore_ascii_case(&self.category_filter))
            .collect();

        let mut by_day: HashMap<&str, Vec<&DbEvent>> = HashMap::new();
        for ev in &filtered {
            by_day.entry(ev.date_ymd.as_str()).or_default().push(ev);
        }

        let today = Local::now().date_naive();
        let today_key = today.format("%Y-%m-%d").to_string();
        let today_cnt = by_day.get(today_key.as_str()).map(|v| v.len()).unwrap_or(0);
        ui.set_cal_today_count(today_cnt as i32);
        let lead = first.weekday().num_days_from_sunday() as i64;
        let grid_start = first - ChronoDuration::days(lead);

        let mut cells = Vec::with_capacity(42);
        for i in 0..42 {
            let d = grid_start + ChronoDuration::days(i);
            let key = d.format("%Y-%m-%d").to_string();
            let evs = by_day.get(key.as_str());
            let slot = |idx: usize| -> (SharedString, Color) {
                if let Some(ev) = evs.and_then(|v| v.get(idx)) {
                    (SharedString::from(ev.title.clone()), category_color(&ev.category))
                } else {
                    (SharedString::new(), Color::from_argb_u8(0, 0, 0, 0))
                }
            };
            let (e1, c1) = slot(0);
            let (e2, c2) = slot(1);
            let (e3, c3) = slot(2);
            let total = evs.map(|v| v.len()).unwrap_or(0);
            let more = if total > 3 { format!("+{} more", total - 3) } else { String::new() };

            cells.push(CalDayCell {
                date_ymd: key.into(), day_num: d.day().to_string().into(),
                in_month: d.month() == self.view_month, is_today: d == today,
                is_selected: d == self.selected_date, has_events: total > 0,
                ev1_title: e1, ev1_color: c1, ev2_title: e2, ev2_color: c2,
                ev3_title: e3, ev3_color: c3, more_text: more.into(),
            });
        }
        ui.set_cal_days(ModelRc::from(Rc::new(VecModel::from(cells))));

        let sel_key = self.selected_date.format("%Y-%m-%d").to_string();
        let yest_key = (self.selected_date - ChronoDuration::days(1)).format("%Y-%m-%d").to_string();

        let map_ev = |ev: &&DbEvent| CalEventItem {
            id: ev.id as i32, title: ev.title.clone().into(), date_ymd: ev.date_ymd.clone().into(),
            start_time: ev.start_time.clone().into(), category: ev.category.clone().into(),
            chip_color: category_color(&ev.category), is_local: ev.is_local,
        };

        let sel_list: Vec<CalEventItem> = by_day.get(sel_key.as_str()).map(|v| v.iter().map(map_ev).collect()).unwrap_or_default();
        let yest_list: Vec<CalEventItem> = by_day.get(yest_key.as_str()).map(|v| v.iter().map(map_ev).collect()).unwrap_or_default();
        ui.set_cal_selected_events(ModelRc::from(Rc::new(VecModel::from(sel_list))));
        ui.set_cal_yesterday_events(ModelRc::from(Rc::new(VecModel::from(yest_list))));

        let feeds: Vec<CalFeedItem> = load_feeds(&self.db_path).into_iter().map(|f| CalFeedItem {
            id: f.id as i32, provider: f.provider.into(), label: f.label.into(),
            url: f.url.into(), last_synced: f.last_synced.into(),
        }).collect();
        ui.set_cal_feeds(ModelRc::from(Rc::new(VecModel::from(feeds))));
    }
}

pub fn wire_callbacks(
    ui: &MainWindow,
    ctrl: &Rc<RefCell<CalendarController>>,
    tasks_refresh: Rc<dyn Fn(&MainWindow)>,
    db_path: PathBuf,
) {
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_shift_month(move |d| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.shift_month(d); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_jump_today(move || { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.jump_today(); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_select_date(move |ymd| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.select_date(ymd.as_str()); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_set_filter(move |f| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.set_category_filter(f.as_str()); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_cycle_theme(move || { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.cycle_theme(); g.apply_to_ui(&u); } }); }
    {
        let (w, c, tr) = (ui.as_weak(), ctrl.clone(), tasks_refresh.clone());
        ui.on_cal_add_event(move |t, d, tm, cat| {
            if let Some(u) = w.upgrade() {
                let mut g = c.borrow_mut();
                g.add_local_event(t.as_str(), d.as_str(), tm.as_str(), cat.as_str());
                g.apply_to_ui(&u);
                tr(&u);
            }
        });
    }
    {
        let (w, c, tr) = (ui.as_weak(), ctrl.clone(), tasks_refresh.clone());
        ui.on_cal_delete_event(move |id| {
            if let Some(u) = w.upgrade() {
                let mut g = c.borrow_mut();
                g.delete_event(id as i64);
                g.apply_to_ui(&u);
                tr(&u);
            }
        });
    }
    {
        let (w, c, db) = (ui.as_weak(), ctrl.clone(), db_path.clone());
        ui.on_cal_add_feed(move |prov, lbl, url| {
            let Some(u) = w.upgrade() else { return; };
            match c.borrow_mut().add_feed(prov.as_str(), lbl.as_str(), url.as_str()) {
                Ok(_) => {
                    c.borrow_mut().set_sync_status("Syncing feeds...".to_string());
                    c.borrow().apply_to_ui(&u);
                    spawn_sync_all_feeds(w.clone(), c.clone(), db.clone());
                }
                Err(err) => { c.borrow_mut().set_sync_status(err); c.borrow().apply_to_ui(&u); }
            }
        });
    }
    {
        let (w, c, tr) = (ui.as_weak(), ctrl.clone(), tasks_refresh);
        ui.on_cal_delete_feed(move |id| {
            if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.delete_feed(id as i64); g.apply_to_ui(&u); tr(&u); }
        });
    }
    {
        let (w, c, db) = (ui.as_weak(), ctrl.clone(), db_path);
        ui.on_cal_sync_now(move || {
            if let Some(u) = w.upgrade() {
                c.borrow_mut().set_sync_status("Syncing all calendar feeds...".to_string());
                c.borrow().apply_to_ui(&u);
                spawn_sync_all_feeds(w.clone(), c.clone(), db.clone());
            }
        });
    }
}

pub fn spawn_sync_all_feeds(ui_weak: slint::Weak<MainWindow>, ctrl: Rc<RefCell<CalendarController>>, db_path: PathBuf) {
    let feeds = load_feeds(&db_path);
    if feeds.is_empty() {
        if let Some(u) = ui_weak.upgrade() {
            ctrl.borrow_mut().set_sync_status("No feeds added yet — click Providers & Canvas".to_string());
            ctrl.borrow().apply_to_ui(&u);
        }
        return;
    }
    let _ = ctrl;
    std::thread::spawn(move || {
        let mut total_events = 0usize;
        let mut errors = 0usize;
        for f in feeds {
            match calendar_sync::fetch_ics_text(&f.url) {
                Ok(raw) => {
                    let def_cat = match f.provider.as_str() { "Canvas LMS" => "Canvas", "Outlook / M365" => "Work", _ => "Personal" };
                    let parsed = calendar_sync::parse_ics(&raw, &f.provider, def_cat);
                    total_events += parsed.len();
                    let _ = replace_feed_events(&db_path, f.id, &parsed, &Local::now().format("%I:%M %p").to_string());
                }
                Err(_) => { errors += 1; let _ = mark_feed_status(&db_path, f.id, "Sync failed"); }
            }
        }
        let msg = if errors == 0 {
            format!("Synced {} event(s) at {}", total_events, Local::now().format("%I:%M %p"))
        } else {
            format!("Synced {} event(s) ({} feed failed)", total_events, errors)
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(u) = ui_weak.upgrade() {
                u.set_cal_sync_status(SharedString::from(msg));
                u.invoke_cal_select_date(u.get_cal_selected_date());
                u.invoke_tasks_refresh();
            }
        });
    });
}

fn category_color(cat: &str) -> Color {
    match cat {
        "Exams" => Color::from_rgb_u8(220, 68, 83),
        "Canvas" => Color::from_rgb_u8(139, 92, 246),
        "Classes" => Color::from_rgb_u8(59, 130, 246),
        "Work" => Color::from_rgb_u8(232, 155, 76),
        "Holidays" => Color::from_rgb_u8(217, 119, 6),
        _ => Color::from_rgb_u8(78, 168, 126),
    }
}

fn init_calendar_tables(db_path: &Path) -> rusqlite::Result<()> {
    Connection::open(db_path)?.execute_batch(
        "CREATE TABLE IF NOT EXISTS calendar_feeds (
            id INTEGER PRIMARY KEY AUTOINCREMENT, provider TEXT NOT NULL, label TEXT NOT NULL,
            url TEXT NOT NULL, last_synced TEXT NOT NULL DEFAULT 'Never'
        );
        CREATE TABLE IF NOT EXISTS calendar_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT, uid TEXT NOT NULL, title TEXT NOT NULL,
            date_ymd TEXT NOT NULL, start_time TEXT NOT NULL, category TEXT NOT NULL, source_feed_id INTEGER
        );",
    )
}

fn replace_feed_events(db_path: &Path, feed_id: i64, events: &[calendar_sync::ParsedIcsEvent], stamp: &str) -> rusqlite::Result<()> {
    let mut conn = Connection::open(db_path)?;
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM calendar_events WHERE source_feed_id = ?1", params![feed_id])?;
    for ev in events {
        tx.execute(
            "INSERT INTO calendar_events (uid, title, date_ymd, start_time, category, source_feed_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![ev.uid, ev.title, ev.date_ymd, ev.start_time, ev.category, feed_id],
        )?;
    }
    tx.execute("UPDATE calendar_feeds SET last_synced = ?1 WHERE id = ?2", params![stamp, feed_id])?;
    tx.commit()
}

fn mark_feed_status(db_path: &Path, feed_id: i64, status: &str) -> rusqlite::Result<()> {
    Connection::open(db_path)?.execute("UPDATE calendar_feeds SET last_synced = ?1 WHERE id = ?2", params![status, feed_id])?;
    Ok(())
}

fn load_feeds(db_path: &Path) -> Vec<DbFeed> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut st) = conn.prepare("SELECT id, provider, label, url, last_synced FROM calendar_feeds ORDER BY id ASC") else { return Vec::new(); };
    st.query_map([], |r| Ok(DbFeed { id: r.get(0)?, provider: r.get(1)?, label: r.get(2)?, url: r.get(3)?, last_synced: r.get(4)? }))
        .map(|rows| rows.flatten().collect()).unwrap_or_default()
}

fn load_all_events(db_path: &Path) -> Vec<DbEvent> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut st) = conn.prepare("SELECT id, title, date_ymd, start_time, category, source_feed_id FROM calendar_events ORDER BY date_ymd ASC, start_time ASC") else { return Vec::new(); };
    st.query_map([], |r| Ok(DbEvent {
        id: r.get(0)?, title: r.get(1)?, date_ymd: r.get(2)?, start_time: r.get(3)?,
        category: r.get(4)?, is_local: r.get::<_, Option<i64>>(5)?.is_none(),
    })).map(|rows| rows.flatten().collect()).unwrap_or_default()
}


