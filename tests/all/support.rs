use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};

use rs_tickets::error::{AppError, AppResult};
use rs_tickets::jira::JiraClient;
use rs_tickets::tui::app::{App, Key};

pub fn show_full_footer(app: &mut App) {
    tui_command(app, "set footer");
    app.handle_key(Key::Up).unwrap();
    app.handle_key(Key::Enter).unwrap();
}

pub fn tui_command(app: &mut App, command: &str) {
    app.handle_key(Key::Char(':')).unwrap();
    for character in command.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
}

pub const NOW: &str = "2026-12-02T03:04:05.678Z";

static ENVIRONMENT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub fn environment_lock() -> MutexGuard<'static, ()> {
    ENVIRONMENT_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap()
}

pub fn run(db: &Path, args: &[&str]) -> Output {
    command(db, args).output().unwrap()
}

pub fn run_at(db: &Path, now: &str, args: &[&str]) -> Output {
    let mut command = command(db, args);
    command.env("RS_TICKETS_NOW", now);
    command.output().unwrap()
}

pub fn run_with_stdin(db: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = command(db, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

pub fn run_human(db: &Path, lang: &str, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command.arg("--db").arg(db).args(["--lang", lang]).args(args).env("RS_TICKETS_NOW", NOW);
    set_test_time_zone(&mut command);
    command.output().unwrap()
}

pub fn toml_string(value: &str) -> String {
    toml_edit::value(value).to_string()
}

#[test]
fn toml_string_round_trips_a_windows_path() {
    let path = r"C:\Users\runneradmin\AppData\Local\Temp\rs-tickets";
    let document = format!("path = {}\n", toml_string(path)).parse::<toml::Value>().unwrap();
    assert_eq!(document["path"].as_str(), Some(path));
}

pub fn text(output: &Output) -> String {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout.clone()).unwrap()
}

pub fn json(output: &Output) -> serde_json::Value {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice(&output.stdout).unwrap()
}

pub fn issue_keys(value: &serde_json::Value) -> Vec<String> {
    value["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["key"].as_str().unwrap().to_owned())
        .collect()
}

pub fn error_json(output: &Output, code: i32) -> serde_json::Value {
    assert_eq!(output.status.code(), Some(code), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stdout.is_empty());
    serde_json::from_slice(&output.stderr).unwrap()
}

pub fn create_project(db: &Path, key: &str) {
    json(&run(db, &["project", "create", key, "--name", key]));
}

pub fn create_task(db: &Path, summary: &str) -> serde_json::Value {
    json(&run(db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", summary]))
}

fn command(db: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command.arg("--db").arg(db).arg("--json").args(args).env("RS_TICKETS_NOW", NOW);
    set_test_time_zone(&mut command);
    command
}

pub fn set_test_time_zone(command: &mut Command) {
    // chrono::Local honors TZ on Unix; Windows uses the system time zone instead.
    #[cfg(unix)]
    command.env("TZ", "Asia/Tokyo");
    #[cfg(not(unix))]
    let _ = command;
}

pub struct FixtureJiraClient;

impl JiraClient for FixtureJiraClient {
    fn get_json(&self, path: &str) -> AppResult<serde_json::Value> {
        let text = if path == "/rest/api/3/project/DEMO" {
            include_str!("../fixtures/jira/project.json")
        } else if path == "/rest/api/3/project/DEMO/statuses" {
            include_str!("../fixtures/jira/statuses.json")
        } else if path == "/rest/api/3/field" {
            include_str!("../fixtures/jira/fields.json")
        } else if path.starts_with("/rest/api/3/search/jql?") {
            include_str!("../fixtures/jira/search.json")
        } else if path == "/rest/api/3/issue/DEMO-3/changelog?startAt=0" {
            include_str!("../fixtures/jira/changelog.json")
        } else if path.contains("/changelog?startAt=0") {
            r#"{"startAt":0,"maxResults":100,"total":0,"isLast":true,"values":[]}"#
        } else if path == "/rest/api/3/issue/DEMO-3/comment?startAt=0" {
            include_str!("../fixtures/jira/comments.json")
        } else if path.contains("/comment?startAt=0") {
            r#"{"startAt":0,"maxResults":100,"total":0,"comments":[]}"#
        } else if path == "/rest/agile/1.0/board?projectKeyOrId=DEMO&startAt=0" {
            include_str!("../fixtures/jira/boards.json")
        } else if path == "/rest/agile/1.0/board/20/sprint?state=future,active,closed&startAt=0" {
            include_str!("../fixtures/jira/sprints.json")
        } else {
            return Err(AppError::Invalid(format!("unexpected fixture request: {path}")));
        };
        Ok(serde_json::from_str(text).unwrap())
    }

    fn post_json(&self, path: &str, body: &serde_json::Value) -> AppResult<serde_json::Value> {
        // Jira answers GET on approximate-count with 405, so only POST with {"jql": ...} is served here.
        if path != "/rest/api/3/search/approximate-count" {
            return Err(AppError::Invalid(format!("unexpected fixture POST: {path}")));
        }
        let jql = body["jql"].as_str().unwrap_or_default();
        let search: serde_json::Value = serde_json::from_str(include_str!("../fixtures/jira/search.json")).unwrap();
        let issues = search["issues"].as_array().unwrap();
        let count = match jql {
            "project = DEMO" => issues.len(),
            "project = DEMO AND statusCategory = Done" => issues
                .iter()
                .filter(|issue| issue["fields"]["status"]["statusCategory"]["key"] == "done")
                .count(),
            other => return Err(AppError::Invalid(format!("unexpected fixture JQL: {other}"))),
        };
        Ok(serde_json::json!({ "count": count }))
    }
}

pub fn fetch_demo(store: &mut rs_tickets::store::Store) -> rs_tickets::jira::SelectedFields {
    rs_tickets::jira::fetch(
        store,
        &FixtureJiraClient,
        &rs_tickets::jira::FetchOptions {
            project: "DEMO".to_owned(),
            since: None,
            overrides: rs_tickets::jira::FieldOverrides::default(),
        },
    )
    .unwrap()
}
