mod app_state;
mod bots_ssh;
mod config;
mod gpu_amd;
mod hermes_manager;
mod sprites;
mod sysmon;
mod window;
mod workers;

use app_state::{
    apply_bots_to_ui, assets_status_text, bot_meta_by_index, build_wardrobe_rows,
    clear_sprite_cache, cycle_name, has_any_anim, list_outfits, list_room_themes, to_slint_chat,
    SharedBotUiState,
};
use chrono::Local;
use hermes_manager::HermesManager;
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize, SharedString, Timer, TimerMode};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

slint::include_modules!();

fn apply_top_monitor(w: &MainWindow) {
    if let Some(m) = window::find_top_monitor() {
        w.window().set_position(PhysicalPosition::new(m.left, m.top));
        w.window().set_size(PhysicalSize::new(
            m.width as u32,
            (m.height - 40).max(620) as u32,
        ));
        w.window().set_maximized(true);
        w.set_monitor_info(SharedString::from(format!(
            "Top monitor snapped ({}x{} at {}, {})",
            m.width, m.height, m.left, m.top
        )));
    } else {
        w.set_monitor_info(SharedString::from("Primary display (default window size)"));
    }
}

fn main() {
    let data_dir = PathBuf::from("data");
    let config_path = data_dir.join("config.toml");
    let db_path = data_dir.join("hq.db");

    let cfg = Arc::new(Mutex::new(config::load_or_create_config(&config_path)));
    let _ = config::init_database(&db_path);

    let hermes = {
        let c = cfg.lock().unwrap();
        HermesManager::new(
            c.hermes.api_base_url.clone(),
            c.hermes.idle_sleep_seconds,
            c.hermes.pin_awake,
        )
    };

    let shared_bots = Arc::new(Mutex::new(SharedBotUiState::default()));
    let pc_summary = Arc::new(Mutex::new("PC Telemetry: warming up...".to_string()));
    let selected_bot_idx = Arc::new(Mutex::new(0i32));
    let sort_by_mem = Arc::new(Mutex::new(false));
    let anim_frame = Rc::new(Cell::new(0usize));

    let ui = MainWindow::new().expect("Failed to initialize Slint MainWindow");
    {
        let c = cfg.lock().unwrap();
        ui.set_auto_theme(c.theme.auto_switch);
        ui.set_pin_awake(c.hermes.pin_awake);
        ui.set_is_night(config::is_night_hour(
            config::current_local_hour(),
            c.theme.day_start_hour,
            c.theme.day_end_hour,
        ));
        ui.set_wardrobe_rows(build_wardrobe_rows(&c.visuals));
        let st = shared_bots.lock().unwrap().clone();
        apply_bots_to_ui(&ui, &st, &c.visuals, 0);
        ui.set_vps_status(SharedString::from(st.vps.connection_note));
    }
    ui.set_start_at_login(window::is_startup_enabled());
    ui.set_assets_status(assets_status_text());
    ui.set_chat_messages(to_slint_chat(hermes.get_display_history("developer", "Developer")));
    apply_top_monitor(&ui);

    // Check once if Hermes is already running externally
    {
        let h = hermes.clone();
        std::thread::spawn(move || h.sync_initial_state());
    }

    // Theme & window callbacks
    {
        let (w, bots, c, f) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), anim_frame.clone());
        ui.on_toggle_theme(move || {
            if let Some(u) = w.upgrade() {
                u.set_is_night(!u.get_is_night());
                apply_bots_to_ui(&u, &bots.lock().unwrap().clone(), &c.lock().unwrap().visuals, f.get());
            }
        });
    }
    {
        let (w, c, p) = (ui.as_weak(), cfg.clone(), config_path.clone());
        ui.on_toggle_auto_theme(move || {
            if let Some(u) = w.upgrade() {
                let next = !u.get_auto_theme();
                u.set_auto_theme(next);
                let mut g = c.lock().unwrap();
                g.theme.auto_switch = next;
                config::save_config(&g, &p);
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_toggle_startup(move || {
            if let Some(u) = w.upgrade() {
                let target = !u.get_start_at_login();
                if window::set_startup_enabled(target).is_ok() {
                    u.set_start_at_login(target);
                }
            }
        });
    }
    {
        let (w, c, p, h) = (ui.as_weak(), cfg.clone(), config_path.clone(), hermes.clone());
        ui.on_toggle_pin_awake(move || {
            if let Some(u) = w.upgrade() {
                let next = !u.get_pin_awake();
                u.set_pin_awake(next);
                h.set_pin_awake(next);
                let mut g = c.lock().unwrap();
                g.hermes.pin_awake = next;
                config::save_config(&g, &p);
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_snap_top_monitor(move || {
            if let Some(u) = w.upgrade() {
                apply_top_monitor(&u);
            }
        });
    }

    // Asset & wardrobe callbacks
    {
        let (w, bots, c, f) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), anim_frame.clone());
        ui.on_reload_assets(move || {
            clear_sprite_cache();
            if let Some(u) = w.upgrade() {
                let vis = c.lock().unwrap().visuals.clone();
                apply_bots_to_ui(&u, &bots.lock().unwrap().clone(), &vis, f.get());
                u.set_wardrobe_rows(build_wardrobe_rows(&vis));
                u.set_assets_status(assets_status_text());
            }
        });
    }
    {
        let (w, bots, c, p, f) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), config_path.clone(), anim_frame.clone());
        ui.on_cycle_outfit(move |bot_id, delta| {
            let id = bot_id.to_string();
            let vis = {
                let mut g = c.lock().unwrap();
                let next = cycle_name(&list_outfits(&id), &g.visuals.outfit_for(&id), delta);
                g.visuals.bot_outfits.insert(id, next);
                config::save_config(&g, &p);
                g.visuals.clone()
            };
            if let Some(u) = w.upgrade() {
                apply_bots_to_ui(&u, &bots.lock().unwrap().clone(), &vis, f.get());
                u.set_wardrobe_rows(build_wardrobe_rows(&vis));
            }
        });
    }
    {
        let (w, bots, c, p, f) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), config_path.clone(), anim_frame.clone());
        ui.on_cycle_room(move |bot_id, delta| {
            let id = bot_id.to_string();
            let vis = {
                let mut g = c.lock().unwrap();
                let next = cycle_name(&list_room_themes(), &g.visuals.room_for(&id), delta);
                g.visuals.room_themes.insert(id, next);
                config::save_config(&g, &p);
                g.visuals.clone()
            };
            if let Some(u) = w.upgrade() {
                apply_bots_to_ui(&u, &bots.lock().unwrap().clone(), &vis, f.get());
                u.set_wardrobe_rows(build_wardrobe_rows(&vis));
            }
        });
    }

    // VPS, Chat & PC Monitor callbacks
    {
        let (w, p, c, bots) = (ui.as_weak(), config_path.clone(), cfg.clone(), shared_bots.clone());
        ui.on_poll_vps_now(move || {
            if let Some(u) = w.upgrade() {
                u.set_vps_status(SharedString::from("Oracle VPS: polling..."));
            }
            workers::spawn_vps_poll_once(w.clone(), p.clone(), c.clone(), bots.clone());
        });
    }
    {
        let (w, sel, h) = (ui.as_weak(), selected_bot_idx.clone(), hermes.clone());
        ui.on_select_bot(move |idx| {
            let (id, name, room, hint) = bot_meta_by_index(idx);
            *sel.lock().unwrap() = idx;
            if let Some(u) = w.upgrade() {
                u.set_selected_bot_idx(idx);
                u.set_selected_bot_name(name.into());
                u.set_selected_bot_room(room.into());
                u.set_chat_context_hint(hint.into());
                u.set_chat_messages(to_slint_chat(h.get_display_history(id, name)));
                u.set_drawer_open(true);
            }
        });
    }
    {
        let (w, sel, h, bots, pc) = (ui.as_weak(), selected_bot_idx.clone(), hermes.clone(), shared_bots.clone(), pc_summary.clone());
        ui.on_send_chat(move |msg| {
            let trimmed = msg.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            let (bot_id, bot_name, _, _) = bot_meta_by_index(*sel.lock().unwrap());
            h.push_user_message(bot_id, &trimmed);
            if let Some(u) = w.upgrade() {
                u.set_chat_messages(to_slint_chat(h.get_display_history(bot_id, bot_name)));
            }
            let live_context = {
                let st = bots.lock().unwrap();
                match bot_id {
                    "trackerpro" => st.vps.trackerpro.context_summary.clone(),
                    "kalshi" => st.vps.kalshi.context_summary.clone(),
                    _ => format!("{}\n\n{}", pc.lock().unwrap(), st.vps.format_overview()),
                }
            };
            workers::spawn_chat_turn(w.clone(), h.clone(), sel.clone(), bot_id, bot_name, trimmed, live_context);
        });
    }
    {
        let (w, flag) = (ui.as_weak(), sort_by_mem.clone());
        ui.on_set_sort_mode(move |mode| {
            *flag.lock().unwrap() = mode.as_str() == "mem";
            if let Some(u) = w.upgrade() {
                u.set_sort_mode(mode);
            }
        });
    }

    // Background workers
    workers::spawn_hermes_watchdog(ui.as_weak(), hermes.clone(), cfg.clone(), shared_bots.clone());
    workers::spawn_vps_poller(ui.as_weak(), config_path.clone(), cfg.clone(), shared_bots.clone());
    workers::spawn_sysmon_worker(ui.as_weak(), sort_by_mem.clone(), pc_summary.clone());

    // 12 FPS UI tick (~83ms): 4 FPS animations, bob, clock, auto-theme
    let anim_timer = Timer::default();
    let tick_counter = Rc::new(Cell::new(0u32));
    {
        let (w, c, ticks, bots, frame) = (ui.as_weak(), cfg.clone(), tick_counter.clone(), shared_bots.clone(), anim_frame.clone());
        anim_timer.start(TimerMode::Repeated, Duration::from_millis(83), move || {
            let t = ticks.get().wrapping_add(1);
            ticks.set(t);
            let Some(u) = w.upgrade() else { return; };

            if t % 6 == 0 {
                u.set_bob_up(!u.get_bob_up());
            }
            let mut theme_flipped = false;
            if t % 12 == 0 {
                u.set_clock_text(SharedString::from(Local::now().format("%I:%M %p").to_string()));
                let g = c.lock().unwrap();
                if g.theme.auto_switch {
                    let night = config::is_night_hour(config::current_local_hour(), g.theme.day_start_hour, g.theme.day_end_hour);
                    if u.get_is_night() != night {
                        u.set_is_night(night);
                        theme_flipped = true;
                    }
                }
            }
            let anim_step = (t % 3 == 0) && has_any_anim();
            if theme_flipped || anim_step {
                let next_f = if anim_step {
                    let nf = frame.get().wrapping_add(1);
                    frame.set(nf);
                    nf
                } else {
                    frame.get()
                };
                apply_bots_to_ui(&u, &bots.lock().unwrap().clone(), &c.lock().unwrap().visuals, next_f);
            }
        });
    }

    let _ = ui.run();
    hermes.shutdown_on_exit();
}
