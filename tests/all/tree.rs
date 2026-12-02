use tempfile::TempDir;

use crate::support::{create_project, json, run, run_at};

fn create(db: &std::path::Path, issue_type: &str, summary: &str, parent: Option<&str>, due: Option<&str>) {
    let mut args = vec!["create", "--project", "MYTASK", "--type", issue_type, "--summary", summary];
    if let Some(parent) = parent {
        args.extend(["--parent", parent]);
    }
    if let Some(due) = due {
        args.extend(["--due", due]);
    }
    json(&run(db, &args));
}

#[test]
fn tree_builds_epic_task_subtask_and_puts_no_epic_group_last() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create(&db, "Task", "orphan", None, None);
    create(&db, "Epic", "epic", None, None);
    create(&db, "Task", "task", Some("MYTASK-2"), None);
    create(&db, "Subtask", "sub", Some("MYTASK-3"), None);
    create(&db, "Epic", "empty epic", None, None);

    let tree = json(&run(&db, &["list", "--tree"]));
    assert_eq!(tree["schema"], "rs-tickets.tree/v1");
    assert_eq!(tree["groups"].as_array().unwrap().len(), 3);
    assert_eq!(tree["groups"][0]["epic"]["key"], "MYTASK-2");
    assert_eq!(tree["groups"][0]["tasks"][0]["issue"]["key"], "MYTASK-3");
    assert_eq!(tree["groups"][0]["tasks"][0]["subtasks"][0]["key"], "MYTASK-4");
    assert_eq!(tree["groups"][1]["epic"]["key"], "MYTASK-5");
    assert!(tree["groups"][1]["tasks"].as_array().unwrap().is_empty());
    assert!(tree["groups"][2]["epic"].is_null());
    assert_eq!(tree["groups"][2]["tasks"][0]["issue"]["key"], "MYTASK-1");
    assert_eq!(
        tree["groups"][2]["tasks"][0]["subtask_progress"],
        serde_json::json!({"done":0,"total":0,"pct":0})
    );
}

#[test]
fn tree_fetches_missing_parents_as_extra_and_excludes_them_from_every_count() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create(&db, "Epic", "epic", None, None);
    create(&db, "Task", "parent", Some("MYTASK-1"), None);
    create(&db, "Subtask", "match", Some("MYTASK-2"), None);

    let tree = json(&run(&db, &["list", "--tree", "--jql", "key = MYTASK-3"]));
    let group = &tree["groups"][0];
    assert_eq!(group["epic"]["key"], "MYTASK-1");
    assert_eq!(group["extra"], true);
    assert_eq!(group["tasks"][0]["issue"]["key"], "MYTASK-2");
    assert_eq!(group["tasks"][0]["extra"], true);
    assert_eq!(group["stats"]["total"], 1);
    assert_eq!(group["stats"]["task_count"], 0);
    assert_eq!(group["stats"]["subtask_count"], 1);
    assert_eq!(group["tasks"][0]["subtask_progress"], serde_json::json!({"done":0,"total":1,"pct":0}));
}

#[test]
fn tree_stats_match_due_done_nearest_counts_updated_and_ignore_completed_due() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let now = "2026-08-25T12:00:00+09:00";
    create_project(&db, "MYTASK");
    for (issue_type, summary, parent, due) in [
        ("Epic", "epic", None, None),
        ("Task", "done overdue", Some("MYTASK-1"), Some("2026-01-01")),
        ("Task", "overdue", Some("MYTASK-1"), Some("2026-08-24")),
        ("Task", "today", Some("MYTASK-1"), Some("2026-08-25")),
        ("Task", "soon", Some("MYTASK-1"), Some("2026-08-28")),
        ("Task", "later", Some("MYTASK-1"), Some("2026-12-01")),
        ("Subtask", "sub done", Some("MYTASK-6"), None),
    ] {
        let mut args = vec!["create", "--project", "MYTASK", "--type", issue_type, "--summary", summary];
        if let Some(parent) = parent {
            args.extend(["--parent", parent]);
        }
        if let Some(due) = due {
            args.extend(["--due", due]);
        }
        json(&run_at(&db, now, &args));
    }
    json(&run_at(&db, now, &["transition", "MYTASK-2", "Done"]));
    json(&run_at(&db, now, &["transition", "MYTASK-7", "Done"]));

    let tree = json(&run_at(&db, now, &["list", "--tree"]));
    let stats = &tree["groups"][0]["stats"];
    assert_eq!(stats["total"], 6);
    assert_eq!(stats["done"], 2);
    assert_eq!(stats["open"], 4);
    assert_eq!(stats["overdue"], 1);
    assert_eq!(stats["today"], 1);
    assert_eq!(stats["soon"], 1);
    assert_eq!(stats["nearest_due"], "2026-08-24");
    assert_eq!(stats["task_count"], 5);
    assert_eq!(stats["subtask_count"], 1);
    assert_eq!(stats["updated"], "2026-08-25T03:00:00.000Z");
}

#[test]
fn subtask_progress_rounds_percentage_and_empty_tree_is_safe() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create(&db, "Task", "parent", None, None);
    for summary in ["one", "two", "three"] {
        create(&db, "Subtask", summary, Some("MYTASK-1"), None);
    }
    json(&run(&db, &["transition", "MYTASK-2", "Done"]));
    json(&run(&db, &["transition", "MYTASK-3", "Done"]));
    let tree = json(&run(&db, &["list", "--tree"]));
    assert_eq!(
        tree["groups"][0]["tasks"][0]["subtask_progress"],
        serde_json::json!({"done":2,"total":3,"pct":67})
    );

    let empty = json(&run(&db, &["list", "--tree", "--jql", "key = NONE-1"]));
    assert!(empty["groups"].as_array().unwrap().is_empty());
}

#[test]
fn tree_updated_uses_the_latest_non_extra_descendant() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    for (now, issue_type, summary, parent) in [
        ("2026-08-25T01:00:00Z", "Epic", "epic", None),
        ("2026-08-25T02:00:00Z", "Task", "older", Some("MYTASK-1")),
        ("2026-08-25T03:00:00Z", "Task", "latest", Some("MYTASK-1")),
    ] {
        let mut args = vec!["create", "--project", "MYTASK", "--type", issue_type, "--summary", summary];
        if let Some(parent) = parent {
            args.extend(["--parent", parent]);
        }
        json(&run_at(&db, now, &args));
    }
    let tree = json(&run_at(&db, "2026-08-25T04:00:00Z", &["list", "--tree"]));
    assert_eq!(tree["groups"][0]["stats"]["updated"], "2026-08-25T03:00:00.000Z");
}
