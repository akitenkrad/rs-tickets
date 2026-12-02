use tempfile::tempdir;

use super::support::{create_project, json, run_at};

fn at(db: &std::path::Path, now: &str, args: &[&str]) -> serde_json::Value {
    json(&run_at(db, now, args))
}

#[test]
fn burndown_reconstructs_five_local_end_of_day_snapshots_from_membership_and_transitions() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let a = at(
        &db,
        "2026-11-01T00:00:00.000Z",
        &["create", "--project", "MYTASK", "--type", "Task", "--summary", "A"],
    );
    let b = at(
        &db,
        "2026-11-01T00:00:00.000Z",
        &["create", "--project", "MYTASK", "--type", "Task", "--summary", "B"],
    );
    let c = at(
        &db,
        "2026-11-01T00:00:00.000Z",
        &["create", "--project", "MYTASK", "--type", "Task", "--summary", "C"],
    );
    let sprint = at(
        &db,
        "2026-11-01T00:00:00.000Z",
        &["sprint", "create", "--project", "MYTASK", "--start", "2026-11-01", "--end", "2026-11-05"],
    );
    let id = sprint["id"].as_i64().unwrap().to_string();
    at(&db, "2026-11-01T01:00:00.000Z", &["sprint", "add", &id, a["key"].as_str().unwrap()]);
    at(&db, "2026-11-02T01:00:00.000Z", &["sprint", "add", &id, b["key"].as_str().unwrap()]);
    at(&db, "2026-11-03T01:00:00.000Z", &["transition", a["key"].as_str().unwrap(), "Done"]);
    at(&db, "2026-11-04T01:00:00.000Z", &["sprint", "remove", b["key"].as_str().unwrap()]);
    at(&db, "2026-11-05T01:00:00.000Z", &["sprint", "add", &id, c["key"].as_str().unwrap()]);

    let report = at(&db, "2026-11-05T12:00:00.000Z", &["sprint", "burndown", &id]);
    assert_eq!(
        report["days"],
        serde_json::json!([
            {"date":"2026-11-01","total":1,"done":0,"remaining":1,"added":1,"removed":0},
            {"date":"2026-11-02","total":2,"done":0,"remaining":2,"added":1,"removed":0},
            {"date":"2026-11-03","total":2,"done":1,"remaining":1,"added":0,"removed":0},
            {"date":"2026-11-04","total":1,"done":1,"remaining":0,"added":0,"removed":1},
            {"date":"2026-11-05","total":2,"done":1,"remaining":1,"added":1,"removed":0}
        ])
    );
}
