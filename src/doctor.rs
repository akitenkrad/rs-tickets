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
    /// Operations from the log that failed when retried and were set aside (07 §3.3, 意見 2).
    #[serde(skip_serializing_if = "is_zero")]
    pub quarantined_ops: usize,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(value: &usize) -> bool {
    *value == 0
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
    let quarantined: i64 = connection.query_row(
        "SELECT CASE WHEN EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='quarantined_ops')
                    THEN (SELECT COUNT(*) FROM quarantined_ops) ELSE 0 END",
        [],
        |row| row.get(0),
    )?;
    let quarantined_ops = usize::try_from(quarantined).unwrap_or_default();
    Ok(DoctorReport {
        schema: "rs-tickets.doctor/v1",
        db: store.path().to_string_lossy().into_owned(),
        schema_version,
        integrity,
        foreign_key_violations,
        quarantined_ops,
    })
}

pub fn format_text(report: &DoctorReport, lang: Lang) -> String {
    let mut text = i18n::doctor_report(&report.db, report.schema_version, &report.integrity, report.foreign_key_violations, lang);
    if report.quarantined_ops > 0 {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&match lang {
            Lang::Ja => format!(
                "隔離された操作: {} 件（再適用でエラーになった操作．quarantined_ops を参照）",
                report.quarantined_ops
            ),
            Lang::En => format!(
                "quarantined operations: {} (failed when retried; see quarantined_ops)",
                report.quarantined_ops
            ),
        });
    }
    text
}
