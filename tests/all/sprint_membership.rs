use tempfile::tempdir;

use super::support::{create_project, create_task, error_json, json, run};

#[test]
fn sprint_membership_reassigns_only_level_zero_and_subtasks_follow_the_parent() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let task = create_task(&db, "Task");
    let epic = json(&run(&db, &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "Epic"]));
    let subtask = json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Subtask",
            "--parent",
            task["key"].as_str().unwrap(),
            "--summary",
            "Child",
        ],
    ));
    let first = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "First"]));
    let second = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Second"]));
    let first_id = first["id"].as_i64().unwrap().to_string();
    let second_id = second["id"].as_i64().unwrap().to_string();

    for key in [epic["key"].as_str().unwrap(), subtask["key"].as_str().unwrap()] {
        let rejected = run(&db, &["sprint", "add", &first_id, key]);
        assert_eq!(error_json(&rejected, 1)["code"], "hierarchy");
    }

    let key = task["key"].as_str().unwrap();
    json(&run(&db, &["sprint", "add", &first_id, key]));
    json(&run(&db, &["sprint", "add", &first_id, key]));
    let history = json(&run(&db, &["show", key, "--history"]));
    assert_eq!(
        history["history"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"] == "sprint_moved")
            .count(),
        1
    );

    json(&run(&db, &["sprint", "add", &second_id, key]));
    assert!(
        json(&run(&db, &["sprint", "show", &first_id, "--issues"]))["issues"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(json(&run(&db, &["show", key]))["sprint"]["id"], second["id"]);
    assert_eq!(json(&run(&db, &["show", subtask["key"].as_str().unwrap()]))["sprint"]["id"], second["id"]);

    json(&run(&db, &["sprint", "remove", key]));
    assert!(json(&run(&db, &["show", key]))["sprint"].is_null());
    assert!(json(&run(&db, &["show", subtask["key"].as_str().unwrap()]))["sprint"].is_null());
}
