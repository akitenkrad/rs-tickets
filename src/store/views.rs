//! Persistent named views and their undo event snapshots.

use rusqlite::{OptionalExtension as _, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

use crate::clock;
use crate::error::{AppError, AppResult};
use crate::views::{ViewDefinition, summary};

use super::Store;
use super::operations::insert_operation;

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
        let definition_json = serde_json::to_string(definition)?;
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection_mut().transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing = transaction
            .query_row(
                "SELECT id, project_key, name, definition, created_at, updated_at
                 FROM views WHERE project_key = ?1 AND name = ?2",
                params![project, name],
                stored_view_from_row,
            )
            .optional()?;
        let (kind, old_snapshot, id) = if let Some(existing) = existing {
            if !overwrite {
                return Err(AppError::Invalid(format!("view {name} already exists; add --yes to overwrite")));
            }
            let id = existing.id;
            let old = snapshot_json(&existing)?;
            transaction.execute(
                "UPDATE views SET definition = ?3, updated_at = ?4 WHERE project_key = ?1 AND name = ?2",
                params![project, name, definition_json, now],
            )?;
            ("view_overwrite", Some(old), id)
        } else {
            transaction.execute(
                "INSERT INTO views(project_key, name, definition, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                params![project, name, definition_json, now],
            )?;
            ("view_save", None, transaction.last_insert_rowid())
        };
        let stored = transaction.query_row(
            "SELECT id, project_key, name, definition, created_at, updated_at FROM views WHERE id = ?1",
            [id],
            stored_view_from_row,
        )?;
        let new_snapshot = snapshot_json(&stored)?;
        record_view_operation(
            &transaction,
            &now,
            actor,
            kind,
            &format!("{} {project} {name}", if kind == "view_save" { "view save" } else { "view overwrite" }),
            id,
            (old_snapshot.as_deref(), Some(&new_snapshot)),
        )?;
        transaction.commit()?;
        parse_row(stored)
    }

    pub fn rename_view(&mut self, project: &str, old: &str, new: &str, actor: &str) -> AppResult<StoredView> {
        validate_name(new)?;
        let project = self.resolve_project_key(project)?;
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection_mut().transaction_with_behavior(TransactionBehavior::Immediate)?;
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
        transaction.execute(
            "UPDATE views SET name = ?3, updated_at = ?4 WHERE project_key = ?1 AND name = ?2",
            params![project, old, new, now],
        )?;
        let new_row = transaction.query_row(
            "SELECT id, project_key, name, definition, created_at, updated_at FROM views WHERE id = ?1",
            [old_row.id],
            stored_view_from_row,
        )?;
        record_view_operation(
            &transaction,
            &now,
            actor,
            "view_rename",
            &format!("view rename {project} {old} → {new}"),
            old_row.id,
            (Some(&snapshot_json(&old_row)?), Some(&snapshot_json(&new_row)?)),
        )?;
        transaction.commit()?;
        parse_row(new_row)
    }

    pub fn delete_view(&mut self, project: &str, name: &str, actor: &str) -> AppResult<StoredView> {
        let project = self.resolve_project_key(project)?;
        let now = clock::format_timestamp(clock::now()?);
        let transaction = self.connection_mut().transaction_with_behavior(TransactionBehavior::Immediate)?;
        let row = transaction
            .query_row(
                "SELECT id, project_key, name, definition, created_at, updated_at FROM views WHERE project_key = ?1 AND name = ?2",
                params![project, name],
                stored_view_from_row,
            )
            .optional()?
            .ok_or_else(|| AppError::NotFound(format!("view {name}")))?;
        transaction.execute("DELETE FROM views WHERE id = ?1", [row.id])?;
        record_view_operation(
            &transaction,
            &now,
            actor,
            "view_delete",
            &format!("view delete {project} {name}"),
            row.id,
            (Some(&snapshot_json(&row)?), None),
        )?;
        transaction.commit()?;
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
    let definition: ViewDefinition = serde_json::from_str(&row.definition)?;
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

fn snapshot_json(row: &RawStoredView) -> AppResult<String> {
    Ok(serde_json::to_string(&StoredViewSnapshot {
        id: row.id,
        project: row.project.clone(),
        name: row.name.clone(),
        definition: row.definition.clone(),
        created: row.created.clone(),
        updated: row.updated.clone(),
    })?)
}

fn record_view_operation(
    transaction: &rusqlite::Transaction<'_>,
    now: &str,
    actor: &str,
    kind: &str,
    summary: &str,
    id: i64,
    snapshots: (Option<&str>, Option<&str>),
) -> AppResult<()> {
    let (old, new) = snapshots;
    let operation_id = insert_operation(transaction, now, actor, kind, summary)?;
    transaction.execute(
        "INSERT INTO events(at, actor, kind, field, old_value, new_value, operation_id)
         VALUES (?1, ?2, 'view_snapshot', ?3, ?4, ?5, ?6)",
        params![now, actor, id.to_string(), old, new, operation_id],
    )?;
    Ok(())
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
