//! Read-only views of recent write operations.

use rusqlite::{Transaction, params};
use serde::Serialize;

use crate::error::{AppError, AppResult};

use super::Store;

#[derive(Clone, Debug, Serialize)]
pub struct OperationView {
    pub id: i64,
    pub at: String,
    pub actor: String,
    pub kind: String,
    pub summary: String,
}

#[derive(Debug, Serialize)]
pub struct OperationList {
    pub schema: &'static str,
    pub operations: Vec<OperationView>,
}

pub(crate) fn insert_operation(transaction: &Transaction<'_>, at: &str, actor: &str, kind: &str, summary: &str) -> AppResult<i64> {
    transaction.execute(
        "INSERT INTO operations(at, actor, kind, summary) VALUES (?1, ?2, ?3, ?4)",
        params![at, actor, kind, summary],
    )?;
    Ok(transaction.last_insert_rowid())
}

impl Store {
    /// The newest write operations first, by time. Genesis records (written when a ledger was made
    /// from a database, one per entity, with the time of the operation they copy) are left out
    /// unless `include_genesis`: they repeat the operations already listed.
    pub fn operations(&self, limit: usize, include_genesis: bool) -> AppResult<OperationList> {
        let limit = i64::try_from(limit).map_err(|_| AppError::Invalid("log limit is too large".to_owned()))?;
        // `undone_by` and `undoes` remain in schema v7 for database compatibility, but are unused.
        let mut statement = self.connection.prepare(
            "SELECT id, at, actor, kind, summary
             FROM operations WHERE ?2 OR kind <> 'genesis' ORDER BY at DESC, id DESC LIMIT ?1",
        )?;
        let operations = statement
            .query_map(rusqlite::params![limit, include_genesis], |row| {
                Ok(OperationView {
                    id: row.get(0)?,
                    at: row.get(1)?,
                    actor: row.get(2)?,
                    kind: row.get(3)?,
                    summary: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(OperationList {
            schema: "rs-tickets.log/v1",
            operations,
        })
    }
}
