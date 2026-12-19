//! Pre-launch automatic updater.
//!
//! The updater window is created before `MainWindow`. It checks the latest
//! GitHub Release, syncs the storybook asset bundle, and then swaps in
//! `miffy-hq.exe` with `self_replace`. If an update is installed it relaunches
//! with `--skip-update-check`.
//!
//! A second path runs when the app was relaunched after an exe-only update: if
//! `assets/.asset_version` does not match this binary, the same window fetches
//! and installs the asset bundle before the splash starts. Every asset write is
//! confined to `assets/`; staging and backup folders sit next to it.
//!
//! The updater also repairs the Inno Setup install itself. `.installer_version`
//! is written by the installer. When it is missing or older than this binary,
//! the updater downloads the versioned setup and runs it silently in place, then
//! exits so Inno can replace the exe, assets, and uninstaller without locks.

use serde_json::Value;
use slint::{ComponentHandle, PhysicalPosition, Timer, TimerMode};
use std::cell::Cell;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zip::read::ZipFile;
use zip::ZipArchive;

use crate::crayon_fill::WaxFill;
use crate::UpdaterWindow;

const GITHUB_OWNER: &str = "ViruZero";
const GITHUB_REPO: &str = "miffy-hq";
const UPDATE_ASSET: &str = "miffy-hq.exe";
const ASSET_BUNDLE: &str = "miffy-hq-assets.zip";
const ASSET_VERSION_FILE: &str = ".asset_version";
const INSTALLER_VERSION_FILE: &str = ".installer_version";
const ASSETS_DIR: &str = "assets";
const STAGING_DIR: &str = "assets_staging";
const OLD_ASSETS_DIR: &str = "assets_old";
const SETUP_ASSET_PREFIX: &str = "Miffy-HQ-Setup-v";
const SILENT_SETUP_MARKER: &str = "miffy-hq-silent-setup.attempt";
// A failed setup must not download itself again on every launch. Keep the
// marker long enough to cover a slow download and a first relaunch.
const SILENT_SETUP_GUARD: Duration = Duration::from_secs(60 * 60);
// These folders accept user-created content. A bundle update overwrites the
// files it ships, but keeps custom files that are not in the new bundle.
const USER_ASSET_DIRS: &[&str] = &["music", "avatars", "packs", "study"];
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

// Only the small GitHub metadata request uses a total deadline. File
// downloads must not: the asset bundle can pass 200 MB, and a total deadline
// would abort a slow but healthy download. They use per-read limits instead.
const API_TIMEOUT: Duration = Duration::from_millis(2200);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(120);
// The asset bridge may need two metadata requests (exact tag, then latest),
// so the give-up window covers both 2.2-second deadlines plus overhead.
const CHECK_WINDOW: Duration = Duration::from_secs(6);
const UI_TICK: Duration = Duration::from_millis(16);
const FALLBACK_PAUSE: Duration = Duration::from_millis(800);
const INSTALLING_PAUSE: Duration = Duration::from_millis(350);
// A quick, up-to-date launch still gets one full crayon sweep (0.95 s plus a
// short settle hold) before Miffy HQ opens. Real downloads ease normally.
const SWEEP_SECS: f32 = 0.95;
const SETTLE_HOLD: Duration = Duration::from_millis(200);
const FAST_SETTLE: Duration = Duration::from_millis(70);
// Lively back-and-forth scribble: one pass every ~320 ms.
const SCRIBBLE_HZ: f32 = 3.1;
const SCRIBBLE_TAU: f32 = 0.05;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Checking,
    Downloading,
    Unpacking,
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
            // A fresh launch starts at 0%, so a quick up-to-date check can give
            // the user a real 0 -> 100 crayon sweep.
            progress: 0.0,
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

    fn downloading(version: &str, label: &str, size: u64) -> Self {
        Self {
            phase: Phase::Downloading,
            status: "Downloading updates...".into(),
            detail: format!("Miffy HQ v{version} is on its way..."),
            subdetail: format!("Downloading {label}..."),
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

    fn unpacking(version: &str, total_files: usize) -> Self {
        Self {
            phase: Phase::Unpacking,
            status: "Unpacking storybook assets...".into(),
            detail: format!("Miffy HQ v{version}"),
            subdetail: "Unpacking: assets/".into(),
            size_text: format!("0 / {total_files} files"),
            progress: 0.0,
            show_size: true,
            show_skip: true,
        }
    }

    fn installing(version: &str, size: u64) -> Self {
        Self {
            phase: Phase::Installing,
            status: "Installing update...".into(),
            detail: format!("Swapping in Miffy HQ v{version}..."),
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
    cancel_allowed: AtomicBool,
    done: AtomicBool,
}

impl Shared {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(UiState::checking()),
            cancel: AtomicBool::new(false),
            cancel_allowed: AtomicBool::new(true),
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
        self.state
            .lock()
            .map(|state| state.phase)
            .unwrap_or(Phase::Checking)
    }

    fn start_fallback(&self, detail: impl Into<String>) {
        self.cancel.store(true, Ordering::SeqCst);
        self.set(|state| *state = UiState::starting(detail));
    }

    fn request_cancel(&self) -> bool {
        if !self.cancel_allowed.load(Ordering::SeqCst) {
            return false;
        }
        self.start_fallback("Opening your workspace with the current version...");
        self.done.store(true, Ordering::SeqCst);
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UpdateMode {
    /// Check the latest release and update the executable and assets.
    Normal,
    /// The executable was just replaced. Only catch up the asset bundle.
    AssetsOnly,
}

#[derive(Clone, Debug)]
struct ReleaseAsset {
    version: String,
    url: String,
    size: u64,
}

struct ReleaseInfo {
    tag: String,
    version: String,
    json: Value,
}

impl ReleaseInfo {
    fn asset(&self, name: &str) -> Option<ReleaseAsset> {
        pick_asset(&self.json, name, &self.version)
    }
}

enum ReleaseFetch {
    NotFound,
    Error(String),
}

/// True when the on-disk asset bundle matches this binary's version.
pub fn assets_match_version(assets_dir: &Path) -> bool {
    asset_version(assets_dir)
        .map(|version| version == CURRENT_VERSION)
        .unwrap_or(false)
}

fn asset_version(assets_dir: &Path) -> Option<String> {
    fs::read_to_string(assets_dir.join(ASSET_VERSION_FILE))
        .ok()
        .map(|raw| normalize_version(raw.trim()))
        .filter(|version| !version.is_empty())
}

fn write_asset_version(dir: &Path, version: &str) -> Result<(), String> {
    fs::create_dir_all(dir)
        .map_err(|err| format!("Cannot create the asset folder ({err})."))?;
    fs::write(dir.join(ASSET_VERSION_FILE), normalize_version(version))
        .map_err(|err| format!("Cannot write the asset version ({err})."))
}

/// Folder that holds `miffy-hq.exe`. This is also the Inno install folder.
pub fn install_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// True only for an Inno Setup install. A dev or portable copy has no
/// uninstaller, so it must never start a setup over its own folder.
fn is_installed_copy(install_path: &Path) -> bool {
    install_path.join("unins000.exe").is_file()
}

fn installer_version(install_dir: &Path) -> Option<String> {
    fs::read_to_string(install_dir.join(INSTALLER_VERSION_FILE))
        .ok()
        .map(|raw| normalize_version(raw.trim()))
        .filter(|version| !version.is_empty())
}

/// True when the installed uninstaller is older than the given version. A
/// missing or unreadable stamp counts as old, which bridges v0.1.0 installs.
fn installer_version_outdated(install_dir: &Path, current: &str) -> bool {
    match (
        installer_version(install_dir).and_then(|version| parse_version(&version)),
        parse_version(current),
    ) {
        (Some(installed), Some(current)) => installed < current,
        _ => true,
    }
}

/// True only when the stamp equals the given version. A newer stamp is not a
/// success for this binary, so it must not clear the setup-attempt guard.
fn installer_version_matches(install_dir: &Path, version: &str) -> bool {
    match (
        installer_version(install_dir).and_then(|stamp| parse_version(&stamp)),
        parse_version(version),
    ) {
        (Some(stamp), Some(expected)) => stamp == expected,
        _ => false,
    }
}

/// True when the installed Inno Setup uninstaller is not older than this binary.
pub fn installer_matches_version(install_dir: &Path) -> bool {
    !installer_version_outdated(install_dir, CURRENT_VERSION)
}

fn silent_setup_marker_path() -> PathBuf {
    std::env::temp_dir().join(SILENT_SETUP_MARKER)
}

fn silent_setup_attempt_is_recent() -> bool {
    let path = silent_setup_marker_path();
    let Ok(metadata) = fs::metadata(&path) else {
        return false;
    };
    let recent = metadata
        .modified()
        .ok()
        .and_then(|time| time.elapsed().ok())
        .map(|age| age < SILENT_SETUP_GUARD)
        .unwrap_or(false);
    if !recent {
        let _ = fs::remove_file(&path);
    }
    recent
}

fn mark_silent_setup_attempt(version: &str) {
    let _ = fs::write(silent_setup_marker_path(), normalize_version(version));
}

pub fn clear_silent_setup_marker() {
    let _ = fs::remove_file(silent_setup_marker_path());
}

/// Clear a failed-attempt guard only when this binary's exact installer stamp
/// is on disk. A stamp that moved ahead of the exe must keep the guard.
pub fn clear_silent_setup_marker_if_current(install_dir: &Path) {
    if installer_version_matches(install_dir, CURRENT_VERSION) {
        clear_silent_setup_marker();
    }
}

fn setup_asset_name(version: &str) -> String {
    format!("{SETUP_ASSET_PREFIX}{}.exe", normalize_version(version))
}

fn silent_setup_args(install_dir: &Path) -> Vec<String> {
    vec![
        "/VERYSILENT".to_string(),
        "/SUPPRESSMSGBOXES".to_string(),
        "/NORESTART".to_string(),
        "/SP-".to_string(),
        "/CLOSEAPPLICATIONS".to_string(),
        format!("/DIR={}", install_dir.display()),
    ]
}

/// Remove setup downloads left by an earlier run. A running setup keeps its
/// own file locked, so a failed delete is fine.
fn cleanup_old_setup_downloads() {
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy().to_ascii_lowercase();
        if !name.starts_with("miffy-hq-setup-") || !name.ends_with(".exe") {
            continue;
        }
        let stale = entry
            .metadata()
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|time| time.elapsed().ok())
            .map(|age| age > Duration::from_secs(60 * 60))
            .unwrap_or(false);
        if stale {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Show the framed updater and run its event loop. Returns the still-visible
/// window so the caller can keep it on screen while the main window loads.
/// The caller hides it immediately before showing the splash. If an update was
/// installed, this function spawns the new process and exits instead.
pub fn run_prelaunch(mode: UpdateMode) -> Result<UpdaterWindow, String> {
    cleanup_old_setup_downloads();
    let window = UpdaterWindow::new().map_err(|err| format!("cannot create updater window: {err}"))?;
    window.set_version_text(format!("Miffy HQ v{CURRENT_VERSION} • Auto-updater").into());

    let shared = Shared::new();
    let skipped = Rc::new(Cell::new(false));
    {
        let shared = shared.clone();
        let skipped = skipped.clone();
        window.on_skip(move || {
            skipped.set(true);
            shared.request_cancel();
        });
    }

    let wax = WaxFill::new();

    // Place the resting crayon before the window appears, so its first frame
    // never shows the sprite at the top-left corner.
    let resting = wax.frame(0.0, 0.0, 0.0);
    window.set_fill_image(resting.image);
    window.set_crayon_dx(resting.tip_dx);
    window.set_crayon_dy(resting.tip_dy);
    window.set_speck_alpha(resting.specks);

    window.show().map_err(|err| format!("cannot show updater window: {err}"))?;
    center(&window);

    let timer = Timer::default();
    {
        let weak = window.as_weak();
        let shared = shared.clone();
        let skipped = skipped.clone();
        let started = Instant::now();
        let mut display_progress = 0.0f32;
        let mut scribble_phase = 0.0f32;
        let mut scribble_energy = 0.0f32;
        // One presentation sweep for a quick launch. It starts on the final
        // phase and can outlive the worker's short pause.
        let mut sweep: Option<(Instant, f32)> = None;
        let mut settled_at: Option<Instant> = None;
        let mut last_tick = Instant::now();
        timer.start(TimerMode::Repeated, UI_TICK, move || {
            let Some(ui) = weak.upgrade() else { return };

            // A slow check must never keep the user on this screen. The
            // metadata requests also time out at 2.2 seconds each.
            if shared.phase() == Phase::Checking && started.elapsed() >= CHECK_WINDOW {
                shared.start_fallback("The update check took too long. Opening Miffy HQ...");
                shared.done.store(true, Ordering::SeqCst);
            }

            let state = shared.snapshot();
            let now = Instant::now();
            let dt = now
                .duration_since(last_tick)
                .as_secs_f32()
                .clamp(0.001, 0.12);
            last_tick = now;
            let target = state.progress.clamp(0.0, 1.0);
            let quick_exit = skipped.get();

            if sweep.is_none()
                && display_progress < 1.0
                && (state.phase == Phase::Starting || quick_exit)
            {
                sweep = Some((now, display_progress));
            }

            if target < display_progress - 0.01 && sweep.is_none() {
                // A new phase resets the bar. Empty it at once so it does not
                // look like the download is running backwards.
                display_progress = target;
            } else if let Some((at, from)) = sweep {
                // Smoothstep over ~0.95 s, so even an instant up-to-date check
                // still lets the user watch the crayon color the whole bar.
                let secs = if quick_exit { 0.16 } else { SWEEP_SECS };
                let t = (at.elapsed().as_secs_f32() / secs).clamp(0.0, 1.0);
                let eased = from + (1.0 - from) * ease_in_out(t);
                display_progress = display_progress.max(eased);
                if t >= 1.0 {
                    display_progress = 1.0;
                }
            } else {
                // Smooth the visible bar toward the real value. A 0.105 s time
                // constant reaches the target in about half a second.
                display_progress +=
                    (target - display_progress) * (1.0 - (-dt / 0.105).exp());
                if (target - display_progress).abs() < 0.002 {
                    display_progress = target;
                }
            }
            // The crayon scribbles while wax is going down, then eases to its
            // resting pose at 100%. The phase stops with the energy.
            let active = display_progress > 0.0 && display_progress < 1.0;
            let wanted_energy = if active { 1.0 } else { 0.0 };
            scribble_energy +=
                (wanted_energy - scribble_energy) * (1.0 - (-dt / SCRIBBLE_TAU).exp());
            if active {
                scribble_phase = (scribble_phase + dt * SCRIBBLE_HZ).fract();
            } else if scribble_energy < 0.004 {
                scribble_energy = 0.0;
            }

            let frame = wax.frame(display_progress, scribble_phase, scribble_energy);
            ui.set_fill_image(frame.image);
            ui.set_crayon_dx(frame.tip_dx);
            ui.set_crayon_dy(frame.tip_dy);
            ui.set_speck_alpha(frame.specks);

            ui.set_status_text(state.status.into());
            ui.set_detail_text(state.detail.into());
            ui.set_subdetail_text(state.subdetail.into());
            ui.set_size_text(state.size_text.into());
            ui.set_show_size(state.show_size);
            ui.set_show_skip(state.show_skip);

            // Hold the finished bar for a moment so the crayon visibly settles.
            if shared.done.load(Ordering::SeqCst) && display_progress >= 1.0 {
                let at = *settled_at.get_or_insert(now);
                let hold = if quick_exit { FAST_SETTLE } else { SETTLE_HOLD };
                if at.elapsed() >= hold {
                    let _ = slint::quit_event_loop();
                }
            }
        });
    }

    spawn_worker(shared.clone(), mode);

    let loop_result = slint::run_event_loop();
    timer.stop();
    shared.cancel.store(true, Ordering::SeqCst);
    loop_result.map_err(|err| format!("updater event loop: {err}"))?;
    Ok(window)
}

/// Smoothstep, used for the one-second launch sweep.
fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn spawn_worker(shared: Arc<Shared>, mode: UpdateMode) {
    std::thread::spawn(move || {
        let result = match mode {
            UpdateMode::Normal => run_normal_update(&shared),
            UpdateMode::AssetsOnly => run_asset_catch_up(&shared),
        };
        if shared.cancel.load(Ordering::SeqCst) {
            return;
        }

        match result {
            Ok(WorkerOutcome::Restarted) => return, // process::exit was called
            Ok(WorkerOutcome::Launch(detail)) => {
                shared.set(|state| *state = UiState::starting(detail));
                std::thread::sleep(FALLBACK_PAUSE);
            }
            Err(message) => {
                shared.set(|state| *state = UiState::starting(message));
                std::thread::sleep(FALLBACK_PAUSE);
            }
        }

        shared.done.store(true, Ordering::SeqCst);
    });
}

enum WorkerOutcome {
    Restarted,
    Launch(String),
}

fn run_normal_update(shared: &Shared) -> Result<WorkerOutcome, String> {
    // If a previous run was interrupted after moving assets aside, put them
    // back before any network work. An offline launch must still have artwork.
    if let Err(err) = recover_assets(
        Path::new(ASSETS_DIR),
        Path::new(OLD_ASSETS_DIR),
        Path::new(STAGING_DIR),
    ) {
        return Err(err);
    }
    if shared.cancel.load(Ordering::SeqCst) {
        return Err("Update cancelled.".to_string());
    }

    let release = match fetch_release_info(&latest_release_url()) {
        Ok(release) => release,
        Err(ReleaseFetch::NotFound) => {
            return Ok(WorkerOutcome::Launch(
                "No published update yet. Starting Miffy HQ...".to_string(),
            ))
        }
        Err(ReleaseFetch::Error(message)) => return Err(message),
    };

    if shared.cancel.load(Ordering::SeqCst) {
        return Err("Update cancelled.".to_string());
    }

    if !is_at_least(&release.tag, CURRENT_VERSION) {
        return Ok(WorkerOutcome::Launch(format!(
            "Miffy HQ v{CURRENT_VERSION} is up to date."
        )));
    }

    // A newer release with a setup, or an old uninstaller for this version,
    // gets a full silent install. The setup replaces the exe, assets, and
    // uninstaller together, so there is no second binary swap afterwards.
    let install_path = install_dir();
    attempt_installer_upgrade(shared, &release, &install_path)?;
    if shared.cancel.load(Ordering::SeqCst) {
        return Err("Update cancelled.".to_string());
    }

    let assets_current = asset_version(Path::new(ASSETS_DIR)).as_deref()
        == Some(release.version.as_str());
    let newer = is_newer(&release.tag, CURRENT_VERSION);

    if !newer && assets_current {
        return Ok(WorkerOutcome::Launch(format!(
            "Miffy HQ v{CURRENT_VERSION} is up to date."
        )));
    }

    if !assets_current {
        if let Some(asset) = release.asset(ASSET_BUNDLE) {
            if let Err(err) = sync_assets(shared, &asset, &release.version) {
                if shared.cancel.load(Ordering::SeqCst) {
                    return Err(err);
                }
                // The code update can still proceed. The new binary's
                // post-update check will retry the asset bundle next launch.
                eprintln!("[updater] asset update skipped: {err}");
            }
        }
    }

    if !newer {
        return Ok(WorkerOutcome::Launch(format!(
            "Miffy HQ v{CURRENT_VERSION} is up to date."
        )));
    }

    let exe = release
        .asset(UPDATE_ASSET)
        .ok_or_else(|| "The release has no Windows update file yet.".to_string())?;
    match download_and_install(&exe, shared) {
        InstallResult::Installed => Ok(WorkerOutcome::Restarted),
        InstallResult::Cancelled => Err("Update cancelled.".to_string()),
        InstallResult::Failed(message) => Err(message),
    }
}

fn run_asset_catch_up(shared: &Shared) -> Result<WorkerOutcome, String> {
    if let Err(err) = recover_assets(
        Path::new(ASSETS_DIR),
        Path::new(OLD_ASSETS_DIR),
        Path::new(STAGING_DIR),
    ) {
        return Err(err);
    }
    if shared.cancel.load(Ordering::SeqCst) {
        return Err("Update cancelled.".to_string());
    }

    // This path runs after an exe-only update, including the v0.1.0 bridge.
    // Finish the uninstaller upgrade before the asset check so a setup can
    // replace both the assets and the uninstaller in one pass.
    let install_path = install_dir();
    let assets_ready = assets_match_version(Path::new(ASSETS_DIR));
    let installer_ready = installer_matches_version(&install_path);
    if assets_ready && installer_ready {
        clear_silent_setup_marker_if_current(&install_path);
        return Ok(WorkerOutcome::Launch(format!(
            "Miffy HQ v{CURRENT_VERSION} is up to date."
        )));
    }

    let release = fetch_release_for_current()?;
    if shared.cancel.load(Ordering::SeqCst) {
        return Err("Update cancelled.".to_string());
    }
    if !installer_ready {
        attempt_installer_upgrade(shared, &release, &install_path)?;
    }

    if assets_match_version(Path::new(ASSETS_DIR)) {
        return Ok(WorkerOutcome::Launch(
            "Storybook assets are up to date.".to_string(),
        ));
    }
    let asset = release.asset(ASSET_BUNDLE).ok_or_else(|| {
        "This release has no storybook asset bundle yet. Starting Miffy HQ...".to_string()
    })?;
    sync_assets(shared, &asset, &release.version)?;
    Ok(WorkerOutcome::Launch(
        "Storybook assets are up to date.".to_string(),
    ))
}

fn fetch_release_for_current() -> Result<ReleaseInfo, String> {
    let tag_url = format!(
        "https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/tags/v{CURRENT_VERSION}"
    );
    match fetch_release_info(&tag_url) {
        Ok(release) => Ok(release),
        Err(ReleaseFetch::NotFound) => {
            let release = fetch_release_info(&latest_release_url()).map_err(release_error)?;
            if !is_at_least(&release.tag, CURRENT_VERSION) {
                return Err("No matching storybook asset release was found.".to_string());
            }
            Ok(release)
        }
        Err(ReleaseFetch::Error(message)) => Err(message),
    }
}

fn latest_release_url() -> String {
    format!("https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/latest")
}

fn release_error(error: ReleaseFetch) -> String {
    match error {
        ReleaseFetch::NotFound => "No published release was found.".to_string(),
        ReleaseFetch::Error(message) => message,
    }
}

fn fetch_release_info(url: &str) -> Result<ReleaseInfo, ReleaseFetch> {
    let agent = ureq::AgentBuilder::new().timeout(API_TIMEOUT).build();
    let response = agent
        .get(url)
        .set("User-Agent", "Miffy-HQ-Updater")
        .set("Accept", "application/vnd.github+json")
        .call();

    let response = match response {
        Ok(response) => response,
        Err(ureq::Error::Status(404, _)) => return Err(ReleaseFetch::NotFound),
        Err(ureq::Error::Status(403, _)) => {
            return Err(ReleaseFetch::Error(
                "GitHub is rate-limiting update checks.".to_string(),
            ))
        }
        Err(ureq::Error::Status(code, _)) => {
            return Err(ReleaseFetch::Error(format!(
                "GitHub returned HTTP {code}."
            )))
        }
        Err(ureq::Error::Transport(err)) => {
            return Err(ReleaseFetch::Error(format!(
                "Could not reach GitHub ({err})."
            )))
        }
    };

    let json: Value = response
        .into_json()
        .map_err(|_| ReleaseFetch::Error("GitHub sent an unexpected reply.".to_string()))?;
    let tag = json
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| ReleaseFetch::Error("The release has no version tag.".to_string()))?;
    let version = normalize_version(tag);
    if version.is_empty() {
        return Err(ReleaseFetch::Error(
            "The release has an empty version tag.".to_string(),
        ));
    }
    Ok(ReleaseInfo {
        tag: tag.to_string(),
        version,
        json,
    })
}

fn pick_asset(json: &Value, name: &str, version: &str) -> Option<ReleaseAsset> {
    let assets = json.get("assets")?.as_array()?;
    for asset in assets {
        let asset_name = asset.get("name").and_then(Value::as_str).unwrap_or("");
        if !asset_name.eq_ignore_ascii_case(name) {
            continue;
        }
        let url = asset.get("browser_download_url").and_then(Value::as_str)?;
        let size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
        return Some(ReleaseAsset {
            version: normalize_version(version),
            url: url.to_string(),
            size,
        });
    }
    None
}

#[cfg(test)]
fn pick_binary_asset(json: &Value, version: &str) -> Option<ReleaseAsset> {
    pick_asset(json, UPDATE_ASSET, version)
}

enum SetupOutcome {
    NotNeeded,
    Failed(String),
}

fn attempt_installer_upgrade(
    shared: &Shared,
    release: &ReleaseInfo,
    install_path: &Path,
) -> Result<(), String> {
    match launch_installer_setup(shared, release, install_path) {
        SetupOutcome::NotNeeded => Ok(()),
        SetupOutcome::Failed(err) => {
            if shared.cancel.load(Ordering::SeqCst) {
                Err(err)
            } else {
                eprintln!("[updater] installer upgrade skipped: {err}");
                Ok(())
            }
        }
    }
}

/// Download and start the versioned Inno Setup installer. On success this
/// process exits so Setup can replace the running exe, assets, and uninstaller.
fn launch_installer_setup(
    shared: &Shared,
    release: &ReleaseInfo,
    install_path: &Path,
) -> SetupOutcome {
    // A release build can run from target\release. Only an Inno install has
    // unins000.exe, so never run a setup over any other folder.
    if !is_installed_copy(install_path) {
        return SetupOutcome::NotNeeded;
    }

    let Some(setup) = release.asset(&setup_asset_name(&release.version)) else {
        return SetupOutcome::NotNeeded;
    };
    // Never run a setup whose version is already stamped. If the stamp moved
    // ahead but the exe did not, the binary fallback repairs the exe instead
    // of downloading the same large setup again on every launch.
    if !installer_version_outdated(install_path, &release.version) {
        return SetupOutcome::NotNeeded;
    }

    // A setup that failed or was cancelled must not download again on every
    // launch. The binary and asset fallback still runs after this check.
    if silent_setup_attempt_is_recent() {
        return SetupOutcome::NotNeeded;
    }

    mark_silent_setup_attempt(&release.version);
    shared.set(|state| {
        *state = UiState::downloading(&release.version, "Miffy HQ installer", setup.size)
    });

    let temp_path = std::env::temp_dir().join(format!(
        "miffy-hq-setup-{}.exe",
        std::process::id()
    ));
    let _ = fs::remove_file(&temp_path);
    let setup_name = setup_asset_name(&release.version);
    if let Err(err) = download_to_file(&setup, shared, &temp_path, &setup_name, true) {
        let _ = fs::remove_file(&temp_path);
        if shared.cancel.load(Ordering::SeqCst) {
            clear_silent_setup_marker();
        }
        return SetupOutcome::Failed(err);
    }

    if shared.cancel.load(Ordering::SeqCst) {
        let _ = fs::remove_file(&temp_path);
        clear_silent_setup_marker();
        return SetupOutcome::Failed("Update cancelled.".to_string());
    }

    shared.cancel_allowed.store(false, Ordering::SeqCst);
    shared.set(|state| *state = UiState::installing(&release.version, setup.size));
    std::thread::sleep(INSTALLING_PAUSE);

    let mut command = std::process::Command::new(&temp_path);
    command.args(silent_setup_args(install_path));
    command.current_dir(install_path);
    if let Err(err) = command.spawn() {
        shared.cancel_allowed.store(true, Ordering::SeqCst);
        let _ = fs::remove_file(&temp_path);
        return SetupOutcome::Failed(format!(
            "The installer could not start. Opening Miffy HQ... ({err})"
        ));
    }

    // Release every file handle now. Inno replaces miffy-hq.exe, assets, and
    // unins000.exe, then its [Run] entry opens the new app with
    // --skip-update-check. The fresh .installer_version stops another setup.
    shared.done.store(true, Ordering::SeqCst);
    std::process::exit(0);
}

enum InstallResult {
    Installed,
    Cancelled,
    Failed(String),
}

fn download_and_install(asset: &ReleaseAsset, shared: &Shared) -> InstallResult {
    shared.set(|state| *state = UiState::downloading(&asset.version, UPDATE_ASSET, asset.size));

    let temp_path = std::env::temp_dir().join(format!("miffy-hq-update-{}.exe", std::process::id()));
    if let Err(message) = download_to_file(asset, shared, &temp_path, UPDATE_ASSET, true) {
        let _ = fs::remove_file(&temp_path);
        if shared.cancel.load(Ordering::SeqCst) {
            return InstallResult::Cancelled;
        }
        return InstallResult::Failed(message);
    }

    if shared.cancel.load(Ordering::SeqCst) {
        let _ = fs::remove_file(&temp_path);
        return InstallResult::Cancelled;
    }

    shared.cancel_allowed.store(false, Ordering::SeqCst);
    shared.set(|state| *state = UiState::installing(&asset.version, asset.size));
    std::thread::sleep(INSTALLING_PAUSE);

    if shared.cancel.load(Ordering::SeqCst) {
        let _ = fs::remove_file(&temp_path);
        return InstallResult::Cancelled;
    }

    if let Err(err) = self_replace::self_replace(&temp_path) {
        let _ = fs::remove_file(&temp_path);
        return InstallResult::Failed(format!(
            "The update could not be installed. Opening Miffy HQ... ({err})"
        ));
    }

    match relaunch() {
        Ok(()) => InstallResult::Installed,
        Err(err) => InstallResult::Failed(format!(
            "Miffy HQ v{version} is installed, but it could not restart. Open it again. ({err})",
            version = asset.version
        )),
    }
}

fn download_to_file(
    asset: &ReleaseAsset,
    shared: &Shared,
    temp_path: &Path,
    label: &str,
    require_mz: bool,
) -> Result<(), String> {
    if shared.cancel.load(Ordering::SeqCst) {
        return Err("Update cancelled.".to_string());
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(DOWNLOAD_CONNECT_TIMEOUT)
        .timeout_read(DOWNLOAD_READ_TIMEOUT)
        .build();
    let response = agent
        .get(&asset.url)
        .set("User-Agent", "Miffy-HQ-Updater")
        .call()
        .map_err(|err| format!("The download failed ({err})."))?;

    let mut reader = response.into_reader();
    let mut file = File::create(temp_path)
        .map_err(|err| format!("Cannot create the update file ({err})."))?;

    let total = asset.size;
    let mut downloaded: u64 = 0;
    let mut buffer = [0u8; 64 * 1024];
    let mut last_update = Instant::now();

    loop {
        if shared.cancel.load(Ordering::SeqCst) {
            drop(file);
            let _ = fs::remove_file(temp_path);
            return Err("Update cancelled.".to_string());
        }

        let read = reader
            .read(&mut buffer)
            .map_err(|err| format!("The download stopped ({err})."))?;
        if read == 0 {
            break;
        }

        file.write_all(&buffer[..read])
            .map_err(|err| format!("Cannot write the update file ({err})."))?;
        downloaded += read as u64;

        if last_update.elapsed() >= Duration::from_millis(80)
            || (total > 0 && downloaded >= total)
        {
            let fraction = if total > 0 {
                (downloaded as f32 / total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let percent = (fraction * 100.0).round() as i32;
            shared.set(|state| {
                state.phase = Phase::Downloading;
                state.status = "Downloading updates...".into();
                state.progress = fraction;
                state.subdetail = if total > 0 {
                    format!(
                        "Downloading {label}... {percent}% ({} / {})",
                        format_mb(downloaded),
                        format_mb(total)
                    )
                } else {
                    format!("Downloading {label}... {} downloaded", format_mb(downloaded))
                };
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
        .map_err(|err| format!("Cannot finish the update file ({err})."))?;
    drop(file);

    if total > 0 && downloaded != total {
        let _ = fs::remove_file(temp_path);
        return Err("The download was incomplete.".to_string());
    }

    if require_mz {
        let mut magic = [0u8; 2];
        File::open(temp_path)
            .and_then(|mut file| file.read_exact(&mut magic))
            .map_err(|_| "The app update file could not be checked.".to_string())?;
        if &magic != b"MZ" {
            let _ = fs::remove_file(temp_path);
            return Err("The app update is not a Windows program.".to_string());
        }
    }

    shared.set(|state| {
        state.progress = 1.0;
        state.subdetail = format!("Downloaded {label}...");
        state.size_text = if total > 0 {
            format!("{} of {}", format_mb(total), format_mb(total))
        } else {
            format!("{} downloaded", format_mb(downloaded))
        };
    });

    Ok(())
}

fn sync_assets(shared: &Shared, asset: &ReleaseAsset, version: &str) -> Result<(), String> {
    let assets = Path::new(ASSETS_DIR);
    let staging = Path::new(STAGING_DIR);
    let old = Path::new(OLD_ASSETS_DIR);
    let temp = std::env::temp_dir().join(format!(
        "miffy-hq-assets-{}.zip",
        std::process::id()
    ));
    let _ = fs::remove_file(&temp);

    shared.set(|state| *state = UiState::downloading(version, "assets", asset.size));
    if let Err(err) = download_to_file(asset, shared, &temp, "assets", false) {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }

    if shared.cancel.load(Ordering::SeqCst) {
        let _ = fs::remove_file(&temp);
        return Err("Update cancelled.".to_string());
    }

    if let Err(err) = recover_assets(assets, old, staging) {
        let _ = fs::remove_file(&temp);
        return Err(err);
    }

    let result = extract_zip_safe(&temp, staging, shared, version);
    let _ = fs::remove_file(&temp);
    if let Err(err) = result {
        let _ = fs::remove_dir_all(staging);
        return Err(err);
    }

    if let Err(err) = preserve_user_assets(assets, staging) {
        let _ = fs::remove_dir_all(staging);
        return Err(err);
    }

    if let Err(err) = write_asset_version(staging, version) {
        let _ = fs::remove_dir_all(staging);
        return Err(err);
    }

    if shared.cancel.load(Ordering::SeqCst) {
        let _ = fs::remove_dir_all(staging);
        return Err("Update cancelled.".to_string());
    }

    shared.cancel_allowed.store(false, Ordering::SeqCst);
    if shared.cancel.load(Ordering::SeqCst) {
        shared.cancel_allowed.store(true, Ordering::SeqCst);
        let _ = fs::remove_dir_all(staging);
        return Err("Update cancelled.".to_string());
    }
    shared.set(|state| {
        state.phase = Phase::Unpacking;
        state.status = "Unpacking storybook assets...".into();
        state.subdetail = "Finalizing storybook assets...".into();
        state.size_text.clear();
        state.progress = 1.0;
        state.show_skip = false;
    });

    let swap_result = swap_assets(assets, staging, old);
    shared.cancel_allowed.store(true, Ordering::SeqCst);
    if let Err(err) = swap_result {
        shared.set(|state| state.show_skip = true);
        return Err(err);
    }

    shared.set(|state| state.show_skip = true);
    Ok(())
}

/// Copy user-created files into the staged bundle. New bundle files always win;
/// this only fills in paths the release does not provide.
fn preserve_user_assets(assets: &Path, staging: &Path) -> Result<(), String> {
    for dir in USER_ASSET_DIRS {
        let old_dir = assets.join(dir);
        if !old_dir.is_dir() {
            continue;
        }
        copy_missing_files(&old_dir, &staging.join(dir))
            .map_err(|err| format!("Cannot keep your assets/{dir} files ({err})."))?;
    }
    Ok(())
}

fn copy_missing_files(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let target_path = target.join(entry.file_name());
        if file_type.is_dir() {
            if target_path.exists() && !target_path.is_dir() {
                continue;
            }
            copy_missing_files(&entry.path(), &target_path)?;
        } else if file_type.is_file() && !target_path.exists() {
            fs::copy(entry.path(), target_path)?;
        }
    }
    Ok(())
}

/// Restore a backup left by an interrupted swap. Errors are returned so a
/// caller never discards the only complete copy of assets.
fn recover_assets(assets: &Path, old: &Path, staging: &Path) -> Result<(), String> {
    if !assets.exists() && old.is_dir() {
        fs::rename(old, assets)
            .map_err(|err| format!("Cannot restore your assets ({err})."))?;
    }
    if assets.exists() && old.exists() {
        fs::remove_dir_all(old)
            .map_err(|err| format!("Cannot clean the old asset backup ({err})."))?;
    }
    if staging.exists() {
        fs::remove_dir_all(staging)
            .map_err(|err| format!("Cannot clean the staging folder ({err})."))?;
    }
    Ok(())
}

fn extract_zip_safe(
    zip_path: &Path,
    staging: &Path,
    shared: &Shared,
    version: &str,
) -> Result<(), String> {
    let file = File::open(zip_path)
        .map_err(|err| format!("Cannot open the asset bundle ({err})."))?;
    let mut archive = ZipArchive::new(file)
        .map_err(|err| format!("The asset bundle is not a zip file ({err})."))?;
    let total = archive.len();
    if total == 0 {
        return Err("The asset bundle is empty.".to_string());
    }

    // Validate every entry before writing anything. This rejects `..`,
    // absolute paths, drive prefixes, and symlinks up front.
    for index in 0..total {
        let entry = archive.by_index(index).map_err(|err| {
            format!("Cannot read asset bundle entry {} ({err}).", index + 1)
        })?;
        validate_entry(&entry)?;
    }

    fs::create_dir_all(staging)
        .map_err(|err| format!("Cannot create the staging folder ({err})."))?;
    shared.set(|state| *state = UiState::unpacking(version, total));

    for index in 0..total {
        if shared.cancel.load(Ordering::SeqCst) {
            return Err("Update cancelled.".to_string());
        }

        let mut entry = archive.by_index(index).map_err(|err| {
            format!("Cannot read asset bundle entry {} ({err}).", index + 1)
        })?;
        let relative = entry
            .enclosed_name()
            .ok_or_else(|| "Unsafe path in the asset bundle.".to_string())?;
        let target = staging.join(&relative);
        if !target.starts_with(staging) {
            return Err("Unsafe path in the asset bundle.".to_string());
        }

        if entry.is_dir() {
            fs::create_dir_all(&target)
                .map_err(|err| format!("Cannot create assets/{relative:?} ({err})."))?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)
                    .map_err(|err| format!("Cannot create assets/{relative:?} ({err})."))?;
            }
            let mut output = File::create(&target)
                .map_err(|err| format!("Cannot write assets/{relative:?} ({err})."))?;
            std::io::copy(&mut entry, &mut output)
                .map_err(|err| format!("Cannot unpack assets/{relative:?} ({err})."))?;
        }

        let display = relative.to_string_lossy().replace('\\', "/");
        let done = index + 1;
        let fraction = done as f32 / total as f32;
        shared.set(|state| {
            state.phase = Phase::Unpacking;
            state.status = "Unpacking storybook assets...".into();
            state.subdetail = format!("Unpacking: assets/{display}");
            state.size_text = format!("{done} / {total} files");
            state.progress = fraction;
        });
    }

    Ok(())
}

fn validate_entry<R: Read>(entry: &ZipFile<'_, R>) -> Result<(), String> {
    let name = entry.name();
    if safe_entry_path(name).is_none() {
        return Err(format!("Unsafe path in the asset bundle: {name}"));
    }
    if entry.enclosed_name().is_none() {
        return Err(format!("Unsafe path in the asset bundle: {name}"));
    }
    if let Some(mode) = entry.unix_mode() {
        if mode & 0o170000 == 0o120000 {
            return Err(format!("Symbolic links are not allowed: {name}"));
        }
    }
    Ok(())
}

fn safe_entry_path(name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    if path.is_absolute() {
        return None;
    }
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            _ => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

fn swap_assets(assets: &Path, staging: &Path, old: &Path) -> Result<(), String> {
    if old.exists() {
        fs::remove_dir_all(old)
            .map_err(|err| format!("Cannot clear the old asset backup ({err})."))?;
    }

    let had_assets = assets.exists();
    if had_assets {
        fs::rename(assets, old)
            .map_err(|err| format!("Cannot back up the current assets ({err})."))?;
    }

    if !staging.is_dir() {
        if had_assets {
            let _ = fs::rename(old, assets);
        }
        return Err("The staged assets are missing; the current assets were kept.".to_string());
    }

    if let Err(err) = fs::rename(staging, assets) {
        if had_assets {
            let _ = fs::rename(old, assets);
        }
        return Err(format!(
            "Could not activate the new assets ({err}); the old assets were restored."
        ));
    }

    if old.exists() {
        let _ = fs::remove_dir_all(old);
    }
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

        // The main app opens on the secondary monitor when one is connected.
        // Put the updater on the same display so the handoff does not jump
        // across the desktop.
        if let Some(choice) = crate::window::find_secondary_monitor() {
            let monitor = choice.rect;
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

fn normalize_version(raw: &str) -> String {
    raw.trim().trim_start_matches(['v', 'V']).to_string()
}

fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = normalize_version(raw);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch_text = parts.next().unwrap_or("0");
    let patch_digits: String = patch_text.chars().take_while(|c| c.is_ascii_digit()).collect();
    let patch = if patch_digits.is_empty() {
        0
    } else {
        patch_digits.parse().ok()?
    };
    Some((major, minor, patch))
}

fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(latest), Some(current)) => latest > current,
        _ => false,
    }
}

fn is_at_least(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => candidate >= current,
        _ => false,
    }
}

fn format_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "miffy_updater_{}_{}",
            std::process::id(),
            name
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        dir
    }

    fn write_test_zip(path: &Path, files: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in files {
            writer.start_file(*name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        let _ = writer.finish().unwrap();
    }

    #[test]
    fn detects_missing_and_old_installer_versions() {
        let dir = test_dir("installer_version");
        assert!(installer_version_outdated(&dir, "1.2.3"));

        fs::write(dir.join(INSTALLER_VERSION_FILE), "v1.2.3").unwrap();
        assert!(!installer_version_outdated(&dir, "1.2.3"));

        fs::write(dir.join(INSTALLER_VERSION_FILE), "1.2.2").unwrap();
        assert!(installer_version_outdated(&dir, "1.2.3"));

        fs::write(dir.join(INSTALLER_VERSION_FILE), "1.2.4").unwrap();
        assert!(!installer_version_outdated(&dir, "1.2.3"));

        fs::write(dir.join(INSTALLER_VERSION_FILE), "not a version").unwrap();
        assert!(installer_version_outdated(&dir, "1.2.3"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn installer_stamp_matches_the_running_version() {
        let dir = test_dir("installer_current");
        assert!(!installer_matches_version(&dir));
        fs::write(dir.join(INSTALLER_VERSION_FILE), CURRENT_VERSION).unwrap();
        assert!(installer_matches_version(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn skips_a_setup_already_stamped_at_the_release() {
        let dir = test_dir("installer_release_stamp");
        fs::write(dir.join(INSTALLER_VERSION_FILE), "1.2.4").unwrap();
        assert!(!installer_version_outdated(&dir, "1.2.4"));
        assert!(!installer_version_outdated(&dir, "1.2.3"));
        assert!(installer_version_outdated(&dir, "1.2.5"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn clears_the_setup_guard_only_on_an_exact_stamp() {
        let dir = test_dir("installer_exact_stamp");
        fs::write(dir.join(INSTALLER_VERSION_FILE), "1.2.4").unwrap();
        assert!(installer_version_matches(&dir, "1.2.4"));
        assert!(!installer_version_matches(&dir, "1.2.3"));
        assert!(!installer_version_matches(&dir, "1.2.5"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn formats_silent_installer_arguments() {
        let dir = Path::new(r"C:\Users\Test\AppData\Local\Programs\Miffy HQ");
        assert_eq!(
            silent_setup_args(dir),
            vec![
                "/VERYSILENT".to_string(),
                "/SUPPRESSMSGBOXES".to_string(),
                "/NORESTART".to_string(),
                "/SP-".to_string(),
                "/CLOSEAPPLICATIONS".to_string(),
                format!("/DIR={}", dir.display()),
            ]
        );
    }

    #[test]
    fn names_the_versioned_setup_asset() {
        assert_eq!(
            setup_asset_name("v1.4.0"),
            "Miffy-HQ-Setup-v1.4.0.exe"
        );
    }

    #[test]
    fn detects_asset_version_mismatches() {
        let dir = test_dir("asset_version");
        assert!(!assets_match_version(&dir));

        write_asset_version(&dir, CURRENT_VERSION).unwrap();
        assert!(assets_match_version(&dir));

        fs::write(dir.join(ASSET_VERSION_FILE), "v0.0.0").unwrap();
        assert!(!assets_match_version(&dir));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_zip_slip_paths() {
        let dir = test_dir("zip_slip");
        let zip_path = dir.join("bad.zip");
        write_test_zip(&zip_path, &[("../escape.txt", b"nope")]);

        let shared = Shared::new();
        let staging = dir.join("staging");
        let result = extract_zip_safe(&zip_path, &staging, &shared, CURRENT_VERSION);
        assert!(result.is_err());
        assert!(!dir.join("escape.txt").exists());

        assert!(safe_entry_path("../escape.txt").is_none());
        assert!(safe_entry_path("/absolute.txt").is_none());
        assert!(safe_entry_path("C:\\absolute.txt").is_none());
        assert!(safe_entry_path("splash/frame.png").is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracts_safe_nested_files() {
        let dir = test_dir("zip_safe");
        let zip_path = dir.join("assets.zip");
        write_test_zip(&zip_path, &[("splash/frame.png", b"frame")]);

        let shared = Shared::new();
        let staging = dir.join("staging");
        extract_zip_safe(&zip_path, &staging, &shared, CURRENT_VERSION).unwrap();
        assert_eq!(
            fs::read(staging.join("splash").join("frame.png")).unwrap(),
            b"frame"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_user_assets_during_a_swap() {
        let dir = test_dir("preserve");
        let assets = dir.join("assets");
        let staging = dir.join("assets_staging");

        fs::create_dir_all(assets.join("music")).unwrap();
        fs::write(assets.join("music").join("README.txt"), b"old note").unwrap();
        fs::write(assets.join("music").join("my_song.mp3"), b"song").unwrap();
        fs::create_dir_all(assets.join("avatars")).unwrap();
        fs::write(assets.join("avatars").join("custom.png"), b"avatar").unwrap();
        fs::create_dir_all(assets.join("packs").join("cozy")).unwrap();
        fs::write(assets.join("packs").join("cozy").join("old.png"), b"pack").unwrap();

        fs::create_dir_all(staging.join("music")).unwrap();
        fs::write(staging.join("music").join("README.txt"), b"new note").unwrap();
        fs::create_dir_all(staging.join("avatars")).unwrap();
        fs::write(staging.join("avatars").join("default.png"), b"default").unwrap();

        preserve_user_assets(&assets, &staging).unwrap();

        assert_eq!(
            fs::read(staging.join("music").join("README.txt")).unwrap(),
            b"new note"
        );
        assert_eq!(
            fs::read(staging.join("music").join("my_song.mp3")).unwrap(),
            b"song"
        );
        assert_eq!(
            fs::read(staging.join("avatars").join("custom.png")).unwrap(),
            b"avatar"
        );
        assert_eq!(
            fs::read(staging.join("avatars").join("default.png")).unwrap(),
            b"default"
        );
        assert_eq!(
            fs::read(staging.join("packs").join("cozy").join("old.png")).unwrap(),
            b"pack"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovers_assets_after_a_crashed_swap() {
        let dir = test_dir("recover");
        let assets = dir.join("assets");
        let staging = dir.join("assets_staging");
        let old = dir.join("assets_old");

        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("keep.txt"), b"keep").unwrap();
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("partial.txt"), b"partial").unwrap();

        recover_assets(&assets, &old, &staging).unwrap();

        assert!(assets.join("keep.txt").is_file());
        assert!(!old.exists());
        assert!(!staging.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn swaps_assets_and_rolls_back() {
        let dir = test_dir("swap");
        let assets = dir.join("assets");
        let staging = dir.join("assets_staging");
        let old = dir.join("assets_old");

        fs::create_dir_all(&assets).unwrap();
        fs::write(assets.join("old.txt"), b"old").unwrap();
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("new.txt"), b"new").unwrap();

        swap_assets(&assets, &staging, &old).unwrap();
        assert!(assets.join("new.txt").is_file());
        assert!(!assets.join("old.txt").exists());
        assert!(!staging.exists());
        assert!(!old.exists());

        fs::create_dir_all(&assets).unwrap();
        fs::write(assets.join("keep.txt"), b"keep").unwrap();
        let result = swap_assets(&assets, &staging, &old);
        assert!(result.is_err());
        assert!(assets.join("keep.txt").is_file());
        assert!(!old.exists());

        let _ = fs::remove_dir_all(&dir);
    }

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
        assert!(is_at_least("v0.1.1", "0.1.1"));
        assert!(!is_at_least("0.1.0", "0.1.1"));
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
    fn picks_the_asset_bundle() {
        let json = serde_json::json!({
            "tag_name": "v0.2.0",
            "assets": [
                {"name": "miffy-hq-assets.zip", "browser_download_url": "https://example.com/assets.zip", "size": 4321}
            ]
        });
        let asset = pick_asset(&json, ASSET_BUNDLE, "v0.2.0").expect("asset bundle");
        assert_eq!(asset.url, "https://example.com/assets.zip");
        assert_eq!(asset.size, 4321);
        assert_eq!(asset.version, "0.2.0");
    }

    #[test]
    fn formats_download_sizes() {
        assert_eq!(format_mb(0), "0.0 MB");
        assert_eq!(format_mb(1024 * 1024), "1.0 MB");
        assert_eq!(format_mb(32 * 1024 * 1024), "32.0 MB");
    }
}
