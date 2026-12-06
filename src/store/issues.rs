//! Issue, comment, link, and workflow persistence.

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params};
use serde::Serialize;

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::markdown::notes::extract_note_links;
use crate::model::{self, LinkType, REQUIRED_FIELD_ORDER};

use super::Store;
use super::operations::{StoredLink, insert_operation};
use super::projects::{ensure_project, resolve_issue_type, status};
use super::sprints::{SprintReference, issue_sprints};

#[derive(Debug)]
pub struct CreateIssueInput {
    pub project: String,
    pub issue_type: String,
    pub summary: String,
    pub parent: Option<String>,
    pub priority: Option<String>,
    pub start: Option<String>,
    pub due: Option<String>,
    pub points: Option<f64>,
    pub labels: Vec<String>,
    pub description: String,
}

#[derive(Debug, Default)]
pub struct EditIssueInput {
    pub summary: Option<String>,
    pub issue_type: Option<String>,
    pub parent: Option<Option<String>>,
    pub priority: Option<Option<String>>,
    pub start: Option<Option<String>>,
    pub due: Option<Option<String>>,
    pub points: Option<Option<f64>>,
    pub add_labels: Vec<String>,
    pub remove_labels: Vec<String>,
    pub description: Option<String>,
    pub if_version: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct IssueView {
    pub schema: &'static str,
    pub key: String,
    pub project: String,
    pub seq: i64,
    #[serde(rename = "type")]
    pub issue_type: String,
    pub hierarchy: i64,
    pub parent: Option<String>,
    pub summary: String,
    pub description: String,
    pub note_links: Vec<String>,
    pub status: String,
    pub category: String,
    pub pinned: bool,
    pub priority: Option<String>,
    pub start: Option<String>,
    pub due: Option<String>,
    pub story_points: Option<f64>,
    pub labels: Vec<String>,
    pub links: Vec<LinkView>,
    pub sprint: Option<SprintReference>,
    pub closed_sprints: Vec<i64>,
    pub created: String,
    pub updated: String,
    pub resolved: Option<String>,
    pub archived: Option<String>,
    pub version: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comments: Option<Vec<CommentView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<HistoryView>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct LinkView {
    #[serde(rename = "type")]
    pub link_type: String,
    pub direction: &'static str,
    pub verb: &'static str,
    pub key: String,
}

#[derive(Debug, Serialize)]
pub struct CommentView {
    pub id: i64,
    pub body: String,
    pub created: String,
    pub updated: String,
    pub source: String,
}

#[derive(Debug, Serialize)]
pub struct HistoryView {
    pub at: String,
    pub actor: String,
    pub kind: String,
    pub field: Option<String>,
    pub old: Option<String>,
    pub new: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TransitionsView {
    pub schema: &'static str,
    pub key: String,
    pub current: String,
    pub available: Vec<AvailableTransition>,
}

#[derive(Debug, Serialize)]
pub struct AvailableTransition {
    pub status: String,
    pub category: String,
    pub name: Option<String>,
}

#[derive(Clone, Debug)]
struct RawIssue {
    key: String,
    project: String,
    seq: i64,
    issue_type: String,
    hierarchy: i64,
    parent: Option<String>,
    summary: String,
    description: String,
    status: String,
    category: String,
    pinned: bool,
    priority: Option<String>,
    start: Option<String>,
    due: Option<String>,
    points: Option<f64>,
    created: String,
    updated: String,
    resolved: Option<String>,
    archived: Option<String>,
    version: i64,
}

struct TransitionPlan {
    old: RawIssue,
    new_status: String,
    new_category: String,
}

impl Store {
    pub fn create_issue(&mut self, input: CreateIssueInput, actor: &str) -> AppResult<IssueView> {
        let mut input = input;
        input.project = self.resolve_project_key(&input.project)?;
        input.parent = input.parent.as_deref().map(|key| self.resolve_issue_key(key)).transpose()?;
        model::validate_summary(&input.summary)?;
        model::validate_priority(input.priority.as_deref())?;
        model::validate_points(input.points)?;
        model::validate_dates(input.start.as_deref(), input.due.as_deref())?;
        for label in &input.labels {
            model::validate_label(label)?;
        }
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &input.project)?;
        let (issue_type, hierarchy) = resolve_issue_type(&transaction, &input.project, &input.issue_type)?;
        validate_hierarchy(&transaction, &input.project, hierarchy, input.parent.as_deref())?;
        validate_required(
            &transaction,
            &input.project,
            &issue_type,
            RequiredValues {
                due: input.due.as_deref(),
                start: input.start.as_deref(),
                priority: input.priority.as_deref(),
                points: input.points,
                description: &input.description,
            },
        )?;
        let initial_status: String = transaction
            .query_row(
                "SELECT name FROM statuses WHERE project_key = ?1 AND category = 'new' ORDER BY position, name LIMIT 1",
                [&input.project],
                |row| row.get(0),
            )
            .optional()?
            .ok_or_else(|| AppError::Workflow(format!("project {} has no new status", input.project)))?;
        let seq: i64 = transaction.query_row("SELECT next_seq FROM projects WHERE key = ?1", [&input.project], |row| row.get(0))?;
        let key = format!("{}-{seq}", input.project);
        let operation_id = insert_operation(&transaction, &now, actor, "create", &format!("create {key}"))?;
        transaction.execute("UPDATE projects SET next_seq = next_seq + 1 WHERE key = ?1", [&input.project])?;
        transaction.execute(
            "INSERT INTO issues(key, project_key, seq, issue_type, parent_key, summary, description_md, status, priority, start_date, due_date, story_points, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13)",
            params![
                &key,
                input.project,
                seq,
                issue_type,
                input.parent,
                input.summary,
                input.description,
                initial_status,
                input.priority,
                input.start,
                input.due,
                input.points,
                now,
            ],
        )?;
        let labels = input.labels.into_iter().collect::<BTreeSet<_>>();
        for label in labels {
            transaction.execute("INSERT INTO labels(issue_key, label) VALUES (?1, ?2)", params![key, label])?;
        }
        insert_event(
            &transaction,
            operation_id,
            &now,
            actor,
            &key,
            EventSpec::new("created").with_new(&input.summary),
        )?;
        if let Some(parent) = input.parent.as_deref() {
            insert_event(&transaction, operation_id, &now, actor, parent, EventSpec::new("issue_touched"))?;
        }
        transaction.commit()?;
        self.issue(&key, false, false)
    }

    pub fn issue(&self, key: &str, include_comments: bool, include_history: bool) -> AppResult<IssueView> {
        let key = self.resolve_issue_key(key)?;
        let raw = raw_issue(&self.connection, &key)?;
        let labels = labels(&self.connection, &key)?;
        let mut link_statement = self
            .connection
            .prepare("SELECT link_type, source_key, target_key FROM links WHERE source_key = ?1 OR target_key = ?1")?;
        let mut links = link_statement
            .query_map([&key], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
            })?
            .map(|result| {
                let (type_name, source, target) = result?;
                let link_type = LinkType::from_database(&type_name)?;
                let outward = source == key;
                Ok(LinkView {
                    link_type: type_name,
                    direction: if outward { "outward" } else { "inward" },
                    verb: if outward { link_type.outward_verb() } else { link_type.inward_verb() },
                    key: if outward { target } else { source },
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        links.sort_by(|left, right| (&left.link_type, &left.key).cmp(&(&right.link_type, &right.key)));
        let comments = include_comments.then(|| comments(&self.connection, &key)).transpose()?;
        let history = include_history.then(|| history(&self.connection, &key)).transpose()?;
        let mut sprint_values = issue_sprints(&self.connection, std::iter::once((key.as_str(), raw.parent.as_deref(), raw.hierarchy)))?;
        let sprint_values = sprint_values.remove(&key).unwrap_or_default();
        Ok(IssueView {
            schema: "rs-tickets.issue/v1",
            key: raw.key,
            project: raw.project,
            seq: raw.seq,
            issue_type: raw.issue_type,
            hierarchy: raw.hierarchy,
            parent: raw.parent,
            summary: raw.summary,
            note_links: extract_note_links(&raw.description),
            description: raw.description,
            status: raw.status,
            category: raw.category,
            pinned: raw.pinned,
            priority: raw.priority,
            start: raw.start,
            due: raw.due,
            story_points: raw.points,
            labels,
            links,
            sprint: sprint_values.sprint,
            closed_sprints: sprint_values.closed_sprints,
            created: raw.created,
            updated: raw.updated,
            resolved: raw.resolved,
            archived: raw.archived,
            version: raw.version,
            comments,
            history,
        })
    }

    pub fn edit_issue(&mut self, key: &str, input: EditIssueInput, actor: &str) -> AppResult<IssueView> {
        let key = self.resolve_issue_key(key)?;
        let mut input = input;
        input.parent = input
            .parent
            .map(|parent| parent.as_deref().map(|value| self.resolve_issue_key(value)).transpose())
            .transpose()?;
        for label in input.add_labels.iter().chain(&input.remove_labels) {
            model::validate_label(label)?;
        }
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old = raw_issue(&transaction, &key)?;
        check_version(&old, input.if_version)?;
        let (issue_type, hierarchy) = match input.issue_type.as_deref() {
            Some(value) => resolve_issue_type(&transaction, &old.project, value)?,
            None => (old.issue_type.clone(), old.hierarchy),
        };
        if hierarchy != old.hierarchy {
            return Err(AppError::Hierarchy("issue type changes must stay at the same hierarchy level".to_owned()));
        }
        let summary = input.summary.unwrap_or_else(|| old.summary.clone());
        let description = input.description.unwrap_or_else(|| old.description.clone());
        let parent = input.parent.unwrap_or_else(|| old.parent.clone());
        let priority = input.priority.unwrap_or_else(|| old.priority.clone());
        let start = input.start.unwrap_or_else(|| old.start.clone());
        let due = input.due.unwrap_or_else(|| old.due.clone());
        let points = input.points.unwrap_or(old.points);
        model::validate_summary(&summary)?;
        model::validate_priority(priority.as_deref())?;
        model::validate_points(points)?;
        model::validate_dates(start.as_deref(), due.as_deref())?;
        validate_hierarchy(&transaction, &old.project, hierarchy, parent.as_deref())?;
        validate_required_edit(
            &transaction,
            &old.project,
            &issue_type,
            RequiredValues {
                due: old.due.as_deref(),
                start: old.start.as_deref(),
                priority: old.priority.as_deref(),
                points: old.points,
                description: &old.description,
            },
            RequiredValues {
                due: due.as_deref(),
                start: start.as_deref(),
                priority: priority.as_deref(),
                points,
                description: &description,
            },
        )?;
        let old_labels = labels(&transaction, &key)?.into_iter().collect::<BTreeSet<_>>();
        let mut new_labels = old_labels.clone();
        new_labels.extend(input.add_labels);
        for label in input.remove_labels {
            new_labels.remove(&label);
        }
        let mut changes = Vec::new();
        push_change(&mut changes, "summary", Some(&old.summary), Some(&summary));
        push_change(&mut changes, "description", Some(&old.description), Some(&description));
        push_change(&mut changes, "issue_type", Some(&old.issue_type), Some(&issue_type));
        push_change(&mut changes, "parent", old.parent.as_deref(), parent.as_deref());
        push_change(&mut changes, "priority", old.priority.as_deref(), priority.as_deref());
        push_change(&mut changes, "start_date", old.start.as_deref(), start.as_deref());
        push_change(&mut changes, "due_date", old.due.as_deref(), due.as_deref());
        let old_points = old.points.map(crate::text::format_points);
        let new_points = points.map(crate::text::format_points);
        push_change(&mut changes, "story_points", old_points.as_deref(), new_points.as_deref());
        let added = new_labels.difference(&old_labels).cloned().collect::<Vec<_>>();
        let removed = old_labels.difference(&new_labels).cloned().collect::<Vec<_>>();
        if changes.is_empty() && added.is_empty() && removed.is_empty() {
            transaction.commit()?;
            return self.issue(&key, false, false);
        }
        let operation_id = insert_operation(&transaction, &now, actor, "edit", &format!("edit {key}"))?;
        transaction.execute(
            "UPDATE issues SET issue_type = ?2, parent_key = ?3, summary = ?4, description_md = ?5, priority = ?6,
             start_date = ?7, due_date = ?8, story_points = ?9, updated_at = ?10, version = version + 1 WHERE key = ?1",
            params![key, issue_type, parent, summary, description, priority, start, due, points, now],
        )?;
        for (field, old_value, new_value) in &changes {
            insert_event(
                &transaction,
                operation_id,
                &now,
                actor,
                &key,
                EventSpec::new("field_changed")
                    .with_field(field)
                    .with_values(old_value.as_deref(), new_value.as_deref()),
            )?;
        }
        for label in &added {
            transaction.execute("INSERT INTO labels(issue_key, label) VALUES (?1, ?2)", params![key, label])?;
            insert_event(
                &transaction,
                operation_id,
                &now,
                actor,
                &key,
                EventSpec::new("label_added").with_field("labels").with_new(label),
            )?;
        }
        for label in &removed {
            transaction.execute("DELETE FROM labels WHERE issue_key = ?1 AND label = ?2", params![key, label])?;
            insert_event(
                &transaction,
                operation_id,
                &now,
                actor,
                &key,
                EventSpec::new("label_removed").with_field("labels").with_old(label),
            )?;
        }
        for parent_key in [old.parent.as_deref(), parent.as_deref()].into_iter().flatten().collect::<BTreeSet<_>>() {
            insert_event(&transaction, operation_id, &now, actor, parent_key, EventSpec::new("issue_touched"))?;
        }
        transaction.commit()?;
        self.issue(&key, false, false)
    }

    pub fn transitions(&self, key: &str) -> AppResult<TransitionsView> {
        let key = self.resolve_issue_key(key)?;
        let issue = raw_issue(&self.connection, &key)?;
        let constrained: i64 = self.connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM transitions WHERE project_key = ?1)",
            [&issue.project],
            |row| row.get(0),
        )?;
        let mut statement = if constrained == 0 {
            self.connection
                .prepare("SELECT name, category, NULL FROM statuses WHERE project_key = ?1 AND name <> ?2 ORDER BY position, name")?
        } else {
            self.connection.prepare(
                "SELECT s.name, s.category, t.name FROM transitions t
                 JOIN statuses s ON s.project_key = t.project_key AND s.name = t.to_status
                 WHERE t.project_key = ?1 AND (t.from_status = ?2 OR t.from_status IS NULL) AND t.to_status <> ?2
                 ORDER BY s.position, s.name, t.id",
            )?
        };
        let available = statement
            .query_map(params![issue.project, issue.status], |row| {
                Ok(AvailableTransition {
                    status: row.get(0)?,
                    category: row.get(1)?,
                    name: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(TransitionsView {
            schema: "rs-tickets.transitions/v1",
            key,
            current: issue.status,
            available,
        })
    }

    pub fn unfinished_descendants(&self, key: &str) -> AppResult<Vec<(String, String)>> {
        let key = self.resolve_issue_key(key)?;
        unfinished_descendants(&self.connection, &key)
    }

    pub fn transition_issue(&mut self, key: &str, requested_status: &str, if_version: Option<i64>, actor: &str) -> AppResult<IssueView> {
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = resolve_issue_key(&transaction, key)?;
        let plan = plan_transition(&transaction, &key, requested_status, if_version)?;
        if plan.new_status != plan.old.status {
            let summary = format!("transition {} → {}", plan.old.key, plan.new_status);
            let operation_id = insert_operation(&transaction, &now, actor, "transition", &summary)?;
            apply_transition(&transaction, plan, operation_id, &now, actor)?;
        }
        transaction.commit()?;
        self.issue(&key, false, false)
    }

    pub fn transition_issue_with_descendants(
        &mut self,
        key: &str,
        requested_status: &str,
        if_version: Option<i64>,
        actor: &str,
    ) -> AppResult<(IssueView, Vec<String>)> {
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = resolve_issue_key(&transaction, key)?;
        let parent_plan = plan_transition(&transaction, &key, requested_status, if_version)?;
        let descendants = if parent_plan.old.category != "done" && parent_plan.new_category == "done" {
            unfinished_descendants(&transaction, &key)?
        } else {
            Vec::new()
        };
        if parent_plan.new_status == parent_plan.old.status {
            transaction.commit()?;
            return Ok((self.issue(&key, false, false)?, Vec::new()));
        }
        let summary = if descendants.is_empty() {
            format!("transition {} → {}", parent_plan.old.key, parent_plan.new_status)
        } else {
            format!(
                "transition {} → {} (+{} children)",
                parent_plan.old.key,
                parent_plan.new_status,
                descendants.len()
            )
        };
        let operation_id = insert_operation(&transaction, &now, actor, "transition", &summary)?;
        let mut completed_keys = Vec::with_capacity(descendants.len());
        for (descendant_key, _) in descendants {
            let plan = plan_transition(&transaction, &descendant_key, requested_status, None)?;
            if apply_transition(&transaction, plan, operation_id, &now, actor)? {
                completed_keys.push(descendant_key);
            }
        }
        apply_transition(&transaction, parent_plan, operation_id, &now, actor)?;
        transaction.commit()?;
        Ok((self.issue(&key, false, false)?, completed_keys))
    }

    pub fn add_comment(&mut self, key: &str, body: &str, actor: &str) -> AppResult<IssueView> {
        self.add_comment_if_version(key, body, None, actor)
    }

    pub fn add_comment_if_version(&mut self, key: &str, body: &str, if_version: Option<i64>, actor: &str) -> AppResult<IssueView> {
        let key = self.resolve_issue_key(key)?;
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let issue = raw_issue(&transaction, &key)?;
        check_version(&issue, if_version)?;
        let operation_id = insert_operation(&transaction, &now, actor, "comment", &format!("comment {key}"))?;
        transaction.execute(
            "INSERT INTO comments(issue_key, body_md, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
            params![key, body, now],
        )?;
        let id = transaction.last_insert_rowid().to_string();
        insert_event(&transaction, operation_id, &now, actor, &key, EventSpec::new("commented").with_new(&id))?;
        transaction.commit()?;
        self.issue(&key, true, false)
    }

    pub fn change_link(&mut self, key: &str, other: &str, link_type: LinkType, add: bool, actor: &str) -> AppResult<IssueView> {
        let key = self.resolve_issue_key(key)?;
        let other = self.resolve_issue_key(other)?;
        if key == other {
            return Err(AppError::Invalid("an issue cannot link to itself".to_owned()));
        }
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let left = raw_issue(&transaction, &key)?;
        let right = raw_issue(&transaction, &other)?;
        let (source, target) = if link_type == LinkType::Relates && (&left.project, left.seq) > (&right.project, right.seq) {
            (&other, &key)
        } else {
            (&key, &other)
        };
        let existing_created = transaction
            .query_row(
                "SELECT created_at FROM links WHERE link_type = ?1 AND source_key = ?2 AND target_key = ?3",
                params![link_type.database_name(), source, target],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let changed = if add {
            transaction.execute(
                "INSERT OR IGNORE INTO links(link_type, source_key, target_key, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![link_type.database_name(), source, target, now],
            )?
        } else {
            transaction.execute(
                "DELETE FROM links WHERE link_type = ?1 AND source_key = ?2 AND target_key = ?3",
                params![link_type.database_name(), source, target],
            )?
        };
        if changed > 0 {
            let stored = StoredLink {
                link_type: link_type.database_name().to_owned(),
                source_key: source.to_owned(),
                target_key: target.to_owned(),
                created_at: existing_created.unwrap_or_else(|| now.clone()),
            };
            let stored = serde_json::to_string(&stored)?;
            let description = format!("{} {other}", link_type.outward_verb());
            let operation_id = insert_operation(
                &transaction,
                &now,
                actor,
                if add { "link" } else { "unlink" },
                &format!("{} {key} {} {other}", if add { "link" } else { "unlink" }, link_type.outward_verb()),
            )?;
            insert_event(
                &transaction,
                operation_id,
                &now,
                actor,
                &key,
                EventSpec::new(if add { "linked" } else { "unlinked" })
                    .with_field(link_type.database_name())
                    .with_values(if add { None } else { Some(&description) }, if add { Some(&description) } else { None }),
            )?;
            insert_event(
                &transaction,
                operation_id,
                &now,
                actor,
                &key,
                EventSpec::new("link_snapshot")
                    .with_field(link_type.database_name())
                    .with_values(if add { None } else { Some(&stored) }, if add { Some(&stored) } else { None }),
            )?;
            insert_event(
                &transaction,
                operation_id,
                &now,
                actor,
                &other,
                EventSpec::new("link_snapshot")
                    .with_field(link_type.database_name())
                    .with_values(if add { None } else { Some(&stored) }, if add { Some(&stored) } else { None }),
            )?;
        }
        transaction.commit()?;
        self.issue(&key, false, false)
    }

    pub fn resolve_issue_key(&self, key: &str) -> AppResult<String> {
        resolve_issue_key(&self.connection, key)
    }

    pub(crate) fn issue_descriptions(&self) -> AppResult<Vec<(String, String)>> {
        let mut statement = self.connection.prepare("SELECT key, description_md FROM issues ORDER BY key")?;
        Ok(statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?)
    }

    pub(crate) fn issue_key_alias_map(&self) -> AppResult<HashMap<String, String>> {
        let mut statement = self.connection.prepare(
            "SELECT key, key FROM issues
             UNION ALL
             SELECT alias, issue_key FROM issue_key_aliases",
        )?;
        Ok(statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<HashMap<_, _>, _>>()?)
    }
}

pub(crate) fn resolve_issue_key(connection: &Connection, key: &str) -> AppResult<String> {
    connection
        .query_row(
            "SELECT key FROM issues WHERE key = ?1
             UNION ALL
             SELECT issue_key FROM issue_key_aliases WHERE alias = ?1
             LIMIT 1",
            [key],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("issue {key}")))
}

fn raw_issue(connection: &Connection, key: &str) -> AppResult<RawIssue> {
    connection
        .query_row(
            "SELECT i.key, i.project_key, i.seq, i.issue_type, it.hierarchy, i.parent_key, i.summary, i.description_md,
                    i.status, s.category, s.pinned, i.priority, i.start_date, i.due_date, i.story_points,
                    i.created_at, i.updated_at, i.resolved_at, i.archived_at, i.version
             FROM issues i
             JOIN issue_types it ON it.project_key = i.project_key AND it.name = i.issue_type
             JOIN statuses s ON s.project_key = i.project_key AND s.name = i.status
             WHERE i.key = ?1",
            [key],
            |row| {
                Ok(RawIssue {
                    key: row.get(0)?,
                    project: row.get(1)?,
                    seq: row.get(2)?,
                    issue_type: row.get(3)?,
                    hierarchy: row.get(4)?,
                    parent: row.get(5)?,
                    summary: row.get(6)?,
                    description: row.get(7)?,
                    status: row.get(8)?,
                    category: row.get(9)?,
                    pinned: row.get::<_, i64>(10)? != 0,
                    priority: row.get(11)?,
                    start: row.get(12)?,
                    due: row.get(13)?,
                    points: row.get(14)?,
                    created: row.get(15)?,
                    updated: row.get(16)?,
                    resolved: row.get(17)?,
                    archived: row.get(18)?,
                    version: row.get(19)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("issue {key}")))
}

fn unfinished_descendants(connection: &Connection, key: &str) -> AppResult<Vec<(String, String)>> {
    let mut statement = connection.prepare(
        "WITH RECURSIVE descendants(key, status, category) AS (
             SELECT issue.key, issue.status, status.category
             FROM issues issue
             JOIN statuses status ON status.project_key = issue.project_key AND status.name = issue.status
             WHERE issue.parent_key = ?1
             UNION ALL
             SELECT issue.key, issue.status, status.category
             FROM issues issue
             JOIN descendants parent ON issue.parent_key = parent.key
             JOIN statuses status ON status.project_key = issue.project_key AND status.name = issue.status
         )
         SELECT key, status FROM descendants WHERE category <> 'done' ORDER BY key",
    )?;
    statement
        .query_map([key], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppError::from)
}

fn plan_transition(connection: &Connection, key: &str, requested_status: &str, if_version: Option<i64>) -> AppResult<TransitionPlan> {
    let old = raw_issue(connection, key)?;
    check_version(&old, if_version)?;
    let (new_status, new_category) =
        status(connection, &old.project, requested_status)?.ok_or_else(|| AppError::NotFound(format!("status {requested_status}")))?;
    if new_status != old.status {
        let constrained: i64 = connection.query_row("SELECT EXISTS(SELECT 1 FROM transitions WHERE project_key = ?1)", [&old.project], |row| {
            row.get(0)
        })?;
        if constrained != 0 {
            let allowed: i64 = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM transitions WHERE project_key = ?1 AND to_status = ?2 AND (from_status = ?3 OR from_status IS NULL))",
                params![old.project, new_status, old.status],
                |row| row.get(0),
            )?;
            if allowed == 0 {
                return Err(AppError::Workflow(format!(
                    "{} cannot transition from {} to {new_status}",
                    old.key, old.status
                )));
            }
        }
    }
    Ok(TransitionPlan {
        old,
        new_status,
        new_category,
    })
}

fn apply_transition(transaction: &Transaction<'_>, plan: TransitionPlan, operation_id: i64, now: &str, actor: &str) -> AppResult<bool> {
    if plan.new_status == plan.old.status {
        return Ok(false);
    }
    let resolved = match (plan.old.category.as_str(), plan.new_category.as_str()) {
        (old_category, "done") if old_category != "done" => Some(now.to_owned()),
        ("done", new_category) if new_category != "done" => None,
        _ => plan.old.resolved.clone(),
    };
    transaction.execute(
        "UPDATE issues SET status = ?2, resolved_at = ?3, updated_at = ?4, version = version + 1 WHERE key = ?1",
        params![plan.old.key, plan.new_status, resolved, now],
    )?;
    insert_event(
        transaction,
        operation_id,
        now,
        actor,
        &plan.old.key,
        EventSpec::new("transitioned")
            .with_field("status")
            .with_values(Some(&plan.old.status), Some(&plan.new_status)),
    )?;
    if plan.old.resolved.as_deref() != resolved.as_deref() {
        insert_event(
            transaction,
            operation_id,
            now,
            actor,
            &plan.old.key,
            EventSpec::new("field_changed")
                .with_field("resolved_at")
                .with_values(plan.old.resolved.as_deref(), resolved.as_deref()),
        )?;
    }
    Ok(true)
}

fn labels(connection: &Connection, key: &str) -> AppResult<Vec<String>> {
    let mut statement = connection.prepare("SELECT label FROM labels WHERE issue_key = ?1 ORDER BY label")?;
    Ok(statement.query_map([key], |row| row.get(0))?.collect::<Result<Vec<_>, _>>()?)
}

fn comments(connection: &Connection, key: &str) -> AppResult<Vec<CommentView>> {
    let mut statement = connection.prepare("SELECT id, body_md, created_at, updated_at, source FROM comments WHERE issue_key = ?1 ORDER BY id")?;
    Ok(statement
        .query_map([key], |row| {
            Ok(CommentView {
                id: row.get(0)?,
                body: row.get(1)?,
                created: row.get(2)?,
                updated: row.get(3)?,
                source: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn history(connection: &Connection, key: &str) -> AppResult<Vec<HistoryView>> {
    let mut statement = connection.prepare("SELECT at, actor, kind, field, old_value, new_value FROM events WHERE issue_key = ?1 ORDER BY id")?;
    Ok(statement
        .query_map([key], |row| {
            Ok(HistoryView {
                at: row.get(0)?,
                actor: row.get(1)?,
                kind: row.get(2)?,
                field: row.get(3)?,
                old: row.get(4)?,
                new: row.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn check_version(issue: &RawIssue, expected: Option<i64>) -> AppResult<()> {
    if let Some(expected) = expected.filter(|expected| *expected != issue.version) {
        Err(AppError::Conflict {
            key: issue.key.clone(),
            expected,
            actual: issue.version,
        })
    } else {
        Ok(())
    }
}

pub(crate) fn validate_hierarchy(connection: &Connection, project: &str, hierarchy: i64, parent_key: Option<&str>) -> AppResult<()> {
    match (hierarchy, parent_key) {
        (1, Some(_)) => Err(AppError::Hierarchy("hierarchy 1 issues cannot have a parent".to_owned())),
        (1 | 0, None) => Ok(()),
        (-1, None) => Err(AppError::Hierarchy("hierarchy -1 issues require a parent".to_owned())),
        (0 | -1, Some(parent_key)) => {
            let parent = raw_issue(connection, parent_key)?;
            let expected = if hierarchy == 0 { 1 } else { 0 };
            if parent.project == project && parent.hierarchy == expected {
                Ok(())
            } else {
                Err(AppError::Hierarchy(format!(
                    "parent {parent_key} must be a hierarchy {expected} issue in project {project}"
                )))
            }
        }
        _ => Err(AppError::Internal(format!("invalid hierarchy {hierarchy}"))),
    }
}

#[derive(Clone, Copy)]
pub(crate) struct RequiredValues<'a> {
    pub(crate) due: Option<&'a str>,
    pub(crate) start: Option<&'a str>,
    pub(crate) priority: Option<&'a str>,
    pub(crate) points: Option<f64>,
    pub(crate) description: &'a str,
}

impl RequiredValues<'_> {
    fn has_value(self, field: &str) -> bool {
        match field {
            "due_date" => self.due.is_some(),
            "start_date" => self.start.is_some(),
            "priority" => self.priority.is_some(),
            "story_points" => self.points.is_some(),
            "description" => !self.description.is_empty(),
            _ => false,
        }
    }
}

pub(crate) fn validate_required(connection: &Connection, project: &str, issue_type: &str, values: RequiredValues<'_>) -> AppResult<()> {
    validate_required_where(connection, project, issue_type, |field| !values.has_value(field))
}

fn validate_required_edit(
    connection: &Connection,
    project: &str,
    issue_type: &str,
    before: RequiredValues<'_>,
    after: RequiredValues<'_>,
) -> AppResult<()> {
    validate_required_where(connection, project, issue_type, |field| {
        before.has_value(field) && !after.has_value(field)
    })
}

fn validate_required_where(connection: &Connection, project: &str, issue_type: &str, is_missing: impl Fn(&str) -> bool) -> AppResult<()> {
    let mut statement = connection.prepare("SELECT field FROM required_fields WHERE project_key = ?1 AND issue_type = ?2")?;
    let required = statement
        .query_map(params![project, issue_type], |row| row.get::<_, String>(0))?
        .collect::<Result<BTreeSet<_>, _>>()?;
    let missing = REQUIRED_FIELD_ORDER
        .into_iter()
        .filter(|field| required.contains(*field) && is_missing(field))
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(AppError::MissingFields(missing))
    }
}

fn push_change(changes: &mut Vec<(&'static str, Option<String>, Option<String>)>, field: &'static str, old: Option<&str>, new: Option<&str>) {
    if old != new {
        changes.push((field, old.map(str::to_owned), new.map(str::to_owned)));
    }
}

struct EventSpec<'a> {
    kind: &'a str,
    field: Option<&'a str>,
    old: Option<&'a str>,
    new: Option<&'a str>,
}

impl<'a> EventSpec<'a> {
    fn new(kind: &'a str) -> Self {
        Self {
            kind,
            field: None,
            old: None,
            new: None,
        }
    }

    fn with_field(mut self, field: &'a str) -> Self {
        self.field = Some(field);
        self
    }

    fn with_old(mut self, old: &'a str) -> Self {
        self.old = Some(old);
        self
    }

    fn with_new(mut self, new: &'a str) -> Self {
        self.new = Some(new);
        self
    }

    fn with_values(mut self, old: Option<&'a str>, new: Option<&'a str>) -> Self {
        self.old = old;
        self.new = new;
        self
    }
}

fn insert_event(transaction: &Transaction<'_>, operation_id: i64, at: &str, actor: &str, issue_key: &str, event: EventSpec<'_>) -> AppResult<()> {
    transaction.execute(
        "INSERT INTO events(at, actor, issue_key, kind, field, old_value, new_value, operation_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![at, actor, issue_key, event.kind, event.field, event.old, event.new, operation_id],
    )?;
    Ok(())
}
