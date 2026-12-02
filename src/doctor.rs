//! Database health checks exposed by `rs-tickets doctor`.

use serde::Serialize;

use crate::error::AppResult;
use crate::i18n::{self, Lang};
use crate::store::Store;

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct DoctorReport {
    pub schema: &'static str,
    pub db: String,
    pub schema_version: i64,
    pub integrity: String,
    pub foreign_key_violations: usize,
}

pub fn inspect(store: &Store) -> AppResult<DoctorReport> {
    let connection = store.connection();
    let schema_version = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let integrity = connection.pragma_query_value(None, "integrity_check", |row| row.get(0))?;
    let mut statement = connection.prepare("PRAGMA foreign_key_check")?;
    let mut rows = statement.query([])?;
    let mut foreign_key_violations = 0;
    while rows.next()?.is_some() {
        foreign_key_violations += 1;
    }
    Ok(DoctorReport {
        schema: "rs-tickets.doctor/v1",
        db: store.path().to_string_lossy().into_owned(),
        schema_version,
        integrity,
        foreign_key_violations,
    })
}

pub fn format_text(report: &DoctorReport, lang: Lang) -> String {
    i18n::doctor_report(&report.db, report.schema_version, &report.integrity, report.foreign_key_violations, lang)
}
