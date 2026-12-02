use tempfile::TempDir;

use crate::support::{create_project, json, run};

#[test]
fn dashboard_jql_queries_all_parse_and_execute() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Epic",
            "--summary",
            "キーワード epic",
            "--label",
            "blog-event",
        ],
    ));
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "キーワード task",
            "--parent",
            "MYTASK-1",
            "--label",
            "blog-idea",
        ],
    ));
    for query in [
        "project = MYTASK AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC",
        "project = MYTASK AND statusCategory = Done ORDER BY updated DESC",
        "project = MYTASK AND labels = blog-event ORDER BY duedate ASC",
        "project = MYTASK AND labels = blog-idea ORDER BY updated DESC",
        "key in (MYTASK-1, MYTASK-2)",
        "project = MYTASK AND statusCategory != Done AND summary ~ \"キーワード\" ORDER BY created DESC",
        "parent = MYTASK-1",
        "sprint in openSprints()",
    ] {
        let value = json(&run(&db, &["list", "--jql", query]));
        assert_eq!(value["schema"], "rs-tickets.list/v1", "{query}");
        assert_eq!(value["query"], query, "{query}");
    }
}
