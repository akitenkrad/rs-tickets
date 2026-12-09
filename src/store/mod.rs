//! SQLite connection setup and schema migration.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, DatabaseName};

use crate::error::AppResult;

pub mod issues;
pub mod migrate;
pub mod operations;
mod oplog;
pub mod paths;
pub mod projects;
pub mod query;
pub mod recur;
pub mod sprints;
mod sync_applier;
mod sync_canonical;
mod sync_metadata;
pub mod views;

pub use sync_applier::SqliteApplier;
pub use sync_canonical::sqlite_canonical_json;
pub use sync_metadata::ensure_sync_metadata;

pub struct Store {
    path: PathBuf,
    connection: Connection,
    sink: Box<dyn crate::sync::OpSink>,
}

impl Store {
    pub fn open(path: &Path) -> AppResult<Self> {
        let needs_pre_migrate_backup = path.metadata().is_ok_and(|metadata| metadata.len() > 0);
        if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_millis(5_000))?;
        connection.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
        let current: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if needs_pre_migrate_backup && current < migrate::SCHEMA_VERSION {
            let directory = path.parent().unwrap_or_else(|| Path::new(".")).join("backups");
            std::fs::create_dir_all(&directory)?;
            let stamp = crate::clock::now()?.format("%Y%m%dT%H%M%S%.3fZ").to_string().replace('.', "");
            connection.backup(
                DatabaseName::Main,
                directory.join(format!("pre-migrate-v{}-{stamp}.db", current + 1)),
                None,
            )?;
        }
        migrate::migrate(&mut connection)?;
        let mut sink: Box<dyn crate::sync::OpSink> = match std::env::var_os("RS_TICKETS_OPLOG") {
            Some(path) => Box::new(crate::sync::FileSink::open(Path::new(&path))?),
            None => Box::new(crate::sync::NoopSink),
        };
        oplog::roll_forward(&mut connection, sink.as_mut())?;
        Ok(Self {
            path: path.to_owned(),
            connection,
            sink,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn connection(&self) -> &Connection {
        &self.connection
    }

    pub(crate) fn connection_mut(&mut self) -> &mut Connection {
        &mut self.connection
    }

    /// Returns a monotonic database revision used to detect writes from another process.
    pub fn revision(&self) -> AppResult<i64> {
        Ok(self.connection.query_row(
            "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'events'), 0)
                  + COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'operations'), 0)",
            [],
            |row| row.get(0),
        )?)
    }
}
