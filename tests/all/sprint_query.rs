use tempfile::tempdir;

use super::support::{create_project, create_task, issue_keys, json, run};

fn assert_sprint_values_match_show(db: &std::path::Path, issue: &serde_json::Value) {
    let key = issue["key"].as_str().unwrap();
    let shown = json(&run(db, &["show", key]));
    assert_eq!(issue["sprint"], shown["sprint"], "sprint differs for {key}");
    assert_eq!(issue["closed_sprints"], shown["closed_sprints"], "closed_sprints differs for {key}");
}

fn tree_issues(value: &serde_json::Value) -> Vec<&serde_json::Value> {
    let mut issues = Vec::new();
    for group in value["groups"].as_array().unwrap() {
        if !group["epic"].is_null() {
            issues.push(&group["epic"]);
        }
        for task in group["tasks"].as_array().unwrap() {
            issues.push(&task["issue"]);
            issues.extend(task["subtasks"].as_array().unwrap());
        }
    }
    issues
}

#[test]
fn sprint_queries_use_real_open_future_closed_and_empty_memberships() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let active_issue = create_task(&db, "Active");
    let empty_issue = create_task(&db, "Empty");
    let future_issue = create_task(&db, "Future");
    let closed_issue = create_task(&db, "Closed");
    json(&run(&db, &["transition", closed_issue["key"].as_str().unwrap(), "Done"]));

    let closed = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Closed Sprint"]));
    let closed_id = closed["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "add", &closed_id, closed_issue["key"].as_str().unwrap()]));
    json(&run(&db, &["sprint", "start", &closed_id]));
    json(&run(&db, &["sprint", "complete", &closed_id, "--carry-over", "backlog"]));

    let active = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Active Sprint"]));
    let future = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Future Sprint"]));
    let active_id = active["id"].as_i64().unwrap().to_string();
    let future_id = future["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "add", &active_id, active_issue["key"].as_str().unwrap()]));
    json(&run(&db, &["sprint", "start", &active_id]));
    json(&run(&db, &["sprint", "add", &future_id, future_issue["key"].as_str().unwrap()]));

    let cases = [
        (format!("sprint = {active_id}"), vec![active_issue["key"].as_str().unwrap()]),
        ("sprint = \"Active Sprint\"".to_owned(), vec![active_issue["key"].as_str().unwrap()]),
        (
            "sprint in openSprints() ORDER BY key".to_owned(),
            vec![active_issue["key"].as_str().unwrap(), future_issue["key"].as_str().unwrap()],
        ),
        ("sprint in futureSprints()".to_owned(), vec![future_issue["key"].as_str().unwrap()]),
        ("sprint in closedSprints()".to_owned(), vec![closed_issue["key"].as_str().unwrap()]),
        (
            "sprint is EMPTY ORDER BY key".to_owned(),
            vec![empty_issue["key"].as_str().unwrap(), closed_issue["key"].as_str().unwrap()],
        ),
    ];
    for (query, expected) in cases {
        assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", &query]))), expected, "{query}");
    }
}

#[test]
fn issue_array_outputs_match_show_sprint_values() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let open = create_task(&db, "Sprint output open");
    let subtask = json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Subtask",
            "--summary",
            "Sprint output subtask",
            "--parent",
            open["key"].as_str().unwrap(),
        ],
    ));
    let closed = create_task(&db, "Sprint output closed");
    json(&run(&db, &["transition", closed["key"].as_str().unwrap(), "Done"]));

    let closed_sprint = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Closed Sprint"]));
    let closed_id = closed_sprint["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "add", &closed_id, closed["key"].as_str().unwrap()]));
    json(&run(&db, &["sprint", "start", &closed_id]));
    json(&run(&db, &["sprint", "complete", &closed_id, "--carry-over", "backlog"]));

    let open_sprint = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Open Sprint"]));
    let open_id = open_sprint["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "add", &open_id, open["key"].as_str().unwrap()]));

    let expected_keys = [
        open["key"].as_str().unwrap(),
        subtask["key"].as_str().unwrap(),
        closed["key"].as_str().unwrap(),
    ];
    let list = json(&run(&db, &["list", "--jql", "summary ~ \"Sprint output\" ORDER BY key"]));
    for issue in list["issues"].as_array().unwrap() {
        assert_sprint_values_match_show(&db, issue);
    }

    let tree = json(&run(&db, &["list", "--tree", "--jql", "summary ~ \"Sprint output\" ORDER BY key"]));
    for key in expected_keys {
        let issue = tree_issues(&tree)
            .into_iter()
            .find(|issue| issue["key"] == key)
            .unwrap_or_else(|| panic!("tree omitted {key}"));
        assert_sprint_values_match_show(&db, issue);
    }

    let pick = json(&run(&db, &["pick", "Sprint output", "--limit", "10"]));
    for issue in pick["issues"].as_array().unwrap() {
        assert_sprint_values_match_show(&db, issue);
    }
}
