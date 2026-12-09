use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HermesState {
    Sleeping,
    Waking,
    Awake,
    Working,
}

#[derive(Debug, Clone)]
pub struct DisplayChatMsg {
    pub sender: String,
    pub text: String,
    pub is_user: bool,
}

#[derive(Debug, Clone)]
struct ApiMsg {
    role: String,
    content: String,
}

struct Inner {
    state: HermesState,
    in_flight: usize,
    last_activity: Option<Instant>,
    woken_by_app: bool,
    pin_awake: bool,
    idle_sleep_secs: u64,
    api_base_url: String,
    api_histories: HashMap<String, Vec<ApiMsg>>,
    display_histories: HashMap<String, Vec<DisplayChatMsg>>,
}

#[derive(Clone)]
pub struct HermesManager {
    inner: Arc<Mutex<Inner>>,
}

impl HermesManager {
    pub fn new(api_base_url: String, idle_sleep_secs: u64, pin_awake: bool) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                state: HermesState::Sleeping,
                in_flight: 0,
                last_activity: None,
                woken_by_app: false,
                pin_awake,
                idle_sleep_secs,
                api_base_url,
                api_histories: HashMap::new(),
                display_histories: HashMap::new(),
            })),
        }
    }

    pub fn set_pin_awake(&self, pin: bool) {
        let mut g = self.inner.lock().unwrap();
        g.pin_awake = pin;
        if !pin && g.state == HermesState::Awake && g.last_activity.is_none() {
            g.last_activity = Some(Instant::now());
        }
    }

    pub fn sync_initial_state(&self) {
        let health = self.health_url();
        if is_gateway_reachable(&health) {
            let mut g = self.inner.lock().unwrap();
            if g.state == HermesState::Sleeping {
                g.state = HermesState::Awake;
                g.last_activity = Some(Instant::now());
            }
        }
    }

    pub fn get_display_history(&self, bot_id: &str, bot_name: &str) -> Vec<DisplayChatMsg> {
        let g = self.inner.lock().unwrap();
        if let Some(list) = g.display_histories.get(bot_id) {
            if !list.is_empty() {
                return list.clone();
            }
        }
        let hint = match bot_id {
            "trackerpro" => "Live TrackerPro SQLite rows and journalctl logs are automatically attached when you message here.",
            "kalshi" => "Live Kalshi v2 journal rows and trader.log lines are automatically attached when you message here.",
            _ => "Live PC telemetry and Oracle VPS status are automatically attached when you message here.",
        };
        vec![DisplayChatMsg {
            sender: bot_name.to_string(),
            text: format!(
                "Send a message to wake Hermes and chat with {}. {} Hermes auto-sleeps after {} minutes idle.",
                bot_name,
                hint,
                g.idle_sleep_secs / 60
            ),
            is_user: false,
        }]
    }

    pub fn push_user_message(&self, bot_id: &str, text: &str) {
        let mut g = self.inner.lock().unwrap();
        g.display_histories
            .entry(bot_id.to_string())
            .or_default()
            .push(DisplayChatMsg {
                sender: "You".to_string(),
                text: text.to_string(),
                is_user: true,
            });
    }

    pub fn send_chat(
        &self,
        bot_id: &str,
        bot_name: &str,
        user_text: &str,
        live_context: Option<String>,
    ) -> Result<String, String> {
        let (health_url, chat_url) = {
            let mut g = self.inner.lock().unwrap();
            g.in_flight += 1;
            let base = g.api_base_url.trim_end_matches('/').to_string();
            let health = format!("{}/health", base.trim_end_matches("/v1"));
            let chat = format!("{}/chat/completions", base);
            (health, chat)
        };

        // Wake Hermes silently if not already listening
        if !is_gateway_reachable(&health_url) {
            {
                let mut g = self.inner.lock().unwrap();
                g.state = HermesState::Waking;
                g.woken_by_app = true;
            }
            if let Err(e) = start_gateway_silent() {
                self.finish_failed_wake();
                let msg = format!("Could not launch Hermes gateway: {}", e);
                self.push_bot_message(bot_id, bot_name, &msg);
                return Err(msg);
            }

            let deadline = Instant::now() + Duration::from_secs(25);
            let mut ready = false;
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(500));
                if is_gateway_reachable(&health_url) {
                    ready = true;
                    break;
                }
            }
            if !ready {
                self.finish_failed_wake();
                let msg = "Timed out waiting for Hermes API on 127.0.0.1:8642. Verify API_SERVER_ENABLED=true in ~/.hermes/.env.".to_string();
                self.push_bot_message(bot_id, bot_name, &msg);
                return Err(msg);
            }
        }

        // Build OpenAI-compatible payload with fresh live telemetry in system prompt
        let sys_prompt = build_system_prompt(bot_id, live_context.as_deref());
        let payload_messages = {
            let mut g = self.inner.lock().unwrap();
            g.state = HermesState::Working;
            let hist = g.api_histories.entry(bot_id.to_string()).or_default();
            hist.push(ApiMsg {
                role: "user".to_string(),
                content: user_text.to_string(),
            });
            if hist.len() > 24 {
                let drain_count = hist.len() - 24;
                hist.drain(0..drain_count);
            }

            let mut msgs = vec![serde_json::json!({
                "role": "system",
                "content": sys_prompt,
            })];
            for m in hist.iter() {
                msgs.push(serde_json::json!({
                    "role": m.role,
                    "content": m.content,
                }));
            }
            msgs
        };

        let api_key = read_api_key();
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout_read(Duration::from_secs(180))
            .build();

        let mut req = agent
            .post(&chat_url)
            .set("Content-Type", "application/json")
            .set("X-Hermes-Session-Key", &format!("miffy-hq-{}", bot_id));

        if let Some(key) = api_key {
            req = req.set("Authorization", &format!("Bearer {}", key));
        }

        let body = serde_json::json!({
            "model": "hermes-agent",
            "messages": payload_messages,
            "stream": false
        });

        let result = match req.send_json(body) {
            Ok(resp) => match resp.into_json::<serde_json::Value>() {
                Ok(val) => {
                    let content = val["choices"][0]["message"]["content"]
                        .as_str()
                        .unwrap_or("(Empty reply from Hermes)")
                        .trim()
                        .to_string();
                    Ok(content)
                }
                Err(e) => Err(format!("Invalid JSON from Hermes API: {}", e)),
            },
            Err(ureq::Error::Status(401, _)) => Err(
                "HTTP 401 Unauthorized from Hermes API. Check that API_SERVER_KEY in ~/.hermes/.env matches the running gateway.".to_string(),
            ),
            Err(ureq::Error::Status(code, resp)) => {
                let text = resp.into_string().unwrap_or_default();
                Err(format!("Hermes API returned HTTP {}: {}", code, text))
            }
            Err(ureq::Error::Transport(e)) => {
                Err(format!("Connection to Hermes API failed: {}", e))
            }
        };

        // Mark turn complete and start the 5-minute idle countdown
        {
            let mut g = self.inner.lock().unwrap();
            g.in_flight = g.in_flight.saturating_sub(1);
            g.last_activity = Some(Instant::now());
            if g.in_flight == 0 {
                g.state = HermesState::Awake;
            }
            if let Ok(ref reply) = result {
                g.api_histories
                    .entry(bot_id.to_string())
                    .or_default()
                    .push(ApiMsg {
                        role: "assistant".to_string(),
                        content: reply.clone(),
                    });
            }
        }

        match &result {
            Ok(reply) => self.push_bot_message(bot_id, bot_name, reply),
            Err(err) => self.push_bot_message(bot_id, bot_name, err),
        }

        result
    }

    pub fn tick_watchdog(&self) -> (String, String, String, String) {
        let mut should_stop = false;
        let status_tuple = {
            let mut g = self.inner.lock().unwrap();
            match g.state {
                HermesState::Sleeping => (
                    "Sleeping (Zzz)".to_string(),
                    "SLEEPING".to_string(),
                    "Idle".to_string(),
                    "Auto-wake on chat".to_string(),
                ),
                HermesState::Waking => (
                    "Waking Hermes...".to_string(),
                    "WAKING".to_string(),
                    "Starting gateway".to_string(),
                    "Waiting for :8642".to_string(),
                ),
                HermesState::Working => (
                    "Working... (idle timer paused)".to_string(),
                    "ACTIVE".to_string(),
                    "Active turn".to_string(),
                    "Timer paused".to_string(),
                ),
                HermesState::Awake => {
                    if g.pin_awake {
                        (
                            "Awake • Pinned (auto-sleep off)".to_string(),
                            "ACTIVE".to_string(),
                            "Awake".to_string(),
                            "Pinned ON".to_string(),
                        )
                    } else {
                        let elapsed = g
                            .last_activity
                            .map(|t| t.elapsed().as_secs())
                            .unwrap_or(0);
                        if should_auto_sleep(
                            g.state,
                            g.in_flight,
                            g.pin_awake,
                            elapsed,
                            g.idle_sleep_secs,
                        ) {
                            g.state = HermesState::Sleeping;
                            g.last_activity = None;
                            g.woken_by_app = false;
                            should_stop = true;
                            (
                                "Sleeping (Zzz)".to_string(),
                                "SLEEPING".to_string(),
                                "Auto-slept".to_string(),
                                "Auto-wake on chat".to_string(),
                            )
                        } else {
                            let rem = g.idle_sleep_secs.saturating_sub(elapsed);
                            let countdown = format!("{}m {:02}s", rem / 60, rem % 60);
                            (
                                format!("Awake • Auto-sleep in {}", countdown),
                                "ACTIVE".to_string(),
                                "Awake".to_string(),
                                format!("Sleep in {}", countdown),
                            )
                        }
                    }
                }
            }
        };

        if should_stop {
            stop_gateway_silent();
        }
        status_tuple
    }

    pub fn shutdown_on_exit(&self) {
        let should_stop = {
            let g = self.inner.lock().unwrap();
            g.woken_by_app && !g.pin_awake && g.state != HermesState::Sleeping
        };
        if should_stop {
            stop_gateway_silent();
        }
    }

    fn health_url(&self) -> String {
        let g = self.inner.lock().unwrap();
        let base = g.api_base_url.trim_end_matches('/');
        format!("{}/health", base.trim_end_matches("/v1"))
    }

    pub fn push_bot_message(&self, bot_id: &str, bot_name: &str, text: &str) {
        let mut g = self.inner.lock().unwrap();
        g.display_histories
            .entry(bot_id.to_string())
            .or_default()
            .push(DisplayChatMsg {
                sender: bot_name.to_string(),
                text: text.to_string(),
                is_user: false,
            });
    }

    fn finish_failed_wake(&self) {
        let mut g = self.inner.lock().unwrap();
        g.in_flight = g.in_flight.saturating_sub(1);
        if g.in_flight == 0 {
            g.state = HermesState::Sleeping;
            g.woken_by_app = false;
        }
    }
}

pub fn should_auto_sleep(
    state: HermesState,
    in_flight: usize,
    pin_awake: bool,
    elapsed_secs: u64,
    idle_sleep_secs: u64,
) -> bool {
    state == HermesState::Awake
        && in_flight == 0
        && !pin_awake
        && elapsed_secs >= idle_sleep_secs
}

pub fn build_system_prompt(bot_id: &str, live_context: Option<&str>) -> String {
    let base = persona_prompt(bot_id);
    match live_context.map(str::trim).filter(|s| !s.is_empty()) {
        Some(ctx) => format!(
            "{}\n\nUse the following live telemetry snapshot to answer questions accurately without inventing data:\n\n{}",
            base, ctx
        ),
        None => base.to_string(),
    }
}

fn persona_prompt(bot_id: &str) -> &'static str {
    match bot_id {
        "developer" => "You are Developer, the local coding specialist inside Miffy HQ. Be concise, practical, and direct.",
        "hermes" => "You are Hermes, the main orchestrator agent inside Miffy HQ. Be concise, practical, and direct.",
        "artist" => "You are Artist, the creative design specialist inside Miffy HQ. Focus on visual design, assets, and polish.",
        "trackerpro" => "You are the TrackerPro diagnostic assistant inside Miffy HQ. Analyze the attached read-only SQLite rows and journalctl logs to explain scraping errors, AI Router status, or price drops concisely.",
        "kalshi" => "You are the Kalshi v2 weather-market assistant inside Miffy HQ. Analyze the attached read-only journal rows and trader.log lines to explain v2 trades, edge, or API warnings concisely.",
        _ => "You are an assistant inside Miffy HQ.",
    }
}

fn is_gateway_reachable(health_url: &str) -> bool {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_millis(1200))
        .build();
    match agent.get(health_url).call() {
        Ok(_) => true,
        Err(ureq::Error::Status(401 | 403, _)) => true,
        Err(_) => false,
    }
}

fn start_gateway_silent() -> Result<(), String> {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "hermes", "gateway", "start"])
        .env("HERMES_GATEWAY_INSTALL_START_ON_LOGIN", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn stop_gateway_silent() {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "hermes", "gateway", "stop", "--yes"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.status();
}

fn read_api_key() -> Option<String> {
    if let Ok(k) = std::env::var("API_SERVER_KEY") {
        let trimmed = k.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()?;
    let env_path = PathBuf::from(home).join(".hermes").join(".env");
    let contents = std::fs::read_to_string(env_path).ok()?;
    parse_env_value(&contents, "API_SERVER_KEY")
}

pub fn parse_env_value(contents: &str, key: &str) -> Option<String> {
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim();
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                let cleaned = v.trim().trim_matches('"').trim_matches('\'').trim();
                if !cleaned.is_empty() {
                    return Some(cleaned.to_string());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_idle_sleep_blocked_while_busy() {
        assert!(!should_auto_sleep(HermesState::Awake, 1, false, 600, 300));
    }

    #[test]
    fn test_idle_sleep_blocked_when_pinned() {
        assert!(!should_auto_sleep(HermesState::Awake, 0, true, 600, 300));
    }

    #[test]
    fn test_idle_sleep_triggers_after_timeout() {
        assert!(!should_auto_sleep(HermesState::Awake, 0, false, 299, 300));
        assert!(should_auto_sleep(HermesState::Awake, 0, false, 300, 300));
    }

    #[test]
    fn test_parse_env_value() {
        let sample = "# comment\nAPI_SERVER_ENABLED=true\nAPI_SERVER_KEY=\"my-secret-123\"\n";
        assert_eq!(
            parse_env_value(sample, "API_SERVER_KEY"),
            Some("my-secret-123".to_string())
        );
    }

    #[test]
    fn test_system_prompt_injects_live_context() {
        let prompt = build_system_prompt("trackerpro", Some("Status: ALERT | Local PC unreachable"));
        assert!(prompt.contains("TrackerPro"));
        assert!(prompt.contains("Local PC unreachable"));
    }
}


