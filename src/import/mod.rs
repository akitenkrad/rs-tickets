//! External issue-file parsing and the format-independent import model.

pub mod json;
pub mod record;

use std::io::Read as _;
use std::path::Path;

use crate::error::{AppError, AppResult};

use record::ParsedFile;
pub use record::{CommandDefaults, ImportFileReport};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Json,
    Jsonl,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Jsonl => "jsonl",
        }
    }
}

pub fn select_format(path: &Path, requested: Option<&str>) -> AppResult<Format> {
    if let Some(requested) = requested {
        return match requested.to_ascii_lowercase().as_str() {
            "json" => Ok(Format::Json),
            "jsonl" => Ok(Format::Jsonl),
            other => Err(AppError::Invalid(format!(
                "unsupported import format {other}; supported formats: json, jsonl"
            ))),
        };
    }
    if path == Path::new("-") {
        return Err(AppError::Invalid(
            "--format is required when reading import data from standard input".to_owned(),
        ));
    }
    match path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase) {
        Some(extension) if extension == "json" => Ok(Format::Json),
        Some(extension) if extension == "jsonl" => Ok(Format::Jsonl),
        _ => Err(AppError::Invalid(
            "cannot determine import format from the file extension; pass --format json or --format jsonl".to_owned(),
        )),
    }
}

pub fn read(path: &Path, format: Format) -> AppResult<ParsedFile> {
    let mut text = String::new();
    if path == Path::new("-") {
        std::io::stdin().read_to_string(&mut text)?;
    } else {
        text = std::fs::read_to_string(path)?;
    }
    json::parse(&text, format)
}
