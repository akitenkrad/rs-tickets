//! Jira Cloud fetching and offline conversion of `import_raw` rows.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::process::Command;
#[cfg(feature = "jira-import")]
use std::sync::Arc;
#[cfg(feature = "jira-import")]
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Local, SecondsFormat, Utc};
use rusqlite::{OptionalExtension as _, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::markdown::adf::{find_lossy, imported_markdown};
use crate::store::Store;
use crate::store::operations::insert_operation;

/// A replaceable Jira transport. It returns parsed JSON and never exposes credentials.
pub trait JiraClient {
    fn get_json(&self, path: &str) -> AppResult<Value>;
    /// POST with a JSON body. Jira's `search/approximate-count` accepts only POST (GET answers 405).
    fn post_json(&self, path: &str, body: &Value) -> AppResult<Value>;
}

#[derive(Clone, Debug, Default)]
pub struct FieldOverrides {
    pub start: Option<String>,
    pub sprint: Option<String>,
    pub points: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SelectedFields {
    pub start: String,
    pub sprint: String,
    pub points: String,
}

#[derive(Clone, Debug)]
pub struct FetchOptions {
    pub project: String,
    pub since: Option<String>,
    pub overrides: FieldOverrides,
}

#[derive(Clone, Debug)]
pub struct ConvertOptions {
    pub project: String,
    pub fields: SelectedFields,
}

#[cfg_attr(not(feature = "jira-import"), allow(dead_code))]
pub struct JiraCredentials {
    email: String,
    token: String,
}

impl fmt::Debug for JiraCredentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("JiraCredentials")
            .field("email", &"REDACTED")
            .field("token", &"REDACTED")
            .finish()
    }
}

impl JiraCredentials {
    pub fn load() -> AppResult<Self> {
        let email = std::env::var("RS_TICKETS_JIRA_EMAIL").ok();
        let token = std::env::var("RS_TICKETS_JIRA_TOKEN").ok();
        Self::load_with(email, token, keychain_credentials)
    }

    pub fn load_with(email: Option<String>, token: Option<String>, keychain: impl FnOnce() -> AppResult<(String, String)>) -> AppResult<Self> {
        let (email, token) = match (email, token) {
            (Some(email), Some(token)) => (email, token),
            _ => keychain()?,
        };
        if email.is_empty() || token.is_empty() {
            return Err(AppError::Invalid("Jira credentials are empty".to_owned()));
        }
        Ok(Self { email, token })
    }
}

fn keychain_credentials() -> AppResult<(String, String)> {
    let account = Command::new("security")
        .args(["find-generic-password", "-s", "rs-tickets-jira"])
        .output()?;
    let token = Command::new("security")
        .args(["find-generic-password", "-s", "rs-tickets-jira", "-w"])
        .output()?;
    if !account.status.success() || !token.status.success() {
        return Err(AppError::Invalid(
            "Jira credentials were not found in the environment or macOS Keychain".to_owned(),
        ));
    }
    // `security` prints the item's attributes (including "acct") on stdout; older releases used stderr.
    let diagnostic = format!(
        "{}\n{}",
        String::from_utf8_lossy(&account.stdout),
        String::from_utf8_lossy(&account.stderr)
    );
    let email = diagnostic
        .lines()
        .find_map(|line| {
            line.contains("\"acct\"")
                .then(|| line.rsplit_once('=').map(|(_, value)| value.trim().trim_matches('"').to_owned()))
                .flatten()
        })
        .ok_or_else(|| AppError::Invalid("the Jira Keychain item has no acct attribute".to_owned()))?;
    let token = String::from_utf8(token.stdout).map_err(|_| AppError::Invalid("the Jira Keychain token is not UTF-8".to_owned()))?;
    Ok((email, token.trim_end().to_owned()))
}

#[cfg(feature = "jira-import")]
pub struct HttpJiraClient {
    site: String,
    authorization: String,
    agent: ureq::Agent,
}

#[cfg(feature = "jira-import")]
#[allow(deprecated)]
fn ring_crypto_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

#[cfg(feature = "jira-import")]
impl HttpJiraClient {
    pub fn new(site: &str, credentials: JiraCredentials) -> AppResult<Self> {
        if site.is_empty() || site.contains('/') || site.contains(':') {
            return Err(AppError::Invalid("--site must be a host name without a scheme or path".to_owned()));
        }
        use base64::Engine as _;
        let authorization = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", credentials.email, credentials.token))
        );
        Ok(Self {
            site: site.to_owned(),
            authorization,
            agent: ureq::Agent::config_builder()
                .http_status_as_error(false)
                .max_redirects(5)
                .timeout_connect(Some(StdDuration::from_secs(30)))
                .tls_config(
                    ureq::tls::TlsConfig::builder()
                        .provider(ureq::tls::TlsProvider::Rustls)
                        .unversioned_rustls_crypto_provider(Arc::new(ring_crypto_provider()))
                        .build(),
                )
                .build()
                .new_agent(),
        })
    }
}

#[cfg(feature = "jira-import")]
impl JiraClient for HttpJiraClient {
    fn get_json(&self, path: &str) -> AppResult<Value> {
        self.request(path, None)
    }

    fn post_json(&self, path: &str, body: &Value) -> AppResult<Value> {
        self.request(path, Some(body))
    }
}

#[cfg(feature = "jira-import")]
impl HttpJiraClient {
    fn request(&self, path: &str, body: Option<&Value>) -> AppResult<Value> {
        let url = format!("https://{}{}", self.site, path);
        let mut delay = 2_u64;
        for attempt in 0..=5 {
            let result = match body {
                Some(body) => self
                    .agent
                    .post(&url)
                    .header("Accept", "application/json")
                    .header("User-Agent", concat!("rs-tickets/", env!("CARGO_PKG_VERSION")))
                    .header("Authorization", &self.authorization)
                    .send_json(body),
                None => self
                    .agent
                    .get(&url)
                    .header("Accept", "application/json")
                    .header("User-Agent", concat!("rs-tickets/", env!("CARGO_PKG_VERSION")))
                    .header("Authorization", &self.authorization)
                    .call(),
            };
            match result {
                Ok(response) if (response.status().as_u16() == 429 || response.status().is_server_error()) && attempt < 5 => {
                    let seconds = response
                        .headers()
                        .get("Retry-After")
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.parse().ok())
                        .unwrap_or(delay)
                        .min(60);
                    std::thread::sleep(StdDuration::from_secs(seconds));
                    delay = (delay * 2).min(60);
                }
                Ok(response) if response.status().is_client_error() || response.status().is_server_error() => {
                    return Err(AppError::Internal(format!(
                        "Jira request failed with HTTP {}",
                        response.status().as_u16()
                    )));
                }
                Ok(mut response) => {
                    return serde_json::from_reader(response.body_mut().with_config().reader())
                        .map_err(|error| AppError::Internal(format!("Jira returned invalid JSON: Failed to read JSON: {error}")));
                }
                Err(error) if attempt < 5 => {
                    std::thread::sleep(StdDuration::from_secs(delay));
                    delay = (delay * 2).min(60);
                    let _ = error;
                }
                Err(_) => return Err(AppError::Internal("Jira request failed after retries".to_owned())),
            }
        }
        Err(AppError::Internal("Jira request failed after retries".to_owned()))
    }
}

pub fn select_fields(fields: &Value, overrides: &FieldOverrides) -> AppResult<SelectedFields> {
    let list = fields
        .as_array()
        .ok_or_else(|| AppError::Invalid("Jira fields response must be an array".to_owned()))?;
    Ok(SelectedFields {
        start: choose_field(
            list,
            overrides.start.as_deref(),
            |field| matches!(field.get("name").and_then(Value::as_str), Some("Start date" | "開始日")),
            "start date",
        )?,
        sprint: choose_field(
            list,
            overrides.sprint.as_deref(),
            |field| field.pointer("/schema/custom").and_then(Value::as_str) == Some("com.pyxis.greenhopper.jira:gh-sprint"),
            "sprint",
        )?,
        points: choose_field(
            list,
            overrides.points.as_deref(),
            |field| matches!(field.get("name").and_then(Value::as_str), Some("Story point estimate" | "Story Points")),
            "story points",
        )?,
    })
}

pub fn selected_fields_from_raw(store: &Store, overrides: &FieldOverrides) -> AppResult<SelectedFields> {
    select_fields(&raw_one(store, "fields", "all")?, overrides)
}

fn choose_field(list: &[Value], override_id: Option<&str>, predicate: impl Fn(&Value) -> bool, label: &str) -> AppResult<String> {
    if let Some(id) = override_id {
        return Ok(id.to_owned());
    }
    let candidates = list
        .iter()
        .filter(|field| predicate(field))
        .filter_map(|field| field.get("id").and_then(Value::as_str))
        .collect::<Vec<_>>();
    if candidates.len() == 1 {
        Ok(candidates[0].to_owned())
    } else {
        Err(AppError::Invalid(format!(
            "expected one {label} field; candidates: {}",
            candidates.join(", ")
        )))
    }
}

/// Fetches Jira JSON into `import_raw` only. Conversion is deliberately separate.
pub fn fetch(store: &mut Store, client: &impl JiraClient, options: &FetchOptions) -> AppResult<SelectedFields> {
    reject_renamed_project(store, &options.project)?;
    let now = clock::now()?;
    let since_minutes = options
        .since
        .as_deref()
        .map(|since| {
            let since = DateTime::parse_from_rfc3339(since)
                .map_err(|error| AppError::Invalid(format!("--since must be RFC 3339: {error}")))?
                .with_timezone(&Utc);
            if since > now {
                return Err(AppError::Invalid("--since must not be in the future".to_owned()));
            }
            let elapsed = now.signed_duration_since(since);
            let whole_minutes = elapsed.num_minutes();
            let rounded_up = whole_minutes + i64::from(elapsed > Duration::minutes(whole_minutes));
            Ok(rounded_up + 1)
        })
        .transpose()?;
    let fetched_at = clock::format_timestamp(now);
    let transaction = store.connection_mut().transaction_with_behavior(TransactionBehavior::Immediate)?;
    insert_operation(&transaction, &fetched_at, "jira", "import", &format!("import fetch {}", options.project))?;
    let project = client.get_json(&format!("/rest/api/3/project/{}", options.project))?;
    put_raw(&transaction, "project", &options.project, &fetched_at, &project)?;
    let statuses = client.get_json(&format!("/rest/api/3/project/{}/statuses", options.project))?;
    put_raw(&transaction, "statuses", &options.project, &fetched_at, &statuses)?;
    let fields = client.get_json("/rest/api/3/field")?;
    put_raw(&transaction, "fields", "all", &fetched_at, &fields)?;
    let selected = select_fields(&fields, &options.overrides)?;

    let mut token = None::<String>;
    loop {
        let since = since_minutes
            .map(|minutes| format!("%20AND%20updated%20%3E%3D%20-{minutes}m"))
            .unwrap_or_default();
        let next = token
            .as_ref()
            .map(|value| format!("&nextPageToken={}", encode(value)))
            .unwrap_or_default();
        let path = format!(
            "/rest/api/3/search/jql?jql=project%3D{}{}%20ORDER%20BY%20key%20ASC&fields=*all&maxResults=100{next}",
            encode(&options.project),
            since
        );
        let page = client.get_json(&path)?;
        for issue in page.get("issues").and_then(Value::as_array).into_iter().flatten() {
            let key = required_str(issue, "key")?;
            if raw_issue_has_same_updated(&transaction, key, issue)? {
                continue;
            }
            let changelog = fetch_pages(client, &format!("/rest/api/3/issue/{key}/changelog"), "values")?;
            put_raw(&transaction, "changelog", key, &fetched_at, &changelog)?;
            let comments = fetch_pages(client, &format!("/rest/api/3/issue/{key}/comment"), "comments")?;
            put_raw(&transaction, "comments", key, &fetched_at, &comments)?;
            // Save the issue last: the skip check above trusts a stored issue only when its changelog and
            // comments were saved before it, so an interrupted run re-fetches the issue next time.
            put_raw(&transaction, "issue", key, &fetched_at, issue)?;
        }
        if page.get("isLast").and_then(Value::as_bool).unwrap_or(true) {
            break;
        }
        token = page.get("nextPageToken").and_then(Value::as_str).map(str::to_owned);
        if token.is_none() {
            break;
        }
    }

    let boards = fetch_pages(
        client,
        &format!("/rest/agile/1.0/board?projectKeyOrId={}", encode(&options.project)),
        "values",
    )?;
    put_raw(&transaction, "boards", &options.project, &fetched_at, &boards)?;
    for board in boards.get("values").and_then(Value::as_array).into_iter().flatten() {
        let id = board
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| AppError::Invalid("Jira board has no numeric id".to_owned()))?;
        let sprints = fetch_pages(client, &format!("/rest/agile/1.0/board/{id}/sprint?state=future,active,closed"), "values")?;
        for sprint in sprints.get("values").and_then(Value::as_array).into_iter().flatten() {
            let sprint_id = sprint
                .get("id")
                .and_then(Value::as_i64)
                .ok_or_else(|| AppError::Invalid("Jira sprint has no numeric id".to_owned()))?;
            put_raw(&transaction, "sprint", &sprint_id.to_string(), &fetched_at, sprint)?;
        }
    }
    put_raw(
        &transaction,
        "fetch",
        &options.project,
        &fetched_at,
        &json!({"full": options.since.is_none()}),
    )?;
    transaction.commit()?;
    Ok(selected)
}

fn raw_issue_has_same_updated(connection: &rusqlite::Connection, id: &str, issue: &Value) -> AppResult<bool> {
    let Some(updated) = issue.pointer("/fields/updated").and_then(Value::as_str) else {
        return Ok(false);
    };
    let stored: Option<String> = connection
        .query_row(
            "SELECT json FROM import_raw WHERE source='jira' AND entity='issue' AND entity_id=?1",
            params![id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(stored) = stored else {
        return Ok(false);
    };
    let Ok(stored) = serde_json::from_str::<Value>(&stored) else {
        return Ok(false);
    };
    Ok(stored.pointer("/fields/updated").and_then(Value::as_str) == Some(updated))
}

fn fetch_pages(client: &impl JiraClient, base: &str, array_key: &str) -> AppResult<Value> {
    let mut start = 0_i64;
    let mut values = Vec::new();
    loop {
        let separator = if base.contains('?') { '&' } else { '?' };
        let page = client.get_json(&format!("{base}{separator}startAt={start}"))?;
        values.extend(page.get(array_key).and_then(Value::as_array).cloned().unwrap_or_default());
        let total = page.get("total").and_then(Value::as_i64).unwrap_or(values.len() as i64);
        let is_last = page.get("isLast").and_then(Value::as_bool).unwrap_or(values.len() as i64 >= total);
        if is_last || values.len() as i64 >= total {
            break;
        }
        let max = page.get("maxResults").and_then(Value::as_i64).unwrap_or(100).max(1);
        start += max;
    }
    Ok(json!({array_key: values, "startAt": 0, "maxResults": values.len(), "total": values.len(), "isLast": true}))
}

fn put_raw(connection: &rusqlite::Connection, entity: &str, id: &str, fetched_at: &str, value: &Value) -> AppResult<()> {
    connection.execute(
        "INSERT INTO import_raw(source, entity, entity_id, fetched_at, json) VALUES ('jira', ?1, ?2, ?3, ?4)
         ON CONFLICT(source, entity, entity_id) DO UPDATE SET fetched_at=excluded.fetched_at, json=excluded.json",
        params![entity, id, fetched_at, serde_json::to_string(value)?],
    )?;
    Ok(())
}

fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct LossyIssue {
    pub issue: String,
    pub nodes: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ImportReport {
    pub schema: &'static str,
    pub issue_types: BTreeMap<String, u64>,
    pub categories: BTreeMap<String, u64>,
    pub sprints: BTreeMap<String, u64>,
    pub comments: u64,
    pub links: u64,
    pub lossy_adf: Vec<LossyIssue>,
    pub unmapped_priorities: Vec<String>,
    pub unmapped_link_types: Vec<String>,
    pub missing_parents: Vec<String>,
    pub browse_links: u64,
    pub local_conflicts: Vec<String>,
    pub deleted: Vec<String>,
    pub unchanged: u64,
}

impl Default for ImportReport {
    fn default() -> Self {
        Self {
            schema: "rs-tickets.import-report/v1",
            issue_types: BTreeMap::new(),
            categories: BTreeMap::new(),
            sprints: BTreeMap::new(),
            comments: 0,
            links: 0,
            lossy_adf: Vec::new(),
            unmapped_priorities: Vec::new(),
            unmapped_link_types: Vec::new(),
            missing_parents: Vec::new(),
            browse_links: 0,
            local_conflicts: Vec::new(),
            deleted: Vec::new(),
            unchanged: 0,
        }
    }
}

pub fn convert(store: &mut Store, options: &ConvertOptions) -> AppResult<ImportReport> {
    convert_mode(store, options, false)
}

pub fn convert_dry_run(store: &mut Store, options: &ConvertOptions) -> AppResult<ImportReport> {
    convert_mode(store, options, true)
}

fn convert_mode(store: &mut Store, options: &ConvertOptions, dry_run: bool) -> AppResult<ImportReport> {
    reject_renamed_project(store, &options.project)?;
    let project = raw_one(store, "project", &options.project)?;
    let statuses = raw_one(store, "statuses", &options.project)?;
    let mut issues = raw_many(store, "issue")?;
    issues.retain(|issue| {
        issue
            .get("key")
            .and_then(Value::as_str)
            .is_some_and(|key| key.starts_with(&format!("{}-", options.project)))
    });
    let raw_keys = issues
        .iter()
        .filter_map(|issue| issue.get("key").and_then(Value::as_str).map(str::to_owned))
        .collect::<BTreeSet<_>>();
    let local_conflicts = local_conflicts(store, &raw_keys)?;
    let full_fetch = raw_one(store, "fetch", &options.project)
        .ok()
        .and_then(|value| value.get("full").and_then(Value::as_bool))
        .unwrap_or(false);
    let deleted = if full_fetch {
        deleted_issues(store, &options.project, &raw_keys)?
    } else {
        Vec::new()
    };
    let mut report = ImportReport {
        local_conflicts,
        deleted,
        ..ImportReport::default()
    };
    if !report.local_conflicts.is_empty() {
        return Ok(report);
    }

    let project_name = required_str(&project, "name")?.to_owned();
    let type_values = project.get("issueTypes").and_then(Value::as_array).cloned().unwrap_or_default();
    let now = clock::format_timestamp(clock::now()?);
    issues.sort_by_key(|issue| {
        let hierarchy = issue.pointer("/fields/issuetype/hierarchyLevel").and_then(Value::as_i64).unwrap_or(0);
        let seq = issue.get("key").and_then(Value::as_str).and_then(issue_seq).unwrap_or(i64::MAX);
        (-hierarchy, seq)
    });
    let transaction = store.connection_mut().transaction_with_behavior(TransactionBehavior::Immediate)?;
    let operation_id = insert_operation(&transaction, &now, "jira", "import", &format!("import {}", options.project))?;
    transaction.execute(
        "INSERT INTO projects(key,name,next_seq,created_at) VALUES (?1,?2,1,?3) ON CONFLICT(key) DO UPDATE SET name=excluded.name",
        params![options.project, project_name, now],
    )?;
    for (position, issue_type) in type_values.iter().enumerate() {
        let name = required_str(issue_type, "name")?;
        let hierarchy = issue_type.get("hierarchyLevel").and_then(Value::as_i64).unwrap_or(0);
        transaction.execute(
            "INSERT INTO issue_types(project_key,name,hierarchy,position) VALUES (?1,?2,?3,?4)
             ON CONFLICT(project_key,name) DO UPDATE SET hierarchy=excluded.hierarchy, position=excluded.position",
            params![options.project, name, hierarchy, position as i64],
        )?;
        add_aliases(&transaction, &options.project, name, hierarchy)?;
    }
    let mut seen_status = BTreeSet::new();
    for status in statuses
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| entry.get("statuses").and_then(Value::as_array).into_iter().flatten())
    {
        let name = required_str(status, "name")?;
        if !seen_status.insert(name.to_owned()) {
            continue;
        }
        let category = status.pointer("/statusCategory/key").and_then(Value::as_str).unwrap_or("new");
        let position = seen_status.len() as i64 - 1;
        transaction.execute(
            "INSERT INTO statuses(project_key,name,category,position) VALUES (?1,?2,?3,?4)
             ON CONFLICT(project_key,name) DO UPDATE SET category=excluded.category, position=excluded.position",
            params![options.project, name, category, position],
        )?;
    }
    let priority_count: i64 = transaction.query_row("SELECT COUNT(*) FROM priorities WHERE project_key=?1", [&options.project], |row| {
        row.get(0)
    })?;
    if priority_count == 0 {
        for (position, name) in ["Highest", "High", "Medium", "Low", "Lowest"].iter().enumerate() {
            transaction.execute(
                "INSERT INTO priorities(project_key,name,position) VALUES (?1,?2,?3)",
                params![options.project, name, position as i64],
            )?;
        }
    }

    let known_keys = raw_keys.clone();
    for issue in &issues {
        import_issue(&transaction, operation_id, issue, options, &known_keys, &mut report)?;
    }
    let max_seq = raw_keys.iter().filter_map(|key| issue_seq(key)).max().unwrap_or(0) + 1;
    transaction.execute(
        "UPDATE projects SET next_seq = MAX(next_seq, ?2) WHERE key=?1",
        params![options.project, max_seq],
    )?;
    import_comments(&transaction, &raw_keys, &mut report)?;
    import_links(&transaction, &issues, &mut report)?;
    import_sprints(&transaction, options, &issues, &mut report)?;
    if dry_run {
        transaction.rollback()?;
    } else {
        transaction.commit()?;
        crate::store::ensure_sync_metadata(store.connection_mut())?;
    }
    Ok(report)
}

fn reject_renamed_project(store: &Store, project: &str) -> AppResult<()> {
    if let Some(current) = store.project_alias_target(project)? {
        Err(AppError::Invalid(format!(
            "project {project} was renamed to {current}; importing it would create duplicates"
        )))
    } else {
        Ok(())
    }
}

#[derive(Debug, Serialize)]
pub struct VerifyReport {
    pub schema: &'static str,
    pub project: String,
    pub jira_total: i64,
    pub database_total: i64,
    pub jira_done: i64,
    pub database_done: i64,
    pub matches: bool,
}

pub fn verify(store: &Store, client: &impl JiraClient, project: &str) -> AppResult<VerifyReport> {
    let count = |jql: &str| -> AppResult<i64> {
        let response = client.post_json("/rest/api/3/search/approximate-count", &serde_json::json!({ "jql": jql }))?;
        response
            .get("count")
            .and_then(Value::as_i64)
            .ok_or_else(|| AppError::Invalid("Jira approximate-count response has no count".to_owned()))
    };
    let jira_total = count(&format!("project = {project}"))?;
    let jira_done = count(&format!("project = {project} AND statusCategory = Done"))?;
    let database_total = store
        .connection()
        .query_row("SELECT COUNT(*) FROM issues WHERE project_key=?1", [project], |row| row.get(0))?;
    let database_done = store.connection().query_row("SELECT COUNT(*) FROM issues i JOIN statuses s ON s.project_key=i.project_key AND s.name=i.status WHERE i.project_key=?1 AND s.category='done'", [project], |row| row.get(0))?;
    Ok(VerifyReport {
        schema: "rs-tickets.import-verify/v1",
        project: project.to_owned(),
        jira_total,
        database_total,
        jira_done,
        database_done,
        matches: jira_total == database_total && jira_done == database_done,
    })
}

fn raw_one(store: &Store, entity: &str, id: &str) -> AppResult<Value> {
    let text: String = store
        .connection()
        .query_row(
            "SELECT json FROM import_raw WHERE source='jira' AND entity=?1 AND entity_id=?2",
            params![entity, id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::Invalid(format!("missing import_raw jira/{entity}/{id}")))?;
    Ok(serde_json::from_str(&text)?)
}

fn raw_many(store: &Store, entity: &str) -> AppResult<Vec<Value>> {
    let mut statement = store
        .connection()
        .prepare("SELECT json FROM import_raw WHERE source='jira' AND entity=?1 ORDER BY entity_id")?;
    statement
        .query_map([entity], |row| row.get::<_, String>(0))?
        .map(|text| Ok(serde_json::from_str(&text?)?))
        .collect()
}

fn local_conflicts(store: &Store, keys: &BTreeSet<String>) -> AppResult<Vec<String>> {
    let mut conflicts = Vec::new();
    for key in keys {
        let conflict: i64 = store.connection().query_row(
            "SELECT EXISTS(SELECT 1 FROM events e WHERE e.issue_key=?1 AND e.actor NOT IN ('jira','import')
             AND e.kind <> 'issue_touched'
             AND e.id > COALESCE((SELECT MAX(id) FROM events WHERE issue_key=?1 AND kind='imported'),0))",
            [key],
            |row| row.get(0),
        )?;
        if conflict != 0 {
            conflicts.push(key.clone());
        }
    }
    Ok(conflicts)
}

fn deleted_issues(store: &Store, project: &str, keys: &BTreeSet<String>) -> AppResult<Vec<String>> {
    let mut statement = store.connection().prepare(
        "SELECT key FROM issues WHERE project_key=?1 AND EXISTS(SELECT 1 FROM events WHERE issue_key=issues.key AND kind='imported') ORDER BY seq",
    )?;
    Ok(statement
        .query_map([project], |row| row.get::<_, String>(0))?
        .filter_map(|result| match result {
            Ok(key) if !keys.contains(&key) => Some(Ok(key)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
        .collect::<Result<Vec<_>, _>>()?)
}

fn add_aliases(transaction: &rusqlite::Transaction<'_>, project: &str, name: &str, hierarchy: i64) -> AppResult<()> {
    let aliases: &[&str] = match (name, hierarchy) {
        ("Epic", 1) => &["エピック"],
        ("エピック", 1) => &["Epic"],
        ("Task", 0) => &["タスク"],
        ("タスク", 0) => &["Task"],
        ("Bug", 0) => &["バグ"],
        ("バグ", 0) => &["Bug"],
        ("Subtask", -1) => &["サブタスク", "Sub-task"],
        ("サブタスク", -1) => &["Subtask", "Sub-task"],
        _ => &[],
    };
    for alias in aliases {
        transaction.execute(
            "INSERT OR IGNORE INTO issue_type_aliases(project_key,alias,type_name) VALUES (?1,?2,?3)",
            params![project, alias, name],
        )?;
    }
    Ok(())
}

fn import_issue(
    transaction: &rusqlite::Transaction<'_>,
    operation_id: i64,
    issue: &Value,
    options: &ConvertOptions,
    known_keys: &BTreeSet<String>,
    report: &mut ImportReport,
) -> AppResult<()> {
    let key = required_str(issue, "key")?;
    let fields = issue
        .get("fields")
        .ok_or_else(|| AppError::Invalid(format!("Jira issue {key} has no fields")))?;
    let seq = issue_seq(key).ok_or_else(|| AppError::Invalid(format!("invalid Jira issue key {key}")))?;
    let type_name = fields.pointer("/issuetype/name").and_then(Value::as_str).unwrap_or("Task");
    let status = fields.pointer("/status/name").and_then(Value::as_str).unwrap_or("To Do");
    let category = fields.pointer("/status/statusCategory/key").and_then(Value::as_str).unwrap_or("new");
    *report.issue_types.entry(type_name.to_owned()).or_default() += 1;
    *report.categories.entry(category.to_owned()).or_default() += 1;
    let jira_updated = timestamp(fields.get("updated").and_then(Value::as_str))?;
    let imported_version: Option<String> = transaction
        .query_row(
            "SELECT new_value FROM events WHERE issue_key=?1 AND kind='imported' ORDER BY id DESC LIMIT 1",
            [key],
            |row| row.get(0),
        )
        .optional()?;
    if imported_version.as_deref() == Some(jira_updated.as_str()) {
        report.unchanged += 1;
        return Ok(());
    }
    let exists: bool = transaction
        .query_row("SELECT EXISTS(SELECT 1 FROM issues WHERE key=?1)", [key], |row| row.get::<_, i64>(0))
        .map(|value| value != 0)?;
    let description_value = fields.get("description").unwrap_or(&Value::Null);
    let description = imported_markdown(description_value);
    let lossy = find_lossy(description_value);
    if !lossy.is_empty() {
        report.lossy_adf.push(LossyIssue {
            issue: key.to_owned(),
            nodes: lossy.into_iter().map(str::to_owned).collect(),
        });
    }
    report.browse_links += description.matches("atlassian.net/browse/").count() as u64;
    let mut parent = fields.pointer("/parent/key").and_then(Value::as_str).map(str::to_owned);
    if parent.as_ref().is_some_and(|value| !known_keys.contains(value)) {
        report.missing_parents.push(format!("{key}: {}", parent.as_deref().unwrap_or_default()));
        parent = None;
    }
    let priority_name = fields.pointer("/priority/name").and_then(Value::as_str);
    let priority = match priority_name {
        Some(value) => {
            let existing = transaction
                .query_row(
                    "SELECT name FROM priorities WHERE project_key=?1 AND name=?2 COLLATE NOCASE",
                    params![options.project, value],
                    |row| row.get::<_, String>(0),
                )
                .optional()?;
            match existing {
                Some(canonical) => Some(canonical),
                None => {
                    let position: i64 = transaction.query_row(
                        "SELECT COALESCE(MAX(position)+1,0) FROM priorities WHERE project_key=?1",
                        [&options.project],
                        |row| row.get(0),
                    )?;
                    transaction.execute(
                        "INSERT INTO priorities(project_key,name,position) VALUES (?1,?2,?3)",
                        params![options.project, value, position],
                    )?;
                    report
                        .unmapped_priorities
                        .push(format!("{key}: {value} (appended to project priorities)"));
                    Some(value.to_owned())
                }
            }
        }
        None => None,
    };
    let created = timestamp(fields.get("created").and_then(Value::as_str))?;
    let resolved = optional_timestamp(fields.get("resolutiondate").and_then(Value::as_str))?;
    let summary = fields.get("summary").and_then(Value::as_str).unwrap_or("(untitled)");
    let start = fields.get(&options.fields.start).and_then(Value::as_str);
    let due = fields.get("duedate").and_then(Value::as_str);
    let points = fields.get(&options.fields.points).and_then(Value::as_f64);
    if exists {
        transaction.execute(
            "UPDATE issues SET issue_type=?2,parent_key=?3,summary=?4,description_md=?5,status=?6,priority=?7,start_date=?8,due_date=?9,story_points=?10,created_at=?11,updated_at=?12,resolved_at=?13,version=version+1 WHERE key=?1",
            params![key,type_name,parent,summary,description,status,priority,start,due,points,created,jira_updated,resolved],
        )?;
        transaction.execute("DELETE FROM labels WHERE issue_key=?1", [key])?;
    } else {
        transaction.execute(
            "INSERT INTO issues(key,project_key,seq,issue_type,parent_key,summary,description_md,status,priority,start_date,due_date,story_points,created_at,updated_at,resolved_at,version)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,1)",
            params![key,options.project,seq,type_name,parent,summary,description,status,priority,start,due,points,created,jira_updated,resolved],
        )?;
        transaction.execute(
            "INSERT INTO events(at,actor,issue_key,kind,new_value,operation_id)
             VALUES (?1,'jira',?2,'created',?3,?4)",
            params![created, key, summary, operation_id],
        )?;
        import_changelog(transaction, operation_id, key, options)?;
    }
    for label in fields
        .get("labels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        transaction.execute("INSERT OR IGNORE INTO labels(issue_key,label) VALUES (?1,?2)", params![key, label])?;
    }
    transaction.execute(
        "INSERT INTO events(at,actor,issue_key,kind,new_value,operation_id)
         VALUES (?1,'import',?2,'imported',?3,?4)",
        params![jira_updated, key, jira_updated, operation_id],
    )?;
    Ok(())
}

fn import_changelog(transaction: &rusqlite::Transaction<'_>, operation_id: i64, key: &str, options: &ConvertOptions) -> AppResult<()> {
    let text: Option<String> = transaction
        .query_row(
            "SELECT json FROM import_raw WHERE source='jira' AND entity='changelog' AND entity_id=?1",
            [key],
            |row| row.get(0),
        )
        .optional()?;
    let Some(text) = text else { return Ok(()) };
    let value: Value = serde_json::from_str(&text)?;
    for history in value.get("values").and_then(Value::as_array).into_iter().flatten() {
        let at = timestamp(history.get("created").and_then(Value::as_str))?;
        for item in history.get("items").and_then(Value::as_array).into_iter().flatten() {
            let field = item.get("field").and_then(Value::as_str).unwrap_or("");
            let field_id = item.get("fieldId").and_then(Value::as_str).unwrap_or("");
            let old = item.get("fromString").and_then(Value::as_str);
            let new = item.get("toString").and_then(Value::as_str);
            if field.eq_ignore_ascii_case("labels") {
                let old_set = split_labels(old);
                let new_set = split_labels(new);
                for label in new_set.difference(&old_set) {
                    insert_history(transaction, operation_id, &at, key, "label_added", Some("labels"), (None, Some(label)))?;
                }
                for label in old_set.difference(&new_set) {
                    insert_history(transaction, operation_id, &at, key, "label_removed", Some("labels"), (Some(label), None))?;
                }
            } else if field.eq_ignore_ascii_case("status") {
                insert_history(transaction, operation_id, &at, key, "transitioned", Some("status"), (old, new))?;
            } else if field.eq_ignore_ascii_case("summary")
                || field.eq_ignore_ascii_case("duedate")
                || field.eq_ignore_ascii_case("priority")
                || field.eq_ignore_ascii_case("issuetype")
                || field.eq_ignore_ascii_case("parent")
                || field.eq_ignore_ascii_case("description")
                || field_id == options.fields.start
            {
                let normalized = if field_id == options.fields.start {
                    "start_date"
                } else if field.eq_ignore_ascii_case("issuetype") {
                    "issue_type"
                } else {
                    field
                };
                insert_history(transaction, operation_id, &at, key, "field_changed", Some(normalized), (old, new))?;
            }
        }
    }
    Ok(())
}

fn split_labels(value: Option<&str>) -> BTreeSet<String> {
    value
        .unwrap_or("")
        .split([',', ' '])
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

fn insert_history(
    transaction: &rusqlite::Transaction<'_>,
    operation_id: i64,
    at: &str,
    key: &str,
    kind: &str,
    field: Option<&str>,
    values: (Option<&str>, Option<&str>),
) -> AppResult<()> {
    let (old, new) = values;
    transaction.execute(
        "INSERT INTO events(at,actor,issue_key,kind,field,old_value,new_value,operation_id)
         VALUES (?1,'jira',?2,?3,?4,?5,?6,?7)",
        params![at, key, kind, field, old, new, operation_id],
    )?;
    Ok(())
}

fn import_comments(transaction: &rusqlite::Transaction<'_>, keys: &BTreeSet<String>, report: &mut ImportReport) -> AppResult<()> {
    for key in keys {
        let text: Option<String> = transaction
            .query_row(
                "SELECT json FROM import_raw WHERE source='jira' AND entity='comments' AND entity_id=?1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        let Some(text) = text else { continue };
        let value: Value = serde_json::from_str(&text)?;
        for comment in value.get("comments").and_then(Value::as_array).into_iter().flatten() {
            let id = required_str(comment, "id")?;
            let body = imported_markdown(comment.get("body").unwrap_or(&Value::Null));
            let created = timestamp(comment.get("created").and_then(Value::as_str))?;
            let updated = timestamp(comment.get("updated").and_then(Value::as_str))?;
            transaction.execute(
                "INSERT INTO comments(issue_key,body_md,created_at,updated_at,source,external_id) VALUES (?1,?2,?3,?4,'jira',?5)
                 ON CONFLICT(external_id) DO UPDATE SET body_md=excluded.body_md,updated_at=excluded.updated_at",
                params![key, body, created, updated, id],
            )?;
        }
    }
    report.comments = transaction.query_row("SELECT COUNT(*) FROM comments WHERE source='jira'", [], |row| row.get::<_, i64>(0))? as u64;
    Ok(())
}

fn import_links(transaction: &rusqlite::Transaction<'_>, issues: &[Value], report: &mut ImportReport) -> AppResult<()> {
    let mut seen = BTreeSet::new();
    for issue in issues {
        let key = required_str(issue, "key")?;
        for link in issue.pointer("/fields/issuelinks").and_then(Value::as_array).into_iter().flatten() {
            let id = required_str(link, "id")?;
            if !seen.insert(id.to_owned()) {
                continue;
            }
            let jira_type = link.pointer("/type/name").and_then(Value::as_str).unwrap_or("");
            let link_type = match jira_type.to_ascii_lowercase().as_str() {
                "blocks" => "Blocks",
                "duplicate" | "duplicates" => "Duplicate",
                "cloners" | "clones" => "Cloners",
                "relates" | "relates to" => "Relates",
                _ => {
                    report.unmapped_link_types.push(format!("{id}: {jira_type}"));
                    continue;
                }
            };
            let (mut source, mut target) = if let Some(other) = link.pointer("/outwardIssue/key").and_then(Value::as_str) {
                (key.to_owned(), other.to_owned())
            } else if let Some(other) = link.pointer("/inwardIssue/key").and_then(Value::as_str) {
                (other.to_owned(), key.to_owned())
            } else {
                continue;
            };
            if link_type == "Relates" && issue_order(&source) > issue_order(&target) {
                std::mem::swap(&mut source, &mut target);
            }
            let created: String = transaction.query_row("SELECT created_at FROM issues WHERE key=?1", [&source], |row| row.get(0))?;
            transaction.execute(
                "INSERT OR IGNORE INTO links(link_type,source_key,target_key,created_at,external_id) VALUES (?1,?2,?3,?4,?5)",
                params![link_type, source, target, created, id],
            )?;
        }
    }
    report.links = transaction.query_row("SELECT COUNT(*) FROM links WHERE external_id IS NOT NULL", [], |row| row.get::<_, i64>(0))? as u64;
    Ok(())
}

fn import_sprints(transaction: &rusqlite::Transaction<'_>, options: &ConvertOptions, issues: &[Value], report: &mut ImportReport) -> AppResult<()> {
    let mut statement =
        transaction.prepare("SELECT entity_id,json FROM import_raw WHERE source='jira' AND entity='sprint' ORDER BY CAST(entity_id AS INTEGER)")?;
    let sprints = statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    for (external_id, text) in sprints {
        let sprint: Value = serde_json::from_str(&text)?;
        let state = sprint.get("state").and_then(Value::as_str).unwrap_or("future");
        *report.sprints.entry(state.to_owned()).or_default() += 1;
        let start = local_date(sprint.get("startDate").and_then(Value::as_str), false)?;
        let end = local_date(sprint.get("endDate").and_then(Value::as_str), true)?;
        let completed = optional_timestamp(sprint.get("completeDate").and_then(Value::as_str))?;
        let created = sprint
            .get("startDate")
            .and_then(Value::as_str)
            .map(|value| timestamp(Some(value)))
            .transpose()?
            .unwrap_or_else(|| clock::format_timestamp(clock::now().unwrap_or_else(|_| Utc::now())));
        transaction.execute(
            "INSERT INTO sprints(project_key,name,state,start_date,end_date,goal,created_at,completed_at,external_id) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(external_id) DO UPDATE SET name=excluded.name,state=excluded.state,start_date=excluded.start_date,end_date=excluded.end_date,goal=excluded.goal,completed_at=excluded.completed_at",
            params![options.project,sprint.get("name").and_then(Value::as_str).unwrap_or("Sprint"),state,start,end,sprint.get("goal").and_then(Value::as_str).unwrap_or(""),created,completed,external_id],
        )?;
    }
    for issue in issues {
        let key = required_str(issue, "key")?;
        let hierarchy: i64 = transaction.query_row(
            "SELECT it.hierarchy FROM issues i JOIN issue_types it ON it.project_key=i.project_key AND it.name=i.issue_type WHERE i.key=?1",
            [key],
            |row| row.get(0),
        )?;
        if hierarchy != 0 {
            continue;
        }
        let created = timestamp(issue.pointer("/fields/created").and_then(Value::as_str))?;
        let changelog: Option<String> = transaction
            .query_row(
                "SELECT json FROM import_raw WHERE source='jira' AND entity='changelog' AND entity_id=?1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(changelog) = changelog {
            let value: Value = serde_json::from_str(&changelog)?;
            for history in value.get("values").and_then(Value::as_array).into_iter().flatten() {
                let at = timestamp(history.get("created").and_then(Value::as_str))?;
                for item in history.get("items").and_then(Value::as_array).into_iter().flatten().filter(|item| {
                    item.get("field")
                        .and_then(Value::as_str)
                        .is_some_and(|field| field.eq_ignore_ascii_case("Sprint"))
                        || item.get("fieldId").and_then(Value::as_str) == Some(options.fields.sprint.as_str())
                }) {
                    let from = numeric_ids(item.get("from").and_then(Value::as_str));
                    let to = numeric_ids(item.get("to").and_then(Value::as_str));
                    for external in from.difference(&to) {
                        transaction.execute("UPDATE sprint_issues SET removed_at=?3 WHERE issue_key=?1 AND sprint_id=(SELECT id FROM sprints WHERE external_id=?2) AND removed_at IS NULL", params![key,external.to_string(),at])?;
                    }
                    for external in to.difference(&from) {
                        if let Some(sprint_id) = transaction
                            .query_row("SELECT id FROM sprints WHERE external_id=?1", [external.to_string()], |row| {
                                row.get::<_, i64>(0)
                            })
                            .optional()?
                        {
                            transaction.execute(
                                "INSERT OR IGNORE INTO sprint_issues(sprint_id,issue_key,added_at) VALUES (?1,?2,?3)",
                                params![sprint_id, key, at],
                            )?;
                        }
                    }
                }
            }
        }
        for sprint in issue
            .pointer(&format!("/fields/{}", options.fields.sprint))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(external) = sprint.get("id").and_then(Value::as_i64) else {
                continue;
            };
            let sprint_id: Option<i64> = transaction
                .query_row("SELECT id FROM sprints WHERE external_id=?1", [external.to_string()], |row| row.get(0))
                .optional()?;
            if let Some(sprint_id) = sprint_id {
                transaction.execute(
                    "INSERT OR IGNORE INTO sprint_issues(sprint_id,issue_key,added_at) VALUES (?1,?2,?3)",
                    params![sprint_id, key, created],
                )?;
            }
        }
    }
    Ok(())
}

fn numeric_ids(value: Option<&str>) -> BTreeSet<i64> {
    let mut ids = BTreeSet::new();
    let mut digits = String::new();
    for character in value.unwrap_or("").chars().chain(std::iter::once(' ')) {
        if character.is_ascii_digit() {
            digits.push(character);
        } else if !digits.is_empty() {
            if let Ok(id) = digits.parse() {
                ids.insert(id);
            }
            digits.clear();
        }
    }
    ids
}

fn required_str<'a>(value: &'a Value, name: &str) -> AppResult<&'a str> {
    value
        .get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::Invalid(format!("Jira JSON has no string {name}")))
}

fn issue_seq(key: &str) -> Option<i64> {
    key.rsplit_once('-')?.1.parse().ok()
}
fn issue_order(key: &str) -> (&str, i64) {
    key.rsplit_once('-')
        .and_then(|(project, seq)| seq.parse().ok().map(|seq| (project, seq)))
        .unwrap_or((key, i64::MAX))
}

fn timestamp(value: Option<&str>) -> AppResult<String> {
    let value = value.ok_or_else(|| AppError::Invalid("Jira timestamp is missing".to_owned()))?;
    let parsed = DateTime::parse_from_rfc3339(value)
        .or_else(|_| DateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f%z"))
        .map_err(|error| AppError::Invalid(format!("invalid Jira timestamp {value}: {error}")))?;
    Ok(parsed.with_timezone(&Utc).to_rfc3339_opts(SecondsFormat::Millis, true))
}

fn optional_timestamp(value: Option<&str>) -> AppResult<Option<String>> {
    value.map(|value| timestamp(Some(value))).transpose()
}

fn local_date(value: Option<&str>, exclusive_end: bool) -> AppResult<Option<String>> {
    let Some(value) = value else { return Ok(None) };
    let parsed = DateTime::parse_from_rfc3339(value)
        .or_else(|_| DateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%.f%z"))
        .map_err(|error| AppError::Invalid(format!("invalid Jira sprint date {value}: {error}")))?;
    let adjusted = if exclusive_end { parsed - Duration::milliseconds(1) } else { parsed };
    Ok(Some(adjusted.with_timezone(&Local).date_naive().to_string()))
}
