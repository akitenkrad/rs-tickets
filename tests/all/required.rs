use serde_json::json;
use std::fs;
use tempfile::TempDir;

use crate::support::{create_project, error_json, json, run};

#[test]
fn missing_required_fields_are_reported_in_canonical_order() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    json(&run(
        &db,
        &[
            "project",
            "require",
            "MYTASK",
            "--type",
            "Task",
            "--field",
            "start_date",
            "--field",
            "due_date",
            "--field",
            "priority",
            "--field",
            "story_points",
            "--field",
            "description",
        ],
    ));
    let error = error_json(
        &run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Incomplete"]),
        1,
    );
    assert_eq!(error["code"], "missing_fields");
    assert_eq!(
        error["details"]["fields"],
        json!(["due_date", "start_date", "priority", "story_points", "description"])
    );
}

#[test]
fn cli_create_does_not_apply_tui_create_defaults_or_templates() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    fs::write(
        temp.path().join("config.toml"),
        "[create]\ndefault_start = \"today\"\ndefault_due = \"+7d\"\n\n[create.templates]\nTask = \"configured body\"\n",
    )
    .unwrap();
    json(&run(
        &db,
        &[
            "project",
            "require",
            "MYTASK",
            "--type",
            "Task",
            "--field",
            "start_date",
            "--field",
            "due_date",
            "--field",
            "description",
        ],
    ));

    let error = error_json(
        &run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Still incomplete"]),
        1,
    );
    assert_eq!(error["code"], "missing_fields");
    assert_eq!(error["details"]["fields"], json!(["due_date", "start_date", "description"]));
}

#[test]
fn required_field_cannot_be_cleared_by_edit() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let issue = json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Complete",
            "--due",
            "2026-12-31",
        ],
    ));
    json(&run(&db, &["project", "require", "MYTASK", "--type", "Task", "--field", "due_date"]));
    let error = error_json(&run(&db, &["edit", issue["key"].as_str().unwrap(), "--clear-due"]), 1);
    assert_eq!(error["code"], "missing_fields");
    assert_eq!(error["details"], json!({"fields":["due_date"]}));
}

#[test]
fn existing_issue_missing_newly_required_field_can_edit_summary() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let issue = json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Legacy",
            "--due",
            "2026-12-31",
        ],
    ));
    json(&run(
        &db,
        &["project", "require", "MYTASK", "--type", "Task", "--field", "due_date", "start_date"],
    ));

    let edited = json(&run(&db, &["edit", issue["key"].as_str().unwrap(), "--summary", "Renamed"]));
    assert_eq!(edited["summary"], "Renamed");
    assert_eq!(edited["due"], "2026-12-31");
    assert!(edited["start"].is_null());
    assert_eq!(edited["version"], 2);
}

#[test]
fn existing_issue_cannot_clear_required_field_that_had_a_value() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let issue = json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Legacy",
            "--due",
            "2026-12-31",
        ],
    ));
    json(&run(
        &db,
        &["project", "require", "MYTASK", "--type", "Task", "--field", "due_date", "start_date"],
    ));

    let error = error_json(&run(&db, &["edit", issue["key"].as_str().unwrap(), "--clear-due"]), 1);
    assert_eq!(error["code"], "missing_fields");
    assert_eq!(error["details"]["fields"], json!(["due_date"]));
}

#[test]
fn type_change_ignores_newly_required_fields_that_were_already_empty() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let issue = json(&run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Legacy"]));
    json(&run(&db, &["project", "require", "MYTASK", "--type", "Bug", "--field", "start_date"]));

    let edited = json(&run(&db, &["edit", issue["key"].as_str().unwrap(), "--type", "Bug"]));
    assert_eq!(edited["type"], "Bug");
    assert!(edited["start"].is_null());
    assert_eq!(edited["version"], 2);
}

#[test]
fn rejected_create_does_not_consume_the_project_sequence() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    json(&run(&db, &["project", "require", "MYTASK", "--type", "Task", "--field", "due_date"]));
    assert_eq!(
        error_json(
            &run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Rejected"]),
            1
        )["code"],
        "missing_fields"
    );
    let created = json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Accepted",
            "--due",
            "2026-12-31",
        ],
    ));
    assert_eq!(created["key"], "MYTASK-1");
}
