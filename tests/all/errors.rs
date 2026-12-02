use rusqlite::Connection;
use tempfile::TempDir;

use crate::support::{create_project, create_task, error_json, json, run};

#[test]
fn exit_codes_zero_one_two_three_and_error_schema_are_stable() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "Codes");
    assert!(run(&db, &["show", "MYTASK-1"]).status.success());
    let invalid = error_json(&run(&db, &["edit", "MYTASK-1", "--add-label", "bad label"]), 1);
    assert_eq!(invalid["schema"], "rs-tickets.error/v1");
    assert_eq!(invalid["code"], "invalid");
    let conflict = error_json(&run(&db, &["edit", "MYTASK-1", "--summary", "No", "--if-version", "99"]), 2);
    assert_eq!(conflict["code"], "conflict");

    let future = temp.path().join("future.db");
    let connection = Connection::open(&future).unwrap();
    connection.pragma_update(None, "user_version", 99).unwrap();
    drop(connection);
    assert_eq!(error_json(&run(&future, &["doctor"]), 3)["code"], "internal");
}

#[test]
fn missing_issue_is_not_found_json_error() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let error = error_json(&run(&db, &["show", "NONE-1"]), 1);
    assert_eq!(error["code"], "not_found");
    assert!(error["details"].as_object().unwrap().is_empty());
    let _ = json(&run(&db, &["doctor"]));
}
