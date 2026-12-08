mod bots_ssh;
mod config;
mod gpu_amd;
mod hermes_manager;
mod sysmon;
mod window;

use bots_ssh::VpsSnapshot;
use chrono::Local;
use hermes_manager::{DisplayChatMsg, HermesManager};
use slint::{
    Color, ComponentHandle, ModelRc, PhysicalPosition, PhysicalSize, SharedString, Timer,
    TimerMode, VecModel,
};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

slint::include_modules!();

#[derive(Clone)]
struct SharedBotUiState {
    hermes_status: String,
    hermes_last: String,
    hermes_next: String,
    vps: VpsSnapshot,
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

fn build_bot_items(state: &SharedBotUiState) -> Vec<BotItem> {
    vec![
        BotItem {
            id: "developer".into(),
            name: "Developer".into(),
            room: "Coding Lab".into(),
            role: "Local Hermes Agent".into(),
            status: state.hermes_status.clone().into(),
            last_run: state.hermes_last.clone().into(),
            next_run: state.hermes_next.clone().into(),
            accent: Color::from_rgb_u8(58, 46, 37),
            is_hermes: true,
        },
        BotItem {
            id: "hermes".into(),
            name: "Hermes".into(),
            room: "Server Room".into(),
            role: "Orchestrator Agent".into(),
            status: state.hermes_status.clone().into(),
            last_run: state.hermes_last.clone().into(),
            next_run: state.hermes_next.clone().into(),
            accent: Color::from_rgb_u8(74, 124, 155),
            is_hermes: true,
        },
        BotItem {
            id: "artist".into(),
            name: "Artist".into(),
            room: "Cozy Cafe Breakroom".into(),
            role: "Creative Agent".into(),
            status: state.hermes_status.clone().into(),
            last_run: state.hermes_last.clone().into(),
            next_run: state.hermes_next.clone().into(),
            accent: Color::from_rgb_u8(229, 152, 179),
            is_hermes: true,
        },
        BotItem {
            id: "trackerpro".into(),
            name: "TrackerPro".into(),
            room: "Price Tracking Desk".into(),
            role: "Oracle VPS Bot".into(),
            status: state.vps.trackerpro.status.clone().into(),
            last_run: state.vps.trackerpro.last_run.clone().into(),
            next_run: state.vps.trackerpro.next_run.clone().into(),
            accent: Color::from_rgb_u8(217, 91, 91),
            is_hermes: false,
        },
        BotItem {
            id: "kalshi".into(),
            name: "Kalshi v2".into(),
            room: "Weather Observatory".into(),
            role: "Oracle VPS Bot".into(),
            status: state.vps.kalshi.status.clone().into(),
            last_run: state.vps.kalshi.last_run.clone().into(),
            next_run: state.vps.kalshi.next_run.clone().into(),
            accent: Color::from_rgb_u8(127, 163, 132),
            is_hermes: false,
        },
    ]
}

fn bot_meta_by_index(idx: i32) -> (&'static str, &'static str, &'static str) {
    match idx {
        0 => ("developer", "Developer", "Coding Lab"),
        1 => ("hermes", "Hermes", "Server Room"),
        2 => ("artist", "Artist", "Cozy Cafe Breakroom"),
        3 => ("trackerpro", "TrackerPro", "Price Tracking Desk"),
        4 => ("kalshi", "Kalshi v2", "Weather Observatory"),
        _ => ("developer", "Developer", "Coding Lab"),
    }
}

fn to_slint_chat(items: Vec<DisplayChatMsg>) -> ModelRc<ChatMsg> {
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
    let ui = MainWindow::new().expect("Failed to initialize Slint MainWindow");

    // Apply initial theme, pin_awake, and startup state
    {
        let c = cfg.lock().unwrap();
        ui.set_auto_theme(c.theme.auto_switch);
        ui.set_pin_awake(c.hermes.pin_awake);
        let night = config::is_night_hour(
            config::current_local_hour(),
            c.theme.day_start_hour,
            c.theme.day_end_hour,
        );
        ui.set_is_night(night);
    }
    ui.set_start_at_login(window::is_startup_enabled());

    // Auto-snap onto top monitor (smallest Y)
    let apply_top_monitor = |w: &MainWindow| {
        if let Some(m) = window::find_top_monitor() {
            w.window().set_position(PhysicalPosition::new(m.left, m.top));
            w.window()
                .set_size(PhysicalSize::new(m.width as u32, m.height as u32));
            w.set_monitor_info(SharedString::from(format!(
                "Top monitor snapped ({}x{} at {}, {})",
                m.width, m.height, m.left, m.top
            )));
        } else {
            w.set_monitor_info(SharedString::from("Primary display (default window size)"));
        }
    };
    apply_top_monitor(&ui);

    // Seed initial HQ bots + chat view
    {
        let st = shared_bots.lock().unwrap().clone();
        ui.set_bots(ModelRc::from(Rc::new(VecModel::from(build_bot_items(&st)))));
        ui.set_vps_status(SharedString::from(st.vps.connection_note));
    }
    ui.set_chat_messages(to_slint_chat(
        hermes.get_display_history("developer", "Developer"),
    ));

    let selected_bot_idx = Arc::new(Mutex::new(0i32));

    // Check once in background if Hermes is already running externally
    {
        let h = hermes.clone();
        std::thread::spawn(move || {
            h.sync_initial_state();
        });
    }

    // Callbacks
    {
        let ui_weak = ui.as_weak();
        ui.on_toggle_theme(move || {
            if let Some(u) = ui_weak.upgrade() {
                u.set_is_night(!u.get_is_night());
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let cfg_ref = cfg.clone();
        let cfg_path = config_path.clone();
        ui.on_toggle_auto_theme(move || {
            if let Some(u) = ui_weak.upgrade() {
                let next = !u.get_auto_theme();
                u.set_auto_theme(next);
                let mut c = cfg_ref.lock().unwrap();
                c.theme.auto_switch = next;
                config::save_config(&c, &cfg_path);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_toggle_startup(move || {
            if let Some(u) = ui_weak.upgrade() {
                let target = !u.get_start_at_login();
                if window::set_startup_enabled(target).is_ok() {
                    u.set_start_at_login(target);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let cfg_ref = cfg.clone();
        let cfg_path = config_path.clone();
        let h = hermes.clone();
        ui.on_toggle_pin_awake(move || {
            if let Some(u) = ui_weak.upgrade() {
                let next = !u.get_pin_awake();
                u.set_pin_awake(next);
                h.set_pin_awake(next);
                let mut c = cfg_ref.lock().unwrap();
                c.hermes.pin_awake = next;
                config::save_config(&c, &cfg_path);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        ui.on_snap_top_monitor(move || {
            if let Some(u) = ui_weak.upgrade() {
                apply_top_monitor(&u);
            }
        });
    }

    // On-demand Oracle VPS poll button (re-reads data/config.toml so edits apply live)
    {
        let ui_weak = ui.as_weak();
        let cfg_path = config_path.clone();
        let bots_state = shared_bots.clone();
        ui.on_poll_vps_now(move || {
            if let Some(u) = ui_weak.upgrade() {
                u.set_vps_status(SharedString::from("Oracle VPS: polling..."));
            }
            let weak = ui_weak.clone();
            let path = cfg_path.clone();
            let state_ref = bots_state.clone();
            std::thread::spawn(move || {
                let live_cfg = config::load_or_create_config(&path);
                let snap = bots_ssh::poll_vps(&live_cfg.vps);
                let updated = {
                    let mut st = state_ref.lock().unwrap();
                    st.vps = snap;
                    st.clone()
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = weak.upgrade() {
                        u.set_vps_status(SharedString::from(updated.vps.connection_note.clone()));
                        u.set_bots(ModelRc::from(Rc::new(VecModel::from(build_bot_items(
                            &updated,
                        )))));
                    }
                });
            });
        });
    }

    {
        let ui_weak = ui.as_weak();
        let sel_ref = selected_bot_idx.clone();
        let h = hermes.clone();
        ui.on_select_bot(move |idx| {
            let (id, name, room) = bot_meta_by_index(idx);
            *sel_ref.lock().unwrap() = idx;
            if let Some(u) = ui_weak.upgrade() {
                u.set_selected_bot_idx(idx);
                u.set_selected_bot_name(name.into());
                u.set_selected_bot_room(room.into());
                u.set_chat_messages(to_slint_chat(h.get_display_history(id, name)));
                u.set_drawer_open(true);
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let sel_ref = selected_bot_idx.clone();
        let h = hermes.clone();
        ui.on_send_chat(move |msg| {
            let trimmed = msg.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            let idx = *sel_ref.lock().unwrap();
            let (bot_id, bot_name, _) = bot_meta_by_index(idx);
            h.push_user_message(bot_id, &trimmed);
            if let Some(u) = ui_weak.upgrade() {
                u.set_chat_messages(to_slint_chat(h.get_display_history(bot_id, bot_name)));
            }

            let h_bg = h.clone();
            let weak_bg = ui_weak.clone();
            let sel_bg = sel_ref.clone();
            std::thread::spawn(move || {
                let _ = h_bg.send_chat(bot_id, bot_name, &trimmed);
                let current_idx = *sel_bg.lock().unwrap();
                let (cur_id, cur_name, _) = bot_meta_by_index(current_idx);
                let refreshed = h_bg.get_display_history(cur_id, cur_name);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = weak_bg.upgrade() {
                        u.set_chat_messages(to_slint_chat(refreshed));
                    }
                });
            });
        });
    }

    // Shared sort mode for background sysmon thread
    let sort_by_mem = Arc::new(Mutex::new(false));
    {
        let ui_weak = ui.as_weak();
        let sort_flag = sort_by_mem.clone();
        ui.on_set_sort_mode(move |mode| {
            let by_mem = mode.as_str() == "mem";
            *sort_flag.lock().unwrap() = by_mem;
            if let Some(u) = ui_weak.upgrade() {
                u.set_sort_mode(mode);
            }
        });
    }

    // 1-second Hermes Auto-Sleep Watchdog
    {
        let ui_weak = ui.as_weak();
        let h = hermes.clone();
        let bots_state = shared_bots.clone();
        std::thread::spawn(move || {
            let mut last_header = String::new();
            let mut last_dock = (String::new(), String::new(), String::new());
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let (header, badge, last_run, next_run) = h.tick_watchdog();
                let header_changed = header != last_header;
                let dock_changed =
                    (badge.clone(), last_run.clone(), next_run.clone()) != last_dock;
                if !header_changed && !dock_changed {
                    continue;
                }
                last_header = header.clone();
                last_dock = (badge.clone(), last_run.clone(), next_run.clone());

                let updated = {
                    let mut st = bots_state.lock().unwrap();
                    st.hermes_status = badge;
                    st.hermes_last = last_run;
                    st.hermes_next = next_run;
                    st.clone()
                };

                let weak = ui_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(u) = weak.upgrade() else { return; };
                    if header_changed {
                        u.set_hermes_status(SharedString::from(header));
                    }
                    if dock_changed {
                        u.set_bots(ModelRc::from(Rc::new(VecModel::from(build_bot_items(
                            &updated,
                        )))));
                    }
                });
            }
        });
    }

    // Background Oracle VPS Poller (every 30s, strictly read-only)
    {
        let ui_weak = ui.as_weak();
        let cfg_path = config_path.clone();
        let bots_state = shared_bots.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(2));
            loop {
                let live_cfg = config::load_or_create_config(&cfg_path);
                let interval = live_cfg.vps.poll_interval_seconds.max(10);
                let snap = bots_ssh::poll_vps(&live_cfg.vps);

                let (changed, updated) = {
                    let mut st = bots_state.lock().unwrap();
                    let diff = st.vps != snap;
                    st.vps = snap;
                    (diff, st.clone())
                };

                if changed {
                    let weak = ui_weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = weak.upgrade() {
                            u.set_vps_status(SharedString::from(
                                updated.vps.connection_note.clone(),
                            ));
                            u.set_bots(ModelRc::from(Rc::new(VecModel::from(build_bot_items(
                                &updated,
                            )))));
                        }
                    });
                }

                std::thread::sleep(Duration::from_secs(interval));
            }
        });
    }

    // Lightweight 12 FPS UI tick (~83ms) for clock, auto-theme, and gentle bunny bob
    let anim_timer = Timer::default();
    let tick_counter = Rc::new(std::cell::Cell::new(0u32));
    {
        let ui_weak = ui.as_weak();
        let cfg_ref = cfg.clone();
        let ticks = tick_counter.clone();
        anim_timer.start(TimerMode::Repeated, Duration::from_millis(83), move || {
            let t = ticks.get().wrapping_add(1);
            ticks.set(t);
            let Some(u) = ui_weak.upgrade() else { return; };

            if t % 6 == 0 {
                u.set_bob_up(!u.get_bob_up());
            }
            if t % 12 == 0 {
                u.set_clock_text(SharedString::from(
                    Local::now().format("%I:%M %p").to_string(),
                ));
                let c = cfg_ref.lock().unwrap();
                if c.theme.auto_switch {
                    let night = config::is_night_hour(
                        config::current_local_hour(),
                        c.theme.day_start_hour,
                        c.theme.day_end_hour,
                    );
                    if u.get_is_night() != night {
                        u.set_is_night(night);
                    }
                }
            }
        });
    }

    // Background PC Monitor thread (1.5s poll, zero UI blocking)
    {
        let ui_weak = ui.as_weak();
        let sort_flag = sort_by_mem.clone();
        std::thread::spawn(move || {
            let mut monitor = sysmon::SysMonitor::new();
            let interval = 1.5;
            loop {
                std::thread::sleep(Duration::from_millis(1500));
                let by_mem = *sort_flag.lock().unwrap();
                let snap = monitor.sample(interval, by_mem);
                let weak = ui_weak.clone();

                let _ = slint::invoke_from_event_loop(move || {
                    let Some(u) = weak.upgrade() else { return; };
                    u.set_cpu_pill(SharedString::from(format!("CPU {:.0}%", snap.cpu_pct)));
                    u.set_ram_pill(SharedString::from(format!(
                        "RAM {:.1}/{:.0} GB",
                        snap.ram_used_gb, snap.ram_total_gb
                    )));
                    let vram_gb_used = snap.gpu.vram_used_mb as f64 / 1024.0;
                    let vram_gb_tot = snap.gpu.vram_total_mb as f64 / 1024.0;
                    u.set_gpu_pill(SharedString::from(format!(
                        "GPU {:.0}% | {:.1}/{:.0} GB",
                        snap.gpu.gpu_util_pct, vram_gb_used, vram_gb_tot
                    )));

                    u.set_cpu_detail(SharedString::from(format!("{:.1}%", snap.cpu_pct)));
                    u.set_ram_detail(SharedString::from(format!(
                        "{:.1} / {:.1} GB",
                        snap.ram_used_gb, snap.ram_total_gb
                    )));
                    u.set_gpu_name(SharedString::from(snap.gpu.name));
                    u.set_gpu_vram_text(SharedString::from(format!(
                        "{:.0}% | {} / {} MB",
                        snap.gpu.gpu_util_pct, snap.gpu.vram_used_mb, snap.gpu.vram_total_mb
                    )));
                    u.set_net_detail(SharedString::from(format!(
                        "RX {:.0} KB/s  •  TX {:.0} KB/s",
                        snap.rx_kbps, snap.tx_kbps
                    )));

                    let proc_items: Vec<ProcessItem> = snap
                        .top_processes
                        .into_iter()
                        .map(|p| ProcessItem {
                            pid: SharedString::from(p.pid.to_string()),
                            name: SharedString::from(p.name),
                            cpu: SharedString::from(format!("{:.1}%", p.cpu_pct)),
                            mem: SharedString::from(format!("{} MB", p.mem_mb)),
                        })
                        .collect();
                    u.set_processes(ModelRc::from(Rc::new(VecModel::from(proc_items))));
                });
            }
        });
    }

    let _ = ui.run();
    hermes.shutdown_on_exit();
}
