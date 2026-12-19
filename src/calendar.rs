use crate::calendar_sync;
use crate::holidays;
use crate::{
    CalAllDayItem, CalDayCell, CalFeedItem, CalHourLabel, CalMiniDay, CalTimedEvent, CalWeekDay,
    MainWindow,
};
use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate, Timelike};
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
    end_time: String,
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
    view_mode: i32,
    view_year: i32,
    view_month: u32,
    mini_year: i32,
    mini_month: u32,
    week_start: NaiveDate,
    selected_date: NaiveDate,
    category_filter: String,
    theme_idx: usize,
    sync_status: String,
}

const CAL_THEMES: &[&str] = &["Warm Cream", "Classic White", "Matcha", "Soft Rose", "Midnight"];
const WEEK_START_MINUTES: i32 = 7 * 60;
const WEEK_END_MINUTES: i32 = 23 * 60;

impl CalendarController {
    pub fn new(db_path: PathBuf) -> Self {
        let _ = init_calendar_tables(&db_path);
        let today = Local::now().date_naive();
        Self {
            db_path,
            view_mode: 0,
            view_year: today.year(),
            view_month: today.month(),
            mini_year: today.year(),
            mini_month: today.month(),
            week_start: monday_of(today),
            selected_date: today,
            category_filter: "All".to_string(),
            theme_idx: 0,
            sync_status: "Click any time slot, or a day, to add an event".to_string(),
        }
    }

    pub fn set_view_mode(&mut self, mode: i32) {
        let mode = mode.clamp(0, 1);
        if mode == self.view_mode {
            return;
        }
        if mode == 0 {
            self.week_start = monday_of(self.selected_date);
            self.sync_month_to_week();
        } else {
            self.view_year = self.selected_date.year();
            self.view_month = self.selected_date.month();
        }
        self.view_mode = mode;
        self.sync_mini_to_active();
    }

    fn active_month(&self) -> (i32, u32) {
        if self.view_mode == 0 {
            let anchor = self.week_start + ChronoDuration::days(3);
            (anchor.year(), anchor.month())
        } else {
            (self.view_year, self.view_month)
        }
    }

    fn sync_mini_to_active(&mut self) {
        let (year, month) = self.active_month();
        self.mini_year = year;
        self.mini_month = month;
    }

    pub fn shift_mini_month(&mut self, delta: i32) {
        let total = self.mini_year * 12 + (self.mini_month as i32 - 1) + delta;
        self.mini_year = total.div_euclid(12);
        self.mini_month = (total.rem_euclid(12) + 1) as u32;
    }

    fn sync_month_to_week(&mut self) {
        let anchor = self.week_start + ChronoDuration::days(3);
        self.view_year = anchor.year();
        self.view_month = anchor.month();
    }

    pub fn shift_month(&mut self, delta: i32) {
        if self.view_mode == 0 {
            self.week_start = self.week_start + ChronoDuration::days(7 * delta as i64);
            self.selected_date = self.week_start + ChronoDuration::days(3);
            self.sync_month_to_week();
        } else {
            let total = self.view_year * 12 + (self.view_month as i32 - 1) + delta;
            self.view_year = total.div_euclid(12);
            self.view_month = (total.rem_euclid(12) + 1) as u32;
            if self.selected_date.year() != self.view_year || self.selected_date.month() != self.view_month {
                self.selected_date = NaiveDate::from_ymd_opt(self.view_year, self.view_month, 1)
                    .unwrap_or(self.selected_date);
            }
        }
        self.sync_mini_to_active();
    }

    pub fn jump_today(&mut self) {
        let today = Local::now().date_naive();
        self.view_year = today.year();
        self.view_month = today.month();
        self.mini_year = today.year();
        self.mini_month = today.month();
        self.week_start = monday_of(today);
        self.selected_date = today;
    }

    pub fn select_date(&mut self, ymd: &str) {
        if let Ok(d) = NaiveDate::parse_from_str(ymd, "%Y-%m-%d") {
            self.selected_date = d;
            if self.view_mode == 0 {
                self.week_start = monday_of(d);
                self.sync_month_to_week();
            } else {
                self.view_year = d.year();
                self.view_month = d.month();
            }
            self.mini_year = d.year();
            self.mini_month = d.month();
        }
    }

    pub fn set_category_filter(&mut self, cat: &str) { self.category_filter = cat.to_string(); }
    pub fn cycle_theme(&mut self) { self.theme_idx = (self.theme_idx + 1) % CAL_THEMES.len(); }

    pub fn add_local_event(&mut self, title: &str, date_ymd: &str, start_time: &str, category: &str) {
        let clean_title = title.trim();
        if clean_title.is_empty() { return; }
        let d = NaiveDate::parse_from_str(date_ymd.trim(), "%Y-%m-%d").unwrap_or(self.selected_date);
        let (start, end) = normalized_event_times(start_time);
        let cat = if category.trim().is_empty() { "Personal" } else { category.trim() };
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute(
                "INSERT INTO calendar_events (uid, title, date_ymd, start_time, end_time, category, source_feed_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL)",
                params![
                    format!("local_{}", Local::now().timestamp_nanos_opt().unwrap_or(0)),
                    clean_title,
                    d.format("%Y-%m-%d").to_string(),
                    start,
                    end,
                    cat
                ],
            );
        }
        self.selected_date = d;
    }

    pub fn update_local_event(&mut self, event_id: i64, title: &str, date_ymd: &str, start_time: &str, category: &str) {
        if event_id <= 0 { return; }
        let clean_title = title.trim();
        if clean_title.is_empty() { return; }
        let d = NaiveDate::parse_from_str(date_ymd.trim(), "%Y-%m-%d").unwrap_or(self.selected_date);
        let (start, end) = normalized_event_times(start_time);
        let cat = if category.trim().is_empty() { "Personal" } else { category.trim() };
        if let Ok(conn) = Connection::open(&self.db_path) {
            let _ = conn.execute(
                "UPDATE calendar_events SET title = ?1, date_ymd = ?2, start_time = ?3, end_time = ?4, category = ?5
                 WHERE id = ?6",
                params![clean_title, d.format("%Y-%m-%d").to_string(), start, end, cat, event_id],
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
        let (active_year, active_month) = self.active_month();
        let today = Local::now().date_naive();
        let first = NaiveDate::from_ymd_opt(active_year, active_month, 1).unwrap_or(today);
        ui.set_cal_view_mode(self.view_mode);
        ui.set_cal_month_title(SharedString::from(first.format("%B %Y").to_string()));
        ui.set_cal_selected_date(SharedString::from(self.selected_date.format("%Y-%m-%d").to_string()));
        ui.set_cal_category_filter(SharedString::from(self.category_filter.clone()));
        ui.set_cal_theme_idx(self.theme_idx as i32);
        ui.set_cal_theme_name(SharedString::from(CAL_THEMES[self.theme_idx]));
        ui.set_cal_sync_status(SharedString::from(self.sync_status.clone()));
        let now = Local::now();
        ui.set_cal_current_time_minutes(now.hour() as i32 * 60 + now.minute() as i32);

        let hours: Vec<CalHourLabel> = (0..16).map(|i| {
            let minutes = WEEK_START_MINUTES + i * 60;
            CalHourLabel {
                minutes,
                label: format!("{:02}:00", minutes / 60).into(),
            }
        }).collect();
        ui.set_cal_hours(ModelRc::from(Rc::new(VecModel::from(hours))));

        let mut all_events = load_all_events(&self.db_path);
        // Include the browsed mini month so its holiday dots stay accurate.
        let mut holiday_years = vec![active_year - 1, active_year, active_year + 1, self.mini_year];
        holiday_years.sort_unstable();
        holiday_years.dedup();
        for yr in holiday_years {
            for h in holidays::us_holidays_for_year(yr) {
                all_events.push(DbEvent {
                    id: -1,
                    title: h.title,
                    date_ymd: h.date_ymd,
                    start_time: "Holiday".to_string(),
                    end_time: String::new(),
                    category: "Holidays".to_string(),
                    is_local: false,
                });
            }
        }

        all_events.extend(load_task_exams(&self.db_path));

        let filtered: Vec<&DbEvent> = all_events.iter()
            .filter(|e| self.category_filter == "All" || e.category.eq_ignore_ascii_case(&self.category_filter))
            .collect();

        let mut by_day: HashMap<&str, Vec<&DbEvent>> = HashMap::new();
        for ev in &filtered {
            by_day.entry(ev.date_ymd.as_str()).or_default().push(ev);
        }

        let today_key = today.format("%Y-%m-%d").to_string();
        let today_cnt = by_day.get(today_key.as_str()).map(|v| v.len()).unwrap_or(0);
        ui.set_cal_today_count(today_cnt as i32);

        // Mini calendar rail: its own browsable month, Monday-first like the
        // week grid. Event dots use the same filtered set as the main views.
        let mini_first = NaiveDate::from_ymd_opt(self.mini_year, self.mini_month, 1).unwrap_or(today);
        ui.set_cal_mini_month_title(SharedString::from(mini_first.format("%B %Y").to_string()));
        // The rail mirrors the grid beside it: Monday-first for Week,
        // Sunday-first for the legacy Month grid.
        let (mini_grid_start, mini_labels): (NaiveDate, [&str; 7]) = if self.view_mode == 0 {
            (monday_of(mini_first), ["M", "T", "W", "T", "F", "S", "S"])
        } else {
            (
                mini_first - ChronoDuration::days(mini_first.weekday().num_days_from_sunday() as i64),
                ["S", "M", "T", "W", "T", "F", "S"],
            )
        };
        let mini_labels: Vec<SharedString> = mini_labels.iter().map(|s| SharedString::from(*s)).collect();
        ui.set_cal_mini_weekdays(ModelRc::from(Rc::new(VecModel::from(mini_labels))));
        let active_week_end = self.week_start + ChronoDuration::days(6);
        let mut mini_cells = Vec::with_capacity(42);
        for i in 0..42 {
            let d = mini_grid_start + ChronoDuration::days(i);
            let key = d.format("%Y-%m-%d").to_string();
            mini_cells.push(CalMiniDay {
                date_ymd: key.clone().into(),
                day_num: d.day().to_string().into(),
                in_month: d.year() == self.mini_year && d.month() == self.mini_month,
                is_today: d == today,
                is_selected: self.view_mode == 1 && d == self.selected_date,
                in_active_week: self.view_mode == 0 && d >= self.week_start && d <= active_week_end,
                has_events: by_day.get(key.as_str()).map(|v| !v.is_empty()).unwrap_or(false),
            });
        }
        ui.set_cal_mini_days(ModelRc::from(Rc::new(VecModel::from(mini_cells))));

        let lead = first.weekday().num_days_from_sunday() as i64;
        let grid_start = first - ChronoDuration::days(lead);
        let mut cells = Vec::with_capacity(42);
        for i in 0..42 {
            let d = grid_start + ChronoDuration::days(i);
            let key = d.format("%Y-%m-%d").to_string();
            let evs = by_day.get(key.as_str());
            let slot = |idx: usize| -> (SharedString, Color, i32, SharedString, SharedString, bool) {
                if let Some(ev) = evs.and_then(|v| v.get(idx)) {
                    let ev_time = parse_time_minutes(&ev.start_time)
                        .map(|start| time_label(start, event_duration(ev)))
                        .unwrap_or_else(|| "All day".to_string());
                    (
                        SharedString::from(ev.title.clone()),
                        category_color(&ev.category),
                        ev.id as i32,
                        SharedString::from(ev_time),
                        SharedString::from(ev.category.clone()),
                        ev.is_local,
                    )
                } else {
                    (
                        SharedString::new(),
                        Color::from_argb_u8(0, 0, 0, 0),
                        -1,
                        SharedString::new(),
                        SharedString::new(),
                        false,
                    )
                }
            };
            let (e1, c1, i1, t1, k1, l1) = slot(0);
            let (e2, c2, i2, t2, k2, l2) = slot(1);
            let (e3, c3, i3, t3, k3, l3) = slot(2);
            let total = evs.map(|v| v.len()).unwrap_or(0);
            let more = if total > 3 { format!("+{} more", total - 3) } else { String::new() };

            cells.push(CalDayCell {
                date_ymd: key.into(),
                day_num: d.day().to_string().into(),
                in_month: d.month() == active_month && d.year() == active_year,
                is_today: d == today,
                is_selected: d == self.selected_date,
                ev1_title: e1, ev1_color: c1, ev1_id: i1, ev1_time: t1, ev1_category: k1, ev1_local: l1,
                ev2_title: e2, ev2_color: c2, ev2_id: i2, ev2_time: t2, ev2_category: k2, ev2_local: l2,
                ev3_title: e3, ev3_color: c3, ev3_id: i3, ev3_time: t3, ev3_category: k3, ev3_local: l3,
                more_text: more.into(),
            });
        }
        ui.set_cal_days(ModelRc::from(Rc::new(VecModel::from(cells))));

        let mut week_days: Vec<CalWeekDay> = Vec::with_capacity(7);
        let mut all_day_items: Vec<CalAllDayItem> = Vec::new();
        let mut timed_items: Vec<CalTimedEvent> = Vec::new();

        for day_index in 0..7 {
            let d = self.week_start + ChronoDuration::days(day_index as i64);
            let key = d.format("%Y-%m-%d").to_string();
            let evs = by_day.get(key.as_str());

            let mut all_day: Vec<&DbEvent> = evs
                .map(|list| {
                    list.iter()
                        .copied()
                        .filter(|ev| {
                            ev.category.eq_ignore_ascii_case("Exams")
                                || parse_time_minutes(&ev.start_time).is_none()
                        })
                        .collect()
                })
                .unwrap_or_default();
            all_day.sort_by(|a, b| {
                category_rank(&a.category)
                    .cmp(&category_rank(&b.category))
                    .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            });
            let all_day_total = all_day.len();
            week_days.push(CalWeekDay {
                date_ymd: key.clone().into(),
                weekday: d.format("%a").to_string().into(),
                day_num: d.day().to_string().into(),
                is_today: d == today,
                all_day_more: if all_day_total > 2 {
                    format!("+{} more", all_day_total - 2).into()
                } else {
                    SharedString::new()
                },
            });
            for (slot, ev) in all_day.iter().take(2).enumerate() {
                all_day_items.push(CalAllDayItem {
                    id: ev.id as i32,
                    day_index,
                    slot: slot as i32,
                    title: ev.title.clone().into(),
                    category: ev.category.clone().into(),
                    color: category_color(&ev.category),
                    is_local: ev.is_local,
                    date_ymd: ev.date_ymd.clone().into(),
                    time_label: parse_time_minutes(&ev.start_time)
                        .map(|start| time_label(start, event_duration(ev)))
                        .unwrap_or_else(|| "All day".to_string())
                        .into(),
                });
            }

            let mut timed: Vec<(i32, i32, &DbEvent)> = Vec::new();
            if let Some(list) = evs {
                for ev in list.iter().copied() {
                    if ev.category.eq_ignore_ascii_case("Exams") {
                        continue;
                    }
                    if let Some(start) = parse_time_minutes(&ev.start_time) {
                        if start >= WEEK_START_MINUTES && start < WEEK_END_MINUTES {
                            let duration = event_duration(ev);
                            timed.push((start, start + duration, ev));
                        }
                    }
                }
            }
            timed.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
            let intervals: Vec<(i32, i32)> = timed.iter().map(|(start, end, _)| (*start, *end)).collect();
            let layout = layout_overlaps(&intervals);
            for (i, (start, end, ev)) in timed.iter().enumerate() {
                let duration = *end - *start;
                timed_items.push(CalTimedEvent {
                    id: ev.id as i32,
                    day_index,
                    start_minutes: *start,
                    duration_minutes: duration,
                    column: layout[i].0,
                    column_count: layout[i].1,
                    title: ev.title.clone().into(),
                    time_label: time_label(*start, duration).into(),
                    category: ev.category.clone().into(),
                    color: category_color(&ev.category),
                    is_local: ev.is_local,
                    date_ymd: ev.date_ymd.clone().into(),
                });
            }
        }
        ui.set_cal_week_days(ModelRc::from(Rc::new(VecModel::from(week_days))));
        ui.set_cal_all_day(ModelRc::from(Rc::new(VecModel::from(all_day_items))));
        ui.set_cal_timed(ModelRc::from(Rc::new(VecModel::from(timed_items))));

        let feeds: Vec<CalFeedItem> = load_feeds(&self.db_path).into_iter().map(|f| CalFeedItem {
            id: f.id as i32,
            provider: f.provider.into(),
            label: f.label.into(),
            url: f.url.into(),
            last_synced: f.last_synced.into(),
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
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_mini_shift_month(move |d| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.shift_mini_month(d); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_jump_today(move || { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.jump_today(); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_select_date(move |ymd| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.select_date(ymd.as_str()); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_set_filter(move |f| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.set_category_filter(f.as_str()); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_cycle_theme(move || { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.cycle_theme(); g.apply_to_ui(&u); } }); }
    { let (w, c) = (ui.as_weak(), ctrl.clone()); ui.on_cal_set_view(move |mode| { if let Some(u) = w.upgrade() { let mut g = c.borrow_mut(); g.set_view_mode(mode); g.apply_to_ui(&u); } }); }
    {
        let w = ui.as_weak();
        ui.on_cal_week_slot_clicked(move |date, y| {
            if let Some(u) = w.upgrade() {
                let hour = (WEEK_START_MINUTES as f32 + y.max(0.0)) / 56.0;
                let hour = (hour.floor() as i32).clamp(7, 22);
                u.set_cal_modal_editing_id(-1);
                u.set_cal_modal_title(SharedString::new());
                u.set_cal_modal_date(date);
                u.set_cal_modal_time(SharedString::from(format!("{hour:02}:00")));
                u.set_cal_modal_category(SharedString::from("Personal"));
                u.set_cal_new_event_open(true);
            }
        });
    }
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
        ui.on_cal_update_event(move |id, t, d, tm, cat| {
            if let Some(u) = w.upgrade() {
                let mut g = c.borrow_mut();
                g.update_local_event(id as i64, t.as_str(), d.as_str(), tm.as_str(), cat.as_str());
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
            ctrl.borrow_mut().set_sync_status("No feeds added yet - click Providers & Canvas".to_string());
            ctrl.borrow().apply_to_ui(&u);
        }
        return;
    }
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
        "Exams" => Color::from_rgb_u8(196, 74, 88),
        "Canvas" => Color::from_rgb_u8(139, 104, 178),
        "Classes" => Color::from_rgb_u8(86, 128, 168),
        "Work" => Color::from_rgb_u8(210, 135, 65),
        "Holidays" => Color::from_rgb_u8(190, 126, 48),
        _ => Color::from_rgb_u8(94, 145, 111),
    }
}

fn category_rank(cat: &str) -> u8 {
    match cat {
        "Holidays" => 0,
        "Exams" => 1,
        "Canvas" => 2,
        "Classes" => 3,
        "Work" => 4,
        "Personal" => 5,
        _ => 6,
    }
}

fn monday_of(d: NaiveDate) -> NaiveDate {
    d - ChronoDuration::days(d.weekday().num_days_from_monday() as i64)
}

fn parse_time_minutes(raw: &str) -> Option<i32> {
    let s = raw.trim();
    if s.is_empty() { return None; }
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
    if !(0..=59).contains(&minute) { return None; }
    if let Some(pm) = meridiem {
        if !(1..=12).contains(&hour) { return None; }
        let h = if hour == 12 { 0 } else { hour };
        return Some((h + if pm { 12 } else { 0 }) * 60 + minute);
    }
    if hour == 24 && minute == 0 { return Some(24 * 60); }
    if !(0..=23).contains(&hour) { return None; }
    Some(hour * 60 + minute)
}

fn parse_time_range(raw: &str) -> (Option<i32>, Option<i32>) {
    let s = raw.trim();
    for sep in [" - ", " – ", "–", "—", " to ", "-"] {
        if let Some((a, b)) = s.split_once(sep) {
            let start = parse_time_minutes(a);
            let end = parse_time_minutes(b);
            if start.is_some() {
                return (start, end);
            }
        }
    }
    (parse_time_minutes(s), None)
}

fn format_minutes(minutes: i32) -> String {
    if minutes >= 24 * 60 {
        "24:00".to_string()
    } else {
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    }
}

fn normalized_event_times(raw: &str) -> (String, String) {
    let raw = raw.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("all day") {
        return ("All Day".to_string(), String::new());
    }
    let (start, end) = parse_time_range(raw);
    match start {
        Some(start) => {
            let duration = end
                .filter(|e| *e > start)
                .map(|e| (e - start).clamp(15, 24 * 60 - start))
                .unwrap_or(60);
            (format_minutes(start), format_minutes((start + duration).min(24 * 60)))
        }
        None => (raw.to_string(), String::new()),
    }
}

fn event_duration(ev: &DbEvent) -> i32 {
    let start = parse_time_minutes(&ev.start_time).unwrap_or(0);
    match parse_time_minutes(&ev.end_time) {
        Some(end) if end > start => (end - start).clamp(15, 24 * 60 - start),
        _ => 60,
    }
}

fn time_label(start: i32, duration: i32) -> String {
    format!("{}–{}", format_minutes(start), format_minutes((start + duration).min(24 * 60)))
}

fn layout_overlaps(intervals: &[(i32, i32)]) -> Vec<(i32, i32)> {
    let mut result = vec![(0, 1); intervals.len()];
    let mut order: Vec<usize> = (0..intervals.len()).collect();
    order.sort_by_key(|&i| (intervals[i].0, -intervals[i].1));

    let mut active_ends: Vec<i32> = Vec::new();
    let mut cluster: Vec<usize> = Vec::new();
    let mut cluster_end = i32::MIN;

    for idx in order {
        let (start, end) = intervals[idx];
        if cluster.is_empty() || start >= cluster_end {
            let count = active_ends.len().max(1) as i32;
            for c in cluster.drain(..) { result[c].1 = count; }
            active_ends.clear();
            cluster_end = end;
        }
        let col = active_ends.iter().position(|e| *e <= start).unwrap_or(active_ends.len());
        if col == active_ends.len() {
            active_ends.push(end);
        } else {
            active_ends[col] = end;
        }
        cluster.push(idx);
        result[idx].0 = col as i32;
        cluster_end = cluster_end.max(end);
    }
    let count = active_ends.len().max(1) as i32;
    for c in cluster { result[c].1 = count; }
    result
}

fn init_calendar_tables(db_path: &Path) -> rusqlite::Result<()> {
    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS calendar_feeds (
            id INTEGER PRIMARY KEY AUTOINCREMENT, provider TEXT NOT NULL, label TEXT NOT NULL,
            url TEXT NOT NULL, last_synced TEXT NOT NULL DEFAULT 'Never'
        );
        CREATE TABLE IF NOT EXISTS calendar_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT, uid TEXT NOT NULL, title TEXT NOT NULL,
            date_ymd TEXT NOT NULL, start_time TEXT NOT NULL, end_time TEXT NOT NULL DEFAULT '',
            category TEXT NOT NULL, source_feed_id INTEGER
        );",
    )?;
    ensure_end_time_column(&conn)?;
    Ok(())
}

fn ensure_end_time_column(conn: &Connection) -> rusqlite::Result<()> {
    let mut has_end_time = false;
    {
        let mut stmt = conn.prepare("PRAGMA table_info(calendar_events)")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == "end_time" {
                has_end_time = true;
                break;
            }
        }
    }
    if !has_end_time {
        conn.execute_batch("ALTER TABLE calendar_events ADD COLUMN end_time TEXT NOT NULL DEFAULT ''")?;
    }
    Ok(())
}

fn replace_feed_events(db_path: &Path, feed_id: i64, events: &[calendar_sync::ParsedIcsEvent], stamp: &str) -> rusqlite::Result<()> {
    let mut conn = Connection::open(db_path)?;
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM calendar_events WHERE source_feed_id = ?1", params![feed_id])?;
    for ev in events {
        tx.execute(
            "INSERT INTO calendar_events (uid, title, date_ymd, start_time, end_time, category, source_feed_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![ev.uid, ev.title, ev.date_ymd, ev.start_time, ev.end_time, ev.category, feed_id],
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

fn load_task_exams(db_path: &Path) -> Vec<DbEvent> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    // Manual exam tasks are mirrored onto the Calendar here. Exam tasks that
    // came from a Classes import already have their own calendar_events row
    // (tagged with source_class_id), so skip them to avoid duplicate entries.
    let has_source_class_column = {
        let mut found = false;
        if let Ok(mut st) = conn.prepare("PRAGMA table_info(tasks)") {
            if let Ok(mut rows) = st.query([]) {
                while let Ok(Some(row)) = rows.next() {
                    if row.get::<_, String>(1).map(|name| name == "source_class_id").unwrap_or(false) {
                        found = true;
                        break;
                    }
                }
            }
        }
        found
    };
    let sql = if has_source_class_column {
        "SELECT id, title, due_ymd FROM tasks WHERE is_exam = 1 AND completed = 0 AND (source_class_id IS NULL OR source_class_id = '')"
    } else {
        "SELECT id, title, due_ymd FROM tasks WHERE is_exam = 1 AND completed = 0"
    };
    let Ok(mut st) = conn.prepare(sql) else { return Vec::new(); };
    st.query_map([], |r| {
        let task_id: i64 = r.get(0)?;
        Ok(DbEvent {
            id: -(task_id + 1_000_000),
            title: r.get(1)?,
            date_ymd: r.get(2)?,
            start_time: "All Day".to_string(),
            end_time: String::new(),
            category: "Exams".to_string(),
            is_local: false,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

fn load_all_events(db_path: &Path) -> Vec<DbEvent> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut st) = conn.prepare(
        "SELECT id, title, date_ymd, start_time, end_time, category, source_feed_id
         FROM calendar_events ORDER BY date_ymd ASC, start_time ASC",
    ) else { return Vec::new(); };
    st.query_map([], |r| Ok(DbEvent {
        id: r.get(0)?,
        title: r.get(1)?,
        date_ymd: r.get(2)?,
        start_time: r.get(3)?,
        end_time: r.get(4)?,
        category: r.get(5)?,
        is_local: r.get::<_, Option<i64>>(6)?.is_none(),
    })).map(|rows| rows.flatten().collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_calendar_times_and_ranges() {
        assert_eq!(parse_time_minutes("09:00"), Some(540));
        assert_eq!(parse_time_minutes("9:00 AM"), Some(540));
        assert_eq!(parse_time_minutes("2:30 PM"), Some(870));
        assert_eq!(parse_time_minutes("12:00 AM"), Some(0));
        assert_eq!(parse_time_minutes("12:00 PM"), Some(720));
        assert_eq!(parse_time_minutes("24:00"), Some(1440));
        assert_eq!(parse_time_minutes("All Day"), None);
        assert_eq!(parse_time_range("9:00 AM - 10:30 AM"), (Some(540), Some(630)));
        assert_eq!(time_label(540, 60), "09:00–10:00");
        assert_eq!(time_label(540, 75), "09:00–10:15");
    }

    #[test]
    fn normalizes_local_event_times() {
        assert_eq!(normalized_event_times("9:00 AM"), ("09:00".to_string(), "10:00".to_string()));
        assert_eq!(normalized_event_times("2:00 PM - 3:30 PM"), ("14:00".to_string(), "15:30".to_string()));
        assert_eq!(normalized_event_times("All Day"), ("All Day".to_string(), String::new()));
        assert_eq!(normalized_event_times(""), ("All Day".to_string(), String::new()));
    }

    #[test]
    fn assigns_side_by_side_columns_for_overlaps() {
        let layout = layout_overlaps(&[(540, 660), (570, 600), (580, 620)]);
        assert_eq!(layout, vec![(0, 3), (1, 3), (2, 3)]);
        let separate = layout_overlaps(&[(540, 600), (600, 660)]);
        assert_eq!(separate, vec![(0, 1), (0, 1)]);
    }

    #[test]
    fn week_starts_on_monday() {
        let saturday = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        assert_eq!(monday_of(saturday), NaiveDate::from_ymd_opt(2026, 12, 7).unwrap());
    }

    #[test]
    fn mini_calendar_browses_independently_and_syncs_with_navigation() {
        let path = std::env::temp_dir()
            .join(format!("miffy_cal_mini_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut cal = CalendarController::new(path.clone());
        let today = Local::now().date_naive();
        assert_eq!((cal.mini_year, cal.mini_month), (today.year(), today.month()));

        // The rail arrows browse alone; the main view keeps its month.
        let main_month = (cal.view_year, cal.view_month);
        let next = if today.month() == 12 { (today.year() + 1, 1) } else { (today.year(), today.month() + 1) };
        cal.shift_mini_month(1);
        assert_eq!((cal.mini_year, cal.mini_month), next);
        assert_eq!((cal.view_year, cal.view_month), main_month);

        // A day click moves the main view and the rail to that date.
        cal.select_date("2026-12-24");
        assert_eq!(cal.selected_date, NaiveDate::from_ymd_opt(2026, 12, 24).unwrap());
        assert_eq!(cal.week_start, NaiveDate::from_ymd_opt(2026, 12, 21).unwrap());
        assert_eq!((cal.mini_year, cal.mini_month), (2026, 12));

        // View switching and the top navigation keep the rail on the active month.
        cal.set_view_mode(1);
        assert_eq!((cal.mini_year, cal.mini_month), (2026, 12));
        cal.shift_month(1);
        assert_eq!((cal.view_year, cal.view_month), (2027, 1));
        assert_eq!((cal.mini_year, cal.mini_month), (2027, 1));

        // Today resets both the main view and the rail.
        cal.jump_today();
        assert_eq!((cal.view_year, cal.view_month), (today.year(), today.month()));
        assert_eq!((cal.mini_year, cal.mini_month), (today.year(), today.month()));
        assert_eq!(cal.selected_date, today);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn class_exam_tasks_are_not_mirrored_twice_into_the_calendar() {
        let path = std::env::temp_dir()
            .join(format!("miffy_cal_class_exam_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        crate::classes::store::ensure_schema(&path).unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            // Manual exam task: has no linked calendar row, so it still mirrors.
            conn.execute(
                "INSERT INTO tasks (title, list_name, due_ymd, is_exam, completed) VALUES ('Manual Midterm', 'School', '2027-03-02', 1, 0)",
                [],
            ).unwrap();
            // Synced class exam: real calendar row plus linked task row.
            conn.execute(
                "INSERT INTO calendar_events (uid, title, date_ymd, start_time, end_time, category, source_feed_id, source_class_id)
                 VALUES ('class_cls_1_0', 'Class Midterm', '2027-03-01', 'All Day', '', 'Exams', NULL, 'cls_1')",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO tasks (title, list_name, due_ymd, is_exam, completed, source_class_id)
                 VALUES ('Class Midterm', 'Mechanics of Solids', '2027-03-01', 1, 0, 'cls_1')",
                [],
            ).unwrap();
        }
        let mirrored = load_task_exams(&path);
        assert_eq!(mirrored.len(), 1, "only the manual exam task may be mirrored");
        assert_eq!(mirrored[0].title, "Manual Midterm");
        let events = load_all_events(&path);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].title, "Class Midterm");
        let _ = std::fs::remove_file(&path);
    }
}
