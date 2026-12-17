//! Shared saved-view model and JQL generation used by the CLI and TUI.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use rusqlite::params_from_iter;
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};
use crate::store::Store;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DueFilter {
    #[default]
    All,
    Overdue,
    WithinSevenDays,
    None,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct ListFilter {
    #[serde(rename = "types")]
    pub issue_types: BTreeSet<String>,
    pub statuses: BTreeSet<String>,
    pub priorities: BTreeSet<String>,
    pub priority_none: bool,
    pub labels: BTreeSet<String>,
    pub due: DueFilter,
    pub text: String,
}

impl ListFilter {
    pub fn is_empty(&self) -> bool {
        self.issue_types.is_empty()
            && self.statuses.is_empty()
            && self.priorities.is_empty()
            && !self.priority_none
            && self.labels.is_empty()
            && self.due == DueFilter::All
            && self.text.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ListSortField {
    Due,
    Start,
    Priority,
    Status,
    IssueType,
    Updated,
    Created,
    Key,
    Summary,
}

impl ListSortField {
    pub const ALL: [Self; 9] = [
        Self::Due,
        Self::Start,
        Self::Priority,
        Self::Status,
        Self::IssueType,
        Self::Updated,
        Self::Created,
        Self::Key,
        Self::Summary,
    ];

    pub fn default_descending(self) -> bool {
        matches!(self, Self::Priority | Self::Updated | Self::Created)
    }

    pub fn default_direction(self) -> SortDirection {
        if self.default_descending() {
            SortDirection::Desc
        } else {
            SortDirection::Asc
        }
    }

    pub fn jql_name(self) -> &'static str {
        match self {
            Self::Due => "due",
            Self::Start => "start",
            Self::Priority => "priority",
            Self::Status => "status",
            Self::IssueType => "issuetype",
            Self::Updated => "updated",
            Self::Created => "created",
            Self::Key => "key",
            Self::Summary => "summary",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.jql_name().eq_ignore_ascii_case(value))
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    pub fn toggle(self) -> Self {
        match self {
            Self::Asc => Self::Desc,
            Self::Desc => Self::Asc,
        }
    }

    pub fn arrow(self) -> &'static str {
        match self {
            Self::Asc => "↑",
            Self::Desc => "↓",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ListSort {
    #[default]
    Default,
    Custom {
        field: ListSortField,
        direction: SortDirection,
    },
}

impl ListSort {
    pub fn order_by(self) -> Option<String> {
        Option::<ViewSort>::from(self).map(ViewSort::order_by)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ViewSort {
    pub key: ListSortField,
    pub descending: bool,
}

impl ViewSort {
    pub fn parse(value: &str) -> AppResult<Self> {
        let (key, direction) = value.split_once(':').map_or((value, None), |(key, direction)| (key, Some(direction)));
        let key = ListSortField::parse(key).ok_or_else(|| AppError::Invalid(format!("unknown view sort key {key}")))?;
        let descending = match direction {
            None => key.default_descending(),
            Some(value) if value.eq_ignore_ascii_case("asc") => false,
            Some(value) if value.eq_ignore_ascii_case("desc") => true,
            Some(value) => return Err(AppError::Invalid(format!("view sort direction must be asc or desc, not {value}"))),
        };
        Ok(Self { key, descending })
    }

    pub fn order_by(self) -> String {
        let direction = if self.descending { "DESC" } else { "ASC" };
        let mut orders = vec![format!("{} {direction}", self.key.jql_name())];
        for (key, descending) in [
            (ListSortField::Due, false),
            (ListSortField::Priority, true),
            (ListSortField::Created, true),
        ] {
            if key != self.key {
                orders.push(format!("{} {}", key.jql_name(), if descending { "DESC" } else { "ASC" }));
            }
        }
        orders.join(", ")
    }
}

impl From<ViewSort> for ListSort {
    fn from(value: ViewSort) -> Self {
        Self::Custom {
            field: value.key,
            direction: if value.descending { SortDirection::Desc } else { SortDirection::Asc },
        }
    }
}

impl From<ListSort> for Option<ViewSort> {
    fn from(value: ListSort) -> Self {
        match value {
            ListSort::Default => None,
            ListSort::Custom { field, direction } => Some(ViewSort {
                key: field,
                descending: direction == SortDirection::Desc,
            }),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ViewDefinition {
    pub version: u32,
    pub query: Option<String>,
    pub filter: ListFilter,
    pub sort: Option<ViewSort>,
    pub show_done: bool,
    pub backlog: bool,
}

impl ViewDefinition {
    pub fn cli(query: String, sort: Option<ViewSort>, show_done: bool, backlog: bool) -> Self {
        Self {
            version: 1,
            query: Some(query),
            filter: ListFilter::default(),
            sort,
            show_done,
            backlog,
        }
    }

    pub fn validate(&self) -> AppResult<()> {
        if self.version != 1 {
            return Err(AppError::Invalid(format!("unsupported view definition version {}", self.version)));
        }
        if let Some(query) = &self.query {
            crate::query::parse(query)?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedView {
    pub jql: String,
    pub warnings: Vec<String>,
    pub filter: ListFilter,
}

/// Resolves names in a view and produces the one JQL string used by both front ends.
pub fn view_jql(store: &Store, project: &str, definition: &ViewDefinition, additional_jql: Option<&str>, today: Date) -> AppResult<ResolvedView> {
    definition.validate()?;
    let project = store.resolve_project_key(project)?;
    let (filter, warnings) = resolve_filter(store, &project, &definition.filter)?;
    let includes_done_status = filter_includes_done_status(store, &project, &filter)?;
    let matching_keys = matching_keys(store, &filter.text)?;
    let type_subtree_keys = type_subtree_keys(store, &project, &filter.issue_types)?;
    let mut clauses = vec![format!("project = {}", quote_if_needed(&project))];
    if definition.backlog {
        clauses.push("sprint is EMPTY".to_owned());
    }
    if !definition.show_done && !includes_done_status {
        clauses.push("statusCategory != Done".to_owned());
    }
    if !filter.is_empty() {
        clauses.push(filter_jql(&filter, today, &matching_keys, &type_subtree_keys));
    }
    let base = definition.query.as_deref().unwrap_or("");
    let order = definition.sort.map(ViewSort::order_by);
    let view_jql = crate::query::compose(base, Some(&clauses.join(" AND ")), order.as_deref())?;
    let jql = match additional_jql.filter(|value| !value.trim().is_empty()) {
        Some(additional) => crate::query::combine_and(&view_jql, additional, order.as_deref())?,
        None => view_jql,
    };
    Ok(ResolvedView { jql, warnings, filter })
}

pub(crate) fn filter_includes_done_status(store: &Store, project: &str, filter: &ListFilter) -> AppResult<bool> {
    if filter.statuses.is_empty() {
        return Ok(false);
    }
    Ok(store
        .project(project)?
        .statuses
        .iter()
        .any(|status| status.category == "done" && filter.statuses.contains(&status.name)))
}

pub fn summary(definition: &ViewDefinition) -> String {
    let mut parts = Vec::new();
    if let Some(query) = definition.query.as_deref().filter(|query| !query.is_empty()) {
        parts.push(query.to_owned());
    }
    if !definition.filter.issue_types.is_empty() {
        parts.push(format!("type={}", join(&definition.filter.issue_types)));
    }
    if !definition.filter.statuses.is_empty() {
        parts.push(format!("status={}", join(&definition.filter.statuses)));
    }
    if !definition.filter.priorities.is_empty() {
        parts.push(format!("priority={}", join(&definition.filter.priorities)));
    }
    if !definition.filter.labels.is_empty() {
        parts.push(format!("labels={}", join(&definition.filter.labels)));
    }
    if let Some(sort) = definition.sort {
        parts.push(format!("{} {}", sort.key.jql_name(), if sort.descending { "desc" } else { "asc" }));
    }
    if definition.backlog {
        parts.push("backlog".to_owned());
    }
    if definition.show_done {
        parts.push("done".to_owned());
    }
    if parts.is_empty() { "—".to_owned() } else { parts.join(" · ") }
}

fn resolve_filter(store: &Store, project: &str, filter: &ListFilter) -> AppResult<(ListFilter, Vec<String>)> {
    let project_view = store.project(project)?;
    let current_types = project_view.issue_types.iter().map(|value| value.name.clone()).collect::<BTreeSet<_>>();
    let aliases = project_view
        .issue_types
        .iter()
        .flat_map(|value| value.aliases.iter().map(move |alias| (alias.clone(), value.name.clone())))
        .collect::<BTreeMap<_, _>>();
    let current_statuses = project_view.statuses.iter().map(|value| value.name.clone()).collect::<BTreeSet<_>>();
    let current_priorities = project_view
        .priorities
        .iter()
        .map(|value| (value.name.to_ascii_lowercase(), value.name.clone()))
        .collect::<BTreeMap<_, _>>();
    let mut resolved = filter.clone();
    let mut warnings = Vec::new();
    resolved.issue_types.clear();
    for name in &filter.issue_types {
        if current_types.contains(name) {
            resolved.issue_types.insert(name.clone());
        } else if let Some(current) = aliases.get(name) {
            resolved.issue_types.insert(current.clone());
        } else {
            warnings.push(format!("view dropped unknown issue type {name}"));
        }
    }
    resolved.statuses.retain(|name| {
        let keep = current_statuses.contains(name);
        if !keep {
            warnings.push(format!("view dropped unknown status {name}"));
        }
        keep
    });
    resolved.priorities.clear();
    for name in &filter.priorities {
        if let Some(current) = current_priorities.get(&name.to_ascii_lowercase()) {
            resolved.priorities.insert(current.clone());
        } else {
            warnings.push(format!("view dropped unknown priority {name}"));
        }
    }
    Ok((resolved, warnings))
}

fn filter_jql(filter: &ListFilter, today: Date, matching_keys: &BTreeSet<String>, type_subtree_keys: &BTreeSet<String>) -> String {
    let mut clauses = Vec::new();
    if !filter.issue_types.is_empty() {
        clauses.push(if type_subtree_keys.is_empty() {
            "key = \"__RS_TICKETS_NO_TYPE_SUBTREE_MATCH__\"".to_owned()
        } else {
            set_clause("key", type_subtree_keys)
        });
    }
    push_set_clause(&mut clauses, "status", &filter.statuses);
    if !filter.priorities.is_empty() || filter.priority_none {
        let priorities = (!filter.priorities.is_empty()).then(|| set_clause("priority", &filter.priorities));
        let empty = filter.priority_none.then_some("priority is EMPTY".to_owned());
        clauses.push(match (priorities, empty) {
            (Some(values), Some(empty)) => format!("({values} OR {empty})"),
            (Some(values), None) => values,
            (None, Some(empty)) => empty,
            (None, None) => unreachable!("priority condition was checked"),
        });
    }
    push_set_clause(&mut clauses, "labels", &filter.labels);
    match filter.due {
        DueFilter::All => {}
        DueFilter::Overdue => clauses.push(format!("due < \"{today}\" AND statusCategory != Done")),
        DueFilter::WithinSevenDays => {
            let end = crate::time::saturating_add_days(today, 7);
            clauses.push(format!("due >= \"{today}\" AND due <= \"{end}\""));
        }
        DueFilter::None => clauses.push("due is EMPTY".to_owned()),
    }
    if !filter.text.is_empty() {
        let summary = format!("summary ~ \"{}\"", escape_query_string(&filter.text));
        clauses.push(if matching_keys.is_empty() {
            summary
        } else {
            format!("({} OR {summary})", set_clause("key", matching_keys))
        });
    }
    clauses.join(" AND ")
}

fn type_subtree_keys(store: &Store, project: &str, issue_types: &BTreeSet<String>) -> AppResult<BTreeSet<String>> {
    if issue_types.is_empty() {
        return Ok(BTreeSet::new());
    }
    let placeholders = (0..issue_types.len()).map(|_| "?").collect::<Vec<_>>().join(", ");
    let sql = format!(
        "WITH RECURSIVE type_subtree(key, project_key) AS (
             SELECT issues.key, issues.project_key FROM issues
             JOIN issue_types ON issue_types.project_key = issues.project_key AND issue_types.name = issues.issue_type
             WHERE issues.project_key = ? AND issues.parent_key IS NULL AND issue_types.hierarchy = 1
               AND issues.issue_type IN ({placeholders})
             UNION ALL
             SELECT child.key, child.project_key FROM issues child
             JOIN type_subtree parent ON child.parent_key = parent.key AND child.project_key = parent.project_key
         ) SELECT key FROM type_subtree"
    );
    let parameters = std::iter::once(project.to_owned()).chain(issue_types.iter().cloned()).collect::<Vec<_>>();
    let mut statement = store.connection().prepare(&sql)?;
    Ok(statement
        .query_map(params_from_iter(parameters), |row| row.get(0))?
        .collect::<Result<BTreeSet<String>, _>>()?)
}

fn matching_keys(store: &Store, needle: &str) -> AppResult<BTreeSet<String>> {
    if needle.is_empty() {
        return Ok(BTreeSet::new());
    }
    let needle = needle.to_lowercase();
    Ok(store
        .list_issues("", None, false)?
        .issues
        .into_iter()
        .filter(|issue| issue.key.to_lowercase().contains(&needle))
        .map(|issue| issue.key)
        .collect())
}

fn push_set_clause(clauses: &mut Vec<String>, field: &str, values: &BTreeSet<String>) {
    if !values.is_empty() {
        clauses.push(set_clause(field, values));
    }
}

fn set_clause(field: &str, values: &BTreeSet<String>) -> String {
    let values = values
        .iter()
        .map(|value| format!("\"{}\"", escape_query_string(value)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{field} in ({values})")
}

fn escape_query_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn quote_if_needed(value: &str) -> String {
    if value.chars().all(|character| character.is_ascii_alphanumeric() || character == '_') {
        value.to_owned()
    } else {
        format!("\"{}\"", escape_query_string(value))
    }
}

fn join(values: &BTreeSet<String>) -> String {
    values.iter().cloned().collect::<Vec<_>>().join(",")
}
