//! Application errors, stable error codes, and process exit statuses.

use serde_json::json;
use thiserror::Error;

use crate::i18n::{self, Lang};
use crate::import::record::ImportProblem;

pub type AppResult<T> = Result<T, AppError>;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("{}", i18n::sync_tracked_local(Lang::En, entry))]
    TrackedLedgerLocal { entry: String },
    #[error("not found: {0}")]
    NotFound(String),
    #[error("missing required fields: {0:?}")]
    MissingFields(Vec<String>),
    #[error("invalid hierarchy: {0}")]
    Hierarchy(String),
    #[error("workflow rejected the operation: {0}")]
    Workflow(String),
    #[error("query error at character {position}: {reason}; found {found:?}, expected {expected}")]
    Query {
        position: usize,
        found: String,
        expected: String,
        reason: String,
    },
    #[error("version conflict for {key}: expected {expected}, found {actual}")]
    Conflict { key: String, expected: i64, actual: i64 },
    #[error("internal error: {0}")]
    Internal(String),
    #[error("required environment variable {0} is not set")]
    DataDirectoryMissing(&'static str),
    #[error("invalid RS_TICKETS_NOW: {0}")]
    InvalidNow(String),
    #[error("database schema version {found} is newer than supported version {supported}")]
    NewerSchema { found: i64, supported: i64 },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("operation completed with reportable differences")]
    Report(serde_json::Value),
    #[error("operation completed with reportable differences")]
    HumanReport { report: serde_json::Value, human: String },
    #[error("invalid import data")]
    ImportProblems(Vec<ImportProblem>),
}

impl AppError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid(_)
            | Self::TrackedLedgerLocal { .. }
            | Self::InvalidNow(_)
            | Self::Report(_)
            | Self::HumanReport { .. }
            | Self::ImportProblems(_) => "invalid",
            Self::NotFound(_) => "not_found",
            Self::MissingFields(_) => "missing_fields",
            Self::Hierarchy(_) => "hierarchy",
            Self::Workflow(_) => "workflow",
            Self::Query { .. } => "query",
            Self::Conflict { .. } => "conflict",
            Self::Internal(_) | Self::DataDirectoryMissing(_) | Self::NewerSchema { .. } | Self::Io(_) | Self::Database(_) | Self::Json(_) => {
                "internal"
            }
        }
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Conflict { .. } => 2,
            Self::Internal(_) | Self::DataDirectoryMissing(_) | Self::NewerSchema { .. } | Self::Io(_) | Self::Database(_) | Self::Json(_) => 3,
            Self::Invalid(_)
            | Self::TrackedLedgerLocal { .. }
            | Self::InvalidNow(_)
            | Self::NotFound(_)
            | Self::MissingFields(_)
            | Self::Hierarchy(_)
            | Self::Workflow(_)
            | Self::Query { .. }
            | Self::Report(_)
            | Self::HumanReport { .. }
            | Self::ImportProblems(_) => 1,
        }
    }

    pub fn render(&self, json_output: bool, lang: Lang) -> String {
        if json_output && let Self::Report(report) = self {
            return report.to_string();
        }
        if let Self::HumanReport { report, human } = self {
            return if json_output { report.to_string() } else { human.clone() };
        }
        if !json_output && let Self::ImportProblems(problems) = self {
            return i18n::import_problems(lang, problems);
        }
        let message = self.localized_message(lang);
        if !json_output {
            return message;
        }
        // A struct keeps the documented key order (`schema` first); `json!` would sort the keys.
        #[derive(serde::Serialize)]
        struct ErrorOutput<'a> {
            schema: &'static str,
            code: &'a str,
            message: String,
            details: serde_json::Value,
        }
        serde_json::to_string(&ErrorOutput {
            schema: "rs-tickets.error/v1",
            code: self.code(),
            message,
            details: self.details(),
        })
        // Plain strings and an already-built `Value` cannot fail to serialize.
        .expect("error output serializes")
    }

    fn localized_message(&self, lang: Lang) -> String {
        match self {
            Self::Invalid(detail) => i18n::invalid(lang, detail),
            Self::TrackedLedgerLocal { entry } => i18n::sync_tracked_local(lang, entry),
            Self::NotFound(detail) => i18n::not_found(lang, detail),
            Self::MissingFields(fields) => i18n::missing_fields(lang, fields),
            Self::Hierarchy(detail) => i18n::hierarchy(lang, detail),
            Self::Workflow(detail) => i18n::workflow(lang, detail),
            Self::Query {
                position,
                found,
                expected,
                reason,
            } => i18n::query(lang, *position, found, expected, reason),
            Self::Conflict { key, expected, actual } => i18n::conflict(lang, key, *expected, *actual),
            Self::Internal(detail) => i18n::internal(lang, detail),
            Self::DataDirectoryMissing(variable) => i18n::data_directory_missing(lang, variable),
            Self::InvalidNow(detail) => i18n::invalid_now(lang, detail),
            Self::NewerSchema { found, supported } => i18n::newer_schema(lang, *found, *supported),
            Self::Io(error) => i18n::internal(lang, &format!("I/O: {error}")),
            Self::Database(error) => i18n::internal(lang, &format!("database: {error}")),
            Self::Json(error) => i18n::internal(lang, &format!("JSON: {error}")),
            Self::Report(report) => report.to_string(),
            Self::HumanReport { human, .. } => human.clone(),
            Self::ImportProblems(problems) => i18n::import_invalid(lang, problems.len()),
        }
    }

    fn details(&self) -> serde_json::Value {
        match self {
            Self::MissingFields(fields) => json!({ "fields": fields }),
            Self::Conflict { key, expected, actual } => {
                json!({ "key": key, "expected": expected, "actual": actual })
            }
            Self::Query {
                position, found, expected, ..
            } => json!({ "position": position, "found": found, "expected": expected }),
            Self::ImportProblems(problems) => json!({ "problems": problems }),
            _ => json!({}),
        }
    }
}
