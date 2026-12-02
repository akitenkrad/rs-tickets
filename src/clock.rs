//! Application clock with a deterministic test override.

use chrono::{DateTime, Local, NaiveDate, SecondsFormat, Utc};

use crate::error::{AppError, AppResult};

/// Returns the current UTC time, honoring `RS_TICKETS_NOW` when set.
pub fn now() -> AppResult<DateTime<Utc>> {
    match std::env::var("RS_TICKETS_NOW") {
        Ok(value) => DateTime::parse_from_rfc3339(&value)
            .map(|time| time.with_timezone(&Utc))
            .map_err(|error| AppError::InvalidNow(error.to_string())),
        Err(std::env::VarError::NotPresent) => Ok(Utc::now()),
        Err(error) => Err(AppError::InvalidNow(error.to_string())),
    }
}

/// Formats a timestamp with millisecond precision and a trailing `Z`.
pub fn format_timestamp(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Returns today's date in the machine's local time zone.
pub fn today() -> AppResult<NaiveDate> {
    Ok(now()?.with_timezone(&Local).date_naive())
}
