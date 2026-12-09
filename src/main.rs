mod app_state;
mod assistant;
mod audio_player;
mod bots_ssh;
mod calendar;
mod calendar_sync;
mod config;
mod connections;
mod diorama;
mod gpu_amd;
mod hermes_manager;
mod holidays;
mod notebook;
mod splash;
mod sprites;
mod sticky_wall;
mod studio;
mod study;
mod sysmon;
mod task_mgr;
mod tasks;
mod window;
mod workers;

use app_state::{
    agent_meta_by_index, apply_agents_and_logs, apply_bots_to_ui, apply_profile_to_ui,
    apply_selected_bot_avatar, assets_status_text, build_pack_rows, clear_sprite_cache,
    set_log_filter, step_diorama_and_apply, to_slint_chat, trigger_bot_greet, SharedBotUiState,
};
use calendar::CalendarController;
use chrono::Local;
use config::{AgentConfig, MAX_AGENTS};
use hermes_manager::HermesManager;
use notebook::NotebookController;
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize, SharedString, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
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

fn dispatch_workspace_actions(u: &MainWindow, actions: Vec<assistant::WorkspaceAction>) {
    for act in actions {
        match act {
            assistant::WorkspaceAction::AddTask { title, bucket, list } => u.invoke_tasks_add(title.into(), bucket.into(), list.into()),
            assistant::WorkspaceAction::AddExam { title, date_ymd, course } => u.invoke_tasks_add_exam(title.into(), date_ymd.into(), course.into()),
            assistant::WorkspaceAction::AddEvent { title, date_ymd, time, category } => u.invoke_cal_add_event(title.into(), date_ymd.into(), time.into(), category.into()),
            assistant::WorkspaceAction::StartTimer { mode } => { u.invoke_study_set_mode(mode.into()); u.invoke_study_toggle_run(); }
            assistant::WorkspaceAction::AddSticky { .. } => u.invoke_sticky_add_card(),
        }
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
    let studio_agent_idx = Rc::new(Cell::new(0usize));
    let splash_progress = Rc::new(Cell::new(0.0f32));

    let study_ctrl = Rc::new(RefCell::new(StudyController::new(db_path.clone(), PathBuf::from("assets"))));
    let cal_ctrl = Rc::new(RefCell::new(CalendarController::new(db_path.clone())));
    let tasks_ctrl = Rc::new(RefCell::new(TasksController::new(db_path.clone())));
    let sticky_ctrl = Rc::new(RefCell::new(StickyController::new(db_path.clone())));
    let nb_ctrl = Rc::new(RefCell::new(NotebookController::new(db_path.clone())));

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
        ui.set_vps_ssh_host(c.vps.ssh_host.clone().into());
        ui.set_vps_ssh_key(c.vps.ssh_key_path.clone().into());
        ui.set_is_night(config::is_night_hour(config::current_local_hour(), c.theme.day_start_hour, c.theme.day_end_hour));
        ui.set_pack_rows(build_pack_rows(&c));
        let st = shared_bots.lock().unwrap().clone();
        apply_bots_to_ui(&ui, &st, &c);
        apply_agents_and_logs(&ui, &st, &c);
        apply_profile_to_ui(&ui, &c);
        apply_selected_bot_avatar(&ui, &c, 0);
        studio::apply_studio_to_ui(&ui, &c, 0);
        ui.set_vps_status(SharedString::from(st.vps.connection_note));
        let (id0, name0, _, _, _) = agent_meta_by_index(&c, 0);
        ui.set_chat_messages(to_slint_chat(hermes.get_display_history(&id0, &name0)));
    }
    study_ctrl.borrow_mut().apply_to_ui(&ui);
    cal_ctrl.borrow().apply_to_ui(&ui);
    tasks_ctrl.borrow().apply_to_ui(&ui);
    sticky_ctrl.borrow().attach_models(&ui);
    nb_ctrl.borrow_mut().apply_to_ui(&ui);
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
    ui.set_assets_status(assets_status_text());
    apply_top_monitor(&ui);

    { let h = hermes.clone(); std::thread::spawn(move || h.sync_initial_state()); }

    study::wire_callbacks(&ui, &study_ctrl);
    tasks::wire_callbacks(&ui, &tasks_ctrl);
    sticky_wall::wire_callbacks(&ui, &sticky_ctrl);
    studio::wire_callbacks(&ui, &cfg, &config_path, &shared_bots, &studio_agent_idx);
    notebook::wire_callbacks(&ui, &nb_ctrl, &cfg);
    {
        let tc = tasks_ctrl.clone();
        calendar::wire_callbacks(&ui, &cal_ctrl, Rc::new(move |u| tc.borrow().apply_to_ui(u)), db_path.clone());
    }

    // Splash & Onboarding Gate callbacks
    ui.on_open_groq_signup(move || { assistant::open_groq_console(); });
    {
        let (w, sp) = (ui.as_weak(), splash_progress.clone());
        ui.on_skip_splash(move || { sp.set(1.0); if let Some(u) = w.upgrade() { u.set_splash_active(false); } });
    }
    {
        let (w, sp) = (ui.as_weak(), splash_progress.clone());
        ui.on_replay_splash(move || {
            sp.set(0.0);
            if let Some(u) = w.upgrade() { u.set_splash_overlay_opacity(1.0); u.set_splash_active(true); }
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
                                apply_agents_and_logs(&u, &st, &snap_cfg);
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
            apply_agents_and_logs(&u, &st, &snap_cfg);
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
    { let w = ui.as_weak(); ui.on_snap_top_monitor(move || { if let Some(u) = w.upgrade() { apply_top_monitor(&u); } }); }
    {
        let (w, bots, c, sc, sidx) = (ui.as_weak(), shared_bots.clone(), cfg.clone(), study_ctrl.clone(), studio_agent_idx.clone());
        ui.on_reload_assets(move || {
            clear_sprite_cache();
            if let Some(u) = w.upgrade() {
                let snap_cfg = c.lock().unwrap().clone();
                let st = bots.lock().unwrap().clone();
                apply_bots_to_ui(&u, &st, &snap_cfg);
                apply_agents_and_logs(&u, &st, &snap_cfg);
                apply_profile_to_ui(&u, &snap_cfg);
                apply_selected_bot_avatar(&u, &snap_cfg, u.get_selected_bot_idx());
                studio::apply_studio_to_ui(&u, &snap_cfg, sidx.get());
                u.set_pack_rows(build_pack_rows(&snap_cfg));
                u.set_assets_status(assets_status_text());
                let mut study = sc.borrow_mut(); study.reload_themes(); study.apply_to_ui(&u);
            }
        });
    }
    {
        let (w, bots, c) = (ui.as_weak(), shared_bots.clone(), cfg.clone());
        ui.on_set_log_filter(move |filter| {
            set_log_filter(filter.as_str());
            if let Some(u) = w.upgrade() { apply_agents_and_logs(&u, &bots.lock().unwrap().clone(), &c.lock().unwrap().clone()); }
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
    {
        let (w, c, p, bots) = (ui.as_weak(), cfg.clone(), config_path.clone(), shared_bots.clone());
        ui.on_save_vps_config(move |host, key| {
            {
                let mut g = c.lock().unwrap();
                g.vps.ssh_host = host.trim().to_string();
                g.vps.ssh_key_path = key.trim().to_string();
                config::save_config(&g, &p);
            }
            if let Some(u) = w.upgrade() { u.set_vps_status(SharedString::from("Oracle VPS: saved & polling...")); }
            workers::spawn_vps_poll_once(w.clone(), p.clone(), c.clone(), bots.clone());
        });
    }
    {
        let (w, p, c, bots) = (ui.as_weak(), config_path.clone(), cfg.clone(), shared_bots.clone());
        ui.on_poll_vps_now(move || {
            if let Some(u) = w.upgrade() { u.set_vps_status(SharedString::from("Oracle VPS: polling...")); }
            workers::spawn_vps_poll_once(w.clone(), p.clone(), c.clone(), bots.clone());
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
            if let Some(u) = w.upgrade() { u.set_chat_messages(to_slint_chat(h.get_display_history(&bot_id, &bot_name))); }

            let live_context = {
                let st = bots.lock().unwrap();
                match kind.as_str() {
                    "trackerpro" => st.vps.trackerpro.context_summary.clone(),
                    "kalshi" => st.vps.kalshi.context_summary.clone(),
                    "ssh_server" => st.custom_ssh.get(&bot_id).map(|s| s.summary.clone()).unwrap_or_else(|| "SSH server awaiting first poll.".to_string()),
                    _ => format!("{}\n\n{}", pc.lock().unwrap(), st.vps.format_overview()),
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
        let (w, c, ticks, bots, sc, sidx, sp_prog) = (
            ui.as_weak(), cfg.clone(), tick_counter.clone(), shared_bots.clone(), study_ctrl.clone(), studio_agent_idx.clone(), splash_progress.clone(),
        );
        anim_timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
            let t = ticks.get().wrapping_add(1);
            ticks.set(t);
            let Some(u) = w.upgrade() else { return; };

            if u.get_splash_active() {
                let next_p = (sp_prog.get() + 0.015).min(1.0);
                sp_prog.set(next_p);
                let sf = splash::eval_splash(next_p);
                u.set_splash_miffy_x(sf.miffy_x);
                u.set_splash_miffy_y(sf.miffy_y);
                u.set_splash_miffy_scale(sf.miffy_scale);
                u.set_splash_in_front(sf.in_front);
                u.set_splash_walk_frame(sf.walk_frame);
                u.set_splash_title_opacity(sf.title_opacity);
                u.set_splash_overlay_opacity(sf.overlay_opacity);
                if next_p >= 1.0 { u.set_splash_active(false); }
            }

            let mut theme_flipped = false;
            if t % 30 == 0 {
                u.set_clock_text(SharedString::from(Local::now().format("%I:%M %p").to_string()));
                { let mut study = sc.borrow_mut(); if study.tick_second() { study.apply_to_ui(&u); } }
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

    let _ = ui.run();
    study_ctrl.borrow_mut().shutdown();
    hermes.shutdown_on_exit();
}
