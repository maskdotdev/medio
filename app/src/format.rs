//! Text for durations, sizes and dates, in the Mac's local time.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// `0:07`, `2:14`, `1:02:03`.
pub fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// The recording timer: `00:07.4`, `1:02:03.0`.
pub fn timer(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).floor() as u64;
    let total = tenths / 10;
    let (h, m, s, t) = (total / 3600, total / 60 % 60, total % 60, tenths % 10);
    if h > 0 { format!("{h}:{m:02}:{s:02}.{t}") } else { format!("{m:02}:{s:02}.{t}") }
}

/// `840 KB`, `4.1 MB`, `1.2 GB`.
pub fn bytes(n: u64) -> String {
    let n = n as f64;
    if n < 1_000_000.0 {
        format!("{:.0} KB", (n / 1000.0).max(1.0))
    } else if n < 1_000_000_000.0 {
        format!("{:.1} MB", n / 1_000_000.0)
    } else {
        format!("{:.2} GB", n / 1_000_000_000.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// Days since the epoch in local time, for "today" and "yesterday".
    pub day_number: i64,
}

pub fn local(unix: i64) -> Local {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t: libc::time_t = unix as libc::time_t;
    unsafe { libc::localtime_r(&t, &mut tm) };
    let offset = tm.tm_gmtoff;
    Local {
        year: tm.tm_year + 1900,
        month: tm.tm_mon as u32 + 1,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        second: tm.tm_sec as u32,
        day_number: (unix + offset).div_euclid(86_400),
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// `Today at 14:32`, `Yesterday at 09:10`, `Nov 25 at 18:04`, `Nov 25, 2025`.
pub fn when(unix: i64, now: i64) -> String {
    let (at, today) = (local(unix), local(now));
    let time = format!("{:02}:{:02}", at.hour, at.minute);
    let month = MONTHS[(at.month as usize - 1).min(11)];
    match today.day_number - at.day_number {
        0 => format!("Today at {time}"),
        1 => format!("Yesterday at {time}"),
        _ if at.year == today.year => format!("{month} {} at {time}", at.day),
        _ => format!("{month} {}, {}", at.day, at.year),
    }
}

/// Short form for list rows: `14:32`, `Yesterday`, `Nov 25`, `Nov 25, 2025`.
pub fn short_when(unix: i64, now: i64) -> String {
    let (at, today) = (local(unix), local(now));
    let month = MONTHS[(at.month as usize - 1).min(11)];
    match today.day_number - at.day_number {
        0 => format!("{:02}:{:02}", at.hour, at.minute),
        1 => "Yesterday".into(),
        _ if at.year == today.year => format!("{month} {}", at.day),
        _ => format!("{month} {}, {}", at.day, at.year),
    }
}

/// File-name stamp: `2026-11-27 14.32.05`.
pub fn stamp(unix: i64) -> String {
    let at = local(unix);
    format!("{}-{:02}-{:02} {:02}.{:02}.{:02}", at.year, at.month, at.day, at.hour, at.minute, at.second)
}

/// A path with the home folder written as `~`.
pub fn tilde(path: &std::path::Path) -> String {
    match std::env::var_os("HOME").map(std::path::PathBuf::from) {
        Some(home) if path.starts_with(&home) => {
            let rest = path.strip_prefix(&home).unwrap_or(path);
            if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) }
        }
        _ => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks() {
        assert_eq!(clock(7.9), "0:07");
        assert_eq!(clock(134.0), "2:14");
        assert_eq!(clock(3723.0), "1:02:03");
        assert_eq!(timer(7.46), "00:07.4");
        assert_eq!(timer(3723.05), "1:02:03.0");
    }

    #[test]
    fn sizes() {
        assert_eq!(bytes(840_000), "840 KB");
        assert_eq!(bytes(12), "1 KB");
        assert_eq!(bytes(4_130_000), "4.1 MB");
        assert_eq!(bytes(1_234_000_000), "1.23 GB");
    }

    #[test]
    fn relative_days() {
        let now = 1_795_000_000; // a fixed instant
        assert!(when(now, now).starts_with("Today at "));
        assert!(when(now - 86_400, now).starts_with("Yesterday at "));
        assert!(!short_when(now - 3 * 86_400, now).contains(':'));
    }
}
