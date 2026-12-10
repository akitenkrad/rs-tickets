//! Comparison of two materialized databases (05 §10, P2): `sync verify`, `sync rebuild` and the
//! genesis round trip of `store init` use the same function.
//!
//! Two databases hold the same state when their canonical projection
//! ([`super::sqlite_canonical_json`]) is equal and every table holds the same rows (the full-table
//! dump of the R2 determinism tests). Left out of the dump are the tables and columns that
//! legitimately differ between two materializations of the same log: the event and command
//! history, the bookkeeping of what was applied, local integer ids, the version counter, and the
//! ledger metadata of this database (`sync_meta`).

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde::Serialize;

use crate::error::AppResult;

/// Tables that are not compared.
pub const SKIPPED_TABLES: [&str; 9] = [
    "events",
    "operations",
    "applied_ops",
    "pending_ops",
    "quarantined_ops",
    "local_replica",
    "replica_state",
    "sqlite_sequence",
    "sync_meta",
];

/// How many differences a comparison reports at most.
pub const REPORTED_DIFFERENCES: usize = 20;

#[derive(Clone, Debug, Default, Serialize)]
pub struct StateComparison {
    /// Whether the two databases hold the same state.
    pub same: bool,
    /// Whether the canonical projections are equal.
    pub canonical_same: bool,
    /// Number of differing rows over all tables (a changed row counts once).
    pub differing_rows: usize,
    /// Every differing column with the number of rows where it differs (`*`: rows that exist on
    /// one side only).
    pub differing_columns: Vec<ColumnDifference>,
    /// The first differences (at most [`REPORTED_DIFFERENCES`]).
    pub differences: Vec<Difference>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ColumnDifference {
    pub table: String,
    pub column: String,
    pub rows: usize,
    /// For `*`: rows found only on the left, and only on the right.
    pub left_only: usize,
    pub right_only: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Difference {
    pub table: String,
    /// The row's identity: its uid, else its primary key, else the whole row.
    pub row: String,
    /// The differing column, or `*` when the row exists on one side only.
    pub column: String,
    pub left: Option<String>,
    pub right: Option<String>,
}

/// Compares two databases. `left` is usually the database in use and `right` the one rebuilt from
/// the operation log.
pub fn compare_states(left: &Connection, right: &Connection) -> AppResult<StateComparison> {
    let canonical_same = super::sqlite_canonical_json(left)? == super::sqlite_canonical_json(right)?;
    let left_dump = dump(left)?;
    let right_dump = dump(right)?;
    let mut differences = Vec::new();
    let mut columns = BTreeMap::new();
    let mut differing_rows = 0;
    let tables = left_dump
        .keys()
        .chain(right_dump.keys())
        .cloned()
        .collect::<std::collections::BTreeSet<_>>();
    let empty = Table::default();
    for table in tables {
        let left_table = left_dump.get(&table).unwrap_or(&empty);
        let right_table = right_dump.get(&table).unwrap_or(&empty);
        differing_rows += diff_table(&table, left_table, right_table, &mut differences, &mut columns);
    }
    if !canonical_same && differences.is_empty() {
        differences.push(Difference {
            table: "(canonical)".to_owned(),
            row: "-".to_owned(),
            column: "-".to_owned(),
            left: None,
            right: None,
        });
    }
    differences.truncate(REPORTED_DIFFERENCES);
    Ok(StateComparison {
        same: canonical_same && differing_rows == 0,
        canonical_same,
        differing_rows,
        differing_columns: columns
            .into_iter()
            .map(|((table, column), (rows, left_only, right_only))| ColumnDifference {
                table,
                column,
                rows,
                left_only,
                right_only,
            })
            .collect(),
        differences,
    })
}

#[derive(Default)]
struct Table {
    /// Rows keyed by identity; several rows may share an identity.
    rows: BTreeMap<String, Vec<BTreeMap<String, String>>>,
}

/// Every compared table as rows of quoted values, keyed by identity, with local integer ids
/// replaced by uids.
fn dump(connection: &Connection) -> AppResult<BTreeMap<String, Table>> {
    let tables = connection
        .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = BTreeMap::new();
    for table in tables {
        if SKIPPED_TABLES.contains(&table.as_str()) {
            continue;
        }
        let info = connection
            .prepare(&format!("PRAGMA table_info(\"{table}\")"))?
            .query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, i64>(5)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let columns = info
            .iter()
            .map(|(column, _)| column.clone())
            .filter(|column| !(column == "id" || (table == "issues" && column == "version")))
            .collect::<Vec<_>>();
        if columns.is_empty() {
            continue;
        }
        // A link is the triple; its uid is derived (the earliest add's tag), so a different uid
        // shows as a differing column rather than as two unrelated rows.
        let identity = if table == "links" {
            vec!["link_type".to_owned(), "source_key".to_owned(), "target_key".to_owned()]
        } else if columns.iter().any(|column| column == "uid") {
            vec!["uid".to_owned()]
        } else if table == "sprint_issues" {
            vec!["tag".to_owned()]
        } else {
            let mut key = info
                .iter()
                .filter(|(column, pk)| *pk > 0 && column != "id")
                .map(|(column, pk)| (*pk, column.clone()))
                .collect::<Vec<_>>();
            key.sort();
            key.into_iter().map(|(_, column)| column).collect()
        };
        let selected = columns
            .iter()
            .map(|column| match column.as_str() {
                "sprint_id" => "COALESCE((SELECT uid FROM sprints s WHERE s.id=t.sprint_id),'#'||t.sprint_id)".to_owned(),
                "rule_id" => "COALESCE((SELECT uid FROM recur_rules r WHERE r.id=t.rule_id),'#'||t.rule_id)".to_owned(),
                _ => format!("quote(t.\"{column}\")"),
            })
            .collect::<Vec<_>>();
        let mut statement = connection.prepare(&format!("SELECT {} FROM \"{table}\" t", selected.join(",")))?;
        let rows = statement
            .query_map([], |row| {
                let mut values = BTreeMap::new();
                for (index, column) in columns.iter().enumerate() {
                    values.insert(column.clone(), row.get::<_, Option<String>>(index)?.unwrap_or_default());
                }
                Ok(values)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut dumped = Table::default();
        for row in rows {
            let key = if identity.is_empty() {
                row.values().cloned().collect::<Vec<_>>().join(" | ")
            } else {
                identity
                    .iter()
                    .map(|column| row.get(column).cloned().unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join(" | ")
            };
            dumped.rows.entry(key).or_default().push(row);
        }
        for rows in dumped.rows.values_mut() {
            rows.sort();
        }
        result.insert(table, dumped);
    }
    Ok(result)
}

/// Adds the differences of one table and returns the number of differing rows.
fn diff_table(
    table: &str,
    left: &Table,
    right: &Table,
    differences: &mut Vec<Difference>,
    columns: &mut BTreeMap<(String, String), (usize, usize, usize)>,
) -> usize {
    let mut count = 0;
    let keys = left.rows.keys().chain(right.rows.keys()).collect::<std::collections::BTreeSet<_>>();
    for key in keys {
        let empty = Vec::new();
        let left_rows = left.rows.get(key).unwrap_or(&empty);
        let right_rows = right.rows.get(key).unwrap_or(&empty);
        if left_rows == right_rows {
            continue;
        }
        let only_left = left_rows.iter().filter(|row| !right_rows.contains(row)).collect::<Vec<_>>();
        let only_right = right_rows.iter().filter(|row| !left_rows.contains(row)).collect::<Vec<_>>();
        count += only_left.len().max(only_right.len()).max(1);
        let paired = match (only_left.as_slice(), only_right.as_slice()) {
            ([one], [other]) => Some((*one, *other)),
            _ => None,
        };
        let mut found = Vec::new();
        match paired {
            Some((one, other)) => {
                for (column, value) in one {
                    let other_value = other.get(column);
                    if other_value != Some(value) {
                        columns.entry((table.to_owned(), column.clone())).or_default().0 += 1;
                        found.push(Difference {
                            table: table.to_owned(),
                            row: key.clone(),
                            column: column.clone(),
                            left: Some(value.clone()),
                            right: other_value.cloned(),
                        });
                    }
                }
            }
            None => {
                let entry = columns.entry((table.to_owned(), "*".to_owned())).or_default();
                entry.0 += only_left.len().max(only_right.len()).max(1);
                entry.1 += only_left.len();
                entry.2 += only_right.len();
                for row in &only_left {
                    found.push(whole_row(table, key, Some(row), None));
                }
                for row in &only_right {
                    found.push(whole_row(table, key, None, Some(row)));
                }
            }
        }
        if differences.len() < REPORTED_DIFFERENCES {
            differences.extend(found);
        }
    }
    count
}

fn whole_row(table: &str, key: &str, left: Option<&BTreeMap<String, String>>, right: Option<&BTreeMap<String, String>>) -> Difference {
    let render = |row: &BTreeMap<String, String>| {
        row.iter()
            .map(|(column, value)| format!("{column}={value}"))
            .collect::<Vec<_>>()
            .join(" | ")
    };
    Difference {
        table: table.to_owned(),
        row: key.to_owned(),
        column: "*".to_owned(),
        left: left.map(render),
        right: right.map(render),
    }
}
