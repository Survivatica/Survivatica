//! Dates and durations as shown in the interface (local time).

use chrono::{DateTime, Local, TimeZone};

fn local(ms: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

/// `3 Dec 2026, 14:05`.
pub fn date_time(ms: i64) -> String {
    local(ms).map_or_else(|| "?".into(), |d| d.format("%-d %b %Y, %H:%M").to_string())
}

/// `3 Dec 2026`.
pub fn date(ms: i64) -> String {
    local(ms).map_or_else(|| "?".into(), |d| d.format("%-d %b %Y").to_string())
}

/// `just now`, `5 min ago`, `3 h ago`, `yesterday`, `4 days ago`, then the date.
pub fn ago(ms: i64) -> String {
    ago_from(ms, litestudio_store::now_ms())
}

fn ago_from(ms: i64, now: i64) -> String {
    let s = (now - ms).max(0) / 1000;
    match s {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", s / 60),
        3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "yesterday".into(),
        172_800..604_800 => format!("{} days ago", s / 86_400),
        _ => date(ms),
    }
}

/// `45 s`, `12 min`, `3 h 05`, `2 d 4 h`.
pub fn duration(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    let (d, h, m) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60);
    if d > 0 {
        format!("{d} d {h} h")
    } else if h > 0 {
        format!("{h} h {m:02}")
    } else if m > 0 {
        format!("{m} min")
    } else {
        format!("{s} s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_times_and_durations() {
        let now = 10_000_000_000;
        assert_eq!(ago_from(now - 5_000, now), "just now");
        assert_eq!(ago_from(now - 5 * 60_000, now), "5 min ago");
        assert_eq!(ago_from(now - 3 * 3_600_000, now), "3 h ago");
        assert_eq!(ago_from(now - 30 * 3_600_000, now), "yesterday");
        assert_eq!(duration(45_000), "45 s");
        assert_eq!(duration(12 * 60_000), "12 min");
        assert_eq!(duration(3 * 3_600_000 + 5 * 60_000), "3 h 05");
        assert_eq!(duration(50 * 3_600_000), "2 d 2 h");
    }
}
