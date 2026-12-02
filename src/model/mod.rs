//! Domain values and validation independent of SQLite.

use chrono::NaiveDate;

use crate::error::{AppError, AppResult};

pub const REQUIRED_FIELD_ORDER: [&str; 5] = ["due_date", "start_date", "priority", "story_points", "description"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LinkType {
    Relates,
    Blocks,
    Duplicate,
    Cloners,
}

impl LinkType {
    pub fn database_name(self) -> &'static str {
        match self {
            Self::Relates => "Relates",
            Self::Blocks => "Blocks",
            Self::Duplicate => "Duplicate",
            Self::Cloners => "Cloners",
        }
    }

    pub fn outward_verb(self) -> &'static str {
        match self {
            Self::Relates => "relates to",
            Self::Blocks => "blocks",
            Self::Duplicate => "duplicates",
            Self::Cloners => "clones",
        }
    }

    pub fn inward_verb(self) -> &'static str {
        match self {
            Self::Relates => "relates to",
            Self::Blocks => "is blocked by",
            Self::Duplicate => "is duplicated by",
            Self::Cloners => "is cloned by",
        }
    }

    pub fn from_database(value: &str) -> AppResult<Self> {
        match value {
            "Relates" => Ok(Self::Relates),
            "Blocks" => Ok(Self::Blocks),
            "Duplicate" => Ok(Self::Duplicate),
            "Cloners" => Ok(Self::Cloners),
            _ => Err(AppError::Internal(format!("unknown link type {value}"))),
        }
    }
}

pub fn validate_summary(summary: &str) -> AppResult<()> {
    if summary.trim().is_empty() {
        Err(AppError::Invalid("summary must not be empty".to_owned()))
    } else {
        Ok(())
    }
}

pub fn validate_priority(priority: Option<&str>) -> AppResult<()> {
    if priority.is_none_or(|value| ["Highest", "High", "Medium", "Low", "Lowest"].contains(&value)) {
        Ok(())
    } else {
        Err(AppError::Invalid("priority must be Highest, High, Medium, Low, or Lowest".to_owned()))
    }
}

pub fn validate_points(points: Option<f64>) -> AppResult<()> {
    if points.is_none_or(f64::is_finite) {
        Ok(())
    } else {
        Err(AppError::Invalid("story points must be finite".to_owned()))
    }
}

pub fn validate_label(label: &str) -> AppResult<()> {
    if !label.is_empty() && !label.chars().any(|character| character == ',' || character.is_whitespace()) {
        Ok(())
    } else {
        Err(AppError::Invalid(format!("invalid label {label:?}")))
    }
}

pub fn validate_dates(start: Option<&str>, due: Option<&str>) -> AppResult<()> {
    let parsed_start = start.map(parse_date).transpose()?;
    let parsed_due = due.map(parse_date).transpose()?;
    if parsed_start.zip(parsed_due).is_some_and(|(start, due)| start > due) {
        return Err(AppError::Invalid("start date must not be after due date".to_owned()));
    }
    Ok(())
}

fn parse_date(value: &str) -> AppResult<NaiveDate> {
    if value.len() != 10 || value.as_bytes().get(4) != Some(&b'-') || value.as_bytes().get(7) != Some(&b'-') {
        return Err(AppError::Invalid(format!("invalid date {value}")));
    }
    NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| AppError::Invalid(format!("invalid date {value}")))
}
