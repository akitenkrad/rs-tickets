//! Which ledger a command opens (05 §9.2), and why.
//!
//! The first stage that names something decides. What is given on the command line always comes
//! before the environment:
//!
//! 1. `--db <path>` (a single file that does not sync)
//! 2. `--store <name>`
//! 3. a key with a ledger name (`work:TASK-12`, §9.3)
//! 4. `RS_TICKETS_DB` (a single file)
//! 5. `RS_TICKETS_STORE`
//! 6. `store = "<name>"` in the first `.rs-tickets.toml` found from the working directory upwards
//! 7. `default` in `stores.toml`
//! 8. the single file `<data directory>/tickets.db` (until the data is moved into a ledger)
//!
//! `--db` with `--store` or with a key with a ledger name is an error, and so is `--store` naming
//! another ledger than a key. A name that `stores.toml` does not know stops the command (exit
//! code 1) with a hint to `store clone` it.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{AppError, AppResult};

use super::ledger;

pub const PROJECT_FILE: &str = ".rs-tickets.toml";
pub const STORE_VARIABLE: &str = "RS_TICKETS_STORE";
pub const DB_VARIABLE: &str = "RS_TICKETS_DB";

/// The stage that chose the ledger.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// `--db <path>`.
    DbFlag,
    /// `--store <name>`.
    StoreFlag,
    /// A key with a ledger name (`work:TASK-12`).
    Key,
    /// `RS_TICKETS_DB`.
    DbEnv,
    /// `RS_TICKETS_STORE`.
    StoreEnv,
    /// `.rs-tickets.toml`.
    ProjectFile,
    /// `default` in `stores.toml`.
    Default,
    /// Nothing named a ledger: the single file in the data directory.
    SingleFile,
}

/// The database a command opens and how it was chosen (`store which --json`).
#[derive(Clone, Debug, Serialize)]
pub struct Selection {
    pub schema: &'static str,
    /// The ledger's name, when a ledger was named.
    pub store: Option<String>,
    pub database: PathBuf,
    pub source: Source,
    /// The file that named the ledger (`.rs-tickets.toml` or `stores.toml`).
    pub file: Option<PathBuf>,
    /// The environment variable that named the ledger or the file.
    pub variable: Option<&'static str>,
}

impl Selection {
    fn new(store: Option<String>, database: PathBuf, source: Source, file: Option<PathBuf>, variable: Option<&'static str>) -> Self {
        Self {
            schema: "rs-tickets.store-which/v1",
            store,
            database,
            source,
            file,
            variable,
        }
    }
}

/// Chooses the database of a command run in the current working directory.
pub fn select(db: Option<&Path>, store: Option<&str>, key_store: Option<&str>) -> AppResult<Selection> {
    let cwd = std::env::current_dir().ok();
    select_in(db, store, key_store, cwd.as_deref())
}

/// [`select`] with the working directory given (`None`: no `.rs-tickets.toml` is looked for).
pub fn select_in(db: Option<&Path>, store: Option<&str>, key_store: Option<&str>, cwd: Option<&Path>) -> AppResult<Selection> {
    if let Some(path) = db {
        if store.is_some() {
            return Err(AppError::Invalid(
                "--db and --store cannot be used together: --db names a single file that does not sync".to_owned(),
            ));
        }
        if let Some(name) = key_store {
            return Err(AppError::Invalid(format!(
                "a key with a ledger name ({name}:…) cannot be used with --db: --db names a single file that does not sync"
            )));
        }
        return Ok(Selection::new(None, path.to_owned(), Source::DbFlag, None, None));
    }
    if let Some(name) = store {
        if let Some(key) = key_store
            && key != name
        {
            return Err(AppError::Invalid(format!(
                "--store {name} and a key of ledger {key} ({key}:…) name different ledgers"
            )));
        }
        return named(name, Source::StoreFlag, None, None);
    }
    if let Some(name) = key_store {
        return named(name, Source::Key, None, None);
    }
    if let Some(path) = std::env::var_os(DB_VARIABLE) {
        return Ok(Selection::new(None, PathBuf::from(path), Source::DbEnv, None, Some(DB_VARIABLE)));
    }
    if let Some(name) = std::env::var_os(STORE_VARIABLE).filter(|value| !value.is_empty()) {
        let name = name
            .into_string()
            .map_err(|_| AppError::Invalid(format!("{STORE_VARIABLE} is not valid UTF-8")))?;
        return named(&name, Source::StoreEnv, None, Some(STORE_VARIABLE));
    }
    if let Some(cwd) = cwd
        && let Some((file, name)) = find_project_file(cwd)?
    {
        return named(&name, Source::ProjectFile, Some(file), None);
    }
    let stores = ledger::read_registry()?;
    if let Some(name) = stores.default {
        return named(&name, Source::Default, Some(stores.file), None);
    }
    Ok(Selection::new(None, super::paths::database_path(None)?, Source::SingleFile, None, None))
}

/// The ledger registered as `name`, or exit code 1 with a hint to clone it.
fn named(name: &str, source: Source, file: Option<PathBuf>, variable: Option<&'static str>) -> AppResult<Selection> {
    let named_by = describe(source, file.as_deref(), variable);
    ledger::validate_name(name).map_err(|_| AppError::Invalid(format!("invalid ledger name {name} ({named_by}): use [a-z][a-z0-9-]*")))?;
    let stores = ledger::read_registry()?;
    let Some(entry) = stores.stores.iter().find(|entry| entry.name == name) else {
        return Err(AppError::Invalid(format!(
            "ledger {name} ({named_by}) is not registered in {}; get it with `rs-tickets store clone {name} <URL>`",
            stores.file.display()
        )));
    };
    Ok(Selection::new(
        Some(name.to_owned()),
        ledger::database_of(&entry.path),
        source,
        file,
        variable,
    ))
}

/// How a stage is described in messages: `--store`, `RS_TICKETS_STORE`, the file's path, …
pub fn describe(source: Source, file: Option<&Path>, variable: Option<&str>) -> String {
    match source {
        Source::DbFlag => "--db".to_owned(),
        Source::StoreFlag => "--store".to_owned(),
        Source::Key => "a key with a ledger name".to_owned(),
        Source::DbEnv => variable.unwrap_or(DB_VARIABLE).to_owned(),
        Source::StoreEnv => variable.unwrap_or(STORE_VARIABLE).to_owned(),
        Source::ProjectFile | Source::Default => file.map_or_else(|| PROJECT_FILE.to_owned(), |file| file.display().to_string()),
        Source::SingleFile => "no ledger named".to_owned(),
    }
}

/// The first `.rs-tickets.toml` from `cwd` upwards (to the root of the file system, a drive's
/// root on Windows) and the ledger name it holds. A file that is not valid TOML or holds no valid
/// `store` name is an error naming the file.
pub fn find_project_file(cwd: &Path) -> AppResult<Option<(PathBuf, String)>> {
    for directory in cwd.ancestors() {
        let file = directory.join(PROJECT_FILE);
        if !file.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&file)?;
        let broken = |reason: String| AppError::Invalid(format!("{} is broken: {reason}; write store = \"<name>\"", file.display()));
        let document = text
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| broken(format!("not valid TOML ({})", error.to_string().trim())))?;
        let name = document
            .get("store")
            .ok_or_else(|| broken("no store".to_owned()))?
            .as_str()
            .ok_or_else(|| broken("store is not a string".to_owned()))?
            .to_owned();
        ledger::validate_name(&name).map_err(|_| broken(format!("invalid ledger name {name} (use [a-z][a-z0-9-]*)")))?;
        return Ok(Some((file, name)));
    }
    Ok(None)
}

/// Splits `work:TASK-12` into the ledger name and the key. Keys never hold `:`, so the first one
/// separates them; a key without one has no ledger name.
pub fn split_key(key: &str) -> AppResult<(Option<&str>, &str)> {
    match key.split_once(':') {
        None => Ok((None, key)),
        Some((name, rest)) => {
            ledger::validate_name(name).map_err(|_| AppError::Invalid(format!("invalid ledger name {name} in key {key}: use [a-z][a-z0-9-]*")))?;
            if rest.is_empty() {
                return Err(AppError::Invalid(format!("key {key} has a ledger name but no key")));
            }
            Ok((Some(name), rest))
        }
    }
}
