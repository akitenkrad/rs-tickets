//! Ledger directories (05 §3.1・§8・§9.1): `store init`, opening a ledger's database, and
//! `sync verify` / `sync rebuild`.
//!
//! ```text
//! <ledger>/ledger.toml   ledger_id, name, format
//! <ledger>/ops/<replica>/0000-genesis.jsonl, YYYY-MM.jsonl
//! <ledger>/local/tickets.db, backups/
//! ```
//!
//! The replica id of this machine is the database's `local_replica` row (07 §2); there is no
//! `local/replica.toml`. The database records the ledger it belongs to in `sync_meta`, together
//! with how far it has read each log file.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rusqlite::{Connection, OpenFlags, OptionalExtension as _, TransactionBehavior, params};
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::sync::{EntityUid, LedgerSink, MonotonicUlidGenerator, Op, ReplicaId, log_files, read_log_from};

use super::genesis::{self, GENESIS_FILE};
use super::sync_compare::{StateComparison, compare_states};

pub const LEDGER_FILE: &str = "ledger.toml";
pub const STORES_FILE: &str = "stores.toml";
pub const LEDGER_FORMAT: i64 = 1;

/// `ledger.toml`.
#[derive(Clone, Debug, Serialize)]
pub struct LedgerInfo {
    pub ledger_id: String,
    pub name: String,
    pub format: i64,
}

/// The ledger directory of a database at `<ledger>/local/tickets.db`, when there is one.
pub fn root_of_database(database: &Path) -> Option<PathBuf> {
    let local = database.parent()?;
    if local.file_name()? != "local" {
        return None;
    }
    let root = local.parent()?;
    root.join(LEDGER_FILE).is_file().then(|| root.to_owned())
}

pub fn database_of(root: &Path) -> PathBuf {
    root.join("local").join("tickets.db")
}

/// The data directory a ledger belongs to: the one holding `stores/<name>`, else the default one
/// (`HOME` or `APPDATA`). Its `config.toml` holds the settings that do not depend on the ledger
/// (05 §9.6).
pub fn data_dir_of(root: &Path) -> AppResult<PathBuf> {
    if let Some(stores) = root.parent()
        && stores.file_name().is_some_and(|name| name == "stores")
        && let Some(data) = stores.parent()
    {
        return Ok(data.to_owned());
    }
    super::paths::default_data_dir()
}

pub fn read_ledger(root: &Path) -> AppResult<LedgerInfo> {
    let path = root.join(LEDGER_FILE);
    let text = fs::read_to_string(&path)?;
    let document = text
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| AppError::Invalid(format!("{} is not valid TOML: {error}", path.display())))?;
    let ledger_id = document
        .get("ledger_id")
        .and_then(|value| value.as_str())
        .ok_or_else(|| AppError::Invalid(format!("{} has no ledger_id", path.display())))?
        .to_owned();
    let name = document.get("name").and_then(|value| value.as_str()).unwrap_or_default().to_owned();
    let format = document.get("format").and_then(|value| value.as_integer()).unwrap_or(LEDGER_FORMAT);
    if format > LEDGER_FORMAT {
        return Err(AppError::Invalid(format!(
            "ledger {name} uses format {format}, newer than this rs-tickets supports ({LEDGER_FORMAT}); update rs-tickets"
        )));
    }
    Ok(LedgerInfo { ledger_id, name, format })
}

/// Validates a ledger name: `[a-z][a-z0-9-]*` (05 §9.1).
pub fn validate_name(name: &str) -> AppResult<()> {
    let mut bytes = name.bytes();
    let valid = bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if valid {
        Ok(())
    } else {
        Err(AppError::Invalid(format!("invalid ledger name {name}: use [a-z][a-z0-9-]*")))
    }
}

/// `<data directory>/stores.toml`.
pub fn stores_file() -> AppResult<PathBuf> {
    Ok(super::paths::default_data_dir()?.join(STORES_FILE))
}

fn read_stores(path: &Path) -> AppResult<toml_edit::DocumentMut> {
    match fs::read_to_string(path) {
        Ok(text) => text
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| AppError::Invalid(format!("{} is not valid TOML: {error}", path.display()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(toml_edit::DocumentMut::new()),
        Err(error) => Err(error.into()),
    }
}

/// The insertion order from the machine-local registry.
pub(crate) fn registration_order(path: &Path) -> AppResult<Vec<String>> {
    let document = read_stores(path)?;
    Ok(document
        .get("stores")
        .and_then(|item| item.as_table_like())
        .map_or_else(Vec::new, |stores| stores.iter().map(|(name, _)| name.to_owned()).collect()))
}

fn registered_path(document: &toml_edit::DocumentMut, name: &str) -> Option<String> {
    document.get("stores")?.get(name)?.get("path")?.as_str().map(str::to_owned)
}

/// A ledger registered in `stores.toml`.
#[derive(Clone, Debug)]
pub struct RegisteredStore {
    pub name: String,
    pub path: PathBuf,
}

/// `stores.toml`: the registered ledgers (in name order) and the default one.
#[derive(Clone, Debug)]
pub struct Registry {
    pub file: PathBuf,
    pub default: Option<String>,
    pub stores: Vec<RegisteredStore>,
}

/// Reads `stores.toml` (05 §9.1). A missing file is an empty registry.
pub fn read_registry() -> AppResult<Registry> {
    let file = stores_file()?;
    let document = read_stores(&file)?;
    let default = match document.get("default") {
        None => None,
        Some(item) => Some(
            item.as_str()
                .ok_or_else(|| AppError::Invalid(format!("{}: default is not a string", file.display())))?
                .to_owned(),
        ),
    };
    let mut stores = Vec::new();
    if let Some(item) = document.get("stores") {
        let table = item
            .as_table_like()
            .ok_or_else(|| AppError::Invalid(format!("{}: stores is not a table", file.display())))?;
        for (name, entry) in table.iter() {
            let path = entry
                .get("path")
                .and_then(|value| value.as_str())
                .ok_or_else(|| AppError::Invalid(format!("{}: stores.{name} has no path", file.display())))?;
            stores.push(RegisteredStore {
                name: name.to_owned(),
                path: expand_home(path),
            });
        }
    }
    stores.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(Registry { file, default, stores })
}

/// `store default <name>`: makes a registered ledger the default. The file is replaced
/// atomically.
pub fn set_default(name: &str) -> AppResult<Registry> {
    validate_name(name)?;
    let file = stores_file()?;
    let mut document = read_stores(&file)?;
    if registered_path(&document, name).is_none() {
        return Err(AppError::Invalid(format!("ledger {name} is not registered in {}", file.display())));
    }
    document.insert("default", toml_edit::value(name));
    write_atomically(&file, document.to_string().as_bytes())?;
    read_registry()
}

/// `store remove <name>`: removes the registration, and `default` when it named this ledger. The
/// ledger's directory is left where it is. Returns the directory and whether it was the default.
pub fn unregister(name: &str) -> AppResult<(PathBuf, bool)> {
    validate_name(name)?;
    let file = stores_file()?;
    let mut document = read_stores(&file)?;
    let path = registered_path(&document, name).ok_or_else(|| AppError::Invalid(format!("ledger {name} is not registered in {}", file.display())))?;
    if let Some(stores) = document.get_mut("stores").and_then(|item| item.as_table_like_mut()) {
        stores.remove(name);
    }
    let was_default = document.get("default").and_then(|value| value.as_str()) == Some(name);
    if was_default {
        document.remove("default");
    }
    write_atomically(&file, document.to_string().as_bytes())?;
    Ok((expand_home(&path), was_default))
}

fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

fn register_store(file: &Path, name: &str, root: &Path) -> AppResult<()> {
    let mut document = read_stores(file)?;
    if registered_path(&document, name).is_some() {
        return Err(AppError::Invalid(format!("ledger {name} already exists")));
    }
    if document.get("stores").is_none() {
        let mut table = toml_edit::Table::new();
        table.set_implicit(true);
        document.insert("stores", toml_edit::Item::Table(table));
    }
    let stores = document["stores"]
        .as_table_mut()
        .ok_or_else(|| AppError::Invalid(format!("{}: stores is not a table", file.display())))?;
    let mut entry = toml_edit::Table::new();
    entry.insert("path", toml_edit::value(root.display().to_string()));
    stores.insert(name, toml_edit::Item::Table(entry));
    write_atomically(file, document.to_string().as_bytes())
}

pub(super) fn write_atomically(path: &Path, bytes: &[u8]) -> AppResult<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(|error| AppError::Io(error.error))?;
    Ok(())
}

/// Bytes read of each log file, by `<replica>/<file>`.
type Offsets = BTreeMap<String, u64>;

// --- sync_meta -------------------------------------------------------------------------------

/// The ledger a database belongs to and how far it has read each log file (`<replica>/<file>`
/// relative to `ops/`, in bytes up to the end of the last complete group).
#[derive(Clone, Debug, Default)]
struct SyncMeta {
    ledger_id: Option<String>,
    offsets: BTreeMap<String, u64>,
}

fn ensure_sync_meta(connection: &Connection) -> AppResult<()> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_meta (
           id          INTEGER PRIMARY KEY CHECK (id = 1),
           ledger_id   TEXT NOT NULL,
           log_offsets TEXT NOT NULL DEFAULT '{}'
         );",
    )?;
    Ok(())
}

fn read_sync_meta(connection: &Connection) -> AppResult<SyncMeta> {
    let row = connection
        .query_row("SELECT ledger_id,log_offsets FROM sync_meta WHERE id=1", [], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .optional()?;
    Ok(match row {
        Some((ledger_id, offsets)) => SyncMeta {
            ledger_id: Some(ledger_id),
            offsets: serde_json::from_str(&offsets)?,
        },
        None => SyncMeta::default(),
    })
}

fn write_sync_meta(connection: &Connection, ledger_id: &str, offsets: &BTreeMap<String, u64>) -> AppResult<()> {
    connection.execute(
        "INSERT INTO sync_meta(id,ledger_id,log_offsets) VALUES (1,?1,?2)
         ON CONFLICT(id) DO UPDATE SET ledger_id=excluded.ledger_id,log_offsets=excluded.log_offsets",
        params![ledger_id, serde_json::to_string(offsets)?],
    )?;
    Ok(())
}

// --- opening a ledger database ------------------------------------------------------------

/// Opens the database of a ledger: migrates it, checks that it belongs to this ledger, and applies
/// every complete group of every replica's log that it does not have yet (including a group of
/// its own that was logged but not committed).
pub(crate) fn open_database(path: &Path, root: &Path) -> AppResult<(Connection, LedgerSink, usize)> {
    if std::env::var_os("RS_TICKETS_OPLOG").is_some() {
        return Err(AppError::Invalid(format!(
            "RS_TICKETS_OPLOG cannot be used with the ledger at {}: its log is ops/",
            root.display()
        )));
    }
    let info = read_ledger(root)?;
    let existed = path.metadata().is_ok_and(|metadata| metadata.len() > 0);
    let mut connection = super::open_connection(path)?;
    ensure_sync_meta(&connection)?;
    let meta = read_sync_meta(&connection)?;
    match meta.ledger_id.as_deref() {
        Some(id) if id == info.ledger_id => {}
        Some(id) => {
            return Err(AppError::Invalid(format!(
                "database {} belongs to ledger {id}, not to {} ({}); it was not opened",
                path.display(),
                info.name,
                info.ledger_id
            )));
        }
        None if !existed => write_sync_meta(&connection, &info.ledger_id, &BTreeMap::new())?,
        None => {
            return Err(AppError::Invalid(format!(
                "database {} has no ledger id; it was not made for ledger {} and was not opened",
                path.display(),
                info.name
            )));
        }
    }
    let applied = catch_up(&mut connection, root, &info.ledger_id)?;
    Ok((connection, LedgerSink::new(&root.join("ops")), applied))
}

/// Every log file of the ledger as (`<replica>/<file>`, path), replica directories and files in
/// name order.
fn ledger_files(root: &Path) -> AppResult<Vec<(String, PathBuf)>> {
    let ops = root.join("ops");
    let mut directories = match fs::read_dir(&ops) {
        Ok(entries) => entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|path| path.is_dir())
            .collect::<Vec<_>>(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    directories.sort();
    let mut files = Vec::new();
    for directory in directories {
        let replica = directory.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for file in log_files(&directory)? {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            files.push((format!("{replica}/{name}"), file));
        }
    }
    Ok(files)
}

/// Finds the last number of a deleted sprint so a linked deletion can be retried by number.
pub(super) fn deleted_sprint_uid(root: &Path, candidates: &BTreeSet<EntityUid>, number: u64) -> AppResult<Option<EntityUid>> {
    let mut claims = BTreeMap::new();
    for op in read_new_groups(root, &BTreeMap::new())?.0.into_iter().flatten() {
        if candidates.contains(&op.target) {
            let (create, rekey) = claims.entry(op.target).or_insert((None, None));
            match op.action {
                crate::sync::Operation::SprintCreate { seq, .. } if create.is_none_or(|(clock, _)| op.hlc < clock) => {
                    *create = Some((op.hlc, seq));
                }
                crate::sync::Operation::SprintRekey { seq } if rekey.is_none_or(|(clock, _)| op.hlc > clock) => {
                    *rekey = Some((op.hlc, seq));
                }
                _ => {}
            }
        }
    }
    let mut matches = claims
        .into_iter()
        .filter_map(|(uid, (create, rekey))| rekey.or(create).filter(|(_, seq)| *seq == number).map(|_| uid));
    let first = matches.next();
    Ok(first.filter(|_| matches.next().is_none()))
}

/// Reads the groups of every log file after the recorded offsets. Returns the groups in file
/// order and the new offsets.
fn read_new_groups(root: &Path, offsets: &Offsets) -> AppResult<(Vec<Vec<Op>>, Offsets)> {
    let mut groups = Vec::new();
    let mut ends = BTreeMap::new();
    for (name, path) in ledger_files(root)? {
        let len = path.metadata()?.len();
        let start = offsets.get(&name).copied().filter(|offset| *offset <= len).unwrap_or(0);
        let (mut read, end) = read_log_from(&path, start)?;
        groups.append(&mut read);
        ends.insert(name, end);
    }
    Ok((groups, ends))
}

/// [`catch_up`] for an open ledger database.
pub(crate) fn catch_up_root(connection: &mut Connection, root: &Path) -> AppResult<usize> {
    let info = read_ledger(root)?;
    catch_up(connection, root, &info.ledger_id)
}

/// Applies the groups of the log the database does not have yet. Returns how many it applied.
fn catch_up(connection: &mut Connection, root: &Path, ledger_id: &str) -> AppResult<usize> {
    let meta = read_sync_meta(connection)?;
    let (groups, ends) = read_new_groups(root, &meta.offsets)?;
    if groups.is_empty() && ends == meta.offsets {
        return Ok(0);
    }
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut applied = 0;
    for group in &groups {
        // Applied groups (this replica's own writes, or groups another process applied meanwhile)
        // are skipped; the applier also skips every applied operation by itself.
        if !super::oplog::is_applied_group(&transaction, group)? {
            super::sync_applier::apply_group(&transaction, group)?;
            applied += 1;
        }
    }
    let mut offsets = read_sync_meta(&transaction)?.offsets;
    offsets.extend(ends);
    write_sync_meta(&transaction, ledger_id, &offsets)?;
    transaction.commit()?;
    Ok(applied)
}

// --- building a database from the log ----------------------------------------------------

struct Built {
    connection: Connection,
    groups: usize,
    operations: usize,
    offsets: BTreeMap<String, u64>,
}

/// Builds a new database at `path` from every complete group of the ledger's log. `replica`, when
/// given, is set as the database's own identity before the groups are applied.
fn build_from_log(root: &Path, path: &Path, replica: Option<(String, Option<String>)>) -> AppResult<Built> {
    remove_database_files(path)?;
    let mut connection = super::open_connection(path)?;
    ensure_sync_meta(&connection)?;
    let (groups, offsets) = read_new_groups(root, &BTreeMap::new())?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some((replica, last)) = replica {
        transaction.execute(
            "INSERT INTO local_replica(id,replica_id,last_hlc) VALUES (1,?1,?2)",
            params![replica, last],
        )?;
    }
    for group in &groups {
        super::sync_applier::apply_group(&transaction, group)?;
    }
    transaction.commit()?;
    let operations = groups.iter().map(Vec::len).sum();
    Ok(Built {
        connection,
        groups: groups.len(),
        operations,
        offsets,
    })
}

fn remove_database_files(path: &Path) -> AppResult<()> {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        match fs::remove_file(PathBuf::from(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Pending or quarantined operations left after applying a whole log mean that the log does not
/// describe a complete state.
fn unapplied(connection: &Connection) -> AppResult<(i64, i64)> {
    Ok((
        connection.query_row("SELECT COUNT(*) FROM pending_ops", [], |row| row.get(0))?,
        connection.query_row("SELECT COUNT(*) FROM quarantined_ops", [], |row| row.get(0))?,
    ))
}

/// What a rebuild carries over from the old database (05 §8): data that exists only on this
/// machine and is not in the log.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Carried {
    pub import_raw: i64,
    pub events: i64,
    pub operations: i64,
}

fn sqlite_uri(path: &Path) -> String {
    let text = path.display().to_string().replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    format!("file:{text}?mode=ro")
}

/// Copies the machine-local data of the database at `old` into `new`: every `import_raw` row and,
/// with `history`, the events that no operation of the log produced (those from before the
/// genesis) together with their commands. The new database's own events and commands are
/// renumbered after the old ones, so that history stays in order.
fn carry_local_data(new: &Connection, old: &Path, history: bool) -> AppResult<Carried> {
    new.execute("ATTACH DATABASE ?1 AS old", [sqlite_uri(old)])?;
    let result = (|| -> AppResult<Carried> {
        new.execute_batch("BEGIN IMMEDIATE; PRAGMA defer_foreign_keys=ON;")?;
        let inner = (|| -> AppResult<Carried> {
            let import_raw =
                i64::try_from(new.execute("INSERT OR IGNORE INTO main.import_raw SELECT * FROM old.import_raw", [])?).unwrap_or(i64::MAX);
            if !history {
                return Ok(Carried {
                    import_raw,
                    ..Carried::default()
                });
            }
            // The genesis' own events stay only where the old database had them (a database made
            // by applying the log); next to the history from before the genesis they would repeat it.
            new.execute(
                "DELETE FROM main.events
                 WHERE operation_id IN (SELECT id FROM main.operations WHERE kind=?1)
                   AND op_id NOT IN (SELECT op_id FROM old.events WHERE op_id IS NOT NULL)",
                [genesis::GENESIS_KIND],
            )?;
            let operation_shift: i64 = new.query_row("SELECT COALESCE(MAX(id),0) FROM old.operations", [], |row| row.get(0))?;
            let event_shift: i64 = new.query_row("SELECT COALESCE(MAX(id),0) FROM old.events", [], |row| row.get(0))?;
            new.execute_batch(&format!(
                "UPDATE main.events SET id=-id;
                 UPDATE main.events SET id=-id+{event_shift}, operation_id=operation_id+{operation_shift};
                 UPDATE main.operations SET id=-id;
                 UPDATE main.operations SET id=-id+{operation_shift};"
            ))?;
            let operations = new.execute(
                "INSERT INTO main.operations(id,at,actor,kind,summary,replica,group_id)
                 SELECT o.id,o.at,o.actor,o.kind,o.summary,o.replica,o.group_id FROM old.operations o
                 WHERE o.group_id IS NULL
                    OR o.group_id NOT IN (SELECT group_id FROM main.operations WHERE group_id IS NOT NULL)",
                [],
            )?;
            let events = new.execute(
                "INSERT INTO main.events(id,at,actor,issue_key,sprint_id,kind,field,old_value,new_value,operation_id,op_id)
                 SELECT e.id,e.at,e.actor,e.issue_key,
                        CASE WHEN e.sprint_id IS NULL THEN NULL
                             ELSE (SELECT n.id FROM main.sprints n JOIN old.sprints o ON o.uid=n.uid WHERE o.id=e.sprint_id) END,
                        e.kind,e.field,e.old_value,e.new_value,
                        CASE WHEN e.operation_id IN (SELECT id FROM main.operations WHERE id<=?1) THEN e.operation_id END,
                        e.op_id
                 FROM old.events e
                 WHERE e.op_id IS NULL OR e.op_id NOT IN (SELECT op_id FROM main.applied_ops)",
                [operation_shift],
            )?;
            new.execute_batch(
                "UPDATE main.sqlite_sequence SET seq=(SELECT COALESCE(MAX(id),0) FROM main.events) WHERE name='events';
                 INSERT INTO main.sqlite_sequence(name,seq)
                   SELECT 'events',(SELECT MAX(id) FROM main.events)
                   WHERE NOT EXISTS(SELECT 1 FROM main.sqlite_sequence WHERE name='events') AND EXISTS(SELECT 1 FROM main.events);
                 UPDATE main.sqlite_sequence SET seq=(SELECT COALESCE(MAX(id),0) FROM main.operations) WHERE name='operations';
                 INSERT INTO main.sqlite_sequence(name,seq)
                   SELECT 'operations',(SELECT MAX(id) FROM main.operations)
                   WHERE NOT EXISTS(SELECT 1 FROM main.sqlite_sequence WHERE name='operations') AND EXISTS(SELECT 1 FROM main.operations);",
            )?;
            Ok(Carried {
                import_raw,
                events: i64::try_from(events).unwrap_or(i64::MAX),
                operations: i64::try_from(operations).unwrap_or(i64::MAX),
            })
        })();
        match inner {
            Ok(carried) => {
                new.execute_batch("COMMIT")?;
                Ok(carried)
            }
            Err(error) => {
                let _ = new.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    })();
    new.execute("DETACH DATABASE old", [])?;
    result
}

/// In a database that already holds history from before the genesis (`store init --from`), the
/// events that applying the genesis wrote would tell that history a second time ("created",
/// every field, every membership); they are removed. The genesis commands stay in `log`.
fn drop_genesis_events_beside_history(connection: &Connection) -> AppResult<()> {
    connection.execute(
        "DELETE FROM events WHERE operation_id IN (SELECT id FROM operations WHERE kind=?1)
           AND EXISTS(SELECT 1 FROM events e WHERE e.operation_id IS NULL
                        OR e.operation_id NOT IN (SELECT id FROM operations WHERE kind=?1))",
        [genesis::GENESIS_KIND],
    )?;
    Ok(())
}

/// Differences between a source database and its genesis that are expected:
/// - the sync bookkeeping (field clocks, project values, OR-Set tags, tombstones, occurrence
///   claims) is replaced by the one the genesis gives;
/// - a link's uid becomes its earliest add's tag;
/// - issue key aliases that a project alias derives but the source lacked are added (an alias is
///   never removed).
fn changed_by_design(column: &super::sync_compare::ColumnDifference) -> bool {
    const BOOKKEEPING: [&str; 7] = [
        "field_clock",
        "project_values",
        "label_tags",
        "link_tags",
        "sprint_member_tags",
        "tombstones",
        "occurrence_claims",
    ];
    BOOKKEEPING.contains(&column.table.as_str())
        || (column.table == "links" && column.column == "uid")
        || (column.table == "issue_key_aliases" && column.column == "*" && column.left_only == 0)
}

fn stamp() -> AppResult<String> {
    Ok(crate::clock::now()?.strftime("%Y%m%dT%H%M%S%3fZ").to_string())
}

fn fail_on_unapplied(connection: &Connection, what: &str) -> AppResult<()> {
    let (pending, quarantined) = unapplied(connection)?;
    if pending + quarantined > 0 {
        return Err(AppError::Invalid(format!(
            "{what}: {pending} operations stayed pending and {quarantined} were quarantined"
        )));
    }
    Ok(())
}

/// Renders differences for an error message.
pub fn describe_differences(comparison: &StateComparison) -> String {
    let mut lines = vec![format!("{} rows differ", comparison.differing_rows)];
    if !comparison.canonical_same {
        lines.push("the canonical state differs".to_owned());
    }
    for column in &comparison.differing_columns {
        lines.push(format!("  {}.{}: {} rows", column.table, column.column, column.rows));
    }
    for difference in &comparison.differences {
        lines.push(format!(
            "  {} [{}] {}: {} | {}",
            difference.table,
            difference.row,
            difference.column,
            difference.left.as_deref().unwrap_or("(none)"),
            difference.right.as_deref().unwrap_or("(none)")
        ));
    }
    lines.join("\n")
}

// --- store init ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct GenesisReport {
    pub file: String,
    pub groups: usize,
    pub operations: usize,
    pub bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct InitReport {
    pub schema: &'static str,
    pub name: String,
    pub path: String,
    pub ledger_id: String,
    pub replica: String,
    pub from: Option<String>,
    pub genesis: GenesisReport,
    /// The ledger's database against one rebuilt from the genesis alone (must be the same).
    pub comparison: StateComparison,
    /// The source as it was (after migration) against one rebuilt from the genesis alone: what
    /// turning it into a ledger changed, sync bookkeeping (clocks, tags) included.
    pub source_changes: StateComparison,
    pub git: GitInitReport,
    pub seconds: f64,
}

/// What `store init` did with git (05 §9.1, P3).
#[derive(Debug, Default, Serialize)]
pub struct GitInitReport {
    /// Whether the ledger directory is a git repository with the first commit.
    pub repository: bool,
    pub remote: Option<String>,
    /// Whether the first commit reached the remote. A failed push does not fail `store init`: the
    /// next sync pushes again.
    pub pushed: bool,
    pub warning: Option<String>,
}

/// `store init <name> [--from <db>] [--remote <url>]`.
pub fn init(name: &str, from: Option<&Path>, remote: Option<&str>, actor: &str) -> AppResult<InitReport> {
    validate_name(name)?;
    if remote.is_some() && !crate::git::available() {
        return Err(AppError::Invalid("git was not found: a ledger with --remote needs git".to_owned()));
    }
    let started = Instant::now();
    let data = super::paths::default_data_dir()?;
    let stores = data.join(STORES_FILE);
    if registered_path(&read_stores(&stores)?, name).is_some() {
        return Err(AppError::Invalid(format!("ledger {name} already exists in {}", stores.display())));
    }
    let root = data.join("stores").join(name);
    if root.exists() {
        return Err(AppError::Invalid(format!("ledger directory {} already exists", root.display())));
    }
    if let Some(from) = from
        && !from.is_file()
    {
        return Err(AppError::NotFound(format!("database {}", from.display())));
    }
    fs::create_dir_all(&root)?;
    let result = init_in(&root, name, from, remote, actor, &stores, started);
    if result.is_err() {
        let _ = fs::remove_dir_all(&root);
        // `stores/` itself goes too when this was its only ledger (remove_dir keeps a non-empty one).
        if let Some(parent) = root.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
    result
}

fn init_in(
    root: &Path,
    name: &str,
    from: Option<&Path>,
    remote: Option<&str>,
    actor: &str,
    stores: &Path,
    started: Instant,
) -> AppResult<InitReport> {
    let mut generator = MonotonicUlidGenerator::new();
    let ledger_id = EntityUid::generate(&mut generator).to_string();
    fs::create_dir_all(root.join("ops"))?;
    fs::create_dir_all(root.join("local"))?;
    let mut ledger = toml_edit::DocumentMut::new();
    ledger.insert("ledger_id", toml_edit::value(ledger_id.clone()));
    ledger.insert("name", toml_edit::value(name));
    ledger.insert("format", toml_edit::value(LEDGER_FORMAT));
    write_atomically(&root.join(LEDGER_FILE), ledger.to_string().as_bytes())?;
    write_atomically(&root.join(".gitattributes"), b"* -text\n")?;
    write_atomically(&root.join(".gitignore"), b"local/\n")?;

    let database = database_of(root);
    if let Some(from) = from {
        // The source is only read: it is opened read-only and copied with SQLite's backup API.
        let source = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        source.backup(rusqlite::MAIN_DB, &database, rusqlite::backup::NO_PROGRESS)?;
    }
    // Migrates a copy to v6 (the pre-migration backup goes to local/backups, as before).
    let mut connection = super::open_connection(&database)?;
    let lost = genesis::underivable_issue_aliases(&connection)?;
    if !lost.is_empty() {
        return Err(AppError::Invalid(format!(
            "{} issue key aliases are not derived from a project alias and cannot be carried by the genesis: {}",
            lost.len(),
            lost.iter().take(20).cloned().collect::<Vec<_>>().join(", ")
        )));
    }

    let replica = ReplicaId::generate(&mut generator);
    let now = crate::clock::now()?;
    let now_ms = u64::try_from(now.as_millisecond()).map_err(|_| AppError::Internal("the clock precedes the Unix epoch".to_owned()))?;
    let groups = genesis::generate(&connection, replica, actor, now_ms)?;
    let directory = root.join("ops").join(replica.to_string());
    fs::create_dir_all(&directory)?;
    let genesis_path = directory.join(GENESIS_FILE);
    let mut bytes = Vec::new();
    for group in &groups {
        for operation in group {
            bytes.extend_from_slice(operation.to_json_line().as_bytes());
        }
    }
    {
        let mut file = fs::OpenOptions::new().write(true).create_new(true).open(&genesis_path)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    crate::sync::write_replica_info(&directory, replica)?;
    sync_directory(&directory)?;
    let genesis_bytes = bytes.len() as u64;
    let operations = groups.iter().map(Vec::len).sum();

    // The genesis alone must give the state of the database it came from. The database is first
    // compared as it is (for the report: what turning it into a ledger changes, sync bookkeeping
    // included), then made the genesis' own materialization and compared again; that second
    // comparison decides.
    let check = root.join("local").join(format!("genesis-check-{}.db", stamp()?));
    let result = (|| -> AppResult<(StateComparison, StateComparison)> {
        let built = build_from_log(root, &check, None)?;
        fail_on_unapplied(&built.connection, "rebuilding from the genesis")?;
        carry_local_data(&built.connection, &database, false)?;
        let before = compare_states(&connection, &built.connection)?;
        // The genesis is applied to the database below, and the applier writes every column it
        // manages from the operations; a value the genesis failed to carry would then vanish on
        // both sides alike. So the source as it was must already agree with the genesis, except
        // for what turning it into a ledger changes by design.
        let unexpected = before
            .differing_columns
            .iter()
            .filter(|column| !changed_by_design(column))
            .map(|column| format!("  {}.{}: {} rows", column.table, column.column, column.rows))
            .collect::<Vec<_>>();
        if !unexpected.is_empty() {
            let examples = before
                .differences
                .iter()
                .filter(|difference| {
                    before
                        .differing_columns
                        .iter()
                        .any(|column| column.table == difference.table && column.column == difference.column && !changed_by_design(column))
                })
                .map(|difference| {
                    format!(
                        "  {} [{}] {}: {} | {}",
                        difference.table,
                        difference.row,
                        difference.column,
                        difference.left.as_deref().unwrap_or("(none)"),
                        difference.right.as_deref().unwrap_or("(none)")
                    )
                })
                .collect::<Vec<_>>();
            return Err(AppError::Invalid(format!(
                "the genesis does not carry all of the source ({}); ledger {name} was not created\n{}\n{}",
                from.map_or_else(|| "new database".to_owned(), |path| path.display().to_string()),
                unexpected.join("\n"),
                examples.join("\n")
            )));
        }
        // The database becomes the genesis' own materialization: its sync bookkeeping is replaced by
        // what the genesis gives, and every genesis operation is recorded as applied.
        {
            ensure_sync_meta(&connection)?;
            let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            genesis::reset_sync_metadata(&transaction)?;
            transaction.execute(
                "INSERT INTO local_replica(id,replica_id,last_hlc) VALUES (1,?1,NULL)",
                [replica.to_string()],
            )?;
            // The genesis is read back from the file, so that the database holds what the file says.
            let (read, end) = read_log_from(&genesis_path, 0)?;
            if read.len() != groups.len() || end != genesis_bytes {
                return Err(AppError::Internal(format!(
                    "the genesis file holds {} of {} groups",
                    read.len(),
                    groups.len()
                )));
            }
            for group in &read {
                super::sync_applier::apply_group(&transaction, group)?;
            }
            fail_on_unapplied(&transaction, "applying the genesis to the database")?;
            drop_genesis_events_beside_history(&transaction)?;
            let offsets = BTreeMap::from([(format!("{replica}/{GENESIS_FILE}"), genesis_bytes)]);
            write_sync_meta(&transaction, &ledger_id, &offsets)?;
            transaction.commit()?;
        }
        let comparison = compare_states(&connection, &built.connection)?;
        if !comparison.same {
            return Err(AppError::Invalid(format!(
                "the database rebuilt from the genesis differs from the source ({}); ledger {name} was not created\n{}",
                from.map_or_else(|| "new database".to_owned(), |path| path.display().to_string()),
                describe_differences(&comparison)
            )));
        }
        Ok((comparison, before))
    })();
    remove_database_files(&check)?;
    let (comparison, source_changes) = result?;
    drop(connection);
    let git = init_git(root, name, remote, &replica.to_string())?;
    register_store(stores, name, root)?;
    Ok(InitReport {
        schema: "rs-tickets.store-init/v1",
        name: name.to_owned(),
        path: root.display().to_string(),
        ledger_id,
        replica: replica.to_string(),
        from: from.map(|path| path.display().to_string()),
        genesis: GenesisReport {
            file: genesis_path.display().to_string(),
            groups: groups.len(),
            operations,
            bytes: genesis_bytes,
        },
        comparison,
        source_changes,
        git,
        seconds: started.elapsed().as_secs_f64(),
    })
}

/// Directories cannot be opened for `sync_all` on Windows; there the rename and create are
/// durable enough through the file's own `sync_all`.
fn sync_directory(directory: &Path) -> AppResult<()> {
    #[cfg(unix)]
    fs::File::open(directory)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}

/// Makes the new ledger directory a git repository on `main` with everything but `local/` in the
/// first commit, and pushes it to `remote` when one is given. Without git the ledger is still
/// created (it then does not sync) and a warning is returned.
fn init_git(root: &Path, name: &str, remote: Option<&str>, replica: &str) -> AppResult<GitInitReport> {
    if !crate::git::available() {
        return Ok(GitInitReport {
            warning: Some("git was not found: the ledger is not a git repository and does not sync".to_owned()),
            ..GitInitReport::default()
        });
    }
    let repo = crate::git::Repo::new(root).with_identity(replica);
    repo.check(&["init", "-q"])?;
    repo.check(&["symbolic-ref", "HEAD", "refs/heads/main"])?;
    repo.check(&["add", "-A"])?;
    repo.check(&["commit", "-q", "--no-verify", "-m", &format!("Create ledger {name}")])?;
    let mut report = GitInitReport {
        repository: true,
        ..GitInitReport::default()
    };
    if let Some(remote) = remote {
        repo.check(&["remote", "add", "origin", remote])?;
        repo.check(&["config", "http.postBuffer", HTTP_POST_BUFFER])?;
        report.remote = Some(remote.to_owned());
        match repo.run(&["push", "-q", "-u", "origin", "main"])? {
            Ok(_) => {
                report.pushed = true;
                super::git_sync::record_success(root, "pushed the new ledger");
            }
            Err(failure) => {
                let message = failure.message();
                super::git_sync::record_failure(root, &message);
                report.warning = Some(format!("the first push failed; the next sync pushes again: {message}"));
            }
        }
    }
    Ok(report)
}

// --- store clone --------------------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct CloneReport {
    pub schema: &'static str,
    pub name: String,
    pub path: String,
    pub url: String,
    pub ledger_id: String,
    pub groups: usize,
    pub operations: usize,
    pub seconds: f64,
}

/// `store clone <name> <url>` (05 §9.1): clones the ledger's repository into
/// `<data>/stores/<name>`, builds `local/tickets.db` from the whole log, and registers it. This
/// machine's replica id is created by its first write in the ledger. A failure removes what was
/// made.
/// Large first pushes over HTTPS (the genesis is about 10 MB for a few thousand issues) fail
/// with "RPC failed; HTTP 400" under git's 1 MiB default, so ledgers raise the buffer.
const HTTP_POST_BUFFER: &str = "524288000";

pub fn clone(name: &str, url: &str) -> AppResult<CloneReport> {
    validate_name(name)?;
    let started = Instant::now();
    if !crate::git::available() {
        return Err(AppError::Invalid("git was not found: store clone needs git".to_owned()));
    }
    let data = super::paths::default_data_dir()?;
    let stores = data.join(STORES_FILE);
    if registered_path(&read_stores(&stores)?, name).is_some() {
        return Err(AppError::Invalid(format!("ledger {name} already exists in {}", stores.display())));
    }
    let root = data.join("stores").join(name);
    if root.exists() {
        return Err(AppError::Invalid(format!("ledger directory {} already exists", root.display())));
    }
    fs::create_dir_all(data.join("stores"))?;
    let result = (|| -> AppResult<CloneReport> {
        crate::git::Repo::clone_without_checkout(url, "main", &root)??;
        let repo = crate::git::Repo::new(&root);
        let commit = repo.commit_id("HEAD")?;
        repo.check_ledger_tree(&commit)?;
        repo.check(&["checkout", "-q", "--no-recurse-submodules", "-B", "main", &commit])?;
        repo.check(&["config", "http.postBuffer", HTTP_POST_BUFFER])?;
        let info = read_ledger(&root)?;
        fs::create_dir_all(root.join("local"))?;
        let rebuilt = rebuild(&root)?;
        fail_on_unapplied(
            &Connection::open_with_flags(database_of(&root), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?,
            "building the database from the cloned log",
        )?;
        register_store(&stores, name, &root)?;
        Ok(CloneReport {
            schema: "rs-tickets.store-clone/v1",
            name: name.to_owned(),
            path: root.display().to_string(),
            url: url.to_owned(),
            ledger_id: info.ledger_id,
            groups: rebuilt.groups,
            operations: rebuilt.operations,
            seconds: started.elapsed().as_secs_f64(),
        })
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&root);
        if let Some(parent) = root.parent() {
            let _ = fs::remove_dir(parent);
        }
    }
    result
}

// --- sync verify / rebuild ----------------------------------------------------------------

#[derive(Debug, Serialize)]
pub struct VerifyReport {
    pub schema: &'static str,
    pub ledger: String,
    pub groups: usize,
    pub operations: usize,
    pub same: bool,
    pub comparison: StateComparison,
    pub seconds: f64,
}

/// `sync verify`: rebuilds a temporary database from the whole log and compares it with the
/// database in use (opened through `store`, so that it has caught up with the log first). The
/// temporary database gets the machine-local `import_raw` rows, as a rebuild would.
pub fn verify(store: &super::Store, root: &Path) -> AppResult<VerifyReport> {
    let started = Instant::now();
    let info = read_ledger(root)?;
    let check = root.join("local").join(format!("verify-{}.db", stamp()?));
    let result = (|| -> AppResult<(Built, StateComparison)> {
        let built = build_from_log(root, &check, None)?;
        carry_local_data(&built.connection, store.path(), false)?;
        let comparison = compare_states(store.connection(), &built.connection)?;
        Ok((built, comparison))
    })();
    let result = result.map(|(built, comparison)| (built.groups, built.operations, comparison));
    remove_database_files(&check)?;
    let (groups, operations, comparison) = result?;
    Ok(VerifyReport {
        schema: "rs-tickets.sync-verify/v1",
        ledger: info.name,
        groups,
        operations,
        same: comparison.same,
        comparison,
        seconds: started.elapsed().as_secs_f64(),
    })
}

#[derive(Debug, Serialize)]
pub struct RebuildReport {
    pub schema: &'static str,
    pub ledger: String,
    pub groups: usize,
    pub operations: usize,
    pub backup: Option<String>,
    pub replica: Option<String>,
    pub carried: Carried,
    /// How the rebuilt database differs from the one it replaced.
    pub changes: Option<StateComparison>,
    pub seconds: f64,
}

/// `sync rebuild`: builds a new database from the whole log, carries over what exists only on this
/// machine (`import_raw`, the events from before the genesis, the replica id), compares it with
/// the old database, keeps the old one in `local/backups/pre-rebuild-<time>.db`, and replaces it.
pub fn rebuild(root: &Path) -> AppResult<RebuildReport> {
    let started = Instant::now();
    let info = read_ledger(root)?;
    // A sync must not apply groups to the database while it is being replaced.
    let _lock = super::git_sync::SyncLock::acquire(root)?
        .ok_or_else(|| AppError::Invalid(format!("another sync of ledger {} is running; try again when it has finished", info.name)))?;
    let database = database_of(root);
    let local = root.join("local");
    let stamp = stamp()?;
    let old = if database.is_file() {
        Some(Connection::open_with_flags(
            &database,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?)
    } else {
        None
    };
    let replica = match &old {
        Some(old) => old
            .query_row("SELECT replica_id,last_hlc FROM local_replica WHERE id=1", [], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .optional()
            .unwrap_or(None),
        None => None,
    };
    let new_path = local.join(format!("rebuild-{stamp}.db"));
    let result = (|| -> AppResult<(Built, Carried, Option<StateComparison>)> {
        let built = build_from_log(root, &new_path, replica.clone())?;
        let carried = if old.is_some() {
            carry_local_data(&built.connection, &database, true)?
        } else {
            Carried::default()
        };
        write_sync_meta(&built.connection, &info.ledger_id, &built.offsets)?;
        let changes = match &old {
            Some(old) => compare_states(old, &built.connection).ok(),
            None => None,
        };
        Ok((built, carried, changes))
    })();
    let (built, carried, changes) = match result {
        Ok(value) => value,
        Err(error) => {
            let _ = remove_database_files(&new_path);
            return Err(error);
        }
    };
    let (groups, operations) = (built.groups, built.operations);
    drop(built);
    let backup = match old {
        Some(old) => {
            let backups = local.join("backups");
            fs::create_dir_all(&backups)?;
            let path = backups.join(format!("pre-rebuild-{stamp}.db"));
            old.backup(rusqlite::MAIN_DB, &path, rusqlite::backup::NO_PROGRESS)?;
            drop(old);
            Some(path.display().to_string())
        }
        None => None,
    };
    remove_database_files(&database)?;
    fs::rename(&new_path, &database)?;
    for suffix in ["-wal", "-shm"] {
        let mut name = new_path.as_os_str().to_owned();
        name.push(suffix);
        let _ = fs::remove_file(PathBuf::from(name));
    }
    Ok(RebuildReport {
        schema: "rs-tickets.sync-rebuild/v1",
        ledger: info.name,
        groups,
        operations,
        backup,
        replica: replica.map(|(replica, _)| replica),
        carried,
        changes,
        seconds: started.elapsed().as_secs_f64(),
    })
}
