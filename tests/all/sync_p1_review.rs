//! Regression tests for the P1 review findings handled in R1 (07 §1・§2): write ordering, the
//! command header, torn-tail repair, the local replica identity, the HLC text width, and
//! `undo --list` kinds and summaries.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::tempdir;

use rs_tickets::store::{SqliteApplier, Store, sqlite_canonical_json};
use rs_tickets::sync::{Hlc, Op, Operation, ReplicaId, read_log};
use rusqlite::Connection;

use super::support::{NOW, environment_lock, json, set_test_time_zone};

fn run_with_oplog(db: &Path, oplog: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command
        .arg("--db")
        .arg(db)
        .arg("--json")
        .args(args)
        .env("RS_TICKETS_NOW", NOW)
        .env("RS_TICKETS_OPLOG", oplog)
        .env_remove("RS_TICKETS_DB");
    set_test_time_zone(&mut command);
    command.output().unwrap()
}

fn operations(oplog: &Path) -> Vec<Op> {
    read_log(oplog).unwrap().into_iter().flatten().collect()
}

fn canonical(db: &Path) -> String {
    sqlite_canonical_json(&Connection::open(db).unwrap()).unwrap()
}

/// Applies every complete group of `oplog` to `db` (creating it when missing), the way another
/// replica would receive the log. Already applied operations are skipped by the applier.
fn receive(oplog: &Path, db: &Path) {
    drop(Store::open(db).unwrap());
    let mut connection = Connection::open(db).unwrap();
    connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let mut applier = SqliteApplier::new(&mut connection);
    for (index, group) in read_log(oplog).unwrap().iter().enumerate() {
        applier
            .apply_group(group)
            .unwrap_or_else(|error| panic!("failed to apply group {index}: {error}"));
    }
}

fn rebuild(oplog: &Path, db: &Path) -> String {
    receive(oplog, db);
    canonical(db)
}

fn assert_unique_hlcs_and_sequences(oplog: &Path) {
    let operations = operations(oplog);
    let hlcs = operations.iter().map(|operation| operation.hlc).collect::<BTreeSet<_>>();
    assert_eq!(hlcs.len(), operations.len(), "duplicate HLC in the log");
    let mut sequences = BTreeSet::new();
    for operation in &operations {
        if let Operation::IssueCreate { project, seq, .. } = &operation.action {
            assert!(sequences.insert((project.clone(), *seq)), "duplicate issue sequence {seq}");
        }
    }
}

fn replicas(oplog: &Path) -> BTreeSet<ReplicaId> {
    operations(oplog).iter().map(|operation| operation.replica).collect()
}

fn issue_type(db: &Path, key: &str) -> String {
    Connection::open(db)
        .unwrap()
        .query_row("SELECT issue_type FROM issues WHERE key=?1", [key], |row| row.get(0))
        .unwrap()
}

#[test]
fn sync_group_starts_with_command_header() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let oplog = temp.path().join("ops.jsonl");

    json(&run_with_oplog(&db, &oplog, &["project", "create", "DEMO", "--name", "Demo"]));
    json(&run_with_oplog(
        &db,
        &oplog,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "a",
            "--label",
            "x",
            "--label",
            "y",
        ],
    ));

    let lines = fs::read_to_string(&oplog)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), 4);
    assert_eq!(
        lines[0]["cmd"],
        serde_json::json!({"kind":"project","summary":"project create DEMO","n":1})
    );
    assert_eq!(lines[1]["cmd"], serde_json::json!({"kind":"create","summary":"create DEMO-1","n":3}));
    assert!(lines[2].get("cmd").is_none() && lines[3].get("cmd").is_none());
    let groups = read_log(&oplog).unwrap();
    assert_eq!(groups.iter().map(Vec::len).collect::<Vec<_>>(), vec![1, 3]);
}

#[test]
fn sync_hlc_counter_uses_ten_digits() {
    let value = Hlc {
        wall_ms: 1,
        counter: u32::MAX,
        replica: ReplicaId::from_u128(1),
    };

    let encoded = value.to_string();
    assert_eq!(encoded, "0000000000000001-4294967295-00000000000000000000000001");
    assert_eq!(encoded.parse::<Hlc>().unwrap(), value);
}

#[test]
fn sync_operation_ids_increase_in_generation_order_within_one_millisecond() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let oplog = temp.path().join("ops.jsonl");

    json(&run_with_oplog(&db, &oplog, &["project", "create", "DEMO", "--name", "Demo"]));
    let labels = (0..20)
        .flat_map(|index| ["--label".to_owned(), format!("l{index:02}")])
        .collect::<Vec<_>>();
    let mut args = vec!["create", "--project", "DEMO", "--type", "Task", "--summary", "many"];
    args.extend(labels.iter().map(String::as_str));
    json(&run_with_oplog(&db, &oplog, &args));

    let group = read_log(&oplog).unwrap().pop().unwrap();
    assert_eq!(group.len(), 21);
    assert!(group.windows(2).all(|pair| pair[0].id < pair[1].id));
    assert!(group.iter().all(|operation| operation.hlc.wall_ms == group[0].hlc.wall_ms));
}

#[test]
fn sync_read_only_command_does_not_create_or_open_oplog() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let oplog = temp.path().join("missing-parent").join("ops.jsonl");

    let output = run_with_oplog(&db, &oplog, &["project", "list"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(!oplog.exists());
    assert!(!oplog.parent().unwrap().exists());

    json(&run_with_oplog(&db, &oplog, &["project", "create", "DEMO", "--name", "Demo"]));
    let before = fs::read(&oplog).unwrap();
    json(&run_with_oplog(&db, &oplog, &["list", "--jql", "project = DEMO"]));
    json(&run_with_oplog(&db, &oplog, &["undo", "--list"]));
    assert_eq!(fs::read(&oplog).unwrap(), before);
}

#[test]
fn sync_apply_failure_does_not_append_to_oplog() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let oplog = temp.path().join("ops.jsonl");

    json(&run_with_oplog(&db, &oplog, &["project", "create", "FA", "--name", "Fault"]));
    json(&run_with_oplog(
        &db,
        &oplog,
        &["create", "--project", "FA", "--type", "Task", "--summary", "first"],
    ));
    let before = fs::metadata(&oplog).unwrap().len();
    let connection = Connection::open(&db).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER inject_apply_failure BEFORE INSERT ON applied_ops
             WHEN (SELECT COUNT(*) FROM issues)>=1
             BEGIN SELECT RAISE(ABORT,'injected apply failure'); END;",
        )
        .unwrap();
    drop(connection);

    let failed = run_with_oplog(&db, &oplog, &["create", "--project", "FA", "--type", "Task", "--summary", "ghost"]);

    assert!(!failed.status.success());
    assert_eq!(fs::metadata(&oplog).unwrap().len(), before);

    Connection::open(&db).unwrap().execute_batch("DROP TRIGGER inject_apply_failure").unwrap();
    let second = json(&run_with_oplog(
        &db,
        &oplog,
        &["create", "--project", "FA", "--type", "Task", "--summary", "second"],
    ));
    assert_eq!(second["key"], "FA-2");
    assert_unique_hlcs_and_sequences(&oplog);
    assert_eq!(rebuild(&oplog, &temp.path().join("rebuilt.db")), canonical(&db));
}

#[test]
fn sync_rejected_undo_does_not_append_to_oplog() {
    // The scenario of the review's r34/s4.sh: undo writes back an issue type that was renamed away.
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let oplog = temp.path().join("ops.jsonl");

    json(&run_with_oplog(&db, &oplog, &["project", "create", "DEMO", "--name", "Demo"]));
    json(&run_with_oplog(
        &db,
        &oplog,
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "a"],
    ));
    json(&run_with_oplog(&db, &oplog, &["edit", "DEMO-1", "--type", "Bug"]));
    json(&run_with_oplog(&db, &oplog, &["project", "type", "rename", "DEMO", "Task", "Chore"]));
    let before = fs::metadata(&oplog).unwrap().len();

    let refused = run_with_oplog(&db, &oplog, &["undo", "--yes"]);

    assert!(!refused.status.success());
    assert_eq!(fs::metadata(&oplog).unwrap().len(), before);
    let connection = Connection::open(&db).unwrap();
    let pending: i64 = connection.query_row("SELECT COUNT(*) FROM pending_ops", [], |row| row.get(0)).unwrap();
    let undone: i64 = connection
        .query_row("SELECT COUNT(*) FROM operations WHERE kind='undo' OR undone_by IS NOT NULL", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!((pending, undone), (0, 0));
    drop(connection);

    json(&run_with_oplog(&db, &oplog, &["edit", "DEMO-1", "--summary", "b"]));
    json(&run_with_oplog(&db, &oplog, &["project", "type", "rename", "DEMO", "Chore", "Task"]));
    assert_eq!(issue_type(&db, "DEMO-1"), "Bug");
    assert_unique_hlcs_and_sequences(&oplog);
    let rebuilt = temp.path().join("rebuilt.db");
    assert_eq!(rebuild(&oplog, &rebuilt), canonical(&db));
    assert_eq!(issue_type(&rebuilt, "DEMO-1"), "Bug");
}

#[test]
fn sync_torn_tail_is_cut_and_saved_before_the_next_write() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let oplog = temp.path().join("ops.jsonl");

    json(&run_with_oplog(&db, &oplog, &["project", "create", "TT", "--name", "Torn"]));
    json(&run_with_oplog(
        &db,
        &oplog,
        &["create", "--project", "TT", "--type", "Task", "--summary", "one"],
    ));
    let intact = fs::read(&oplog).unwrap();

    // The first line of a two-operation group whose second line was never written, from a log of
    // another database, followed by a fragment of a line cut off mid-write.
    let other_db = temp.path().join("other.db");
    let other_log = temp.path().join("other.jsonl");
    json(&run_with_oplog(&other_db, &other_log, &["project", "create", "TT", "--name", "Torn"]));
    json(&run_with_oplog(
        &other_db,
        &other_log,
        &["create", "--project", "TT", "--type", "Task", "--summary", "lost", "--label", "x"],
    ));
    let incomplete_header = fs::read_to_string(&other_log).unwrap().lines().nth(1).unwrap().to_owned() + "\n";
    assert!(incomplete_header.contains("\"n\":2"));
    let fragment = "{\"v\":1,\"id\":\"01KTORN";
    let mut torn = intact.clone();
    torn.extend_from_slice(incomplete_header.as_bytes());
    torn.extend_from_slice(fragment.as_bytes());
    fs::write(&oplog, &torn).unwrap();
    assert_eq!(read_log(&oplog).unwrap().len(), 2);

    json(&run_with_oplog(
        &db,
        &oplog,
        &["create", "--project", "TT", "--type", "Task", "--summary", "two"],
    ));

    let groups = read_log(&oplog).unwrap();
    assert_eq!(groups.len(), 3);
    assert!(fs::read(&oplog).unwrap().starts_with(&intact));
    assert_eq!(rebuild(&oplog, &temp.path().join("rebuilt.db")), canonical(&db));
    let saved = fs::read_dir(temp.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("ops.jsonl.torn-"))
        .collect::<Vec<_>>();
    assert_eq!(saved.len(), 1);
    assert_eq!(fs::read_to_string(&saved[0]).unwrap(), incomplete_header + fragment);
}

#[test]
fn sync_group_logged_but_not_committed_is_rolled_forward_on_open() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let oplog = temp.path().join("ops.jsonl");
    json(&run_with_oplog(&db, &oplog, &["project", "create", "RF", "--name", "Roll"]));
    let snapshot = temp.path().join("snapshot.db");
    fs::copy(&db, &snapshot).unwrap();
    json(&run_with_oplog(
        &db,
        &oplog,
        &["create", "--project", "RF", "--type", "Task", "--summary", "kept"],
    ));
    let expected = canonical(&db);
    // The database as it was before the commit of the last logged group.
    for suffix in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{suffix}", db.display()));
    }
    fs::copy(&snapshot, &db).unwrap();

    json(&run_with_oplog(&db, &oplog, &["list", "--jql", "project = RF"]));

    assert_eq!(canonical(&db), expected);
    json(&run_with_oplog(
        &db,
        &oplog,
        &["create", "--project", "RF", "--type", "Task", "--summary", "next"],
    ));
    assert_unique_hlcs_and_sequences(&oplog);
}

#[test]
fn sync_local_replica_is_not_taken_from_received_operations() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let a_db = temp.path().join("a.db");
    let a_log = temp.path().join("a.jsonl");
    json(&run_with_oplog(&a_db, &a_log, &["project", "create", "AD", "--name", "A"]));
    json(&run_with_oplog(
        &a_db,
        &a_log,
        &["create", "--project", "AD", "--type", "Task", "--summary", "fromA"],
    ));
    let a_replicas = replicas(&a_log);
    assert_eq!(a_replicas.len(), 1);

    // A new database that first receives A's log, then writes on its own.
    let c_db = temp.path().join("c.db");
    let c_log = temp.path().join("c.jsonl");
    receive(&a_log, &c_db);
    json(&run_with_oplog(&c_db, &c_log, &["edit", "AD-1", "--summary", "fromC"]));
    let c_replicas = replicas(&c_log);
    assert_eq!(c_replicas.len(), 1);
    assert!(c_replicas.is_disjoint(&a_replicas));
    // C's clock continues after what it received.
    let last_a = operations(&a_log).last().unwrap().hlc;
    assert!(operations(&c_log)[0].hlc > last_a);

    // A keeps its identity after receiving C's log.
    receive(&c_log, &a_db);
    json(&run_with_oplog(&a_db, &a_log, &["edit", "AD-1", "--summary", "againA"]));
    assert_eq!(replicas(&a_log), a_replicas);
    let connection = Connection::open(&a_db).unwrap();
    let received: Vec<String> = connection
        .prepare("SELECT replica_id FROM replica_state ORDER BY replica_id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(received, c_replicas.iter().map(ToString::to_string).collect::<Vec<_>>());
}

#[test]
fn sync_restored_database_writes_with_a_new_replica_id() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let a_db = temp.path().join("a.db");
    let a_log = temp.path().join("a.jsonl");
    json(&run_with_oplog(&a_db, &a_log, &["project", "create", "AD", "--name", "A"]));
    json(&run_with_oplog(
        &a_db,
        &a_log,
        &["create", "--project", "AD", "--type", "Task", "--summary", "fromA"],
    ));
    let export = temp.path().join("export");
    json(&run_with_oplog(
        &a_db,
        &a_log,
        &["export", "--format", "jsonl", "--out", export.to_str().unwrap()],
    ));
    assert!(!export.join("local_replica.jsonl").exists());

    let r_db = temp.path().join("r.db");
    let r_log = temp.path().join("r.jsonl");
    json(&run_with_oplog(&r_db, &r_log, &["restore", export.to_str().unwrap()]));
    assert!(!r_log.exists());
    json(&run_with_oplog(
        &r_db,
        &r_log,
        &["create", "--project", "AD", "--type", "Task", "--summary", "onRestored"],
    ));

    let restored = replicas(&r_log);
    assert_eq!(restored.len(), 1);
    assert!(restored.is_disjoint(&replicas(&a_log)));
    assert!(operations(&r_log)[0].hlc > operations(&a_log).last().unwrap().hlc);
}

#[test]
fn sync_undo_received_from_another_replica_marks_the_original_as_undone() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let a_db = temp.path().join("a.db");
    let a_log = temp.path().join("a.jsonl");
    let b_db = temp.path().join("b.db");
    let b_log = temp.path().join("b.jsonl");
    json(&run_with_oplog(&b_db, &b_log, &["project", "create", "BBB", "--name", "B"]));
    json(&run_with_oplog(&a_db, &a_log, &["project", "create", "DEMO", "--name", "Demo"]));
    json(&run_with_oplog(
        &a_db,
        &a_log,
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "s0"],
    ));
    json(&run_with_oplog(&a_db, &a_log, &["edit", "DEMO-1", "--summary", "s1"]));

    receive(&a_log, &b_db);
    let undone = json(&run_with_oplog(&b_db, &b_log, &["undo", "--yes"]));
    assert_eq!(undone["operation"]["summary"], "edit DEMO-1");
    receive(&b_log, &a_db);

    assert_eq!(json(&run_with_oplog(&a_db, &a_log, &["show", "DEMO-1"]))["summary"], "s0");
    let list = json(&run_with_oplog(&a_db, &a_log, &["undo", "--list"]));
    let rows = list["operations"].as_array().unwrap();
    let edit = rows.iter().find(|row| row["summary"] == "edit DEMO-1").unwrap();
    let undo = rows.iter().find(|row| row["kind"] == "undo").unwrap();
    assert_eq!(edit["undone"], true);
    assert_eq!(undo["undoable"], false);
    let edit_id = edit["id"].as_i64().unwrap();
    assert_eq!(undo["summary"], format!("undo {}: edit DEMO-1", undone["operation"]["id"]));
    let connection = Connection::open(&a_db).unwrap();
    let (undone_by, undoes): (i64, i64) = connection
        .query_row(
            "SELECT e.undone_by,u.undoes FROM operations e JOIN operations u ON u.id=e.undone_by WHERE e.id=?1",
            [edit_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(undoes, edit_id);
    drop(connection);

    // Neither B's undo nor the undone edit can be undone again on A.
    let log_before = fs::metadata(&a_log).unwrap().len();
    assert!(!run_with_oplog(&a_db, &a_log, &["undo", &undone_by.to_string(), "--yes"]).status.success());
    assert!(!run_with_oplog(&a_db, &a_log, &["undo", &edit_id.to_string(), "--yes"]).status.success());
    assert_eq!(fs::metadata(&a_log).unwrap().len(), log_before);
    assert_eq!(json(&run_with_oplog(&a_db, &a_log, &["show", "DEMO-1"]))["summary"], "s0");

    // A database rebuilt from both logs keeps the undo links as well.
    let rebuilt = temp.path().join("rebuilt.db");
    receive(&a_log, &rebuilt);
    receive(&b_log, &rebuilt);
    let undone_in_rebuilt: i64 = Connection::open(&rebuilt)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM operations e JOIN operations u ON u.id=e.undone_by AND u.undoes=e.id
             WHERE e.summary='edit DEMO-1' AND u.kind='undo'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(undone_in_rebuilt, 1);
}

#[test]
fn sync_undo_list_kinds_and_summaries_match_the_pre_log_version() {
    // Expected rows were produced by 6b41a47 (before the operation log) for the same commands.
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let oplog = temp.path().join("ops.jsonl");
    let run = |args: &[&str]| json(&run_with_oplog(&db, &oplog, args));
    run(&["project", "create", "DEMO", "--name", "Demo"]);
    run(&[
        "create",
        "--project",
        "DEMO",
        "--type",
        "Epic",
        "--summary",
        "Parent",
        "--label",
        "portfolio",
    ]);
    run(&["create", "--project", "DEMO", "--type", "Bug", "--summary", "Bug"]);
    run(&["edit", "DEMO-2", "--add-label", "y"]);
    run(&["transition", "DEMO-2", "In Progress"]);
    run(&["link", "DEMO-2", "--blocks", "DEMO-1"]);
    run(&["sprint", "create", "--project", "DEMO", "--name", "S1"]);
    run(&["sprint", "add", "1", "DEMO-2"]);
    run(&["view", "save", "--project", "DEMO", "mine", "--jql", "summary ~ Bug"]);
    run(&[
        "recur",
        "add",
        "--project",
        "DEMO",
        "--summary",
        "Daily {date}",
        "--type",
        "Task",
        "--priority",
        "High",
        "--every",
        "daily",
        "--from",
        "2026-12-09",
        "daily",
    ]);
    run(&["undo", "--yes"]);

    let list = run(&["undo", "--list", "--limit", "50"]);
    let actual = list["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["id"].as_i64().unwrap(),
                row["kind"].as_str().unwrap().to_owned(),
                row["summary"].as_str().unwrap().to_owned(),
                row["undone"].as_bool().unwrap(),
                row["undoable"].as_bool().unwrap(),
            )
        })
        .collect::<Vec<_>>();
    let expected = [
        (11, "undo", "undo 10: recur add DEMO daily", false, false),
        (10, "recur_add", "recur add DEMO daily", true, true),
        (9, "view_save", "view save DEMO mine", false, true),
        (8, "sprint_add", "sprint add 1 issue(s) to S1", false, true),
        (7, "sprint_create", "sprint create S1", false, true),
        (6, "link", "link DEMO-2 blocks DEMO-1", false, true),
        (5, "transition", "transition DEMO-2 → In Progress", false, true),
        (4, "edit", "edit DEMO-2", false, true),
        (3, "create", "create DEMO-2", false, true),
        (2, "create", "create DEMO-1", false, true),
        (1, "project", "project create DEMO", false, false),
    ]
    .map(|(id, kind, summary, undone, undoable)| (id, kind.to_owned(), summary.to_owned(), undone, undoable));
    assert_eq!(actual, expected);

    // The log carries the same kinds and summaries, so a rebuilt database lists them too.
    let rebuilt = temp.path().join("rebuilt.db");
    receive(&oplog, &rebuilt);
    let rebuilt_rows: Vec<(i64, String, String)> = Connection::open(&rebuilt)
        .unwrap()
        .prepare("SELECT id,kind,summary FROM operations ORDER BY id DESC")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rebuilt_rows,
        expected
            .iter()
            .map(|(id, kind, summary, _, _)| (*id, kind.clone(), summary.clone()))
            .collect::<Vec<_>>()
    );
}

#[test]
fn sync_writes_after_a_failure_keep_one_replica_in_the_log() {
    // H3 (c): a failed first write must not leave an identity behind that the next write replaces.
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let oplog = temp.path().join("ops.jsonl");
    json(&run_with_oplog(&db, &oplog, &["project", "list"]));
    let connection = Connection::open(&db).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER inject_apply_failure BEFORE INSERT ON applied_ops
             BEGIN SELECT RAISE(ABORT,'injected apply failure'); END;",
        )
        .unwrap();
    drop(connection);
    let refused = run_with_oplog(&db, &oplog, &["project", "create", "ONE", "--name", "One"]);
    assert!(!refused.status.success());
    assert!(!oplog.exists());
    let connection = Connection::open(&db).unwrap();
    let local: i64 = connection.query_row("SELECT COUNT(*) FROM local_replica", [], |row| row.get(0)).unwrap();
    assert_eq!(local, 0);
    connection.execute_batch("DROP TRIGGER inject_apply_failure").unwrap();
    drop(connection);
    json(&run_with_oplog(&db, &oplog, &["project", "create", "ONE", "--name", "One"]));
    json(&run_with_oplog(
        &db,
        &oplog,
        &["create", "--project", "ONE", "--type", "Task", "--summary", "x"],
    ));
    assert_eq!(replicas(&oplog).len(), 1);
}
