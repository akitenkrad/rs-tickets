//! The Planning backlog's in-memory search, grouping, and display rows.

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use jiff::civil::Date;

use crate::store::query::ListIssue;

use super::app::{Key, split_row_key};

#[derive(Clone, Copy, Default)]
pub(crate) enum Sort {
    Priority,
    #[default]
    Due,
    Points,
    Key,
}

impl Sort {
    fn next(self) -> Self {
        match self {
            Self::Priority => Self::Due,
            Self::Due => Self::Points,
            Self::Points => Self::Key,
            Self::Key => Self::Priority,
        }
    }

    fn compare(self, left: &ListIssue, right: &ListIssue) -> Ordering {
        let due = || (left.due.is_none(), &left.due).cmp(&(right.due.is_none(), &right.due));
        match self {
            Self::Priority => (left.priority_position.is_none(), left.priority_position)
                .cmp(&(right.priority_position.is_none(), right.priority_position))
                .then_with(due),
            Self::Due => due(),
            Self::Points => (left.story_points.is_none(), left.story_points)
                .partial_cmp(&(right.story_points.is_none(), right.story_points))
                .unwrap_or(Ordering::Equal),
            Self::Key => Ordering::Equal,
        }
        .then_with(|| left.key.cmp(&right.key))
    }
}

struct Entry {
    issue: ListIssue,
    key: String,
    summary: String,
    kind: String,
    status: String,
    priority: Option<String>,
    labels: Vec<String>,
    parent_key: Option<String>,
    group: Option<String>,
    store: Option<String>,
    parent_summary: Option<String>,
    due: Option<Date>,
}

impl Entry {
    fn new(issue: ListIssue, parents: &HashMap<String, String>, current_store: Option<&str>) -> Self {
        let (prefix, _) = split_row_key(&issue.key);
        Self {
            group: issue.parent.clone().or_else(|| prefix.map(|name| format!("{name}:"))),
            store: prefix.or(current_store).map(str::to_lowercase),
            key: issue.key.to_lowercase(),
            summary: issue.summary.to_lowercase(),
            kind: issue.issue_type.to_lowercase(),
            status: issue.status.to_lowercase(),
            priority: issue.priority.as_ref().map(|value| value.to_lowercase()),
            labels: issue.labels.iter().map(|label| label.to_lowercase()).collect(),
            parent_key: issue.parent.as_ref().map(|key| key.to_lowercase()),
            parent_summary: issue.parent.as_ref().and_then(|key| parents.get(key)).map(|value| value.to_lowercase()),
            due: issue.due.as_deref().and_then(crate::time::parse_date),
            issue,
        }
    }
}

enum Condition {
    Text(String),
    Type(String),
    Store(String),
    Status(String),
    Priority(String),
    NoPriority,
    Label(String),
    Parent(String),
    ParentNumber(String),
    NoParent,
    Overdue(Date),
    NoDue,
    DueBy(Date),
}

impl Condition {
    fn parse(token: String, today: Date) -> Option<Self> {
        let Some((field, value)) = token.split_once(':') else {
            return Some(Self::Text(token));
        };
        let contains = match field {
            "type" => Self::Type,
            "store" => Self::Store,
            "status" => Self::Status,
            "priority" if value == "none" => return Some(Self::NoPriority),
            "priority" => Self::Priority,
            "label" => Self::Label,
            "parent" if value == "none" => return Some(Self::NoParent),
            "parent" if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) => {
                return Some(Self::ParentNumber(value.trim_start_matches('0').to_owned()));
            }
            "parent" => Self::Parent,
            "due" => {
                return match value {
                    "overdue" => Some(Self::Overdue(today)),
                    "none" => Some(Self::NoDue),
                    _ => {
                        let (number, multiplier) = value
                            .strip_suffix('d')
                            .map(|number| (number, 1))
                            .or_else(|| value.strip_suffix('w').map(|number| (number, 7)))?;
                        if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                            return None;
                        }
                        let days = number.parse::<i64>().ok()?.checked_mul(multiplier)?;
                        Some(Self::DueBy(crate::time::saturating_add_days(today, days)))
                    }
                };
            }
            _ => return Some(Self::Text(token)),
        };
        (!value.is_empty()).then(|| contains(value.to_owned()))
    }

    fn matches(&self, entry: &Entry) -> bool {
        let parent_contains = |value: &str| {
            entry.parent_key.as_ref().is_some_and(|key| key.contains(value))
                || entry.parent_summary.as_ref().is_some_and(|summary| summary.contains(value))
        };
        let label_contains = |value: &str| entry.labels.iter().any(|label| label.contains(value));
        match self {
            Self::Text(value) => entry.key.contains(value) || entry.summary.contains(value) || label_contains(value) || parent_contains(value),
            Self::Store(value) => entry.store.as_ref() == Some(value),
            Self::Type(value) => entry.kind.contains(value),
            Self::Status(value) => entry.status.contains(value),
            Self::Priority(value) => entry.priority.as_ref().is_some_and(|priority| priority.contains(value)),
            Self::NoPriority => entry.priority.is_none(),
            Self::Label(value) => label_contains(value),
            Self::Parent(value) => parent_contains(value),
            Self::ParentNumber(value) => entry
                .parent_key
                .as_ref()
                .and_then(|key| key.rsplit_once('-'))
                .is_some_and(|(_, number)| number.trim_start_matches('0') == value),
            Self::NoParent => entry.parent_key.is_none(),
            Self::Overdue(today) => entry.due.is_some_and(|due| due < *today),
            Self::NoDue => entry.due.is_none(),
            Self::DueBy(limit) => entry.due.is_some_and(|due| due <= *limit),
        }
    }
}

#[derive(Default)]
struct Search {
    conditions: Vec<Condition>,
    ignored: usize,
}

impl Search {
    fn parse(query: &str, today: Date) -> Self {
        let mut search = Self::default();
        let mut quoted = false;
        let mut token = String::new();
        for character in query.chars() {
            match character {
                '"' => quoted = !quoted,
                character if character.is_whitespace() && !quoted => {
                    search.add_token(&mut token, today);
                }
                character => token.push(character),
            }
        }
        search.add_token(&mut token, today);
        search
    }

    fn add_token(&mut self, token: &mut String, today: Date) {
        if !token.is_empty() {
            if let Some(condition) = Condition::parse(token.to_lowercase(), today) {
                self.conditions.push(condition);
            } else {
                self.ignored += 1;
            }
            token.clear();
        }
    }

    fn matches(&self, entry: &Entry) -> bool {
        self.conditions.iter().all(|condition| condition.matches(entry))
    }
}

struct Group {
    parent: Option<String>,
    issues: Vec<usize>,
    overdue: usize,
}

#[derive(Clone, Copy)]
enum Row {
    Group(usize),
    Issue(usize),
}

pub(crate) enum BacklogRow<'a> {
    Group {
        parent: Option<&'a str>,
        ledger: Option<&'a str>,
        summary: Option<&'a str>,
        count: usize,
        overdue: usize,
        open: bool,
        hidden_marks: usize,
    },
    Issue(&'a ListIssue),
}

enum Selection {
    Group(Option<String>),
    Issue(String, Option<String>),
}

struct SearchEdit {
    filter: String,
    selection: Option<Selection>,
    cursor: usize,
}

pub(crate) struct Backlog {
    entries: Vec<Entry>,
    parents: HashMap<String, String>,
    default_open: HashMap<Option<String>, bool>,
    open_overrides: HashMap<Option<String>, bool>,
    groups: Vec<Group>,
    matches: Vec<usize>,
    rows: Vec<Row>,
    cursor: usize,
    group_by_parent: bool,
    sort: Sort,
    filter: String,
    search: Search,
    edit: Option<SearchEdit>,
}

impl Default for Backlog {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            parents: HashMap::new(),
            default_open: HashMap::new(),
            open_overrides: HashMap::new(),
            groups: Vec::new(),
            matches: Vec::new(),
            rows: Vec::new(),
            cursor: 0,
            group_by_parent: true,
            sort: Sort::default(),
            filter: String::new(),
            search: Search::default(),
            edit: None,
        }
    }
}

impl Backlog {
    pub(crate) fn replace(&mut self, issues: Vec<ListIssue>, parents: HashMap<String, String>, today: Date, store: Option<&str>) {
        let selection = self.selection();
        self.entries = issues.into_iter().map(|issue| Entry::new(issue, &parents, store)).collect();
        self.parents = parents;
        // Keep groups opened by an earlier due date open across reloads.
        for entry in &self.entries {
            let open = self.default_open.entry(entry.group.clone()).or_default();
            *open |= entry.group.as_deref().is_some_and(|key| key.ends_with(':')) || matches!(entry.issue.due_state, "overdue" | "today" | "soon");
        }
        self.search = Search::parse(&self.filter, today);
        self.sort_entries();
        self.rebuild(selection, true);
    }

    pub(crate) fn clear_ledger(&mut self) {
        self.entries.clear();
        self.parents.clear();
        self.default_open.clear();
        self.open_overrides.clear();
        self.groups.clear();
        self.matches.clear();
        self.rows.clear();
        self.cursor = 0;
    }

    pub(crate) fn all(&self) -> impl ExactSizeIterator<Item = &ListIssue> {
        self.entries.iter().map(|entry| &entry.issue)
    }

    pub(crate) fn matching(&self) -> impl ExactSizeIterator<Item = &ListIssue> {
        self.matches.iter().map(|&index| &self.entries[index].issue)
    }

    pub(crate) fn row(&self, index: usize, marks: &BTreeSet<String>) -> Option<BacklogRow<'_>> {
        Some(match *self.rows.get(index)? {
            Row::Issue(index) => BacklogRow::Issue(&self.entries[index].issue),
            Row::Group(index) => {
                let group = &self.groups[index];
                let entry = &self.entries[group.issues[0]];
                let parent = entry.issue.parent.as_deref();
                let open = self.group_open(&group.parent);
                BacklogRow::Group {
                    parent,
                    ledger: split_row_key(&entry.issue.key).0,
                    summary: parent.and_then(|key| self.parents.get(key)).map(String::as_str),
                    count: group.issues.len(),
                    overdue: group.overdue,
                    open,
                    hidden_marks: if open {
                        0
                    } else {
                        group
                            .issues
                            .iter()
                            .filter(|&&index| marks.contains(&self.entries[index].issue.key))
                            .count()
                    },
                }
            }
        })
    }

    pub(crate) fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    pub(crate) fn set_cursor(&mut self, cursor: usize) {
        self.cursor = cursor;
    }

    pub(crate) fn selected_issue(&self) -> Option<&ListIssue> {
        match *self.rows.get(self.cursor)? {
            Row::Issue(index) => Some(&self.entries[index].issue),
            Row::Group(_) => None,
        }
    }

    fn selection(&self) -> Option<Selection> {
        Some(match *self.rows.get(self.cursor)? {
            Row::Issue(index) => {
                let entry = &self.entries[index];
                Selection::Issue(entry.issue.key.clone(), entry.group.clone())
            }
            Row::Group(index) => Selection::Group(self.groups[index].parent.clone()),
        })
    }

    pub(crate) fn select_issue(&mut self, key: &str) -> bool {
        let Some(entry) = self
            .matches
            .iter()
            .map(|&index| &self.entries[index])
            .find(|entry| entry.issue.key == key)
        else {
            return false;
        };
        self.rebuild(Some(Selection::Issue(entry.issue.key.clone(), entry.group.clone())), true);
        true
    }

    pub(crate) fn grouped(&self) -> bool {
        self.group_by_parent && self.entries.iter().any(|entry| entry.group.is_some())
    }

    pub(crate) fn toggle_grouping(&mut self) {
        let selection = self.selection();
        self.group_by_parent = !self.group_by_parent;
        self.rebuild(selection, true);
    }

    /// Returns whether the cursor is on a group, even when search forces it open.
    pub(crate) fn toggle_selected_group(&mut self) -> bool {
        let Some(&Row::Group(index)) = self.rows.get(self.cursor) else {
            return false;
        };
        if !self.filtered() {
            let parent = self.groups[index].parent.clone();
            self.open_overrides.insert(parent.clone(), !self.group_open(&parent));
            self.rebuild(Some(Selection::Group(parent)), false);
        }
        true
    }

    pub(crate) fn set_all_open(&mut self, open: bool) {
        if self.grouped() && !self.filtered() {
            let selection = self.selection();
            self.open_overrides.extend(self.default_open.keys().map(|key| (key.clone(), open)));
            self.rebuild(selection, false);
        }
    }

    pub(crate) fn sort(&self) -> Sort {
        self.sort
    }

    pub(crate) fn cycle_sort(&mut self) {
        let selection = self.selection();
        self.sort = self.sort.next();
        self.sort_entries();
        self.rebuild(selection, false);
    }

    fn sort_entries(&mut self) {
        self.entries.sort_by(|left, right| self.sort.compare(&left.issue, &right.issue));
    }

    pub(crate) fn filter(&self) -> &str {
        &self.filter
    }

    pub(crate) fn filtered(&self) -> bool {
        !self.filter.trim().is_empty()
    }

    pub(crate) fn ignored_conditions(&self) -> usize {
        self.search.ignored
    }

    pub(crate) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    pub(crate) fn begin_search(&mut self) {
        self.edit = Some(SearchEdit {
            filter: self.filter.clone(),
            selection: self.selection(),
            cursor: self.cursor,
        });
    }

    pub(crate) fn handle_search_key(&mut self, key: Key, today: Date) {
        match key {
            Key::Enter => self.edit = None,
            Key::Esc => {
                if let Some(edit) = self.edit.take() {
                    self.filter = edit.filter;
                    self.cursor = edit.cursor;
                    self.search = Search::parse(&self.filter, today);
                    self.rebuild(edit.selection, false);
                }
            }
            Key::Char(_) | Key::Backspace => {
                if let Key::Char(character) = key {
                    self.filter.push(character);
                } else {
                    self.filter.pop();
                }
                self.search = Search::parse(&self.filter, today);
                self.rebuild(self.selection(), false);
            }
            _ => {}
        }
    }

    pub(crate) fn clear_filter(&mut self) {
        self.filter.clear();
        self.search = Search::default();
        self.rebuild(self.selection(), false);
    }

    fn group_open(&self, parent: &Option<String>) -> bool {
        self.filtered()
            || self
                .open_overrides
                .get(parent)
                .or_else(|| self.default_open.get(parent))
                .copied()
                .unwrap_or(false)
    }

    fn rebuild(&mut self, selection: Option<Selection>, reveal_issue: bool) {
        self.matches.clear();
        self.rows.clear();
        self.groups.clear();

        let matching = self.entries.iter().enumerate().filter(|(_, entry)| self.search.matches(entry));
        if self.grouped() {
            let mut positions = HashMap::new();
            for (index, entry) in matching {
                let parent = entry.group.as_deref();
                let position = *positions.entry(parent).or_insert_with(|| {
                    let position = self.groups.len();
                    self.groups.push(Group {
                        parent: entry.group.clone(),
                        issues: Vec::new(),
                        overdue: 0,
                    });
                    position
                });
                let group = &mut self.groups[position];
                group.issues.push(index);
                group.overdue += usize::from(entry.issue.due_state == "overdue");
            }
            // No-parent groups come last. Preserve the first-issue order within each set.
            self.groups
                .sort_by_key(|group| group.parent.as_deref().is_none_or(|parent| parent.ends_with(':')));
            if reveal_issue && let Some(Selection::Issue(key, _)) = &selection {
                for group in &self.groups {
                    if !self.group_open(&group.parent) && group.issues.iter().any(|&index| self.entries[index].issue.key == *key) {
                        self.open_overrides.insert(group.parent.clone(), true);
                        break;
                    }
                }
            }
            for (index, group) in self.groups.iter().enumerate() {
                self.rows.push(Row::Group(index));
                self.matches.extend(group.issues.iter().copied());
                if self.group_open(&group.parent) {
                    self.rows.extend(group.issues.iter().copied().map(Row::Issue));
                }
            }
        } else {
            self.matches.extend(matching.map(|(index, _)| index));
            self.rows.extend(self.matches.iter().copied().map(Row::Issue));
        }
        self.restore_selection(selection);
    }

    fn restore_selection(&mut self, selection: Option<Selection>) {
        let group_position = |parent: &Option<String>| {
            self.rows
                .iter()
                .position(|row| matches!(row, Row::Group(index) if self.groups[*index].parent == *parent))
        };
        self.cursor = match selection {
            Some(Selection::Group(parent)) => group_position(&parent),
            Some(Selection::Issue(key, parent)) => {
                let position = self
                    .rows
                    .iter()
                    .position(|row| matches!(row, Row::Issue(index) if self.entries[*index].issue.key == key));
                position.or_else(|| self.matching().any(|issue| issue.key == key).then(|| group_position(&parent)).flatten())
            }
            None => None,
        }
        .unwrap_or_else(|| self.cursor.min(self.rows.len().saturating_sub(1)));
    }
}
