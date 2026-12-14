//! External issue-file parsing and the format-independent import model.

pub mod csv;
pub mod formats;
pub mod json;
pub mod record;
pub mod toml;
pub mod yaml;

use std::io::Read as _;
use std::path::Path;

use crate::error::{AppError, AppResult};

use record::ParsedFile;
pub use record::{CommandDefaults, ImportFileReport, ImportInboxReport};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Csv,
    Json,
    Jsonl,
    Toml,
    Yaml,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
            Self::Jsonl => "jsonl",
            Self::Toml => "toml",
            Self::Yaml => "yaml",
        }
    }
}

pub fn select_format(path: &Path, requested: Option<&str>) -> AppResult<Format> {
    if let Some(requested) = requested {
        return match requested.to_ascii_lowercase().as_str() {
            "csv" => Ok(Format::Csv),
            "json" => Ok(Format::Json),
            "jsonl" => Ok(Format::Jsonl),
            "toml" => Ok(Format::Toml),
            "yaml" | "yml" => Ok(Format::Yaml),
            other => Err(AppError::Invalid(format!(
                "unsupported import format {other}; supported formats: csv, json, jsonl, toml, yaml"
            ))),
        };
    }
    if path == Path::new("-") {
        return Err(AppError::Invalid(
            "--format is required when reading import data from standard input".to_owned(),
        ));
    }
    match path.extension().and_then(|extension| extension.to_str()).map(str::to_ascii_lowercase) {
        Some(extension) if extension == "csv" => Ok(Format::Csv),
        Some(extension) if extension == "json" => Ok(Format::Json),
        Some(extension) if extension == "jsonl" => Ok(Format::Jsonl),
        Some(extension) if extension == "toml" => Ok(Format::Toml),
        Some(extension) if extension == "yaml" || extension == "yml" => Ok(Format::Yaml),
        _ => Err(AppError::Invalid(
            "cannot determine import format from the file extension; pass --format csv, json, jsonl, toml, or yaml".to_owned(),
        )),
    }
}

pub fn read(path: &Path, format: Format) -> AppResult<ParsedFile> {
    let mut bytes = Vec::new();
    if path == Path::new("-") {
        std::io::stdin().read_to_end(&mut bytes)?;
    } else {
        bytes = std::fs::read(path)?;
    }
    read_bytes(&bytes, format)
}

/// Parses bytes already obtained from a trusted source such as a git blob.
pub fn read_bytes(bytes: &[u8], format: Format) -> AppResult<ParsedFile> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text.strip_prefix('\u{feff}').unwrap_or(text),
        Err(error) => {
            return Ok(ParsedFile {
                problems: vec![record::ImportProblem {
                    position: record::Position::Named("input".to_owned()),
                    field: String::new(),
                    message: format!("input is not valid UTF-8: {error}"),
                }],
                ..ParsedFile::default()
            });
        }
    };
    match format {
        Format::Csv => csv::parse(text),
        Format::Json | Format::Jsonl => json::parse(text, format),
        Format::Toml => toml::parse(text),
        Format::Yaml => yaml::parse(text),
    }
}
