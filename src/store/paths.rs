//! Database path resolution.

use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};

pub fn database_path(cli_path: Option<&Path>) -> AppResult<PathBuf> {
    if let Some(path) = cli_path {
        return Ok(path.to_owned());
    }
    if let Some(path) = std::env::var_os("RS_TICKETS_DB") {
        return Ok(PathBuf::from(path));
    }
    let home = std::env::var_os("HOME").ok_or(AppError::HomeMissing)?;
    Ok(PathBuf::from(home).join(".local/share/rs-tickets/tickets.db"))
}
