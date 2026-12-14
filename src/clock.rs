//! Application clock with a deterministic test override.

use jiff::Timestamp;
use jiff::civil::Date;

use crate::error::{AppError, AppResult};

/// Returns the current UTC time, honoring `RS_TICKETS_NOW` when set.
pub fn now() -> AppResult<Timestamp> {
    match std::env::var("RS_TICKETS_NOW") {
        Ok(value) => crate::time::parse_timestamp(&value).map_err(|error| AppError::InvalidNow(error.to_string())),
        Err(std::env::VarError::NotPresent) => Ok(Timestamp::now()),
        Err(error) => Err(AppError::InvalidNow(error.to_string())),
    }
}

/// Formats a timestamp with millisecond precision and a trailing `Z`.
pub fn format_timestamp(time: Timestamp) -> String {
    crate::time::format_timestamp(time)
}

/// Returns today's date in the machine's local time zone.
pub fn today() -> AppResult<Date> {
    Ok(crate::time::local_date(now()?))
}
