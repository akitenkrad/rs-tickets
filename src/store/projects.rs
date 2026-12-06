//! Project and workflow configuration persistence.

use rusqlite::{OptionalExtension as _, TransactionBehavior, params};
use serde::Serialize;

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::model::REQUIRED_FIELD_ORDER;

use super::Store;
use super::operations::insert_operation;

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
        let now = clock::format_timestamp(clock::now()?);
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
        let operation_id = insert_operation(&transaction, &now, actor, "project", &format!("project create {key}"))?;
        transaction.execute(
            "INSERT INTO events(at, actor, kind, field, new_value, operation_id)
             VALUES (?1, ?2, 'project_created', 'project', ?3, ?4)",
            params![now, actor, key, operation_id],
        )?;
        transaction.commit()?;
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
        let key = self.resolve_project_key(key)?;
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &key)?;
        let canonical_type = resolve_issue_type(&transaction, &key, issue_type)?.0;
        let mut operation_id = None;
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
                let operation_id = match operation_id {
                    Some(value) => value,
                    None => {
                        let value = insert_operation(&transaction, &now, actor, "project_config", &format!("project configure {key}"))?;
                        operation_id = Some(value);
                        value
                    }
                };
                transaction.execute(
                    "INSERT INTO events(at, actor, kind, field, old_value, new_value, operation_id)
                     VALUES (?1, ?2, 'project_configured', 'required_field', ?3, ?4, ?5)",
                    params![
                        now,
                        actor,
                        if required { None } else { Some(field) },
                        if required { Some(field) } else { None },
                        operation_id
                    ],
                )?;
            }
        }
        transaction.commit()?;
        self.project(&key)
    }

    pub fn add_status(&mut self, key: &str, name: &str, category: &str, pinned: bool, position: Option<i64>, actor: &str) -> AppResult<ProjectView> {
        if name.trim().is_empty() || !["new", "indeterminate", "done"].contains(&category) {
            return Err(AppError::Invalid("invalid status name or category".to_owned()));
        }
        let key = self.resolve_project_key(key)?;
        let now = clock::format_timestamp(clock::now()?);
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
        transaction.execute(
            "INSERT INTO statuses(project_key, name, category, position, pinned) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![key, name, category, position, i64::from(pinned)],
        )?;
        let operation_id = insert_operation(&transaction, &now, actor, "project_config", &format!("project add status {key} {name}"))?;
        transaction.execute(
            "INSERT INTO events(at, actor, kind, field, new_value, operation_id)
             VALUES (?1, ?2, 'project_configured', 'status', ?3, ?4)",
            params![now, actor, name, operation_id],
        )?;
        transaction.commit()?;
        self.project(&key)
    }

    pub fn pin_status(&mut self, key: &str, name: &str, pinned: bool, actor: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_status(&transaction, &key, name)?;
        let changed = transaction.execute(
            "UPDATE statuses SET pinned = ?3 WHERE project_key = ?1 AND name = ?2 AND pinned <> ?3",
            params![key, name, i64::from(pinned)],
        )?;
        if changed > 0 {
            let operation_id = insert_operation(&transaction, &now, actor, "project_config", &format!("project pin status {key} {name}"))?;
            transaction.execute(
                "INSERT INTO events(at, actor, kind, field, old_value, new_value, operation_id)
                 VALUES (?1, ?2, 'project_configured', 'pinned', ?3, ?4, ?5)",
                params![now, actor, (!pinned).to_string(), pinned.to_string(), operation_id],
            )?;
        }
        transaction.commit()?;
        self.project(&key)
    }

    pub fn allow_transition(&mut self, key: &str, from: Option<&str>, to: &str, name: Option<&str>, actor: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let now = clock::format_timestamp(clock::now()?);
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
            transaction.execute(
                "INSERT INTO transitions(project_key, from_status, to_status, name) VALUES (?1, ?2, ?3, ?4)",
                params![key, from, to, name],
            )?;
            let operation_id = insert_operation(
                &transaction,
                &now,
                actor,
                "project_config",
                &format!("project allow transition {key} → {to}"),
            )?;
            transaction.execute(
                "INSERT INTO events(at, actor, kind, field, new_value, operation_id)
                 VALUES (?1, ?2, 'project_configured', 'transition', ?3, ?4)",
                params![now, actor, to, operation_id],
            )?;
        }
        transaction.commit()?;
        self.project(&key)
    }

    pub fn clear_workflow(&mut self, key: &str, actor: &str) -> AppResult<ProjectView> {
        let key = self.resolve_project_key(key)?;
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure_project(&transaction, &key)?;
        let changed = transaction.execute("DELETE FROM transitions WHERE project_key = ?1", [&key])?;
        if changed > 0 {
            let operation_id = insert_operation(&transaction, &now, actor, "project_config", &format!("project clear workflow {key}"))?;
            transaction.execute(
                "INSERT INTO events(at, actor, kind, field, operation_id)
                 VALUES (?1, ?2, 'project_configured', 'transition', ?3)",
                params![now, actor, operation_id],
            )?;
        }
        transaction.commit()?;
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
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch("PRAGMA defer_foreign_keys = ON")?;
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

        transaction.execute("UPDATE projects SET key = ?2, name = ?3 WHERE key = ?1", params![old, new, project_name])?;
        for table in [
            "issue_types",
            "issue_type_aliases",
            "statuses",
            "transitions",
            "required_fields",
            "issues",
            "sprints",
            "recur_rules",
        ] {
            transaction.execute(&format!("UPDATE {table} SET project_key = ?2 WHERE project_key = ?1"), params![old, new])?;
        }
        transaction.execute("UPDATE project_aliases SET project_key = ?2 WHERE project_key = ?1", params![old, new])?;

        transaction.execute(
            "UPDATE issues SET parent_key = ?2 || substr(parent_key, length(?1) + 1) WHERE parent_key LIKE ?1 || '-%'",
            params![old, new],
        )?;
        transaction.execute(
            "UPDATE recur_rules SET parent_key = ?2 || substr(parent_key, length(?1) + 1) WHERE parent_key LIKE ?1 || '-%'",
            params![old, new],
        )?;
        for (table, column) in [
            ("labels", "issue_key"),
            ("comments", "issue_key"),
            ("links", "source_key"),
            ("links", "target_key"),
            ("sprint_issues", "issue_key"),
            ("events", "issue_key"),
            ("issue_key_aliases", "issue_key"),
            ("recur_occurrences", "issue_key"),
        ] {
            transaction.execute(
                &format!("UPDATE {table} SET {column} = ?2 || substr({column}, length(?1) + 1) WHERE {column} LIKE ?1 || '-%'"),
                params![old, new],
            )?;
        }
        transaction.execute("UPDATE issues SET key = ?2 || '-' || seq WHERE project_key = ?2", params![old, new])?;

        transaction.execute(
            "INSERT INTO project_aliases(alias, project_key, created_at) VALUES (?1, ?2, ?3)",
            params![old, new, now],
        )?;
        transaction.execute(
            "INSERT INTO issue_key_aliases(alias, issue_key, created_at)
             SELECT ?1 || '-' || seq, ?2 || '-' || seq, ?3 FROM issues WHERE project_key = ?2",
            params![old, new, now],
        )?;
        let operation_id = insert_operation(&transaction, &now, actor, "project_rename", &format!("project rename {old} → {new}"))?;
        transaction.execute(
            "INSERT INTO events(at, actor, kind, field, old_value, new_value, operation_id)
             VALUES (?1, ?2, 'project_renamed', 'project', ?3, ?4, ?5)",
            params![now, actor, old, new, operation_id],
        )?;
        let violations: i64 = transaction.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| row.get(0))?;
        if violations != 0 {
            return Err(AppError::Invalid(format!("project rename has {violations} foreign-key violations")));
        }
        transaction.commit()?;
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
        let now = clock::format_timestamp(clock::now()?);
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
        transaction.execute(
            "INSERT INTO issue_types(project_key, name, hierarchy, position) VALUES (?1, ?2, ?3, ?4)",
            params![project, name, hierarchy, position],
        )?;
        let operation_id = insert_operation(&transaction, &now, actor, "issue_type", &format!("issue type add {project} {name}"))?;
        transaction.execute(
            "INSERT INTO events(at, actor, kind, field, new_value, operation_id)
             VALUES (?1, ?2, 'issue_type_added', 'issue_type', ?3, ?4)",
            params![now, actor, name, operation_id],
        )?;
        transaction.commit()?;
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
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch("PRAGMA defer_foreign_keys = ON")?;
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
        transaction.execute(
            "DELETE FROM issue_type_aliases WHERE project_key = ?1 AND alias = ?2 COLLATE NOCASE AND type_name = ?3",
            params![project, new, old],
        )?;
        transaction.execute(
            "UPDATE issue_types SET name = ?3 WHERE project_key = ?1 AND name = ?2",
            params![project, old, new],
        )?;
        transaction.execute(
            "UPDATE issues SET issue_type = ?3 WHERE project_key = ?1 AND issue_type = ?2",
            params![project, old, new],
        )?;
        transaction.execute(
            "UPDATE recur_rules SET issue_type = ?3 WHERE project_key = ?1 AND issue_type = ?2",
            params![project, old, new],
        )?;
        transaction.execute(
            "UPDATE required_fields SET issue_type = ?3 WHERE project_key = ?1 AND issue_type = ?2",
            params![project, old, new],
        )?;
        transaction.execute(
            "UPDATE issue_type_aliases SET type_name = ?3 WHERE project_key = ?1 AND type_name = ?2",
            params![project, old, new],
        )?;
        transaction.execute(
            "INSERT INTO issue_type_aliases(project_key, alias, type_name) VALUES (?1, ?2, ?3)
             ON CONFLICT(project_key, alias) DO UPDATE SET type_name = excluded.type_name",
            params![project, old, new],
        )?;
        let operation_id = insert_operation(
            &transaction,
            &now,
            actor,
            "issue_type",
            &format!("issue type rename {project} {old} → {new}"),
        )?;
        transaction.execute(
            "INSERT INTO events(at, actor, kind, field, old_value, new_value, operation_id)
             VALUES (?1, ?2, 'issue_type_renamed', 'issue_type', ?3, ?4, ?5)",
            params![now, actor, old, new, operation_id],
        )?;
        let violations: i64 = transaction.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| row.get(0))?;
        if violations != 0 {
            return Err(AppError::Invalid(format!("issue type rename has {violations} foreign-key violations")));
        }
        transaction.commit()?;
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
