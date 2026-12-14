//! Online backup, mirror copying, and retention.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::MAIN_DB;
use rusqlite::backup::NO_PROGRESS;
use serde::Serialize;

use crate::archive;
use crate::clock;
use crate::config;
use crate::error::{AppError, AppResult};
use crate::file;
use crate::store::{Store, paths};

#[derive(Debug, Serialize)]
pub struct BackupReport {
    pub schema: &'static str,
    pub directory: String,
    pub database: String,
    pub export: String,
    pub skipped_mirrors: Vec<String>,
}

pub fn run(store: &Store, requested: Option<&Path>) -> AppResult<BackupReport> {
    let directory = match requested {
        Some(path) => path.to_owned(),
        // A ledger keeps its backups beside its database (`<ledger>/local/backups/`): the file
        // names carry no ledger name, so two ledgers sharing the data directory's `backups/`
        // would overwrite each other's backups of the same day.
        None => match store.ledger_root() {
            Some(_) => store.path().parent().unwrap_or_else(|| Path::new(".")).join("backups"),
            None => paths::default_data_dir()?.join("backups"),
        },
    };
    fs::create_dir_all(&directory)?;
    let date = clock::now()?.with_timezone(&chrono::Local).date_naive();
    let stamp = date.format("%Y%m%d").to_string();
    let database_name = format!("tickets-{stamp}.db");
    let export_name = format!("jsonl-{stamp}");
    write_one(store, &directory, &database_name, &export_name)?;
    prune(&directory)?;

    let mut skipped = Vec::new();
    for mirror in config::load(store.path())?.backup.mirrors {
        let path = PathBuf::from(&mirror);
        let parent_exists = path.parent().is_some_and(Path::exists);
        if !parent_exists {
            skipped.push(mirror);
            continue;
        }
        fs::create_dir_all(&path).map_err(|error| AppError::Internal(format!("backup mirror {}: {error}", path.display())))?;
        copy_one(&directory, &path, &database_name, &export_name)
            .map_err(|error| AppError::Internal(format!("backup mirror {}: {error}", path.display())))?;
        prune(&path).map_err(|error| AppError::Internal(format!("backup mirror {}: {error}", path.display())))?;
    }
    Ok(BackupReport {
        schema: "rs-tickets.backup/v1",
        directory: directory.display().to_string(),
        database: database_name,
        export: export_name,
        skipped_mirrors: skipped,
    })
}

fn write_one(store: &Store, directory: &Path, database_name: &str, export_name: &str) -> AppResult<()> {
    store.connection().backup(MAIN_DB, directory.join(database_name), NO_PROGRESS)?;
    archive::export(store, &directory.join(export_name))?;
    Ok(())
}

/// Copies the finished local backup to a mirror as plain files. Mirrors are often network shares (SMB),
/// where SQLite's page-by-page online backup is impractically slow and its locking is unreliable, so the
/// database is never opened there. Each item is written under a dot-prefixed temporary name and renamed,
/// so an interrupted copy never leaves a file that `prune` or a restore would take for a backup.
fn copy_one(source: &Path, mirror: &Path, database_name: &str, export_name: &str) -> AppResult<()> {
    let partial = mirror.join(format!(".{database_name}.partial"));
    copy_file(&source.join(database_name), &partial)?;
    file::replace(&partial, &mirror.join(database_name))?;

    let partial = mirror.join(format!(".{export_name}.partial"));
    if partial.exists() {
        fs::remove_dir_all(&partial)?;
    }
    copy_dir(&source.join(export_name), &partial)?;
    let target = mirror.join(export_name);
    if target.exists() {
        fs::remove_dir_all(&target)?;
    }
    file::replace(&partial, &target)?;
    Ok(())
}

/// Copies the bytes only. `fs::copy` on macOS also copies permissions and extended attributes
/// (fcopyfile), which SMB shares refuse with EACCES.
fn copy_file(source: &Path, target: &Path) -> AppResult<()> {
    let mut reader = fs::File::open(source)?;
    let mut writer = fs::File::create(target)?;
    std::io::copy(&mut reader, &mut writer)?;
    writer.sync_all()?;
    Ok(())
}

fn copy_dir(source: &Path, target: &Path) -> AppResult<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let destination = target.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &destination)?;
        } else {
            copy_file(&entry.path(), &destination)?;
        }
    }
    Ok(())
}

fn prune(directory: &Path) -> AppResult<()> {
    let mut dates: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(date) = owned_date(&name, entry.file_type()?.is_dir()) {
            dates.entry(date).or_default().push(entry.path());
        }
    }
    let all = dates.keys().cloned().collect::<Vec<_>>();
    let mut keep = all.iter().rev().take(14).cloned().collect::<BTreeSet<_>>();
    let mut months = BTreeMap::<String, String>::new();
    for date in &all {
        months.entry(date[..6].to_owned()).or_insert_with(|| date.clone());
    }
    for (_, date) in months.into_iter().rev().take(12) {
        keep.insert(date);
    }
    for (date, paths) in dates {
        if keep.contains(&date) {
            continue;
        }
        for path in paths {
            if path.is_dir() {
                fs::remove_dir_all(path)?;
            } else {
                fs::remove_file(path)?;
            }
        }
    }
    Ok(())
}

fn owned_date(name: &str, directory: bool) -> Option<String> {
    let date = if directory {
        name.strip_prefix("jsonl-")?
    } else {
        name.strip_prefix("tickets-")?.strip_suffix(".db")?
    };
    if date.len() != 8 || !date.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    chrono::NaiveDate::parse_from_str(date, "%Y%m%d").ok()?;
    Some(date.to_owned())
}
