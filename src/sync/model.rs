use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use super::{EntityUid, Hlc, Op, OpId, Operation, ReplicaId};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct IssueState {
    pub exists: bool,
    pub project: Option<String>,
    pub seq: Option<u64>,
    pub fields: BTreeMap<String, Value>,
    pub updated_at: Option<u64>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct CommentState {
    pub exists: bool,
    pub issue: Option<EntityUid>,
    pub body: Option<String>,
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct SprintState {
    pub exists: bool,
    pub project: Option<String>,
    pub seq: Option<u64>,
    pub fields: BTreeMap<String, Value>,
    pub deleted: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DuplicateOccurrence {
    pub rule: EntityUid,
    pub date: String,
    pub winner: EntityUid,
    pub duplicate: EntityUid,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SeqConflict {
    pub project: String,
    pub seq: u64,
    pub winner: EntityUid,
    pub loser: EntityUid,
    pub created_by: ReplicaId,
}

#[derive(Clone, Debug)]
struct Definition {
    clock: Hlc,
    value: Option<Value>,
}

#[derive(Clone, Debug)]
struct OrSet<T> {
    additions: BTreeMap<T, BTreeSet<OpId>>,
    removals: BTreeSet<OpId>,
}

impl<T> Default for OrSet<T> {
    fn default() -> Self {
        Self {
            additions: BTreeMap::new(),
            removals: BTreeSet::new(),
        }
    }
}

impl<T: Ord + Clone> OrSet<T> {
    fn add(&mut self, value: T, tag: OpId) {
        self.additions.entry(value).or_default().insert(tag);
    }

    fn remove(&mut self, tags: &BTreeSet<OpId>) {
        self.removals.extend(tags);
    }

    fn tags(&self, value: &T) -> BTreeSet<OpId> {
        self.additions
            .get(value)
            .into_iter()
            .flatten()
            .filter(|tag| !self.removals.contains(tag))
            .copied()
            .collect()
    }

    fn values(&self) -> BTreeSet<T> {
        self.additions.keys().filter(|value| !self.tags(value).is_empty()).cloned().collect()
    }
}

#[derive(Clone, Debug, Default)]
pub struct State {
    issues: BTreeMap<EntityUid, IssueState>,
    issue_create_clocks: BTreeMap<EntityUid, Hlc>,
    issue_created_by: BTreeMap<EntityUid, ReplicaId>,
    issue_field_clocks: BTreeMap<(EntityUid, String), Hlc>,
    issue_seq_clocks: BTreeMap<EntityUid, Hlc>,
    labels: BTreeMap<EntityUid, OrSet<String>>,
    comments: BTreeMap<EntityUid, CommentState>,
    comment_add_clocks: BTreeMap<EntityUid, Hlc>,
    comment_body_clocks: BTreeMap<EntityUid, Hlc>,
    links: BTreeMap<EntityUid, OrSet<(String, EntityUid)>>,
    sprints: BTreeMap<EntityUid, SprintState>,
    sprint_create_clocks: BTreeMap<EntityUid, Hlc>,
    sprint_field_clocks: BTreeMap<(EntityUid, String), Hlc>,
    sprint_members: BTreeMap<EntityUid, OrSet<EntityUid>>,
    views: BTreeMap<EntityUid, Definition>,
    recurrences: BTreeMap<EntityUid, Definition>,
    occurrences: BTreeMap<(EntityUid, String), BTreeMap<EntityUid, Hlc>>,
    projects: BTreeMap<EntityUid, BTreeMap<String, Value>>,
    project_field_clocks: BTreeMap<(EntityUid, String), Hlc>,
}

impl State {
    pub fn issue(&self, uid: EntityUid) -> Option<&IssueState> {
        self.issues.get(&uid)
    }

    pub fn issue_exists(&self, uid: EntityUid) -> bool {
        self.issue(uid).is_some_and(|issue| issue.exists)
    }

    pub fn issue_field(&self, uid: EntityUid, field: &str) -> Option<&Value> {
        self.issue(uid)?.fields.get(field)
    }

    pub fn labels(&self, uid: EntityUid) -> BTreeSet<String> {
        self.labels.get(&uid).map_or_else(BTreeSet::new, OrSet::values)
    }

    pub fn label_tags(&self, uid: EntityUid, label: &str) -> BTreeSet<OpId> {
        self.labels.get(&uid).map_or_else(BTreeSet::new, |labels| labels.tags(&label.to_owned()))
    }

    pub fn links(&self, uid: EntityUid) -> BTreeSet<(String, EntityUid)> {
        self.links.get(&uid).map_or_else(BTreeSet::new, OrSet::values)
    }

    pub fn link_tags(&self, uid: EntityUid, link_type: &str, link: EntityUid) -> BTreeSet<OpId> {
        self.links
            .get(&uid)
            .map_or_else(BTreeSet::new, |links| links.tags(&(link_type.to_owned(), link)))
    }

    pub fn comment(&self, uid: EntityUid) -> Option<&CommentState> {
        self.comments.get(&uid)
    }

    pub fn sprint(&self, uid: EntityUid) -> Option<&SprintState> {
        self.sprints.get(&uid)
    }

    pub fn sprint_members(&self, uid: EntityUid) -> BTreeSet<EntityUid> {
        self.sprint_members.get(&uid).map_or_else(BTreeSet::new, OrSet::values)
    }

    pub fn sprint_member_tags(&self, uid: EntityUid, issue: EntityUid) -> BTreeSet<OpId> {
        self.sprint_members.get(&uid).map_or_else(BTreeSet::new, |members| members.tags(&issue))
    }

    pub fn view(&self, uid: EntityUid) -> Option<&Value> {
        self.views.get(&uid)?.value.as_ref()
    }

    pub fn recurrence(&self, uid: EntityUid) -> Option<&Value> {
        self.recurrences.get(&uid)?.value.as_ref()
    }

    pub fn project_field(&self, uid: EntityUid, field: &str) -> Option<&Value> {
        self.projects.get(&uid)?.get(field)
    }

    pub fn occurrence(&self, rule: EntityUid, date: &str) -> Option<EntityUid> {
        winner_for_occurrences(self.occurrences.get(&(rule, date.to_owned()))?).map(|entry| entry.0)
    }

    pub fn duplicate_occurrences(&self) -> Vec<DuplicateOccurrence> {
        let mut duplicates = Vec::new();
        for ((rule, date), candidates) in &self.occurrences {
            let Some((winner, _)) = winner_for_occurrences(candidates) else {
                continue;
            };
            let mut ordered: Vec<_> = candidates.iter().collect();
            ordered.sort_by_key(|(issue, clock)| (**clock, **issue));
            for (issue, _) in ordered {
                if *issue != winner {
                    duplicates.push(DuplicateOccurrence {
                        rule: *rule,
                        date: date.clone(),
                        winner,
                        duplicate: *issue,
                    });
                }
            }
        }
        duplicates
    }

    pub fn display_key(&self, uid: EntityUid) -> Option<String> {
        let issue = self.issues.get(&uid)?;
        if !issue.exists {
            return None;
        }
        let project = issue.project.as_ref()?;
        let project_key = project
            .parse::<EntityUid>()
            .ok()
            .and_then(|project_uid| self.project_field(project_uid, "key"))
            .and_then(Value::as_str)
            .unwrap_or(project);
        let seq = issue.seq?;
        let base = format!("{project_key}-{seq}");
        if self.seq_conflicts().iter().any(|conflict| conflict.loser == uid) {
            Some(format!("{base}~{}", uid.suffix4()))
        } else {
            Some(base)
        }
    }

    pub fn seq_conflicts(&self) -> Vec<SeqConflict> {
        let mut claims: BTreeMap<(String, u64), Vec<EntityUid>> = BTreeMap::new();
        for (uid, issue) in &self.issues {
            if !issue.exists {
                continue;
            }
            if let (Some(project), Some(seq)) = (&issue.project, issue.seq) {
                claims.entry((project.clone(), seq)).or_default().push(*uid);
            }
        }

        let mut conflicts = Vec::new();
        for ((project, seq), mut claimants) in claims {
            if claimants.len() < 2 {
                continue;
            }
            claimants.sort_by_key(|uid| (self.issue_seq_clocks[uid], *uid));
            let winner = claimants[0];
            for loser in claimants.into_iter().skip(1) {
                conflicts.push(SeqConflict {
                    project: project.clone(),
                    seq,
                    winner,
                    loser,
                    created_by: self.issue_created_by[&loser],
                });
            }
        }
        conflicts
    }

    pub fn losers_created_by(&self, replica: ReplicaId) -> Vec<EntityUid> {
        self.seq_conflicts()
            .into_iter()
            .filter(|conflict| conflict.created_by == replica)
            .map(|conflict| conflict.loser)
            .collect()
    }

    pub fn next_seq(&self, project: &str) -> u64 {
        self.issues
            .values()
            .filter(|issue| issue.exists && issue.project.as_deref() == Some(project))
            .filter_map(|issue| issue.seq)
            .max()
            .map_or(1, |seq| seq.checked_add(1).expect("issue sequence exhausted for project"))
    }
}

pub fn apply(state: &mut State, operation: &Op) {
    match &operation.action {
        Operation::IssueCreate { project, seq, fields } => apply_issue_create(state, operation, project, *seq, fields),
        Operation::IssueSet { fields } => {
            for (field, value) in fields {
                apply_issue_field(state, operation.target, field, value, operation.hlc);
            }
        }
        Operation::IssueRekey { seq } => {
            let issue = state.issues.entry(operation.target).or_default();
            if is_newer(&state.issue_seq_clocks, &operation.target, operation.hlc) {
                issue.seq = Some(*seq);
                touch_issue(issue, operation.hlc);
                state.issue_seq_clocks.insert(operation.target, operation.hlc);
            }
        }
        Operation::LabelAdd { label } => {
            state.labels.entry(operation.target).or_default().add(label.clone(), operation.id);
        }
        Operation::LabelRemove { tags, .. } => {
            state.labels.entry(operation.target).or_default().remove(tags);
        }
        Operation::CommentAdd { issue, body } => {
            apply_comment_add(state, operation, *issue, body);
        }
        Operation::CommentEdit { body } => {
            apply_comment_edit(state, operation.target, body, operation.hlc);
        }
        Operation::CommentDelete => {
            let comment = state.comments.entry(operation.target).or_default();
            comment.exists = false;
            comment.issue = None;
            comment.body = None;
            comment.deleted = true;
        }
        Operation::LinkAdd { link_type, link } => {
            state
                .links
                .entry(operation.target)
                .or_default()
                .add((link_type.clone(), *link), operation.id);
        }
        Operation::LinkRemove { tags, .. } => {
            state.links.entry(operation.target).or_default().remove(tags);
        }
        Operation::SprintCreate { project, seq, fields } => apply_sprint_create(state, operation, project, *seq, fields),
        Operation::SprintSet { fields } => {
            for (field, value) in fields {
                apply_sprint_field(state, operation.target, field, value, operation.hlc);
            }
        }
        Operation::SprintDelete => {
            let sprint = state.sprints.entry(operation.target).or_default();
            sprint.exists = false;
            sprint.project = None;
            sprint.seq = None;
            sprint.fields.clear();
            sprint.deleted = true;
        }
        Operation::SprintMemberAdd { issue } => {
            state.sprint_members.entry(operation.target).or_default().add(*issue, operation.id);
        }
        Operation::SprintMemberRemove { tags, .. } => {
            state.sprint_members.entry(operation.target).or_default().remove(tags);
        }
        Operation::ViewPut { definition } => {
            apply_definition(&mut state.views, operation.target, operation.hlc, Some(definition.clone()));
        }
        Operation::ViewDelete => {
            apply_definition(&mut state.views, operation.target, operation.hlc, None);
        }
        Operation::RecurPut { definition } => {
            apply_definition(&mut state.recurrences, operation.target, operation.hlc, Some(definition.clone()));
        }
        Operation::RecurDelete => {
            apply_definition(&mut state.recurrences, operation.target, operation.hlc, None);
        }
        Operation::RecurOccur { date, issue } => {
            let candidates = state.occurrences.entry((operation.target, date.clone())).or_default();
            let clock = candidates.entry(*issue).or_insert(operation.hlc);
            if operation.hlc < *clock {
                *clock = operation.hlc;
            }
        }
        Operation::ProjectSet { fields } => {
            for (field, value) in fields {
                let key = (operation.target, field.clone());
                if is_newer(&state.project_field_clocks, &key, operation.hlc) {
                    state.projects.entry(operation.target).or_default().insert(field.clone(), value.clone());
                    state.project_field_clocks.insert(key, operation.hlc);
                }
            }
        }
    }
}

fn apply_issue_create(state: &mut State, operation: &Op, project: &str, seq: u64, fields: &BTreeMap<String, Value>) {
    let replace_create = state
        .issue_create_clocks
        .get(&operation.target)
        .is_none_or(|clock| operation.hlc < *clock);
    if replace_create {
        let issue = state.issues.entry(operation.target).or_default();
        issue.exists = true;
        issue.project = Some(project.to_owned());
        touch_issue(issue, operation.hlc);
        state.issue_create_clocks.insert(operation.target, operation.hlc);
        state.issue_created_by.insert(operation.target, operation.replica);
    }
    if is_newer(&state.issue_seq_clocks, &operation.target, operation.hlc) {
        let issue = state.issues.entry(operation.target).or_default();
        issue.seq = Some(seq);
        touch_issue(issue, operation.hlc);
        state.issue_seq_clocks.insert(operation.target, operation.hlc);
    }
    for (field, value) in fields {
        apply_issue_field(state, operation.target, field, value, operation.hlc);
    }
}

fn apply_issue_field(state: &mut State, uid: EntityUid, field: &str, value: &Value, clock: Hlc) {
    let key = (uid, field.to_owned());
    if is_newer(&state.issue_field_clocks, &key, clock) {
        let issue = state.issues.entry(uid).or_default();
        issue.fields.insert(field.to_owned(), value.clone());
        touch_issue(issue, clock);
        state.issue_field_clocks.insert(key, clock);
    }
}

fn touch_issue(issue: &mut IssueState, clock: Hlc) {
    issue.updated_at = Some(issue.updated_at.map_or(clock.wall_ms, |current| current.max(clock.wall_ms)));
}

fn apply_comment_add(state: &mut State, operation: &Op, issue: EntityUid, body: &str) {
    let comment = state.comments.entry(operation.target).or_default();
    if comment.deleted {
        return;
    }
    let replace_add = state.comment_add_clocks.get(&operation.target).is_none_or(|clock| operation.hlc < *clock);
    if replace_add {
        comment.exists = true;
        comment.issue = Some(issue);
        state.comment_add_clocks.insert(operation.target, operation.hlc);
    }
    apply_comment_edit(state, operation.target, body, operation.hlc);
}

fn apply_comment_edit(state: &mut State, uid: EntityUid, body: &str, clock: Hlc) {
    let comment = state.comments.entry(uid).or_default();
    if comment.deleted {
        return;
    }
    if is_newer(&state.comment_body_clocks, &uid, clock) {
        comment.body = Some(body.to_owned());
        state.comment_body_clocks.insert(uid, clock);
    }
}

fn apply_sprint_create(state: &mut State, operation: &Op, project: &str, seq: u64, fields: &BTreeMap<String, Value>) {
    let sprint = state.sprints.entry(operation.target).or_default();
    if sprint.deleted {
        return;
    }
    let replace_create = state
        .sprint_create_clocks
        .get(&operation.target)
        .is_none_or(|clock| operation.hlc < *clock);
    if replace_create {
        sprint.exists = true;
        sprint.project = Some(project.to_owned());
        sprint.seq = Some(seq);
        state.sprint_create_clocks.insert(operation.target, operation.hlc);
    }
    for (field, value) in fields {
        apply_sprint_field(state, operation.target, field, value, operation.hlc);
    }
}

fn apply_sprint_field(state: &mut State, uid: EntityUid, field: &str, value: &Value, clock: Hlc) {
    let sprint = state.sprints.entry(uid).or_default();
    if sprint.deleted {
        return;
    }
    let key = (uid, field.to_owned());
    if is_newer(&state.sprint_field_clocks, &key, clock) {
        sprint.fields.insert(field.to_owned(), value.clone());
        state.sprint_field_clocks.insert(key, clock);
    }
}

fn apply_definition(definitions: &mut BTreeMap<EntityUid, Definition>, uid: EntityUid, clock: Hlc, value: Option<Value>) {
    if definitions.get(&uid).is_none_or(|current| clock > current.clock) {
        definitions.insert(uid, Definition { clock, value });
    }
}

fn is_newer<K: Ord>(clocks: &BTreeMap<K, Hlc>, key: &K, clock: Hlc) -> bool {
    clocks.get(key).is_none_or(|current| clock > *current)
}

fn winner_for_occurrences(candidates: &BTreeMap<EntityUid, Hlc>) -> Option<(EntityUid, Hlc)> {
    candidates
        .iter()
        .min_by_key(|(issue, clock)| (**clock, **issue))
        .map(|(issue, clock)| (*issue, *clock))
}

#[derive(Serialize)]
struct CanonicalState {
    issues: BTreeMap<EntityUid, IssueState>,
    labels: BTreeMap<EntityUid, BTreeSet<String>>,
    comments: BTreeMap<EntityUid, CommentState>,
    links: BTreeMap<EntityUid, BTreeSet<(String, EntityUid)>>,
    sprints: BTreeMap<EntityUid, SprintState>,
    sprint_members: BTreeMap<EntityUid, BTreeSet<EntityUid>>,
    views: BTreeMap<EntityUid, Option<Value>>,
    recurrences: BTreeMap<EntityUid, Option<Value>>,
    occurrences: BTreeMap<String, EntityUid>,
    duplicate_occurrences: Vec<DuplicateOccurrence>,
    projects: BTreeMap<EntityUid, BTreeMap<String, Value>>,
}

pub fn canonical_json(state: &State) -> String {
    let canonical = CanonicalState {
        issues: state.issues.clone(),
        labels: state.labels.iter().map(|(uid, labels)| (*uid, labels.values())).collect(),
        comments: state.comments.clone(),
        links: state.links.iter().map(|(uid, links)| (*uid, links.values())).collect(),
        sprints: state.sprints.clone(),
        sprint_members: state.sprint_members.iter().map(|(uid, members)| (*uid, members.values())).collect(),
        views: state.views.iter().map(|(uid, definition)| (*uid, definition.value.clone())).collect(),
        recurrences: state
            .recurrences
            .iter()
            .map(|(uid, definition)| (*uid, definition.value.clone()))
            .collect(),
        occurrences: state
            .occurrences
            .iter()
            .filter_map(|((rule, date), candidates)| winner_for_occurrences(candidates).map(|(winner, _)| (format!("{rule}/{date}"), winner)))
            .collect(),
        duplicate_occurrences: state.duplicate_occurrences(),
        projects: state.projects.clone(),
    };
    let mut value = serde_json::to_value(canonical).expect("state values are JSON serializable");
    remove_nulls(&mut value);
    serde_json::to_string(&value).expect("state values are JSON serializable")
}

fn remove_nulls(value: &mut Value) {
    match value {
        Value::Object(object) => {
            object.retain(|_, value| !value.is_null());
            for value in object.values_mut() {
                remove_nulls(value);
            }
        }
        Value::Array(values) => {
            for value in values {
                remove_nulls(value);
            }
        }
        _ => {}
    }
}
