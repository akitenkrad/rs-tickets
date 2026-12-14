//! Date and timestamp compatibility rules used by persisted and displayed values.

use std::borrow::Cow;
use std::ffi::OsStr;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp, ZonedDateTime};

pub const SUPPORTED_DATE_RANGE: &str = "date is outside the supported range -9999-01-01 through 9999-12-31";

/// Parses the exact ASCII `YYYY-MM-DD` form accepted by stored dates.
pub fn parse_date(value: &str) -> Option<Date> {
    let bytes = value.as_bytes();
    if !value.is_ascii() || bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    Date::strptime("%Y-%m-%d", value).ok()
}

/// Parses the exact ASCII `YYYYMMDD` form used in backup file names.
pub fn parse_compact_date(value: &str) -> Option<Date> {
    if !value.is_ascii() || value.len() != 8 {
        return None;
    }
    Date::strptime("%Y%m%d", value).ok()
}

pub fn format_compact_date(date: Date) -> String {
    date.strftime("%Y%m%d").to_string()
}

/// Parses an RFC 3339 timestamp to an instant.
pub fn parse_timestamp(value: &str) -> Result<Timestamp, jiff::Error> {
    if !has_legacy_rfc3339_shape(value) {
        return Err(jiff::Error::from_args(format_args!("invalid RFC 3339 timestamp")));
    }
    adjust_leap_second(value, truncate_subseconds(value).parse::<Timestamp>()?)
}

fn truncate_subseconds(value: &str) -> Cow<'_, str> {
    if value.as_bytes().get(19) == Some(&b'.') {
        let fraction_end = value.as_bytes()[20..]
            .iter()
            .position(|byte| !byte.is_ascii_digit())
            .map_or(value.len(), |offset| 20 + offset);
        if fraction_end > 29 {
            Cow::Owned(format!("{}{}", &value[..29], &value[fraction_end..]))
        } else {
            Cow::Borrowed(value)
        }
    } else {
        Cow::Borrowed(value)
    }
}

fn adjust_leap_second(value: &str, parsed: Timestamp) -> Result<Timestamp, jiff::Error> {
    if value.as_bytes().get(17..19) == Some(b"60") {
        parsed.checked_add(SignedDuration::from_secs(1))
    } else {
        Ok(parsed)
    }
}

fn has_legacy_rfc3339_shape(value: &str) -> bool {
    let bytes = value.as_bytes();
    if !value.is_ascii() || bytes.len() < 20 {
        return false;
    }
    let separators = bytes.get(4) == Some(&b'-')
        && bytes.get(7) == Some(&b'-')
        && matches!(bytes.get(10), Some(b'T' | b't' | b' '))
        && bytes.get(13) == Some(&b':')
        && bytes.get(16) == Some(&b':');
    let digits = [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18]
        .into_iter()
        .all(|index| bytes.get(index).is_some_and(u8::is_ascii_digit));
    if !separators || !digits {
        return false;
    }

    let mut zone = 19;
    if bytes.get(zone) == Some(&b'.') {
        zone += 1;
        let fraction_start = zone;
        while bytes.get(zone).is_some_and(u8::is_ascii_digit) {
            zone += 1;
        }
        if zone == fraction_start {
            return false;
        }
    }
    match bytes.get(zone..) {
        Some([b'Z' | b'z']) => true,
        Some([b'+' | b'-', hour0, hour1, b':', minute0, minute1]) => {
            [hour0, hour1, minute0, minute1].into_iter().all(|digit| digit.is_ascii_digit())
                && (hour0 - b'0') * 10 + (hour1 - b'0') <= 23
                && (minute0 - b'0') * 10 + (minute1 - b'0') <= 59
        }
        _ => false,
    }
}

/// Parses either RFC 3339 or Jira's RFC 3339-like offset without a colon.
pub fn parse_jira_timestamp(value: &str) -> Result<Timestamp, jiff::Error> {
    parse_timestamp(value).or_else(|_| {
        let normalized = truncate_subseconds(value);
        let parsed = Timestamp::strptime("%Y-%m-%dT%H:%M:%S%.f%z", normalized.as_bytes())?;
        adjust_leap_second(value, parsed)
    })
}

/// Formats a persisted timestamp with exactly three fractional digits and `Z`.
pub fn format_timestamp(time: Timestamp) -> String {
    time.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Reads the effective local time zone on every call.
///
/// Unix honors the current `TZ` value, including changes made during a process. Windows keeps the
/// previous behavior of using the configured system time zone instead of `TZ`.
pub fn local_time_zone() -> TimeZone {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;

        let value = std::env::var_os("TZ");
        TimeZone::try_system_with_tz_env(value.as_deref().map(OsStr::as_bytes)).unwrap_or(TimeZone::UTC)
    }
    #[cfg(not(unix))]
    {
        let _ = OsStr::new("");
        TimeZone::try_system_with_tz_env(None).unwrap_or(TimeZone::UTC)
    }
}

pub fn to_local(time: Timestamp) -> ZonedDateTime {
    time.to_zoned_datetime(local_time_zone())
}

pub fn local_date(time: Timestamp) -> Date {
    to_local(time).date()
}

pub fn local_midnight(date: Date) -> Result<Timestamp, jiff::Error> {
    date.to_zoned_datetime(local_time_zone()).map(|time| time.timestamp())
}

pub fn format_local_minute(time: Timestamp) -> String {
    to_local(time).strftime("%Y-%m-%d %H:%M").to_string()
}

pub fn format_local_second(time: Timestamp) -> String {
    to_local(time).strftime("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn days_between(later: Date, earlier: Date) -> i64 {
    later.duration_since(earlier).as_hours() / 24
}

/// Adds a caller-supplied number of calendar days without either span construction or date
/// arithmetic panicking at Jiff's supported limits.
pub fn checked_add_days(date: Date, days: i64) -> Result<Date, jiff::Error> {
    date.checked_add(Span::new().try_days(days)?)
}

pub fn checked_add_months(date: Date, months: i64) -> Result<Date, jiff::Error> {
    date.checked_add(Span::new().try_months(months)?)
}

pub fn saturating_add_days(date: Date, days: i64) -> Date {
    checked_add_days(date, days).unwrap_or(if days < 0 { Date::MIN } else { Date::MAX })
}

pub fn saturating_add_months(date: Date, months: i64) -> Date {
    checked_add_months(date, months).unwrap_or(if months < 0 { Date::MIN } else { Date::MAX })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn rfc3339_acceptance_matches_the_previous_parser() {
        for value in [
            "2026-12-14T05:58:00Z",
            "2026-12-14t05:58:00z",
            "2026-12-14 05:58:00+09:00",
            "2026-12-14T05:58:00.123456789123-23:59",
        ] {
            assert!(parse_timestamp(value).is_ok(), "{value}");
        }
        for value in [
            "2026-12-14T05:58:00+0900",
            "2026-12-14T05:58Z",
            " 2026-12-14T05:58:00Z",
            "2026-12-14T05:58:00Z ",
            "2026-12-14T05:58:00+09:00:00",
            "2026-12-14T05:58:00[Asia/Tokyo]",
        ] {
            assert!(parse_timestamp(value).is_err(), "{value}");
        }
        assert!(parse_jira_timestamp("2026-12-14T05:58:00.123456789123+0900").is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn local_zone_observes_repeated_tz_changes_in_one_process() {
        static ENV_LOCK: Mutex<()> = Mutex::new(());
        let _lock = ENV_LOCK.lock().unwrap();
        let original = std::env::var_os("TZ");

        unsafe { std::env::set_var("TZ", "UTC") };
        let instant = parse_timestamp("2026-12-14T05:58:00Z").unwrap();
        assert_eq!(format_local_minute(instant), "2026-12-14 05:58");

        unsafe { std::env::set_var("TZ", "Asia/Tokyo") };
        assert_eq!(format_local_minute(instant), "2026-12-14 14:58");

        match original {
            Some(value) => unsafe { std::env::set_var("TZ", value) },
            None => unsafe { std::env::remove_var("TZ") },
        }
    }
}
