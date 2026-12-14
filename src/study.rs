use crate::audio_player::{AudioPlayer, Channel, ChannelSnapshot};
use crate::{MainWindow, SoundscapeItem};
use chrono::{Duration as ChronoDuration, Local, NaiveDate};
use rusqlite::{params, Connection};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
    Music,
    Ambience,
}

#[derive(Clone, Debug)]
pub struct SoundTrack {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub source: String,
    pub is_custom: bool,
    pub kind: TrackKind,
}

#[derive(PartialEq)]
struct AudioSignature {
    music_id: String,
    ambient_id: String,
    music_playing: bool,
    music_paused: bool,
    music_loading: bool,
    music_error: bool,
    ambient_playing: bool,
    ambient_paused: bool,
    ambient_loading: bool,
    ambient_error: bool,
}

pub struct StudyController {
    db_path: PathBuf,
    assets_dir: PathBuf,
    audio_dir: PathBuf,
    audio: Arc<Mutex<AudioPlayer>>,
    load_seq: Arc<AtomicU64>,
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
    music_tracks: Vec<SoundTrack>,
    ambient_tracks: Vec<SoundTrack>,
    active_music_id: String,
    active_ambient_id: String,
    last_audio_sig: Option<AudioSignature>,
    notice: Option<String>,
}

impl StudyController {
    pub fn new(db_path: PathBuf, assets_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(assets_dir.join("study"));
        let _ = init_study_tables(&db_path);
        let (today_secs, week_secs, streak_days) = load_study_stats(&db_path);

        let mut music_tracks = builtin_music();
        music_tracks.extend(load_local_music(&assets_dir));
        music_tracks.extend(load_custom_tracks(&db_path));
        let ambient_tracks = builtin_ambience();
        let audio_dir = PathBuf::from("data").join("audio");

        Self {
            db_path,
            audio: Arc::new(Mutex::new(AudioPlayer::new(audio_dir.clone()))),
            audio_dir,
            load_seq: Arc::new(AtomicU64::new(0)),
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
            music_tracks,
            ambient_tracks,
            active_music_id: String::new(),
            active_ambient_id: String::new(),
            last_audio_sig: None,
            notice: None,
        }
    }

    /// Stop audio and keep any unsaved focus time (10s or more) in the DB.
    pub fn shutdown(&mut self) {
        self.save_current_session();
        self.load_seq.fetch_add(1, Ordering::SeqCst);
        self.audio.lock().unwrap().shutdown();
    }

    pub fn reload_themes(&mut self) {
        self.bg_cache.clear();
        self.themes = discover_study_themes(&self.assets_dir);
        if self.theme_idx >= self.themes.len() {
            self.theme_idx = 0;
        }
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

    pub fn toggle_run(&mut self) {
        self.running = !self.running;
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.is_break = false;
        self.elapsed_secs = 0;
        self.remaining_secs = self.initial_focus_secs();
    }

    pub fn set_subject(&mut self, subject: &str) {
        let t = subject.trim();
        self.subject = if t.is_empty() {
            "General Focus".to_string()
        } else {
            t.to_string()
        };
    }

    pub fn cycle_theme(&mut self, delta: i32) {
        if self.themes.is_empty() {
            return;
        }
        let len = self.themes.len() as i32;
        self.theme_idx = (((self.theme_idx as i32 + delta) % len + len) % len) as usize;
    }

    pub fn reload_local_music(&mut self) {
        let mut music = builtin_music();
        let local = load_local_music(&self.assets_dir);
        let local_count = local.len();
        music.extend(local);
        music.extend(load_custom_tracks(&self.db_path));
        self.music_tracks = music;
        self.last_audio_sig = None;
        self.notice = Some(if local_count == 0 {
            "No local tracks found in assets/music".to_string()
        } else {
            format!("Loaded {} local track(s) from assets/music", local_count)
        });
    }

    pub fn play_track_async(&mut self, id: &str) {
        let Some(track) = self
            .music_tracks
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .or_else(|| self.ambient_tracks.iter().find(|t| t.id == id).cloned())
        else {
            return;
        };
        let channel = match track.kind {
            TrackKind::Music => Channel::Music,
            TrackKind::Ambience => Channel::Ambient,
        };
        let active_id = match channel {
            Channel::Music => &self.active_music_id,
            Channel::Ambient => &self.active_ambient_id,
        };

        // Clicking the selected row pauses or resumes it instead of restarting.
        if active_id == &track.id {
            let snapshot = self.audio.lock().unwrap().snapshot(channel);
            if snapshot.loading {
                return;
            }
            if snapshot.playing {
                self.audio.lock().unwrap().toggle_pause(channel);
                return;
            }
        }

        match channel {
            Channel::Music => self.active_music_id = track.id.clone(),
            Channel::Ambient => self.active_ambient_id = track.id.clone(),
        }
        self.notice = None;
        self.last_audio_sig = None;
        self.audio.lock().unwrap().begin_load(channel, &track.title);

        let sequence = self.load_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let audio = self.audio.clone();
        let load_seq = self.load_seq.clone();
        let audio_dir = self.audio_dir.clone();
        let source = track.source.clone();
        let title = track.title.clone();
        std::thread::spawn(move || {
            if load_seq.load(Ordering::SeqCst) != sequence {
                return;
            }
            let result = AudioPlayer::resolve_source_path(&audio_dir, &source)
                .and_then(|path| audio.lock().unwrap().play(channel, &path, &title));
            if load_seq.load(Ordering::SeqCst) != sequence {
                return;
            }
            if let Err(err) = result {
                if let Ok(mut player) = audio.lock() {
                    player.fail(channel, &err);
                }
            }
        });
    }

    pub fn add_custom_stream(&mut self, title_raw: &str, url_raw: &str) {
        let url = url_raw.trim();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            self.notice = Some("Enter a valid https:// YouTube or audio link".to_string());
            return;
        }
        let title = if title_raw.trim().is_empty() {
            format!(
                "Saved Stream #{}",
                self.music_tracks.iter().filter(|t| t.is_custom).count() + 1
            )
        } else {
            title_raw.trim().to_string()
        };
        let id = format!("custom_{}", Local::now().timestamp_millis());
        let _ = insert_custom_track(&self.db_path, &id, &title, url);
        self.music_tracks.push(SoundTrack {
            id: id.clone(),
            title,
            subtitle: "Saved link • Downloads before playing".to_string(),
            source: url.to_string(),
            is_custom: true,
            kind: TrackKind::Music,
        });
        self.play_track_async(&id);
    }

    pub fn toggle_audio_pause(&mut self) {
        // The pill controls the audible channel, so ambient-only sessions can
        // pause too. With nothing loaded it starts the first music track.
        let busy = {
            let mut audio = self.audio.lock().unwrap();
            let music = audio.snapshot(Channel::Music);
            let ambient = audio.snapshot(Channel::Ambient);
            if music.playing && !music.paused {
                audio.toggle_pause(Channel::Music);
                true
            } else if ambient.playing && !ambient.paused {
                audio.toggle_pause(Channel::Ambient);
                true
            } else if music.playing && music.paused {
                audio.toggle_pause(Channel::Music);
                true
            } else if ambient.playing && ambient.paused {
                audio.toggle_pause(Channel::Ambient);
                true
            } else {
                music.loading || ambient.loading
            }
        };
        if !busy {
            if let Some(first) = self.music_tracks.first() {
                let id = first.id.clone();
                self.play_track_async(&id);
            }
        }
    }

    pub fn stop_audio(&mut self) {
        self.load_seq.fetch_add(1, Ordering::SeqCst);
        self.audio.lock().unwrap().stop_all();
        self.active_music_id.clear();
        self.active_ambient_id.clear();
        self.last_audio_sig = None;
    }

    pub fn adjust_volume(&mut self, delta: f32) {
        self.audio
            .lock()
            .unwrap()
            .adjust_volume(Channel::Music, delta);
    }

    pub fn adjust_ambient_volume(&mut self, delta: f32) {
        self.audio
            .lock()
            .unwrap()
            .adjust_volume(Channel::Ambient, delta);
    }

    pub fn toggle_loop(&mut self) {
        self.audio.lock().unwrap().toggle_loop();
    }

    pub fn save_current_session(&mut self) {
        let logged = if self.mode == "stopwatch" {
            self.elapsed_secs
        } else if !self.is_break {
            self.initial_focus_secs()
                .saturating_sub(self.remaining_secs)
        } else {
            0
        };
        if logged < 10 {
            return;
        }
        let _ = insert_session(&self.db_path, &self.subject, logged);
        let (t, w, s) = load_study_stats(&self.db_path);
        self.today_secs = t;
        self.week_secs = w;
        self.streak_days = s;
        self.reset();
    }

    pub fn tick_second(&mut self) -> bool {
        if !self.running {
            return false;
        }
        if self.mode == "stopwatch" {
            self.elapsed_secs += 1;
            return true;
        }
        if self.remaining_secs > 1 {
            self.remaining_secs -= 1;
            return true;
        }
        if !self.is_break {
            let block = self.initial_focus_secs();
            let _ = insert_session(&self.db_path, &self.subject, block);
            let (t, w, s) = load_study_stats(&self.db_path);
            self.today_secs = t;
            self.week_secs = w;
            self.streak_days = s;
            let brk = match self.mode.as_str() {
                "pomo25" => 5 * 60,
                "pomo50" => 10 * 60,
                _ => 0,
            };
            if brk > 0 {
                self.is_break = true;
                self.remaining_secs = brk;
            } else {
                self.running = false;
                self.remaining_secs = 0;
            }
        } else {
            self.is_break = false;
            self.remaining_secs = self.initial_focus_secs();
            self.running = false;
        }
        true
    }

    pub fn apply_to_ui(&mut self, ui: &MainWindow) {
        let secs = if self.mode == "stopwatch" {
            self.elapsed_secs
        } else {
            self.remaining_secs
        };
        ui.set_study_time_text(SharedString::from(format_hms(secs)));
        ui.set_study_mode(SharedString::from(self.mode.clone()));
        ui.set_study_mode_label(SharedString::from(mode_display_name(&self.mode)));
        ui.set_study_running(self.running);
        ui.set_study_custom_mins(self.custom_mins as i32);
        ui.set_study_subject(SharedString::from(self.subject.clone()));
        ui.set_study_today_text(SharedString::from(format_hm(self.today_secs)));
        ui.set_study_week_text(SharedString::from(format_hm(self.week_secs)));
        ui.set_study_streak_text(SharedString::from(format!("{} days", self.streak_days)));

        let theme_name = self
            .themes
            .get(self.theme_idx)
            .cloned()
            .unwrap_or_else(|| "Study Room".to_string());
        ui.set_study_theme_name(SharedString::from(theme_name.clone()));
        let bg = self.resolve_theme_image(&theme_name, ui.get_is_night());
        ui.set_study_has_bg(bg.is_some());
        ui.set_study_bg(bg.unwrap_or_else(Image::default));

        self.sync_audio_to_ui(ui);
    }

    /// Lightweight refresh for the 1s tick, so a finished load or track end
    /// reaches the UI even when the study timer is not running.
    pub fn sync_audio_to_ui(&mut self, ui: &MainWindow) {
        // Never make the UI wait for the audio thread while a device or file
        // is opening. The next 1s tick catches up.
        let Ok(mut audio) = self.audio.try_lock() else {
            return;
        };
        let (music, ambient, looping) = (
            audio.snapshot(Channel::Music),
            audio.snapshot(Channel::Ambient),
            audio.is_looping(),
        );
        drop(audio);

        ui.set_audio_playing(
            (music.playing && !music.paused) || (ambient.playing && !ambient.paused),
        );
        ui.set_audio_volume_pct(music.volume_pct);
        ui.set_audio_ambient_volume_pct(ambient.volume_pct);
        ui.set_audio_loop(looping);
        let status = self
            .notice
            .take()
            .unwrap_or_else(|| combined_audio_status(&music, &ambient));
        ui.set_audio_status_text(SharedString::from(status));

        let signature = AudioSignature {
            music_id: self.active_music_id.clone(),
            ambient_id: self.active_ambient_id.clone(),
            music_playing: music.playing,
            music_paused: music.paused,
            music_loading: music.loading,
            music_error: music.error.is_some(),
            ambient_playing: ambient.playing,
            ambient_paused: ambient.paused,
            ambient_loading: ambient.loading,
            ambient_error: ambient.error.is_some(),
        };
        if self.last_audio_sig.as_ref() != Some(&signature) {
            ui.set_music_tracks(ModelRc::from(Rc::new(VecModel::from(track_rows(
                &self.music_tracks,
                &self.active_music_id,
                &music,
            )))));
            ui.set_ambient_tracks(ModelRc::from(Rc::new(VecModel::from(track_rows(
                &self.ambient_tracks,
                &self.active_ambient_id,
                &ambient,
            )))));
            self.last_audio_sig = Some(signature);
        }
    }

    fn initial_focus_secs(&self) -> u64 {
        match self.mode.as_str() {
            "stopwatch" => 0,
            "pomo25" => 25 * 60,
            "pomo50" => 50 * 60,
            "hour60" => 60 * 60,
            "hour120" => 120 * 60,
            "custom" => self.custom_mins * 60,
            _ => 0,
        }
    }

    fn resolve_theme_image(&mut self, theme: &str, is_night: bool) -> Option<Image> {
        let mode = if is_night { "night" } else { "day" };
        let path = if theme == "Study Room" {
            let p1 = self
                .assets_dir
                .join("study")
                .join(format!("study_{}.png", mode));
            let p2 = self
                .assets_dir
                .join("packs")
                .join("default")
                .join(format!("room_{}.png", mode));
            [p1, p2].into_iter().find(|p| p.is_file())
        } else {
            let p = self
                .assets_dir
                .join("packs")
                .join(theme.to_lowercase())
                .join(format!("room_{}.png", mode));
            p.is_file().then_some(p)
        }?;
        if let Some(img) = self.bg_cache.get(&path) {
            return Some(img.clone());
        }
        let loaded = Image::load_from_path(&path).ok()?;
        self.bg_cache.insert(path, loaded.clone());
        Some(loaded)
    }
}

fn track_rows(
    tracks: &[SoundTrack],
    active_id: &str,
    state: &ChannelSnapshot,
) -> Vec<SoundscapeItem> {
    tracks
        .iter()
        .map(|track| {
            let active = active_id == track.id;
            SoundscapeItem {
                id: track.id.clone().into(),
                title: track.title.clone().into(),
                subtitle: track.subtitle.clone().into(),
                is_active: active,
                is_playing: active && state.playing && !state.paused,
                is_paused: active && state.playing && state.paused,
                is_loading: active && state.loading,
                has_error: active && state.error.is_some(),
            }
        })
        .collect()
}

fn combined_audio_status(music: &ChannelSnapshot, ambient: &ChannelSnapshot) -> String {
    if music.title.is_empty() && ambient.title.is_empty() {
        return "Pick lofi music or ambience".to_string();
    }
    format!(
        "{}  •  {}",
        channel_status(music, "Music off"),
        channel_status(ambient, "Ambience off")
    )
}

fn channel_status(state: &ChannelSnapshot, empty: &str) -> String {
    if let Some(err) = &state.error {
        return err.clone();
    }
    if state.loading {
        return format!("Loading {}", state.title);
    }
    if state.playing {
        return format!(
            "{}: {}",
            if state.paused { "Paused" } else { "Playing" },
            state.title
        );
    }
    if !state.title.is_empty() {
        return format!("Ready: {}", state.title);
    }
    empty.to_string()
}

pub fn wire_callbacks(ui: &MainWindow, ctrl: &Rc<RefCell<StudyController>>) {
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_set_mode(move |m| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.set_mode(m.as_str()); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_adjust_custom(move |d| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.adjust_custom_mins(d); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_toggle_run(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.toggle_run(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_reset(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.reset(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_save_session(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.save_current_session(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_set_subject(move |sub| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.set_subject(sub.as_str()); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_study_cycle_theme(move |d| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.cycle_theme(d); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_play_track(move |id| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.play_track_async(id.as_str()); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_toggle_pause(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.toggle_audio_pause(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_stop(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.stop_audio(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_adjust_volume(move |d| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.adjust_volume(d); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_adjust_ambient_volume(move |d| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.adjust_ambient_volume(d); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_toggle_loop(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.toggle_loop(); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_add_stream(move |t, url| { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.add_custom_stream(t.as_str(), url.as_str()); s.apply_to_ui(&u); } }); }
    { let (w, st) = (ui.as_weak(), ctrl.clone()); ui.on_audio_reload_music(move || { if let Some(u) = w.upgrade() { let mut s = st.borrow_mut(); s.reload_local_music(); s.apply_to_ui(&u); } }); }
}

fn builtin_music() -> Vec<SoundTrack> {
    vec![
        SoundTrack {
            id: "lofi".into(),
            title: "Lofi Study".into(),
            subtitle: "Offline • Warm Study Beat".into(),
            source: "synth://lofi".into(),
            is_custom: false,
            kind: TrackKind::Music,
        },
        SoundTrack {
            id: "piano".into(),
            title: "Rainy Piano".into(),
            subtitle: "Offline • Soft Piano & Rain".into(),
            source: "synth://piano".into(),
            is_custom: false,
            kind: TrackKind::Music,
        },
        SoundTrack {
            id: "tape".into(),
            title: "Warm Tape".into(),
            subtitle: "Offline • Cozy Tape Pad".into(),
            source: "synth://tape".into(),
            is_custom: false,
            kind: TrackKind::Music,
        },
    ]
}

fn builtin_ambience() -> Vec<SoundTrack> {
    vec![
        SoundTrack {
            id: "rain".into(),
            title: "Soft Rain".into(),
            subtitle: "Offline • Smooth Rain on Glass".into(),
            source: "synth://rain".into(),
            is_custom: false,
            kind: TrackKind::Ambience,
        },
        SoundTrack {
            id: "brown".into(),
            title: "Warm Brown Noise".into(),
            subtitle: "Offline • Deep Cozy Mask".into(),
            source: "synth://brown".into(),
            is_custom: false,
            kind: TrackKind::Ambience,
        },
        SoundTrack {
            id: "pad".into(),
            title: "Warm Ambient Pad".into(),
            subtitle: "Offline • Soft Breathing Chord".into(),
            source: "synth://pad".into(),
            is_custom: false,
            kind: TrackKind::Ambience,
        },
    ]
}

fn load_local_music(assets_dir: &Path) -> Vec<SoundTrack> {
    let dir = assets_dir.join("music");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter(|path| {
            matches!(
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| ext.to_ascii_lowercase())
                    .as_deref(),
                Some("mp3" | "wav" | "ogg")
            )
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|path| {
            let title = path
                .file_stem()?
                .to_string_lossy()
                .replace(['_', '-'], " ");
            Some(SoundTrack {
                id: format!("file:{}", path.to_string_lossy()),
                title,
                subtitle: "Local • assets/music".to_string(),
                source: path.to_string_lossy().to_string(),
                is_custom: true,
                kind: TrackKind::Music,
            })
        })
        .collect()
}

fn mode_display_name(mode: &str) -> &'static str {
    match mode {
        "stopwatch" => "Default",
        "pomo25" => "25m Pomodoro",
        "pomo50" => "50m Pomodoro",
        "hour60" => "1 Hour",
        "hour120" => "2 Hours",
        "custom" => "Custom",
        _ => "Default",
    }
}

fn format_hms(s: u64) -> String {
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

fn format_hm(s: u64) -> String {
    format!("{}h {}m", s / 3600, (s % 3600) / 60)
}

fn discover_study_themes(assets_dir: &Path) -> Vec<String> {
    let mut list = vec!["Study Room".to_string()];
    if let Ok(entries) = std::fs::read_dir(assets_dir.join("packs")) {
        let mut packs: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .map(|s| {
                let mut c = s.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => s,
                }
            })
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
    let Ok(conn) = Connection::open(db_path) else {
        return (0, 0, 0);
    };
    let today = Local::now().date_naive();
    let today_key = today.format("%Y-%m-%d").to_string();
    let week_start = (today - ChronoDuration::days(6)).format("%Y-%m-%d").to_string();

    let today_secs = conn
        .query_row(
            "SELECT COALESCE(SUM(duration_secs), 0) FROM study_sessions WHERE day_key = ?1",
            params![today_key],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64;
    let week_secs = conn
        .query_row(
            "SELECT COALESCE(SUM(duration_secs), 0) FROM study_sessions WHERE day_key >= ?1",
            params![week_start],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0) as u64;

    let mut days = HashSet::new();
    if let Ok(mut st) = conn.prepare("SELECT DISTINCT day_key FROM study_sessions WHERE duration_secs > 0") {
        if let Ok(rows) = st.query_map([], |r| r.get::<_, String>(0)) {
            for d in rows.flatten() {
                if let Ok(nd) = NaiveDate::parse_from_str(&d, "%Y-%m-%d") {
                    days.insert(nd);
                }
            }
        }
    }
    let mut streak = 0u32;
    let mut cursor = if days.contains(&today) {
        today
    } else {
        today - ChronoDuration::days(1)
    };
    while days.contains(&cursor) {
        streak += 1;
        cursor -= ChronoDuration::days(1);
    }
    (today_secs, week_secs, streak)
}

fn insert_session(db_path: &Path, subject: &str, secs: u64) -> rusqlite::Result<()> {
    let today = Local::now().format("%Y-%m-%d").to_string();
    Connection::open(db_path)?.execute(
        "INSERT INTO study_sessions (subject, duration_secs, day_key) VALUES (?1, ?2, ?3)",
        params![subject, secs as i64, today],
    )?;
    Ok(())
}

fn insert_custom_track(db_path: &Path, id: &str, title: &str, url: &str) -> rusqlite::Result<()> {
    Connection::open(db_path)?.execute(
        "INSERT OR REPLACE INTO study_custom_streams (id, title, url) VALUES (?1, ?2, ?3)",
        params![id, title, url],
    )?;
    Ok(())
}

fn load_custom_tracks(db_path: &Path) -> Vec<SoundTrack> {
    let Ok(conn) = Connection::open(db_path) else {
        return Vec::new();
    };
    let Ok(mut st) = conn.prepare("SELECT id, title, url FROM study_custom_streams ORDER BY rowid DESC") else {
        return Vec::new();
    };
    st.query_map([], |r| {
        Ok(SoundTrack {
            id: r.get(0)?,
            title: r.get(1)?,
            subtitle: "Saved link".into(),
            source: r.get(2)?,
            is_custom: true,
            kind: TrackKind::Music,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
}

/// Load the crisp study loop. `assets/study_frames/` wins; the old GIF is a
/// fallback only for installs that do not have the extracted frames yet.
pub fn load_study_background(ui: Weak<MainWindow>, assets_dir: PathBuf) {
    let frames_dir = assets_dir.join("study_frames");
    let paths = study_frame_paths(&frames_dir);
    if paths.len() >= 2 {
        load_study_frames(ui, paths);
        return;
    }
    eprintln!(
        "[study] No frames in {}; trying the legacy study GIF.",
        frames_dir.display()
    );
    load_study_gif(ui, assets_dir);
}

fn study_frame_paths(frames_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(frames_dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png"))
                .unwrap_or(false)
        })
        .collect();
    paths.sort();
    paths
}

/// Decode the JPEG frames off the UI thread and publish the RGB buffers to
/// Slint. The frames are 1280x720, so the loop is sharp without the 256-color
/// GIF palette banding.
fn load_study_frames(ui: Weak<MainWindow>, paths: Vec<PathBuf>) {
    let _ = std::thread::Builder::new()
        .name("study-frames".to_string())
        .spawn(move || {
            let mut buffers = Vec::with_capacity(paths.len());
            for path in &paths {
                match decode_study_frame(path) {
                    Ok(buffer) => buffers.push(buffer),
                    Err(err) => eprintln!("[study] Skipping {}: {}", path.display(), err),
                }
            }
            if buffers.len() < 2 {
                return;
            }
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(u) = ui.upgrade() {
                    let images: Vec<Image> =
                        buffers.into_iter().map(Image::from_rgb8).collect();
                    u.set_study_loop_frames(ModelRc::from(Rc::new(VecModel::from(images))));
                    u.set_study_loop_idx(0);
                    u.set_study_has_loop(true);
                }
            });
        });
}

fn decode_study_frame(path: &Path) -> Result<slint::SharedPixelBuffer<slint::Rgb8Pixel>, String> {
    let decoded = image::open(path).map_err(|err| err.to_string())?.to_rgb8();
    let (width, height) = decoded.dimensions();
    if width == 0 || height == 0 {
        return Err("frame has no size".to_string());
    }
    Ok(slint::SharedPixelBuffer::<slint::Rgb8Pixel>::clone_from_slice(
        decoded.as_raw(),
        width,
        height,
    ))
}

/// Legacy fallback: decode the old 640x360 GIF only when study_frames is
/// missing. It is intentionally kept slow-path only.
fn load_study_gif(ui: Weak<MainWindow>, assets_dir: PathBuf) {
    let path = assets_dir.join("study_miffy.gif");
    if !path.is_file() {
        eprintln!(
            "[study] No study_miffy.gif at {}; the static study room stays visible.",
            path.display()
        );
        return;
    }
    let _ = std::thread::Builder::new()
        .name("study-gif".to_string())
        .spawn(move || match decode_gif(&path) {
            Ok((width, height, frames)) => {
                // Slint's Image is not Send, so move plain pixel buffers to the
                // UI thread and wrap them there. The pixel memory is not copied
                // a second time.
                let buffers: Vec<slint::SharedPixelBuffer<slint::Rgba8Pixel>> = frames
                    .into_iter()
                    .map(|rgba| {
                        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                            &rgba, width, height,
                        )
                    })
                    .collect();
                if buffers.is_empty() {
                    return;
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = ui.upgrade() {
                        let images: Vec<Image> =
                            buffers.into_iter().map(Image::from_rgba8).collect();
                        u.set_study_loop_frames(ModelRc::from(Rc::new(VecModel::from(images))));
                        u.set_study_loop_idx(0);
                        u.set_study_has_loop(true);
                    }
                });
            }
            Err(err) => eprintln!("[study] Could not load study_miffy.gif: {}", err),
        });
}

fn decode_gif(path: &Path) -> Result<(u32, u32, Vec<Vec<u8>>), String> {
    let file = File::open(path).map_err(|err| format!("open: {}", err))?;
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options
        .read_info(file)
        .map_err(|err| format!("decode: {}", err))?;
    let width = decoder.width() as usize;
    let height = decoder.height() as usize;
    if width == 0 || height == 0 {
        return Err("GIF has no logical screen size".to_string());
    }

    let mut canvas = vec![0u8; width * height * 4];
    let mut frames = Vec::new();
    let mut source_index = 0usize;
    while let Some(frame) = decoder
        .read_next_frame()
        .map_err(|err| format!("frame {}: {}", source_index, err))?
    {
        let previous = if frame.dispose == gif::DisposalMethod::Previous {
            Some(canvas.clone())
        } else {
            None
        };
        composite_frame(&mut canvas, width, height, frame);
        frames.push(canvas.clone());
        match frame.dispose {
            gif::DisposalMethod::Background => clear_rect(
                &mut canvas,
                width,
                height,
                frame.left as usize,
                frame.top as usize,
                frame.width as usize,
                frame.height as usize,
            ),
            gif::DisposalMethod::Previous => {
                if let Some(restored) = previous {
                    canvas = restored;
                }
            }
            _ => {}
        }
        source_index += 1;
    }

    if frames.is_empty() {
        return Err("GIF has no frames".to_string());
    }

    // Gentle 4-step dissolve from the last frame back to the first.
    let first = frames[0].clone();
    let last = frames.last().cloned().unwrap_or_else(|| first.clone());
    for step in 1..=4u32 {
        let mix = (step * 255 / 5) as u32;
        let mut blend = vec![0u8; first.len()];
        for i in (0..blend.len()).step_by(4) {
            for channel in 0..4 {
                let a = last[i + channel] as u32;
                let b = first[i + channel] as u32;
                blend[i + channel] = ((a * (255 - mix) + b * mix) / 255) as u8;
            }
        }
        frames.push(blend);
    }

    Ok((width as u32, height as u32, frames))
}

fn composite_frame(canvas: &mut [u8], screen_w: usize, screen_h: usize, frame: &gif::Frame) {
    let frame_w = frame.width as usize;
    let frame_h = frame.height as usize;
    let left = frame.left as usize;
    let top = frame.top as usize;
    let src = frame.buffer.as_ref();
    if src.len() < frame_w * frame_h * 4 {
        return;
    }
    for y in 0..frame_h {
        let cy = top + y;
        if cy >= screen_h {
            break;
        }
        for x in 0..frame_w {
            let cx = left + x;
            if cx >= screen_w {
                break;
            }
            let si = (y * frame_w + x) * 4;
            let alpha = src[si + 3] as u32;
            if alpha == 0 {
                continue;
            }
            let di = (cy * screen_w + cx) * 4;
            if alpha == 255 {
                canvas[di..di + 4].copy_from_slice(&src[si..si + 4]);
            } else {
                for channel in 0..3 {
                    canvas[di + channel] = ((src[si + channel] as u32 * alpha
                        + canvas[di + channel] as u32 * (255 - alpha))
                        / 255) as u8;
                }
                canvas[di + 3] =
                    (alpha + canvas[di + 3] as u32 * (255 - alpha) / 255).min(255) as u8;
            }
        }
    }
}

fn clear_rect(
    canvas: &mut [u8],
    screen_w: usize,
    screen_h: usize,
    left: usize,
    top: usize,
    rect_w: usize,
    rect_h: usize,
) {
    if left >= screen_w || top >= screen_h {
        return;
    }
    let width = rect_w.min(screen_w - left);
    for y in 0..rect_h {
        let cy = top + y;
        if cy >= screen_h {
            break;
        }
        let start = (cy * screen_w + left) * 4;
        canvas[start..start + width * 4].fill(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_music_scans_supported_files() {
        let root = std::env::temp_dir().join("miffy_study_music_test");
        let music = root.join("music");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&music).unwrap();
        std::fs::write(music.join("Cozy Beat.mp3"), b"not real audio").unwrap();
        std::fs::write(music.join("rain_loop.ogg"), b"not real audio").unwrap();
        std::fs::write(music.join("notes.txt"), b"ignore").unwrap();

        let tracks = load_local_music(&root);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].title, "Cozy Beat");
        assert_eq!(tracks[1].title, "rain loop");
        assert!(tracks.iter().all(|t| t.kind == TrackKind::Music));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn study_frames_are_hd_ordered_and_complete() {
        let paths = study_frame_paths(Path::new("assets/study_frames"));
        assert_eq!(
            paths.len(),
            99,
            "run python scripts/import_study_video.py to regenerate the loop"
        );
        assert!(paths[0].ends_with("frame_0001.jpg"));
        let first = decode_study_frame(&paths[0]).expect("first study frame");
        let last = decode_study_frame(&paths[98]).expect("crossfade study frame");
        assert_eq!((first.width(), first.height()), (1280, 720));
        assert_eq!((last.width(), last.height()), (1280, 720));
    }
}
