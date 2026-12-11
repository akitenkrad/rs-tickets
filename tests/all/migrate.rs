use std::collections::BTreeSet;
use std::fs::File;
use std::path::Path;
use std::process::Command;

use rs_tickets::store::{Store, ensure_sync_metadata};
use rusqlite::Connection;
use tempfile::TempDir;

const TABLES: [&str; 31] = [
    "projects",
    "project_aliases",
    "issue_types",
    "issue_type_aliases",
    "statuses",
    "priorities",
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
    "label_tags",
    "link_tags",
    "field_clock",
    "tombstones",
    "occurrence_claims",
    "applied_ops",
    "replica_state",
    "pending_ops",
    "project_values",
    "sprint_member_tags",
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
fn empty_database_migrates_to_v7_with_every_table() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");
    File::create(&path).unwrap();

    drop(Store::open(&path).unwrap());

    assert_eq!(user_version(&path), 7);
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

    assert_eq!(user_version(&path), 7);
    assert_eq!(schema(&path), first_schema);
}

#[test]
fn opening_v4_database_migrates_to_v7_without_losing_data() {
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

    assert_eq!(user_version(&path), 7);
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
fn opening_v1_database_migrates_to_v7_without_losing_existing_data() {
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

    assert_eq!(user_version(&path), 7);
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
fn opening_v2_database_migrates_to_v7_and_keeps_legacy_events() {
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

    assert_eq!(user_version(&path), 7);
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
        assert_eq!(user_version(&path), 7);
    }
}

#[test]
fn an_old_database_locked_past_the_busy_timeout_is_opened_once_the_lock_is_released() {
    // On a slow disk several commands opening the same old database can keep it locked for longer
    // than the 5-second busy timeout; opening must wait and try again rather than fail.
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");
    let holder = Connection::open(&path).unwrap();
    holder.execute_batch(include_str!("../../src/store/schema_v1.sql")).unwrap();
    holder.execute_batch(include_str!("../../src/store/schema_v2.sql")).unwrap();
    holder.pragma_update(None, "user_version", 2).unwrap();
    holder.pragma_update(None, "journal_mode", "WAL").unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();

    let opener = {
        let path = path.clone();
        std::thread::spawn(move || Store::open(&path).map(|_| ()).map_err(|error| error.to_string()))
    };
    std::thread::sleep(std::time::Duration::from_millis(6_500));
    holder.execute_batch("COMMIT").unwrap();
    drop(holder);

    opener.join().unwrap().unwrap();
    assert_eq!(user_version(&path), 7);
}

#[test]
fn opening_v5_database_migrates_to_v7_and_backfills_sync_metadata_idempotently() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("tickets.db");
    let mut connection = Connection::open(&path).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v1.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v2.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v3.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v4.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v5.sql")).unwrap();
    connection.pragma_update(None, "user_version", 5).unwrap();
    connection
        .execute_batch(
            "INSERT INTO projects(key,name,created_at) VALUES ('DEMO','Demo','2026-12-01T00:00:00.000Z');
             INSERT INTO issue_types(project_key,name,hierarchy,position) VALUES ('DEMO','Task',0,0);
             INSERT INTO statuses(project_key,name,category,position) VALUES ('DEMO','Open','new',0);
             INSERT INTO issues(key,project_key,seq,issue_type,summary,status,created_at,updated_at)
               VALUES ('DEMO-1','DEMO',1,'Task','One','Open','2026-12-01T00:00:00.000Z','2026-12-01T00:00:00.000Z'),
                      ('DEMO-2','DEMO',2,'Task','Two','Open','2026-12-01T00:00:00.000Z','2026-12-01T00:00:00.000Z');
             INSERT INTO labels(issue_key,label) VALUES ('DEMO-1','bug');
             INSERT INTO comments(issue_key,body_md,created_at,updated_at)
               VALUES ('DEMO-1','comment','2026-12-01T00:00:00.000Z','2026-12-01T00:00:00.000Z');
             INSERT INTO links(link_type,source_key,target_key,created_at)
               VALUES ('Blocks','DEMO-1','DEMO-2','2026-12-01T00:00:00.000Z');
             INSERT INTO sprints(project_key,name,state,created_at)
               VALUES ('DEMO','Sprint 1','future','2026-12-01T00:00:00.000Z');
             INSERT INTO sprint_issues(sprint_id,issue_key,added_at)
               VALUES (1,'DEMO-1','2026-12-01T00:00:00.000Z');
             INSERT INTO views(project_key,name,definition,created_at,updated_at)
               VALUES ('DEMO','mine','{}','2026-12-01T00:00:00.000Z','2026-12-01T00:00:00.000Z');
             INSERT INTO recur_rules(project_key,name,summary_template,issue_type,labels,frequency,duration_days,first_date,created_at,updated_at)
               VALUES ('DEMO','weekly','Weekly','Task','[]','weekly',7,'2026-12-01','2026-12-01T00:00:00.000Z','2026-12-01T00:00:00.000Z');
             INSERT INTO recur_occurrences(rule_id,occurrence_date,seq,issue_key,created_at)
               VALUES (1,'2026-12-01',1,'DEMO-1','2026-12-01T00:00:00.000Z');",
        )
        .unwrap();
    drop(connection);

    drop(Store::open(&path).unwrap());

    assert_eq!(user_version(&path), 7);
    connection = Connection::open(&path).unwrap();
    connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    for table in ["projects", "issues", "comments", "links", "sprints", "views", "recur_rules"] {
        let missing: i64 = connection
            .query_row(&format!("SELECT COUNT(*) FROM {table} WHERE uid IS NULL"), [], |row| row.get(0))
            .unwrap();
        assert_eq!(missing, 0, "missing uid in {table}");
    }
    assert_eq!(
        connection.query_row("SELECT seq FROM sprints", [], |row| row.get::<_, i64>(0)).unwrap(),
        1
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM label_tags", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM link_tags", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM sprint_issues WHERE tag IS NOT NULL", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let before: i64 = connection.query_row("SELECT total_changes()", [], |row| row.get(0)).unwrap();
    ensure_sync_metadata(&mut connection).unwrap();
    ensure_sync_metadata(&mut connection).unwrap();
    assert_eq!(
        connection.query_row("SELECT total_changes()", [], |row| row.get::<_, i64>(0)).unwrap(),
        before
    );
    for (table, expected) in [
        ("projects", 1_i64),
        ("issues", 2),
        ("comments", 1),
        ("links", 1),
        ("sprints", 1),
        ("sprint_issues", 1),
        ("views", 1),
        ("recur_rules", 1),
        ("recur_occurrences", 1),
    ] {
        assert_eq!(
            connection
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get::<_, i64>(0))
                .unwrap(),
            expected,
            "row count changed in {table}"
        );
    }
}
