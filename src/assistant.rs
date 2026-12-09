use crate::config::{AssistantConfig, DEFAULT_GROQ_MODEL};
use chrono::Local;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceAction {
    AddTask { title: String, bucket: String, list: String },
    AddExam { title: String, date_ymd: String, course: String },
    AddEvent { title: String, date_ymd: String, time: String, category: String },
    StartTimer { mode: String },
    AddSticky { title: String, item1: String, item2: String },
}

pub struct AssistantReply {
    pub display_text: String,
    pub actions: Vec<WorkspaceAction>,
}

pub fn open_groq_console() {
    #[cfg(windows)]
    {
        let _ = Command::new("cmd")
            .args(["/C", "start", "", "https://console.groq.com/keys"])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

pub fn validate_groq_api_key(api_key: &str) -> Result<(), String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("Please paste your Groq API key first (it starts with gsk_).".to_string());
    }
    if !key.starts_with("gsk_") || key.len() < 20 {
        return Err("That doesn't look like a Groq key yet — make sure you copied the whole key starting with gsk_ and try again.".to_string());
    }

    let mut cmd = Command::new("curl");
    cmd.args([
        "-sS",
        "--max-time", "12",
        "-w", "\n%{http_code}",
        "-H", &format!("Authorization: Bearer {}", key),
        "https://api.groq.com/openai/v1/models",
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|_| "Could not reach Groq to check your key. Check your internet connection and try again.".to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let code = text.lines().last().unwrap_or("").trim();
    if code == "200" {
        Ok(())
    } else if code == "401" || code == "403" {
        Err("Groq rejected that API key. Double-check for extra spaces or create a fresh key at console.groq.com/keys, then try again.".to_string())
    } else {
        Err(format!("Groq returned HTTP {}. Please double-check your key and try again.", code))
    }
}

pub fn call_builtin_assistant(
    cfg: &AssistantConfig,
    bot_name: &str,
    persona: &str,
    user_prompt: &str,
    live_context: &str,
) -> Result<AssistantReply, String> {
    let provider = cfg.provider.to_lowercase();
    let (url, model, api_key) = if provider == "ollama" {
        let base = cfg.ollama_url.trim().trim_end_matches('/');
        (format!("{}/chat/completions", base), cfg.ollama_model.trim().to_string(), String::new())
    } else {
        let key = cfg.groq_api_key.trim().to_string();
        if key.is_empty() {
            return Err("Groq API key not set. Click '+ Create AI Agent' or open Settings -> Connections to add your free Groq key.".to_string());
        }
        let m = if cfg.groq_model.trim().is_empty() { DEFAULT_GROQ_MODEL } else { cfg.groq_model.trim() };
        ("https://api.groq.com/openai/v1/chat/completions".to_string(), m.to_string(), key)
    };

    let today = Local::now().format("%Y-%m-%d (%A)").to_string();
    let role_line = if persona.trim().is_empty() {
        "You are a warm, helpful everyday companion inside Miffy HQ who helps with daily planning, scheduling, tasks, study sessions, and friendly advice."
    } else {
        persona.trim()
    };

    let context_block = if live_context.trim().is_empty() {
        String::new()
    } else {
        format!("\n\nOptional Background Context (only reference if the user asks):\n{}", live_context)
    };

    let sys_prompt = format!(
        "You are {bot_name}. {role_line}\nToday is {today}.\n\
         Speak naturally and concisely — avoid technical jargon unless the user asks a coding question.\n\
         You can perform real in-app actions by placing one or more tags on their own lines at the end of your reply:\n\
         - [ACTION:ADD_TASK|title|today/tomorrow/upcoming|School/Personal/Projects]\n\
         - [ACTION:ADD_EXAM|title|YYYY-MM-DD|course]\n\
         - [ACTION:ADD_EVENT|title|YYYY-MM-DD|time_or_All Day|Personal/Classes/Exams/Work]\n\
         - [ACTION:START_TIMER|pomo25/pomo50/hour60/stopwatch]\n\
         - [ACTION:ADD_STICKY|title|item1|item2]\n\
         Only emit action tags when the user asks to add, schedule, remind, or start something.{context_block}"
    );

    let payload = json!({
        "model": model,
        "temperature": 0.45,
        "max_tokens": 512,
        "messages": [
            { "role": "system", "content": sys_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });

    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--max-time", "25", "-X", "POST", "-H", "Content-Type: application/json"]);
    if !api_key.is_empty() {
        cmd.args(["-H", &format!("Authorization: Bearer {}", api_key)]);
    }
    cmd.args(["-d", "@-", &url])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = cmd.spawn().map_err(|e| format!("Failed to invoke curl: {}", e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| format!("Request failed: {}", e))?;
    if !out.status.success() {
        return Err(format!("Connection failed ({}): check your internet connection or Ollama server.", provider));
    }

    let raw_json = String::from_utf8_lossy(&out.stdout);
    let parsed: Value = serde_json::from_str(&raw_json)
        .map_err(|_| "Invalid JSON response from AI provider.".to_string())?;

    if let Some(err_msg) = parsed.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(format!("AI Error: {}", err_msg));
    }

    let content = parsed
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Empty reply from AI provider.".to_string())?;

    Ok(parse_reply_and_actions(content))
}

pub fn parse_reply_and_actions(raw: &str) -> AssistantReply {
    let mut clean_lines = Vec::new();
    let mut actions = Vec::new();
    let mut notes = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(inner) = trimmed.strip_prefix("[ACTION:").and_then(|s| s.strip_suffix(']')) {
            let parts: Vec<&str> = inner.split('|').map(|s| s.trim()).collect();
            match parts.first().copied().unwrap_or("") {
                "ADD_TASK" if parts.len() >= 2 => {
                    let title = parts[1].to_string();
                    let bucket = parts.get(2).copied().unwrap_or("today").to_lowercase();
                    let list = parts.get(3).copied().unwrap_or("Personal").to_string();
                    notes.push(format!("Added task: {}", title));
                    actions.push(WorkspaceAction::AddTask { title, bucket, list });
                }
                "ADD_EXAM" if parts.len() >= 3 => {
                    let title = parts[1].to_string();
                    let date_ymd = parts[2].to_string();
                    let course = parts.get(3).copied().unwrap_or("School").to_string();
                    notes.push(format!("Added exam: {} ({})", title, date_ymd));
                    actions.push(WorkspaceAction::AddExam { title, date_ymd, course });
                }
                "ADD_EVENT" if parts.len() >= 3 => {
                    let title = parts[1].to_string();
                    let date_ymd = parts[2].to_string();
                    let time = parts.get(3).copied().unwrap_or("All Day").to_string();
                    let category = parts.get(4).copied().unwrap_or("Personal").to_string();
                    notes.push(format!("Scheduled: {} on {}", title, date_ymd));
                    actions.push(WorkspaceAction::AddEvent { title, date_ymd, time, category });
                }
                "START_TIMER" if parts.len() >= 2 => {
                    let mode = parts[1].to_lowercase();
                    notes.push(format!("Started Study Timer ({})", mode));
                    actions.push(WorkspaceAction::StartTimer { mode });
                }
                "ADD_STICKY" if parts.len() >= 2 => {
                    let title = parts[1].to_string();
                    let item1 = parts.get(2).copied().unwrap_or("").to_string();
                    let item2 = parts.get(3).copied().unwrap_or("").to_string();
                    notes.push(format!("Added Sticky Card: {}", title));
                    actions.push(WorkspaceAction::AddSticky { title, item1, item2 });
                }
                _ => {}
            }
        } else {
            clean_lines.push(line);
        }
    }

    let mut display_text = clean_lines.join("\n").trim().to_string();
    if !notes.is_empty() {
        if !display_text.is_empty() { display_text.push_str("\n\n"); }
        for n in notes {
            display_text.push_str(&format!("[Done] {}\n", n));
        }
        display_text = display_text.trim().to_string();
    }

    AssistantReply { display_text, actions }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_reply_extracts_multiple_workspace_actions() {
        let raw = "Got it! I've scheduled your exam and started a Pomodoro.\n\
                   [ACTION:ADD_EXAM|Thermo Midterm|2026-12-18|ME 310]\n\
                   [ACTION:START_TIMER|pomo25]";
        let parsed = parse_reply_and_actions(raw);
        assert_eq!(parsed.actions.len(), 2);
        assert!(!parsed.display_text.contains("[ACTION:"));
        assert!(parsed.display_text.contains("[Done] Added exam: Thermo Midterm"));
    }
}
