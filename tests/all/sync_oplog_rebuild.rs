use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, OnceLock};

use rs_tickets::i18n::Lang;
use rs_tickets::store::{SqliteApplier, Store, sqlite_canonical_json};
use rs_tickets::sync::{CommandHeader, FileSink, Hlc, Op, OpId, OpSink as _, Operation, ReplicaId, read_log};
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use rusqlite::Connection;
use tempfile::tempdir;
use term_graphics::graphics::GraphicsPreference;

use super::support::{NOW, environment_lock, json, set_test_time_zone};
use super::sync_p3_git::{Machine, Remote};

static ACTIVE_OPLOG: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

struct OplogEnv;

impl OplogEnv {
    fn set(path: &Path) -> Self {
        *ACTIVE_OPLOG.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(path.to_owned());
        Self
    }
}

impl Drop for OplogEnv {
    fn drop(&mut self) {
        *ACTIVE_OPLOG.get_or_init(|| Mutex::new(None)).lock().unwrap() = None;
    }
}

fn run(db: &Path, args: &[&str]) -> Output {
    let oplog = ACTIVE_OPLOG.get_or_init(|| Mutex::new(None)).lock().unwrap().clone();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command.arg("--db").arg(db).arg("--json").args(args).env("RS_TICKETS_NOW", NOW);
    if let Some(oplog) = oplog {
        command.env("RS_TICKETS_OPLOG", oplog);
    }
    set_test_time_zone(&mut command);
    command.output().unwrap()
}

fn read_operations(path: &std::path::Path) -> Vec<Op> {
    read_groups(path).into_iter().flatten().collect()
}

fn read_groups(path: &std::path::Path) -> Vec<Vec<Op>> {
    read_log(path).unwrap()
}

fn rebuild_by_group(path: &std::path::Path, groups: &[Vec<Op>]) -> String {
    drop(Store::open(path).unwrap());
    let mut connection = Connection::open(path).unwrap();
    connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let mut applier = SqliteApplier::new(&mut connection);
    for (index, group) in groups.iter().enumerate() {
        applier
            .apply_group(group)
            .unwrap_or_else(|error| panic!("failed to apply group {index}: {error}"));
    }
    sqlite_canonical_json(applier.connection()).unwrap()
}

fn canonical(path: &std::path::Path) -> String {
    let connection = Connection::open(path).unwrap();
    sqlite_canonical_json(&connection).unwrap()
}

fn rebuild(path: &std::path::Path, operations: impl IntoIterator<Item = Op>) -> String {
    drop(Store::open(path).unwrap());
    let mut connection = Connection::open(path).unwrap();
    connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    let mut applier = SqliteApplier::new(&mut connection);
    for (index, operation) in operations.into_iter().enumerate() {
        applier
            .apply(&operation)
            .unwrap_or_else(|error| panic!("failed to apply operation {index} {:?}: {error}", operation.action));
    }
    sqlite_canonical_json(applier.connection()).unwrap()
}

fn shuffle(operations: &mut [Op]) {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for index in (1..operations.len()).rev() {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        operations.swap(index, (state as usize) % (index + 1));
    }
}

#[test]
fn legacy_undo_group_replays_as_ordinary_operations_and_verifies() {
    let remote = Remote::new();
    let machine = Machine::new(&remote);
    machine.init("personal", None);
    machine.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    let issue = machine.ok("personal", &["create", "--project", "DEMO", "--type", "Task", "--summary", "before"]);
    let key = issue["key"].as_str().unwrap();
    let database = machine.database("personal");
    let connection = Connection::open(&database).unwrap();
    let (target, undone_group, last_hlc): (String, String, String) = connection
        .query_row(
            "SELECT i.uid,o.group_id,(SELECT MAX(hlc) FROM applied_ops)
             FROM issues i JOIN operations o ON o.summary='create DEMO-1' WHERE i.key=?1",
            [key],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    drop(connection);
    let replica = machine.replica("personal").parse().unwrap();
    let last_hlc = last_hlc.parse::<Hlc>().unwrap();
    let legacy = Op {
        id: OpId::from_u128(0xf101),
        hlc: Hlc {
            wall_ms: last_hlc.wall_ms,
            counter: last_hlc.counter + 1,
            replica,
        },
        action: Operation::IssueSet {
            fields: [("summary".to_owned(), serde_json::json!("from legacy undo"))].into(),
        },
        target: target.parse().unwrap(),
        group: OpId::from_u128(0xf102),
        actor: "legacy".to_owned(),
        replica,
        cmd: Some(CommandHeader {
            kind: "undo".to_owned(),
            summary: "undo old edit".to_owned(),
            n: 1,
            undoes: Some(undone_group.parse().unwrap()),
        }),
    };
    let log = machine.ledger("personal").join("ops").join(replica.to_string()).join("2026-12.jsonl");
    FileSink::open(&log).unwrap().append_group(std::slice::from_ref(&legacy)).unwrap();

    machine.ok("personal", &["sync", "rebuild"]);
    assert_eq!(machine.ok("personal", &["show", key])["summary"], "from legacy undo");
    machine.assert_verified("personal");
    let connection = Connection::open(database).unwrap();
    let metadata: (Option<i64>, Option<i64>) = connection
        .query_row(
            "SELECT undone_by,undoes FROM operations WHERE group_id=?1",
            [legacy.group.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(metadata, (None, None));
}

#[test]
fn cli_writes_every_supported_command_as_a_rebuildable_operation_log() {
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("source.db");
    let oplog = temp.path().join("ops.jsonl");
    let _oplog = OplogEnv::set(&oplog);

    json(&run(&db, &["project", "create", "DEMO", "--name", "Demo"]));
    json(&run(&db, &["project", "require", "DEMO", "--type", "Task", "--field", "priority"]));
    json(&run(
        &db,
        &["status", "add", "DEMO", "Review", "--category", "indeterminate", "--position", "7"],
    ));
    json(&run(&db, &["status", "pin", "DEMO", "Review"]));
    json(&run(
        &db,
        &["workflow", "allow", "DEMO", "--from", "To Do", "--to", "Review", "--name", "Review it"],
    ));
    json(&run(&db, &["workflow", "clear", "DEMO"]));
    json(&run(&db, &["project", "type", "add", "DEMO", "Feature", "--hierarchy", "0"]));
    json(&run(&db, &["project", "type", "rename", "DEMO", "Feature", "Story"]));
    json(&run(&db, &["project", "rename", "DEMO", "WORK", "--name", "Work", "--yes"]));

    let parent = json(&run(
        &db,
        &[
            "create",
            "--project",
            "WORK",
            "--type",
            "Epic",
            "--summary",
            "Parent",
            "--label",
            "portfolio",
        ],
    ));
    let child = json(&run(
        &db,
        &[
            "create",
            "--project",
            "WORK",
            "--type",
            "Task",
            "--summary",
            "Child",
            "--parent",
            parent["key"].as_str().unwrap(),
            "--priority",
            "Medium",
            "--label",
            "alpha",
        ],
    ));
    let subtask = json(&run(
        &db,
        &[
            "create",
            "--project",
            "WORK",
            "--type",
            "Subtask",
            "--summary",
            "Nested",
            "--parent",
            child["key"].as_str().unwrap(),
        ],
    ));
    json(&run(
        &db,
        &[
            "edit",
            child["key"].as_str().unwrap(),
            "--summary",
            "Edited child",
            "--type",
            "Bug",
            "--parent",
            parent["key"].as_str().unwrap(),
            "--priority",
            "Highest",
            "--start",
            "2026-12-01",
            "--due",
            "2026-12-31",
            "--points",
            "3.5",
            "--add-label",
            "beta",
            "--remove-label",
            "alpha",
            "--description",
            "full edit",
            "--if-version",
            "1",
        ],
    ));
    json(&run(&db, &["transition", parent["key"].as_str().unwrap(), "Done", "--if-version", "1"]));
    assert_eq!(json(&run(&db, &["show", subtask["key"].as_str().unwrap()]))["status"], "Done");
    json(&run(
        &db,
        &["comment", child["key"].as_str().unwrap(), "--body", "operation-backed comment"],
    ));

    let open_a = json(&run(
        &db,
        &[
            "create",
            "--project",
            "WORK",
            "--type",
            "Task",
            "--summary",
            "Open A",
            "--priority",
            "High",
        ],
    ));
    let open_b = json(&run(
        &db,
        &[
            "create",
            "--project",
            "WORK",
            "--type",
            "Task",
            "--summary",
            "Open B",
            "--priority",
            "Low",
        ],
    ));
    for flag in ["--relates", "--blocks"] {
        json(&run(
            &db,
            &["link", open_a["key"].as_str().unwrap(), flag, open_b["key"].as_str().unwrap()],
        ));
        json(&run(
            &db,
            &["unlink", open_a["key"].as_str().unwrap(), flag, open_b["key"].as_str().unwrap()],
        ));
    }

    let source = json(&run(
        &db,
        &[
            "sprint",
            "create",
            "--project",
            "WORK",
            "--name",
            "Source",
            "--start",
            "2026-12-01",
            "--end",
            "2026-12-14",
        ],
    ));
    let target = json(&run(&db, &["sprint", "create", "--project", "WORK", "--name", "Target"]));
    let deleted = json(&run(&db, &["sprint", "create", "--project", "WORK", "--name", "Delete me"]));
    let source_id = source["id"].as_i64().unwrap().to_string();
    let target_id = target["id"].as_i64().unwrap().to_string();
    let deleted_id = deleted["id"].as_i64().unwrap().to_string();
    json(&run(
        &db,
        &[
            "sprint",
            "edit",
            &source_id,
            "--name",
            "Source edited",
            "--goal",
            "ship",
            "--end",
            "2026-12-20",
        ],
    ));
    json(&run(&db, &["sprint", "add", &source_id, open_a["key"].as_str().unwrap()]));
    json(&run(&db, &["sprint", "remove", open_a["key"].as_str().unwrap()]));
    json(&run(
        &db,
        &[
            "sprint",
            "add",
            &source_id,
            open_a["key"].as_str().unwrap(),
            open_b["key"].as_str().unwrap(),
            child["key"].as_str().unwrap(),
        ],
    ));
    json(&run(&db, &["sprint", "start", &source_id]));
    json(&run(&db, &["sprint", "complete", &source_id, "--carry-over", &target_id]));
    json(&run(&db, &["sprint", "start", &target_id]));
    json(&run(&db, &["sprint", "complete", &target_id, "--carry-over", "backlog"]));
    json(&run(&db, &["sprint", "delete", &deleted_id, "--yes"]));
    let after_delete = json(&run(&db, &["sprint", "create", "--project", "WORK", "--name", "After delete"]));
    assert!(after_delete["id"].as_i64().unwrap() > deleted["id"].as_i64().unwrap());

    json(&run(&db, &["view", "save", "--project", "WORK", "mine", "--jql", "priority = High"]));
    json(&run(&db, &["view", "rename", "--project", "WORK", "mine", "renamed"]));
    json(&run(&db, &["view", "delete", "--project", "WORK", "renamed", "--yes"]));

    json(&run(
        &db,
        &[
            "recur",
            "add",
            "--project",
            "WORK",
            "daily",
            "--summary",
            "Daily {n}",
            "--type",
            "Task",
            "--priority",
            "Medium",
            "--label",
            "generated",
            "--description",
            "before {date}",
            "--points",
            "2",
            "--every",
            "daily",
            "--from",
            "2026-12-02",
            "--horizon",
            "0",
        ],
    ));
    json(&run(
        &db,
        &[
            "recur",
            "edit",
            "--project",
            "WORK",
            "daily",
            "--summary",
            "Generated {n}",
            "--description",
            "after {date}",
            "--label",
            "edited",
        ],
    ));
    json(&run(&db, &["recur", "pause", "--project", "WORK", "daily"]));
    json(&run(&db, &["recur", "resume", "--project", "WORK", "daily"]));
    json(&run(
        &db,
        &["recur", "run", "--project", "WORK", "--rule", "daily", "--today", "2026-12-02"],
    ));
    json(&run(&db, &["recur", "remove", "--project", "WORK", "daily", "--yes"]));

    let after_writes = json(&run(
        &db,
        &[
            "create",
            "--project",
            "WORK",
            "--type",
            "Task",
            "--summary",
            "After writes",
            "--priority",
            "Low",
        ],
    ));
    assert!(after_writes["key"].as_str().is_some());

    let open_a_uid = {
        let connection = Connection::open(&db).unwrap();
        connection
            .query_row("SELECT uid FROM issues WHERE key=?1", [open_a["key"].as_str().unwrap()], |row| {
                row.get::<_, String>(0)
            })
            .unwrap()
            .parse()
            .unwrap()
    };
    let last_hlc = {
        let connection = Connection::open(&db).unwrap();
        connection
            .query_row("SELECT MAX(hlc) FROM applied_ops", [], |row| row.get::<_, String>(0))
            .unwrap()
            .parse::<Hlc>()
            .unwrap()
    };
    let foreign = Op {
        id: OpId::from_u128(0xf001),
        hlc: Hlc {
            wall_ms: last_hlc.wall_ms,
            counter: last_hlc.counter + 1,
            replica: ReplicaId::from_u128(0xf0),
        },
        action: Operation::IssueSet {
            fields: [("summary".to_owned(), serde_json::json!("Foreign edit"))].into(),
        },
        target: open_a_uid,
        group: OpId::from_u128(0xf002),
        actor: "foreign".to_owned(),
        replica: ReplicaId::from_u128(0xf0),
        cmd: Some(CommandHeader {
            kind: "edit".to_owned(),
            summary: "edit foreign".to_owned(),
            n: 1,
            undoes: None,
        }),
    };
    FileSink::open(&oplog).unwrap().append_group(std::slice::from_ref(&foreign)).unwrap();
    let mut connection = Connection::open(&db).unwrap();
    SqliteApplier::new(&mut connection).apply(&foreign).unwrap();
    drop(connection);
    assert_eq!(json(&run(&db, &["show", open_a["key"].as_str().unwrap()]))["summary"], "Foreign edit");

    json(&run(&db, &["edit", open_a["key"].as_str().unwrap(), "--summary", "Local after foreign"]));
    assert_eq!(
        json(&run(&db, &["show", open_a["key"].as_str().unwrap()]))["summary"],
        "Local after foreign"
    );
    json(&run(
        &db,
        &["comment", open_a["key"].as_str().unwrap(), "--body", "written after foreign edit"],
    ));

    let operations = read_operations(&oplog);
    assert!(operations.len() >= 50, "only {} operations were written", operations.len());
    assert!(operations.windows(2).all(|pair| pair[0].hlc < pair[1].hlc));
    assert!(operations.iter().all(|operation| operation.hlc.wall_ms == operations[0].hlc.wall_ms));
    assert_eq!(
        operations[0].hlc.wall_ms,
        u64::try_from(NOW.parse::<jiff::Timestamp>().unwrap().as_millisecond()).unwrap()
    );
    assert!(operations.iter().any(|operation| {
        matches!(
            &operation.action,
            Operation::IssueCreate { fields, .. }
                if fields.get("$at") == Some(&serde_json::json!("2026-12-02T03:04:05.678Z"))
        )
    }));
    let expected = canonical(&db);
    assert_eq!(rebuild_by_group(&temp.path().join("grouped.db"), &read_groups(&oplog)), expected);
    assert_eq!(rebuild(&temp.path().join("ordered.db"), operations.clone()), expected);
    let mut shuffled = operations;
    shuffle(&mut shuffled);
    assert_eq!(rebuild(&temp.path().join("shuffled.db"), shuffled), expected);
}

#[test]
fn tui_write_uses_the_same_operation_log_path() {
    const CHILD: &str = "RS_TICKETS_TUI_OPLOG_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let db = PathBuf::from(std::env::var_os("RS_TICKETS_TUI_OPLOG_DB").unwrap());
        let oplog = PathBuf::from(std::env::var_os("RS_TICKETS_OPLOG").unwrap());
        json(&run(&db, &["project", "create", "MYTASK", "--name", "MYTASK"]));
        let before = read_operations(&oplog).len();
        let mut app = App::open_with_editor(
            &db,
            Some("project = MYTASK".to_owned()),
            GraphicsPreference::Off,
            Lang::En,
            Box::new(NoopEditor),
        )
        .unwrap();
        app.handle_key(Key::Char('2')).unwrap();
        super::support::tui_command(&mut app, "sprint new");
        app.handle_key(Key::Enter).unwrap();
        drop(app);
        let operations = read_operations(&oplog);
        assert!(operations.len() > before);
        assert!(
            operations[before..]
                .iter()
                .any(|operation| matches!(operation.action, rs_tickets::sync::Operation::SprintCreate { .. }))
        );
        return;
    }
    let _lock = environment_lock();
    let temp = tempdir().unwrap();
    let db = temp.path().join("tui.db");
    let oplog = temp.path().join("tui-ops.jsonl");
    fs::write(
        temp.path().join("config.toml"),
        format!("[snapshot]\npath = {:?}\n", temp.path().join("snapshot.json").display().to_string()),
    )
    .unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .arg("sync_oplog_rebuild::tui_write_uses_the_same_operation_log_path")
        .arg("--exact")
        .arg("--nocapture")
        .env(CHILD, "1")
        .env("RS_TICKETS_TUI_OPLOG_DB", &db)
        .env("RS_TICKETS_OPLOG", &oplog)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}
