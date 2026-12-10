use std::collections::{BTreeMap, BTreeSet};

use rs_tickets::sync::{EntityUid, Hlc, Op, OpError, OpId, Operation, ReplicaId};
use serde_json::{Value, json};

fn replica(value: u128) -> ReplicaId {
    ReplicaId::from_u128(value)
}

fn uid(value: u128) -> EntityUid {
    EntityUid::from_u128(value)
}

fn op_id(value: u128) -> OpId {
    OpId::from_u128(value)
}

fn fields(entries: &[(&str, Value)]) -> BTreeMap<String, Value> {
    entries.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
}

fn operation(id: u128, action: Operation) -> Op {
    let replica = replica(1);
    Op {
        id: op_id(id),
        hlc: Hlc {
            wall_ms: 1_700_000_000_000 + id as u64,
            counter: 0,
            replica,
        },
        action,
        target: uid(100 + id),
        group: op_id(1_000 + id),
        actor: "テスト\nactor".to_owned(),
        replica,
        cmd: None,
    }
}

#[test]
fn every_operation_round_trips_byte_for_byte() {
    let observed = BTreeSet::from([op_id(3), op_id(4)]);
    let all = vec![
        Operation::IssueCreate {
            project: "TASK".to_owned(),
            seq: 7,
            fields: fields(&[("title", json!("題")), ("status", json!("open"))]),
        },
        Operation::IssueSet {
            fields: fields(&[("status", json!("done")), ("resolved_at", json!(null))]),
        },
        Operation::IssueRekey { seq: 8 },
        Operation::LabelAdd { label: "重要".to_owned() },
        Operation::LabelRemove {
            label: "重要".to_owned(),
            tags: observed.clone(),
        },
        Operation::CommentAdd {
            issue: uid(1),
            body: "本文".to_owned(),
            source: None,
            external_id: None,
        },
        Operation::CommentEdit {
            body: "編集後".to_owned()
        },
        Operation::CommentDelete,
        Operation::LinkAdd {
            link_type: "blocks".to_owned(),
            link: uid(2),
            external_id: None,
        },
        Operation::LinkRemove {
            link_type: "relates".to_owned(),
            link: uid(2),
            tags: observed.clone(),
        },
        Operation::SprintCreate {
            project: "TASK".to_owned(),
            seq: 2,
            fields: fields(&[("name", json!("S2"))]),
            external_id: None,
        },
        Operation::SprintSet {
            fields: fields(&[("name", json!("Sprint 2"))]),
        },
        Operation::SprintDelete,
        Operation::SprintMemberAdd { issue: uid(3) },
        Operation::SprintMemberRemove {
            issue: uid(3),
            tags: observed.clone(),
            retract: true,
        },
        Operation::ViewPut {
            definition: json!({"query": "status = open", "columns": ["key", "title"]}),
        },
        Operation::ViewDelete,
        Operation::RecurPut {
            definition: json!({"title": "weekly", "weekday": 1}),
        },
        Operation::RecurDelete,
        Operation::RecurOccur {
            date: "2026-12-09".to_owned(),
            issue: uid(4),
            seq: None,
        },
        Operation::ProjectSet {
            fields: fields(&[("name", json!("Tasks"))]),
        },
    ];

    for (index, action) in all.into_iter().enumerate() {
        let original = operation(index as u128 + 1, action);
        let line = original.to_json_line();
        let parsed = Op::from_json_line(&line).unwrap();

        assert_eq!(parsed, original);
        assert_eq!(parsed.to_json_line().as_bytes(), line.as_bytes());
        assert!(line.ends_with('\n'));
        assert!(!line[..line.len() - 1].contains(" \""));
        assert!(line.starts_with("{\"v\":1,\"id\":"));
        assert!(line.contains(",\"hlc\":"));
        assert!(line.contains(",\"op\":"));
        assert!(line.contains(",\"target\":"));
        assert!(line.contains(",\"data\":"));
        assert!(line.contains(",\"group\":"));
        assert!(line.contains(",\"actor\":"));
        assert!(line.contains(",\"replica\":"));
    }
}

#[test]
fn sprint_member_remove_defaults_retract_to_false_and_omits_it_when_false() {
    let original = operation(
        1,
        Operation::SprintMemberRemove {
            issue: uid(3),
            tags: BTreeSet::from([op_id(4)]),
            retract: false,
        },
    );
    let line = original.to_json_line();
    assert!(!line.contains("retract"));

    let parsed = Op::from_json_line(&line).unwrap();
    assert_eq!(parsed, original);
}

#[test]
fn data_keys_are_sorted() {
    let line = operation(
        1,
        Operation::IssueCreate {
            project: "TASK".to_owned(),
            seq: 1,
            fields: fields(&[("zeta", json!(1)), ("alpha", json!(2))]),
        },
    )
    .to_json_line();

    let alpha = line.find("\"alpha\"").unwrap();
    let project = line.find("\"project\"").unwrap();
    let seq = line.find("\"seq\"").unwrap();
    let zeta = line.find("\"zeta\"").unwrap();
    assert!(alpha < project && project < seq && seq < zeta);
}

#[test]
fn unknown_operation_and_new_version_are_errors() {
    let valid = operation(1, Operation::CommentDelete).to_json_line();
    let unknown = valid.replace("comment.delete", "future.op");
    let newer = valid.replacen("\"v\":1", "\"v\":2", 1);

    assert!(matches!(
        Op::from_json_line(&unknown),
        Err(OpError::UnknownOp(name)) if name == "future.op"
    ));
    assert!(matches!(Op::from_json_line(&newer), Err(OpError::UnsupportedVersion(2))));
}
