use tempfile::tempdir;

use super::support::{create_project, error_json, json, run, run_at};

#[test]
fn sprint_start_prechecks_active_conflicts_and_fills_a_missing_start() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let first = json(&run(
        &db,
        &["sprint", "create", "--project", "MYTASK", "--name", "First", "--end", "2027-01-07"],
    ));
    let second = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Second"]));
    let first_id = first["id"].as_i64().unwrap().to_string();
    let second_id = second["id"].as_i64().unwrap().to_string();

    json(&run(&db, &["sprint", "edit", &first_id, "--clear-start"]));
    let started = json(&run_at(&db, "2026-12-31T15:00:00.000Z", &["sprint", "start", &first_id]));
    assert_eq!(started["state"], "active");
    assert_eq!(started["start"], "2027-01-01");

    let rejected = run(&db, &["sprint", "start", &second_id]);
    assert_eq!(error_json(&rejected, 1)["code"], "workflow");
    assert_eq!(json(&run(&db, &["sprint", "show", &second_id]))["state"], "future");
}

#[test]
fn sprint_days_left_is_clamped_and_closed_sprints_cannot_be_edited() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let sprint = json(&run(
        &db,
        &["sprint", "create", "--project", "MYTASK", "--start", "2026-12-01", "--end", "2026-12-05"],
    ));
    let id = sprint["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "start", &id]));

    assert_eq!(json(&run_at(&db, "2026-12-02T03:00:00.000Z", &["sprint", "show", &id]))["days_left"], 3);
    assert_eq!(json(&run_at(&db, "2026-12-06T03:00:00.000Z", &["sprint", "show", &id]))["days_left"], 0);

    json(&run(&db, &["sprint", "complete", &id, "--carry-over", "backlog"]));
    let rejected = run(&db, &["sprint", "edit", &id, "--goal", "too late"]);
    assert_eq!(error_json(&rejected, 1)["code"], "workflow");
}

#[test]
fn sprint_list_orders_states_and_dates_and_filters_repeated_state_options() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let closed = json(&run(
        &db,
        &[
            "sprint",
            "create",
            "--project",
            "MYTASK",
            "--name",
            "Closed",
            "--start",
            "2026-11-01",
            "--end",
            "2026-11-30",
        ],
    ));
    let closed_id = closed["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "start", &closed_id]));
    json(&run(&db, &["sprint", "complete", &closed_id, "--carry-over", "backlog"]));
    let active = json(&run(
        &db,
        &[
            "sprint",
            "create",
            "--project",
            "MYTASK",
            "--name",
            "Active",
            "--start",
            "2026-12-01",
            "--end",
            "2026-12-07",
        ],
    ));
    let active_id = active["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "start", &active_id]));
    json(&run(
        &db,
        &[
            "sprint",
            "create",
            "--project",
            "MYTASK",
            "--name",
            "Later",
            "--start",
            "2026-12-15",
            "--end",
            "2026-12-21",
        ],
    ));
    json(&run(
        &db,
        &[
            "sprint",
            "create",
            "--project",
            "MYTASK",
            "--name",
            "Earlier",
            "--start",
            "2026-12-08",
            "--end",
            "2026-12-14",
        ],
    ));
    let undated = json(&run(&db, &["sprint", "create", "--project", "MYTASK", "--name", "Undated"]));
    let undated_id = undated["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "edit", &undated_id, "--clear-start"]));

    let listed = json(&run(&db, &["sprint", "list", "--project", "MYTASK"]));
    let names = listed["sprints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sprint| sprint["name"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(names, ["Active", "Earlier", "Later", "Undated", "Closed"]);

    let open = json(&run(
        &db,
        &["sprint", "list", "--project", "MYTASK", "--state", "active", "--state", "future"],
    ));
    assert!(open["sprints"].as_array().unwrap().iter().all(|sprint| sprint["state"] != "closed"));
}
