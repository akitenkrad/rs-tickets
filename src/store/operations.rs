//! User-level write operations and transactional undo.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::clock;
use crate::error::{AppError, AppResult};

use super::Store;
use super::views::StoredViewSnapshot;

const UNDOABLE_KINDS: [&str; 24] = [
    "create",
    "edit",
    "transition",
    "comment",
    "link",
    "unlink",
    "sprint_create",
    "sprint_edit",
    "sprint_start",
    "sprint_complete",
    "sprint_delete",
    "sprint_add",
    "sprint_remove",
    "sprint_move",
    "view_save",
    "view_overwrite",
    "view_rename",
    "view_delete",
    "recur_add",
    "recur_edit",
    "recur_pause",
    "recur_resume",
    "recur_remove",
    "recur_run",
];

#[derive(Clone, Debug, Serialize)]
pub struct OperationView {
    pub id: i64,
    pub at: String,
    pub actor: String,
    pub kind: String,
    pub summary: String,
    pub undone: bool,
    pub undoable: bool,
}

#[derive(Debug, Serialize)]
pub struct OperationList {
    pub schema: &'static str,
    pub operations: Vec<OperationView>,
}

#[derive(Debug, Serialize)]
pub struct UndoView {
    pub schema: &'static str,
    pub operation: OperationView,
    pub affected_issues: usize,
    pub affected_sprints: usize,
    pub undone: bool,
}

#[derive(Debug)]
struct EventRow {
    at: String,
    issue_key: Option<String>,
    sprint_id: Option<i64>,
    kind: String,
    field: Option<String>,
    old: Option<String>,
    new: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct StoredLink {
    pub link_type: String,
    pub source_key: String,
    pub target_key: String,
    pub created_at: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct StoredSprintMembership {
    pub id: i64,
    pub issue_key: String,
    pub added_at: String,
    pub removed_at: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct StoredSprint {
    pub id: i64,
    pub project: String,
    pub name: String,
    pub state: String,
    pub start: Option<String>,
    pub end: Option<String>,
    pub goal: String,
    pub created: String,
    pub completed: Option<String>,
    pub memberships: Vec<StoredSprintMembership>,
}

pub(crate) fn insert_operation(transaction: &Transaction<'_>, at: &str, actor: &str, kind: &str, summary: &str) -> AppResult<i64> {
    transaction.execute(
        "INSERT INTO operations(at, actor, kind, summary) VALUES (?1, ?2, ?3, ?4)",
        params![at, actor, kind, summary],
    )?;
    Ok(transaction.last_insert_rowid())
}

pub(crate) fn is_undoable(kind: &str) -> bool {
    UNDOABLE_KINDS.contains(&kind)
}

impl Store {
    pub fn operations(&self, limit: usize) -> AppResult<OperationList> {
        let limit = i64::try_from(limit).map_err(|_| AppError::Invalid("undo list limit is too large".to_owned()))?;
        let mut statement = self.connection.prepare(
            "SELECT id, at, actor, kind, summary, undone_by IS NOT NULL
             FROM operations ORDER BY id DESC LIMIT ?1",
        )?;
        let operations = statement.query_map([limit], operation_from_row)?.collect::<Result<Vec<_>, _>>()?;
        Ok(OperationList {
            schema: "rs-tickets.operations/v1",
            operations,
        })
    }

    pub fn undo_preview(&self, id: Option<i64>) -> AppResult<UndoView> {
        let operation = select_operation(&self.connection, id)?;
        ensure_undoable(&operation)?;
        let (affected_issues, affected_sprints) = affected_counts(&self.connection, operation.id)?;
        Ok(UndoView {
            schema: "rs-tickets.undo/v1",
            operation,
            affected_issues,
            affected_sprints,
            undone: false,
        })
    }

    pub fn undo(&mut self, id: Option<i64>, actor: &str) -> AppResult<UndoView> {
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let operation = select_operation(&transaction, id)?;
        ensure_undoable(&operation)?;
        check_conflict(&transaction, operation.id)?;
        let events = operation_events(&transaction, operation.id)?;
        let mut issues = BTreeSet::new();
        let mut sprints = BTreeSet::new();
        for event in &events {
            if let Some(key) = &event.issue_key {
                issues.insert(key.clone());
            }
            if let Some(id) = event.sprint_id {
                sprints.insert(id);
            }
        }
        for event in events.iter().rev() {
            invert_event(&transaction, event)?;
        }
        for key in &issues {
            transaction.execute(
                "UPDATE issues SET updated_at = ?2, version = version + 1 WHERE key = ?1",
                params![key, now],
            )?;
        }
        let undo_id = insert_undo_operation(&transaction, &now, actor, &operation)?;
        transaction.execute(
            "UPDATE operations SET undone_by = ?2 WHERE id = ?1 AND undone_by IS NULL",
            params![operation.id, undo_id],
        )?;
        transaction.commit()?;
        Ok(UndoView {
            schema: "rs-tickets.undo/v1",
            operation: OperationView { undone: true, ..operation },
            affected_issues: issues.len(),
            affected_sprints: sprints.len(),
            undone: true,
        })
    }
}

fn operation_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OperationView> {
    let kind = row.get::<_, String>(3)?;
    Ok(OperationView {
        id: row.get(0)?,
        at: row.get(1)?,
        actor: row.get(2)?,
        undoable: is_undoable(&kind),
        kind,
        summary: row.get(4)?,
        undone: row.get(5)?,
    })
}

fn select_operation(connection: &Connection, id: Option<i64>) -> AppResult<OperationView> {
    let operation = if let Some(id) = id {
        connection
            .query_row(
                "SELECT id, at, actor, kind, summary, undone_by IS NOT NULL FROM operations WHERE id = ?1",
                [id],
                operation_from_row,
            )
            .optional()?
    } else {
        let placeholders = std::iter::repeat_n("?", UNDOABLE_KINDS.len()).collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id, at, actor, kind, summary, undone_by IS NOT NULL FROM operations
             WHERE undone_by IS NULL AND kind IN ({placeholders}) ORDER BY id DESC LIMIT 1"
        );
        connection
            .query_row(&sql, rusqlite::params_from_iter(UNDOABLE_KINDS), operation_from_row)
            .optional()?
    };
    operation.ok_or_else(|| AppError::NotFound("undoable operation".to_owned()))
}

fn ensure_undoable(operation: &OperationView) -> AppResult<()> {
    if operation.undone {
        Err(AppError::Invalid(format!("operation {} has already been undone", operation.id)))
    } else if !operation.undoable {
        Err(AppError::Invalid(format!(
            "operation {} of kind {} is not undoable",
            operation.id, operation.kind
        )))
    } else {
        Ok(())
    }
}

fn affected_counts(connection: &Connection, operation_id: i64) -> AppResult<(usize, usize)> {
    let issues: i64 = connection.query_row(
        "SELECT COUNT(DISTINCT issue_key) FROM events WHERE operation_id = ?1 AND issue_key IS NOT NULL",
        [operation_id],
        |row| row.get(0),
    )?;
    let sprints: i64 = connection.query_row(
        "SELECT COUNT(DISTINCT sprint_id) FROM events WHERE operation_id = ?1 AND sprint_id IS NOT NULL",
        [operation_id],
        |row| row.get(0),
    )?;
    Ok((
        usize::try_from(issues).map_err(|_| AppError::Internal("negative affected issue count".to_owned()))?,
        usize::try_from(sprints).map_err(|_| AppError::Internal("negative affected sprint count".to_owned()))?,
    ))
}

fn check_conflict(connection: &Connection, operation_id: i64) -> AppResult<()> {
    let blocker = connection
        .query_row(
            "SELECT later.id, later.summary
             FROM operations later
             JOIN events later_event ON later_event.operation_id = later.id
             WHERE later.id > ?1 AND later.undone_by IS NULL AND later.kind <> 'undo'
               AND EXISTS (
                 SELECT 1 FROM events target
                 WHERE target.operation_id = ?1
                   AND ((target.issue_key IS NOT NULL AND target.issue_key = later_event.issue_key)
                     OR (target.sprint_id IS NOT NULL AND target.sprint_id = later_event.sprint_id)
                     OR (target.kind = 'view_snapshot' AND later_event.kind = 'view_snapshot' AND target.field = later_event.field)
                     OR (target.kind = 'recur_rule_snapshot' AND later_event.kind = 'recur_rule_snapshot' AND target.field = later_event.field))
               )
             ORDER BY later.id LIMIT 1",
            [operation_id],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((blocking_id, summary)) = blocker {
        Err(AppError::UndoConflict { blocking_id, summary })
    } else {
        Ok(())
    }
}

fn operation_events(connection: &Connection, operation_id: i64) -> AppResult<Vec<EventRow>> {
    let mut statement = connection.prepare(
        "SELECT at, issue_key, sprint_id, kind, field, old_value, new_value
         FROM events WHERE operation_id = ?1 ORDER BY id",
    )?;
    Ok(statement
        .query_map([operation_id], |row| {
            Ok(EventRow {
                at: row.get(0)?,
                issue_key: row.get(1)?,
                sprint_id: row.get(2)?,
                kind: row.get(3)?,
                field: row.get(4)?,
                old: row.get(5)?,
                new: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn insert_undo_operation(transaction: &Transaction<'_>, at: &str, actor: &str, target: &OperationView) -> AppResult<i64> {
    transaction.execute(
        "INSERT INTO operations(at, actor, kind, summary, undoes) VALUES (?1, ?2, 'undo', ?3, ?4)",
        params![at, actor, format!("undo {}: {}", target.id, target.summary), target.id],
    )?;
    Ok(transaction.last_insert_rowid())
}

fn invert_event(transaction: &Transaction<'_>, event: &EventRow) -> AppResult<()> {
    match event.kind.as_str() {
        "created" => delete_created_issue(transaction, required_issue(event)?),
        "issue_touched" => Ok(()),
        "field_changed" => restore_issue_field(transaction, required_issue(event)?, required_field(event)?, event.old.as_deref()),
        "label_added" => {
            transaction.execute(
                "DELETE FROM labels WHERE issue_key = ?1 AND label = ?2",
                params![required_issue(event)?, required_new(event)?],
            )?;
            Ok(())
        }
        "label_removed" => {
            transaction.execute(
                "INSERT OR IGNORE INTO labels(issue_key, label) VALUES (?1, ?2)",
                params![required_issue(event)?, required_old(event)?],
            )?;
            Ok(())
        }
        "transitioned" => restore_issue_field(transaction, required_issue(event)?, "status", event.old.as_deref()),
        "commented" => {
            let id = required_new(event)?
                .parse::<i64>()
                .map_err(|_| AppError::Internal("invalid comment event id".to_owned()))?;
            transaction.execute(
                "DELETE FROM comments WHERE id = ?1 AND issue_key = ?2",
                params![id, required_issue(event)?],
            )?;
            Ok(())
        }
        "linked" | "unlinked" => Ok(()),
        "link_snapshot" => restore_link(transaction, event.old.as_deref().or(event.new.as_deref()), event.old.is_some()),
        "sprint_created" => {
            let id = required_sprint(event)?;
            transaction.execute("DELETE FROM sprint_issues WHERE sprint_id = ?1", [id])?;
            transaction.execute("DELETE FROM sprints WHERE id = ?1", [id])?;
            Ok(())
        }
        "sprint_changed" => restore_sprint_field(transaction, required_sprint(event)?, required_field(event)?, event.old.as_deref()),
        "sprint_started" => {
            transaction.execute(
                "UPDATE sprints SET state = ?2 WHERE id = ?1",
                params![required_sprint(event)?, required_old(event)?],
            )?;
            Ok(())
        }
        "sprint_completed" => {
            transaction.execute(
                "UPDATE sprints SET state = ?2, completed_at = NULL WHERE id = ?1",
                params![required_sprint(event)?, required_old(event)?],
            )?;
            Ok(())
        }
        "sprint_moved" => restore_sprint_membership(transaction, event),
        "sprint_deleted" => Ok(()),
        "sprint_snapshot" => restore_deleted_sprint(transaction, required_old(event)?),
        "sprint_touched" => Ok(()),
        "view_snapshot" => restore_view_snapshot(transaction, event),
        "recur_rule_snapshot" => {
            let id = required_field(event)?
                .parse::<i64>()
                .map_err(|_| AppError::Internal("recurrence snapshot event has an invalid id".to_owned()))?;
            super::recur::restore_rule_snapshot(transaction, event.old.as_deref(), id)
        }
        "recur_occurrence_created" => {
            let rule_id = required_field(event)?
                .parse::<i64>()
                .map_err(|_| AppError::Internal("recurrence occurrence event has an invalid rule id".to_owned()))?;
            transaction.execute(
                "DELETE FROM recur_occurrences WHERE rule_id=?1 AND occurrence_date=?2",
                params![rule_id, required_new(event)?],
            )?;
            Ok(())
        }
        other => Err(AppError::Invalid(format!("event kind {other} cannot be undone"))),
    }
}

fn restore_view_snapshot(transaction: &Transaction<'_>, event: &EventRow) -> AppResult<()> {
    let id = required_field(event)?
        .parse::<i64>()
        .map_err(|_| AppError::Internal("view snapshot event has an invalid id".to_owned()))?;
    if let Some(value) = event.old.as_deref() {
        let view: StoredViewSnapshot = serde_json::from_str(value)?;
        transaction.execute(
            "INSERT INTO views(id, project_key, name, definition, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET project_key = excluded.project_key, name = excluded.name,
               definition = excluded.definition, created_at = excluded.created_at, updated_at = excluded.updated_at",
            params![view.id, view.project, view.name, view.definition, view.created, view.updated],
        )?;
    } else {
        transaction.execute("DELETE FROM views WHERE id = ?1", [id])?;
    }
    Ok(())
}

fn delete_created_issue(transaction: &Transaction<'_>, key: &str) -> AppResult<()> {
    transaction.execute("DELETE FROM labels WHERE issue_key = ?1", [key])?;
    transaction.execute("DELETE FROM comments WHERE issue_key = ?1", [key])?;
    transaction.execute("DELETE FROM links WHERE source_key = ?1 OR target_key = ?1", [key])?;
    transaction.execute("DELETE FROM sprint_issues WHERE issue_key = ?1", [key])?;
    transaction.execute("DELETE FROM issue_key_aliases WHERE issue_key = ?1", [key])?;
    transaction.execute("DELETE FROM issues WHERE key = ?1", [key])?;
    Ok(())
}

fn restore_issue_field(transaction: &Transaction<'_>, key: &str, field: &str, value: Option<&str>) -> AppResult<()> {
    let column = match field {
        "summary" => "summary",
        "description" => "description_md",
        "issue_type" => "issue_type",
        "parent" => "parent_key",
        "priority" => "priority",
        "start_date" => "start_date",
        "due_date" => "due_date",
        "story_points" => "story_points",
        "status" => "status",
        "resolved_at" => "resolved_at",
        other => return Err(AppError::Invalid(format!("issue field {other} cannot be undone"))),
    };
    transaction.execute(&format!("UPDATE issues SET {column} = ?2 WHERE key = ?1"), params![key, value])?;
    Ok(())
}

fn restore_link(transaction: &Transaction<'_>, value: Option<&str>, insert: bool) -> AppResult<()> {
    let stored: StoredLink = serde_json::from_str(value.ok_or_else(|| AppError::Internal("link event has no stored row".to_owned()))?)?;
    if insert {
        transaction.execute(
            "INSERT OR IGNORE INTO links(link_type, source_key, target_key, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![stored.link_type, stored.source_key, stored.target_key, stored.created_at],
        )?;
    } else {
        transaction.execute(
            "DELETE FROM links WHERE link_type = ?1 AND source_key = ?2 AND target_key = ?3",
            params![stored.link_type, stored.source_key, stored.target_key],
        )?;
    }
    Ok(())
}

fn restore_sprint_field(transaction: &Transaction<'_>, id: i64, field: &str, value: Option<&str>) -> AppResult<()> {
    let column = match field {
        "name" => "name",
        "start" => "start_date",
        "end" => "end_date",
        "goal" => "goal",
        other => return Err(AppError::Invalid(format!("sprint field {other} cannot be undone"))),
    };
    transaction.execute(&format!("UPDATE sprints SET {column} = ?2 WHERE id = ?1"), params![id, value])?;
    Ok(())
}

fn restore_sprint_membership(transaction: &Transaction<'_>, event: &EventRow) -> AppResult<()> {
    let key = required_issue(event)?;
    let old = required_old(event)?;
    let new = required_new(event)?;
    if new != "backlog" {
        let new_id = parse_sprint_id(new)?;
        transaction.execute(
            "DELETE FROM sprint_issues WHERE sprint_id = ?1 AND issue_key = ?2 AND added_at = ?3",
            params![new_id, key, event.at],
        )?;
    }
    if old != "backlog" {
        let old_id = parse_sprint_id(old)?;
        transaction.execute(
            "UPDATE sprint_issues SET removed_at = NULL
             WHERE id = (SELECT id FROM sprint_issues WHERE sprint_id = ?1 AND issue_key = ?2 AND removed_at = ?3 ORDER BY id DESC LIMIT 1)
               AND NOT EXISTS (
                 SELECT 1 FROM sprint_issues open
                 WHERE open.sprint_id = ?1 AND open.issue_key = ?2 AND open.removed_at IS NULL
               )",
            params![old_id, key, event.at],
        )?;
    }
    Ok(())
}

fn restore_deleted_sprint(transaction: &Transaction<'_>, value: &str) -> AppResult<()> {
    let sprint: StoredSprint = serde_json::from_str(value)?;
    transaction.execute(
        "INSERT INTO sprints(id, project_key, name, state, start_date, end_date, goal, created_at, completed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            sprint.id,
            sprint.project,
            sprint.name,
            sprint.state,
            sprint.start,
            sprint.end,
            sprint.goal,
            sprint.created,
            sprint.completed,
        ],
    )?;
    for membership in sprint.memberships {
        transaction.execute(
            "INSERT INTO sprint_issues(id, sprint_id, issue_key, added_at, removed_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![membership.id, sprint.id, membership.issue_key, membership.added_at, membership.removed_at],
        )?;
    }
    Ok(())
}

fn required_issue(event: &EventRow) -> AppResult<&str> {
    event
        .issue_key
        .as_deref()
        .ok_or_else(|| AppError::Internal(format!("{} event has no issue", event.kind)))
}

fn required_sprint(event: &EventRow) -> AppResult<i64> {
    event
        .sprint_id
        .ok_or_else(|| AppError::Internal(format!("{} event has no sprint", event.kind)))
}

fn required_field(event: &EventRow) -> AppResult<&str> {
    event
        .field
        .as_deref()
        .ok_or_else(|| AppError::Internal(format!("{} event has no field", event.kind)))
}

fn required_old(event: &EventRow) -> AppResult<&str> {
    event
        .old
        .as_deref()
        .ok_or_else(|| AppError::Internal(format!("{} event has no old value", event.kind)))
}

fn required_new(event: &EventRow) -> AppResult<&str> {
    event
        .new
        .as_deref()
        .ok_or_else(|| AppError::Internal(format!("{} event has no new value", event.kind)))
}

fn parse_sprint_id(value: &str) -> AppResult<i64> {
    value.parse().map_err(|_| AppError::Internal(format!("invalid stored sprint id {value}")))
}
