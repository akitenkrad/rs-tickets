//! P4: duplicate sequence numbers (05 §6). Machines that write without syncing hand out the same
//! issue keys and sprint numbers; after they sync, the losers are renumbered by the replica that
//! created them (`issue.rekey`, `sprint.rekey`), their old keys stay as aliases, and the renumbering
//! is reported.
//!
//! The remote is a bare repository in a temporary directory (as in P3); no network is used.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Output;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde_json::Value;

use super::sync_p3_git::{Machine, Remote, json, ok, stderr, wait_for};

const LEDGER: &str = "personal";

/// A time of the test day: the `RS_TICKETS_NOW` of a command, so that the order of the machines'
/// claims is fixed by their wall clocks.
fn at(minute: u32) -> String {
    format!("2026-12-02T04:{minute:02}:00.000Z")
}

fn run_at(machine: &Machine, now: &str, args: &[&str]) -> Output {
    let mut all = vec!["--store", LEDGER];
    all.extend_from_slice(args);
    let mut command = machine.command(&all);
    command.env("RS_TICKETS_NOW", now);
    command.output().unwrap()
}

fn ok_at(machine: &Machine, now: &str, args: &[&str]) -> Value {
    json(&run_at(machine, now, args))
}

fn create_at(machine: &Machine, now: &str, summary: &str) -> String {
    ok_at(machine, now, &["create", "--project", "DEMO", "--type", "Task", "--summary", summary])["key"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn sync_at(machine: &Machine, now: &str) -> Value {
    ok_at(machine, now, &["sync"])
}

/// A ledger on `count` machines: the first creates it with project DEMO and pushes, the others
/// clone it.
fn machines(count: usize) -> (Remote, Vec<Machine>) {
    let remote = Remote::new();
    let all = (0..count).map(|_| Machine::new(&remote)).collect::<Vec<_>>();
    all[0].init(LEDGER, Some(&remote));
    ok_at(&all[0], &at(0), &["project", "create", "DEMO", "--name", "Demo"]);
    sync_at(&all[0], &at(0));
    for machine in &all[1..] {
        machine.clone_from(LEDGER, &remote);
    }
    (remote, all)
}

/// Every issue as (key, summary).
fn keys(machine: &Machine) -> BTreeMap<String, String> {
    let value = machine.ok(LEDGER, &["list"]);
    value["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| (issue["key"].as_str().unwrap().to_owned(), issue["summary"].as_str().unwrap().to_owned()))
        .collect()
}

fn assert_unique_keys(machine: &Machine, expected: usize) {
    let keys = keys(machine);
    assert_eq!(keys.len(), expected, "{keys:?}");
    assert!(keys.keys().all(|key| !key.contains('~')), "{keys:?}");
}

/// uid of the issue with `summary`.
fn uid_of(machine: &Machine, summary: &str) -> String {
    Connection::open(machine.database(LEDGER))
        .unwrap()
        .query_row("SELECT uid FROM issues WHERE summary=?1", [summary], |row| row.get(0))
        .unwrap()
}

/// The operations of one replica's log as (op, target).
fn logged(machine: &Machine, replica: &str) -> Vec<(String, String)> {
    let directory = machine.ledger(LEDGER).join("ops").join(replica);
    let mut operations = Vec::new();
    for entry in fs::read_dir(&directory).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "jsonl") {
            for line in fs::read_to_string(&path).unwrap().lines() {
                let value: Value = serde_json::from_str(line).unwrap();
                operations.push((value["op"].as_str().unwrap().to_owned(), value["target"].as_str().unwrap().to_owned()));
            }
        }
    }
    operations
}

fn rekeyed(report: &Value) -> Vec<(String, String)> {
    report["rekeyed"]
        .as_array()
        .unwrap_or_else(|| panic!("no rekeyed list: {report}"))
        .iter()
        .map(|entry| (entry["old"].as_str().unwrap().to_owned(), entry["new"].as_str().unwrap().to_owned()))
        .collect()
}

fn assert_converged(machines: &[&Machine]) {
    for machine in machines {
        machine.assert_verified(LEDGER);
    }
    let first = machines[0].canonical(LEDGER);
    for machine in &machines[1..] {
        assert_eq!(machine.canonical(LEDGER), first);
    }
}

#[test]
fn fifty_issues_written_offline_on_two_machines_get_unique_keys_and_keep_their_old_keys() {
    let (_remote, all) = machines(2);
    let (a, b) = (&all[0], &all[1]);
    let mut created = BTreeMap::new();
    for index in 0..50 {
        // A writes first: every number is claimed earlier by A, and B's issues lose.
        let key = create_at(a, &at(1), &format!("a{index:02}"));
        created.insert(format!("a{index:02}"), key);
    }
    for index in 0..50 {
        let key = create_at(b, &at(2), &format!("b{index:02}"));
        created.insert(format!("b{index:02}"), key);
    }

    sync_at(a, &at(3));
    let b_sync = sync_at(b, &at(4));
    assert_eq!(rekeyed(&b_sync).len(), 50, "{b_sync}");
    let a_sync = sync_at(a, &at(5));
    assert!(rekeyed(&a_sync).is_empty(), "{a_sync}");

    assert_unique_keys(a, 100);
    assert_unique_keys(b, 100);
    assert_eq!(keys(a), keys(b));
    assert_converged(&[a, b]);

    // The 50 losers kept their old keys as aliases, `<old key>~<uid suffix>`.
    let mut aliases = 0;
    for (summary, old) in &created {
        let current = keys(b).into_iter().find(|(_, value)| value == summary).unwrap().0;
        if current == *old {
            continue;
        }
        let uid = uid_of(b, summary);
        let alias = format!("{old}~{}", &uid[uid.len() - 4..]);
        for machine in [a, b] {
            let shown = machine.ok(LEDGER, &["show", &alias]);
            assert_eq!(shown["summary"], summary.as_str(), "{alias}: {shown}");
            assert_eq!(shown["key"], current.as_str(), "{alias}: {shown}");
        }
        aliases += 1;
    }
    assert_eq!(aliases, 50);

    // Only the replica that created a losing issue renumbered it.
    for machine in [a, b] {
        for replica in [a.replica(LEDGER), b.replica(LEDGER)] {
            let operations = logged(machine, &replica);
            let created = operations
                .iter()
                .filter(|(op, _)| op == "issue.create")
                .map(|(_, target)| target.clone())
                .collect::<BTreeSet<_>>();
            for (op, target) in &operations {
                if op == "issue.rekey" {
                    assert!(created.contains(target), "{replica} renumbered {target}, which it did not create");
                }
            }
        }
    }
    let rekeys = |replica: &str| logged(a, replica).iter().filter(|(op, _)| op == "issue.rekey").count();
    assert_eq!(rekeys(&a.replica(LEDGER)), 0);
    assert_eq!(rekeys(&b.replica(LEDGER)), 50);
}

fn sprint_numbers(machine: &Machine) -> Vec<i64> {
    let value = machine.ok(LEDGER, &["sprint", "list", "--project", "DEMO"]);
    let mut numbers = value["sprints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sprint| sprint["id"].as_i64().unwrap())
        .collect::<Vec<_>>();
    numbers.sort_unstable();
    numbers
}

#[test]
fn sprints_written_offline_on_two_machines_get_unique_numbers() {
    let (_remote, all) = machines(2);
    let (a, b) = (&all[0], &all[1]);
    for index in 0..3 {
        ok_at(a, &at(1), &["sprint", "create", "--project", "DEMO", "--name", &format!("a{index}")]);
    }
    for index in 0..3 {
        ok_at(b, &at(2), &["sprint", "create", "--project", "DEMO", "--name", &format!("b{index}")]);
    }
    sync_at(a, &at(3));
    // Imported by a command that only reads: the losers are shown with a provisional number and
    // are not renumbered yet.
    pull(b);
    let listed = b.ok(LEDGER, &["sprint", "list", "--project", "DEMO"]);
    let provisional = listed["sprints"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|sprint| sprint["provisional_id"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(provisional.len(), 3, "{listed}");
    assert!(provisional.iter().all(|id| id.contains('~')), "{listed}");
    assert_eq!(listed["sprints"].as_array().unwrap().len(), 6, "{listed}");
    let b_sync = sync_at(b, &at(4));
    let renumbered = rekeyed(&b_sync);
    assert_eq!(renumbered.len(), 3, "{b_sync}");
    assert!(renumbered.iter().all(|(old, _)| old.contains('~')), "{b_sync}");
    sync_at(a, &at(5));

    for machine in [a, b] {
        let numbers = sprint_numbers(machine);
        assert_eq!(numbers.len(), 6, "{numbers:?}");
        assert_eq!(numbers.iter().collect::<BTreeSet<_>>().len(), 6, "{numbers:?}");
    }
    assert_eq!(sprint_numbers(a), sprint_numbers(b));
    assert_converged(&[a, b]);
    let rekeys = |replica: &str| logged(a, replica).iter().filter(|(op, _)| op == "sprint.rekey").count();
    assert_eq!(rekeys(&a.replica(LEDGER)), 0);
    assert_eq!(rekeys(&b.replica(LEDGER)), 3);
}

/// Fetches and merges the remote with the test's own git, without rs-tickets: the next command
/// then finds new groups in the log and imports them when it opens the ledger.
fn pull(machine: &Machine) {
    for args in [
        &["fetch", "-q", "origin"][..],
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "merge",
            "-q",
            "--no-edit",
            "origin/main",
        ][..],
    ] {
        let output = machine.git(LEDGER, args);
        assert!(output.status.success(), "git {args:?}: {}", stderr(&output));
    }
}

#[test]
fn renumberings_that_collide_again_converge() {
    let (_remote, all) = machines(3);
    let (a, b, c) = (&all[0], &all[1], &all[2]);
    // C claims 1 and 2 first, then A, then B.
    create_at(c, &at(1), "c1");
    create_at(c, &at(1), "c2");
    create_at(a, &at(2), "a1");
    create_at(a, &at(2), "a2");
    create_at(b, &at(3), "b1");
    create_at(b, &at(3), "b2");
    sync_at(c, &at(4));

    // A and B each import C's issues before they see each other: both renumber their losers to 3
    // and 4 (the next write renumbers first), so the renumberings collide.
    pull(a);
    let a_write = run_at(a, &at(5), &["create", "--project", "DEMO", "--type", "Task", "--summary", "a3"]);
    ok(&a_write);
    assert!(stderr(&a_write).contains(" → DEMO-3"), "{}", stderr(&a_write));
    pull(b);
    let b_write = run_at(b, &at(6), &["create", "--project", "DEMO", "--type", "Task", "--summary", "b3"]);
    ok(&b_write);
    assert!(stderr(&b_write).contains(" → DEMO-3"), "{}", stderr(&b_write));

    let mut minute = 7;
    let mut quiet_rounds = 0;
    let mut renumbered_twice = false;
    for _ in 0..6 {
        let mut renumbered = 0;
        for machine in [a, b, c] {
            let report = sync_at(machine, &at(minute));
            minute += 1;
            renumbered += rekeyed(&report).len();
            renumbered_twice |= std::ptr::eq(machine, b) && !rekeyed(&report).is_empty();
        }
        if renumbered == 0 {
            quiet_rounds += 1;
            if quiet_rounds == 2 {
                break;
            }
        } else {
            quiet_rounds = 0;
        }
    }
    assert_eq!(quiet_rounds, 2, "the renumbering did not settle");
    assert!(renumbered_twice, "B's renumbered issues did not collide with A's");
    for machine in [a, b, c] {
        assert_unique_keys(machine, 8);
    }
    assert_eq!(keys(a), keys(b));
    assert_eq!(keys(a), keys(c));
    assert_converged(&[a, b, c]);
}

/// A single-file database whose issues were renumbered so that a former key belongs to no issue
/// and to two old keys: built from operations applied directly.
fn ambiguous_database(dir: &Path) -> std::path::PathBuf {
    use rs_tickets::sync::{CommandHeader, EntityUid, Hlc, Op, OpId, Operation, ReplicaId};
    let db = dir.join("tickets.db");
    let home = dir.join("home");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command
        .args(["--json", "--db"])
        .arg(&db)
        .args(["project", "create", "DEMO", "--name", "Demo"])
        .env("RS_TICKETS_NOW", super::support::NOW);
    super::sync_test_env::isolate(&mut command, &home);
    ok(&command.output().unwrap());

    let mut connection = Connection::open(&db).unwrap();
    let project: String = connection
        .query_row("SELECT uid FROM projects WHERE key='DEMO'", [], |row| row.get(0))
        .unwrap();
    let issue = |n: u128| EntityUid::from_u128(0xA000 + n);
    let mut id = 0x5000_u128;
    let mut op = |wall: u64, replica: u128, target: EntityUid, action: Operation| {
        id += 1;
        Op {
            id: OpId::from_u128(id),
            hlc: Hlc {
                wall_ms: 1_765_000_000_000 + wall,
                counter: 0,
                replica: ReplicaId::from_u128(replica),
            },
            action,
            target,
            group: OpId::from_u128(id + 0x1000),
            actor: "test".to_owned(),
            replica: ReplicaId::from_u128(replica),
            cmd: Some(CommandHeader {
                kind: "test".to_owned(),
                summary: "test".to_owned(),
                n: 1,
                undoes: None,
            }),
        }
    };
    let create = |seq: u64, summary: &str| Operation::IssueCreate {
        project: project.clone(),
        seq,
        fields: BTreeMap::from([
            ("summary".to_owned(), Value::from(summary)),
            ("issue_type".to_owned(), Value::from("Task")),
            ("status".to_owned(), Value::from("To Do")),
        ]),
    };
    let operations = vec![
        op(1, 1, issue(1), create(5, "first")),
        op(2, 2, issue(2), create(5, "second")),
        op(3, 3, issue(3), create(5, "third")),
        op(4, 2, issue(2), Operation::IssueRekey { seq: 6 }),
        op(5, 3, issue(3), Operation::IssueRekey { seq: 7 }),
    ];
    let mut applier = rs_tickets::store::SqliteApplier::new(&mut connection);
    for operation in &operations {
        applier.apply_group(std::slice::from_ref(operation)).unwrap();
    }
    db
}

fn show_in(db: &Path, key: &str) -> Output {
    let home = db.parent().unwrap().join("home");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command.args(["--json", "--db"]).arg(db).args(["show", key]);
    super::sync_test_env::isolate(&mut command, &home);
    command.output().unwrap()
}

#[test]
fn an_old_key_resolves_to_the_current_key_first_and_is_ambiguous_without_one() {
    let dir = tempfile::tempdir().unwrap();
    let db = ambiguous_database(dir.path());
    let shown = |key: &str| json(&show_in(&db, key))["summary"].as_str().unwrap().to_owned();
    let suffix = |n: u128| {
        let uid = rs_tickets::sync::EntityUid::from_u128(0xA000 + n).to_string();
        uid[uid.len() - 4..].to_owned()
    };

    // DEMO-5 is the current key of "first": it wins over the old keys of the other two.
    assert_eq!(shown("DEMO-5"), "first");
    assert_eq!(shown(&format!("DEMO-5~{}", suffix(2))), "second");
    assert_eq!(shown(&format!("DEMO-5~{}", suffix(3))), "third");
    assert_eq!(shown("DEMO-6"), "second");

    // "first" moves away too: DEMO-5 is now only the old key of three issues.
    let mut connection = Connection::open(&db).unwrap();
    let renumber = rs_tickets::sync::Op {
        id: rs_tickets::sync::OpId::from_u128(0x6000),
        hlc: rs_tickets::sync::Hlc {
            wall_ms: 1_765_000_000_100,
            counter: 0,
            replica: rs_tickets::sync::ReplicaId::from_u128(1),
        },
        action: rs_tickets::sync::Operation::IssueRekey { seq: 9 },
        target: rs_tickets::sync::EntityUid::from_u128(0xA001),
        group: rs_tickets::sync::OpId::from_u128(0x7000),
        actor: "test".to_owned(),
        replica: rs_tickets::sync::ReplicaId::from_u128(1),
        cmd: Some(rs_tickets::sync::CommandHeader {
            kind: "rekey".to_owned(),
            summary: "rekey".to_owned(),
            n: 1,
            undoes: None,
        }),
    };
    rs_tickets::store::SqliteApplier::new(&mut connection)
        .apply_group(std::slice::from_ref(&renumber))
        .unwrap();
    let output = show_in(&db, "DEMO-5");
    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stdout));
    let message = stderr(&output);
    for candidate in ["DEMO-6", "DEMO-7", "DEMO-9"] {
        assert!(message.contains(candidate), "{message}");
    }
    assert_eq!(shown("DEMO-9"), "first");
    assert_eq!(shown(&format!("DEMO-5~{}", suffix(1))), "first");
}

#[test]
fn a_create_imports_the_remote_first_so_that_its_key_does_not_collide() {
    let (remote, all) = machines(2);
    let (a, b) = (&all[0], &all[1]);
    let b_key = create_at(b, &at(1), "from b");
    sync_at(b, &at(2));
    assert_eq!(remote.commits(), 3);

    let mut command = a.command(&["--store", LEDGER, "create", "--project", "DEMO", "--type", "Task", "--summary", "from a"]);
    command.env("RS_TICKETS_NOW", at(3)).env_remove("RS_TICKETS_NO_AUTO_SYNC");
    let output = command.output().unwrap();
    let a_key = json(&output)["key"].as_str().unwrap().to_owned();
    assert_ne!(a_key, b_key);
    assert_eq!(a_key, "DEMO-2");
    wait_for_background_sync(a, &remote, 4);
    let log = fs::read_to_string(a.ledger(LEDGER).join("local").join("sync.log")).unwrap();
    assert!(log.contains("prefetch"), "{log}");
}

/// Waits until the remote has `commits` commits and the background sync has released its lock.
fn wait_for_background_sync(machine: &Machine, remote: &Remote, commits: u64) {
    assert!(
        wait_for(Duration::from_secs(60), || remote.commits() == commits),
        "the background sync did not push: {} commits",
        remote.commits()
    );
    wait_for_lock(machine);
}

fn wait_for_lock(machine: &Machine) {
    let lock = machine.ledger(LEDGER).join("local").join("sync.lock");
    assert!(wait_for(Duration::from_secs(60), || {
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock)
            .is_ok_and(|file| file.try_lock().is_ok())
    }));
}

#[test]
fn a_create_goes_ahead_when_the_remote_is_unreachable() {
    let (remote, all) = machines(1);
    let a = &all[0];
    fs::rename(remote.bare(), remote.dir.path().join("away.git")).unwrap();
    let mut command = a.command(&["--store", LEDGER, "create", "--project", "DEMO", "--type", "Task", "--summary", "offline"]);
    command.env_remove("RS_TICKETS_NO_AUTO_SYNC");
    let started = Instant::now();
    let output = command.output().unwrap();
    let elapsed = started.elapsed();
    json(&output);
    assert!(elapsed < Duration::from_secs(3 + 10), "{elapsed:?}");
    assert!(!stderr(&output).contains("prefetch"), "{}", stderr(&output));
    // The background sync started by the write fails on the same remote; wait for it.
    std::thread::sleep(Duration::from_millis(300));
    wait_for_lock(a);
    let log = fs::read_to_string(a.ledger(LEDGER).join("local").join("sync.log")).unwrap();
    assert!(log.contains("prefetch-failed"), "{log}");
}

/// A fetch that hangs (the `ext::` transport running `sleep`) is cut at the configured limit.
#[cfg(unix)]
#[test]
fn a_create_does_not_wait_longer_than_the_fetch_limit() {
    let (_remote, all) = machines(1);
    let a = &all[0];
    let config = super::sync_test_env::git_config(a.home.path());
    fs::write(&config, "[protocol \"ext\"]\n\tallow = always\n").unwrap();
    let set_url = a.git(LEDGER, &["remote", "set-url", "origin", "ext::sleep 4"]);
    assert!(set_url.status.success(), "{}", stderr(&set_url));
    fs::write(
        a.ledger(LEDGER).join("local").join("config.toml"),
        "[sync]\ncreate_fetch_timeout_ms = 300\n",
    )
    .unwrap();
    let mut command = a.command(&["--store", LEDGER, "create", "--project", "DEMO", "--type", "Task", "--summary", "slow"]);
    command.env_remove("RS_TICKETS_NO_AUTO_SYNC");
    let started = Instant::now();
    let output = command.output().unwrap();
    let elapsed = started.elapsed();
    json(&output);
    assert!(elapsed < Duration::from_millis(300 + 2_500), "{elapsed:?}");
    let log = fs::read_to_string(a.ledger(LEDGER).join("local").join("sync.log")).unwrap();
    assert!(log.contains("prefetch-timeout"), "{log}");
    // The background sync waits for its own `sleep 4`; the killed fetch's `sleep` ends too.
    std::thread::sleep(Duration::from_millis(300));
    wait_for_lock(a);
    let rest = Duration::from_secs(5).saturating_sub(started.elapsed());
    std::thread::sleep(rest);
}

#[test]
fn renumbering_is_reported_on_stderr_in_the_sync_result_and_in_sync_status() {
    let (_remote, all) = machines(2);
    let (a, b) = (&all[0], &all[1]);
    create_at(a, &at(1), "a");
    create_at(b, &at(2), "b");
    sync_at(a, &at(3));
    // A command that only reads imports A's issue: B's is shown as DEMO-1~xxxx and found by that
    // key, but it is renumbered only by the next write or sync.
    pull(b);
    let uid = uid_of(b, "b");
    let old = format!("DEMO-1~{}", &uid[uid.len() - 4..]);
    let listed = run_at(b, &at(4), &["list"]);
    assert_eq!(stderr(&listed), "");
    assert_eq!(keys(b).get(&old).map(String::as_str), Some("b"));
    assert_eq!(b.ok(LEDGER, &["show", &old])["summary"], "b");
    assert_eq!(b.ok(LEDGER, &["show", "DEMO-1"])["summary"], "a");
    let output = run_at(b, &at(4), &["sync"]);
    let report = json(&output);
    assert_eq!(rekeyed(&report), [(old.clone(), "DEMO-2".to_owned())], "{report}");
    assert_eq!(stderr(&output).lines().collect::<Vec<_>>(), [format!("{old} → DEMO-2")]);

    let status = b.ok(LEDGER, &["sync", "status"]);
    let recent = status["recent_rekeys"].as_array().unwrap_or_else(|| panic!("{status}"));
    assert_eq!(recent.len(), 1, "{status}");
    assert_eq!(recent[0]["old"], old.as_str());
    assert_eq!(recent[0]["new"], "DEMO-2");
    let mut plain = std::process::Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    plain.args(["--store", LEDGER, "sync", "status"]);
    super::sync_test_env::isolate(&mut plain, b.home.path());
    let text = String::from_utf8_lossy(&plain.output().unwrap().stdout).into_owned();
    assert!(text.contains(&format!("{old} → DEMO-2")), "{text}");
}

#[test]
fn a_background_renumbering_is_announced_once() {
    let (_remote, all) = machines(2);
    let (a, b) = (&all[0], &all[1]);
    create_at(a, &at(1), "a");
    create_at(b, &at(2), "b");
    sync_at(a, &at(3));
    // The background sync of B (run in the foreground here: its outcome goes to the log only).
    let background = run_at(b, &at(4), &["sync", "--background"]);
    ok(&background);
    assert_eq!(stderr(&background), "");
    let log = fs::read_to_string(b.ledger(LEDGER).join("local").join("sync.log")).unwrap();
    assert!(log.contains("rekey"), "{log}");

    let first = b.on(LEDGER, &["list"]);
    ok(&first);
    assert!(stderr(&first).contains("1 issue key"), "{}", stderr(&first));
    assert!(stderr(&first).contains("sync status"), "{}", stderr(&first));
    let second = b.on(LEDGER, &["list"]);
    ok(&second);
    assert_eq!(stderr(&second), "");
}

#[test]
fn a_renumbering_cannot_be_undone() {
    let (_remote, all) = machines(2);
    let (a, b) = (&all[0], &all[1]);
    create_at(a, &at(1), "a");
    create_at(b, &at(2), "b");
    sync_at(a, &at(3));
    sync_at(b, &at(4));
    let list = b.ok(LEDGER, &["undo", "--list"]);
    let rekey = list["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|operation| operation["kind"] == "rekey")
        .unwrap_or_else(|| panic!("{list}"))
        .clone();
    assert_eq!(rekey["undoable"], false, "{rekey}");
    let id = rekey["id"].as_i64().unwrap().to_string();
    let refused = b.on(LEDGER, &["undo", &id, "--yes"]);
    assert_eq!(refused.status.code(), Some(1), "{}", String::from_utf8_lossy(&refused.stdout));
    // The newest undoable operation is B's create, not the renumbering.
    let undone = b.ok(LEDGER, &["undo", "--yes"]);
    assert_eq!(undone["operation"]["kind"], "create", "{undone}");
}

/// A database (not a ledger, so nothing renumbers) where two future sprints share number 1:
/// `keeper` claimed it first, `loser` holds DEMO-1. DEMO-2 is in no sprint.
fn shared_sprint_number_database(dir: &Path) -> std::path::PathBuf {
    use rs_tickets::sync::{CommandHeader, EntityUid, Hlc, Op, OpId, Operation, ReplicaId};
    let db = dir.join("tickets.db");
    for args in [
        &["project", "create", "DEMO", "--name", "Demo"][..],
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "one"][..],
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "two"][..],
    ] {
        ok(&in_database(&db, true, args));
    }
    let mut connection = Connection::open(&db).unwrap();
    let project: String = connection
        .query_row("SELECT uid FROM projects WHERE key='DEMO'", [], |row| row.get(0))
        .unwrap();
    let issue: String = connection
        .query_row("SELECT uid FROM issues WHERE key='DEMO-1'", [], |row| row.get(0))
        .unwrap();
    let sprint = |n: u128| EntityUid::from_u128(0xB000 + n);
    let mut id = 0x7000_u128;
    let mut op = |wall: u64, replica: u128, target: EntityUid, action: Operation| {
        id += 1;
        Op {
            id: OpId::from_u128(id),
            hlc: Hlc {
                wall_ms: 1_764_000_000_000 + wall,
                counter: 0,
                replica: ReplicaId::from_u128(replica),
            },
            action,
            target,
            group: OpId::from_u128(id + 0x1000),
            actor: "test".to_owned(),
            replica: ReplicaId::from_u128(replica),
            cmd: Some(CommandHeader {
                kind: "test".to_owned(),
                summary: "test".to_owned(),
                n: 1,
                undoes: None,
            }),
        }
    };
    let create = |name: &str| Operation::SprintCreate {
        project: project.clone(),
        seq: 1,
        fields: BTreeMap::from([
            ("name".to_owned(), Value::from(name)),
            ("state".to_owned(), Value::from("future")),
            ("start_date".to_owned(), Value::Null),
            ("end_date".to_owned(), Value::Null),
            ("goal".to_owned(), Value::from("")),
            ("completed_at".to_owned(), Value::Null),
        ]),
        external_id: None,
    };
    let operations = vec![
        op(1, 1, sprint(2), create("keeper")),
        op(2, 2, sprint(1), create("loser")),
        op(
            3,
            2,
            sprint(1),
            Operation::SprintMemberAdd {
                issue: issue.parse().unwrap(),
            },
        ),
    ];
    let mut applier = rs_tickets::store::SqliteApplier::new(&mut connection);
    for operation in &operations {
        applier.apply_group(std::slice::from_ref(operation)).unwrap();
    }
    db
}

fn in_database(db: &Path, json: bool, args: &[&str]) -> Output {
    let home = db.parent().unwrap().join("home");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    if json {
        command.arg("--json");
    }
    command
        .arg("--db")
        .arg(db)
        .args(["--lang", "en"])
        .args(args)
        .env("RS_TICKETS_NOW", super::support::NOW);
    super::sync_test_env::isolate(&mut command, &home);
    command.output().unwrap()
}

/// (name, state, open members) of every sprint.
fn sprint_rows(db: &Path) -> BTreeMap<String, (String, Vec<String>)> {
    let connection = Connection::open(db).unwrap();
    let mut statement = connection.prepare("SELECT id, name, state FROM sprints").unwrap();
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    rows.into_iter()
        .map(|(id, name, state)| {
            let mut members = connection
                .prepare("SELECT issue_key FROM sprint_issues WHERE sprint_id=?1 AND removed_at IS NULL ORDER BY issue_key")
                .unwrap()
                .query_map([id], |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            members.sort();
            (name, (state, members))
        })
        .collect()
}

#[test]
fn sprint_commands_reach_the_sprint_that_keeps_a_shared_number() {
    let dir = tempfile::tempdir().unwrap();
    let db = shared_sprint_number_database(dir.path());
    let listed = String::from_utf8(in_database(&db, false, &["sprint", "list", "--project", "DEMO"]).stdout).unwrap();
    assert!(listed.lines().any(|line| line.starts_with("1~") && line.contains("loser")), "{listed}");
    assert!(listed.lines().any(|line| line.starts_with("1 ") && line.contains("keeper")), "{listed}");

    let started = json(&in_database(&db, true, &["sprint", "start", "1"]));
    assert_eq!(started["name"], "keeper", "{started}");
    assert_eq!(started["state"], "active", "{started}");

    // DEMO-1 is in the other sprint numbered 1: adding it to sprint 1 moves it, not skips it.
    let added = json(&in_database(&db, true, &["sprint", "add", "1", "DEMO-1", "DEMO-2"]));
    assert_eq!(added["name"], "keeper", "{added}");
    let rows = sprint_rows(&db);
    assert_eq!(
        rows["keeper"],
        ("active".to_owned(), vec!["DEMO-1".to_owned(), "DEMO-2".to_owned()]),
        "{rows:?}"
    );
    assert_eq!(rows["loser"], ("future".to_owned(), Vec::new()), "{rows:?}");

    let completed = json(&in_database(&db, true, &["sprint", "complete", "1", "--carry-over", "backlog"]));
    assert_eq!(completed["name"], "keeper", "{completed}");
    assert_eq!(completed["state"], "closed", "{completed}");
    let rows = sprint_rows(&db);
    assert_eq!(rows["keeper"].0, "closed", "{rows:?}");
    assert_eq!(rows["loser"], ("future".to_owned(), Vec::new()), "{rows:?}");
}

#[test]
fn a_ledger_made_before_p4_gets_its_claims_back_and_still_verifies() {
    let (_remote, all) = machines(1);
    let a = &all[0];
    create_at(a, &at(1), "one");
    create_at(a, &at(2), "two");
    sync_at(a, &at(3));
    a.assert_verified(LEDGER);
    let claims = || -> Vec<(String, String, String)> {
        let connection = Connection::open(a.database(LEDGER)).unwrap();
        let mut statement = connection
            .prepare("SELECT entity_uid, field, hlc FROM field_clock WHERE field LIKE '$claim:%' ORDER BY entity_uid, field")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let before = claims();
    assert_eq!(before.len(), 2, "{before:?}");
    // As a ledger written before P4 would be: no claims.
    Connection::open(a.database(LEDGER))
        .unwrap()
        .execute("DELETE FROM field_clock WHERE field LIKE '$claim:%'", [])
        .unwrap();
    // Opening it puts them back, the same each time.
    a.assert_verified(LEDGER);
    assert_eq!(claims(), before);
    a.assert_verified(LEDGER);
    assert_eq!(claims(), before);
}

#[test]
fn an_operation_from_a_newer_version_asks_for_an_update() {
    let (_remote, all) = machines(1);
    let a = &all[0];
    let log = fs::read_dir(a.ledger(LEDGER).join("ops").join(a.replica(LEDGER)))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|extension| extension == "jsonl") && fs::metadata(path).unwrap().len() > 0)
        .unwrap();
    let mut text = fs::read_to_string(&log).unwrap();
    let last: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    let mut header = last.clone();
    header["id"] = Value::from("01KZZZZZZZZZZZZZZZZZZZZZZZ");
    header["group"] = header["id"].clone();
    header["op"] = Value::from("future.op");
    header["cmd"] = serde_json::json!({ "kind": "future", "summary": "future", "n": 1 });
    text.push_str(&format!("{header}\n"));
    fs::write(&log, text).unwrap();
    for (lang, sentence) in [("en", "update rs-tickets"), ("ja", "rs-tickets を更新してください")] {
        let output = a.command(&["--store", LEDGER, "--lang", lang, "sync", "verify"]).output().unwrap();
        assert!(!output.status.success());
        let message = stderr(&output);
        assert!(
            message.contains("unknown operation type future.op") && message.contains(sentence),
            "{message}"
        );
    }
}
