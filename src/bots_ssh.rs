use crate::config::VpsConfig;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const REMOTE_PROBE_PY: &str = include_str!("../scripts/vps_probe.py");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotLiveState {
    pub status: String,
    pub last_run: String,
    pub next_run: String,
    pub last_error: Option<String>,
    pub context_summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpsSnapshot {
    pub trackerpro: BotLiveState,
    pub kalshi: BotLiveState,
    pub connection_note: String,
}

impl Default for VpsSnapshot {
    fn default() -> Self {
        Self {
            trackerpro: BotLiveState {
                status: "IDLE".to_string(),
                last_run: "Set [vps].ssh_host".to_string(),
                next_run: "Every 30s".to_string(),
                last_error: None,
                context_summary: "TrackerPro telemetry unavailable (Oracle VPS not polled yet)."
                    .to_string(),
            },
            kalshi: BotLiveState {
                status: "IDLE".to_string(),
                last_run: "Set [vps].ssh_host".to_string(),
                next_run: "Every 30s".to_string(),
                last_error: None,
                context_summary: "Kalshi v2 telemetry unavailable (Oracle VPS not polled yet)."
                    .to_string(),
            },
            connection_note: "Oracle VPS: set [vps].ssh_host in data/config.toml".to_string(),
        }
    }
}

impl VpsSnapshot {
    pub fn format_overview(&self) -> String {
        format!(
            "Oracle VPS Overview ({}):\n- TrackerPro: [{}] {}\n- Kalshi v2: [{}] {}",
            self.connection_note,
            self.trackerpro.status,
            self.trackerpro.last_run,
            self.kalshi.status,
            self.kalshi.last_run
        )
    }
}

#[derive(Serialize)]
struct ProbeParams<'a> {
    trackerpro_service: &'a str,
    trackerpro_dir: &'a str,
    trackerpro_db: &'a str,
    kalshi_dir: &'a str,
    kalshi_db: &'a str,
    kalshi_log: &'a str,
}

#[derive(Deserialize)]
struct RawVpsPayload {
    trackerpro: RawTrackerPro,
    kalshi: RawKalshi,
}

#[derive(Deserialize)]
struct RawTrackerPro {
    active: bool,
    service_state: String,
    item_count: Option<i64>,
    last_seen: String,
    error: String,
    #[serde(default)]
    recent_rows: Vec<String>,
    #[serde(default)]
    recent_logs: Vec<String>,
}

#[derive(Deserialize)]
struct RawKalshi {
    active: bool,
    total_trades: Option<i64>,
    v2_trades: Option<i64>,
    last_seen: String,
    error: String,
    #[serde(default)]
    recent_rows: Vec<String>,
    #[serde(default)]
    recent_logs: Vec<String>,
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let clean = s.trim();
    if clean.chars().count() <= max_chars {
        clean.to_string()
    } else {
        let head: String = clean.chars().take(max_chars.saturating_sub(3)).collect();
        format!("{}...", head)
    }
}

fn format_bot_context(
    name: &str,
    status: &str,
    headline: &str,
    error: Option<&str>,
    rows: &[String],
    logs: &[String],
) -> String {
    let mut out = format!("LIVE {} TELEMETRY (Read-Only Oracle VPS Snapshot):\n", name);
    out.push_str(&format!("Status: {} | Summary: {}\n", status, headline));
    if let Some(err) = error {
        out.push_str(&format!("Latest Alert/Error: {}\n", err));
    }
    if !rows.is_empty() {
        out.push_str("Latest SQLite Rows:\n");
        for r in rows.iter().take(5) {
            out.push_str(&format!("  - {}\n", truncate_str(r, 160)));
        }
    }
    if !logs.is_empty() {
        out.push_str("Recent Log Lines:\n");
        for l in logs.iter().take(8) {
            out.push_str(&format!("  - {}\n", truncate_str(l, 160)));
        }
    }
    out
}

fn build_remote_script(cfg: &VpsConfig) -> String {
    let params = ProbeParams {
        trackerpro_service: &cfg.trackerpro_service,
        trackerpro_dir: &cfg.trackerpro_dir,
        trackerpro_db: &cfg.trackerpro_db,
        kalshi_dir: &cfg.kalshi_dir,
        kalshi_db: &cfg.kalshi_db,
        kalshi_log: &cfg.kalshi_log,
    };
    let cfg_json = serde_json::to_string(&params).unwrap_or_else(|_| "{}".to_string());
    REMOTE_PROBE_PY.replace("__CFG_HEX__", &to_hex(cfg_json.as_bytes()))
}

pub fn parse_vps_json(raw: &str, host: &str, interval_secs: u64) -> Result<VpsSnapshot, String> {
    let json_line = raw
        .lines()
        .rev()
        .find(|l| l.trim().starts_with('{'))
        .ok_or_else(|| "No JSON payload returned by remote probe".to_string())?;
    let payload: RawVpsPayload =
        serde_json::from_str(json_line).map_err(|e| format!("Invalid VPS JSON: {}", e))?;

    let tp = payload.trackerpro;
    let tp_err = (!tp.error.trim().is_empty()).then(|| truncate_str(&tp.error, 46));
    let tp_status = if tp_err.is_some() { "ALERT" } else if tp.active { "ACTIVE" } else { "IDLE" };
    let tp_summary = match (tp.item_count, tp.last_seen.is_empty()) {
        (Some(cnt), false) => format!("{} items • {}", cnt, tp.last_seen),
        (Some(cnt), true) => format!("{} items ({})", cnt, tp.service_state),
        (None, false) => format!("{} • {}", tp.service_state, tp.last_seen),
        (None, true) => format!("Service: {}", tp.service_state),
    };
    let tp_ctx = format_bot_context(
        "TrackerPro",
        tp_status,
        &tp_summary,
        (!tp.error.trim().is_empty()).then_some(tp.error.trim()),
        &tp.recent_rows,
        &tp.recent_logs,
    );

    let ks = payload.kalshi;
    let ks_err = (!ks.error.trim().is_empty()).then(|| truncate_str(&ks.error, 46));
    let ks_status = if ks_err.is_some() { "ALERT" } else if ks.active { "ACTIVE" } else { "IDLE" };
    let ks_summary = match (ks.v2_trades, ks.total_trades, ks.last_seen.is_empty()) {
        (Some(v2), Some(tot), false) => format!("v2: {}/{} • {}", v2, tot, ks.last_seen),
        (Some(v2), Some(tot), true) => format!("v2: {}/{} trades", v2, tot),
        (None, Some(tot), false) => format!("{} trades • {}", tot, ks.last_seen),
        (None, Some(tot), true) => format!("{} trades", tot),
        (_, None, false) => format!("Log {}", ks.last_seen),
        (_, None, true) => "No DB/log found".to_string(),
    };
    let ks_ctx = format_bot_context(
        "Kalshi v2",
        ks_status,
        &ks_summary,
        (!ks.error.trim().is_empty()).then_some(ks.error.trim()),
        &ks.recent_rows,
        &ks.recent_logs,
    );

    Ok(VpsSnapshot {
        trackerpro: BotLiveState {
            status: tp_status.to_string(),
            last_run: tp_err.clone().unwrap_or(tp_summary),
            next_run: if tp_err.is_some() { format!("Check journal ({}s)", interval_secs) } else { format!("Poll every {}s", interval_secs) },
            last_error: tp_err,
            context_summary: tp_ctx,
        },
        kalshi: BotLiveState {
            status: ks_status.to_string(),
            last_run: ks_err.clone().unwrap_or(ks_summary),
            next_run: if ks_err.is_some() { format!("Check trader.log ({}s)", interval_secs) } else { format!("Poll every {}s", interval_secs) },
            last_error: ks_err,
            context_summary: ks_ctx,
        },
        connection_note: format!("Oracle VPS: connected ({})", host),
    })
}

pub fn poll_vps(cfg: &VpsConfig) -> VpsSnapshot {
    let host = cfg.ssh_host.trim();
    if !cfg.enabled || host.is_empty() {
        return VpsSnapshot::default();
    }

    let interval = cfg.poll_interval_seconds.max(10);
    let mut cmd = Command::new("ssh");
    cmd.args([
        "-T", "-o", "BatchMode=yes", "-o", "ConnectTimeout=6",
        "-o", "ServerAliveInterval=5", "-o", "ServerAliveCountMax=2",
        "-o", "StrictHostKeyChecking=accept-new",
    ]);
    let key = cfg.ssh_key_path.trim();
    if !key.is_empty() {
        cmd.args(["-i", key]);
    }
    cmd.arg(host).arg("python3 -").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return error_snapshot(host, &format!("ssh spawn failed: {}", e), interval),
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(build_remote_script(cfg).as_bytes());
    }
    let output = match child.wait_with_output() {
        Ok(o) => o,
        Err(e) => return error_snapshot(host, &format!("ssh wait failed: {}", e), interval),
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = truncate_str(if stderr.trim().is_empty() { "SSH connection failed" } else { stderr.trim() }, 54);
        return error_snapshot(host, &msg, interval);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_vps_json(&stdout, host, interval).unwrap_or_else(|e| error_snapshot(host, &e, interval))
}

fn error_snapshot(host: &str, err: &str, interval_secs: u64) -> VpsSnapshot {
    let short = truncate_str(err, 42);
    let ctx = format!("Oracle VPS SSH poll failed for {}: {}", host, err);
    let mk = || BotLiveState {
        status: "ALERT".to_string(),
        last_run: short.clone(),
        next_run: format!("Retry in {}s", interval_secs),
        last_error: Some(err.to_string()),
        context_summary: ctx.clone(),
    };
    VpsSnapshot {
        trackerpro: mk(),
        kalshi: mk(),
        connection_note: format!("Oracle VPS ({}): {}", host, short),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_healthy_vps_payload() {
        let raw = r#"{"trackerpro":{"active":true,"service_state":"active","item_count":14,"last_seen":"2m ago","error":""},"kalshi":{"active":true,"total_trades":18,"v2_trades":5,"last_seen":"9m ago","error":""}}"#;
        let snap = parse_vps_json(raw, "oracle-vps", 30).unwrap();
        assert_eq!(snap.trackerpro.status, "ACTIVE");
        assert_eq!(snap.trackerpro.last_run, "14 items • 2m ago");
        assert_eq!(snap.kalshi.status, "ACTIVE");
        assert_eq!(snap.kalshi.last_run, "v2: 5/18 • 9m ago");
    }

    #[test]
    fn test_parse_alert_vps_payload_with_rows_and_logs() {
        let raw = r#"{"trackerpro":{"active":true,"service_state":"active","item_count":8,"last_seen":"1m ago","error":"[AI Router] Local PC unreachable","recent_rows":["id=1, item=GPU, price=399"],"recent_logs":["[AI Router] Local PC unreachable"]},"kalshi":{"active":true,"total_trades":1522,"v2_trades":293,"last_seen":"19m ago","error":"","recent_rows":["city=NYC, strategy_v=v2, edge=0.07"],"recent_logs":["Placed v2 order NYC"]}}"#;
        let snap = parse_vps_json(raw, "oracle-vps", 30).unwrap();
        assert_eq!(snap.trackerpro.status, "ALERT");
        assert!(snap.trackerpro.context_summary.contains("Local PC unreachable"));
        assert!(snap.kalshi.context_summary.contains("city=NYC"));
    }
}
