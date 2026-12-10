//! P2: the origin of imported rows (`comments.source` / `external_id`, `links.external_id`,
//! `sprints.external_id`) travels on the operation that creates the row, so a second machine and
//! `sync rebuild` keep it.

use std::collections::{BTreeMap, BTreeSet};

use rs_tickets::store::{SqliteApplier, Store, sqlite_canonical_json};
use rs_tickets::sync::{EntityUid, Hlc, Op, OpId, Operation, ReplicaId, State, apply, canonical_json};
use rusqlite::Connection;
use serde_json::{Value, json};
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
        group: OpId::from_u128(10_000 + id),
        actor: "test".to_owned(),
        replica,
        cmd: None,
    }
}

fn fields(entries: &[(&str, Value)]) -> BTreeMap<String, Value> {
    entries.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
}

fn data(op: &Op) -> serde_json::Map<String, Value> {
    serde_json::from_str::<Value>(&op.to_json_line()).unwrap()["data"]
        .as_object()
        .unwrap()
        .clone()
}

#[test]
fn origins_are_written_only_when_present_and_old_lines_still_read() {
    let with = [
        Operation::CommentAdd {
            issue: uid(1),
            body: "b".to_owned(),
            source: Some("jira".to_owned()),
            external_id: Some("10001".to_owned()),
        },
        Operation::LinkAdd {
            link_type: "blocks".to_owned(),
            link: uid(2),
            external_id: Some("20001".to_owned()),
        },
        Operation::SprintCreate {
            project: "TASK".to_owned(),
            seq: 1,
            fields: fields(&[("name", json!("S1"))]),
            external_id: Some("30001".to_owned()),
        },
    ];
    for (index, action) in with.into_iter().enumerate() {
        let op = operation(index as u128 + 1, 10, uid(9), action);
        let line = op.to_json_line();
        assert_eq!(Op::from_json_line(&line).unwrap(), op);
        assert!(data(&op).contains_key("external_id"), "{line}");
        // The same line without the origin (a log written before P2) reads as an operation without it.
        let mut value = serde_json::from_str::<Value>(&line).unwrap();
        let object = value["data"].as_object_mut().unwrap();
        object.remove("external_id");
        object.remove("source");
        let old = Op::from_json_line(&serde_json::to_string(&value).unwrap()).unwrap();
        match old.action {
            Operation::CommentAdd { source, external_id, .. } => assert_eq!((source, external_id), (None, None)),
            Operation::LinkAdd { external_id, .. } | Operation::SprintCreate { external_id, .. } => assert_eq!(external_id, None),
            other => panic!("{other:?}"),
        }
    }
    let without = operation(
        5,
        10,
        uid(9),
        Operation::SprintCreate {
            project: "TASK".to_owned(),
            seq: 1,
            fields: BTreeMap::new(),
            external_id: None,
        },
    );
    assert!(!data(&without).contains_key("external_id"));
    let sprint = Op::from_json_line(&without.to_json_line()).unwrap();
    let Operation::SprintCreate { fields, .. } = sprint.action else {
        panic!()
    };
    assert!(fields.is_empty(), "external_id must not become a sprint field");
}

/// A project, two issues, an imported comment, a sprint, and a link added twice with different
/// external ids: the `links` row takes the earliest add's id, whatever the delivery order, and the
/// reference model agrees with SQLite.
#[test]
fn the_earliest_link_add_gives_the_external_id_in_any_order() {
    let (project, first, second, comment, sprint) = (uid(30), uid(31), uid(32), uid(33), uid(34));
    let setup = [
        operation(
            1,
            1,
            project,
            Operation::ProjectSet {
                fields: fields(&[("key", json!("DEMO")), ("name", json!("Demo"))]),
            },
        ),
        operation(
            2,
            2,
            first,
            Operation::IssueCreate {
                project: project.to_string(),
                seq: 1,
                fields: fields(&[("summary", json!("one")), ("status", json!("Open")), ("issue_type", json!("Task"))]),
            },
        ),
        operation(
            3,
            3,
            second,
            Operation::IssueCreate {
                project: project.to_string(),
                seq: 2,
                fields: fields(&[("summary", json!("two")), ("status", json!("Open")), ("issue_type", json!("Task"))]),
            },
        ),
        operation(
            4,
            4,
            comment,
            Operation::CommentAdd {
                issue: first,
                body: "imported".to_owned(),
                source: Some("jira".to_owned()),
                external_id: Some("c-1".to_owned()),
            },
        ),
        operation(
            5,
            5,
            sprint,
            Operation::SprintCreate {
                project: project.to_string(),
                seq: 1,
                fields: fields(&[("name", json!("S1"))]),
                external_id: Some("s-1".to_owned()),
            },
        ),
    ];
    let early = operation(
        7,
        7,
        first,
        Operation::LinkAdd {
            link_type: "blocks".to_owned(),
            link: second,
            external_id: Some("l-early".to_owned()),
        },
    );
    let late = operation(
        8,
        9,
        first,
        Operation::LinkAdd {
            link_type: "blocks".to_owned(),
            link: second,
            external_id: Some("l-late".to_owned()),
        },
    );
    let remove_early = operation(
        9,
        10,
        first,
        Operation::LinkRemove {
            link_type: "blocks".to_owned(),
            link: second,
            tags: BTreeSet::from([early.id]),
        },
    );

    let mut reference = State::default();
    for op in setup.iter().chain([&early, &late, &remove_early]) {
        apply(&mut reference, op);
    }
    for order in [
        [&late, &early, &remove_early],
        [&remove_early, &early, &late],
        [&early, &late, &remove_early],
    ] {
        let temp = tempdir().unwrap();
        let path = temp.path().join("tickets.db");
        drop(Store::open(&path).unwrap());
        let mut connection = Connection::open(&path).unwrap();
        let mut applier = SqliteApplier::new(&mut connection);
        for op in setup.iter().chain(order) {
            applier.apply(op).unwrap();
        }
        let connection = applier.connection();
        let link: String = connection.query_row("SELECT external_id FROM links", [], |row| row.get(0)).unwrap();
        assert_eq!(link, "l-early", "the removed earliest add still names the row");
        let comment: (String, String) = connection
            .query_row("SELECT source,external_id FROM comments", [], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap();
        assert_eq!(comment, ("jira".to_owned(), "c-1".to_owned()));
        let sprint: String = connection.query_row("SELECT external_id FROM sprints", [], |row| row.get(0)).unwrap();
        assert_eq!(sprint, "s-1");
        assert_eq!(sqlite_canonical_json(connection).unwrap(), canonical_json(&reference));
    }
}
