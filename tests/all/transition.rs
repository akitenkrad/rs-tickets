use serde_json::json;
use tempfile::TempDir;

use crate::support::{NOW, create_project, create_task, error_json, json, run};

#[test]
fn transitions_lists_default_and_configured_candidates() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "Flow");
    let defaults = json(&run(&db, &["transitions", "MYTASK-1"]));
    assert_eq!(defaults["current"], "To Do");
    assert_eq!(defaults["available"].as_array().unwrap().len(), 2);
    json(&run(
        &db,
        &["workflow", "allow", "MYTASK", "--from", "To Do", "--to", "In Progress", "--name", "Start"],
    ));
    let configured = json(&run(&db, &["transitions", "MYTASK-1"]));
    assert_eq!(
        configured["available"],
        json!([{"status":"In Progress","category":"indeterminate","name":"Start"}])
    );
}

#[test]
fn transition_sets_clears_resolved_and_same_status_is_no_op() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "Flow");
    let done = json(&run(&db, &["transition", "MYTASK-1", "Done"]));
    assert_eq!(done["resolved"], NOW);
    assert_eq!(done["version"], 2);
    let same = json(&run(&db, &["transition", "MYTASK-1", "Done", "--if-version", "2"]));
    assert_eq!(same["version"], 2);
    let reopened = json(&run(&db, &["transition", "MYTASK-1", "To Do"]));
    assert_eq!(reopened["resolved"], json!(null));
    assert_eq!(reopened["version"], 3);
}

#[test]
fn transition_enforces_workflow_and_optimistic_lock() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "Flow");
    json(&run(&db, &["workflow", "allow", "MYTASK", "--from", "To Do", "--to", "In Progress"]));
    assert_eq!(error_json(&run(&db, &["transition", "MYTASK-1", "Done"]), 1)["code"], "workflow");
    assert_eq!(
        error_json(&run(&db, &["transition", "MYTASK-1", "In Progress", "--if-version", "7"]), 2)["code"],
        "conflict"
    );
    let shown = json(&run(&db, &["show", "MYTASK-1"]));
    assert_eq!(shown["status"], "To Do");
    assert_eq!(shown["version"], 1);
}
