use std::collections::{BTreeMap, BTreeSet};

use chrono::DateTime;
use serde::Serialize;
use serde_json::Value;

use super::{EntityUid, Hlc, Op, OpId, Operation, ReplicaId};

/// Issue fields materialized as columns of `issues`, with the value an issue has when no
/// operation set the field.
pub const ISSUE_COLUMNS: [(&str, Option<&str>); 11] = [
    ("summary", Some("(untitled)")),
    ("description", Some("")),
    ("status", Some("Open")),
    ("priority", None),
    ("start_date", None),
    ("due_date", None),
    ("story_points", None),
    ("parent", None),
    ("issue_type", Some("Task")),
    ("archived_at", None),
    ("resolved_at", None),
];

/// Sprint fields materialized as columns of `sprints`, with their defaults.
pub const SPRINT_COLUMNS: [(&str, Option<&str>); 6] = [
    ("name", Some("Sprint")),
    ("state", Some("future")),
    ("start_date", None),
    ("end_date", None),
    ("goal", Some("")),
    ("completed_at", None),
];

/// Fields accepted by `required_fields.field`.
pub const REQUIRED_FIELD_NAMES: [&str; 5] = ["due_date", "start_date", "priority", "story_points", "description"];

/// Status used when a project never received a status list.
pub const DEFAULT_STATUS: &str = "Open";
/// Issue type used when a project never received an issue type list.
pub const DEFAULT_ISSUE_TYPE: &str = "Task";
/// Priorities used when a project never received a priority list.
pub const DEFAULT_PRIORITIES: [&str; 5] = ["Highest", "High", "Medium", "Low", "Lowest"];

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
    /// Origin of the comment, from its winning add (fixed at creation).
    pub source: Option<String>,
    pub external_id: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct SprintState {
    pub exists: bool,
    pub project: Option<String>,
    pub seq: Option<u64>,
    pub fields: BTreeMap<String, Value>,
    pub deleted: bool,
    /// External id from the winning create (fixed at creation).
    pub external_id: Option<String>,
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

/// One row of `statuses`, `priorities`, or `issue_types`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct NameRow {
    /// `category` of a status; `None` for issue types.
    pub category: Option<String>,
    /// `hierarchy` of an issue type; `None` for statuses.
    pub hierarchy: Option<i64>,
    pub position: i64,
    pub pinned: bool,
}

/// Which of the two project name tables a definition belongs to.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum NameKind {
    Status,
    Priority,
    IssueType,
}

impl NameKind {
    /// The project field that holds the list of this kind.
    pub const fn field(self) -> &'static str {
        match self {
            Self::Status => "statuses",
            Self::Priority => "priorities",
            Self::IssueType => "issue_types",
        }
    }

    /// The issue field whose values must have a row of this kind.
    pub const fn issue_field(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Priority => "priority",
            Self::IssueType => "issue_type",
        }
    }

    /// Prefix of the per-name definition history kept by the SQLite applier in `project_values`.
    pub const fn history_prefix(self) -> &'static str {
        match self {
            Self::Status => "$status:",
            Self::Priority => "$priority:",
            Self::IssueType => "$issue_type:",
        }
    }

    pub const fn default_name(self) -> &'static str {
        match self {
            Self::Status => DEFAULT_STATUS,
            Self::Priority => "",
            Self::IssueType => DEFAULT_ISSUE_TYPE,
        }
    }

    /// The row a listed (or once listed) definition produces. Missing values take the defaults of
    /// a listed name: category `new`, position = index in its list, hierarchy 0.
    pub fn defined_row(self, definition: &Value, index: i64) -> NameRow {
        let position = definition.get("position").and_then(Value::as_i64).unwrap_or(index);
        match self {
            Self::Status => NameRow {
                category: Some(
                    definition
                        .get("category")
                        .and_then(Value::as_str)
                        .filter(|category| ["new", "indeterminate", "done"].contains(category))
                        .unwrap_or("new")
                        .to_owned(),
                ),
                hierarchy: None,
                position,
                pinned: definition.get("pinned").and_then(Value::as_bool).unwrap_or(false),
            },
            Self::Priority => NameRow {
                category: None,
                hierarchy: None,
                position,
                pinned: false,
            },
            Self::IssueType => NameRow {
                category: None,
                hierarchy: Some(
                    definition
                        .get("hierarchy")
                        .and_then(Value::as_i64)
                        .filter(|hierarchy| (-1..=1).contains(hierarchy))
                        .unwrap_or(0),
                ),
                position,
                pinned: false,
            },
        }
    }

    /// The row of a name that issues use but no project list ever defined: category
    /// `indeterminate` (statuses) or hierarchy 0 (types), placed after every defined name.
    pub fn undefined_row(self, position: i64) -> NameRow {
        match self {
            Self::Status => NameRow {
                category: Some("indeterminate".to_owned()),
                hierarchy: None,
                position,
                pinned: false,
            },
            Self::Priority => NameRow {
                category: None,
                hierarchy: None,
                position,
                pinned: false,
            },
            Self::IssueType => NameRow {
                category: None,
                hierarchy: Some(0),
                position,
                pinned: false,
            },
        }
    }

    /// The row inserted when the project has no list of this kind.
    pub fn default_row(self) -> NameRow {
        match self {
            Self::Status => NameRow {
                category: Some("new".to_owned()),
                hierarchy: None,
                position: 0,
                pinned: false,
            },
            Self::Priority => NameRow {
                category: None,
                hierarchy: None,
                position: 0,
                pinned: false,
            },
            Self::IssueType => NameRow {
                category: None,
                hierarchy: Some(0),
                position: 0,
                pinned: false,
            },
        }
    }
}

/// Builds the rows of one name table (07 §3.2): every name of the current list, plus every name an
/// issue uses. A used name that is not listed takes the latest definition that ever listed it
/// (`history`), or the undefined default placed after the defined names.
pub fn name_rows(
    kind: NameKind,
    list: Option<&Value>,
    used: &BTreeSet<String>,
    history: impl Fn(&str) -> Option<Value>,
) -> BTreeMap<String, NameRow> {
    let mut rows = BTreeMap::new();
    match list.and_then(Value::as_array) {
        Some(list) => {
            for (index, entry) in list.iter().enumerate() {
                if let Some(name) = entry.get("name").and_then(Value::as_str) {
                    rows.entry(name.to_owned())
                        .or_insert_with(|| kind.defined_row(entry, i64::try_from(index).unwrap_or(i64::MAX)));
                }
            }
        }
        None => {
            if kind == NameKind::Priority {
                for (position, name) in DEFAULT_PRIORITIES.iter().enumerate() {
                    rows.insert(
                        (*name).to_owned(),
                        kind.defined_row(&serde_json::json!({"name": name, "position": position}), position as i64),
                    );
                }
            } else {
                rows.insert(kind.default_name().to_owned(), kind.default_row());
            }
        }
    }
    let mut undefined = Vec::new();
    for name in used {
        if rows.contains_key(name) {
            continue;
        }
        match history(name) {
            Some(definition) => {
                rows.insert(name.clone(), kind.defined_row(&definition, 0));
            }
            None => undefined.push(name.clone()),
        }
    }
    let base = rows
        .values()
        .map(|row| row.position)
        .max()
        .map_or(0, |position| position.saturating_add(1));
    for (offset, name) in undefined.into_iter().enumerate() {
        rows.insert(name, kind.undefined_row(base.saturating_add(i64::try_from(offset).unwrap_or(i64::MAX))));
    }
    rows
}

/// The list entries of a project list field keyed by name (first entry of a name wins), with the
/// position resolved to the list index when the entry has none. These are the per-name definitions
/// recorded for every `project.set` that carries the list, winning or not.
pub fn list_definitions(list: &Value) -> Vec<(String, Value)> {
    let mut seen = BTreeSet::new();
    let mut definitions = Vec::new();
    for (index, entry) in list.as_array().into_iter().flatten().enumerate() {
        let Some(name) = entry.get("name").and_then(Value::as_str) else {
            continue;
        };
        if !seen.insert(name.to_owned()) {
            continue;
        }
        let mut definition = entry.clone();
        if definition.get("position").and_then(Value::as_i64).is_none()
            && let Some(object) = definition.as_object_mut()
        {
            object.insert("position".to_owned(), Value::from(index));
        }
        definitions.push((name.to_owned(), definition));
    }
    definitions
}

/// The `links.link_type` of a link type of the log: one database type can stand for several.
pub fn database_link_type(value: &str) -> &'static str {
    match value.to_ascii_lowercase().as_str() {
        "blocks" => "Blocks",
        "duplicate" => "Duplicate",
        "cloners" => "Cloners",
        _ => "Relates",
    }
}

/// `transitions` rows of a project: `(from_status, to_status, name)`, sorted and deduplicated.
pub fn transition_rows(list: Option<&Value>) -> BTreeSet<(Option<String>, String, Option<String>)> {
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| {
            let to = value.get("to_status").or_else(|| value.get("to")).and_then(Value::as_str)?;
            Some((
                value
                    .get("from_status")
                    .or_else(|| value.get("from"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                to.to_owned(),
                value.get("name").and_then(Value::as_str).map(str::to_owned),
            ))
        })
        .collect()
}

/// `required_fields` rows of a project whose issue type has a row and whose field is valid.
pub fn required_rows(list: Option<&Value>, types: &BTreeMap<String, NameRow>) -> BTreeSet<(String, String)> {
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| {
            let pair = value.as_array();
            let issue_type = value
                .get("issue_type")
                .and_then(Value::as_str)
                .or_else(|| pair.and_then(|pair| pair.first()).and_then(Value::as_str))?;
            let field = value
                .get("field")
                .and_then(Value::as_str)
                .or_else(|| pair.and_then(|pair| pair.get(1)).and_then(Value::as_str))?;
            (types.contains_key(issue_type) && REQUIRED_FIELD_NAMES.contains(&field)).then(|| (issue_type.to_owned(), field.to_owned()))
        })
        .collect()
}

/// `issue_type_aliases` rows of a project (alias → type) whose type has a row. The first entry of
/// an alias wins.
pub fn type_alias_rows(value: Option<&Value>, types: &BTreeMap<String, NameRow>) -> BTreeMap<String, String> {
    let mut rows = BTreeMap::new();
    let entries: Vec<(String, String)> = match value {
        Some(Value::Object(entries)) => entries
            .iter()
            .filter_map(|(alias, name)| Some((alias.clone(), name.as_str()?.to_owned())))
            .collect(),
        Some(Value::Array(entries)) => entries
            .iter()
            .filter_map(|entry| {
                let alias = entry.get("alias").and_then(Value::as_str)?;
                let name = entry.get("type_name").or_else(|| entry.get("name")).and_then(Value::as_str)?;
                Some((alias.to_owned(), name.to_owned()))
            })
            .collect(),
        _ => Vec::new(),
    };
    for (alias, name) in entries {
        if types.contains_key(&name) {
            rows.entry(alias).or_insert(name);
        }
    }
    rows
}

/// Stored key of each project: the logical key for the earliest claim (key clock, then uid), and
/// `KEY~xxxx` (last four characters of the project uid) for later claims of the same key.
pub fn resolve_project_keys(claims: &[(EntityUid, String, String)]) -> BTreeMap<EntityUid, String> {
    let mut by_key: BTreeMap<&str, Vec<(&str, EntityUid)>> = BTreeMap::new();
    for (uid, key, clock) in claims {
        by_key.entry(key.as_str()).or_default().push((clock.as_str(), *uid));
    }
    let mut result = BTreeMap::new();
    for (key, mut claimants) in by_key {
        claimants.sort();
        for (index, (_, uid)) in claimants.into_iter().enumerate() {
            let stored = if index == 0 {
                key.to_owned()
            } else {
                format!("{key}~{}", uid.suffix4())
            };
            result.insert(uid, stored);
        }
    }
    result
}

/// Parses an RFC 3339 timestamp to Unix milliseconds.
pub fn timestamp_millis(value: &str) -> Option<u64> {
    u64::try_from(DateTime::parse_from_rfc3339(value).ok()?.timestamp_millis()).ok()
}

/// The `$at` an issue or sprint operation carries (the local wall clock of its writer).
pub fn explicit_at(operation: &Op) -> Option<&str> {
    match &operation.action {
        Operation::IssueCreate { fields, .. }
        | Operation::IssueSet { fields }
        | Operation::SprintCreate { fields, .. }
        | Operation::SprintSet { fields } => fields.get("$at").and_then(Value::as_str),
        _ => None,
    }
}

/// Normalizes a stored issue value: story points are REAL in SQLite.
pub fn normalize_issue_value(field: &str, value: Value) -> Value {
    match (field, &value) {
        ("story_points", Value::Number(number)) => number.as_f64().map_or(value, Value::from),
        _ => value,
    }
}

#[derive(Clone, Debug)]
struct Definition {
    clock: Hlc,
    at: u64,
    value: Option<Value>,
}

/// Claims of one occurrence of a rule: issue → (earliest claim, claimed sequence number).
type OccurrenceClaims = BTreeMap<EntityUid, (Hlc, Option<u64>)>;

/// Timestamp of an operation: its own `$at` (the wall clock of its writer), else its HLC wall time.
fn stamp(operation: &Op) -> u64 {
    explicit_at(operation).and_then(timestamp_millis).unwrap_or(operation.hlc.wall_ms)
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

/// One `link.add`: its log link type, clock, and external id.
type LinkAdd = (String, Hlc, Option<String>);

#[derive(Clone, Debug, Default)]
pub struct State {
    issues: BTreeMap<EntityUid, IssueState>,
    issue_create_clocks: BTreeMap<EntityUid, Hlc>,
    issue_created_by: BTreeMap<EntityUid, ReplicaId>,
    issue_created_at: BTreeMap<EntityUid, u64>,
    issue_field_clocks: BTreeMap<(EntityUid, String), Hlc>,
    issue_seq_clocks: BTreeMap<EntityUid, Hlc>,
    issue_max_claimed_seq: BTreeMap<EntityUid, u64>,
    /// Every sequence number an issue claimed (by `issue.create` or `issue.rekey`), with the
    /// earliest claim. A claimed number other than the current one gives the issue the alias
    /// `<project>-<seq>~<uid suffix>` (05 §6.2, step 4).
    issue_claims: BTreeMap<(EntityUid, u64), Hlc>,
    labels: BTreeMap<EntityUid, OrSet<String>>,
    comments: BTreeMap<EntityUid, CommentState>,
    comment_add_clocks: BTreeMap<EntityUid, Hlc>,
    comment_created_at: BTreeMap<EntityUid, u64>,
    comment_body_clocks: BTreeMap<EntityUid, Hlc>,
    links: BTreeMap<EntityUid, OrSet<(String, EntityUid)>>,
    sprints: BTreeMap<EntityUid, SprintState>,
    sprint_create_clocks: BTreeMap<EntityUid, Hlc>,
    /// Clock of the latest `sprint.rekey` of a sprint. A sprint that has one takes its number from
    /// it; otherwise from its earliest create.
    sprint_rekey_clocks: BTreeMap<EntityUid, Hlc>,
    /// Every `link.add` by (source, target): tag -> (log link type, clock, external id). The
    /// `links` row takes the external id of its earliest add, as it takes its uid.
    link_adds: BTreeMap<(EntityUid, EntityUid), BTreeMap<OpId, LinkAdd>>,
    sprint_created_at: BTreeMap<EntityUid, u64>,
    sprint_field_clocks: BTreeMap<(EntityUid, String), Hlc>,
    sprint_members: BTreeMap<EntityUid, OrSet<EntityUid>>,
    views: BTreeMap<EntityUid, Definition>,
    view_created: BTreeMap<EntityUid, (Hlc, u64)>,
    recurrences: BTreeMap<EntityUid, Definition>,
    recurrence_created: BTreeMap<EntityUid, (Hlc, u64)>,
    occurrences: BTreeMap<(EntityUid, String), OccurrenceClaims>,
    projects: BTreeMap<EntityUid, BTreeMap<String, Value>>,
    project_field_clocks: BTreeMap<(EntityUid, String), Hlc>,
    project_created_at: BTreeMap<EntityUid, (Hlc, u64)>,
    project_alias_claims: BTreeMap<(EntityUid, String), Hlc>,
    project_name_definitions: BTreeMap<(EntityUid, NameKind, String), (Hlc, Value)>,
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
            ordered.sort_by_key(|(issue, (clock, _))| (*clock, **issue));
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

    /// Stored key of every project that has a key (see [`resolve_project_keys`]).
    pub fn project_keys(&self) -> BTreeMap<EntityUid, String> {
        let claims = self
            .projects
            .iter()
            .filter_map(|(uid, fields)| {
                let key = fields.get("key")?.as_str()?;
                let clock = self.project_field_clocks.get(&(*uid, "key".to_owned()))?;
                Some((*uid, key.to_owned(), clock.to_string()))
            })
            .collect::<Vec<_>>();
        resolve_project_keys(&claims)
    }

    pub fn display_key(&self, uid: EntityUid) -> Option<String> {
        self.display_key_with(uid, &self.project_keys(), &self.seq_conflicts())
    }

    fn display_key_with(&self, uid: EntityUid, project_keys: &BTreeMap<EntityUid, String>, conflicts: &[SeqConflict]) -> Option<String> {
        let issue = self.issues.get(&uid)?;
        if !issue.exists {
            return None;
        }
        let project = issue.project.as_ref()?;
        let project_key = project
            .parse::<EntityUid>()
            .ok()
            .and_then(|project_uid| project_keys.get(&project_uid))
            .map_or(project.as_str(), String::as_str);
        let seq = issue.seq?;
        let base = format!("{project_key}-{seq}");
        if conflicts.iter().any(|conflict| conflict.loser == uid) {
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

    /// Sprints that share a number with another (05 §6.2: sprint numbers follow the issue rule).
    /// Sprint numbers are one sequence for the whole ledger (`sprint start 12` names no project),
    /// so the conflicts are between all existing sprints with the same number; `project` is the
    /// loser's. The sprint whose number was claimed earliest (by its latest `sprint.rekey`, else by
    /// its earliest `sprint.create`) keeps it.
    pub fn sprint_seq_conflicts(&self) -> Vec<SeqConflict> {
        let project_keys = self.project_keys();
        let mut claims: BTreeMap<u64, Vec<EntityUid>> = BTreeMap::new();
        for (uid, sprint) in &self.sprints {
            if !sprint.exists || sprint.deleted {
                continue;
            }
            let has_project = sprint
                .project
                .as_ref()
                .and_then(|project| project.parse::<EntityUid>().ok())
                .is_some_and(|project| project_keys.contains_key(&project));
            if let (true, Some(seq)) = (has_project, sprint.seq) {
                claims.entry(seq).or_default().push(*uid);
            }
        }
        let mut conflicts = Vec::new();
        for (seq, mut claimants) in claims {
            if claimants.len() < 2 {
                continue;
            }
            claimants.sort_by_key(|uid| (self.sprint_claim_clock(*uid), *uid));
            let winner = claimants[0];
            for loser in claimants.into_iter().skip(1) {
                conflicts.push(SeqConflict {
                    project: self.sprints[&loser].project.clone().unwrap_or_default(),
                    seq,
                    winner,
                    loser,
                    created_by: self.sprint_create_clocks[&loser].replica,
                });
            }
        }
        conflicts
    }

    /// The clock of the operation that gave a sprint its current number.
    fn sprint_claim_clock(&self, uid: EntityUid) -> Option<Hlc> {
        self.sprint_rekey_clocks
            .get(&uid)
            .or_else(|| self.sprint_create_clocks.get(&uid))
            .copied()
    }

    /// The number a sprint is shown with: `12`, or `12~xxxx` (last four characters of its uid)
    /// while it has lost the number to another sprint.
    pub fn sprint_display(&self, uid: EntityUid) -> Option<String> {
        let sprint = self.sprints.get(&uid)?;
        if !sprint.exists || sprint.deleted {
            return None;
        }
        let seq = sprint.seq?;
        if self.sprint_seq_conflicts().iter().any(|conflict| conflict.loser == uid) {
            Some(format!("{seq}~{}", uid.suffix4()))
        } else {
            Some(seq.to_string())
        }
    }

    pub fn sprint_losers_created_by(&self, replica: ReplicaId) -> Vec<EntityUid> {
        self.sprint_seq_conflicts()
            .into_iter()
            .filter(|conflict| conflict.created_by == replica)
            .map(|conflict| conflict.loser)
            .collect()
    }

    /// The aliases a renumbering left (05 §6.2, step 4): `<project key>-<seq>~<uid suffix>` for
    /// every number an existing issue claimed other than its current one. When two issues would
    /// get the same alias, the smaller uid keeps it.
    pub fn rekey_aliases(&self) -> BTreeMap<String, EntityUid> {
        let project_keys = self.project_keys();
        let mut aliases = BTreeMap::new();
        for (uid, seq) in self.issue_claims.keys() {
            let Some(issue) = self.issues.get(uid).filter(|issue| issue.exists) else {
                continue;
            };
            if issue.seq == Some(*seq) {
                continue;
            }
            let Some(project_key) = issue
                .project
                .as_ref()
                .and_then(|project| project.parse::<EntityUid>().ok())
                .and_then(|project| project_keys.get(&project))
            else {
                continue;
            };
            aliases
                .entry(format!("{project_key}-{seq}~{}", uid.suffix4()))
                .and_modify(|current: &mut EntityUid| {
                    if *uid < *current {
                        *current = *uid;
                    }
                })
                .or_insert(*uid);
        }
        aliases
    }

    pub fn next_seq(&self, project: &str) -> u64 {
        self.issues
            .values()
            .filter(|issue| issue.exists && issue.project.as_deref() == Some(project))
            .filter_map(|issue| issue.seq)
            .max()
            .map_or(1, |seq| seq.checked_add(1).expect("issue sequence exhausted for project"))
    }

    /// The materialized value of an issue column: the field's value or the column default.
    fn issue_columns(issue: &IssueState) -> BTreeMap<String, Value> {
        ISSUE_COLUMNS
            .iter()
            .filter_map(|(field, default)| {
                let value = issue
                    .fields
                    .get(*field)
                    .cloned()
                    .unwrap_or_else(|| default.map_or(Value::Null, |value| Value::String(value.to_owned())));
                (!value.is_null()).then(|| ((*field).to_owned(), normalize_issue_value(field, value)))
            })
            .collect()
    }

    fn used_names(&self, project: EntityUid, kind: NameKind) -> BTreeSet<String> {
        let project = project.to_string();
        let mut used = self
            .issues
            .values()
            .filter(|issue| issue.exists && issue.project.as_deref() == Some(project.as_str()))
            .filter_map(|issue| {
                issue
                    .fields
                    .get(kind.issue_field())
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| (kind != NameKind::Priority).then(|| kind.default_name().to_owned()))
            })
            .collect::<BTreeSet<_>>();
        if kind == NameKind::Priority {
            used.extend(
                self.recurrences
                    .values()
                    .filter_map(|rule| rule.value.as_ref())
                    .filter(|rule| rule.get("project").and_then(Value::as_str) == Some(project.as_str()))
                    .filter_map(|rule| rule.get("priority").and_then(Value::as_str).map(str::to_owned)),
            );
        }
        used
    }

    fn project_name_rows(&self, project: EntityUid, kind: NameKind) -> BTreeMap<String, NameRow> {
        name_rows(kind, self.project_field(project, kind.field()), &self.used_names(project, kind), |name| {
            self.project_name_definitions
                .get(&(project, kind, name.to_owned()))
                .map(|(_, definition)| definition.clone())
        })
    }
}

pub fn apply(state: &mut State, operation: &Op) {
    match &operation.action {
        Operation::IssueCreate { project, seq, fields } => apply_issue_create(state, operation, project, *seq, fields),
        Operation::IssueSet { fields } => {
            for (field, value) in fields {
                apply_issue_field(state, operation.target, field, value, operation.hlc);
            }
            touch_issue(state, operation.target, stamp(operation));
        }
        Operation::IssueRekey { seq } => {
            claim_seq(state, operation.target, *seq, operation.hlc);
            let issue = state.issues.entry(operation.target).or_default();
            if is_newer(&state.issue_seq_clocks, &operation.target, operation.hlc) {
                issue.seq = Some(*seq);
                state.issue_seq_clocks.insert(operation.target, operation.hlc);
            }
            touch_issue(state, operation.target, stamp(operation));
        }
        Operation::LabelAdd { label } => {
            state.labels.entry(operation.target).or_default().add(label.clone(), operation.id);
            touch_issue(state, operation.target, stamp(operation));
        }
        Operation::LabelRemove { tags, .. } => {
            state.labels.entry(operation.target).or_default().remove(tags);
            touch_issue(state, operation.target, stamp(operation));
        }
        Operation::CommentAdd {
            issue,
            body,
            source,
            external_id,
        } => {
            apply_comment_add(state, operation, *issue, body, source.as_ref(), external_id.as_ref());
        }
        Operation::CommentEdit { body } => {
            apply_comment_edit(state, operation.target, body, operation.hlc);
        }
        Operation::CommentDelete => {
            let comment = state.comments.entry(operation.target).or_default();
            comment.exists = false;
            comment.issue = None;
            comment.body = None;
            comment.source = None;
            comment.external_id = None;
            comment.deleted = true;
        }
        Operation::LinkAdd {
            link_type,
            link,
            external_id,
        } => {
            state
                .links
                .entry(operation.target)
                .or_default()
                .add((link_type.clone(), *link), operation.id);
            state
                .link_adds
                .entry((operation.target, *link))
                .or_default()
                .insert(operation.id, (link_type.clone(), operation.hlc, external_id.clone()));
        }
        Operation::LinkRemove { tags, .. } => {
            state.links.entry(operation.target).or_default().remove(tags);
        }
        Operation::SprintCreate {
            project,
            seq,
            fields,
            external_id,
        } => apply_sprint_create(state, operation, project, *seq, fields, external_id.as_ref()),
        Operation::SprintSet { fields } => {
            for (field, value) in fields {
                apply_sprint_field(state, operation.target, field, value, operation.hlc);
            }
        }
        Operation::SprintRekey { seq } => {
            let sprint = state.sprints.entry(operation.target).or_default();
            if !sprint.deleted && is_newer(&state.sprint_rekey_clocks, &operation.target, operation.hlc) {
                sprint.seq = Some(*seq);
                state.sprint_rekey_clocks.insert(operation.target, operation.hlc);
            }
        }
        Operation::SprintDelete => {
            let sprint = state.sprints.entry(operation.target).or_default();
            sprint.exists = false;
            sprint.project = None;
            sprint.seq = None;
            sprint.fields.clear();
            sprint.external_id = None;
            sprint.deleted = true;
        }
        Operation::SprintMemberAdd { issue } => {
            state.sprint_members.entry(operation.target).or_default().add(*issue, operation.id);
        }
        Operation::SprintMemberRemove { tags, .. } => {
            state.sprint_members.entry(operation.target).or_default().remove(tags);
        }
        Operation::ViewPut { definition } => {
            apply_definition(&mut state.views, operation, Some(definition.clone()));
            keep_earliest_put(&mut state.view_created, operation);
        }
        Operation::ViewDelete => {
            apply_definition(&mut state.views, operation, None);
        }
        Operation::RecurPut { definition } => {
            apply_definition(&mut state.recurrences, operation, Some(definition.clone()));
            keep_earliest_put(&mut state.recurrence_created, operation);
        }
        Operation::RecurDelete => {
            apply_definition(&mut state.recurrences, operation, None);
        }
        Operation::RecurOccur { date, issue, seq } => {
            let candidates = state.occurrences.entry((operation.target, date.clone())).or_default();
            let claim = candidates.entry(*issue).or_insert((operation.hlc, *seq));
            if operation.hlc < claim.0 {
                *claim = (operation.hlc, *seq);
            }
        }
        Operation::ProjectSet { fields } => apply_project_set(state, operation, fields),
    }
}

fn apply_project_set(state: &mut State, operation: &Op, fields: &BTreeMap<String, Value>) {
    let uid = operation.target;
    for (field, value) in fields {
        let key = (uid, field.clone());
        if is_newer(&state.project_field_clocks, &key, operation.hlc) {
            state.projects.entry(uid).or_default().insert(field.clone(), value.clone());
            state.project_field_clocks.insert(key, operation.hlc);
        }
    }
    if fields.get("key").and_then(Value::as_str).is_some() && state.project_created_at.get(&uid).is_none_or(|(clock, _)| operation.hlc < *clock) {
        state.project_created_at.insert(uid, (operation.hlc, stamp(operation)));
    }
    if let Some(Value::Array(aliases)) = fields.get("aliases") {
        for alias in aliases.iter().filter_map(Value::as_str) {
            keep_earliest(&mut state.project_alias_claims, (uid, alias.to_owned()), operation.hlc);
        }
    }
    for kind in [NameKind::Status, NameKind::Priority, NameKind::IssueType] {
        let Some(list) = fields.get(kind.field()) else { continue };
        for (name, definition) in list_definitions(list) {
            let key = (uid, kind, name);
            if state.project_name_definitions.get(&key).is_none_or(|(clock, _)| operation.hlc > *clock) {
                state.project_name_definitions.insert(key, (operation.hlc, definition));
            }
        }
    }
}

fn claim_seq(state: &mut State, uid: EntityUid, seq: u64, clock: Hlc) {
    let claimed = state.issue_max_claimed_seq.entry(uid).or_insert(seq);
    *claimed = (*claimed).max(seq);
    keep_earliest(&mut state.issue_claims, (uid, seq), clock);
}

fn apply_issue_create(state: &mut State, operation: &Op, project: &str, seq: u64, fields: &BTreeMap<String, Value>) {
    claim_seq(state, operation.target, seq, operation.hlc);
    let replace_create = state
        .issue_create_clocks
        .get(&operation.target)
        .is_none_or(|clock| operation.hlc < *clock);
    if replace_create {
        let issue = state.issues.entry(operation.target).or_default();
        issue.exists = true;
        issue.project = Some(project.to_owned());
        state.issue_create_clocks.insert(operation.target, operation.hlc);
        state.issue_created_by.insert(operation.target, operation.replica);
        state.issue_created_at.insert(operation.target, stamp(operation));
    }
    if is_newer(&state.issue_seq_clocks, &operation.target, operation.hlc) {
        let issue = state.issues.entry(operation.target).or_default();
        issue.seq = Some(seq);
        state.issue_seq_clocks.insert(operation.target, operation.hlc);
    }
    for (field, value) in fields {
        apply_issue_field(state, operation.target, field, value, operation.hlc);
    }
    touch_issue(state, operation.target, stamp(operation));
}

fn apply_issue_field(state: &mut State, uid: EntityUid, field: &str, value: &Value, clock: Hlc) {
    if field.starts_with('$') {
        return;
    }
    let key = (uid, field.to_owned());
    if is_newer(&state.issue_field_clocks, &key, clock) {
        let issue = state.issues.entry(uid).or_default();
        issue.fields.insert(field.to_owned(), value.clone());
        state.issue_field_clocks.insert(key, clock);
    }
}

/// `updated_at` is the largest timestamp ([`stamp`]: `$at`, else HLC wall time) of the operations
/// that touch the issue (issue.create, issue.set, issue.rekey, label.add, label.remove), whether or
/// not their values won. A maximum does not depend on the delivery order.
fn touch_issue(state: &mut State, uid: EntityUid, at: u64) {
    let issue = state.issues.entry(uid).or_default();
    issue.updated_at = Some(issue.updated_at.map_or(at, |current| current.max(at)));
}

fn apply_comment_add(state: &mut State, operation: &Op, issue: EntityUid, body: &str, source: Option<&String>, external_id: Option<&String>) {
    let comment = state.comments.entry(operation.target).or_default();
    if comment.deleted {
        return;
    }
    let replace_add = state.comment_add_clocks.get(&operation.target).is_none_or(|clock| operation.hlc < *clock);
    if replace_add {
        comment.exists = true;
        comment.issue = Some(issue);
        comment.source = source.cloned();
        comment.external_id = external_id.cloned();
        state.comment_add_clocks.insert(operation.target, operation.hlc);
        state.comment_created_at.insert(operation.target, stamp(operation));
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

fn apply_sprint_create(state: &mut State, operation: &Op, project: &str, seq: u64, fields: &BTreeMap<String, Value>, external_id: Option<&String>) {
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
        if !state.sprint_rekey_clocks.contains_key(&operation.target) {
            sprint.seq = Some(seq);
        }
        sprint.external_id = external_id.cloned();
        state.sprint_create_clocks.insert(operation.target, operation.hlc);
        state.sprint_created_at.insert(operation.target, stamp(operation));
    }
    for (field, value) in fields {
        apply_sprint_field(state, operation.target, field, value, operation.hlc);
    }
}

fn apply_sprint_field(state: &mut State, uid: EntityUid, field: &str, value: &Value, clock: Hlc) {
    if field.starts_with('$') {
        return;
    }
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

fn apply_definition(definitions: &mut BTreeMap<EntityUid, Definition>, operation: &Op, value: Option<Value>) {
    let clock = operation.hlc;
    if definitions.get(&operation.target).is_none_or(|current| clock > current.clock) {
        definitions.insert(
            operation.target,
            Definition {
                clock,
                at: stamp(operation),
                value,
            },
        );
    }
}

/// Keeps the earliest `put` of a view or rule: its row's `created_at` comes from it.
fn keep_earliest_put(created: &mut BTreeMap<EntityUid, (Hlc, u64)>, operation: &Op) {
    if created.get(&operation.target).is_none_or(|(clock, _)| operation.hlc < *clock) {
        created.insert(operation.target, (operation.hlc, stamp(operation)));
    }
}

fn keep_earliest<K: Ord>(clocks: &mut BTreeMap<K, Hlc>, key: K, clock: Hlc) {
    let current = clocks.entry(key).or_insert(clock);
    if clock < *current {
        *current = clock;
    }
}

fn is_newer<K: Ord>(clocks: &BTreeMap<K, Hlc>, key: &K, clock: Hlc) -> bool {
    clocks.get(key).is_none_or(|current| clock > *current)
}

fn winner_for_occurrences(candidates: &BTreeMap<EntityUid, (Hlc, Option<u64>)>) -> Option<(EntityUid, Hlc)> {
    candidates
        .iter()
        .min_by_key(|(issue, (clock, _))| (*clock, **issue))
        .map(|(issue, (clock, _))| (*issue, *clock))
}

/// Canonical form of the state shared by the reference model and the SQLite projection
/// (`crate::store::sqlite_canonical_json`): both build these structures and serialize them the
/// same way, so equal states give byte-identical JSON.
pub mod canonical {
    use std::collections::{BTreeMap, BTreeSet};

    use serde::Serialize;
    use serde_json::Value;

    use super::NameRow;
    use crate::sync::EntityUid;

    #[derive(Clone, Debug, Default, Serialize)]
    pub struct Issue {
        pub exists: bool,
        pub project: Option<String>,
        pub seq: Option<u64>,
        pub key: Option<String>,
        pub fields: BTreeMap<String, Value>,
        pub created_at: Option<u64>,
        pub updated_at: Option<u64>,
    }

    #[derive(Clone, Debug, Default, Serialize)]
    pub struct Comment {
        pub exists: bool,
        pub issue: Option<EntityUid>,
        pub body: Option<String>,
        pub deleted: bool,
        pub created_at: Option<u64>,
        /// Origin other than `local` (see [`comment_source`]).
        pub source: Option<String>,
        pub external_id: Option<String>,
    }

    /// The canonical form of a comment's origin: `local` (the default of the column) is absent.
    pub fn comment_source(source: Option<&str>) -> Option<String> {
        source.filter(|source| *source != "local").map(str::to_owned)
    }

    #[derive(Clone, Debug, Default, Serialize)]
    pub struct Sprint {
        pub exists: bool,
        pub project: Option<String>,
        pub seq: Option<u64>,
        pub fields: BTreeMap<String, Value>,
        pub deleted: bool,
        pub created_at: Option<u64>,
        pub external_id: Option<String>,
        /// `12~xxxx` while another sprint keeps the number (05 §6.2); absent otherwise.
        pub provisional: Option<String>,
    }

    #[derive(Clone, Debug, Serialize)]
    pub struct Duplicate {
        pub rule: EntityUid,
        pub date: String,
        pub winner: EntityUid,
        pub duplicate: EntityUid,
    }

    #[derive(Clone, Debug, Serialize)]
    pub struct Dated {
        pub project: String,
        pub created_at: u64,
        pub updated_at: u64,
    }

    #[derive(Clone, Debug, Default, Serialize)]
    pub struct ProjectRow {
        pub key: String,
        pub name: String,
        pub created_at: Option<u64>,
        pub next_seq: u64,
        pub statuses: BTreeMap<String, NameRow>,
        pub priorities: BTreeMap<String, NameRow>,
        pub issue_types: BTreeMap<String, NameRow>,
        pub transitions: BTreeSet<(Option<String>, String, Option<String>)>,
        pub required_fields: BTreeSet<(String, String)>,
        pub issue_type_aliases: BTreeMap<String, String>,
    }

    #[derive(Clone, Debug, Serialize)]
    pub struct ProjectAlias {
        pub project: EntityUid,
        pub created_at: u64,
    }

    #[derive(Serialize)]
    pub struct State {
        pub issues: BTreeMap<EntityUid, Issue>,
        pub labels: BTreeMap<EntityUid, BTreeSet<String>>,
        pub comments: BTreeMap<EntityUid, Comment>,
        pub links: BTreeMap<EntityUid, BTreeSet<(String, EntityUid)>>,
        pub sprints: BTreeMap<EntityUid, Sprint>,
        pub sprint_members: BTreeMap<EntityUid, BTreeSet<EntityUid>>,
        pub views: BTreeMap<EntityUid, Value>,
        pub recurrences: BTreeMap<EntityUid, Value>,
        pub occurrences: BTreeMap<String, EntityUid>,
        pub duplicate_occurrences: Vec<Duplicate>,
        pub projects: BTreeMap<EntityUid, BTreeMap<String, Value>>,
        pub view_rows: BTreeMap<EntityUid, Dated>,
        pub recur_rows: BTreeMap<EntityUid, Dated>,
        pub project_rows: BTreeMap<EntityUid, ProjectRow>,
        pub project_aliases: BTreeMap<String, ProjectAlias>,
        pub issue_key_aliases: BTreeMap<String, EntityUid>,
        pub occurrence_rows: BTreeMap<String, (EntityUid, Option<u64>)>,
        /// Materialized `labels` rows: issue → labels.
        pub label_rows: BTreeMap<EntityUid, BTreeSet<String>>,
        /// Materialized `links` rows: (database link type, source, target).
        pub link_rows: BTreeSet<(String, EntityUid, EntityUid)>,
        /// External ids of materialized `links` rows, by `<database link type>/<source>/<target>`.
        pub link_external_ids: BTreeMap<String, String>,
        /// Open `sprint_issues` rows: sprint → issues.
        pub member_rows: BTreeMap<EntityUid, BTreeSet<EntityUid>>,
    }

    pub fn to_json(state: &State) -> String {
        let mut value = serde_json::to_value(state).expect("state values are JSON serializable");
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
}

/// Owner of each project alias: the project whose claim of the alias is earliest (alias clock, then
/// project uid), among the projects whose current alias list holds it.
fn alias_owners(state: &State, project_keys: &BTreeMap<EntityUid, String>) -> BTreeMap<String, (EntityUid, Hlc)> {
    let mut owners: BTreeMap<String, (Hlc, EntityUid)> = BTreeMap::new();
    for uid in project_keys.keys() {
        let Some(Value::Array(aliases)) = state.project_field(*uid, "aliases") else {
            continue;
        };
        for alias in aliases.iter().filter_map(Value::as_str) {
            let Some(clock) = state.project_alias_claims.get(&(*uid, alias.to_owned())) else {
                continue;
            };
            let candidate = (*clock, *uid);
            owners
                .entry(alias.to_owned())
                .and_modify(|current| {
                    if candidate < *current {
                        *current = candidate;
                    }
                })
                .or_insert(candidate);
        }
    }
    owners.into_iter().map(|(alias, (clock, uid))| (alias, (uid, clock))).collect()
}

pub fn canonical_json(state: &State) -> String {
    use canonical as c;

    let project_keys = state.project_keys();
    let conflicts = state.seq_conflicts();
    let sprint_losers = state
        .sprint_seq_conflicts()
        .into_iter()
        .map(|conflict| conflict.loser)
        .collect::<BTreeSet<_>>();
    let losers = conflicts.iter().map(|conflict| conflict.loser).collect::<BTreeSet<_>>();
    let project_of = |project: Option<&String>| {
        project
            .and_then(|project| project.parse::<EntityUid>().ok())
            .filter(|uid| project_keys.contains_key(uid))
    };
    let existing_issues = state
        .issues
        .iter()
        .filter(|(_, issue)| issue.exists && project_of(issue.project.as_ref()).is_some())
        .map(|(uid, _)| *uid)
        .collect::<BTreeSet<_>>();

    let issues = existing_issues
        .iter()
        .map(|uid| {
            let issue = &state.issues[uid];
            (
                *uid,
                c::Issue {
                    exists: true,
                    project: issue.project.clone(),
                    seq: issue.seq,
                    key: state.display_key_with(*uid, &project_keys, &conflicts),
                    fields: State::issue_columns(issue)
                        .into_iter()
                        .filter(|(field, value)| {
                            field != "parent"
                                || value
                                    .as_str()
                                    .and_then(|parent| parent.parse().ok())
                                    .is_some_and(|parent| existing_issues.contains(&parent))
                        })
                        .collect(),
                    created_at: state.issue_created_at.get(uid).copied(),
                    updated_at: issue.updated_at,
                },
            )
        })
        .collect();

    let comments = state
        .comments
        .iter()
        .filter(|(_, comment)| comment.deleted || comment.issue.is_some_and(|issue| existing_issues.contains(&issue)))
        .map(|(uid, comment)| {
            (
                *uid,
                c::Comment {
                    exists: comment.exists,
                    issue: comment.issue,
                    body: comment.body.clone(),
                    deleted: comment.deleted,
                    created_at: (!comment.deleted).then(|| state.comment_created_at.get(uid).copied()).flatten(),
                    source: c::comment_source(comment.source.as_deref()),
                    external_id: comment.external_id.clone(),
                },
            )
        })
        .collect();

    let sprints = state
        .sprints
        .iter()
        .filter(|(_, sprint)| sprint.deleted || (sprint.exists && project_of(sprint.project.as_ref()).is_some()))
        .map(|(uid, sprint)| {
            if sprint.deleted {
                return (
                    *uid,
                    c::Sprint {
                        deleted: true,
                        ..c::Sprint::default()
                    },
                );
            }
            let fields = SPRINT_COLUMNS
                .iter()
                .filter_map(|(field, default)| {
                    let value = sprint
                        .fields
                        .get(*field)
                        .cloned()
                        .unwrap_or_else(|| default.map_or(Value::Null, |value| Value::String(value.to_owned())));
                    (!value.is_null()).then(|| ((*field).to_owned(), value))
                })
                .collect();
            (
                *uid,
                c::Sprint {
                    exists: true,
                    project: sprint.project.clone(),
                    seq: sprint.seq,
                    fields,
                    deleted: false,
                    created_at: state.sprint_created_at.get(uid).copied(),
                    external_id: sprint.external_id.clone(),
                    provisional: sprint
                        .seq
                        .filter(|_| sprint_losers.contains(uid))
                        .map(|seq| format!("{seq}~{}", uid.suffix4())),
                },
            )
        })
        .collect::<BTreeMap<_, _>>();

    let dated = |definitions: &BTreeMap<EntityUid, Definition>, created: &BTreeMap<EntityUid, (Hlc, u64)>| {
        definitions
            .iter()
            .filter_map(|(uid, definition)| {
                let value = definition.value.as_ref()?;
                let project = value.get("project").and_then(Value::as_str)?;
                project_of(Some(&project.to_owned()))?;
                Some((
                    *uid,
                    c::Dated {
                        project: project.to_owned(),
                        created_at: created.get(uid).map_or(definition.at, |(_, at)| *at),
                        updated_at: definition.at,
                    },
                ))
            })
            .collect::<BTreeMap<_, _>>()
    };
    let view_rows = dated(&state.views, &state.view_created);
    let recur_rows = dated(&state.recurrences, &state.recurrence_created)
        .into_iter()
        .filter(|(uid, _)| {
            // A rule whose parent issue has not arrived is pending: it has no row yet.
            state
                .recurrence(*uid)
                .and_then(|definition| definition.get("parent"))
                .and_then(Value::as_str)
                .is_none_or(|parent| parent.parse::<EntityUid>().is_ok_and(|parent| existing_issues.contains(&parent)))
        })
        .collect::<BTreeMap<_, _>>();

    let mut project_rows = BTreeMap::new();
    for (uid, key) in &project_keys {
        let statuses = state.project_name_rows(*uid, NameKind::Status);
        let priorities = state.project_name_rows(*uid, NameKind::Priority);
        let issue_types = state.project_name_rows(*uid, NameKind::IssueType);
        let logical = state.project_field(*uid, "key").and_then(Value::as_str).unwrap_or_default();
        let project = uid.to_string();
        let next_seq = state
            .issues
            .iter()
            .filter(|(issue_uid, issue)| existing_issues.contains(issue_uid) && issue.project.as_deref() == Some(project.as_str()))
            .filter_map(|(issue_uid, _)| state.issue_max_claimed_seq.get(issue_uid).copied())
            .max()
            .map_or(1, |seq| seq.saturating_add(1));
        project_rows.insert(
            *uid,
            c::ProjectRow {
                key: key.clone(),
                name: state.project_field(*uid, "name").and_then(Value::as_str).unwrap_or(logical).to_owned(),
                created_at: state.project_created_at.get(uid).map(|(_, at)| *at),
                next_seq,
                transitions: transition_rows(state.project_field(*uid, "transitions")),
                required_fields: required_rows(state.project_field(*uid, "required_fields"), &issue_types),
                issue_type_aliases: type_alias_rows(state.project_field(*uid, "issue_type_aliases"), &issue_types),
                statuses,
                priorities,
                issue_types,
            },
        );
    }

    let owners = alias_owners(state, &project_keys);
    let project_aliases = owners
        .iter()
        .map(|(alias, (project, clock))| {
            (
                alias.clone(),
                c::ProjectAlias {
                    project: *project,
                    created_at: clock.wall_ms,
                },
            )
        })
        .collect();
    let mut issue_key_aliases = BTreeMap::new();
    for (alias, (project, _)) in &owners {
        let project = project.to_string();
        for uid in &existing_issues {
            let issue = &state.issues[uid];
            if issue.project.as_deref() == Some(project.as_str())
                && !losers.contains(uid)
                && let Some(seq) = issue.seq
            {
                issue_key_aliases.insert(format!("{alias}-{seq}"), *uid);
            }
        }
    }

    for (alias, uid) in state.rekey_aliases() {
        if existing_issues.contains(&uid) {
            issue_key_aliases.entry(alias).or_insert(uid);
        }
    }

    let mut occurrence_rows = BTreeMap::new();
    for ((rule, date), candidates) in &state.occurrences {
        if !recur_rows.contains_key(rule) {
            continue;
        }
        let winner = candidates
            .iter()
            .filter(|(issue, _)| existing_issues.contains(issue))
            .min_by_key(|(issue, (clock, _))| (*clock, **issue));
        if let Some((issue, (_, seq))) = winner {
            occurrence_rows.insert(format!("{rule}/{date}"), (*issue, seq.or_else(|| state.issues[issue].seq)));
        }
    }

    let label_rows = existing_issues
        .iter()
        .filter_map(|uid| {
            let labels = state.labels.get(uid)?.values();
            (!labels.is_empty()).then_some((*uid, labels))
        })
        .collect();
    let mut link_rows = BTreeSet::new();
    for (source, links) in &state.links {
        if !existing_issues.contains(source) {
            continue;
        }
        for (link_type, target) in links.values() {
            if target != *source && existing_issues.contains(&target) {
                link_rows.insert((database_link_type(&link_type).to_owned(), *source, target));
            }
        }
    }
    let link_external_ids = link_rows
        .iter()
        .filter_map(|(db_type, source, target)| {
            let (_, _, external_id) = state
                .link_adds
                .get(&(*source, *target))?
                .iter()
                .filter(|(_, (link_type, ..))| database_link_type(link_type) == db_type)
                .map(|(tag, (_, clock, external_id))| (*clock, *tag, external_id))
                .min_by_key(|(clock, tag, _)| (*clock, *tag))?;
            Some((format!("{db_type}/{source}/{target}"), external_id.clone()?))
        })
        .collect();
    let member_rows = state
        .sprint_members
        .iter()
        .filter(|(sprint, _)| sprints.get(sprint).is_some_and(|sprint| !sprint.deleted))
        .filter_map(|(sprint, members)| {
            let members = members
                .values()
                .into_iter()
                .filter(|issue| existing_issues.contains(issue))
                .collect::<BTreeSet<_>>();
            (!members.is_empty()).then_some((*sprint, members))
        })
        .collect();

    let canonical = c::State {
        label_rows,
        link_rows,
        link_external_ids,
        member_rows,
        issues,
        labels: state.labels.iter().map(|(uid, labels)| (*uid, labels.values())).collect(),
        comments,
        links: state.links.iter().map(|(uid, links)| (*uid, links.values())).collect(),
        sprints,
        sprint_members: state.sprint_members.iter().map(|(uid, members)| (*uid, members.values())).collect(),
        // Only definitions that have a row: a definition without a project (or whose project or
        // parent has not arrived) is not materialized.
        views: state
            .views
            .iter()
            .filter(|(uid, _)| view_rows.contains_key(uid))
            .filter_map(|(uid, definition)| Some((*uid, definition.value.clone()?)))
            .collect(),
        recurrences: state
            .recurrences
            .iter()
            .filter(|(uid, _)| recur_rows.contains_key(uid))
            .filter_map(|(uid, definition)| Some((*uid, definition.value.clone()?)))
            .collect(),
        occurrences: state
            .occurrences
            .iter()
            .filter_map(|((rule, date), candidates)| winner_for_occurrences(candidates).map(|(winner, _)| (format!("{rule}/{date}"), winner)))
            .collect(),
        duplicate_occurrences: state
            .duplicate_occurrences()
            .into_iter()
            .map(|duplicate| c::Duplicate {
                rule: duplicate.rule,
                date: duplicate.date,
                winner: duplicate.winner,
                duplicate: duplicate.duplicate,
            })
            .collect(),
        projects: state
            .projects
            .iter()
            .map(|(uid, fields)| {
                (
                    *uid,
                    fields
                        .iter()
                        .filter(|(field, _)| !field.starts_with('$'))
                        .map(|(field, value)| (field.clone(), value.clone()))
                        .collect(),
                )
            })
            .collect(),
        view_rows,
        recur_rows,
        project_rows,
        project_aliases,
        issue_key_aliases,
        occurrence_rows,
    };
    c::to_json(&canonical)
}
