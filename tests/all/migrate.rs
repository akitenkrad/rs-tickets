use std::collections::BTreeSet;
use std::fs::File;
use std::path::Path;
use std::process::Command;

use rs_tickets::store::Store;
use rusqlite::Connection;
use tempfile::TempDir;

const TABLES: [&str; 20] = [
    "projects",
    "project_aliases",
    "issue_types",
    "issue_type_aliases",
    "statuses",
    "transitions",
    "required_fields",
    "issues",
    "issue_key_aliases",
    "labels",
    "comments",
    "links",
    "sprints",
    "sprint_issues",
    "events",
    "operations",
    "import_raw",
    "views",
    "recur_rules",
    "recur_occurrences",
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
fn empty_database_migrates_to_v5_with_every_table() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");
    File::create(&path).unwrap();

    drop(Store::open(&path).unwrap());

    assert_eq!(user_version(&path), 5);
    let actual = schema(&path).into_iter().map(|(name, _)| name).collect::<BTreeSet<_>>();
    for expected in TABLES {
        assert!(actual.contains(expected), "missing table {expected}: {actual:?}");
    }
}

#[test]
fn opening_v5_database_twice_is_idempotent() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");

    drop(Store::open(&path).unwrap());
    let first_schema = schema(&path);
    drop(Store::open(&path).unwrap());

    assert_eq!(user_version(&path), 5);
    assert_eq!(schema(&path), first_schema);
}

#[test]
fn opening_v4_database_migrates_to_v5_without_losing_data() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v1.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v2.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v3.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v4.sql")).unwrap();
    connection.pragma_update(None, "user_version", 4).unwrap();
    connection
        .execute(
            "INSERT INTO projects(key, name, created_at) VALUES ('DEMO', 'Kept', '2026-12-02T03:04:05.678Z')",
            [],
        )
        .unwrap();
    drop(connection);

    drop(Store::open(&path).unwrap());

    assert_eq!(user_version(&path), 5);
    let connection = Connection::open(path).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT name FROM projects WHERE key='DEMO'", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "Kept"
    );
    for table in ["recur_rules", "recur_occurrences"] {
        assert!(
            connection
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                    [table],
                    |row| row.get::<_, bool>(0)
                )
                .unwrap()
        );
    }
}

#[test]
fn opening_v1_database_migrates_to_v5_without_losing_existing_data() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v1.sql")).unwrap();
    connection.pragma_update(None, "user_version", 1).unwrap();
    connection
        .execute(
            "INSERT INTO projects(key, name, created_at) VALUES ('DEMO', 'Demo', '2026-12-02T03:04:05.678Z')",
            [],
        )
        .unwrap();
    drop(connection);

    drop(Store::open(&path).unwrap());

    assert_eq!(user_version(&path), 5);
    let connection = Connection::open(&path).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT name FROM projects WHERE key = 'DEMO'", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "Demo"
    );
    for table in ["project_aliases", "issue_key_aliases"] {
        let exists = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                [table],
                |row| row.get::<_, bool>(0),
            )
            .unwrap();
        assert!(exists, "missing migrated table {table}");
    }
}

#[test]
fn opening_v2_database_migrates_to_v5_and_keeps_legacy_events() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");
    let connection = Connection::open(&path).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v1.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v2.sql")).unwrap();
    connection.pragma_update(None, "user_version", 2).unwrap();
    connection
        .execute(
            "INSERT INTO events(at, actor, kind, new_value) VALUES ('2026-12-02T03:04:05.678Z', 'legacy', 'project_created', 'DEMO')",
            [],
        )
        .unwrap();
    drop(connection);

    drop(Store::open(&path).unwrap());

    assert_eq!(user_version(&path), 5);
    let connection = Connection::open(&path).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT actor, operation_id FROM events WHERE kind = 'project_created'", [], |row| Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<i64>>(1)?
            )),)
            .unwrap(),
        ("legacy".to_owned(), None)
    );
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

#[test]
fn concurrent_opens_of_a_v2_database_all_succeed() {
    // Two processes opening an old database at the same moment used to both decide a migration was due;
    // the second failed with "table operations already exists".
    for _ in 0..20 {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("tickets.db");
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(include_str!("../../src/store/schema_v1.sql")).unwrap();
        connection.execute_batch(include_str!("../../src/store/schema_v2.sql")).unwrap();
        connection.pragma_update(None, "user_version", 2).unwrap();
        // Databases created by rs-tickets are already in WAL mode; switching modes concurrently is a
        // different contention from the one under test.
        connection.pragma_update(None, "journal_mode", "WAL").unwrap();
        drop(connection);

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    Store::open(&path).map(|_| ()).map_err(|error| error.to_string())
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap().unwrap();
        }
        assert_eq!(user_version(&path), 5);
    }
}
