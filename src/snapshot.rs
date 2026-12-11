//! Deterministic dashboard snapshots written atomically beside a configured destination.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::clock;
use crate::config;
use crate::error::{AppError, AppResult};
use crate::file;
use crate::store::Store;
use crate::store::issues::{IssueView, LinkView};
use crate::store::projects::{IssueTypeView, PriorityView, RequiredFieldView, StatusView};
use crate::store::query;
use crate::store::sprints::{SprintData, SprintReference};

#[derive(Debug, Serialize)]
pub struct Snapshot {
    pub schema: &'static str,
    pub generated_at: String,
    pub revision: i64,
    pub today: String,
    pub projects: Vec<SnapshotProject>,
    pub issues: Vec<SnapshotIssue>,
    pub sprints: Vec<SnapshotSprint>,
    pub links: Vec<SnapshotLink>,
    pub views: Vec<SnapshotView>,
    /// The ledger this snapshot was written from; null for a single file (05 §9.5).
    pub store: Option<String>,
    /// `default` of `stores.toml` when the snapshot was written; null when there is none.
    pub default_store: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SnapshotProject {
    pub key: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub issue_types: Vec<IssueTypeView>,
    pub statuses: Vec<StatusView>,
    pub priorities: Vec<PriorityView>,
    pub required_fields: Vec<RequiredFieldView>,
}

#[derive(Debug, Serialize)]
pub struct SnapshotIssue {
    pub schema: &'static str,
    pub key: String,
    pub aliases: Vec<String>,
    pub project: String,
    pub seq: i64,
    #[serde(rename = "type")]
    pub issue_type: String,
    pub hierarchy: i64,
    pub parent: Option<String>,
    pub summary: String,
    pub status: String,
    pub category: String,
    pub pinned: bool,
    pub priority: Option<String>,
    pub start: Option<String>,
    pub due: Option<String>,
    pub due_state: &'static str,
    pub story_points: Option<f64>,
    pub labels: Vec<String>,
    pub links: Vec<LinkView>,
    pub sprint: Option<SprintReference>,
    pub closed_sprints: Vec<i64>,
    pub note_links: Vec<String>,
    pub has_description: bool,
    pub comment_count: i64,
    pub created: String,
    pub updated: String,
    pub resolved: Option<String>,
    pub archived: Option<String>,
    pub version: i64,
}

#[derive(Debug, Serialize)]
pub struct SnapshotSprint {
    pub schema: &'static str,
    pub id: i64,
    pub project: String,
    pub name: String,
    pub state: String,
    pub start: Option<String>,
    pub end: Option<String>,
    pub goal: String,
    pub created: String,
    pub completed: Option<String>,
    pub days_left: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct SnapshotLink {
    #[serde(rename = "type")]
    pub link_type: String,
    pub source: String,
    pub target: String,
}

#[derive(Debug, Serialize)]
pub struct SnapshotView {
    pub project: String,
    pub name: String,
    pub jql: String,
}

/// Writes a snapshot to the configured path, or does nothing when no path is configured.
///
/// This is the shared entry point for successful CLI writes, the TUI, and syncs that imported
/// operations. A ledger's path is `[snapshot] path` of its `local/config.toml`; without one,
/// nothing is written (05 §9.5).
pub fn write_configured(store: &Store) -> AppResult<Option<PathBuf>> {
    let configured = config::load(store.path())?.snapshot.path;
    let Some(path) = configured else { return Ok(None) };
    let path = PathBuf::from(path);
    write(store, &path)?;
    Ok(Some(path))
}

pub fn write_requested(store: &Store, requested: Option<&Path>) -> AppResult<(Snapshot, PathBuf)> {
    let path = match requested {
        Some(path) => path.to_owned(),
        None => config::load(store.path())?
            .snapshot
            .path
            .map(PathBuf::from)
            .ok_or_else(|| AppError::Invalid("snapshot output is not configured; pass --out or set snapshot.path".to_owned()))?,
    };
    let snapshot = write(store, &path)?;
    Ok((snapshot, path))
}

pub fn write(store: &Store, path: &Path) -> AppResult<Snapshot> {
    let snapshot = build(store)?;
    let mut bytes = serde_json::to_vec(&snapshot)?;
    bytes.push(b'\n');
    write_atomic(path, &bytes)?;
    Ok(snapshot)
}

pub fn build(store: &Store) -> AppResult<Snapshot> {
    let now = clock::now()?;
    let today = clock::today()?;
    let revision = store.revision()?;
    let connection = store.connection();

    let mut project_statement = connection.prepare("SELECT key FROM projects ORDER BY key")?;
    let project_keys = project_statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let stored_views = project_keys.iter().map(|project| store.views(project)).collect::<AppResult<Vec<_>>>()?;
    let views = stored_views
        .into_iter()
        .flatten()
        .map(|view| {
            let resolved = crate::views::view_jql(store, &view.project, &view.definition, None, today)?;
            Ok(SnapshotView {
                project: view.project,
                name: view.name,
                jql: resolved.jql,
            })
        })
        .collect::<AppResult<Vec<_>>>()?;
    let projects = project_keys
        .into_iter()
        .map(|key| {
            let project = store.project(&key)?;
            let aliases = aliases_for(connection, "project_aliases", "project_key", &key)?;
            Ok(SnapshotProject {
                key: project.key,
                name: project.name,
                aliases,
                issue_types: project.issue_types,
                statuses: project.statuses,
                priorities: project.priorities,
                required_fields: project.required_fields,
            })
        })
        .collect::<AppResult<Vec<_>>>()?;

    let mut issue_statement = connection.prepare("SELECT key FROM issues ORDER BY project_key, seq")?;
    let issue_keys = issue_statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let issues = issue_keys
        .into_iter()
        .map(|key| {
            let count = connection.query_row("SELECT COUNT(*) FROM comments WHERE issue_key = ?1", [&key], |row| row.get(0))?;
            let aliases = aliases_for(connection, "issue_key_aliases", "issue_key", &key)?;
            snapshot_issue(store.issue(&key, false, false)?, aliases, count, today)
        })
        .collect::<AppResult<Vec<_>>>()?;

    let mut sprint_statement = connection.prepare("SELECT id FROM sprints ORDER BY project_key, seq, id")?;
    let sprint_ids = sprint_statement
        .query_map([], |row| row.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let sprints = sprint_ids
        .into_iter()
        .map(|row| store.sprint_by_row(row, false).map(|view| snapshot_sprint(view.sprint)))
        .collect::<AppResult<Vec<_>>>()?;

    let mut link_statement = connection.prepare("SELECT link_type, source_key, target_key FROM links ORDER BY link_type, source_key, target_key")?;
    let links = link_statement
        .query_map([], |row| {
            Ok(SnapshotLink {
                link_type: row.get(0)?,
                source: row.get(1)?,
                target: row.get(2)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Snapshot {
        schema: "rs-tickets.snapshot/v1",
        generated_at: clock::format_timestamp(now),
        revision,
        today: today.to_string(),
        projects,
        issues,
        sprints,
        links,
        views,
        store: store.names().store.clone(),
        default_store: store.names().default_store.clone(),
    })
}

fn aliases_for(connection: &rusqlite::Connection, table: &str, target_column: &str, target: &str) -> AppResult<Vec<String>> {
    let sql = format!("SELECT alias FROM {table} WHERE {target_column} = ?1 ORDER BY alias");
    let mut statement = connection.prepare(&sql)?;
    Ok(statement.query_map([target], |row| row.get(0))?.collect::<Result<Vec<_>, _>>()?)
}

fn snapshot_issue(issue: IssueView, aliases: Vec<String>, comment_count: i64, today: chrono::NaiveDate) -> AppResult<SnapshotIssue> {
    let due_state = query::due_state(issue.due.as_deref(), today);
    Ok(SnapshotIssue {
        schema: "rs-tickets.issue/v1",
        key: issue.key,
        aliases,
        project: issue.project,
        seq: issue.seq,
        issue_type: issue.issue_type,
        hierarchy: issue.hierarchy,
        parent: issue.parent,
        summary: issue.summary,
        status: issue.status,
        category: issue.category,
        pinned: issue.pinned,
        priority: issue.priority,
        start: issue.start,
        due: issue.due,
        due_state,
        story_points: issue.story_points,
        labels: issue.labels,
        links: issue.links,
        sprint: issue.sprint,
        closed_sprints: issue.closed_sprints,
        note_links: issue.note_links,
        has_description: !issue.description.is_empty(),
        comment_count,
        created: issue.created,
        updated: issue.updated,
        resolved: issue.resolved,
        archived: issue.archived,
        version: issue.version,
    })
}

fn snapshot_sprint(sprint: SprintData) -> SnapshotSprint {
    SnapshotSprint {
        schema: "rs-tickets.sprint/v1",
        id: sprint.id,
        project: sprint.project,
        name: sprint.name,
        state: sprint.state,
        start: sprint.start,
        end: sprint.end,
        goal: sprint.goal,
        created: sprint.created,
        completed: sprint.completed,
        days_left: sprint.days_left,
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> AppResult<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| AppError::Invalid("snapshot output must name a file".to_owned()))?
        .to_string_lossy();
    let temporary = parent.join(format!(".{name}.tmp-{}", std::process::id()));
    let result = (|| -> AppResult<()> {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(bytes)?;
        file.flush()?;
        file::replace(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
