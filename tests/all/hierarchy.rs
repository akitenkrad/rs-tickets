use tempfile::TempDir;

use crate::support::{create_project, error_json, json, run};

#[test]
fn create_rejects_every_invalid_parent_combination() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "TASK");
    create_project(&db, "OTHER");
    let epic = json(&run(&db, &["create", "--project", "TASK", "--type", "Epic", "--summary", "Epic"]));
    let task = json(&run(
        &db,
        &[
            "create",
            "--project",
            "TASK",
            "--type",
            "Task",
            "--summary",
            "Task",
            "--parent",
            epic["key"].as_str().unwrap(),
        ],
    ));
    let other_epic = json(&run(&db, &["create", "--project", "OTHER", "--type", "Epic", "--summary", "Other"]));

    let cases = [
        vec![
            "create",
            "--project",
            "TASK",
            "--type",
            "Epic",
            "--summary",
            "Bad",
            "--parent",
            task["key"].as_str().unwrap(),
        ],
        vec![
            "create",
            "--project",
            "TASK",
            "--type",
            "Task",
            "--summary",
            "Bad",
            "--parent",
            task["key"].as_str().unwrap(),
        ],
        vec!["create", "--project", "TASK", "--type", "Subtask", "--summary", "Bad"],
        vec![
            "create",
            "--project",
            "TASK",
            "--type",
            "Task",
            "--summary",
            "Bad",
            "--parent",
            other_epic["key"].as_str().unwrap(),
        ],
    ];
    for args in cases {
        assert_eq!(error_json(&run(&db, &args), 1)["code"], "hierarchy");
    }
}

#[test]
fn edit_allows_same_level_type_change_and_rejects_cross_level_change() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "TASK");
    let task = json(&run(&db, &["create", "--project", "TASK", "--type", "Task", "--summary", "Task"]));
    let changed = json(&run(&db, &["edit", "TASK-1", "--type", "バグ"]));
    assert_eq!(changed["type"], "Bug");
    let error = error_json(&run(&db, &["edit", task["key"].as_str().unwrap(), "--type", "Epic"]), 1);
    assert_eq!(error["code"], "hierarchy");
}
