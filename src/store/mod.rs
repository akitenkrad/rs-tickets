//! SQLite connection setup and schema migration.

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::backup::NO_PROGRESS;
use rusqlite::{Connection, MAIN_DB, OptionalExtension as _};

use crate::error::{AppError, AppResult};

mod genesis;
pub mod git_sync;
mod import_file;
mod inbox;
pub mod issues;
pub mod ledger;
pub mod migrate;
pub mod operations;
mod oplog;
pub mod paths;
pub(crate) mod points;
pub mod projects;
pub mod query;
pub mod recur;
pub mod rekey;
pub mod selection;
pub mod sprint_groups;
pub mod sprints;
mod sync_applier;
mod sync_canonical;
pub mod sync_compare;
mod sync_metadata;
pub mod views;

pub use sync_applier::SqliteApplier;
pub use sync_canonical::sqlite_canonical_json;
pub use sync_metadata::ensure_sync_metadata;

pub struct Store {
    path: PathBuf,
    connection: Connection,
    sink: Box<dyn crate::sync::OpSink>,
    ledger: Option<PathBuf>,
    /// The groups a ledger's sink appended, for the local git commit after the command.
    ledger_writes: Option<std::sync::Arc<std::sync::Mutex<Vec<crate::sync::LedgerWrite>>>>,
    /// Groups of other processes or replicas that opening the ledger applied.
    caught_up: usize,
    /// The ledger's registered name and the default ledger, as the command chose them.
    names: LedgerNames,
    /// Start dates that transitions left alone since the last [`Store::take_skipped_start_dates`].
    skipped_start_dates: Vec<issues::SkippedStartDate>,
    point_notices: Vec<points::PointNotice>,
}

/// The name a ledger is registered under in `stores.toml` and the default ledger there (05 §9),
/// as known to whoever opened the store. A single file has no name; its default is unknown (none).
/// They go into the snapshot (`store`, `default_store`) and decide which notes a bare key in a
/// note's frontmatter belongs to (§9.5).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LedgerNames {
    pub store: Option<String>,
    pub default_store: Option<String>,
}

impl LedgerNames {
    pub fn new(store: Option<String>, default_store: Option<String>) -> Self {
        Self { store, default_store }
    }

    /// Whether a key without a ledger name (`TASK-12`) means an issue of this store: it does in the
    /// default ledger, and in a single file when no default is known.
    pub fn takes_bare_keys(&self) -> bool {
        self.store == self.default_store
    }
}

/// Opens a database file, migrating it to the current schema (with a pre-migration backup in
/// `backups/` next to it).
///
/// A database another process holds past the busy timeout (several commands started at once on a
/// slow disk, one of them migrating) is opened again after a pause, for up to `OPEN_RETRY_FOR` in all.
pub(crate) fn open_connection(path: &Path) -> AppResult<Connection> {
    let needs_pre_migrate_backup = path.metadata().is_ok_and(|metadata| metadata.len() > 0);
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let deadline = std::time::Instant::now() + OPEN_RETRY_FOR;
    let mut pause = Duration::from_millis(50);
    loop {
        match open_connection_once(path, needs_pre_migrate_backup) {
            Err(error) if is_busy(&error) && std::time::Instant::now() + pause < deadline => {
                std::thread::sleep(pause);
                pause = (pause * 2).min(Duration::from_secs(1));
            }
            result => return result,
        }
    }
}

/// How long `open_connection` keeps trying a database that stays locked.
const OPEN_RETRY_FOR: Duration = Duration::from_secs(60);

/// Whether an error is SQLite's "database is locked" (`SQLITE_BUSY` and its extended codes).
fn is_busy(error: &AppError) -> bool {
    matches!(
        error,
        AppError::Database(rusqlite::Error::SqliteFailure(failure, _))
            if failure.code == rusqlite::ErrorCode::DatabaseBusy
    )
}

fn open_connection_once(path: &Path, needs_pre_migrate_backup: bool) -> AppResult<Connection> {
    let mut connection = Connection::open(path)?;
    connection.busy_timeout(Duration::from_millis(5_000))?;
    connection.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
    let current: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if needs_pre_migrate_backup && current < migrate::SCHEMA_VERSION {
        let directory = path.parent().unwrap_or_else(|| Path::new(".")).join("backups");
        std::fs::create_dir_all(&directory)?;
        let stamp = crate::clock::now()?.strftime("%Y%m%dT%H%M%S%.3fZ").to_string().replace('.', "");
        connection.backup(MAIN_DB, directory.join(format!("pre-migrate-v{}-{stamp}.db", current + 1)), NO_PROGRESS)?;
    }
    migrate::migrate(&mut connection)?;
    Ok(connection)
}

impl Store {
    /// Opens a database. A database at `<ledger>/local/tickets.db` is opened as the ledger's
    /// (05 §3.1): its writes go to `ops/<replica>/`, and it first applies what the ledger's log has
    /// that it does not. Any other path is a single file that does not sync; `RS_TICKETS_OPLOG`
    /// then names a test log for it.
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(root) = ledger::root_of_database(path) {
            let (connection, sink, caught_up) = ledger::open_database(path, &root)?;
            let ledger_writes = Some(sink.written());
            return Ok(Self {
                path: path.to_owned(),
                connection,
                sink: Box::new(sink),
                ledger: Some(root),
                ledger_writes,
                caught_up,
                names: LedgerNames::default(),
                skipped_start_dates: Vec::new(),
                point_notices: Vec::new(),
            });
        }
        let mut connection = open_connection(path)?;
        let mut sink: Box<dyn crate::sync::OpSink> = match std::env::var_os("RS_TICKETS_OPLOG") {
            Some(log) => {
                let log = PathBuf::from(log);
                check_log_owner(&connection, &log)?;
                Box::new(crate::sync::FileSink::open(&log)?)
            }
            None => Box::new(crate::sync::NoopSink),
        };
        oplog::roll_forward(&mut connection, sink.as_mut())?;
        Ok(Self {
            path: path.to_owned(),
            connection,
            sink,
            ledger: None,
            ledger_writes: None,
            caught_up: 0,
            names: LedgerNames::default(),
            skipped_start_dates: Vec::new(),
            point_notices: Vec::new(),
        })
    }

    /// Takes the groups written to the ledger's log since the last call (empty outside a ledger).
    pub fn take_ledger_writes(&mut self) -> Vec<crate::sync::LedgerWrite> {
        self.ledger_writes
            .as_ref()
            .and_then(|written| written.lock().ok().map(|mut written| std::mem::take(&mut *written)))
            .unwrap_or_default()
    }

    /// Takes the issues whose start date a committed transition would have set to today, but did not
    /// because today is after their due date.
    pub fn take_skipped_start_dates(&mut self) -> Vec<issues::SkippedStartDate> {
        std::mem::take(&mut self.skipped_start_dates)
    }

    /// Number of groups that opening the ledger applied (written by other replicas, or by this
    /// one without being committed to the database).
    pub fn caught_up_groups(&self) -> usize {
        self.caught_up
    }

    /// Applies the groups the ledger's log has gained since the database was opened (after a git
    /// merge). Returns how many were applied; 0 outside a ledger.
    pub fn catch_up_ledger(&mut self) -> AppResult<usize> {
        match &self.ledger {
            Some(root) => ledger::catch_up_root(&mut self.connection, root),
            None => Ok(0),
        }
    }

    /// Records the ledger's registered name and the default ledger (see [`LedgerNames`]).
    pub fn set_names(&mut self, names: LedgerNames) {
        self.names = names;
    }

    pub fn names(&self) -> &LedgerNames {
        &self.names
    }

    /// The ledger directory, when the database belongs to one.
    pub fn ledger_root(&self) -> Option<&Path> {
        self.ledger.as_deref()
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

/// A test log (`RS_TICKETS_OPLOG`) must be this database's own: its first group must have been
/// written by this database's replica. Otherwise the log of another database would be rolled
/// forward into this one (found in R3). A database without an identity yet may only take the log
/// of its own first write, which crashed before its commit: it has applied nothing.
fn check_log_owner(connection: &Connection, log: &Path) -> AppResult<()> {
    let Some(first) = crate::sync::first_replica(log)? else {
        return Ok(());
    };
    let own: Option<String> = connection
        .query_row("SELECT replica_id FROM local_replica WHERE id=1", [], |row| row.get(0))
        .optional()?;
    let accepted = match own {
        Some(own) => own == first.to_string(),
        None => {
            let applied: i64 = connection.query_row("SELECT COUNT(*) FROM applied_ops", [], |row| row.get(0))?;
            let groups = crate::sync::read_log(log)?.len();
            applied == 0 && groups <= 1
        }
    };
    if accepted {
        Ok(())
    } else {
        Err(AppError::Invalid(format!(
            "operation log {} was written by replica {first}, not by this database; it was not applied",
            log.display()
        )))
    }
}
