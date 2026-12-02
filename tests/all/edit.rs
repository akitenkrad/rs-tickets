use serde_json::json;
use tempfile::TempDir;

use crate::support::{NOW, create_project, create_task, error_json, json, run, run_with_stdin};

#[test]
fn edit_changes_each_field_labels_description_and_records_history() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let epic = json(&run(&db, &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "Epic"]));
    let task = create_task(&db, "Original");
    let edited = json(&run_with_stdin(
        &db,
        &[
            "--actor",
            "editor",
            "edit",
            task["key"].as_str().unwrap(),
            "--summary",
            "Edited",
            "--type",
            "Bug",
            "--parent",
            epic["key"].as_str().unwrap(),
            "--priority",
            "High",
            "--start",
            "2026-12-01",
            "--due",
            "2026-12-31",
            "--points",
            "3.5",
            "--add-label",
            "zeta",
            "--add-label",
            "alpha",
            "--description-file",
            "-",
        ],
        "New description",
    ));
    assert_eq!(edited["summary"], "Edited");
    assert_eq!(edited["type"], "Bug");
    assert_eq!(edited["parent"], "MYTASK-1");
    assert_eq!(edited["priority"], "High");
    assert_eq!(edited["start"], "2026-12-01");
    assert_eq!(edited["due"], "2026-12-31");
    assert_eq!(edited["story_points"], 3.5);
    assert_eq!(edited["description"], "New description");
    assert_eq!(edited["labels"], json!(["alpha", "zeta"]));
    assert_eq!(edited["version"], 2);
    let shown = json(&run(&db, &["show", "MYTASK-2", "--history"]));
    let fields = shown["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| event["field"].as_str())
        .collect::<Vec<_>>();
    for field in [
        "summary",
        "description",
        "issue_type",
        "parent",
        "priority",
        "start_date",
        "due_date",
        "story_points",
        "labels",
    ] {
        assert!(fields.contains(&field), "missing {field}: {fields:?}");
    }
    assert!(
        shown["history"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"] != "created")
            .all(|event| event["actor"] == "editor")
    );
}

#[test]
fn no_op_edit_preserves_version_updated_time_and_history() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let issue = create_task(&db, "Same");
    let before = json(&run(&db, &["show", "MYTASK-1", "--history"]));
    let after = json(&run(
        &db,
        &[
            "edit",
            "MYTASK-1",
            "--summary",
            "Same",
            "--type",
            "task",
            "--add-label",
            "once",
            "--remove-label",
            "absent",
        ],
    ));
    assert_eq!(after["version"], 2);
    let no_op = json(&run(
        &db,
        &[
            "edit",
            "MYTASK-1",
            "--summary",
            "Same",
            "--type",
            "タスク",
            "--add-label",
            "once",
            "--remove-label",
            "absent",
            "--if-version",
            "2",
        ],
    ));
    assert_eq!(no_op["version"], 2);
    assert_eq!(no_op["updated"], NOW);
    let history = json(&run(&db, &["show", issue["key"].as_str().unwrap(), "--history"]));
    assert_eq!(
        history["history"].as_array().unwrap().len(),
        before["history"].as_array().unwrap().len() + 1
    );
}

#[test]
fn optimistic_lock_accepts_match_and_rejects_mismatch_without_mutation() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "Versioned");
    let changed = json(&run(&db, &["edit", "MYTASK-1", "--summary", "Version 2", "--if-version", "1"]));
    assert_eq!(changed["version"], 2);
    let error = error_json(&run(&db, &["edit", "MYTASK-1", "--summary", "Must not persist", "--if-version", "1"]), 2);
    assert_eq!(error["code"], "conflict");
    assert_eq!(error["details"], json!({"key":"MYTASK-1","expected":1,"actual":2}));
    let shown = json(&run(&db, &["show", "MYTASK-1"]));
    assert_eq!(shown["summary"], "Version 2");
    assert_eq!(shown["version"], 2);
}

#[test]
fn edit_clears_parent_priority_dates_and_story_points() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let epic = json(&run(&db, &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "Epic"]));
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Clear",
            "--parent",
            epic["key"].as_str().unwrap(),
            "--priority",
            "Medium",
            "--start",
            "2026-12-01",
            "--due",
            "2026-12-31",
            "--points",
            "8",
        ],
    ));
    let cleared = json(&run(
        &db,
        &[
            "edit",
            "MYTASK-2",
            "--no-parent",
            "--clear-priority",
            "--clear-start",
            "--clear-due",
            "--clear-points",
        ],
    ));
    for field in ["parent", "priority", "start", "due", "story_points"] {
        assert_eq!(cleared[field], json!(null), "{field}");
    }
}
