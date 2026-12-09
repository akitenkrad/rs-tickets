use std::collections::BTreeMap;
use std::fs;

use proptest::prelude::*;
use rs_tickets::store::{sqlite_canonical_json, SqliteApplier, Store};
use rs_tickets::sync::{apply, canonical_json, EntityUid, FileSink, Hlc, NoopSink, Op, OpId, OpSink, Operation, ReplicaId, State};
use rusqlite::Connection;
use serde_json::{json, Value};
use tempfile::tempdir;

fn uid(value: u128) -> EntityUid {
    EntityUid::from_u128(value)
}

fn operation(id: u128, wall: u64, target: EntityUid, action: Operation) -> Op {
    let replica = ReplicaId::from_u128(1);
    Op {
        id: OpId::from_u128(id),
        hlc: Hlc {
            wall_ms: wall,
            counter: 0,
            replica,
        },
        action,
        target,
        group: OpId::from_u128(10_000 + id / 2),
        actor: "test".to_owned(),
        replica,
    }
}

fn fields(entries: &[(&str, Value)]) -> BTreeMap<String, Value> {
    entries.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
}

fn connection() -> (tempfile::TempDir, Connection) {
    let temp = tempdir().unwrap();
    let path = temp.path().join("tickets.db");
    drop(Store::open(&path).unwrap());
    let connection = Connection::open(path).unwrap();
    connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    (temp, connection)
}

#[test]
fn file_sink_writes_one_json_line_per_operation_and_noop_sink_accepts_a_group() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("ops.jsonl");
    let operations = [
        operation(1, 10, uid(1), Operation::LabelAdd { label: "bug".to_owned() }),
        operation(
            2,
            11,
            uid(1),
            Operation::IssueSet {
                fields: fields(&[("summary", json!("changed"))]),
            },
        ),
    ];

    NoopSink.append_group(&operations).unwrap();
    let mut sink = FileSink::open(&path).unwrap();
    sink.append_group(&operations).unwrap();

    let lines = fs::read_to_string(path).unwrap().lines().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(lines.len(), 2);
    for (line, expected) in lines.iter().zip(&operations) {
        assert_eq!(Op::from_json_line(line).unwrap(), *expected);
    }
}

#[test]
fn sqlite_applier_resolves_pending_and_records_only_winning_changes() {
    let (_temp, mut connection) = connection();
    let project = uid(1);
    let issue = uid(2);
    let set_before_create = operation(
        1,
        30,
        issue,
        Operation::IssueSet {
            fields: fields(&[("summary", json!("new")), ("resolved_at", json!("2026-12-09T00:00:00.000Z"))]),
        },
    );
    let create_issue = operation(
        2,
        20,
        issue,
        Operation::IssueCreate {
            project: project.to_string(),
            seq: 1,
            fields: fields(&[("summary", json!("old")), ("status", json!("Open")), ("issue_type", json!("Task"))]),
        },
    );
    let stale = operation(
        3,
        10,
        issue,
        Operation::IssueSet {
            fields: fields(&[("summary", json!("stale"))]),
        },
    );
    let create_project = operation(
        4,
        5,
        project,
        Operation::ProjectSet {
            fields: fields(&[("key", json!("DEMO")), ("name", json!("Demo"))]),
        },
    );

    {
        let mut applier = SqliteApplier::new(&mut connection);
        for op in [&set_before_create, &create_issue, &stale] {
            applier.apply(op).unwrap();
        }
        assert_eq!(
            applier
                .connection()
                .query_row("SELECT COUNT(*) FROM pending_ops", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            3
        );
        applier.apply(&create_project).unwrap();
    }

    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM pending_ops", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );
    let row = connection
        .query_row(
            "SELECT key,summary,resolved_at,version FROM issues WHERE uid=?1",
            [issue.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(row, ("DEMO-1".to_owned(), "new".to_owned(), "2026-12-09T00:00:00.000Z".to_owned(), 2));
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM events WHERE op_id=?1", [stale.id.to_string()], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        connection
            .query_row("SELECT COUNT(DISTINCT group_id) FROM operations", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        3
    );
    assert!(sqlite_canonical_json(&connection).unwrap().contains("DEMO"));
}

#[test]
fn duplicate_issue_sequence_uses_uid_suffix_for_the_loser_even_when_winner_arrives_late() {
    let (_temp, mut connection) = connection();
    let project = uid(20);
    let winner = uid(0x1111);
    let loser = uid(0x2222);
    let project_op = operation(
        10,
        1,
        project,
        Operation::ProjectSet {
            fields: fields(&[("key", json!("DEMO")), ("name", json!("Demo"))]),
        },
    );
    let create = |id, wall, target| {
        operation(
            id,
            wall,
            target,
            Operation::IssueCreate {
                project: project.to_string(),
                seq: 7,
                fields: fields(&[("summary", json!("issue")), ("status", json!("Open")), ("issue_type", json!("Task"))]),
            },
        )
    };
    {
        let mut applier = SqliteApplier::new(&mut connection);
        applier.apply(&project_op).unwrap();
        applier.apply(&create(11, 20, loser)).unwrap();
        applier.apply(&create(12, 10, winner)).unwrap();
    }

    let winner_key: String = connection
        .query_row("SELECT key FROM issues WHERE uid=?1", [winner.to_string()], |row| row.get(0))
        .unwrap();
    let loser_key: String = connection
        .query_row("SELECT key FROM issues WHERE uid=?1", [loser.to_string()], |row| row.get(0))
        .unwrap();
    assert_eq!(winner_key, "DEMO-7");
    assert_eq!(loser_key, format!("DEMO-7~{}", loser.suffix4()));
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        max_shrink_iters: 1_024,
        ..ProptestConfig::default()
    })]

    #[test]
    fn sqlite_applier_matches_reference_model_with_random_order_and_duplicates(
        (operations, seed) in super::sync_convergence::sqlite_operation_strategy(),
    ) {
        let mut ordered: Vec<_> = operations.iter().collect();
        ordered.sort_by_key(|operation| (operation.hlc, operation.id));
        let mut reference = State::default();
        for operation in ordered {
            apply(&mut reference, operation);
        }

        let mut delivery = operations.clone();
        let mut duplicates = operations
            .iter()
            .filter(|operation| (operation.id.as_ulid().0 as u64 ^ seed).is_multiple_of(8))
            .cloned()
            .collect::<Vec<_>>();
        if duplicates.is_empty() {
            duplicates.push(operations[seed as usize % operations.len()].clone());
        }
        delivery.extend(duplicates);
        super::sync_convergence::scramble(&mut delivery, seed);

        let temp = tempdir().unwrap();
        let path = temp.path().join("tickets.db");
        drop(Store::open(&path).unwrap());
        let mut connection = Connection::open(path).unwrap();
        connection.execute_batch("PRAGMA foreign_keys=ON").unwrap();
        let mut applier = SqliteApplier::new(&mut connection);
        for operation in &delivery {
            applier.apply(operation).unwrap();
        }
        let pending: i64 = applier
            .connection()
            .query_row("SELECT COUNT(*) FROM pending_ops", [], |row| row.get(0))
            .unwrap();
        prop_assert_eq!(pending, 0);
        let actual = sqlite_canonical_json(applier.connection()).unwrap();
        prop_assert_eq!(actual, canonical_json(&reference));
    }
}
