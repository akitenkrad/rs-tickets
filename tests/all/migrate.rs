use std::collections::BTreeSet;
use std::fs::File;
use std::path::Path;
use std::process::Command;

use rs_tickets::store::Store;
use rusqlite::Connection;
use tempfile::TempDir;

const TABLES: [&str; 14] = [
    "projects",
    "issue_types",
    "issue_type_aliases",
    "statuses",
    "transitions",
    "required_fields",
    "issues",
    "labels",
    "comments",
    "links",
    "sprints",
    "sprint_issues",
    "events",
    "import_raw",
];

fn schema(path: &Path) -> Vec<(String, String)> {
    let connection = Connection::open(path).unwrap();
    let mut statement = connection
        .prepare("SELECT name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name")
        .unwrap();
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

fn user_version(path: &Path) -> i64 {
    Connection::open(path)
        .unwrap()
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap()
}

#[test]
fn empty_database_migrates_to_v1_with_every_table() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");
    File::create(&path).unwrap();

    drop(Store::open(&path).unwrap());

    assert_eq!(user_version(&path), 1);
    let actual = schema(&path).into_iter().map(|(name, _)| name).collect::<BTreeSet<_>>();
    for expected in TABLES {
        assert!(actual.contains(expected), "missing table {expected}: {actual:?}");
    }
}

#[test]
fn opening_v1_database_twice_is_idempotent() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");

    drop(Store::open(&path).unwrap());
    let first_schema = schema(&path);
    drop(Store::open(&path).unwrap());

    assert_eq!(user_version(&path), 1);
    assert_eq!(schema(&path), first_schema);
}

#[test]
fn newer_database_is_rejected_with_exit_code_3_without_schema_changes() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("future.db");
    let connection = Connection::open(&path).unwrap();
    connection.pragma_update(None, "user_version", 99).unwrap();
    drop(connection);

    let output = Command::new(env!("CARGO_BIN_EXE_rs-tickets"))
        .arg("--db")
        .arg(&path)
        .arg("doctor")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(3), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(user_version(&path), 99);
    assert!(schema(&path).is_empty());
}
