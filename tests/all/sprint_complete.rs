use tempfile::tempdir;

use rs_tickets::error::AppError;
use rs_tickets::store::Store;

use super::support::{create_project, create_task, error_json, issue_keys, json, run, run_at, run_human, text};

fn create_named_sprint(db: &std::path::Path, name: &str) -> serde_json::Value {
    json(&run(db, &["sprint", "create", "--project", "TASK", "--name", name]))
}

#[test]
fn sprint_complete_carries_incomplete_issues_and_keeps_done_issues_in_the_closed_sprint() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let open_a = create_task(&db, "Open A");
    let open_b = create_task(&db, "Open B");
    let done = create_task(&db, "Done");
    json(&run(&db, &["transition", done["key"].as_str().unwrap(), "Done"]));
    let source = json(&run(&db, &["sprint", "create", "--project", "TASK", "--name", "Source"]));
    let target = json(&run(&db, &["sprint", "create", "--project", "TASK", "--name", "Target"]));
    let source_id = source["id"].as_i64().unwrap().to_string();
    let target_id = target["id"].as_i64().unwrap().to_string();
    json(&run(
        &db,
        &[
            "sprint",
            "add",
            &source_id,
            open_a["key"].as_str().unwrap(),
            open_b["key"].as_str().unwrap(),
            done["key"].as_str().unwrap(),
        ],
    ));
    json(&run(&db, &["sprint", "start", &source_id]));

    let closed = json(&run(&db, &["sprint", "complete", &source_id, "--carry-over", &target_id]));
    assert_eq!(closed["state"], "closed");
    assert_eq!(
        issue_keys(&json(&run(&db, &["sprint", "show", &source_id, "--issues"]))),
        vec![done["key"].as_str().unwrap()]
    );
    assert_eq!(
        issue_keys(&json(&run(&db, &["sprint", "show", &target_id, "--issues"]))),
        vec![open_a["key"].as_str().unwrap(), open_b["key"].as_str().unwrap()]
    );
    assert_eq!(
        json(&run(&db, &["show", done["key"].as_str().unwrap()]))["closed_sprints"],
        serde_json::json!([source["id"]])
    );

    json(&run(&db, &["sprint", "start", &target_id]));
    json(&run(&db, &["sprint", "complete", &target_id, "--carry-over", "backlog"]));
    assert!(json(&run(&db, &["show", open_a["key"].as_str().unwrap()]))["sprint"].is_null());
    let history = json(&run(&db, &["show", open_a["key"].as_str().unwrap(), "--history"]));
    assert!(
        history["history"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| { event["kind"] == "sprint_moved" && event["old"] == target_id && event["new"] == "backlog" })
    );
}

#[test]
fn completing_into_a_new_sprint_reports_the_maximum_date_boundary_without_writing() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let sprint = json(&run(
        &db,
        &[
            "sprint",
            "create",
            "--project",
            "TASK",
            "--name",
            "Maximum",
            "--start",
            "9999-12-20",
            "--end",
            "9999-12-31",
        ],
    ));
    let id = sprint["id"].as_i64().unwrap();
    json(&run(&db, &["sprint", "start", &id.to_string()]));

    let mut store = Store::open(&db).unwrap();
    let error = store.complete_sprint_into_new(id, "test").unwrap_err();
    assert!(matches!(error, AppError::Invalid(ref message) if message.contains("-9999-01-01") && message.contains("9999-12-31")));
    drop(store);

    let shown = json(&run(&db, &["sprint", "show", &id.to_string()]));
    assert_eq!(shown["state"], "active");
    assert_eq!(
        json(&run(&db, &["sprint", "list", "--project", "TASK"]))["sprints"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn sprint_complete_rolls_back_everything_for_each_invalid_carry_over_target() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let closed = json(&run(&db, &["sprint", "create", "--project", "TASK", "--name", "Closed"]));
    let closed_id = closed["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "start", &closed_id]));
    json(&run(&db, &["sprint", "complete", &closed_id, "--carry-over", "backlog"]));

    let issue = create_task(&db, "Must stay");
    let active = json(&run(&db, &["sprint", "create", "--project", "TASK", "--name", "Active"]));
    let active_id = active["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "add", &active_id, issue["key"].as_str().unwrap()]));
    json(&run(&db, &["sprint", "start", &active_id]));
    let before = json(&run(&db, &["show", issue["key"].as_str().unwrap(), "--history"]));

    create_project(&db, "OTHER");
    let other = json(&run(&db, &["sprint", "create", "--project", "OTHER"]));
    let other_id = other["id"].as_i64().unwrap().to_string();
    for (target, code) in [
        (closed_id.as_str(), "workflow"),
        (active_id.as_str(), "workflow"),
        (other_id.as_str(), "workflow"),
        ("999999", "not_found"),
    ] {
        let rejected = run(&db, &["sprint", "complete", &active_id, "--carry-over", target]);
        assert_eq!(error_json(&rejected, 1)["code"], code);
        assert_eq!(json(&run(&db, &["sprint", "show", &active_id]))["state"], "active");
        assert_eq!(json(&run(&db, &["show", issue["key"].as_str().unwrap()]))["sprint"]["id"], active["id"]);
        assert_eq!(
            json(&run(&db, &["show", issue["key"].as_str().unwrap(), "--history"]))["history"],
            before["history"]
        );
    }
}

#[test]
fn deleting_a_future_sprint_returns_open_and_done_issues_and_records_events() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let open = create_task(&db, "Open work");
    let done = create_task(&db, "Finished work");
    json(&run(&db, &["transition", done["key"].as_str().unwrap(), "Done"]));
    let sprint = create_named_sprint(&db, "Week-48");
    let id = sprint["id"].as_i64().unwrap();
    let id_text = id.to_string();
    json(&run(
        &db,
        &["sprint", "add", &id_text, open["key"].as_str().unwrap(), done["key"].as_str().unwrap()],
    ));

    let mut store = Store::open(&db).unwrap();
    let deleted = store.delete_sprint(id, "test").unwrap();
    assert_eq!(deleted.schema, "rs-tickets.sprint-deleted/v1");
    assert_eq!(deleted.id, id);
    assert_eq!(deleted.project, "TASK");
    assert_eq!(deleted.name, "Week-48");
    assert_eq!(deleted.state, "future");
    assert_eq!(
        deleted.returned_to_backlog,
        vec![open["key"].as_str().unwrap(), done["key"].as_str().unwrap()]
    );
    assert!(matches!(store.sprint(id, false), Err(AppError::NotFound(_))));
    assert!(matches!(store.burndown(id), Err(AppError::NotFound(_))));
    assert!(store.issue(open["key"].as_str().unwrap(), false, false).unwrap().sprint.is_none());
    assert!(store.issue(done["key"].as_str().unwrap(), false, false).unwrap().sprint.is_none());
    drop(store);

    let connection = rusqlite::Connection::open(&db).unwrap();
    let mut statement = connection
        .prepare(
            "SELECT kind, issue_key, old_value, new_value FROM events
             WHERE sprint_id = ?1 AND actor = 'test' AND kind IN ('sprint_moved', 'sprint_deleted') ORDER BY id",
        )
        .unwrap();
    let events = statement
        .query_map([id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        events,
        vec![
            (
                "sprint_moved".to_owned(),
                Some(open["key"].as_str().unwrap().to_owned()),
                Some(id_text.clone()),
                Some("backlog".to_owned()),
            ),
            (
                "sprint_moved".to_owned(),
                Some(done["key"].as_str().unwrap().to_owned()),
                Some(id_text),
                Some("backlog".to_owned()),
            ),
            ("sprint_deleted".to_owned(), None, Some("Week-48".to_owned()), None,),
        ]
    );
}

#[test]
fn deleting_an_active_sprint_releases_the_project_active_slot() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let active = create_named_sprint(&db, "Active");
    let future = create_named_sprint(&db, "Future");
    let active_id = active["id"].as_i64().unwrap();
    let future_id = future["id"].as_i64().unwrap();
    json(&run(&db, &["sprint", "start", &active_id.to_string()]));

    let mut store = Store::open(&db).unwrap();
    assert_eq!(store.delete_sprint(active_id, "test").unwrap().state, "active");
    assert_eq!(store.start_sprint(future_id, "test").unwrap().sprint.state, "active");
}

#[test]
fn deleting_a_closed_sprint_is_rejected_without_any_change() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let done = create_task(&db, "Recorded result");
    json(&run(&db, &["transition", done["key"].as_str().unwrap(), "Done"]));
    let sprint = create_named_sprint(&db, "Closed");
    let id = sprint["id"].as_i64().unwrap();
    let id_text = id.to_string();
    json(&run(&db, &["sprint", "add", &id_text, done["key"].as_str().unwrap()]));
    json(&run(&db, &["sprint", "start", &id_text]));
    json(&run(&db, &["sprint", "complete", &id_text, "--carry-over", "backlog"]));

    let mut store = Store::open(&db).unwrap();
    let revision = store.revision().unwrap();
    let before = store.sprint(id, true).unwrap();
    let error = store.delete_sprint(id, "test").unwrap_err();
    assert!(matches!(error, AppError::Workflow(ref detail) if detail == "closed sprints cannot be deleted"));
    assert_eq!(store.revision().unwrap(), revision);
    let after = store.sprint(id, true).unwrap();
    assert_eq!(after.sprint.state, "closed");
    assert_eq!(
        issue_keys(&serde_json::to_value(&before).unwrap()),
        issue_keys(&serde_json::to_value(&after).unwrap())
    );
}

#[test]
fn deleting_a_sprint_also_removes_closed_membership_history() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let issue = create_task(&db, "Moved before deletion");
    let sprint = create_named_sprint(&db, "History");
    let id = sprint["id"].as_i64().unwrap();
    let id_text = id.to_string();
    let key = issue["key"].as_str().unwrap();
    json(&run(&db, &["sprint", "add", &id_text, key]));
    json(&run(&db, &["sprint", "remove", key]));

    let mut store = Store::open(&db).unwrap();
    let deleted = store.delete_sprint(id, "test").unwrap();
    assert!(deleted.returned_to_backlog.is_empty());
    assert!(matches!(store.sprint(id, false), Err(AppError::NotFound(_))));
}

#[test]
fn deleted_sprint_database_supports_snapshot_export_restore_and_doctor() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let sprint = create_named_sprint(&db, "Disposable");
    let id = sprint["id"].as_i64().unwrap();
    let mut store = Store::open(&db).unwrap();
    store.delete_sprint(id, "test").unwrap();

    let snapshot = rs_tickets::snapshot::build(&store).unwrap();
    assert!(snapshot.sprints.is_empty());
    let export = directory.path().join("export");
    rs_tickets::archive::export(&store, &export).unwrap();
    assert_eq!(rs_tickets::doctor::inspect(&store).unwrap().foreign_key_violations, 0);
    drop(store);

    let restored_db = directory.path().join("restored.db");
    let mut restored = Store::open(&restored_db).unwrap();
    rs_tickets::archive::restore(&mut restored, &export).unwrap();
    let report = rs_tickets::doctor::inspect(&restored).unwrap();
    assert_eq!(report.integrity, "ok");
    assert_eq!(report.foreign_key_violations, 0);
    assert!(rs_tickets::snapshot::build(&restored).unwrap().sprints.is_empty());
}

#[test]
fn sprint_delete_without_yes_reports_count_and_does_not_write() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let issue_a = create_task(&db, "A");
    let issue_b = create_task(&db, "B");
    let sprint = create_named_sprint(&db, "Keep me");
    let id = sprint["id"].as_i64().unwrap();
    let id_text = id.to_string();
    json(&run(
        &db,
        &[
            "sprint",
            "add",
            &id_text,
            issue_a["key"].as_str().unwrap(),
            issue_b["key"].as_str().unwrap(),
        ],
    ));
    let before = Store::open(&db).unwrap().revision().unwrap();

    let output = run_human(&db, "ja", &["sprint", "delete", &id_text]);
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("--yes を付けると削除します"), "{error}");
    assert!(error.contains("課題 2 件"), "{error}");
    let store = Store::open(&db).unwrap();
    assert_eq!(store.revision().unwrap(), before);
    assert_eq!(store.sprint_issue_count(id).unwrap(), 2);
}

#[test]
fn sprint_delete_with_yes_supports_human_and_json_output() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("human.db");
    create_project(&db, "TASK");
    let sprint = create_named_sprint(&db, "Human");
    let id = sprint["id"].as_i64().unwrap();
    let output = run_human(&db, "en", &["sprint", "delete", &id.to_string(), "--yes"]);
    assert!(text(&output).contains("Deleted sprint"));
    assert!(matches!(Store::open(&db).unwrap().sprint(id, false), Err(AppError::NotFound(_))));

    let json_db = directory.path().join("json.db");
    create_project(&json_db, "TASK");
    let issue = create_task(&json_db, "Returned");
    let sprint = create_named_sprint(&json_db, "JSON");
    let id = sprint["id"].as_i64().unwrap();
    let id_text = id.to_string();
    json(&run(&json_db, &["sprint", "add", &id_text, issue["key"].as_str().unwrap()]));
    let deleted = json(&run(&json_db, &["sprint", "delete", &id_text, "--yes"]));
    assert_eq!(
        deleted,
        serde_json::json!({
            "schema": "rs-tickets.sprint-deleted/v1",
            "id": id,
            "project": "TASK",
            "name": "JSON",
            "state": "future",
            "returned_to_backlog": [issue["key"].as_str().unwrap()],
        })
    );
}

#[test]
fn sprint_delete_reports_not_found_for_an_unknown_id() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let error = error_json(&run(&db, &["sprint", "delete", "999", "--yes"]), 1);
    assert_eq!(error["code"], "not_found");
}

#[test]
fn sprint_delete_refuses_a_closed_sprint_before_previewing() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let sprint = json(&run(&db, &["sprint", "create", "--project", "TASK"]));
    assert!(sprint["name"].as_str().unwrap().starts_with("Sprint-"), "{sprint}");
    let id = sprint["id"].as_i64().unwrap().to_string();
    json(&run(&db, &["sprint", "start", &id]));
    json(&run(&db, &["sprint", "complete", &id, "--carry-over", "backlog"]));
    let before = Store::open(&db).unwrap().revision().unwrap();

    for arguments in [vec!["sprint", "delete", id.as_str()], vec!["sprint", "delete", id.as_str(), "--yes"]] {
        let output = run_human(&db, "en", &arguments);
        assert_ne!(output.status.code(), Some(0));
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("closed sprints cannot be deleted"), "{error}");
        assert!(!error.contains("--yes"), "{error}");
    }
    assert_eq!(Store::open(&db).unwrap().revision().unwrap(), before);
}

#[test]
fn next_sprint_period_uses_today_if_the_next_week_would_have_ended() {
    use jiff::civil::Date;
    use rs_tickets::store::sprints::next_sprint_fields;

    for (previous_end, today, name, start, end) in [
        (Some("2026-12-07"), "2026-12-20", "Sprint-51", "2026-12-20", "2026-12-26"),
        (Some("2026-12-07"), "2026-12-10", "Sprint-50", "2026-12-08", "2026-12-14"),
        (None, "2026-12-02", "Sprint-49", "2026-12-02", "2026-12-08"),
        (Some("2027-01-03"), "2026-12-31", "Sprint-1", "2027-01-04", "2027-01-10"),
    ] {
        let previous_end = previous_end.map(|value| value.parse::<Date>().unwrap());
        let (actual_name, actual_start, actual_end) = next_sprint_fields(previous_end, today.parse().unwrap());
        assert_eq!(
            (actual_name.as_str(), actual_start.to_string(), actual_end.to_string()),
            (name, start.into(), end.into())
        );
    }
}

#[test]
fn complete_new_in_a_single_ledger_uses_the_checked_dates_and_existing_json_schema() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    create_project(&db, "TASK");
    let created = json(&run_at(
        &db,
        "2026-12-02T03:00:00Z",
        &["sprint", "create", "--project", "TASK", "--start", "2026-12-02", "--end", "2026-12-08"],
    ));
    let id = created["id"].as_i64().unwrap().to_string();
    json(&run_at(&db, "2026-12-02T03:00:00Z", &["sprint", "start", &id]));
    let complete = json(&run_at(&db, "2026-12-28T03:00:00Z", &["sprint", "complete", &id, "--carry-over", "new"]));
    assert_eq!(complete["schema"], "rs-tickets.sprint/v1");
    assert_eq!(complete["state"], "closed");
    let list = json(&run(&db, &["sprint", "list", "--project", "TASK", "--state", "future"]));
    assert_eq!(list["sprints"][0]["name"], "Sprint-53");
    assert_eq!(list["sprints"][0]["start"], "2026-12-28");
    assert_eq!(list["sprints"][0]["end"], "2027-01-03");
}
