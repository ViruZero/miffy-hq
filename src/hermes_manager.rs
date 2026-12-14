use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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

/// One saved local conversation, derived from the `chat_messages` table.
/// Miffy HQ keeps one transcript per agent, so the rows map one-to-one to
/// agents that the user has actually talked to.
#[derive(Debug, Clone)]
pub struct ChatConversation {
    pub bot_id: String,
    pub title: String,
    pub preview: String,
    pub updated_label: String,
    pub message_count: i32,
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
    db_path: PathBuf,
}

impl HermesManager {
    pub fn new(api_base_url: String, idle_sleep_secs: u64, pin_awake: bool, db_path: PathBuf) -> Self {
        init_chat_table(&db_path);
        Self {
            db_path,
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
        {
            let g = self.inner.lock().unwrap();
            if let Some(list) = g.display_histories.get(bot_id) {
                if !list.is_empty() {
                    return list.clone();
                }
            }
        }
        // Restart-safe: rehydrate the visible conversation from SQLite.
        let stored = load_chat_history(&self.db_path, bot_id, 200);
        if !stored.is_empty() {
            self.inner
                .lock()
                .unwrap()
                .display_histories
                .insert(bot_id.to_string(), stored.clone());
            return stored;
        }
        vec![DisplayChatMsg {
            sender: bot_name.to_string(),
            text: format!(
                "Send a message to chat with {}. This conversation is saved locally on your PC.",
                bot_name
            ),
            is_user: false,
        }]
    }

    pub fn list_conversations(&self) -> Vec<ChatConversation> {
        list_chat_conversations(&self.db_path)
    }

    /// Remove a saved transcript from disk and from the live model context.
    pub fn delete_conversation(&self, bot_id: &str) {
        delete_chat_conversation(&self.db_path, bot_id);
        let mut g = self.inner.lock().unwrap();
        g.display_histories.remove(bot_id);
        g.api_histories.remove(bot_id);
    }

    pub fn push_user_message(&self, bot_id: &str, text: &str) {
        {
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
        self.persist_message(bot_id, "You", text, true);
    }

    fn persist_message(&self, bot_id: &str, sender: &str, text: &str, is_user: bool) {
        let Ok(conn) = Connection::open(&self.db_path) else { return; };
        let _ = conn.execute(
            "INSERT INTO chat_messages (bot_id, sender, text, is_user, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                bot_id,
                sender,
                text,
                if is_user { 1 } else { 0 },
                chrono::Local::now().to_rfc3339()
            ],
        );
        // Keep the transcript bounded instead of growing the database forever.
        let _ = conn.execute(
            "DELETE FROM chat_messages WHERE bot_id = ?1 AND id NOT IN (
                 SELECT id FROM chat_messages WHERE bot_id = ?1 ORDER BY id DESC LIMIT 400
             )",
            params![bot_id],
        );
    }

    /// Give the model the last few turns after a restart, without duplicating
    /// the prompt that `push_user_message` already stored for this turn.
    fn seed_api_history(&self, bot_id: &str, current_user_text: &str) {
        {
            let g = self.inner.lock().unwrap();
            if g.api_histories.contains_key(bot_id) {
                return;
            }
        }
        let mut stored = load_chat_history(&self.db_path, bot_id, 16);
        if stored
            .last()
            .map(|m| m.is_user && m.text == current_user_text)
            .unwrap_or(false)
        {
            stored.pop();
        }
        let seeded: Vec<ApiMsg> = stored
            .into_iter()
            .map(|m| ApiMsg {
                role: if m.is_user { "user" } else { "assistant" }.to_string(),
                content: m.text,
            })
            .collect();
        self.inner
            .lock()
            .unwrap()
            .api_histories
            .insert(bot_id.to_string(), seeded);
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
            self.seed_api_history(bot_id, user_text);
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
            stop_gateway_detached();
        }
    }

    fn health_url(&self) -> String {
        let g = self.inner.lock().unwrap();
        let base = g.api_base_url.trim_end_matches('/');
        format!("{}/health", base.trim_end_matches("/v1"))
    }

    pub fn push_bot_message(&self, bot_id: &str, bot_name: &str, text: &str) {
        {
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
        self.persist_message(bot_id, bot_name, text, false);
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

fn gateway_stop_command() -> Command {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "hermes", "gateway", "stop", "--yes"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn stop_gateway_silent() {
    let _ = gateway_stop_command().status();
}

/// Stop the gateway without waiting. At app exit a slow or hung Hermes CLI
/// must never keep miffy-hq.exe in Task Manager after the window is gone.
fn stop_gateway_detached() {
    let _ = gateway_stop_command().spawn();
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

fn init_chat_table(db_path: &Path) {
    let Ok(conn) = Connection::open(db_path) else { return; };
    let _ = conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS chat_messages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            bot_id TEXT NOT NULL,
            sender TEXT NOT NULL,
            text TEXT NOT NULL,
            is_user INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_chat_messages_bot ON chat_messages(bot_id, id);",
    );
}

fn list_chat_conversations(db_path: &Path) -> Vec<ChatConversation> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut stmt) = conn.prepare(
        "SELECT c.bot_id,
                (SELECT u.text FROM chat_messages u WHERE u.bot_id = c.bot_id AND u.is_user = 1 ORDER BY u.id ASC LIMIT 1),
                (SELECT l.text FROM chat_messages l WHERE l.bot_id = c.bot_id ORDER BY l.id DESC LIMIT 1),
                (SELECT t.created_at FROM chat_messages t WHERE t.bot_id = c.bot_id ORDER BY t.id DESC LIMIT 1),
                COUNT(*)
         FROM chat_messages c
         GROUP BY c.bot_id
         ORDER BY MAX(c.id) DESC",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, i64>(4)?,
        ))
    }) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for (bot_id, first_user, last_text, updated_at, count) in rows.flatten() {
        let title = first_user.as_deref().map(|s| clean_snippet(s, 64)).unwrap_or_default();
        let preview = last_text.as_deref().map(|s| clean_snippet(s, 110)).unwrap_or_default();
        out.push(ChatConversation {
            bot_id,
            title,
            preview,
            updated_label: updated_at.as_deref().map(format_chat_time).unwrap_or_default(),
            message_count: count.clamp(0, i32::MAX as i64) as i32,
        });
    }
    out
}

fn delete_chat_conversation(db_path: &Path, bot_id: &str) {
    let Ok(conn) = Connection::open(db_path) else { return; };
    let _ = conn.execute("DELETE FROM chat_messages WHERE bot_id = ?1", params![bot_id]);
}

fn clean_snippet(raw: &str, max_chars: usize) -> String {
    let one_line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max_chars {
        return one_line;
    }
    let mut out: String = one_line.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn format_chat_time(raw: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%b %d, %Y · %I:%M %p").to_string())
        .unwrap_or_else(|_| raw.to_string())
}

fn load_chat_history(db_path: &Path, bot_id: &str, limit: usize) -> Vec<DisplayChatMsg> {
    let Ok(conn) = Connection::open(db_path) else { return Vec::new(); };
    let Ok(mut stmt) = conn.prepare(
        "SELECT sender, text, is_user FROM (
             SELECT id, sender, text, is_user FROM chat_messages
             WHERE bot_id = ?1 ORDER BY id DESC LIMIT ?2
         ) ORDER BY id ASC",
    ) else {
        return Vec::new();
    };
    stmt.query_map(params![bot_id, limit as i64], |r| {
        Ok(DisplayChatMsg {
            sender: r.get(0)?,
            text: r.get(1)?,
            is_user: r.get::<_, i64>(2)? != 0,
        })
    })
    .map(|rows| rows.flatten().collect())
    .unwrap_or_default()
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

    #[test]
    fn test_chat_conversations_list_and_delete() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("miffy_chat_test_{}_{}.db", std::process::id(), stamp));
        init_chat_table(&path);
        {
            let conn = Connection::open(&path).unwrap();
            let insert = |bot: &str, sender: &str, text: &str, is_user: bool, at: &str| {
                conn.execute(
                    "INSERT INTO chat_messages (bot_id, sender, text, is_user, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![bot, sender, text, if is_user { 1 } else { 0 }, at],
                )
                .unwrap();
            };
            insert("planner", "You", "Plan my study week", true, "2026-12-01T09:00:00+00:00");
            insert("planner", "Miffy Planner", "Here is your plan.", false, "2026-12-01T09:01:00+00:00");
            insert("coder", "You", "Fix the build", true, "2026-12-02T10:00:00+00:00");
        }

        let all = list_chat_conversations(&path);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].bot_id, "coder");
        assert_eq!(all[0].message_count, 1);
        assert_eq!(all[1].title, "Plan my study week");
        assert_eq!(all[1].preview, "Here is your plan.");

        delete_chat_conversation(&path, "planner");
        let left = list_chat_conversations(&path);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].bot_id, "coder");
        let _ = std::fs::remove_file(&path);
    }
}


