//! Project and workflow configuration persistence.

use std::collections::BTreeMap;

use rusqlite::{OptionalExtension as _, TransactionBehavior, params};
use serde::Serialize;
use serde_json::{Value, json};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::model::REQUIRED_FIELD_ORDER;
use crate::sync::Operation;

use super::Store;
use super::oplog::{OpGroup, append_apply_commit};

#[derive(Debug, Serialize)]
pub struct ProjectView {
    pub schema: &'static str,
    pub key: String,
    pub name: String,
    pub next_seq: i64,
    pub issue_types: Vec<IssueTypeView>,
    pub statuses: Vec<StatusView>,
    pub priorities: Vec<PriorityView>,
    pub transitions: Vec<TransitionView>,
    pub required_fields: Vec<RequiredFieldView>,
}

#[derive(Debug, Serialize)]
pub struct IssueTypeView {
    pub name: String,
    pub hierarchy: i64,
    pub aliases: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct StatusView {
    pub name: String,
    pub category: String,
    pub position: i64,
    pub pinned: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct PriorityView {
    pub name: String,
    pub position: i64,
}

#[derive(Debug, Serialize)]
pub struct PriorityList {
    pub schema: &'static str,
    pub project: String,
    pub priorities: Vec<PriorityView>,
}

#[derive(Debug, Serialize)]
pub struct TransitionView {
    pub from: Option<String>,
    pub to: String,
    pub name: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RequiredFieldView {
    #[serde(rename = "type")]
    pub issue_type: String,
    pub field: String,
}

#[derive(Debug, Serialize)]
pub struct ProjectList {
    pub schema: &'static str,
    pub projects: Vec<ProjectSummary>,
}

#[derive(Debug, Serialize)]
pub struct ProjectSummary {
    pub key: String,
    pub name: String,
    pub next_seq: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProjectRenamePreview {
    pub schema: &'static str,
    pub project: String,
    pub issues: usize,
    pub sprints: usize,
    pub comments: usize,
    pub labels: usize,
    pub links: usize,
    pub events: usize,
}

#[derive(Debug, Serialize)]
pub struct ProjectRenamed {
    pub schema: &'static str,
    pub old: String,
    pub new: String,
    pub name: String,
    pub issues: usize,
    pub sprints: usize,
    pub comments: usize,
    pub labels: usize,
    pub links: usize,
    pub events: usize,
}

impl Store {
    pub fn create_project(&mut self, key: &str, name: &str, actor: &str) -> AppResult<ProjectView> {
        validate_project_key(key)?;
        if name.trim().is_empty() {
            return Err(AppError::Invalid("project name must not be empty".to_owned()));
        }
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if transaction
            .query_row(
                "SELECT 1 FROM projects WHERE key = ?1 UNION ALL SELECT 1 FROM project_aliases WHERE alias = ?1 LIMIT 1",
                [key],
                |_| Ok(()),
            )
            .optional()?
            .is_some()
        {
            return Err(AppError::Invalid(format!("project {key} already exists")));
        }
        let mut fields = BTreeMap::<String, Value>::new();
        fields.insert("key".to_owned(), json!(key));
        fields.insert("name".to_owned(), json!(name));
        fields.insert("aliases".to_owned(), json!([]));
        fields.insert(
            "issue_types".to_owned(),
            json!([
                {"name":"Epic","hierarchy":1,"position":0},
                {"name":"Task","hierarchy":0,"position":1},
                {"name":"Bug","hierarchy":0,"position":2},
                {"name":"Subtask","hierarchy":-1,"position":3}
            ]),
        );
        fields.insert(
            "issue_type_aliases".to_owned(),
            json!({"エピック":"Epic","タスク":"Task","バグ":"Bug","サブタスク":"Subtask","Sub-task":"Subtask"}),
        );
        fields.insert(
            "statuses".to_owned(),
            json!([
                {"name":"To Do","category":"new","position":0,"pinned":false},
                {"name":"In Progress","category":"indeterminate","position":1,"pinned":false},
                {"name":"Done","category":"done","position":2,"pinned":false}
            ]),
        );
        fields.insert(
            "priorities".to_owned(),
            json!([
                {"name":"Highest","position":0},
                {"name":"High","position":1},
                {"name":"Medium","position":2},
                {"name":"Low","position":3},
                {"name":"Lowest","position":4}
            ]),
        );
        fields.insert("transitions".to_owned(), json!([]));
        fields.insert("required_fields".to_owned(), json!([]));
        let mut group = OpGroup::new(&transaction, actor, now)?;
        let uid = group.new_entity();
        group.push(uid, Operation::ProjectSet { fields });
        let operations = group.finish("project", format!("project create {key}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.project(key)
    }

    pub fn project(&self, key: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let (name, next_seq) = self
            .connection
            .query_row("SELECT name, next_seq FROM projects WHERE key = ?1", [&key], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("project {key}")))?;
        let mut types_statement = self
            .connection
            .prepare("SELECT name, hierarchy FROM issue_types WHERE project_key = ?1 ORDER BY position, name")?;
        let issue_types = types_statement
            .query_map([&key], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?
            .map(|result| {
                let (type_name, hierarchy) = result?;
                let mut alias_statement = self
                    .connection
                    .prepare("SELECT alias FROM issue_type_aliases WHERE project_key = ?1 AND type_name = ?2 ORDER BY alias")?;
                let aliases = alias_statement
                    .query_map(params![key, type_name], |row| row.get(0))?
                    .collect::<Result<Vec<String>, _>>()?;
                Ok(IssueTypeView {
                    name: type_name,
                    hierarchy,
                    aliases,
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        let mut status_statement = self
            .connection
            .prepare("SELECT name, category, position, pinned FROM statuses WHERE project_key = ?1 ORDER BY position, name")?;
        let statuses = status_statement
            .query_map([&key], |row| {
                Ok(StatusView {
                    name: row.get(0)?,
                    category: row.get(1)?,
                    position: row.get(2)?,
                    pinned: row.get::<_, i64>(3)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let priorities = priorities(&self.connection, &key)?;
        let mut transition_statement = self
            .connection
            .prepare("SELECT from_status, to_status, name FROM transitions WHERE project_key = ?1 ORDER BY id")?;
        let transitions = transition_statement
            .query_map([&key], |row| {
                Ok(TransitionView {
                    from: row.get(0)?,
                    to: row.get(1)?,
                    name: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut required_statement = self
            .connection
            .prepare("SELECT issue_type, field FROM required_fields WHERE project_key = ?1 ORDER BY issue_type, field")?;
        let required_fields = required_statement
            .query_map([&key], |row| {
                Ok(RequiredFieldView {
                    issue_type: row.get(0)?,
                    field: row.get(1)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ProjectView {
            schema: "rs-tickets.project/v1",
            key,
            name,
            next_seq,
            issue_types,
            statuses,
            priorities,
            transitions,
            required_fields,
        })
    }

    pub fn projects(&self) -> AppResult<ProjectList> {
        let mut statement = self.connection.prepare("SELECT key, name, next_seq FROM projects ORDER BY key")?;
        let projects = statement
            .query_map([], |row| {
                Ok(ProjectSummary {
                    key: row.get(0)?,
                    name: row.get(1)?,
                    next_seq: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ProjectList {
            schema: "rs-tickets.projects/v1",
            projects,
        })
    }

    pub fn priority_list(&self, key: &str) -> AppResult<PriorityList> {
        let project = self.resolve_project_key(key)?;
        Ok(PriorityList {
            schema: "rs-tickets.priorities/v1",
            priorities: priorities(&self.connection, &project)?,
            project,
        })
    }

    pub fn add_priority(&mut self, key: &str, name: &str, position: Option<i64>, actor: &str) -> AppResult<ProjectView> {
        if name.trim().is_empty() {
            return Err(AppError::Invalid("priority name must not be empty".to_owned()));
        }
        let key = self.resolve_project_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &key)?;
        if priority(&transaction, &key, name)?.is_some() {
            return Err(AppError::Invalid(format!("priority {name} already exists")));
        }
        let mut values = priorities_value(&transaction, &key)?;
        let index = priority_index(position, values.len())?;
        values.insert(index, json!({"name": name, "position": index}));
        normalize_positions(&mut values);
        write_project_fields(
            transaction,
            self.sink.as_mut(),
            ProjectCommand {
                actor,
                now,
                kind: "priority_config",
                summary: format!("project add priority {key} {name}"),
            },
            &key,
            BTreeMap::from([("priorities".to_owned(), Value::Array(values))]),
        )?;
        self.project(&key)
    }

    pub fn move_priority(&mut self, key: &str, name: &str, position: i64, actor: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(canonical) = priority(&transaction, &key, name)? else {
            return Err(AppError::Invalid(format!("priority {name} does not exist in {key}")));
        };
        let mut values = priorities_value(&transaction, &key)?;
        let old = values
            .iter()
            .position(|value| value.get("name").and_then(Value::as_str) == Some(canonical.as_str()))
            .ok_or_else(|| AppError::Internal(format!("priority {canonical} disappeared")))?;
        let value = values.remove(old);
        let index = priority_index(Some(position), values.len())?;
        values.insert(index, value);
        normalize_positions(&mut values);
        write_project_fields(
            transaction,
            self.sink.as_mut(),
            ProjectCommand {
                actor,
                now,
                kind: "priority_config",
                summary: format!("project move priority {key} {canonical}"),
            },
            &key,
            BTreeMap::from([("priorities".to_owned(), Value::Array(values))]),
        )?;
        self.project(&key)
    }

    pub fn priority_usage_counts(&self, key: &str, name: &str) -> AppResult<(i64, i64)> {
        let key = self.resolve_project_key(key)?;
        let canonical =
            priority(&self.connection, &key, name)?.ok_or_else(|| AppError::Invalid(format!("priority {name} does not exist in {key}")))?;
        let issues = self.connection.query_row(
            "SELECT COUNT(*) FROM issues WHERE project_key=?1 AND priority=?2",
            params![key, canonical],
            |row| row.get(0),
        )?;
        let rules = self.connection.query_row(
            "SELECT COUNT(*) FROM recur_rules WHERE project_key=?1 AND priority=?2",
            params![key, canonical],
            |row| row.get(0),
        )?;
        Ok((issues, rules))
    }

    pub fn remove_priority(&mut self, key: &str, name: &str, clear: bool, actor: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(canonical) = priority(&transaction, &key, name)? else {
            return Err(AppError::Invalid(format!("priority {name} does not exist in {key}")));
        };
        ensure_logged_project(&transaction, &key, "priorities")?;
        let issues: i64 = transaction.query_row(
            "SELECT COUNT(*) FROM issues WHERE project_key=?1 AND priority=?2",
            params![key, canonical],
            |row| row.get(0),
        )?;
        let rules: i64 = transaction.query_row(
            "SELECT COUNT(*) FROM recur_rules WHERE project_key=?1 AND priority=?2",
            params![key, canonical],
            |row| row.get(0),
        )?;
        if !clear && issues + rules > 0 {
            return Err(AppError::Invalid(format!(
                "priority {canonical} is used by {issues} issue(s), archived ones included, and {rules} recurring template(s) in {key}"
            )));
        }
        let mut values = priorities_value(&transaction, &key)?;
        values.retain(|value| value.get("name").and_then(Value::as_str) != Some(canonical.as_str()));
        normalize_positions(&mut values);
        let project_uid: crate::sync::EntityUid = transaction
            .query_row("SELECT uid FROM projects WHERE key=?1", [&key], |row| row.get::<_, String>(0))?
            .parse()
            .map_err(|error| AppError::Internal(format!("invalid project uid: {error}")))?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(
            project_uid,
            Operation::ProjectSet {
                fields: BTreeMap::from([("priorities".to_owned(), Value::Array(values))]),
            },
        );
        if clear {
            let issue_uids = transaction
                .prepare("SELECT uid FROM issues WHERE project_key=?1 AND priority=?2 ORDER BY uid")?
                .query_map(params![key, canonical], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            for uid in issue_uids {
                group.push(
                    uid.parse().map_err(|error| AppError::Internal(format!("invalid issue uid: {error}")))?,
                    Operation::IssueSet {
                        fields: BTreeMap::from([("priority".to_owned(), Value::Null)]),
                    },
                );
            }
            let definitions = transaction
                .prepare("SELECT uid,sync_definition FROM recur_rules WHERE project_key=?1 AND priority=?2 ORDER BY uid")?
                .query_map(params![key, canonical], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            for (uid, definition) in definitions {
                let mut definition: Value = serde_json::from_str(&definition)?;
                definition["priority"] = Value::Null;
                group.push(
                    uid.parse()
                        .map_err(|error| AppError::Internal(format!("invalid recurrence uid: {error}")))?,
                    Operation::RecurPut { definition },
                );
            }
        }
        let operations = group.finish("priority_config", format!("project remove priority {key} {canonical}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.project(&key)
    }

    pub fn set_required_fields(&mut self, key: &str, issue_type: &str, fields: &[String], required: bool, actor: &str) -> AppResult<ProjectView> {
        for field in fields {
            if !REQUIRED_FIELD_ORDER.contains(&field.as_str()) {
                return Err(AppError::Invalid(format!("unknown required field {field}")));
            }
        }
        let key = self.resolve_project_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &key)?;
        let canonical_type = resolve_issue_type(&transaction, &key, issue_type)?.0;
        let mut required_fields = required_fields_value(&transaction, &key)?;
        for field in fields {
            let value = json!({"issue_type":canonical_type,"field":field});
            if required {
                if !required_fields.contains(&value) {
                    required_fields.push(value);
                }
            } else {
                required_fields.retain(|entry| entry != &value);
            }
        }
        required_fields.sort_by_key(|value| value.to_string());
        write_project_fields(
            transaction,
            self.sink.as_mut(),
            ProjectCommand {
                actor,
                now,
                kind: "project_config",
                summary: format!("project configure {key}"),
            },
            &key,
            BTreeMap::from([("required_fields".to_owned(), Value::Array(required_fields))]),
        )?;
        self.project(&key)
    }

    pub fn add_status(&mut self, key: &str, name: &str, category: &str, pinned: bool, position: Option<i64>, actor: &str) -> AppResult<ProjectView> {
        if name.trim().is_empty() || !["new", "indeterminate", "done"].contains(&category) {
            return Err(AppError::Invalid("invalid status name or category".to_owned()));
        }
        let key = self.resolve_project_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &key)?;
        if status(&transaction, &key, name)?.is_some() {
            return Err(AppError::Invalid(format!("status {name} already exists")));
        }
        let position = match position {
            Some(value) => value,
            None => transaction.query_row(
                "SELECT COALESCE(MAX(position) + 1, 0) FROM statuses WHERE project_key = ?1",
                [&key],
                |row| row.get(0),
            )?,
        };
        let mut statuses = statuses_value(&transaction, &key)?;
        statuses.push(json!({"name":name,"category":category,"position":position,"pinned":pinned}));
        write_project_fields(
            transaction,
            self.sink.as_mut(),
            ProjectCommand {
                actor,
                now,
                kind: "project_config",
                summary: format!("project add status {key} {name}"),
            },
            &key,
            BTreeMap::from([("statuses".to_owned(), Value::Array(statuses))]),
        )?;
        self.project(&key)
    }

    /// Removes status `name` from the project by writing its status list without it, as one
    /// `project_config` operation. Refused while an issue (archived ones included) or a workflow
    /// rule uses the status, or when the project would be left without a `new` or a `done` status.
    /// The positions of the remaining statuses are kept; only their order matters.
    pub fn remove_status(&mut self, key: &str, name: &str, actor: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &key)?;
        let Some((name, category)) = status(&transaction, &key, name)? else {
            return Err(AppError::Invalid(format!("status {name} does not exist in {key}")));
        };
        // The status rows of a project that never received its key through the log (one from
        // before the operation log) are not rebuilt from its status list, so the write would not
        // remove the row.
        let managed = transaction
            .query_row(
                "SELECT 1 FROM project_values v JOIN projects p ON p.uid = v.entity_uid WHERE p.key = ?1 AND v.field = 'key'",
                [&key],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !managed {
            return Err(AppError::Invalid(format!(
                "project {key} predates the operation log; its statuses cannot be removed"
            )));
        }
        let used: i64 = transaction.query_row(
            "SELECT COUNT(*) FROM issues WHERE project_key = ?1 AND status = ?2",
            params![key, name],
            |row| row.get(0),
        )?;
        if used > 0 {
            return Err(AppError::Invalid(format!(
                "status {name} is used by {used} issue(s) in {key}, archived ones included"
            )));
        }
        let rules: i64 = transaction.query_row(
            "SELECT COUNT(*) FROM transitions WHERE project_key = ?1 AND (from_status = ?2 OR to_status = ?2)",
            params![key, name],
            |row| row.get(0),
        )?;
        if rules > 0 {
            return Err(AppError::Invalid(format!(
                "status {name} is named by {rules} workflow rule(s) in {key}; remove them first (rs-tickets workflow clear)"
            )));
        }
        let mut statuses = statuses_value(&transaction, &key)?;
        statuses.retain(|status| status.get("name").and_then(Value::as_str) != Some(name.as_str()));
        if matches!(category.as_str(), "new" | "done")
            && !statuses
                .iter()
                .any(|status| status.get("category").and_then(Value::as_str) == Some(category.as_str()))
        {
            return Err(AppError::Invalid(format!(
                "status {name} is the last status of category {category} in {key}; add another one first"
            )));
        }
        write_project_fields(
            transaction,
            self.sink.as_mut(),
            ProjectCommand {
                actor,
                now,
                kind: "project_config",
                summary: format!("project remove status {key} {name}"),
            },
            &key,
            BTreeMap::from([("statuses".to_owned(), Value::Array(statuses))]),
        )?;
        self.project(&key)
    }

    pub fn pin_status(&mut self, key: &str, name: &str, pinned: bool, actor: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_status(&transaction, &key, name)?;
        let mut statuses = statuses_value(&transaction, &key)?;
        let mut changed = false;
        for status in &mut statuses {
            if status.get("name").and_then(Value::as_str) == Some(name) && status.get("pinned").and_then(Value::as_bool) != Some(pinned) {
                status["pinned"] = Value::Bool(pinned);
                changed = true;
            }
        }
        let fields = changed.then(|| BTreeMap::from([("statuses".to_owned(), Value::Array(statuses))]));
        let command = ProjectCommand {
            actor,
            now,
            kind: "project_config",
            summary: format!("project pin status {key} {name}"),
        };
        write_optional_project_fields(transaction, self.sink.as_mut(), command, &key, fields)?;
        self.project(&key)
    }

    pub fn allow_transition(&mut self, key: &str, from: Option<&str>, to: &str, name: Option<&str>, actor: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_status(&transaction, &key, to)?;
        if let Some(from_status) = from {
            ensure_status(&transaction, &key, from_status)?;
        }
        let exists = transaction
            .query_row(
                "SELECT 1 FROM transitions WHERE project_key = ?1 AND from_status IS ?2 AND to_status = ?3 AND name IS ?4",
                params![key, from, to, name],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !exists {
            let mut transitions = transitions_value(&transaction, &key)?;
            transitions.push(json!({"from_status":from,"to_status":to,"name":name}));
            write_project_fields(
                transaction,
                self.sink.as_mut(),
                ProjectCommand {
                    actor,
                    now,
                    kind: "project_config",
                    summary: format!("project allow transition {key} → {to}"),
                },
                &key,
                BTreeMap::from([("transitions".to_owned(), Value::Array(transitions))]),
            )?;
        } else {
            transaction.commit()?;
        }
        self.project(&key)
    }

    pub fn clear_workflow(&mut self, key: &str, actor: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &key)?;
        let fields =
            (!transitions_value(&transaction, &key)?.is_empty()).then(|| BTreeMap::from([("transitions".to_owned(), Value::Array(Vec::new()))]));
        let command = ProjectCommand {
            actor,
            now,
            kind: "project_config",
            summary: format!("project clear workflow {key}"),
        };
        write_optional_project_fields(transaction, self.sink.as_mut(), command, &key, fields)?;
        self.project(&key)
    }

    pub fn resolve_project_key(&self, key: &str) -> AppResult<String> {
        resolve_project_key(&self.connection, key)
    }

    pub fn project_alias_target(&self, key: &str) -> AppResult<Option<String>> {
        self.connection
            .query_row("SELECT project_key FROM project_aliases WHERE alias = ?1", [key], |row| row.get(0))
            .optional()
            .map_err(AppError::from)
    }

    pub fn project_rename_counts(&self, old: &str) -> AppResult<ProjectRenamePreview> {
        let project = self.resolve_project_key(old)?;
        project_rename_counts(&self.connection, &project)
    }

    pub fn rename_project(&mut self, old: &str, new: &str, name: Option<&str>, actor: &str) -> AppResult<ProjectRenamed> {
        validate_project_key(new)?;
        if name.is_some_and(|value| value.trim().is_empty()) {
            return Err(AppError::Invalid("project name must not be empty".to_owned()));
        }
        let old = self.resolve_project_key(old)?;
        if old == new {
            return Err(AppError::Invalid(format!("project {new} already exists")));
        }
        let preview = project_rename_counts(&self.connection, &old)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let occupied = transaction
            .query_row(
                "SELECT 1 FROM projects WHERE key = ?1 UNION ALL SELECT 1 FROM project_aliases WHERE alias = ?1 LIMIT 1",
                [new],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if occupied {
            return Err(AppError::Invalid(format!("project {new} already exists or is a project alias")));
        }
        let project_name: String = transaction.query_row("SELECT name FROM projects WHERE key = ?1", [&old], |row| row.get(0))?;
        let project_name = name.unwrap_or(&project_name).to_owned();

        let uid_text: String = transaction.query_row("SELECT uid FROM projects WHERE key=?1", [&old], |row| row.get(0))?;
        let uid = uid_text
            .parse()
            .map_err(|error| AppError::Internal(format!("invalid project uid {uid_text}: {error}")))?;
        let mut aliases = transaction
            .query_row(
                "SELECT value FROM project_values WHERE entity_uid=?1 AND field='aliases'",
                [&uid_text],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(|value| serde_json::from_str::<Vec<String>>(&value))
            .transpose()?
            .unwrap_or_default();
        if !aliases.iter().any(|alias| alias == &old) {
            aliases.push(old.clone());
        }
        aliases.sort();
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(
            uid,
            Operation::ProjectSet {
                fields: BTreeMap::from([
                    ("key".to_owned(), Value::String(new.to_owned())),
                    ("name".to_owned(), Value::String(project_name.clone())),
                    ("aliases".to_owned(), json!(aliases)),
                ]),
            },
        );
        let operations = group.finish("project_rename", format!("project rename {old} → {new}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        Ok(ProjectRenamed {
            schema: "rs-tickets.project-renamed/v1",
            old,
            new: new.to_owned(),
            name: project_name,
            issues: preview.issues,
            sprints: preview.sprints,
            comments: preview.comments,
            labels: preview.labels,
            links: preview.links,
            events: preview.events,
        })
    }

    pub fn add_issue_type(&mut self, project: &str, name: &str, hierarchy: i64, position: Option<i64>, actor: &str) -> AppResult<ProjectView> {
        if name.trim().is_empty() || ![-1, 0, 1].contains(&hierarchy) {
            return Err(AppError::Invalid("invalid issue type name or hierarchy".to_owned()));
        }
        let project = self.resolve_project_key(project)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let occupied: i64 = transaction.query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM issue_types WHERE project_key = ?1 AND name = ?2 COLLATE NOCASE
                 UNION ALL
                 SELECT 1 FROM issue_type_aliases WHERE project_key = ?1 AND alias = ?2 COLLATE NOCASE
             )",
            params![project, name],
            |row| row.get(0),
        )?;
        if occupied != 0 {
            return Err(AppError::Invalid(format!("issue type or alias {name} already exists")));
        }
        let position = match position {
            Some(position) => position,
            None => transaction.query_row(
                "SELECT COALESCE(MAX(position) + 1, 0) FROM issue_types WHERE project_key = ?1",
                [&project],
                |row| row.get(0),
            )?,
        };
        let mut issue_types = issue_types_value(&transaction, &project)?;
        issue_types.push(json!({"name":name,"hierarchy":hierarchy,"position":position}));
        write_project_fields(
            transaction,
            self.sink.as_mut(),
            ProjectCommand {
                actor,
                now,
                kind: "issue_type",
                summary: format!("issue type add {project} {name}"),
            },
            &project,
            BTreeMap::from([("issue_types".to_owned(), Value::Array(issue_types))]),
        )?;
        self.project(&project)
    }

    pub fn rename_issue_type(&mut self, project: &str, old: &str, new: &str, actor: &str) -> AppResult<ProjectView> {
        if new.trim().is_empty() {
            return Err(AppError::Invalid("issue type name must not be empty".to_owned()));
        }
        let project = self.resolve_project_key(project)?;
        let (old, _) = resolve_issue_type(&self.connection, &project, old)?;
        if old == new {
            return Err(AppError::Invalid(format!("issue type {new} already exists")));
        }
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let occupied: i64 = transaction.query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM issue_types WHERE project_key = ?1 AND name = ?2 COLLATE NOCASE AND name <> ?3
                 UNION ALL
                 SELECT 1 FROM issue_type_aliases WHERE project_key = ?1 AND alias = ?2 COLLATE NOCASE AND type_name <> ?3
             )",
            params![project, new, old],
            |row| row.get(0),
        )?;
        if occupied != 0 {
            return Err(AppError::Invalid(format!("issue type or alias {new} already exists")));
        }
        let mut issue_types = issue_types_value(&transaction, &project)?;
        for value in &mut issue_types {
            if value.get("name").and_then(Value::as_str) == Some(old.as_str()) {
                value["name"] = Value::String(new.to_owned());
            }
        }
        let mut aliases = issue_type_aliases_value(&transaction, &project)?;
        let alias_object = aliases
            .as_object_mut()
            .ok_or_else(|| AppError::Internal("issue type aliases are not an object".to_owned()))?;
        alias_object.retain(|alias, _| !alias.eq_ignore_ascii_case(new));
        for value in alias_object.values_mut() {
            if value.as_str() == Some(old.as_str()) {
                *value = Value::String(new.to_owned());
            }
        }
        alias_object.insert(old.clone(), Value::String(new.to_owned()));
        let mut required_fields = required_fields_value(&transaction, &project)?;
        for value in &mut required_fields {
            if value.get("issue_type").and_then(Value::as_str) == Some(old.as_str()) {
                value["issue_type"] = Value::String(new.to_owned());
            }
        }
        let project_uid_text: String = transaction.query_row("SELECT uid FROM projects WHERE key=?1", [&project], |row| row.get(0))?;
        let project_uid = project_uid_text
            .parse()
            .map_err(|error| AppError::Internal(format!("invalid project uid {project_uid_text}: {error}")))?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(
            project_uid,
            Operation::ProjectSet {
                fields: BTreeMap::from([
                    ("issue_types".to_owned(), Value::Array(issue_types)),
                    ("issue_type_aliases".to_owned(), aliases),
                    ("required_fields".to_owned(), Value::Array(required_fields)),
                ]),
            },
        );
        let issue_uids = transaction
            .prepare("SELECT uid FROM issues WHERE project_key=?1 AND issue_type=?2 ORDER BY seq")?
            .query_map(params![project, old], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for uid in issue_uids {
            let uid = uid
                .parse()
                .map_err(|error| AppError::Internal(format!("invalid issue uid {uid}: {error}")))?;
            group.push(
                uid,
                Operation::IssueSet {
                    fields: BTreeMap::from([("issue_type".to_owned(), Value::String(new.to_owned()))]),
                },
            );
        }
        for (uid, definition) in super::recur::renamed_issue_type_definitions(&transaction, &project, &old, new)? {
            group.push(uid, Operation::RecurPut { definition });
        }
        let operations = group.finish("issue_type", format!("issue type rename {project} {old} → {new}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.project(&project)
    }
}

fn project_rename_counts(connection: &rusqlite::Connection, project: &str) -> AppResult<ProjectRenamePreview> {
    ensure_project(connection, project)?;
    let issues: i64 = connection.query_row("SELECT COUNT(*) FROM issues WHERE project_key = ?1", [project], |row| row.get(0))?;
    let sprints: i64 = connection.query_row("SELECT COUNT(*) FROM sprints WHERE project_key = ?1", [project], |row| row.get(0))?;
    let comments: i64 = connection.query_row(
        "SELECT COUNT(*) FROM comments c JOIN issues i ON i.key = c.issue_key WHERE i.project_key = ?1",
        [project],
        |row| row.get(0),
    )?;
    let labels: i64 = connection.query_row(
        "SELECT COUNT(*) FROM labels l JOIN issues i ON i.key = l.issue_key WHERE i.project_key = ?1",
        [project],
        |row| row.get(0),
    )?;
    let links: i64 = connection.query_row(
        "SELECT COUNT(*) FROM links l JOIN issues i ON i.key = l.source_key WHERE i.project_key = ?1",
        [project],
        |row| row.get(0),
    )?;
    let events: i64 = connection.query_row(
        "SELECT COUNT(*) FROM events e JOIN issues i ON i.key = e.issue_key WHERE i.project_key = ?1",
        [project],
        |row| row.get(0),
    )?;
    let to_usize = |value: i64| usize::try_from(value).map_err(|_| AppError::Internal("negative project rename count".to_owned()));
    Ok(ProjectRenamePreview {
        schema: "rs-tickets.project-rename-preview/v1",
        project: project.to_owned(),
        issues: to_usize(issues)?,
        sprints: to_usize(sprints)?,
        comments: to_usize(comments)?,
        labels: to_usize(labels)?,
        links: to_usize(links)?,
        events: to_usize(events)?,
    })
}

struct ProjectCommand<'a> {
    actor: &'a str,
    now: chrono::DateTime<chrono::Utc>,
    kind: &'a str,
    summary: String,
}

fn write_optional_project_fields(
    transaction: rusqlite::Transaction<'_>,
    sink: &mut dyn crate::sync::OpSink,
    command: ProjectCommand<'_>,
    project: &str,
    fields: Option<BTreeMap<String, Value>>,
) -> AppResult<()> {
    match fields {
        Some(fields) => write_project_fields(transaction, sink, command, project, fields),
        None => {
            transaction.commit()?;
            Ok(())
        }
    }
}

fn write_project_fields(
    transaction: rusqlite::Transaction<'_>,
    sink: &mut dyn crate::sync::OpSink,
    command: ProjectCommand<'_>,
    project: &str,
    fields: BTreeMap<String, Value>,
) -> AppResult<()> {
    let uid_text: String = transaction.query_row("SELECT uid FROM projects WHERE key=?1", [project], |row| row.get(0))?;
    let uid = uid_text
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid project uid {uid_text}: {error}")))?;
    let mut changed = BTreeMap::new();
    for (field, value) in fields {
        let current = transaction
            .query_row(
                "SELECT value FROM project_values WHERE entity_uid=?1 AND field=?2",
                params![uid_text, field],
                |row| row.get::<_, String>(0),
            )
            .optional()?
            .map(|value| serde_json::from_str::<Value>(&value))
            .transpose()?;
        if current.as_ref() != Some(&value) {
            changed.insert(field, value);
        }
    }
    if changed.is_empty() {
        transaction.commit()?;
        return Ok(());
    }
    let mut group = OpGroup::new(&transaction, command.actor, command.now)?;
    group.push(uid, Operation::ProjectSet { fields: changed });
    let operations = group.finish(command.kind, command.summary);
    append_apply_commit(transaction, sink, &operations)
}

pub(crate) fn statuses_value(connection: &rusqlite::Connection, project: &str) -> AppResult<Vec<Value>> {
    let mut statement = connection.prepare("SELECT name,category,position,pinned FROM statuses WHERE project_key=?1 ORDER BY position,name")?;
    Ok(statement
        .query_map([project], |row| {
            Ok(json!({
                "name":row.get::<_, String>(0)?,
                "category":row.get::<_, String>(1)?,
                "position":row.get::<_, i64>(2)?,
                "pinned":row.get::<_, i64>(3)? != 0
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn priorities_value(connection: &rusqlite::Connection, project: &str) -> AppResult<Vec<Value>> {
    let mut statement = connection.prepare("SELECT name,position FROM priorities WHERE project_key=?1 ORDER BY position,name")?;
    Ok(statement
        .query_map([project], |row| {
            Ok(json!({
                "name":row.get::<_, String>(0)?,
                "position":row.get::<_, i64>(1)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn priorities(connection: &rusqlite::Connection, project: &str) -> AppResult<Vec<PriorityView>> {
    let mut statement = connection.prepare("SELECT name,position FROM priorities WHERE project_key=?1 ORDER BY position,name")?;
    Ok(statement
        .query_map([project], |row| {
            Ok(PriorityView {
                name: row.get(0)?,
                position: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

fn priority_index(position: Option<i64>, len: usize) -> AppResult<usize> {
    let position = position.unwrap_or(i64::try_from(len).unwrap_or(i64::MAX));
    let index = usize::try_from(position).map_err(|_| AppError::Invalid("priority position must not be negative".to_owned()))?;
    if index > len {
        return Err(AppError::Invalid(format!("priority position must be between 0 and {len}")));
    }
    Ok(index)
}

fn normalize_positions(values: &mut [Value]) {
    for (position, value) in values.iter_mut().enumerate() {
        value["position"] = json!(position);
    }
}

fn ensure_logged_project(connection: &rusqlite::Connection, key: &str, field: &str) -> AppResult<()> {
    let managed = connection
        .query_row(
            "SELECT 1 FROM project_values v JOIN projects p ON p.uid=v.entity_uid WHERE p.key=?1 AND v.field='key'",
            [key],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if managed {
        Ok(())
    } else {
        Err(AppError::Invalid(format!(
            "project {key} predates the operation log; its {field} cannot be changed"
        )))
    }
}

pub(crate) fn transitions_value(connection: &rusqlite::Connection, project: &str) -> AppResult<Vec<Value>> {
    let mut statement = connection.prepare("SELECT from_status,to_status,name FROM transitions WHERE project_key=?1 ORDER BY id")?;
    Ok(statement
        .query_map([project], |row| {
            Ok(json!({
                "from_status":row.get::<_, Option<String>>(0)?,
                "to_status":row.get::<_, String>(1)?,
                "name":row.get::<_, Option<String>>(2)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn required_fields_value(connection: &rusqlite::Connection, project: &str) -> AppResult<Vec<Value>> {
    let mut statement = connection.prepare("SELECT issue_type,field FROM required_fields WHERE project_key=?1 ORDER BY issue_type,field")?;
    Ok(statement
        .query_map([project], |row| {
            Ok(json!({
                "issue_type":row.get::<_, String>(0)?,
                "field":row.get::<_, String>(1)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn issue_types_value(connection: &rusqlite::Connection, project: &str) -> AppResult<Vec<Value>> {
    let mut statement = connection.prepare("SELECT name,hierarchy,position FROM issue_types WHERE project_key=?1 ORDER BY position,name")?;
    Ok(statement
        .query_map([project], |row| {
            Ok(json!({
                "name":row.get::<_, String>(0)?,
                "hierarchy":row.get::<_, i64>(1)?,
                "position":row.get::<_, i64>(2)?
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(crate) fn issue_type_aliases_value(connection: &rusqlite::Connection, project: &str) -> AppResult<Value> {
    let mut statement = connection.prepare("SELECT alias,type_name FROM issue_type_aliases WHERE project_key=?1 ORDER BY alias")?;
    let rows = statement
        .query_map([project], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut aliases = serde_json::Map::new();
    for (alias, name) in rows {
        aliases.insert(alias, Value::String(name));
    }
    Ok(Value::Object(aliases))
}

pub(crate) fn resolve_project_key(connection: &rusqlite::Connection, key: &str) -> AppResult<String> {
    connection
        .query_row(
            "SELECT key FROM projects WHERE key = ?1
             UNION ALL
             SELECT project_key FROM project_aliases WHERE alias = ?1
             LIMIT 1",
            [key],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("project {key}")))
}

pub(crate) fn ensure_project(connection: &rusqlite::Connection, key: &str) -> AppResult<()> {
    if connection
        .query_row("SELECT 1 FROM projects WHERE key = ?1", [key], |_| Ok(()))
        .optional()?
        .is_some()
    {
        Ok(())
    } else {
        Err(AppError::NotFound(format!("project {key}")))
    }
}

pub(crate) fn resolve_issue_type(connection: &rusqlite::Connection, project: &str, value: &str) -> AppResult<(String, i64)> {
    connection
        .query_row(
            "SELECT it.name, it.hierarchy FROM issue_types it
             LEFT JOIN issue_type_aliases a ON a.project_key = it.project_key AND a.type_name = it.name
             WHERE it.project_key = ?1 AND (it.name = ?2 COLLATE NOCASE OR a.alias = ?2 COLLATE NOCASE)
             LIMIT 1",
            params![project, value],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::Invalid(format!("unknown issue type {value}")))
}

pub(crate) fn status(connection: &rusqlite::Connection, project: &str, name: &str) -> AppResult<Option<(String, String)>> {
    connection
        .query_row(
            "SELECT name, category FROM statuses WHERE project_key = ?1 AND name = ?2 COLLATE NOCASE",
            params![project, name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(AppError::from)
}

pub(crate) fn priority(connection: &rusqlite::Connection, project: &str, name: &str) -> AppResult<Option<String>> {
    connection
        .query_row(
            "SELECT name FROM priorities WHERE project_key=?1 AND name=?2 COLLATE NOCASE",
            params![project, name],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppError::from)
}

pub(crate) fn canonical_priority(connection: &rusqlite::Connection, project: &str, value: Option<&str>) -> AppResult<Option<String>> {
    let Some(value) = value else { return Ok(None) };
    if let Some(canonical) = priority(connection, project, value)? {
        return Ok(Some(canonical));
    }
    let allowed = priorities(connection, project)?
        .into_iter()
        .map(|priority| priority.name)
        .collect::<Vec<_>>();
    let allowed = if allowed.is_empty() {
        "none (the project priority list is empty)".to_owned()
    } else {
        allowed.join(", ")
    };
    Err(AppError::Invalid(format!(
        "priority {value} is not defined in project {project}; allowed priorities: {allowed}"
    )))
}

fn ensure_status(connection: &rusqlite::Connection, project: &str, name: &str) -> AppResult<(String, String)> {
    status(connection, project, name)?.ok_or_else(|| AppError::NotFound(format!("status {name}")))
}

fn validate_project_key(key: &str) -> AppResult<()> {
    let valid =
        !key.is_empty() && key.as_bytes()[0].is_ascii_uppercase() && key.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
    if valid {
        Ok(())
    } else {
        Err(AppError::Invalid(format!("invalid project key {key}")))
    }
}
