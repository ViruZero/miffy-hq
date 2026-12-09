use crate::bots_ssh::VpsSnapshot;
use crate::config::VisualsConfig;
use crate::hermes_manager::DisplayChatMsg;
use crate::sprites::SpriteLibrary;
use crate::{AgentCardItem, BotItem, ChatMsg, LogEntry, MainWindow, PackRow};
use slint::{Color, Image, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

thread_local! {
    static UI_SPRITES: RefCell<SpriteLibrary> =
        RefCell::new(SpriteLibrary::new(PathBuf::from("assets")));
    static UI_HAS_ANIM: Cell<bool> = const { Cell::new(false) };
    static UI_LOG_FILTER: RefCell<String> = RefCell::new("All".to_string());
}

#[derive(Clone)]
pub struct SharedBotUiState {
    pub hermes_status: String,
    pub hermes_last: String,
    pub hermes_next: String,
    pub vps: VpsSnapshot,
}

impl Default for SharedBotUiState {
    fn default() -> Self {
        Self {
            hermes_status: "SLEEPING".to_string(),
            hermes_last: "Idle".to_string(),
            hermes_next: "Auto-wake on chat".to_string(),
            vps: VpsSnapshot::default(),
        }
    }
}

pub fn has_any_anim() -> bool { UI_HAS_ANIM.with(|c| c.get()) }
pub fn clear_sprite_cache() { UI_SPRITES.with(|c| c.borrow_mut().clear_cache()); }
pub fn list_packs() -> Vec<String> { UI_SPRITES.with(|c| c.borrow().list_packs()) }
pub fn set_log_filter(filter: &str) { UI_LOG_FILTER.with(|c| *c.borrow_mut() = filter.to_string()); }

pub fn assets_status_text() -> SharedString {
    let (files, packs) = UI_SPRITES.with(|c| c.borrow().summary_counts());
    SharedString::from(format!("Assets: {} image(s) across {} pack(s)", files, packs))
}

fn pose_and_anchor(bot_idx: usize, status: &str, slow_tick: u32) -> (&'static str, f32, f32) {
    if status.eq_ignore_ascii_case("SLEEPING") {
        return ("sleeping", 0.25, 0.67);
    }
    if status.eq_ignore_ascii_case("ACTIVE") {
        return ("active", 0.67, 0.69);
    }
    let phase = (slow_tick.wrapping_add((bot_idx as u32) * 7)) % 36;
    if phase < 6 {
        ("walk", 0.40 + ((phase as f32) / 5.0) * 0.14, 0.68)
    } else if phase < 12 {
        ("walk", 0.54 - (((phase - 6) as f32) / 5.0) * 0.14, 0.68)
    } else {
        ("default", 0.66, 0.69)
    }
}

pub fn apply_bots_to_ui(
    ui: &MainWindow,
    state: &SharedBotUiState,
    visuals: &VisualsConfig,
    frame_tick: usize,
    slow_tick: u32,
) {
    let is_night = ui.get_is_night();
    let shirt_hue = Some(visuals.default_shirt_hue);

    let (items, any_anim) = UI_SPRITES.with(|cell| {
        let mut lib = cell.borrow_mut();
        let specs: [(&str, &str, &str, &str, &str, &str, &str, Color, bool); 5] = [
            ("developer",  "Developer",  "Coding Lab",          "Local Hermes Agent", &state.hermes_status, &state.hermes_last, &state.hermes_next, Color::from_rgb_u8(58, 46, 37), true),
            ("hermes",     "Hermes",     "Server Room",         "Orchestrator Agent", &state.hermes_status, &state.hermes_last, &state.hermes_next, Color::from_rgb_u8(74, 124, 155), true),
            ("artist",     "Artist",     "Cozy Cafe Breakroom", "Creative Agent",     &state.hermes_status, &state.hermes_last, &state.hermes_next, Color::from_rgb_u8(229, 152, 179), true),
            ("trackerpro", "TrackerPro", "Price Tracking Desk", "Oracle VPS Bot",     &state.vps.trackerpro.status, &state.vps.trackerpro.last_run, &state.vps.trackerpro.next_run, Color::from_rgb_u8(217, 91, 91), false),
            ("kalshi",     "Kalshi v2",  "Weather Observatory", "Oracle VPS Bot",     &state.vps.kalshi.status, &state.vps.kalshi.last_run, &state.vps.kalshi.next_run, Color::from_rgb_u8(127, 163, 132), false),
        ];

        let mut items = Vec::with_capacity(5);
        let mut anim = false;
        for (idx, (id, name, room, role, status, last, next, accent, is_hermes)) in specs.iter().enumerate() {
            let pack = visuals.pack_for(id);
            let (pose, x_frac, y_frac) = pose_and_anchor(idx, status, slow_tick);
            let (sp_img, sp_anim) = lib.get_pose_frame(&pack, pose, frame_tick, shirt_hue);
            let (rm_img, rm_anim) = lib.get_linked_room(&pack, is_night, frame_tick);
            anim |= sp_anim || rm_anim || pose == "walk";
            items.push(BotItem {
                id: (*id).into(), name: (*name).into(), room: (*room).into(), role: (*role).into(),
                status: (*status).into(), last_run: (*last).into(), next_run: (*next).into(),
                accent: *accent, is_hermes: *is_hermes,
                has_sprite: sp_img.is_some(), sprite: sp_img.unwrap_or_else(Image::default),
                has_room_bg: rm_img.is_some(), room_bg: rm_img.unwrap_or_else(Image::default),
                pos_x_frac: x_frac, pos_y_frac: y_frac,
            });
        }
        (items, anim)
    });

    UI_HAS_ANIM.with(|c| c.set(any_anim));
    ui.set_bots(ModelRc::from(Rc::new(VecModel::from(items))));
}

pub fn apply_agents_and_logs(ui: &MainWindow, state: &SharedBotUiState, visuals: &VisualsConfig) {
    let connected = state.vps.connection_note.contains("connected");
    ui.set_vps_live(connected);
    let subtitle = if connected {
        "Oracle-VPS & Localhost"
    } else if state.vps.connection_note.contains("set [vps]") {
        "Localhost (VPS unconfigured)"
    } else {
        "Oracle-VPS (retrying) & Localhost"
    };
    ui.set_live_subtitle(SharedString::from(subtitle));

    // Agent roster cards
    let hue = Some(visuals.default_shirt_hue);
    let cards: Vec<AgentCardItem> = UI_SPRITES.with(|cell| {
        let mut lib = cell.borrow_mut();
        let meta: [(i32, &str, &str, &str, &str, &str, &str, &str, &str, &str, Color); 5] = [
            (0, "developer",  "Developer",  "Coding Lab",          "Local Hermes Agent", "Ollama / Hermes",       "On-demand (5m sleep)", &state.hermes_status,
             "Local coding & debugging assistant with live Windows PC and Oracle VPS telemetry injected into every chat.",
             "routes -> Localhost :8642 (Hermes Gateway)", Color::from_rgb_u8(90, 74, 62)),
            (1, "hermes",     "Hermes",     "Server Room",         "Orchestrator Agent", "Ollama / Hermes",       "Auto-wake on chat",    &state.hermes_status,
             "Central orchestrator coordinating local agents, summarizing system health, and monitoring service alerts.",
             "feeds -> HQ Office & Chat Drawer", Color::from_rgb_u8(62, 112, 148)),
            (2, "artist",     "Artist",     "Cozy Cafe Breakroom", "Creative Agent",     "Ollama / Hermes",       "On-demand (5m sleep)", &state.hermes_status,
             "Creative ideation partner for UI layouts, Miffy sprite packs, room themes, and project roadmaps.",
             "routes -> Localhost :8642 (Creative Persona)", Color::from_rgb_u8(196, 106, 134)),
            (3, "trackerpro", "TrackerPro", "Price Tracking Desk", "Oracle VPS Bot",     "Playwright + AI Router","Polled every 30s",     &state.vps.trackerpro.status,
             "Tracks product prices on Oracle Cloud Ubuntu using Playwright, ZenRows, and multi-tier AI extraction.",
             "systemd -> trackerbot.service -> Discord alerts", Color::from_rgb_u8(198, 76, 76)),
            (4, "kalshi",     "Kalshi v2",  "Weather Observatory", "Oracle VPS Bot",     "Groq + v2 Quant",       "Polled every 30s",     &state.vps.kalshi.status,
             "Automated Kalshi daily high-temperature weather trader with SQLite journaling and v2 edge guardrails.",
             "writes -> kalshi_live_journal.db & trader.log", Color::from_rgb_u8(94, 145, 104)),
        ];
        meta.into_iter().map(|(idx, id, name, room, role, model, sched, status, desc, pipe, accent)| {
            let pack = visuals.pack_for(id);
            let (sp, _) = lib.get_pose_frame(&pack, "default", 0, hue);
            AgentCardItem {
                idx, id: id.into(), name: name.into(), room: room.into(), role: role.into(),
                model_name: model.into(), schedule: sched.into(), status: status.into(),
                description: desc.into(), pipeline_note: pipe.into(), accent,
                has_sprite: sp.is_some(), sprite: sp.unwrap_or_else(Image::default),
            }
        }).collect()
    });
    ui.set_agent_cards(ModelRc::from(Rc::new(VecModel::from(cards))));

    // Unified filtered log entries
    let filter = UI_LOG_FILTER.with(|c| c.borrow().clone());
    let mut entries = Vec::new();
    let push_ctx = |src: &str, raw: &str, out: &mut Vec<LogEntry>| {
        for line in raw.lines() {
            let clean = line.trim().trim_start_matches('-').trim();
            if clean.is_empty() || clean.starts_with("LIVE ") || clean.ends_with(':') { continue; }
            let low = clean.to_lowercase();
            let level = if ["error", "alert", "fail", "429", "410", "unreachable", "traceback", "exception"]
                .iter().any(|k| low.contains(k))
            { "ERROR" } else if low.contains("status: active") { "OK" } else { "INFO" };
            out.push(LogEntry { source: src.into(), level: level.into(), message: clean.into() });
        }
    };
    push_ctx("TrackerPro", &state.vps.trackerpro.context_summary, &mut entries);
    push_ctx("Kalshi v2", &state.vps.kalshi.context_summary, &mut entries);
    entries.push(LogEntry {
        source: "Hermes".into(),
        level: if state.hermes_status == "ACTIVE" { "OK".into() } else { "INFO".into() },
        message: format!("Gateway status: {} ({} | {})", state.hermes_status, state.hermes_last, state.hermes_next).into(),
    });
    entries.push(LogEntry {
        source: "System".into(),
        level: if connected { "OK".into() } else { "INFO".into() },
        message: state.vps.connection_note.clone().into(),
    });

    let filtered: Vec<LogEntry> = if filter == "All" {
        entries
    } else {
        entries.into_iter().filter(|e| e.source.as_str() == filter).collect()
    };
    ui.set_log_entries(ModelRc::from(Rc::new(VecModel::from(filtered))));
}

pub fn build_pack_rows(visuals: &VisualsConfig) -> ModelRc<PackRow> {
    let bots = [("developer", "Developer"), ("hermes", "Hermes"), ("artist", "Artist"), ("trackerpro", "TrackerPro"), ("kalshi", "Kalshi v2")];
    let pack_count = UI_SPRITES.with(|c| c.borrow().list_packs().len() as i32);
    let rows: Vec<PackRow> = bots.iter().map(|(id, name)| {
        let p = visuals.pack_for(id);
        PackRow { bot_id: (*id).into(), bot_name: (*name).into(), pack_name: p.clone().into(), pack_count, is_default_pack: p.eq_ignore_ascii_case("default") }
    }).collect();
    ModelRc::from(Rc::new(VecModel::from(rows)))
}

pub fn bot_meta_by_index(idx: i32) -> (&'static str, &'static str, &'static str, &'static str) {
    match idx {
        0 => ("developer",  "Developer",  "Coding Lab",          "Live PC & VPS overview attached"),
        1 => ("hermes",     "Hermes",     "Server Room",         "Live PC & VPS overview attached"),
        2 => ("artist",     "Artist",     "Cozy Cafe Breakroom", "Live PC & VPS overview attached"),
        3 => ("trackerpro", "TrackerPro", "Price Tracking Desk", "Live TrackerPro DB rows & journalctl logs attached"),
        4 => ("kalshi",     "Kalshi v2",  "Weather Observatory", "Live Kalshi v2 journal rows & trader.log attached"),
        _ => ("developer",  "Developer",  "Coding Lab",          "Live PC & VPS overview attached"),
    }
}

pub fn to_slint_chat(items: Vec<DisplayChatMsg>) -> ModelRc<ChatMsg> {
    let converted: Vec<ChatMsg> = items.into_iter().map(|m| ChatMsg {
        sender: SharedString::from(m.sender), text: SharedString::from(m.text), is_user: m.is_user,
    }).collect();
    ModelRc::from(Rc::new(VecModel::from(converted)))
}

pub fn cycle_name(options: &[String], current: &str, delta: i32) -> String {
    if options.is_empty() { return "default".to_string(); }
    let idx = options.iter().position(|o| o.eq_ignore_ascii_case(current)).unwrap_or(0) as i32;
    let len = options.len() as i32;
    options[(((idx + delta) % len + len) % len) as usize].clone()
}
