//! The environment of the ledger and sync tests: every variable through which rs-tickets (or a git
//! it starts) could reach the user's own data or configuration points at a temporary directory.
//!
//! rs-tickets finds its data directory through `HOME` (`$HOME/.local/share/rs-tickets`) or, on
//! Windows, `APPDATA` (`%APPDATA%\rs-tickets`) (`src/store/paths.rs`); `stores.toml` paths starting
//! with `~/` expand `HOME` (`src/store/ledger.rs`); Obsidian lookups read `HOME` or `USERPROFILE`
//! (`src/obsidian.rs`). `RS_TICKETS_DB`, `RS_TICKETS_OPLOG` and `RS_TICKETS_STORE` would point a
//! command elsewhere, and `XDG_DATA_HOME` is removed in case a later version reads it. git reads an
//! empty global configuration and no system configuration, and never a repository named by
//! `GIT_DIR` and friends.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The data directory rs-tickets resolves for `home` (as `src/store/paths.rs` does).
pub fn data_dir(home: &Path) -> PathBuf {
    if cfg!(windows) {
        home.join("rs-tickets")
    } else {
        home.join(".local").join("share").join("rs-tickets")
    }
}

/// The empty git configuration used in place of the user's (`<home>/test-gitconfig`).
pub fn git_config(home: &Path) -> PathBuf {
    let path = home.join("test-gitconfig");
    if !path.exists() {
        fs::create_dir_all(home).unwrap();
        fs::write(&path, "").unwrap();
    }
    path
}

/// Points `command` (rs-tickets or git) at `home` and away from the user's data and settings.
/// Background syncs are off; a test that wants them removes `RS_TICKETS_NO_AUTO_SYNC`.
pub fn isolate(command: &mut Command, home: &Path) {
    command
        .env("HOME", home)
        .env("APPDATA", home)
        .env("USERPROFILE", home)
        .env("RS_TICKETS_NO_AUTO_SYNC", "1")
        .env_remove("RS_TICKETS_DB")
        .env_remove("RS_TICKETS_OPLOG")
        .env_remove("RS_TICKETS_STORE")
        .env_remove("XDG_DATA_HOME");
    isolate_git(command, &git_config(home));
}

/// The git part of [`isolate`], with a given empty configuration file.
pub fn isolate_git(command: &mut Command, config: &Path) {
    command
        .env("GIT_CONFIG_GLOBAL", config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
}
