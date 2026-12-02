//! Read-only configuration loaded beside the selected database.

use std::path::Path;

use serde::Deserialize;

use crate::error::{AppError, AppResult};

#[derive(Debug, Default, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub backup: BackupConfig,
}

#[derive(Debug, Default, Deserialize)]
pub struct BackupConfig {
    #[serde(default)]
    pub mirrors: Vec<String>,
}

pub fn load(database: &Path) -> AppResult<Config> {
    let path = database.parent().unwrap_or_else(|| Path::new(".")).join("config.toml");
    if !path.exists() {
        return Ok(Config::default());
    }
    let text = std::fs::read_to_string(&path)?;
    toml::from_str(&text).map_err(|error| AppError::Invalid(format!("invalid {}: {error}", path.display())))
}
