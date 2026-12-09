//! Determinism of the SQLite applier (07 §3) — the review scenarios f1〜f5・s1・s2・s9・
//! label_updated・seq, each as a concrete example. Operations are built from their wire form so
//! that the scenarios do not depend on the in-memory shape of `Operation`.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use rs_tickets::store::{SqliteApplier, Store};
use rs_tickets::sync::{EntityUid, Hlc, Op, OpId, ReplicaId, read_log};
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

use super::support::set_test_time_zone;

pub(super) fn uid(value: u128) -> EntityUid {
    EntityUid::from_u128(value)
}

/// Builds an operation from its wire form. `group` 0 means "its own group".
#[allow(clippy::too_many_arguments)]
fn wire(id: u128, wall: u64, counter: u32, replica: u128, target: EntityUid, kind: &str, data: Value) -> Op {
    let replica = ReplicaId::from_u128(replica);
    let line = json!({
        "v": 1,
        "id": OpId::from_u128(id),
        "hlc": Hlc { wall_ms: wall, counter, replica },
        "op": kind,
        "target": target,
        "data": data,
        "group": OpId::from_u128(1_000_000 + id),
        "actor": "r2",
        "replica": replica,
    });
    Op::from_json_line(&line.to_string()).unwrap()
}

/// Tables and columns that legitimately differ between replicas: the event and command history,
/// local integer ids, the version counter, and the bookkeeping of what was applied (07 §5).
const SKIPPED_TABLES: [&str; 8] = [
    "events",
    "operations",
    "applied_ops",
    "pending_ops",
    "quarantined_ops",
    "local_replica",
    "replica_state",
    "sqlite_sequence",
];

/// Every table of the database as sorted rows of text, with local integer ids replaced by uids.
pub(super) fn dump(connection: &Connection) -> BTreeMap<String, Vec<String>> {
    let tables = connection
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let mut result = BTreeMap::new();
    for table in tables {
        if SKIPPED_TABLES.contains(&table.as_str()) {
            continue;
        }
        let columns = connection
            .prepare(&format!("PRAGMA table_info({table})"))
            .unwrap()
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let selected = columns
            .iter()
            .filter(|column| !(column.as_str() == "id" || (table == "issues" && column.as_str() == "version")))
            .map(|column| match column.as_str() {
                "sprint_id" => format!("'{column}='||COALESCE((SELECT uid FROM sprints s WHERE s.id=t.sprint_id),'#'||t.sprint_id)"),
                "rule_id" => format!("'{column}='||COALESCE((SELECT uid FROM recur_rules r WHERE r.id=t.rule_id),'#'||t.rule_id)"),
                _ => format!("'{column}='||quote(t.\"{column}\")"),
            })
            .collect::<Vec<_>>();
        if selected.is_empty() {
            continue;
        }
        let mut rows = connection
            .prepare(&format!("SELECT {} FROM \"{table}\" t", selected.join("||' | '||")))
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        rows.sort();
        result.insert(table, rows);
    }
    result
}

/// Asserts that two dumps are equal, reporting the first differing table.
pub(super) fn assert_same_dump(left: &BTreeMap<String, Vec<String>>, right: &BTreeMap<String, Vec<String>>, context: &str) {
    for (table, rows) in left {
        let other = right.get(table).cloned().unwrap_or_default();
        assert_eq!(rows, &other, "{context}: table {table} differs");
    }
    assert_eq!(
        left.keys().collect::<Vec<_>>(),
        right.keys().collect::<Vec<_>>(),
        "{context}: tables differ"
    );
}

struct Replica {
    _temp: TempDir,
    connection: Connection,
}

impl Replica {
    fn new() -> Self {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tickets.db");
        drop(Store::open(&path).unwrap());
        let connection = Connection::open(path).unwrap();
        connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        Self { _temp: temp, connection }
    }

    fn apply(ops: &[&Op]) -> Self {
        let mut replica = Self::new();
        {
            let mut applier = SqliteApplier::new(&mut replica.connection);
            for op in ops {
                applier.apply(op).unwrap();
            }
        }
        replica
    }

    fn count(&self, sql: &str) -> i64 {
        self.connection.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    fn text(&self, sql: &str) -> String {
        self.connection.query_row(sql, [], |row| row.get(0)).unwrap()
    }

    fn pending(&self) -> i64 {
        self.count("SELECT COUNT(*) FROM pending_ops")
    }

    fn dump(&self) -> BTreeMap<String, Vec<String>> {
        dump(&self.connection)
    }
}

fn project(id: u128, wall: u64, target: EntityUid, extra: Value) -> Op {
    let mut fields = json!({"key": "DEMO", "name": "Demo"});
    fields.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    wire(id, wall, 0, 1, target, "project.set", fields)
}

fn create(id: u128, wall: u64, replica: u128, project: EntityUid, issue: EntityUid, seq: u64, issue_type: &str) -> Op {
    wire(
        id,
        wall,
        0,
        replica,
        issue,
        "issue.create",
        json!({"project": project, "seq": seq, "summary": "s", "status": "Open", "issue_type": issue_type}),
    )
}

fn recur_definition(project: EntityUid, parent: Option<EntityUid>) -> Value {
    json!({
        "project": project, "name": "daily", "summary_template": "d", "issue_type": "Task",
        "parent": parent, "priority": null, "labels": [], "description_template": "",
        "story_points": null, "frequency": "daily", "interval": 1, "weekday": null, "month_day": null,
        "duration_days": 1, "first_date": "2026-12-01", "until_date": null, "horizon_days": 14, "paused": false
    })
}

/// f1: a `recur.put` whose parent issue has not arrived must stay pending and be applied once the
/// parent arrives, instead of advancing the clock and being dropped (H4).
#[test]
fn sync_r2_f1_recur_put_before_its_parent_is_kept() {
    let (p, parent, rule) = (uid(1), uid(2), uid(3));
    let project_op = project(1, 10, p, json!({}));
    let issue_op = create(2, 20, 1, p, parent, 1, "Task");
    let rule_op = wire(3, 30, 0, 2, rule, "recur.put", json!({"definition": recur_definition(p, Some(parent))}));
    let forward = Replica::apply(&[&project_op, &issue_op, &rule_op]);
    let reverse = Replica::apply(&[&project_op, &rule_op, &issue_op]);

    assert_eq!(reverse.pending(), 0);
    assert_eq!(reverse.count("SELECT COUNT(*) FROM recur_rules"), 1);
    assert_same_dump(&forward.dump(), &reverse.dump(), "f1");
}

/// f2: a status removed from the project concurrently with an issue moving into it. The issue
/// keeps the status, and the status keeps a row, whatever the delivery order (H5).
#[test]
fn sync_r2_f2_status_removed_concurrently_keeps_a_row() {
    let (p, issue) = (uid(11), uid(12));
    let two = json!([{"name":"Open","category":"new"},{"name":"Done","category":"done"}]);
    let one = json!([{"name":"Open","category":"new"}]);
    let first = project(1, 10, p, json!({ "statuses": two }));
    let create_op = create(2, 20, 1, p, issue, 1, "Task");
    let done = wire(3, 30, 0, 2, issue, "issue.set", json!({"status": "Done"}));
    let second = wire(4, 40, 0, 3, p, "project.set", json!({"statuses": one}));
    let forward = Replica::apply(&[&first, &create_op, &done, &second]);
    let reverse = Replica::apply(&[&first, &create_op, &second, &done]);

    assert_eq!(forward.pending() + reverse.pending(), 0);
    for replica in [&forward, &reverse] {
        assert_eq!(replica.text("SELECT status FROM issues"), "Done");
        assert_eq!(replica.text("SELECT category FROM statuses WHERE name='Done'"), "done");
    }
    assert_same_dump(&forward.dump(), &reverse.dump(), "f2");
}

/// f2b: an issue created with a type that another replica removed concurrently is still created.
#[test]
fn sync_r2_f2b_issue_type_removed_concurrently_still_creates_the_issue() {
    let (p, issue) = (uid(21), uid(22));
    let two = json!([{"name":"Task","hierarchy":0},{"name":"Bug","hierarchy":0}]);
    let one = json!([{"name":"Task","hierarchy":0}]);
    let first = project(1, 10, p, json!({ "issue_types": two }));
    let create_op = create(2, 20, 2, p, issue, 1, "Bug");
    let second = wire(3, 30, 0, 3, p, "project.set", json!({"issue_types": one}));
    let forward = Replica::apply(&[&first, &create_op, &second]);
    let reverse = Replica::apply(&[&first, &second, &create_op]);

    assert_eq!(reverse.pending(), 0);
    assert_eq!(reverse.count("SELECT COUNT(*) FROM issues"), 1);
    assert_same_dump(&forward.dump(), &reverse.dump(), "f2b");
}

/// f3: `updated_at` is the largest HLC wall time, not the `$at` of whichever write came last (H6).
#[test]
fn sync_r2_f3_updated_at_does_not_depend_on_the_delivery_order() {
    let (p, issue) = (uid(31), uid(32));
    let project_op = project(1, 10, p, json!({}));
    let create_op = wire(
        2,
        1_767_225_600_010,
        0,
        1,
        issue,
        "issue.create",
        json!({"project": p, "seq": 1, "summary": "s", "status": "Open", "issue_type": "Task", "$at": "2026-01-01T00:00:00.010Z"}),
    );
    let first = wire(
        3,
        1_767_225_700_000,
        0,
        1,
        issue,
        "issue.set",
        json!({"summary": "a", "$at": "2026-01-01T00:01:40.000Z"}),
    );
    let second = wire(
        4,
        1_767_225_700_000,
        1,
        2,
        issue,
        "issue.set",
        json!({"summary": "b", "$at": "2026-01-01T00:00:50.000Z"}),
    );
    let forward = Replica::apply(&[&project_op, &create_op, &first, &second]);
    let reverse = Replica::apply(&[&project_op, &create_op, &second, &first]);

    assert_eq!(forward.text("SELECT updated_at FROM issues"), "2026-01-01T00:01:40.000Z");
    assert_same_dump(&forward.dump(), &reverse.dump(), "f3");
}

/// f4: two projects created with the same key on different replicas. The earlier claim keeps the
/// key; the later one is stored as `KEY~xxxx` and applying does not fail (M1).
#[test]
fn sync_r2_f4_two_projects_with_the_same_key_both_materialize() {
    let (early, late) = (uid(41), uid(42));
    let early_op = project(1, 10, early, json!({}));
    let late_op = wire(2, 20, 0, 2, late, "project.set", json!({"key": "DEMO", "name": "Other"}));
    let late_issue = create(3, 30, 2, late, uid(43), 1, "Task");
    let forward = Replica::apply(&[&early_op, &late_op, &late_issue]);
    let reverse = Replica::apply(&[&late_op, &late_issue, &early_op]);

    let suffix = late.suffix4();
    assert_eq!(
        forward.text(&format!("SELECT key FROM projects WHERE uid='{late}'")),
        format!("DEMO~{suffix}")
    );
    assert_eq!(forward.text(&format!("SELECT key FROM projects WHERE uid='{early}'")), "DEMO");
    assert_eq!(forward.text("SELECT key FROM issues"), format!("DEMO~{suffix}-1"));
    assert_same_dump(&forward.dump(), &reverse.dump(), "f4");
}

/// f5: a `recur.occur` claim that arrives before its issue is materialized when the issue arrives
/// (M2).
#[test]
fn sync_r2_f5_occurrence_before_its_issue_is_materialized() {
    let (p, issue, rule) = (uid(51), uid(52), uid(53));
    let project_op = project(1, 10, p, json!({}));
    let rule_op = wire(2, 20, 0, 1, rule, "recur.put", json!({"definition": recur_definition(p, None)}));
    let issue_op = create(3, 30, 1, p, issue, 1, "Task");
    let occur = wire(4, 40, 0, 1, rule, "recur.occur", json!({"date": "2026-12-01", "issue": issue}));
    let forward = Replica::apply(&[&project_op, &rule_op, &issue_op, &occur]);
    let reverse = Replica::apply(&[&project_op, &rule_op, &occur, &issue_op]);

    assert_eq!(reverse.count("SELECT COUNT(*) FROM recur_occurrences"), 1);
    assert_same_dump(&forward.dump(), &reverse.dump(), "f5");
}

/// Runs the CLI against `db`, logging to `oplog`, at `now`.
fn cli(db: &Path, oplog: &Path, now: &str, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command
        .arg("--db")
        .arg(db)
        .arg("--json")
        .args(args)
        .env("RS_TICKETS_NOW", now)
        .env("RS_TICKETS_OPLOG", oplog)
        .env_remove("RS_TICKETS_DB");
    set_test_time_zone(&mut command);
    command.output().unwrap()
}

/// A CLI session that steps the clock by one minute per command.
struct Session {
    temp: TempDir,
    minute: u32,
    hour: u32,
}

impl Session {
    fn new(hour: u32) -> Self {
        Self {
            temp: tempdir().unwrap(),
            minute: 0,
            hour,
        }
    }

    fn db(&self) -> std::path::PathBuf {
        self.temp.path().join("src.db")
    }

    fn oplog(&self) -> std::path::PathBuf {
        self.temp.path().join("ops.jsonl")
    }

    /// Runs a command that must succeed and returns its JSON output.
    fn ok(&mut self, args: &[&str]) -> Value {
        let output = self.any(args);
        assert!(
            output.status.success(),
            "command {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
    }

    /// Runs a command that may fail.
    fn any(&mut self, args: &[&str]) -> Output {
        self.minute += 1;
        let now = format!("2026-12-09T{:02}:{:02}:00Z", self.hour + self.minute / 60, self.minute % 60);
        cli(&self.db(), &self.oplog(), &now, args)
    }

    /// Rebuilds a database from the operation log, delivering whole groups in the given order.
    fn rebuild(&self, name: &str, order: impl Fn(&mut Vec<Vec<Op>>)) -> Replica {
        let mut groups = read_log(&self.oplog()).unwrap();
        order(&mut groups);
        let path = self.temp.path().join(name);
        drop(Store::open(&path).unwrap());
        let mut connection = Connection::open(&path).unwrap();
        connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        {
            let mut applier = SqliteApplier::new(&mut connection);
            for (index, group) in groups.iter().enumerate() {
                applier
                    .apply_group(group)
                    .unwrap_or_else(|error| panic!("{name}: group {index} failed: {error}"));
            }
        }
        Replica {
            _temp: tempdir().unwrap(),
            connection,
        }
    }

    /// Asserts that the source database, an in-order rebuild, and two shuffled rebuilds all hold
    /// the same tables, with nothing left pending.
    fn assert_rebuilds_agree(&self) {
        let source = Connection::open(self.db()).unwrap();
        let source_dump = dump(&source);
        let ordered = self.rebuild("ordered.db", |_| {});
        assert_eq!(ordered.pending(), 0, "ordered rebuild left pending operations");
        assert_same_dump(&source_dump, &ordered.dump(), "source vs ordered rebuild");
        for seed in [7_u64, 0x5eed] {
            let shuffled = self.rebuild(&format!("shuffled-{seed}.db"), |groups| shuffle(groups, seed));
            let pending = shuffled
                .connection
                .prepare("SELECT op_json FROM pending_ops")
                .unwrap()
                .query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
            assert!(pending.is_empty(), "shuffled rebuild {seed} left pending operations: {pending:#?}");
            assert_same_dump(&ordered.dump(), &shuffled.dump(), &format!("ordered vs shuffled {seed}"));
        }
    }
}

fn shuffle<T>(values: &mut [T], mut seed: u64) {
    for index in (1..values.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        values.swap(index, usize::try_from(seed % (index as u64 + 1)).unwrap());
    }
}

/// s1: a broad CLI session (requirements, statuses, parents, links, sprints with carry-over, views,
/// recurrences, project and type renames, undo). Rebuilding from the log in any group order gives
/// the same tables as the source database.
#[test]
fn sync_r2_s1_cli_session_rebuilds_identically_in_any_order() {
    let mut s = Session::new(1);
    s.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    s.ok(&["project", "require", "DEMO", "--type", "Task", "--field", "priority"]);
    s.ok(&["project", "unrequire", "DEMO", "--type", "Task", "--field", "priority"]);
    s.ok(&["status", "add", "DEMO", "Review", "--category", "indeterminate"]);
    s.ok(&["status", "pin", "DEMO", "Review"]);
    s.ok(&["status", "unpin", "DEMO", "Review"]);
    let parent = s.ok(&["create", "--project", "DEMO", "--type", "Epic", "--summary", "P1"])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let c1 = s.ok(&[
        "create",
        "--project",
        "DEMO",
        "--type",
        "Task",
        "--summary",
        "C1",
        "--parent",
        &parent,
        "--priority",
        "High",
        "--label",
        "a",
        "--label",
        "b",
    ])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let c2 = s.ok(&[
        "create",
        "--project",
        "DEMO",
        "--type",
        "Task",
        "--summary",
        "C2",
        "--parent",
        &parent,
        "--due",
        "2026-12-20",
        "--points",
        "2",
    ])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    s.ok(&["edit", &c1, "--no-parent", "--clear-priority", "--points", "1"]);
    s.ok(&["edit", &c2, "--clear-due", "--clear-points", "--description", "x"]);
    s.ok(&["edit", &c1, "--parent", &parent]);
    s.ok(&["transition", &c1, "Done"]);
    s.ok(&["transition", &parent, "Done"]);
    s.ok(&["link", &c1, "--duplicates", &c2]);
    s.ok(&["link", &c2, "--clones", &c1]);
    s.ok(&["comment", &c1, "--body", "hi"]);
    let s1 = s.ok(&["sprint", "create", "--project", "DEMO", "--name", "S1"])["id"].to_string();
    let s2 = s.ok(&["sprint", "create", "--project", "DEMO", "--name", "S2"])["id"].to_string();
    s.ok(&["sprint", "add", &s1, &c2]);
    s.ok(&["sprint", "add", &s2, &c2]);
    s.ok(&["sprint", "start", &s2]);
    s.ok(&["sprint", "complete", &s2, "--carry-over", &s1]);
    s.ok(&["view", "save", "--project", "DEMO", "v1", "--jql", "status = Done"]);
    s.ok(&["view", "save", "--project", "DEMO", "v1", "--jql", "status != Done", "--yes"]);
    s.ok(&[
        "recur",
        "add",
        "--project",
        "DEMO",
        "wk",
        "--summary",
        "W {n}",
        "--type",
        "Task",
        "--every",
        "weekly",
        "--weekday",
        "Mon",
        "--from",
        "2026-11-30",
        "--parent",
        &parent,
        "--label",
        "g",
    ]);
    s.ok(&["recur", "run", "--today", "2026-12-14"]);
    s.ok(&["recur", "edit", "--project", "DEMO", "wk", "--priority", "Low"]);
    s.ok(&["project", "rename", "DEMO", "WORK", "--name", "Work", "--yes"]);
    s.ok(&["project", "type", "rename", "WORK", "Task", "Chore"]);
    s.ok(&["recur", "run", "--today", "2026-12-21"]);
    s.ok(&["undo", "--yes"]);
    // Undoing `recur edit` after the project rename fails (the snapshot names the project by its
    // old key; outside R2, reported). The rebuild must agree either way.
    s.any(&["undo", "--yes"]);
    s.any(&["undo", "--yes"]);
    s.ok(&["edit", "WORK-2", "--summary", "after undos"]);
    s.assert_rebuilds_agree();
}

/// s2: repeated undo, writes after undo, sprint moves and their undo, and undo of old commands
/// after a project rename.
#[test]
fn sync_r2_s2_undo_session_rebuilds_identically_in_any_order() {
    let mut s = Session::new(2);
    s.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    let issue = s.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "a", "--label", "x"])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    s.ok(&["edit", &issue, "--summary", "b", "--add-label", "y"]);
    s.ok(&["edit", &issue, "--summary", "c", "--remove-label", "x"]);
    s.ok(&["transition", &issue, "Done"]);
    for _ in 0..3 {
        s.ok(&["undo", "--yes"]);
    }
    s.ok(&["edit", &issue, "--summary", "d"]);
    s.ok(&["undo", "--yes"]);
    s.ok(&["undo", "--yes"]);
    let moved = s.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "m"])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let s1 = s.ok(&["sprint", "create", "--project", "DEMO", "--name", "S1"])["id"].to_string();
    let s2 = s.ok(&["sprint", "create", "--project", "DEMO", "--name", "S2"])["id"].to_string();
    s.ok(&["sprint", "add", &s1, &moved]);
    s.ok(&["sprint", "add", &s2, &moved]);
    s.ok(&["undo", "--yes"]);
    s.ok(&["sprint", "remove", &moved]);
    s.ok(&["undo", "--yes"]);
    s.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "p"]);
    let epic = s.ok(&["create", "--project", "DEMO", "--type", "Epic", "--summary", "E"])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let l1 = s.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "L1"])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let l2 = s.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "L2"])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let last_operation = |s: &mut Session| s.ok(&["undo", "--list", "--limit", "1"])["operations"][0]["id"].to_string();
    s.ok(&["link", &l1, "--blocks", &l2]);
    let link_op = last_operation(&mut s);
    s.ok(&["edit", &l1, "--parent", &epic]);
    let parent_op = last_operation(&mut s);
    s.ok(&[
        "recur",
        "add",
        "--project",
        "DEMO",
        "rr",
        "--summary",
        "R {n}",
        "--type",
        "Task",
        "--every",
        "daily",
        "--from",
        "2026-12-01",
        "--horizon",
        "0",
    ]);
    s.ok(&["recur", "edit", "--project", "DEMO", "rr", "--summary", "RR {n}"]);
    let recur_op = last_operation(&mut s);
    let deleted = s.ok(&["sprint", "create", "--project", "DEMO", "--name", "Del"])["id"].to_string();
    s.ok(&["sprint", "add", &deleted, &l2]);
    s.ok(&["sprint", "delete", &deleted, "--yes"]);
    let delete_op = last_operation(&mut s);
    s.ok(&["project", "rename", "DEMO", "WORK", "--name", "Work", "--yes"]);
    for operation in [link_op, parent_op, recur_op, delete_op] {
        s.any(&["undo", &operation, "--yes"]);
    }
    s.assert_rebuilds_agree();
}

/// s9: failing commands leave nothing in the log, and the log of a session full of them rebuilds
/// identically.
#[test]
fn sync_r2_s9_failed_commands_do_not_change_the_log() {
    let mut s = Session::new(9);
    let lines = |s: &Session| std::fs::read_to_string(s.oplog()).map_or(0, |text| text.lines().count());
    s.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    s.ok(&["project", "require", "DEMO", "--type", "Bug", "--field", "due_date"]);
    s.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "a"]);
    s.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "b"]);
    let failing: [&[&str]; 4] = [
        &["create", "--project", "DEMO", "--type", "Bug", "--summary", "nodue"],
        &["edit", "DEMO-1", "--summary", "x", "--if-version", "99"],
        &["transition", "DEMO-1", "Nope"],
        &["link", "DEMO-1", "--blocks", "DEMO-1"],
    ];
    for args in failing {
        let before = lines(&s);
        assert!(!s.any(args).status.success(), "{args:?} should fail");
        assert_eq!(lines(&s), before, "{args:?} changed the log");
    }
    s.ok(&["sprint", "create", "--project", "DEMO", "--name", "S1"]);
    s.ok(&["sprint", "create", "--project", "DEMO", "--name", "S2"]);
    s.ok(&["sprint", "start", "1"]);
    let before = lines(&s);
    assert!(!s.any(&["sprint", "start", "2"]).status.success());
    assert_eq!(lines(&s), before);
    s.ok(&["view", "save", "--project", "DEMO", "v", "--jql", "status = Done"]);
    let before = lines(&s);
    assert!(
        !s.any(&["view", "save", "--project", "DEMO", "v", "--jql", "status = Done"])
            .status
            .success()
    );
    assert_eq!(lines(&s), before);
    let rule = [
        "recur",
        "add",
        "--project",
        "DEMO",
        "rr",
        "--summary",
        "R",
        "--type",
        "Task",
        "--every",
        "daily",
        "--from",
        "2026-12-01",
        "--horizon",
        "0",
    ];
    s.ok(&rule);
    let before = lines(&s);
    assert!(!s.any(&rule).status.success());
    assert_eq!(lines(&s), before);
    s.ok(&["project", "type", "rename", "DEMO", "Task", "Chore"]);
    s.ok(&["undo", "--yes"]);
    s.any(&["undo", "1", "--yes"]);
    let before = lines(&s);
    assert!(!s.any(&["edit", "DEMO-1", "--summary", "   "]).status.success());
    assert_eq!(lines(&s), before);
    s.ok(&["project", "rename", "DEMO", "WORK", "--name", "W", "--yes"]);
    s.any(&["project", "rename", "WORK", "DEMO", "--name", "D", "--yes"]);
    s.ok(&["recur", "run", "--today", "2026-12-02"]);
    s.ok(&["recur", "run", "--today", "2026-12-02"]);
    s.assert_rebuilds_agree();
}

/// label_updated: a label-only edit on a later day advances `updated_at` (M10).
#[test]
fn sync_r2_label_only_edit_advances_updated_at() {
    let temp = tempdir().unwrap();
    let (db, oplog) = (temp.path().join("tickets.db"), temp.path().join("ops.jsonl"));
    for (now, args) in [
        ("2026-12-02T03:00:00.000Z", vec!["project", "create", "DEMO", "--name", "D"]),
        (
            "2026-12-02T03:00:00.000Z",
            vec!["create", "--project", "DEMO", "--type", "Task", "--summary", "C"],
        ),
        ("2026-12-03T03:00:00.000Z", vec!["edit", "DEMO-1", "--add-label", "x"]),
    ] {
        assert!(cli(&db, &oplog, now, &args).status.success());
    }
    let updated: String = Connection::open(&db)
        .unwrap()
        .query_row("SELECT updated_at FROM issues WHERE key='DEMO-1'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(updated, "2026-12-03T03:00:00.000Z");
}

/// seq (L1): the events of the previous version — `issue_touched` on the parent of a new issue, no
/// `label_added` for the labels of a new issue, `sprint_touched` on the carry-over target before
/// the `sprint_moved` events recorded on the completed sprint, `recur_occurrences.seq` as the
/// ordinal of the occurrence, and `view_snapshot` holding the view definition itself.
#[test]
fn sync_r2_l1_events_follow_the_previous_version() {
    let mut s = Session::new(3);
    s.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    let parent = s.ok(&[
        "create",
        "--project",
        "DEMO",
        "--type",
        "Epic",
        "--summary",
        "Parent",
        "--label",
        "portfolio",
    ])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let child = s.ok(&[
        "create",
        "--project",
        "DEMO",
        "--type",
        "Task",
        "--summary",
        "Child",
        "--parent",
        &parent,
        "--label",
        "alpha",
    ])["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let source = s.ok(&["sprint", "create", "--project", "DEMO", "--name", "Source"])["id"].to_string();
    let target = s.ok(&["sprint", "create", "--project", "DEMO", "--name", "Target"])["id"].to_string();
    s.ok(&["sprint", "add", &source, &child]);
    s.ok(&["sprint", "start", &source]);
    s.ok(&["sprint", "complete", &source, "--carry-over", &target]);
    s.ok(&["view", "save", "--project", "DEMO", "mine", "--jql", "priority = High"]);
    s.ok(&[
        "recur",
        "add",
        "--project",
        "DEMO",
        "daily",
        "--summary",
        "Daily {n}",
        "--type",
        "Task",
        "--every",
        "daily",
        "--from",
        "2026-12-02",
        "--horizon",
        "0",
    ]);
    s.ok(&["recur", "run", "--project", "DEMO", "--rule", "daily", "--today", "2026-12-03"]);

    let connection = Connection::open(s.db()).unwrap();
    let events = |sql: &str| -> Vec<String> {
        connection
            .prepare(sql)
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    assert_eq!(
        events(&format!("SELECT kind FROM events WHERE issue_key='{parent}' ORDER BY id")),
        ["created", "issue_touched"]
    );
    assert!(events("SELECT kind FROM events WHERE kind='label_added'").is_empty());
    let source_id: i64 = connection
        .query_row("SELECT id FROM sprints WHERE name='Source'", [], |row| row.get(0))
        .unwrap();
    let target_id: i64 = connection
        .query_row("SELECT id FROM sprints WHERE name='Target'", [], |row| row.get(0))
        .unwrap();
    let completion = events(
        "SELECT kind||':'||COALESCE(sprint_id,'')||':'||COALESCE(issue_key,'') FROM events
         WHERE operation_id=(SELECT MAX(operation_id) FROM events WHERE kind='sprint_completed') ORDER BY id",
    );
    assert_eq!(
        completion,
        [
            format!("sprint_touched:{target_id}:"),
            format!("sprint_moved:{source_id}:{child}"),
            format!("sprint_completed:{source_id}:"),
        ]
    );
    let occurrences = events("SELECT occurrence_date||'#'||seq FROM recur_occurrences ORDER BY occurrence_date");
    // The issue is DEMO-3; its occurrence is the second of the schedule.
    assert_eq!(occurrences, ["2026-12-03#2"]);
    let snapshot = events("SELECT new_value FROM events WHERE kind='view_snapshot'");
    let snapshot: Value = serde_json::from_str(&snapshot[0]).unwrap();
    let definition: Value = serde_json::from_str(snapshot["definition"].as_str().unwrap()).unwrap();
    assert!(definition.get("project").is_none(), "view_snapshot holds the sync wrapper: {definition}");
    assert_eq!(definition["query"], json!("priority = High"));
}

/// A torn tail (a half-written last line) is cut before the next write; rebuilding from the log
/// afterwards still gives the source tables (07 §5).
#[test]
fn sync_r2_torn_tail_then_write_rebuilds_identically() {
    use std::io::Write as _;

    let mut s = Session::new(4);
    s.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    s.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "a"]);
    let mut file = std::fs::OpenOptions::new().append(true).open(s.oplog()).unwrap();
    file.write_all(br#"{"v":1,"id":"01M9"#).unwrap();
    drop(file);
    s.ok(&["edit", "DEMO-1", "--summary", "b"]);
    s.ok(&["edit", "DEMO-1", "--add-label", "x"]);
    s.assert_rebuilds_agree();
}

/// 意見 2: a pending operation that fails when retried is moved to `quarantined_ops`, later writes
/// go on, and `doctor` reports it.
#[test]
fn sync_r2_failing_pending_operation_is_quarantined_and_reported() {
    let mut s = Session::new(5);
    s.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    let connection = Connection::open(s.db()).unwrap();
    connection
        .execute(
            "INSERT INTO pending_ops(op_id,op_json,waits_on) VALUES ('01M9BROKEN000000000000000Z','{not json',NULL)",
            [],
        )
        .unwrap();
    drop(connection);
    s.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "a"]);
    let connection = Connection::open(s.db()).unwrap();
    let counts: (i64, i64) = connection
        .query_row(
            "SELECT (SELECT COUNT(*) FROM pending_ops),(SELECT COUNT(*) FROM quarantined_ops)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(counts, (0, 1));
    drop(connection);
    let report = s.ok(&["doctor"]);
    assert_eq!(report["quarantined_ops"], 1);
    let mut healthy = Session::new(6);
    healthy.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    assert!(healthy.ok(&["doctor"]).get("quarantined_ops").is_none());
}

/// Applies whole groups to a fresh database and returns its dump and the number of operations
/// left pending.
fn apply_groups(groups: &[Vec<Op>]) -> (BTreeMap<String, Vec<String>>, i64) {
    let temp = tempdir().unwrap();
    let path = temp.path().join("tickets.db");
    drop(Store::open(&path).unwrap());
    let mut connection = Connection::open(&path).unwrap();
    connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    {
        let mut applier = SqliteApplier::new(&mut connection);
        for group in groups {
            applier.apply_group(group).unwrap();
        }
    }
    let (pending, quarantined): (i64, i64) = connection
        .query_row(
            "SELECT (SELECT COUNT(*) FROM pending_ops),(SELECT COUNT(*) FROM quarantined_ops)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(quarantined, 0, "generated operations must not fail");
    (dump(&connection), pending)
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig {
        cases: 64,
        max_shrink_iters: 512,
        ..proptest::prelude::ProptestConfig::default()
    })]

    /// 07 §5: the same operations applied to two SQLite databases in different orders (whole
    /// groups, some delivered twice) give the same tables. Only the tables of §5 are left out.
    #[test]
    fn sync_r2_sqlite_databases_agree_whatever_the_delivery_order(
        (operations, seed) in super::sync_convergence::sqlite_operation_strategy(),
    ) {
        let mut groups: BTreeMap<OpId, Vec<Op>> = BTreeMap::new();
        for operation in operations {
            groups.entry(operation.group).or_default().push(operation);
        }
        let mut ordered: Vec<Vec<Op>> = groups.into_values().collect();
        for group in &mut ordered {
            group.sort_by_key(|operation| (operation.hlc, operation.id));
        }
        ordered.sort_by_key(|group| (group[0].hlc, group[0].id));
        let mut shuffled = ordered.clone();
        let duplicates: Vec<_> = ordered
            .iter()
            .enumerate()
            .filter(|(index, _)| (*index as u64 ^ seed).is_multiple_of(6))
            .map(|(_, group)| group.clone())
            .collect();
        shuffled.extend(duplicates);
        super::sync_convergence::scramble(&mut shuffled, seed);

        let (first, first_pending) = apply_groups(&ordered);
        let (second, second_pending) = apply_groups(&shuffled);
        proptest::prop_assert_eq!(first_pending, second_pending);
        assert_same_dump(&first, &second, "in order vs shuffled");
    }
}
