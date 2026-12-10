use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

use rs_tickets::store::paths::resolve_default_data_dir;

use super::sync_test_env::isolate;

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_rs-tickets")
}

fn run_doctor(db: Option<&Path>, environment_db: Option<&Path>, home: &Path) -> Output {
    let mut command = Command::new(binary());
    if let Some(db) = db {
        command.arg("--db").arg(db);
    }
    command.args(["--json", "doctor"]);
    // HOME / APPDATA point at `home`, and neither the developer's RS_TICKETS_STORE nor a
    // .rs-tickets.toml above the checkout can choose another ledger.
    isolate(&mut command, home);
    let cwd = home.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    command.current_dir(cwd);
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

fn expected_default_database(base: &Path) -> PathBuf {
    if cfg!(target_os = "windows") {
        base.join("rs-tickets/tickets.db")
    } else {
        base.join(".local/share/rs-tickets/tickets.db")
    }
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
fn environment_db_takes_precedence_over_the_platform_default() {
    let temp = TempDir::new().unwrap();
    let environment_db = temp.path().join("environment/missing/tickets.db");
    let default_db = expected_default_database(temp.path());

    let output = run_doctor(None, Some(&environment_db), temp.path());

    assert_eq!(reported_db(&output), environment_db);
    assert!(environment_db.exists());
    assert!(!default_db.exists());
}

#[test]
fn default_db_uses_the_platform_data_directory_and_creates_missing_parent() {
    let temp = TempDir::new().unwrap();
    let expected = expected_default_database(temp.path());

    let output = run_doctor(None, None, temp.path());

    assert_eq!(reported_db(&output), expected);
    assert!(expected.exists());
    assert!(expected.parent().unwrap().is_dir());
}

#[test]
fn default_data_directory_resolution_covers_unix_and_windows_without_host_state() {
    let home = Path::new("home-root");
    let appdata = Path::new("appdata-root");

    assert_eq!(
        resolve_default_data_dir(Some(home.as_os_str()), Some(appdata.as_os_str()), false).unwrap(),
        home.join(".local/share/rs-tickets")
    );
    assert_eq!(
        resolve_default_data_dir(Some(home.as_os_str()), Some(appdata.as_os_str()), true).unwrap(),
        appdata.join("rs-tickets")
    );
    assert_eq!(resolve_default_data_dir(None, Some(appdata.as_os_str()), false), Err("HOME"));
    assert_eq!(resolve_default_data_dir(Some(home.as_os_str()), None, true), Err("APPDATA"));
}
