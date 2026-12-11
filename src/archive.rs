//! Deterministic JSON Lines export and restore.

use std::fs::{self, File};
use std::io::{BufRead as _, BufReader, BufWriter, Write as _};
use std::path::Path;

use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{TransactionBehavior, params_from_iter};
use serde::Serialize;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::store::Store;
use crate::store::migrate::SCHEMA_VERSION;

struct Table {
    name: &'static str,
    columns: &'static [&'static str],
    order: &'static str,
}

const TABLES: &[Table] = &[
    Table {
        name: "projects",
        columns: &["key", "name", "next_seq", "created_at", "uid"],
        order: "key",
    },
    Table {
        name: "project_aliases",
        columns: &["alias", "project_key", "created_at"],
        order: "alias",
    },
    Table {
        name: "issue_types",
        columns: &["project_key", "name", "hierarchy", "position"],
        order: "project_key, name",
    },
    Table {
        name: "issue_type_aliases",
        columns: &["project_key", "alias", "type_name"],
        order: "project_key, alias",
    },
    Table {
        name: "statuses",
        columns: &["project_key", "name", "category", "position", "pinned"],
        order: "project_key, name",
    },
    Table {
        name: "priorities",
        columns: &["project_key", "name", "position"],
        order: "project_key, position, name",
    },
    Table {
        name: "transitions",
        columns: &["id", "project_key", "from_status", "to_status", "name"],
        order: "id",
    },
    Table {
        name: "required_fields",
        columns: &["project_key", "issue_type", "field"],
        order: "project_key, issue_type, field",
    },
    Table {
        name: "issues",
        columns: &[
            "key",
            "project_key",
            "seq",
            "issue_type",
            "parent_key",
            "summary",
            "description_md",
            "status",
            "priority",
            "start_date",
            "due_date",
            "story_points",
            "created_at",
            "updated_at",
            "resolved_at",
            "archived_at",
            "version",
            "uid",
        ],
        order: "key",
    },
    Table {
        name: "issue_key_aliases",
        columns: &["alias", "issue_key", "created_at"],
        order: "alias",
    },
    Table {
        name: "labels",
        columns: &["issue_key", "label"],
        order: "issue_key, label",
    },
    Table {
        name: "comments",
        columns: &["id", "issue_key", "body_md", "created_at", "updated_at", "source", "external_id", "uid"],
        order: "id",
    },
    Table {
        name: "links",
        columns: &["id", "link_type", "source_key", "target_key", "created_at", "external_id", "uid"],
        order: "id",
    },
    Table {
        name: "sprints",
        columns: &[
            "id",
            "project_key",
            "name",
            "state",
            "start_date",
            "end_date",
            "goal",
            "created_at",
            "completed_at",
            "external_id",
            "uid",
            "seq",
        ],
        order: "id",
    },
    Table {
        name: "sprint_issues",
        columns: &["id", "sprint_id", "issue_key", "added_at", "removed_at", "tag"],
        order: "id",
    },
    Table {
        name: "views",
        columns: &["id", "project_key", "name", "definition", "created_at", "updated_at", "uid"],
        order: "project_key, name",
    },
    Table {
        name: "recur_rules",
        columns: &[
            "id",
            "project_key",
            "name",
            "summary_template",
            "issue_type",
            "parent_key",
            "priority",
            "labels",
            "description_template",
            "story_points",
            "frequency",
            "interval",
            "weekday",
            "month_day",
            "duration_days",
            "first_date",
            "until_date",
            "horizon_days",
            "paused",
            "created_at",
            "updated_at",
            "uid",
            "sync_definition",
        ],
        order: "project_key, name",
    },
    Table {
        name: "recur_occurrences",
        columns: &["rule_id", "occurrence_date", "seq", "issue_key", "created_at"],
        order: "rule_id, occurrence_date",
    },
    Table {
        name: "operations",
        columns: &["id", "at", "actor", "kind", "summary", "undone_by", "undoes", "replica", "group_id"],
        order: "id",
    },
    Table {
        name: "events",
        columns: &[
            "id",
            "at",
            "actor",
            "issue_key",
            "sprint_id",
            "kind",
            "field",
            "old_value",
            "new_value",
            "operation_id",
            "op_id",
        ],
        order: "id",
    },
    Table {
        name: "import_raw",
        columns: &["source", "entity", "entity_id", "fetched_at", "json"],
        order: "source, entity, entity_id",
    },
    Table {
        name: "label_tags",
        columns: &["issue_uid", "label", "tag", "removed"],
        order: "issue_uid, label, tag",
    },
    Table {
        name: "link_tags",
        columns: &["source_uid", "link_type", "target_uid", "tag", "removed"],
        order: "source_uid, link_type, target_uid, tag",
    },
    Table {
        name: "field_clock",
        columns: &["entity_uid", "field", "hlc"],
        order: "entity_uid, field",
    },
    Table {
        name: "tombstones",
        columns: &["entity_uid", "hlc", "kind"],
        order: "entity_uid",
    },
    Table {
        name: "occurrence_claims",
        columns: &["rule_uid", "date", "issue_uid", "hlc"],
        order: "rule_uid, date, issue_uid",
    },
    Table {
        name: "applied_ops",
        columns: &["op_id", "hlc"],
        order: "op_id",
    },
    Table {
        name: "replica_state",
        columns: &["replica_id", "last_hlc"],
        order: "replica_id",
    },
    Table {
        name: "pending_ops",
        columns: &["op_id", "op_json"],
        order: "op_id",
    },
    Table {
        name: "project_values",
        columns: &["entity_uid", "field", "value"],
        order: "entity_uid, field",
    },
    Table {
        name: "sprint_member_tags",
        columns: &["sprint_uid", "issue_uid", "tag", "removed"],
        order: "sprint_uid, issue_uid, tag",
    },
    // The AUTOINCREMENT counters, so that a restored database does not hand out an id or a sprint
    // number the source had already used (M9). Restored last, over the counters that the inserted
    // rows produced.
    Table {
        name: SEQUENCE_TABLE,
        columns: &["name", "seq"],
        order: "name",
    },
];

const SEQUENCE_TABLE: &str = "sqlite_sequence";

#[derive(Debug, Serialize)]
pub struct ExportReport {
    pub schema: &'static str,
    pub schema_version: i64,
    pub tables: std::collections::BTreeMap<String, u64>,
}

pub fn export(store: &Store, directory: &Path) -> AppResult<ExportReport> {
    fs::create_dir_all(directory)?;
    let mut counts = std::collections::BTreeMap::new();
    for table in TABLES {
        let path = directory.join(format!("{}.jsonl", table.name));
        let mut writer = BufWriter::new(File::create(path)?);
        let sql = format!("SELECT {} FROM {} ORDER BY {}", table.columns.join(", "), table.name, table.order);
        let mut statement = store.connection().prepare(&sql)?;
        let mut rows = statement.query([])?;
        let mut count = 0_u64;
        while let Some(row) = rows.next()? {
            writer.write_all(b"{")?;
            for (index, column) in table.columns.iter().enumerate() {
                if index > 0 {
                    writer.write_all(b",")?;
                }
                writer.write_all(serde_json::to_string(column)?.as_bytes())?;
                writer.write_all(b":")?;
                write_sql_json(&mut writer, row.get_ref(index)?)?;
            }
            writer.write_all(b"}\n")?;
            count += 1;
        }
        writer.flush()?;
        counts.insert(table.name.to_owned(), count);
    }
    let report = ExportReport {
        schema: "rs-tickets.export/v1",
        schema_version: SCHEMA_VERSION,
        tables: counts,
    };
    let mut manifest = BufWriter::new(File::create(directory.join("manifest.json"))?);
    write!(
        manifest,
        "{{\"schema\":\"{}\",\"schema_version\":{},\"tables\":{{",
        report.schema, report.schema_version
    )?;
    for (index, table) in TABLES.iter().enumerate() {
        if index > 0 {
            manifest.write_all(b",")?;
        }
        write!(manifest, "\"{}\":{}", table.name, report.tables[table.name])?;
    }
    manifest.write_all(b"}}\n")?;
    manifest.flush()?;
    Ok(report)
}

fn write_sql_json(writer: &mut impl std::io::Write, value: ValueRef<'_>) -> AppResult<()> {
    match value {
        ValueRef::Null => writer.write_all(b"null")?,
        ValueRef::Integer(value) => write!(writer, "{value}")?,
        ValueRef::Real(value) => writer.write_all(serde_json::to_string(&value)?.as_bytes())?,
        ValueRef::Text(value) => writer.write_all(serde_json::to_string(&String::from_utf8_lossy(value))?.as_bytes())?,
        ValueRef::Blob(_) => return Err(AppError::Internal("BLOB columns are not part of export schema v1".to_owned())),
    }
    Ok(())
}

pub fn restore(store: &mut Store, directory: &Path) -> AppResult<ExportReport> {
    let manifest: Value = serde_json::from_slice(&fs::read(directory.join("manifest.json"))?)?;
    let exported_version = manifest.get("schema_version").and_then(Value::as_i64);
    if manifest.get("schema").and_then(Value::as_str) != Some("rs-tickets.export/v1") || !matches!(exported_version, Some(1..=7)) {
        return Err(AppError::Invalid("unsupported or malformed export manifest".to_owned()));
    }
    let occupied: i64 = store.connection().query_row(
        "SELECT EXISTS(SELECT 1 FROM projects UNION ALL SELECT 1 FROM events UNION ALL SELECT 1 FROM import_raw)",
        [],
        |row| row.get(0),
    )?;
    if occupied != 0 {
        return Err(AppError::Invalid("restore requires an empty database".to_owned()));
    }
    let transaction = store.connection_mut().transaction_with_behavior(TransactionBehavior::Immediate)?;
    transaction.execute_batch("PRAGMA defer_foreign_keys = ON")?;
    let mut counts = std::collections::BTreeMap::new();
    for table in TABLES.iter().filter(|table| {
        if table.name == SEQUENCE_TABLE {
            return false;
        }
        if exported_version.is_some_and(|version| version < 6) && is_v6_table(table.name) {
            return false;
        }
        if exported_version.is_some_and(|version| version < 7) && table.name == "priorities" {
            return false;
        }
        match exported_version {
            Some(1) => !matches!(
                table.name,
                "project_aliases" | "issue_key_aliases" | "operations" | "views" | "recur_rules" | "recur_occurrences"
            ),
            Some(2) => !matches!(table.name, "operations" | "views" | "recur_rules" | "recur_occurrences"),
            Some(3) => !matches!(table.name, "views" | "recur_rules" | "recur_occurrences"),
            Some(4) => !matches!(table.name, "recur_rules" | "recur_occurrences"),
            Some(5..=7) => true,
            _ => false,
        }
    }) {
        let placeholders = (1..=table.columns.len()).map(|index| format!("?{index}")).collect::<Vec<_>>().join(",");
        let sql = format!("INSERT INTO {}({}) VALUES ({placeholders})", table.name, table.columns.join(","));
        let mut statement = transaction.prepare(&sql)?;
        let mut count = 0_u64;
        for line in BufReader::new(File::open(directory.join(format!("{}.jsonl", table.name)))?).lines() {
            let value: Value = serde_json::from_str(&line?)?;
            let object = value
                .as_object()
                .ok_or_else(|| AppError::Invalid(format!("{} contains a non-object row", table.name)))?;
            let values = table
                .columns
                .iter()
                .map(|column| {
                    if table.name == "events" && *column == "operation_id" && matches!(exported_version, Some(1 | 2)) {
                        Ok(SqlValue::Null)
                    } else {
                        json_to_sql(object.get(*column).unwrap_or(&Value::Null))
                    }
                })
                .collect::<AppResult<Vec<_>>>()?;
            statement.execute(params_from_iter(values))?;
            count += 1;
        }
        counts.insert(table.name.to_owned(), count);
    }
    if exported_version.is_some_and(|version| version < 7) {
        transaction.execute_batch(
            "INSERT INTO priorities(project_key,name,position)
             SELECT key,'Highest',0 FROM projects
             UNION ALL SELECT key,'High',1 FROM projects
             UNION ALL SELECT key,'Medium',2 FROM projects
             UNION ALL SELECT key,'Low',3 FROM projects
             UNION ALL SELECT key,'Lowest',4 FROM projects;",
        )?;
    }
    let sequence_path = directory.join(format!("{SEQUENCE_TABLE}.jsonl"));
    if sequence_path.exists() {
        let mut count = 0_u64;
        for line in BufReader::new(File::open(sequence_path)?).lines() {
            let value: Value = serde_json::from_str(&line?)?;
            let name = value
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Invalid(format!("{SEQUENCE_TABLE} contains a row without a name")))?;
            let seq = value
                .get("seq")
                .and_then(Value::as_i64)
                .ok_or_else(|| AppError::Invalid(format!("{SEQUENCE_TABLE} contains a row without a counter")))?;
            if !TABLES.iter().any(|table| table.name == name && table.name != SEQUENCE_TABLE) {
                return Err(AppError::Invalid(format!("{SEQUENCE_TABLE} names an unknown table {name}")));
            }
            let updated = transaction.execute("UPDATE sqlite_sequence SET seq=MAX(seq,?2) WHERE name=?1", rusqlite::params![name, seq])?;
            if updated == 0 {
                transaction.execute("INSERT INTO sqlite_sequence(name,seq) VALUES (?1,?2)", rusqlite::params![name, seq])?;
            }
            count += 1;
        }
        counts.insert(SEQUENCE_TABLE.to_owned(), count);
    }
    drop(transaction.prepare("PRAGMA foreign_key_check")?);
    let violations: i64 = transaction.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| row.get(0))?;
    if violations != 0 {
        return Err(AppError::Invalid(format!("restored export has {violations} foreign-key violations")));
    }
    transaction.commit()?;
    crate::store::ensure_sync_metadata(store.connection_mut())?;
    Ok(ExportReport {
        schema: "rs-tickets.export/v1",
        schema_version: SCHEMA_VERSION,
        tables: counts,
    })
}

fn is_v6_table(name: &str) -> bool {
    matches!(
        name,
        "label_tags"
            | "link_tags"
            | "field_clock"
            | "tombstones"
            | "occurrence_claims"
            | "applied_ops"
            | "replica_state"
            | "pending_ops"
            | "project_values"
            | "sprint_member_tags"
    )
}

fn json_to_sql(value: &Value) -> AppResult<SqlValue> {
    match value {
        Value::Null => Ok(SqlValue::Null),
        Value::Bool(value) => Ok(SqlValue::Integer(i64::from(*value))),
        Value::Number(value) if value.is_i64() => Ok(SqlValue::Integer(value.as_i64().unwrap_or_default())),
        Value::Number(value) => value
            .as_f64()
            .map(SqlValue::Real)
            .ok_or_else(|| AppError::Invalid("numeric value is outside SQLite range".to_owned())),
        Value::String(value) => Ok(SqlValue::Text(value.clone())),
        _ => Err(AppError::Invalid("nested JSON values cannot be restored into a SQLite column".to_owned())),
    }
}
