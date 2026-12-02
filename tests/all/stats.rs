use tempfile::TempDir;

use crate::support::{create_project, json, run};

#[test]
fn stats_counts_categories_pinned_and_due_open_independently_without_epics_or_done() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    json(&run(
        &db,
        &["status", "add", "MYTASK", "Review", "--category", "indeterminate", "--pinned"],
    ));
    for (issue_type, summary, parent, due) in [
        ("Epic", "epic due", None, Some("2026-12-01")),
        ("Task", "both", Some("MYTASK-1"), Some("2026-12-01")),
        ("Task", "done due", Some("MYTASK-1"), Some("2026-12-01")),
        ("Subtask", "pinned", Some("MYTASK-2"), None),
        ("Task", "today", None, Some("2026-12-02")),
    ] {
        let mut args = vec!["create", "--project", "MYTASK", "--type", issue_type, "--summary", summary];
        if let Some(parent) = parent {
            args.extend(["--parent", parent]);
        }
        if let Some(due) = due {
            args.extend(["--due", due]);
        }
        json(&run(&db, &args));
    }
    json(&run(&db, &["transition", "MYTASK-2", "Review"]));
    json(&run(&db, &["transition", "MYTASK-3", "Done"]));
    json(&run(&db, &["transition", "MYTASK-4", "Review"]));

    let stats = json(&run(&db, &["stats"]));
    assert_eq!(stats["schema"], "rs-tickets.stats/v1");
    assert_eq!(stats["by_category"], serde_json::json!({"new":2,"indeterminate":2,"done":1}));
    assert_eq!(stats["pinned_open"], 2);
    assert_eq!(stats["due_open"], 2);
    assert!(stats.get("open_attention").is_none());
}

#[test]
fn stats_applies_jql_before_counting() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    for summary in ["alpha", "beta"] {
        json(&run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", summary]));
    }
    let stats = json(&run(&db, &["stats", "--jql", "summary ~ alpha"]));
    assert_eq!(stats["by_category"], serde_json::json!({"new":1,"indeterminate":0,"done":0}));
}
