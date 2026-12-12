use crate::bots_ssh::VpsSnapshot;
use crate::config::{AgentConfig, AppConfig, MAX_AGENTS};
use crate::connections::CustomSshStatus;
use crate::diorama::{self, DioramaEngine};
use crate::hermes_manager::DisplayChatMsg;
use crate::sprites::SpriteLibrary;
use crate::{AgentCardItem, BotItem, ChatMsg, LogEntry, MainWindow, PackRow};
use slint::{Color, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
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
    pub custom_ssh: HashMap<String, CustomSshStatus>,
}

impl Default for SharedBotUiState {
    fn default() -> Self {
        Self {
            hermes_status: "SLEEPING".to_string(),
            hermes_last: "Idle".to_string(),
            hermes_next: "Auto-wake on chat".to_string(),
            vps: VpsSnapshot::default(),
            custom_ssh: HashMap::new(),
        }
    }
}

pub fn clear_sprite_cache() { UI_SPRITES.with(|c| c.borrow_mut().clear_cache()); }
pub fn list_packs() -> Vec<String> { UI_SPRITES.with(|c| c.borrow().list_packs()) }
pub fn list_user_avatars() -> Vec<String> { UI_SPRITES.with(|c| c.borrow().list_user_avatars()) }
pub fn set_log_filter(filter: &str) { UI_LOG_FILTER.with(|c| *c.borrow_mut() = filter.to_string()); }
pub fn trigger_bot_greet(idx: usize) { UI_DIORAMA.with(|d| d.borrow_mut().trigger_greet(idx)); }

pub fn get_pack_avatar_img(pack: &str, shirt_hsv: Option<(f32, f32, f32)>) -> Option<Image> {
    UI_SPRITES.with(|c| c.borrow_mut().get_pack_avatar(pack, shirt_hsv))
}

pub fn get_pack_preview_room_img(pack: &str, is_night: bool, shirt_hsv: Option<(f32, f32, f32)>) -> Option<Image> {
    UI_SPRITES.with(|c| c.borrow_mut().get_scene_room(pack, is_night, "work", 0, shirt_hsv).0)
}

pub fn get_user_avatar_exact_img(filename: &str) -> Option<Image> {
    UI_SPRITES.with(|c| c.borrow_mut().get_user_avatar_exact(filename))
}

pub fn assets_status_text() -> SharedString {
    let (files, packs) = UI_SPRITES.with(|c| c.borrow().summary_counts());
    SharedString::from(format!("Assets: {} image(s) across {} pack(s)", files, packs))
}

pub fn apply_profile_to_ui(ui: &MainWindow, cfg: &AppConfig) {
    let name = if cfg.profile.display_name.trim().is_empty() { "You" } else { cfg.profile.display_name.trim() };
    let initial = name.chars().next().unwrap_or('Y').to_uppercase().to_string();
    let img = UI_SPRITES.with(|c| c.borrow_mut().get_user_avatar(&cfg.profile.avatar_file));
    ui.set_user_name(SharedString::from(name));
    ui.set_user_initial(SharedString::from(initial));
    ui.set_has_user_avatar(img.is_some());
    ui.set_user_avatar(img.unwrap_or_else(Image::default));
}

pub fn apply_selected_bot_avatar(ui: &MainWindow, cfg: &AppConfig, idx: i32) {
    let (id, _, _, _, _) = agent_meta_by_index(cfg, idx);
    let pack = cfg.visuals.pack_for(&id);
    let hsv = Some(cfg.visuals.shirt_hsv());
    let av = UI_SPRITES.with(|c| c.borrow_mut().get_pack_avatar(&pack, hsv));
    ui.set_selected_bot_has_avatar(av.is_some());
    ui.set_selected_bot_avatar(av.unwrap_or_else(Image::default));
}

fn status_for_agent<'a>(agent: &AgentConfig, state: &'a SharedBotUiState) -> (&'a str, &'a str, &'a str, bool) {
    match agent.kind.as_str() {
        "trackerpro" => (&state.vps.trackerpro.status, &state.vps.trackerpro.last_run, &state.vps.trackerpro.next_run, false),
        "kalshi" => (&state.vps.kalshi.status, &state.vps.kalshi.last_run, &state.vps.kalshi.next_run, false),
        "ssh_server" => {
            if let Some(st) = state.custom_ssh.get(&agent.id) {
                (&st.status, &st.last_run, &st.next_run, false)
            } else {
                ("IDLE", "Pending poll", "Every 30s", false)
            }
        }
        "openclaw" | "ollama" => ("ACTIVE", "Connected", "On-demand", false),
        "builtin" => ("ACTIVE", "Ready", "On-demand", false),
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
    let shirt_hsv = Some(cfg.visuals.shirt_hsv());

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
                let (rm_img, integrated) = lib.get_scene_room(&pack, is_night, scene_state, vis.frame_idx, shirt_hsv);
                let lighting = if !is_night { 0 } else if vis.is_working { 2 } else { 1 };
                let sp_img = if integrated {
                    None
                } else {
                    lib.get_pose_frame(&pack, vis.pose, vis.frame_idx, shirt_hsv, vis.flip_x, lighting)
                };
                let av_img = lib.get_pack_avatar(&pack, shirt_hsv);

                BotItem {
                    bot_idx: idx as i32,
                    id: ag.id.clone().into(), name: ag.name.clone().into(),
                    room: ag.room.clone().into(), role: ag.role.clone().into(),
                    status: status.into(), last_run: last.into(), next_run: next.into(),
                    accent: accent_for_pack(&pack), is_hermes, pack_id: pack.into(),
                    has_avatar: av_img.is_some(), avatar: av_img.unwrap_or_else(Image::default),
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
    let split = match count { 0..=2 => count, 3..=4 => 2, _ => 3 };
    let top_items = items[..split].to_vec();
    let bottom_items = items[split..].to_vec();

    ui.set_agent_count(count as i32);
    ui.set_can_add_agent(count < MAX_AGENTS);
    ui.set_bots(ModelRc::from(Rc::new(VecModel::from(items))));
    ui.set_top_bots(ModelRc::from(Rc::new(VecModel::from(top_items))));
    ui.set_bottom_bots(ModelRc::from(Rc::new(VecModel::from(bottom_items))));
}

pub fn apply_agents_and_logs(ui: &MainWindow, state: &SharedBotUiState, cfg: &AppConfig) {
    let any_custom_ok = state.custom_ssh.values().any(|s| s.status == "ACTIVE");
    let connected = state.vps.connection_note.contains("connected") || any_custom_ok;
    ui.set_vps_live(connected);
    let subtitle = if connected {
        "Oracle-VPS & Localhost"
    } else if state.vps.connection_note.contains("set [vps]") && state.custom_ssh.is_empty() {
        "Localhost"
    } else {
        "Oracle-VPS (retrying) & Localhost"
    };
    ui.set_live_subtitle(SharedString::from(subtitle));

    let hsv = Some(cfg.visuals.shirt_hsv());
    let cards: Vec<AgentCardItem> = UI_SPRITES.with(|cell| {
        let mut lib = cell.borrow_mut();
        cfg.agents.iter().enumerate().map(|(idx, ag)| {
            let pack = cfg.visuals.pack_for(&ag.id);
            let (status, _, _, _) = status_for_agent(ag, state);
            let sp = lib.get_pack_avatar(&pack, hsv);
            let (model, sched, desc, pipe): (String, String, String, String) = match ag.kind.as_str() {
                "trackerpro" => (
                    "Playwright + AI Router".into(), "Polled every 30s".into(),
                    "Tracks product prices on Oracle Cloud Ubuntu using Playwright, ZenRows, and multi-tier AI extraction.".into(),
                    "systemd -> trackerbot.service -> Discord alerts".into(),
                ),
                "kalshi" => (
                    "Groq + v2 Quant".into(), "Polled every 30s".into(),
                    "Automated Kalshi daily high-temperature weather trader with SQLite journaling and v2 edge guardrails.".into(),
                    "writes -> kalshi_live_journal.db & trader.log".into(),
                ),
                "ollama" => (
                    if ag.model_name.is_empty() { "Local Ollama".into() } else { ag.model_name.clone() },
                    "Offline / Local".into(),
                    "Connected local Ollama model running privately on your PC with workspace tool actions.".into(),
                    format!("ollama -> {}", if ag.endpoint_url.is_empty() { "http://127.0.0.1:11434/v1" } else { &ag.endpoint_url }),
                ),
                "openclaw" => (
                    if ag.model_name.is_empty() { "OpenClaw Agent".into() } else { ag.model_name.clone() },
                    "On-demand".into(),
                    "Connected OpenClaw agent with direct chat and Miffy HQ workspace tool actions.".into(),
                    format!("gateway -> {}", if ag.endpoint_url.is_empty() { "http://127.0.0.1:18789/v1" } else { &ag.endpoint_url }),
                ),
                "ssh_server" => (
                    "SSH Server Monitor".into(), "Polled every 30s".into(),
                    format!("Monitors {} on {} and feeds live server logs into chat.", if ag.service_name.is_empty() { "host uptime" } else { &ag.service_name }, &ag.ssh_host),
                    format!("ssh -> {} ({})", &ag.ssh_host, if ag.service_name.is_empty() { "uptime" } else { &ag.service_name }),
                ),
                "builtin" => (
                    if cfg.assistant.provider == "ollama" { cfg.assistant.ollama_model.clone() } else { cfg.assistant.groq_model.clone() },
                    "Always Ready".into(),
                    "Built-in workspace companion that manages your Tasks, Calendar, Exam Radar, and Study Timer.".into(),
                    format!("provider -> {} (in-app tools enabled)", cfg.assistant.provider),
                ),
                _ => (
                    if ag.model_name.is_empty() { "Ollama / Hermes".into() } else { ag.model_name.clone() },
                    "Auto-wake (5m sleep)".into(),
                    "Local assistant with live Windows PC and server telemetry injected into every chat turn.".into(),
                    format!("routes -> {}", if ag.endpoint_url.is_empty() { "Localhost :8642 (Hermes Gateway)" } else { &ag.endpoint_url }),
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
            { "ERROR" } else if low.contains("status: active") || low.contains(": active") { "OK" } else { "INFO" };
            out.push(LogEntry { source: src.into(), level: level.into(), message: clean.into() });
        }
    };
    push_ctx("TrackerPro", &state.vps.trackerpro.context_summary, &mut entries);
    push_ctx("Kalshi v2", &state.vps.kalshi.context_summary, &mut entries);
    for ag in &cfg.agents {
        if ag.kind == "ssh_server" {
            if let Some(st) = state.custom_ssh.get(&ag.id) {
                push_ctx(&ag.name, &st.summary, &mut entries);
            }
        }
    }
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
    } else if filter == "System" {
        entries.into_iter().filter(|e| e.source.as_str() == "System" || !matches!(e.source.as_str(), "TrackerPro" | "Kalshi v2" | "Hermes")).collect()
    } else {
        entries.into_iter().filter(|e| e.source.as_str() == filter).collect()
    };
    ui.set_log_entries(ModelRc::from(Rc::new(VecModel::from(filtered))));
}

pub fn build_pack_rows(cfg: &AppConfig) -> ModelRc<PackRow> {
    let pack_count = UI_SPRITES.with(|c| c.borrow().list_packs().len() as i32);
    let can_remove = !cfg.agents.is_empty();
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
            "ssh_server" => "Live SSH service status & recent logs attached",
            "openclaw" => "Connected via OpenClaw Gateway + workspace tools",
            "builtin" => "Built-in AI • Can add Tasks, Exams, Events & Timer",
            _ => "Live PC & VPS overview attached",
        };
        (a.id.clone(), a.name.clone(), a.room.clone(), hint.to_string(), a.kind.clone())
    } else {
        ("developer".into(), "Developer".into(), "Coding Lab".into(), "Live PC & VPS overview attached".into(), "builtin".into())
    }
}

pub fn split_thought(raw: &str) -> (String, String) {
    if let (Some(s), Some(e)) = (raw.find("<think>"), raw.find("</think>")) {
        if e > s + 7 {
            let thought = raw[s + 7..e].trim().to_string();
            let mut body = String::new();
            body.push_str(raw[..s].trim());
            let after = raw[e + 8..].trim();
            if !body.is_empty() && !after.is_empty() { body.push_str("\n\n"); }
            body.push_str(after);
            return (thought, body);
        }
    }
    (String::new(), raw.trim().to_string())
}

pub fn to_slint_chat(items: Vec<DisplayChatMsg>) -> ModelRc<ChatMsg> {
    let converted: Vec<ChatMsg> = items.into_iter().map(|m| {
        let (thought, body) = if m.is_user { (String::new(), m.text) } else { split_thought(&m.text) };
        let low = body.to_lowercase();
        let is_alert = !m.is_user && (low.starts_with("error") || low.starts_with("ai error") || low.contains("unreachable") || low.contains("failed to connect") || low.contains("offline"));
        ChatMsg {
            sender: SharedString::from(m.sender),
            text: SharedString::from(body),
            is_user: m.is_user,
            thought: SharedString::from(thought),
            is_alert,
        }
    }).collect();
    ModelRc::from(Rc::new(VecModel::from(converted)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_thought_extracts_reasoning_block() {
        let (th, body) = split_thought("<think>Checking CPU load</think>\nEverything looks healthy.");
        assert_eq!(th, "Checking CPU load");
        assert_eq!(body, "Everything looks healthy.");
    }
}


