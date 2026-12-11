use std::fs;

use rusqlite::Connection;
use serde_json::Value;
use tempfile::tempdir;

use rs_tickets::store::sqlite_canonical_json;

use super::support::{create_project, error_json, json, run};

fn exported_files(path: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut files = fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.file_name().to_string_lossy().into_owned(), fs::read(entry.path()).unwrap())
        })
        .collect::<Vec<_>>();
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

#[test]
fn export_restore_export_is_byte_identical_and_preserves_real_values() {
    let temp = tempdir().unwrap();
    let source = temp.path().join("source.db");
    let restored = temp.path().join("restored.db");
    let first = temp.path().join("first");
    let second = temp.path().join("second");
    create_project(&source, "DEMO");
    json(&run(
        &source,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "Beta",
            "--points",
            "1.25",
            "--label",
            "z",
        ],
    ));
    json(&run(
        &source,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "Alpha",
            "--points",
            "0.1",
            "--label",
            "a",
        ],
    ));
    json(&run(&source, &["comment", "DEMO-1", "--body", "comment"]));
    json(&run(&source, &["link", "DEMO-2", "--blocks", "DEMO-1"]));
    json(&run(&source, &["unlink", "DEMO-2", "--blocks", "DEMO-1"]));

    let report = json(&run(&source, &["export", "--format", "jsonl", "--out", first.to_str().unwrap()]));
    assert_eq!(report["schema"], "rs-tickets.export/v1");
    assert_eq!(report["schema_version"], 7);
    assert_eq!(report["tables"]["issues"], 2);
    let issues = fs::read_to_string(first.join("issues.jsonl")).unwrap();
    assert!(
        issues
            .lines()
            .next()
            .unwrap()
            .starts_with(r#"{"key":"DEMO-1","project_key":"DEMO","seq":1"#)
    );
    assert!(issues.contains(r#""story_points":1.25"#));

    json(&run(&restored, &["restore", first.to_str().unwrap()]));
    json(&run(&restored, &["export", "--format", "jsonl", "--out", second.to_str().unwrap()]));
    assert_eq!(exported_files(&first), exported_files(&second));
    let source_connection = Connection::open(source).unwrap();
    let restored_connection = Connection::open(restored).unwrap();
    assert_eq!(
        sqlite_canonical_json(&source_connection).unwrap(),
        sqlite_canonical_json(&restored_connection).unwrap()
    );
}

#[test]
fn export_restore_preserves_project_and_issue_key_aliases() {
    let temp = tempdir().unwrap();
    let source = temp.path().join("source.db");
    let restored = temp.path().join("restored.db");
    let export = temp.path().join("export");
    create_project(&source, "TODO");
    json(&run(&source, &["create", "--project", "TODO", "--type", "Task", "--summary", "Aliased"]));
    let connection = Connection::open(&source).unwrap();
    connection
        .execute(
            "INSERT INTO project_aliases(alias, project_key, created_at) VALUES ('DEMO', 'TODO', '2026-12-02T03:04:05.678Z')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO issue_key_aliases(alias, issue_key, created_at) VALUES ('DEMO-1', 'TODO-1', '2026-12-02T03:04:05.678Z')",
            [],
        )
        .unwrap();
    drop(connection);

    let report = json(&run(&source, &["export", "--format", "jsonl", "--out", export.to_str().unwrap()]));
    assert_eq!(report["tables"]["project_aliases"], 1);
    assert_eq!(report["tables"]["issue_key_aliases"], 1);
    json(&run(&restored, &["restore", export.to_str().unwrap()]));

    let connection = Connection::open(restored).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT project_key FROM project_aliases WHERE alias = 'DEMO'", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        "TODO"
    );
    assert_eq!(
        connection
            .query_row("SELECT issue_key FROM issue_key_aliases WHERE alias = 'DEMO-1'", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        "TODO-1"
    );
    drop(connection);
    let snapshot = json(&run(
        &temp.path().join("restored.db"),
        &["snapshot", "--out", temp.path().join("snapshot.json").to_str().unwrap()],
    ));
    assert_eq!(snapshot["projects"][0]["aliases"], serde_json::json!(["DEMO"]));
    assert_eq!(snapshot["issues"][0]["aliases"], serde_json::json!(["DEMO-1"]));
}

#[test]
fn restore_accepts_a_v1_export_without_alias_tables() {
    let temp = tempdir().unwrap();
    let source = temp.path().join("source.db");
    let restored = temp.path().join("restored.db");
    let export = temp.path().join("v1-export");
    create_project(&source, "DEMO");
    json(&run(&source, &["create", "--project", "DEMO", "--type", "Task", "--summary", "From v1"]));
    json(&run(&source, &["export", "--format", "jsonl", "--out", export.to_str().unwrap()]));

    fs::remove_file(export.join("project_aliases.jsonl")).unwrap_or(());
    fs::remove_file(export.join("issue_key_aliases.jsonl")).unwrap_or(());
    let manifest_path = export.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["schema_version"] = 1.into();
    manifest["tables"].as_object_mut().unwrap().remove("project_aliases");
    manifest["tables"].as_object_mut().unwrap().remove("issue_key_aliases");
    fs::write(&manifest_path, format!("{}\n", serde_json::to_string(&manifest).unwrap())).unwrap();

    let report = json(&run(&restored, &["restore", export.to_str().unwrap()]));
    assert_eq!(report["schema_version"], 7);
    assert_eq!(json(&run(&restored, &["show", "DEMO-1"]))["summary"], "From v1");
    let connection = Connection::open(restored).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM issues WHERE uid IS NULL", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn restore_rejects_a_database_with_user_data_without_mutating_it() {
    let temp = tempdir().unwrap();
    let source = temp.path().join("source.db");
    let target = temp.path().join("target.db");
    let export = temp.path().join("export");
    create_project(&source, "DEMO");
    json(&run(&source, &["export", "--format", "jsonl", "--out", export.to_str().unwrap()]));
    create_project(&target, "LOCAL");
    let error = error_json(&run(&target, &["restore", export.to_str().unwrap()]), 1);
    assert_eq!(error["code"], "invalid");
    assert_eq!(json(&run(&target, &["project", "list"]))["projects"][0]["key"], "LOCAL");
}
