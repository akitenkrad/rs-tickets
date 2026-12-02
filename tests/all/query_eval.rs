use tempfile::TempDir;

use crate::support::{create_project, error_json, issue_keys, json, run};

fn populated() -> (TempDir, std::path::PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    json(&run(
        &db,
        &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "検索エピック"],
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
            "Keyword Alpha",
            "--parent",
            "MYTASK-1",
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
            "MYTASK",
            "--type",
            "Subtask",
            "--summary",
            "Child",
            "--parent",
            "MYTASK-2",
            "--due",
            "2026-12-09",
            "--label",
            "beta",
        ],
    ));
    json(&run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Unlabelled"]));
    json(&run(&db, &["comment", "MYTASK-4", "--body", "Needle in comment"]));
    json(&run(&db, &["transition", "MYTASK-3", "Done"]));
    (temp, db)
}

#[test]
fn query_evaluates_scalar_alias_category_hierarchy_parent_and_date_fields() {
    let (_temp, db) = populated();
    let cases: [(&str, &[&str]); 18] = [
        ("project = mytask", &["MYTASK-1", "MYTASK-2", "MYTASK-3", "MYTASK-4"]),
        ("issuekey = MYTASK-2", &["MYTASK-2"]),
        ("id >= MYTASK-3", &["MYTASK-3", "MYTASK-4"]),
        ("key < MYTASK-2", &["MYTASK-1"]),
        ("issuetype = タスク", &["MYTASK-2", "MYTASK-4"]),
        ("type in (epic, sub-task)", &["MYTASK-1", "MYTASK-3"]),
        ("issuetype.hierarchyLevel = -1", &["MYTASK-3"]),
        ("hierarchy > 0", &["MYTASK-1"]),
        ("status = done", &["MYTASK-3"]),
        ("statusCategory = Done", &["MYTASK-3"]),
        ("category != done", &["MYTASK-1", "MYTASK-2", "MYTASK-4"]),
        ("priority = high", &["MYTASK-2"]),
        ("priority IS EMPTY", &["MYTASK-1", "MYTASK-3", "MYTASK-4"]),
        ("parent = MYTASK-1", &["MYTASK-2"]),
        ("parent IN (MYTASK-2)", &["MYTASK-3"]),
        ("startdate < 2026-12-01", &["MYTASK-2"]),
        ("duedate <= 0d", &["MYTASK-2"]),
        ("due = startOfDay()", &["MYTASK-2"]),
    ];
    for (query, expected) in cases {
        let value = json(&run(&db, &["list", "--jql", query]));
        assert_eq!(issue_keys(&value), expected, "{query}");
    }
    let created = json(&run(&db, &["list", "--jql", "created >= 2026-12-02 AND updated <= endOfDay()"]));
    assert_eq!(issue_keys(&created).len(), 4);
    let resolved = json(&run(&db, &["list", "--jql", "resolutiondate IS NOT EMPTY AND resolved <= now()"]));
    assert_eq!(issue_keys(&resolved), ["MYTASK-3"]);
}

#[test]
fn labels_equal_in_and_negative_operators_use_set_membership() {
    let (_temp, db) = populated();
    let cases: [(&str, &[&str]); 6] = [
        ("labels = alpha", &["MYTASK-2"]),
        ("label != alpha", &["MYTASK-1", "MYTASK-3", "MYTASK-4"]),
        ("labels in (alpha, beta)", &["MYTASK-2", "MYTASK-3"]),
        ("labels not in (alpha, beta)", &["MYTASK-1", "MYTASK-4"]),
        ("labels is empty", &["MYTASK-1", "MYTASK-4"]),
        ("labels is not null", &["MYTASK-2", "MYTASK-3"]),
    ];
    for (query, expected) in cases {
        assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", query]))), expected, "{query}");
    }
}

#[test]
fn text_search_covers_summary_description_and_comments_case_insensitively() {
    let (_temp, db) = populated();
    assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", "summary ~ keyword"]))), ["MYTASK-2"]);
    assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", "description ~ needle"]))), ["MYTASK-2"]);
    assert_eq!(issue_keys(&json(&run(&db, &["list", "--jql", "comment ~ NEEDLE"]))), ["MYTASK-4"]);
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "text ~ needle"]))),
        ["MYTASK-2", "MYTASK-4"]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "summary !~ keyword"]))),
        ["MYTASK-1", "MYTASK-3", "MYTASK-4"]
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
        .execute("UPDATE issues SET archived_at = '2026-12-02T03:04:05.678Z' WHERE key = 'MYTASK-4'", [])
        .unwrap();
    drop(connection);
    assert_eq!(json(&run(&db, &["list"]))["total"], 3);
    assert_eq!(json(&run(&db, &["list", "--include-archived"]))["total"], 4);
}
