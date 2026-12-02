use tempfile::tempdir;

use super::support::{create_project, create_task, error_json, issue_keys, json, run};

#[test]
fn sprint_complete_carries_incomplete_issues_and_keeps_done_issues_in_the_closed_sprint() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let open_a = create_task(&db, "Open A");
    let open_b = create_task(&db, "Open B");
    let done = create_task(&db, "Done");
    json(&run(&db, &["transition", done["key"].as_str().unwrap(), "Done"]));
    let source = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Source"]));
    let target = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Target"]));
    let source_id = source["id"].as_i64().unwrap().to_string();
    let target_id = target["id"].as_i64().unwrap().to_string();
    json(&run(
        &db,
        &[
            "sprint",
            "add",
            &source_id,
            open_a["key"].as_str().unwrap(),
            open_b["key"].as_str().unwrap(),
            done["key"].as_str().unwrap(),
        ],
    ));
    json(&run(&db, &["sprint", "start", &source_id]));

    let closed = json(&run(&db, &["sprint", "complete", &source_id, "--carry-over", &target_id]));
    assert_eq!(closed["state"], "closed");
    assert_eq!(
        issue_keys(&json(&run(&db, &["sprint", "show", &source_id, "--issues"]))),
        vec![done["key"].as_str().unwrap()]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["sprint", "show", &target_id, "--issues"]))),
        vec![open_a["key"].as_str().unwrap(), open_b["key"].as_str().unwrap()]
    );
    assert_eq!(
        json(&run(&db, &["show", done["key"].as_str().unwrap()]))["closed_sprints"],
        serde_json::json!([source["id"]])
    );

    json(&run(&db, &["sprint", "start", &target_id]));
    json(&run(&db, &["sprint", "complete", &target_id, "--carry-over", "backlog"]));
    assert!(json(&run(&db, &["show", open_a["key"].as_str().unwrap()]))["sprint"].is_null());
    let history = json(&run(&db, &["show", open_a["key"].as_str().unwrap(), "--history"]));
    assert!(
        history["history"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| { event["kind"] == "sprint_moved" && event["old"] == target_id && event["new"] == "backlog" })
    );
}

#[test]
fn sprint_complete_rolls_back_everything_for_each_invalid_carry_over_target() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let closed = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Closed"]));
    let closed_id = closed["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "start", &closed_id]));
    json(&run(&db, &["sprint", "complete", &closed_id, "--carry-over", "backlog"]));

    let issue = create_task(&db, "Must stay");
    let active = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Active"]));
    let active_id = active["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "add", &active_id, issue["key"].as_str().unwrap()]));
    json(&run(&db, &["sprint", "start", &active_id]));
    let before = json(&run(&db, &["show", issue["key"].as_str().unwrap(), "--history"]));

    create_project(&db, "OTHER");
    let other = json(&run(&db, &["sprint", "create", "--project", "OTHER"]));
    let other_id = other["id"].as_i64().unwrap().to_string();
    for (target, code) in [
        (closed_id.as_str(), "workflow"),
        (active_id.as_str(), "workflow"),
        (other_id.as_str(), "workflow"),
        ("999999", "not_found"),
    ] {
        let rejected = run(&db, &["sprint", "complete", &active_id, "--carry-over", target]);
        assert_eq!(error_json(&rejected, 1)["code"], code);
        assert_eq!(json(&run(&db, &["sprint", "show", &active_id]))["state"], "active");
        assert_eq!(json(&run(&db, &["show", issue["key"].as_str().unwrap()]))["sprint"]["id"], active["id"]);
        assert_eq!(
            json(&run(&db, &["show", issue["key"].as_str().unwrap(), "--history"]))["history"],
            before["history"]
        );
    }
}
