use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_rs-tickets")
}

fn run_doctor(db: Option<&Path>, environment_db: Option<&Path>, home: &Path) -> Output {
    let mut command = Command::new(binary());
    if let Some(db) = db {
        command.arg("--db").arg(db);
    }
    command.args(["--json", "doctor"]).env("HOME", home);
    match environment_db {
        Some(path) => {
            command.env("RS_TICKETS_DB", path);
        }
        None => {
            command.env_remove("RS_TICKETS_DB");
        }
    }
    command.output().unwrap()
}

fn reported_db(output: &Output) -> PathBuf {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    PathBuf::from(value["db"].as_str().unwrap())
}

#[test]
fn cli_db_takes_precedence_over_environment() {
    let temp = TempDir::new().unwrap();
    let cli_db = temp.path().join("cli/missing/tickets.db");
    let environment_db = temp.path().join("environment/tickets.db");

    let output = run_doctor(Some(&cli_db), Some(&environment_db), temp.path());

    assert_eq!(reported_db(&output), cli_db);
    assert!(cli_db.exists());
    assert!(!environment_db.exists());
}

#[test]
fn environment_db_takes_precedence_over_home() {
    let temp = TempDir::new().unwrap();
    let environment_db = temp.path().join("environment/missing/tickets.db");
    let home_db = temp.path().join(".local/share/rs-tickets/tickets.db");

    let output = run_doctor(None, Some(&environment_db), temp.path());

    assert_eq!(reported_db(&output), environment_db);
    assert!(environment_db.exists());
    assert!(!home_db.exists());
}

#[test]
fn default_db_uses_home_and_creates_missing_parent() {
    let temp = TempDir::new().unwrap();
    let expected = temp.path().join(".local/share/rs-tickets/tickets.db");

    let output = run_doctor(None, None, temp.path());

    assert_eq!(reported_db(&output), expected);
    assert!(expected.exists());
    assert!(expected.parent().unwrap().is_dir());
}
