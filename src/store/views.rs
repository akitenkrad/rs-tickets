//! Persistent named views and their undo event snapshots.

use rusqlite::{OptionalExtension as _, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::sync::{EntityUid, Operation};
use crate::views::{ViewDefinition, summary};

use super::Store;
use super::oplog::{OpGroup, append_apply_commit};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StoredView {
    pub id: i64,
    pub project: String,
    pub name: String,
    pub definition: ViewDefinition,
    pub created: String,
    pub updated: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ViewListItem {
    pub project: String,
    pub name: String,
    pub summary: String,
    pub updated: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ViewList {
    pub schema: &'static str,
    pub views: Vec<ViewListItem>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ViewOutput {
    pub schema: &'static str,
    pub project: String,
    pub name: String,
    pub definition: ViewDefinition,
    pub resulting_jql: String,
    pub created: String,
    pub updated: String,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ViewDeleteOutput {
    pub schema: &'static str,
    pub project: String,
    pub name: String,
    pub definition: ViewDefinition,
    pub deleted: bool,
}

impl Store {
    pub fn views(&self, project: &str) -> AppResult<Vec<StoredView>> {
        let project = self.resolve_project_key(project)?;
        let mut statement = self.connection().prepare(
            "SELECT id, project_key, name, definition, created_at, updated_at
             FROM views WHERE project_key = ?1 ORDER BY LOWER(name), name",
        )?;
        let rows = statement.query_map([project], stored_view_from_row)?.collect::<Result<Vec<_>, _>>()?;
        parse_rows(rows)
    }

    pub fn view(&self, project: &str, name: &str) -> AppResult<StoredView> {
        let project = self.resolve_project_key(project)?;
        let row = self
            .connection()
            .query_row(
                "SELECT id, project_key, name, definition, created_at, updated_at
                 FROM views WHERE project_key = ?1 AND name = ?2",
                params![project, name],
                stored_view_from_row,
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("view {name}")))?;
        parse_row(row)
    }

    pub fn view_by_unique_name(&self, name: &str) -> AppResult<StoredView> {
        let mut statement = self.connection().prepare(
            "SELECT id, project_key, name, definition, created_at, updated_at
             FROM views WHERE name = ?1 ORDER BY project_key",
        )?;
        let rows = statement.query_map([name], stored_view_from_row)?.collect::<Result<Vec<_>, _>>()?;
        let mut rows = parse_rows(rows)?;
        match rows.len() {
            0 => Err(AppError::NotFound(format!("view {name}"))),
            1 => Ok(rows.remove(0)),
            _ => Err(AppError::Invalid(format!("view {name} exists in multiple projects; add --project"))),
        }
    }

    pub fn save_view(&mut self, project: &str, name: &str, definition: &ViewDefinition, overwrite: bool, actor: &str) -> AppResult<StoredView> {
        validate_name(name)?;
        definition.validate()?;
        let project = self.resolve_project_key(project)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing = transaction
            .query_row(
                "SELECT id, project_key, name, definition, created_at, updated_at
                 FROM views WHERE project_key = ?1 AND name = ?2",
                params![project, name],
                stored_view_from_row,
            )
            .optional()?;
        let overwriting = existing.is_some();
        let uid = if let Some(existing) = existing {
            if !overwrite {
                return Err(AppError::Invalid(format!("view {name} already exists; add --yes to overwrite")));
            }
            view_uid(&transaction, existing.id)?
        } else {
            let mut generator = crate::sync::SystemUlidGenerator;
            EntityUid::generate(&mut generator)
        };
        let project_uid = project_uid(&transaction, &project)?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(
            uid,
            Operation::ViewPut {
                definition: json!({"project":project_uid,"name":name,"definition":definition}),
            },
        );
        let (kind, verb) = if overwriting {
            ("view_overwrite", "view overwrite")
        } else {
            ("view_save", "view save")
        };
        let operations = group.finish(kind, format!("{verb} {project} {name}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.view(&project, name)
    }

    pub fn rename_view(&mut self, project: &str, old: &str, new: &str, actor: &str) -> AppResult<StoredView> {
        validate_name(new)?;
        let project = self.resolve_project_key(project)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let old_row = transaction
            .query_row(
                "SELECT id, project_key, name, definition, created_at, updated_at FROM views WHERE project_key = ?1 AND name = ?2",
                params![project, old],
                stored_view_from_row,
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("view {old}")))?;
        if transaction
            .query_row("SELECT 1 FROM views WHERE project_key = ?1 AND name = ?2", params![project, new], |_| {
                Ok(())
            })
            .optional()?
            .is_some()
        {
            return Err(AppError::Invalid(format!("view {new} already exists")));
        }
        let uid = view_uid(&transaction, old_row.id)?;
        let definition = definition_value(&old_row.definition)?;
        let project_uid = project_uid(&transaction, &project)?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(
            uid,
            Operation::ViewPut {
                definition: json!({"project":project_uid,"name":new,"definition":definition}),
            },
        );
        let operations = group.finish("view_rename", format!("view rename {project} {old} → {new}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        self.view(&project, new)
    }

    pub fn delete_view(&mut self, project: &str, name: &str, actor: &str) -> AppResult<StoredView> {
        let project = self.resolve_project_key(project)?;
        let now = clock::now()?;
        let transaction = self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row = transaction
            .query_row(
                "SELECT id, project_key, name, definition, created_at, updated_at FROM views WHERE project_key = ?1 AND name = ?2",
                params![project, name],
                stored_view_from_row,
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("view {name}")))?;
        let uid = view_uid(&transaction, row.id)?;
        let mut group = OpGroup::new(&transaction, actor, now)?;
        group.push(uid, Operation::ViewDelete);
        let operations = group.finish("view_delete", format!("view delete {project} {name}"));
        append_apply_commit(transaction, self.sink.as_mut(), &operations)?;
        parse_row(row)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct StoredViewSnapshot {
    pub id: i64,
    pub project: String,
    pub name: String,
    pub definition: String,
    pub created: String,
    pub updated: String,
}

struct RawStoredView {
    id: i64,
    project: String,
    name: String,
    definition: String,
    created: String,
    updated: String,
}

fn stored_view_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawStoredView> {
    Ok(RawStoredView {
        id: row.get(0)?,
        project: row.get(1)?,
        name: row.get(2)?,
        definition: row.get(3)?,
        created: row.get(4)?,
        updated: row.get(5)?,
    })
}

fn parse_rows(rows: Vec<RawStoredView>) -> AppResult<Vec<StoredView>> {
    rows.into_iter().map(parse_row).collect()
}

fn parse_row(row: RawStoredView) -> AppResult<StoredView> {
    let definition: ViewDefinition = serde_json::from_value(definition_value(&row.definition)?)?;
    definition.validate()?;
    Ok(StoredView {
        id: row.id,
        project: row.project,
        name: row.name,
        definition,
        created: row.created,
        updated: row.updated,
    })
}

fn definition_value(value: &str) -> AppResult<Value> {
    let value: Value = serde_json::from_str(value)?;
    Ok(value.get("definition").cloned().unwrap_or(value))
}

fn project_uid(connection: &rusqlite::Connection, project: &str) -> AppResult<EntityUid> {
    let value: String = connection.query_row("SELECT uid FROM projects WHERE key=?1", [project], |row| row.get(0))?;
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid project uid {value}: {error}")))
}

fn view_uid(connection: &rusqlite::Connection, id: i64) -> AppResult<EntityUid> {
    let value: String = connection.query_row("SELECT uid FROM views WHERE id=?1", [id], |row| row.get(0))?;
    value
        .parse()
        .map_err(|error| AppError::Internal(format!("invalid view uid {value}: {error}")))
}

fn validate_name(name: &str) -> AppResult<()> {
    if name.trim().is_empty() {
        Err(AppError::Invalid("view name must not be empty".to_owned()))
    } else {
        Ok(())
    }
}

impl From<&StoredView> for ViewListItem {
    fn from(value: &StoredView) -> Self {
        Self {
            project: value.project.clone(),
            name: value.name.clone(),
            summary: summary(&value.definition),
            updated: value.updated.clone(),
        }
    }
}
