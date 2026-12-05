use tempfile::tempdir;

use super::support::{create_project, error_json, json, run, run_at};

#[test]
fn sprint_create_defaults_follow_local_iso_weeks_and_existing_open_end_dates() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");

    let first = json(&run_at(&db, "2026-12-28T03:00:00.000Z", &["sprint", "create", "--project", "MYTASK"]));
    assert_eq!(first["name"], "Sprint-53");
    assert_eq!(first["start"], "2026-12-28");
    assert_eq!(first["end"], "2027-01-03");
    assert_eq!(first["goal"], "");

    let second = json(&run_at(&db, "2026-12-28T03:00:00.000Z", &["sprint", "create", "--project", "MYTASK"]));
    assert_eq!(second["name"], "Sprint-1");
    assert_eq!(second["start"], "2027-01-04");
    assert_eq!(second["end"], "2027-01-10");
}

#[test]
fn sprint_create_rejects_invalid_or_reversed_dates_without_writing() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");

    for (start, end) in [("2026-02-30", "2026-03-01"), ("2026-12-05", "2026-12-04")] {
        let output = run(&db, &["sprint", "create", "--project", "MYTASK", "--start", start, "--end", end]);
        assert_eq!(error_json(&output, 1)["code"], "invalid");
    }
    let listed = json(&run(&db, &["sprint", "list", "--project", "MYTASK"]));
    assert_eq!(listed["sprints"].as_array().unwrap().len(), 0);
}
