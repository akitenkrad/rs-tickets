use tempfile::TempDir;

use crate::support::{create_project, error_json, issue_keys, json, run};

fn populated() -> (TempDir, std::path::PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "TASK");
    json(&run(&db, &["create", "--project", "TASK", "--type", "Epic", "--summary", "検索エピック"]));
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "TASK",
            "--type",
            "Task",
            "--summary",
            "Keyword Alpha",
            "--parent",
            "TASK-1",
            "--priority",
            "High",
            "--start",
            "2026-11-30",
            "--due",
            "2026-12-02",
            "--label",
            "alpha",
            "--label",
            "shared",
            "--description",
            "Needle in description",
        ],
    ));
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "TASK",
            "--type",
            "Subtask",
            "--summary",
            "Child",
            "--parent",
            "TASK-2",
            "--due",
            "2026-12-09",
            "--label",
            "beta",
        ],
    ));
    json(&run(&db, &["create", "--project", "TASK", "--type", "Task", "--summary", "Unlabelled"]));
    json(&run(&db, &["comment", "TASK-4", "--body", "Needle in comment"]));
    json(&run(&db, &["transition", "TASK-3", "Done"]));
    (temp, db)
}

#[test]
fn query_evaluates_scalar_alias_category_hierarchy_parent_and_date_fields() {
    let (_temp, db) = populated();
    let cases: [(&str, &[&str]); 18] = [
        ("project = task", &["TASK-1", "TASK-2", "TASK-3", "TASK-4"]),
        ("issuekey = TASK-2", &["TASK-2"]),
        ("id >= TASK-3", &["TASK-3", "TASK-4"]),
        ("key < TASK-2", &["TASK-1"]),
        ("issuetype = タスク", &["TASK-2", "TASK-4"]),
        ("type in (epic, sub-task)", &["TASK-1", "TASK-3"]),
        ("issuetype.hierarchyLevel = -1", &["TASK-3"]),
        ("hierarchy > 0", &["TASK-1"]),
        ("status = done", &["TASK-3"]),
        ("statusCategory = Done", &["TASK-3"]),
        ("category != done", &["TASK-1", "TASK-2", "TASK-4"]),
        ("priority = high", &["TASK-2"]),
        ("priority IS EMPTY", &["TASK-1", "TASK-3", "TASK-4"]),
        ("parent = TASK-1", &["TASK-2"]),
        ("parent IN (TASK-2)", &["TASK-3"]),
        ("startdate < 2026-12-01", &["TASK-2"]),
        ("duedate <= 0d", &["TASK-2"]),
        ("due = startOfDay()", &["TASK-2"]),
    ];
    for (query, expected) in cases {
        let value = json(&run(&db, &["list", "--jql", query]));
        assert_eq!(issue_keys(&value), expected, "{query}");
    }
    let created = json(&run(&db, &["list", "--jql", "created >= 2026-12-02 AND updated <= endOfDay()"]));
    assert_eq!(issue_keys(&created).len(), 4);
    let resolved = json(&run(&db, &["list", "--jql", "resolutiondate IS NOT EMPTY AND resolved <= now()"]));
    assert_eq!(issue_keys(&resolved), ["TASK-3"]);
}

#[test]
fn labels_equal_in_and_negative_operators_use_set_membership() {
    let (_temp, db) = populated();
    let cases: [(&str, &[&str]); 6] = [
        ("labels = alpha", &["TASK-2"]),
        ("label != alpha", &["TASK-1", "TASK-3", "TASK-4"]),
        ("labels in (alpha, beta)", &["TASK-2", "TASK-3"]),
        ("labels not in (alpha, beta)", &["TASK-1", "TASK-4"]),
        ("labels is empty", &["TASK-1", "TASK-4"]),
        ("labels is not null", &["TASK-2", "TASK-3"]),
    ];
    for (query, expected) in cases {
        assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", query]))), expected, "{query}");
    }
}

#[test]
fn text_search_covers_summary_description_and_comments_case_insensitively() {
    let (_temp, db) = populated();
    assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", "summary ~ keyword"]))), ["TASK-2"]);
    assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", "description ~ needle"]))), ["TASK-2"]);
    assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", "comment ~ NEEDLE"]))), ["TASK-4"]);
    assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", "text ~ needle"]))), ["TASK-2", "TASK-4"]);
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "summary !~ keyword"]))),
        ["TASK-1", "TASK-3", "TASK-4"]
    );
}

#[test]
fn empty_sprint_storage_makes_all_sprint_functions_match_nothing() {
    let (_temp, db) = populated();
    for query in [
        "sprint = 1",
        "sprint in openSprints()",
        "sprint in closedSprints()",
        "sprint in futureSprints()",
    ] {
        assert!(issue_keys(&json(&run(&db, &["list", "--jql", query]))).is_empty(), "{query}");
    }
    assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", "sprint is empty"]))).len(), 4);
}

#[test]
fn invalid_non_ascii_and_non_padded_dates_return_query_errors_without_panicking() {
    let (_temp, db) = populated();
    for query in ["due = 日本語", "due = 2026-1-2"] {
        let error = error_json(&run(&db, &["list", "--jql", query]), 1);
        assert_eq!(error["code"], "query", "{query}");
        assert_eq!(error["details"]["found"], query.split(" = ").nth(1).unwrap(), "{query}");
    }
}

#[test]
fn list_limit_preserves_total_and_list_issue_shape_omits_description() {
    let (_temp, db) = populated();
    let list = json(&run(&db, &["list", "--limit", "1"]));
    assert_eq!(list["total"], 4);
    assert_eq!(list["issues"].as_array().unwrap().len(), 1);
    assert!(list["issues"][0].get("description").is_none());
    assert!(list["issues"][0].get("due_state").is_some());
}

#[test]
fn archived_issues_are_excluded_unless_explicitly_requested() {
    let (_temp, db) = populated();
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection
        .execute("UPDATE issues SET archived_at = '2026-12-02T03:04:05.678Z' WHERE key = 'TASK-4'", [])
        .unwrap();
    drop(connection);
    assert_eq!(json(&run(&db, &["list"]))["total"], 3);
    assert_eq!(json(&run(&db, &["list", "--include-archived"]))["total"], 4);
}
