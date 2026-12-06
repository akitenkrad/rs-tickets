//! Forward-only SQLite schema migrations.

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{AppError, AppResult};

pub const SCHEMA_VERSION: i64 = 5;
const SCHEMA_V1: &str = include_str!("schema_v1.sql");
const SCHEMA_V2: &str = include_str!("schema_v2.sql");
const SCHEMA_V3: &str = include_str!("schema_v3.sql");
const SCHEMA_V4: &str = include_str!("schema_v4.sql");
const SCHEMA_V5: &str = include_str!("schema_v5.sql");

pub fn migrate(connection: &mut Connection) -> AppResult<()> {
    loop {
        // Take the write lock before reading the version, so two processes opening an old database at
        // the same time cannot both decide that the same migration is due.
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = transaction.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?;
        if current > SCHEMA_VERSION {
            return Err(AppError::NewerSchema {
                found: current,
                supported: SCHEMA_VERSION,
            });
        }
        if current == SCHEMA_VERSION {
            return Ok(());
        }
        let version = current + 1;
        match version {
            1 => transaction.execute_batch(SCHEMA_V1)?,
            2 => transaction.execute_batch(SCHEMA_V2)?,
            3 => transaction.execute_batch(SCHEMA_V3)?,
            4 => transaction.execute_batch(SCHEMA_V4)?,
            5 => transaction.execute_batch(SCHEMA_V5)?,
            _ => unreachable!("migration version is bounded by SCHEMA_VERSION"),
        }
        transaction.pragma_update(None, "user_version", version)?;
        transaction.commit()?;
    }
}
