use tempfile::TempDir;

use crate::support::{create_project, error_json, json, run};

#[test]
fn create_rejects_impossible_malformed_and_reversed_dates() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    for args in [
        vec![
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Bad",
            "--due",
            "2026-02-30",
        ],
        vec![
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Bad",
            "--start",
            "2026/1/1",
        ],
        vec![
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Bad",
            "--start",
            "2026-12-03",
            "--due",
            "2026-12-02",
        ],
    ] {
        assert_eq!(error_json(&run(&db, &args), 1)["code"], "invalid");
    }
}

#[test]
fn edit_validates_the_complete_resulting_date_pair() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let issue = json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Dates",
            "--start",
            "2026-12-01",
            "--due",
            "2026-12-10",
        ],
    ));
    assert_eq!(
        error_json(&run(&db, &["edit", issue["key"].as_str().unwrap(), "--start", "2026-12-11"]), 1)["code"],
        "invalid"
    );
    assert_eq!(
        error_json(&run(&db, &["edit", issue["key"].as_str().unwrap(), "--due", "2026-02-30"]), 1)["code"],
        "invalid"
    );
}

#[test]
fn date_input_acceptance_boundary_is_byte_stable() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");

    let accepted = run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Canonical",
            "--due",
            "2026-01-05",
        ],
    );
    assert_eq!(json(&accepted)["due"], "2026-01-05");

    for value in [
        "2026-1-5",
        "2026-01-5",
        " 2026-01-05",
        "2026-02-30",
        "2026-13-01",
        "+2026-01-05",
        "02026-01-05",
        "2026-01-05T00:00",
    ] {
        let output = run(
            &db,
            &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Boundary", "--due", value],
        );
        assert_eq!(error_json(&output, 1)["code"], "invalid", "unexpectedly accepted {value:?}");
    }
}
