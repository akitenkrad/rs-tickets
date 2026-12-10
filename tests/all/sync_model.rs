use std::collections::{BTreeMap, BTreeSet};

use rs_tickets::sync::{EntityUid, Hlc, Op, OpId, Operation, ReplicaId, State, apply, canonical_json};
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

fn op(id: u128, wall: u64, source: u128, target: EntityUid, action: Operation) -> Op {
    let replica = replica(source);
    Op {
        id: op_id(id),
        hlc: Hlc {
            wall_ms: wall,
            counter: 0,
            replica,
        },
        action,
        target,
        group: op_id(10_000 + id),
        actor: "test".to_owned(),
        replica,
        cmd: None,
    }
}

fn create(id: u128, wall: u64, source: u128, target: EntityUid, seq: u64) -> Op {
    op(
        id,
        wall,
        source,
        target,
        Operation::IssueCreate {
            project: "TASK".to_owned(),
            seq,
            fields: fields(&[("title", json!(format!("issue-{id}")))]),
        },
    )
}

#[test]
fn scalar_lww_is_independent_of_delivery_order() {
    let issue = uid(1);
    let older = op(
        1,
        10,
        1,
        issue,
        Operation::IssueSet {
            fields: fields(&[("status", json!("open"))]),
        },
    );
    let newer = op(
        2,
        20,
        2,
        issue,
        Operation::IssueSet {
            fields: fields(&[("status", json!("done"))]),
        },
    );
    let mut forward = State::default();
    let mut reverse = State::default();

    apply(&mut forward, &older);
    apply(&mut forward, &newer);
    apply(&mut reverse, &newer);
    apply(&mut reverse, &older);

    assert_eq!(forward.issue_field(issue, "status"), Some(&json!("done")));
    assert_eq!(canonical_json(&forward), canonical_json(&reverse));
}

#[test]
fn observed_remove_does_not_remove_concurrent_add() {
    let issue = uid(1);
    let add_seen = op(1, 10, 1, issue, Operation::LabelAdd { label: "bug".to_owned() });
    let add_concurrent = op(2, 10, 2, issue, Operation::LabelAdd { label: "bug".to_owned() });
    let remove = op(
        3,
        20,
        1,
        issue,
        Operation::LabelRemove {
            label: "bug".to_owned(),
            tags: BTreeSet::from([add_seen.id]),
        },
    );
    let mut state = State::default();

    for operation in [&remove, &add_concurrent, &add_seen] {
        apply(&mut state, operation);
    }

    assert_eq!(state.labels(issue), BTreeSet::from(["bug".to_owned()]));
    assert_eq!(state.label_tags(issue, "bug"), BTreeSet::from([add_concurrent.id]));
}

#[test]
fn link_and_sprint_membership_use_observed_remove_sets() {
    let source = uid(1);
    let link = uid(2);
    let sprint = uid(3);
    let member = uid(4);
    let link_seen = op(
        1,
        10,
        1,
        source,
        Operation::LinkAdd {
            link_type: "blocks".to_owned(),
            link,
            external_id: None,
        },
    );
    let link_concurrent = op(
        2,
        10,
        2,
        source,
        Operation::LinkAdd {
            link_type: "blocks".to_owned(),
            link,
            external_id: None,
        },
    );
    let link_remove = op(
        3,
        20,
        1,
        source,
        Operation::LinkRemove {
            link_type: "blocks".to_owned(),
            link,
            tags: BTreeSet::from([link_seen.id]),
        },
    );
    let member_seen = op(4, 10, 1, sprint, Operation::SprintMemberAdd { issue: member });
    let member_concurrent = op(5, 10, 2, sprint, Operation::SprintMemberAdd { issue: member });
    let member_remove = op(
        6,
        20,
        1,
        sprint,
        Operation::SprintMemberRemove {
            issue: member,
            tags: BTreeSet::from([member_seen.id]),
            retract: false,
        },
    );
    let mut state = State::default();

    for operation in [
        &link_remove,
        &link_seen,
        &link_concurrent,
        &member_remove,
        &member_concurrent,
        &member_seen,
    ] {
        apply(&mut state, operation);
    }

    assert_eq!(state.links(source), BTreeSet::from([("blocks".to_owned(), link)]));
    assert_eq!(state.link_tags(source, "blocks", link), BTreeSet::from([link_concurrent.id]));
    assert_eq!(state.sprint_members(sprint), BTreeSet::from([member]));
    assert_eq!(state.sprint_member_tags(sprint, member), BTreeSet::from([member_concurrent.id]));
}

#[test]
fn removing_one_link_type_preserves_another_between_the_same_issues() {
    let source = uid(1);
    let target = uid(2);
    let blocks = op(
        1,
        10,
        1,
        source,
        Operation::LinkAdd {
            link_type: "blocks".to_owned(),
            link: target,
            external_id: None,
        },
    );
    let relates = op(
        2,
        20,
        1,
        source,
        Operation::LinkAdd {
            link_type: "relates".to_owned(),
            link: target,
            external_id: None,
        },
    );
    let remove_relates = op(
        3,
        30,
        1,
        source,
        Operation::LinkRemove {
            link_type: "relates".to_owned(),
            link: target,
            tags: BTreeSet::from([relates.id]),
        },
    );
    let mut state = State::default();

    for operation in [&blocks, &relates, &remove_relates] {
        apply(&mut state, operation);
    }

    assert_eq!(state.links(source), BTreeSet::from([("blocks".to_owned(), target)]));
    assert_eq!(state.link_tags(source, "blocks", target), BTreeSet::from([blocks.id]));
    assert!(state.link_tags(source, "relates", target).is_empty());
}

#[test]
fn comment_sprint_and_project_fields_are_lww() {
    let comment = uid(10);
    let sprint = uid(20);
    let project = uid(30);
    let comment_add = op(
        1,
        10,
        1,
        comment,
        Operation::CommentAdd {
            issue: uid(1),
            body: "old".to_owned(),
            source: None,
            external_id: None,
        },
    );
    let comment_edit = op(2, 20, 2, comment, Operation::CommentEdit { body: "new".to_owned() });
    let sprint_create = op(
        3,
        10,
        1,
        sprint,
        Operation::SprintCreate {
            project: "TASK".to_owned(),
            seq: 1,
            fields: fields(&[("name", json!("old"))]),
            external_id: None,
        },
    );
    let sprint_set = op(
        4,
        20,
        2,
        sprint,
        Operation::SprintSet {
            fields: fields(&[("name", json!("new"))]),
        },
    );
    let project_new = op(
        5,
        20,
        2,
        project,
        Operation::ProjectSet {
            fields: fields(&[("workflow", json!("new"))]),
        },
    );
    let project_old = op(
        6,
        10,
        1,
        project,
        Operation::ProjectSet {
            fields: fields(&[("workflow", json!("old"))]),
        },
    );
    let mut state = State::default();

    for operation in [&comment_edit, &comment_add, &sprint_set, &sprint_create, &project_new, &project_old] {
        apply(&mut state, operation);
    }

    assert_eq!(state.comment(comment).unwrap().body.as_deref(), Some("new"));
    assert_eq!(state.sprint(sprint).unwrap().fields["name"], json!("new"));
    assert_eq!(state.project_field(project, "workflow"), Some(&json!("new")));
}

#[test]
fn comment_and_sprint_delete_are_permanent_tombstones() {
    let comment = uid(10);
    let sprint = uid(20);
    let delete_comment = op(1, 5, 1, comment, Operation::CommentDelete);
    let add_comment = op(
        2,
        20,
        2,
        comment,
        Operation::CommentAdd {
            issue: uid(1),
            body: "late add".to_owned(),
            source: None,
            external_id: None,
        },
    );
    let edit_comment = op(
        3,
        30,
        2,
        comment,
        Operation::CommentEdit {
            body: "late edit".to_owned(),
        },
    );
    let delete_sprint = op(4, 5, 1, sprint, Operation::SprintDelete);
    let create_sprint = op(
        5,
        20,
        2,
        sprint,
        Operation::SprintCreate {
            project: "TASK".to_owned(),
            seq: 1,
            fields: BTreeMap::new(),
            external_id: None,
        },
    );
    let mut state = State::default();

    for operation in [&edit_comment, &add_comment, &delete_comment, &create_sprint, &delete_sprint] {
        apply(&mut state, operation);
    }

    assert!(state.comment(comment).unwrap().deleted);
    assert!(state.sprint(sprint).unwrap().deleted);

    let before = canonical_json(&state);
    apply(&mut state, &edit_comment);
    apply(&mut state, &create_sprint);
    assert_eq!(canonical_json(&state), before);
}

#[test]
fn set_before_create_is_retained_and_create_controls_existence() {
    let issue = uid(1);
    let set = op(
        1,
        20,
        1,
        issue,
        Operation::IssueSet {
            fields: fields(&[("title", json!("new title"))]),
        },
    );
    let create = create(2, 10, 2, issue, 1);
    let mut state = State::default();

    apply(&mut state, &set);
    assert!(!state.issue_exists(issue));
    assert_eq!(state.issue_field(issue, "title"), Some(&json!("new title")));
    apply(&mut state, &create);

    assert!(state.issue_exists(issue));
    assert_eq!(state.issue_field(issue, "title"), Some(&json!("new title")));
}

#[test]
fn recurrence_chooses_earliest_and_reports_duplicates() {
    let rule = uid(10);
    let early_issue = uid(1);
    let late_issue = uid(2);
    let early = op(
        1,
        10,
        1,
        rule,
        Operation::RecurOccur {
            date: "2026-12-09".to_owned(),
            issue: early_issue,
            seq: None,
        },
    );
    let late = op(
        2,
        20,
        2,
        rule,
        Operation::RecurOccur {
            date: "2026-12-09".to_owned(),
            issue: late_issue,
            seq: None,
        },
    );
    let mut state = State::default();

    apply(&mut state, &late);
    apply(&mut state, &early);
    apply(&mut state, &late);

    assert_eq!(state.occurrence(rule, "2026-12-09"), Some(early_issue));
    let duplicates = state.duplicate_occurrences();
    assert_eq!(duplicates.len(), 1);
    assert_eq!(duplicates[0].winner, early_issue);
    assert_eq!(duplicates[0].duplicate, late_issue);
}

#[test]
fn sequence_conflicts_rekey_and_conflict_again() {
    let winner = uid(0x1111);
    let loser = uid(0x2222);
    let third = uid(0x3333);
    let mut state = State::default();
    let early = create(1, 10, 1, winner, 7);
    let late = create(2, 20, 2, loser, 7);
    let third_create = create(3, 15, 3, third, 8);

    for operation in [&late, &third_create, &early] {
        apply(&mut state, operation);
    }

    assert_eq!(state.display_key(winner).as_deref(), Some("TASK-7"));
    assert_eq!(state.display_key(loser).as_deref(), Some(format!("TASK-7~{}", loser.suffix4()).as_str()));
    assert_eq!(state.seq_conflicts().len(), 1);
    assert_eq!(state.seq_conflicts()[0].winner, winner);
    assert_eq!(state.seq_conflicts()[0].loser, loser);
    assert_eq!(state.seq_conflicts()[0].created_by, replica(2));
    assert_eq!(state.losers_created_by(replica(2)), vec![loser]);
    assert_eq!(state.next_seq("TASK"), 9);

    let rekey_clear = op(4, 30, 2, loser, Operation::IssueRekey { seq: 9 });
    apply(&mut state, &rekey_clear);
    assert!(state.seq_conflicts().is_empty());
    assert_eq!(state.display_key(loser).as_deref(), Some("TASK-9"));
    assert_eq!(state.next_seq("TASK"), 10);

    let rekey_conflict = op(5, 40, 2, loser, Operation::IssueRekey { seq: 8 });
    apply(&mut state, &rekey_conflict);
    let conflict = state.seq_conflicts();
    assert_eq!(conflict.len(), 1);
    assert_eq!(conflict[0].winner, third);
    assert_eq!(conflict[0].loser, loser);
}

#[test]
fn rekey_does_not_displace_an_earlier_claim_on_the_destination_sequence() {
    let first_seq_five = uid(0xBBBB);
    let rekeyed = uid(0xAAAA);
    let seq_six_holder = uid(0xCCCC);
    let rekeyed_creator = replica(2);
    let mut state = State::default();

    apply(&mut state, &create(1, 0, 1, first_seq_five, 5));
    apply(&mut state, &create(2, 1, 2, rekeyed, 5));
    apply(&mut state, &create(3, 5, 3, seq_six_holder, 6));
    apply(&mut state, &op(4, 10, 2, rekeyed, Operation::IssueRekey { seq: 6 }));

    let conflicts = state.seq_conflicts();
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].winner, seq_six_holder);
    assert_eq!(conflicts[0].loser, rekeyed);
    assert_eq!(state.losers_created_by(rekeyed_creator), vec![rekeyed]);
}

#[test]
fn view_and_recurrence_definitions_use_lww_including_delete() {
    let view = uid(1);
    let rule = uid(2);
    let mut state = State::default();
    let view_put = op(
        1,
        10,
        1,
        view,
        Operation::ViewPut {
            definition: json!({"q": "open"}),
        },
    );
    let view_delete = op(2, 20, 2, view, Operation::ViewDelete);
    let stale_view_put = op(
        3,
        15,
        3,
        view,
        Operation::ViewPut {
            definition: json!({"q": "stale"}),
        },
    );
    let recur_delete = op(4, 10, 1, rule, Operation::RecurDelete);
    let recur_put = op(
        5,
        20,
        2,
        rule,
        Operation::RecurPut {
            definition: json!({"period": "week"}),
        },
    );

    for operation in [&view_delete, &stale_view_put, &view_put, &recur_put, &recur_delete] {
        apply(&mut state, operation);
    }

    assert_eq!(state.view(view), None);
    assert_eq!(state.recurrence(rule), Some(&json!({"period": "week"})));
}

#[test]
fn issue_project_is_a_uid_display_key_uses_project_key_and_updated_at_is_max_wall_time() {
    let project = uid(90);
    let issue = uid(91);
    let mut state = State::default();
    let create_project = op(
        1,
        5,
        1,
        project,
        Operation::ProjectSet {
            fields: fields(&[("key", json!("DEMO")), ("name", json!("Demo"))]),
        },
    );
    let create_issue = op(
        2,
        20,
        1,
        issue,
        Operation::IssueCreate {
            project: project.to_string(),
            seq: 7,
            fields: fields(&[("summary", json!("Issue")), ("due_date", Value::Null)]),
        },
    );
    let older_set = op(
        3,
        10,
        2,
        issue,
        Operation::IssueSet {
            fields: fields(&[("status", json!("Open"))]),
        },
    );

    for operation in [&create_issue, &older_set, &create_project] {
        apply(&mut state, operation);
    }

    assert_eq!(state.display_key(issue).as_deref(), Some("DEMO-7"));
    let canonical: Value = serde_json::from_str(&canonical_json(&state)).unwrap();
    let issue_json = &canonical["issues"][issue.to_string()];
    assert_eq!(issue_json["updated_at"], json!(20));
    assert!(issue_json["fields"].get("due_date").is_none());
}
