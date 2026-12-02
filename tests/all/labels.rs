use serde_json::json;
use tempfile::TempDir;

use crate::support::{create_project, create_task, error_json, json, run};

#[test]
fn labels_add_remove_sort_validate_and_no_op() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let created = json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Labels",
            "--label",
            "zeta",
            "--label",
            "alpha",
        ],
    ));
    assert_eq!(created["labels"], json!(["alpha", "zeta"]));
    let edited = json(&run(&db, &["edit", "MYTASK-1", "--add-label", "alpha", "--remove-label", "missing"]));
    assert_eq!(edited["version"], 1);
    let removed = json(&run(&db, &["edit", "MYTASK-1", "--remove-label", "zeta"]));
    assert_eq!(removed["labels"], json!(["alpha"]));
    for label in ["", "has space", "has,comma"] {
        assert_eq!(error_json(&run(&db, &["edit", "MYTASK-1", "--add-label", label]), 1)["code"], "invalid");
    }
    let _ = create_task(&db, "keep helper used");
}
