use chrono::Timelike;
use rusqlite::{Connection, Result as SqliteResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const MAX_AGENTS: usize = 6;
pub const DEFAULT_GROQ_MODEL: &str = "openai/gpt-oss-120b";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileConfig {
    pub display_name: String,
    pub avatar_file: String,
    pub onboarding_complete: bool,
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            display_name: "You".to_string(),
            avatar_file: "user_1.png".to_string(),
            onboarding_complete: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AssistantConfig {
    pub provider: String, // "groq", "ollama", "hermes"
    pub groq_api_key: String,
    pub groq_model: String,
    pub ollama_url: String,
    pub ollama_model: String,
}

impl Default for AssistantConfig {
    fn default() -> Self {
        Self {
            provider: "groq".to_string(),
            groq_api_key: String::new(),
            groq_model: DEFAULT_GROQ_MODEL.to_string(),
            ollama_url: "http://127.0.0.1:11434/v1".to_string(),
            ollama_model: "llama3.2".to_string(),
        }
    }
}

// Classes importer settings. The optional school name lets Groq look up academic
// calendars and missing final exam dates when a syllabus omits them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ClassesConfig {
    pub school_name: String,
}

impl Default for ClassesConfig {
    fn default() -> Self {
        Self { school_name: String::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    pub id: String,
    pub name: String,
    pub room: String,
    pub role: String,
    pub kind: String, // "builtin", "hermes", "openclaw", "ollama", "ssh_server", "trackerpro", "kalshi"
    pub persona: String,
    pub endpoint_url: String,
    pub api_key: String,
    pub model_name: String,
    pub ssh_host: String,
    pub ssh_key_path: String,
    pub service_name: String,
    pub log_path: String,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            id: "agent_custom".to_string(),
            name: "Companion".to_string(),
            room: "Study Corner".to_string(),
            role: "Lifestyle AI Companion".to_string(),
            kind: "builtin".to_string(),
            persona: String::new(),
            endpoint_url: String::new(),
            api_key: String::new(),
            model_name: String::new(),
            ssh_host: String::new(),
            ssh_key_path: String::new(),
            service_name: String::new(),
            log_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub assistant: AssistantConfig,
    pub profile: ProfileConfig,
    pub window: WindowConfig,
    pub theme: ThemeConfig,
    pub hermes: HermesConfig,
    pub vps: VpsConfig,
    pub visuals: VisualsConfig,
    #[serde(default)]
    pub classes: ClassesConfig,
    #[serde(default)]
    pub agents: Vec<AgentConfig>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            assistant: AssistantConfig::default(),
            profile: ProfileConfig::default(),
            window: WindowConfig::default(),
            theme: ThemeConfig::default(),
            hermes: HermesConfig::default(),
            vps: VpsConfig::default(),
            visuals: VisualsConfig::default(),
            classes: ClassesConfig::default(),
            agents: Vec::new(),
        }
    }
}

impl AppConfig {
    pub fn sanitize_agents(&mut self) {
        self.agents.truncate(MAX_AGENTS);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    // Kept as `monitor_preference` so existing config files keep loading.
    // "secondary" (and the legacy "top" value) snap to the first non-primary
    // display; "primary" keeps the window on the primary display.
    pub monitor_preference: String,
    pub start_at_login: bool,
    pub display_mode: String, // "borderless", "fullscreen", "windowed"
    pub resolution: String,   // "auto", "1280x720", "1440x900", "1600x900", "1920x1080"
    // Windowed Fullscreen starts maximized. A saved Windowed or Fullscreen
    // mode still wins.
    pub start_maximized: bool,
}

impl WindowConfig {
    /// Legacy configs saved "top" for the top monitor. Both values now mean
    /// snap to the first non-primary display, wherever it sits.
    pub fn snaps_to_secondary(&self) -> bool {
        matches!(self.monitor_preference.as_str(), "secondary" | "top")
    }
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            monitor_preference: "secondary".to_string(),
            start_at_login: false,
            // New users start in true borderless fullscreen: no title bar and
            // no taskbar. A saved mode from an older config is kept.
            display_mode: "fullscreen".to_string(),
            resolution: "auto".to_string(),
            start_maximized: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    pub auto_switch: bool,
    pub day_start_hour: u32,
    pub day_end_hour: u32,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        // New members start in the warm light storybook theme. Auto Day/Night
        // stays opt-in and existing saved configs keep their own value.
        Self { auto_switch: false, day_start_hour: 7, day_end_hour: 19 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HermesConfig {
    pub api_base_url: String,
    pub idle_sleep_seconds: u64,
    pub pin_awake: bool,
}

impl Default for HermesConfig {
    fn default() -> Self {
        Self {
            api_base_url: "http://127.0.0.1:8642/v1".to_string(),
            idle_sleep_seconds: 300,
            pin_awake: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VpsConfig {
    pub enabled: bool,
    pub ssh_host: String,
    pub ssh_key_path: String,
    pub poll_interval_seconds: u64,
    pub trackerpro_service: String,
    pub trackerpro_dir: String,
    pub trackerpro_db: String,
    pub kalshi_dir: String,
    pub kalshi_db: String,
    pub kalshi_log: String,
}

impl Default for VpsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ssh_host: String::new(),
            ssh_key_path: String::new(),
            poll_interval_seconds: 30,
            trackerpro_service: "trackerbot.service".to_string(),
            trackerpro_dir: "~/TrackerBot".to_string(),
            trackerpro_db: String::new(),
            kalshi_dir: "~/kalshi-ai-bot".to_string(),
            kalshi_db: "~/kalshi-ai-bot/kalshi_live_journal.db".to_string(),
            kalshi_log: "~/kalshi-ai-bot/trader.log".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct VisualsConfig {
    pub bot_packs: HashMap<String, String>,
    pub default_shirt_hue: f32,
    pub default_shirt_sat: f32,
    pub default_shirt_val: f32,
}

impl Default for VisualsConfig {
    fn default() -> Self {
        let mut bot_packs = HashMap::new();
        bot_packs.insert("developer".to_string(), "coder".to_string());
        bot_packs.insert("hermes".to_string(), "server".to_string());
        bot_packs.insert("artist".to_string(), "artist".to_string());
        bot_packs.insert("trackerpro".to_string(), "tracker".to_string());
        bot_packs.insert("kalshi".to_string(), "weather".to_string());
        Self {
            bot_packs,
            default_shirt_hue: 22.0,
            default_shirt_sat: 0.85,
            default_shirt_val: 0.92,
        }
    }
}

impl VisualsConfig {
    pub fn pack_for(&self, bot_id: &str) -> String {
        self.bot_packs
            .get(bot_id)
            .cloned()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "default".to_string())
    }

    pub fn shirt_hsv(&self) -> (f32, f32, f32) {
        (
            self.default_shirt_hue.rem_euclid(360.0),
            self.default_shirt_sat.clamp(0.0, 1.0),
            self.default_shirt_val.clamp(0.05, 1.0),
        )
    }
}

pub fn load_or_create_config(path: &Path) -> AppConfig {
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Ok(mut cfg) = toml::from_str::<AppConfig>(&raw) {
            cfg.sanitize_agents();
            if !cfg.profile.onboarding_complete && !cfg.agents.is_empty() && !cfg.assistant.groq_api_key.trim().is_empty() {
                cfg.profile.onboarding_complete = true;
            }
            // Auto-migrate deprecated free-tier Groq model IDs
            if matches!(cfg.assistant.groq_model.trim(), "" | "llama-3.3-70b-versatile" | "llama-3.1-8b-instant") {
                cfg.assistant.groq_model = DEFAULT_GROQ_MODEL.to_string();
                save_config(&cfg, path);
            }
            return cfg;
        }
    }
    let cfg = AppConfig::default();
    save_config(&cfg, path);
    cfg
}

pub fn save_config(cfg: &AppConfig, path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(raw) = toml::to_string_pretty(cfg) {
        write_atomic(path, &raw);
    }
}

/// Write through a unique temp file and rename, so a crash never leaves a half-written
/// config and two threads saving at once never write into the same temp file.
fn write_atomic(path: &Path, contents: &str) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SAVE_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("toml.{}.tmp", seq));
    if std::fs::write(&tmp, contents).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

pub fn init_database(db_path: &Path) -> SqliteResult<Connection> {
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(db_path)?;
    conn.execute_batch("PRAGMA journal_mode=WAL;")?;
    conn.execute(
        "CREATE TABLE IF NOT EXISTS bots (
            id TEXT PRIMARY KEY, name TEXT NOT NULL, room TEXT NOT NULL, role TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'SLEEPING', last_run TEXT NOT NULL DEFAULT 'Never',
            next_run TEXT NOT NULL DEFAULT 'On message'
        )",
        [],
    )?;
    Ok(conn)
}

pub fn is_night_hour(hour: u32, day_start: u32, day_end: u32) -> bool {
    !(hour >= day_start && hour < day_end)
}

pub fn current_local_hour() -> u32 {
    chrono::Local::now().hour()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_theme_defaults_to_manual_light() {
        assert!(!ThemeConfig::default().auto_switch);
    }

    #[test]
    fn test_fresh_install_starts_borderless_fullscreen() {
        let window = WindowConfig::default();
        assert_eq!(window.display_mode, "fullscreen");
        assert_eq!(window.monitor_preference, "secondary");
        assert!(window.snaps_to_secondary());
        assert!(!window.start_at_login);
    }

    #[test]
    fn test_saved_windowed_mode_is_kept_on_load() {
        let old = "monitor_preference = \"top\"\nstart_at_login = false\ndisplay_mode = \"windowed\"\nresolution = \"1280x720\"\n";
        let window: WindowConfig = toml::from_str(old).expect("old window config");
        assert_eq!(window.display_mode, "windowed");
        assert_eq!(window.resolution, "1280x720");
        assert!(window.start_maximized);
    }

    #[test]
    fn test_old_config_without_display_mode_gets_fullscreen() {
        let old = "monitor_preference = \"top\"\nstart_at_login = false\n";
        let window: WindowConfig = toml::from_str(old).expect("old window config");
        assert_eq!(window.display_mode, "fullscreen");
        // The legacy "top" key still means snap to the secondary display.
        assert_eq!(window.monitor_preference, "top");
        assert!(window.snaps_to_secondary());
    }

    #[test]
    fn test_secondary_monitor_preference_is_backward_compatible() {
        let saved = "monitor_preference = \"secondary\"\n";
        let window: WindowConfig = toml::from_str(saved).expect("new window config");
        assert!(window.snaps_to_secondary());

        let primary: WindowConfig = toml::from_str("monitor_preference = \"primary\"\n").expect("primary window config");
        assert!(!primary.snaps_to_secondary());

        let missing: WindowConfig = toml::from_str("start_at_login = true\n").expect("config without monitor key");
        assert_eq!(missing.monitor_preference, "secondary");
        assert!(missing.snaps_to_secondary());
    }

    #[test]
    fn test_agent_roster_defaults_and_cap() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.agents.len(), 0);
        for _ in 0..8 { cfg.agents.push(AgentConfig::default()); }
        cfg.sanitize_agents();
        assert_eq!(cfg.agents.len(), MAX_AGENTS);
        assert_eq!(cfg.assistant.groq_model, DEFAULT_GROQ_MODEL);
    }
}


