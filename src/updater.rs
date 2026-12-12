//! Pre-launch automatic updater.
//!
//! The updater window is created before `MainWindow`. It checks the latest
//! GitHub Release, downloads `miffy-hq.exe`, swaps it with `self_replace`, and
//! relaunches with `--skip-update-check`. If anything fails, times out, or no
//! update exists, the window closes and the normal app (and splash) starts.

use serde_json::Value;
use slint::{ComponentHandle, PhysicalPosition, Timer, TimerMode};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::UpdaterWindow;

const GITHUB_OWNER: &str = "ViruZero";
const GITHUB_REPO: &str = "miffy-hq";
const UPDATE_ASSET: &str = "miffy-hq.exe";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const API_TIMEOUT: Duration = Duration::from_millis(2200);
const CHECK_WINDOW: Duration = Duration::from_millis(2500);
const UI_TICK: Duration = Duration::from_millis(40);
const FALLBACK_PAUSE: Duration = Duration::from_millis(800);
const INSTALLING_PAUSE: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Checking,
    Downloading,
    Installing,
    Starting,
}

#[derive(Clone)]
struct UiState {
    phase: Phase,
    status: String,
    detail: String,
    subdetail: String,
    size_text: String,
    progress: f32,
    show_size: bool,
    show_skip: bool,
}

impl UiState {
    fn checking() -> Self {
        Self {
            phase: Phase::Checking,
            status: "Checking for updates...".into(),
            detail: "Peeking into the rabbit hole for new features...".into(),
            subdetail: "Connecting to Miffy HQ servers...".into(),
            size_text: String::new(),
            progress: 0.2,
            show_size: false,
            show_skip: true,
        }
    }

    fn starting(detail: impl Into<String>) -> Self {
        Self {
            phase: Phase::Starting,
            status: "Starting Miffy HQ...".into(),
            detail: detail.into(),
            subdetail: "Opening your storybook workspace...".into(),
            size_text: String::new(),
            progress: 1.0,
            show_size: false,
            show_skip: false,
        }
    }

    fn downloading(version: &str, size: u64) -> Self {
        Self {
            phase: Phase::Downloading,
            status: "Downloading update... 0%".into(),
            detail: format!("Miffy HQ {version} is on its way..."),
            subdetail: "Downloading miffy-hq.exe...".into(),
            size_text: if size > 0 {
                format!("0.0 MB of {}", format_mb(size))
            } else {
                "Starting download...".into()
            },
            progress: 0.0,
            show_size: true,
            show_skip: true,
        }
    }

    fn installing(version: &str, size: u64) -> Self {
        Self {
            phase: Phase::Installing,
            status: "Installing update...".into(),
            detail: format!("Swapping in Miffy HQ {version}..."),
            subdetail: "Miffy HQ will reopen in a moment.".into(),
            size_text: if size > 0 {
                format!("{} of {}", format_mb(size), format_mb(size))
            } else {
                String::new()
            },
            progress: 1.0,
            show_size: size > 0,
            show_skip: false,
        }
    }
}

struct Shared {
    state: Mutex<UiState>,
    cancel: AtomicBool,
    done: AtomicBool,
}

impl Shared {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(UiState::checking()),
            cancel: AtomicBool::new(false),
            done: AtomicBool::new(false),
        })
    }

    fn set(&self, change: impl FnOnce(&mut UiState)) {
        if let Ok(mut state) = self.state.lock() {
            change(&mut state);
        }
    }

    fn snapshot(&self) -> UiState {
        self.state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_else(|_| UiState::checking())
    }

    fn phase(&self) -> Phase {
        self.state.lock().map(|state| state.phase).unwrap_or(Phase::Checking)
    }

    fn start_fallback(&self, detail: impl Into<String>) {
        self.cancel.store(true, Ordering::SeqCst);
        self.set(|state| *state = UiState::starting(detail));
    }
}

#[derive(Clone, Debug)]
struct ReleaseAsset {
    version: String,
    url: String,
    size: u64,
}

enum CheckOutcome {
    Update(ReleaseAsset),
    Fallback(String),
}

/// Show the framed updater and run its event loop. Returns the still-visible
/// window so the caller can keep it on screen while the main window loads.
/// The caller hides it immediately before showing the splash. If an update was
/// installed, this function spawns the new process and exits instead.
pub fn run_prelaunch() -> Result<UpdaterWindow, String> {
    let window = UpdaterWindow::new().map_err(|err| format!("cannot create updater window: {err}"))?;
    window.set_version_text(format!("Miffy HQ v{CURRENT_VERSION} • Auto-updater").into());

    let shared = Shared::new();
    {
        let shared = shared.clone();
        window.on_skip(move || {
            // Skip is hidden while installing. Ignore a late click then.
            if shared.phase() != Phase::Installing {
                shared.start_fallback("Opening your workspace with the current version...");
                shared.done.store(true, Ordering::SeqCst);
            }
        });
    }

    window.show().map_err(|err| format!("cannot show updater window: {err}"))?;
    center(&window);

    let timer = Timer::default();
    {
        let weak = window.as_weak();
        let shared = shared.clone();
        let started = Instant::now();
        timer.start(TimerMode::Repeated, UI_TICK, move || {
            let Some(ui) = weak.upgrade() else { return };

            // A slow check must never keep the user on this screen. The
            // network request itself also times out at 2.2 seconds.
            if shared.phase() == Phase::Checking && started.elapsed() >= CHECK_WINDOW {
                shared.start_fallback("The update check took too long. Opening Miffy HQ...");
                shared.done.store(true, Ordering::SeqCst);
            }

            let state = shared.snapshot();
            ui.set_status_text(state.status.into());
            ui.set_detail_text(state.detail.into());
            ui.set_subdetail_text(state.subdetail.into());
            ui.set_size_text(state.size_text.into());
            ui.set_progress(state.progress);
            ui.set_show_size(state.show_size);
            ui.set_show_skip(state.show_skip);

            if shared.done.load(Ordering::SeqCst) {
                let _ = slint::quit_event_loop();
            }
        });
    }

    spawn_worker(shared.clone());

    let loop_result = slint::run_event_loop();
    timer.stop();
    shared.cancel.store(true, Ordering::SeqCst);
    loop_result.map_err(|err| format!("updater event loop: {err}"))?;
    Ok(window)
}

fn spawn_worker(shared: Arc<Shared>) {
    std::thread::spawn(move || {
        let outcome = check_for_update(&shared);
        if shared.cancel.load(Ordering::SeqCst) {
            return;
        }

        match outcome {
            CheckOutcome::Fallback(detail) => {
                shared.set(|state| *state = UiState::starting(detail));
                std::thread::sleep(FALLBACK_PAUSE);
            }
            CheckOutcome::Update(asset) => {
                match download_and_install(&asset, &shared) {
                    InstallResult::Installed => return, // process::exit was called
                    InstallResult::Cancelled => return,
                    InstallResult::Failed(message) => {
                        shared.set(|state| *state = UiState::starting(message));
                        std::thread::sleep(FALLBACK_PAUSE);
                    }
                }
            }
        }

        shared.done.store(true, Ordering::SeqCst);
    });
}

fn check_for_update(shared: &Shared) -> CheckOutcome {
    if shared.cancel.load(Ordering::SeqCst) {
        return CheckOutcome::Fallback("Opening Miffy HQ...".to_string());
    }

    let url = format!("https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/latest");
    let agent = ureq::AgentBuilder::new().timeout(API_TIMEOUT).build();
    let response = agent
        .get(&url)
        .set("User-Agent", "Miffy-HQ-Updater")
        .set("Accept", "application/vnd.github+json")
        .call();

    let response = match response {
        Ok(response) => response,
        Err(ureq::Error::Status(404, _)) => {
            return CheckOutcome::Fallback("No published update yet. Starting Miffy HQ...".to_string())
        }
        Err(ureq::Error::Status(403, _)) => {
            return CheckOutcome::Fallback(
                "GitHub is rate-limiting update checks. Starting Miffy HQ...".to_string(),
            )
        }
        Err(ureq::Error::Status(code, _)) => {
            return CheckOutcome::Fallback(format!("GitHub returned HTTP {code}. Starting Miffy HQ..."))
        }
        Err(ureq::Error::Transport(err)) => {
            return CheckOutcome::Fallback(format!("Could not reach GitHub ({err}). Starting Miffy HQ..."))
        }
    };

    let json: Value = match response.into_json() {
        Ok(json) => json,
        Err(_) => {
            return CheckOutcome::Fallback(
                "GitHub sent an unexpected reply. Starting Miffy HQ...".to_string(),
            )
        }
    };

    let tag = match json.get("tag_name").and_then(Value::as_str) {
        Some(tag) => tag,
        None => {
            return CheckOutcome::Fallback(
                "The latest release has no version tag. Starting Miffy HQ...".to_string(),
            )
        }
    };

    if !is_newer(tag, CURRENT_VERSION) {
        return CheckOutcome::Fallback(format!("Miffy HQ v{CURRENT_VERSION} is up to date."));
    }

    match pick_binary_asset(&json, tag) {
        Some(asset) => CheckOutcome::Update(asset),
        None => CheckOutcome::Fallback(
            "The latest release has no Windows update file yet. Starting Miffy HQ...".to_string(),
        ),
    }
}

fn pick_binary_asset(json: &Value, version: &str) -> Option<ReleaseAsset> {
    let assets = json.get("assets")?.as_array()?;
    for asset in assets {
        let name = asset.get("name").and_then(Value::as_str).unwrap_or("");
        if !name.eq_ignore_ascii_case(UPDATE_ASSET) {
            continue;
        }
        let url = asset.get("browser_download_url").and_then(Value::as_str)?;
        let size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
        return Some(ReleaseAsset {
            version: version.trim_start_matches(['v', 'V']).to_string(),
            url: url.to_string(),
            size,
        });
    }
    None
}

enum InstallResult {
    Installed,
    Cancelled,
    Failed(String),
}

fn download_and_install(asset: &ReleaseAsset, shared: &Shared) -> InstallResult {
    shared.set(|state| *state = UiState::downloading(&asset.version, asset.size));

    let temp_path = std::env::temp_dir().join(format!("miffy-hq-update-{}.exe", std::process::id()));
    if let Err(message) = download(asset, shared, &temp_path) {
        let _ = std::fs::remove_file(&temp_path);
        if shared.cancel.load(Ordering::SeqCst) {
            return InstallResult::Cancelled;
        }
        return InstallResult::Failed(message);
    }

    if shared.cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&temp_path);
        return InstallResult::Cancelled;
    }

    shared.set(|state| *state = UiState::installing(&asset.version, asset.size));
    std::thread::sleep(INSTALLING_PAUSE);

    if shared.cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(&temp_path);
        return InstallResult::Cancelled;
    }

    if let Err(err) = self_replace::self_replace(&temp_path) {
        let _ = std::fs::remove_file(&temp_path);
        return InstallResult::Failed(format!(
            "The update could not be installed. Opening Miffy HQ... ({err})"
        ));
    }

    match relaunch() {
        Ok(()) => InstallResult::Installed,
        Err(err) => InstallResult::Failed(format!(
            "Miffy HQ {version} is installed, but it could not restart. Open it again. ({err})",
            version = asset.version
        )),
    }
}

fn download(asset: &ReleaseAsset, shared: &Shared, temp_path: &Path) -> Result<(), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(20))
        .build();
    let response = agent
        .get(&asset.url)
        .set("User-Agent", "Miffy-HQ-Updater")
        .call()
        .map_err(|err| format!("The update download failed ({err}). Starting the current version..."))?;

    let mut reader = response.into_reader();
    let mut file = File::create(temp_path)
        .map_err(|err| format!("Cannot create the update file ({err}). Starting the current version..."))?;

    let total = asset.size;
    let mut downloaded: u64 = 0;
    let mut buffer = [0u8; 64 * 1024];
    let mut last_update = Instant::now();

    loop {
        if shared.cancel.load(Ordering::SeqCst) {
            drop(file);
            let _ = std::fs::remove_file(temp_path);
            return Err("Update cancelled.".into());
        }

        let read = reader
            .read(&mut buffer)
            .map_err(|err| format!("The update download stopped ({err}). Starting the current version..."))?;
        if read == 0 {
            break;
        }

        file.write_all(&buffer[..read])
            .map_err(|err| format!("Cannot write the update file ({err}). Starting the current version..."))?;
        downloaded += read as u64;

        if last_update.elapsed() >= Duration::from_millis(80) || (total > 0 && downloaded >= total) {
            let fraction = if total > 0 {
                (downloaded as f32 / total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let percent = (fraction * 100.0).round() as i32;
            shared.set(|state| {
                state.phase = Phase::Downloading;
                state.progress = fraction;
                state.status = format!("Downloading update... {percent}%");
                state.size_text = if total > 0 {
                    format!("{} of {}", format_mb(downloaded), format_mb(total))
                } else {
                    format!("{} downloaded", format_mb(downloaded))
                };
            });
            last_update = Instant::now();
        }
    }

    file.flush()
        .map_err(|err| format!("Cannot finish the update file ({err}). Starting the current version..."))?;
    drop(file);

    if total > 0 && downloaded != total {
        let _ = std::fs::remove_file(temp_path);
        return Err("The update download was incomplete. Starting the current version...".into());
    }

    let mut magic = [0u8; 2];
    File::open(temp_path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .map_err(|_| "The update file could not be checked. Starting the current version...".to_string())?;
    if &magic != b"MZ" {
        let _ = std::fs::remove_file(temp_path);
        return Err("The update file is not a Windows program. Starting the current version...".into());
    }

    shared.set(|state| {
        state.progress = 1.0;
        state.status = "Downloading update... 100%".into();
        state.size_text = if total > 0 {
            format!("{} of {}", format_mb(total), format_mb(total))
        } else {
            format!("{} downloaded", format_mb(downloaded))
        };
    });

    Ok(())
}

fn relaunch() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|err| err.to_string())?;
    let mut command = std::process::Command::new(&exe);
    command.arg("--skip-update-check");
    if let Some(dir) = exe.parent() {
        command.current_dir(dir);
    }
    command.spawn().map_err(|err| err.to_string())?;
    std::process::exit(0);
}

fn center(window: &UpdaterWindow) {
    #[cfg(not(windows))]
    let _ = window;
    #[cfg(windows)]
    {
        let scale = window.window().scale_factor();
        let width = (420.0 * scale).round() as i32;
        let height = (560.0 * scale).round() as i32;

        // The main app opens on the top monitor. Put the updater there too so
        // the handoff does not jump across the desktop.
        if let Some(monitor) = crate::window::find_top_monitor() {
            let x = monitor.left + ((monitor.width - width) / 2).max(0);
            let y = monitor.top + ((monitor.height - height) / 2).max(0);
            window.window().set_position(PhysicalPosition::new(x, y));
            return;
        }

        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        let screen_width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let screen_height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        window.window().set_position(PhysicalPosition::new(
            ((screen_width - width) / 2).max(0),
            ((screen_height - height) / 2).max(0),
        ));
    }
}

fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch_text = parts.next().unwrap_or("0");
    let patch_digits: String = patch_text.chars().take_while(|c| c.is_ascii_digit()).collect();
    let patch = if patch_digits.is_empty() { 0 } else { patch_digits.parse().ok()? };
    Some((major, minor, patch))
}

fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_prefixed_versions() {
        assert_eq!(parse_version("0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_version("v2.14.3"), Some((2, 14, 3)));
        assert_eq!(parse_version("1.2"), Some((1, 2, 0)));
        assert_eq!(parse_version("1.2.3-beta.4"), Some((1, 2, 3)));
        assert_eq!(parse_version("not-a-version"), None);
    }

    #[test]
    fn detects_only_newer_versions() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }

    #[test]
    fn picks_only_the_plain_binary_asset() {
        let json = serde_json::json!({
            "tag_name": "v0.2.0",
            "assets": [
                {"name": "Miffy-HQ-Setup-v0.2.0.exe", "browser_download_url": "https://example.com/setup.exe", "size": 900},
                {"name": "miffy-hq.exe", "browser_download_url": "https://example.com/miffy-hq.exe", "size": 1234}
            ]
        });
        let asset = pick_binary_asset(&json, "v0.2.0").expect("binary asset");
        assert_eq!(asset.url, "https://example.com/miffy-hq.exe");
        assert_eq!(asset.size, 1234);
        assert_eq!(asset.version, "0.2.0");

        let setup_only = serde_json::json!({
            "tag_name": "v0.2.0",
            "assets": [{"name": "Miffy-HQ-Setup-v0.2.0.exe", "browser_download_url": "https://example.com/setup.exe", "size": 900}]
        });
        assert!(pick_binary_asset(&setup_only, "v0.2.0").is_none());
    }

    #[test]
    fn formats_download_sizes() {
        assert_eq!(format_mb(0), "0.0 MB");
        assert_eq!(format_mb(1024 * 1024), "1.0 MB");
        assert_eq!(format_mb(32 * 1024 * 1024), "32.0 MB");
    }
}
