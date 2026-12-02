use tempfile::tempdir;

use super::support::{create_project, create_task, issue_keys, json, run};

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
