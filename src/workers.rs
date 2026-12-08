use crate::app_state::{apply_bots_to_ui, bot_meta_by_index, to_slint_chat, SharedBotUiState};
use crate::bots_ssh;
use crate::config::{self, AppConfig};
use crate::hermes_manager::HermesManager;
use crate::sysmon::SysMonitor;
use crate::{MainWindow, ProcessItem};
use slint::{ModelRc, SharedString, VecModel, Weak};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub fn spawn_chat_turn(
    ui_weak: Weak<MainWindow>,
    hermes: HermesManager,
    selected_bot_idx: Arc<Mutex<i32>>,
    bot_id: &'static str,
    bot_name: &'static str,
    prompt: String,
    live_context: String,
) {
    std::thread::spawn(move || {
        let _ = hermes.send_chat(bot_id, bot_name, &prompt, Some(live_context));
        let cur_idx = *selected_bot_idx.lock().unwrap();
        let (cur_id, cur_name, _, _) = bot_meta_by_index(cur_idx);
        let refreshed = hermes.get_display_history(cur_id, cur_name);
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(u) = ui_weak.upgrade() {
                u.set_chat_messages(to_slint_chat(refreshed));
            }
        });
    });
}

pub fn spawn_vps_poll_once(
    ui_weak: Weak<MainWindow>,
    cfg_path: PathBuf,
    cfg: Arc<Mutex<AppConfig>>,
    bots_state: Arc<Mutex<SharedBotUiState>>,
) {
    std::thread::spawn(move || {
        let live_cfg = config::load_or_create_config(&cfg_path);
        let snap = bots_ssh::poll_vps(&live_cfg.vps);
        let updated = {
            let mut st = bots_state.lock().unwrap();
            st.vps = snap;
            st.clone()
        };
        let vis = cfg.lock().unwrap().visuals.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(u) = ui_weak.upgrade() {
                u.set_vps_status(SharedString::from(updated.vps.connection_note.clone()));
                apply_bots_to_ui(&u, &updated, &vis, 0);
            }
        });
    });
}

pub fn spawn_hermes_watchdog(
    ui_weak: Weak<MainWindow>,
    hermes: HermesManager,
    cfg: Arc<Mutex<AppConfig>>,
    bots_state: Arc<Mutex<SharedBotUiState>>,
) {
    std::thread::spawn(move || {
        let mut last_header = String::new();
        let mut last_dock = (String::new(), String::new(), String::new());
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let (header, badge, last_run, next_run) = hermes.tick_watchdog();
            let header_changed = header != last_header;
            let dock_changed = (badge.clone(), last_run.clone(), next_run.clone()) != last_dock;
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
            let vis = cfg.lock().unwrap().visuals.clone();
            let weak = ui_weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(u) = weak.upgrade() else { return; };
                if header_changed {
                    u.set_hermes_status(SharedString::from(header));
                }
                if dock_changed {
                    apply_bots_to_ui(&u, &updated, &vis, 0);
                }
            });
        }
    });
}

pub fn spawn_vps_poller(
    ui_weak: Weak<MainWindow>,
    cfg_path: PathBuf,
    cfg: Arc<Mutex<AppConfig>>,
    bots_state: Arc<Mutex<SharedBotUiState>>,
) {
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
                let vis = cfg.lock().unwrap().visuals.clone();
                let weak = ui_weak.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(u) = weak.upgrade() {
                        u.set_vps_status(SharedString::from(updated.vps.connection_note.clone()));
                        apply_bots_to_ui(&u, &updated, &vis, 0);
                    }
                });
            }
            std::thread::sleep(Duration::from_secs(interval));
        }
    });
}

pub fn spawn_sysmon_worker(
    ui_weak: Weak<MainWindow>,
    sort_by_mem: Arc<Mutex<bool>>,
    pc_summary: Arc<Mutex<String>>,
) {
    std::thread::spawn(move || {
        let mut monitor = SysMonitor::new();
        let interval = 1.5;
        loop {
            std::thread::sleep(Duration::from_millis(1500));
            let by_mem = *sort_by_mem.lock().unwrap();
            let snap = monitor.sample(interval, by_mem);

            let top3: Vec<String> = snap
                .top_processes
                .iter()
                .take(3)
                .map(|p| format!("{} ({:.1}% CPU, {} MB)", p.name, p.cpu_pct, p.mem_mb))
                .collect();
            let gpu_tag = if snap.gpu.is_amd { "AMD" } else { "GPU" };
            *pc_summary.lock().unwrap() = format!(
                "Local Windows PC Telemetry:\n- CPU: {:.1}% | RAM: {:.1}/{:.1} GB\n- {}: {} ({:.0}% util, {}/{} MB VRAM)\n- Net: RX {:.0} KB/s, TX {:.0} KB/s\n- Top processes: {}",
                snap.cpu_pct, snap.ram_used_gb, snap.ram_total_gb, gpu_tag, snap.gpu.name,
                snap.gpu.gpu_util_pct, snap.gpu.vram_used_mb, snap.gpu.vram_total_mb,
                snap.rx_kbps, snap.tx_kbps, top3.join(", ")
            );

            let weak = ui_weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let Some(u) = weak.upgrade() else { return; };
                let vram_used = snap.gpu.vram_used_mb as f64 / 1024.0;
                let vram_tot = snap.gpu.vram_total_mb as f64 / 1024.0;
                u.set_cpu_pill(SharedString::from(format!("CPU {:.0}%", snap.cpu_pct)));
                u.set_ram_pill(SharedString::from(format!("RAM {:.1}/{:.0} GB", snap.ram_used_gb, snap.ram_total_gb)));
                u.set_gpu_pill(SharedString::from(format!("GPU {:.0}% | {:.1}/{:.0} GB", snap.gpu.gpu_util_pct, vram_used, vram_tot)));
                u.set_cpu_detail(SharedString::from(format!("{:.1}%", snap.cpu_pct)));
                u.set_ram_detail(SharedString::from(format!("{:.1} / {:.1} GB", snap.ram_used_gb, snap.ram_total_gb)));
                u.set_gpu_name(SharedString::from(snap.gpu.name));
                u.set_gpu_vram_text(SharedString::from(format!("{:.0}% | {} / {} MB", snap.gpu.gpu_util_pct, snap.gpu.vram_used_mb, snap.gpu.vram_total_mb)));
                u.set_net_detail(SharedString::from(format!("RX {:.0} KB/s  •  TX {:.0} KB/s", snap.rx_kbps, snap.tx_kbps)));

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
