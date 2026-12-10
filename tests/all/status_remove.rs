//! `status remove`: deleting a project status through the project configuration of the operation
//! log, and the cases it refuses.

use std::path::PathBuf;
use std::process::{Command, Output};

use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

use super::support::{NOW, create_project, error_json, json, run, set_test_time_zone};
use super::sync_test_env::{data_dir, isolate};

fn statuses(project: &Value) -> Vec<(String, String, i64, bool)> {
    project["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|status| {
            (
                status["name"].as_str().unwrap().to_owned(),
                status["category"].as_str().unwrap().to_owned(),
                status["position"].as_i64().unwrap(),
                status["pinned"].as_bool().unwrap(),
            )
        })
        .collect()
}

fn status_names(project: &Value) -> Vec<String> {
    statuses(project).into_iter().map(|(name, ..)| name).collect()
}

/// Replaces the default `In Progress` and `Done` by `進行中`, `今日やる` (pinned) and `完了`,
/// with `run` executing one command and returning its JSON.
fn replace_defaults(mut run: impl FnMut(&[&str]) -> Value) -> Value {
    let removed = run(&["status", "remove", "DEMO", "In Progress"]);
    assert_eq!(removed["schema"], "rs-tickets.project/v1");
    assert_eq!(status_names(&removed), ["To Do", "Done"]);
    // `Done` is the only `done` status, so it can go only once another one exists.
    run(&["status", "add", "DEMO", "完了", "--category", "done", "--position", "3"]);
    run(&["status", "remove", "DEMO", "Done"]);
    run(&["status", "add", "DEMO", "進行中", "--category", "indeterminate", "--position", "1"]);
    run(&[
        "status",
        "add",
        "DEMO",
        "今日やる",
        "--category",
        "indeterminate",
        "--pinned",
        "--position",
        "2",
    ])
}

fn assert_replaced(project: &Value) {
    assert_eq!(
        statuses(project),
        [
            ("To Do".to_owned(), "new".to_owned(), 0, false),
            ("進行中".to_owned(), "indeterminate".to_owned(), 1, false),
            ("今日やる".to_owned(), "indeterminate".to_owned(), 2, true),
            ("完了".to_owned(), "done".to_owned(), 3, false),
        ]
    );
}

#[test]
fn status_remove_replaces_the_default_statuses_of_a_new_project() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");

    let last = replace_defaults(|args| json(&run(&db, args)));
    assert_replaced(&last);
    assert_replaced(&json(&run(&db, &["project", "show", "DEMO"])));

    let issue = json(&run(&db, &["create", "--project", "DEMO", "--type", "Task", "--summary", "task"]));
    let key = issue["key"].as_str().unwrap().to_owned();
    assert_eq!(issue["status"], "To Do");
    for status in ["進行中", "今日やる", "完了"] {
        let moved = json(&run(&db, &["transition", &key, status]));
        assert_eq!(moved["status"], status);
    }
    assert!(json(&run(&db, &["show", &key]))["resolved"].is_string());

    // The removed names are gone for issues as well.
    let refused = run(&db, &["transition", &key, "Done"]);
    assert!(!refused.status.success());
}

#[test]
fn status_remove_refuses_a_missing_status() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let error = error_json(&run(&db, &["status", "remove", "DEMO", "Review"]), 1);
    assert_eq!(error["code"], "invalid");
    assert!(error["message"].as_str().unwrap().contains("Review"), "{error}");
}

#[test]
fn status_remove_refuses_a_status_used_by_an_issue_even_when_archived() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let issue = json(&run(&db, &["create", "--project", "DEMO", "--type", "Task", "--summary", "task"]));
    let key = issue["key"].as_str().unwrap().to_owned();
    json(&run(&db, &["transition", &key, "In Progress"]));

    let error = error_json(&run(&db, &["status", "remove", "DEMO", "In Progress"]), 1);
    assert_eq!(error["code"], "invalid");
    assert!(error["message"].as_str().unwrap().contains("issue"), "{error}");

    // Issues become archived only through the Jira import; mark it directly.
    Connection::open(&db)
        .unwrap()
        .execute("UPDATE issues SET archived_at='2026-01-01T00:00:00.000Z' WHERE key=?1", [&key])
        .unwrap();
    assert!(
        json(&run(&db, &["list", "--jql", "project = DEMO"]))["issues"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let error = error_json(&run(&db, &["status", "remove", "DEMO", "In Progress"]), 1);
    assert_eq!(error["code"], "invalid");
    assert!(status_names(&json(&run(&db, &["project", "show", "DEMO"]))).contains(&"In Progress".to_owned()));
}

#[test]
fn status_remove_refuses_a_status_named_by_a_workflow_rule() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    json(&run(&db, &["status", "add", "DEMO", "Closed", "--category", "done"]));
    json(&run(&db, &["workflow", "allow", "DEMO", "--from", "In Progress", "--to", "Closed"]));

    for name in ["In Progress", "Closed"] {
        let error = error_json(&run(&db, &["status", "remove", "DEMO", name]), 1);
        assert_eq!(error["code"], "invalid");
        assert!(error["message"].as_str().unwrap().contains("workflow"), "{error}");
    }
    // A status the rules do not name can still go.
    json(&run(&db, &["status", "remove", "DEMO", "Done"]));
    json(&run(&db, &["workflow", "clear", "DEMO"]));
    json(&run(&db, &["status", "remove", "DEMO", "In Progress"]));
    assert_eq!(status_names(&json(&run(&db, &["project", "show", "DEMO"]))), ["To Do", "Closed"]);
}

#[test]
fn status_remove_keeps_one_new_and_one_done_status() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    for name in ["To Do", "Done"] {
        let error = error_json(&run(&db, &["status", "remove", "DEMO", name]), 1);
        assert_eq!(error["code"], "invalid");
    }
    // An `indeterminate` status may be the last of its category.
    json(&run(&db, &["status", "remove", "DEMO", "In Progress"]));
    json(&run(&db, &["status", "add", "DEMO", "Backlog", "--category", "new"]));
    json(&run(&db, &["status", "remove", "DEMO", "To Do"]));
    assert_eq!(status_names(&json(&run(&db, &["project", "show", "DEMO"]))), ["Done", "Backlog"]);
    let issue = json(&run(&db, &["create", "--project", "DEMO", "--type", "Task", "--summary", "task"]));
    assert_eq!(issue["status"], "Backlog");
}

#[test]
fn status_remove_is_recorded_like_other_project_configuration_and_is_not_undoable() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    json(&run(&db, &["status", "remove", "DEMO", "In Progress"]));

    let listed = json(&run(&db, &["undo", "--list"]));
    let operation = &listed["operations"][0];
    assert_eq!(operation["kind"], "project_config");
    assert_eq!(operation["summary"], "project remove status DEMO In Progress");
    assert_eq!(operation["undoable"], false);
    let id = operation["id"].as_i64().unwrap().to_string();
    let refused = run(&db, &["undo", &id, "--yes"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        status_names(&json(&run(&db, &["project", "show", "DEMO"])))
            .iter()
            .all(|name| name != "In Progress")
    );
}

#[test]
fn status_remove_prints_a_human_message() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let output = super::support::run_human(&db, "ja", &["status", "remove", "DEMO", "In Progress"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap().trim(),
        "DEMO からステータスを削除しました: In Progress"
    );
    let output = super::support::run_human(&db, "en", &["status", "remove", "DEMO", "To Do"]);
    assert_eq!(output.status.code(), Some(1));
}

struct Ledger {
    home: TempDir,
}

impl Ledger {
    fn database(&self) -> PathBuf {
        data_dir(self.home.path())
            .join("stores")
            .join("personal")
            .join("local")
            .join("tickets.db")
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
        command.arg("--json").args(args).env("RS_TICKETS_NOW", NOW);
        isolate(&mut command, self.home.path());
        set_test_time_zone(&mut command);
        command.output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> Value {
        let mut all = vec!["--store", "personal"];
        all.extend_from_slice(args);
        json(&self.run(&all))
    }
}

#[test]
fn status_remove_in_a_ledger_survives_a_rebuild_from_the_operation_log() {
    let ledger = Ledger { home: tempdir().unwrap() };
    json(&ledger.run(&["store", "init", "personal"]));
    ledger.ok(&["project", "create", "DEMO", "--name", "Demo"]);

    let last = replace_defaults(|args| ledger.ok(args));
    assert_replaced(&last);
    let verified = ledger.ok(&["sync", "verify"]);
    assert_eq!(verified["same"], true, "{verified}");

    ledger.ok(&["sync", "rebuild"]);
    assert_replaced(&ledger.ok(&["project", "show", "DEMO"]));
    let rows = Connection::open(ledger.database())
        .unwrap()
        .prepare("SELECT name FROM statuses WHERE project_key='DEMO' ORDER BY position")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(rows, ["To Do", "進行中", "今日やる", "完了"]);

    let issue = ledger.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "task"]);
    let key = issue["key"].as_str().unwrap().to_owned();
    for status in ["進行中", "今日やる", "完了"] {
        assert_eq!(ledger.ok(&["transition", &key, status])["status"], status);
    }
    let verified = ledger.ok(&["sync", "verify"]);
    assert_eq!(verified["same"], json!(true), "{verified}");
}

#[test]
fn status_remove_refuses_a_project_from_before_the_operation_log() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let connection = Connection::open(&db).unwrap();
    for sql in [
        include_str!("../../src/store/schema_v1.sql"),
        include_str!("../../src/store/schema_v2.sql"),
        include_str!("../../src/store/schema_v3.sql"),
        include_str!("../../src/store/schema_v4.sql"),
        include_str!("../../src/store/schema_v5.sql"),
    ] {
        connection.execute_batch(sql).unwrap();
    }
    connection.pragma_update(None, "user_version", 5).unwrap();
    connection
        .execute_batch(
            "INSERT INTO projects(key,name,next_seq,created_at) VALUES ('DEMO','Demo',1,'2026-11-01T00:00:00.000Z');
             INSERT INTO issue_types(project_key,name,hierarchy,position) VALUES ('DEMO','Task',0,0);
             INSERT INTO statuses(project_key,name,category,position) VALUES ('DEMO','Open','new',0),('DEMO','Doing','indeterminate',1),('DEMO','Done','done',2);",
        )
        .unwrap();
    drop(connection);

    let error = error_json(&run(&db, &["status", "remove", "DEMO", "Doing"]), 1);
    assert_eq!(error["code"], "invalid");
    assert!(error["message"].as_str().unwrap().contains("operation log"), "{error}");
    assert_eq!(status_names(&json(&run(&db, &["project", "show", "DEMO"]))), ["Open", "Doing", "Done"]);
}
