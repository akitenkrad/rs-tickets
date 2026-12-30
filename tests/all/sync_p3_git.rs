//! P3: git synchronization (`store init --remote`, `store clone`, the local commit of every write,
//! `sync`, the background sync, the lock, `sync status`).
//!
//! The remote is a bare repository in a temporary directory; no network is used. Every git that
//! runs here (the test's own and the ones rs-tickets starts) reads an empty global configuration
//! and no system configuration, so the user's settings do not leak in. `HOME` (and `APPDATA` on
//! Windows) points at a temporary directory per machine, and automatic background syncs are off
//! except in the test that checks them.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde_json::Value;
use tempfile::{TempDir, tempdir};

use super::support::{NOW, set_test_time_zone};
use super::sync_test_env::{data_dir, git_config, isolate, isolate_git};

/// A bare repository standing in for GitHub, and the empty git configuration every git reads.
pub(super) struct Remote {
    pub(super) dir: TempDir,
}

impl Remote {
    pub(super) fn new() -> Self {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("gitconfig"), "").unwrap();
        let remote = Self { dir };
        let bare = remote.bare();
        ok(&remote.git(remote.dir.path(), &["init", "--bare", "-q", &bare.display().to_string()]));
        remote
    }

    pub(super) fn bare(&self) -> PathBuf {
        self.dir.path().join("remote.git")
    }

    pub(super) fn url(&self) -> String {
        self.bare().display().to_string()
    }

    pub(super) fn config(&self) -> PathBuf {
        self.dir.path().join("gitconfig")
    }

    /// The test's own git, with an identity of its own.
    pub(super) fn git(&self, dir: &Path, args: &[&str]) -> Output {
        let mut command = Command::new("git");
        command.current_dir(dir).args(args);
        isolate_git(&mut command, &self.config());
        command
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid");
        command.output().unwrap()
    }

    /// Number of commits on the remote's `main` (0 when it has none).
    pub(super) fn commits(&self) -> u64 {
        let output = self.git(&self.bare(), &["rev-list", "--count", "refs/heads/main"]);
        if !output.status.success() {
            return 0;
        }
        String::from_utf8_lossy(&output.stdout).trim().parse().unwrap()
    }
}

/// One machine: its own home and data directory.
pub(super) struct Machine {
    pub(super) home: TempDir,
}

impl Machine {
    pub(super) fn new(_remote: &Remote) -> Self {
        Self { home: tempdir().unwrap() }
    }

    pub(super) fn data(&self) -> PathBuf {
        data_dir(self.home.path())
    }

    pub(super) fn ledger(&self, name: &str) -> PathBuf {
        self.data().join("stores").join(name)
    }

    pub(super) fn database(&self, name: &str) -> PathBuf {
        self.ledger(name).join("local").join("tickets.db")
    }

    pub(super) fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
        command.arg("--json").args(args).env("RS_TICKETS_NOW", NOW);
        isolate(&mut command, self.home.path());
        set_test_time_zone(&mut command);
        command
    }

    pub(super) fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    pub(super) fn on(&self, name: &str, args: &[&str]) -> Output {
        let mut all = vec!["--store", name];
        all.extend_from_slice(args);
        self.run(&all)
    }

    pub(super) fn ok(&self, name: &str, args: &[&str]) -> Value {
        json(&self.on(name, args))
    }

    pub(super) fn init(&self, name: &str, remote: Option<&Remote>) -> Value {
        let url = remote.map(Remote::url);
        let mut args = vec!["store", "init", name];
        if let Some(url) = &url {
            args.extend(["--remote", url.as_str()]);
        }
        json(&self.run(&args))
    }

    pub(super) fn clone_from(&self, name: &str, remote: &Remote) -> Value {
        json(&self.run(&["store", "clone", name, &remote.url()]))
    }

    pub(super) fn sync(&self, name: &str) -> Value {
        self.ok(name, &["sync"])
    }

    pub(super) fn git(&self, name: &str, args: &[&str]) -> Output {
        let mut command = Command::new("git");
        command.current_dir(self.ledger(name)).args(args);
        isolate_git(&mut command, &git_config(self.home.path()));
        command.output().unwrap()
    }

    pub(super) fn git_text(&self, name: &str, args: &[&str]) -> String {
        let output = self.git(name, args);
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    pub(super) fn commits(&self, name: &str) -> u64 {
        self.git_text(name, &["rev-list", "--count", "HEAD"]).parse().unwrap()
    }

    pub(super) fn replica(&self, name: &str) -> String {
        Connection::open(self.database(name))
            .unwrap()
            .query_row("SELECT replica_id FROM local_replica", [], |row| row.get(0))
            .unwrap()
    }

    pub(super) fn canonical(&self, name: &str) -> String {
        let connection = Connection::open(self.database(name)).unwrap();
        rs_tickets::store::sqlite_canonical_json(&connection).unwrap()
    }

    pub(super) fn assert_verified(&self, name: &str) {
        let output = self.on(name, &["sync", "verify"]);
        let value: Value =
            serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("verify printed no JSON: {}", String::from_utf8_lossy(&output.stderr)));
        assert_eq!(output.status.code(), Some(0), "{value}");
        assert_eq!(value["same"], true, "{value}");
    }
}

pub(super) fn ok(output: &Output) {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
}

pub(super) fn json(output: &Output) -> Value {
    ok(output);
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)))
}

pub(super) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

pub(super) fn create(machine: &Machine, name: &str, summary: &str) -> String {
    machine.ok(name, &["create", "--project", "DEMO", "--type", "Task", "--summary", summary])["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub(super) fn summaries(machine: &Machine, name: &str) -> Vec<String> {
    let value = machine.ok(name, &["list"]);
    let mut summaries = value["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["summary"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    summaries.sort();
    summaries
}

/// Waits for `condition` for at most `limit`.
pub(super) fn wait_for(limit: Duration, mut condition: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < limit {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    condition()
}

#[test]
fn two_machines_write_and_converge_through_a_bare_remote() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    let b = Machine::new(&remote);
    let report = a.init("personal", Some(&remote));
    assert_eq!(report["git"]["pushed"], true, "{report}");
    assert_eq!(remote.commits(), 1);

    a.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    create(&a, "personal", "from a");
    let synced = a.sync("personal");
    assert_eq!(synced["status"], "ok", "{synced}");
    assert_eq!(synced["pushed_commits"], 2, "{synced}");

    let cloned = b.clone_from("personal", &remote);
    assert_eq!(cloned["ledger_id"], report["ledger_id"], "{cloned}");
    assert_eq!(summaries(&b, "personal"), ["from a"]);

    create(&b, "personal", "from b");
    create(&a, "personal", "again from a");
    let b_synced = b.sync("personal");
    assert_eq!(b_synced["imported_groups"], 0, "{b_synced}");
    let a_synced = a.sync("personal");
    assert_eq!(a_synced["imported_groups"], 1, "{a_synced}");
    let b_synced = b.sync("personal");
    // Both took key DEMO-2 offline; if A's issue lost it, A's sync renumbered it (P4, 05 §6.2) and
    // B imports that renumbering too.
    let a_rekeys = a_synced["rekeyed"].as_array().map_or(0, Vec::len);
    assert_eq!(b_synced["imported_groups"], 1 + a_rekeys, "{b_synced}");
    // B's sync may have renumbered B's issue (P4, 05 §6.2): A takes that in too, so that neither
    // side has operations the other lacks.
    a.sync("personal");

    let expected = ["again from a", "from a", "from b"];
    assert_eq!(summaries(&a, "personal"), expected);
    assert_eq!(summaries(&b, "personal"), expected);
    a.assert_verified("personal");
    b.assert_verified("personal");
    assert_eq!(a.canonical("personal"), b.canonical("personal"));
    assert_ne!(a.replica("personal"), b.replica("personal"));
}

#[test]
fn a_push_that_lost_the_race_is_retried_from_the_fetch() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    let b = Machine::new(&remote);
    a.init("personal", Some(&remote));
    a.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    a.sync("personal");
    b.clone_from("personal", &remote);

    // Both write without syncing.
    create(&a, "personal", "a wrote");
    create(&b, "personal", "b wrote");

    // A pushes after B has fetched but before B pushes: B's pre-push hook pushes A's commit the
    // first time it runs, so that B's first push is rejected. A hook is the only way to put a push
    // between B's fetch and B's push deterministically: a push made before B's sync is fetched by
    // it, and B's first push then succeeds. The hook is plain POSIX sh with `/` paths and LF line
    // ends, which Git for Windows runs with its own sh; the file needs no executable bit there.
    let marker = remote.dir.path().join("raced");
    let a_root = a.ledger("personal").display().to_string().replace('\\', "/");
    let marker_text = marker.display().to_string().replace('\\', "/");
    let hook = b.ledger("personal").join(".git").join("hooks").join("pre-push");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(
        &hook,
        format!(
            "#!/bin/sh\nif [ ! -f '{marker_text}' ]; then\n  echo raced > '{marker_text}'\n  unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE\n  git -C '{a_root}' push -q origin main || exit 1\nfi\nexit 0\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let synced = b.sync("personal");
    assert!(marker.exists(), "the hook did not run: {synced}");
    assert_eq!(synced["status"], "ok", "{synced}");
    assert_eq!(synced["push_attempts"], 2, "{synced}");
    assert_eq!(synced["imported_groups"], 1, "{synced}");
    a.sync("personal");
    // A's sync may have renumbered A's issue (P4, 05 §6.2): B takes that in too, so that neither
    // side has operations the other lacks.
    b.sync("personal");

    let expected = ["a wrote", "b wrote"];
    assert_eq!(summaries(&a, "personal"), expected);
    assert_eq!(summaries(&b, "personal"), expected);
    a.assert_verified("personal");
    b.assert_verified("personal");
    assert_eq!(a.canonical("personal"), b.canonical("personal"));
}

#[test]
fn an_unreachable_remote_is_recorded_and_warned_about_until_a_sync_succeeds() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    a.init("personal", Some(&remote));
    a.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    a.sync("personal");
    let quiet = a.on("personal", &["list"]);
    ok(&quiet);
    assert_eq!(stderr(&quiet), "");

    let away = remote.dir.path().join("away.git");
    fs::rename(remote.bare(), &away).unwrap();
    create(&a, "personal", "offline");
    let failed = a.on("personal", &["sync"]);
    assert!(!failed.status.success(), "{}", String::from_utf8_lossy(&failed.stdout));
    let state: Value = serde_json::from_str(&fs::read_to_string(a.ledger("personal").join("local").join("sync-state.json")).unwrap()).unwrap();
    assert!(state["last_failure"]["message"].is_string(), "{state}");
    let log = fs::read_to_string(a.ledger("personal").join("local").join("sync.log")).unwrap();
    assert!(log.lines().last().unwrap().contains("fail"), "{log}");

    let warned = a.on("personal", &["list"]);
    let value: Value = serde_json::from_slice(&warned.stdout).unwrap();
    assert_eq!(value["issues"].as_array().unwrap().len(), 1);
    let warning = stderr(&warned);
    assert_eq!(warning.lines().count(), 1, "{warning}");
    assert!(warning.contains("sync"), "{warning}");

    fs::rename(&away, remote.bare()).unwrap();
    let synced = a.sync("personal");
    assert_eq!(synced["status"], "ok", "{synced}");
    assert_eq!(synced["pushed_commits"], 1, "{synced}");
    let quiet = a.on("personal", &["list"]);
    ok(&quiet);
    assert_eq!(stderr(&quiet), "");
    let status = a.ok("personal", &["sync", "status"]);
    assert_eq!(status["failing"], false, "{status}");
    assert_eq!(status["unpushed"], 0, "{status}");
}

#[test]
fn a_sync_that_finds_the_lock_taken_asks_the_holder_for_another_round() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    a.init("personal", Some(&remote));
    let local = a.ledger("personal").join("local");
    let again = local.join("sync.again");

    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(local.join("sync.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let busy = a.sync("personal");
    assert_eq!(busy["status"], "busy", "{busy}");
    assert!(again.exists());
    lock.unlock().unwrap();
    drop(lock);

    // The next process that holds the lock sees the request and goes round once more.
    let synced = a.sync("personal");
    assert_eq!(synced["status"], "ok", "{synced}");
    assert_eq!(synced["rounds"], 2, "{synced}");
    assert!(!again.exists());
    let synced = a.sync("personal");
    assert_eq!(synced["rounds"], 1, "{synced}");
}

#[test]
fn a_write_starts_a_background_sync_that_pushes_without_holding_up_the_command() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    a.init("personal", Some(&remote));
    a.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    assert_eq!(remote.commits(), 1);

    let mut command = a.command(&[
        "--store",
        "personal",
        "create",
        "--project",
        "DEMO",
        "--type",
        "Task",
        "--summary",
        "pushed",
    ]);
    command.env_remove("RS_TICKETS_NO_AUTO_SYNC");
    let started = Instant::now();
    let output = command.output().unwrap();
    let elapsed = started.elapsed();
    json(&output);
    assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");

    assert!(
        wait_for(Duration::from_secs(60), || remote.commits() == 3),
        "the background sync did not push: {} commits",
        remote.commits()
    );
    // Wait for the background process to finish before the temporary directories go away.
    let lock = a.ledger("personal").join("local").join("sync.lock");
    assert!(wait_for(Duration::from_secs(60), || {
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock)
            .is_ok_and(|file| file.try_lock().is_ok())
    }));
    let state = a.ledger("personal").join("local").join("sync-state.json");
    assert!(wait_for(Duration::from_secs(10), || state.exists()));

    // Turned off in local/config.toml, no background sync starts.
    fs::write(a.ledger("personal").join("local").join("config.toml"), "[sync]\nauto = false\n").unwrap();
    let mut command = a.command(&[
        "--store",
        "personal",
        "create",
        "--project",
        "DEMO",
        "--type",
        "Task",
        "--summary",
        "kept",
    ]);
    command.env_remove("RS_TICKETS_NO_AUTO_SYNC");
    json(&command.output().unwrap());
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(remote.commits(), 3);
}

#[test]
fn every_write_in_a_ledger_is_committed_by_rs_tickets() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    let b = Machine::new(&remote);
    a.init("personal", Some(&remote));
    assert_eq!(a.commits("personal"), 1);
    let replica = a.replica("personal");
    assert_eq!(
        a.git_text("personal", &["ls-files", &format!("ops/{replica}/replica.toml")]),
        format!("ops/{replica}/replica.toml")
    );

    a.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    assert_eq!(a.commits("personal"), 2);
    create(&a, "personal", "one");
    assert_eq!(a.commits("personal"), 3);
    a.ok("personal", &["list"]);
    assert_eq!(a.commits("personal"), 3);
    assert_eq!(a.git_text("personal", &["status", "--porcelain"]), "");
    assert_eq!(
        a.git_text("personal", &["log", "-1", "--format=%an <%ae> | %cn <%ce>"]),
        format!("rs-tickets <{replica}@rs-tickets.invalid> | rs-tickets <{replica}@rs-tickets.invalid>")
    );
    assert!(a.git_text("personal", &["log", "-1", "--format=%s"]).contains("DEMO-1"));

    // A clone gets an identity of its own on its first write, and commits its replica.toml with it.
    a.sync("personal");
    b.clone_from("personal", &remote);
    let before = b.commits("personal");
    create(&b, "personal", "two");
    assert_eq!(b.commits("personal"), before + 1);
    let own = b.replica("personal");
    assert_ne!(own, replica);
    let files = b.git_text("personal", &["show", "--name-only", "--format=", "HEAD"]);
    let mut files = files.lines().collect::<Vec<_>>();
    files.sort_unstable();
    assert_eq!(files, [format!("ops/{own}/2026-12.jsonl"), format!("ops/{own}/replica.toml")]);
    let toml = fs::read_to_string(b.ledger("personal").join("ops").join(&own).join("replica.toml")).unwrap();
    assert!(toml.contains(&format!("replica_id = \"{own}\"")), "{toml}");
    assert!(toml.contains("host = "), "{toml}");
    assert!(toml.contains("created_at = "), "{toml}");
}

#[test]
fn sync_status_counts_unpushed_commits_and_lists_known_replicas() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    let b = Machine::new(&remote);
    a.init("personal", Some(&remote));
    a.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    create(&a, "personal", "one");
    let status = a.ok("personal", &["sync", "status"]);
    assert_eq!(status["remote"], remote.url(), "{status}");
    assert_eq!(status["unpushed"], 2, "{status}");
    assert_eq!(status["last_success"]["message"], "pushed the new ledger", "{status}");
    assert!(status["last_failure"].is_null(), "{status}");
    let replicas = status["replicas"].as_array().unwrap();
    assert_eq!(replicas.len(), 1, "{status}");
    assert_eq!(replicas[0]["replica"], a.replica("personal"));
    assert_eq!(replicas[0]["own"], true);
    assert!(replicas[0]["host"].is_string(), "{status}");
    assert!(replicas[0]["last_hlc"].is_string(), "{status}");

    a.sync("personal");
    b.clone_from("personal", &remote);
    create(&b, "personal", "two");
    b.sync("personal");
    a.sync("personal");
    let status = a.ok("personal", &["sync", "status"]);
    assert_eq!(status["unpushed"], 0, "{status}");
    assert!(status["last_success"]["at"].is_string(), "{status}");
    let replicas = status["replicas"].as_array().unwrap();
    assert_eq!(replicas.len(), 2, "{status}");
    let other = replicas.iter().find(|replica| replica["replica"] == b.replica("personal")).unwrap();
    assert_eq!(other["own"], false);
    assert!(other["last_hlc"].is_string(), "{status}");

    // Without a remote.
    let c = Machine::new(&remote);
    c.init("solo", None);
    let status = c.ok("solo", &["sync", "status"]);
    assert!(status["remote"].is_null(), "{status}");
    assert!(status["unpushed"].is_null(), "{status}");
    let synced = c.sync("solo");
    assert_eq!(synced["status"], "ok", "{synced}");
    assert_eq!(synced["remote"], false, "{synced}");
}

#[test]
fn a_merge_conflict_is_aborted_and_reported_without_touching_the_work_tree() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    a.init("personal", Some(&remote));
    a.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    a.sync("personal");
    let replica = a.replica("personal");

    // Someone writes into A's directory by hand and pushes it.
    let intruder = remote.dir.path().join("intruder");
    ok(&remote.git(
        remote.dir.path(),
        &["clone", "-q", "-b", "main", &remote.url(), &intruder.display().to_string()],
    ));
    let theirs = intruder.join("ops").join(&replica).join("2026-12.jsonl");
    let mut text = fs::read_to_string(&theirs).unwrap();
    text.push_str("{\"not\":\"an operation\"}\n");
    fs::write(&theirs, text).unwrap();
    ok(&remote.git(&intruder, &["commit", "-q", "-am", "hand edit"]));
    ok(&remote.git(&intruder, &["push", "-q", "origin", "main"]));

    create(&a, "personal", "mine");
    let file = a.ledger("personal").join("ops").join(&replica).join("2026-12.jsonl");
    let before = fs::read(&file).unwrap();
    let head = a.git_text("personal", &["rev-parse", "HEAD"]);

    let failed = a.on("personal", &["sync"]);
    assert!(!failed.status.success(), "{}", String::from_utf8_lossy(&failed.stdout));
    assert!(stderr(&failed).contains("conflict"), "{}", stderr(&failed));
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(a.git_text("personal", &["rev-parse", "HEAD"]), head);
    assert_eq!(a.git_text("personal", &["status", "--porcelain"]), "");
    assert!(!a.ledger("personal").join(".git").join("MERGE_HEAD").exists());
    assert_eq!(summaries(&a, "personal"), ["mine"]);
    let status = a.ok("personal", &["sync", "status"]);
    assert_eq!(status["failing"], true, "{status}");
}

#[test]
fn without_git_a_write_succeeds_and_warns_that_sync_is_disabled() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    a.init("personal", Some(&remote));
    let empty = tempdir().unwrap();

    let mut command = a.command(&["--store", "personal", "project", "create", "DEMO", "--name", "Demo"]);
    command.env("PATH", empty.path());
    let output = command.output().unwrap();
    json(&output);
    let warning = stderr(&output);
    assert_eq!(warning.lines().count(), 1, "{warning}");
    assert!(warning.contains("git"), "{warning}");
    assert!(warning.contains("disabled"), "{warning}");
    a.ok("personal", &["project", "show", "DEMO"]);

    let mut command = a.command(&["--store", "personal", "sync"]);
    command.env("PATH", empty.path());
    let output = command.output().unwrap();
    assert!(!output.status.success());
    assert!(stderr(&output).contains("git"), "{}", stderr(&output));

    // The write that git missed is committed by the next sync.
    let synced = a.sync("personal");
    assert_eq!(synced["committed_pending"], true, "{synced}");
    assert_eq!(a.git_text("personal", &["status", "--porcelain"]), "");
    assert_eq!(remote.commits(), 2);
}

#[test]
fn sync_and_clone_reject_committed_local_settings_before_writing_the_work_tree() {
    let remote = Remote::new();
    let source = Machine::new(&remote);
    let existing = Machine::new(&remote);
    let fresh = Machine::new(&remote);
    source.init("example", Some(&remote));
    existing.clone_from("example", &remote);
    let root = existing.ledger("example");
    let config = root.join("local/config.toml");
    let settings = "[points.suggest]\nexternal = false\n";
    fs::write(&config, settings).unwrap();
    let source_root = source.ledger("example");
    fs::write(source_root.join("local/config.toml"), "[points.suggest]\nexternal = true\n").unwrap();
    fs::write(source_root.join("incoming.txt"), "from the other ledger").unwrap();
    ok(&remote.git(&source_root, &["add", "-f", "--", "local/config.toml", "incoming.txt"]));
    ok(&remote.git(&source_root, &["commit", "-qm", "Add test files"]));
    ok(&remote.git(&source_root, &["push", "-q", "origin", "main"]));
    let incoming = source.git_text("example", &["rev-parse", "HEAD"]);
    let head = existing.git_text("example", &["rev-parse", "HEAD"]);
    let before = existing.git_text("example", &["status", "--porcelain"]);

    let output = existing.on("example", &["sync"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stderr(&output).contains("local") && stderr(&output).contains("remote"), "{output:?}");
    assert_eq!(fs::read_to_string(&config).unwrap(), settings);
    assert_eq!(existing.git_text("example", &["rev-parse", "HEAD"]), head);
    assert_eq!(existing.git_text("example", &["status", "--porcelain"]), before);
    assert!(!root.join("incoming.txt").exists());
    assert_eq!(existing.git_text("example", &["rev-parse", "origin/main"]), incoming);
    assert_eq!(
        String::from_utf8_lossy(&remote.git(&remote.bare(), &["rev-parse", "main"]).stdout).trim(),
        incoming
    );

    let output = fresh.run(&["store", "clone", "example", &remote.url()]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(stderr(&output).contains("local") && stderr(&output).contains("remote"), "{output:?}");
    assert!(!fresh.ledger("example").exists());
    assert!(!fresh.data().join("stores.toml").exists());

    ok(&remote.git(&source_root, &["rm", "-q", "--", "local/config.toml"]));
    ok(&remote.git(&source_root, &["commit", "-qm", "Remove local settings"]));
    ok(&remote.git(&source_root, &["push", "-q", "origin", "main"]));
    assert_eq!(existing.sync("example")["status"], "ok");
    assert_eq!(fs::read_to_string(&config).unwrap(), settings);
    assert_eq!(fs::read_to_string(root.join("incoming.txt")).unwrap(), "from the other ledger");
    fresh.clone_from("example", &remote);
    assert!(!fresh.ledger("example").join("local/config.toml").exists());
}

fn check_reserved_local_entry(entry: &str, mode: &str) {
    let remote = Remote::new();
    let source = Machine::new(&remote);
    let existing = Machine::new(&remote);
    let fresh = Machine::new(&remote);
    source.init("example", Some(&remote));
    existing.clone_from("example", &remote);
    existing.ok("example", &["project", "create", "PROJ", "--name", "Example"]);
    let root = source.ledger("example");
    let oid = if mode == "160000" {
        source.git_text("example", &["rev-parse", "HEAD"])
    } else {
        let fixture = root.join("test-blob");
        fs::write(&fixture, "inert test contents").unwrap();
        source.git_text("example", &["hash-object", "-w", "test-blob"])
    };
    ok(&remote.git(&root, &["update-index", "--add", "--cacheinfo", &format!("{mode},{oid},{entry}")]));
    ok(&remote.git(&root, &["commit", "-qm", "Add reserved entry"]));
    ok(&remote.git(&root, &["push", "-q", "origin", "main"]));
    let head = existing.git_text("example", &["rev-parse", "HEAD"]);
    let commits = remote.commits();
    let config = existing.ledger("example").join("local/config.toml");
    fs::write(&config, "[sync]\nauto = false\n").unwrap();

    let output = existing.on("example", &["sync"]);
    assert_eq!(output.status.code(), Some(1), "{entry} {mode}: {output:?}");
    assert!(stderr(&output).contains(entry), "{output:?}");
    assert_eq!(existing.git_text("example", &["rev-parse", "HEAD"]), head);
    assert_eq!(existing.git_text("example", &["status", "--porcelain"]), "");
    assert_eq!(fs::read_to_string(config).unwrap(), "[sync]\nauto = false\n");
    assert_eq!(remote.commits(), commits);

    let output = fresh.run(&["store", "clone", "example", &remote.url()]);
    assert_eq!(output.status.code(), Some(1), "{entry} {mode}: {output:?}");
    assert!(stderr(&output).contains(entry), "{output:?}");
    assert!(!fresh.ledger("example").exists());
    assert!(!fresh.data().join("stores.toml").exists());
}

#[test]
fn rejects_a_case_variant_regular_file() {
    check_reserved_local_entry("Local", "100644");
}

#[test]
fn rejects_a_case_variant_symlink() {
    check_reserved_local_entry("LOCAL", "120000");
}

#[test]
fn rejects_a_gitlink_at_the_reserved_path() {
    check_reserved_local_entry("local", "160000");
}

#[test]
fn verify_warns_when_head_already_tracks_local() {
    let remote = Remote::new();
    let machine = Machine::new(&remote);
    machine.init("example", None);
    let root = machine.ledger("example");
    fs::write(root.join("local/config.toml"), "[sync]\nauto = false\n").unwrap();
    ok(&remote.git(&root, &["add", "-f", "--", "local/config.toml"]));
    ok(&remote.git(&root, &["commit", "-qm", "Track local settings"]));
    let output = machine.on("example", &["sync", "verify"]);
    assert_eq!(json(&output)["same"], true);
    assert!(stderr(&output).contains("local") && stderr(&output).contains("HEAD"), "{output:?}");
}
