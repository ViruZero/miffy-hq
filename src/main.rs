#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_state;
mod assistant;
mod audio_player;
mod bots_ssh;
mod calendar;
mod calendar_sync;
mod classes;
mod config;
mod connections;
mod crayon_fill;
mod diorama;
mod gpu_amd;
mod hermes_manager;
mod holidays;
mod notebook;
mod splash_audio;
mod sprites;
mod sticky_wall;
mod studio;
mod study;
mod sysmon;
mod task_mgr;
mod tasks;
mod updater;
mod window;
mod workers;

use app_state::{
    agent_meta_by_index, apply_agents_to_ui, apply_bots_to_ui, apply_chat_history_to_ui, apply_profile_to_ui,
    apply_selected_bot_avatar, assets_status_text, build_pack_rows, clear_sprite_cache,
    step_diorama_and_apply, to_slint_chat, trigger_bot_greet, SharedBotUiState,
};
use calendar::CalendarController;
use chrono::{Local, Timelike};
use config::{AgentConfig, MAX_AGENTS};
use hermes_manager::HermesManager;
use notebook::NotebookController;
use slint::{ComponentHandle, LogicalSize, PhysicalPosition, PhysicalSize, SharedString, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sticky_wall::StickyController;
use study::StudyController;
use tasks::TasksController;

slint::include_modules!();

fn parse_resolution(res: &str) -> (f32, f32) {
    if let Some((w_s, h_s)) = res.split_once('x') {
        if let (Ok(w), Ok(h)) = (w_s.trim().parse::<f32>(), h_s.trim().parse::<f32>()) {
            return (w.clamp(960.0, 3840.0), h.clamp(600.0, 2160.0));
        }
    }
    (1366.0, 820.0)
}

fn apply_display_settings(w: &MainWindow, win_cfg: &config::WindowConfig) {
    match win_cfg.display_mode.as_str() {
        "fullscreen" => {
            // True borderless fullscreen: no title bar and no taskbar. Never
            // maximize here. A maximize call next to fullscreen makes Windows
            // fall back to a bordered maximized window. Also never restore a
            // window that is already fullscreen: the restore can drop the
            // borderless rectangle while winit still reports fullscreen.
            if !w.get_fullscreen_active() {
                w.window().set_maximized(false);
            }
            w.window().set_fullscreen(true);
            w.set_fullscreen_active(true);
            w.set_monitor_info(SharedString::from("Display: Fullscreen"));
        }
        "windowed" => {
            w.window().set_fullscreen(false);
            w.window().set_maximized(false);
            let (lw, lh) = parse_resolution(&win_cfg.resolution);
            // Keep the restored window inside the monitor work area, so a
            // fixed preset never hangs off the screen edge.
            let scale = w.window().scale_factor().max(1.0);
            let mut pw = lw * scale;
            let mut ph = lh * scale;
            if let Some(choice) = window::find_secondary_monitor() {
                let m = choice.rect;
                pw = pw.min(m.width as f32);
                ph = ph.min(m.height as f32);
            }
            w.window().set_size(LogicalSize::new(pw / scale, ph / scale));
            let label = if win_cfg.resolution == "auto" { "Auto-Fit (1366x820)" } else { win_cfg.resolution.as_str() };
            w.set_fullscreen_active(false);
            w.set_monitor_info(SharedString::from(format!("Display: Windowed ({})", label)));
        }
        _ => {
            w.window().set_fullscreen(false);
            if win_cfg.snaps_to_secondary() {
                if let Some(choice) = window::find_secondary_monitor() {
                    fit_window_to_monitor(w, choice.rect);
                }
            }
            // Windowed Fullscreen keeps the native titlebar and opens
            // maximized. A saved Windowed preference is handled above.
            w.window().set_maximized(win_cfg.start_maximized);
            w.set_fullscreen_active(false);
            w.set_monitor_info(SharedString::from(
                if win_cfg.start_maximized { "Display: Windowed Fullscreen (Maximized)" } else { "Display: Windowed Fullscreen" },
            ));
        }
    }
}

/// winit can ignore `set_fullscreen(true)` while the native window does not
/// exist yet. Run it again on the event loop right after `show()` so the first
/// launch covers the whole screen on Windows, taskbar included.
fn queue_startup_fullscreen(w: &MainWindow, win_cfg: &config::WindowConfig) {
    if win_cfg.display_mode != "fullscreen" {
        return;
    }
    let weak = w.as_weak();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(u) = weak.upgrade() {
            // Only fullscreen. A restore call here would fight the borderless
            // rectangle that Windows just applied.
            u.window().set_fullscreen(true);
        }
    });
}

/// The one clean quit path: hide the window, then stop the event loop. When
/// `ui.run()` returns, `run_app` saves the focus session, stops study audio and
/// the splash track, and sleeps the Hermes gateway. `main` then returns, which
/// drops the AppMutex handle the installer and updater wait on.
fn request_quit(w: &MainWindow) {
    let _ = w.hide();
    let _ = slint::quit_event_loop();
}

/// Save a new window mode (and any resolution or maximize change) and return
/// the updated window config for `apply_display_settings`.
fn save_window_mode(
    cfg: &Arc<Mutex<config::AppConfig>>,
    path: &Path,
    mode: &str,
    resolution: Option<&str>,
    start_maximized: Option<bool>,
) -> config::WindowConfig {
    let mut g = cfg.lock().unwrap();
    g.window.display_mode = mode.to_string();
    if let Some(res) = resolution {
        g.window.resolution = res.to_string();
    }
    if let Some(maximized) = start_maximized {
        g.window.start_maximized = maximized;
    }
    config::save_config(&g, path);
    g.window.clone()
}

/// Move and fit the window into a display's work area (`rcWork`, physical
/// pixels). Keeps at least the 960x620 minimum window size.
fn fit_window_to_monitor(w: &MainWindow, m: window::MonitorRect) {
    w.window().set_position(PhysicalPosition::new(m.left, m.top));
    w.window().set_size(PhysicalSize::new(m.width.max(960) as u32, m.height.max(620) as u32));
}

/// Fit the window into the chosen display's work area (`rcWork`) and maximize
/// it. Picks the first non-primary display wherever it sits. With only one
/// display connected, falls back to the primary display and reports that.
fn apply_secondary_monitor(w: &MainWindow) {
    w.window().set_fullscreen(false);
    w.set_fullscreen_active(false);
    match window::find_secondary_monitor() {
        Some(choice) => {
            let m = choice.rect;
            fit_window_to_monitor(w, m);
            w.window().set_maximized(true);
            let msg = if choice.is_secondary {
                format!("2nd monitor snapped ({}x{} at {}, {})", m.width, m.height, m.left, m.top)
            } else {
                format!("Only one display found — snapped to the primary monitor ({}x{} at {}, {})", m.width, m.height, m.left, m.top)
            };
            w.set_monitor_info(SharedString::from(msg));
        }
        None => {
            w.set_monitor_info(SharedString::from("No display was detected — keeping the current window position"));
        }
    }
}

fn dispatch_workspace_actions(u: &MainWindow, actions: Vec<assistant::WorkspaceAction>) {
    for act in actions {
        match act {
            assistant::WorkspaceAction::AddTask { title, bucket, list } => u.invoke_tasks_add(title.into(), bucket.into(), list.into()),
            assistant::WorkspaceAction::AddExam { title, date_ymd, course } => u.invoke_tasks_add_exam(title.into(), date_ymd.into(), course.into()),
            assistant::WorkspaceAction::AddEvent { title, date_ymd, time, category } => u.invoke_cal_add_event(title.into(), date_ymd.into(), time.into(), category.into()),
            assistant::WorkspaceAction::StartTimer { mode } => { u.invoke_study_set_mode(mode.into()); u.invoke_study_toggle_run(); }
            assistant::WorkspaceAction::AddSticky { title, item1, item2 } => u.invoke_sticky_add_card_with(title.into(), item1.into(), item2.into()),
        }
    }
}

fn ensure_working_directory() {
    // A login launch starts in an arbitrary directory (usually System32), and
    // the app uses relative assets/ and data/ paths. Keep the dev cwd when the
    // assets are already here; otherwise run from the executable's folder.
    let has_local_assets = std::env::current_dir()
        .map(|dir| dir.join("assets").join("splash_frames").is_dir())
        .unwrap_or(false);
    if has_local_assets {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let _ = std::env::set_current_dir(dir);
        }
    }
}

#[cfg(windows)]
fn acquire_single_instance_mutex() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::System::Threading::CreateMutexW;

    // Inno Setup's AppMutex watches this exact name. Keep the returned handle
    // alive for the whole process so setup and uninstall can wait for Miffy HQ
    // to close before they replace or remove locked files.
    let name: Vec<u16> = "MiffyHQ_Running_Mutex\0".encode_utf16().collect();
    match unsafe { CreateMutexW(None, BOOL(0), PCWSTR(name.as_ptr())) } {
        Ok(handle) => Some(handle),
        Err(err) => {
            eprintln!("[app] Could not create MiffyHQ_Running_Mutex: {err}");
            None
        }
    }
}

fn main() {
    #[cfg(windows)]
    let _miffy_mutex = acquire_single_instance_mutex();

    ensure_working_directory();

    // The updater runs before any window is created. If it installs a new
    // binary or runs the silent setup it exits, and the new app starts with
    // --skip-update-check.
    let skip_update_check = std::env::args().any(|arg| arg == "--skip-update-check");
    // A relaunch after an update skips the release check, but the installer
    // stamp and the asset bundle must still match this binary. When both
    // match there is no updater window at all.
    let install_dir = updater::install_dir();
    let installer_ready = updater::installer_matches_version(&install_dir);
    updater::clear_silent_setup_marker_if_current(&install_dir);
    let assets_ready = updater::assets_match_version(Path::new("assets"));
    let updater_window = if skip_update_check && assets_ready && installer_ready {
        None
    } else {
        let mode = if skip_update_check {
            updater::UpdateMode::AssetsOnly
        } else {
            updater::UpdateMode::Normal
        };
        match updater::run_prelaunch(mode) {
            Ok(window) => Some(window),
            Err(err) => {
                eprintln!("[updater] {err}");
                None
            }
        }
    };

    run_app(updater_window);
}

fn run_app(updater_window: Option<UpdaterWindow>) {
    let data_dir = PathBuf::from("data");
    let config_path = data_dir.join("config.toml");
    let db_path = data_dir.join("hq.db");

    let cfg = Arc::new(Mutex::new(config::load_or_create_config(&config_path)));
    let _ = config::init_database(&db_path);

    let hermes = {
        let c = cfg.lock().unwrap();
        HermesManager::new(c.hermes.api_base_url.clone(), c.hermes.idle_sleep_seconds, c.hermes.pin_awake, db_path.clone())
    };

    let shared_bots = Arc::new(Mutex::new(SharedBotUiState::default()));
    let pc_summary = Arc::new(Mutex::new("PC Telemetry: warming up...".to_string()));
    let selected_bot_idx = Arc::new(Mutex::new(0i32));
    let sort_mode = Arc::new(Mutex::new("cpu".to_string()));
    let proc_filter = Arc::new(Mutex::new(String::new()));
    let studio_agent_idx = Rc::new(Cell::new(0usize));

    let splash_start = Rc::new(Cell::new(std::time::Instant::now()));
    let splash_frames: Rc<Vec<slint::Image>> = Rc::new({
        let mut paths: Vec<PathBuf> = std::fs::read_dir("assets/splash_frames")
            .ok().into_iter().flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("png"))
            .collect();
        paths.sort();
        paths.into_iter().filter_map(|p| slint::Image::load_from_path(&p).ok()).collect()
    });

    let splash_audio = splash_audio::SplashAudio::new();
    // Audio and the splash clock start on the first active tick, so the track
    // sits on video frame 0 instead of leading or trailing the picture.
    let splash_audio_started = Rc::new(Cell::new(false));
    let splash_audio_faded = Rc::new(Cell::new(false));
    let study_ctrl = Rc::new(RefCell::new(StudyController::new(db_path.clone(), PathBuf::from("assets"))));
    let cal_ctrl = Rc::new(RefCell::new(CalendarController::new(db_path.clone())));
    let tasks_ctrl = Rc::new(RefCell::new(TasksController::new(db_path.clone())));
    let sticky_ctrl = Rc::new(RefCell::new(StickyController::new(db_path.clone())));
    let nb_ctrl = Rc::new(RefCell::new(NotebookController::new(db_path.clone())));
    // Startup cleanup for expired Classes runs inside the controller constructor.
    let classes_ctrl = Rc::new(RefCell::new(classes::ClassesController::new(db_path.clone())));

    let ui = MainWindow::new().expect("Failed to initialize Slint MainWindow");
    {
        let c = cfg.lock().unwrap().clone();
        ui.set_auto_theme(c.theme.auto_switch);
        ui.set_onboarding_complete(c.profile.onboarding_complete);
        ui.set_onboarding_key(c.assistant.groq_api_key.clone().into());
        ui.set_pin_awake(c.hermes.pin_awake);
        ui.set_ai_provider(c.assistant.provider.clone().into());
        ui.set_ai_groq_key(c.assistant.groq_api_key.clone().into());
        ui.set_ai_groq_model(c.assistant.groq_model.clone().into());
        ui.set_ai_ollama_url(c.assistant.ollama_url.clone().into());
        ui.set_ai_ollama_model(c.assistant.ollama_model.clone().into());
        ui.set_school_name(c.classes.school_name.clone().into());
        ui.set_display_mode(c.window.display_mode.clone().into());
        ui.set_window_resolution(c.window.resolution.clone().into());
        let start_night = c.theme.auto_switch
            && config::is_night_hour(config::current_local_hour(), c.theme.day_start_hour, c.theme.day_end_hour);
        ui.set_is_night(start_night);
        ui.set_pack_rows(build_pack_rows(&c));
        let st = shared_bots.lock().unwrap().clone();
        apply_bots_to_ui(&ui, &st, &c);
        apply_agents_to_ui(&ui, &st, &c);
        apply_profile_to_ui(&ui, &c);
        apply_selected_bot_avatar(&ui, &c, 0);
        studio::apply_studio_to_ui(&ui, &c, 0);
        let (id0, name0, _, _, _) = agent_meta_by_index(&c, 0);
        ui.set_chat_messages(to_slint_chat(hermes.get_display_history(&id0, &name0)));
        apply_chat_history_to_ui(&ui, &hermes, &c);
    }
    study_ctrl.borrow_mut().apply_to_ui(&ui);
    study::load_study_background(ui.as_weak(), PathBuf::from("assets"));
    cal_ctrl.borrow().apply_to_ui(&ui);
    tasks_ctrl.borrow().apply_to_ui(&ui);
    sticky_ctrl.borrow().attach_models(&ui);
    nb_ctrl.borrow_mut().apply_to_ui(&ui);
    classes_ctrl.borrow().apply_to_ui(&ui);
    ui.set_start_at_login(window::is_startup_enabled());

    if let Ok(icon_img) = slint::Image::load_from_path(Path::new("assets/app_icon.png")) {
        ui.set_app_icon(icon_img); ui.set_has_app_icon(true);
    }
    if let Ok(bg) = slint::Image::load_from_path(Path::new("assets/splash_bg.png")) {
        ui.set_splash_bg(bg); ui.set_splash_has_bg(true);
    }
    if let Ok(tr) = slint::Image::load_from_path(Path::new("assets/splash_tree.png")) {
        ui.set_splash_tree(tr); ui.set_splash_has_tree(true);
    }
    if let Ok(idle) = slint::Image::load_from_path(Path::new("assets/packs/default/default.png")) {
        let w1 = slint::Image::load_from_path(Path::new("assets/packs/default/walk_1.png")).unwrap_or_else(|_| idle.clone());
        let w2 = slint::Image::load_from_path(Path::new("assets/packs/default/walk_2.png")).unwrap_or_else(|_| idle.clone());
        ui.set_splash_idle(idle); ui.set_splash_walk1(w1); ui.set_splash_walk2(w2); ui.set_splash_has_sprites(true);
    }
    if let Some(first) = splash_frames.first() { ui.set_splash_frame(first.clone()); }
    ui.set_assets_status(assets_status_text());
    // Apply the saved mode before the first frame, then set fullscreen once
    // more after show() for the winit backend (see queue_startup_fullscreen).
    let startup_window = cfg.lock().unwrap().window.clone();
    apply_display_settings(&ui, &startup_window);

    { let h = hermes.clone(); std::thread::spawn(move || h.sync_initial_state()); }

    study::wire_callbacks(&ui, &study_ctrl);
    tasks::wire_callbacks(&ui, &tasks_ctrl);
    sticky_wall::wire_callbacks(&ui, &sticky_ctrl);
    studio::wire_callbacks(&ui, &cfg, &config_path, &shared_bots, &studio_agent_idx);
    notebook::wire_callbacks(&ui, &nb_ctrl, &cfg);
    classes::wire_callbacks(&ui, &classes_ctrl, &cfg);
    {
        let tc = tasks_ctrl.clone();
        calendar::wire_callbacks(&ui, &cal_ctrl, Rc::new(move |u| tc.borrow().apply_to_ui(u)), db_path.clone());
    }

    // Splash & Onboarding Gate callbacks
    ui.on_open_groq_signup(move || { assistant::open_groq_console(); });
    {
        let (w, audio) = (ui.as_weak(), splash_audio.clone());
        ui.on_skip_splash(move || {
            // Quick fade so a skip never clicks or pops.
            audio.fade_out(Duration::from_millis(180));
            if let Some(u) = w.upgrade() { u.set_splash_active(false); }
        });
    }
    {
        let (w, st, started, faded, frames) = (
            ui.as_weak(), splash_start.clone(), splash_audio_started.clone(),
            splash_audio_faded.clone(), splash_frames.clone(),
        );
        ui.on_replay_splash(move || {
            // The next tick restarts the clock, the frames and the audio together.
            st.set(std::time::Instant::now()); started.set(false); faded.set(false);
            if let Some(u) = w.upgrade() {
                if let Some(first) = frames.first() { u.set_splash_frame(first.clone()); }
                u.set_splash_show_video(true);
                u.set_splash_video_opacity(1.0);
                u.set_splash_veil_opacity(0.0);
                u.set_splash_glow_spread(0.0);
                u.set_splash_leaf_progress(0.0);
                u.set_splash_active(true);
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_bypass_onboarding(move || {
            if let Some(u) = w.upgrade() { u.set_onboarding_complete(true); }
        });
    }
    {
        let (w, c, p, b) = (ui.as_weak(), cfg.clone(), config_path.clone(), shared_bots.clone());
        ui.on_verify_and_create_agent(move |key, name, room, pack, persona| {
            let Some(u) = w.upgrade() else { return; };
            u.set_onboarding_verifying(true);
            u.set_onboarding_error(SharedString::new());
            let (w2, c2, p2, b2) = (w.clone(), c.clone(), p.clone(), b.clone());
            let (k_str, n_str, r_str, pk_str, ps_str) = (
                key.trim().to_string(), name.trim().to_string(), room.trim().to_string(),
                pack.trim().to_string(), persona.trim().to_string(),
            );
            std::thread::spawn(move || {
                match assistant::validate_groq_api_key(&k_str) {
                    Ok(()) => {
                        let snap_cfg = {
                            let mut g = c2.lock().unwrap();
                            g.assistant.provider = "groq".to_string();
                            g.assistant.groq_api_key = k_str.clone();
                            g.profile.onboarding_complete = true;
                            let id = format!("agent_{}", Local::now().timestamp_millis() % 100000);
                            g.visuals.bot_packs.insert(id.clone(), if pk_str.is_empty() { "default".to_string() } else { pk_str });
                            g.agents.push(AgentConfig {
                                id,
                                name: if n_str.is_empty() { "Miffy Assistant".to_string() } else { n_str },
                                room: if r_str.is_empty() { "Cozy Study".to_string() } else { r_str },
                                role: "Lifestyle AI Companion".to_string(),
                                kind: "builtin".to_string(),
                                persona: ps_str,
                                ..Default::default()
                            });
                            config::save_config(&g, &p2);
                            g.clone()
                        };
                        let st = b2.lock().unwrap().clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(u) = w2.upgrade() {
                                u.set_onboarding_verifying(false); u.set_onboarding_open(false); u.set_onboarding_complete(true);
                                u.set_ai_provider("groq".into()); u.set_ai_groq_key(k_str.into());
                                apply_bots_to_ui(&u, &st, &snap_cfg);
                                apply_agents_to_ui(&u, &st, &snap_cfg);
                                apply_selected_bot_avatar(&u, &snap_cfg, 0);
                                u.set_pack_rows(build_pack_rows(&snap_cfg));
                                studio::apply_studio_to_ui(&u, &snap_cfg, 0);
                            }
                        });
                    }
                    Err(err_msg) => {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(u) = w2.upgrade() {
                                u.set_onboarding_verifying(false);
                                u.set_onboarding_error(SharedString::from(err_msg));
                            }
                        });
                    }
                }
            });
        });
    }

    // Connections Wizard callbacks
    {
        let w = ui.as_weak();
        ui.on_wizard_browse_key(move || {
            let w2 = w.clone();
            std::thread::spawn(move || {
                if let Some(path) = connections::browse_ssh_key_file() {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = w2.upgrade() { u.set_wizard_ssh_key(SharedString::from(path)); }
                    });
                }
            });
        });
    }
    {
        let w = ui.as_weak();
        ui.on_wizard_test(move |d| {
            let Some(u) = w.upgrade() else { return; };
            u.set_wizard_testing(true); u.set_wizard_test_msg(SharedString::from("Testing connection..."));
            let w2 = w.clone();
            let (kind, ep, key, host, sshk, svc) = (
                d.kind.to_string(), d.endpoint_url.to_string(), d.api_key.to_string(),
                d.ssh_host.to_string(), d.ssh_key_path.to_string(), d.service_name.to_string(),
            );
            std::thread::spawn(move || {
                let res = connections::test_connection(&kind, &ep, &key, &host, &sshk, &svc);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = w2.upgrade() {
                        u.set_wizard_testing(false);
                        match res {
                            Ok(msg) => { u.set_wizard_test_ok(true); u.set_wizard_test_msg(SharedString::from(msg)); }
                            Err(err) => { u.set_wizard_test_ok(false); u.set_wizard_test_msg(SharedString::from(err)); }
                        }
                    }
                });
            });
        });
    }
    {
        let (w, c, p, b, sidx) = (ui.as_weak(), cfg.clone(), config_path.clone(), shared_bots.clone(), studio_agent_idx.clone());
        ui.on_wizard_create(move |d| {
            let Some(u) = w.upgrade() else { return; };
            let kind = d.kind.to_string();
            if kind == "ssh_server" && !connections::is_safe_ssh_token(d.ssh_host.as_str()) {
                u.set_wizard_test_ok(false);
                u.set_wizard_test_msg(SharedString::from("Please enter a valid SSH Host like ubuntu@123.45.67.89"));
                return;
            }
            if (kind == "openclaw" || kind == "hermes" || kind == "ollama") && connections::normalize_http_base(d.endpoint_url.as_str()).is_err() {
                u.set_wizard_test_ok(false);
                u.set_wizard_test_msg(SharedString::from("Please enter a valid http:// or https:// endpoint URL."));
                return;
            }
            let (snap_cfg, new_idx, is_ssh) = {
                let mut g = c.lock().unwrap();
                if g.agents.len() >= MAX_AGENTS { return; }
                let id = format!("{}_{}", kind, Local::now().timestamp_millis() % 100000);
                let pack = if d.pack.trim().is_empty() { "default".to_string() } else { d.pack.trim().to_string() };
                g.visuals.bot_packs.insert(id.clone(), pack);
                let role = match kind.as_str() {
                    "openclaw" => "OpenClaw Agent",
                    "ollama" => "Local Ollama Agent",
                    "hermes" => "Hermes Agent",
                    "ssh_server" => "Remote Linux Server",
                    _ => "Built-in AI Companion",
                };
                g.agents.push(AgentConfig {
                    id,
                    name: if d.name.trim().is_empty() { role.to_string() } else { d.name.trim().to_string() },
                    room: if d.room.trim().is_empty() { "Agent Room".to_string() } else { d.room.trim().to_string() },
                    role: role.to_string(),
                    kind: kind.clone(),
                    persona: String::new(),
                    endpoint_url: d.endpoint_url.trim().to_string(),
                    api_key: d.api_key.trim().to_string(),
                    model_name: d.model_name.trim().to_string(),
                    ssh_host: d.ssh_host.trim().to_string(),
                    ssh_key_path: d.ssh_key_path.trim().to_string(),
                    service_name: d.service_name.trim().to_string(),
                    log_path: d.log_path.trim().to_string(),
                });
                config::save_config(&g, &p);
                (g.clone(), g.agents.len() - 1, kind == "ssh_server")
            };
            sidx.set(new_idx);
            let st = b.lock().unwrap().clone();
            u.set_wizard_open(false);
            apply_bots_to_ui(&u, &st, &snap_cfg);
            apply_agents_to_ui(&u, &st, &snap_cfg);
            apply_selected_bot_avatar(&u, &snap_cfg, new_idx as i32);
            u.set_pack_rows(build_pack_rows(&snap_cfg));
            studio::apply_studio_to_ui(&u, &snap_cfg, new_idx);
            if is_ssh { workers::spawn_vps_poll_once(w.clone(), p.clone(), c.clone(), b.clone()); }
        });
    }

    // Theme, Window, AI & VPS Config callbacks
    {
        let (w, bots, c, st, sidx) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), study_ctrl.clone(), studio_agent_idx.clone());
        ui.on_toggle_theme(move || {
            if let Some(u) = w.upgrade() {
                u.set_is_night(!u.get_is_night());
                let snap_cfg = c.lock().unwrap().clone();
                apply_bots_to_ui(&u, &bots.lock().unwrap().clone(), &snap_cfg);
                studio::apply_studio_to_ui(&u, &snap_cfg, sidx.get());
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
    {
        let (w, c, p) = (ui.as_weak(), cfg.clone(), config_path.clone());
        ui.on_snap_second_monitor(move || {
            let Some(u) = w.upgrade() else { return; };
            // Snapping uses a normal maximized window, so the saved mode follows
            // it instead of restoring fullscreen on the next start.
            let win_cfg = save_window_mode(&c, &p, "borderless", None, Some(true));
            u.set_display_mode(win_cfg.display_mode.into());
            apply_secondary_monitor(&u);
        });
    }
    {
        let (w, c, p) = (ui.as_weak(), cfg.clone(), config_path.clone());
        ui.on_toggle_fullscreen(move || {
            let Some(u) = w.upgrade() else { return; };
            let entering = !u.get_fullscreen_active();
            // Leaving fullscreen returns to a normal resizable window with the
            // native titlebar and the taskbar.
            let mode = if entering { "fullscreen" } else { "windowed" };
            let win_cfg = save_window_mode(&c, &p, mode, None, None);
            u.set_display_mode(win_cfg.display_mode.clone().into());
            apply_display_settings(&u, &win_cfg);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_quit_app(move || {
            if let Some(u) = w.upgrade() { request_quit(&u); }
        });
    }
    {
        let (w, c, p) = (ui.as_weak(), cfg.clone(), config_path.clone());
        ui.on_set_display_settings(move |mode, res| {
            let win_cfg = save_window_mode(&c, &p, mode.as_str(), Some(res.as_str()), None);
            if let Some(u) = w.upgrade() {
                u.set_display_mode(win_cfg.display_mode.clone().into());
                u.set_window_resolution(win_cfg.resolution.clone().into());
                apply_display_settings(&u, &win_cfg);
            }
        });
    }
    {
        let (w, bots, c, sc, sidx) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), study_ctrl.clone(), studio_agent_idx.clone());
        ui.on_reload_assets(move || {
            clear_sprite_cache();
            if let Some(u) = w.upgrade() {
                let snap_cfg = c.lock().unwrap().clone();
                let st = bots.lock().unwrap().clone();
                apply_bots_to_ui(&u, &st, &snap_cfg);
                apply_agents_to_ui(&u, &st, &snap_cfg);
                apply_profile_to_ui(&u, &snap_cfg);
                apply_selected_bot_avatar(&u, &snap_cfg, u.get_selected_bot_idx());
                studio::apply_studio_to_ui(&u, &snap_cfg, sidx.get());
                u.set_pack_rows(build_pack_rows(&snap_cfg));
                u.set_assets_status(assets_status_text());
                let mut study = sc.borrow_mut(); study.reload_themes(); study.apply_to_ui(&u);
            }
        });
    }
    // Chat History: search, resume, and delete saved local conversations.
    {
        let (w, h, c) = (ui.as_weak(), hermes.clone(), cfg.clone());
        ui.on_set_chat_history_query(move |query| {
            if let Some(u) = w.upgrade() {
                u.set_chat_history_query(query.clone());
                let snap_cfg = c.lock().unwrap().clone();
                apply_chat_history_to_ui(&u, &h, &snap_cfg);
            }
        });
    }
    {
        let (w, h, c, sel) = (ui.as_weak(), hermes.clone(), cfg.clone(), selected_bot_idx.clone());
        ui.on_open_chat_history(move |bot_id| {
            let snap_cfg = c.lock().unwrap().clone();
            let Some(found) = snap_cfg.agents.iter().position(|a| a.id == bot_id.as_str()) else { return; };
            let idx = found as i32;
            trigger_bot_greet(found);
            let (id, name, room, hint, _) = agent_meta_by_index(&snap_cfg, idx);
            *sel.lock().unwrap() = idx;
            if let Some(u) = w.upgrade() {
                apply_selected_bot_avatar(&u, &snap_cfg, idx);
                u.set_selected_bot_idx(idx); u.set_selected_bot_name(name.clone().into());
                u.set_selected_bot_room(room.into()); u.set_chat_context_hint(hint.into());
                u.set_chat_messages(to_slint_chat(h.get_display_history(&id, &name)));
                u.set_drawer_open(true);
                u.set_active_view(0);
            }
        });
    }
    {
        let (w, h, c, sel) = (ui.as_weak(), hermes.clone(), cfg.clone(), selected_bot_idx.clone());
        ui.on_delete_chat_history(move |bot_id| {
            let id = bot_id.to_string();
            h.delete_conversation(&id);
            let snap_cfg = c.lock().unwrap().clone();
            let current = *sel.lock().unwrap();
            let (cur_id, cur_name, _, _, _) = agent_meta_by_index(&snap_cfg, current);
            if let Some(u) = w.upgrade() {
                apply_chat_history_to_ui(&u, &h, &snap_cfg);
                if cur_id == id {
                    u.set_chat_messages(to_slint_chat(h.get_display_history(&cur_id, &cur_name)));
                }
            }
        });
    }
    {
        let (w, c, p) = (ui.as_weak(), cfg.clone(), config_path.clone());
        ui.on_save_ai_config(move |prov, key, gmodel, ourl, omodel| {
            {
                let mut g = c.lock().unwrap();
                g.assistant.provider = prov.to_string();
                g.assistant.groq_api_key = key.trim().to_string();
                g.assistant.groq_model = if gmodel.trim().is_empty() { config::DEFAULT_GROQ_MODEL.to_string() } else { gmodel.trim().to_string() };
                g.assistant.ollama_url = if ourl.trim().is_empty() { "http://127.0.0.1:11434/v1".to_string() } else { ourl.trim().to_string() };
                g.assistant.ollama_model = if omodel.trim().is_empty() { "llama3.2".to_string() } else { omodel.trim().to_string() };
                config::save_config(&g, &p);
            }
            if let Some(u) = w.upgrade() { u.set_ai_status(SharedString::from(format!("Saved ({})", prov))); }
        });
    }
    // Optional School / University setting used by the Classes importer.
    {
        let (w, c, p) = (ui.as_weak(), cfg.clone(), config_path.clone());
        ui.on_save_school_name(move |name| {
            let clean = name.trim().to_string();
            {
                let mut g = c.lock().unwrap();
                g.classes.school_name = clean.clone();
                config::save_config(&g, &p);
            }
            if let Some(u) = w.upgrade() {
                u.set_school_name(SharedString::from(clean));
                u.set_school_status(SharedString::from("Saved"));
            }
        });
    }
    // Chat & Multi-Backend Routing
    {
        let (w, sel, h, c) = (ui.as_weak(), selected_bot_idx.clone(), hermes.clone(), cfg.clone());
        ui.on_select_bot(move |idx| {
            if idx >= 0 { trigger_bot_greet(idx as usize); }
            let snap_cfg = c.lock().unwrap().clone();
            let (id, name, room, hint, _) = agent_meta_by_index(&snap_cfg, idx);
            *sel.lock().unwrap() = idx;
            if let Some(u) = w.upgrade() {
                apply_selected_bot_avatar(&u, &snap_cfg, idx);
                u.set_selected_bot_idx(idx); u.set_selected_bot_name(name.clone().into());
                u.set_selected_bot_room(room.into()); u.set_chat_context_hint(hint.into());
                u.set_chat_messages(to_slint_chat(h.get_display_history(&id, &name)));
                u.set_drawer_open(true);
            }
        });
    }
    {
        let (w, sel, h, bots, pc, c) = (ui.as_weak(), selected_bot_idx.clone(), hermes.clone(), shared_bots.clone(), pc_summary.clone(), cfg.clone());
        ui.on_send_chat(move |msg| {
            let trimmed = msg.trim().to_string();
            if trimmed.is_empty() { return; }
            let cur_idx = *sel.lock().unwrap();
            let (snap_cfg, ag_opt) = {
                let g = c.lock().unwrap();
                (g.clone(), g.agents.get(cur_idx.max(0) as usize).cloned())
            };
            let (bot_id, bot_name, _, _, kind) = agent_meta_by_index(&snap_cfg, cur_idx);
            h.push_user_message(&bot_id, &trimmed);
            if let Some(u) = w.upgrade() {
                u.set_chat_messages(to_slint_chat(h.get_display_history(&bot_id, &bot_name)));
                apply_chat_history_to_ui(&u, &h, &snap_cfg);
            }

            let live_context = {
                let st = bots.lock().unwrap();
                match kind.as_str() {
                    "trackerpro" => st.vps.trackerpro.context_summary.clone(),
                    "kalshi" => st.vps.kalshi.context_summary.clone(),
                    "ssh_server" => st.custom_ssh.get(&bot_id).map(|s| s.summary.clone()).unwrap_or_else(|| "SSH server awaiting first poll.".to_string()),
                    _ => pc.lock().unwrap().clone(),
                }
            };

            let custom_ep = ag_opt.as_ref().map(|a| a.endpoint_url.trim().to_string()).unwrap_or_default();
            let use_custom_http = kind == "openclaw" || kind == "ollama" || (kind == "hermes" && !custom_ep.is_empty());

            if use_custom_http {
                let ag = ag_opt.unwrap_or_default();
                let (w2, h2, c2, sel2) = (w.clone(), h.clone(), c.clone(), sel.clone());
                std::thread::spawn(move || {
                    let (reply_text, actions) = match connections::call_custom_http_agent(
                        &ag.endpoint_url, &ag.api_key, &ag.model_name, &bot_name, &trimmed, &live_context,
                    ) {
                        Ok(res) => (res.display_text, res.actions),
                        Err(err) => (err, Vec::new()),
                    };
                    h2.push_bot_message(&bot_id, &bot_name, &reply_text);
                    let active_idx = *sel2.lock().unwrap();
                    let (cid, cname, _, _, _) = agent_meta_by_index(&c2.lock().unwrap(), active_idx);
                    let refreshed = h2.get_display_history(&cid, &cname);
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = w2.upgrade() {
                            u.set_chat_messages(to_slint_chat(refreshed));
                            apply_chat_history_to_ui(&u, &h2, &c2.lock().unwrap());
                            dispatch_workspace_actions(&u, actions);
                        }
                    });
                });
            } else if kind != "builtin" && snap_cfg.assistant.provider.eq_ignore_ascii_case("hermes") {
                workers::spawn_chat_turn(w.clone(), h.clone(), c.clone(), sel.clone(), bot_id, bot_name, trimmed, live_context);
            } else {
                let ai_cfg = snap_cfg.assistant.clone();
                let persona = ag_opt.as_ref().map(|a| a.persona.clone()).unwrap_or_default();
                let ctx_for_ai = if kind == "builtin" { String::new() } else { live_context };
                let (w2, h2, c2, sel2) = (w.clone(), h.clone(), c.clone(), sel.clone());
                std::thread::spawn(move || {
                    let (reply_text, actions) = match assistant::call_builtin_assistant(&ai_cfg, &bot_name, &persona, &trimmed, &ctx_for_ai) {
                        Ok(res) => (res.display_text, res.actions),
                        Err(err) => (err, Vec::new()),
                    };
                    h2.push_bot_message(&bot_id, &bot_name, &reply_text);
                    let active_idx = *sel2.lock().unwrap();
                    let (cid, cname, _, _, _) = agent_meta_by_index(&c2.lock().unwrap(), active_idx);
                    let refreshed = h2.get_display_history(&cid, &cname);
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(u) = w2.upgrade() {
                            u.set_chat_messages(to_slint_chat(refreshed));
                            apply_chat_history_to_ui(&u, &h2, &c2.lock().unwrap());
                            dispatch_workspace_actions(&u, actions);
                        }
                    });
                });
            }
        });
    }
    { let (w, m) = (ui.as_weak(), sort_mode.clone()); ui.on_set_sort_mode(move |v| { *m.lock().unwrap() = v.to_string(); if let Some(u) = w.upgrade() { u.set_sort_mode(v); } }); }
    { let f = proc_filter.clone(); ui.on_set_proc_filter(move |q| { *f.lock().unwrap() = q.to_string(); }); }
    { let w = ui.as_weak(); ui.on_end_process(move |pid, name, force| { if pid > 0 { workers::spawn_end_process(w.clone(), pid as u32, name.to_string(), force); } }); }

    workers::spawn_hermes_watchdog(ui.as_weak(), hermes.clone(), cfg.clone(), shared_bots.clone());
    workers::spawn_vps_poller(ui.as_weak(), config_path.clone(), cfg.clone(), shared_bots.clone());
    workers::spawn_sysmon_worker(ui.as_weak(), sort_mode.clone(), proc_filter.clone(), pc_summary.clone());

    // 30 FPS Animation & Splash Loop
    let anim_timer = Timer::default();
    let tick_counter = Rc::new(Cell::new(0u32));
    {
        let (w, c, ticks, bots, sc, sidx, audio) = (
            ui.as_weak(), cfg.clone(), tick_counter.clone(), shared_bots.clone(), study_ctrl.clone(), studio_agent_idx.clone(), splash_audio.clone(),
        );
        let audio_started = splash_audio_started.clone();
        let audio_faded = splash_audio_faded.clone();
        let (st, sf_vec) = (splash_start.clone(), splash_frames.clone());
        anim_timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
            let t = ticks.get().wrapping_add(1);
            ticks.set(t);
            let Some(u) = w.upgrade() else { return; };

            if u.get_splash_active() {
                if !audio_started.get() {
                    // Lock the track to frame 0: reset the splash clock and begin
                    // playback in the same tick.
                    st.set(std::time::Instant::now());
                    audio_started.set(true);
                    if !sf_vec.is_empty() { audio.play(); }
                }
                let total = sf_vec.len();
                if total == 0 {
                    u.set_splash_active(false);
                } else {
                    let elapsed = st.get().elapsed().as_secs_f32();
                    // Frame count drives the length: 240 frames at 30 FPS = 8.0s.
                    let video_dur = total as f32 / 30.0;
                    let reveal_start = (video_dur - 1.3).max(0.0); // 6.7s for the 8s intro
                    let reveal_dur = 1.2_f32;
                    let leaf_start = (reveal_start - 0.2).max(0.0); // 6.5s
                    let leaf_end = video_dur + 0.2;                 // 8.2s

                    if elapsed < video_dur {
                        let idx = ((elapsed / video_dur) * total as f32) as usize;
                        u.set_splash_frame(sf_vec[idx.min(total - 1)].clone());
                    } else {
                        u.set_splash_show_video(false);
                    }

                    // Warm cream bloom dissolve into the page that is already
                    // mounted underneath. Fast start, slow settle (ease-out).
                    let reveal_p = ((elapsed - reveal_start) / reveal_dur).clamp(0.0, 1.0);
                    let eased = 1.0 - (1.0 - reveal_p) * (1.0 - reveal_p) * (1.0 - reveal_p);
                    u.set_splash_video_opacity(1.0 - eased);
                    u.set_splash_glow_spread(eased);
                    // The wash must stay at 0 until the bloom starts, then rise
                    // quickly and clear outward over the dissolve.
                    let veil = if elapsed < reveal_start {
                        0.0
                    } else {
                        let rise = ((elapsed - reveal_start) / 0.12).clamp(0.0, 1.0);
                        rise * (1.0 - reveal_p) * (1.0 - reveal_p) * 0.85
                    };
                    u.set_splash_veil_opacity(veil);

                    // Foreground leaves carry the eye across the seam.
                    let leaf_p = ((elapsed - leaf_start) / (leaf_end - leaf_start)).clamp(0.0, 1.0);
                    u.set_splash_leaf_progress(leaf_p);

                    // Let the full track resolve: ease the last 0.5s to silence.
                    if !audio_faded.get() && elapsed >= video_dur - 0.5 {
                        audio_faded.set(true);
                        audio.fade_out(Duration::from_millis(500));
                    }

                    if elapsed >= leaf_end {
                        u.set_splash_active(false); audio.stop();
                    }
                }
            }

            let mut theme_flipped = false;
            if t % 30 == 0 {
                let now = Local::now();
                u.set_clock_text(SharedString::from(now.format("%I:%M %p").to_string()));
                let now_minutes = now.hour() as i32 * 60 + now.minute() as i32;
                if u.get_cal_current_time_minutes() != now_minutes {
                    u.set_cal_current_time_minutes(now_minutes);
                }
                { let mut study = sc.borrow_mut(); if study.tick_second() { study.apply_to_ui(&u); } }
                // Audio loads and link downloads finish off the UI thread; pick
                // their state up even when the focus timer is stopped.
                sc.borrow_mut().sync_audio_to_ui(&u);
                let g = c.lock().unwrap();
                if g.theme.auto_switch {
                    let night = config::is_night_hour(config::current_local_hour(), g.theme.day_start_hour, g.theme.day_end_hour);
                    if u.get_is_night() != night { u.set_is_night(night); theme_flipped = true; }
                }
            }

            if u.get_active_view() == 0 || theme_flipped {
                let st = bots.lock().unwrap().clone();
                let snap_cfg = c.lock().unwrap().clone();
                step_diorama_and_apply(&u, &st, &snap_cfg, 0.033);
                if theme_flipped {
                    sc.borrow_mut().apply_to_ui(&u);
                    studio::apply_studio_to_ui(&u, &snap_cfg, sidx.get());
                }
            }
        });
    }

    // Daily Classes cleanup: runs the expiration cascade at most once per local
    // day (checked every 30 minutes so midnight and sleep/wake are covered).
    // A failed pass is retried on the next tick, and the initial marker is
    // yesterday so a failed startup cleanup is retried shortly after launch.
    let classes_cleanup_timer = Timer::default();
    let last_class_cleanup_day = Rc::new(Cell::new(Local::now().date_naive() - chrono::Duration::days(1)));
    {
        let (w, cc, cal, tc, db, last_day) = (
            ui.as_weak(),
            classes_ctrl.clone(),
            cal_ctrl.clone(),
            tasks_ctrl.clone(),
            db_path.clone(),
            last_class_cleanup_day.clone(),
        );
        classes_cleanup_timer.start(TimerMode::Repeated, Duration::from_secs(30 * 60), move || {
            let today = Local::now().date_naive();
            if today <= last_day.get() {
                return;
            }
            if let Ok(removed) = classes::store::cleanup_expired(&db, today) {
                last_day.set(today);
                if !removed.is_empty() {
                    if let Some(u) = w.upgrade() {
                        cc.borrow().apply_to_ui(&u);
                        cal.borrow().apply_to_ui(&u);
                        tc.borrow().apply_to_ui(&u);
                    }
                }
            }
        });
    }

    // The updater stays on screen while the splash frames and controllers
    // load. Start the splash clock and swap windows at the last moment so the
    // first splash frame is visible immediately.
    splash_start.set(std::time::Instant::now());
    if let Some(updater) = updater_window {
        let _ = updater.hide();
    }
    let _ = ui.show();
    queue_startup_fullscreen(&ui, &startup_window);
    let _ = ui.run();
    // Final settings flush, then save the focus session and stop every audio
    // track. main returns next, so no background thread outlives the process
    // and the AppMutex handle is released.
    {
        let g = cfg.lock().unwrap();
        config::save_config(&g, &config_path);
    }
    study_ctrl.borrow_mut().shutdown();
    splash_audio.stop();
    hermes.shutdown_on_exit();
}


