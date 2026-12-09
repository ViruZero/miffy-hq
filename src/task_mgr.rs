use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const PROTECTED_PROCS: &[&str] = &[
    "system",
    "system idle process",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "dwm.exe",
    "explorer.exe",
    "miffy-hq.exe",
];

pub fn is_protected_process(name: &str, pid: u32) -> bool {
    if pid <= 4 || pid == std::process::id() {
        return true;
    }
    let low = name.trim().to_lowercase();
    PROTECTED_PROCS.iter().any(|p| *p == low)
}

pub fn matches_filter(name: &str, pid: u32, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    name.to_lowercase().contains(&q) || pid.to_string().contains(&q)
}

pub fn terminate_process(pid: u32, name: &str, force: bool) -> Result<String, String> {
    if is_protected_process(name, pid) {
        return Err(format!("Blocked: {} (PID {}) is a protected process.", name, pid));
    }

    #[cfg(windows)]
    {
        let mut cmd = Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string()]);
        if force {
            cmd.args(["/T", "/F"]);
        }
        cmd.creation_flags(CREATE_NO_WINDOW);

        let out = cmd.output().map_err(|e| format!("taskkill failed: {}", e))?;
        if out.status.success() {
            let verb = if force { "Ended" } else { "Sent close signal to" };
            Ok(format!("{} {} (PID {})", verb, name, pid))
        } else {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if !stderr.is_empty() { stderr } else { stdout };
            let short: String = detail.chars().take(90).collect();
            Err(format!("Could not close {} (PID {}): {}", name, pid, short))
        }
    }

    #[cfg(not(windows))]
    {
        let _ = (pid, name, force);
        Err("Process termination is configured for Windows.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_protected_process_guard() {
        assert!(is_protected_process("csrss.exe", 512));
        assert!(is_protected_process("miffy-hq.exe", 9000));
        assert!(is_protected_process("anything.exe", 4));
        assert!(!is_protected_process("notepad.exe", 14200));
    }

    #[test]
    fn test_process_filter_matching() {
        assert!(matches_filter("chrome.exe", 12345, "chr"));
        assert!(matches_filter("chrome.exe", 12345, "234"));
        assert!(!matches_filter("chrome.exe", 12345, "discord"));
    }
}
