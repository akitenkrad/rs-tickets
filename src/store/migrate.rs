//! Forward-only SQLite schema migrations.

use rusqlite::Connection;

use crate::error::{AppError, AppResult};

pub const SCHEMA_VERSION: i64 = 3;
const SCHEMA_V1: &str = include_str!("schema_v1.sql");
const SCHEMA_V2: &str = include_str!("schema_v2.sql");
const SCHEMA_V3: &str = include_str!("schema_v3.sql");

pub fn migrate(connection: &mut Connection) -> AppResult<()> {
    let current = connection.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?;
    if current > SCHEMA_VERSION {
        return Err(AppError::NewerSchema {
            found: current,
            supported: SCHEMA_VERSION,
        });
    }
    for version in (current + 1)..=SCHEMA_VERSION {
        let transaction = connection.transaction()?;
        match version {
            1 => transaction.execute_batch(SCHEMA_V1)?,
            2 => transaction.execute_batch(SCHEMA_V2)?,
            3 => transaction.execute_batch(SCHEMA_V3)?,
            _ => unreachable!("migration version is bounded by SCHEMA_VERSION"),
        }
        transaction.pragma_update(None, "user_version", version)?;
        transaction.commit()?;
    }
    Ok(())
}
