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
    /// Values that schema v5 kept unique and that two replicas (or an older bug) can duplicate
    /// (07 §4 M4). Duplicate issue numbers are expected after concurrent creates: their keys carry
    /// a `~xxxx` suffix.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub duplicates: Vec<Duplicate>,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Duplicate {
    /// `issue_seq`, `sprint_seq`, `active_sprint`, `view_name` or `recur_name`.
    pub kind: &'static str,
    pub project: Option<String>,
    pub value: String,
    pub count: usize,
}

const DUPLICATE_CHECKS: [(&str, &str); 5] = [
    (
        "issue_seq",
        "SELECT project_key, CAST(seq AS TEXT), COUNT(*) FROM issues GROUP BY project_key, seq HAVING COUNT(*) > 1",
    ),
    (
        "sprint_seq",
        "SELECT NULL, CAST(seq AS TEXT), COUNT(*) FROM sprints WHERE seq IS NOT NULL GROUP BY seq HAVING COUNT(*) > 1",
    ),
    (
        "active_sprint",
        "SELECT project_key, group_concat(seq, ','), COUNT(*) FROM (SELECT project_key, seq FROM sprints WHERE state = 'active' ORDER BY seq)
         GROUP BY project_key HAVING COUNT(*) > 1",
    ),
    (
        "view_name",
        "SELECT project_key, name, COUNT(*) FROM views GROUP BY project_key, name HAVING COUNT(*) > 1",
    ),
    (
        "recur_name",
        "SELECT project_key, name, COUNT(*) FROM recur_rules GROUP BY project_key, name HAVING COUNT(*) > 1",
    ),
];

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
    let mut duplicates = Vec::new();
    if schema_version >= 6 {
        for (kind, sql) in DUPLICATE_CHECKS {
            let mut statement = connection.prepare(&format!("{sql} ORDER BY 1, 2"))?;
            let rows = statement.query_map([], |row| {
                Ok(Duplicate {
                    kind,
                    project: row.get(0)?,
                    value: row.get(1)?,
                    count: usize::try_from(row.get::<_, i64>(2)?).unwrap_or_default(),
                })
            })?;
            for row in rows {
                duplicates.push(row?);
            }
        }
    }
    Ok(DoctorReport {
        schema: "rs-tickets.doctor/v1",
        db: store.path().to_string_lossy().into_owned(),
        schema_version,
        integrity,
        foreign_key_violations,
        quarantined_ops,
        duplicates,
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
    for duplicate in &report.duplicates {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        let project = duplicate.project.as_deref().unwrap_or("-");
        text.push_str(&match lang {
            Lang::Ja => format!(
                "重複: {} プロジェクト {} の {}（{} 件）",
                duplicate.kind, project, duplicate.value, duplicate.count
            ),
            Lang::En => format!(
                "duplicate {}: project {} value {} ({} rows)",
                duplicate.kind, project, duplicate.value, duplicate.count
            ),
        });
    }
    text
}
