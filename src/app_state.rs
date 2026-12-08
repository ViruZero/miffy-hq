use crate::bots_ssh::VpsSnapshot;
use crate::config::VisualsConfig;
use crate::hermes_manager::DisplayChatMsg;
use crate::sprites::SpriteLibrary;
use crate::{BotItem, ChatMsg, MainWindow, WardrobeRow};
use slint::{Color, Image, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

thread_local! {
    static UI_SPRITES: RefCell<SpriteLibrary> =
        RefCell::new(SpriteLibrary::new(PathBuf::from("assets")));
    static UI_HAS_ANIM: Cell<bool> = const { Cell::new(false) };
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

pub fn has_any_anim() -> bool {
    UI_HAS_ANIM.with(|c| c.get())
}

pub fn clear_sprite_cache() {
    UI_SPRITES.with(|cell| cell.borrow_mut().clear_cache());
}

pub fn list_outfits(bot_id: &str) -> Vec<String> {
    UI_SPRITES.with(|cell| cell.borrow().list_outfits(bot_id))
}

pub fn list_room_themes() -> Vec<String> {
    UI_SPRITES.with(|cell| cell.borrow().list_room_themes())
}

pub fn assets_status_text() -> SharedString {
    let (files, outfits, rooms) = UI_SPRITES.with(|cell| cell.borrow().summary_counts());
    SharedString::from(format!(
        "Assets: {} image(s) | {} outfit pack(s) | {} room theme(s)",
        files, outfits, rooms
    ))
}

pub fn apply_bots_to_ui(
    ui: &MainWindow,
    state: &SharedBotUiState,
    visuals: &VisualsConfig,
    frame_tick: usize,
) {
    let is_night = ui.get_is_night();
    let (items, any_anim) = UI_SPRITES.with(|cell| {
        let mut lib = cell.borrow_mut();
        let specs: [(&str, &str, &str, &str, &str, &str, &str, Color, bool); 5] = [
            (
                "developer", "Developer", "Coding Lab", "Local Hermes Agent",
                &state.hermes_status, &state.hermes_last, &state.hermes_next,
                Color::from_rgb_u8(58, 46, 37), true,
            ),
            (
                "hermes", "Hermes", "Server Room", "Orchestrator Agent",
                &state.hermes_status, &state.hermes_last, &state.hermes_next,
                Color::from_rgb_u8(74, 124, 155), true,
            ),
            (
                "artist", "Artist", "Cozy Cafe Breakroom", "Creative Agent",
                &state.hermes_status, &state.hermes_last, &state.hermes_next,
                Color::from_rgb_u8(229, 152, 179), true,
            ),
            (
                "trackerpro", "TrackerPro", "Price Tracking Desk", "Oracle VPS Bot",
                &state.vps.trackerpro.status, &state.vps.trackerpro.last_run, &state.vps.trackerpro.next_run,
                Color::from_rgb_u8(217, 91, 91), false,
            ),
            (
                "kalshi", "Kalshi v2", "Weather Observatory", "Oracle VPS Bot",
                &state.vps.kalshi.status, &state.vps.kalshi.last_run, &state.vps.kalshi.next_run,
                Color::from_rgb_u8(127, 163, 132), false,
            ),
        ];

        let mut items = Vec::with_capacity(5);
        let mut anim = false;
        for (id, name, room, role, status, last, next, accent, is_hermes) in specs {
            let outfit = visuals.outfit_for(id);
            let theme = visuals.room_for(id);
            let (sp_img, sp_anim) = lib.get_sprite_frame(id, &outfit, status, frame_tick);
            let (rm_img, rm_anim) = lib.get_room_frame(id, &theme, is_night, status, frame_tick);
            anim |= sp_anim || rm_anim;
            items.push(BotItem {
                id: id.into(),
                name: name.into(),
                room: room.into(),
                role: role.into(),
                status: status.into(),
                last_run: last.into(),
                next_run: next.into(),
                accent,
                is_hermes,
                has_sprite: sp_img.is_some(),
                sprite: sp_img.unwrap_or_else(Image::default),
                has_room_bg: rm_img.is_some(),
                room_bg: rm_img.unwrap_or_else(Image::default),
            });
        }
        (items, anim)
    });

    UI_HAS_ANIM.with(|c| c.set(any_anim));
    ui.set_bots(ModelRc::from(Rc::new(VecModel::from(items))));
}

pub fn build_wardrobe_rows(visuals: &VisualsConfig) -> ModelRc<WardrobeRow> {
    let bots = [
        ("developer", "Developer"),
        ("hermes", "Hermes"),
        ("artist", "Artist"),
        ("trackerpro", "TrackerPro"),
        ("kalshi", "Kalshi v2"),
    ];
    let rows: Vec<WardrobeRow> = UI_SPRITES.with(|cell| {
        let lib = cell.borrow();
        let rooms = lib.list_room_themes();
        bots.iter()
            .map(|(id, name)| WardrobeRow {
                bot_id: (*id).into(),
                bot_name: (*name).into(),
                outfit_name: visuals.outfit_for(id).into(),
                outfit_count: lib.list_outfits(id).len() as i32,
                room_name: visuals.room_for(id).into(),
                room_count: rooms.len() as i32,
            })
            .collect()
    });
    ModelRc::from(Rc::new(VecModel::from(rows)))
}

pub fn bot_meta_by_index(idx: i32) -> (&'static str, &'static str, &'static str, &'static str) {
    match idx {
        0 => ("developer", "Developer", "Coding Lab", "Live PC & VPS overview attached"),
        1 => ("hermes", "Hermes", "Server Room", "Live PC & VPS overview attached"),
        2 => ("artist", "Artist", "Cozy Cafe Breakroom", "Live PC & VPS overview attached"),
        3 => ("trackerpro", "TrackerPro", "Price Tracking Desk", "Live TrackerPro DB rows & journalctl logs attached"),
        4 => ("kalshi", "Kalshi v2", "Weather Observatory", "Live Kalshi v2 journal rows & trader.log attached"),
        _ => ("developer", "Developer", "Coding Lab", "Live PC & VPS overview attached"),
    }
}

pub fn to_slint_chat(items: Vec<DisplayChatMsg>) -> ModelRc<ChatMsg> {
    let converted: Vec<ChatMsg> = items
        .into_iter()
        .map(|m| ChatMsg {
            sender: SharedString::from(m.sender),
            text: SharedString::from(m.text),
            is_user: m.is_user,
        })
        .collect();
    ModelRc::from(Rc::new(VecModel::from(converted)))
}

pub fn cycle_name(options: &[String], current: &str, delta: i32) -> String {
    if options.is_empty() {
        return "default".to_string();
    }
    let idx = options
        .iter()
        .position(|o| o.eq_ignore_ascii_case(current))
        .unwrap_or(0) as i32;
    let len = options.len() as i32;
    options[(((idx + delta) % len + len) % len) as usize].clone()
}
