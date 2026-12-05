use std::process::Command;

use rusqlite::Connection;
use serde_json::json;
use tempfile::TempDir;

#[test]
fn doctor_creates_database_and_reports_healthy_v2_json() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("missing/doctor.db");

    let output = Command::new(env!("CARGO_BIN_EXE_rs-tickets"))
        .arg("--db")
        .arg(&path)
        .args(["--json", "doctor"])
        .output()
        .unwrap();

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(path.exists());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        json!({
            "schema": "rs-tickets.doctor/v1",
            "db": path.to_string_lossy(),
            "schema_version": 2,
            "integrity": "ok",
            "foreign_key_violations": 0
        })
    );
}

#[test]
fn doctor_counts_foreign_key_violations_in_both_alias_tables() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("doctor.db");
    let initial = Command::new(env!("CARGO_BIN_EXE_rs-tickets"))
        .arg("--db")
        .arg(&path)
        .args(["--json", "doctor"])
        .output()
        .unwrap();
    assert!(initial.status.success());

    let connection = Connection::open(&path).unwrap();
    connection.pragma_update(None, "foreign_keys", false).unwrap();
    connection
        .execute(
            "INSERT INTO project_aliases(alias, project_key, created_at) VALUES ('OLD', 'MISSING', '2026-12-02T03:04:05.678Z')",
            [],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO issue_key_aliases(alias, issue_key, created_at) VALUES ('OLD-1', 'MISSING-1', '2026-12-02T03:04:05.678Z')",
            [],
        )
        .unwrap();
    drop(connection);

    let output = Command::new(env!("CARGO_BIN_EXE_rs-tickets"))
        .arg("--db")
        .arg(&path)
        .args(["--json", "doctor"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["foreign_key_violations"], 2);
}

#[test]
fn invalid_doctor_arguments_use_json_error_contract_and_exit_code_1() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("unused.db");

    let output = Command::new(env!("CARGO_BIN_EXE_rs-tickets"))
        .arg("--db")
        .arg(path)
        .args(["--json", "doctor", "--unknown-option"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    let error: serde_json::Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["schema"], "rs-tickets.error/v1");
    assert_eq!(error["code"], "invalid");
    assert_eq!(error["details"], json!({}));
}
