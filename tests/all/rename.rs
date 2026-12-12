use std::sync::atomic::{AtomicUsize, Ordering};

use rs_tickets::error::{AppError, AppResult};
use rs_tickets::i18n::Lang;
use rs_tickets::jira::{FetchOptions, FieldOverrides, JiraClient};
use rs_tickets::store::Store;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use rusqlite::Connection;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use super::support::{error_json, issue_keys, json, run};

fn create_project(db: &std::path::Path, key: &str) {
    json(&run(db, &["project", "create", key, "--name", key]));
}

fn create_issue(db: &std::path::Path, project: &str, issue_type: &str, summary: &str, parent: Option<&str>) -> serde_json::Value {
    let mut args = vec!["create", "--project", project, "--type", issue_type, "--summary", summary];
    if let Some(parent) = parent {
        args.extend(["--parent", parent]);
    }
    json(&run(db, &args))
}

fn rename_project(db: &std::path::Path, old: &str, new: &str) -> serde_json::Value {
    json(&run(db, &["project", "rename", old, new, "--yes"]))
}

fn type_text(app: &mut App, value: &str) {
    for character in value.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
}

#[test]
fn v1_database_migrates_to_v7_without_losing_existing_data() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let connection = Connection::open(&db).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v1.sql")).unwrap();
    connection.pragma_update(None, "user_version", 1).unwrap();
    connection
        .execute(
            "INSERT INTO projects(key, name, created_at) VALUES ('DEMO', 'Demo', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO issue_types(project_key, name, hierarchy, position) VALUES ('DEMO', 'Task', 0, 0)",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO statuses(project_key, name, category, position) VALUES ('DEMO', 'To Do', 'new', 0)",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO issues(key, project_key, seq, issue_type, summary, status, created_at, updated_at) VALUES
             ('DEMO-1', 'DEMO', 1, 'Task', 'kept', 'To Do', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
    drop(connection);

    let store = Store::open(&db).unwrap();
    assert_eq!(store.issue("DEMO-1", false, false).unwrap().summary, "kept");
    drop(store);

    let connection = Connection::open(&db).unwrap();
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();
    assert_eq!(version, 7);
    for table in ["project_aliases", "issue_key_aliases"] {
        let exists: i64 = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(exists, 1, "missing table {table}");
    }
}

#[test]
fn project_rename_moves_every_reference_keeps_bodies_and_preview_is_read_only() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    create_issue(&db, "DEMO", "Epic", "Epic", None);
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "Task",
            "--parent",
            "DEMO-1",
            "--label",
            "kept",
            "--description",
            "mentions DEMO-2",
        ],
    ));
    create_issue(&db, "DEMO", "Subtask", "Child", Some("DEMO-2"));
    json(&run(&db, &["comment", "DEMO-3", "--body", "mentions DEMO-3"]));
    json(&run(&db, &["link", "DEMO-2", "--blocks", "DEMO-3"]));
    json(&run(&db, &["transition", "DEMO-3", "In Progress"]));
    let sprint = json(&run(
        &db,
        &[
            "sprint",
            "create",
            "--project",
            "DEMO",
            "--name",
            "Sprint",
            "--start",
            "2026-12-01",
            "--end",
            "2026-12-07",
        ],
    ));
    let sprint_id = sprint["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "add", &sprint_id, "DEMO-2"]));
    let connection = Connection::open(&db).unwrap();
    connection
        .execute(
            "INSERT INTO import_raw(source, entity, entity_id, fetched_at, json) VALUES
             ('jira', 'issue', 'DEMO-2', '2026-01-01T00:00:00Z', '{\"key\":\"DEMO-2\"}')",
            [],
        )
        .unwrap();
    drop(connection);

    let preview = run(&db, &["project", "rename", "DEMO", "TODO"]);
    assert!(!preview.status.success());
    assert_eq!(error_json(&preview, 1)["code"], "invalid");
    assert_eq!(json(&run(&db, &["project", "show", "DEMO"]))["key"], "DEMO");

    let renamed = json(&run(&db, &["project", "rename", "DEMO", "TODO", "--name", "Todo", "--yes"]));
    assert_eq!(renamed["schema"], "rs-tickets.project-renamed/v1");
    assert_eq!(renamed["old"], "DEMO");
    assert_eq!(renamed["new"], "TODO");

    let issue = json(&run(&db, &["show", "DEMO-3", "--comments", "--history"]));
    assert_eq!(issue["key"], "TODO-3");
    assert_eq!(issue["parent"], "TODO-2");
    assert_eq!(issue["comments"][0]["body"], "mentions DEMO-3");
    let task = json(&run(&db, &["show", "TODO-2"]));
    assert_eq!(task["description"], "mentions DEMO-2");
    assert_eq!(task["labels"], serde_json::json!(["kept"]));
    assert_eq!(task["links"][0]["key"], "TODO-3");
    assert_eq!(task["sprint"]["id"], sprint_id.parse::<i64>().unwrap());

    let connection = Connection::open(&db).unwrap();
    let violations: i64 = connection
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(violations, 0);
    for (table, column) in [
        ("issue_types", "project_key"),
        ("issue_type_aliases", "project_key"),
        ("statuses", "project_key"),
        ("transitions", "project_key"),
        ("required_fields", "project_key"),
        ("issues", "project_key"),
        ("sprints", "project_key"),
    ] {
        let count: i64 = connection
            .query_row(&format!("SELECT COUNT(*) FROM {table} WHERE {column} = 'DEMO'"), [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0, "stale project key in {table}");
    }
    let raw: String = connection
        .query_row("SELECT json FROM import_raw WHERE entity_id = 'DEMO-2'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(raw, r#"{"key":"DEMO-2"}"#);
}

#[test]
fn chained_project_renames_resolve_every_historical_key_without_alias_chains() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "A");
    create_issue(&db, "A", "Task", "One", None);
    rename_project(&db, "A", "B");
    rename_project(&db, "B", "C");

    for key in ["A-1", "B-1", "C-1"] {
        assert_eq!(json(&run(&db, &["show", key]))["key"], "C-1");
    }
    for key in ["A", "B", "C"] {
        assert_eq!(json(&run(&db, &["project", "show", key]))["key"], "C");
    }
    let connection = Connection::open(&db).unwrap();
    let targets = connection
        .prepare("SELECT alias, issue_key FROM issue_key_aliases ORDER BY alias")
        .unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(targets, vec![("A-1".into(), "C-1".into()), ("B-1".into(), "C-1".into())]);
}

#[test]
fn query_project_key_in_and_parent_resolve_historical_aliases() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    create_issue(&db, "DEMO", "Epic", "Parent", None);
    create_issue(&db, "DEMO", "Task", "Child", Some("DEMO-1"));
    rename_project(&db, "DEMO", "TODO");

    let exact = json(&run(&db, &["list", "--jql", "project = DEMO AND key = DEMO-2"]));
    assert_eq!(issue_keys(&exact), ["TODO-2"]);
    let in_query = json(&run(&db, &["list", "--jql", "key in (DEMO-2)"]));
    assert_eq!(issue_keys(&in_query), ["TODO-2"]);
    let parent = json(&run(&db, &["list", "--jql", "parent = DEMO-1"]));
    assert_eq!(issue_keys(&parent), ["TODO-2"]);
}

#[test]
fn historical_aliases_work_at_every_issue_and_project_cli_entry() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    create_issue(&db, "DEMO", "Epic", "Top", None);
    create_issue(&db, "DEMO", "Task", "First", Some("DEMO-1"));
    create_issue(&db, "DEMO", "Task", "Second", Some("DEMO-1"));
    rename_project(&db, "DEMO", "TODO");

    json(&run(&db, &["project", "require", "DEMO", "--type", "Task", "--field", "due_date"]));
    json(&run(&db, &["status", "add", "DEMO", "Review", "--category", "indeterminate"]));
    json(&run(&db, &["workflow", "allow", "DEMO", "--from", "To Do", "--to", "Review"]));
    let created = json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "Created through alias",
            "--parent",
            "DEMO-1",
            "--due",
            "2026-12-10",
        ],
    ));
    assert_eq!(created["key"], "TODO-4");
    assert_eq!(created["parent"], "TODO-1");

    assert_eq!(json(&run(&db, &["edit", "DEMO-2", "--summary", "Edited"]))["key"], "TODO-2");
    assert_eq!(json(&run(&db, &["transitions", "DEMO-2"]))["key"], "TODO-2");
    assert_eq!(json(&run(&db, &["transition", "DEMO-2", "Review"]))["key"], "TODO-2");
    assert_eq!(json(&run(&db, &["comment", "DEMO-2", "--body", "alias"]))["key"], "TODO-2");
    let linked = json(&run(&db, &["link", "DEMO-2", "--blocks", "DEMO-3"]));
    assert_eq!(linked["links"][0]["key"], "TODO-3");
    assert_eq!(
        json(&run(&db, &["unlink", "DEMO-2", "--blocks", "DEMO-3"]))["links"],
        serde_json::json!([])
    );

    let sprint = json(&run(&db, &["sprint", "create", "--project", "DEMO", "--name", "Alias sprint"]));
    let id = sprint["id"].as_i64().unwrap().to_string();
    let added = json(&run(&db, &["sprint", "add", &id, "DEMO-2"]));
    assert_eq!(added["issues"][0]["key"], "TODO-2");
    let removed = json(&run(&db, &["sprint", "remove", "DEMO-2"]));
    assert_eq!(removed["removed"], serde_json::json!(["TODO-2"]));
    assert_eq!(json(&run(&db, &["sprint", "list", "--project", "DEMO"]))["sprints"][0]["project"], "TODO");
}

#[test]
fn issue_type_rename_preserves_aliases_and_required_fields_and_theme_hierarchy_works() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    json(&run(&db, &["project", "require", "DEMO", "--type", "Task", "--field", "due_date"]));
    json(&run(&db, &["project", "type", "rename", "DEMO", "Task", "TASK"]));
    let created = json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "Legacy alias",
            "--due",
            "2026-12-10",
        ],
    ));
    assert_eq!(created["type"], "TASK");
    assert!(
        !run(&db, &["create", "--project", "DEMO", "--type", "タスク", "--summary", "Missing due"])
            .status
            .success()
    );

    json(&run(
        &db,
        &["project", "type", "add", "DEMO", "THEME", "--hierarchy", "1", "--position", "0"],
    ));
    let epic = create_issue(&db, "DEMO", "Epic", "Top", None);
    let changed = json(&run(&db, &["edit", epic["key"].as_str().unwrap(), "--type", "THEME"]));
    assert_eq!(changed["type"], "THEME");
    let child = json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "TASK",
            "--summary",
            "Under theme",
            "--parent",
            epic["key"].as_str().unwrap(),
            "--due",
            "2026-12-11",
        ],
    ));
    assert_eq!(child["parent"], epic["key"]);
}

#[test]
fn tui_creation_keeps_the_task_default_after_type_renames() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    create_issue(&db, "DEMO", "Task", "Parent", None);
    json(&run(&db, &["project", "type", "rename", "DEMO", "Task", "TASK"]));
    json(&run(&db, &["project", "type", "rename", "DEMO", "Subtask", "SUBTASK"]));

    let mut app = App::open_with_editor(&db, Some("key = DEMO-1".into()), GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    super::support::tui_command(&mut app, "create");
    type_text(&mut app, "Created child");
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('y')).unwrap();

    let issue = Store::open(&db).unwrap().issue("DEMO-2", false, false).unwrap();
    assert_eq!(issue.issue_type, "TASK");
    assert_eq!(issue.parent, None);
}

struct NeverJiraClient {
    calls: AtomicUsize,
}

impl JiraClient for NeverJiraClient {
    fn get_json(&self, _path: &str) -> AppResult<serde_json::Value> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(AppError::Invalid("network must not be reached".into()))
    }

    fn post_json(&self, _path: &str, _body: &serde_json::Value) -> AppResult<serde_json::Value> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(AppError::Invalid("network must not be reached".into()))
    }
}

#[test]
fn jira_import_rejects_renamed_project_alias_before_network_access() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    rename_project(&db, "DEMO", "TODO");
    let mut store = Store::open(&db).unwrap();
    let client = NeverJiraClient { calls: AtomicUsize::new(0) };
    let error = rs_tickets::jira::fetch(
        &mut store,
        &client,
        &FetchOptions {
            project: "DEMO".into(),
            since: None,
            overrides: FieldOverrides::default(),
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("TODO"), "{error}");
    assert_eq!(client.calls.load(Ordering::SeqCst), 0);
}

#[test]
fn export_restore_preserves_aliases_and_accepts_v1_exports() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source.db");
    let restored = temp.path().join("restored.db");
    let legacy = temp.path().join("legacy.db");
    let export = temp.path().join("export");
    let legacy_export = temp.path().join("legacy-export");
    create_project(&source, "DEMO");
    create_issue(&source, "DEMO", "Task", "One", None);
    rename_project(&source, "DEMO", "TODO");
    json(&run(&source, &["export", "--format", "jsonl", "--out", export.to_str().unwrap()]));
    json(&run(&restored, &["restore", export.to_str().unwrap()]));
    assert_eq!(json(&run(&restored, &["show", "DEMO-1"]))["key"], "TODO-1");

    create_project(&legacy, "OLD");
    create_issue(&legacy, "OLD", "Task", "Legacy", None);
    json(&run(&legacy, &["export", "--format", "jsonl", "--out", legacy_export.to_str().unwrap()]));
    let manifest_path = legacy_export.join("manifest.json");
    let mut manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
    manifest["schema_version"] = 1.into();
    manifest["tables"].as_object_mut().unwrap().remove("project_aliases");
    manifest["tables"].as_object_mut().unwrap().remove("issue_key_aliases");
    std::fs::write(&manifest_path, format!("{}\n", serde_json::to_string(&manifest).unwrap())).unwrap();
    std::fs::remove_file(legacy_export.join("project_aliases.jsonl")).unwrap();
    std::fs::remove_file(legacy_export.join("issue_key_aliases.jsonl")).unwrap();
    let legacy_restored = temp.path().join("legacy-restored.db");
    json(&run(&legacy_restored, &["restore", legacy_export.to_str().unwrap()]));
    assert_eq!(json(&run(&legacy_restored, &["show", "OLD-1"]))["summary"], "Legacy");
}
