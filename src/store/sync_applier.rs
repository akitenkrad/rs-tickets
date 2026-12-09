//! Materialize sync operations into SQLite.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension as _, Transaction, TransactionBehavior, params};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::sync::{EntityUid, Hlc, Op, Operation};

use super::operations::{StoredLink, StoredSprint, StoredSprintMembership};
use super::recur::{RecurRule, StoredOccurrence, StoredRuleSnapshot};
use super::views::StoredViewSnapshot;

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
        apply_group(&transaction, std::slice::from_ref(operation))?;
        transaction.commit()?;
        Ok(())
    }
}

pub(crate) fn apply_group(transaction: &Transaction<'_>, operations: &[Op]) -> AppResult<()> {
    transaction.execute_batch("PRAGMA defer_foreign_keys=ON")?;
    for operation in operations {
        if is_applied(transaction, operation)? {
            transaction.execute("DELETE FROM pending_ops WHERE op_id=?1", [operation.id.to_string()])?;
            continue;
        }
        match apply_one(transaction, operation)? {
            ApplyOutcome::Applied => record_applied(transaction, operation)?,
            ApplyOutcome::Pending => {
                transaction.execute(
                    "INSERT INTO pending_ops(op_id,op_json) VALUES (?1,?2)
                     ON CONFLICT(op_id) DO UPDATE SET op_json=excluded.op_json",
                    params![operation.id.to_string(), operation.to_json_line().trim_end()],
                )?;
            }
        }
    }
    retry_pending(transaction)?;
    rematerialize_project_configurations(transaction)?;
    Ok(())
}

fn rematerialize_project_configurations(transaction: &Transaction<'_>) -> AppResult<()> {
    let rows = transaction
        .prepare("SELECT uid,key FROM projects WHERE uid IS NOT NULL ORDER BY uid")?
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (uid, key) in rows {
        let uid = uid
            .parse()
            .map_err(|error| AppError::Internal(format!("invalid project uid {uid}: {error}")))?;
        materialize_project_configuration(transaction, uid, &key, 0)?;
    }
    Ok(())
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
            } else if apply_one(transaction, &operation)
                .map_err(|error| AppError::Internal(format!("failed to retry pending {:?}: {error}", operation.action)))?
                == ApplyOutcome::Applied
            {
                record_applied(transaction, &operation)
                    .map_err(|error| AppError::Internal(format!("failed to record pending {:?}: {error}", operation.action)))?;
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
    let at = operation_timestamp(transaction, operation)?;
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
    refresh_operation_metadata(transaction, operation)?;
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
        Operation::SprintDelete => apply_sprint_delete(transaction, operation),
        Operation::SprintMemberAdd { issue } => apply_sprint_member_add(transaction, operation, *issue),
        Operation::SprintMemberRemove { issue, tags, retract } => apply_sprint_member_remove(transaction, operation, *issue, tags, *retract),
        Operation::ViewPut { definition } => apply_view_put(transaction, operation, definition),
        Operation::ViewDelete => apply_definition_delete(transaction, operation, "view", "views"),
        Operation::RecurPut { definition } => apply_recur_put(transaction, operation, definition),
        Operation::RecurDelete => apply_recur_delete(transaction, operation),
        Operation::RecurOccur { date, issue } => apply_recur_occur(transaction, operation, date, *issue),
        Operation::ProjectSet { fields } => apply_project_set(transaction, operation, fields),
    }
}

fn apply_project_set(transaction: &Transaction<'_>, operation: &Op, fields: &BTreeMap<String, Value>) -> AppResult<ApplyOutcome> {
    let existed = row_exists(transaction, "projects", &operation.target.to_string())?;
    let old_key = project_key(transaction, &operation.target.to_string())?;
    let mut old_values = BTreeMap::new();
    let mut applied = BTreeSet::new();
    for (field, value) in fields {
        if set_clock_if_newer(transaction, operation.target, field, operation.hlc)? {
            old_values.insert(field.clone(), project_value(transaction, operation.target, field)?);
            applied.insert(field.clone());
            transaction.execute(
                "INSERT INTO project_values(entity_uid,field,value) VALUES (?1,?2,?3)
                 ON CONFLICT(entity_uid,field) DO UPDATE SET value=excluded.value",
                params![operation.target.to_string(), field, serde_json::to_string(value)?],
            )?;
        }
    }
    materialize_project(transaction, operation.target, operation.hlc.wall_ms)?;
    recompute_issue_keys(transaction)?;
    if !existed {
        let key = project_key(transaction, &operation.target.to_string())?;
        let key_value = key.map(Value::String);
        insert_event(
            transaction,
            operation,
            None,
            None,
            "project_created",
            Some("project"),
            None,
            key_value.as_ref(),
        )?;
    } else {
        insert_project_change_events(transaction, operation, old_key.as_deref(), &old_values, &applied, fields)?;
    }
    Ok(ApplyOutcome::Applied)
}

fn insert_project_change_events(
    transaction: &Transaction<'_>,
    operation: &Op,
    old_key: Option<&str>,
    old_values: &BTreeMap<String, Option<Value>>,
    applied: &BTreeSet<String>,
    fields: &BTreeMap<String, Value>,
) -> AppResult<()> {
    let new_key = project_key(transaction, &operation.target.to_string())?;
    if applied.contains("key") && old_key != new_key.as_deref() {
        insert_event(
            transaction,
            operation,
            None,
            None,
            "project_renamed",
            Some("project"),
            old_key.map(|value| Value::String(value.to_owned())).as_ref(),
            new_key.map(Value::String).as_ref(),
        )?;
        return Ok(());
    }
    if applied.contains("issue_types") {
        let old = named_values(old_values.get("issue_types").and_then(Option::as_ref));
        let new = named_values(fields.get("issue_types"));
        let removed = old.keys().filter(|name| !new.contains_key(*name)).collect::<Vec<_>>();
        let added = new.keys().filter(|name| !old.contains_key(*name)).collect::<Vec<_>>();
        if removed.len() == 1 && added.len() == 1 {
            insert_event(
                transaction,
                operation,
                None,
                None,
                "issue_type_renamed",
                Some("issue_type"),
                Some(&Value::String(removed[0].clone())),
                Some(&Value::String(added[0].clone())),
            )?;
        } else {
            for name in added {
                insert_event(
                    transaction,
                    operation,
                    None,
                    None,
                    "issue_type_added",
                    Some("issue_type"),
                    None,
                    Some(&Value::String(name.clone())),
                )?;
            }
        }
        return Ok(());
    }
    if applied.contains("required_fields") {
        let old = json_array_set(old_values.get("required_fields").and_then(Option::as_ref));
        let new = json_array_set(fields.get("required_fields"));
        for value in new
            .values()
            .filter(|value| !old.contains_key(&serde_json::to_string(value).unwrap_or_default()))
        {
            let field = value.get("field").and_then(Value::as_str).unwrap_or_default();
            insert_event(
                transaction,
                operation,
                None,
                None,
                "project_configured",
                Some("required_field"),
                None,
                Some(&Value::String(field.to_owned())),
            )?;
        }
        for value in old
            .values()
            .filter(|value| !new.contains_key(&serde_json::to_string(value).unwrap_or_default()))
        {
            let field = value.get("field").and_then(Value::as_str).unwrap_or_default();
            insert_event(
                transaction,
                operation,
                None,
                None,
                "project_configured",
                Some("required_field"),
                Some(&Value::String(field.to_owned())),
                None,
            )?;
        }
    }
    if applied.contains("statuses") {
        let old = named_values(old_values.get("statuses").and_then(Option::as_ref));
        let new = named_values(fields.get("statuses"));
        for (name, value) in &new {
            match old.get(name) {
                None => insert_event(
                    transaction,
                    operation,
                    None,
                    None,
                    "project_configured",
                    Some("status"),
                    None,
                    Some(&Value::String(name.clone())),
                )?,
                Some(old) if old.get("pinned") != value.get("pinned") => insert_event(
                    transaction,
                    operation,
                    None,
                    None,
                    "project_configured",
                    Some("pinned"),
                    old.get("pinned"),
                    value.get("pinned"),
                )?,
                _ => {}
            }
        }
    }
    if applied.contains("transitions") {
        let old = json_array_set(old_values.get("transitions").and_then(Option::as_ref));
        let new = json_array_set(fields.get("transitions"));
        if new.is_empty() && !old.is_empty() {
            insert_event(transaction, operation, None, None, "project_configured", Some("transition"), None, None)?;
        } else {
            for value in new
                .values()
                .filter(|value| !old.contains_key(&serde_json::to_string(value).unwrap_or_default()))
            {
                let to = value
                    .get("to_status")
                    .or_else(|| value.get("to"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                insert_event(
                    transaction,
                    operation,
                    None,
                    None,
                    "project_configured",
                    Some("transition"),
                    None,
                    Some(&Value::String(to.to_owned())),
                )?;
            }
        }
    }
    Ok(())
}

fn json_array_set(value: Option<&Value>) -> BTreeMap<String, Value> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .cloned()
        .map(|value| (serde_json::to_string(&value).unwrap_or_default(), value))
        .collect()
}

fn named_values(value: Option<&Value>) -> BTreeMap<String, Value> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| Some((value.get("name")?.as_str()?.to_owned(), value.clone())))
        .collect()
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
    if project_value(transaction, uid, "issue_types")?.is_none() {
        transaction.execute(
            "INSERT OR IGNORE INTO issue_types(project_key,name,hierarchy,position) VALUES (?1,'Task',0,0)",
            [&key],
        )?;
    }
    if project_value(transaction, uid, "statuses")?.is_none() {
        transaction.execute(
            "INSERT OR IGNORE INTO statuses(project_key,name,category,position) VALUES (?1,'Open','new',0)",
            [&key],
        )?;
    }
    materialize_project_configuration(transaction, uid, &key, wall_ms)?;
    materialize_issue_key_aliases(transaction, &key, wall_ms)?;
    Ok(())
}

fn materialize_issue_key_aliases(transaction: &Transaction<'_>, project: &str, wall_ms: u64) -> AppResult<()> {
    transaction.execute(
        "DELETE FROM issue_key_aliases WHERE issue_key IN (SELECT key FROM issues WHERE project_key=?1)",
        [project],
    )?;
    let aliases = transaction
        .prepare("SELECT alias FROM project_aliases WHERE project_key=?1 ORDER BY alias")?
        .query_map([project], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let issues = transaction
        .prepare("SELECT seq,key FROM issues WHERE project_key=?1 ORDER BY seq")?
        .query_map([project], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let at = timestamp(wall_ms)?;
    for alias in aliases {
        for (seq, key) in &issues {
            transaction.execute(
                "INSERT INTO issue_key_aliases(alias,issue_key,created_at) VALUES (?1,?2,?3)
                 ON CONFLICT(alias) DO UPDATE SET issue_key=excluded.issue_key",
                params![format!("{alias}-{seq}"), key, at],
            )?;
        }
    }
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
        let desired = issue_types
            .iter()
            .filter_map(|value| value.get("name").and_then(Value::as_str))
            .collect::<BTreeSet<_>>();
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
        let existing = transaction
            .prepare("SELECT name FROM issue_types WHERE project_key=?1")?
            .query_map([project], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for name in existing {
            if !desired.contains(name.as_str()) {
                transaction.execute(
                    "DELETE FROM issue_types WHERE project_key=?1 AND name=?2
                     AND NOT EXISTS(SELECT 1 FROM issues WHERE project_key=?1 AND issue_type=?2)
                     AND NOT EXISTS(SELECT 1 FROM recur_rules WHERE project_key=?1 AND issue_type=?2)",
                    params![project, name],
                )?;
            }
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
        let desired = statuses
            .iter()
            .filter_map(|value| value.get("name").and_then(Value::as_str))
            .collect::<BTreeSet<_>>();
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
        let existing = transaction
            .prepare("SELECT name FROM statuses WHERE project_key=?1")?
            .query_map([project], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for name in existing {
            if !desired.contains(name.as_str()) {
                transaction.execute(
                    "DELETE FROM statuses WHERE project_key=?1 AND name=?2
                     AND NOT EXISTS(SELECT 1 FROM issues WHERE project_key=?1 AND status=?2)",
                    params![project, name],
                )?;
            }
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
        "sprints",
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
    if !issue_references_exist(transaction, &project_key, fields)? {
        return Ok(ApplyOutcome::Pending);
    }
    let uid = operation.target.to_string();
    let exists = row_exists(transaction, "issues", &uid)?;
    let create_wins = set_clock_if_earlier(transaction, operation.target, "$create", operation.hlc)?;
    if !exists {
        let summary = fields.get("summary").and_then(Value::as_str).unwrap_or("(untitled)");
        let issue_type = fields.get("issue_type").and_then(Value::as_str).unwrap_or("Task");
        let status = fields.get("status").and_then(Value::as_str).unwrap_or("Open");
        let at = operation_timestamp(transaction, operation)?;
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
        transaction.execute(
            "UPDATE projects SET next_seq=MAX(next_seq,?2) WHERE key=?1",
            params![project_key, u64_to_i64(seq.saturating_add(1))?],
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
            touch_issue(transaction, operation.target, &operation_timestamp(transaction, operation)?)?;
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
    let project_key = transaction
        .query_row("SELECT project_key FROM issues WHERE uid=?1", [operation.target.to_string()], |row| {
            row.get::<_, String>(0)
        })
        .optional()?;
    let Some(project_key) = project_key else {
        return Ok(ApplyOutcome::Pending);
    };
    if !issue_references_exist(transaction, &project_key, fields)? {
        return Ok(ApplyOutcome::Pending);
    }
    let mut changed = false;
    if let Some(status) = fields.get("status") {
        changed |= apply_issue_field(transaction, operation, "status", status, false)?;
    }
    for (field, value) in fields.iter().filter(|(field, _)| field.as_str() != "status") {
        changed |= apply_issue_field(transaction, operation, field, value, false)?;
    }
    if changed || fields.contains_key("$version") {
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
        touch_issue(transaction, operation.target, &operation_timestamp(transaction, operation)?)?;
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

fn issue_references_exist(transaction: &Transaction<'_>, project_key: &str, fields: &BTreeMap<String, Value>) -> AppResult<bool> {
    for (field, table) in [("issue_type", "issue_types"), ("status", "statuses")] {
        let Some(value) = fields.get(field).and_then(Value::as_str) else {
            continue;
        };
        if transaction
            .query_row(
                &format!("SELECT 1 FROM {table} WHERE project_key=?1 AND name=?2"),
                params![project_key, value],
                |_| Ok(()),
            )
            .optional()?
            .is_none()
        {
            return Ok(false);
        }
    }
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
    let changed = old.as_ref() != Some(value);
    let propagated_type_rename = field == "issue_type" && group_has_event(transaction, operation, "issue_type_renamed")?;
    if !propagated_type_rename {
        touch_issue(transaction, operation.target, &operation_timestamp(transaction, operation)?)?;
    }
    if !initial && changed && !propagated_type_rename {
        let key = issue_key(transaction, operation.target)?;
        let kind = if field == "status" { "transitioned" } else { "field_changed" };
        let event_old = issue_event_value(transaction, field, old.as_ref())?;
        let event_new = issue_event_value(transaction, field, Some(value))?;
        insert_event(
            transaction,
            operation,
            key.as_deref(),
            None,
            kind,
            Some(field),
            event_old.as_ref(),
            event_new.as_ref(),
        )?;
        if field == "parent" {
            touch_parent_events(transaction, operation, old.as_ref(), Some(value))?;
        }
    }
    Ok(changed && !propagated_type_rename)
}

fn group_has_event(transaction: &Transaction<'_>, operation: &Op, kind: &str) -> AppResult<bool> {
    Ok(transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM events e JOIN operations o ON o.id=e.operation_id
           WHERE o.group_id=?1 AND e.kind=?2
         )",
        params![operation.group.to_string(), kind],
        |row| row.get(0),
    )?)
}

fn issue_event_value(transaction: &Transaction<'_>, field: &str, value: Option<&Value>) -> AppResult<Option<Value>> {
    let Some(value) = value else { return Ok(None) };
    if field == "parent" {
        if value.is_null() {
            return Ok(Some(Value::Null));
        }
        let uid = value
            .as_str()
            .ok_or_else(|| AppError::Internal("parent event value is not a uid".to_owned()))?
            .parse()
            .map_err(|error| AppError::Internal(format!("invalid parent uid in event: {error}")))?;
        return Ok(issue_key(transaction, uid)?.map(Value::String));
    }
    Ok(Some(value.clone()))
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
        let at = operation_timestamp(transaction, operation)?;
        transaction.execute(
            "INSERT INTO comments(issue_key,body_md,created_at,updated_at,source,uid) VALUES (?1,?2,?3,?3,'local',?4)",
            params![issue_key, body, at, operation.target.to_string()],
        )?;
        let id = transaction.last_insert_rowid();
        set_clock(transaction, operation.target, "body", operation.hlc)?;
        insert_event(
            transaction,
            operation,
            Some(&issue_key),
            None,
            "commented",
            None,
            None,
            Some(&Value::from(id)),
        )?;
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
                params![operation.target.to_string(), body, operation_timestamp(transaction, operation)?],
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
            params![operation.target.to_string(), body, operation_timestamp(transaction, operation)?],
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
    let existing_created: Option<String> = transaction
        .query_row(
            "SELECT created_at FROM links WHERE link_type=?1 AND source_key=?2 AND target_key=?3",
            params![db_type, source_key, target_key],
            |row| row.get(0),
        )
        .optional()?;
    if active {
        transaction.execute(
            "INSERT OR IGNORE INTO links(link_type,source_key,target_key,created_at,uid) VALUES (?1,?2,?3,?4,?5)",
            params![
                db_type,
                source_key,
                target_key,
                operation_timestamp(transaction, operation)?,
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
        let created_at = existing_created.unwrap_or(operation_timestamp(transaction, operation)?);
        let stored = serde_json::to_value(StoredLink {
            link_type: db_type.to_owned(),
            source_key: source_key.clone(),
            target_key: target_key.clone(),
            created_at,
        })?;
        let description = Value::String(format!("{} {target_key}", outward_link_verb(db_type)));
        insert_event(
            transaction,
            operation,
            Some(&source_key),
            None,
            if active { "linked" } else { "unlinked" },
            Some(db_type),
            (!active).then_some(&description),
            active.then_some(&description),
        )?;
        insert_event(
            transaction,
            operation,
            Some(&source_key),
            None,
            "link_snapshot",
            Some(db_type),
            (!active).then_some(&stored),
            active.then_some(&stored),
        )?;
        insert_event(
            transaction,
            operation,
            Some(&target_key),
            None,
            "link_snapshot",
            Some(db_type),
            (!active).then_some(&stored),
            active.then_some(&stored),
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

fn outward_link_verb(value: &str) -> &'static str {
    match value {
        "Blocks" => "blocks",
        "Duplicate" => "duplicates",
        "Cloners" => "clones",
        _ => "relates to",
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
        let at = operation_timestamp(transaction, operation)?;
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
        let id = transaction.last_insert_rowid();
        insert_event(
            transaction,
            operation,
            None,
            Some(id),
            "sprint_created",
            None,
            None,
            Some(&Value::from(u64_to_i64(seq)?)),
        )?;
    } else if create_wins {
        transaction.execute(
            "UPDATE sprints SET project_key=?2,seq=?3 WHERE uid=?1",
            params![operation.target.to_string(), project_key, u64_to_i64(seq)?],
        )?;
    }
    for (field, value) in fields {
        apply_sprint_field(transaction, operation, field, value, !exists)?;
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
        apply_sprint_field(transaction, operation, field, value, false)?;
    }
    Ok(ApplyOutcome::Applied)
}

fn apply_sprint_field(transaction: &Transaction<'_>, operation: &Op, field: &str, value: &Value, initial: bool) -> AppResult<()> {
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
        let row =
            sprint_identity(transaction, operation.target)?.ok_or_else(|| AppError::Internal("sprint vanished while applying a field".to_owned()))?;
        let old = transaction.query_row(
            &format!("SELECT {column} FROM sprints WHERE uid=?1"),
            [operation.target.to_string()],
            |row| row.get_ref(0).map(sql_ref_to_json),
        )?;
        let sql_value = if value.is_null() {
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
            params![operation.target.to_string(), sql_value],
        )?;
        if !initial && old != *value {
            match (field, old.as_str(), value.as_str()) {
                ("state", Some("future"), Some("active")) => {
                    insert_event(transaction, operation, None, Some(row.0), "sprint_started", None, Some(&old), Some(value))?
                }
                ("state", Some("active"), Some("closed")) => insert_event(
                    transaction,
                    operation,
                    None,
                    Some(row.0),
                    "sprint_completed",
                    None,
                    Some(&old),
                    Some(value),
                )?,
                ("state" | "completed_at", _, _) => {}
                _ => {
                    let event_field = match field {
                        "start_date" => "start",
                        "end_date" => "end",
                        other => other,
                    };
                    insert_event(
                        transaction,
                        operation,
                        None,
                        Some(row.0),
                        "sprint_changed",
                        Some(event_field),
                        Some(&old),
                        Some(value),
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn apply_sprint_member_add(transaction: &Transaction<'_>, operation: &Op, issue: EntityUid) -> AppResult<ApplyOutcome> {
    if has_tombstone(transaction, operation.target)? {
        transaction.execute(
            "INSERT INTO sprint_member_tags(sprint_uid,issue_uid,tag,removed) VALUES (?1,?2,?3,NULL)
             ON CONFLICT(tag) DO NOTHING",
            params![operation.target.to_string(), issue.to_string(), operation.id.to_string()],
        )?;
        return Ok(ApplyOutcome::Applied);
    }
    let Some((sprint_id, sprint_seq)) = sprint_identity(transaction, operation.target)? else {
        return Ok(ApplyOutcome::Pending);
    };
    let Some(issue_key) = issue_key(transaction, issue)? else {
        return Ok(ApplyOutcome::Pending);
    };
    let existed: bool = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM sprint_member_tags t
           WHERE t.sprint_uid=?1 AND t.issue_uid=?2 AND t.removed IS NULL
         )",
        params![operation.target.to_string(), issue.to_string()],
        |row| row.get(0),
    )?;
    let previous = open_sprint_for_issue_uid(transaction, issue, Some(operation.target))?;
    transaction.execute(
        "INSERT INTO sprint_member_tags(sprint_uid,issue_uid,tag,removed) VALUES (?1,?2,?3,NULL)
         ON CONFLICT(tag) DO NOTHING",
        params![operation.target.to_string(), issue.to_string(), operation.id.to_string()],
    )?;
    materialize_sprint_members(transaction, operation.target)?;
    transaction.execute(
        "UPDATE sprint_issues SET added_at=?2 WHERE tag=?1",
        params![operation.id.to_string(), operation_timestamp(transaction, operation)?],
    )?;
    if !existed {
        insert_event(
            transaction,
            operation,
            Some(&issue_key),
            Some(sprint_id),
            "sprint_moved",
            None,
            Some(&Value::String(previous.map_or_else(|| "backlog".to_owned(), |value| value.1.to_string()))),
            Some(&Value::from(sprint_seq)),
        )?;
        if let Some((old_id, _)) = previous {
            insert_event(transaction, operation, None, Some(old_id), "sprint_touched", None, None, None)?;
        }
    }
    Ok(ApplyOutcome::Applied)
}

fn apply_sprint_member_remove(
    transaction: &Transaction<'_>,
    operation: &Op,
    issue: EntityUid,
    tags: &BTreeSet<crate::sync::OpId>,
    retract: bool,
) -> AppResult<ApplyOutcome> {
    if has_tombstone(transaction, operation.target)? {
        for tag in tags {
            if retract {
                mark_sprint_member_retracted(transaction, tag, operation)?;
            }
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
        }
        return Ok(ApplyOutcome::Applied);
    }
    let Some((sprint_id, sprint_seq)) = sprint_identity(transaction, operation.target)? else {
        return Ok(ApplyOutcome::Pending);
    };
    let Some(issue_key) = issue_key(transaction, issue)? else {
        return Ok(ApplyOutcome::Pending);
    };
    let existed: bool = transaction.query_row(
        "SELECT EXISTS(
           SELECT 1 FROM sprint_member_tags t
           WHERE t.sprint_uid=?1 AND t.issue_uid=?2 AND t.removed IS NULL
         )",
        params![operation.target.to_string(), issue.to_string()],
        |row| row.get(0),
    )?;
    for tag in tags {
        if retract {
            mark_sprint_member_retracted(transaction, tag, operation)?;
        }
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
        if sprint_member_is_retracted(transaction, &tag.to_string())? {
            transaction.execute("DELETE FROM sprint_issues WHERE tag=?1", [tag.to_string()])?;
        } else {
            let removed_at = operation_timestamp(transaction, operation)?;
            let changed = transaction.execute(
                "UPDATE sprint_issues SET removed_at=?2 WHERE tag=?1 AND removed_at IS NULL",
                params![tag.to_string(), removed_at],
            )?;
            if changed == 0 {
                transaction.execute(
                    "INSERT OR IGNORE INTO sprint_issues(sprint_id,issue_key,added_at,removed_at,tag)
                     VALUES (?1,?2,'1970-01-01T00:00:00.000Z',?3,?4)",
                    params![sprint_id, issue_key, removed_at, tag.to_string()],
                )?;
            }
        }
    }
    materialize_sprint_members(transaction, operation.target)?;
    if existed && open_sprint_for_issue_uid(transaction, issue, None)?.is_none() {
        insert_event(
            transaction,
            operation,
            Some(&issue_key),
            Some(sprint_id),
            "sprint_moved",
            None,
            Some(&Value::from(sprint_seq)),
            Some(&Value::String("backlog".to_owned())),
        )?;
    }
    Ok(ApplyOutcome::Applied)
}

fn mark_sprint_member_retracted(transaction: &Transaction<'_>, tag: &crate::sync::OpId, operation: &Op) -> AppResult<()> {
    transaction.execute(
        "INSERT INTO field_clock(entity_uid,field,hlc) VALUES (?1,'$sprint_member_retract',?2)
         ON CONFLICT(entity_uid,field) DO UPDATE SET hlc=MAX(field_clock.hlc,excluded.hlc)",
        params![tag.to_string(), operation.hlc.to_string()],
    )?;
    Ok(())
}

fn sprint_member_is_retracted(transaction: &Transaction<'_>, tag: &str) -> AppResult<bool> {
    Ok(transaction
        .query_row(
            "SELECT 1 FROM field_clock WHERE entity_uid=?1 AND field='$sprint_member_retract'",
            [tag],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

fn sprint_identity(transaction: &Transaction<'_>, uid: EntityUid) -> AppResult<Option<(i64, i64)>> {
    Ok(transaction
        .query_row("SELECT id,seq FROM sprints WHERE uid=?1", [uid.to_string()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?)
}

fn open_sprint_for_issue_uid(transaction: &Transaction<'_>, issue: EntityUid, exclude: Option<EntityUid>) -> AppResult<Option<(i64, i64)>> {
    Ok(transaction
        .query_row(
            "SELECT s.id,s.seq FROM sprint_member_tags t
             JOIN sprints s ON s.uid=t.sprint_uid
             WHERE t.issue_uid=?1 AND t.removed IS NULL AND (?2 IS NULL OR t.sprint_uid<>?2)
               AND s.state IN ('future','active')
             ORDER BY CASE s.state WHEN 'active' THEN 0 ELSE 1 END,s.seq LIMIT 1",
            params![issue.to_string(), exclude.map(|value| value.to_string())],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?)
}

fn apply_sprint_delete(transaction: &Transaction<'_>, operation: &Op) -> AppResult<ApplyOutcome> {
    if has_tombstone(transaction, operation.target)? {
        return Ok(ApplyOutcome::Applied);
    }
    let Some((id, seq)) = sprint_identity(transaction, operation.target)? else {
        transaction.execute(
            "INSERT OR IGNORE INTO tombstones(entity_uid,hlc,kind) VALUES (?1,?2,'sprint')",
            params![operation.target.to_string(), operation.hlc.to_string()],
        )?;
        return Ok(ApplyOutcome::Applied);
    };
    let sprint = transaction.query_row(
        "SELECT project_key,name,state,start_date,end_date,goal,created_at,completed_at FROM sprints WHERE id=?1",
        [id],
        |row| {
            Ok(StoredSprint {
                id,
                seq: Some(seq),
                project: row.get(0)?,
                name: row.get(1)?,
                state: row.get(2)?,
                start: row.get(3)?,
                end: row.get(4)?,
                goal: row.get(5)?,
                created: row.get(6)?,
                completed: row.get(7)?,
                memberships: Vec::new(),
            })
        },
    )?;
    let memberships = transaction
        .prepare("SELECT id,issue_key,added_at,removed_at FROM sprint_issues WHERE sprint_id=?1 ORDER BY id")?
        .query_map([id], |row| {
            Ok(StoredSprintMembership {
                id: row.get(0)?,
                issue_key: row.get(1)?,
                added_at: row.get(2)?,
                removed_at: row.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let active = memberships
        .iter()
        .filter(|membership| membership.removed_at.is_none())
        .map(|membership| membership.issue_key.clone())
        .collect::<Vec<_>>();
    let stored = StoredSprint { memberships, ..sprint };
    let snapshot = Value::String(serde_json::to_string(&stored)?);
    for key in active {
        insert_event(
            transaction,
            operation,
            Some(&key),
            Some(id),
            "sprint_moved",
            None,
            Some(&Value::from(seq)),
            Some(&Value::String("backlog".to_owned())),
        )?;
    }
    insert_event(transaction, operation, None, Some(id), "sprint_snapshot", None, Some(&snapshot), None)?;
    insert_event(
        transaction,
        operation,
        None,
        Some(id),
        "sprint_deleted",
        None,
        Some(&Value::String(stored.name.clone())),
        None,
    )?;
    transaction.execute("DELETE FROM sprint_issues WHERE sprint_id=?1", [id])?;
    transaction.execute("DELETE FROM sprints WHERE id=?1", [id])?;
    transaction.execute(
        "INSERT OR IGNORE INTO tombstones(entity_uid,hlc,kind) VALUES (?1,?2,'sprint')",
        params![operation.target.to_string(), operation.hlc.to_string()],
    )?;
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
             LEFT JOIN issues i ON i.uid=t.issue_uid
             WHERE t.sprint_uid=?1
             ORDER BY t.tag",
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
        if let Some(removed) = removed {
            if sprint_member_is_retracted(transaction, &tag)? {
                transaction.execute("DELETE FROM sprint_issues WHERE tag=?1", [&tag])?;
            } else {
                transaction.execute(
                    "UPDATE sprint_issues SET removed_at=?2 WHERE tag=?1 AND removed_at IS NULL",
                    params![tag, hlc_wall_timestamp(&removed)?],
                )?;
            }
        } else {
            transaction.execute(
                "INSERT OR IGNORE INTO sprint_issues(sprint_id,issue_key,added_at,removed_at,tag)
                 VALUES (?1,?2,'1970-01-01T00:00:00.000Z',NULL,?3)",
                params![sprint_id, key, tag],
            )?;
        }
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
    let before = view_snapshot(transaction, operation.target)?;
    let name = definition
        .get("name")
        .and_then(Value::as_str)
        .map_or_else(|| operation.target.to_string(), str::to_owned);
    let text = serde_json::to_string(definition)?;
    let at = operation_timestamp(transaction, operation)?;
    transaction.execute(
        "INSERT INTO views(project_key,name,definition,created_at,updated_at,uid) VALUES (?1,?2,?3,?4,?4,?5)
         ON CONFLICT(uid) DO UPDATE SET project_key=excluded.project_key,name=excluded.name,definition=excluded.definition,updated_at=excluded.updated_at",
        params![project, name, text, at, operation.target.to_string()],
    )?;
    let after = view_snapshot(transaction, operation.target)?.ok_or_else(|| AppError::Internal("view vanished after put".to_owned()))?;
    insert_event(
        transaction,
        operation,
        None,
        None,
        "view_snapshot",
        Some(&after.0.to_string()),
        before.as_ref().map(|(_, snapshot)| snapshot),
        Some(&after.1),
    )?;
    Ok(ApplyOutcome::Applied)
}

fn view_snapshot(transaction: &Transaction<'_>, uid: EntityUid) -> AppResult<Option<(i64, Value)>> {
    let row = transaction
        .query_row(
            "SELECT id,project_key,name,definition,created_at,updated_at FROM views WHERE uid=?1",
            [uid.to_string()],
            |row| {
                Ok(StoredViewSnapshot {
                    id: row.get(0)?,
                    project: row.get(1)?,
                    name: row.get(2)?,
                    definition: row.get(3)?,
                    created: row.get(4)?,
                    updated: row.get(5)?,
                })
            },
        )
        .optional()?;
    row.map(|row| Ok((row.id, Value::String(serde_json::to_string(&row)?)))).transpose()
}

fn apply_recur_put(transaction: &Transaction<'_>, operation: &Op, definition: &Value) -> AppResult<ApplyOutcome> {
    let Some(project) = definition_project_key(transaction, definition)? else {
        return Ok(ApplyOutcome::Pending);
    };
    if !set_clock_if_newer(transaction, operation.target, "definition", operation.hlc)? {
        return Ok(ApplyOutcome::Applied);
    }
    let before = recur_snapshot(transaction, operation.target)?;
    let complete = [
        "name",
        "summary_template",
        "issue_type",
        "description_template",
        "frequency",
        "first_date",
    ]
    .into_iter()
    .all(|field| definition.get(field).and_then(Value::as_str).is_some());
    if !complete {
        let name = definition
            .get("name")
            .and_then(Value::as_str)
            .map_or_else(|| operation.target.to_string(), str::to_owned);
        let at = operation_timestamp(transaction, operation)?;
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
        if !group_has_event(transaction, operation, "issue_type_renamed")? {
            insert_recur_snapshot_event(transaction, operation, before, recur_snapshot(transaction, operation.target)?)?;
        }
        return Ok(ApplyOutcome::Applied);
    }
    let name = required_definition_str(definition, "name")?;
    let summary_template = required_definition_str(definition, "summary_template")?;
    let issue_type = required_definition_str(definition, "issue_type")?;
    let description_template = required_definition_str(definition, "description_template")?;
    let frequency = required_definition_str(definition, "frequency")?;
    let first_date = required_definition_str(definition, "first_date")?;
    let parent = match definition.get("parent").and_then(Value::as_str) {
        Some(uid) => {
            let uid = uid
                .parse()
                .map_err(|error| AppError::Invalid(format!("invalid recurrence parent uid {uid}: {error}")))?;
            let Some(key) = issue_key(transaction, uid)? else {
                return Ok(ApplyOutcome::Pending);
            };
            Some(key)
        }
        None => None,
    };
    let labels = definition.get("labels").cloned().unwrap_or_else(|| Value::Array(Vec::new()));
    let interval = definition.get("interval").and_then(Value::as_i64).unwrap_or(1);
    let weekday = definition
        .get("weekday")
        .and_then(Value::as_u64)
        .map(i64::try_from)
        .transpose()
        .map_err(|_| AppError::Invalid("recurrence weekday is outside the supported range".to_owned()))?;
    let month_day = definition
        .get("month_day")
        .and_then(Value::as_u64)
        .map(i64::try_from)
        .transpose()
        .map_err(|_| AppError::Invalid("recurrence month day is outside the supported range".to_owned()))?;
    let duration_days = definition.get("duration_days").and_then(Value::as_i64).unwrap_or(1);
    let horizon_days = definition.get("horizon_days").and_then(Value::as_i64).unwrap_or(14);
    let paused = definition.get("paused").and_then(Value::as_bool).unwrap_or(false);
    let at = operation_timestamp(transaction, operation)?;
    transaction.execute(
        "INSERT INTO recur_rules(
           project_key,name,summary_template,issue_type,parent_key,priority,labels,description_template,
           story_points,frequency,interval,weekday,month_day,duration_days,first_date,until_date,
           horizon_days,paused,created_at,updated_at,uid,sync_definition
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?19,?20,?21)
         ON CONFLICT(uid) DO UPDATE SET project_key=excluded.project_key,name=excluded.name,
           summary_template=excluded.summary_template,issue_type=excluded.issue_type,parent_key=excluded.parent_key,
           priority=excluded.priority,labels=excluded.labels,description_template=excluded.description_template,
           story_points=excluded.story_points,frequency=excluded.frequency,interval=excluded.interval,
           weekday=excluded.weekday,month_day=excluded.month_day,duration_days=excluded.duration_days,
           first_date=excluded.first_date,until_date=excluded.until_date,horizon_days=excluded.horizon_days,
           paused=excluded.paused,updated_at=excluded.updated_at,sync_definition=excluded.sync_definition",
        params![
            project,
            name,
            summary_template,
            issue_type,
            parent,
            definition.get("priority").and_then(Value::as_str),
            serde_json::to_string(&labels)?,
            description_template,
            definition.get("story_points").and_then(Value::as_f64),
            frequency,
            interval,
            weekday,
            month_day,
            duration_days,
            first_date,
            definition.get("until_date").and_then(Value::as_str),
            horizon_days,
            i64::from(paused),
            at,
            operation.target.to_string(),
            serde_json::to_string(definition)?,
        ],
    )?;
    materialize_occurrences_for_rule(transaction, operation.target)?;
    let after = recur_snapshot(transaction, operation.target)?;
    if !group_has_event(transaction, operation, "issue_type_renamed")? {
        insert_recur_snapshot_event(transaction, operation, before, after)?;
    }
    Ok(ApplyOutcome::Applied)
}

fn insert_recur_snapshot_event(
    transaction: &Transaction<'_>,
    operation: &Op,
    before: Option<(i64, Value)>,
    after: Option<(i64, Value)>,
) -> AppResult<()> {
    let id = before
        .as_ref()
        .or(after.as_ref())
        .map(|value| value.0)
        .ok_or_else(|| AppError::Internal("recurrence snapshot event has no state".to_owned()))?;
    insert_event(
        transaction,
        operation,
        None,
        None,
        "recur_rule_snapshot",
        Some(&id.to_string()),
        before.as_ref().map(|value| &value.1),
        after.as_ref().map(|value| &value.1),
    )
}

fn required_definition_str<'a>(definition: &'a Value, field: &str) -> AppResult<&'a str> {
    definition
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::Invalid(format!("recurrence definition has no {field}")))
}

fn recur_snapshot(transaction: &Transaction<'_>, uid: EntityUid) -> AppResult<Option<(i64, Value)>> {
    let rule = transaction
        .query_row(
            "SELECT id,project_key,name,summary_template,issue_type,parent_key,priority,labels,
             description_template,story_points,frequency,interval,weekday,month_day,duration_days,
             first_date,until_date,horizon_days,paused,created_at,updated_at FROM recur_rules WHERE uid=?1",
            [uid.to_string()],
            |row| {
                let labels: String = row.get(7)?;
                let labels = serde_json::from_str(&labels)
                    .map_err(|error| rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, Box::new(error)))?;
                Ok(RecurRule {
                    id: row.get(0)?,
                    project: row.get(1)?,
                    name: row.get(2)?,
                    summary_template: row.get(3)?,
                    issue_type: row.get(4)?,
                    parent: row.get(5)?,
                    priority: row.get(6)?,
                    labels,
                    description_template: row.get(8)?,
                    story_points: row.get(9)?,
                    frequency: row.get(10)?,
                    interval: row.get(11)?,
                    weekday: row.get(12)?,
                    month_day: row.get(13)?,
                    duration_days: row.get(14)?,
                    first_date: row.get(15)?,
                    until_date: row.get(16)?,
                    horizon_days: row.get(17)?,
                    paused: row.get::<_, i64>(18)? != 0,
                    created: row.get(19)?,
                    updated: row.get(20)?,
                })
            },
        )
        .optional()?;
    let Some(rule) = rule else { return Ok(None) };
    let occurrences = transaction
        .prepare(
            "SELECT rule_id,occurrence_date,seq,issue_key,created_at FROM recur_occurrences
             WHERE rule_id=?1 ORDER BY occurrence_date",
        )?
        .query_map([rule.id], |row| {
            Ok(StoredOccurrence {
                rule_id: row.get(0)?,
                occurrence_date: row.get(1)?,
                seq: row.get(2)?,
                issue_key: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let id = rule.id;
    Ok(Some((
        id,
        Value::String(serde_json::to_string(&StoredRuleSnapshot { rule, occurrences })?),
    )))
}

fn apply_recur_delete(transaction: &Transaction<'_>, operation: &Op) -> AppResult<ApplyOutcome> {
    if !set_clock_if_newer(transaction, operation.target, "definition", operation.hlc)? {
        return Ok(ApplyOutcome::Applied);
    }
    let before = recur_snapshot(transaction, operation.target)?;
    transaction.execute("DELETE FROM recur_rules WHERE uid=?1", [operation.target.to_string()])?;
    if let Some((id, snapshot)) = before {
        insert_event(
            transaction,
            operation,
            None,
            None,
            "recur_rule_snapshot",
            Some(&id.to_string()),
            Some(&snapshot),
            None,
        )?;
    }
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
        let view_before = (table == "views")
            .then(|| view_snapshot(transaction, operation.target))
            .transpose()?
            .flatten();
        transaction.execute(&format!("DELETE FROM {table} WHERE uid=?1"), [operation.target.to_string()])?;
        if let Some((id, snapshot)) = view_before {
            insert_event(
                transaction,
                operation,
                None,
                None,
                "view_snapshot",
                Some(&id.to_string()),
                Some(&snapshot),
                None,
            )?;
        }
    }
    Ok(ApplyOutcome::Applied)
}

fn apply_recur_occur(transaction: &Transaction<'_>, operation: &Op, date: &str, issue: EntityUid) -> AppResult<ApplyOutcome> {
    transaction.execute(
        "INSERT INTO occurrence_claims(rule_uid,date,issue_uid,hlc) VALUES (?1,?2,?3,?4)
         ON CONFLICT(rule_uid,date,issue_uid) DO UPDATE SET hlc=MIN(hlc,excluded.hlc)",
        params![operation.target.to_string(), date, issue.to_string(), operation.hlc.to_string()],
    )?;
    let rule_id = transaction
        .query_row("SELECT id FROM recur_rules WHERE uid=?1", [operation.target.to_string()], |row| {
            row.get::<_, i64>(0)
        })
        .optional()?;
    let issue_key = issue_key(transaction, issue)?;
    let (Some(rule_id), Some(issue_key)) = (rule_id, issue_key) else {
        return Ok(ApplyOutcome::Applied);
    };
    materialize_occurrences_for_rule(transaction, operation.target)?;
    insert_event(
        transaction,
        operation,
        Some(&issue_key),
        None,
        "recur_occurrence_created",
        Some(&rule_id.to_string()),
        None,
        Some(&Value::String(date.to_owned())),
    )?;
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

fn touch_issue(transaction: &Transaction<'_>, uid: EntityUid, incoming: &str) -> AppResult<()> {
    let current: String = transaction.query_row("SELECT updated_at FROM issues WHERE uid=?1", [uid.to_string()], |row| row.get(0))?;
    if incoming > current.as_str() {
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
                operation_timestamp(transaction, operation)?,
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
            operation_timestamp(transaction, operation)?,
            operation.actor,
            issue_key,
            sprint_id,
            kind,
            field,
            old.and_then(event_value),
            new.and_then(event_value),
            operation_id,
            operation.id.to_string()
        ],
    )?;
    Ok(())
}

fn event_value(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => value.as_f64().map(crate::text::format_points).or_else(|| Some(value.to_string())),
        _ => Some(value.to_string()),
    }
}

fn operation_kind(operation: &Operation) -> &'static str {
    match operation {
        Operation::IssueCreate { .. } => "create",
        Operation::IssueSet { fields } if fields.contains_key("status") => "transition",
        Operation::IssueSet { .. } => "edit",
        Operation::IssueRekey { .. } => "issue.rekey",
        Operation::LabelAdd { .. } => "label.add",
        Operation::LabelRemove { .. } => "label.remove",
        Operation::CommentAdd { .. } => "comment",
        Operation::CommentEdit { .. } => "comment.edit",
        Operation::CommentDelete => "comment.delete",
        Operation::LinkAdd { .. } => "link",
        Operation::LinkRemove { .. } => "unlink",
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
        Operation::ProjectSet { .. } => "project",
    }
}

fn refresh_operation_metadata(transaction: &Transaction<'_>, operation: &Op) -> AppResult<()> {
    let id: Option<i64> = transaction
        .query_row("SELECT id FROM operations WHERE group_id=?1", [operation.group.to_string()], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(id) = id else { return Ok(()) };
    let (kind, summary) = match &operation.action {
        Operation::IssueCreate { .. } => {
            let key = issue_key(transaction, operation.target)?.unwrap_or_else(|| operation.target.to_string());
            ("create", format!("create {key}"))
        }
        Operation::IssueSet { fields } if fields.contains_key("status") => {
            if group_has_event(transaction, operation, "issue_type_renamed")? {
                return Ok(());
            }
            let key = issue_key(transaction, operation.target)?.unwrap_or_else(|| operation.target.to_string());
            let status = fields.get("status").and_then(Value::as_str).unwrap_or_default();
            let count: i64 = transaction.query_row("SELECT COUNT(*) FROM events WHERE operation_id=?1 AND kind='transitioned'", [id], |row| {
                row.get(0)
            })?;
            let suffix = if count > 1 {
                format!(" (+{} children)", count - 1)
            } else {
                String::new()
            };
            ("transition", format!("transition {key} → {status}{suffix}"))
        }
        Operation::IssueSet { .. } | Operation::LabelAdd { .. } | Operation::LabelRemove { .. } => {
            if group_has_event(transaction, operation, "issue_type_renamed")? {
                return Ok(());
            }
            let key = issue_key(transaction, operation.target)?.unwrap_or_else(|| operation.target.to_string());
            ("edit", format!("edit {key}"))
        }
        Operation::CommentAdd { issue, .. } => {
            let key = issue_key(transaction, *issue)?.unwrap_or_else(|| issue.to_string());
            ("comment", format!("comment {key}"))
        }
        Operation::ProjectSet { fields } => {
            let key = project_key(transaction, &operation.target.to_string())?
                .unwrap_or_else(|| fields.get("key").and_then(Value::as_str).unwrap_or_default().to_owned());
            let event = transaction
                .query_row(
                    "SELECT kind,field,old_value,new_value FROM events WHERE operation_id=?1 ORDER BY id DESC LIMIT 1",
                    [id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<String>>(1)?,
                            row.get::<_, Option<String>>(2)?,
                            row.get::<_, Option<String>>(3)?,
                        ))
                    },
                )
                .optional()?;
            match event {
                Some((kind, _, _, Some(new))) if kind == "project_created" => ("project", format!("project create {new}")),
                Some((kind, _, Some(old), Some(new))) if kind == "project_renamed" => ("project_rename", format!("project rename {old} → {new}")),
                Some((kind, _, _, Some(new))) if kind == "issue_type_added" => ("issue_type", format!("issue type add {key} {new}")),
                Some((kind, _, Some(old), Some(new))) if kind == "issue_type_renamed" => {
                    ("issue_type", format!("issue type rename {key} {old} → {new}"))
                }
                Some((kind, Some(field), _, new)) if kind == "project_configured" => {
                    let summary = match (field.as_str(), new.as_deref()) {
                        ("status", Some(status)) => format!("project add status {key} {status}"),
                        ("transition", Some(status)) => format!("project allow transition {key} → {status}"),
                        ("transition", None) => format!("project clear workflow {key}"),
                        _ => format!("project configure {key}"),
                    };
                    ("project_config", summary)
                }
                _ => return Ok(()),
            }
        }
        Operation::ViewPut { definition } => {
            let name = definition.get("name").and_then(Value::as_str).unwrap_or_default();
            let event = transaction
                .query_row(
                    "SELECT old_value,new_value FROM events WHERE operation_id=?1 AND kind='view_snapshot' ORDER BY id DESC LIMIT 1",
                    [id],
                    |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?)),
                )
                .optional()?;
            let Some(event) = event else { return Ok(()) };
            let old_name = event
                .0
                .as_deref()
                .and_then(|value| serde_json::from_str::<StoredViewSnapshot>(value).ok())
                .map(|snapshot| snapshot.name);
            let kind = match old_name.as_deref() {
                None => "view_save",
                Some(old) if old != name => "view_rename",
                Some(_) => "view_overwrite",
            };
            (kind, format!("view {name}"))
        }
        Operation::ViewDelete => ("view_delete", "view delete".to_owned()),
        Operation::SprintCreate { fields, .. } => {
            let name = fields.get("name").and_then(Value::as_str).unwrap_or_default();
            ("sprint_create", format!("sprint create {name}"))
        }
        Operation::SprintSet { fields } if fields.get("state").and_then(Value::as_str) == Some("active") => {
            ("sprint_start", "sprint start".to_owned())
        }
        Operation::SprintSet { fields } if fields.get("state").and_then(Value::as_str) == Some("closed") => {
            ("sprint_complete", "sprint complete".to_owned())
        }
        Operation::SprintSet { .. } => ("sprint_edit", "sprint edit".to_owned()),
        Operation::SprintMemberAdd { .. } => ("sprint_add", "sprint add".to_owned()),
        Operation::SprintMemberRemove { .. } => {
            let current: String = transaction.query_row("SELECT kind FROM operations WHERE id=?1", [id], |row| row.get(0))?;
            if matches!(current.as_str(), "sprint_add" | "sprint_complete") {
                return Ok(());
            }
            ("sprint_remove", "sprint remove".to_owned())
        }
        Operation::SprintDelete => ("sprint_delete", "sprint delete".to_owned()),
        Operation::RecurPut { .. } => {
            let event = transaction
                .query_row(
                    "SELECT old_value,new_value FROM events WHERE operation_id=?1 AND kind='recur_rule_snapshot' ORDER BY id DESC LIMIT 1",
                    [id],
                    |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?)),
                )
                .optional()?;
            let Some(event) = event else { return Ok(()) };
            let old = event
                .0
                .as_deref()
                .and_then(|value| serde_json::from_str::<StoredRuleSnapshot>(value).ok());
            let new = event
                .1
                .as_deref()
                .and_then(|value| serde_json::from_str::<StoredRuleSnapshot>(value).ok())
                .ok_or_else(|| AppError::Internal("recur.put has no resulting snapshot".to_owned()))?;
            let (kind, verb) = match old.as_ref() {
                None => ("recur_add", "recur add"),
                Some(old) if old.rule.paused != new.rule.paused && new.rule.paused => ("recur_pause", "recur_pause"),
                Some(old) if old.rule.paused != new.rule.paused => ("recur_resume", "recur_resume"),
                Some(_) => ("recur_edit", "recur edit"),
            };
            (kind, format!("{verb} {} {}", new.rule.project, new.rule.name))
        }
        Operation::RecurDelete => {
            let old: Option<Option<String>> = transaction
                .query_row(
                    "SELECT old_value FROM events WHERE operation_id=?1 AND kind='recur_rule_snapshot' ORDER BY id DESC LIMIT 1",
                    [id],
                    |row| row.get(0),
                )
                .optional()?;
            let Some(old) = old else { return Ok(()) };
            let old = old
                .as_deref()
                .and_then(|value| serde_json::from_str::<StoredRuleSnapshot>(value).ok())
                .ok_or_else(|| AppError::Internal("recur.delete has no prior snapshot".to_owned()))?;
            ("recur_remove", format!("recur remove {} {}", old.rule.project, old.rule.name))
        }
        Operation::RecurOccur { date, .. } => ("recur_run", format!("recur run {date}")),
        _ => return Ok(()),
    };
    transaction.execute("UPDATE operations SET kind=?2,summary=?3 WHERE id=?1", params![id, kind, summary])?;
    Ok(())
}

fn explicit_operation_timestamp(operation: &Op) -> Option<&str> {
    match &operation.action {
        Operation::IssueCreate { fields, .. }
        | Operation::IssueSet { fields }
        | Operation::SprintCreate { fields, .. }
        | Operation::SprintSet { fields } => fields.get("$at").and_then(Value::as_str),
        _ => None,
    }
}

fn operation_timestamp(transaction: &Transaction<'_>, operation: &Op) -> AppResult<String> {
    if let Some(at) = explicit_operation_timestamp(operation) {
        return Ok(at.to_owned());
    }
    if let Some(at) = transaction
        .query_row("SELECT at FROM operations WHERE group_id=?1", [operation.group.to_string()], |row| {
            row.get(0)
        })
        .optional()?
    {
        return Ok(at);
    }
    timestamp(operation.hlc.wall_ms)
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
