use serde_json::json;
use tempfile::TempDir;

use crate::support::{NOW, create_project, json, run, run_with_stdin};

#[test]
fn create_allocates_monotonic_keys_defaults_and_created_history() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");

    for seq in 1..=3 {
        let issue = json(&run(
            &db,
            &["create", "--project", "MYTASK", "--type", "タスク", "--summary", &format!("Task {seq}")],
        ));
        assert_eq!(issue["key"], format!("MYTASK-{seq}"));
        assert_eq!(issue["seq"], seq);
        assert_eq!(issue["status"], "To Do");
        assert_eq!(issue["category"], "new");
        assert_eq!(issue["version"], 1);
    }
    let shown = json(&run(&db, &["show", "MYTASK-1", "--history"]));
    assert_eq!(shown["created"], NOW);
    assert_eq!(
        shown["history"],
        json!([{"at":NOW,"actor":"cli","kind":"created","field":null,"old":null,"new":"Task 1"}])
    );
}

#[test]
fn create_resolves_case_insensitive_alias_and_reads_description_from_stdin() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let task = json(&run(&db, &["create", "--project", "MYTASK", "--type", "tAsK", "--summary", "Parent"]));
    let subtask = json(&run_with_stdin(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "sub-task",
            "--summary",
            "Child",
            "--parent",
            task["key"].as_str().unwrap(),
            "--description-file",
            "-",
        ],
        "Markdown from stdin\n",
    ));
    assert_eq!(subtask["type"], "Subtask");
    assert_eq!(subtask["description"], "Markdown from stdin\n");
    assert_eq!(subtask["parent"], "MYTASK-1");
}
