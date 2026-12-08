use chrono::Timelike;
use rusqlite::{Connection, Result as SqliteResult};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub window: WindowConfig,
    pub theme: ThemeConfig,
    pub hermes: HermesConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            window: WindowConfig::default(),
            theme: ThemeConfig::default(),
            hermes: HermesConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

pub fn load_or_create_config(path: &Path) -> AppConfig {
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Ok(cfg) = toml::from_str::<AppConfig>(&raw) {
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
            ('developer',  'Developer',  'Coding Lab',          'Local Hermes Agent', 'SLEEPING', 'Idle',      'Auto-wake on chat'),
            ('hermes',     'Hermes',     'Server Room',         'Orchestrator Agent', 'SLEEPING', 'Idle',      'Auto-wake on chat'),
            ('artist',     'Artist',     'Cozy Cafe Breakroom', 'Creative Agent',     'SLEEPING', 'Idle',      'Auto-wake on chat'),
            ('trackerpro', 'TrackerPro', 'Price Tracking Desk', 'Oracle VPS Bot',     'IDLE',     'Phase 3B',  'Every 30s'),
            ('kalshi',     'Kalshi v2',  'Weather Observatory', 'Oracle VPS Bot',     'IDLE',     'Phase 3B',  'Every 30s')",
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
}
