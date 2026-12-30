use serde_json::json;
use tempfile::TempDir;

use crate::support::{error_json, json, run};

#[test]
fn project_create_installs_default_types_aliases_and_statuses() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");

    json(&run(&db, &["project", "create", "TASK", "--name", "My tasks"]));
    let project = json(&run(&db, &["project", "show", "TASK"]));

    assert_eq!(project["schema"], "rs-tickets.project/v1");
    assert_eq!(project["key"], "TASK");
    assert_eq!(project["name"], "My tasks");
    assert_eq!(project["next_seq"], 1);
    assert_eq!(
        project["issue_types"],
        json!([
            {"name":"Epic","hierarchy":1,"aliases":["エピック"]},
            {"name":"Task","hierarchy":0,"aliases":["タスク"]},
            {"name":"Bug","hierarchy":0,"aliases":["バグ"]},
            {"name":"Subtask","hierarchy":-1,"aliases":["Sub-task","サブタスク"]}
        ])
    );
    assert_eq!(
        project["statuses"],
        json!([
            {"name":"To Do","category":"new","position":0,"pinned":false},
            {"name":"In Progress","category":"indeterminate","position":1,"pinned":false},
            {"name":"Done","category":"done","position":2,"pinned":false}
        ])
    );
}

#[test]
fn project_create_rejects_duplicates_and_invalid_keys() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    json(&run(&db, &["project", "create", "TASK", "--name", "Tasks"]));

    for args in [
        vec!["project", "create", "TASK", "--name", "Again"],
        vec!["project", "create", "task", "--name", "Lower"],
        vec!["project", "create", "BAD-KEY", "--name", "Punctuation"],
    ] {
        assert_eq!(error_json(&run(&db, &args), 1)["code"], "invalid");
    }
}

#[test]
fn project_configuration_commands_cover_require_status_pin_workflow_and_list() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    json(&run(&db, &["project", "create", "TASK", "--name", "Tasks"]));
    json(&run(
        &db,
        &[
            "project",
            "require",
            "TASK",
            "--type",
            "Task",
            "--field",
            "due_date",
            "--field",
            "start_date",
        ],
    ));
    json(&run(
        &db,
        &[
            "status",
            "add",
            "TASK",
            "Review",
            "--category",
            "indeterminate",
            "--pinned",
            "--position",
            "7",
        ],
    ));
    json(&run(&db, &["status", "unpin", "TASK", "Review"]));
    json(&run(&db, &["status", "pin", "TASK", "Review"]));
    json(&run(
        &db,
        &["workflow", "allow", "TASK", "--from", "To Do", "--to", "Review", "--name", "Start review"],
    ));

    let project = json(&run(&db, &["project", "show", "TASK"]));
    assert!(
        project["required_fields"]
            .as_array()
            .unwrap()
            .contains(&json!({"type":"Task","field":"due_date"}))
    );
    assert!(
        project["statuses"]
            .as_array()
            .unwrap()
            .contains(&json!({"name":"Review","category":"indeterminate","position":7,"pinned":true}))
    );
    assert_eq!(project["transitions"], json!([{"from":"To Do","to":"Review","name":"Start review"}]));

    let projects = json(&run(&db, &["project", "list"]));
    assert_eq!(projects["projects"], json!([{"key":"TASK","name":"Tasks","next_seq":1}]));
    json(&run(
        &db,
        &[
            "project",
            "unrequire",
            "TASK",
            "--type",
            "Task",
            "--field",
            "due_date",
            "--field",
            "start_date",
        ],
    ));
    json(&run(&db, &["workflow", "clear", "TASK"]));
    let cleared = json(&run(&db, &["project", "show", "TASK"]));
    assert_eq!(cleared["required_fields"], json!([]));
    assert_eq!(cleared["transitions"], json!([]));
}

#[test]
fn project_fields_accept_multiple_values_and_repeated_flags() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    json(&run(&db, &["project", "create", "TASK", "--name", "Tasks"]));

    let required = json(&run(
        &db,
        &[
            "project",
            "require",
            "TASK",
            "--type",
            "タスク",
            "--field",
            "due_date",
            "start_date",
            "--field",
            "priority",
            "story_points",
        ],
    ));
    for field in ["due_date", "start_date", "priority", "story_points"] {
        assert!(
            required["required_fields"]
                .as_array()
                .unwrap()
                .contains(&json!({"type":"Task","field":field}))
        );
    }

    let unrequired = json(&run(
        &db,
        &[
            "project",
            "unrequire",
            "TASK",
            "--type",
            "Task",
            "--field",
            "due_date",
            "start_date",
            "--field",
            "priority",
            "story_points",
        ],
    ));
    assert_eq!(unrequired["required_fields"], json!([]));
}
