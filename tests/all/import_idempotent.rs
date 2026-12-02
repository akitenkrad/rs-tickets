use std::fs;

use rs_tickets::jira::{ConvertOptions, convert};
use rs_tickets::store::Store;
use tempfile::tempdir;

use super::support::{fetch_demo, json, run};

fn export_file(db: &std::path::Path, root: &std::path::Path, name: &str, file: &str) -> Vec<u8> {
    let directory = root.join(name);
    json(&run(db, &["export", "--format", "jsonl", "--out", directory.to_str().unwrap()]));
    fs::read(directory.join(file)).unwrap()
}

#[test]
fn converting_the_same_raw_rows_twice_changes_no_issue_version_timestamp_or_event() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    let fields = fetch_demo(&mut store);
    let options = ConvertOptions {
        project: "DEMO".to_owned(),
        fields,
    };
    convert(&mut store, &options).unwrap();
    drop(store);
    let issues_before = export_file(&db, temp.path(), "first", "issues.jsonl");
    let events_before = export_file(&db, temp.path(), "first-events", "events.jsonl");
    let mut store = Store::open(&db).unwrap();
    let report = convert(&mut store, &options).unwrap();
    assert_eq!(report.unchanged, 12);
    drop(store);
    assert_eq!(issues_before, export_file(&db, temp.path(), "second", "issues.jsonl"));
    assert_eq!(events_before, export_file(&db, temp.path(), "second-events", "events.jsonl"));
}

#[test]
fn local_writes_after_import_block_conversion_and_missing_jira_issues_are_only_reported() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("conflict.db");
    let mut store = Store::open(&db).unwrap();
    let fields = fetch_demo(&mut store);
    let options = ConvertOptions {
        project: "DEMO".to_owned(),
        fields: fields.clone(),
    };
    convert(&mut store, &options).unwrap();
    drop(store);
    json(&run(&db, &["edit", "DEMO-3", "--summary", "local edit"]));
    let mut store = Store::open(&db).unwrap();
    let report = convert(&mut store, &options).unwrap();
    assert_eq!(report.local_conflicts, vec!["DEMO-3"]);
    drop(store);
    assert_eq!(json(&run(&db, &["show", "DEMO-3"]))["summary"], "local edit");
    let blocked = run(
        &db,
        &[
            "import",
            "jira",
            "--site",
            "example.atlassian.net",
            "--project",
            "DEMO",
            "--phase",
            "convert",
        ],
    );
    assert_eq!(blocked.status.code(), Some(1));
    let blocked_report: serde_json::Value = serde_json::from_slice(&blocked.stderr).unwrap();
    assert_eq!(blocked_report["schema"], "rs-tickets.import-report/v1");
    assert_eq!(blocked_report["local_conflicts"], serde_json::json!(["DEMO-3"]));

    let deleted_db = temp.path().join("deleted.db");
    let mut store = Store::open(&deleted_db).unwrap();
    fetch_demo(&mut store);
    convert(&mut store, &options).unwrap();
    drop(store);
    rusqlite::Connection::open(&deleted_db)
        .unwrap()
        .execute(
            "DELETE FROM import_raw WHERE source = 'jira' AND entity = 'issue' AND entity_id = 'DEMO-12'",
            [],
        )
        .unwrap();
    let mut store = Store::open(&deleted_db).unwrap();
    let report = convert(&mut store, &options).unwrap();
    assert_eq!(report.deleted, vec!["DEMO-12"]);
    drop(store);
    assert_eq!(json(&run(&deleted_db, &["show", "DEMO-12"]))["summary"], "A bug");
}

#[test]
fn dry_run_reports_conversion_without_writing_any_converted_rows() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("dry-run.db");
    let mut store = Store::open(&db).unwrap();
    fetch_demo(&mut store);
    drop(store);
    let report = json(&run(
        &db,
        &[
            "import",
            "jira",
            "--site",
            "example.atlassian.net",
            "--project",
            "DEMO",
            "--phase",
            "convert",
            "--dry-run",
        ],
    ));
    assert_eq!(report["issue_types"]["Task"], 5);
    assert!(json(&run(&db, &["project", "list"]))["projects"].as_array().unwrap().is_empty());
}
