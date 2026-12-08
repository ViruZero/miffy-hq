use chrono::Timelike;
use rusqlite::{Connection, Result as SqliteResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub window: WindowConfig,
    pub theme: ThemeConfig,
    pub hermes: HermesConfig,
    pub vps: VpsConfig,
    pub visuals: VisualsConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            window: WindowConfig::default(),
            theme: ThemeConfig::default(),
            hermes: HermesConfig::default(),
            vps: VpsConfig::default(),
            visuals: VisualsConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowConfig {
    pub monitor_preference: String,
    pub start_at_login: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            monitor_preference: "top".to_string(),
            start_at_login: false,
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
        Self {
            auto_switch: true,
            day_start_hour: 7,
            day_end_hour: 19,
        }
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
    pub bot_outfits: HashMap<String, String>,
    pub room_themes: HashMap<String, String>,
    pub anim_frame_ms: u64,
}

impl Default for VisualsConfig {
    fn default() -> Self {
        Self {
            bot_outfits: HashMap::new(),
            room_themes: HashMap::new(),
            anim_frame_ms: 250,
        }
    }
}

impl VisualsConfig {
    pub fn outfit_for(&self, bot_id: &str) -> String {
        self.bot_outfits
            .get(bot_id)
            .cloned()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "default".to_string())
    }

    pub fn room_for(&self, bot_id: &str) -> String {
        self.room_themes
            .get(bot_id)
            .cloned()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "default".to_string())
    }
}

pub fn load_or_create_config(path: &Path) -> AppConfig {
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Ok(cfg) = toml::from_str::<AppConfig>(&raw) {
            if !raw.contains("[vps]") || !raw.contains("[visuals]") {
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
        let _ = std::fs::write(path, raw);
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
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            room TEXT NOT NULL,
            role TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'SLEEPING',
            last_run TEXT NOT NULL DEFAULT 'Never',
            next_run TEXT NOT NULL DEFAULT 'On message'
        )",
        [],
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO bots (id, name, room, role, status, last_run, next_run) VALUES
            ('developer',  'Developer',  'Coding Lab',          'Local Hermes Agent', 'SLEEPING', 'Idle',         'Auto-wake on chat'),
            ('hermes',     'Hermes',     'Server Room',         'Orchestrator Agent', 'SLEEPING', 'Idle',         'Auto-wake on chat'),
            ('artist',     'Artist',     'Cozy Cafe Breakroom', 'Creative Agent',     'SLEEPING', 'Idle',         'Auto-wake on chat'),
            ('trackerpro', 'TrackerPro', 'Price Tracking Desk', 'Oracle VPS Bot',     'IDLE',     'Set ssh_host', 'Every 30s'),
            ('kalshi',     'Kalshi v2',  'Weather Observatory', 'Oracle VPS Bot',     'IDLE',     'Set ssh_host', 'Every 30s')",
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
    fn test_day_night_window() {
        assert!(!is_night_hour(7, 7, 19));
        assert!(!is_night_hour(18, 7, 19));
        assert!(is_night_hour(19, 7, 19));
        assert!(is_night_hour(3, 7, 19));
    }

    #[test]
    fn test_old_toml_without_vps_or_visuals_upgrades_cleanly() {
        let legacy = "[theme]\nauto_switch = false\n";
        let cfg: AppConfig = toml::from_str(legacy).expect("legacy config should deserialize");
        assert!(!cfg.theme.auto_switch);
        assert_eq!(cfg.vps.trackerpro_service, "trackerbot.service");
        assert_eq!(cfg.visuals.outfit_for("developer"), "default");
        assert_eq!(cfg.visuals.room_for("kalshi"), "default");
    }
}
