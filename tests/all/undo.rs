use rusqlite::Connection;
use tempfile::TempDir;

use super::support::{create_project, json, run, run_at};

fn create_issue(db: &std::path::Path, summary: &str) -> serde_json::Value {
    json(&run(db, &["create", "--project", "DEMO", "--type", "Task", "--summary", summary]))
}

fn normalized_issue(db: &std::path::Path, key: &str, comments: bool) -> serde_json::Value {
    let mut args = vec!["show", key];
    if comments {
        args.push("--comments");
    }
    let mut value = json(&run(db, &args));
    let object = value.as_object_mut().unwrap();
    object.remove("version");
    object.remove("updated");
    value
}

fn issue_version(db: &std::path::Path, key: &str) -> i64 {
    json(&run(db, &["show", key]))["version"].as_i64().unwrap()
}

fn membership_rows(db: &std::path::Path) -> Vec<(i64, i64, String, String, Option<String>)> {
    let connection = Connection::open(db).unwrap();
    let mut statement = connection
        .prepare("SELECT id, sprint_id, issue_key, added_at, removed_at FROM sprint_issues ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

#[test]
fn undo_list_json_and_confirmed_undo_restore_a_transition() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let issue = create_issue(&db, "undo me");
    let key = issue["key"].as_str().unwrap();
    let before = json(&run(&db, &["show", key]));
    json(&run_at(&db, "2026-12-03T04:05:06.789Z", &["transition", key, "Done"]));

    let listed = json(&run(&db, &["undo", "--list", "--limit", "1"]));
    assert_eq!(listed["schema"], "rs-tickets.operations/v1");
    assert_eq!(listed["operations"][0]["kind"], "transition");
    assert_eq!(listed["operations"][0]["actor"], "cli");
    assert_eq!(listed["operations"][0]["undone"], false);
    assert_eq!(listed["operations"][0]["undoable"], true);

    let preview = json(&run(&db, &["undo"]));
    assert_eq!(preview["schema"], "rs-tickets.undo/v1");
    assert_eq!(preview["undone"], false);
    assert_eq!(json(&run(&db, &["show", key]))["status"], "Done");

    let result = json(&run_at(&db, "2026-12-04T05:06:07.890Z", &["undo", "--yes"]));
    assert_eq!(result["undone"], true);
    assert_eq!(result["affected_issues"], 1);
    let after = json(&run(&db, &["show", key]));
    assert_eq!(after["status"], before["status"]);
    assert_eq!(after["resolved"], before["resolved"]);
    assert!(after["version"].as_i64().unwrap() > before["version"].as_i64().unwrap());
    assert_ne!(after["updated"], before["updated"]);
}

#[test]
fn undo_twice_uses_newest_first_and_creation_does_not_reuse_a_sequence() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let first = create_issue(&db, "first");
    let second = create_issue(&db, "second");

    json(&run(&db, &["undo", "--yes"]));
    let archived_second = json(&run(&db, &["show", second["key"].as_str().unwrap()]));
    assert!(archived_second["archived"].as_str().is_some());
    json(&run(&db, &["undo", "--yes"]));
    let archived_first = json(&run(&db, &["show", first["key"].as_str().unwrap()]));
    assert!(archived_first["archived"].as_str().is_some());

    let third = create_issue(&db, "third");
    assert_eq!(third["key"], "DEMO-3");
}

#[test]
fn specific_undo_is_blocked_by_a_later_operation_on_the_same_issue() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let issue = create_issue(&db, "before");
    let key = issue["key"].as_str().unwrap();
    json(&run(&db, &["edit", key, "--summary", "middle"]));
    let operations = json(&run(&db, &["undo", "--list"]));
    let edit_id = operations["operations"][0]["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["comment", key, "--body", "later"]));

    let refused = run(&db, &["undo", &edit_id, "--yes"]);
    assert_eq!(refused.status.code(), Some(2));
    let message = String::from_utf8(refused.stderr).unwrap();
    assert!(message.contains("undo that first"), "{message}");
    assert_eq!(json(&run(&db, &["show", key]))["summary"], "middle");

    json(&run(&db, &["undo", "--yes"]));
    json(&run(&db, &["undo", &edit_id, "--yes"]));
    assert_eq!(json(&run(&db, &["show", key]))["summary"], "before");
}

#[test]
fn legacy_events_are_not_offered_and_project_operations_are_not_undoable() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let listed = json(&run(&db, &["undo", "--list"]));
    assert_eq!(listed["operations"][0]["kind"], "project");
    assert_eq!(listed["operations"][0]["undoable"], false);
    let id = listed["operations"][0]["id"].as_i64().unwrap().to_string();
    let refused = run(&db, &["undo", &id, "--yes"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8(refused.stderr).unwrap().contains("project"));

    let connection = Connection::open(&db).unwrap();
    connection
        .execute(
            "INSERT INTO events(at, actor, kind) VALUES ('2020-01-01T00:00:00.000Z', 'legacy', 'created')",
            [],
        )
        .unwrap();
    drop(connection);
    let listed_again = json(&run(&db, &["undo", "--list"]));
    assert_eq!(listed_again["operations"].as_array().unwrap().len(), 1);
}

#[test]
fn jira_import_operation_is_recorded_but_refused() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = rs_tickets::store::Store::open(&db).unwrap();
    let fields = super::support::fetch_demo(&mut store);
    rs_tickets::jira::convert(
        &mut store,
        &rs_tickets::jira::ConvertOptions {
            project: "DEMO".to_owned(),
            fields,
        },
    )
    .unwrap();
    let operation = &store.operations(1).unwrap().operations[0];
    assert_eq!(operation.kind, "import");
    assert!(!operation.undoable);
    let error = store.undo(Some(operation.id), "test").unwrap_err();
    assert!(error.to_string().contains("import"));
}

#[test]
fn undo_restores_multi_field_edit_parent_and_labels() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let first_parent = json(&run(&db, &["create", "--project", "DEMO", "--type", "Epic", "--summary", "first parent"]));
    let second_parent = json(&run(
        &db,
        &["create", "--project", "DEMO", "--type", "Epic", "--summary", "second parent"],
    ));
    let task = json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--parent",
            first_parent["key"].as_str().unwrap(),
            "--summary",
            "before",
            "--label",
            "old",
        ],
    ));
    let key = task["key"].as_str().unwrap();
    let before = normalized_issue(&db, key, false);
    let before_version = issue_version(&db, key);

    json(&run(
        &db,
        &[
            "edit",
            key,
            "--summary",
            "after",
            "--parent",
            second_parent["key"].as_str().unwrap(),
            "--priority",
            "High",
            "--add-label",
            "new",
            "--remove-label",
            "old",
        ],
    ));
    json(&run(&db, &["undo", "--yes"]));

    assert_eq!(normalized_issue(&db, key, false), before);
    assert!(issue_version(&db, key) > before_version);
}

#[test]
fn undo_restores_cascading_completion_as_one_operation() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let epic = json(&run(&db, &["create", "--project", "DEMO", "--type", "Epic", "--summary", "epic"]));
    let task = json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--parent",
            epic["key"].as_str().unwrap(),
            "--summary",
            "task",
        ],
    ));
    let child = json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Subtask",
            "--parent",
            task["key"].as_str().unwrap(),
            "--summary",
            "child",
        ],
    ));
    let keys = [
        epic["key"].as_str().unwrap(),
        task["key"].as_str().unwrap(),
        child["key"].as_str().unwrap(),
    ];
    let before = keys.map(|key| normalized_issue(&db, key, false));

    json(&run(&db, &["transition", keys[0], "Done"]));
    let operations = json(&run(&db, &["undo", "--list", "--limit", "1"]));
    assert!(operations["operations"][0]["summary"].as_str().unwrap().contains("+2 children"));
    json(&run(&db, &["undo", "--yes"]));

    for (key, expected) in keys.into_iter().zip(before) {
        assert_eq!(normalized_issue(&db, key, false), expected, "{key}");
    }
}

#[test]
fn undo_restores_comment_and_link_add_remove() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let first = create_issue(&db, "first");
    let second = create_issue(&db, "second");
    let first_key = first["key"].as_str().unwrap();
    let second_key = second["key"].as_str().unwrap();

    let before_comment = normalized_issue(&db, first_key, true);
    json(&run(&db, &["comment", first_key, "--body", "temporary"]));
    json(&run(&db, &["undo", "--yes"]));
    assert_eq!(normalized_issue(&db, first_key, true), before_comment);

    let before_link = normalized_issue(&db, first_key, false);
    json(&run(&db, &["link", first_key, "--blocks", second_key]));
    json(&run(&db, &["undo", "--yes"]));
    assert_eq!(normalized_issue(&db, first_key, false), before_link);

    json(&run(&db, &["link", first_key, "--blocks", second_key]));
    let linked = normalized_issue(&db, first_key, false);
    json(&run(&db, &["unlink", first_key, "--blocks", second_key]));
    json(&run(&db, &["undo", "--yes"]));
    assert_eq!(normalized_issue(&db, first_key, false), linked);
}

#[test]
fn undo_retracts_sprint_add_row_and_restores_removed_membership_visibility() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let issue = create_issue(&db, "sprint issue");
    let key = issue["key"].as_str().unwrap();
    let sprint = json(&run(&db, &["sprint", "create", "--project", "DEMO", "--name", "Sprint-A"]));
    let id = sprint["id"].as_i64().unwrap().to_string();

    let before_add = membership_rows(&db);
    json(&run(&db, &["sprint", "add", &id, key]));
    json(&run(&db, &["undo", "--yes"]));
    assert_eq!(membership_rows(&db), before_add);

    json(&run(&db, &["sprint", "add", &id, key]));
    let before_remove = json(&run(&db, &["sprint", "show", &id, "--issues"]))["issues"].clone();
    json(&run(&db, &["sprint", "remove", key]));
    json(&run(&db, &["undo", "--yes"]));
    assert_eq!(json(&run(&db, &["sprint", "show", &id, "--issues"]))["issues"], before_remove);
}

#[test]
fn undo_restores_sprint_completion_with_new_carry_over_sprint() {
    use rs_tickets::store::Store;

    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let issue = create_issue(&db, "carry me");
    let key = issue["key"].as_str().unwrap();
    let sprint = json(&run(&db, &["sprint", "create", "--project", "DEMO", "--name", "Sprint-A"]));
    let id = sprint["id"].as_i64().unwrap();
    json(&run(&db, &["sprint", "add", &id.to_string(), key]));
    json(&run(&db, &["sprint", "start", &id.to_string()]));
    let before = json(&run(&db, &["sprint", "show", &id.to_string(), "--issues"]));
    let before_issues = before["issues"].clone();

    let mut store = Store::open(&db).unwrap();
    let (_, carry_over) = store.complete_sprint_into_new(id, "cli").unwrap();
    let carry_over_id = carry_over.sprint.id;
    store.undo(None, "cli").unwrap();
    drop(store);

    let restored = json(&run(&db, &["sprint", "show", &id.to_string(), "--issues"]));
    assert_eq!(restored["state"], "active");
    assert_eq!(restored["issues"], before_issues);
    let listed = json(&run(&db, &["sprint", "list", "--project", "DEMO"]));
    assert!(
        listed["sprints"]
            .as_array()
            .unwrap()
            .iter()
            .all(|sprint| sprint["id"].as_i64() != Some(carry_over_id))
    );
    assert!(
        json(&run(&db, &["show", key]))["closed_sprints"]
            .as_array()
            .unwrap()
            .iter()
            .all(|sprint| sprint.as_i64() != Some(carry_over_id))
    );
}

#[test]
fn undo_recreates_deleted_sprint_with_same_visible_sequence_name_and_membership() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let issue = create_issue(&db, "history");
    let key = issue["key"].as_str().unwrap();
    let sprint = json(&run(&db, &["sprint", "create", "--project", "DEMO", "--name", "Disposable"]));
    let id = sprint["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "add", &id, key]));
    json(&run(&db, &["sprint", "remove", key]));
    json(&run(&db, &["sprint", "add", &id, key]));
    let before = json(&run(&db, &["sprint", "show", &id, "--issues"]));
    let before_members = before["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["key"].as_str().unwrap())
        .collect::<Vec<_>>();

    json(&run(&db, &["sprint", "delete", &id, "--yes"]));
    json(&run(&db, &["undo", "--yes"]));

    let after = json(&run(&db, &["sprint", "show", &id, "--issues"]));
    let after_members = after["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["key"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(after["id"], before["id"]);
    assert_eq!(after["name"], before["name"]);
    assert_eq!(after_members, before_members);
}
