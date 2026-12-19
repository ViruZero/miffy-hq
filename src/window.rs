use std::process::Command;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

/// The display chosen for snapping, plus whether it is a true secondary
/// display or a fallback to the primary display when only one is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorChoice {
    pub rect: MonitorRect,
    pub is_secondary: bool,
}

/// Pick the first non-primary display, wherever it sits relative to the
/// primary display (left, right, above or below). When no secondary display
/// is connected, fall back to the primary display so the window still fits
/// inside a work area.
pub fn select_secondary_monitor(monitors: &[MonitorRect]) -> Option<MonitorChoice> {
    if let Some(rect) = monitors.iter().copied().find(|m| !m.primary) {
        return Some(MonitorChoice { rect, is_secondary: true });
    }
    monitors
        .iter()
        .copied()
        .find(|m| m.primary)
        .or_else(|| monitors.first().copied())
        .map(|rect| MonitorChoice { rect, is_secondary: false })
}

#[cfg(windows)]
pub fn find_secondary_monitor() -> Option<MonitorChoice> {
    use windows::Win32::Foundation::{BOOL, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
    };
    use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

    unsafe extern "system" fn enum_proc(
        hmon: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<MonitorRect>);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut info).as_bool() {
            list.push(MonitorRect {
                left: info.rcWork.left,
                top: info.rcWork.top,
                width: (info.rcWork.right - info.rcWork.left).max(1),
                height: (info.rcWork.bottom - info.rcWork.top).max(1),
                primary: (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
            });
        }
        BOOL(1)
    }

    let mut monitors: Vec<MonitorRect> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_proc),
            LPARAM(&mut monitors as *mut Vec<MonitorRect> as isize),
        );
    }
    select_secondary_monitor(&monitors)
}

#[cfg(not(windows))]
pub fn find_secondary_monitor() -> Option<MonitorChoice> {
    None
}

#[cfg(windows)]
pub fn is_startup_enabled() -> bool {
    Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            "MiffyHQ",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(windows)]
pub fn set_startup_enabled(enable: bool) -> Result<(), String> {
    if enable {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let quoted = format!("\"{}\"", exe.display());
        let status = Command::new("reg")
            .args([
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "MiffyHQ",
                "/t",
                "REG_SZ",
                "/d",
                &quoted,
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("Failed to register startup entry".to_string())
        }
    } else {
        let _ = Command::new("reg")
            .args([
                "delete",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                "MiffyHQ",
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(left: i32, top: i32, width: i32, height: i32, primary: bool) -> MonitorRect {
        MonitorRect { left, top, width, height, primary }
    }

    #[test]
    fn test_selects_first_non_primary_monitor_in_any_position() {
        let primary = mon(0, 0, 2560, 1440, true);

        let right = mon(2560, 0, 1920, 1080, false);
        assert_eq!(
            select_secondary_monitor(&[primary, right]),
            Some(MonitorChoice { rect: right, is_secondary: true })
        );

        let left = mon(-1920, 0, 1920, 1080, false);
        assert_eq!(
            select_secondary_monitor(&[primary, left]),
            Some(MonitorChoice { rect: left, is_secondary: true })
        );

        let above = mon(760, -1080, 1920, 1080, false);
        assert_eq!(
            select_secondary_monitor(&[primary, above]),
            Some(MonitorChoice { rect: above, is_secondary: true })
        );

        let below = mon(0, 1440, 1920, 1080, false);
        assert_eq!(
            select_secondary_monitor(&[primary, below]),
            Some(MonitorChoice { rect: below, is_secondary: true })
        );
    }

    #[test]
    fn test_keeps_enumeration_order_among_secondary_monitors() {
        let primary = mon(0, 0, 1920, 1080, true);
        let second = mon(1920, 0, 1920, 1080, false);
        let third = mon(0, -1080, 1920, 1080, false);
        // The first non-primary display wins even if another one is higher.
        let choice = select_secondary_monitor(&[primary, second, third]).unwrap();
        assert_eq!(choice.rect, second);
        assert!(choice.is_secondary);
        // A secondary display listed before the primary is still chosen.
        let choice = select_secondary_monitor(&[third, primary]).unwrap();
        assert_eq!(choice.rect, third);
        assert!(choice.is_secondary);
    }

    #[test]
    fn test_falls_back_to_primary_when_only_one_monitor_exists() {
        let primary = mon(0, 0, 3440, 1440, true);
        assert_eq!(
            select_secondary_monitor(&[primary]),
            Some(MonitorChoice { rect: primary, is_secondary: false })
        );
        assert_eq!(select_secondary_monitor(&[]), None);
    }
}
