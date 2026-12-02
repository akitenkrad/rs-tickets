use std::fs;

use tempfile::tempdir;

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

    let report = json(&run(&source, &["export", "--format", "jsonl", "--out", first.to_str().unwrap()]));
    assert_eq!(report["schema"], "rs-tickets.export/v1");
    assert_eq!(report["schema_version"], 1);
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
