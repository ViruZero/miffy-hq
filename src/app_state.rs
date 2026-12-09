use crate::bots_ssh::VpsSnapshot;
use crate::config::{AgentConfig, AppConfig, MAX_AGENTS};
use crate::diorama::{self, DioramaEngine};
use crate::hermes_manager::DisplayChatMsg;
use crate::sprites::SpriteLibrary;
use crate::{AgentCardItem, BotItem, ChatMsg, LogEntry, MainWindow, PackRow};
use slint::{Color, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

thread_local! {
    static UI_SPRITES: RefCell<SpriteLibrary> =
        RefCell::new(SpriteLibrary::new(PathBuf::from("assets")));
    static UI_DIORAMA: RefCell<DioramaEngine> =
        RefCell::new(DioramaEngine::new(5));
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

pub fn clear_sprite_cache() { UI_SPRITES.with(|c| c.borrow_mut().clear_cache()); }
pub fn list_packs() -> Vec<String> { UI_SPRITES.with(|c| c.borrow().list_packs()) }
pub fn set_log_filter(filter: &str) { UI_LOG_FILTER.with(|c| *c.borrow_mut() = filter.to_string()); }
pub fn trigger_bot_greet(idx: usize) { UI_DIORAMA.with(|d| d.borrow_mut().trigger_greet(idx)); }

pub fn assets_status_text() -> SharedString {
    let (files, packs) = UI_SPRITES.with(|c| c.borrow().summary_counts());
    SharedString::from(format!("Assets: {} image(s) across {} pack(s)", files, packs))
}

fn status_for_agent<'a>(agent: &AgentConfig, state: &'a SharedBotUiState) -> (&'a str, &'a str, &'a str, bool) {
    match agent.kind.as_str() {
        "trackerpro" => (&state.vps.trackerpro.status, &state.vps.trackerpro.last_run, &state.vps.trackerpro.next_run, false),
        "kalshi" => (&state.vps.kalshi.status, &state.vps.kalshi.last_run, &state.vps.kalshi.next_run, false),
        _ => (&state.hermes_status, &state.hermes_last, &state.hermes_next, true),
    }
}

fn accent_for_pack(pack: &str) -> Color {
    match pack.to_lowercase().as_str() {
        "coder" => Color::from_rgb_u8(90, 74, 62),
        "server" => Color::from_rgb_u8(62, 112, 148),
        "artist" => Color::from_rgb_u8(196, 106, 134),
        "tracker" => Color::from_rgb_u8(198, 76, 76),
        "weather" => Color::from_rgb_u8(94, 145, 104),
        _ => Color::from_rgb_u8(217, 119, 6),
    }
}

pub fn step_diorama_and_apply(ui: &MainWindow, state: &SharedBotUiState, cfg: &AppConfig, dt: f32) {
    let packs: Vec<String> = cfg.agents.iter().map(|a| cfg.visuals.pack_for(&a.id)).collect();
    let phase = UI_DIORAMA.with(|cell| {
        let mut eng = cell.borrow_mut();
        eng.ensure_count(cfg.agents.len());
        for (i, ag) in cfg.agents.iter().enumerate() {
            let (status, _, _, _) = status_for_agent(ag, state);
            eng.sync_status(i, status, &packs[i]);
        }
        if dt > 0.0 {
            eng.tick(dt, &packs);
        }
        eng.anim_phase
    });
    ui.set_anim_phase(phase);
    apply_bots_to_ui(ui, state, cfg);
}

pub fn apply_bots_to_ui(ui: &MainWindow, state: &SharedBotUiState, cfg: &AppConfig) {
    let is_night = ui.get_is_night();
    let shirt_hue = Some(cfg.visuals.default_shirt_hue);

    let items: Vec<BotItem> = UI_DIORAMA.with(|d_cell| {
        let mut eng = d_cell.borrow_mut();
        eng.ensure_count(cfg.agents.len());
        UI_SPRITES.with(|s_cell| {
            let mut lib = s_cell.borrow_mut();
            cfg.agents.iter().enumerate().map(|(idx, ag)| {
                let pack = cfg.visuals.pack_for(&ag.id);
                let lay = diorama::room_layout(&pack);
                let (status, last, next, is_hermes) = status_for_agent(ag, state);
                eng.sync_status(idx, status, &pack);
                let vis = eng.visual_for(idx, &pack);
                let scene_state = if vis.is_sleeping { "sleep" } else if vis.is_working { "work" } else { "empty" };
                let (rm_img, integrated) = lib.get_scene_room(&pack, is_night, scene_state, vis.frame_idx, shirt_hue);
                let lighting = if !is_night { 0 } else if vis.is_working { 2 } else { 1 };
                let sp_img = if integrated {
                    None
                } else {
                    lib.get_pose_frame(&pack, vis.pose, vis.frame_idx, shirt_hue, vis.flip_x, lighting)
                };

                BotItem {
                    bot_idx: idx as i32,
                    id: ag.id.clone().into(), name: ag.name.clone().into(),
                    room: ag.room.clone().into(), role: ag.role.clone().into(),
                    status: status.into(), last_run: last.into(), next_run: next.into(),
                    accent: accent_for_pack(&pack), is_hermes, pack_id: pack.into(),
                    has_sprite: sp_img.is_some(), sprite: sp_img.unwrap_or_else(Image::default),
                    has_room_bg: rm_img.is_some(), room_bg: rm_img.unwrap_or_else(Image::default),
                    pos_x_frac: vis.x, pos_y_frac: vis.y,
                    scale_frac: vis.scale_frac, hop_frac: vis.hop_frac, sway_frac: vis.sway_frac,
                    shadow_visible: vis.shadow_visible, shadow_scale: vis.shadow_scale,
                    is_sleeping: vis.is_sleeping, is_working: vis.is_working,
                    emote_text: vis.emote_text.into(),
                    win_x: lay.win_rect.0, win_y: lay.win_rect.1, win_w: lay.win_rect.2, win_h: lay.win_rect.3,
                    lamp_x: lay.lamp_pos.0, lamp_y: lay.lamp_pos.1,
                    mug_x: lay.mug_pos.0, mug_y: lay.mug_pos.1,
                }
            }).collect()
        })
    });

    let count = items.len();
    let split = match count {
        0..=2 => count,
        3..=4 => 2,
        _ => 3,
    };
    let top_items = items[..split].to_vec();
    let bottom_items = items[split..].to_vec();

    ui.set_agent_count(count as i32);
    ui.set_can_add_agent(count < MAX_AGENTS);
    ui.set_bots(ModelRc::from(Rc::new(VecModel::from(items))));
    ui.set_top_bots(ModelRc::from(Rc::new(VecModel::from(top_items))));
    ui.set_bottom_bots(ModelRc::from(Rc::new(VecModel::from(bottom_items))));
}

pub fn apply_agents_and_logs(ui: &MainWindow, state: &SharedBotUiState, cfg: &AppConfig) {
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

    let hue = Some(cfg.visuals.default_shirt_hue);
    let cards: Vec<AgentCardItem> = UI_SPRITES.with(|cell| {
        let mut lib = cell.borrow_mut();
        cfg.agents.iter().enumerate().map(|(idx, ag)| {
            let pack = cfg.visuals.pack_for(&ag.id);
            let (status, _, _, _) = status_for_agent(ag, state);
            let sp = lib.get_pose_frame(&pack, "default", 0, hue, false, 0);
            let (model, sched, desc, pipe) = match ag.kind.as_str() {
                "trackerpro" => (
                    "Playwright + AI Router", "Polled every 30s",
                    "Tracks product prices on Oracle Cloud Ubuntu using Playwright, ZenRows, and multi-tier AI extraction.",
                    "systemd -> trackerbot.service -> Discord alerts",
                ),
                "kalshi" => (
                    "Groq + v2 Quant", "Polled every 30s",
                    "Automated Kalshi daily high-temperature weather trader with SQLite journaling and v2 edge guardrails.",
                    "writes -> kalshi_live_journal.db & trader.log",
                ),
                _ => (
                    "Ollama / Hermes", "Auto-wake (5m sleep)",
                    "Local assistant with live Windows PC and Oracle VPS telemetry injected into every chat turn.",
                    "routes -> Localhost :8642 (Hermes Gateway)",
                ),
            };
            AgentCardItem {
                idx: idx as i32, id: ag.id.clone().into(), name: ag.name.clone().into(),
                room: ag.room.clone().into(), role: ag.role.clone().into(),
                model_name: model.into(), schedule: sched.into(), status: status.into(),
                description: desc.into(), pipeline_note: pipe.into(),
                accent: accent_for_pack(&pack),
                has_sprite: sp.is_some(), sprite: sp.unwrap_or_else(Image::default),
            }
        }).collect()
    });
    ui.set_agent_cards(ModelRc::from(Rc::new(VecModel::from(cards))));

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

    let filtered: Vec<LogEntry> = if filter == "All" { entries } else { entries.into_iter().filter(|e| e.source.as_str() == filter).collect() };
    ui.set_log_entries(ModelRc::from(Rc::new(VecModel::from(filtered))));
}

pub fn build_pack_rows(cfg: &AppConfig) -> ModelRc<PackRow> {
    let pack_count = UI_SPRITES.with(|c| c.borrow().list_packs().len() as i32);
    let can_remove = cfg.agents.len() > 1;
    let rows: Vec<PackRow> = cfg.agents.iter().map(|ag| {
        let p = cfg.visuals.pack_for(&ag.id);
        PackRow {
            bot_id: ag.id.clone().into(), bot_name: ag.name.clone().into(),
            pack_name: p.clone().into(), pack_count,
            is_default_pack: p.eq_ignore_ascii_case("default"),
            can_remove,
        }
    }).collect();
    ModelRc::from(Rc::new(VecModel::from(rows)))
}

pub fn agent_meta_by_index(cfg: &AppConfig, idx: i32) -> (String, String, String, String, String) {
    let ag = cfg.agents.get(idx.max(0) as usize).or_else(|| cfg.agents.first());
    if let Some(a) = ag {
        let hint = match a.kind.as_str() {
            "trackerpro" => "Live TrackerPro DB rows & journalctl logs attached",
            "kalshi" => "Live Kalshi v2 journal rows & trader.log attached",
            _ => "Live PC & VPS overview attached",
        };
        (a.id.clone(), a.name.clone(), a.room.clone(), hint.to_string(), a.kind.clone())
    } else {
        ("developer".into(), "Developer".into(), "Coding Lab".into(), "Live PC & VPS overview attached".into(), "hermes".into())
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


