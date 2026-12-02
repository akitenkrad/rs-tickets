use std::process::Command;

use serde_json::json;
use tempfile::TempDir;

#[test]
fn doctor_creates_database_and_reports_healthy_v1_json() {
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
            "schema_version": 1,
            "integrity": "ok",
            "foreign_key_violations": 0
        })
    );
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
