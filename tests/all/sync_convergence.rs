use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use rs_tickets::sync::{CommandHeader, EntityUid, Hlc, HlcClock, Op, OpId, Operation, ReplicaId, State, apply, canonical_json};
use serde_json::json;

const ISSUE_COUNT: u8 = 4;
const COMMENT_COUNT: u8 = 3;
const LINK_COUNT: u8 = 2;
const LINK_TYPE_COUNT: u8 = 2;
const SPRINT_COUNT: u8 = 2;
const LABEL_COUNT: u8 = 2;
const DATE_COUNT: u8 = 2;
const OPERATION_KIND_COUNT: usize = 22;
const PROJECT_COUNT: u8 = 3;

fn issue(index: u8) -> EntityUid {
    EntityUid::from_u128(100 + u128::from(index % ISSUE_COUNT))
}

fn comment(index: u8) -> EntityUid {
    EntityUid::from_u128(200 + u128::from(index % COMMENT_COUNT))
}

/// External ids (P2): absent for a third of the creates; otherwise unique to the entity (the
/// columns are UNIQUE) and different between concurrent creates of the same entity, so that the
/// winning create decides.
fn external_id(target: EntityUid, value: u16) -> Option<String> {
    (!value.is_multiple_of(3)).then(|| format!("{target}-{}", value % 3))
}

/// A comment's origin: absent, `jira`, or the column's default `local` written out.
fn comment_source(value: u16) -> Option<String> {
    match value % 4 {
        1 => Some("jira".to_owned()),
        2 => Some("local".to_owned()),
        _ => None,
    }
}

/// A link's external id: unique to its `links` row (database type, source, target), and
/// different between the adds of one row, so that the earliest add decides.
fn link_external_id(source: EntityUid, link_type: &str, target: EntityUid, salt: u8) -> Option<String> {
    (!salt.is_multiple_of(3)).then(|| format!("{}/{source}/{target}-{}", rs_tickets::sync::database_link_type(link_type), salt % 5))
}

fn link(index: u8) -> EntityUid {
    issue(index % ISSUE_COUNT)
}

fn link_type(index: u8) -> String {
    ["blocks", "relates"][usize::from(index % LINK_TYPE_COUNT)].to_owned()
}

fn sprint(index: u8) -> EntityUid {
    EntityUid::from_u128(400 + u128::from(index % SPRINT_COUNT))
}

fn view() -> EntityUid {
    EntityUid::from_u128(500)
}

fn recurrence() -> EntityUid {
    EntityUid::from_u128(600)
}

fn project(index: u8) -> EntityUid {
    EntityUid::from_u128(700 + u128::from(index % PROJECT_COUNT))
}

/// Projects 0 and 1 both claim the key `TASK` (07 M1); project 2 is `WORK`.
fn project_key(index: u8) -> &'static str {
    ["TASK", "TASK", "WORK"][usize::from(index % PROJECT_COUNT)]
}

/// The project of an issue never changes: issues 0 and 1 share project 0 (so their sequence
/// numbers can collide), issue 2 is in project 1 and issue 3 in project 2.
fn issue_project(index: u8) -> EntityUid {
    project([0, 0, 1, 2][usize::from(index % ISSUE_COUNT)])
}

fn sprint_project(index: u8) -> EntityUid {
    project(index % SPRINT_COUNT)
}

const STATUSES: [&str; 4] = ["Open", "Doing", "Done", "Review"];
const ISSUE_TYPES: [&str; 3] = ["Task", "Bug", "Chore"];
const PRIORITIES: [&str; 3] = ["必ずやる", "できればやる", "Later"];

/// The status and type lists of a `project.set`: some lists drop or rename (`Review` for `Doing`,
/// `Chore` for `Bug`) names that issues may be using (07 §3.2).
fn project_lists(value: u16) -> (serde_json::Value, serde_json::Value, serde_json::Value) {
    let status = |name: &str, category: &str| json!({"name": name, "category": category});
    let statuses = match value % 4 {
        0 => json!([status("Open", "new"), status("Doing", "indeterminate"), status("Done", "done")]),
        1 => json!([status("Open", "new"), status("Done", "done")]),
        2 => json!([status("Open", "new"), status("Review", "indeterminate"), status("Done", "done")]),
        _ => json!([status("Done", "done"), status("Open", "new"), status("Doing", "new")]),
    };
    let kind = |name: &str, hierarchy: i64| json!({"name": name, "hierarchy": hierarchy});
    let issue_types = match (value / 4) % 3 {
        0 => json!([kind("Task", 0), kind("Bug", 0)]),
        1 => json!([kind("Task", 0), kind("Chore", 0)]),
        _ => json!([kind("Bug", 1), kind("Task", 0), kind("Chore", -1)]),
    };
    let priorities = match (value / 12) % 3 {
        0 => json!([{"name": PRIORITIES[0]}, {"name": PRIORITIES[1]}]),
        1 => json!([{"name": PRIORITIES[0]}, {"name": PRIORITIES[2]}]),
        _ => json!([{"name": PRIORITIES[2]}, {"name": PRIORITIES[1]}]),
    };
    (statuses, issue_types, priorities)
}

fn label(index: u8) -> String {
    ["bug", "urgent"][usize::from(index % LABEL_COUNT)].to_owned()
}

fn date(index: u8) -> String {
    ["2026-12-09", "2026-12-10"][usize::from(index % DATE_COUNT)].to_owned()
}

#[derive(Clone, Debug)]
enum ActionSpec {
    IssueCreate { issue: u8, seq: u8, value: u16 },
    IssueSet { issue: u8, field: u8, value: u16 },
    IssueRekey { issue: u8, seq: u8 },
    LabelAdd { issue: u8, label: u8 },
    LabelRemove { issue: u8, label: u8 },
    CommentAdd { comment: u8, issue: u8, value: u16 },
    CommentEdit { comment: u8, value: u16 },
    CommentDelete { comment: u8 },
    LinkAdd { issue: u8, link_type: u8, link: u8 },
    LinkRemove { issue: u8, link_type: u8, link: u8 },
    SprintCreate { sprint: u8, seq: u8, value: u16 },
    SprintSet { sprint: u8, field: u8, value: u16 },
    SprintRekey { sprint: u8, seq: u8 },
    SprintDelete { sprint: u8 },
    SprintMemberAdd { sprint: u8, issue: u8 },
    SprintMemberRemove { sprint: u8, issue: u8, retract: bool },
    ViewPut { value: u16 },
    ViewDelete,
    RecurPut { value: u16, parent: u8 },
    RecurDelete,
    RecurOccur { issue: u8, date: u8 },
    ProjectSet { project: u8, value: u16 },
}

#[derive(Clone, Debug)]
enum Step {
    /// `join`: put the operation into the previous operation's group when that one was written by
    /// the same replica (a command with several operations).
    Local {
        replica: u8,
        action: ActionSpec,
        join: bool,
    },
    Sync {
        from: u8,
        to: u8,
        subset_seed: u64,
    },
}

fn action_strategy() -> BoxedStrategy<ActionSpec> {
    prop_oneof![
        (any::<u8>(), 1_u8..=3, any::<u16>()).prop_map(|(issue, seq, value)| ActionSpec::IssueCreate { issue, seq, value }),
        (any::<u8>(), any::<u8>(), any::<u16>()).prop_map(|(issue, field, value)| ActionSpec::IssueSet { issue, field, value }),
        (any::<u8>(), 1_u8..=3).prop_map(|(issue, seq)| ActionSpec::IssueRekey { issue, seq }),
        (any::<u8>(), any::<u8>()).prop_map(|(issue, label)| ActionSpec::LabelAdd { issue, label }),
        (any::<u8>(), any::<u8>()).prop_map(|(issue, label)| ActionSpec::LabelRemove { issue, label }),
        (any::<u8>(), any::<u8>(), any::<u16>()).prop_map(|(comment, issue, value)| { ActionSpec::CommentAdd { comment, issue, value } }),
        (any::<u8>(), any::<u16>()).prop_map(|(comment, value)| ActionSpec::CommentEdit { comment, value }),
        any::<u8>().prop_map(|comment| ActionSpec::CommentDelete { comment }),
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(issue, link_type, link)| ActionSpec::LinkAdd { issue, link_type, link }),
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(issue, link_type, link)| ActionSpec::LinkRemove { issue, link_type, link }),
        (any::<u8>(), 1_u8..=3, any::<u16>()).prop_map(|(sprint, seq, value)| ActionSpec::SprintCreate { sprint, seq, value }),
        (any::<u8>(), any::<u8>(), any::<u16>()).prop_map(|(sprint, field, value)| ActionSpec::SprintSet { sprint, field, value }),
        (any::<u8>(), 1_u8..=3).prop_map(|(sprint, seq)| ActionSpec::SprintRekey { sprint, seq }),
        any::<u8>().prop_map(|sprint| ActionSpec::SprintDelete { sprint }),
        (any::<u8>(), any::<u8>()).prop_map(|(sprint, issue)| ActionSpec::SprintMemberAdd { sprint, issue }),
        (any::<u8>(), any::<u8>(), any::<bool>()).prop_map(|(sprint, issue, retract)| ActionSpec::SprintMemberRemove { sprint, issue, retract }),
        any::<u16>().prop_map(|value| ActionSpec::ViewPut { value }),
        Just(ActionSpec::ViewDelete),
        (any::<u16>(), any::<u8>()).prop_map(|(value, parent)| ActionSpec::RecurPut { value, parent }),
        Just(ActionSpec::RecurDelete),
        (any::<u8>(), any::<u8>()).prop_map(|(issue, date)| ActionSpec::RecurOccur { issue, date }),
        (any::<u8>(), any::<u16>()).prop_map(|(project, value)| ActionSpec::ProjectSet { project, value }),
    ]
    .boxed()
}

fn step_strategy() -> BoxedStrategy<Step> {
    prop_oneof![
        7 => (any::<u8>(), action_strategy(), prop::bool::weighted(0.3)).prop_map(|(replica, action, join)| Step::Local {
            replica,
            action,
            join,
        }),
        3 => (any::<u8>(), any::<u8>(), any::<u64>()).prop_map(|(from, to, subset_seed)| Step::Sync {
            from,
            to,
            subset_seed,
        }),
    ]
    .boxed()
}

fn coverage_steps() -> Vec<Step> {
    use ActionSpec::*;

    let local = |replica, action| Step::Local {
        replica,
        action,
        join: false,
    };
    let joined = |replica, action| Step::Local { replica, action, join: true };
    let sync_all = |from, to| Step::Sync {
        from,
        to,
        subset_seed: u64::MAX,
    };

    vec![
        // Project 0 arrives last (its issues wait for it); 1 and 2 exist from the start, and 1
        // collides with 0 on the key.
        local(1, ProjectSet { project: 1, value: 0 }),
        local(2, ProjectSet { project: 2, value: 5 }),
        sync_all(1, 0),
        sync_all(2, 0),
        sync_all(1, 2),
        sync_all(2, 1),
        local(0, IssueCreate { issue: 0, seq: 1, value: 1 }),
        local(1, IssueCreate { issue: 1, seq: 1, value: 2 }),
        local(2, IssueCreate { issue: 2, seq: 2, value: 3 }),
        sync_all(0, 1),
        sync_all(1, 2),
        sync_all(2, 0),
        local(
            1,
            IssueSet {
                issue: 0,
                field: 0,
                value: 4,
            },
        ),
        joined(
            1,
            IssueSet {
                issue: 0,
                field: 2,
                value: 4,
            },
        ),
        local(0, IssueCreate { issue: 3, seq: 1, value: 15 }),
        local(
            0,
            IssueSet {
                issue: 3,
                field: 8,
                value: 16,
            },
        ),
        local(2, IssueRekey { issue: 2, seq: 1 }),
        local(0, LabelAdd { issue: 0, label: 0 }),
        sync_all(0, 1),
        local(1, LabelRemove { issue: 0, label: 0 }),
        local(
            0,
            CommentAdd {
                comment: 0,
                issue: 0,
                value: 5,
            },
        ),
        local(
            0,
            CommentAdd {
                comment: 1,
                issue: 1,
                value: 6,
            },
        ),
        local(
            2,
            CommentAdd {
                comment: 2,
                issue: 2,
                value: 7,
            },
        ),
        sync_all(0, 1),
        local(1, CommentEdit { comment: 0, value: 8 }),
        local(1, CommentDelete { comment: 1 }),
        local(
            0,
            LinkAdd {
                issue: 0,
                link_type: 0,
                link: 0,
            },
        ),
        local(
            0,
            LinkAdd {
                issue: 0,
                link_type: 1,
                link: 0,
            },
        ),
        sync_all(0, 1),
        local(
            1,
            LinkRemove {
                issue: 0,
                link_type: 1,
                link: 0,
            },
        ),
        local(0, SprintCreate { sprint: 0, seq: 1, value: 9 }),
        local(
            1,
            SprintCreate {
                sprint: 1,
                seq: 2,
                value: 10,
            },
        ),
        sync_all(0, 1),
        local(
            1,
            SprintSet {
                sprint: 0,
                field: 0,
                value: 11,
            },
        ),
        joined(
            1,
            SprintSet {
                sprint: 0,
                field: 1,
                value: 11,
            },
        ),
        // Sprint 0 takes sprint 1's number: a conflict of sprint numbers.
        local(0, SprintRekey { sprint: 0, seq: 2 }),
        sync_all(0, 2),
        sync_all(1, 2),
        local(2, SprintDelete { sprint: 1 }),
        local(0, SprintMemberAdd { sprint: 0, issue: 0 }),
        sync_all(0, 1),
        local(
            1,
            SprintMemberRemove {
                sprint: 0,
                issue: 0,
                retract: true,
            },
        ),
        local(0, ViewPut { value: 12 }),
        sync_all(0, 1),
        local(1, ViewDelete),
        local(0, RecurPut { value: 13, parent: 0 }),
        sync_all(0, 2),
        local(2, RecurDelete),
        local(0, RecurOccur { issue: 0, date: 0 }),
        local(1, RecurOccur { issue: 1, date: 0 }),
        local(2, RecurOccur { issue: 2, date: 1 }),
        local(0, ProjectSet { project: 0, value: 14 }),
        local(1, ProjectSet { project: 1, value: 6 }),
    ]
}

#[derive(Debug)]
struct TestReplica {
    id: ReplicaId,
    clock: HlcClock,
    state: State,
    known_ops: BTreeSet<OpId>,
    local_ticks: u64,
}

impl TestReplica {
    fn new(index: usize) -> Self {
        let id = ReplicaId::from_u128(index as u128 + 1);
        Self {
            id,
            clock: HlcClock::new(id),
            state: State::default(),
            known_ops: BTreeSet::new(),
            local_ticks: 0,
        }
    }

    fn tick(&mut self, op_number: u128) -> (Hlc, bool) {
        let base = 1_700_000_000_000 + u64::try_from(self.id.as_ulid().0).unwrap() * 10_000;
        let forward = base + self.local_ticks * 37;
        let now = if op_number.is_multiple_of(5) {
            forward.saturating_sub(5_000)
        } else {
            forward
        };
        self.local_ticks += 1;
        let rolled_back = self.clock.last().is_some_and(|last| now < last.wall_ms);
        (self.clock.tick(now), rolled_back)
    }
}

#[derive(Default)]
struct RunStats {
    sync_deliveries: usize,
    rolled_back_ticks: usize,
}

fn observed_comment(state: &State, preferred: u8) -> Option<EntityUid> {
    (0..COMMENT_COUNT)
        .map(|offset| comment(preferred.wrapping_add(offset)))
        .find(|uid| state.comment(*uid).is_some_and(|value| value.exists && !value.deleted))
}

fn observed_sprint(state: &State, preferred: u8) -> Option<EntityUid> {
    (0..SPRINT_COUNT)
        .map(|offset| sprint(preferred.wrapping_add(offset)))
        .find(|uid| state.sprint(*uid).is_some_and(|value| value.exists && !value.deleted))
}

fn observed_label(state: &State, preferred_issue: u8, preferred_label: u8) -> Option<(EntityUid, String, BTreeSet<OpId>)> {
    (0..ISSUE_COUNT).find_map(|issue_offset| {
        let issue = issue(preferred_issue.wrapping_add(issue_offset));
        (0..LABEL_COUNT).find_map(|label_offset| {
            let label = label(preferred_label.wrapping_add(label_offset));
            let tags = state.label_tags(issue, &label);
            (!tags.is_empty()).then_some((issue, label, tags))
        })
    })
}

fn observed_link(
    state: &State,
    preferred_issue: u8,
    preferred_type: u8,
    preferred_link: u8,
) -> Option<(EntityUid, String, EntityUid, BTreeSet<OpId>)> {
    (0..ISSUE_COUNT).find_map(|issue_offset| {
        let issue = issue(preferred_issue.wrapping_add(issue_offset));
        (0..LINK_TYPE_COUNT).find_map(|type_offset| {
            let link_type = link_type(preferred_type.wrapping_add(type_offset));
            (0..LINK_COUNT).find_map(|link_offset| {
                let link = link(preferred_link.wrapping_add(link_offset));
                let tags = state.link_tags(issue, &link_type, link);
                (!tags.is_empty()).then_some((issue, link_type.clone(), link, tags))
            })
        })
    })
}

fn observed_member(state: &State, preferred_sprint: u8, preferred_issue: u8) -> Option<(EntityUid, EntityUid, BTreeSet<OpId>)> {
    (0..SPRINT_COUNT).find_map(|sprint_offset| {
        let sprint = sprint(preferred_sprint.wrapping_add(sprint_offset));
        (0..ISSUE_COUNT).find_map(|issue_offset| {
            let issue = issue(preferred_issue.wrapping_add(issue_offset));
            let tags = state.sprint_member_tags(sprint, issue);
            (!tags.is_empty()).then_some((sprint, issue, tags))
        })
    })
}

fn build_operation(state: &State, spec: &ActionSpec) -> (EntityUid, Operation) {
    match *spec {
        ActionSpec::IssueCreate { issue: index, seq, value } => (
            issue(index),
            Operation::IssueCreate {
                project: issue_project(index).to_string(),
                seq: u64::from(seq),
                fields: BTreeMap::from([
                    ("issue_type".to_owned(), json!(ISSUE_TYPES[usize::from(value % 2)])),
                    ("status".to_owned(), json!(STATUSES[usize::from(value % 2)])),
                    ("summary".to_owned(), json!(format!("issue-{value}"))),
                ]),
            },
        ),
        ActionSpec::IssueSet { issue: index, field, value } => (
            issue(index),
            Operation::IssueSet {
                fields: BTreeMap::from([issue_field(state, index, field, value)]),
            },
        ),
        ActionSpec::IssueRekey { issue: index, seq } => (issue(index), Operation::IssueRekey { seq: u64::from(seq) }),
        ActionSpec::LabelAdd {
            issue: index,
            label: label_index,
        } => (issue(index), Operation::LabelAdd { label: label(label_index) }),
        ActionSpec::LabelRemove {
            issue: issue_index,
            label: label_index,
        } => {
            if let Some((target, label, tags)) = observed_label(state, issue_index, label_index) {
                (target, Operation::LabelRemove { label, tags })
            } else {
                (issue(issue_index), Operation::LabelAdd { label: label(label_index) })
            }
        }
        ActionSpec::CommentAdd {
            comment: index,
            issue: issue_index,
            value,
        } => (
            comment(index),
            Operation::CommentAdd {
                issue: issue(issue_index),
                body: format!("comment-{value}"),
                source: comment_source(value),
                external_id: external_id(comment(index), value),
            },
        ),
        ActionSpec::CommentEdit { comment: index, value } => {
            if let Some(target) = observed_comment(state, index) {
                (
                    target,
                    Operation::CommentEdit {
                        body: format!("edit-{value}"),
                    },
                )
            } else {
                (
                    comment(index),
                    Operation::CommentAdd {
                        issue: issue(index),
                        body: format!("comment-{value}"),
                        source: None,
                        external_id: None,
                    },
                )
            }
        }
        ActionSpec::CommentDelete { comment: index } => {
            if let Some(target) = observed_comment(state, index) {
                (target, Operation::CommentDelete)
            } else {
                (
                    comment(index),
                    Operation::CommentAdd {
                        issue: issue(index),
                        body: "comment-before-delete".to_owned(),
                        source: None,
                        external_id: None,
                    },
                )
            }
        }
        ActionSpec::LinkAdd {
            issue: issue_index,
            link_type: type_index,
            link: link_index,
        } => (
            issue(issue_index),
            Operation::LinkAdd {
                link_type: link_type(type_index),
                link: link(link_index),
                external_id: link_external_id(issue(issue_index), &link_type(type_index), link(link_index), type_index),
            },
        ),
        ActionSpec::LinkRemove {
            issue: issue_index,
            link_type: type_index,
            link: link_index,
        } => {
            if let Some((target, link_type, link, tags)) = observed_link(state, issue_index, type_index, link_index) {
                (target, Operation::LinkRemove { link_type, link, tags })
            } else {
                (
                    issue(issue_index),
                    Operation::LinkAdd {
                        link_type: link_type(type_index),
                        link: link(link_index),
                        external_id: None,
                    },
                )
            }
        }
        ActionSpec::SprintCreate { sprint: index, seq, value } => (
            sprint(index),
            Operation::SprintCreate {
                project: sprint_project(index).to_string(),
                seq: u64::from(seq),
                fields: BTreeMap::from([("name".to_owned(), json!(format!("sprint-{value}")))]),
                external_id: external_id(sprint(index), value),
            },
        ),
        ActionSpec::SprintSet { sprint: index, field, value } => {
            if let Some(target) = observed_sprint(state, index) {
                (
                    target,
                    Operation::SprintSet {
                        fields: BTreeMap::from([sprint_field(field, value)]),
                    },
                )
            } else {
                (
                    sprint(index),
                    Operation::SprintCreate {
                        project: sprint_project(index).to_string(),
                        seq: u64::from(index % 3 + 1),
                        fields: BTreeMap::new(),
                        external_id: None,
                    },
                )
            }
        }
        ActionSpec::SprintRekey { sprint: index, seq } => (
            observed_sprint(state, index).unwrap_or_else(|| sprint(index)),
            Operation::SprintRekey { seq: u64::from(seq) },
        ),
        ActionSpec::SprintDelete { sprint: index } => {
            if let Some(target) = observed_sprint(state, index) {
                (target, Operation::SprintDelete)
            } else {
                (
                    sprint(index),
                    Operation::SprintCreate {
                        project: sprint_project(index).to_string(),
                        seq: u64::from(index % 3 + 1),
                        fields: BTreeMap::new(),
                        external_id: None,
                    },
                )
            }
        }
        ActionSpec::SprintMemberAdd {
            sprint: sprint_index,
            issue: issue_index,
        } => (sprint(sprint_index), Operation::SprintMemberAdd { issue: issue(issue_index) }),
        ActionSpec::SprintMemberRemove {
            sprint: sprint_index,
            issue: issue_index,
            retract,
        } => {
            if let Some((target, issue, tags)) = observed_member(state, sprint_index, issue_index) {
                (target, Operation::SprintMemberRemove { issue, tags, retract })
            } else {
                (sprint(sprint_index), Operation::SprintMemberAdd { issue: issue(issue_index) })
            }
        }
        ActionSpec::ViewPut { value } => (
            view(),
            Operation::ViewPut {
                definition: json!({
                    "project": project(u8::try_from(value % 3).unwrap()).to_string(),
                    "name": format!("view-{}", value % 2),
                    "definition": {"version": 1, "query": format!("status = {}", STATUSES[usize::from(value % 3)])},
                }),
            },
        ),
        ActionSpec::ViewDelete => (view(), Operation::ViewDelete),
        ActionSpec::RecurPut { value, parent } => (
            recurrence(),
            Operation::RecurPut {
                definition: recur_definition(value, parent),
            },
        ),
        ActionSpec::RecurDelete => (recurrence(), Operation::RecurDelete),
        ActionSpec::RecurOccur {
            issue: issue_index,
            date: date_index,
        } => (
            recurrence(),
            Operation::RecurOccur {
                date: date(date_index),
                issue: issue(issue_index),
                seq: None,
            },
        ),
        ActionSpec::ProjectSet { project: index, value } => {
            let (statuses, issue_types, priorities) = project_lists(value);
            (
                project(index),
                Operation::ProjectSet {
                    fields: BTreeMap::from([
                        ("key".to_owned(), json!(project_key(index))),
                        ("name".to_owned(), json!(format!("Project-{value}"))),
                        ("statuses".to_owned(), statuses),
                        ("priorities".to_owned(), priorities),
                        ("issue_types".to_owned(), issue_types),
                    ]),
                },
            )
        }
    }
}

/// One issue field with a valid value: every column of an issue is changed by some operation.
fn issue_field(state: &State, index: u8, field: u8, value: u16) -> (String, serde_json::Value) {
    let day = |offset: u16| json!(format!("2026-12-{:02}", 1 + offset % 28));
    let at = |offset: u16| json!(format!("2026-12-{:02}T00:00:00.000Z", 1 + offset % 28));
    let (name, value) = match field % 11 {
        0 => ("summary", json!(format!("changed-{value}"))),
        1 => ("description", json!(format!("text-{value}"))),
        2 => ("status", json!(STATUSES[usize::from(value % 4)])),
        3 => (
            "priority",
            if value.is_multiple_of(3) {
                json!(null)
            } else {
                json!(PRIORITIES[usize::from(value % 3)])
            },
        ),
        4 => ("start_date", if value.is_multiple_of(3) { json!(null) } else { day(value) }),
        5 => ("due_date", if value.is_multiple_of(3) { json!(null) } else { day(value) }),
        6 => ("story_points", if value.is_multiple_of(3) { json!(null) } else { json!(value % 8) }),
        7 => ("issue_type", json!(ISSUE_TYPES[usize::from(value % 3)])),
        8 => {
            // Only issues this replica has seen can be a parent.
            let parent = (1..ISSUE_COUNT)
                .map(|offset| issue(index.wrapping_add(offset).wrapping_add(u8::try_from(value % 4).unwrap())))
                .find(|uid| *uid != issue(index) && state.display_key(*uid).is_some());
            ("parent", parent.map_or(json!(null), |uid| json!(uid.to_string())))
        }
        9 => ("archived_at", if value.is_multiple_of(2) { json!(null) } else { at(value) }),
        _ => ("resolved_at", if value.is_multiple_of(2) { json!(null) } else { at(value) }),
    };
    (name.to_owned(), value)
}

/// One sprint field with a valid value.
fn sprint_field(field: u8, value: u16) -> (String, serde_json::Value) {
    let day = |offset: u16| json!(format!("2026-12-{:02}", 1 + offset % 28));
    let (name, value) = match field % 6 {
        0 => ("name", json!(format!("renamed-{value}"))),
        1 => ("state", json!(["future", "active", "closed"][usize::from(value % 3)])),
        2 => ("start_date", if value.is_multiple_of(3) { json!(null) } else { day(value) }),
        3 => ("end_date", if value.is_multiple_of(3) { json!(null) } else { day(value) }),
        4 => ("goal", json!(format!("goal-{value}"))),
        _ => (
            "completed_at",
            if value.is_multiple_of(2) {
                json!(null)
            } else {
                json!(format!("2026-12-{:02}T00:00:00.000Z", 1 + value % 28))
            },
        ),
    };
    (name.to_owned(), value)
}

/// A complete recurrence rule; some have a parent issue (which may not have arrived yet).
fn recur_definition(value: u16, parent: u8) -> serde_json::Value {
    json!({
        "project": project(u8::try_from(value % 3).unwrap()).to_string(),
        "name": format!("rule-{}", value % 2),
        "summary_template": "R {n}",
        "issue_type": ISSUE_TYPES[usize::from(value % 3)],
        "parent": (parent.is_multiple_of(2)).then(|| issue(parent / 2).to_string()),
        "priority": (!value.is_multiple_of(3)).then(|| PRIORITIES[usize::from(value % 3)]),
        "labels": [],
        "description_template": "",
        "story_points": null,
        "frequency": "daily",
        "interval": 1 + value % 3,
        "weekday": null,
        "month_day": null,
        "duration_days": 1,
        "first_date": "2026-12-01",
        "until_date": null,
        "horizon_days": 14,
        "paused": value.is_multiple_of(5),
    })
}

/// The writer's wall clock, skewed per replica, as `$at` on the operations that carry it.
fn stamp_at(operation: &mut Op, replica_index: usize) {
    let fields = match &mut operation.action {
        Operation::IssueCreate { fields, .. }
        | Operation::IssueSet { fields }
        | Operation::SprintCreate { fields, .. }
        | Operation::SprintSet { fields } => fields,
        _ => return,
    };
    let skew = [0_i64, 90_000, -45_000, 3_600_000, -600_000][replica_index % 5];
    let wall = i64::try_from(operation.hlc.wall_ms).unwrap() + skew;
    let at = chrono::DateTime::<chrono::Utc>::from_timestamp_millis(wall)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    fields.insert("$at".to_owned(), json!(at));
}

fn mix(mut value: u64) -> u64 {
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

pub(super) fn scramble<T>(values: &mut [T], mut seed: u64) {
    for index in (1..values.len()).rev() {
        seed = mix(seed.wrapping_add(index as u64));
        values.swap(index, seed as usize % (index + 1));
    }
}

pub(super) fn sqlite_operation_strategy() -> BoxedStrategy<(Vec<Op>, u64)> {
    (3_usize..=5, prop::collection::vec(step_strategy(), 32..56), any::<u64>())
        .prop_map(|(replica_count, generated_steps, seed)| {
            let mut replicas: Vec<_> = (0..replica_count).map(TestReplica::new).collect();
            let mut operations = BTreeMap::new();
            let mut next_id = 1_u128;
            let mut stats = RunStats::default();
            let mut steps = coverage_steps();
            steps.extend(generated_steps);
            for step in &steps {
                execute_step(&mut replicas, &mut operations, &mut next_id, step, &mut stats);
            }
            (operations.into_values().collect(), seed)
        })
        .boxed()
}

fn deliver_subset(replicas: &mut [TestReplica], operations: &BTreeMap<OpId, Op>, from: usize, to: usize, subset_seed: u64) -> usize {
    let mut delivery: Vec<_> = operations
        .values()
        .filter(|operation| replicas[from].known_ops.contains(&operation.id))
        .filter(|operation| subset_seed == u64::MAX || !mix(subset_seed ^ operation.id.as_ulid().0 as u64).is_multiple_of(4))
        .cloned()
        .collect();
    scramble(&mut delivery, subset_seed);
    for operation in &delivery {
        replicas[to].clock.observe(operation.hlc);
        apply(&mut replicas[to].state, operation);
        replicas[to].known_ops.insert(operation.id);
    }
    delivery.len()
}

fn execute_step(replicas: &mut [TestReplica], operations: &mut BTreeMap<OpId, Op>, next_id: &mut u128, step: &Step, stats: &mut RunStats) {
    match step {
        Step::Local { replica, action, join } => {
            let index = usize::from(*replica) % replicas.len();
            let (target, action) = build_operation(&replicas[index].state, action);
            let id = OpId::from_u128(*next_id);
            let (hlc, rolled_back) = replicas[index].tick(*next_id);
            stats.rolled_back_ticks += usize::from(rolled_back);
            let previous = operations
                .values()
                .next_back()
                .filter(|previous: &&Op| *join && previous.replica == replicas[index].id);
            let group = previous.map_or(OpId::from_u128(10_000 + *next_id), |previous| previous.group);
            // Every group starts with a command header, as the writer's do; joining a group
            // counts the operation in its header.
            let cmd = if previous.is_some() {
                if let Some(header) = operations
                    .values_mut()
                    .find(|first| first.group == group)
                    .and_then(|first| first.cmd.as_mut())
                {
                    header.n += 1;
                }
                None
            } else {
                Some(CommandHeader {
                    kind: "proptest".to_owned(),
                    summary: format!("command {next_id}"),
                    n: 1,
                    undoes: None,
                })
            };
            let mut operation = Op {
                id,
                hlc,
                action,
                target,
                group,
                actor: "proptest".to_owned(),
                replica: replicas[index].id,
                cmd,
            };
            stamp_at(&mut operation, index);
            *next_id += 1;
            apply(&mut replicas[index].state, &operation);
            replicas[index].known_ops.insert(operation.id);
            operations.insert(operation.id, operation);
        }
        Step::Sync { from, to, subset_seed } => {
            let from = usize::from(*from) % replicas.len();
            let mut to = usize::from(*to) % replicas.len();
            if from == to {
                to = (to + 1) % replicas.len();
            }
            stats.sync_deliveries += deliver_subset(replicas, operations, from, to, *subset_seed);
        }
    }
}

fn operation_kind(operation: &Operation) -> &'static str {
    match operation {
        Operation::IssueCreate { .. } => "issue.create",
        Operation::IssueSet { .. } => "issue.set",
        Operation::IssueRekey { .. } => "issue.rekey",
        Operation::LabelAdd { .. } => "label.add",
        Operation::LabelRemove { .. } => "label.remove",
        Operation::CommentAdd { .. } => "comment.add",
        Operation::CommentEdit { .. } => "comment.edit",
        Operation::CommentDelete => "comment.delete",
        Operation::LinkAdd { .. } => "link.add",
        Operation::LinkRemove { .. } => "link.remove",
        Operation::SprintCreate { .. } => "sprint.create",
        Operation::SprintSet { .. } => "sprint.set",
        Operation::SprintRekey { .. } => "sprint.rekey",
        Operation::SprintDelete => "sprint.delete",
        Operation::SprintMemberAdd { .. } => "sprint.member.add",
        Operation::SprintMemberRemove { .. } => "sprint.member.remove",
        Operation::ViewPut { .. } => "view.put",
        Operation::ViewDelete => "view.delete",
        Operation::RecurPut { .. } => "recur.put",
        Operation::RecurDelete => "recur.delete",
        Operation::RecurOccur { .. } => "recur.occur",
        Operation::ProjectSet { .. } => "project.set",
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        max_shrink_iters: 4_096,
        ..ProptestConfig::default()
    })]

    #[test]
    fn partial_sync_and_random_redelivery_converge(
        replica_count in 3_usize..=5,
        generated_steps in prop::collection::vec(step_strategy(), 72..120),
        final_seed in any::<u64>(),
    ) {
        let mut replicas: Vec<_> = (0..replica_count).map(TestReplica::new).collect();
        let mut operations = BTreeMap::new();
        let mut next_id = 1_u128;
        let mut stats = RunStats::default();
        let mut steps = coverage_steps();
        steps.extend(generated_steps);

        for step in &steps {
            execute_step(&mut replicas, &mut operations, &mut next_id, step, &mut stats);
        }

        let kinds: BTreeSet<_> = operations
            .values()
            .map(|operation| operation_kind(&operation.action))
            .collect();
        prop_assert_eq!(kinds.len(), OPERATION_KIND_COUNT);
        let link_types: BTreeSet<_> = operations
            .values()
            .filter_map(|operation| match &operation.action {
                Operation::LinkAdd { link_type, .. } | Operation::LinkRemove { link_type, .. } => {
                    Some(link_type.as_str())
                }
                _ => None,
            })
            .collect();
        prop_assert!(link_types.len() >= usize::from(LINK_TYPE_COUNT));
        prop_assert!(stats.sync_deliveries > 0);
        prop_assert!(stats.rolled_back_ticks > 0);
        let cross_replica_remove = operations.values().any(|operation| {
            let tags = match &operation.action {
                Operation::LabelRemove { tags, .. }
                | Operation::LinkRemove { tags, .. }
                | Operation::SprintMemberRemove { tags, .. } => tags,
                _ => return false,
            };
            tags.iter().any(|tag| {
                operations.get(tag).is_some_and(|add| add.replica != operation.replica)
            })
        });
        prop_assert!(cross_replica_remove);

        for (index, replica) in replicas.iter_mut().enumerate() {
            let seed = mix(final_seed.wrapping_add(index as u64 * 101));
            let mut delivery: Vec<_> = operations.values().cloned().collect();
            let mut duplicates: Vec<_> = operations
                .values()
                .filter(|operation| {
                    mix(seed ^ operation.id.as_ulid().0 as u64).is_multiple_of(5)
                })
                .cloned()
                .collect();
            if duplicates.is_empty() {
                let duplicate_index = seed as usize % operations.len();
                duplicates.push(operations.values().nth(duplicate_index).unwrap().clone());
            }
            delivery.extend(duplicates);
            scramble(&mut delivery, seed);
            for operation in delivery {
                replica.clock.observe(operation.hlc);
                apply(&mut replica.state, &operation);
                replica.known_ops.insert(operation.id);
            }
        }

        let mut ordered: Vec<_> = operations.values().collect();
        ordered.sort_by_key(|operation| (operation.hlc, operation.id));
        let mut reference = State::default();
        for operation in ordered {
            apply(&mut reference, operation);
        }

        let expected_json = canonical_json(&reference);
        let expected_conflicts = reference.seq_conflicts();
        let expected_keys: Vec<_> = (0..ISSUE_COUNT)
            .map(|index| (issue(index), reference.display_key(issue(index))))
            .collect();
        let expected_duplicates = reference.duplicate_occurrences();
        let expected_sprint_conflicts = reference.sprint_seq_conflicts();
        let expected_aliases = reference.rekey_aliases();
        for replica in &replicas {
            prop_assert_eq!(canonical_json(&replica.state), expected_json.as_str());
            prop_assert_eq!(replica.state.seq_conflicts(), expected_conflicts.clone());
            let keys: Vec<_> = (0..ISSUE_COUNT)
                .map(|index| (issue(index), replica.state.display_key(issue(index))))
                .collect();
            prop_assert_eq!(keys, expected_keys.clone());
            prop_assert_eq!(replica.state.duplicate_occurrences(), expected_duplicates.clone());
            prop_assert_eq!(replica.state.sprint_seq_conflicts(), expected_sprint_conflicts.clone());
            prop_assert_eq!(replica.state.rekey_aliases(), expected_aliases.clone());
        }
    }
}

#[test]
fn applying_the_same_operation_twice_is_idempotent() {
    let replica = ReplicaId::from_u128(1);
    let mut clock = HlcClock::new(replica);
    let operation = Op {
        id: OpId::from_u128(1),
        hlc: clock.tick(1_000),
        action: Operation::LabelAdd { label: "bug".to_owned() },
        target: issue(0),
        group: OpId::from_u128(10_001),
        actor: "test".to_owned(),
        replica,
        cmd: None,
    };
    let mut once = State::default();
    let mut twice = State::default();

    apply(&mut once, &operation);
    apply(&mut twice, &operation);
    apply(&mut twice, &operation);

    assert_eq!(canonical_json(&once), canonical_json(&twice));
    assert_eq!(twice.label_tags(issue(0), "bug"), BTreeSet::from([operation.id]));
}
