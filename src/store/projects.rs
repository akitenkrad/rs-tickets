//! Project and workflow configuration persistence.

use rusqlite::{OptionalExtension as _, TransactionBehavior, params};
use serde::Serialize;

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::model::REQUIRED_FIELD_ORDER;

use super::Store;

#[derive(Debug, Serialize)]
pub struct ProjectView {
    pub schema: &'static str,
    pub key: String,
    pub name: String,
    pub next_seq: i64,
    pub issue_types: Vec<IssueTypeView>,
    pub statuses: Vec<StatusView>,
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

impl Store {
    pub fn create_project(&mut self, key: &str, name: &str, actor: &str) -> AppResult<ProjectView> {
        validate_project_key(key)?;
        if name.trim().is_empty() {
            return Err(AppError::Invalid("project name must not be empty".to_owned()));
        }
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if transaction
            .query_row("SELECT 1 FROM projects WHERE key = ?1", [key], |_| Ok(()))
            .optional()?
            .is_some()
        {
            return Err(AppError::Invalid(format!("project {key} already exists")));
        }
        transaction.execute("INSERT INTO projects(key, name, created_at) VALUES (?1, ?2, ?3)", params![key, name, now])?;
        for (position, (type_name, hierarchy)) in [("Epic", 1), ("Task", 0), ("Bug", 0), ("Subtask", -1)].into_iter().enumerate() {
            transaction.execute(
                "INSERT INTO issue_types(project_key, name, hierarchy, position) VALUES (?1, ?2, ?3, ?4)",
                params![key, type_name, hierarchy, position as i64],
            )?;
        }
        for (alias, type_name) in [
            ("エピック", "Epic"),
            ("タスク", "Task"),
            ("バグ", "Bug"),
            ("サブタスク", "Subtask"),
            ("Sub-task", "Subtask"),
        ] {
            transaction.execute(
                "INSERT INTO issue_type_aliases(project_key, alias, type_name) VALUES (?1, ?2, ?3)",
                params![key, alias, type_name],
            )?;
        }
        for (position, (status, category)) in [("To Do", "new"), ("In Progress", "indeterminate"), ("Done", "done")]
            .into_iter()
            .enumerate()
        {
            transaction.execute(
                "INSERT INTO statuses(project_key, name, category, position) VALUES (?1, ?2, ?3, ?4)",
                params![key, status, category, position as i64],
            )?;
        }
        transaction.execute(
            "INSERT INTO events(at, actor, kind, field, new_value) VALUES (?1, ?2, 'project_created', 'project', ?3)",
            params![now, actor, key],
        )?;
        transaction.commit()?;
        self.project(key)
    }

    pub fn project(&self, key: &str) -> AppResult<ProjectView> {
        let (name, next_seq) = self
            .connection
            .query_row("SELECT name, next_seq FROM projects WHERE key = ?1", [key], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("project {key}")))?;
        let mut types_statement = self
            .connection
            .prepare("SELECT name, hierarchy FROM issue_types WHERE project_key = ?1 ORDER BY position, name")?;
        let issue_types = types_statement
            .query_map([key], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?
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
            .query_map([key], |row| {
                Ok(StatusView {
                    name: row.get(0)?,
                    category: row.get(1)?,
                    position: row.get(2)?,
                    pinned: row.get::<_, i64>(3)? != 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut transition_statement = self
            .connection
            .prepare("SELECT from_status, to_status, name FROM transitions WHERE project_key = ?1 ORDER BY id")?;
        let transitions = transition_statement
            .query_map([key], |row| {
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
            .query_map([key], |row| {
                Ok(RequiredFieldView {
                    issue_type: row.get(0)?,
                    field: row.get(1)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ProjectView {
            schema: "rs-tickets.project/v1",
            key: key.to_owned(),
            name,
            next_seq,
            issue_types,
            statuses,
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

    pub fn set_required_fields(&mut self, key: &str, issue_type: &str, fields: &[String], required: bool, actor: &str) -> AppResult<ProjectView> {
        for field in fields {
            if !REQUIRED_FIELD_ORDER.contains(&field.as_str()) {
                return Err(AppError::Invalid(format!("unknown required field {field}")));
            }
        }
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, key)?;
        let canonical_type = resolve_issue_type(&transaction, key, issue_type)?.0;
        for field in fields {
            let changed = if required {
                transaction.execute(
                    "INSERT OR IGNORE INTO required_fields(project_key, issue_type, field) VALUES (?1, ?2, ?3)",
                    params![key, canonical_type, field],
                )?
            } else {
                transaction.execute(
                    "DELETE FROM required_fields WHERE project_key = ?1 AND issue_type = ?2 AND field = ?3",
                    params![key, canonical_type, field],
                )?
            };
            if changed > 0 {
                transaction.execute(
                    "INSERT INTO events(at, actor, kind, field, old_value, new_value) VALUES (?1, ?2, 'project_configured', 'required_field', ?3, ?4)",
                    params![now, actor, if required { None } else { Some(field) }, if required { Some(field) } else { None }],
                )?;
            }
        }
        transaction.commit()?;
        self.project(key)
    }

    pub fn add_status(&mut self, key: &str, name: &str, category: &str, pinned: bool, position: Option<i64>, actor: &str) -> AppResult<ProjectView> {
        if name.trim().is_empty() || !["new", "indeterminate", "done"].contains(&category) {
            return Err(AppError::Invalid("invalid status name or category".to_owned()));
        }
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, key)?;
        if status(&transaction, key, name)?.is_some() {
            return Err(AppError::Invalid(format!("status {name} already exists")));
        }
        let position = match position {
            Some(value) => value,
            None => transaction.query_row(
                "SELECT COALESCE(MAX(position) + 1, 0) FROM statuses WHERE project_key = ?1",
                [key],
                |row| row.get(0),
            )?,
        };
        transaction.execute(
            "INSERT INTO statuses(project_key, name, category, position, pinned) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![key, name, category, position, i64::from(pinned)],
        )?;
        transaction.execute(
            "INSERT INTO events(at, actor, kind, field, new_value) VALUES (?1, ?2, 'project_configured', 'status', ?3)",
            params![now, actor, name],
        )?;
        transaction.commit()?;
        self.project(key)
    }

    pub fn pin_status(&mut self, key: &str, name: &str, pinned: bool, actor: &str) -> AppResult<ProjectView> {
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_status(&transaction, key, name)?;
        let changed = transaction.execute(
            "UPDATE statuses SET pinned = ?3 WHERE project_key = ?1 AND name = ?2 AND pinned <> ?3",
            params![key, name, i64::from(pinned)],
        )?;
        if changed > 0 {
            transaction.execute(
                "INSERT INTO events(at, actor, kind, field, old_value, new_value) VALUES (?1, ?2, 'project_configured', 'pinned', ?3, ?4)",
                params![now, actor, (!pinned).to_string(), pinned.to_string()],
            )?;
        }
        transaction.commit()?;
        self.project(key)
    }

    pub fn allow_transition(&mut self, key: &str, from: Option<&str>, to: &str, name: Option<&str>, actor: &str) -> AppResult<ProjectView> {
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_status(&transaction, key, to)?;
        if let Some(from_status) = from {
            ensure_status(&transaction, key, from_status)?;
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
            transaction.execute(
                "INSERT INTO transitions(project_key, from_status, to_status, name) VALUES (?1, ?2, ?3, ?4)",
                params![key, from, to, name],
            )?;
            transaction.execute(
                "INSERT INTO events(at, actor, kind, field, new_value) VALUES (?1, ?2, 'project_configured', 'transition', ?3)",
                params![now, actor, to],
            )?;
        }
        transaction.commit()?;
        self.project(key)
    }

    pub fn clear_workflow(&mut self, key: &str, actor: &str) -> AppResult<ProjectView> {
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, key)?;
        let changed = transaction.execute("DELETE FROM transitions WHERE project_key = ?1", [key])?;
        if changed > 0 {
            transaction.execute(
                "INSERT INTO events(at, actor, kind, field) VALUES (?1, ?2, 'project_configured', 'transition')",
                params![now, actor],
            )?;
        }
        transaction.commit()?;
        self.project(key)
    }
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
