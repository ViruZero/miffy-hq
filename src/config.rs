use chrono::Timelike;
use rusqlite::{Connection, Result as SqliteResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const MAX_AGENTS: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    pub id: String,
    pub name: String,
    pub room: String,
    pub role: String,
    pub kind: String, // "hermes", "trackerpro", "kalshi"
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self {
            id: "agent_custom".to_string(),
            name: "Companion".to_string(),
            room: "Study Corner".to_string(),
            role: "Local Hermes Agent".to_string(),
            kind: "hermes".to_string(),
        }
    }
}

pub fn default_agents() -> Vec<AgentConfig> {
    vec![
        AgentConfig { id: "developer".into(),  name: "Developer".into(),  room: "Coding Lab".into(),          role: "Local Hermes Agent".into(), kind: "hermes".into() },
        AgentConfig { id: "hermes".into(),     name: "Hermes".into(),     room: "Server Room".into(),         role: "Orchestrator Agent".into(), kind: "hermes".into() },
        AgentConfig { id: "kalshi".into(),     name: "Kalshi v2".into(),  room: "Weather Observatory".into(), role: "Oracle VPS Bot".into(),     kind: "kalshi".into() },
        AgentConfig { id: "trackerpro".into(), name: "TrackerPro".into(), room: "Price Tracking Desk".into(), role: "Oracle VPS Bot".into(),     kind: "trackerpro".into() },
        AgentConfig { id: "artist".into(),     name: "Artist".into(),     room: "Cozy Cafe Breakroom".into(), role: "Creative Agent".into(),     kind: "hermes".into() },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub window: WindowConfig,
    pub theme: ThemeConfig,
    pub hermes: HermesConfig,
    pub vps: VpsConfig,
    pub visuals: VisualsConfig,
    #[serde(default = "default_agents")]
    pub agents: Vec<AgentConfig>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            window: WindowConfig::default(),
            theme: ThemeConfig::default(),
            hermes: HermesConfig::default(),
            vps: VpsConfig::default(),
            visuals: VisualsConfig::default(),
            agents: default_agents(),
        }
    }
}

impl AppConfig {
    pub fn sanitize_agents(&mut self) {
        if self.agents.is_empty() {
            self.agents = default_agents();
        }
        self.agents.truncate(MAX_AGENTS);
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
        Self { monitor_preference: "top".to_string(), start_at_login: false }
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
        Self { auto_switch: true, day_start_hour: 7, day_end_hour: 19 }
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
}

impl Default for VisualsConfig {
    fn default() -> Self {
        let mut bot_packs = HashMap::new();
        bot_packs.insert("developer".to_string(), "coder".to_string());
        bot_packs.insert("hermes".to_string(), "server".to_string());
        bot_packs.insert("artist".to_string(), "artist".to_string());
        bot_packs.insert("trackerpro".to_string(), "tracker".to_string());
        bot_packs.insert("kalshi".to_string(), "weather".to_string());
        Self { bot_packs, default_shirt_hue: 22.0 }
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
}

pub fn load_or_create_config(path: &Path) -> AppConfig {
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Ok(mut cfg) = toml::from_str::<AppConfig>(&raw) {
            cfg.sanitize_agents();
            if !raw.contains("[[agents]]") || !raw.contains("[visuals]") {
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
    fn test_agent_roster_defaults_and_cap() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.agents.len(), 5);
        cfg.agents.push(AgentConfig::default());
        cfg.agents.push(AgentConfig::default());
        cfg.sanitize_agents();
        assert_eq!(cfg.agents.len(), MAX_AGENTS);
    }
}
