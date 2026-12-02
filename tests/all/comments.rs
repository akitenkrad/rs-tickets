use serde_json::json;
use tempfile::TempDir;

use crate::support::{NOW, create_project, create_task, json, run, run_with_stdin};

#[test]
fn comments_are_returned_oldest_first_and_stdin_is_supported() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "Discuss");
    json(&run(&db, &["comment", "MYTASK-1", "--body", "First"]));
    json(&run_with_stdin(&db, &["comment", "MYTASK-1", "--body-file", "-"], "Second\n"));
    let shown = json(&run(&db, &["show", "MYTASK-1", "--comments", "--history"]));
    assert_eq!(
        shown["comments"],
        json!([
            {"id":1,"body":"First","created":NOW,"updated":NOW,"source":"local"},
            {"id":2,"body":"Second\n","created":NOW,"updated":NOW,"source":"local"}
        ])
    );
    assert_eq!(
        shown["history"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["kind"] == "commented")
            .count(),
        2
    );
}
