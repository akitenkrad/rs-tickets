use tempfile::TempDir;

use crate::support::{create_project, issue_keys, json, run};

#[test]
fn date_and_priority_nulls_sort_last_in_both_directions() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "TASK");
    for (summary, due, priority) in [
        ("null", None, None),
        ("late-low", Some("2026-12-10"), Some("Low")),
        ("early-high", Some("2026-12-03"), Some("High")),
    ] {
        let mut args = vec!["create", "--project", "TASK", "--type", "Task", "--summary", summary];
        if let Some(due) = due {
            args.extend(["--due", due]);
        }
        if let Some(priority) = priority {
            args.extend(["--priority", priority]);
        }
        json(&run(&db, &args));
    }
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY due ASC"]))),
        ["TASK-3", "TASK-2", "TASK-1"]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY due DESC"]))),
        ["TASK-2", "TASK-3", "TASK-1"]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY priority ASC"]))),
        ["TASK-2", "TASK-3", "TASK-1"]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY priority DESC"]))),
        ["TASK-3", "TASK-2", "TASK-1"]
    );
}

#[test]
fn priority_status_and_key_ties_follow_the_defined_stable_order() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "TASK");
    for summary in ["new", "progress", "done", "new-again"] {
        json(&run(
            &db,
            &[
                "create",
                "--project",
                "TASK",
                "--type",
                "Task",
                "--summary",
                summary,
                "--priority",
                "Medium",
            ],
        ));
    }
    json(&run(&db, &["transition", "TASK-2", "In Progress"]));
    json(&run(&db, &["transition", "TASK-3", "Done"]));

    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY status ASC"]))),
        ["TASK-1", "TASK-4", "TASK-2", "TASK-3"]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY priority DESC"]))),
        ["TASK-1", "TASK-2", "TASK-3", "TASK-4"]
    );
    assert_eq!(issue_keys(&json(&run(&db, &["list"]))), ["TASK-1", "TASK-2", "TASK-3", "TASK-4"]);
}
