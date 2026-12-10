//! Synchronizing a ledger through git (05 §7): the local commit after every write, `sync`
//! (fetch → merge → apply → push), the background sync, its lock, and `sync status`.
//!
//! ```text
//! <ledger>/local/sync.lock        OS file lock held by the process that syncs
//! <ledger>/local/sync.again       "go round once more", left by a sync that found the lock taken
//! <ledger>/local/sync.log         one line per sync round, commit failure, or busy start
//! <ledger>/local/sync-state.json  last success and last failure
//! <ledger>/local/config.toml      [sync] auto = false turns the background sync off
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

fn local(root: &Path) -> PathBuf {
    root.join("local")
}

fn wall_clock() -> String {
    crate::clock::format_timestamp(chrono::Utc::now())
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

/// `local/sync-state.json`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SyncState {
    pub last_success: Option<SyncEvent>,
    pub last_failure: Option<SyncEvent>,
    /// Whether the last sync failed (its failure is newer than the last success).
    #[serde(default)]
    pub failing: bool,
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

fn remote_url(repo: &Repo) -> AppResult<Option<String>> {
    Ok(repo.run(&["remote", "get-url", "origin"])?.ok().map(|url| url.trim().to_owned()))
}

fn own_replica(store: &Store) -> AppResult<Option<String>> {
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
    /// Whether writes left uncommitted were committed first.
    pub committed_pending: bool,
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
/// then goes round — commit what was left, fetch, merge, apply the new groups, push, and from the
/// fetch again when the push lost a race (at most 3 pushes) — once more whenever `sync.again`
/// appeared meanwhile (at most 5 rounds). Every round is recorded in `sync.log` and
/// `sync-state.json`; a failure is also returned as the error.
pub fn sync(database: &Path) -> AppResult<SyncReport> {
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
    let result = (|| -> AppResult<()> {
        let mut store = Store::open(database)?;
        loop {
            report.rounds += 1;
            match round(&mut store, &root, &mut report) {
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
    match result {
        Ok(()) => Ok(report),
        Err(error) => {
            // Opening the database can fail before any round; record that too.
            if report.rounds == 0 {
                record_failure(&root, &error.to_string());
            }
            Err(error)
        }
    }
}

fn round(store: &mut Store, root: &Path, report: &mut SyncReport) -> AppResult<()> {
    let replica = own_replica(store)?;
    let repo = Repo::new(root).with_identity(replica.as_deref().unwrap_or("local"));
    if let Some(replica) = &replica
        && commit_leftovers(&repo, root, replica)?
    {
        report.committed_pending = true;
    }
    if remote_url(&repo)?.is_none() {
        report.remote = false;
        report.imported_groups += store.catch_up_ledger()?;
        return Ok(());
    }
    report.remote = true;
    for attempt in 1..=MAX_PUSH_ATTEMPTS {
        repo.check(&["fetch", "-q", "origin"])?;
        let tracked = repo.succeeds(&["rev-parse", "-q", "--verify", REMOTE_BRANCH])?;
        if tracked {
            merge(&repo)?;
        }
        report.imported_groups += store.catch_up_ledger()?;
        let ahead = unpushed(&repo, tracked)?;
        if ahead == 0 {
            return Ok(());
        }
        report.push_attempts += 1;
        match repo.run(&["push", "-q", "origin", "HEAD:refs/heads/main"])? {
            Ok(_) => {
                report.pushed_commits += ahead;
                return Ok(());
            }
            Err(failure) if lost_race(&failure) && attempt < MAX_PUSH_ATTEMPTS => {}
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

/// Merges the fetched `main`. Every machine writes only its own directory, so a conflict means
/// that someone wrote into another machine's directory: the merge is aborted, the work tree left as
/// it was, and the sync fails. Nothing is resolved automatically.
fn merge(repo: &Repo) -> AppResult<()> {
    match run_waiting_for_index(repo, &["merge", "-q", "--no-edit", "--no-verify", REMOTE_BRANCH])? {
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
fn lost_race(failure: &GitFailure) -> bool {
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
    if std::env::var_os(NO_AUTO_SYNC).is_some_and(|value| !value.is_empty() && value != "0") {
        return false;
    }
    if !auto_enabled(root) || !crate::git::available() {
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
    command
        .args(["sync", "--background"])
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

// --- sync status ---------------------------------------------------------------------------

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
    })
}
