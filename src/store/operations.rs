//! User-level write operations and transactional undo.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::sync::{EntityUid, OpId, Operation};

use super::Store;
use super::oplog::OpGroup;
use super::recur::StoredRuleSnapshot;
use super::views::StoredViewSnapshot;

const UNDOABLE_KINDS: [&str; 25] = [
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
    "priority_config",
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
    /// Whether the command was written through the operation log (schema v6). Commands from before
    /// the migration have no group and are not undoable (07 §4 H8・M5).
    #[serde(skip)]
    pub logged: bool,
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
    issue_key: Option<String>,
    sprint_id: Option<i64>,
    kind: String,
    field: Option<String>,
    old: Option<String>,
    new: Option<String>,
    op_id: Option<String>,
}

#[derive(Debug)]
enum InverseAction {
    Operation(EntityUid, Operation),
    RecreateSprint(RecreatedSprint),
}

#[derive(Debug)]
struct RecreatedSprint {
    project: String,
    seq: u64,
    fields: BTreeMap<String, Value>,
    members: Vec<EntityUid>,
}

#[derive(Debug, Default)]
struct InversePlan {
    actions: Vec<InverseAction>,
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
    #[serde(default)]
    pub seq: Option<i64>,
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
            "SELECT id, at, actor, kind, summary, undone_by IS NOT NULL, group_id IS NOT NULL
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
        let now_value = clock::now()?;
        let now = clock::format_timestamp(now_value);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let operation = select_operation(&transaction, id)?;
        ensure_undoable(&operation)?;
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
        let plan = build_inverse_plan(&transaction, &operation, &events, &now)?;
        check_conflict(&transaction, operation.id)?;
        check_unique(&transaction, &plan)?;
        let mut group = OpGroup::new(&transaction, actor, now_value)?;
        for action in plan.actions {
            match action {
                InverseAction::Operation(target, action) => {
                    group.push(target, action);
                }
                InverseAction::RecreateSprint(sprint) => push_recreated_sprint(&mut group, sprint),
            }
        }
        // Only logged commands are undoable (`ensure_undoable`), so the command has a group id.
        let undone_group: Option<String> = transaction.query_row("SELECT group_id FROM operations WHERE id=?1", [operation.id], |row| row.get(0))?;
        let undoes = undone_group
            .ok_or_else(|| AppError::Internal(format!("operation {} has no group id", operation.id)))?
            .parse::<OpId>()
            .map_err(|error| AppError::Internal(format!("invalid operation group id: {error}")))?;
        let operations = group.finish_undo(format!("undo {}: {}", operation.id, operation.summary), Some(undoes));
        if operations.is_empty() {
            return Err(AppError::Invalid(format!("operation {} has no reversible operations", operation.id)));
        }
        super::oplog::apply_and_log(&transaction, self.sink.as_mut(), &operations)?;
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
    let logged = row.get::<_, bool>(6)?;
    Ok(OperationView {
        id: row.get(0)?,
        at: row.get(1)?,
        actor: row.get(2)?,
        undoable: logged && is_undoable(&kind),
        kind,
        summary: row.get(4)?,
        undone: row.get(5)?,
        logged,
    })
}

fn select_operation(connection: &Connection, id: Option<i64>) -> AppResult<OperationView> {
    let operation = if let Some(id) = id {
        connection
            .query_row(
                "SELECT id, at, actor, kind, summary, undone_by IS NOT NULL, group_id IS NOT NULL FROM operations WHERE id = ?1",
                [id],
                operation_from_row,
            )
            .optional()?
    } else {
        let placeholders = std::iter::repeat_n("?", UNDOABLE_KINDS.len()).collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id, at, actor, kind, summary, undone_by IS NOT NULL, group_id IS NOT NULL FROM operations
             WHERE undone_by IS NULL AND group_id IS NOT NULL AND kind IN ({placeholders}) ORDER BY id DESC LIMIT 1"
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
    } else if !operation.logged && is_undoable(&operation.kind) {
        Err(AppError::Invalid(format!(
            "operation {} ({}) was made before the operation log (schema v6 migration) and cannot be undone",
            operation.id, operation.summary
        )))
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
            "WITH target_clock AS (
               SELECT MAX(a.hlc) AS hlc
               FROM events e JOIN applied_ops a ON a.op_id=e.op_id
               WHERE e.operation_id=?1
             ), candidate_clock AS (
               SELECT later.id,later.summary,MAX(a.hlc) AS hlc
               FROM operations later
               JOIN events later_event ON later_event.operation_id=later.id
               JOIN applied_ops a ON a.op_id=later_event.op_id
               WHERE later.id<>?1 AND later.undone_by IS NULL AND later.kind<>'undo'
                 AND EXISTS (
                   SELECT 1 FROM events target
                   WHERE target.operation_id=?1
                     AND ((target.issue_key IS NOT NULL AND target.issue_key=later_event.issue_key)
                       OR (target.sprint_id IS NOT NULL AND target.sprint_id=later_event.sprint_id)
                       OR (target.kind='view_snapshot' AND later_event.kind='view_snapshot' AND target.field=later_event.field)
                       OR (target.kind='recur_rule_snapshot' AND later_event.kind='recur_rule_snapshot' AND target.field=later_event.field)
                       OR (target.kind='project_priorities_changed' AND later_event.kind='project_priorities_changed' AND target.field=later_event.field))
                 )
               GROUP BY later.id,later.summary
             )
             SELECT candidate_clock.id,candidate_clock.summary
             FROM candidate_clock,target_clock
             WHERE candidate_clock.hlc>target_clock.hlc
             ORDER BY candidate_clock.hlc,candidate_clock.id
             LIMIT 1",
            [operation_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((blocking_id, summary)) = blocker {
        Err(AppError::UndoConflict { blocking_id, summary })
    } else {
        Ok(())
    }
}

/// Refuses an undo that would break what the unique constraints of schema v5 used to guarantee
/// (07 §4 M4): one active sprint per project, and one view and one recurrence rule per name in a
/// project. The constraints themselves were removed because two replicas can break them.
fn check_unique(connection: &Connection, plan: &InversePlan) -> AppResult<()> {
    for action in &plan.actions {
        match action {
            InverseAction::Operation(target, Operation::SprintSet { fields }) if fields.get("state").and_then(Value::as_str) == Some("active") => {
                let project: Option<String> = connection
                    .query_row("SELECT project_key FROM sprints WHERE uid=?1", [target.to_string()], |row| row.get(0))
                    .optional()?;
                if let Some(project) = project {
                    ensure_no_active_sprint(connection, &project, Some(*target))?;
                }
            }
            InverseAction::RecreateSprint(sprint) if sprint.fields.get("state").and_then(Value::as_str) == Some("active") => {
                if let Some(project) = project_key_of(connection, &sprint.project)? {
                    ensure_no_active_sprint(connection, &project, None)?;
                }
            }
            InverseAction::Operation(target, Operation::ViewPut { definition }) => {
                ensure_free_name(connection, "views", "view", *target, definition)?;
            }
            InverseAction::Operation(target, Operation::RecurPut { definition }) => {
                ensure_free_name(connection, "recur_rules", "recurrence rule", *target, definition)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn project_key_of(connection: &Connection, uid: &str) -> AppResult<Option<String>> {
    Ok(connection
        .query_row("SELECT key FROM projects WHERE uid=?1", [uid], |row| row.get(0))
        .optional()?)
}

fn ensure_no_active_sprint(connection: &Connection, project: &str, except: Option<EntityUid>) -> AppResult<()> {
    let active: Option<i64> = connection
        .query_row(
            "SELECT seq FROM sprints WHERE project_key=?1 AND state='active' AND uid IS NOT ?2 ORDER BY seq LIMIT 1",
            params![project, except.map(|uid| uid.to_string())],
            |row| row.get(0),
        )
        .optional()?;
    match active {
        Some(active) => Err(AppError::Workflow(format!(
            "project {project} already has active sprint {active}; complete it before undoing"
        ))),
        None => Ok(()),
    }
}

fn ensure_free_name(connection: &Connection, table: &str, noun: &str, target: EntityUid, definition: &Value) -> AppResult<()> {
    let (Some(project), Some(name)) = (
        definition.get("project").and_then(Value::as_str),
        definition.get("name").and_then(Value::as_str),
    ) else {
        return Ok(());
    };
    let Some(project) = project_key_of(connection, project)? else {
        return Ok(());
    };
    let taken = connection
        .query_row(
            &format!("SELECT 1 FROM {table} WHERE project_key=?1 AND name=?2 AND uid IS NOT ?3 LIMIT 1"),
            params![project, name, target.to_string()],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if taken {
        Err(AppError::Invalid(format!(
            "{noun} {name} already exists in project {project}; rename or delete it before undoing"
        )))
    } else {
        Ok(())
    }
}

fn operation_events(connection: &Connection, operation_id: i64) -> AppResult<Vec<EventRow>> {
    let mut statement = connection.prepare(
        "SELECT issue_key, sprint_id, kind, field, old_value, new_value, op_id
         FROM events WHERE operation_id = ?1 ORDER BY id",
    )?;
    Ok(statement
        .query_map([operation_id], |row| {
            Ok(EventRow {
                issue_key: row.get(0)?,
                sprint_id: row.get(1)?,
                kind: row.get(2)?,
                field: row.get(3)?,
                old: row.get(4)?,
                new: row.get(5)?,
                op_id: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn build_inverse_plan(transaction: &Transaction<'_>, operation: &OperationView, events: &[EventRow], now: &str) -> AppResult<InversePlan> {
    let mut plan = InversePlan::default();
    let mut issue_fields = BTreeMap::<EntityUid, BTreeMap<String, Value>>::new();
    let mut sprint_fields = BTreeMap::<EntityUid, BTreeMap<String, Value>>::new();
    let mut links = BTreeSet::new();
    let mut memberships = BTreeSet::new();
    for event in events.iter().rev() {
        match event.kind.as_str() {
            "created" => {
                let target = issue_uid(transaction, required_issue(event)?)?;
                issue_fields
                    .entry(target)
                    .or_default()
                    .insert("archived_at".to_owned(), Value::String(now.to_owned()));
            }
            "field_changed" | "transitioned" => {
                let target = issue_uid(transaction, required_issue(event)?)?;
                let field = if event.kind == "transitioned" {
                    "status"
                } else {
                    required_field(event)?
                };
                issue_fields
                    .entry(target)
                    .or_default()
                    .insert(field.to_owned(), issue_event_value(transaction, field, event.old.as_deref())?);
            }
            "label_added" => {
                let target = issue_uid(transaction, required_issue(event)?)?;
                plan.actions.push(InverseAction::Operation(
                    target,
                    Operation::LabelRemove {
                        label: required_new(event)?.to_owned(),
                        tags: BTreeSet::from([required_op_id(event)?]),
                    },
                ));
            }
            "label_removed" => {
                let target = issue_uid(transaction, required_issue(event)?)?;
                plan.actions.push(InverseAction::Operation(
                    target,
                    Operation::LabelAdd {
                        label: required_old(event)?.to_owned(),
                    },
                ));
            }
            "commented" => {
                let target = comment_uid(transaction, event)?;
                plan.actions.push(InverseAction::Operation(target, Operation::CommentDelete));
            }
            "linked" | "unlinked" => {}
            "link_snapshot" => {
                let stored: StoredLink = serde_json::from_str(
                    event
                        .old
                        .as_deref()
                        .or(event.new.as_deref())
                        .ok_or_else(|| AppError::Internal("link snapshot has no stored row".to_owned()))?,
                )?;
                // The snapshot names the issues by their keys at the time; a project rename since
                // changes them. Identify the link by the uids its tags carry (M7).
                let (source, target) = link_ends(transaction, event, &stored)?;
                if !links.insert((source, stored.link_type.clone(), target)) {
                    continue;
                }
                let action = if event.old.is_some() {
                    // A new tag: the link keeps the external id of its earliest add.
                    Operation::LinkAdd {
                        link_type: stored.link_type,
                        link: target,
                        external_id: None,
                    }
                } else {
                    Operation::LinkRemove {
                        link_type: stored.link_type,
                        link: target,
                        tags: BTreeSet::from([required_op_id(event)?]),
                    }
                };
                plan.actions.push(InverseAction::Operation(source, action));
            }
            "sprint_created" => {
                let target = sprint_uid(transaction, required_sprint(event)?)?;
                plan.actions.push(InverseAction::Operation(target, Operation::SprintDelete));
            }
            "sprint_changed" => {
                let target = sprint_uid(transaction, required_sprint(event)?)?;
                let field = match required_field(event)? {
                    "start" => "start_date",
                    "end" => "end_date",
                    field => field,
                };
                sprint_fields
                    .entry(target)
                    .or_default()
                    .insert(field.to_owned(), optional_string_value(event.old.as_deref()));
            }
            "sprint_started" | "sprint_completed" => {
                let target = sprint_uid(transaction, required_sprint(event)?)?;
                let fields = sprint_fields.entry(target).or_default();
                fields.insert("state".to_owned(), Value::String(required_old(event)?.to_owned()));
                if event.kind == "sprint_completed" {
                    fields.insert("completed_at".to_owned(), Value::Null);
                }
            }
            "sprint_moved" if operation.kind != "sprint_delete" => {
                append_membership_inverse(transaction, event, &mut plan.actions, &mut memberships)?;
            }
            "sprint_touched" => {
                append_touched_membership_inverse(transaction, event, &mut plan.actions, &mut memberships)?;
            }
            "sprint_snapshot" => {
                plan.actions
                    .push(InverseAction::RecreateSprint(recreated_sprint(transaction, required_old(event)?)?));
            }
            "view_snapshot" => {
                let target = definition_target(transaction, event, "views")?;
                let action = match event.old.as_deref() {
                    Some(value) => {
                        let snapshot: StoredViewSnapshot = serde_json::from_str(value)?;
                        Operation::ViewPut {
                            definition: view_put_definition(transaction, &snapshot)?,
                        }
                    }
                    None => Operation::ViewDelete,
                };
                plan.actions.push(InverseAction::Operation(target, action));
            }
            "recur_rule_snapshot" => {
                let target = definition_target(transaction, event, "recur_rules")?;
                let action = match event.old.as_deref() {
                    Some(value) => Operation::RecurPut {
                        definition: recur_definition(transaction, &serde_json::from_str(value)?)?,
                    },
                    None => Operation::RecurDelete,
                };
                plan.actions.push(InverseAction::Operation(target, action));
            }
            "project_priorities_changed" => {
                let target = parse_entity_uid(required_field(event)?, "project")?;
                let old = event
                    .old
                    .as_deref()
                    .map(serde_json::from_str::<Value>)
                    .transpose()?
                    .unwrap_or_else(|| Value::Array(Vec::new()));
                plan.actions.push(InverseAction::Operation(
                    target,
                    Operation::ProjectSet {
                        fields: BTreeMap::from([("priorities".to_owned(), old)]),
                    },
                ));
            }
            "issue_touched" | "sprint_deleted" | "sprint_moved" | "recur_occurrence_created" => {}
            other => return Err(AppError::Invalid(format!("event kind {other} cannot be undone"))),
        }
    }
    plan.actions.extend(
        issue_fields
            .into_iter()
            .map(|(target, fields)| InverseAction::Operation(target, Operation::IssueSet { fields })),
    );
    plan.actions.extend(
        sprint_fields
            .into_iter()
            .map(|(target, fields)| InverseAction::Operation(target, Operation::SprintSet { fields })),
    );
    Ok(plan)
}

fn issue_uid(connection: &Connection, key: &str) -> AppResult<EntityUid> {
    let value: String = connection.query_row("SELECT uid FROM issues WHERE key=?1", [key], |row| row.get(0))?;
    parse_entity_uid(&value, "issue")
}

/// The uid of the issue a snapshot names by `key`, which may be its key before a project rename
/// (M7): the current key, else an issue key alias. A project alias stays reserved, so an old key
/// never names a different issue.
fn snapshot_issue_uid(connection: &Connection, key: &str) -> AppResult<EntityUid> {
    let value: Option<String> = connection
        .query_row(
            "SELECT uid FROM issues WHERE key=?1
             UNION ALL
             SELECT i.uid FROM issue_key_aliases a JOIN issues i ON i.key=a.issue_key WHERE a.alias=?1
             LIMIT 1",
            [key],
            |row| row.get(0),
        )
        .optional()?;
    let value = value.ok_or_else(|| AppError::NotFound(format!("issue {key}")))?;
    parse_entity_uid(&value, "issue")
}

/// The uid of the project a snapshot names by `key`, which may be its key before a rename (M7).
fn snapshot_project_uid(connection: &Connection, key: &str) -> AppResult<String> {
    connection
        .query_row(
            "SELECT uid FROM projects WHERE key=?1
             UNION ALL
             SELECT p.uid FROM project_aliases a JOIN projects p ON p.key=a.project_key WHERE a.alias=?1
             LIMIT 1",
            [key],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("project {key}")))
}

/// The source and target of the link a `link_snapshot` event recorded: from the tag its operation
/// added, or the tags it removed, else from the keys of the snapshot.
fn link_ends(connection: &Connection, event: &EventRow, stored: &StoredLink) -> AppResult<(EntityUid, EntityUid)> {
    let op_id = required_op_id(event)?;
    let ends: Option<(String, String)> = if event.new.is_some() {
        connection
            .query_row("SELECT source_uid,target_uid FROM link_tags WHERE tag=?1", [op_id.to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?
    } else {
        let hlc = operation_hlc(connection, event)?;
        let rows = connection
            .prepare("SELECT DISTINCT source_uid,link_type,target_uid FROM link_tags WHERE removed=?1")?
            .query_map([hlc], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut ends = rows
            .into_iter()
            .filter(|(_, link_type, _)| crate::sync::database_link_type(link_type) == crate::sync::database_link_type(&stored.link_type))
            .map(|(source, _, target)| (source, target))
            .collect::<BTreeSet<_>>();
        if ends.len() == 1 { ends.pop_first() } else { None }
    };
    match ends {
        Some((source, target)) => Ok((parse_entity_uid(&source, "issue")?, parse_entity_uid(&target, "issue")?)),
        None => Ok((
            snapshot_issue_uid(connection, &stored.source_key)?,
            snapshot_issue_uid(connection, &stored.target_key)?,
        )),
    }
}

fn sprint_uid(connection: &Connection, id: i64) -> AppResult<EntityUid> {
    let value: String = connection.query_row("SELECT uid FROM sprints WHERE id=?1", [id], |row| row.get(0))?;
    parse_entity_uid(&value, "sprint")
}

fn parse_entity_uid(value: &str, kind: &str) -> AppResult<EntityUid> {
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid {kind} uid {value}: {error}")))
}

fn comment_uid(connection: &Connection, event: &EventRow) -> AppResult<EntityUid> {
    let id = required_new(event)?
        .parse::<i64>()
        .map_err(|_| AppError::Internal("invalid comment event id".to_owned()))?;
    if let Some(uid) = connection
        .query_row("SELECT uid FROM comments WHERE id=?1", [id], |row| row.get::<_, String>(0))
        .optional()?
    {
        return parse_entity_uid(&uid, "comment");
    }
    entity_at_clock(connection, "$create", &operation_hlc(connection, event)?)
}

fn append_membership_inverse(
    connection: &Connection,
    event: &EventRow,
    actions: &mut Vec<InverseAction>,
    seen: &mut BTreeSet<(EntityUid, EntityUid)>,
) -> AppResult<()> {
    let op_id = required_op_id(event)?;
    let added = connection
        .query_row(
            "SELECT sprint_uid,issue_uid FROM sprint_member_tags WHERE tag=?1",
            [op_id.to_string()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    if let Some((sprint, issue)) = added {
        let sprint = parse_entity_uid(&sprint, "sprint")?;
        let issue = parse_entity_uid(&issue, "issue")?;
        if seen.insert((sprint, issue)) {
            actions.push(InverseAction::Operation(
                sprint,
                Operation::SprintMemberRemove {
                    issue,
                    tags: BTreeSet::from([op_id]),
                    retract: true,
                },
            ));
        }
        // A carry-over move is recorded on the completed sprint (as in the previous version):
        // undoing it also puts the issue back there.
        if let Some(source) = event.sprint_id {
            let source = sprint_uid(connection, source)?;
            if source != sprint && seen.insert((source, issue)) {
                actions.push(InverseAction::Operation(source, Operation::SprintMemberAdd { issue }));
            }
        }
        return Ok(());
    }
    let hlc = operation_hlc(connection, event)?;
    let rows = connection
        .prepare("SELECT DISTINCT sprint_uid,issue_uid FROM sprint_member_tags WHERE removed=?1 ORDER BY sprint_uid,issue_uid")?
        .query_map([hlc], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (sprint, issue) in rows {
        let sprint = parse_entity_uid(&sprint, "sprint")?;
        let issue = parse_entity_uid(&issue, "issue")?;
        if seen.insert((sprint, issue)) {
            actions.push(InverseAction::Operation(sprint, Operation::SprintMemberAdd { issue }));
        }
    }
    Ok(())
}

fn append_touched_membership_inverse(
    connection: &Connection,
    event: &EventRow,
    actions: &mut Vec<InverseAction>,
    seen: &mut BTreeSet<(EntityUid, EntityUid)>,
) -> AppResult<()> {
    let added_tag = required_op_id(event)?;
    let (issue, added_to) = connection
        .query_row(
            "SELECT issue_uid,sprint_uid FROM sprint_member_tags WHERE tag=?1",
            [added_tag.to_string()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::Internal(format!("sprint member tag {added_tag} is missing")))?;
    let sprint = sprint_uid(connection, required_sprint(event)?)?;
    // The carry-over target is touched once per completion; its moves are undone through the
    // `sprint_moved` events.
    if parse_entity_uid(&added_to, "sprint")? == sprint {
        return Ok(());
    }
    let issue = parse_entity_uid(&issue, "issue")?;
    if seen.insert((sprint, issue)) {
        actions.push(InverseAction::Operation(sprint, Operation::SprintMemberAdd { issue }));
    }
    Ok(())
}

/// The `view.put` definition that restores a `view_snapshot`. The snapshot holds the view
/// definition itself; the log carries it with the project uid and the name.
fn view_put_definition(connection: &Connection, snapshot: &StoredViewSnapshot) -> AppResult<Value> {
    let definition: Value = serde_json::from_str(&snapshot.definition)?;
    if definition.get("project").is_some() && definition.get("definition").is_some() {
        return Ok(definition);
    }
    // The snapshot names the project by its key at the time; it may have been renamed since.
    let project = snapshot_project_uid(connection, &snapshot.project)?;
    Ok(serde_json::json!({"project": project, "name": snapshot.name, "definition": definition}))
}

fn definition_target(connection: &Connection, event: &EventRow, table: &str) -> AppResult<EntityUid> {
    let id = required_field(event)?
        .parse::<i64>()
        .map_err(|_| AppError::Internal(format!("{} snapshot event has an invalid id", event.kind)))?;
    if let Some(uid) = connection
        .query_row(&format!("SELECT uid FROM {table} WHERE id=?1"), [id], |row| row.get::<_, String>(0))
        .optional()?
    {
        return parse_entity_uid(&uid, "definition");
    }
    entity_at_clock(connection, "definition", &operation_hlc(connection, event)?)
}

fn entity_at_clock(connection: &Connection, field: &str, hlc: &str) -> AppResult<EntityUid> {
    let value: String = connection.query_row(
        "SELECT entity_uid FROM field_clock WHERE field=?1 AND hlc=?2 ORDER BY entity_uid LIMIT 1",
        params![field, hlc],
        |row| row.get(0),
    )?;
    parse_entity_uid(&value, "entity")
}

fn operation_hlc(connection: &Connection, event: &EventRow) -> AppResult<String> {
    connection
        .query_row(
            "SELECT hlc FROM applied_ops WHERE op_id=?1",
            [required_op_id(event)?.to_string()],
            |row| row.get(0),
        )
        .map_err(AppError::from)
}

fn recreated_sprint(connection: &Connection, value: &str) -> AppResult<RecreatedSprint> {
    let sprint: StoredSprint = serde_json::from_str(value)?;
    let project = snapshot_project_uid(connection, &sprint.project)?;
    let mut members = Vec::new();
    for membership in sprint.memberships.iter().filter(|membership| membership.removed_at.is_none()) {
        members.push(snapshot_issue_uid(connection, &membership.issue_key)?);
    }
    members.sort_unstable();
    members.dedup();
    Ok(RecreatedSprint {
        project,
        seq: u64::try_from(sprint.seq.unwrap_or(sprint.id)).map_err(|_| AppError::Internal("negative stored sprint sequence".to_owned()))?,
        fields: BTreeMap::from([
            ("name".to_owned(), Value::String(sprint.name)),
            ("state".to_owned(), Value::String(sprint.state)),
            ("start_date".to_owned(), optional_string_value(sprint.start.as_deref())),
            ("end_date".to_owned(), optional_string_value(sprint.end.as_deref())),
            ("goal".to_owned(), Value::String(sprint.goal)),
            ("completed_at".to_owned(), optional_string_value(sprint.completed.as_deref())),
        ]),
        members,
    })
}

fn push_recreated_sprint(group: &mut OpGroup, mut sprint: RecreatedSprint) {
    let target = group.new_entity();
    let name = sprint.fields.remove("name").unwrap_or_else(|| Value::String("Sprint".to_owned()));
    group.push(
        target,
        Operation::SprintCreate {
            project: sprint.project,
            seq: sprint.seq,
            fields: BTreeMap::from([("name".to_owned(), name)]),
            external_id: None,
        },
    );
    group.push(target, Operation::SprintSet { fields: sprint.fields });
    for issue in sprint.members {
        group.push(target, Operation::SprintMemberAdd { issue });
    }
}

fn recur_definition(connection: &Connection, snapshot: &StoredRuleSnapshot) -> AppResult<Value> {
    let rule = &snapshot.rule;
    let project = snapshot_project_uid(connection, &rule.project)?;
    let parent = rule.parent.as_deref().map(|key| snapshot_issue_uid(connection, key)).transpose()?;
    Ok(json!({
        "project": project,
        "name": rule.name,
        "summary_template": rule.summary_template,
        "issue_type": rule.issue_type,
        "parent": parent,
        "priority": rule.priority,
        "labels": rule.labels,
        "description_template": rule.description_template,
        "story_points": rule.story_points,
        "frequency": rule.frequency,
        "interval": rule.interval,
        "weekday": rule.weekday,
        "month_day": rule.month_day,
        "duration_days": rule.duration_days,
        "first_date": rule.first_date,
        "until_date": rule.until_date,
        "horizon_days": rule.horizon_days,
        "paused": rule.paused,
    }))
}

fn issue_event_value(connection: &Connection, field: &str, value: Option<&str>) -> AppResult<Value> {
    let Some(value) = value else { return Ok(Value::Null) };
    match field {
        "parent" => Ok(Value::String(snapshot_issue_uid(connection, value)?.to_string())),
        "story_points" => value
            .parse::<f64>()
            .map(Value::from)
            .map_err(|_| AppError::Internal(format!("invalid stored story points {value}"))),
        _ => Ok(Value::String(value.to_owned())),
    }
}

fn optional_string_value(value: Option<&str>) -> Value {
    value.map_or(Value::Null, |value| Value::String(value.to_owned()))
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

fn required_op_id(event: &EventRow) -> AppResult<OpId> {
    let value = event
        .op_id
        .as_deref()
        .ok_or_else(|| AppError::Internal(format!("{} event has no operation id", event.kind)))?;
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid event operation id {value}: {error}")))
}
