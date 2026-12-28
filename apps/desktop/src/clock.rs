//! Times as the reader sees them: local time zone, Traditional Chinese.

use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};

fn parse(iso: &str) -> Option<ZonedDateTime> {
    // Older course files have local times without an offset.
    let zoned = iso.parse::<Timestamp>().map(|at| at.to_zoned_datetime(TimeZone::system()));
    zoned.or_else(|_| iso.parse::<jiff::civil::DateTime>().and_then(|at| at.to_zoned_datetime(TimeZone::system()))).ok()
}

/// `2026/9/3 14:05`, or nothing when `iso` is not a time.
pub fn date_time(iso: &str) -> Option<String> {
    let at = parse(iso)?;
    Some(format!("{}/{}/{} {:02}:{:02}", at.year(), at.month(), at.day(), at.hour(), at.minute()))
}

/// `2026/9/3`.
pub fn day(iso: &str) -> Option<String> {
    let at = parse(iso)?;
    Some(format!("{}/{}/{}", at.year(), at.month(), at.day()))
}

pub fn time_now() -> String {
    let now = ZonedDateTime::now();
    format!("{:02}:{:02}", now.hour(), now.minute())
}

pub fn now_iso() -> String {
    // Milliseconds, like the web reader's.
    format!("{:.3}", Timestamp::now())
}

pub fn seconds_since(iso: &str) -> u64 {
    parse(iso).map_or(0, |at| Timestamp::now().as_second() - at.timestamp().as_second()).max(0) as u64
}

/// `3 天前`.
#[allow(clippy::match_overlapping_arm)]
pub fn ago(iso: &str) -> String {
    let Some(at) = parse(iso) else {
        return String::new();
    };
    let seconds = Timestamp::now().as_second() - at.timestamp().as_second();
    match seconds {
        ..60 => "剛剛".into(),
        ..3600 => format!("{} 分鐘前", seconds / 60),
        ..86_400 => format!("{} 小時前", seconds / 3600),
        ..604_800 => format!("{} 天前", seconds / 86_400),
        ..2_592_000 => format!("{} 週前", seconds / 604_800),
        ..31_536_000 => format!("{} 個月前", seconds / 2_592_000),
        _ => format!("{} 年前", seconds / 31_536_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_kinds_of_times() {
        assert!(date_time("2026-09-03T06:05:00.123Z").unwrap().starts_with("2026/9/"));
        assert_eq!(date_time("2026-09-03T14:05:00").as_deref(), Some("2026/9/3 14:05"));
        assert_eq!(date_time("someday"), None);
        assert_eq!(ago(""), "");
        assert_eq!(ago(&now_iso()), "剛剛");
        assert!(seconds_since(&now_iso()) <= 1);
        assert!(parse(&now_iso()).is_some());
    }
}
