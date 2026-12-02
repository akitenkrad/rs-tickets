use serde_json::json;
use tempfile::TempDir;

use crate::support::{create_project, create_task, error_json, json, run};

#[test]
fn all_link_types_expose_direction_and_verbs() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    for summary in ["One", "Two", "Three", "Four", "Five"] {
        create_task(&db, summary);
    }
    for (flag, other) in [
        ("--relates", "MYTASK-2"),
        ("--blocks", "MYTASK-3"),
        ("--duplicates", "MYTASK-4"),
        ("--clones", "MYTASK-5"),
    ] {
        json(&run(&db, &["link", "MYTASK-1", flag, other]));
    }
    let source = json(&run(&db, &["show", "MYTASK-1"]));
    let links = source["links"].as_array().unwrap();
    for expected in [
        json!({"type":"Relates","direction":"outward","verb":"relates to","key":"MYTASK-2"}),
        json!({"type":"Blocks","direction":"outward","verb":"blocks","key":"MYTASK-3"}),
        json!({"type":"Duplicate","direction":"outward","verb":"duplicates","key":"MYTASK-4"}),
        json!({"type":"Cloners","direction":"outward","verb":"clones","key":"MYTASK-5"}),
    ] {
        assert!(links.contains(&expected), "{links:?}");
    }
    let target = json(&run(&db, &["show", "MYTASK-3"]));
    assert_eq!(
        target["links"],
        json!([{"type":"Blocks","direction":"inward","verb":"is blocked by","key":"MYTASK-1"}])
    );
    for (key, expected) in [
        (
            "MYTASK-2",
            json!({"type":"Relates","direction":"inward","verb":"relates to","key":"MYTASK-1"}),
        ),
        (
            "MYTASK-4",
            json!({"type":"Duplicate","direction":"inward","verb":"is duplicated by","key":"MYTASK-1"}),
        ),
        (
            "MYTASK-5",
            json!({"type":"Cloners","direction":"inward","verb":"is cloned by","key":"MYTASK-1"}),
        ),
    ] {
        assert_eq!(json(&run(&db, &["show", key]))["links"], json!([expected]));
    }
}

#[test]
fn relates_is_symmetric_idempotent_and_unlink_removes_it() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "One");
    create_task(&db, "Two");
    json(&run(&db, &["link", "MYTASK-2", "--relates", "MYTASK-1"]));
    json(&run(&db, &["link", "MYTASK-1", "--relates", "MYTASK-2"]));
    let shown = json(&run(&db, &["show", "MYTASK-2", "--history"]));
    assert_eq!(shown["links"].as_array().unwrap().len(), 1);
    assert_eq!(shown["links"][0]["direction"], "inward");
    json(&run(&db, &["unlink", "MYTASK-2", "--relates", "MYTASK-1"]));
    assert_eq!(json(&run(&db, &["show", "MYTASK-1"]))["links"], json!([]));
}

#[test]
fn self_link_is_invalid() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "One");
    assert_eq!(error_json(&run(&db, &["link", "MYTASK-1", "--blocks", "MYTASK-1"]), 1)["code"], "invalid");
}
