//! Synchronizing a ledger through git (05 §7): the local commit after every write, `sync`
//! (fetch → merge → apply → push), the background sync, its lock, and `sync status`.
//!
//! ```text
//! <ledger>/local/sync.lock        OS file lock held by the process that syncs
//! <ledger>/local/sync.again       "go round once more", left by a sync that found the lock taken
//! <ledger>/local/sync.log         one line per sync round, commit failure, or busy start
//! <ledger>/local/sync-state.json  last success and last failure
//! <ledger>/local/config.toml      [sync] auto = false turns the background sync off;
//!                                 [sync] create_fetch_timeout_ms limits the fetch before a create;
//!                                 [sync] tui_fetch_minutes: how often the TUI starts a sync
//!                                 [sync] tui_import_inbox: import inbox on forced TUI syncs
//! ```

use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use rusqlite::OptionalExtension as _;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::git::{GitFailure, Repo};
use crate::sync::LedgerWrite;

use super::Store;
use super::points::{PointChange, PointNotice};
use super::rekey::Rekeyed;

pub const LOCK_FILE: &str = "sync.lock";
pub const AGAIN_FILE: &str = "sync.again";
pub const LOG_FILE: &str = "sync.log";
pub const STATE_FILE: &str = "sync-state.json";
/// Environment variable that keeps writes from starting a background sync (for tests).
pub const NO_AUTO_SYNC: &str = "RS_TICKETS_NO_AUTO_SYNC";

const MAX_ROUNDS: usize = 5;
const MAX_PUSH_ATTEMPTS: usize = 3;
const LOG_LIMIT: u64 = 1 << 20;
const REMOTE_BRANCH: &str = "refs/remotes/origin/main";
/// Default limit of the fetch before a create (05 §6.1).
pub const DEFAULT_CREATE_FETCH_TIMEOUT_MS: u64 = 3_000;
/// Renumberings kept for `sync status`.
const RECENT_REKEYS: usize = 50;
const INBOX_POINT_CHANGES: &str = "inbox-point-changes.json";
const INBOX_FAILURE_PREFIX: &str = "inbox import failed: ";

fn local(root: &Path) -> PathBuf {
    root.join("local")
}

fn wall_clock() -> String {
    crate::clock::format_timestamp(jiff::Timestamp::now())
}

// --- lock ------------------------------------------------------------------------------------

/// The OS file lock on `local/sync.lock`. It is released when the value is dropped, and by the OS
/// when the process dies, so a crashed sync never leaves a stale lock.
pub struct SyncLock {
    _file: fs::File,
}

impl SyncLock {
    /// Takes the lock without waiting; `None` when another process holds it.
    pub fn acquire(root: &Path) -> AppResult<Option<Self>> {
        let directory = local(root);
        fs::create_dir_all(&directory)?;
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { _file: file })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(error)) => Err(error.into()),
        }
    }
}

// --- log and state -------------------------------------------------------------------------

/// One recorded outcome.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SyncEvent {
    pub at: String,
    pub message: String,
}

/// One renumbering as recorded for `sync status` (05 §6.2, step 5).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RekeyRecord {
    pub at: String,
    pub kind: String,
    pub old: String,
    pub new: String,
}

/// `local/sync-state.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SyncState {
    pub last_success: Option<SyncEvent>,
    pub last_failure: Option<SyncEvent>,
    /// Whether the last sync failed (its failure is newer than the last success).
    #[serde(default)]
    pub failing: bool,
    /// The latest renumberings, newest last.
    #[serde(default)]
    pub recent_rekeys: Vec<RekeyRecord>,
    /// Renumberings made by background syncs that no command has announced yet.
    #[serde(default)]
    pub unannounced_rekeys: usize,
}

pub fn read_state(root: &Path) -> SyncState {
    fs::read_to_string(local(root).join(STATE_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_state(root: &Path, state: &SyncState) -> AppResult<()> {
    let directory = local(root);
    fs::create_dir_all(&directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
    temporary.write_all(serde_json::to_string_pretty(state)?.as_bytes())?;
    temporary.write_all(b"\n")?;
    temporary.persist(directory.join(STATE_FILE)).map_err(|error| AppError::Io(error.error))?;
    Ok(())
}

/// Appends one line (`<time>\t<outcome>\t<text>`) to `local/sync.log`. When the log has grown past
/// 1 MiB, its older half is dropped first. Failures to log are ignored: logging must never fail a
/// write or a sync.
pub fn append_log(root: &Path, outcome: &str, text: &str) {
    let path = local(root).join(LOG_FILE);
    let _ = (|| -> std::io::Result<()> {
        fs::create_dir_all(local(root))?;
        if path.metadata().is_ok_and(|metadata| metadata.len() > LOG_LIMIT) {
            let bytes = fs::read(&path)?;
            let half = bytes.len() / 2;
            let start = bytes[half..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(bytes.len(), |offset| half + offset + 1);
            fs::write(&path, &bytes[start..])?;
        }
        let mut file = fs::OpenOptions::new().create(true).append(true).open(&path)?;
        let line = format!("{}\t{outcome}\t{}\n", wall_clock(), text.replace(['\n', '\r'], " "));
        file.write_all(line.as_bytes())
    })();
}

/// Records a successful sync.
pub fn record_success(root: &Path, summary: &str) {
    append_log(root, "ok", summary);
    let mut state = read_state(root);
    state.last_success = Some(SyncEvent {
        at: wall_clock(),
        message: summary.to_owned(),
    });
    state.failing = false;
    let _ = write_state(root, &state);
}

/// Records a failed sync.
pub fn record_failure(root: &Path, message: &str) {
    append_log(root, "fail", message);
    let mut state = read_state(root);
    state.last_failure = Some(SyncEvent {
        at: wall_clock(),
        message: message.to_owned(),
    });
    state.failing = true;
    let _ = write_state(root, &state);
}

/// Records renumberings (05 §6.2, step 5): one line in `sync.log`, the list for `sync status`,
/// and, for a background sync, the count the next command announces once.
pub fn record_rekeys(root: &Path, rekeyed: &[Rekeyed], background: bool) {
    if rekeyed.is_empty() {
        return;
    }
    append_log(root, "rekey", &rekeyed.iter().map(Rekeyed::line).collect::<Vec<_>>().join(", "));
    let mut state = read_state(root);
    let at = wall_clock();
    state.recent_rekeys.extend(rekeyed.iter().map(|rekeyed| RekeyRecord {
        at: at.clone(),
        kind: rekeyed.kind.clone(),
        old: rekeyed.old.clone(),
        new: rekeyed.new.clone(),
    }));
    let excess = state.recent_rekeys.len().saturating_sub(RECENT_REKEYS);
    state.recent_rekeys.drain(..excess);
    if background {
        state.unannounced_rekeys += rekeyed.len();
    }
    let _ = write_state(root, &state);
}

/// The renumberings of background syncs not announced yet; they count as announced from now on.
pub fn take_unannounced_rekeys(root: &Path) -> usize {
    let mut state = read_state(root);
    let count = state.unannounced_rekeys;
    if count > 0 {
        state.unannounced_rekeys = 0;
        let _ = write_state(root, &state);
    }
    count
}

/// Hands the parent updates of a background inbox import to the TUI through the ledger's local
/// directory. Both the writer and the reader hold the sync lock while changing the pending file.
fn record_inbox_point_changes(root: &Path, _lock: &SyncLock, notices: Vec<PointNotice>) -> AppResult<()> {
    let mut changes = notices
        .into_iter()
        .filter_map(|notice| match notice {
            PointNotice::Parent(change) => Some(change),
            PointNotice::Rule { .. } => None,
        })
        .collect::<Vec<_>>();
    if changes.is_empty() {
        return Ok(());
    }
    let path = local(root).join(INBOX_POINT_CHANGES);
    let mut pending = read_inbox_point_changes(&path);
    pending.append(&mut changes);
    let mut temporary = tempfile::NamedTempFile::new_in(local(root))?;
    serde_json::to_writer(&mut temporary, &pending)?;
    temporary.persist(path).map_err(|error| AppError::Io(error.error))?;
    Ok(())
}

pub(crate) fn take_inbox_point_changes(root: &Path) -> Vec<PointChange> {
    let path = local(root).join(INBOX_POINT_CHANGES);
    if !path.is_file() {
        return Vec::new();
    }
    let Ok(Some(_lock)) = SyncLock::acquire(root) else {
        return Vec::new();
    };
    let pending = read_inbox_point_changes(&path);
    if fs::remove_file(path).is_ok() { pending } else { Vec::new() }
}

fn read_inbox_point_changes(path: &Path) -> Vec<PointChange> {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// The failure to warn about on the command line: the last sync failed and none has succeeded
/// since.
pub fn current_failure(root: &Path) -> Option<SyncEvent> {
    let state = read_state(root);
    if state.failing { state.last_failure } else { None }
}

// --- configuration -------------------------------------------------------------------------

/// `[sync] auto` of `local/config.toml` (05 §9.6); true when absent or unreadable.
pub fn auto_enabled(root: &Path) -> bool {
    let Ok(text) = fs::read_to_string(local(root).join("config.toml")) else {
        return true;
    };
    let Ok(document) = text.parse::<toml_edit::DocumentMut>() else {
        return true;
    };
    document
        .get("sync")
        .and_then(|sync| sync.get("auto"))
        .and_then(|auto| auto.as_bool())
        .unwrap_or(true)
}

/// `[sync] create_fetch_timeout_ms` of `local/config.toml`: how long a create waits for the fetch
/// before it (05 §6.1); 3 seconds when absent or unreadable.
pub fn create_fetch_timeout(root: &Path) -> std::time::Duration {
    let millis = fs::read_to_string(local(root).join("config.toml"))
        .ok()
        .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
        .and_then(|document| {
            document
                .get("sync")
                .and_then(|sync| sync.get("create_fetch_timeout_ms"))
                .and_then(|value| value.as_integer())
        })
        .and_then(|millis| u64::try_from(millis).ok())
        .unwrap_or(DEFAULT_CREATE_FETCH_TIMEOUT_MS);
    std::time::Duration::from_millis(millis)
}

/// Default interval of the TUI's background sync (05 §7.4).
pub const DEFAULT_TUI_FETCH_MINUTES: u64 = 5;

/// `[sync] tui_fetch_minutes` of `local/config.toml`: how often the TUI starts a background sync
/// while it is open (05 §7.4); 5 minutes when absent or unreadable, never when 0.
pub fn tui_fetch_interval(root: &Path) -> Option<std::time::Duration> {
    let minutes = fs::read_to_string(local(root).join("config.toml"))
        .ok()
        .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
        .and_then(|document| {
            document
                .get("sync")
                .and_then(|sync| sync.get("tui_fetch_minutes"))
                .and_then(|value| value.as_integer())
        })
        .and_then(|minutes| u64::try_from(minutes).ok())
        .unwrap_or(DEFAULT_TUI_FETCH_MINUTES);
    (minutes > 0).then(|| std::time::Duration::from_secs(minutes * 60))
}

/// `[sync] tui_import_inbox` of `local/config.toml`: whether the TUI imports the inbox when it
/// opens a ledger or switches to one; false when absent or unreadable.
pub fn tui_import_inbox_enabled(root: &Path) -> bool {
    fs::read_to_string(local(root).join("config.toml"))
        .ok()
        .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok())
        .and_then(|document| {
            document
                .get("sync")
                .and_then(|sync| sync.get("tui_import_inbox"))
                .and_then(|value| value.as_bool())
        })
        .unwrap_or(false)
}

/// Whether writes sync by themselves: `[sync] auto` is not false and `RS_TICKETS_NO_AUTO_SYNC` is
/// not set.
fn auto_sync(root: &Path) -> bool {
    !std::env::var_os(NO_AUTO_SYNC).is_some_and(|value| !value.is_empty() && value != "0") && auto_enabled(root)
}

/// The `origin` URL of a ledger's repository (`store list`), when git and a remote are there.
pub fn remote_of(root: &Path) -> Option<String> {
    if !crate::git::available() {
        return None;
    }
    let repo = Repo::new(root);
    if !repo.is_repository() {
        return None;
    }
    remote_url(&repo).ok().flatten()
}

fn remote_url(repo: &Repo) -> AppResult<Option<String>> {
    Ok(repo.run(&["remote", "get-url", "origin"])?.ok().map(|url| url.trim().to_owned()))
}

pub(crate) fn own_replica(store: &Store) -> AppResult<Option<String>> {
    Ok(store
        .connection()
        .query_row("SELECT replica_id FROM local_replica WHERE id=1", [], |row| row.get(0))
        .optional()?)
}

fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).display().to_string()
}

// --- the local commit after a write ------------------------------------------------------

/// What happened to the local commit after a write.
#[derive(Debug, PartialEq, Eq)]
pub enum CommitOutcome {
    /// Nothing was written, or the ledger is not a git repository.
    Nothing,
    Committed,
    /// git is not installed: sync is disabled.
    GitMissing,
    /// git failed; the files stay uncommitted until the next sync (recorded in `sync.log`).
    Failed(String),
}

/// Commits the files the command's writes touched, with the commands' summaries as the message
/// (05 §3.2, step 3). Runs after the database COMMIT; a failure never fails the write.
pub fn commit_writes(root: &Path, writes: &[LedgerWrite]) -> CommitOutcome {
    let Some(first) = writes.first() else {
        return CommitOutcome::Nothing;
    };
    if !crate::git::available() {
        return CommitOutcome::GitMissing;
    }
    let repo = Repo::new(root).with_identity(&first.replica.to_string());
    if !repo.is_repository() {
        return CommitOutcome::Nothing;
    }
    let mut files = writes
        .iter()
        .flat_map(|write| write.files.iter().map(|file| relative(root, file)))
        .collect::<Vec<_>>();
    files.sort();
    files.dedup();
    let message = commit_message(writes);
    match commit_paths(&repo, &message, &files) {
        Ok(_) => CommitOutcome::Committed,
        Err(error) => {
            let message = error.to_string();
            append_log(root, "commit-failed", &message);
            CommitOutcome::Failed(message)
        }
    }
}

/// Runs git, retrying for up to about 3 seconds while another git process (a write's local commit,
/// or the background sync started by the previous write) holds `.git/index.lock`.
fn run_waiting_for_index(repo: &Repo, args: &[&str]) -> AppResult<Result<String, GitFailure>> {
    const ATTEMPTS: usize = 60;
    let mut attempt = 1;
    loop {
        match repo.run(args)? {
            Err(failure) if failure.stderr.contains("index.lock") && attempt < ATTEMPTS => {
                attempt += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => return Ok(result),
        }
    }
}

fn check_waiting_for_index(repo: &Repo, args: &[&str]) -> AppResult<String> {
    Ok(run_waiting_for_index(repo, args)??)
}

/// Adds and commits `files` (paths relative to the work tree) and nothing else. Returns whether a
/// commit was made. Another process may commit the same files in between (a write's commit and a
/// sync's commit of leftovers race); when nothing of them is left to commit, that is no failure.
fn commit_paths(repo: &Repo, message: &str, files: &[String]) -> AppResult<bool> {
    let mut add = vec!["add", "--"];
    add.extend(files.iter().map(String::as_str));
    check_waiting_for_index(repo, &add)?;
    let mut staged = vec!["diff", "--cached", "--quiet", "--"];
    staged.extend(files.iter().map(String::as_str));
    if repo.succeeds(&staged)? {
        return Ok(false);
    }
    let mut commit = vec!["commit", "-q", "--no-verify", "-m", message, "--"];
    commit.extend(files.iter().map(String::as_str));
    match run_waiting_for_index(repo, &commit)? {
        Ok(_) => Ok(true),
        Err(failure) => {
            let mut status = vec!["status", "--porcelain", "--"];
            status.extend(files.iter().map(String::as_str));
            if repo.check(&status)?.trim().is_empty() {
                Ok(false)
            } else {
                Err(failure.into())
            }
        }
    }
}

fn commit_message(writes: &[LedgerWrite]) -> String {
    let summaries = writes
        .iter()
        .map(|write| write.summary.trim())
        .filter(|summary| !summary.is_empty())
        .collect::<Vec<_>>();
    match summaries.as_slice() {
        [] => "rs-tickets write".to_owned(),
        [one] => (*one).to_owned(),
        [first, rest @ ..] => format!("{first} (+{} more)", rest.len()),
    }
}

/// Commits what this replica wrote but did not commit (a write whose git commit failed, or one
/// made while git was missing). Only the log files and `replica.toml` are added; a `.torn-*` file
/// stays local. Returns whether a commit was made.
fn commit_leftovers(repo: &Repo, root: &Path, replica: &str) -> AppResult<bool> {
    let directory = root.join("ops").join(replica);
    let mut files = crate::sync::log_files(&directory)?
        .iter()
        .map(|file| relative(root, file))
        .collect::<Vec<_>>();
    let info = directory.join(crate::sync::REPLICA_INFO_FILE);
    if info.is_file() {
        files.push(relative(root, &info));
    }
    if files.is_empty() {
        return Ok(false);
    }
    commit_paths(repo, "Commit writes left uncommitted", &files)
}

// --- sync ----------------------------------------------------------------------------------

#[derive(Debug, Default, Serialize)]
pub struct SyncReport {
    pub schema: &'static str,
    pub ledger: String,
    /// `ok`, or `busy` when another process holds the lock (it was asked to go round once more).
    pub status: &'static str,
    /// Whether the ledger has a remote (`origin`). Without one, sync only commits.
    pub remote: bool,
    pub rounds: usize,
    /// Pushes tried, counting the ones another machine's push got ahead of.
    pub push_attempts: usize,
    /// Groups of other replicas that were applied.
    pub imported_groups: usize,
    /// Commits that reached the remote.
    pub pushed_commits: u64,
    /// Whether writes left uncommitted were committed before merging.
    pub committed_pending: bool,
    /// Issues and sprints this replica renumbered (05 §6.2).
    pub rekeyed: Vec<Rekeyed>,
}

impl SyncReport {
    fn summary(&self) -> String {
        format!(
            "round {}: imported {} groups and pushed {} commits so far{}",
            self.rounds,
            self.imported_groups,
            self.pushed_commits,
            if self.remote { "" } else { " (no remote)" }
        )
    }
}

/// `rs-tickets sync`: takes the lock (or asks its holder for another round and returns `busy`),
/// then goes round — fetch and check, commit what was left, merge, apply the new groups, push, and from the
/// fetch again when the push lost a race (at most 3 pushes) — once more whenever `sync.again`
/// appeared meanwhile (at most 5 rounds). Every round is recorded in `sync.log` and
/// `sync-state.json`; a failure is also returned as the error.
/// `background` marks the sync a write started: its renumberings are announced by the next
/// command instead of on standard error. `actor` writes the renumbering group.
///
/// When the sync imported groups of other replicas or renumbered, the ledger's snapshot is
/// written again (05 §9.5), with `names` in it; a failure to write it is only logged.
pub fn sync(database: &Path, actor: &str, background: bool, names: &super::LedgerNames) -> AppResult<SyncReport> {
    sync_inner(database, actor, background, names, false)
}

/// The hidden TUI background operation: imports the inbox and completes a normal sync in the same
/// process while holding one [`SyncLock`].
pub fn sync_importing_inbox(database: &Path, actor: &str, background: bool, names: &super::LedgerNames) -> AppResult<SyncReport> {
    sync_inner(database, actor, background, names, true)
}

fn sync_inner(database: &Path, actor: &str, background: bool, names: &super::LedgerNames, import_inbox: bool) -> AppResult<SyncReport> {
    let root = super::ledger::root_of_database(database).ok_or_else(|| crate::commands::not_a_ledger("sync"))?;
    let info = super::ledger::read_ledger(&root)?;
    if !crate::git::available() {
        return Err(AppError::Invalid("git was not found: sync is disabled for this ledger".to_owned()));
    }
    if !Repo::new(&root).is_repository() {
        return Err(AppError::Invalid(format!(
            "ledger {} is not a git repository: it does not sync",
            info.name
        )));
    }
    let mut report = SyncReport {
        schema: "rs-tickets.sync/v1",
        ledger: info.name.clone(),
        status: "ok",
        ..SyncReport::default()
    };
    let Some(mut lock) = SyncLock::acquire(&root)? else {
        fs::write(local(&root).join(AGAIN_FILE), b"")?;
        append_log(&root, "busy", "another sync holds the lock; asked it to go round once more");
        report.status = "busy";
        return Ok(report);
    };
    let again = local(&root).join(AGAIN_FILE);
    let mut opened: Option<Store> = None;
    let mut inbox_failed = false;
    let mut import_failure_recorded = false;
    let result = (|| -> AppResult<()> {
        let store = opened.insert(Store::open(database)?);
        store.set_names(names.clone());
        if import_inbox {
            let inbox = store.import_inbox_locked(&root, &info.name, &lock, &crate::import::record::CommandDefaults::default(), false, actor);
            if let Err(error) = record_inbox_point_changes(&root, &lock, store.take_point_notices()) {
                append_log(&root, "inbox-points", &error.to_string());
            }
            let inbox = match inbox {
                Ok(inbox) => inbox,
                Err(error) => {
                    record_failure(&root, &format!("{INBOX_FAILURE_PREFIX}{error}"));
                    import_failure_recorded = true;
                    return Err(error);
                }
            };
            inbox_failed = inbox.failed();
        }
        loop {
            report.rounds += 1;
            match round(store, &root, &mut report, actor) {
                Ok(()) => record_success(&root, &report.summary()),
                Err(error) => {
                    record_failure(&root, &error.to_string());
                    return Err(error);
                }
            }
            if report.rounds >= MAX_ROUNDS {
                return Ok(());
            }
            if again.exists() {
                fs::remove_file(&again)?;
                continue;
            }
            // A sync that found the lock taken after the check above but before the lock is
            // released would leave its request unanswered: release, look once more, and take the
            // lock again if nobody else has.
            drop(lock);
            if !again.exists() {
                return Ok(());
            }
            match SyncLock::acquire(&root)? {
                Some(taken) => {
                    lock = taken;
                    fs::remove_file(&again)?;
                }
                // The process that holds it now goes round itself.
                None => return Ok(()),
            }
        }
    })();
    record_rekeys(&root, &report.rekeyed, background);
    if (report.imported_groups > 0 || !report.rekeyed.is_empty())
        && let Some(store) = &opened
        && let Err(error) = crate::snapshot::write_configured(store)
    {
        append_log(&root, "snapshot-failed", &error.to_string());
    }
    match result {
        Ok(()) => {
            if inbox_failed {
                record_failure(&root, &format!("{INBOX_FAILURE_PREFIX}one or more files were rejected"));
            }
            Ok(report)
        }
        Err(error) => {
            // Opening the database can fail before any round; record that too.
            if report.rounds == 0 && !import_failure_recorded {
                record_failure(&root, &error.to_string());
            }
            Err(error)
        }
    }
}

/// Renumbers what this replica lost after an import (05 §6.2) and commits the renumbering, so that
/// the round pushes it.
fn rekey_and_commit(store: &mut Store, root: &Path, report: &mut SyncReport, actor: &str) -> AppResult<()> {
    let rekeyed = store.rekey_losers(actor)?;
    if rekeyed.is_empty() {
        return Ok(());
    }
    let writes = store.take_ledger_writes();
    if let CommitOutcome::Failed(message) = commit_writes(root, &writes) {
        // The group is in the log; the next round's commit of leftovers commits it.
        append_log(root, "commit-failed", &message);
    }
    report.rekeyed.extend(rekeyed);
    Ok(())
}

fn round(store: &mut Store, root: &Path, report: &mut SyncReport, actor: &str) -> AppResult<()> {
    let replica = own_replica(store)?;
    let repo = Repo::new(root).with_identity(replica.as_deref().unwrap_or("local"));
    report.remote = remote_url(&repo)?.is_some();
    let mut incoming = if report.remote { fetch_checked_main(&repo)? } else { None };
    if let Some(replica) = &replica
        && commit_leftovers(&repo, root, replica)?
    {
        report.committed_pending = true;
    }
    if !report.remote {
        report.imported_groups += store.catch_up_ledger()?;
        rekey_and_commit(store, root, report, actor)?;
        // A renumbering commit is a write like any other; without a remote, committing is all.
        return Ok(());
    }
    for attempt in 1..=MAX_PUSH_ATTEMPTS {
        report.imported_groups += merge_catch_up(store, &repo, incoming.as_deref())?;
        rekey_and_commit(store, root, report, actor)?;
        let ahead = unpushed(&repo, incoming.is_some())?;
        if ahead == 0 {
            return Ok(());
        }
        report.push_attempts += 1;
        match repo.run(&["push", "-q", "origin", "HEAD:refs/heads/main"])? {
            Ok(_) => {
                report.pushed_commits += ahead;
                return Ok(());
            }
            Err(failure) if lost_race(&failure) && attempt < MAX_PUSH_ATTEMPTS => incoming = fetch_checked_main(&repo)?,
            Err(failure) => {
                return Err(AppError::Invalid(if lost_race(&failure) {
                    format!("the push was rejected {MAX_PUSH_ATTEMPTS} times: {}", failure.message())
                } else {
                    failure.message()
                }));
            }
        }
    }
    Ok(())
}

fn fetch_checked_main(repo: &Repo) -> AppResult<Option<String>> {
    repo.check(&["fetch", "-q", "origin"])?;
    checked_remote_main(repo)
}

fn checked_remote_main(repo: &Repo) -> AppResult<Option<String>> {
    if !repo.succeeds(&["rev-parse", "-q", "--verify", REMOTE_BRANCH])? {
        return Ok(None);
    }
    let commit = repo.commit_id(REMOTE_BRANCH)?;
    repo.check_ledger_tree(&commit)?;
    Ok(Some(commit))
}

fn merge_catch_up(store: &mut Store, repo: &Repo, incoming: Option<&str>) -> AppResult<usize> {
    if let Some(commit) = incoming {
        merge(repo, commit)?;
    }
    store.catch_up_ledger()
}

/// Retries the fetch and merge after an inbox claim loses a push race.
pub(crate) fn fetch_merge_catch_up(store: &mut Store, repo: &Repo) -> AppResult<usize> {
    let incoming = fetch_checked_main(repo)?;
    merge_catch_up(store, repo, incoming.as_deref())
}

/// Performs the pre-import part of a sync round while an inbox caller holds [`SyncLock`].
pub(crate) fn prepare_inbox_locked(store: &mut Store, root: &Path, skip_fetch: bool) -> AppResult<Repo> {
    let replica = own_replica(store)?;
    let repo = Repo::new(root).with_identity(replica.as_deref().unwrap_or("local"));
    let incoming = if skip_fetch { None } else { fetch_checked_main(&repo)? };
    if let Some(replica) = &replica {
        commit_leftovers(&repo, root, replica)?;
    }
    merge_catch_up(store, &repo, incoming.as_deref())?;
    Ok(repo)
}

/// Merges the fetched `main`. Every machine writes only its own directory, so a conflict means
/// that someone wrote into another machine's directory: the merge is aborted, the work tree left as
/// it was, and the sync fails. Nothing is resolved automatically.
fn merge(repo: &Repo, commit: &str) -> AppResult<()> {
    match run_waiting_for_index(repo, &["merge", "-q", "--no-edit", "--no-verify", commit])? {
        Ok(_) => Ok(()),
        Err(failure) => {
            if repo.succeeds(&["rev-parse", "-q", "--verify", "MERGE_HEAD"])? {
                let aborted = repo.run(&["merge", "--abort"])?;
                let mut message = format!(
                    "merge conflict with origin/main (someone wrote into another machine's directory under ops/); the merge was aborted and nothing was changed: {}",
                    failure.message()
                );
                if let Err(abort) = aborted {
                    message.push_str(&format!("; aborting the merge failed too: {}", abort.message()));
                }
                Err(AppError::Invalid(message))
            } else {
                Err(failure.into())
            }
        }
    }
}

/// A push that another machine's push got ahead of: rejected as not a fast-forward, or refused by
/// the remote because the branch moved while the push was under way.
pub(crate) fn lost_race(failure: &GitFailure) -> bool {
    let text = &failure.stderr;
    text.contains("[rejected]")
        || (text.contains("[remote rejected]")
            && (text.contains("failed to update ref") || text.contains("cannot lock ref") || text.contains("incorrect old value")))
}

/// Commits on `HEAD` that the remote's `main` lacks (all of them when the remote has no `main`).
fn unpushed(repo: &Repo, tracked: bool) -> AppResult<u64> {
    let range = format!("{REMOTE_BRANCH}..HEAD");
    let args: [&str; 3] = if tracked {
        ["rev-list", "--count", &range]
    } else {
        ["rev-list", "--count", "HEAD"]
    };
    let count = repo.check(&args)?;
    count
        .trim()
        .parse()
        .map_err(|_| AppError::Internal(format!("git rev-list --count printed {count:?}")))
}

// --- background sync -----------------------------------------------------------------------

/// Starts `rs-tickets sync --background <selector>` detached from this process (05 §7.2) when the
/// ledger has a remote, `[sync] auto` is not false, and `RS_TICKETS_NO_AUTO_SYNC` is not set. The
/// child's standard streams are null; this process does not wait for it. Returns whether it was
/// started.
pub fn spawn_background(root: &Path, selector: &[OsString]) -> bool {
    spawn_background_command(root, selector, false)
}

/// Starts one detached `rs-tickets sync --background --import-inbox <selector>` process. The
/// child performs the inbox import and following push while holding the sync lock.
pub fn spawn_background_importing_inbox(root: &Path, selector: &[OsString]) -> bool {
    spawn_background_command(root, selector, true)
}

fn spawn_background_command(root: &Path, selector: &[OsString], import_inbox: bool) -> bool {
    if !auto_sync(root) || !crate::git::available() {
        return false;
    }
    let repo = Repo::new(root);
    if !repo.is_repository() || !matches!(remote_url(&repo), Ok(Some(_))) {
        return false;
    }
    let Ok(executable) = std::env::current_exe() else {
        return false;
    };
    let mut command = std::process::Command::new(executable);
    command.args(["sync", "--background"]);
    if import_inbox {
        command.arg("--import-inbox");
    }
    command
        .args(selector)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    match command.spawn() {
        Ok(_child) => true,
        Err(error) => {
            append_log(root, "spawn-failed", &error.to_string());
            false
        }
    }
}

// --- the fetch before a create -----------------------------------------------------------

/// Before a create (05 §6.1): when the ledger syncs by itself and has a remote, fetches, merges and
/// imports what the other machines pushed, so that the new issue or sprint takes a number above
/// theirs. The fetch is cut at `[sync] create_fetch_timeout_ms`; when another sync holds the lock,
/// nothing is fetched. Whatever happens, the create goes ahead: the outcome is only written to
/// `sync.log`. Returns the number of groups imported.
pub fn fetch_before_create(store: &mut Store) -> usize {
    let Some(root) = store.ledger_root().map(Path::to_owned) else {
        return 0;
    };
    if !auto_sync(&root) || !crate::git::available() {
        return 0;
    }
    let replica = own_replica(store).ok().flatten();
    let repo = Repo::new(&root).with_identity(replica.as_deref().unwrap_or("local"));
    if !repo.is_repository() || !matches!(remote_url(&repo), Ok(Some(_))) {
        return 0;
    }
    let limit = create_fetch_timeout(&root);
    let deadline = std::time::Instant::now() + limit;
    let result = (|| -> AppResult<Option<usize>> {
        let Some(_lock) = SyncLock::acquire(&root)? else {
            append_log(&root, "prefetch-skipped", "another sync holds the lock");
            return Ok(None);
        };
        match repo.run_until(&["fetch", "-q", "origin"], deadline)? {
            None => {
                append_log(
                    &root,
                    "prefetch-timeout",
                    &format!("the fetch before a create took longer than {} ms; created without it", limit.as_millis()),
                );
                return Ok(None);
            }
            Some(Err(failure)) => return Err(failure.into()),
            Some(Ok(_)) => {}
        }
        let incoming = checked_remote_main(&repo)?;
        Ok(Some(merge_catch_up(store, &repo, incoming.as_deref())?))
    })();
    match result {
        Ok(Some(imported)) => {
            append_log(&root, "prefetch", &format!("imported {imported} groups before a create"));
            imported
        }
        Ok(None) => 0,
        Err(error) => {
            append_log(&root, "prefetch-failed", &error.to_string());
            0
        }
    }
}

// --- sync status ---------------------------------------------------------------------------

/// What the TUI shows of a ledger's sync (05 §7.4): commits the remote lacks (`None` without git
/// or a remote) and whether the last sync failed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SyncGlance {
    pub unpushed: Option<u64>,
    pub failing: bool,
    /// Whether the current failure came from the TUI's background inbox import.
    pub inbox_failing: bool,
}

/// [`SyncGlance`] of a ledger, from `sync-state.json` and one `git rev-list`.
pub fn glance(root: &Path) -> SyncGlance {
    let state = read_state(root);
    let failing = state.failing;
    let inbox_failing = failing
        && state
            .last_failure
            .as_ref()
            .is_some_and(|failure| failure.message.starts_with(INBOX_FAILURE_PREFIX));
    let unpushed = (|| -> Option<u64> {
        if !crate::git::available() {
            return None;
        }
        let repo = Repo::new(root);
        if !repo.is_repository() || remote_url(&repo).ok().flatten().is_none() {
            return None;
        }
        let tracked = repo.succeeds(&["rev-parse", "-q", "--verify", REMOTE_BRANCH]).ok()?;
        unpushed(&repo, tracked).ok()
    })();
    SyncGlance {
        unpushed,
        failing,
        inbox_failing,
    }
}

#[derive(Debug, Serialize)]
pub struct ReplicaRow {
    pub replica: String,
    pub host: Option<String>,
    pub created_at: Option<String>,
    /// The last HLC of the replica this database has applied (for its own replica, the last it
    /// issued).
    pub last_hlc: Option<String>,
    pub own: bool,
}

#[derive(Debug, Serialize)]
pub struct StatusReport {
    pub schema: &'static str,
    pub ledger: String,
    pub git: bool,
    pub remote: Option<String>,
    /// Commits not on the remote's `main`; null without a remote.
    pub unpushed: Option<u64>,
    pub last_success: Option<SyncEvent>,
    pub last_failure: Option<SyncEvent>,
    pub failing: bool,
    pub replicas: Vec<ReplicaRow>,
    /// The latest renumberings (05 §6.2, step 5), newest last.
    pub recent_rekeys: Vec<RekeyRecord>,
}

/// `sync status` (05 §7.3).
pub fn status(store: &Store) -> AppResult<StatusReport> {
    let root = store
        .ledger_root()
        .map(Path::to_owned)
        .ok_or_else(|| crate::commands::not_a_ledger("sync status"))?;
    let info = super::ledger::read_ledger(&root)?;
    let repo = Repo::new(&root);
    let git = crate::git::available() && repo.is_repository();
    let (remote, unpushed) = if git {
        match remote_url(&repo)? {
            Some(url) => {
                let tracked = repo.succeeds(&["rev-parse", "-q", "--verify", REMOTE_BRANCH])?;
                (Some(url), Some(unpushed(&repo, tracked)?))
            }
            None => (None, None),
        }
    } else {
        (None, None)
    };
    let state = read_state(&root);
    let own = store
        .connection()
        .query_row("SELECT replica_id,last_hlc FROM local_replica WHERE id=1", [], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .optional()?;
    let mut replicas = Vec::new();
    let mut directories = match fs::read_dir(root.join("ops")) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect(),
        Err(_) => Vec::new(),
    };
    directories.sort();
    for directory in directories {
        let replica = directory.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let document = fs::read_to_string(directory.join(crate::sync::REPLICA_INFO_FILE))
            .ok()
            .and_then(|text| text.parse::<toml_edit::DocumentMut>().ok());
        let field = |key: &str| {
            document
                .as_ref()
                .and_then(|document| document.get(key))
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        };
        let is_own = own.as_ref().is_some_and(|(id, _)| *id == replica);
        let last_hlc = if is_own {
            own.as_ref().and_then(|(_, last)| last.clone())
        } else {
            store
                .connection()
                .query_row("SELECT last_hlc FROM replica_state WHERE replica_id=?1", [&replica], |row| row.get(0))
                .optional()?
        };
        replicas.push(ReplicaRow {
            host: field("host"),
            created_at: field("created_at"),
            replica,
            last_hlc,
            own: is_own,
        });
    }
    Ok(StatusReport {
        schema: "rs-tickets.sync-status/v1",
        ledger: info.name,
        git,
        remote,
        unpushed,
        last_success: state.last_success,
        last_failure: state.last_failure,
        failing: state.failing,
        replicas,
        recent_rekeys: state.recent_rekeys,
    })
}
