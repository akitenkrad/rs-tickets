use tempfile::TempDir;

use crate::support::{create_project, error_json, issue_keys, json, run};

#[test]
fn query_parser_accepts_boolean_precedence_parentheses_not_in_empty_escapes_and_japanese_bare_words() {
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
            "Task",
            "--summary",
            "日本語 \"引用\" and 'apostrophe'",
            "--label",
            "日本語",
        ],
    ));

    let queries = [
        "project = MYTASK AND (labels = 日本語 OR priority IS NOT EMPTY)",
        "NOT labels IN (other, missing)",
        "labels NOT IN (other, missing)",
        "priority IS NULL",
        r#"summary ~ "日本語 \"引用\" and 'apostrophe'""#,
        r#"summary ~ '日本語 "引用" and \'apostrophe\''"#,
    ];
    for query in queries {
        let value = json(&run(&db, &["list", "--jql", query]));
        assert_eq!(issue_keys(&value), ["MYTASK-1"], "{query}");
    }
}

#[test]
fn query_parser_reports_position_found_and_expected_for_each_error_class() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let cases = [
        ("mystery = x", 0, "mystery", "supported field"),
        ("project ~ MYTASK", 8, "~", "=, !=, IN, or NOT IN"),
        ("(project = MYTASK", 17, "end of input", ")"),
        ("due = tomorrow()", 6, "tomorrow", "supported function"),
    ];
    for (query, position, found, expected) in cases {
        let error = error_json(&run(&db, &["list", "--jql", query]), 1);
        assert_eq!(error["code"], "query", "{query}");
        assert_eq!(error["details"]["position"], position, "{query}");
        assert_eq!(error["details"]["found"], found, "{query}");
        assert_eq!(error["details"]["expected"], expected, "{query}");
        assert!(error["message"].as_str().unwrap().contains(&position.to_string()));
    }
}

#[test]
fn query_error_positions_count_unicode_characters_not_utf8_bytes() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let query = "summary ~ 日本語 AND 未知 = 値";
    let expected_position = "summary ~ 日本語 AND ".chars().count();
    let error = error_json(&run(&db, &["list", "--jql", query]), 1);
    assert_eq!(error["code"], "query");
    assert_eq!(error["details"]["position"], expected_position);
    assert_eq!(error["details"]["found"], "未知");
}

#[test]
fn query_values_are_bound_and_cannot_change_the_sql_statement() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    json(&run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", "safe"]));
    let value = json(&run(&db, &["list", "--jql", r#"summary ~ "' OR 1=1 --""#]));
    assert!(issue_keys(&value).is_empty());
    assert_eq!(json(&run(&db, &["show", "MYTASK-1"]))["summary"], "safe");
}
