use crate::assistant::{parse_reply_and_actions, AssistantReply};
use crate::config::AgentConfig;
use chrono::Local;
use serde_json::{json, Value};
use std::io::Write;
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomSshStatus {
    pub status: String,
    pub last_run: String,
    pub next_run: String,
    pub summary: String,
}

impl Default for CustomSshStatus {
    fn default() -> Self {
        Self {
            status: "IDLE".to_string(),
            last_run: "Waiting for poll".to_string(),
            next_run: "Every 30s".to_string(),
            summary: "SSH server added — awaiting first check.".to_string(),
        }
    }
}

pub fn normalize_http_base(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("Endpoint URL cannot be empty (e.g. http://127.0.0.1:8642/v1).".to_string());
    }
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("Endpoint URL must start with http:// or https://".to_string());
    }
    if trimmed.chars().any(|c| matches!(c, '\n' | '\r' | ' ' | '"' | '\'')) {
        return Err("Endpoint URL contains invalid whitespace or quotes.".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn is_safe_ssh_token(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty()
        && !t.chars().any(|c| {
            c.is_whitespace() || matches!(c, ';' | '|' | '&' | '$' | '`' | '>' | '<' | '"' | '\'' | '(' | ')')
        })
}

pub fn test_connection(
    kind: &str,
    endpoint: &str,
    api_key: &str,
    ssh_host: &str,
    ssh_key: &str,
    service: &str,
) -> Result<String, String> {
    match kind {
        "builtin" => Ok("Ready! Uses your Built-in Workspace AI settings (Groq / Ollama).".to_string()),
        "hermes" | "openclaw" | "ollama" => test_http_endpoint(endpoint, api_key),
        "ssh_server" => test_ssh_server(ssh_host, ssh_key, service),
        _ => Err(format!("Unsupported connection type: {}", kind)),
    }
}

fn test_http_endpoint(raw_url: &str, api_key: &str) -> Result<String, String> {
    let base = normalize_http_base(raw_url)?;
    let models_url = format!("{}/models", base);

    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--max-time", "8", "-w", "\n%{http_code}"]);
    if !api_key.trim().is_empty() {
        cmd.args(["-H", &format!("Authorization: Bearer {}", api_key.trim())]);
    }
    cmd.arg(&models_url);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| format!("curl failed: {}", e))?;
    if !out.status.success() {
        return Err(format!("Could not reach {} — make sure the gateway is running.", base));
    }
    let body_and_code = String::from_utf8_lossy(&out.stdout);
    let mut lines: Vec<&str> = body_and_code.lines().collect();
    let code = lines.pop().unwrap_or("").trim();
    let body = lines.join("\n");

    match code {
        "200" => {
            let count = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| v.get("data").and_then(|d| d.as_array()).map(|a| a.len()));
            if let Some(n) = count {
                Ok(format!("Connected! Gateway online ({} model(s) detected).", n))
            } else {
                Ok("Connected! Gateway responded HTTP 200 OK.".to_string())
            }
        }
        "401" | "403" => Err("Gateway reachable, but API token was rejected (HTTP 401/403).".to_string()),
        _ => Err(format!("Gateway responded HTTP {} at {}.", code, models_url)),
    }
}

fn test_ssh_server(ssh_host: &str, ssh_key: &str, service: &str) -> Result<String, String> {
    let host = ssh_host.trim();
    if !is_safe_ssh_token(host) {
        return Err("Enter a valid SSH target like ubuntu@123.45.67.89".to_string());
    }
    let svc = service.trim();
    if !svc.is_empty() && !is_safe_ssh_token(svc) {
        return Err("Service name contains invalid characters (e.g. trackerbot.service).".to_string());
    }

    let remote_cmd = if svc.is_empty() {
        "echo HOST=$(hostname); echo SVC=none".to_string()
    } else {
        format!("echo HOST=$(hostname); echo SVC=$(systemctl is-active {} 2>/dev/null || echo inactive)", svc)
    };

    let out = run_ssh(host, ssh_key.trim(), &remote_cmd)?;
    let (hostname, svc_state) = parse_ssh_test_output(&out);
    if svc.is_empty() {
        Ok(format!("SSH connected to {}!", hostname))
    } else {
        Ok(format!("SSH connected to {} • {} is {}", hostname, svc, svc_state))
    }
}

pub fn poll_custom_ssh_agent(agent: &AgentConfig) -> CustomSshStatus {
    let host = agent.ssh_host.trim();
    if !is_safe_ssh_token(host) {
        return CustomSshStatus {
            status: "ALERT".to_string(),
            last_run: "Invalid SSH host".to_string(),
            next_run: "Check settings".to_string(),
            summary: format!("{} has an invalid SSH host configured.", agent.name),
        };
    }

    let svc = agent.service_name.trim();
    let logp = agent.log_path.trim();
    let mut script = String::from("echo HOST=$(hostname); ");
    if !svc.is_empty() && is_safe_ssh_token(svc) {
        script.push_str(&format!("echo SVC=$(systemctl is-active {} 2>/dev/null || echo inactive); ", svc));
    } else {
        script.push_str("echo SVC=active; ");
    }
    script.push_str("echo ---LOGS---; ");
    if !logp.is_empty() && is_safe_ssh_token(logp) {
        script.push_str(&format!("tail -n 5 {} 2>/dev/null || true", logp));
    } else if !svc.is_empty() && is_safe_ssh_token(svc) {
        script.push_str(&format!("journalctl -u {} -n 5 --no-pager 2>/dev/null || true", svc));
    } else {
        script.push_str("uptime -p 2>/dev/null || uptime");
    }

    let stamp = Local::now().format("%I:%M %p").to_string();
    match run_ssh(host, agent.ssh_key_path.trim(), &script) {
        Ok(raw) => {
            let (hostname, svc_state) = parse_ssh_test_output(&raw);
            let logs = raw.split("---LOGS---").nth(1).unwrap_or("").trim();
            let low_logs = logs.to_lowercase();
            let has_err = low_logs.contains("error") || low_logs.contains("traceback") || low_logs.contains("exception");
            let status = if svc_state != "active" || has_err {
                "ALERT"
            } else {
                "ACTIVE"
            };
            let summary = format!(
                "LIVE SSH STATUS ({} @ {}):\n- Service ({}): {}\n- Recent output:\n{}",
                agent.name,
                hostname,
                if svc.is_empty() { "host" } else { svc },
                svc_state,
                if logs.is_empty() { "(no recent log lines)" } else { logs }
            );
            CustomSshStatus {
                status: status.to_string(),
                last_run: format!("{} ({})", stamp, svc_state),
                next_run: "Polled every 30s".to_string(),
                summary,
            }
        }
        Err(err) => CustomSshStatus {
            status: "ALERT".to_string(),
            last_run: format!("{} (unreachable)", stamp),
            next_run: "Retrying in 30s".to_string(),
            summary: format!("SSH poll error for {} ({}): {}", agent.name, host, err),
        },
    }
}

pub fn call_custom_http_agent(
    endpoint_url: &str,
    api_key: &str,
    model_name: &str,
    bot_name: &str,
    user_prompt: &str,
    live_context: &str,
) -> Result<AssistantReply, String> {
    let base = normalize_http_base(endpoint_url)?;
    let url = format!("{}/chat/completions", base);
    let model = if model_name.trim().is_empty() { "default" } else { model_name.trim() };

    let today = Local::now().format("%Y-%m-%d (%A)").to_string();
    let sys_prompt = format!(
        "You are {bot_name}, a connected agent inside Miffy HQ. Today is {today}.\n\
         You may also trigger in-app actions on their own lines at the end of your reply:\n\
         - [ACTION:ADD_TASK|title|today/tomorrow/upcoming|School/Personal/Projects]\n\
         - [ACTION:ADD_EXAM|title|YYYY-MM-DD|course]\n\
         - [ACTION:ADD_EVENT|title|YYYY-MM-DD|time_or_All Day|Personal/Classes/Exams/Work]\n\
         - [ACTION:START_TIMER|pomo25/pomo50/hour60/stopwatch]\n\n\
         Live Context:\n{live_context}"
    );

    let payload = json!({
        "model": model,
        "messages": [
            { "role": "system", "content": sys_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });

    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--max-time", "30", "-X", "POST", "-H", "Content-Type: application/json"]);
    if !api_key.trim().is_empty() {
        cmd.args(["-H", &format!("Authorization: Bearer {}", api_key.trim())]);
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
        return Err(format!("Could not reach {} — check that the agent server is running.", base));
    }

    let raw_json = String::from_utf8_lossy(&out.stdout);
    let parsed: Value = serde_json::from_str(&raw_json)
        .map_err(|_| format!("Invalid JSON response from {}", base))?;
    if let Some(err_msg) = parsed.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(format!("Agent error: {}", err_msg));
    }
    let content = parsed
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Empty reply from agent endpoint.".to_string())?;
    Ok(parse_reply_and_actions(content))
}

pub fn browse_ssh_key_file() -> Option<String> {
    #[cfg(windows)]
    {
        let ps = "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = 'Select SSH Private Key (.key, .pem, id_ed25519)'; $d.Filter = 'SSH Keys (*.key;*.pem;id_*)|*.key;*.pem;id_*|All Files (*.*)|*.*'; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }";
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", ps])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() { None } else { Some(path) }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn run_ssh(host: &str, key_path: &str, remote_cmd: &str) -> Result<String, String> {
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-o", "BatchMode=yes",
        "-o", "ConnectTimeout=8",
        "-o", "StrictHostKeyChecking=accept-new",
    ]);
    if !key_path.is_empty() {
        cmd.args(["-i", key_path]);
    }
    cmd.arg(host).arg(remote_cmd);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let out = cmd.output().map_err(|e| format!("ssh failed to start: {}", e))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let short: String = stderr.chars().take(120).collect();
        Err(if short.is_empty() { "SSH handshake failed".to_string() } else { short })
    }
}

fn parse_ssh_test_output(raw: &str) -> (String, String) {
    let mut host = "linux-host".to_string();
    let mut svc = "unknown".to_string();
    for line in raw.lines() {
        if let Some(v) = line.trim().strip_prefix("HOST=") {
            if !v.is_empty() { host = v.to_string(); }
        } else if let Some(v) = line.trim().strip_prefix("SVC=") {
            if !v.is_empty() { svc = v.to_string(); }
        }
    }
    (host, svc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_connection_validation_and_ssh_parsing() {
        assert_eq!(normalize_http_base("http://127.0.0.1:18789/v1/").unwrap(), "http://127.0.0.1:18789/v1");
        assert!(normalize_http_base("ftp://bad").is_err());
        assert!(is_safe_ssh_token("ubuntu@140.238.10.5"));
        assert!(!is_safe_ssh_token("ubuntu@host; rm -rf /"));
        let (h, s) = parse_ssh_test_output("HOST=oracle-vps-1\nSVC=active\n");
        assert_eq!(h, "oracle-vps-1");
        assert_eq!(s, "active");
    }
}


