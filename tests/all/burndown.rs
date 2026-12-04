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

fn legacy_status_fixture(db: &std::path::Path, legacy_name: &str) -> String {
    create_project(db, "DEMO");
    let issue = at(
        db,
        "2026-11-01T00:00:00.000Z",
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "Legacy status"],
    );
    let sprint = at(
        db,
        "2026-11-01T00:00:00.000Z",
        &["sprint", "create", "--project", "DEMO", "--start", "2026-11-01", "--end", "2026-11-02"],
    );
    let id = sprint["id"].as_i64().unwrap().to_string();
    at(db, "2026-11-01T01:00:00.000Z", &["sprint", "add", &id, issue["key"].as_str().unwrap()]);
    at(db, "2026-11-02T01:00:00.000Z", &["transition", issue["key"].as_str().unwrap(), "Done"]);
    let connection = rusqlite::Connection::open(db).unwrap();
    connection
        .execute(
            "UPDATE events SET new_value = ?1 WHERE issue_key = ?2 AND kind = 'transitioned'",
            rusqlite::params![legacy_name, issue["key"].as_str().unwrap()],
        )
        .unwrap();
    id
}

#[test]
fn burndown_classifies_renamed_status_from_jira_import_raw() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let id = legacy_status_fixture(&db, "Legacy Done");
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection
        .execute(
            "INSERT INTO import_raw(source,entity,entity_id,fetched_at,json) VALUES ('jira','changelog','DEMO-1','2026-11-02T02:00:00.000Z',?1)",
            [serde_json::json!({
                "values": [{
                    "created": "2026-11-02T01:00:00.000+0000",
                    "items": [{
                        "field": "status",
                        "from": "10",
                        "fromString": "To Do",
                        "to": "12",
                        "toString": "Legacy Done"
                    }]
                }]
            })
            .to_string()],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO import_raw(source,entity,entity_id,fetched_at,json) VALUES ('jira','statuses','DEMO','2026-11-02T02:00:00.000Z',?1)",
            [serde_json::json!([{
                "id": "2",
                "name": "Task",
                "statuses": [{"id": "10", "name": "To Do", "statusCategory": {"key": "new"}},
                             {"id": "12", "name": "Done", "statusCategory": {"key": "done"}}]
            }])
            .to_string()],
        )
        .unwrap();
    drop(connection);

    let report = at(&db, "2026-11-02T12:00:00.000Z", &["sprint", "burndown", &id]);
    assert_eq!(report["days"][0]["remaining"], 1);
    assert_eq!(report["days"][1]["done"], 1);
    assert_eq!(report["days"][1]["remaining"], 0);
}

#[test]
fn burndown_treats_completely_unknown_historical_status_as_not_done() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let id = legacy_status_fixture(&db, "Vanished Status");

    let report = at(&db, "2026-11-02T12:00:00.000Z", &["sprint", "burndown", &id]);
    assert_eq!(report["days"][1]["done"], 0);
    assert_eq!(report["days"][1]["remaining"], 1);
}
