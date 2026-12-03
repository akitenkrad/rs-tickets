use std::ffi::OsString;
use std::sync::Mutex;

use rs_tickets::error::{AppError, AppResult};
use rs_tickets::jira::{FetchOptions, FieldOverrides, JiraClient, fetch};
use rs_tickets::store::Store;
use serde_json::Value;
use tempfile::tempdir;

use super::support::{FixtureJiraClient, environment_lock, fetch_demo};

struct EnvironmentVariable {
    name: &'static str,
    previous: Option<OsString>,
}

impl EnvironmentVariable {
    fn set(name: &'static str, value: &str) -> Self {
        let previous = std::env::var_os(name);
        // SAFETY: Jira import tests serialize process-environment changes with environment_lock.
        unsafe { std::env::set_var(name, value) };
        Self { name, previous }
    }
}

impl Drop for EnvironmentVariable {
    fn drop(&mut self) {
        // SAFETY: The environment lock remains held until after this guard is dropped.
        unsafe {
            match &self.previous {
                Some(value) => std::env::set_var(self.name, value),
                None => std::env::remove_var(self.name),
            }
        }
    }
}

struct RecordingJiraClient {
    search: Value,
    requests: Mutex<Vec<String>>,
}

impl RecordingJiraClient {
    fn new(search: Value) -> Self {
        Self {
            search,
            requests: Mutex::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

impl JiraClient for RecordingJiraClient {
    fn get_json(&self, path: &str) -> AppResult<Value> {
        self.requests.lock().unwrap().push(path.to_owned());
        if path.starts_with("/rest/api/3/search/jql?") {
            Ok(self.search.clone())
        } else {
            FixtureJiraClient.get_json(path)
        }
    }

    fn post_json(&self, path: &str, body: &Value) -> AppResult<Value> {
        FixtureJiraClient.post_json(path, body)
    }
}

fn fixture_search() -> Value {
    serde_json::from_str(include_str!("../fixtures/jira/search.json")).unwrap()
}

fn options(since: &str) -> FetchOptions {
    FetchOptions {
        project: "DEMO".to_owned(),
        since: Some(since.to_owned()),
        overrides: FieldOverrides::default(),
    }
}

fn stored_issue(db: &std::path::Path, key: &str) -> Value {
    let connection = rusqlite::Connection::open(db).unwrap();
    let json: String = connection
        .query_row(
            "SELECT json FROM import_raw WHERE source='jira' AND entity='issue' AND entity_id=?1",
            [key],
            |row| row.get(0),
        )
        .unwrap();
    serde_json::from_str(&json).unwrap()
}

#[test]
fn since_uses_ceiled_relative_minutes_plus_one_in_jql() {
    let _environment = environment_lock();
    let _now = EnvironmentVariable::set("RS_TICKETS_NOW", "2026-12-02T03:04:05.678Z");
    let temp = tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("relative.db")).unwrap();
    let client = RecordingJiraClient::new(fixture_search());

    fetch(&mut store, &client, &options("2026-12-02T03:00:00Z")).unwrap();

    let search_path = client
        .requests()
        .into_iter()
        .find(|path| path.starts_with("/rest/api/3/search/jql?"))
        .unwrap();
    assert!(search_path.contains("updated%20%3E%3D%20-6m"), "unexpected search path: {search_path}");
    assert!(!search_path.contains("2026-12-02T03%3A00%3A00Z"));
}

#[test]
fn fetch_reloads_changed_issue_but_skips_issue_with_same_updated_timestamp() {
    let _environment = environment_lock();
    let _now = EnvironmentVariable::set("RS_TICKETS_NOW", "2026-12-03T00:00:00Z");
    let temp = tempdir().unwrap();
    let db = temp.path().join("resume.db");
    let mut store = Store::open(&db).unwrap();
    fetch_demo(&mut store);

    let mut search = fixture_search();
    let issues = search["issues"].as_array_mut().unwrap();
    issues.retain(|issue| matches!(issue["key"].as_str(), Some("DEMO-3" | "DEMO-4")));
    let changed = issues.iter_mut().find(|issue| issue["key"] == "DEMO-3").unwrap();
    changed["fields"]["summary"] = Value::String("Updated after first fetch".to_owned());
    changed["fields"]["updated"] = Value::String("2026-12-02T23:30:00.000Z".to_owned());
    let client = RecordingJiraClient::new(search);

    fetch(&mut store, &client, &options("2026-12-02T23:00:00Z")).unwrap();

    assert_eq!(stored_issue(&db, "DEMO-3")["fields"]["summary"], "Updated after first fetch");
    let requests = client.requests();
    assert!(requests.iter().any(|path| path.contains("/issue/DEMO-3/changelog?")));
    assert!(requests.iter().any(|path| path.contains("/issue/DEMO-3/comment?")));
    assert!(!requests.iter().any(|path| path.contains("/issue/DEMO-4/changelog?")));
    assert!(!requests.iter().any(|path| path.contains("/issue/DEMO-4/comment?")));
}

#[test]
fn future_since_is_invalid_before_any_jira_request() {
    let _environment = environment_lock();
    let _now = EnvironmentVariable::set("RS_TICKETS_NOW", "2026-12-02T03:04:05.678Z");
    let temp = tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("future.db")).unwrap();
    let client = RecordingJiraClient::new(fixture_search());

    let error = fetch(&mut store, &client, &options("2026-12-02T03:04:05.679Z")).unwrap_err();

    assert!(matches!(error, AppError::Invalid(_)));
    assert!(error.to_string().contains("future"));
    assert!(client.requests().is_empty());
}
