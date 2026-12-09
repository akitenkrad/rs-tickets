//! P1 review, round 3 (07 §4): migration counters, sprint numbers, undo of pre-migration
//! operations, uniqueness on undo, undo after a project rename, and `doctor`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use rusqlite::Connection;
use serde_json::Value;
use tempfile::{TempDir, tempdir};
use term_graphics::graphics::GraphicsPreference;

use super::support::set_test_time_zone;
use super::sync_r2_determinism::{assert_same_dump, dump};

/// A CLI session on a temporary database and operation log; the clock steps one minute per command.
struct Cli {
    temp: TempDir,
    minute: u32,
}

impl Cli {
    fn new() -> Self {
        Self {
            temp: tempdir().unwrap(),
            minute: 0,
        }
    }

    fn db(&self) -> PathBuf {
        self.temp.path().join("tickets.db")
    }

    /// The operation log of the main database. Every other database gets its own log next to it.
    fn oplog(&self) -> PathBuf {
        self.db().with_extension("jsonl")
    }

    fn command(&mut self, db: &Path, args: &[&str], json: bool) -> Output {
        self.minute += 1;
        let now = format!("2026-12-09T{:02}:{:02}:00Z", 1 + self.minute / 60, self.minute % 60);
        let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
        command.arg("--db").arg(db);
        if json {
            command.arg("--json");
        }
        command
            .args(args)
            .env("RS_TICKETS_NOW", now)
            .env("RS_TICKETS_OPLOG", db.with_extension("jsonl"))
            .env("RS_TICKETS_CONFIG", self.temp.path().join("config.toml"))
            .env_remove("RS_TICKETS_DB");
        set_test_time_zone(&mut command);
        command.output().unwrap()
    }

    fn any(&mut self, args: &[&str]) -> Output {
        let db = self.db();
        self.command(&db, args, true)
    }

    fn ok(&mut self, args: &[&str]) -> Value {
        let output = self.any(args);
        assert!(
            output.status.success(),
            "command {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
    }

    /// Runs a command that must fail with `code`, and returns its error message.
    fn fails(&mut self, args: &[&str], code: i32) -> String {
        let output = self.any(args);
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(code), "command {args:?}: {stderr}");
        stderr
    }

    fn last_operation(&mut self) -> String {
        self.ok(&["undo", "--list", "--limit", "1"])["operations"][0]["id"].to_string()
    }

    fn connection(&self) -> Connection {
        Connection::open(self.db()).unwrap()
    }

    fn scalar<T: rusqlite::types::FromSql>(&self, sql: &str) -> T {
        self.connection().query_row(sql, [], |row| row.get(0)).unwrap()
    }
}

const AT: &str = "2026-12-01T00:00:00.000Z";

/// A schema-v5 database (the version before the operation log) with one project and two issues.
fn v5_database(path: &Path) -> Connection {
    let connection = Connection::open(path).unwrap();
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
        .execute_batch(&format!(
            "INSERT INTO projects(key,name,next_seq,created_at) VALUES ('DEMO','Demo',3,'{AT}');
             INSERT INTO issue_types(project_key,name,hierarchy,position) VALUES ('DEMO','Task',0,0);
             INSERT INTO statuses(project_key,name,category,position) VALUES ('DEMO','Open','new',0),('DEMO','Done','done',1);
             INSERT INTO issues(key,project_key,seq,issue_type,summary,status,created_at,updated_at)
               VALUES ('DEMO-1','DEMO',1,'Task','One','Open','{AT}','{AT}'),
                      ('DEMO-2','DEMO',2,'Task','Two','Open','{AT}','{AT}');"
        ))
        .unwrap();
    connection
}

fn legacy_operation(connection: &Connection, kind: &str, summary: &str) -> i64 {
    connection
        .execute(
            "INSERT INTO operations(at,actor,kind,summary) VALUES (?1,'legacy',?2,?3)",
            rusqlite::params![AT, kind, summary],
        )
        .unwrap();
    connection.last_insert_rowid()
}

#[allow(clippy::too_many_arguments)]
fn legacy_event(
    connection: &Connection,
    operation: i64,
    issue: Option<&str>,
    sprint: Option<i64>,
    kind: &str,
    field: Option<&str>,
    old: Option<&str>,
    new: Option<&str>,
) {
    connection
        .execute(
            "INSERT INTO events(at,actor,issue_key,sprint_id,kind,field,old_value,new_value,operation_id)
             VALUES (?1,'legacy',?2,?3,?4,?5,?6,?7,?8)",
            rusqlite::params![AT, issue, sprint, kind, field, old, new, operation],
        )
        .unwrap();
}

/// H7: the v6 migration rebuilds `views` and `recur_rules`; their AUTOINCREMENT counters survive,
/// so a view or rule created after the migration never takes the id of one deleted before it. The
/// pre-migration delete cannot be undone (H8), and the later rows stay as they are.
#[test]
fn sync_r3_h7_migration_keeps_the_autoincrement_counters() {
    let mut cli = Cli::new();
    let connection = v5_database(&cli.db());
    connection
        .execute_batch(&format!(
            "INSERT INTO views(project_key,name,definition,created_at,updated_at)
               VALUES ('DEMO','a','{{}}','{AT}','{AT}'),('DEMO','b','{{}}','{AT}','{AT}');
             INSERT INTO recur_rules(project_key,name,summary_template,issue_type,labels,frequency,duration_days,first_date,created_at,updated_at)
               VALUES ('DEMO','r1','R1','Task','[]','daily',1,'2026-12-01','{AT}','{AT}'),
                      ('DEMO','r2','R2','Task','[]','daily',1,'2026-12-01','{AT}','{AT}');"
        ))
        .unwrap();
    let view_snapshot = serde_json::json!({
        "id": 2, "project": "DEMO", "name": "b", "definition": "{}", "created": AT, "updated": AT,
    })
    .to_string();
    connection.execute("DELETE FROM views WHERE id=2", []).unwrap();
    let view_delete = legacy_operation(&connection, "view_delete", "view delete DEMO b");
    legacy_event(
        &connection,
        view_delete,
        None,
        None,
        "view_snapshot",
        Some("2"),
        Some(&view_snapshot),
        None,
    );
    connection.execute("DELETE FROM recur_rules WHERE id=2", []).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT seq FROM sqlite_sequence WHERE name='views'", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        2
    );
    drop(connection);

    cli.ok(&["view", "save", "--project", "DEMO", "c", "--jql", "status = Done"]);
    cli.ok(&[
        "recur",
        "add",
        "--project",
        "DEMO",
        "r3",
        "--summary",
        "R3 {n}",
        "--type",
        "Task",
        "--every",
        "daily",
        "--from",
        "2026-12-01",
        "--horizon",
        "0",
    ]);
    assert_eq!(
        cli.scalar::<i64>("SELECT id FROM views WHERE name='c'"),
        3,
        "a new view reused a deleted id"
    );
    assert_eq!(
        cli.scalar::<i64>("SELECT id FROM recur_rules WHERE name='r3'"),
        3,
        "a new rule reused a deleted id"
    );

    let message = cli.fails(&["undo", &view_delete.to_string(), "--yes"], 1);
    assert!(message.contains("before the operation log"), "{message}");
    assert_eq!(cli.scalar::<String>("SELECT name FROM views WHERE id=3"), "c");
    assert_eq!(cli.scalar::<i64>("SELECT COUNT(*) FROM views"), 2);
}

/// H8・M5: operations from before the migration are listed as not undoable, and undoing one is
/// refused with a message (not an internal error), whatever its kind.
#[test]
fn sync_r3_h8_m5_pre_migration_operations_are_not_undoable() {
    let mut cli = Cli::new();
    let connection = v5_database(&cli.db());
    connection
        .execute_batch(&format!(
            "INSERT INTO labels(issue_key,label) VALUES ('DEMO-1','bug');
             INSERT INTO links(link_type,source_key,target_key,created_at) VALUES ('Blocks','DEMO-1','DEMO-2','{AT}');
             INSERT INTO sprints(project_key,name,state,created_at) VALUES ('DEMO','S1','future','{AT}');
             INSERT INTO sprint_issues(sprint_id,issue_key,added_at) VALUES (1,'DEMO-2','{AT}');"
        ))
        .unwrap();
    let edit = legacy_operation(&connection, "edit", "edit DEMO-1");
    legacy_event(
        &connection,
        edit,
        Some("DEMO-1"),
        None,
        "field_changed",
        Some("summary"),
        Some("Zero"),
        Some("One"),
    );
    let label = legacy_operation(&connection, "edit", "edit DEMO-1 labels");
    legacy_event(&connection, label, Some("DEMO-1"), None, "label_added", Some("labels"), None, Some("bug"));
    let link = legacy_operation(&connection, "link", "link DEMO-1 blocks DEMO-2");
    let stored = serde_json::json!({"link_type": "Blocks", "source_key": "DEMO-1", "target_key": "DEMO-2", "created_at": AT}).to_string();
    legacy_event(&connection, link, Some("DEMO-1"), None, "link_snapshot", None, None, Some(&stored));
    legacy_event(&connection, link, Some("DEMO-2"), None, "link_snapshot", None, None, Some(&stored));
    let sprint = legacy_operation(&connection, "sprint_add", "sprint add 1");
    legacy_event(
        &connection,
        sprint,
        Some("DEMO-2"),
        Some(1),
        "sprint_moved",
        Some("sprint"),
        None,
        Some("1"),
    );
    drop(connection);

    // A write after the migration, on the issue the legacy edit changed (H8).
    cli.ok(&["edit", "DEMO-1", "--summary", "Later"]);
    let listed = cli.ok(&["undo", "--list"]);
    let operations = listed["operations"].as_array().unwrap();
    for legacy in [edit, label, link, sprint] {
        let row = operations.iter().find(|row| row["id"] == legacy).unwrap();
        assert_eq!(row["undoable"], false, "legacy operation {legacy} is offered: {row}");
    }
    assert_eq!(operations[0]["undoable"], true, "the operation after the migration stays undoable");
    let human = cli.command(&cli.db(), &["undo", "--list"], false);
    let human = String::from_utf8(human.stdout).unwrap();
    assert!(
        human
            .lines()
            .filter(|line| line.contains("legacy"))
            .all(|line| line.contains("not undoable")),
        "{human}"
    );
    for legacy in [edit, label, link, sprint] {
        let message = cli.fails(&["undo", &legacy.to_string(), "--yes"], 1);
        assert!(message.contains("before the operation log"), "{message}");
        assert!(!message.contains("internal"), "{message}");
    }
    assert_eq!(cli.ok(&["show", "DEMO-1"])["summary"], "Later");
    // `undo` without an id takes the newest undoable operation and never reaches the legacy ones.
    cli.ok(&["undo", "--yes"]);
    assert_eq!(cli.ok(&["show", "DEMO-1"])["summary"], "One");
    let message = cli.fails(&["undo", "--yes"], 1);
    assert!(message.contains("undoable operation"), "{message}");
    assert_eq!(cli.ok(&["show", "DEMO-1"])["summary"], "One");
}

/// M9: export and restore carry the AUTOINCREMENT counters, so the restored database does not
/// hand out a sprint number, a view id or a rule id that the source had already used.
#[test]
fn sync_r3_m9_restore_keeps_the_sequence_counters() {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S1"]);
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S2"]);
    cli.ok(&["sprint", "delete", "2", "--yes"]);
    cli.ok(&["view", "save", "--project", "DEMO", "a", "--jql", "status = Done"]);
    cli.ok(&["view", "save", "--project", "DEMO", "b", "--jql", "status = Done"]);
    cli.ok(&["view", "delete", "--project", "DEMO", "b", "--yes"]);
    let export = cli.temp.path().join("export");
    cli.ok(&["export", "--format", "jsonl", "--out", export.to_str().unwrap()]);
    let restored = cli.temp.path().join("restored.db");
    let output = cli.command(&restored, &["restore", export.to_str().unwrap()], true);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let source_sprint = cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S3"]);
    let output = cli.command(&restored, &["sprint", "create", "--project", "DEMO", "--name", "S3"], true);
    let restored_sprint: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(source_sprint["id"], 3);
    assert_eq!(restored_sprint["id"], 3, "the restored database reused sprint number 2");
    let output = cli.command(&restored, &["view", "save", "--project", "DEMO", "c", "--jql", "status = Done"], true);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let id: i64 = Connection::open(&restored)
        .unwrap()
        .query_row("SELECT id FROM views WHERE name='c'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(id, 3, "the restored database reused view id 2");
}

/// Builds the state of the review's `sprint_seq.sh`: S1〜S3, then S2 deleted and the delete undone,
/// so S2 has id 4 and number 2.
fn recreated_sprint_session() -> Cli {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    cli.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "A"]);
    for name in ["S1", "S2", "S3"] {
        cli.ok(&["sprint", "create", "--project", "DEMO", "--name", name]);
    }
    cli.ok(&["sprint", "add", "2", "DEMO-1"]);
    cli.ok(&["sprint", "delete", "2", "--yes"]);
    cli.ok(&["undo", "--yes"]);
    assert_eq!(cli.scalar::<i64>("SELECT id FROM sprints WHERE seq=2"), 4);
    cli
}

/// M3: once a sprint's id and number differ, every user-facing path uses the number.
#[test]
fn sync_r3_m3_sprint_numbers_are_used_everywhere() {
    let mut cli = recreated_sprint_session();
    let snapshot_path = cli.temp.path().join("snapshot.json");
    cli.ok(&["snapshot", "--out", snapshot_path.to_str().unwrap()]);
    let snapshot: Value = serde_json::from_slice(&std::fs::read(&snapshot_path).unwrap()).unwrap();
    let numbers = snapshot["sprints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sprint| sprint["id"].as_i64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(numbers, vec![1, 2, 3]);

    let listed = cli.ok(&["list", "--jql", "sprint = 2"]);
    assert_eq!(listed["issues"][0]["key"], "DEMO-1", "{listed}");
    let listed = cli.ok(&["list", "--jql", "sprint in (2)"]);
    assert_eq!(listed["issues"][0]["key"], "DEMO-1", "{listed}");
    assert_eq!(cli.ok(&["list", "--jql", "sprint = 4"])["issues"].as_array().unwrap().len(), 0);

    cli.ok(&["sprint", "start", "2"]);
    let message = cli.fails(&["sprint", "start", "3"], 1);
    assert!(message.contains("active sprint 2"), "{message}");
}

/// M3: the planning screen of the TUI shows the members of a sprint whose id and number differ.
#[test]
fn sync_r3_m3_planning_screen_uses_the_sprint_number() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("DEMO", "Demo", "test").unwrap();
    let issue = store
        .create_issue(
            rs_tickets::store::issues::CreateIssueInput {
                project: "DEMO".into(),
                issue_type: "Task".into(),
                summary: "Member".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    let sprint = store
        .create_sprint(
            rs_tickets::store::sprints::CreateSprintInput {
                project: "DEMO".into(),
                name: Some("S1".into()),
                start: None,
                end: None,
                goal: None,
            },
            "test",
        )
        .unwrap();
    store.add_to_sprint(sprint.sprint.id, std::slice::from_ref(&issue.key), "test").unwrap();
    store.delete_sprint(sprint.sprint.id, "test").unwrap();
    store.undo(None, "test").unwrap();
    drop(store);
    let id: i64 = Connection::open(&db)
        .unwrap()
        .query_row("SELECT id FROM sprints WHERE seq=1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(id, 2);

    let mut app = App::open_with_editor(&db, None, GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    app.handle_key(Key::Char('5')).unwrap();
    assert!(app.is_planning());
    assert_eq!(app.planning_sprint_keys(), vec![issue.key.as_str()]);
}

/// M4: undo checks what the removed unique constraints used to: one active sprint per project, and
/// one view and one rule per name.
#[test]
fn sync_r3_m4_undo_keeps_names_and_the_active_sprint_unique() {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S1"]);
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S2"]);
    cli.ok(&["sprint", "start", "1"]);
    cli.ok(&["sprint", "complete", "1", "--carry-over", "backlog"]);
    let complete = cli.last_operation();
    cli.ok(&["sprint", "start", "2"]);
    let message = cli.fails(&["undo", &complete, "--yes"], 1);
    assert!(message.contains("active sprint"), "{message}");
    assert_eq!(cli.scalar::<i64>("SELECT COUNT(*) FROM sprints WHERE state='active'"), 1);

    cli.ok(&["view", "save", "--project", "DEMO", "mine", "--jql", "priority = High"]);
    cli.ok(&["view", "delete", "--project", "DEMO", "mine", "--yes"]);
    let view_delete = cli.last_operation();
    cli.ok(&["view", "save", "--project", "DEMO", "mine", "--jql", "priority = Low"]);
    let message = cli.fails(&["undo", &view_delete, "--yes"], 1);
    assert!(message.contains("mine"), "{message}");
    assert_eq!(cli.scalar::<i64>("SELECT COUNT(*) FROM views WHERE name='mine'"), 1);

    cli.ok(&["view", "save", "--project", "DEMO", "old", "--jql", "priority = High"]);
    cli.ok(&["view", "rename", "--project", "DEMO", "old", "new"]);
    let rename = cli.last_operation();
    cli.ok(&["view", "save", "--project", "DEMO", "old", "--jql", "priority = Low"]);
    cli.fails(&["undo", &rename, "--yes"], 1);
    assert_eq!(cli.scalar::<i64>("SELECT COUNT(*) FROM views WHERE name='old'"), 1);

    let rule = |name: &str, summary: &str| {
        vec![
            "recur".to_owned(),
            "add".to_owned(),
            "--project".to_owned(),
            "DEMO".to_owned(),
            name.to_owned(),
            "--summary".to_owned(),
            summary.to_owned(),
            "--type".to_owned(),
            "Task".to_owned(),
            "--every".to_owned(),
            "daily".to_owned(),
            "--from".to_owned(),
            "2026-12-02".to_owned(),
            "--horizon".to_owned(),
            "0".to_owned(),
        ]
    };
    let first = rule("rr", "R {n}");
    cli.ok(&first.iter().map(String::as_str).collect::<Vec<_>>());
    cli.ok(&["recur", "remove", "--project", "DEMO", "rr", "--yes"]);
    let recur_remove = cli.last_operation();
    let second = rule("rr", "R2 {n}");
    cli.ok(&second.iter().map(String::as_str).collect::<Vec<_>>());
    let message = cli.fails(&["undo", &recur_remove, "--yes"], 1);
    assert!(message.contains("rr"), "{message}");
    assert_eq!(cli.scalar::<i64>("SELECT COUNT(*) FROM recur_rules WHERE name='rr'"), 1);
}

/// M4: the non-unique indexes that replace the removed unique constraints exist, and `doctor`
/// reports duplicates that got in anyway (for example from two replicas).
#[test]
fn sync_r3_m4_doctor_reports_duplicates() {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    let doctor = cli.ok(&["doctor"]);
    assert!(doctor.get("duplicates").is_none(), "{doctor}");
    let connection = cli.connection();
    for index in ["issues_project_seq", "views_project_name", "recur_rules_project_name", "sprints_seq"] {
        let exists: i64 = connection
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1", [index], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(exists, 1, "index {index} is missing");
    }
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S1"]);
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S2"]);
    cli.ok(&["view", "save", "--project", "DEMO", "mine", "--jql", "priority = High"]);
    connection
        .execute_batch(&format!(
            "UPDATE sprints SET state='active';
             INSERT INTO views(project_key,name,definition,created_at,updated_at) VALUES ('DEMO','mine','{{}}','{AT}','{AT}');"
        ))
        .unwrap();
    drop(connection);
    let doctor = cli.ok(&["doctor"]);
    let duplicates = doctor["duplicates"].as_array().unwrap_or_else(|| panic!("{doctor}"));
    let kinds = duplicates.iter().map(|row| row["kind"].as_str().unwrap()).collect::<Vec<_>>();
    assert!(kinds.contains(&"active_sprint"), "{doctor}");
    assert!(kinds.contains(&"view_name"), "{doctor}");
    let human = cli.command(&cli.db(), &["doctor"], false);
    let human = String::from_utf8(human.stdout).unwrap();
    assert!(human.contains("duplicate"), "{human}");
}

/// M7 and the R1・R2 findings: after a project rename, the link, parent, view, rule edit, rule
/// removal and sprint deletion made before it can still be undone.
#[test]
fn sync_r3_m7_undo_after_a_project_rename() {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    for summary in ["A", "B", "C", "D"] {
        cli.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", summary]);
    }
    cli.ok(&["create", "--project", "DEMO", "--type", "Epic", "--summary", "P"]);
    cli.ok(&["link", "DEMO-1", "--blocks", "DEMO-2"]);
    let link = cli.last_operation();
    cli.ok(&["edit", "DEMO-3", "--parent", "DEMO-5"]);
    cli.ok(&["edit", "DEMO-3", "--no-parent"]);
    let parent = cli.last_operation();
    cli.ok(&[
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
        "--parent",
        "DEMO-5",
    ]);
    cli.ok(&["recur", "edit", "--project", "DEMO", "rr", "--summary", "RR {n}"]);
    let recur_edit = cli.last_operation();
    cli.ok(&[
        "recur",
        "add",
        "--project",
        "DEMO",
        "gone",
        "--summary",
        "G {n}",
        "--type",
        "Task",
        "--every",
        "daily",
        "--from",
        "2026-12-01",
        "--horizon",
        "0",
    ]);
    cli.ok(&["recur", "remove", "--project", "DEMO", "gone", "--yes"]);
    let recur_remove = cli.last_operation();
    cli.ok(&["view", "save", "--project", "DEMO", "v", "--jql", "status = Done"]);
    cli.ok(&["view", "delete", "--project", "DEMO", "v", "--yes"]);
    let view_delete = cli.last_operation();
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "Del"]);
    cli.ok(&["sprint", "add", "1", "DEMO-4"]);
    cli.ok(&["sprint", "delete", "1", "--yes"]);
    let sprint_delete = cli.last_operation();
    cli.ok(&["project", "rename", "DEMO", "WORK", "--name", "Work", "--yes"]);

    cli.ok(&["undo", &link, "--yes"]);
    assert_eq!(cli.scalar::<i64>("SELECT COUNT(*) FROM links"), 0);
    cli.ok(&["undo", &parent, "--yes"]);
    assert_eq!(cli.ok(&["show", "WORK-3"])["parent"], "WORK-5");
    cli.ok(&["undo", &recur_edit, "--yes"]);
    assert_eq!(cli.scalar::<String>("SELECT summary_template FROM recur_rules WHERE name='rr'"), "R {n}");
    assert_eq!(cli.scalar::<String>("SELECT parent_key FROM recur_rules WHERE name='rr'"), "WORK-5");
    cli.ok(&["undo", &recur_remove, "--yes"]);
    assert_eq!(cli.scalar::<String>("SELECT project_key FROM recur_rules WHERE name='gone'"), "WORK");
    cli.ok(&["undo", &view_delete, "--yes"]);
    assert_eq!(cli.scalar::<String>("SELECT project_key FROM views WHERE name='v'"), "WORK");
    cli.ok(&["undo", &sprint_delete, "--yes"]);
    assert_eq!(cli.scalar::<String>("SELECT project_key FROM sprints WHERE name='Del'"), "WORK");
    assert_eq!(cli.ok(&["list", "--jql", "sprint = 1"])["issues"][0]["key"], "WORK-4");
}

/// M7: after a project is renamed twice, an unlink made before both renames is undone through the
/// uids of the link's tags.
#[test]
fn sync_r3_m7_undo_resolves_old_keys_to_the_renamed_entities() {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    cli.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "A"]);
    cli.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "B"]);
    cli.ok(&["link", "DEMO-1", "--relates", "DEMO-2"]);
    cli.ok(&["unlink", "DEMO-1", "--relates", "DEMO-2"]);
    let unlink = cli.last_operation();
    cli.ok(&["project", "rename", "DEMO", "WORK", "--name", "Work", "--yes"]);
    cli.ok(&["project", "rename", "WORK", "TEAM", "--name", "Team", "--yes"]);
    cli.ok(&["undo", &unlink, "--yes"]);
    let links = cli
        .connection()
        .query_row("SELECT source_key||' '||target_key FROM links", [], |row| row.get::<_, String>(0))
        .unwrap();
    assert!(links == "TEAM-1 TEAM-2" || links == "TEAM-2 TEAM-1", "{links}");
}

/// Low (M12): renaming a project records the alias at the time of the rename, in any delivery
/// order of the log; renaming the type twice gives the same aliases in any order.
#[test]
fn sync_r3_aliases_do_not_depend_on_the_delivery_order() {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    cli.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "A"]);
    cli.ok(&["project", "rename", "DEMO", "WORK", "--name", "Work", "--yes"]);
    cli.ok(&["project", "type", "rename", "WORK", "Task", "Chore"]);
    cli.ok(&["create", "--project", "WORK", "--type", "Chore", "--summary", "B"]);
    cli.ok(&["project", "type", "rename", "WORK", "Chore", "Job"]);
    cli.ok(&["project", "rename", "WORK", "TEAM", "--name", "Team", "--yes"]);
    let created = cli
        .connection()
        .prepare("SELECT alias||' '||created_at FROM project_aliases ORDER BY alias")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(created, vec!["DEMO 2026-12-09T01:03:00.000Z", "WORK 2026-12-09T01:07:00.000Z"]);
    let source = dump(&cli.connection());
    let groups = rs_tickets::sync::read_log(&cli.oplog()).unwrap();
    for order in [vec![6, 5, 4, 3, 2, 1, 0], vec![0, 6, 2, 4, 1, 5, 3], vec![0, 1, 6, 5, 3, 4, 2]] {
        let path = cli.temp.path().join(format!("rebuilt-{order:?}.db"));
        drop(Store::open(&path).unwrap());
        let mut connection = Connection::open(&path).unwrap();
        {
            let mut applier = rs_tickets::store::SqliteApplier::new(&mut connection);
            for index in &order {
                applier.apply_group(&groups[*index]).unwrap();
            }
        }
        let pending: i64 = connection.query_row("SELECT COUNT(*) FROM pending_ops", [], |row| row.get(0)).unwrap();
        assert_eq!(pending, 0);
        assert_same_dump(&source, &dump(&connection), &format!("order {order:?}"));
    }
}
