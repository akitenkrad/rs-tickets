use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use rs_tickets::sync::{EntityUid, Hlc, HlcClock, Op, OpId, Operation, ReplicaId, State, apply, canonical_json};
use serde_json::json;

const ISSUE_COUNT: u8 = 3;
const COMMENT_COUNT: u8 = 3;
const LINK_COUNT: u8 = 2;
const LINK_TYPE_COUNT: u8 = 2;
const SPRINT_COUNT: u8 = 2;
const LABEL_COUNT: u8 = 2;
const DATE_COUNT: u8 = 2;
const OPERATION_KIND_COUNT: usize = 21;

fn issue(index: u8) -> EntityUid {
    EntityUid::from_u128(100 + u128::from(index % ISSUE_COUNT))
}

fn comment(index: u8) -> EntityUid {
    EntityUid::from_u128(200 + u128::from(index % COMMENT_COUNT))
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

fn project() -> EntityUid {
    EntityUid::from_u128(700)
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
    IssueSet { issue: u8, value: u16 },
    IssueRekey { issue: u8, seq: u8 },
    LabelAdd { issue: u8, label: u8 },
    LabelRemove { issue: u8, label: u8 },
    CommentAdd { comment: u8, issue: u8, value: u16 },
    CommentEdit { comment: u8, value: u16 },
    CommentDelete { comment: u8 },
    LinkAdd { issue: u8, link_type: u8, link: u8 },
    LinkRemove { issue: u8, link_type: u8, link: u8 },
    SprintCreate { sprint: u8, seq: u8, value: u16 },
    SprintSet { sprint: u8, value: u16 },
    SprintDelete { sprint: u8 },
    SprintMemberAdd { sprint: u8, issue: u8 },
    SprintMemberRemove { sprint: u8, issue: u8, retract: bool },
    ViewPut { value: u16 },
    ViewDelete,
    RecurPut { value: u16 },
    RecurDelete,
    RecurOccur { issue: u8, date: u8 },
    ProjectSet { value: u16 },
}

#[derive(Clone, Debug)]
enum Step {
    Local { replica: u8, action: ActionSpec },
    Sync { from: u8, to: u8, subset_seed: u64 },
}

fn action_strategy() -> BoxedStrategy<ActionSpec> {
    prop_oneof![
        (any::<u8>(), 1_u8..=3, any::<u16>()).prop_map(|(issue, seq, value)| ActionSpec::IssueCreate { issue, seq, value }),
        (any::<u8>(), any::<u16>()).prop_map(|(issue, value)| ActionSpec::IssueSet { issue, value }),
        (any::<u8>(), 1_u8..=3).prop_map(|(issue, seq)| ActionSpec::IssueRekey { issue, seq }),
        (any::<u8>(), any::<u8>()).prop_map(|(issue, label)| ActionSpec::LabelAdd { issue, label }),
        (any::<u8>(), any::<u8>()).prop_map(|(issue, label)| ActionSpec::LabelRemove { issue, label }),
        (any::<u8>(), any::<u8>(), any::<u16>()).prop_map(|(comment, issue, value)| { ActionSpec::CommentAdd { comment, issue, value } }),
        (any::<u8>(), any::<u16>()).prop_map(|(comment, value)| ActionSpec::CommentEdit { comment, value }),
        any::<u8>().prop_map(|comment| ActionSpec::CommentDelete { comment }),
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(issue, link_type, link)| ActionSpec::LinkAdd { issue, link_type, link }),
        (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(issue, link_type, link)| ActionSpec::LinkRemove { issue, link_type, link }),
        (any::<u8>(), 1_u8..=3, any::<u16>()).prop_map(|(sprint, seq, value)| ActionSpec::SprintCreate { sprint, seq, value }),
        (any::<u8>(), any::<u16>()).prop_map(|(sprint, value)| ActionSpec::SprintSet { sprint, value }),
        any::<u8>().prop_map(|sprint| ActionSpec::SprintDelete { sprint }),
        (any::<u8>(), any::<u8>()).prop_map(|(sprint, issue)| ActionSpec::SprintMemberAdd { sprint, issue }),
        (any::<u8>(), any::<u8>(), any::<bool>()).prop_map(|(sprint, issue, retract)| ActionSpec::SprintMemberRemove { sprint, issue, retract }),
        any::<u16>().prop_map(|value| ActionSpec::ViewPut { value }),
        Just(ActionSpec::ViewDelete),
        any::<u16>().prop_map(|value| ActionSpec::RecurPut { value }),
        Just(ActionSpec::RecurDelete),
        (any::<u8>(), any::<u8>()).prop_map(|(issue, date)| ActionSpec::RecurOccur { issue, date }),
        any::<u16>().prop_map(|value| ActionSpec::ProjectSet { value }),
    ]
    .boxed()
}

fn step_strategy() -> BoxedStrategy<Step> {
    prop_oneof![
        7 => (any::<u8>(), action_strategy()).prop_map(|(replica, action)| Step::Local { replica, action }),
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

    let local = |replica, action| Step::Local { replica, action };
    let sync_all = |from, to| Step::Sync {
        from,
        to,
        subset_seed: u64::MAX,
    };

    vec![
        local(0, IssueCreate { issue: 0, seq: 1, value: 1 }),
        local(1, IssueCreate { issue: 1, seq: 1, value: 2 }),
        local(2, IssueCreate { issue: 2, seq: 2, value: 3 }),
        sync_all(0, 1),
        sync_all(1, 2),
        sync_all(2, 0),
        local(1, IssueSet { issue: 0, value: 4 }),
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
        local(1, SprintSet { sprint: 0, value: 11 }),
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
        local(0, RecurPut { value: 13 }),
        sync_all(0, 2),
        local(2, RecurDelete),
        local(0, RecurOccur { issue: 0, date: 0 }),
        local(1, RecurOccur { issue: 1, date: 0 }),
        local(2, RecurOccur { issue: 2, date: 1 }),
        local(0, ProjectSet { value: 14 }),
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
                project: project().to_string(),
                seq: u64::from(seq),
                fields: BTreeMap::from([
                    ("issue_type".to_owned(), json!("Task")),
                    ("status".to_owned(), json!("Open")),
                    ("summary".to_owned(), json!(format!("issue-{value}"))),
                ]),
            },
        ),
        ActionSpec::IssueSet { issue: index, value } => (
            issue(index),
            Operation::IssueSet {
                fields: BTreeMap::from([("summary".to_owned(), json!(format!("changed-{value}")))]),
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
                    },
                )
            }
        }
        ActionSpec::SprintCreate { sprint: index, seq, value } => (
            sprint(index),
            Operation::SprintCreate {
                project: project().to_string(),
                seq: u64::from(seq),
                fields: BTreeMap::from([("name".to_owned(), json!(format!("sprint-{value}")))]),
            },
        ),
        ActionSpec::SprintSet { sprint: index, value } => {
            if let Some(target) = observed_sprint(state, index) {
                (
                    target,
                    Operation::SprintSet {
                        fields: BTreeMap::from([("name".to_owned(), json!(format!("renamed-{value}")))]),
                    },
                )
            } else {
                (
                    sprint(index),
                    Operation::SprintCreate {
                        project: project().to_string(),
                        seq: u64::from(index % 3 + 1),
                        fields: BTreeMap::new(),
                    },
                )
            }
        }
        ActionSpec::SprintDelete { sprint: index } => {
            if let Some(target) = observed_sprint(state, index) {
                (target, Operation::SprintDelete)
            } else {
                (
                    sprint(index),
                    Operation::SprintCreate {
                        project: project().to_string(),
                        seq: u64::from(index % 3 + 1),
                        fields: BTreeMap::new(),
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
                definition: json!({"query": format!("status-{value}")}),
            },
        ),
        ActionSpec::ViewDelete => (view(), Operation::ViewDelete),
        ActionSpec::RecurPut { value } => (
            recurrence(),
            Operation::RecurPut {
                definition: json!({"interval": value}),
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
            },
        ),
        ActionSpec::ProjectSet { value } => (
            project(),
            Operation::ProjectSet {
                fields: BTreeMap::from([("key".to_owned(), json!("TASK")), ("name".to_owned(), json!(format!("Tasks-{value}")))]),
            },
        ),
    }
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
        Step::Local { replica, action } => {
            let index = usize::from(*replica) % replicas.len();
            let (target, action) = build_operation(&replicas[index].state, action);
            let id = OpId::from_u128(*next_id);
            let (hlc, rolled_back) = replicas[index].tick(*next_id);
            stats.rolled_back_ticks += usize::from(rolled_back);
            let operation = Op {
                id,
                hlc,
                action,
                target,
                group: OpId::from_u128(10_000 + *next_id),
                actor: "proptest".to_owned(),
                replica: replicas[index].id,
                cmd: None,
            };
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
        for replica in &replicas {
            prop_assert_eq!(canonical_json(&replica.state), expected_json.as_str());
            prop_assert_eq!(replica.state.seq_conflicts(), expected_conflicts.clone());
            let keys: Vec<_> = (0..ISSUE_COUNT)
                .map(|index| (issue(index), replica.state.display_key(issue(index))))
                .collect();
            prop_assert_eq!(keys, expected_keys.clone());
            prop_assert_eq!(replica.state.duplicate_occurrences(), expected_duplicates.clone());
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
