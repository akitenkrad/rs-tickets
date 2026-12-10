//! Database path resolution.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};

pub fn database_path(cli_path: Option<&Path>) -> AppResult<PathBuf> {
    if let Some(path) = cli_path {
        return Ok(path.to_owned());
    }
    if let Some(path) = std::env::var_os("RS_TICKETS_DB") {
        return Ok(PathBuf::from(path));
    }
    Ok(default_data_dir()?.join("tickets.db"))
}

/// The database a command opens (05 §9.2): see [`super::selection::select`], which also says how
/// it was chosen.
pub fn resolve_database(cli_path: Option<&Path>, store: Option<&str>) -> AppResult<PathBuf> {
    Ok(super::selection::select(cli_path, store, None)?.database)
}

pub fn default_data_dir() -> AppResult<PathBuf> {
    let home = std::env::var_os("HOME");
    let appdata = std::env::var_os("APPDATA");
    resolve_default_data_dir(home.as_deref(), appdata.as_deref(), cfg!(target_os = "windows")).map_err(AppError::DataDirectoryMissing)
}

pub fn resolve_default_data_dir(home: Option<&OsStr>, appdata: Option<&OsStr>, windows: bool) -> Result<PathBuf, &'static str> {
    if windows {
        appdata.map(PathBuf::from).map(|path| path.join("rs-tickets")).ok_or("APPDATA")
    } else {
        home.map(PathBuf::from).map(|path| path.join(".local/share/rs-tickets")).ok_or("HOME")
    }
}
