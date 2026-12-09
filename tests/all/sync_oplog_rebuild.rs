use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, OnceLock};

use rs_tickets::i18n::Lang;
use rs_tickets::store::{sqlite_canonical_json, SqliteApplier, Store};
use rs_tickets::sync::Op;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use rusqlite::Connection;
use tempfile::tempdir;
use term_graphics::graphics::GraphicsPreference;

use super::support::{environment_lock, json, set_test_time_zone, NOW};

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
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| Op::from_json_line(line).unwrap())
        .collect()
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
    for operation in operations {
        applier
            .apply(&operation)
            .unwrap_or_else(|error| panic!("failed to apply {:?}: {error}", operation.action));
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

    let operations = read_operations(&oplog);
    assert!(operations.len() >= 50, "only {} operations were written", operations.len());
    assert!(operations.windows(2).all(|pair| pair[0].hlc < pair[1].hlc));
    assert!(operations.iter().all(|operation| operation.hlc.wall_ms == operations[0].hlc.wall_ms));
    assert_eq!(
        operations[0].hlc.wall_ms,
        NOW.parse::<chrono::DateTime<chrono::Utc>>().unwrap().timestamp_millis() as u64
    );

    let expected = canonical(&db);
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
        app.handle_key(Key::Char('N')).unwrap();
        app.handle_key(Key::Enter).unwrap();
        drop(app);
        let operations = read_operations(&oplog);
        assert!(operations.len() > before);
        assert!(operations[before..]
            .iter()
            .any(|operation| matches!(operation.action, rs_tickets::sync::Operation::SprintCreate { .. })));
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
