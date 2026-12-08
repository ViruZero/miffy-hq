use crate::config::VpsConfig;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::process::{Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotLiveState {
    pub status: String,
    pub last_run: String,
    pub next_run: String,
    pub last_error: Option<String>,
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
            },
            kalshi: BotLiveState {
                status: "IDLE".to_string(),
                last_run: "Set [vps].ssh_host".to_string(),
                next_run: "Every 30s".to_string(),
                last_error: None,
            },
            connection_note: "Oracle VPS: set [vps].ssh_host in data/config.toml".to_string(),
        }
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
}

#[derive(Deserialize)]
struct RawKalshi {
    active: bool,
    total_trades: Option<i64>,
    v2_trades: Option<i64>,
    last_seen: String,
    error: String,
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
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
    let cfg_hex = to_hex(cfg_json.as_bytes());

    let template = r#"
import glob, json, os, sqlite3, subprocess, time

cfg = json.loads(bytes.fromhex("__CFG_HEX__").decode("utf-8"))

def fmt_age(ts):
    if not ts:
        return ""
    diff = max(0, int(time.time() - ts))
    if diff < 60:
        return f"{diff}s ago"
    if diff < 3600:
        return f"{diff // 60}m ago"
    if diff < 86400:
        return f"{diff // 3600}h ago"
    return f"{diff // 86400}d ago"

def run_cmd(args):
    try:
        p = subprocess.run(args, capture_output=True, text=True, timeout=4)
        return p.returncode, p.stdout.strip(), p.stderr.strip()
    except Exception as e:
        return 1, "", str(e)

def probe_trackerpro():
    svc = cfg.get("trackerpro_service") or "trackerbot.service"
    tdir = os.path.expanduser(cfg.get("trackerpro_dir") or "~/TrackerBot")
    tdb = os.path.expanduser(cfg.get("trackerpro_db") or "")
    rc, out, _ = run_cmd(["systemctl", "is-active", svc])
    svc_state = out.splitlines()[0].strip() if out else "unknown"
    active = (rc == 0 and svc_state == "active")
    if not active:
        rc2, pg, _ = run_cmd(["pgrep", "-f", "tracker"])
        if rc2 == 0 and pg:
            active = True
            svc_state = "running"

    err_line = ""
    _, jout, _ = run_cmd(["journalctl", "-u", svc, "-n", "25", "--no-pager", "--output=short"])
    for line in reversed(jout.splitlines()):
        low = line.lower()
        if any(k in low for k in ("error", "traceback", "exception", "429", "failed", "zenrows")):
            err_line = line.strip()[-90:]
            break

    db_path = tdb if (tdb and os.path.isfile(tdb)) else ""
    if not db_path:
        for cand_dir in (tdir, os.path.expanduser("~/trackerbot"), os.path.expanduser("~/TrackerPro")):
            if os.path.isdir(cand_dir):
                for pat in ("*.db", "*.sqlite", "*.sqlite3"):
                    matches = [m for m in glob.glob(os.path.join(cand_dir, pat)) if os.path.isfile(m)]
                    if matches:
                        db_path = matches[0]
                        break
            if db_path:
                break

    item_count = None
    last_seen = ""
    if db_path and os.path.isfile(db_path):
        last_seen = fmt_age(os.path.getmtime(db_path))
        try:
            conn = sqlite3.connect(f"file:{db_path}?mode=ro", uri=True, timeout=2.0)
            cur = conn.cursor()
            tables = [r[0] for r in cur.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'").fetchall()]
            target = None
            for t in tables:
                if any(k in t.lower() for k in ("track", "item", "product", "price", "watch")):
                    target = t
                    break
            if not target and tables:
                target = tables[0]
            if target:
                item_count = cur.execute(f'SELECT COUNT(*) FROM "{target}"').fetchone()[0]
            conn.close()
        except Exception as e:
            if not err_line:
                err_line = f"DB read: {str(e)[:60]}"

    return {
        "active": active,
        "service_state": svc_state,
        "item_count": item_count,
        "last_seen": last_seen,
        "error": err_line,
    }

def probe_kalshi():
    kdir = os.path.expanduser(cfg.get("kalshi_dir") or "~/kalshi-ai-bot")
    kdb = os.path.expanduser(cfg.get("kalshi_db") or os.path.join(kdir, "kalshi_live_journal.db"))
    klog = os.path.expanduser(cfg.get("kalshi_log") or os.path.join(kdir, "trader.log"))

    rc, out, _ = run_cmd(["systemctl", "is-active", "kalshi-stats.service"])
    svc_active = (rc == 0 and out.strip() == "active")
    log_age_secs = None
    last_seen = ""
    if os.path.isfile(klog):
        mtime = os.path.getmtime(klog)
        log_age_secs = int(time.time() - mtime)
        last_seen = fmt_age(mtime)
    elif os.path.isfile(kdb):
        mtime = os.path.getmtime(kdb)
        log_age_secs = int(time.time() - mtime)
        last_seen = fmt_age(mtime)

    active = svc_active or (log_age_secs is not None and log_age_secs < 7200)

    err_line = ""
    if os.path.isfile(klog):
        try:
            with open(klog, "r", encoding="utf-8", errors="ignore") as f:
                tail = f.readlines()[-50:]
            for line in reversed(tail):
                low = line.lower()
                if any(k in low for k in ("429", "410", "error", "traceback", "exception", "stale")):
                    err_line = line.strip()[-90:]
                    break
        except Exception:
            pass

    total_trades = None
    v2_trades = None
    if os.path.isfile(kdb):
        try:
            conn = sqlite3.connect(f"file:{kdb}?mode=ro", uri=True, timeout=2.0)
            cur = conn.cursor()
            tables = [r[0] for r in cur.execute("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'").fetchall()]
            target = None
            for t in tables:
                if any(k in t.lower() for k in ("trade", "journal", "bet", "order")):
                    target = t
                    break
            if not target and tables:
                target = tables[0]
            if target:
                cols = [r[1] for r in cur.execute(f'PRAGMA table_info("{target}")').fetchall()]
                total_trades = cur.execute(f'SELECT COUNT(*) FROM "{target}"').fetchone()[0]
                if "strategy_v" in cols:
                    v2_trades = cur.execute(f'SELECT COUNT(*) FROM "{target}" WHERE strategy_v = ?', ("v2",)).fetchone()[0]
            conn.close()
        except Exception as e:
            if not err_line:
                err_line = f"DB read: {str(e)[:60]}"

    return {
        "active": active,
        "total_trades": total_trades,
        "v2_trades": v2_trades,
        "last_seen": last_seen,
        "error": err_line,
    }

print(json.dumps({"trackerpro": probe_trackerpro(), "kalshi": probe_kalshi()}))
"#;
    template.replace("__CFG_HEX__", &cfg_hex)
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
    let tp_err = if tp.error.trim().is_empty() {
        None
    } else {
        Some(truncate_str(&tp.error, 46))
    };
    let tp_status = if tp_err.is_some() {
        "ALERT"
    } else if tp.active {
        "ACTIVE"
    } else {
        "IDLE"
    };
    let tp_last = match (&tp_err, tp.item_count, tp.last_seen.is_empty()) {
        (Some(err), _, _) => err.clone(),
        (None, Some(cnt), false) => format!("{} items • {}", cnt, tp.last_seen),
        (None, Some(cnt), true) => format!("{} items ({})", cnt, tp.service_state),
        (None, None, false) => format!("{} • {}", tp.service_state, tp.last_seen),
        (None, None, true) => format!("Service: {}", tp.service_state),
    };
    let tp_next = if tp_err.is_some() {
        format!("Check journal ({}s)", interval_secs)
    } else {
        format!("Poll every {}s", interval_secs)
    };

    let ks = payload.kalshi;
    let ks_err = if ks.error.trim().is_empty() {
        None
    } else {
        Some(truncate_str(&ks.error, 46))
    };
    let ks_status = if ks_err.is_some() {
        "ALERT"
    } else if ks.active {
        "ACTIVE"
    } else {
        "IDLE"
    };
    let ks_last = match (&ks_err, ks.v2_trades, ks.total_trades, ks.last_seen.is_empty()) {
        (Some(err), _, _, _) => err.clone(),
        (None, Some(v2), Some(tot), false) => format!("v2: {}/{} • {}", v2, tot, ks.last_seen),
        (None, Some(v2), Some(tot), true) => format!("v2: {}/{} trades", v2, tot),
        (None, None, Some(tot), false) => format!("{} trades • {}", tot, ks.last_seen),
        (None, None, Some(tot), true) => format!("{} trades", tot),
        (None, _, None, false) => format!("Log {}", ks.last_seen),
        (None, _, None, true) => "No DB/log found".to_string(),
    };
    let ks_next = if ks_err.is_some() {
        format!("Check trader.log ({}s)", interval_secs)
    } else {
        format!("Poll every {}s", interval_secs)
    };

    Ok(VpsSnapshot {
        trackerpro: BotLiveState {
            status: tp_status.to_string(),
            last_run: tp_last,
            next_run: tp_next,
            last_error: tp_err,
        },
        kalshi: BotLiveState {
            status: ks_status.to_string(),
            last_run: ks_last,
            next_run: ks_next,
            last_error: ks_err,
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
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=6",
        "-o",
        "ServerAliveInterval=5",
        "-o",
        "ServerAliveCountMax=2",
        "-o",
        "StrictHostKeyChecking=accept-new",
    ]);
    let key = cfg.ssh_key_path.trim();
    if !key.is_empty() {
        cmd.args(["-i", key]);
    }
    cmd.arg(host)
        .arg("python3 -")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let script = build_remote_script(cfg);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return error_snapshot(host, &format!("ssh spawn failed: {}", e), interval),
    };

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(script.as_bytes());
    }

    let output = match child.wait_with_output() {
        Ok(o) => o,
        Err(e) => return error_snapshot(host, &format!("ssh wait failed: {}", e), interval),
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = truncate_str(
            if stderr.trim().is_empty() {
                "SSH connection failed"
            } else {
                stderr.trim()
            },
            54,
        );
        return error_snapshot(host, &msg, interval);
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    match parse_vps_json(&stdout, host, interval) {
        Ok(snap) => snap,
        Err(e) => error_snapshot(host, &e, interval),
    }
}

fn error_snapshot(host: &str, err: &str, interval_secs: u64) -> VpsSnapshot {
    let short = truncate_str(err, 42);
    VpsSnapshot {
        trackerpro: BotLiveState {
            status: "ALERT".to_string(),
            last_run: short.clone(),
            next_run: format!("Retry in {}s", interval_secs),
            last_error: Some(err.to_string()),
        },
        kalshi: BotLiveState {
            status: "ALERT".to_string(),
            last_run: short.clone(),
            next_run: format!("Retry in {}s", interval_secs),
            last_error: Some(err.to_string()),
        },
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
    fn test_parse_alert_vps_payload() {
        let raw = r#"{"trackerpro":{"active":true,"service_state":"active","item_count":8,"last_seen":"1m ago","error":"ZenRows 429 rate limit"},"kalshi":{"active":false,"total_trades":null,"v2_trades":null,"last_seen":"","error":"HTTP 410 deprecated endpoint"}}"#;
        let snap = parse_vps_json(raw, "oracle-vps", 30).unwrap();
        assert_eq!(snap.trackerpro.status, "ALERT");
        assert_eq!(snap.kalshi.status, "ALERT");
        assert!(snap.kalshi.last_error.is_some());
    }
}
