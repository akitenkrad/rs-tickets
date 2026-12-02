use tempfile::TempDir;

use crate::support::{create_project, issue_keys, json, run};

#[test]
fn date_and_priority_nulls_sort_last_in_both_directions() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    for (summary, due, priority) in [
        ("null", None, None),
        ("late-low", Some("2026-12-10"), Some("Low")),
        ("early-high", Some("2026-12-03"), Some("High")),
    ] {
        let mut args = vec!["create", "--project", "MYTASK", "--type", "Task", "--summary", summary];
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
        ["MYTASK-3", "MYTASK-2", "MYTASK-1"]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY due DESC"]))),
        ["MYTASK-2", "MYTASK-3", "MYTASK-1"]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY priority ASC"]))),
        ["MYTASK-2", "MYTASK-3", "MYTASK-1"]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY priority DESC"]))),
        ["MYTASK-3", "MYTASK-2", "MYTASK-1"]
    );
}

#[test]
fn priority_status_and_key_ties_follow_the_defined_stable_order() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    for summary in ["new", "progress", "done", "new-again"] {
        json(&run(
            &db,
            &[
                "create",
                "--project",
                "MYTASK",
                "--type",
                "Task",
                "--summary",
                summary,
                "--priority",
                "Medium",
            ],
        ));
    }
    json(&run(&db, &["transition", "MYTASK-2", "In Progress"]));
    json(&run(&db, &["transition", "MYTASK-3", "Done"]));

    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY status ASC"]))),
        ["MYTASK-1", "MYTASK-4", "MYTASK-2", "MYTASK-3"]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--jql", "ORDER BY priority DESC"]))),
        ["MYTASK-1", "MYTASK-2", "MYTASK-3", "MYTASK-4"]
    );
    assert_eq!(issue_keys(&json(&run(&db, &["list"]))), ["MYTASK-1", "MYTASK-2", "MYTASK-3", "MYTASK-4"]);
}
