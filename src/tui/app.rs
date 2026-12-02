//! TUI state and key handling, independent of drawing and terminal setup.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

use term_graphics::graphics::GraphicsPreference;

use crate::config;
use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::snapshot;
use crate::store::Store;
use crate::store::issues::{CreateIssueInput, EditIssueInput, IssueView};
use crate::store::query::{ListIssue, TreeView};

use super::editor::{CrosstermTerminalMode, Editor, ProcessEditor};

const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Tab,
    Backspace,
    Char(char),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Screen {
    List,
    Detail,
}

#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub key: String,
    pub project: String,
    pub issue_type: String,
    pub hierarchy: i64,
    pub parent: Option<String>,
    pub summary: String,
    pub status: String,
    pub category: String,
    pub pinned: bool,
    pub priority: Option<String>,
    pub due: Option<String>,
    pub due_state: &'static str,
    pub version: i64,
    pub depth: usize,
    pub expandable: bool,
    pub progress: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum DateField {
    Start,
    Due,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CreateField {
    Summary,
    Type,
    Parent,
    Start,
    Due,
}

impl CreateField {
    fn next(self) -> Self {
        match self {
            Self::Summary => Self::Type,
            Self::Type => Self::Parent,
            Self::Parent => Self::Start,
            Self::Start => Self::Due,
            Self::Due => Self::Summary,
        }
    }
}

pub(crate) enum Modal {
    Help,
    Status {
        key: String,
        version: i64,
        options: Vec<String>,
        selected: usize,
    },
    Dates {
        key: String,
        version: i64,
        start: String,
        due: String,
        field: DateField,
    },
    Search {
        value: String,
    },
    Create {
        project: String,
        issue_type: String,
        summary: String,
        parent: String,
        start: String,
        due: String,
        field: CreateField,
    },
}

pub struct App {
    store: Store,
    pub(crate) lang: Lang,
    pub(crate) graphics: GraphicsPreference,
    query: String,
    show_done: bool,
    tree: TreeView,
    rows: Vec<Row>,
    selected: Option<String>,
    expanded: BTreeSet<String>,
    screen: Screen,
    detail: Option<IssueView>,
    pub(crate) detail_scroll: u16,
    pub(crate) modal: Option<Modal>,
    status: Option<String>,
    quit: bool,
    revision: i64,
    last_revision_check: Instant,
    editor: Box<dyn Editor>,
}

impl App {
    pub fn open(database: &Path, jql: Option<String>, graphics: GraphicsPreference, lang: Lang) -> AppResult<Self> {
        Self::open_with_editor(
            database,
            jql,
            graphics,
            lang,
            Box::new(ProcessEditor::from_environment(CrosstermTerminalMode)),
        )
    }

    pub fn open_with_editor(
        database: &Path,
        jql: Option<String>,
        graphics: GraphicsPreference,
        lang: Lang,
        editor: Box<dyn Editor>,
    ) -> AppResult<Self> {
        let store = Store::open(database)?;
        let query = match jql.or(config::load(database)?.tui.default_jql) {
            Some(query) => query,
            None => default_query(&store)?,
        };
        let tree = store.issue_tree(&query, None, false)?;
        let revision = store.revision()?;
        let mut app = Self {
            store,
            lang,
            graphics,
            show_done: !has_done_filter(&query),
            query,
            tree,
            rows: Vec::new(),
            selected: None,
            expanded: BTreeSet::new(),
            screen: Screen::List,
            detail: None,
            detail_scroll: 0,
            modal: None,
            status: None,
            quit: false,
            revision,
            last_revision_check: Instant::now(),
            editor,
        };
        app.rebuild_rows();
        Ok(app)
    }

    pub fn handle_key(&mut self, key: Key) -> AppResult<()> {
        self.status = None;
        if self.modal.is_some() {
            return self.handle_modal(key);
        }
        match self.screen {
            Screen::List => self.handle_list_key(key),
            Screen::Detail => self.handle_detail_key(key),
        }
    }

    pub fn refresh_if_due(&mut self, now: Instant) -> AppResult<bool> {
        if now.saturating_duration_since(self.last_revision_check) < REFRESH_INTERVAL {
            return Ok(false);
        }
        self.last_revision_check = now;
        let revision = self.store.revision()?;
        if revision == self.revision {
            return Ok(false);
        }
        self.reload()?;
        Ok(true)
    }

    pub fn visible_keys(&self) -> Vec<&str> {
        self.rows.iter().map(|row| row.key.as_str()).collect()
    }

    pub fn selected_key(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    pub fn selected_summary(&self) -> Option<&str> {
        self.selected_row().map(|row| row.summary.as_str())
    }

    pub fn selected_status(&self) -> Option<&str> {
        self.selected_row().map(|row| row.status.as_str())
    }

    pub fn is_expanded(&self, key: &str) -> bool {
        self.expanded.contains(key)
    }

    pub fn is_detail(&self) -> bool {
        self.screen == Screen::Detail
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn status_message(&self) -> Option<&str> {
        self.status.as_deref()
    }

    pub fn revision(&self) -> i64 {
        self.revision
    }

    pub fn graphics_preference(&self) -> GraphicsPreference {
        self.graphics
    }

    pub fn shows_done(&self) -> bool {
        self.show_done
    }

    pub(crate) fn screen(&self) -> Screen {
        self.screen
    }

    pub(crate) fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub(crate) fn detail(&self) -> Option<&IssueView> {
        self.detail.as_ref()
    }

    fn handle_list_key(&mut self, key: Key) -> AppResult<()> {
        match key {
            Key::Up | Key::Char('k') => self.move_selection(-1),
            Key::Down | Key::Char('j') => self.move_selection(1),
            Key::Right | Key::Char('l') => self.expand_selected(),
            Key::Enter => self.enter_selected()?,
            Key::Left | Key::Char('h') => self.collapse_or_parent(),
            Key::Esc => {}
            Key::Char('s') => self.open_status()?,
            Key::Char('d') => self.open_dates()?,
            Key::Char('n') => self.open_create()?,
            Key::Char('/') => self.modal = Some(Modal::Search { value: String::new() }),
            Key::Char('x') => self.toggle_done()?,
            Key::Char('z') => {
                self.expanded.clear();
                self.rebuild_rows();
            }
            Key::Char('Z') => {
                self.expand_all();
                self.rebuild_rows();
            }
            Key::Char('r') => {
                self.reload()?;
                self.status = Some(i18n::tui_labels(self.lang).refreshed.to_owned());
            }
            Key::Char('?') => self.modal = Some(Modal::Help),
            Key::Char('q') => self.quit = true,
            _ => {}
        }
        Ok(())
    }

    fn handle_detail_key(&mut self, key: Key) -> AppResult<()> {
        match key {
            Key::Up | Key::Char('k') => self.detail_scroll = self.detail_scroll.saturating_sub(1),
            Key::Down | Key::Char('j') => self.detail_scroll = self.detail_scroll.saturating_add(1),
            Key::Left | Key::Char('h') | Key::Esc | Key::Char('q') => self.close_detail(),
            Key::Char('s') => self.open_status()?,
            Key::Char('d') => self.open_dates()?,
            Key::Char('e') => self.edit_description()?,
            Key::Char('c') => self.add_comment()?,
            Key::Char('r') => {
                self.reload()?;
                self.status = Some(i18n::tui_labels(self.lang).refreshed.to_owned());
            }
            Key::Char('?') => self.modal = Some(Modal::Help),
            _ => {}
        }
        Ok(())
    }

    fn handle_modal(&mut self, key: Key) -> AppResult<()> {
        let Some(mut modal) = self.modal.take() else { return Ok(()) };
        if key == Key::Esc {
            return Ok(());
        }
        let keep = match &mut modal {
            Modal::Help => key != Key::Char('q'),
            Modal::Status {
                key: issue_key,
                version,
                options,
                selected,
            } => match key {
                Key::Up | Key::Char('k') => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                Key::Down | Key::Char('j') => {
                    *selected = (*selected + 1).min(options.len().saturating_sub(1));
                    true
                }
                Key::Enter if !options.is_empty() => {
                    let result = self.store.transition_issue(issue_key, &options[*selected], Some(*version), "tui");
                    self.finish_write(result.map(|_| ()))?;
                    false
                }
                _ => true,
            },
            Modal::Dates {
                key: issue_key,
                version,
                start,
                due,
                field,
            } => match key {
                Key::Tab => {
                    *field = match field {
                        DateField::Start => DateField::Due,
                        DateField::Due => DateField::Start,
                    };
                    true
                }
                Key::Backspace => {
                    active_date(start, due, *field).pop();
                    true
                }
                Key::Char(character) => {
                    active_date(start, due, *field).push(character);
                    true
                }
                Key::Enter => {
                    let result = self.store.edit_issue(
                        issue_key,
                        EditIssueInput {
                            start: Some((!start.is_empty()).then(|| start.clone())),
                            due: Some((!due.is_empty()).then(|| due.clone())),
                            if_version: Some(*version),
                            ..EditIssueInput::default()
                        },
                        "tui",
                    );
                    self.finish_write(result.map(|_| ()))?;
                    false
                }
                _ => true,
            },
            Modal::Search { value } => match key {
                Key::Backspace => {
                    value.pop();
                    true
                }
                Key::Char(character) => {
                    value.push(character);
                    true
                }
                Key::Enter => {
                    self.apply_search(value)?;
                    false
                }
                _ => true,
            },
            Modal::Create {
                project,
                issue_type,
                summary,
                parent,
                start,
                due,
                field,
            } => match key {
                Key::Tab => {
                    *field = field.next();
                    true
                }
                Key::Backspace => {
                    active_create(issue_type, summary, parent, start, due, *field).pop();
                    true
                }
                Key::Char(character) => {
                    active_create(issue_type, summary, parent, start, due, *field).push(character);
                    true
                }
                Key::Enter => {
                    let result = self.store.create_issue(
                        CreateIssueInput {
                            project: project.clone(),
                            issue_type: issue_type.clone(),
                            summary: summary.clone(),
                            parent: (!parent.is_empty()).then(|| parent.clone()),
                            priority: None,
                            start: (!start.is_empty()).then(|| start.clone()),
                            due: (!due.is_empty()).then(|| due.clone()),
                            points: None,
                            labels: Vec::new(),
                            description: String::new(),
                        },
                        "tui",
                    );
                    self.finish_write(result.map(|_| ()))?;
                    false
                }
                _ => true,
            },
        };
        if keep {
            self.modal = Some(modal);
        }
        Ok(())
    }

    fn move_selection(&mut self, delta: isize) {
        if self.rows.is_empty() {
            return;
        }
        let current = self
            .selected
            .as_ref()
            .and_then(|key| self.rows.iter().position(|row| &row.key == key))
            .unwrap_or(0);
        let next = current.saturating_add_signed(delta).min(self.rows.len() - 1);
        self.selected = Some(self.rows[next].key.clone());
    }

    fn expand_selected(&mut self) {
        let Some(row) = self.selected_row() else { return };
        if row.expandable {
            self.expanded.insert(row.key.clone());
            self.rebuild_rows();
        }
    }

    fn enter_selected(&mut self) -> AppResult<()> {
        let Some(row) = self.selected_row().cloned() else { return Ok(()) };
        if row.expandable && !self.expanded.contains(&row.key) {
            self.expanded.insert(row.key);
            self.rebuild_rows();
            return Ok(());
        }
        self.detail = Some(self.store.issue(&row.key, true, true)?);
        self.detail_scroll = 0;
        self.screen = Screen::Detail;
        Ok(())
    }

    fn collapse_or_parent(&mut self) {
        let Some(row) = self.selected_row().cloned() else { return };
        if self.expanded.remove(&row.key) {
            self.rebuild_rows();
        } else if let Some(parent) = row.parent {
            self.selected = Some(parent);
        }
    }

    fn close_detail(&mut self) {
        self.screen = Screen::List;
        self.detail = None;
        self.detail_scroll = 0;
    }

    fn open_status(&mut self) -> AppResult<()> {
        let Some((key, version)) = self.selected_identity() else { return Ok(()) };
        let transitions = self.store.transitions(&key)?;
        self.modal = Some(Modal::Status {
            key,
            version,
            options: transitions.available.into_iter().map(|transition| transition.status).collect(),
            selected: 0,
        });
        Ok(())
    }

    fn open_dates(&mut self) -> AppResult<()> {
        let Some((key, version)) = self.selected_identity() else { return Ok(()) };
        let issue = self.store.issue(&key, false, false)?;
        self.modal = Some(Modal::Dates {
            key,
            version,
            start: issue.start.unwrap_or_default(),
            due: issue.due.unwrap_or_default(),
            field: DateField::Start,
        });
        Ok(())
    }

    fn open_create(&mut self) -> AppResult<()> {
        let selected = self.selected_row().cloned();
        let project = match selected.as_ref() {
            Some(row) => row.project.clone(),
            None => self
                .store
                .projects()?
                .projects
                .first()
                .map(|project| project.key.clone())
                .unwrap_or_default(),
        };
        if project.is_empty() {
            self.status = Some(i18n::tui_labels(self.lang).no_items.to_owned());
            return Ok(());
        }
        let (issue_type, parent) = match selected {
            Some(row) if row.hierarchy >= 1 => ("Task".to_owned(), row.key),
            Some(row) if row.hierarchy == 0 => ("Subtask".to_owned(), row.key),
            _ => ("Task".to_owned(), String::new()),
        };
        self.modal = Some(Modal::Create {
            project,
            issue_type,
            summary: String::new(),
            parent,
            start: String::new(),
            due: String::new(),
            field: CreateField::Summary,
        });
        Ok(())
    }

    fn edit_description(&mut self) -> AppResult<()> {
        let Some((key, version)) = self.selected_identity() else { return Ok(()) };
        let issue = self.store.issue(&key, false, false)?;
        match self.editor.edit(&issue.description) {
            Ok(Some(description)) => {
                let result = self.store.edit_issue(
                    &key,
                    EditIssueInput {
                        description: Some(description),
                        if_version: Some(version),
                        ..EditIssueInput::default()
                    },
                    "tui",
                );
                self.finish_write(result.map(|_| ()))
            }
            Ok(None) => Ok(()),
            Err(error) => {
                self.status = Some(format!("{}: {error}", i18n::tui_labels(self.lang).editor_failed));
                Ok(())
            }
        }
    }

    fn add_comment(&mut self) -> AppResult<()> {
        let Some((key, version)) = self.selected_identity() else { return Ok(()) };
        match self.editor.edit("") {
            Ok(Some(body)) if !body.is_empty() => {
                let result = self.store.add_comment_if_version(&key, &body, Some(version), "tui");
                self.finish_write(result.map(|_| ()))
            }
            Ok(_) => Ok(()),
            Err(error) => {
                self.status = Some(format!("{}: {error}", i18n::tui_labels(self.lang).editor_failed));
                Ok(())
            }
        }
    }

    fn finish_write(&mut self, result: AppResult<()>) -> AppResult<()> {
        match result {
            Ok(()) => {
                let warning = snapshot::write_configured(&self.store)
                    .err()
                    .map(|error| i18n::snapshot_warning(self.lang, &error.to_string()));
                self.reload()?;
                self.status = warning;
                Ok(())
            }
            Err(AppError::Conflict { .. }) => {
                self.reload()?;
                self.status = Some(i18n::tui_labels(self.lang).changed_elsewhere.to_owned());
                Ok(())
            }
            Err(error) => {
                let labels = i18n::tui_labels(self.lang);
                self.status = Some(match &error {
                    AppError::Invalid(detail) if detail == "start date must not be after due date" => labels.start_after_due.to_owned(),
                    AppError::Invalid(detail) if detail.starts_with("invalid date ") => labels.invalid_date.to_owned(),
                    _ => error.render(false, self.lang),
                });
                Ok(())
            }
        }
    }

    fn apply_search(&mut self, input: &str) -> AppResult<()> {
        let query = if crate::query::parse(input).is_ok() {
            input.to_owned()
        } else {
            format!("summary ~ \"{}\"", escape_query_string(input))
        };
        self.set_query(query)
    }

    fn toggle_done(&mut self) -> AppResult<()> {
        let query = if has_done_filter(&self.query) {
            remove_done_filter(&self.query)
        } else {
            add_done_filter(&self.query)
        };
        self.set_query(query)
    }

    fn set_query(&mut self, query: String) -> AppResult<()> {
        match self.store.issue_tree(&query, None, false) {
            Ok(tree) => {
                self.query = query;
                self.show_done = !has_done_filter(&self.query);
                self.tree = tree;
                self.rebuild_rows();
            }
            Err(error) => self.status = Some(error.render(false, self.lang)),
        }
        Ok(())
    }

    fn reload(&mut self) -> AppResult<()> {
        let selected = self.selected.clone();
        self.tree = self.store.issue_tree(&self.query, None, false)?;
        self.rebuild_rows();
        if selected.as_ref().is_some_and(|key| self.rows.iter().any(|row| &row.key == key)) {
            self.selected = selected;
        }
        if self.screen == Screen::Detail {
            self.detail = self.selected.as_deref().map(|key| self.store.issue(key, true, true)).transpose()?;
            if self.detail.is_none() {
                self.close_detail();
            }
        }
        self.revision = self.store.revision()?;
        Ok(())
    }

    fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        for group in &self.tree.groups {
            if let Some(epic) = &group.epic {
                rows.push(row_from_issue(
                    epic,
                    0,
                    !group.tasks.is_empty(),
                    Some((group.stats.done, group.stats.total)),
                ));
                if !self.expanded.contains(&epic.key) {
                    continue;
                }
            }
            let task_depth = usize::from(group.epic.is_some());
            for task in &group.tasks {
                rows.push(row_from_issue(
                    &task.issue,
                    task_depth,
                    !task.subtasks.is_empty(),
                    Some((task.subtask_progress.done, task.subtask_progress.total)),
                ));
                if self.expanded.contains(&task.issue.key) {
                    rows.extend(task.subtasks.iter().map(|subtask| row_from_issue(subtask, task_depth + 1, false, None)));
                }
            }
        }
        self.rows = rows;
        if self.selected.as_ref().is_none_or(|key| !self.rows.iter().any(|row| &row.key == key)) {
            self.selected = self.rows.first().map(|row| row.key.clone());
        }
    }

    fn expand_all(&mut self) {
        for group in &self.tree.groups {
            if let Some(epic) = &group.epic
                && !group.tasks.is_empty()
            {
                self.expanded.insert(epic.key.clone());
            }
            for task in &group.tasks {
                if !task.subtasks.is_empty() {
                    self.expanded.insert(task.issue.key.clone());
                }
            }
        }
    }

    fn selected_row(&self) -> Option<&Row> {
        let key = self.selected.as_deref()?;
        self.rows.iter().find(|row| row.key == key)
    }

    fn selected_identity(&self) -> Option<(String, i64)> {
        self.selected_row().map(|row| (row.key.clone(), row.version))
    }
}

fn default_query(store: &Store) -> AppResult<String> {
    Ok(store.projects()?.projects.first().map_or_else(String::new, |project| {
        format!(
            "project = {} AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC",
            project.key
        )
    }))
}

fn row_from_issue(issue: &ListIssue, depth: usize, expandable: bool, progress: Option<(usize, usize)>) -> Row {
    Row {
        key: issue.key.clone(),
        project: issue.project.clone(),
        issue_type: issue.issue_type.clone(),
        hierarchy: issue.hierarchy,
        parent: issue.parent.clone(),
        summary: issue.summary.clone(),
        status: issue.status.clone(),
        category: issue.category.clone(),
        pinned: issue.pinned,
        priority: issue.priority.clone(),
        due: issue.due.clone(),
        due_state: issue.due_state,
        version: issue.version,
        depth,
        expandable,
        progress,
    }
}

fn active_date<'a>(start: &'a mut String, due: &'a mut String, field: DateField) -> &'a mut String {
    match field {
        DateField::Start => start,
        DateField::Due => due,
    }
}

fn active_create<'a>(
    issue_type: &'a mut String,
    summary: &'a mut String,
    parent: &'a mut String,
    start: &'a mut String,
    due: &'a mut String,
    field: CreateField,
) -> &'a mut String {
    match field {
        CreateField::Summary => summary,
        CreateField::Type => issue_type,
        CreateField::Parent => parent,
        CreateField::Start => start,
        CreateField::Due => due,
    }
}

fn has_done_filter(query: &str) -> bool {
    query.to_ascii_lowercase().contains("statuscategory != done")
}

fn remove_done_filter(query: &str) -> String {
    let lower = query.to_ascii_lowercase();
    let needle = "statuscategory != done";
    let Some(start) = lower.find(needle) else { return query.to_owned() };
    let mut range_start = start;
    let mut range_end = start + needle.len();
    let before = lower[..start].trim_end();
    let after = lower[range_end..].trim_start();
    if before.ends_with("and") {
        range_start = before.len().saturating_sub(3);
    } else if after.starts_with("and") {
        range_end += lower[range_end..].len() - after.len() + 3;
    }
    format!("{} {}", query[..range_start].trim_end(), query[range_end..].trim_start())
        .trim()
        .to_owned()
}

fn add_done_filter(query: &str) -> String {
    let lower = query.to_ascii_lowercase();
    let (expression, order) = lower
        .find("order by")
        .map_or((query.trim(), ""), |index| (query[..index].trim_end(), query[index..].trim_start()));
    let filter = if expression.is_empty() {
        "statusCategory != Done".to_owned()
    } else {
        format!("{expression} AND statusCategory != Done")
    };
    if order.is_empty() { filter } else { format!("{filter} {order}") }
}

fn escape_query_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}
