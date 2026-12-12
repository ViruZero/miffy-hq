use crate::audio_player::AudioPlayer;
use crate::{MainWindow, SoundscapeItem};
use chrono::{Duration as ChronoDuration, Local, NaiveDate};
use rusqlite::{params, Connection};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct SoundTrack {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub source: String,
    pub is_custom: bool,
}

pub struct StudyController {
    db_path: PathBuf,
    assets_dir: PathBuf,
    audio_dir: PathBuf,
    audio: Arc<Mutex<AudioPlayer>>,
    mode: String,
    is_break: bool,
    running: bool,
    elapsed_secs: u64,
    remaining_secs: u64,
    custom_mins: u64,
    subject: String,
    today_secs: u64,
    week_secs: u64,
    streak_days: u32,
    theme_idx: usize,
    themes: Vec<String>,
    bg_cache: HashMap<PathBuf, Image>,
    tracks: Vec<SoundTrack>,
    active_track_id: String,
    audio_status: String,
}

impl StudyController {
    pub fn new(db_path: PathBuf, assets_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(assets_dir.join("study"));
        let _ = init_study_tables(&db_path);
        let (today_secs, week_secs, streak_days) = load_study_stats(&db_path);
        let mut tracks = builtin_soundscapes();
        tracks.extend(load_custom_tracks(&db_path));
        let audio_dir = PathBuf::from("data").join("audio");

        Self {
            db_path,
            audio: Arc::new(Mutex::new(AudioPlayer::new(audio_dir.clone()))),
            audio_dir,
            themes: discover_study_themes(&assets_dir),
            assets_dir,
            mode: "stopwatch".to_string(),
            is_break: false,
            running: false,
            elapsed_secs: 0,
            remaining_secs: 0,
            custom_mins: 45,
            subject: "General Focus".to_string(),
            today_secs,
            week_secs,
            streak_days,
            theme_idx: 0,
            bg_cache: HashMap::new(),
            tracks,
            active_track_id: String::new(),
            audio_status: "Ready — pick a soundscape".to_string(),
        }
    }

    /// Stop the audio host. Any unsaved focus time (10s or more) is kept in the DB first.
    pub fn shutdown(&mut self) {
        self.save_current_session();
        self.audio.lock().unwrap().shutdown();
    }

    pub fn reload_themes(&mut self) {
        self.bg_cache.clear();
        self.themes = discover_study_themes(&self.assets_dir);
        if self.theme_idx >= self.themes.len() { self.theme_idx = 0; }
    }

    pub fn set_mode(&mut self, mode: &str) {
        self.mode = mode.to_string();
        self.running = false;
        self.is_break = false;
        self.elapsed_secs = 0;
        self.remaining_secs = self.initial_focus_secs();
    }

    pub fn adjust_custom_mins(&mut self, delta: i32) {
        self.custom_mins = (self.custom_mins as i32 + delta).clamp(5, 240) as u64;
        if self.mode == "custom" && !self.running {
            self.remaining_secs = self.custom_mins * 60;
        }
    }

    pub fn toggle_run(&mut self) { self.running = !self.running; }

    pub fn reset(&mut self) {
        self.running = false;
        self.is_break = false;
        self.elapsed_secs = 0;
        self.remaining_secs = self.initial_focus_secs();
    }

    pub fn set_subject(&mut self, subject: &str) {
        let t = subject.trim();
        self.subject = if t.is_empty() { "General Focus".to_string() } else { t.to_string() };
    }

    pub fn cycle_theme(&mut self, delta: i32) {
        if self.themes.is_empty() { return; }
        let len = self.themes.len() as i32;
        self.theme_idx = (((self.theme_idx as i32 + delta) % len + len) % len) as usize;
    }

    pub fn play_track_async(&mut self, ui_weak: Weak<MainWindow>, id: &str) {
        let Some(track) = self.tracks.iter().find(|t| t.id == id).cloned() else { return; };
        self.active_track_id = track.id.clone();
        self.audio_status = format!("Loading: {}...", track.title);

        let audio_ref = self.audio.clone();
        let audio_dir = self.audio_dir.clone();
        std::thread::spawn(move || {
            let res = AudioPlayer::resolve_source_uri(&audio_dir, &track.source)
                .and_then(|uri| audio_ref.lock().unwrap().play_resolved_uri(&uri));
            let (status_msg, is_playing) = match res {
                Ok(()) => (format!("Playing: {}", track.title), true),
                Err(err) => (err, false),
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(u) = ui_weak.upgrade() {
                    u.set_audio_status_text(SharedString::from(status_msg));
                    u.set_audio_playing(is_playing);
                }
            });
        });
    }

    pub fn add_custom_stream(&mut self, ui_weak: Weak<MainWindow>, title_raw: &str, url_raw: &str) {
        let url = url_raw.trim();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            self.audio_status = "Enter a valid https:// YouTube or audio stream URL".to_string();
            return;
        }
        let title = if title_raw.trim().is_empty() {
            format!("Saved Stream #{}", self.tracks.iter().filter(|t| t.is_custom).count() + 1)
        } else {
            title_raw.trim().to_string()
        };
        let id = format!("custom_{}", Local::now().timestamp_millis());
        let _ = insert_custom_track(&self.db_path, &id, &title, url);
        self.tracks.push(SoundTrack {
            id: id.clone(), title, subtitle: "Saved Stream".to_string(),
            source: url.to_string(), is_custom: true,
        });
        self.play_track_async(ui_weak, &id);
    }

    pub fn toggle_audio_pause(&mut self, ui_weak: Weak<MainWindow>) {
        if self.active_track_id.is_empty() {
            self.play_track_async(ui_weak, "rain");
        } else {
            let mut a = self.audio.lock().unwrap();
            a.toggle_pause();
            let playing = a.is_playing();
            drop(a);
            let title = self.tracks.iter().find(|t| t.id == self.active_track_id).map(|t| t.title.as_str()).unwrap_or("Audio");
            self.audio_status = if playing { format!("Playing: {}", title) } else { format!("Paused: {}", title) };
        }
    }

    pub fn stop_audio(&mut self) {
        self.audio.lock().unwrap().stop();
        self.active_track_id.clear();
        self.audio_status = "Stopped".to_string();
    }

    pub fn adjust_volume(&mut self, delta: f32) { self.audio.lock().unwrap().adjust_volume(delta); }
    pub fn toggle_loop(&mut self) { self.audio.lock().unwrap().toggle_loop(); }

    pub fn save_current_session(&mut self) {
        let logged = if self.mode == "stopwatch" { self.elapsed_secs }
            else if !self.is_break { self.initial_focus_secs().saturating_sub(self.remaining_secs) }
            else { 0 };
        if logged < 10 { return; }
        let _ = insert_session(&self.db_path, &self.subject, logged);
        let (t, w, s) = load_study_stats(&self.db_path);
        self.today_secs = t; self.week_secs = w; self.streak_days = s;
        self.reset();
    }

    pub fn tick_second(&mut self) -> bool {
        if !self.running { return false; }
        if self.mode == "stopwatch" { self.elapsed_secs += 1; return true; }
        if self.remaining_secs > 1 { self.remaining_secs -= 1; return true; }
        if !self.is_break {
            let block = self.initial_focus_secs();
            let _ = insert_session(&self.db_path, &self.subject, block);
            let (t, w, s) = load_study_stats(&self.db_path);
            self.today_secs = t; self.week_secs = w; self.streak_days = s;
            let brk = match self.mode.as_str() { "pomo25" => 5 * 60, "pomo50" => 10 * 60, _ => 0 };
            if brk > 0 { self.is_break = true; self.remaining_secs = brk; }
            else { self.running = false; self.remaining_secs = 0; }
        } else {
            self.is_break = false; self.remaining_secs = self.initial_focus_secs(); self.running = false;
        }
        true
    }

    pub fn apply_to_ui(&mut self, ui: &MainWindow) {
        let secs = if self.mode == "stopwatch" { self.elapsed_secs } else { self.remaining_secs };
        ui.set_study_time_text(SharedString::from(format_hms(secs)));
        ui.set_study_mode(SharedString::from(self.mode.clone()));
        ui.set_study_mode_label(SharedString::from(mode_display_name(&self.mode)));
        ui.set_study_running(self.running);
        ui.set_study_custom_mins(self.custom_mins as i32);
        ui.set_study_subject(SharedString::from(self.subject.clone()));
        ui.set_study_today_text(SharedString::from(format_hm(self.today_secs)));
        ui.set_study_week_text(SharedString::from(format_hm(self.week_secs)));
        ui.set_study_streak_text(SharedString::from(format!("{} days", self.streak_days)));

        let theme_name = self.themes.get(self.theme_idx).cloned().unwrap_or_else(|| "Study Room".to_string());
        ui.set_study_theme_name(SharedString::from(theme_name.clone()));
        let bg = self.resolve_theme_image(&theme_name, ui.get_is_night());
        ui.set_study_has_bg(bg.is_some());
        ui.set_study_bg(bg.unwrap_or_else(Image::default));

        let (playing, vol, looping) = {
            let a = self.audio.lock().unwrap();
            (a.is_playing(), a.volume_pct(), a.is_looping())
        };
        ui.set_audio_status_text(SharedString::from(self.audio_status.clone()));
        ui.set_audio_playing(playing);
        ui.set_audio_volume_pct(vol);
        ui.set_audio_loop(looping);

        let rows: Vec<SoundscapeItem> = self.tracks.iter().map(|t| SoundscapeItem {
            id: t.id.clone().into(), title: t.title.clone().into(), subtitle: t.subtitle.clone().into(),
            is_custom: t.is_custom, is_active: self.active_track_id == t.id,
        }).collect();
        ui.set_soundscapes(ModelRc::from(Rc::new(VecModel::from(rows))));
    }

    fn initial_focus_secs(&self) -> u64 {
        match self.mode.as_str() {
            "stopwatch" => 0, "pomo25" => 25 * 60, "pomo50" => 50 * 60,
            "hour60" => 60 * 60, "hour120" => 120 * 60, "custom" => self.custom_mins * 60, _ => 0,
        }
    }

    fn resolve_theme_image(&mut self, theme: &str, is_night: bool) -> Option<Image> {
        let mode = if is_night { "night" } else { "day" };
        let path = if theme == "Study Room" {
            let p1 = self.assets_dir.join("study").join(format!("study_{}.png", mode));
            let p2 = self.assets_dir.join("packs").join("default").join(format!("room_{}.png", mode));
            [p1, p2].into_iter().find(|p| p.is_file())
        } else {
            let p = self.assets_dir.join("packs").join(theme.to_lowercase()).join(format!("room_{}.png", mode));
            p.is_file().then_some(p)
        }?;
        if let Some(img) = self.bg_cache.get(&path) { return Some(img.clone()); }
        let loaded = Image::load_from_path(&path).ok()?;
        self.bg_cache.insert(path, loaded.clone());
        Some(loaded)
    }
}

pub fn wire_callbacks(ui: &MainWindow, ctrl: &Rc<RefCell<StudyController>>) {
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_set_mode(move |m| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.set_mode(m.as_str()); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_adjust_custom(move |d| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.adjust_custom_mins(d); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_toggle_run(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.toggle_run(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_reset(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.reset(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_save_session(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.save_current_session(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_set_subject(move |sub| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.set_subject(sub.as_str()); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_cycle_theme(move |d| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.cycle_theme(d); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_play_track(move |id| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.play_track_async(w.clone(), id.as_str()); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_toggle_pause(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.toggle_audio_pause(w.clone()); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_stop(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.stop_audio(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_adjust_volume(move |d| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.adjust_volume(d); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_toggle_loop(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.toggle_loop(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_add_stream(move |t, url| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.add_custom_stream(w.clone(), t.as_str(), url.as_str()); s.apply_to_ui(&u); } }); }
}

fn builtin_soundscapes() -> Vec<SoundTrack> {
    vec![
        SoundTrack { id: "lofi".into(),   title: "Lofi Hip Hop".into(),     subtitle: "YouTube • Chill Study Beats".into(), source: "ytsearch1:lofi hip hop study beats 1 hour chill".into(), is_custom: false },
        SoundTrack { id: "piano".into(),  title: "Piano Study".into(),      subtitle: "YouTube • Calm Piano Mix".into(),    source: "ytsearch1:peaceful piano study music 1 hour".into(), is_custom: false },
        SoundTrack { id: "anime".into(),  title: "Anime Study OST".into(),  subtitle: "YouTube • Ghibli & Chill".into(),    source: "ytsearch1:studio ghibli relaxing piano study 1 hour".into(), is_custom: false },
        SoundTrack { id: "coding".into(), title: "Coding Synth Mix".into(), subtitle: "YouTube • Deep Focus Synth".into(),  source: "ytsearch1:chill synthwave coding music 1 hour".into(), is_custom: false },
        SoundTrack { id: "rain".into(),   title: "Soft Rain".into(),        subtitle: "Offline • Smooth Rain on Glass".into(), source: "synth://rain".into(), is_custom: false },
        SoundTrack { id: "brown".into(),  title: "Warm Brown Noise".into(), subtitle: "Offline • Deep Cozy Mask".into(),    source: "synth://brown".into(), is_custom: false },
        SoundTrack { id: "pad".into(),    title: "Warm Ambient Pad".into(), subtitle: "Offline • Soft Breathing Chord".into(), source: "synth://pad".into(), is_custom: false },
    ]
}

fn mode_display_name(mode: &str) -> &'static str {
    match mode {
        "stopwatch" => "Default", "pomo25" => "25m Pomodoro", "pomo50" => "50m Pomodoro",
        "hour60" => "1 Hour", "hour120" => "2 Hours", "custom" => "Custom", _ => "Default",
    }
}

fn format_hms(s: u64) -> String { format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60) }
fn format_hm(s: u64) -> String { format!("{}h {}m", s / 3600, (s % 3600) / 60) }

fn discover_study_themes(assets_dir: &Path) -> Vec<String> {
    let mut list = vec!["Study Room".to_string()];
    if let Ok(entries) = std::fs::read_dir(assets_dir.join("packs")) {
        let mut packs: Vec<String> = entries.flatten().filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .map(|s| { let mut c = s.chars(); match c.next() { Some(f) => f.to_uppercase().collect::<String>() + c.as_str(), None => s } })
            .collect();
        packs.sort();
        list.extend(packs);
    }
    list
}

fn init_study_tables(db_path: &Path) -> rusqlite::Result<()> {
    let conn = Connection::open(db_path)?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS study_sessions (
            id INTEGER PRIMARY KEY AUTOINCREMENT, subject TEXT NOT NULL, duration_secs INTEGER NOT NULL, day_key TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS study_custom_streams (
            id TEXT PRIMARY KEY, title TEXT NOT NULL, url TEXT NOT NULL
        );",
    )
}

fn load_study_stats(db_path: &Path) -> (u64, u64, u32) {
    let Ok(conn) = Connection::open(db_path) else { return (0, 0, 0); };
    let today = Local::now().date_naive();
    let today_key = today.format("%Y-%m-%d").to_string();
    let week_start = (today - ChronoDuration::days(6)).format("%Y-%m-%d").to_string();

    let today_secs = conn.query_row("SELECT COALESCE(SUM(duration_secs), 0) FROM study_sessions WHERE day_key = ?1", params![today_key], |r| r.get::<_, i64>(0)).unwrap_or(0) as u64;
    let week_secs = conn.query_row("SELECT COALESCE(SUM(duration_secs), 0) FROM study_sessions WHERE day_key >= ?1", params![week_start], |r| r.get::<_, i64>(0)).unwrap_or(0) as u64;

    let mut days = HashSet::new();
    if let Ok(mut st) = conn.prepare("SELECT DISTINCT day_key FROM study_sessions WHERE duration_secs > 0") {
        if let Ok(rows) = st.query_map([], |r| r.get::<_, String>(0)) {
            for d in rows.flatten() {
                if let Ok(nd) = NaiveDate::parse_from_str(&d, "%Y-%m-%d") { days.insert(nd); }
            }
        }
    }
    let mut streak = 0u32;
    let mut cursor = if days.contains(&today) { today } else { today - ChronoDuration::days(1) };
    while days.contains(&cursor) { streak += 1; cursor -= ChronoDuration::days(1); }
    (today_secs, week_secs, streak)
}

fn insert_session(db_path: &Path, subject: &str, secs: u64) -> rusqlite::Result<()> {
    let today = Local::now().format("%Y-%m-%d").to_string();
    Connection::open(db_path)?.execute("INSERT INTO study_sessions (subject, duration_secs, day_key) VALUES (?1, ?2, ?3)", params![subject, secs as i64, today])?;
    Ok(())
}

fn insert_custom_track(db_path: &Path, id: &str, title: &str, url: &str) -> rusqlite::Result<()> {
    Connection::open(db_path)?.execute("INSERT OR REPLACE INTO study_custom_streams (id, title, url) VALUES (?1, ?2, ?3)", params![id, title, url])?;
    Ok(())
}

fn load_custom_tracks(db_path: &Path) -> Vec<SoundTrack> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut st) = conn.prepare("SELECT id, title, url FROM study_custom_streams ORDER BY rowid DESC") else { return Vec::new(); };
    st.query_map([], |r| Ok(SoundTrack { id: r.get(0)?, title: r.get(1)?, subtitle: "Saved Stream".into(), source: r.get(2)?, is_custom: true }))
        .map(|rows| rows.flatten().collect()).unwrap_or_default()
}
