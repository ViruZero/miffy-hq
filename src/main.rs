mod app_state;
mod audio_player;
mod bots_ssh;
mod calendar;
mod calendar_sync;
mod config;
mod gpu_amd;
mod hermes_manager;
mod holidays;
mod sprites;
mod sticky_wall;
mod study;
mod sysmon;
mod task_mgr;
mod tasks;
mod window;
mod workers;

use app_state::{
    apply_agents_and_logs, apply_bots_to_ui, assets_status_text, bot_meta_by_index,
    build_pack_rows, clear_sprite_cache, cycle_name, has_any_anim, list_packs, set_log_filter,
    to_slint_chat, SharedBotUiState,
};
use calendar::CalendarController;
use chrono::Local;
use hermes_manager::HermesManager;
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize, SharedString, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sticky_wall::StickyController;
use study::StudyController;
use tasks::TasksController;

slint::include_modules!();

fn apply_top_monitor(w: &MainWindow) {
    if let Some(m) = window::find_top_monitor() {
        w.window().set_position(PhysicalPosition::new(m.left, m.top));
        w.window().set_size(PhysicalSize::new(m.width as u32, (m.height - 40).max(620) as u32));
        w.window().set_maximized(true);
        w.set_monitor_info(SharedString::from(format!("Top monitor snapped ({}x{} at {}, {})", m.width, m.height, m.left, m.top)));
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
        HermesManager::new(c.hermes.api_base_url.clone(), c.hermes.idle_sleep_seconds, c.hermes.pin_awake)
    };

    let shared_bots = Arc::new(Mutex::new(SharedBotUiState::default()));
    let pc_summary = Arc::new(Mutex::new("PC Telemetry: warming up...".to_string()));
    let selected_bot_idx = Arc::new(Mutex::new(0i32));
    let sort_mode = Arc::new(Mutex::new("cpu".to_string()));
    let proc_filter = Arc::new(Mutex::new(String::new()));
    let anim_frame = Rc::new(Cell::new(0usize));
    let slow_tick = Rc::new(Cell::new(0u32));

    let study_ctrl = Rc::new(RefCell::new(StudyController::new(db_path.clone(), PathBuf::from("assets"))));
    let cal_ctrl = Rc::new(RefCell::new(CalendarController::new(db_path.clone())));
    let tasks_ctrl = Rc::new(RefCell::new(TasksController::new(db_path.clone())));
    let sticky_ctrl = Rc::new(RefCell::new(StickyController::new(db_path.clone())));

    let ui = MainWindow::new().expect("Failed to initialize Slint MainWindow");
    {
        let c = cfg.lock().unwrap();
        ui.set_auto_theme(c.theme.auto_switch);
        ui.set_pin_awake(c.hermes.pin_awake);
        ui.set_shirt_hue(c.visuals.default_shirt_hue);
        ui.set_is_night(config::is_night_hour(config::current_local_hour(), c.theme.day_start_hour, c.theme.day_end_hour));
        ui.set_pack_rows(build_pack_rows(&c.visuals));
        let st = shared_bots.lock().unwrap().clone();
        apply_bots_to_ui(&ui, &st, &c.visuals, 0, 0);
        apply_agents_and_logs(&ui, &st, &c.visuals);
        ui.set_vps_status(SharedString::from(st.vps.connection_note));
    }
    study_ctrl.borrow_mut().apply_to_ui(&ui);
    cal_ctrl.borrow().apply_to_ui(&ui);
    tasks_ctrl.borrow().apply_to_ui(&ui);
    sticky_ctrl.borrow().attach_models(&ui);
    ui.set_start_at_login(window::is_startup_enabled());
    ui.set_assets_status(assets_status_text());
    ui.set_chat_messages(to_slint_chat(hermes.get_display_history("developer", "Developer")));
    apply_top_monitor(&ui);

    { let h = hermes.clone(); std::thread::spawn(move || h.sync_initial_state()); }

    study::wire_callbacks(&ui, &study_ctrl);
    tasks::wire_callbacks(&ui, &tasks_ctrl);
    sticky_wall::wire_callbacks(&ui, &sticky_ctrl);
    {
        let tc = tasks_ctrl.clone();
        calendar::wire_callbacks(&ui, &cal_ctrl, Rc::new(move |u| tc.borrow().apply_to_ui(u)), db_path.clone());
    }

    // Theme & window callbacks
    {
        let (w, bots, c, f, s, st) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), anim_frame.clone(), slow_tick.clone(), study_ctrl.clone());
        ui.on_toggle_theme(move || {
            if let Some(u) = w.upgrade() {
                u.set_is_night(!u.get_is_night());
                apply_bots_to_ui(&u, &bots.lock().unwrap().clone(), &c.lock().unwrap().visuals, f.get(), s.get());
                st.borrow_mut().apply_to_ui(&u);
            }
        });
    }
    {
        let (w, c, p) = (ui.as_weak(), cfg.clone(), config_path.clone());
        ui.on_toggle_auto_theme(move || {
            if let Some(u) = w.upgrade() {
                let next = !u.get_auto_theme(); u.set_auto_theme(next);
                let mut g = c.lock().unwrap(); g.theme.auto_switch = next; config::save_config(&g, &p);
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_toggle_startup(move || {
            if let Some(u) = w.upgrade() {
                let next = !u.get_start_at_login();
                if window::set_startup_enabled(next).is_ok() { u.set_start_at_login(next); }
            }
        });
    }
    {
        let (w, c, p, h) = (ui.as_weak(), cfg.clone(), config_path.clone(), hermes.clone());
        ui.on_toggle_pin_awake(move || {
            if let Some(u) = w.upgrade() {
                let next = !u.get_pin_awake(); u.set_pin_awake(next); h.set_pin_awake(next);
                let mut g = c.lock().unwrap(); g.hermes.pin_awake = next; config::save_config(&g, &p);
            }
        });
    }
    { let w = ui.as_weak(); ui.on_snap_top_monitor(move || { if let Some(u) = w.upgrade() { apply_top_monitor(&u); } }); }

    // Assets, packs, shirt hue & logs
    {
        let (w, bots, c, f, s, sc) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), anim_frame.clone(), slow_tick.clone(), study_ctrl.clone());
        ui.on_reload_assets(move || {
            clear_sprite_cache();
            if let Some(u) = w.upgrade() {
                let vis = c.lock().unwrap().visuals.clone();
                let st = bots.lock().unwrap().clone();
                apply_bots_to_ui(&u, &st, &vis, f.get(), s.get());
                apply_agents_and_logs(&u, &st, &vis);
                u.set_pack_rows(build_pack_rows(&vis));
                u.set_assets_status(assets_status_text());
                let mut study = sc.borrow_mut(); study.reload_themes(); study.apply_to_ui(&u);
            }
        });
    }
    {
        let (w, bots, c, p, f, s) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), config_path.clone(), anim_frame.clone(), slow_tick.clone());
        ui.on_cycle_pack(move |bot_id, delta| {
            let id = bot_id.to_string();
            let vis = {
                let mut g = c.lock().unwrap();
                let next = cycle_name(&list_packs(), &g.visuals.pack_for(&id), delta);
                g.visuals.bot_packs.insert(id, next);
                config::save_config(&g, &p);
                g.visuals.clone()
            };
            if let Some(u) = w.upgrade() {
                let st = bots.lock().unwrap().clone();
                apply_bots_to_ui(&u, &st, &vis, f.get(), s.get());
                apply_agents_and_logs(&u, &st, &vis);
                u.set_pack_rows(build_pack_rows(&vis));
            }
        });
    }
    {
        let (w, bots, c, p, f, s) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), config_path.clone(), anim_frame.clone(), slow_tick.clone());
        ui.on_set_shirt_hue(move |hue| {
            let clamped = hue.rem_euclid(360.0);
            let vis = {
                let mut g = c.lock().unwrap();
                g.visuals.default_shirt_hue = clamped;
                config::save_config(&g, &p);
                g.visuals.clone()
            };
            if let Some(u) = w.upgrade() {
                let st = bots.lock().unwrap().clone();
                u.set_shirt_hue(clamped);
                apply_bots_to_ui(&u, &st, &vis, f.get(), s.get());
                apply_agents_and_logs(&u, &st, &vis);
            }
        });
    }
    {
        let (w, bots, c) = (ui.as_weak(), shared_bots.clone(), cfg.clone());
        ui.on_set_log_filter(move |filter| {
            set_log_filter(filter.as_str());
            if let Some(u) = w.upgrade() { apply_agents_and_logs(&u, &bots.lock().unwrap().clone(), &c.lock().unwrap().visuals); }
        });
    }

    // VPS, Chat & Functional Task Manager
    {
        let (w, p, c, bots) = (ui.as_weak(), config_path.clone(), cfg.clone(), shared_bots.clone());
        ui.on_poll_vps_now(move || {
            if let Some(u) = w.upgrade() { u.set_vps_status(SharedString::from("Oracle VPS: polling...")); }
            workers::spawn_vps_poll_once(w.clone(), p.clone(), c.clone(), bots.clone());
        });
    }
    {
        let (w, sel, h) = (ui.as_weak(), selected_bot_idx.clone(), hermes.clone());
        ui.on_select_bot(move |idx| {
            let (id, name, room, hint) = bot_meta_by_index(idx);
            *sel.lock().unwrap() = idx;
            if let Some(u) = w.upgrade() {
                u.set_selected_bot_idx(idx); u.set_selected_bot_name(name.into());
                u.set_selected_bot_room(room.into()); u.set_chat_context_hint(hint.into());
                u.set_chat_messages(to_slint_chat(h.get_display_history(id, name)));
                u.set_drawer_open(true);
            }
        });
    }
    {
        let (w, sel, h, bots, pc) = (ui.as_weak(), selected_bot_idx.clone(), hermes.clone(), shared_bots.clone(), pc_summary.clone());
        ui.on_send_chat(move |msg| {
            let trimmed = msg.trim().to_string();
            if trimmed.is_empty() { return; }
            let (bot_id, bot_name, _, _) = bot_meta_by_index(*sel.lock().unwrap());
            h.push_user_message(bot_id, &trimmed);
            if let Some(u) = w.upgrade() { u.set_chat_messages(to_slint_chat(h.get_display_history(bot_id, bot_name))); }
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
    { let (w, m) = (ui.as_weak(), sort_mode.clone()); ui.on_set_sort_mode(move |v| { *m.lock().unwrap() = v.to_string(); if let Some(u) = w.upgrade() { u.set_sort_mode(v); } }); }
    { let f = proc_filter.clone(); ui.on_set_proc_filter(move |q| { *f.lock().unwrap() = q.to_string(); }); }
    { let w = ui.as_weak(); ui.on_end_process(move |pid, name, force| { if pid > 0 { workers::spawn_end_process(w.clone(), pid as u32, name.to_string(), force); } }); }

    workers::spawn_hermes_watchdog(ui.as_weak(), hermes.clone(), cfg.clone(), shared_bots.clone());
    workers::spawn_vps_poller(ui.as_weak(), config_path.clone(), cfg.clone(), shared_bots.clone());
    workers::spawn_sysmon_worker(ui.as_weak(), sort_mode.clone(), proc_filter.clone(), pc_summary.clone());

    let anim_timer = Timer::default();
    let tick_counter = Rc::new(Cell::new(0u32));
    {
        let (w, c, ticks, bots, frame, slow, sc) = (
            ui.as_weak(), cfg.clone(), tick_counter.clone(),
            shared_bots.clone(), anim_frame.clone(), slow_tick.clone(), study_ctrl.clone(),
        );
        anim_timer.start(TimerMode::Repeated, Duration::from_millis(83), move || {
            let t = ticks.get().wrapping_add(1);
            ticks.set(t);
            let Some(u) = w.upgrade() else { return; };

            if t % 6 == 0 { u.set_bob_up(!u.get_bob_up()); }

            let mut theme_flipped = false;
            if t % 12 == 0 {
                u.set_clock_text(SharedString::from(Local::now().format("%I:%M %p").to_string()));
                { let mut study = sc.borrow_mut(); if study.tick_second() { study.apply_to_ui(&u); } }
                let g = c.lock().unwrap();
                if g.theme.auto_switch {
                    let night = config::is_night_hour(config::current_local_hour(), g.theme.day_start_hour, g.theme.day_end_hour);
                    if u.get_is_night() != night { u.set_is_night(night); theme_flipped = true; }
                }
            }

            let stroll_step = t % 6 == 0;
            if stroll_step { slow.set(slow.get().wrapping_add(1)); }

            let anim_step = (t % 3 == 0) && has_any_anim();
            if theme_flipped || anim_step || stroll_step {
                let next_f = if anim_step { let nf = frame.get().wrapping_add(1); frame.set(nf); nf } else { frame.get() };
                apply_bots_to_ui(&u, &bots.lock().unwrap().clone(), &c.lock().unwrap().visuals, next_f, slow.get());
                if theme_flipped { sc.borrow_mut().apply_to_ui(&u); }
            }
        });
    }

    let _ = ui.run();
    study_ctrl.borrow_mut().shutdown();
    hermes.shutdown_on_exit();
}
