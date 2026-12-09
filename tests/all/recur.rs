use rusqlite::Connection;
use serde_json::json as json_value;
use tempfile::TempDir;

use crate::support::{create_project, error_json, json, run};

fn add_rule(db: &std::path::Path, name: &str, extra: &[&str]) -> serde_json::Value {
    let mut args = vec![
        "recur",
        "add",
        "--project",
        "DEMO",
        name,
        "--summary",
        "Task {n} {date}",
        "--type",
        "Task",
    ];
    args.extend_from_slice(extra);
    json(&run(db, &args))
}

fn table_count(db: &std::path::Path, table: &str) -> i64 {
    Connection::open(db)
        .unwrap()
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))
        .unwrap()
}

#[test]
fn weekly_run_renders_dates_parent_and_is_idempotent() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let parent = json(&run(&db, &["create", "--project", "DEMO", "--type", "Epic", "--summary", "Study"]));

    json(&run(
        &db,
        &[
            "recur",
            "add",
            "--project",
            "DEMO",
            "weekly-study",
            "--summary",
            "[W{n:02}] Study {week}",
            "--type",
            "Task",
            "--parent",
            parent["key"].as_str().unwrap(),
            "--every",
            "weekly",
            "--weekday",
            "mon",
            "--duration",
            "7",
            "--from",
            "2026-11-30",
            "--horizon",
            "14",
        ],
    ));

    let first = json(&run(&db, &["recur", "run", "--today", "2026-12-02"]));
    assert_eq!(first["schema"], "rs-tickets.recur-run/v1");
    assert_eq!(first["created"].as_array().unwrap().len(), 3);
    assert_eq!(first["created"][0]["summary"], "[W01] Study 49");
    assert_eq!(first["created"][0]["start"], "2026-11-30");
    assert_eq!(first["created"][0]["due"], "2026-12-06");
    assert_eq!(first["created"][0]["parent"], "DEMO-1");

    let second = json(&run(&db, &["recur", "run", "--today", "2026-12-02"]));
    assert!(second["created"].as_array().unwrap().is_empty());

    let later = json(&run(&db, &["recur", "run", "--today", "2026-12-09"]));
    assert_eq!(later["created"].as_array().unwrap().len(), 1);
    assert_eq!(later["created"][0]["start"], "2026-12-21");
}

#[test]
fn daily_interval_and_monthly_clamping_cover_date_boundaries() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    add_rule(
        &db,
        "alternate-days",
        &["--every", "daily", "--interval", "2", "--from", "2026-02-01", "--horizon", "5"],
    );
    let daily = json(&run(
        &db,
        &["recur", "run", "--project", "DEMO", "--rule", "alternate-days", "--today", "2026-02-01"],
    ));
    assert_eq!(
        daily["created"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["start"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["2026-02-01", "2026-02-03", "2026-02-05"]
    );

    add_rule(
        &db,
        "month-end",
        &["--every", "monthly", "--month-day", "31", "--from", "2027-01-31", "--horizon", "60"],
    );
    let common = json(&run(
        &db,
        &["recur", "run", "--project", "DEMO", "--rule", "month-end", "--today", "2027-01-31"],
    ));
    assert_eq!(
        common["created"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["start"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["2027-01-31", "2027-02-28", "2027-03-31"]
    );

    add_rule(
        &db,
        "leap-month-end",
        &["--every", "monthly", "--month-day", "31", "--from", "2028-01-31", "--horizon", "31"],
    );
    let leap = json(&run(
        &db,
        &["recur", "run", "--project", "DEMO", "--rule", "leap-month-end", "--today", "2028-01-31"],
    ));
    assert_eq!(leap["created"][1]["start"], "2028-02-29");
}

#[test]
fn until_pause_and_edit_only_change_future_occurrences() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    add_rule(
        &db,
        "limited",
        &["--every", "daily", "--from", "2026-12-01", "--until", "2026-12-03", "--horizon", "10"],
    );
    json(&run(&db, &["recur", "pause", "--project", "DEMO", "limited"]));
    let paused = json(&run(&db, &["recur", "run", "--today", "2026-12-01"]));
    assert!(paused["created"].as_array().unwrap().is_empty());
    json(&run(&db, &["recur", "resume", "--project", "DEMO", "limited"]));
    let initial = json(&run(&db, &["recur", "run", "--today", "2026-12-01"]));
    assert_eq!(initial["created"].as_array().unwrap().len(), 3);
    let first_key = initial["created"][0]["key"].as_str().unwrap();

    json(&run(
        &db,
        &[
            "recur",
            "edit",
            "--project",
            "DEMO",
            "limited",
            "--summary",
            "Changed {n}",
            "--until",
            "2026-12-05",
        ],
    ));
    assert_eq!(json(&run(&db, &["show", first_key]))["summary"], "Task 1 2026-12-01");
    let future = json(&run(&db, &["recur", "run", "--today", "2026-12-04"]));
    assert_eq!(future["created"].as_array().unwrap().len(), 2);
    assert_eq!(future["created"][0]["summary"], "Changed 4");
}

#[test]
fn past_occurrences_and_existing_occurrence_rows_prevent_backfill_or_recreation() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    add_rule(&db, "old", &["--every", "daily", "--from", "2026-11-28", "--horizon", "2"]);
    let first = json(&run(&db, &["recur", "run", "--today", "2026-12-01"]));
    assert_eq!(
        first["created"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["start"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["2026-12-01", "2026-12-02", "2026-12-03"]
    );
    let deleted_key = first["created"][0]["key"].as_str().unwrap().to_owned();
    let completed_key = first["created"][1]["key"].as_str().unwrap().to_owned();
    json(&run(&db, &["transition", &completed_key, "Done"]));
    let connection = Connection::open(&db).unwrap();
    connection.execute("DELETE FROM events WHERE issue_key=?1", [&deleted_key]).unwrap();
    connection.execute("DELETE FROM labels WHERE issue_key=?1", [&deleted_key]).unwrap();
    connection.execute("DELETE FROM issues WHERE key=?1", [&deleted_key]).unwrap();
    drop(connection);

    let again = json(&run(&db, &["recur", "run", "--today", "2026-12-02"]));
    assert_eq!(again["created"].as_array().unwrap().len(), 1);
    assert_eq!(again["created"][0]["start"], "2026-12-04");
    assert!(!run(&db, &["show", &deleted_key]).status.success());
    assert_eq!(json(&run(&db, &["show", &completed_key]))["status"], "Done");

    let much_later = json(&run(
        &db,
        &["recur", "run", "--today", "2027-01-01", "--project", "DEMO", "--rule", "old"],
    ));
    assert!(
        much_later["created"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["due"].as_str().unwrap() >= "2027-01-01")
    );
}

#[test]
fn dry_run_is_read_only_and_run_undo_archives_issues_and_keeps_occurrences() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    add_rule(&db, "dry", &["--every", "daily", "--from", "2026-12-01", "--horizon", "2"]);
    let before = (
        table_count(&db, "issues"),
        table_count(&db, "recur_occurrences"),
        table_count(&db, "operations"),
    );
    let dry = json(&run(&db, &["recur", "run", "--today", "2026-12-01", "--dry-run"]));
    assert_eq!(dry["created"].as_array().unwrap().len(), 3);
    assert_eq!(dry["created"][0]["key"], "DEMO-1");
    assert_eq!(
        (
            table_count(&db, "issues"),
            table_count(&db, "recur_occurrences"),
            table_count(&db, "operations")
        ),
        before
    );

    let actual = json(&run(&db, &["recur", "run", "--today", "2026-12-01"]));
    assert_eq!(actual["created"].as_array().unwrap().len(), 3);
    json(&run(&db, &["undo", "--yes"]));
    assert_eq!(table_count(&db, "issues"), 3);
    assert_eq!(table_count(&db, "recur_occurrences"), 3);
    for created in actual["created"].as_array().unwrap() {
        assert!(json(&run(&db, &["show", created["key"].as_str().unwrap()]))["archived"].is_string());
    }
    assert_eq!(table_count(&db, "recur_rules"), 1);
}

#[test]
fn add_edit_and_remove_are_undoable() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    add_rule(&db, "undoable", &["--every", "daily", "--from", "2026-12-01"]);
    json(&run(&db, &["undo", "--yes"]));
    assert_eq!(table_count(&db, "recur_rules"), 0);

    add_rule(&db, "undoable", &["--every", "daily", "--from", "2026-12-01"]);
    json(&run(&db, &["recur", "edit", "--project", "DEMO", "undoable", "--summary", "After {n}"]));
    json(&run(&db, &["undo", "--yes"]));
    assert_eq!(
        json(&run(&db, &["recur", "show", "--project", "DEMO", "undoable"]))["rule"]["summary_template"],
        "Task {n} {date}"
    );
    json(&run(
        &db,
        &["recur", "run", "--project", "DEMO", "--rule", "undoable", "--today", "2026-12-01"],
    ));
    let occurrence_count = table_count(&db, "recur_occurrences");

    let preview = json(&run(&db, &["recur", "remove", "--project", "DEMO", "undoable"]));
    assert_eq!(preview["removed"], false);
    assert_eq!(table_count(&db, "recur_rules"), 1);
    json(&run(&db, &["recur", "remove", "--project", "DEMO", "undoable", "--yes"]));
    assert_eq!(table_count(&db, "recur_rules"), 0);
    json(&run(&db, &["undo", "--yes"]));
    assert_eq!(table_count(&db, "recur_rules"), 1);
    assert_eq!(table_count(&db, "recur_occurrences"), occurrence_count);
    assert!(
        json(&run(
            &db,
            &["recur", "run", "--project", "DEMO", "--rule", "undoable", "--today", "2026-12-01"],
        ))["created"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn invalid_templates_schedule_values_and_parent_hierarchy_are_rejected() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let unknown = error_json(
        &run(
            &db,
            &[
                "recur",
                "add",
                "--project",
                "DEMO",
                "bad-template",
                "--summary",
                "{wat}",
                "--type",
                "Task",
                "--every",
                "daily",
                "--from",
                "2026-12-01",
            ],
        ),
        1,
    );
    assert_eq!(unknown["code"], "invalid");
    let weekday = run(
        &db,
        &[
            "recur",
            "add",
            "--project",
            "DEMO",
            "bad-weekday",
            "--summary",
            "x",
            "--type",
            "Task",
            "--every",
            "weekly",
            "--weekday",
            "funday",
            "--from",
            "2026-12-01",
        ],
    );
    assert_eq!(weekday.status.code(), Some(1));
    let month_day = run(
        &db,
        &[
            "recur",
            "add",
            "--project",
            "DEMO",
            "bad-month",
            "--summary",
            "x",
            "--type",
            "Task",
            "--every",
            "monthly",
            "--month-day",
            "32",
            "--from",
            "2026-12-01",
        ],
    );
    assert_eq!(month_day.status.code(), Some(1));

    let task = json(&run(&db, &["create", "--project", "DEMO", "--type", "Task", "--summary", "wrong parent"]));
    let hierarchy = error_json(
        &run(
            &db,
            &[
                "recur",
                "add",
                "--project",
                "DEMO",
                "bad-parent",
                "--summary",
                "x",
                "--type",
                "Task",
                "--parent",
                task["key"].as_str().unwrap(),
                "--every",
                "daily",
                "--from",
                "2026-12-01",
            ],
        ),
        1,
    );
    assert_eq!(hierarchy["code"], "hierarchy");
}

#[test]
fn project_rename_updates_rule_project_parent_occurrence_keys_and_aliases_work() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let epic = json(&run(&db, &["create", "--project", "DEMO", "--type", "Epic", "--summary", "parent"]));
    add_rule(
        &db,
        "rename",
        &[
            "--parent",
            epic["key"].as_str().unwrap(),
            "--every",
            "daily",
            "--from",
            "2026-12-01",
            "--horizon",
            "0",
        ],
    );
    json(&run(&db, &["recur", "run", "--today", "2026-12-01"]));
    json(&run(&db, &["project", "rename", "DEMO", "NEW", "--yes"]));
    let shown = json(&run(&db, &["recur", "show", "--project", "DEMO", "rename"]));
    assert_eq!(shown["rule"]["project"], "NEW");
    assert_eq!(shown["rule"]["parent"], "NEW-1");
    let connection = Connection::open(&db).unwrap();
    let occurrence_key: String = connection
        .query_row("SELECT issue_key FROM recur_occurrences", [], |row| row.get(0))
        .unwrap();
    assert_eq!(occurrence_key, "NEW-2");
}

#[test]
fn json_shapes_are_stable_for_recur_commands() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let rule = add_rule(&db, "json", &["--every", "daily", "--from", "2026-12-01"]);
    assert_eq!(rule["schema"], "rs-tickets.recur-rule/v1");
    assert_eq!(rule["labels"], json_value!([]));
    assert_eq!(json(&run(&db, &["recur", "list"]))["schema"], "rs-tickets.recur-rules/v1");
    let shown = json(&run(&db, &["recur", "show", "--project", "DEMO", "json"]));
    assert_eq!(shown["schema"], "rs-tickets.recur-show/v1");
    assert_eq!(shown["next"][0]["date"], "2026-12-02");
    assert_eq!(
        json(&run(&db, &["recur", "remove", "--project", "DEMO", "json"]))["schema"],
        "rs-tickets.recur-removed/v1"
    );
}

#[test]
fn templates_render_all_fields_iso_year_padding_and_literal_braces() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    json(&run(
        &db,
        &[
            "recur",
            "add",
            "--project",
            "DEMO",
            "templates",
            "--summary",
            "{n:03} {week} {year} {date} {start} {due} {month} {{literal}}",
            "--description",
            "Description {n} {{ok}}",
            "--type",
            "Task",
            "--every",
            "weekly",
            "--weekday",
            "mon",
            "--duration",
            "3",
            "--from",
            "2024-12-30",
            "--horizon",
            "0",
        ],
    ));
    let run_result = json(&run(&db, &["recur", "run", "--today", "2024-12-30"]));
    assert_eq!(
        run_result["created"][0]["summary"],
        "001 01 2025 2024-12-30 2024-12-30 2025-01-01 12 {literal}"
    );
    let issue = json(&run(&db, &["show", run_result["created"][0]["key"].as_str().unwrap()]));
    assert_eq!(issue["description"], "Description 1 {ok}");
}

#[test]
fn v5_export_restore_preserves_rules_occurrences_and_idempotency() {
    let temp = TempDir::new().unwrap();
    let source = temp.path().join("source.db");
    let restored = temp.path().join("restored.db");
    let export = temp.path().join("export");
    create_project(&source, "DEMO");
    add_rule(&source, "exported", &["--every", "daily", "--from", "2026-12-01", "--horizon", "0"]);
    json(&run(&source, &["recur", "run", "--today", "2026-12-01"]));
    let report = json(&run(&source, &["export", "--format", "jsonl", "--out", export.to_str().unwrap()]));
    assert_eq!(report["tables"]["recur_rules"], 1);
    assert_eq!(report["tables"]["recur_occurrences"], 1);
    json(&run(&restored, &["restore", export.to_str().unwrap()]));
    assert_eq!(json(&run(&restored, &["recur", "list"]))["rules"].as_array().unwrap().len(), 1);
    assert!(
        json(&run(&restored, &["recur", "run", "--today", "2026-12-01"]))["created"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn explicitly_selected_paused_rule_is_empty_not_missing() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    add_rule(&db, "paused", &["--every", "daily", "--from", "2026-12-01"]);
    json(&run(&db, &["recur", "pause", "--project", "DEMO", "paused"]));
    let result = json(&run(
        &db,
        &["recur", "run", "--project", "DEMO", "--rule", "paused", "--today", "2026-12-01"],
    ));
    assert!(result["created"].as_array().unwrap().is_empty());
}

#[test]
fn issue_type_rename_and_frequency_edit_keep_future_generation_valid() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    add_rule(
        &db,
        "changes",
        &["--every", "weekly", "--weekday", "mon", "--from", "2026-12-01", "--horizon", "0"],
    );
    json(&run(&db, &["project", "type", "rename", "DEMO", "Task", "Work"]));
    json(&run(
        &db,
        &[
            "recur",
            "edit",
            "--project",
            "DEMO",
            "changes",
            "--every",
            "monthly",
            "--month-day",
            "31",
            "--from",
            "2027-01-31",
        ],
    ));
    let rule = json(&run(&db, &["recur", "show", "--project", "DEMO", "changes"]));
    assert_eq!(rule["rule"]["type"], "Work");
    assert_eq!(rule["rule"]["weekday"], serde_json::Value::Null);
    assert_eq!(rule["next"][1]["date"], "2027-02-28");
}
