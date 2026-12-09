//! Materialize sync operations into SQLite.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{params, Connection, OptionalExtension as _, Transaction, TransactionBehavior};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::sync::{EntityUid, Hlc, Op, Operation};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ApplyOutcome {
    Applied,
    Pending,
}

pub struct SqliteApplier<'connection> {
    connection: &'connection mut Connection,
}

impl<'connection> SqliteApplier<'connection> {
    pub fn new(connection: &'connection mut Connection) -> Self {
        Self { connection }
    }

    pub fn connection(&self) -> &Connection {
        self.connection
    }

    pub fn apply(&mut self, operation: &Op) -> AppResult<()> {
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch("PRAGMA defer_foreign_keys=ON")?;
        if is_applied(&transaction, operation)? {
            transaction.execute("DELETE FROM pending_ops WHERE op_id=?1", [operation.id.to_string()])?;
            transaction.commit()?;
            return Ok(());
        }
        match apply_one(&transaction, operation)? {
            ApplyOutcome::Applied => {
                record_applied(&transaction, operation)?;
                retry_pending(&transaction)?;
            }
            ApplyOutcome::Pending => {
                transaction.execute(
                    "INSERT INTO pending_ops(op_id,op_json) VALUES (?1,?2)
                     ON CONFLICT(op_id) DO UPDATE SET op_json=excluded.op_json",
                    params![operation.id.to_string(), operation.to_json_line().trim_end()],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }
}

fn retry_pending(transaction: &Transaction<'_>) -> AppResult<()> {
    loop {
        let rows = {
            let mut statement = transaction.prepare("SELECT op_json FROM pending_ops ORDER BY op_id")?;
            statement.query_map([], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?
        };
        let mut progress = false;
        for json in rows {
            let operation = Op::from_json_line(&json).map_err(|error| AppError::Invalid(format!("invalid pending operation: {error}")))?;
            if is_applied(transaction, &operation)? {
                transaction.execute("DELETE FROM pending_ops WHERE op_id=?1", [operation.id.to_string()])?;
                progress = true;
            } else if apply_one(transaction, &operation)? == ApplyOutcome::Applied {
                record_applied(transaction, &operation)?;
                progress = true;
            }
        }
        if !progress {
            return Ok(());
        }
    }
}

fn is_applied(transaction: &Transaction<'_>, operation: &Op) -> AppResult<bool> {
    Ok(transaction
        .query_row("SELECT 1 FROM applied_ops WHERE op_id=?1", [operation.id.to_string()], |_| Ok(()))
        .optional()?
        .is_some())
}

fn record_applied(transaction: &Transaction<'_>, operation: &Op) -> AppResult<()> {
    let at = timestamp(operation.hlc.wall_ms)?;
    transaction.execute(
        "INSERT OR IGNORE INTO operations(at,actor,kind,summary,replica,group_id)
         VALUES (?1,?2,?3,?3,?4,?5)",
        params![
            at,
            operation.actor,
            operation_kind(&operation.action),
            operation.replica.to_string(),
            operation.group.to_string()
        ],
    )?;
    transaction.execute(
        "INSERT INTO applied_ops(op_id,hlc) VALUES (?1,?2)",
        params![operation.id.to_string(), operation.hlc.to_string()],
    )?;
    transaction.execute(
        "INSERT INTO replica_state(replica_id,last_hlc) VALUES (?1,?2)
         ON CONFLICT(replica_id) DO UPDATE SET last_hlc=MAX(last_hlc,excluded.last_hlc)",
        params![operation.replica.to_string(), operation.hlc.to_string()],
    )?;
    transaction.execute("DELETE FROM pending_ops WHERE op_id=?1", [operation.id.to_string()])?;
    Ok(())
}

fn apply_one(transaction: &Transaction<'_>, operation: &Op) -> AppResult<ApplyOutcome> {
    match &operation.action {
        Operation::IssueCreate { project, seq, fields } => apply_issue_create(transaction, operation, project, *seq, fields),
        Operation::IssueSet { fields } => apply_issue_set(transaction, operation, fields),
        Operation::IssueRekey { seq } => apply_issue_rekey(transaction, operation, *seq),
        Operation::LabelAdd { label } => apply_label_add(transaction, operation, label),
        Operation::LabelRemove { label, tags } => apply_label_remove(transaction, operation, label, tags),
        Operation::CommentAdd { issue, body } => apply_comment_add(transaction, operation, *issue, body),
        Operation::CommentEdit { body } => apply_comment_edit(transaction, operation, body),
        Operation::CommentDelete => apply_delete(transaction, operation, "comment", "comments"),
        Operation::LinkAdd { link_type, link } => apply_link_add(transaction, operation, link_type, *link),
        Operation::LinkRemove { link_type, link, tags } => apply_link_remove(transaction, operation, link_type, *link, tags),
        Operation::SprintCreate { project, seq, fields } => apply_sprint_create(transaction, operation, project, *seq, fields),
        Operation::SprintSet { fields } => apply_sprint_set(transaction, operation, fields),
        Operation::SprintDelete => apply_delete(transaction, operation, "sprint", "sprints"),
        Operation::SprintMemberAdd { issue } => apply_sprint_member_add(transaction, operation, *issue),
        Operation::SprintMemberRemove { issue, tags } => apply_sprint_member_remove(transaction, operation, *issue, tags),
        Operation::ViewPut { definition } => apply_view_put(transaction, operation, definition),
        Operation::ViewDelete => apply_definition_delete(transaction, operation, "view", "views"),
        Operation::RecurPut { definition } => apply_recur_put(transaction, operation, definition),
        Operation::RecurDelete => apply_definition_delete(transaction, operation, "recur", "recur_rules"),
        Operation::RecurOccur { date, issue } => apply_recur_occur(transaction, operation, date, *issue),
        Operation::ProjectSet { fields } => apply_project_set(transaction, operation, fields),
    }
}

fn apply_project_set(transaction: &Transaction<'_>, operation: &Op, fields: &BTreeMap<String, Value>) -> AppResult<ApplyOutcome> {
    for (field, value) in fields {
        if set_clock_if_newer(transaction, operation.target, field, operation.hlc)? {
            transaction.execute(
                "INSERT INTO project_values(entity_uid,field,value) VALUES (?1,?2,?3)
                 ON CONFLICT(entity_uid,field) DO UPDATE SET value=excluded.value",
                params![operation.target.to_string(), field, serde_json::to_string(value)?],
            )?;
        }
    }
    materialize_project(transaction, operation.target, operation.hlc.wall_ms)?;
    recompute_issue_keys(transaction)?;
    Ok(ApplyOutcome::Applied)
}

fn materialize_project(transaction: &Transaction<'_>, uid: EntityUid, wall_ms: u64) -> AppResult<()> {
    let key = project_value(transaction, uid, "key")?.and_then(|value| value.as_str().map(str::to_owned));
    let Some(key) = key else { return Ok(()) };
    let name = project_value(transaction, uid, "name")?
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| key.clone());
    let existing: Option<String> = transaction
        .query_row("SELECT key FROM projects WHERE uid=?1", [uid.to_string()], |row| row.get(0))
        .optional()?;
    match existing {
        None => {
            transaction.execute(
                "INSERT INTO projects(key,name,next_seq,created_at,uid) VALUES (?1,?2,1,?3,?4)",
                params![key, name, timestamp(wall_ms)?, uid.to_string()],
            )?;
        }
        Some(old_key) if old_key != key => rename_project_key(transaction, &old_key, &key, &name)?,
        Some(_) => {
            transaction.execute("UPDATE projects SET name=?2 WHERE uid=?1", params![uid.to_string(), name])?;
        }
    }
    transaction.execute(
        "INSERT OR IGNORE INTO issue_types(project_key,name,hierarchy,position) VALUES (?1,'Task',0,0)",
        [&key],
    )?;
    transaction.execute(
        "INSERT OR IGNORE INTO statuses(project_key,name,category,position) VALUES (?1,'Open','new',0)",
        [&key],
    )?;
    materialize_project_configuration(transaction, uid, &key, wall_ms)?;
    Ok(())
}

fn materialize_project_configuration(transaction: &Transaction<'_>, uid: EntityUid, project: &str, wall_ms: u64) -> AppResult<()> {
    if let Some(Value::Array(aliases)) = project_value(transaction, uid, "aliases")? {
        transaction.execute("DELETE FROM project_aliases WHERE project_key=?1", [project])?;
        for alias in aliases.iter().filter_map(Value::as_str) {
            transaction.execute(
                "INSERT INTO project_aliases(alias,project_key,created_at) VALUES (?1,?2,?3)
                 ON CONFLICT(alias) DO UPDATE SET project_key=excluded.project_key",
                params![alias, project, timestamp(wall_ms)?],
            )?;
        }
    }
    if let Some(Value::Array(issue_types)) = project_value(transaction, uid, "issue_types")? {
        for (position, value) in issue_types.iter().enumerate() {
            let Some(name) = value.get("name").and_then(Value::as_str) else {
                continue;
            };
            let hierarchy = value.get("hierarchy").and_then(Value::as_i64).unwrap_or(0);
            let position = value.get("position").and_then(Value::as_i64).unwrap_or(position as i64);
            transaction.execute(
                "INSERT INTO issue_types(project_key,name,hierarchy,position) VALUES (?1,?2,?3,?4)
                 ON CONFLICT(project_key,name) DO UPDATE SET hierarchy=excluded.hierarchy,position=excluded.position",
                params![project, name, hierarchy, position],
            )?;
        }
    }
    if let Some(aliases) = project_value(transaction, uid, "issue_type_aliases")? {
        transaction.execute("DELETE FROM issue_type_aliases WHERE project_key=?1", [project])?;
        match aliases {
            Value::Object(entries) => {
                for (alias, name) in entries {
                    if let Some(name) = name.as_str() {
                        transaction.execute(
                            "INSERT INTO issue_type_aliases(project_key,alias,type_name) VALUES (?1,?2,?3)",
                            params![project, alias, name],
                        )?;
                    }
                }
            }
            Value::Array(entries) => {
                for entry in entries {
                    let alias = entry.get("alias").and_then(Value::as_str);
                    let name = entry.get("type_name").or_else(|| entry.get("name")).and_then(Value::as_str);
                    if let (Some(alias), Some(name)) = (alias, name) {
                        transaction.execute(
                            "INSERT INTO issue_type_aliases(project_key,alias,type_name) VALUES (?1,?2,?3)",
                            params![project, alias, name],
                        )?;
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(Value::Array(statuses)) = project_value(transaction, uid, "statuses")? {
        for (position, value) in statuses.iter().enumerate() {
            let Some(name) = value.get("name").and_then(Value::as_str) else {
                continue;
            };
            let category = value.get("category").and_then(Value::as_str).unwrap_or("new");
            let position = value.get("position").and_then(Value::as_i64).unwrap_or(position as i64);
            let pinned = value.get("pinned").and_then(Value::as_bool).map_or(0, i64::from);
            transaction.execute(
                "INSERT INTO statuses(project_key,name,category,position,pinned) VALUES (?1,?2,?3,?4,?5)
                 ON CONFLICT(project_key,name) DO UPDATE SET category=excluded.category,position=excluded.position,pinned=excluded.pinned",
                params![project, name, category, position, pinned],
            )?;
        }
    }
    if let Some(Value::Array(transitions)) = project_value(transaction, uid, "transitions")? {
        transaction.execute("DELETE FROM transitions WHERE project_key=?1", [project])?;
        for value in transitions {
            let Some(to_status) = value.get("to_status").or_else(|| value.get("to")).and_then(Value::as_str) else {
                continue;
            };
            transaction.execute(
                "INSERT INTO transitions(project_key,from_status,to_status,name) VALUES (?1,?2,?3,?4)",
                params![
                    project,
                    value.get("from_status").or_else(|| value.get("from")).and_then(Value::as_str),
                    to_status,
                    value.get("name").and_then(Value::as_str)
                ],
            )?;
        }
    }
    if let Some(Value::Array(required)) = project_value(transaction, uid, "required_fields")? {
        transaction.execute("DELETE FROM required_fields WHERE project_key=?1", [project])?;
        for value in required {
            let pair = value.as_array();
            let issue_type = value
                .get("issue_type")
                .and_then(Value::as_str)
                .or_else(|| pair.and_then(|pair| pair.first()).and_then(Value::as_str));
            let field = value
                .get("field")
                .and_then(Value::as_str)
                .or_else(|| pair.and_then(|pair| pair.get(1)).and_then(Value::as_str));
            if let (Some(issue_type), Some(field)) = (issue_type, field) {
                transaction.execute(
                    "INSERT INTO required_fields(project_key,issue_type,field) VALUES (?1,?2,?3)",
                    params![project, issue_type, field],
                )?;
            }
        }
    }
    Ok(())
}

fn rename_project_key(transaction: &Transaction<'_>, old: &str, new: &str, name: &str) -> AppResult<()> {
    for table in [
        "issue_types",
        "issue_type_aliases",
        "statuses",
        "transitions",
        "required_fields",
        "issues",
        "project_aliases",
        "views",
        "recur_rules",
    ] {
        transaction.execute(&format!("UPDATE {table} SET project_key=?2 WHERE project_key=?1"), params![old, new])?;
    }
    transaction.execute("UPDATE projects SET key=?2,name=?3 WHERE key=?1", params![old, new, name])?;
    Ok(())
}

fn project_value(transaction: &Transaction<'_>, uid: EntityUid, field: &str) -> AppResult<Option<Value>> {
    let text: Option<String> = transaction
        .query_row(
            "SELECT value FROM project_values WHERE entity_uid=?1 AND field=?2",
            params![uid.to_string(), field],
            |row| row.get(0),
        )
        .optional()?;
    text.map(|value| Ok(serde_json::from_str(&value)?)).transpose()
}

fn project_key(transaction: &Transaction<'_>, uid: &str) -> AppResult<Option<String>> {
    Ok(transaction
        .query_row("SELECT key FROM projects WHERE uid=?1", [uid], |row| row.get(0))
        .optional()?)
}

fn apply_issue_create(
    transaction: &Transaction<'_>,
    operation: &Op,
    project: &str,
    seq: u64,
    fields: &BTreeMap<String, Value>,
) -> AppResult<ApplyOutcome> {
    let Some(project_key) = project_key(transaction, project)? else {
        return Ok(ApplyOutcome::Pending);
    };
    if !issue_references_exist(transaction, fields)? {
        return Ok(ApplyOutcome::Pending);
    }
    let uid = operation.target.to_string();
    let exists = row_exists(transaction, "issues", &uid)?;
    let create_wins = set_clock_if_earlier(transaction, operation.target, "$create", operation.hlc)?;
    if !exists {
        let summary = fields.get("summary").and_then(Value::as_str).unwrap_or("(untitled)");
        let issue_type = fields.get("issue_type").and_then(Value::as_str).unwrap_or("Task");
        let status = fields.get("status").and_then(Value::as_str).unwrap_or("Open");
        let at = timestamp(operation.hlc.wall_ms)?;
        transaction.execute(
            "INSERT INTO issues(key,project_key,seq,issue_type,summary,status,created_at,updated_at,version,uid)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?7,1,?8)",
            params![
                format!("__sync__{uid}"),
                project_key,
                u64_to_i64(seq)?,
                issue_type,
                summary,
                status,
                at,
                uid
            ],
        )?;
        set_clock(transaction, operation.target, "$seq", operation.hlc)?;
        for (field, value) in fields {
            apply_issue_field(transaction, operation, field, value, true)?;
        }
        insert_event(
            transaction,
            operation,
            Some(&format!("__sync__{uid}")),
            None,
            "created",
            None,
            None,
            fields.get("summary"),
        )?;
    } else {
        if create_wins {
            transaction.execute("UPDATE issues SET project_key=?2 WHERE uid=?1", params![uid, project_key])?;
        }
        if set_clock_if_newer(transaction, operation.target, "$seq", operation.hlc)? {
            transaction.execute("UPDATE issues SET seq=?2 WHERE uid=?1", params![uid, u64_to_i64(seq)?])?;
            touch_issue(transaction, operation.target, operation.hlc.wall_ms)?;
        }
        let mut changed = false;
        for (field, value) in fields {
            changed |= apply_issue_field(transaction, operation, field, value, false)?;
        }
        if changed {
            increment_version(transaction, operation.target)?;
        }
    }
    recompute_issue_keys(transaction)?;
    Ok(ApplyOutcome::Applied)
}

fn apply_issue_set(transaction: &Transaction<'_>, operation: &Op, fields: &BTreeMap<String, Value>) -> AppResult<ApplyOutcome> {
    if !row_exists(transaction, "issues", &operation.target.to_string())? || !issue_references_exist(transaction, fields)? {
        return Ok(ApplyOutcome::Pending);
    }
    let mut changed = false;
    for (field, value) in fields {
        changed |= apply_issue_field(transaction, operation, field, value, false)?;
    }
    if changed {
        increment_version(transaction, operation.target)?;
    }
    recompute_issue_keys(transaction)?;
    Ok(ApplyOutcome::Applied)
}

fn apply_issue_rekey(transaction: &Transaction<'_>, operation: &Op, seq: u64) -> AppResult<ApplyOutcome> {
    if !row_exists(transaction, "issues", &operation.target.to_string())? {
        return Ok(ApplyOutcome::Pending);
    }
    if set_clock_if_newer(transaction, operation.target, "$seq", operation.hlc)? {
        let old: i64 = transaction.query_row("SELECT seq FROM issues WHERE uid=?1", [operation.target.to_string()], |row| row.get(0))?;
        let new = u64_to_i64(seq)?;
        transaction.execute("UPDATE issues SET seq=?2 WHERE uid=?1", params![operation.target.to_string(), new])?;
        touch_issue(transaction, operation.target, operation.hlc.wall_ms)?;
        if old != new {
            increment_version(transaction, operation.target)?;
            let key = issue_key(transaction, operation.target)?;
            insert_event(
                transaction,
                operation,
                key.as_deref(),
                None,
                "field_changed",
                Some("seq"),
                Some(&Value::from(old)),
                Some(&Value::from(new)),
            )?;
        }
    }
    recompute_issue_keys(transaction)?;
    Ok(ApplyOutcome::Applied)
}

fn issue_references_exist(transaction: &Transaction<'_>, fields: &BTreeMap<String, Value>) -> AppResult<bool> {
    let Some(parent) = fields.get("parent") else { return Ok(true) };
    let Some(parent) = parent.as_str() else { return Ok(parent.is_null()) };
    row_exists(transaction, "issues", parent)
}

fn apply_issue_field(transaction: &Transaction<'_>, operation: &Op, field: &str, value: &Value, initial: bool) -> AppResult<bool> {
    let Some(column) = issue_column(field) else { return Ok(false) };
    if !set_clock_if_newer(transaction, operation.target, field, operation.hlc)? {
        return Ok(false);
    }
    let old = issue_field_value(transaction, operation.target, field)?;
    let sql_value = issue_sql_value(transaction, field, value)?;
    transaction.execute(
        &format!("UPDATE issues SET {column}=?2 WHERE uid=?1"),
        params![operation.target.to_string(), sql_value],
    )?;
    touch_issue(transaction, operation.target, operation.hlc.wall_ms)?;
    let changed = old.as_ref() != Some(value);
    if !initial && changed {
        let key = issue_key(transaction, operation.target)?;
        let kind = if field == "status" { "transitioned" } else { "field_changed" };
        insert_event(transaction, operation, key.as_deref(), None, kind, Some(field), old.as_ref(), Some(value))?;
        if field == "parent" {
            touch_parent_events(transaction, operation, old.as_ref(), Some(value))?;
        }
    }
    Ok(changed)
}

fn issue_column(field: &str) -> Option<&'static str> {
    match field {
        "summary" => Some("summary"),
        "description" => Some("description_md"),
        "status" => Some("status"),
        "priority" => Some("priority"),
        "start_date" => Some("start_date"),
        "due_date" => Some("due_date"),
        "story_points" => Some("story_points"),
        "parent" => Some("parent_key"),
        "issue_type" => Some("issue_type"),
        "archived_at" => Some("archived_at"),
        "resolved_at" => Some("resolved_at"),
        _ => None,
    }
}

fn issue_sql_value(transaction: &Transaction<'_>, field: &str, value: &Value) -> AppResult<rusqlite::types::Value> {
    use rusqlite::types::Value as SqlValue;
    if value.is_null() {
        return Ok(SqlValue::Null);
    }
    if field == "parent" {
        let uid = value
            .as_str()
            .ok_or_else(|| AppError::Invalid("parent must be a uid or null".to_owned()))?;
        let key: String = transaction.query_row("SELECT key FROM issues WHERE uid=?1", [uid], |row| row.get(0))?;
        return Ok(SqlValue::Text(key));
    }
    if field == "story_points" {
        return value
            .as_f64()
            .map(SqlValue::Real)
            .ok_or_else(|| AppError::Invalid("story_points must be numeric or null".to_owned()));
    }
    value
        .as_str()
        .map(|value| SqlValue::Text(value.to_owned()))
        .ok_or_else(|| AppError::Invalid(format!("{field} must be a string or null")))
}

fn issue_field_value(transaction: &Transaction<'_>, uid: EntityUid, field: &str) -> AppResult<Option<Value>> {
    let Some(column) = issue_column(field) else { return Ok(None) };
    if field == "parent" {
        let parent: Option<String> = transaction.query_row(
            "SELECT p.uid FROM issues i LEFT JOIN issues p ON p.key=i.parent_key WHERE i.uid=?1",
            [uid.to_string()],
            |row| row.get(0),
        )?;
        return Ok(parent.map(Value::String));
    }
    let value = transaction.query_row(&format!("SELECT {column} FROM issues WHERE uid=?1"), [uid.to_string()], |row| {
        row.get_ref(0).map(sql_ref_to_json)
    })?;
    Ok((!value.is_null()).then_some(value))
}

fn apply_label_add(transaction: &Transaction<'_>, operation: &Op, label: &str) -> AppResult<ApplyOutcome> {
    if !row_exists(transaction, "issues", &operation.target.to_string())? {
        return Ok(ApplyOutcome::Pending);
    }
    transaction.execute(
        "INSERT INTO label_tags(issue_uid,label,tag,removed) VALUES (?1,?2,?3,NULL)
         ON CONFLICT(tag) DO NOTHING",
        params![operation.target.to_string(), label, operation.id.to_string()],
    )?;
    materialize_label(transaction, operation.target, label, operation)?;
    Ok(ApplyOutcome::Applied)
}

fn apply_label_remove(transaction: &Transaction<'_>, operation: &Op, label: &str, tags: &BTreeSet<crate::sync::OpId>) -> AppResult<ApplyOutcome> {
    if !row_exists(transaction, "issues", &operation.target.to_string())? {
        return Ok(ApplyOutcome::Pending);
    }
    for tag in tags {
        transaction.execute(
            "INSERT INTO label_tags(issue_uid,label,tag,removed) VALUES (?1,?2,?3,?4)
             ON CONFLICT(tag) DO UPDATE SET removed=COALESCE(label_tags.removed,excluded.removed)",
            params![operation.target.to_string(), label, tag.to_string(), operation.hlc.to_string()],
        )?;
    }
    materialize_label(transaction, operation.target, label, operation)?;
    Ok(ApplyOutcome::Applied)
}

fn materialize_label(transaction: &Transaction<'_>, issue: EntityUid, label: &str, operation: &Op) -> AppResult<()> {
    let key = issue_key(transaction, issue)?.ok_or_else(|| AppError::Internal("issue vanished while applying label".to_owned()))?;
    let active: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM label_tags WHERE issue_uid=?1 AND label=?2 AND removed IS NULL)",
        params![issue.to_string(), label],
        |row| row.get(0),
    )?;
    let existed: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM labels WHERE issue_key=?1 AND label=?2)",
        params![key, label],
        |row| row.get(0),
    )?;
    if active {
        transaction.execute("INSERT OR IGNORE INTO labels(issue_key,label) VALUES (?1,?2)", params![key, label])?;
    } else {
        transaction.execute("DELETE FROM labels WHERE issue_key=?1 AND label=?2", params![key, label])?;
    }
    if active != existed {
        insert_event(
            transaction,
            operation,
            Some(&key),
            None,
            if active { "label_added" } else { "label_removed" },
            Some("labels"),
            (!active).then_some(&Value::String(label.to_owned())),
            active.then_some(&Value::String(label.to_owned())),
        )?;
    }
    Ok(())
}

fn apply_comment_add(transaction: &Transaction<'_>, operation: &Op, issue: EntityUid, body: &str) -> AppResult<ApplyOutcome> {
    if has_tombstone(transaction, operation.target)? {
        return Ok(ApplyOutcome::Applied);
    }
    let Some(issue_key) = issue_key(transaction, issue)? else {
        return Ok(ApplyOutcome::Pending);
    };
    let exists = row_exists(transaction, "comments", &operation.target.to_string())?;
    let create_wins = set_clock_if_earlier(transaction, operation.target, "$create", operation.hlc)?;
    if !exists {
        let at = timestamp(operation.hlc.wall_ms)?;
        transaction.execute(
            "INSERT INTO comments(issue_key,body_md,created_at,updated_at,source,uid) VALUES (?1,?2,?3,?3,'sync',?4)",
            params![issue_key, body, at, operation.target.to_string()],
        )?;
        set_clock(transaction, operation.target, "body", operation.hlc)?;
    } else {
        if create_wins {
            transaction.execute(
                "UPDATE comments SET issue_key=?2 WHERE uid=?1",
                params![operation.target.to_string(), issue_key],
            )?;
        }
        if set_clock_if_newer(transaction, operation.target, "body", operation.hlc)? {
            transaction.execute(
                "UPDATE comments SET body_md=?2,updated_at=?3 WHERE uid=?1",
                params![operation.target.to_string(), body, timestamp(operation.hlc.wall_ms)?],
            )?;
        }
    }
    Ok(ApplyOutcome::Applied)
}

fn apply_comment_edit(transaction: &Transaction<'_>, operation: &Op, body: &str) -> AppResult<ApplyOutcome> {
    if has_tombstone(transaction, operation.target)? {
        return Ok(ApplyOutcome::Applied);
    }
    if !row_exists(transaction, "comments", &operation.target.to_string())? {
        return Ok(ApplyOutcome::Pending);
    }
    if set_clock_if_newer(transaction, operation.target, "body", operation.hlc)? {
        transaction.execute(
            "UPDATE comments SET body_md=?2,updated_at=?3 WHERE uid=?1",
            params![operation.target.to_string(), body, timestamp(operation.hlc.wall_ms)?],
        )?;
    }
    Ok(ApplyOutcome::Applied)
}

fn apply_delete(transaction: &Transaction<'_>, operation: &Op, kind: &str, table: &str) -> AppResult<ApplyOutcome> {
    transaction.execute(
        "INSERT OR IGNORE INTO tombstones(entity_uid,hlc,kind) VALUES (?1,?2,?3)",
        params![operation.target.to_string(), operation.hlc.to_string(), kind],
    )?;
    if kind == "comment" {
        transaction.execute(&format!("DELETE FROM {table} WHERE uid=?1"), [operation.target.to_string()])?;
    }
    Ok(ApplyOutcome::Applied)
}

fn apply_link_add(transaction: &Transaction<'_>, operation: &Op, link_type: &str, link: EntityUid) -> AppResult<ApplyOutcome> {
    if issue_key(transaction, operation.target)?.is_none() || issue_key(transaction, link)?.is_none() {
        return Ok(ApplyOutcome::Pending);
    }
    transaction.execute(
        "INSERT INTO link_tags(source_uid,link_type,target_uid,tag,removed) VALUES (?1,?2,?3,?4,NULL)
         ON CONFLICT(tag) DO NOTHING",
        params![operation.target.to_string(), link_type, link.to_string(), operation.id.to_string()],
    )?;
    materialize_link(transaction, operation.target, link_type, link, operation)?;
    Ok(ApplyOutcome::Applied)
}

fn apply_link_remove(
    transaction: &Transaction<'_>,
    operation: &Op,
    link_type: &str,
    link: EntityUid,
    tags: &BTreeSet<crate::sync::OpId>,
) -> AppResult<ApplyOutcome> {
    if issue_key(transaction, operation.target)?.is_none() || issue_key(transaction, link)?.is_none() {
        return Ok(ApplyOutcome::Pending);
    }
    for tag in tags {
        transaction.execute(
            "INSERT INTO link_tags(source_uid,link_type,target_uid,tag,removed) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(tag) DO UPDATE SET removed=COALESCE(link_tags.removed,excluded.removed)",
            params![
                operation.target.to_string(),
                link_type,
                link.to_string(),
                tag.to_string(),
                operation.hlc.to_string()
            ],
        )?;
    }
    materialize_link(transaction, operation.target, link_type, link, operation)?;
    Ok(ApplyOutcome::Applied)
}

fn materialize_link(transaction: &Transaction<'_>, source: EntityUid, link_type: &str, target: EntityUid, operation: &Op) -> AppResult<()> {
    let source_key = issue_key(transaction, source)?.unwrap_or_default();
    let target_key = issue_key(transaction, target)?.unwrap_or_default();
    let db_type = database_link_type(link_type);
    let active: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM link_tags WHERE source_uid=?1 AND link_type=?2 AND target_uid=?3 AND removed IS NULL)",
        params![source.to_string(), link_type, target.to_string()],
        |row| row.get(0),
    )?;
    let existed: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM links WHERE link_type=?1 AND source_key=?2 AND target_key=?3)",
        params![db_type, source_key, target_key],
        |row| row.get(0),
    )?;
    if active {
        transaction.execute(
            "INSERT OR IGNORE INTO links(link_type,source_key,target_key,created_at,uid) VALUES (?1,?2,?3,?4,?5)",
            params![
                db_type,
                source_key,
                target_key,
                timestamp(operation.hlc.wall_ms)?,
                EntityUid::from_ulid(ulid::Ulid::new()).to_string()
            ],
        )?;
    } else {
        transaction.execute(
            "DELETE FROM links WHERE link_type=?1 AND source_key=?2 AND target_key=?3",
            params![db_type, source_key, target_key],
        )?;
    }
    if active != existed {
        insert_event(
            transaction,
            operation,
            Some(&source_key),
            None,
            if active { "linked" } else { "unlinked" },
            Some("links"),
            None,
            None,
        )?;
    }
    Ok(())
}

fn database_link_type(value: &str) -> &'static str {
    match value.to_ascii_lowercase().as_str() {
        "blocks" => "Blocks",
        "duplicate" => "Duplicate",
        "cloners" => "Cloners",
        _ => "Relates",
    }
}

fn apply_sprint_create(
    transaction: &Transaction<'_>,
    operation: &Op,
    project: &str,
    seq: u64,
    fields: &BTreeMap<String, Value>,
) -> AppResult<ApplyOutcome> {
    if has_tombstone(transaction, operation.target)? {
        return Ok(ApplyOutcome::Applied);
    }
    let Some(project_key) = project_key(transaction, project)? else {
        return Ok(ApplyOutcome::Pending);
    };
    let exists = row_exists(transaction, "sprints", &operation.target.to_string())?;
    let create_wins = set_clock_if_earlier(transaction, operation.target, "$create", operation.hlc)?;
    if !exists {
        let at = timestamp(operation.hlc.wall_ms)?;
        transaction.execute(
            "INSERT INTO sprints(project_key,name,state,goal,created_at,uid,seq) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                project_key,
                fields.get("name").and_then(Value::as_str).unwrap_or("Sprint"),
                fields.get("state").and_then(Value::as_str).unwrap_or("future"),
                fields.get("goal").and_then(Value::as_str).unwrap_or(""),
                at,
                operation.target.to_string(),
                u64_to_i64(seq)?
            ],
        )?;
    } else if create_wins {
        transaction.execute(
            "UPDATE sprints SET project_key=?2,seq=?3 WHERE uid=?1",
            params![operation.target.to_string(), project_key, u64_to_i64(seq)?],
        )?;
    }
    for (field, value) in fields {
        apply_sprint_field(transaction, operation, field, value)?;
    }
    materialize_sprint_members(transaction, operation.target)?;
    Ok(ApplyOutcome::Applied)
}

fn apply_sprint_set(transaction: &Transaction<'_>, operation: &Op, fields: &BTreeMap<String, Value>) -> AppResult<ApplyOutcome> {
    if has_tombstone(transaction, operation.target)? {
        return Ok(ApplyOutcome::Applied);
    }
    if !row_exists(transaction, "sprints", &operation.target.to_string())? {
        return Ok(ApplyOutcome::Pending);
    }
    for (field, value) in fields {
        apply_sprint_field(transaction, operation, field, value)?;
    }
    Ok(ApplyOutcome::Applied)
}

fn apply_sprint_field(transaction: &Transaction<'_>, operation: &Op, field: &str, value: &Value) -> AppResult<()> {
    let column = match field {
        "name" => "name",
        "state" => "state",
        "start_date" => "start_date",
        "end_date" => "end_date",
        "goal" => "goal",
        "completed_at" => "completed_at",
        _ => return Ok(()),
    };
    if set_clock_if_newer(transaction, operation.target, field, operation.hlc)? {
        let value = if value.is_null() {
            rusqlite::types::Value::Null
        } else {
            rusqlite::types::Value::Text(
                value
                    .as_str()
                    .ok_or_else(|| AppError::Invalid(format!("sprint {field} must be a string or null")))?
                    .to_owned(),
            )
        };
        transaction.execute(
            &format!("UPDATE sprints SET {column}=?2 WHERE uid=?1"),
            params![operation.target.to_string(), value],
        )?;
    }
    Ok(())
}

fn apply_sprint_member_add(transaction: &Transaction<'_>, operation: &Op, issue: EntityUid) -> AppResult<ApplyOutcome> {
    transaction.execute(
        "INSERT INTO sprint_member_tags(sprint_uid,issue_uid,tag,removed) VALUES (?1,?2,?3,NULL)
         ON CONFLICT(tag) DO NOTHING",
        params![operation.target.to_string(), issue.to_string(), operation.id.to_string()],
    )?;
    materialize_sprint_members(transaction, operation.target)?;
    Ok(ApplyOutcome::Applied)
}

fn apply_sprint_member_remove(
    transaction: &Transaction<'_>,
    operation: &Op,
    issue: EntityUid,
    tags: &BTreeSet<crate::sync::OpId>,
) -> AppResult<ApplyOutcome> {
    for tag in tags {
        transaction.execute(
            "INSERT INTO sprint_member_tags(sprint_uid,issue_uid,tag,removed) VALUES (?1,?2,?3,?4)
             ON CONFLICT(tag) DO UPDATE SET removed=COALESCE(sprint_member_tags.removed,excluded.removed)",
            params![
                operation.target.to_string(),
                issue.to_string(),
                tag.to_string(),
                operation.hlc.to_string()
            ],
        )?;
        transaction.execute(
            "UPDATE sprint_issues SET removed_at=?2 WHERE tag=?1 AND removed_at IS NULL",
            params![tag.to_string(), timestamp(operation.hlc.wall_ms)?],
        )?;
    }
    materialize_sprint_members(transaction, operation.target)?;
    Ok(ApplyOutcome::Applied)
}

fn materialize_sprint_members(transaction: &Transaction<'_>, sprint: EntityUid) -> AppResult<()> {
    let sprint_id: Option<i64> = transaction
        .query_row("SELECT id FROM sprints WHERE uid=?1", [sprint.to_string()], |row| row.get(0))
        .optional()?;
    let Some(sprint_id) = sprint_id else { return Ok(()) };
    let rows = {
        let mut statement = transaction.prepare(
            "SELECT t.issue_uid,t.tag,t.removed,i.key FROM sprint_member_tags t
             LEFT JOIN issues i ON i.uid=t.issue_uid WHERE t.sprint_uid=?1 ORDER BY t.tag",
        )?;
        statement
            .query_map([sprint.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    for (_issue_uid, tag, removed, key) in rows {
        let Some(key) = key else { continue };
        transaction.execute(
            "INSERT OR IGNORE INTO sprint_issues(sprint_id,issue_key,added_at,removed_at,tag) VALUES (?1,?2,'1970-01-01T00:00:00.000Z',?3,?4)",
            params![sprint_id, key, removed.as_deref().map(hlc_wall_timestamp).transpose()?, tag],
        )?;
    }
    Ok(())
}

fn apply_view_put(transaction: &Transaction<'_>, operation: &Op, definition: &Value) -> AppResult<ApplyOutcome> {
    let Some(project) = definition_project_key(transaction, definition)? else {
        return Ok(ApplyOutcome::Pending);
    };
    if !set_clock_if_newer(transaction, operation.target, "definition", operation.hlc)? {
        return Ok(ApplyOutcome::Applied);
    }
    let name = definition
        .get("name")
        .and_then(Value::as_str)
        .map_or_else(|| operation.target.to_string(), str::to_owned);
    let text = serde_json::to_string(definition)?;
    let at = timestamp(operation.hlc.wall_ms)?;
    transaction.execute(
        "INSERT INTO views(project_key,name,definition,created_at,updated_at,uid) VALUES (?1,?2,?3,?4,?4,?5)
         ON CONFLICT(uid) DO UPDATE SET project_key=excluded.project_key,name=excluded.name,definition=excluded.definition,updated_at=excluded.updated_at",
        params![project, name, text, at, operation.target.to_string()],
    )?;
    Ok(ApplyOutcome::Applied)
}

fn apply_recur_put(transaction: &Transaction<'_>, operation: &Op, definition: &Value) -> AppResult<ApplyOutcome> {
    let Some(project) = definition_project_key(transaction, definition)? else {
        return Ok(ApplyOutcome::Pending);
    };
    if !set_clock_if_newer(transaction, operation.target, "definition", operation.hlc)? {
        return Ok(ApplyOutcome::Applied);
    }
    let name = definition
        .get("name")
        .and_then(Value::as_str)
        .map_or_else(|| operation.target.to_string(), str::to_owned);
    let at = timestamp(operation.hlc.wall_ms)?;
    transaction.execute(
        "INSERT INTO recur_rules(
           project_key,name,summary_template,issue_type,labels,frequency,interval,duration_days,first_date,
           horizon_days,paused,created_at,updated_at,uid,sync_definition
         ) VALUES (?1,?2,?2,'Task','[]','daily',1,1,'1970-01-01',14,0,?3,?3,?4,?5)
         ON CONFLICT(uid) DO UPDATE SET project_key=excluded.project_key,name=excluded.name,
           updated_at=excluded.updated_at,sync_definition=excluded.sync_definition",
        params![project, name, at, operation.target.to_string(), serde_json::to_string(definition)?],
    )?;
    materialize_occurrences_for_rule(transaction, operation.target)?;
    Ok(ApplyOutcome::Applied)
}

fn definition_project_key(transaction: &Transaction<'_>, definition: &Value) -> AppResult<Option<String>> {
    if let Some(uid) = definition.get("project").and_then(Value::as_str) {
        return project_key(transaction, uid);
    }
    Ok(transaction
        .query_row("SELECT key FROM projects ORDER BY key LIMIT 1", [], |row| row.get(0))
        .optional()?)
}

fn apply_definition_delete(transaction: &Transaction<'_>, operation: &Op, _kind: &str, table: &str) -> AppResult<ApplyOutcome> {
    if set_clock_if_newer(transaction, operation.target, "definition", operation.hlc)? {
        transaction.execute(&format!("DELETE FROM {table} WHERE uid=?1"), [operation.target.to_string()])?;
    }
    Ok(ApplyOutcome::Applied)
}

fn apply_recur_occur(transaction: &Transaction<'_>, operation: &Op, date: &str, issue: EntityUid) -> AppResult<ApplyOutcome> {
    transaction.execute(
        "INSERT INTO occurrence_claims(rule_uid,date,issue_uid,hlc) VALUES (?1,?2,?3,?4)
         ON CONFLICT(rule_uid,date,issue_uid) DO UPDATE SET hlc=MIN(hlc,excluded.hlc)",
        params![operation.target.to_string(), date, issue.to_string(), operation.hlc.to_string()],
    )?;
    materialize_occurrences_for_rule(transaction, operation.target)?;
    Ok(ApplyOutcome::Applied)
}

fn materialize_occurrences_for_rule(transaction: &Transaction<'_>, rule: EntityUid) -> AppResult<()> {
    let rule_id: Option<i64> = transaction
        .query_row("SELECT id FROM recur_rules WHERE uid=?1", [rule.to_string()], |row| row.get(0))
        .optional()?;
    let Some(rule_id) = rule_id else { return Ok(()) };
    let winners = {
        let mut statement = transaction.prepare(
            "SELECT c.date,c.issue_uid,i.seq,i.key,c.hlc FROM occurrence_claims c
             JOIN issues i ON i.uid=c.issue_uid WHERE c.rule_uid=?1
             ORDER BY c.date,c.hlc,c.issue_uid",
        )?;
        statement
            .query_map([rule.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    let mut seen = BTreeSet::new();
    for (date, _uid, seq, key, hlc) in winners {
        if seen.insert(date.clone()) {
            transaction.execute(
                "INSERT INTO recur_occurrences(rule_id,occurrence_date,seq,issue_key,created_at) VALUES (?1,?2,?3,?4,?5)
                 ON CONFLICT(rule_id,occurrence_date) DO UPDATE SET seq=excluded.seq,issue_key=excluded.issue_key,created_at=excluded.created_at",
                params![rule_id, date, seq, key, hlc_wall_timestamp(&hlc)?],
            )?;
        }
    }
    Ok(())
}

fn set_clock_if_newer(transaction: &Transaction<'_>, uid: EntityUid, field: &str, clock: Hlc) -> AppResult<bool> {
    let current: Option<String> = transaction
        .query_row(
            "SELECT hlc FROM field_clock WHERE entity_uid=?1 AND field=?2",
            params![uid.to_string(), field],
            |row| row.get(0),
        )
        .optional()?;
    if current.as_deref().is_some_and(|current| current >= clock.to_string().as_str()) {
        return Ok(false);
    }
    set_clock(transaction, uid, field, clock)?;
    Ok(true)
}

fn set_clock_if_earlier(transaction: &Transaction<'_>, uid: EntityUid, field: &str, clock: Hlc) -> AppResult<bool> {
    let current: Option<String> = transaction
        .query_row(
            "SELECT hlc FROM field_clock WHERE entity_uid=?1 AND field=?2",
            params![uid.to_string(), field],
            |row| row.get(0),
        )
        .optional()?;
    if current.as_deref().is_some_and(|current| current <= clock.to_string().as_str()) {
        return Ok(false);
    }
    set_clock(transaction, uid, field, clock)?;
    Ok(true)
}

fn set_clock(transaction: &Transaction<'_>, uid: EntityUid, field: &str, clock: Hlc) -> AppResult<()> {
    transaction.execute(
        "INSERT INTO field_clock(entity_uid,field,hlc) VALUES (?1,?2,?3)
         ON CONFLICT(entity_uid,field) DO UPDATE SET hlc=excluded.hlc",
        params![uid.to_string(), field, clock.to_string()],
    )?;
    Ok(())
}

fn row_exists(transaction: &Transaction<'_>, table: &str, uid: &str) -> AppResult<bool> {
    Ok(transaction
        .query_row(&format!("SELECT 1 FROM {table} WHERE uid=?1"), [uid], |_| Ok(()))
        .optional()?
        .is_some())
}

fn has_tombstone(transaction: &Transaction<'_>, uid: EntityUid) -> AppResult<bool> {
    Ok(transaction
        .query_row("SELECT 1 FROM tombstones WHERE entity_uid=?1", [uid.to_string()], |_| Ok(()))
        .optional()?
        .is_some())
}

fn issue_key(transaction: &Transaction<'_>, uid: EntityUid) -> AppResult<Option<String>> {
    Ok(transaction
        .query_row("SELECT key FROM issues WHERE uid=?1", [uid.to_string()], |row| row.get(0))
        .optional()?)
}

fn touch_issue(transaction: &Transaction<'_>, uid: EntityUid, wall_ms: u64) -> AppResult<()> {
    let current: String = transaction.query_row("SELECT updated_at FROM issues WHERE uid=?1", [uid.to_string()], |row| row.get(0))?;
    let incoming = timestamp(wall_ms)?;
    if incoming > current {
        transaction.execute("UPDATE issues SET updated_at=?2 WHERE uid=?1", params![uid.to_string(), incoming])?;
    }
    Ok(())
}

fn increment_version(transaction: &Transaction<'_>, uid: EntityUid) -> AppResult<()> {
    transaction.execute("UPDATE issues SET version=version+1 WHERE uid=?1", [uid.to_string()])?;
    Ok(())
}

fn recompute_issue_keys(transaction: &Transaction<'_>) -> AppResult<()> {
    let rows = {
        let mut statement = transaction.prepare(
            "SELECT i.uid,i.key,i.project_key,i.seq,COALESCE(fc.hlc,'')
             FROM issues i LEFT JOIN field_clock fc ON fc.entity_uid=i.uid AND fc.field='$seq'
             ORDER BY i.project_key,i.seq,fc.hlc,i.uid",
        )?;
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    let mut counts = BTreeMap::<(String, i64), usize>::new();
    let mut desired = Vec::new();
    for (uid, old, project, seq, _clock) in rows {
        let count = counts.entry((project.clone(), seq)).or_default();
        let key = if *count == 0 {
            format!("{project}-{seq}")
        } else {
            let suffix = uid.chars().rev().take(4).collect::<String>().chars().rev().collect::<String>();
            format!("{project}-{seq}~{suffix}")
        };
        *count += 1;
        desired.push((uid, old, key));
    }
    for (uid, old, wanted) in &desired {
        if old != wanted {
            rename_issue_key(transaction, old, &format!("__sync__{uid}"))?;
        }
    }
    for (uid, old, wanted) in desired {
        if old != wanted {
            rename_issue_key(transaction, &format!("__sync__{uid}"), &wanted)?;
        }
    }
    Ok(())
}

fn rename_issue_key(transaction: &Transaction<'_>, old: &str, new: &str) -> AppResult<()> {
    transaction.execute("UPDATE issues SET parent_key=?2 WHERE parent_key=?1", params![old, new])?;
    transaction.execute("UPDATE labels SET issue_key=?2 WHERE issue_key=?1", params![old, new])?;
    transaction.execute("UPDATE comments SET issue_key=?2 WHERE issue_key=?1", params![old, new])?;
    transaction.execute("UPDATE links SET source_key=?2 WHERE source_key=?1", params![old, new])?;
    transaction.execute("UPDATE links SET target_key=?2 WHERE target_key=?1", params![old, new])?;
    transaction.execute("UPDATE sprint_issues SET issue_key=?2 WHERE issue_key=?1", params![old, new])?;
    transaction.execute("UPDATE events SET issue_key=?2 WHERE issue_key=?1", params![old, new])?;
    transaction.execute("UPDATE issue_key_aliases SET issue_key=?2 WHERE issue_key=?1", params![old, new])?;
    transaction.execute("UPDATE recur_rules SET parent_key=?2 WHERE parent_key=?1", params![old, new])?;
    transaction.execute("UPDATE recur_occurrences SET issue_key=?2 WHERE issue_key=?1", params![old, new])?;
    transaction.execute("UPDATE issues SET key=?2 WHERE key=?1", params![old, new])?;
    Ok(())
}

fn touch_parent_events(transaction: &Transaction<'_>, operation: &Op, old: Option<&Value>, new: Option<&Value>) -> AppResult<()> {
    let mut parents = BTreeSet::new();
    for value in [old, new].into_iter().flatten() {
        if let Some(uid) = value.as_str().and_then(|value| value.parse::<EntityUid>().ok()) {
            parents.insert(uid);
        }
    }
    for parent in parents {
        if let Some(key) = issue_key(transaction, parent)? {
            insert_event(transaction, operation, Some(&key), None, "issue_touched", None, None, None)?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn insert_event(
    transaction: &Transaction<'_>,
    operation: &Op,
    issue_key: Option<&str>,
    sprint_id: Option<i64>,
    kind: &str,
    field: Option<&str>,
    old: Option<&Value>,
    new: Option<&Value>,
) -> AppResult<()> {
    let operation_id = transaction
        .query_row("SELECT id FROM operations WHERE group_id=?1", [operation.group.to_string()], |row| {
            row.get::<_, i64>(0)
        })
        .optional()?;
    let operation_id = if let Some(operation_id) = operation_id {
        operation_id
    } else {
        transaction.execute(
            "INSERT INTO operations(at,actor,kind,summary,replica,group_id) VALUES (?1,?2,?3,?3,?4,?5)",
            params![
                timestamp(operation.hlc.wall_ms)?,
                operation.actor,
                operation_kind(&operation.action),
                operation.replica.to_string(),
                operation.group.to_string()
            ],
        )?;
        transaction.last_insert_rowid()
    };
    transaction.execute(
        "INSERT INTO events(at,actor,issue_key,sprint_id,kind,field,old_value,new_value,operation_id,op_id)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            timestamp(operation.hlc.wall_ms)?,
            operation.actor,
            issue_key,
            sprint_id,
            kind,
            field,
            old.map(event_value),
            new.map(event_value),
            operation_id,
            operation.id.to_string()
        ],
    )?;
    Ok(())
}

fn event_value(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

fn operation_kind(operation: &Operation) -> &'static str {
    match operation {
        Operation::IssueCreate { .. } => "issue.create",
        Operation::IssueSet { .. } => "issue.set",
        Operation::IssueRekey { .. } => "issue.rekey",
        Operation::LabelAdd { .. } => "label.add",
        Operation::LabelRemove { .. } => "label.remove",
        Operation::CommentAdd { .. } => "comment.add",
        Operation::CommentEdit { .. } => "comment.edit",
        Operation::CommentDelete => "comment.delete",
        Operation::LinkAdd { .. } => "link.add",
        Operation::LinkRemove { .. } => "link.remove",
        Operation::SprintCreate { .. } => "sprint.create",
        Operation::SprintSet { .. } => "sprint.set",
        Operation::SprintDelete => "sprint.delete",
        Operation::SprintMemberAdd { .. } => "sprint.member.add",
        Operation::SprintMemberRemove { .. } => "sprint.member.remove",
        Operation::ViewPut { .. } => "view.put",
        Operation::ViewDelete => "view.delete",
        Operation::RecurPut { .. } => "recur.put",
        Operation::RecurDelete => "recur.delete",
        Operation::RecurOccur { .. } => "recur.occur",
        Operation::ProjectSet { .. } => "project.set",
    }
}

fn timestamp(wall_ms: u64) -> AppResult<String> {
    let value = i64::try_from(wall_ms).map_err(|_| AppError::Invalid("HLC wall time is outside timestamp range".to_owned()))?;
    DateTime::<Utc>::from_timestamp_millis(value)
        .map(|value| value.to_rfc3339_opts(SecondsFormat::Millis, true))
        .ok_or_else(|| AppError::Invalid("HLC wall time is outside timestamp range".to_owned()))
}

fn hlc_wall_timestamp(value: &str) -> AppResult<String> {
    let clock: Hlc = value.parse().map_err(|error| AppError::Invalid(format!("invalid stored HLC: {error}")))?;
    timestamp(clock.wall_ms)
}

fn u64_to_i64(value: u64) -> AppResult<i64> {
    i64::try_from(value).map_err(|_| AppError::Invalid("sequence is outside SQLite integer range".to_owned()))
}

fn sql_ref_to_json(value: rusqlite::types::ValueRef<'_>) -> Value {
    match value {
        rusqlite::types::ValueRef::Null => Value::Null,
        rusqlite::types::ValueRef::Integer(value) => Value::from(value),
        rusqlite::types::ValueRef::Real(value) => Value::from(value),
        rusqlite::types::ValueRef::Text(value) => Value::String(String::from_utf8_lossy(value).into_owned()),
        rusqlite::types::ValueRef::Blob(_) => Value::Null,
    }
}
