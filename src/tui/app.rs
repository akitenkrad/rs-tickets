//! TUI state and key handling, independent of drawing and terminal setup.

#[path = "ledger_sprints.rs"]
pub(crate) mod ledger_sprints;
#[path = "sprint_group_dialog.rs"]
pub(crate) mod sprint_group_dialog;

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use jiff::civil::Date;
use term_graphics::graphics::{GraphicsDetection, GraphicsMode, GraphicsPreference, GraphicsReason};

use crate::config;
use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::obsidian::IssueNote;
use crate::snapshot;
use crate::store::issues::{CreateIssueInput, CreateParentCandidate, DuplicateIssueInput, EditIssueInput, IssueView};
use crate::store::query::{DescendantCategoryCounts, ListIssue, TreeGroup, TreeView};
use crate::store::sprints::{CreateSprintInput, EditSprintInput, SprintAt, SprintData, VelocityView};
use crate::store::views::StoredView;
use crate::store::{LedgerNames, Store};
pub(crate) use crate::views::{DueFilter, ListFilter, ListSortField, SortDirection};
use crate::views::{ListSort, ViewDefinition, filter_includes_done_status, view_jql};
use crate::viz::cache::ChartImageCache;
use crate::viz::geometry::{DateSpan, Window, gantt_window, shift_window};
use crate::viz::progress::ProgressCounts;

use super::calendar::{self, CalendarIssue, CalendarMode};
use super::command::{self, CommandId, History, ParseError};
use super::editor::{CrosstermTerminalMode, Editor, EditorCommand, ProcessEditor, command_exists, resolve_editor_command};
use super::planning::Backlog;
use super::point_suggestions::{self, Action as SuggestionAction};
use crate::store::points::suggest::{self, Report as SuggestionReport, Status as SuggestionStatus};

const REFRESH_INTERVAL: Duration = Duration::from_secs(2);
const WBS_ZOOM_DAYS: [i64; 6] = [14, 30, 60, 90, 180, 365];
type NoteIndex = HashMap<String, Vec<IssueNote>>;
type NoteIndexMessage = (u64, AppResult<NoteIndex>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Tab,
    /// Shift+Tab.
    BackTab,
    Backspace,
    Char(char),
    /// A letter with Ctrl held (`Ctrl+d` is `Ctrl('d')`).
    Ctrl(char),
}

/// The rows a list shows when it has not been drawn yet.
const DEFAULT_PAGE_ROWS: usize = 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Screen {
    List,
    Detail,
    Sprint,
    Planning,
    Wbs,
    Calendar,
    Settings,
}

impl Screen {
    /// The screens of the tab row, in the order of the work: 1 list, 2 sprint, 3 planning, 4 WBS,
    /// 5 calendar, 6 settings.
    pub(crate) const TABS: [Screen; 6] = [
        Screen::List,
        Screen::Sprint,
        Screen::Planning,
        Screen::Wbs,
        Screen::Calendar,
        Screen::Settings,
    ];

    /// The screen of number key `character` (`'1'`–`'6'`).
    fn of_number(character: char) -> Option<Screen> {
        let index = character.to_digit(10)?.checked_sub(1)?;
        Self::TABS.get(usize::try_from(index).ok()?).copied()
    }

    /// The tab `step` places after this one (backwards for a negative step). The details count
    /// as the list.
    fn tab_after(self, step: isize) -> Screen {
        let tab = if self == Screen::Detail { Screen::List } else { self };
        let index = Self::TABS.iter().position(|screen| *screen == tab).unwrap_or(0);
        let count = Self::TABS.len() as isize;
        Self::TABS[(index as isize + step).rem_euclid(count) as usize]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PlanningFocus {
    Backlog,
    Sprint,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EditorEnvironment {
    visual: Option<String>,
    editor: Option<String>,
    path: Option<OsString>,
}

impl EditorEnvironment {
    pub fn new(visual: Option<String>, editor: Option<String>, path: Option<OsString>) -> Self {
        Self { visual, editor, path }
    }

    pub fn from_process() -> Self {
        Self {
            visual: std::env::var("VISUAL").ok(),
            editor: std::env::var("EDITOR").ok(),
            path: std::env::var_os("PATH"),
        }
    }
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
    pub start: Option<String>,
    pub due: Option<String>,
    pub due_state: &'static str,
    pub version: i64,
    pub depth: usize,
    pub expandable: bool,
    pub hidden_descendants: usize,
    pub progress: Option<ProgressCounts>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum DateField {
    Start,
    Due,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CreateField {
    Summary,
    Type,
    Priority,
    Parent,
    Start,
    Due,
    Points,
    Description,
}

#[derive(Clone, Debug)]
pub(crate) struct CreateIssueType {
    pub(crate) name: String,
    pub(crate) hierarchy: i64,
    pub(crate) description_template: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct CreateWarning {
    pub(crate) field: CreateField,
    pub(crate) message: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CreateView {
    Form,
    Confirm,
}

pub(crate) struct DuplicateDraft {
    pub(crate) source: String,
    pub(crate) points: Option<f64>,
    pub(crate) labels: Vec<String>,
}

pub(crate) struct CreateDialog {
    pub(crate) duplicate: Option<DuplicateDraft>,
    pub(crate) ledger: Option<String>,
    pub(crate) project: String,
    pub(crate) issue_types: Vec<CreateIssueType>,
    pub(crate) issue_type_index: usize,
    pub(crate) priorities: Vec<String>,
    /// Zero is no priority; project priorities start at one.
    pub(crate) priority_index: usize,
    pub(crate) summary: String,
    pub(crate) parent: String,
    pub(crate) parent_summary: Option<String>,
    pub(crate) start: String,
    pub(crate) due: String,
    pub(crate) points_input: String,
    pub(crate) description: String,
    pub(crate) description_edited: bool,
    pub(crate) start_pristine: bool,
    pub(crate) due_pristine: bool,
    pub(crate) due_default: config::CreateDateDefault,
    pub(crate) field: CreateField,
    pub(crate) candidates: Vec<CreateParentCandidate>,
    pub(crate) candidate_selected: usize,
    pub(crate) candidates_open: bool,
    pub(crate) warnings: Vec<CreateWarning>,
    pub(crate) view: CreateView,
}

impl CreateDialog {
    pub(crate) fn issue_type(&self) -> &CreateIssueType {
        &self.issue_types[self.issue_type_index]
    }

    pub(crate) fn priority(&self) -> Option<&str> {
        self.priority_index
            .checked_sub(1)
            .and_then(|index| self.priorities.get(index).map(String::as_str))
    }

    pub(crate) fn points(&self) -> Option<f64> {
        self.points_input.trim().parse::<f64>().ok().filter(|points| points.is_finite())
    }

    pub(crate) fn filtered_candidate_indices(&self) -> Vec<usize> {
        let query = self.parent.to_lowercase();
        let mut key_matches = Vec::new();
        let mut summary_matches = Vec::new();
        for (index, candidate) in self.candidates.iter().enumerate() {
            if candidate.key.to_lowercase().contains(&query) {
                key_matches.push(index);
            } else if candidate.summary.to_lowercase().contains(&query) {
                summary_matches.push(index);
            }
        }
        key_matches.sort_by_key(|index| std::cmp::Reverse(self.candidates[*index].seq));
        summary_matches.sort_by_key(|index| std::cmp::Reverse(self.candidates[*index].seq));
        key_matches.extend(summary_matches);
        key_matches
    }

    fn clear_warnings(&mut self) {
        self.warnings.clear();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PropertyField {
    Summary,
    IssueType,
    Priority,
    Points,
    Labels,
    Parent,
}

impl PropertyField {
    const COUNT: usize = 6;

    fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Summary,
            1 => Self::IssueType,
            2 => Self::Priority,
            3 => Self::Points,
            4 => Self::Labels,
            _ => Self::Parent,
        }
    }
}

pub(crate) struct PropertyValues {
    pub summary: String,
    pub issue_type: String,
    pub priority: Option<String>,
    pub points: Option<f64>,
    pub labels: Vec<String>,
    pub parent: Option<String>,
}

impl PropertyValues {
    fn from_issue(issue: &IssueView) -> Self {
        Self {
            summary: issue.summary.clone(),
            issue_type: issue.issue_type.clone(),
            priority: issue.priority.clone(),
            points: issue.story_points,
            labels: issue.labels.clone(),
            parent: issue.parent.clone(),
        }
    }
}

pub(crate) enum PropertyEditor {
    Text(String),
    Choice {
        options: Vec<Option<String>>,
        selected: usize,
    },
    Parent {
        query: String,
        candidates: Vec<ParentCandidate>,
        selected: usize,
        include_done: bool,
        allow_none: bool,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct ParentCandidate {
    pub key: String,
    pub summary: String,
    pub current: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SprintChoiceKind {
    Complete(i64),
    Move,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FilterField {
    IssueType,
    Status,
    Priority,
    Label,
    Due,
    Text,
}

impl FilterField {
    const ALL: [Self; 6] = [Self::IssueType, Self::Status, Self::Priority, Self::Label, Self::Due, Self::Text];

    fn next(self) -> Self {
        Self::ALL[(self.index() + 1) % Self::ALL.len()]
    }

    fn previous(self) -> Self {
        Self::ALL[(self.index() + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|field| *field == self).unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FilterCandidates {
    pub issue_types: Vec<String>,
    pub statuses: Vec<String>,
    pub priorities: Vec<Option<String>>,
    pub labels: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct FilterEditor {
    pub draft: ListFilter,
    pub candidates: FilterCandidates,
    pub field: FilterField,
    pub selected: usize,
    pub label_query: String,
    pub label_input: bool,
}

impl FilterEditor {
    pub(crate) fn filtered_labels(&self) -> Vec<&str> {
        let needle = self.label_query.to_lowercase();
        self.candidates
            .labels
            .iter()
            .filter(|label| needle.is_empty() || label.to_lowercase().contains(&needle))
            .map(String::as_str)
            .collect()
    }

    fn candidate_count(&self) -> usize {
        match self.field {
            FilterField::IssueType => self.candidates.issue_types.len(),
            FilterField::Status => self.candidates.statuses.len(),
            FilterField::Priority => self.candidates.priorities.len(),
            FilterField::Label => self.filtered_labels().len(),
            FilterField::Due => 4,
            FilterField::Text => 1,
        }
    }

    fn change_field(&mut self, field: FilterField) {
        self.field = field;
        self.selected = 0;
        self.label_input = field == FilterField::Label;
    }

    fn move_candidate(&mut self, down: bool) {
        if self.field == FilterField::Label && self.label_input {
            if down && self.candidate_count() > 0 {
                self.label_input = false;
            }
            return;
        }
        if self.field == FilterField::Label && !down && self.selected == 0 {
            self.label_input = true;
            return;
        }
        let count = self.candidate_count();
        if down {
            if self.selected + 1 < count {
                self.selected += 1;
            } else {
                self.change_field(self.field.next());
            }
        } else if self.selected > 0 {
            self.selected -= 1;
        } else {
            self.change_field(self.field.previous());
            self.selected = self.candidate_count().saturating_sub(1);
        }
    }

    fn toggle_selected(&mut self) {
        match self.field {
            FilterField::IssueType => toggle_set_value(&mut self.draft.issue_types, self.candidates.issue_types.get(self.selected)),
            FilterField::Status => toggle_set_value(&mut self.draft.statuses, self.candidates.statuses.get(self.selected)),
            FilterField::Priority => match self.candidates.priorities.get(self.selected) {
                Some(Some(priority)) => toggle_set_value(&mut self.draft.priorities, Some(priority)),
                Some(None) => self.draft.priority_none = !self.draft.priority_none,
                None => {}
            },
            FilterField::Label => {
                let selected = self.filtered_labels().get(self.selected).map(|label| (*label).to_owned());
                toggle_set_value(&mut self.draft.labels, selected.as_ref());
            }
            FilterField::Due => {
                self.draft.due = match self.selected {
                    1 => DueFilter::Overdue,
                    2 => DueFilter::WithinSevenDays,
                    3 => DueFilter::None,
                    _ => DueFilter::All,
                };
            }
            FilterField::Text => self.draft.text.push(' '),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SortEditor {
    pub selected: usize,
    pub direction: SortDirection,
    pub direction_changed: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SprintSort {
    Key,
    Summary,
    Due,
    Status,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WbsSource {
    Issues,
    Sprint,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SprintCreateField {
    Name,
    Start,
    End,
    Goal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ObsidianSettingField {
    VaultName,
    VaultPath,
    FrontmatterKeys,
}

#[derive(Clone, Debug)]
pub(crate) enum SettingsItem {
    Editor,
    Footer,
    Obsidian(ObsidianSettingField),
    CreateDestination,
    DefaultStart,
    DefaultDue,
    DescriptionTemplate(String),
}

impl SprintCreateField {
    fn next(self) -> Self {
        match self {
            Self::Name => Self::Start,
            Self::Start => Self::End,
            Self::End => Self::Goal,
            Self::Goal => Self::Name,
        }
    }

    fn previous(self) -> Self {
        match self {
            Self::Name => Self::Goal,
            Self::Start => Self::Name,
            Self::End => Self::Start,
            Self::Goal => Self::End,
        }
    }
}

impl SprintSort {
    fn next(self) -> Self {
        match self {
            Self::Key => Self::Summary,
            Self::Summary => Self::Due,
            Self::Due => Self::Status,
            Self::Status => Self::Key,
        }
    }
}

impl CreateField {
    fn next(self) -> Self {
        match self {
            Self::Summary => Self::Type,
            Self::Type => Self::Priority,
            Self::Priority => Self::Parent,
            Self::Parent => Self::Start,
            Self::Start => Self::Due,
            Self::Due => Self::Points,
            Self::Points => Self::Description,
            Self::Description => Self::Summary,
        }
    }

    fn previous(self) -> Self {
        match self {
            Self::Summary => Self::Description,
            Self::Type => Self::Summary,
            Self::Priority => Self::Type,
            Self::Parent => Self::Priority,
            Self::Start => Self::Parent,
            Self::Due => Self::Start,
            Self::Points => Self::Due,
            Self::Description => Self::Points,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HelpPage {
    Keys,
    Commands,
    Command(CommandId),
}

#[derive(Default)]
pub(crate) struct HelpScroll {
    offset: Cell<usize>,
    max_offset: Cell<usize>,
    rows: Cell<usize>,
}

impl HelpScroll {
    pub(crate) fn set_viewport(&self, total: usize, rows: usize) -> usize {
        let max_offset = total.saturating_sub(rows);
        let offset = self.offset.get().min(max_offset);
        self.max_offset.set(max_offset);
        self.rows.set(rows);
        self.offset.set(offset);
        offset
    }

    fn move_by(&self, step: isize) {
        let max = self.max_offset.get();
        self.offset.set(match step {
            isize::MIN => 0,
            isize::MAX => max,
            step => self.offset.get().saturating_add_signed(step).min(max),
        });
    }
}

pub(crate) struct HelpDialog {
    pub(crate) page: HelpPage,
    keys_scroll: HelpScroll,
    commands_scroll: HelpScroll,
}

impl HelpDialog {
    fn new(page: HelpPage) -> Self {
        Self {
            page,
            keys_scroll: HelpScroll::default(),
            commands_scroll: HelpScroll::default(),
        }
    }

    pub(crate) fn scroll(&self) -> &HelpScroll {
        match self.page {
            HelpPage::Keys => &self.keys_scroll,
            HelpPage::Commands | HelpPage::Command(_) => &self.commands_scroll,
        }
    }

    fn handle_key(&mut self, key: Key, keymap: config::TuiKeyMap) -> bool {
        if key == Key::Char('q') {
            return false;
        }
        if matches!(self.page, HelpPage::Keys | HelpPage::Commands)
            && (matches!(key, Key::Tab | Key::BackTab)
                || is_direction_key(key, Key::Left, keymap.left)
                || is_direction_key(key, Key::Right, keymap.right))
        {
            self.page = if self.page == HelpPage::Keys {
                HelpPage::Commands
            } else {
                HelpPage::Keys
            };
        } else {
            let scroll = self.scroll();
            let half_page = (scroll.rows.get() / 2).max(1) as isize;
            if let Some(step) = movement(key, keymap, half_page) {
                scroll.move_by(step);
            }
        }
        true
    }
}

pub(crate) enum Modal {
    Help(HelpDialog),
    PointSuggestions(point_suggestions::Dialog),
    /// The ledgers to show, and (`None`) every ledger at once.
    LedgerChoice {
        options: Vec<Option<String>>,
        selected: usize,
    },
    Status {
        key: String,
        version: i64,
        current_category: String,
        options: Vec<(String, String)>,
        selected: usize,
    },
    CompletionConfirm {
        key: String,
        version: i64,
        status: String,
        descendants: Vec<(String, String)>,
    },
    Dates {
        key: String,
        version: i64,
        start: String,
        due: String,
        field: DateField,
    },
    Properties {
        key: String,
        project: String,
        hierarchy: i64,
        version: i64,
        issue_types: Vec<String>,
        priorities: Vec<String>,
        values: PropertyValues,
        selected: usize,
        editor: Option<PropertyEditor>,
    },
    Search {
        value: String,
    },
    Filter(FilterEditor),
    Sort(SortEditor),
    Views {
        project: String,
        views: Vec<StoredView>,
        selected: usize,
    },
    CalendarViews {
        views: Vec<StoredView>,
        selected: usize,
        show_project: bool,
    },
    CalendarIssues {
        issues: Vec<usize>,
        selected: usize,
    },
    ViewName {
        value: String,
    },
    ViewOverwrite {
        project: String,
        name: String,
        definition: ViewDefinition,
    },
    ViewRename {
        project: String,
        old: String,
        value: String,
    },
    ViewDelete {
        project: String,
        name: String,
    },
    SprintSearch {
        value: String,
        selected: usize,
    },
    EditorSetting {
        value: String,
    },
    CreateDateSetting {
        start: bool,
        value: String,
    },
    FooterSetting {
        selected: usize,
    },
    ObsidianSetting {
        field: ObsidianSettingField,
        value: String,
    },
    PlanningPoints {
        key: String,
        version: i64,
        value: String,
        /// The value still holds the issue's current points; the first typed character replaces it.
        pristine: bool,
    },
    NoteChoice {
        notes: Vec<IssueNote>,
        selected: usize,
    },
    Create(CreateDialog),
    SprintCreate {
        /// `Some(id)` edits that sprint; `None` creates a new one.
        editing: Option<i64>,
        name: String,
        start: String,
        end: String,
        goal: String,
        field: SprintCreateField,
    },
    GroupSprint(sprint_group_dialog::Dialog),
    SprintDelete {
        id: i64,
        name: String,
        issue_count: usize,
    },
    SprintChoice {
        kind: SprintChoiceKind,
        issue_key: Option<String>,
        options: Vec<(String, SprintTarget)>,
        selected: usize,
    },
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum CalendarIssueAction {
    #[default]
    Detail,
    Status,
}

struct ActiveView {
    name: String,
    state: ViewDefinition,
}

/// A registered ledger the TUI can show (05 §9.4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LedgerEntry {
    pub name: String,
    pub database: PathBuf,
}

/// The ledgers the TUI knows: the one it shows, the default one, and every registered one in name
/// order. Empty for a single file: the TUI then behaves as before ledgers existed.
#[derive(Clone, Debug, Default)]
pub struct TuiLedgers {
    pub registry_file: Option<PathBuf>,
    pub current: Option<String>,
    pub default: Option<String>,
    pub ledgers: Vec<LedgerEntry>,
}

impl TuiLedgers {
    /// The registered ledgers of `stores.toml`, showing `current`.
    pub fn from_registry(current: &str, registry: &crate::store::ledger::Registry) -> Self {
        Self {
            registry_file: Some(registry.file.clone()),
            current: Some(current.to_owned()),
            default: registry.default.clone(),
            ledgers: registry
                .stores
                .iter()
                .map(|entry| LedgerEntry {
                    name: entry.name.clone(),
                    database: crate::store::ledger::database_of(&entry.path),
                })
                .collect(),
        }
    }

    fn database_of(&self, name: &str) -> Option<&Path> {
        self.ledgers.iter().find(|entry| entry.name == name).map(|entry| entry.database.as_path())
    }

    fn names(&self, name: Option<&str>) -> LedgerNames {
        LedgerNames::new(name.map(str::to_owned), self.default.clone())
    }
}

/// Starts the background sync of a ledger (05 §7.2). Replaced in tests, which count the starts
/// instead of running `rs-tickets sync --background`.
pub trait SyncLauncher {
    /// Starts it for the ledger at `root`, found again by `selector` (`--store <name>` or
    /// `--db <path>`). Returns whether one was started.
    fn launch(&mut self, root: &Path, selector: &[OsString]) -> bool;

    /// Starts one background process that imports the inbox and then syncs. Test launchers that
    /// do not need to distinguish it may use the ordinary launch behavior.
    fn launch_importing_inbox(&mut self, root: &Path, selector: &[OsString]) -> bool {
        self.launch(root, selector)
    }
}

/// Starts `rs-tickets sync --background` detached, as a write on the command line does.
pub struct ProcessSyncLauncher;

impl SyncLauncher for ProcessSyncLauncher {
    fn launch(&mut self, root: &Path, selector: &[OsString]) -> bool {
        crate::store::git_sync::spawn_background(root, selector)
    }

    fn launch_importing_inbox(&mut self, root: &Path, selector: &[OsString]) -> bool {
        crate::store::git_sync::spawn_background_importing_inbox(root, selector)
    }
}

/// How often the TUI reads the sync state of the ledgers it shows (`git rev-list` each time).
const SYNC_GLANCE_INTERVAL: Duration = Duration::from_secs(30);
/// The query of the view of every ledger.
const ALL_STORES_QUERY: &str = "statusCategory != Done ORDER BY due ASC, priority DESC, created DESC";
const ALL_STORES_QUERY_WITH_DONE: &str = "ORDER BY due ASC, priority DESC, created DESC";

/// The ledger name and the key of a row of the view of every ledger (`work:TASK-12`); a key
/// without a name is the key itself. Keys never hold `:` (05 §9.3).
pub fn split_row_key(key: &str) -> (Option<&str>, &str) {
    match key.split_once(':') {
        Some((name, key)) => (Some(name), key),
        None => (None, key),
    }
}

/// The text of the sync part of the status line (05 §7.4): the ledger (or every ledger), the
/// commits the remote lacks, and whether syncing fails.
pub fn sync_status_text(lang: Lang, ledger: &str, glance: &crate::store::git_sync::SyncGlance) -> String {
    let mut parts = vec![format!("[{ledger}]")];
    if let Some(unpushed) = glance.unpushed {
        parts.push(match lang {
            Lang::En => format!("unpushed {unpushed}"),
            Lang::Ja => format!("未push {unpushed}"),
        });
    }
    if glance.inbox_failing {
        parts.push(match lang {
            Lang::En => "inbox import failing".to_owned(),
            Lang::Ja => "inbox取り込み失敗".to_owned(),
        });
    } else if glance.failing {
        parts.push(match lang {
            Lang::En => "sync failing".to_owned(),
            Lang::Ja => "同期失敗".to_owned(),
        });
    }
    parts.join(" · ")
}

/// Where a sprint choice sends issues.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SprintTarget {
    Backlog,
    Sprint(i64),
    /// Create the next sprint (the day after the completed one, seven days) and carry over into it.
    NewSprint,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct CommandLine {
    pub(crate) input: String,
    pub(crate) candidates: Vec<command::CompletionCandidate>,
}

pub struct App {
    store: Store,
    database: PathBuf,
    pub(crate) lang: Lang,
    pub(crate) graphics: GraphicsPreference,
    query: String,
    backlog_previous_query: Option<String>,
    show_done: bool,
    today: Date,
    list_filter: ListFilter,
    list_sort: ListSort,
    active_view: Option<ActiveView>,
    status_ranks: HashMap<(String, String), (i64, i64)>,
    tree: TreeView,
    rows: Vec<Row>,
    selected: Option<String>,
    expanded: BTreeSet<String>,
    screen: Screen,
    detail_return: Screen,
    detail: Option<IssueView>,
    detail_notes: Vec<IssueNote>,
    note_cache: NoteIndex,
    note_cache_loaded: bool,
    note_index_generation: u64,
    note_index_receiver: Option<Receiver<NoteIndexMessage>>,
    note_indexing: bool,
    points_job: Option<point_suggestions::Job>,
    points_queue: VecDeque<(PathBuf, suggest::Plan)>,
    pending_points: BTreeMap<PathBuf, SuggestionReport>,
    pub(crate) detail_scroll: u16,
    /// The last line the details can scroll to, as last drawn.
    detail_max_scroll: Cell<u16>,
    /// The rows the list of the current screen showed when last drawn (half of it is Ctrl+d).
    page_rows: Cell<usize>,
    /// The query and Backlog state before a search on the list, restored by Esc.
    search_previous: Option<(String, Option<String>)>,
    pub(crate) modal: Option<Modal>,
    command_line: Option<CommandLine>,
    command_history: History,
    status: Option<String>,
    pub(crate) terminal_columns: Cell<usize>,
    quit: bool,
    revision: i64,
    last_revision_check: Instant,
    editor: Box<dyn Editor>,
    editor_environment: EditorEnvironment,
    settings_selected: usize,
    create_settings_target: config::CreateConfigTarget,
    footer_mode: config::FooterMode,
    keymap: config::TuiKeyMap,
    full_redraw: bool,
    sprints: Vec<SprintData>,
    ledger_sprints: ledger_sprints::View,
    group_retry: Option<sprint_group_dialog::Retry>,
    navigable_sprint_rows: Vec<i64>,
    selected_sprint_row: Option<i64>,
    sprint_selected_from_search: bool,
    sprint_rows: Vec<ListIssue>,
    sprint_show_done: BTreeSet<i64>,
    sprint_selected: usize,
    sprint_sort: SprintSort,
    planning_focus: PlanningFocus,
    planning_backlog: Backlog,
    planning_sprint: Vec<ListIssue>,
    planning_velocity: Option<VelocityView>,
    planning_sprint_selected: usize,
    planning_backlog_marks: BTreeSet<String>,
    planning_sprint_marks: BTreeSet<String>,
    planning_show_velocity: bool,
    wbs_source: WbsSource,
    wbs_sprint_id: Option<i64>,
    wbs_tree: TreeView,
    wbs_all_rows: Vec<Row>,
    wbs_rows: Vec<Row>,
    wbs_numbers: Vec<String>,
    wbs_selected: usize,
    wbs_collapsed: BTreeSet<String>,
    wbs_window: Window,
    wbs_zoom: usize,
    calendar_mode: CalendarMode,
    calendar_date: Date,
    calendar_issues: Vec<CalendarIssue>,
    calendar_undated: usize,
    calendar_selected: usize,
    calendar_view: Option<StoredView>,
    calendar_issue_action: CalendarIssueAction,
    pub(crate) graphics_detection: GraphicsDetection,
    pub(crate) chart_images: RefCell<ChartImageCache>,
    /// The registered ledgers (empty for a single file).
    ledgers: TuiLedgers,
    /// The ledger `store` belongs to. In the view of every ledger, the one of the issue acted on
    /// last; otherwise the current one.
    active_store: Option<String>,
    /// The other ledgers opened for the view of every ledger.
    parked: BTreeMap<String, Store>,
    /// Whether the list shows every ledger (keys `<ledger>:<key>`).
    all_stores: bool,
    all_stores_query: String,
    /// The tree of each ledger in the view of every ledger, in name order.
    all_store_trees: Vec<(String, TreeView)>,
    unavailable_ledgers: Vec<String>,
    sync_launcher: Box<dyn SyncLauncher>,
    /// When the background sync of each ledger was last started.
    last_sync_launch: BTreeMap<String, Instant>,
    /// The sync state of the ledgers shown, and when it was read.
    sync_glance: Option<crate::store::git_sync::SyncGlance>,
    last_sync_glance: Option<Instant>,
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
        Self::open_with_editor_and_environment(database, jql, graphics, lang, editor, EditorEnvironment::from_process())
    }

    pub fn open_with_editor_and_environment(
        database: &Path,
        jql: Option<String>,
        graphics: GraphicsPreference,
        lang: Lang,
        editor: Box<dyn Editor>,
        editor_environment: EditorEnvironment,
    ) -> AppResult<Self> {
        Self::open_with_ledgers(
            database,
            jql,
            graphics,
            lang,
            editor,
            editor_environment,
            TuiLedgers::default(),
            Box::new(ProcessSyncLauncher),
        )
    }

    /// Opens the TUI on `database`, which is the database of `ledgers.current` when there are
    /// ledgers. Starts the ledger's background sync (05 §7.4).
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_ledgers(
        database: &Path,
        jql: Option<String>,
        graphics: GraphicsPreference,
        lang: Lang,
        mut editor: Box<dyn Editor>,
        editor_environment: EditorEnvironment,
        ledgers: TuiLedgers,
        sync_launcher: Box<dyn SyncLauncher>,
    ) -> AppResult<Self> {
        editor.set_database(database);
        let mut store = Store::open(database)?;
        store.set_names(ledgers.names(ledgers.current.as_deref()));
        let loaded_config = config::load(database)?;
        let query = match jql.or(loaded_config.tui.default_jql.clone()) {
            Some(query) => query,
            None => default_query(&store)?,
        };
        let tree = store.issue_tree(&query, None, false)?;
        let revision = store.revision()?;
        let today = crate::clock::today()?;
        let status_ranks = load_status_ranks(&store)?;
        let keymap = loaded_config.tui.keymap();
        let status = config_warnings(&loaded_config, lang);
        let mut app = Self {
            store,
            database: database.to_owned(),
            lang,
            graphics,
            show_done: !has_done_filter(&query),
            query,
            backlog_previous_query: None,
            today,
            list_filter: ListFilter::default(),
            list_sort: ListSort::default(),
            active_view: None,
            status_ranks,
            tree: tree.clone(),
            rows: Vec::new(),
            selected: None,
            expanded: BTreeSet::new(),
            screen: Screen::List,
            detail_return: Screen::List,
            detail: None,
            detail_notes: Vec::new(),
            note_cache: HashMap::new(),
            note_cache_loaded: false,
            note_index_generation: 0,
            note_index_receiver: None,
            note_indexing: false,
            points_job: None,
            points_queue: VecDeque::new(),
            pending_points: BTreeMap::new(),
            detail_scroll: 0,
            detail_max_scroll: Cell::new(0),
            page_rows: Cell::new(DEFAULT_PAGE_ROWS),
            search_previous: None,
            modal: None,
            command_line: None,
            command_history: History::default(),
            status,
            terminal_columns: Cell::new(80),
            quit: false,
            revision,
            last_revision_check: Instant::now(),
            editor,
            editor_environment,
            settings_selected: 0,
            create_settings_target: if loaded_config.create.ledger.as_ref().is_some_and(config::CreateLayerConfig::has_any_value) {
                config::CreateConfigTarget::Ledger
            } else {
                config::CreateConfigTarget::Shared
            },
            footer_mode: loaded_config.tui.footer,
            keymap,
            full_redraw: false,
            sprints: Vec::new(),
            ledger_sprints: ledger_sprints::View::default(),
            group_retry: None,
            navigable_sprint_rows: Vec::new(),
            selected_sprint_row: None,
            sprint_selected_from_search: false,
            sprint_rows: Vec::new(),
            sprint_show_done: BTreeSet::new(),
            sprint_selected: 0,
            sprint_sort: SprintSort::Key,
            planning_focus: PlanningFocus::Backlog,
            planning_backlog: Backlog::default(),
            planning_sprint: Vec::new(),
            planning_velocity: None,
            planning_sprint_selected: 0,
            planning_backlog_marks: BTreeSet::new(),
            planning_sprint_marks: BTreeSet::new(),
            planning_show_velocity: false,
            wbs_source: WbsSource::Issues,
            wbs_sprint_id: None,
            wbs_tree: tree.clone(),
            wbs_all_rows: Vec::new(),
            wbs_rows: Vec::new(),
            wbs_numbers: Vec::new(),
            wbs_selected: 0,
            wbs_collapsed: BTreeSet::new(),
            wbs_window: gantt_window("3m", today, &[]),
            wbs_zoom: 4,
            calendar_mode: CalendarMode::Month,
            calendar_date: today,
            calendar_issues: Vec::new(),
            calendar_undated: 0,
            calendar_selected: 0,
            calendar_view: None,
            calendar_issue_action: CalendarIssueAction::Detail,
            graphics_detection: GraphicsDetection {
                mode: GraphicsMode::Off,
                cell_pixels: None,
                reason: GraphicsReason::Disabled,
            },
            chart_images: RefCell::new(ChartImageCache::new()),
            active_store: ledgers.current.clone(),
            ledgers,
            parked: BTreeMap::new(),
            all_stores: false,
            all_stores_query: ALL_STORES_QUERY.to_owned(),
            all_store_trees: Vec::new(),
            unavailable_ledgers: Vec::new(),
            sync_launcher,
            last_sync_launch: BTreeMap::new(),
            sync_glance: None,
            last_sync_glance: None,
        };
        let now = Instant::now();
        app.launch_due_syncs(now, true);
        app.read_sync_glance(now);
        app.rebuild_rows()?;
        app.rebuild_wbs_rows()?;
        app.reload_sprints()?;
        app.reload_calendar()?;
        app.restart_note_index()?;
        Ok(app)
    }

    /// Handles `key` and shows an error in the status line instead of returning it: a failed
    /// key must not close the TUI.
    pub fn handle_key_or_report(&mut self, key: Key) {
        if let Err(error) = self.handle_key(key) {
            self.report_error(&error);
        }
    }

    /// Runs the periodic refresh and shows an error in the status line instead of returning it.
    pub fn refresh_or_report(&mut self, now: Instant) {
        if let Err(error) = self.refresh_if_due(now) {
            self.report_error(&error);
        }
    }

    fn report_error(&mut self, error: &AppError) {
        self.status = Some(error.render(false, self.lang));
    }

    pub fn handle_key(&mut self, key: Key) -> AppResult<()> {
        self.status = None;
        if self.screen == Screen::Planning && self.planning_backlog.editing() {
            self.planning_backlog.handle_search_key(key, crate::clock::today()?);
            return Ok(());
        }
        if self.command_line.is_some() {
            return self.handle_command_key(key);
        }
        if self.modal.is_some() {
            return self.handle_modal(key);
        }
        match key {
            Key::Char(':') => {
                self.command_line = Some(CommandLine::default());
                self.command_history.reset_navigation();
                self.refresh_command_candidates()?;
                return Ok(());
            }
            Key::Char(character @ '1'..='6') => {
                if let Some(screen) = Screen::of_number(character) {
                    return self.switch_screen(screen);
                }
            }
            Key::Char('A') if matches!(self.screen, Screen::List | Screen::Sprint | Screen::Planning | Screen::Calendar) => {
                return self.set_all_stores(!self.all_stores);
            }
            Key::Tab => return self.switch_screen(self.screen.tab_after(1)),
            Key::BackTab => return self.switch_screen(self.screen.tab_after(-1)),
            _ => {}
        }
        let today_key = matches!(self.screen, Screen::Wbs | Screen::Calendar)
            && (key == Key::Char('T') || (key == Key::Char('t') && self.keymap.transition != 't'));
        if !today_key
            && matches!(
                self.screen,
                Screen::List | Screen::Detail | Screen::Sprint | Screen::Planning | Screen::Wbs | Screen::Calendar
            )
            && key == Key::Char(self.keymap.transition)
        {
            return self.execute_command_text("transition");
        }
        match self.screen {
            Screen::List => self.handle_list_key(key),
            Screen::Detail => self.handle_detail_key(key),
            Screen::Sprint => self.handle_sprint_key(key),
            Screen::Planning => self.handle_planning_key(key),
            Screen::Wbs => self.handle_wbs_key(key),
            Screen::Calendar => self.handle_calendar_key(key),
            Screen::Settings => self.handle_settings_key(key),
        }
    }

    pub fn refresh_if_due(&mut self, now: Instant) -> AppResult<bool> {
        self.launch_due_syncs(now, false);
        if self
            .last_sync_glance
            .is_none_or(|last| now.saturating_duration_since(last) >= SYNC_GLANCE_INTERVAL)
        {
            self.read_sync_glance(now);
        }
        let note_index_changed = self.poll_note_index()?;
        let changed = self.poll_point_suggestions() || note_index_changed;
        if now.saturating_duration_since(self.last_revision_check) < REFRESH_INTERVAL {
            return Ok(changed);
        }
        self.last_revision_check = now;
        let revision = self.combined_revision()?;
        if revision == self.revision && !self.ledger_sprint_file_changed() {
            return Ok(changed);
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

    pub fn is_sprint(&self) -> bool {
        self.screen == Screen::Sprint
    }

    pub fn is_planning(&self) -> bool {
        self.screen == Screen::Planning
    }

    pub fn planning_backlog_keys(&self) -> Vec<&str> {
        self.planning_backlog.matching().map(|issue| issue.key.as_str()).collect()
    }

    pub fn planning_sprint_keys(&self) -> Vec<&str> {
        self.planning_sprint.iter().map(|issue| issue.key.as_str()).collect()
    }

    pub fn planning_selected_key(&self) -> Option<&str> {
        self.planning_selected_issue().map(|issue| issue.key.as_str())
    }

    pub fn note_index_in_progress(&self) -> bool {
        self.note_indexing
    }

    pub fn is_wbs(&self) -> bool {
        self.screen == Screen::Wbs
    }

    pub fn is_calendar(&self) -> bool {
        self.screen == Screen::Calendar
    }

    pub fn is_settings(&self) -> bool {
        self.screen == Screen::Settings
    }

    pub fn request_full_redraw(&mut self) {
        self.full_redraw = true;
    }

    pub fn take_full_redraw(&mut self) -> bool {
        std::mem::take(&mut self.full_redraw)
    }

    /// The number of the selected sprint.
    pub fn selected_sprint_id(&self) -> Option<i64> {
        self.selected_sprint().map(|sprint| sprint.id)
    }

    /// The row id of the selected sprint: unlike its number, it names one sprint while two share
    /// a number (05 §6.2).
    pub fn selected_sprint_row(&self) -> Option<i64> {
        self.selected_sprint_row
    }

    pub fn wbs_window(&self) -> Window {
        self.wbs_window
    }

    pub fn wbs_progress(&self, key: &str) -> Option<ProgressCounts> {
        self.wbs_all_rows.iter().find(|row| row.key == key).and_then(|row| row.progress)
    }

    pub fn set_graphics_detection(&mut self, detection: GraphicsDetection) {
        self.graphics_detection = detection;
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn query(&self) -> &str {
        if self.all_stores { &self.all_stores_query } else { &self.query }
    }

    pub(crate) fn list_summary(&self) -> Option<String> {
        if self.all_stores {
            let names = self.ledger_names().join(", ");
            return Some(match self.lang {
                Lang::En => format!("All ledgers: {names}"),
                Lang::Ja => format!("全台帳: {names}"),
            });
        }
        let labels = i18n::tui_labels(self.lang);
        let mut parts = Vec::new();
        if !self.list_filter.issue_types.is_empty() {
            parts.push(format!("{} {}", labels.filter_type, join_values(&self.list_filter.issue_types)));
        }
        if !self.list_filter.statuses.is_empty() {
            parts.push(format!("{} {}", labels.filter_status, join_values(&self.list_filter.statuses)));
        }
        if !self.list_filter.priorities.is_empty() || self.list_filter.priority_none {
            let mut priorities = self.list_filter.priorities.iter().cloned().collect::<Vec<_>>();
            if self.list_filter.priority_none {
                priorities.push(labels.none.to_owned());
            }
            parts.push(format!("{} {}", labels.filter_priority, priorities.join(",")));
        }
        if !self.list_filter.labels.is_empty() {
            parts.push(format!("{} {}", labels.filter_labels, join_values(&self.list_filter.labels)));
        }
        let due = match self.list_filter.due {
            DueFilter::All => None,
            DueFilter::Overdue => Some(labels.due_overdue),
            DueFilter::WithinSevenDays => Some(labels.due_week),
            DueFilter::None => Some(labels.due_none),
        };
        if let Some(due) = due {
            parts.push(format!("{} {due}", labels.filter_due));
        }
        if !self.list_filter.text.is_empty() {
            parts.push(format!("\"{}\"", self.list_filter.text));
        }
        let filter = (!parts.is_empty()).then(|| format!("{}: {}", labels.filter, parts.join(" · ")));
        let sort = match self.list_sort {
            ListSort::Default => None,
            ListSort::Custom { field, direction } => Some(format!(
                "{}: {} {}",
                labels.sort,
                list_sort_field_label(&labels, field),
                direction.arrow()
            )),
        };
        let details = match (filter, sort) {
            (Some(filter), Some(sort)) => Some(format!("{filter} · {sort}")),
            (Some(filter), None) => Some(filter),
            (None, Some(sort)) => Some(sort),
            (None, None) => None,
        };
        match (self.active_view_label(), details) {
            (Some(view), Some(details)) => Some(format!("{}: {view} · {details}", labels.view)),
            (Some(view), None) => Some(format!("{}: {view}", labels.view)),
            (None, details) => details,
        }
    }

    pub(crate) fn active_view_label(&self) -> Option<String> {
        let active = self.active_view.as_ref()?;
        let modified = self.current_view_definition().is_ok_and(|state| state != active.state);
        Some(format!("{}{}", active.name, if modified { "*" } else { "" }))
    }

    pub(crate) fn is_backlog(&self) -> bool {
        self.backlog_previous_query.is_some()
    }

    pub fn status_message(&self) -> Option<&str> {
        self.status.as_deref().or_else(|| self.point_suggestion_status())
    }

    pub(crate) fn point_suggestion_status(&self) -> Option<&str> {
        if let Some(job) = &self.points_job {
            Some(&job.message)
        } else if self.pending_points.contains_key(&self.database) {
            Some(i18n::tui_point_suggest_ready(self.lang))
        } else if !self.pending_points.is_empty() {
            Some(i18n::tui_point_suggest_other_ledger(self.lang))
        } else {
            None
        }
    }

    pub(crate) fn point_suggestions_available(&self) -> bool {
        matches!(
            self.screen,
            Screen::List | Screen::Detail | Screen::Sprint | Screen::Planning | Screen::Wbs
        )
    }

    pub fn command_text(&self) -> Option<&str> {
        self.command_line.as_ref().map(|line| line.input.as_str())
    }

    pub(crate) fn command_line(&self) -> Option<&CommandLine> {
        self.command_line.as_ref()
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

    /// The screen the tab row marks: the list while the details are open.
    pub(crate) fn tab_screen(&self) -> Screen {
        if self.screen == Screen::Detail { Screen::List } else { self.screen }
    }

    /// The row the cursor of the current screen is on (the line scrolled to, on the details).
    pub fn cursor(&self) -> usize {
        match self.screen {
            Screen::List => self
                .selected
                .as_ref()
                .and_then(|key| self.rows.iter().position(|row| &row.key == key))
                .unwrap_or(0),
            Screen::Detail => usize::from(self.detail_scroll),
            Screen::Sprint => self.sprint_selected,
            Screen::Planning => match self.planning_focus {
                PlanningFocus::Backlog => self.planning_backlog.cursor(),
                PlanningFocus::Sprint => self.planning_sprint_selected,
            },
            Screen::Wbs => self.wbs_selected,
            Screen::Calendar => self.calendar_selected,
            Screen::Settings => self.settings_selected,
        }
    }

    /// Records how many rows the list of the current screen shows (called while drawing).
    pub(crate) fn set_page_rows(&self, rows: usize) {
        self.page_rows.set(rows.max(1));
    }

    /// Records the last line the details can scroll to (called while drawing).
    pub(crate) fn set_detail_max_scroll(&self, line: u16) {
        self.detail_max_scroll.set(line);
    }

    /// Half the rows shown: what Ctrl+d and Ctrl+u move.
    fn half_page(&self) -> isize {
        isize::try_from((self.page_rows.get() / 2).max(1)).unwrap_or(1)
    }

    /// The step of a movement key shared by every screen: the configured vertical keys one row,
    /// Ctrl+d/Ctrl+u half a
    /// page, g/G the first and the last row (`isize::MIN` / `isize::MAX`).
    fn movement(&self, key: Key) -> Option<isize> {
        movement(key, self.keymap, self.half_page())
    }

    pub(crate) fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub(crate) fn issue_count(&self) -> usize {
        match self.screen {
            Screen::List | Screen::Detail if self.all_stores => self
                .all_store_trees
                .iter()
                .flat_map(|(_, tree)| tree.groups.iter())
                .map(matched_group_count)
                .sum(),
            Screen::List | Screen::Detail => self.tree.groups.iter().map(matched_group_count).sum(),
            Screen::Sprint => self.sprint_rows.len(),
            Screen::Planning => self.planning_backlog.matching().len() + self.planning_sprint.len(),
            Screen::Wbs => self.wbs_all_rows.len(),
            Screen::Calendar => self.calendar_issues.len() + self.calendar_undated,
            Screen::Settings => 0,
        }
    }

    pub(crate) fn editor_setting(&self) -> EditorCommand {
        let configured = config::load(&self.database).ok().and_then(|config| config.tui.editor);
        resolve_editor_command(
            configured.as_deref(),
            self.editor_environment.visual.as_deref(),
            self.editor_environment.editor.as_deref(),
        )
    }

    pub(crate) fn config_path(&self) -> PathBuf {
        config::shared_path(&self.database).unwrap_or_else(|_| config::path(&self.database))
    }

    pub(crate) fn create_settings_path(&self) -> PathBuf {
        match self.create_settings_target {
            config::CreateConfigTarget::Shared => self.config_path(),
            config::CreateConfigTarget::Ledger => config::path(&self.database),
        }
    }

    pub(crate) fn footer_mode(&self) -> config::FooterMode {
        self.footer_mode
    }

    pub(crate) fn keymap(&self) -> config::TuiKeyMap {
        self.keymap
    }

    pub(crate) fn settings_selected(&self) -> usize {
        self.settings_selected
    }

    pub(crate) fn create_settings_target(&self) -> config::CreateConfigTarget {
        self.create_settings_target
    }

    pub(crate) fn settings_items(&self) -> Vec<SettingsItem> {
        let mut items = vec![
            SettingsItem::Editor,
            SettingsItem::Footer,
            SettingsItem::Obsidian(ObsidianSettingField::VaultName),
            SettingsItem::Obsidian(ObsidianSettingField::VaultPath),
            SettingsItem::Obsidian(ObsidianSettingField::FrontmatterKeys),
        ];
        if config::load(&self.database).is_ok_and(|config| config.create.ledger.is_some()) {
            items.push(SettingsItem::CreateDestination);
        }
        items.extend([SettingsItem::DefaultStart, SettingsItem::DefaultDue]);
        if let Ok(project) = self.current_project().and_then(|project| self.store.project(&project)) {
            items.extend(
                project
                    .issue_types
                    .into_iter()
                    .map(|issue_type| SettingsItem::DescriptionTemplate(issue_type.name)),
            );
        }
        items
    }

    pub(crate) fn create_setting(&self) -> config::CreateConfig {
        config::load(&self.database).map(|config| config.create).unwrap_or_default()
    }

    pub(crate) fn obsidian_setting(&self) -> config::ObsidianConfig {
        config::load(&self.database).map(|config| config.obsidian).unwrap_or_default()
    }

    pub(crate) fn detail(&self) -> Option<&IssueView> {
        self.detail.as_ref()
    }

    pub(crate) fn detail_notes(&self) -> &[IssueNote] {
        &self.detail_notes
    }

    pub(crate) fn detail_parent_label(&self) -> Option<String> {
        let parent = self.detail.as_ref()?.parent.as_ref()?;
        let summary = self.store.issue_summary(parent).ok();
        Some(summary.map_or_else(|| parent.clone(), |summary| format!("{parent} · {summary}")))
    }

    pub(crate) fn selected_sprint(&self) -> Option<&SprintData> {
        if self.all_stores {
            return self
                .ledger_sprints
                .selected()
                .and_then(|sprint| sprint.sides.first())
                .map(|side| &side.sprint);
        }
        self.selected_sprint_row
            .and_then(|row| self.sprints.iter().find(|sprint| sprint.row == row))
    }

    pub(crate) fn sprint_selected_from_search(&self) -> bool {
        if self.all_stores {
            self.ledger_sprints.from_search
        } else {
            self.sprint_selected_from_search
        }
    }

    pub(crate) fn sprint_search_results(&self, value: &str) -> Vec<(String, &SprintData)> {
        let needle = value.to_lowercase();
        if self.all_stores {
            return self
                .ledger_sprints
                .search(needle)
                .filter_map(|group| group.sides.first().map(|side| (group.title(), &side.sprint)))
                .collect();
        }
        self.sprints
            .iter()
            .filter(|sprint| {
                needle.is_empty()
                    || sprint.name.to_lowercase().contains(&needle)
                    || sprint.start.as_deref().is_some_and(|date| date.to_lowercase().contains(&needle))
                    || sprint.end.as_deref().is_some_and(|date| date.to_lowercase().contains(&needle))
            })
            .map(|sprint| (sprint.name.clone(), sprint))
            .collect()
    }

    pub(crate) fn selected_sprint_progress(&self) -> (usize, usize) {
        self.selected_sprint_row
            .and_then(|row| self.store.sprint_by_row(row, true).ok())
            .and_then(|sprint| sprint.issues)
            .map(|issues| {
                let done = issues.iter().filter(|issue| issue.category == "done").count();
                (done, issues.len())
            })
            .unwrap_or_default()
    }

    pub(crate) fn sprint_rows(&self) -> &[ListIssue] {
        &self.sprint_rows
    }

    pub(crate) fn sprint_selected(&self) -> usize {
        self.sprint_selected
    }

    pub(crate) fn planning_focus(&self) -> PlanningFocus {
        self.planning_focus
    }

    pub(crate) fn planning_backlog(&self) -> &Backlog {
        &self.planning_backlog
    }

    pub(crate) fn planning_sprint(&self) -> &[ListIssue] {
        &self.planning_sprint
    }

    pub(crate) fn planning_sprint_selected(&self) -> usize {
        self.planning_sprint_selected
    }

    pub(crate) fn planning_backlog_marks(&self) -> &BTreeSet<String> {
        &self.planning_backlog_marks
    }

    pub(crate) fn planning_sprint_marks(&self) -> &BTreeSet<String> {
        &self.planning_sprint_marks
    }

    pub(crate) fn planning_show_velocity(&self) -> bool {
        self.planning_show_velocity
    }

    pub(crate) fn planning_velocity(&self) -> Option<&VelocityView> {
        self.planning_velocity.as_ref()
    }

    pub(crate) fn issue_summary(&self, key: &str) -> Option<&str> {
        self.wbs_all_rows.iter().find(|row| row.key == key).map(|row| row.summary.as_str())
    }

    pub(crate) fn wbs_rows(&self) -> &[Row] {
        &self.wbs_rows
    }

    pub(crate) fn wbs_numbers(&self) -> &[String] {
        &self.wbs_numbers
    }

    pub(crate) fn wbs_selected(&self) -> usize {
        self.wbs_selected
    }

    pub(crate) fn wbs_title(&self) -> String {
        let sprint = (self.wbs_source == WbsSource::Sprint)
            .then(|| self.selected_sprint().map(|sprint| sprint.name.as_str()))
            .flatten();
        i18n::tui_wbs_title(self.lang, sprint)
    }

    pub(crate) fn wbs_uses_sprint(&self) -> bool {
        self.wbs_source == WbsSource::Sprint
    }

    pub(crate) fn calendar_mode(&self) -> CalendarMode {
        self.calendar_mode
    }

    pub fn calendar_date(&self) -> Date {
        self.calendar_date
    }

    pub fn calendar_is_week(&self) -> bool {
        self.calendar_mode == CalendarMode::Week
    }

    pub(crate) fn today(&self) -> Date {
        self.today
    }

    pub(crate) fn calendar_issues(&self) -> &[CalendarIssue] {
        &self.calendar_issues
    }

    pub(crate) fn calendar_selected(&self) -> usize {
        self.calendar_selected
    }

    pub(crate) fn calendar_week_indices(&self) -> Vec<usize> {
        let from = calendar::week_start(self.calendar_date);
        let to = crate::time::saturating_add_days(from, 6);
        calendar::sorted_issue_indices(&self.calendar_issues, from, to)
    }

    pub(crate) fn calendar_view_name(&self) -> Option<&str> {
        self.calendar_view.as_ref().map(|view| view.name.as_str())
    }

    pub(crate) fn calendar_heading(&self) -> String {
        let labels = i18n::tui_labels(self.lang);
        let period = match self.calendar_mode {
            CalendarMode::Month => format!("{:04}-{:02}", self.calendar_date.year(), self.calendar_date.month()),
            CalendarMode::Week => {
                let from = calendar::week_start(self.calendar_date);
                let to = crate::time::saturating_add_days(from, 6);
                format!("{from} – {to}")
            }
        };
        let mode = match self.calendar_mode {
            CalendarMode::Month => labels.calendar_month,
            CalendarMode::Week => labels.calendar_week,
        };
        let view = self.calendar_view_name().unwrap_or(labels.calendar_incomplete_all);
        let undated = match self.lang {
            Lang::En => format!("{} {} {}", self.calendar_undated, labels.calendar_undated, labels.issues),
            Lang::Ja => format!("{} {} {}", labels.calendar_undated, self.calendar_undated, labels.issues),
        };
        format!("{period} · {mode} · {}: {view} · {undated}", labels.view)
    }

    pub(crate) fn burndown_points(&self) -> Vec<crate::viz::burndown::BurndownPoint> {
        self.selected_sprint_row
            .and_then(|row| self.store.burndown_at(SprintAt::Row(row)).ok())
            .map(|report| {
                report
                    .days
                    .into_iter()
                    .filter_map(|day| {
                        crate::viz::geometry::parse_day(&day.date).map(|date| crate::viz::burndown::BurndownPoint::new(date, day.remaining as f64))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn handle_command_key(&mut self, key: Key) -> AppResult<()> {
        match key {
            Key::Esc => {
                self.command_line = None;
                self.command_history.reset_navigation();
            }
            Key::Backspace => {
                let Some(line) = self.command_line.as_mut() else { return Ok(()) };
                if line.input.is_empty() {
                    self.command_line = None;
                    self.command_history.reset_navigation();
                } else {
                    line.input.pop();
                    self.refresh_command_candidates()?;
                }
            }
            Key::Up => {
                let draft = self.command_line.as_ref().map_or_else(String::new, |line| line.input.clone());
                if let Some(value) = self.command_history.older(&draft).map(str::to_owned)
                    && let Some(line) = self.command_line.as_mut()
                {
                    line.input = value;
                    self.refresh_command_candidates()?;
                }
            }
            Key::Down => {
                if let Some(value) = self.command_history.newer().map(str::to_owned)
                    && let Some(line) = self.command_line.as_mut()
                {
                    line.input = value;
                    self.refresh_command_candidates()?;
                }
            }
            Key::Tab => {
                self.refresh_command_candidates()?;
                let candidate = self
                    .command_line
                    .as_ref()
                    .and_then(|line| line.candidates.first())
                    .map(|candidate| candidate.value.clone());
                if let Some(mut value) = candidate {
                    if command::spec_named(&value).is_some() {
                        value.push(' ');
                    }
                    if let Some(line) = self.command_line.as_mut() {
                        line.input = value;
                    }
                    self.refresh_command_candidates()?;
                }
            }
            Key::Enter => {
                let input = self.command_line.take().map_or_else(String::new, |line| line.input);
                self.command_history.push(&input);
                if !input.trim().is_empty()
                    && let Err(error) = self.execute_command_text(&input)
                {
                    self.report_error(&error);
                }
            }
            Key::Char(character) => {
                if let Some(line) = self.command_line.as_mut() {
                    line.input.push(character);
                }
                self.refresh_command_candidates()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn refresh_command_candidates(&mut self) -> AppResult<()> {
        let Some(input) = self.command_line.as_ref().map(|line| line.input.clone()) else {
            return Ok(());
        };
        let mut values = command::CompletionValues::default();
        if let Ok(project) = self.current_project().and_then(|project| self.store.project(&project)) {
            values.statuses = project.statuses.into_iter().map(|status| status.name).collect();
            values.issue_types = project.issue_types.into_iter().map(|issue_type| issue_type.name).collect();
            values.priorities = project.priorities.into_iter().map(|priority| priority.name).collect();
            values.priorities.push("none".to_owned());
        }
        values.ledgers = self.ledger_names().into_iter().map(str::to_owned).collect();
        values.sprint_numbers = if let Some(view) = self.ledger_sprint_view() {
            view.selected()
                .into_iter()
                .flat_map(|group| group.sides.iter())
                .map(|side| side.sprint.id.to_string())
                .collect()
        } else {
            self.sprints.iter().map(|sprint| sprint.id.to_string()).collect()
        };
        values.settings = [
            "editor",
            "footer",
            "vault-name",
            "vault-path",
            "frontmatter-keys",
            "default-start",
            "default-due",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        if let Ok(project) = self.current_project()
            && !self.all_stores
        {
            values.views = self.store.views(&project)?.into_iter().map(|view| view.name).collect();
        }
        let mut issue_keys = BTreeSet::new();
        issue_keys.extend(self.rows.iter().map(|row| split_row_key(&row.key).1.to_owned()));
        issue_keys.extend(self.sprint_rows.iter().map(|issue| issue.key.clone()));
        issue_keys.extend(self.planning_backlog.matching().map(|issue| issue.key.clone()));
        issue_keys.extend(self.planning_sprint.iter().map(|issue| issue.key.clone()));
        issue_keys.extend(self.wbs_all_rows.iter().map(|row| row.key.clone()));
        issue_keys.extend(self.calendar_issues.iter().map(|issue| split_row_key(&issue.key).1.to_owned()));
        issue_keys.extend(self.detail.iter().map(|issue| issue.key.clone()));
        values.issue_keys = issue_keys.into_iter().collect();

        let screen = command_screen(self.screen);
        let candidates = command::complete(&input, &values)
            .into_iter()
            .filter(|candidate| {
                let name = if candidate.value == "points suggest all" {
                    "points suggest"
                } else {
                    &candidate.value
                };
                command::spec_named(name).is_none_or(|spec| spec.screens.contains(&screen))
            })
            .collect();
        if let Some(line) = self.command_line.as_mut() {
            line.candidates = candidates;
        }
        Ok(())
    }

    fn execute_command_text(&mut self, input: &str) -> AppResult<()> {
        let parsed = match command::parse(input) {
            Ok(parsed) => parsed,
            Err(ParseError::Empty) => return Ok(()),
            Err(ParseError::UnterminatedQuote) => {
                self.status = Some(i18n::tui_command_unterminated_quote(self.lang).to_owned());
                return Ok(());
            }
            Err(ParseError::Unknown { name, suggestion }) => {
                self.status = Some(i18n::tui_command_unknown(self.lang, &name, suggestion));
                return Ok(());
            }
        };
        let screen = command_screen(self.screen);
        if !command::COMMANDS
            .iter()
            .any(|spec| spec.id == parsed.id && spec.screens.contains(&screen))
        {
            self.command_unavailable();
            return Ok(());
        }
        if self.all_stores
            && (matches!(parsed.id, CommandId::Filter | CommandId::View | CommandId::ViewSave)
                || (parsed.id == CommandId::Sort && self.screen == Screen::List))
        {
            self.not_in_all_stores();
            return Ok(());
        }
        if self.all_stores
            && matches!(self.screen, Screen::List | Screen::Sprint | Screen::Planning)
            && matches!(
                parsed.id,
                CommandId::Create
                    | CommandId::Duplicate
                    | CommandId::Points
                    | CommandId::Transition
                    | CommandId::Priority
                    | CommandId::Due
                    | CommandId::Start
                    | CommandId::Dates
                    | CommandId::Prop
                    | CommandId::SprintMove
                    | CommandId::Open
            )
            || (self.all_stores && self.screen == Screen::List && parsed.id == CommandId::SprintAdd)
        {
            self.focus_issue_for_command()?;
        }
        if matches!(
            parsed.id,
            CommandId::Transition
                | CommandId::Priority
                | CommandId::Due
                | CommandId::Start
                | CommandId::Dates
                | CommandId::Prop
                | CommandId::Points
                | CommandId::Edit
                | CommandId::Comment
                | CommandId::SprintAdd
                | CommandId::SprintMove
                | CommandId::Backlog
                | CommandId::Open
        ) && self.command_targets().is_empty()
            && !(parsed.id == CommandId::Transition && parsed.args.is_empty() && self.screen == Screen::Calendar)
        {
            self.command_unavailable();
            return Ok(());
        }
        match parsed.id {
            CommandId::Create => self.open_create_prefilled(&parsed.args),
            CommandId::Duplicate => self.open_duplicate(&parsed.args),
            CommandId::Transition if parsed.args.is_empty() => self.open_status(),
            CommandId::Transition => {
                let targets = self.command_targets();
                if targets.is_empty() {
                    self.command_unavailable();
                    return Ok(());
                }
                let status = parsed.args.join(" ");
                if self.all_stores && matches!(self.screen, Screen::Sprint | Screen::Planning) {
                    return self.apply_issue_targets_by_ledger(targets, |store, key, version| {
                        store.transition_issue_with_descendants(&key, &status, Some(version), "tui").map(|_| ())
                    });
                }
                let result = targets.into_iter().try_for_each(|(key, version)| {
                    self.store
                        .transition_issue_with_descendants(&key, &status, Some(version), "tui")
                        .map(|_| ())
                });
                self.finish_write(result)
            }
            CommandId::Priority if parsed.args.is_empty() => self.open_properties(),
            CommandId::Priority => {
                let priority = command_optional_value(&parsed.args, self.lang)?;
                self.edit_command_targets(|version| EditIssueInput {
                    priority: Some(priority.clone()),
                    if_version: Some(version),
                    ..EditIssueInput::default()
                })
            }
            CommandId::Due if parsed.args.is_empty() => self.open_dates(),
            CommandId::Due => {
                let due = command_optional_value(&parsed.args, self.lang)?;
                self.edit_command_targets(|version| EditIssueInput {
                    due: Some(due.clone()),
                    if_version: Some(version),
                    ..EditIssueInput::default()
                })
            }
            CommandId::Start if parsed.args.is_empty() => self.open_dates(),
            CommandId::Start => {
                let start = command_optional_value(&parsed.args, self.lang)?;
                self.edit_command_targets(|version| EditIssueInput {
                    start: Some(start.clone()),
                    if_version: Some(version),
                    ..EditIssueInput::default()
                })
            }
            CommandId::Dates => self.open_dates(),
            CommandId::Prop => self.open_properties(),
            CommandId::PointsSuggest => self.command_point_suggestions(&parsed.args),
            CommandId::Points if parsed.args.is_empty() => {
                self.open_planning_points();
                Ok(())
            }
            CommandId::Points => {
                let points = command_points(&parsed.args, self.lang)?;
                self.edit_command_targets(|version| EditIssueInput {
                    points: Some(points),
                    if_version: Some(version),
                    ..EditIssueInput::default()
                })
            }
            CommandId::Edit => self.edit_description(),
            CommandId::Comment => self.add_comment(),
            CommandId::SprintAdd if parsed.args.is_empty() && self.screen == Screen::Planning => self.move_planning_to_sprint(),
            CommandId::SprintAdd if parsed.args.is_empty() && self.screen == Screen::Sprint => self.open_sprint_move(),
            CommandId::SprintAdd if parsed.args.is_empty() => self.open_issue_sprint_move(),
            CommandId::SprintAdd => self.command_sprint_add(&parsed.args),
            CommandId::SprintMove if self.screen == Screen::Sprint => self.open_sprint_move(),
            CommandId::SprintMove => self.open_issue_sprint_move(),
            CommandId::Backlog => self.move_planning_to_backlog(),
            CommandId::SprintNew => self.command_group_sprint(sprint_group_dialog::Command::New),
            CommandId::SprintEdit => self.command_group_sprint(sprint_group_dialog::Command::Edit),
            CommandId::SprintStart => self.command_group_sprint(sprint_group_dialog::Command::Start),
            CommandId::SprintComplete => self.command_group_sprint(sprint_group_dialog::Command::Complete),
            CommandId::SprintDelete => self.command_group_sprint(sprint_group_dialog::Command::Delete),
            CommandId::SprintLink => self.command_group_sprint(sprint_group_dialog::Command::Link),
            CommandId::SprintUnlink => self.command_group_sprint(sprint_group_dialog::Command::Unlink),
            CommandId::Store if parsed.args.is_empty() => {
                self.open_ledger_choice();
                Ok(())
            }
            CommandId::Store => self.switch_ledger(&one_argument(&parsed.args, self.lang)?),
            CommandId::StoreAll => self.set_all_stores(!self.all_stores),
            CommandId::Inbox => self.command_import_inbox(&parsed.args),
            CommandId::Filter => self.open_filter(),
            CommandId::Sort if self.screen == Screen::List => {
                self.open_sort();
                Ok(())
            }
            CommandId::Sort if self.screen == Screen::Sprint => {
                self.sprint_sort = self.sprint_sort.next();
                self.sort_sprint_rows();
                Ok(())
            }
            CommandId::Sort => {
                self.planning_backlog.cycle_sort();
                Ok(())
            }
            CommandId::View if parsed.args.is_empty() && self.screen == Screen::Calendar => self.open_calendar_views(),
            CommandId::View if parsed.args.is_empty() => self.open_views(),
            CommandId::View if self.screen == Screen::Calendar => {
                self.calendar_view = Some(self.store.view_by_unique_name(&one_argument(&parsed.args, self.lang)?)?);
                self.reload_calendar()
            }
            CommandId::View => {
                let view = self.store.view_by_unique_name(&one_argument(&parsed.args, self.lang)?)?;
                self.apply_saved_view(&view)
            }
            CommandId::ViewSave if parsed.args.is_empty() => {
                self.open_view_save();
                Ok(())
            }
            CommandId::ViewSave => {
                let name = one_argument(&parsed.args, self.lang)?;
                let project = self.current_project()?;
                let definition = self.current_view_definition()?;
                self.save_current_view(&project, &name, definition, false)
            }
            CommandId::Goto => self.command_goto(&one_argument(&parsed.args, self.lang)?),
            CommandId::SetFooter => {
                self.modal = Some(Modal::FooterSetting {
                    selected: match self.footer_mode {
                        config::FooterMode::Full => 0,
                        config::FooterMode::Compact => 1,
                        config::FooterMode::Hidden => 2,
                    },
                });
                Ok(())
            }
            CommandId::Set => self.command_set(&parsed.args),
            CommandId::Open => self.open_selected_notes(),
            CommandId::Reload => {
                self.restart_note_index()?;
                self.reload()?;
                self.status.get_or_insert_with(|| i18n::tui_labels(self.lang).refreshed.to_owned());
                Ok(())
            }
            CommandId::Help => {
                let command = if parsed.args.is_empty() {
                    None
                } else {
                    let name = parsed.args.join(" ");
                    Some(
                        command::spec_named(&name)
                            .ok_or_else(|| AppError::Invalid(i18n::tui_command_unknown(self.lang, &name, None)))?
                            .id,
                    )
                };
                self.modal = Some(Modal::Help(HelpDialog::new(command.map_or(HelpPage::Commands, HelpPage::Command))));
                Ok(())
            }
            CommandId::Quit => {
                self.quit = true;
                Ok(())
            }
        }
    }

    fn command_point_suggestions(&mut self, arguments: &[String]) -> AppResult<()> {
        let all = match arguments {
            [] => false,
            [argument] if argument == "all" => true,
            _ => return Err(AppError::Invalid(i18n::tui_point_suggest_usage(self.lang).to_owned())),
        };
        if self.points_job.is_some() {
            self.status = Some(i18n::tui_point_suggest_busy(self.lang).to_owned());
            return Ok(());
        }
        if !all && self.all_stores && matches!(self.screen, Screen::Planning | Screen::Sprint) {
            return self.command_ledger_point_suggestions();
        }
        if !self.pending_points.contains_key(&self.database) && !all && self.screen == Screen::List && self.all_stores {
            self.focus_selected_row()?;
        }
        if let Some(report) = self.pending_points.remove(&self.database) {
            self.modal = Some(Modal::PointSuggestions(point_suggestions::Dialog::new(self.database.clone(), report)));
            return Ok(());
        }
        let project = if all { Some(self.point_suggestion_project()?) } else { None };
        let keys = if all {
            Vec::new()
        } else {
            let keys = self.command_targets().into_iter().map(|(key, _)| key).collect::<Vec<_>>();
            if keys.is_empty() {
                self.command_unavailable();
                return Ok(());
            }
            keys
        };
        let plan = self.store.prepare_point_suggestions(&keys, project.as_deref(), self.lang)?;
        if plan.count() == 0 {
            self.status = Some(i18n::point_suggest_empty(self.lang).to_owned());
        } else {
            self.points_job = Some(point_suggestions::Job::start(self.database.clone(), plan, self.lang));
        }
        Ok(())
    }

    fn point_suggestion_project(&self) -> AppResult<String> {
        let project = match self.screen {
            Screen::List => self
                .selected_row()
                .filter(|row| !self.all_stores || split_row_key(&row.key).0 == self.active_store.as_deref())
                .map(|row| row.project.as_str()),
            Screen::Detail => self.detail.as_ref().map(|issue| issue.project.as_str()),
            Screen::Sprint => self
                .sprint_rows
                .get(self.sprint_selected)
                .filter(|issue| !self.all_stores || split_row_key(&issue.key).0 == self.active_store.as_deref())
                .map(|issue| issue.project.as_str())
                .or_else(|| self.active_sprint_project()),
            Screen::Planning => self
                .planning_selected_issue()
                .filter(|issue| !self.all_stores || split_row_key(&issue.key).0 == self.active_store.as_deref())
                .map(|issue| issue.project.as_str())
                .or_else(|| self.active_sprint_project()),
            Screen::Wbs => self.wbs_rows.get(self.wbs_selected).map(|row| row.project.as_str()),
            _ => None,
        };
        if let Some(project) = project {
            return Ok(project.to_owned());
        }
        if self.all_stores {
            return self
                .store
                .projects()?
                .projects
                .into_iter()
                .next()
                .map(|project| project.key)
                .ok_or_else(|| AppError::NotFound("project".to_owned()));
        }
        self.current_project()
    }

    fn poll_point_suggestions(&mut self) -> bool {
        let result = match self.points_job.as_ref().map(|job| job.receiver.try_recv()) {
            Some(Ok(result)) => result,
            Some(Err(TryRecvError::Disconnected)) => Err(AppError::Internal(i18n::tui_point_suggest_worker_error(self.lang).to_owned())),
            _ => return false,
        };
        let job = self.points_job.take().expect("received point suggestions");
        match result {
            Ok(report)
                if job.database == self.database
                    && self.modal.is_none()
                    && self.command_line.is_none()
                    && !self.planning_backlog.editing()
                    && self.point_suggestions_available() =>
            {
                self.status = None;
                self.modal = Some(Modal::PointSuggestions(point_suggestions::Dialog::new(self.database.clone(), report)));
            }
            Ok(report) => {
                self.status = None;
                self.pending_points.insert(job.database.clone(), report);
            }
            Err(error) => self.status = Some(error.render(false, self.lang)),
        }
        if let Some((database, plan)) = self.points_queue.pop_front() {
            self.points_job = Some(point_suggestions::Job::start(database, plan, self.lang));
        }
        true
    }

    fn apply_point_suggestions(&mut self, mut dialog: point_suggestions::Dialog) -> AppResult<()> {
        if dialog.database != self.database {
            self.pending_points.insert(dialog.database, dialog.report);
            self.status = Some(i18n::tui_point_suggest_other_ledger(self.lang).to_owned());
            return Ok(());
        }
        let selected = dialog.selected_rows();
        let applied = suggest::apply(&mut self.store, &mut dialog.report, &selected, "tui", self.lang);
        let warning = (applied > 0).then(|| self.after_write()).flatten();
        self.reload()?;
        let mut status = i18n::point_suggest_applied(self.lang, applied, selected.len() - applied);
        if let Some(row) = selected
            .iter()
            .map(|&index| &dialog.report.suggestions[index])
            .find(|row| matches!(row.status, SuggestionStatus::Skipped | SuggestionStatus::Failed))
        {
            status.push_str(&format!(" · {} {}", row.key, row.reason));
        }
        if let Some(warning) = warning {
            status.push_str(&format!(" · {warning}"));
        }
        self.status = Some(status);
        let notices = self.store.take_point_notices();
        self.show_point_notices(&notices);
        Ok(())
    }

    fn edit_command_targets(&mut self, edit: impl Fn(i64) -> EditIssueInput) -> AppResult<()> {
        let targets = self.command_targets();
        if targets.is_empty() {
            self.command_unavailable();
            return Ok(());
        }
        if self.all_stores && matches!(self.screen, Screen::Sprint | Screen::Planning) {
            return self.apply_issue_targets_by_ledger(targets, |store, key, version| store.edit_issue(&key, edit(version), "tui").map(|_| ()));
        }
        let result = (|| {
            if let [(key, version)] = targets.as_slice() {
                return self.store.edit_issue(key, edit(*version), "tui").map(|_| ());
            }
            let mut targets = targets
                .into_iter()
                .map(|(key, version)| {
                    let issue = self.store.issue(&key, false, false)?;
                    Ok((issue.hierarchy, key, edit(version)))
                })
                .collect::<AppResult<Vec<_>>>()?;
            targets.sort_by_key(|(hierarchy, _, _)| std::cmp::Reverse(*hierarchy));
            let protected = targets
                .iter()
                .filter(|(hierarchy, _, input)| *hierarchy == 0 && input.points.flatten().is_some())
                .map(|(_, key, _)| key.clone())
                .collect();
            targets
                .into_iter()
                .try_for_each(|(_, key, input)| self.store.edit_issue_protecting_points(&key, input, "tui", &protected).map(|_| ()))
        })();
        self.finish_write(result)
    }

    fn command_import_inbox(&mut self, arguments: &[String]) -> AppResult<()> {
        if !arguments.is_empty() {
            return Err(AppError::Invalid(i18n::tui_command_expected_no_values(self.lang).to_owned()));
        }
        let shown = self.shown_ledgers();
        if shown.is_empty() {
            self.status = Some(match self.lang {
                Lang::En => "inbox import needs a ledger".to_owned(),
                Lang::Ja => "inbox の取り込みは台帳でのみ使えます".to_owned(),
            });
            return Ok(());
        }

        let now = Instant::now();
        let mut started = Vec::new();
        let mut failed = Vec::new();
        for (label, root, selector) in shown {
            if self.sync_launcher.launch_importing_inbox(&root, &selector) {
                self.last_sync_launch.insert(label.clone(), now);
                started.push(label);
            } else {
                failed.push(label);
            }
        }

        let started = started.join(", ");
        let failed = failed.join(", ");
        self.status = Some(match (self.lang, started.is_empty(), failed.is_empty()) {
            (Lang::En, false, true) => format!("Importing the inbox of {started}"),
            (Lang::En, true, false) => {
                format!("Could not start the inbox import of {failed} (sync is off or there is no remote)")
            }
            (Lang::En, false, false) => {
                format!("Importing the inbox of {started}; could not start the inbox import of {failed} (sync is off or there is no remote)")
            }
            (Lang::Ja, false, true) => format!("inbox を取り込み中: {started}"),
            (Lang::Ja, true, false) => format!("inbox の取り込みを開始できません: {failed}（同期が off か remote が無い）"),
            (Lang::Ja, false, false) => {
                format!("inbox を取り込み中: {started}．inbox の取り込みを開始できません: {failed}（同期が off か remote が無い）")
            }
            (_, true, true) => unreachable!("a shown ledger is either started or failed"),
        });
        Ok(())
    }

    fn command_targets(&self) -> Vec<(String, i64)> {
        if self.all_stores
            && (self.screen == Screen::Sprint
                || (self.screen == Screen::Planning && self.planning_backlog_marks.is_empty() && self.planning_sprint_marks.is_empty()))
        {
            let issue = if self.screen == Screen::Planning {
                self.planning_selected_issue()
            } else {
                self.sprint_rows.get(self.sprint_selected)
            };
            return issue.map(|issue| (issue.key.clone(), issue.version)).into_iter().collect();
        }
        if self.screen != Screen::Planning || (self.planning_backlog_marks.is_empty() && self.planning_sprint_marks.is_empty()) {
            return self.selected_identity().into_iter().collect();
        }
        self.planning_backlog
            .all()
            .filter(|issue| self.planning_backlog_marks.contains(&issue.key))
            .chain(
                self.planning_sprint
                    .iter()
                    .filter(|issue| self.planning_sprint_marks.contains(&issue.key)),
            )
            .map(|issue| (issue.key.clone(), issue.version))
            .collect()
    }

    fn command_sprint_add(&mut self, arguments: &[String]) -> AppResult<()> {
        let number = one_argument(arguments, self.lang)?
            .parse::<i64>()
            .map_err(|_| AppError::Invalid(i18n::tui_command_sprint_number(self.lang).to_owned()))?;
        if self.all_stores && self.screen == Screen::Planning {
            return self.move_ledger_planning_issues(false, Some(number));
        }
        if self.all_stores && self.screen == Screen::Sprint {
            return self.apply_issue_targets_by_ledger(self.command_targets(), |store, key, _| {
                store.add_to_sprint_at(SprintAt::Number(number), &[key], "tui").map(|_| ())
            });
        }
        let keys = self.command_targets().into_iter().map(|(key, _)| key).collect::<Vec<_>>();
        if keys.is_empty() {
            self.command_unavailable();
            return Ok(());
        }
        let result = self.store.add_to_sprint_at(SprintAt::Number(number), &keys, "tui").map(|_| ());
        if self.screen == Screen::Planning {
            self.finish_planning_write(result).map(|_| ())
        } else {
            self.finish_write(result)
        }
    }

    fn command_goto(&mut self, input: &str) -> AppResult<()> {
        let (ledger, key) = split_row_key(input);
        if let Some(ledger) = ledger {
            self.focus(ledger)?;
        }
        let issue = self.store.issue(key, true, true)?;
        self.detail_notes = self.notes_for_key(key)?;
        self.detail = Some(issue);
        self.detail_scroll = 0;
        self.detail_return = self.screen;
        self.screen = Screen::Detail;
        Ok(())
    }

    fn command_set(&mut self, arguments: &[String]) -> AppResult<()> {
        let [item, values @ ..] = arguments else {
            return Err(AppError::Invalid(i18n::tui_command_setting_value(self.lang).to_owned()));
        };
        if values.is_empty() {
            return Err(AppError::Invalid(i18n::tui_command_setting_value(self.lang).to_owned()));
        }
        let value = values.join(" ");
        match item.as_str() {
            "editor" | "tui.editor" => {
                self.save_editor_setting(&value)?;
            }
            "footer" | "tui.footer" => {
                let mode = match value.as_str() {
                    "full" => config::FooterMode::Full,
                    "compact" => config::FooterMode::Compact,
                    "hidden" => config::FooterMode::Hidden,
                    _ => return Err(AppError::Invalid(i18n::tui_command_footer_value(self.lang).to_owned())),
                };
                self.set_footer_mode(mode);
            }
            "vault-name" | "obsidian.vault_name" => self.save_obsidian_command(ObsidianSettingField::VaultName, &value)?,
            "vault-path" | "obsidian.vault_path" => self.save_obsidian_command(ObsidianSettingField::VaultPath, &value)?,
            "frontmatter-keys" | "obsidian.frontmatter_keys" => {
                self.save_obsidian_command(ObsidianSettingField::FrontmatterKeys, &value)?;
            }
            "default-start" | "create.default_start" => {
                self.save_create_date_setting(true, &value)?;
            }
            "default-due" | "create.default_due" => {
                self.save_create_date_setting(false, &value)?;
            }
            _ => return Err(AppError::Invalid(i18n::tui_command_unknown_setting(self.lang, item))),
        }
        Ok(())
    }

    fn save_obsidian_command(&mut self, field: ObsidianSettingField, value: &str) -> AppResult<()> {
        let mut loaded = config::load(&self.database)?;
        match field {
            ObsidianSettingField::VaultName => loaded.obsidian.vault_name = (!value.trim().is_empty()).then(|| value.trim().to_owned()),
            ObsidianSettingField::VaultPath => loaded.obsidian.vault_path = (!value.trim().is_empty()).then(|| value.trim().to_owned()),
            ObsidianSettingField::FrontmatterKeys => {
                let values = value
                    .split([',', ' '])
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>();
                loaded.obsidian.frontmatter_keys = if values.is_empty() { vec!["tickets".to_owned()] } else { values };
            }
        }
        config::save(&self.database, &loaded)?;
        self.restart_note_index()?;
        self.status = Some(i18n::tui_labels(self.lang).settings_saved.to_owned());
        Ok(())
    }

    fn command_unavailable(&mut self) {
        self.status = Some(i18n::tui_command_unavailable(self.lang).to_owned());
    }

    fn handle_list_key(&mut self, key: Key) -> AppResult<()> {
        if self.all_stores {
            match key {
                Key::Char('b' | '/' | 'f' | 'o' | 'v') => {
                    self.not_in_all_stores();
                    return Ok(());
                }
                Key::Char('x') => return self.toggle_all_stores_done(),
                Key::Char('Z') => {
                    self.expand_all_stores();
                    return self.rebuild_rows();
                }
                // What acts on the selected issue acts in its ledger (05 §9.4).
                Key::Enter | Key::Char('O') => self.focus_selected_row()?,
                Key::Esc => return Ok(()),
                _ => {}
            }
        }
        if is_direction_key(key, Key::Right, self.keymap.right) {
            self.expand_selected()?;
            return Ok(());
        }
        if is_direction_key(key, Key::Left, self.keymap.left) {
            self.collapse_or_parent()?;
            return Ok(());
        }
        if let Some(step) = self.movement(key) {
            self.move_selection(step);
            return Ok(());
        }
        match key {
            Key::Enter => self.enter_selected()?,
            Key::Char(' ') => self.toggle_selected_fold()?,
            Key::Esc => self.clear_search()?,
            Key::Char('b') => self.toggle_backlog()?,
            Key::Char('/') => self.modal = Some(Modal::Search { value: String::new() }),
            Key::Char('f') => self.open_filter()?,
            Key::Char('o') => self.open_sort(),
            Key::Char('v') => self.open_views()?,
            Key::Char('x') => self.toggle_done()?,
            Key::Char('z') => {
                self.expanded.clear();
                self.rebuild_rows()?;
            }
            Key::Char('Z') => {
                self.expand_all();
                self.rebuild_rows()?;
            }
            Key::Char('O') => self.open_selected_notes()?,
            Key::Char('r') => {
                self.restart_note_index()?;
                self.reload()?;
                self.status.get_or_insert_with(|| i18n::tui_labels(self.lang).refreshed.to_owned());
            }
            Key::Char('?') => self.modal = Some(Modal::Help(HelpDialog::new(HelpPage::Keys))),
            Key::Char('q') => self.quit = true,
            _ => {}
        }
        Ok(())
    }

    fn handle_detail_key(&mut self, key: Key) -> AppResult<()> {
        if is_direction_key(key, Key::Left, self.keymap.left) || matches!(key, Key::Esc | Key::Char('q')) {
            self.close_detail();
            return Ok(());
        }
        if let Some(step) = self.movement(key) {
            self.detail_scroll = match step {
                isize::MIN => 0,
                isize::MAX => self.detail_max_scroll.get(),
                // One line at a time scrolls on as before; half pages stop at the end.
                -1 | 1 => self.detail_scroll.saturating_add_signed(step as i16),
                _ => {
                    let max = self.detail_max_scroll.get();
                    let scrolled = self.detail_scroll.saturating_add_signed(i16::try_from(step).unwrap_or(i16::MAX));
                    if step > 0 { scrolled.min(max.max(self.detail_scroll)) } else { scrolled }
                }
            };
            return Ok(());
        }
        match key {
            Key::Char('O') => self.open_selected_notes()?,
            Key::Char('r') => {
                self.restart_note_index()?;
                self.reload()?;
                self.status.get_or_insert_with(|| i18n::tui_labels(self.lang).refreshed.to_owned());
            }
            Key::Char('?') => self.modal = Some(Modal::Help(HelpDialog::new(HelpPage::Keys))),
            _ => {}
        }
        Ok(())
    }

    fn handle_sprint_key(&mut self, key: Key) -> AppResult<()> {
        if let Some(step) = self.movement(key) {
            self.sprint_selected = moved(self.sprint_selected, step, self.sprint_rows.len());
            return Ok(());
        }
        match key {
            Key::Char('[') => self.cycle_sprint(-1)?,
            Key::Char(']') => self.cycle_sprint(1)?,
            Key::Char('/') => {
                self.modal = Some(Modal::SprintSearch {
                    value: String::new(),
                    selected: 0,
                });
            }
            Key::Char('o') => {
                self.sprint_sort = self.sprint_sort.next();
                self.sort_sprint_rows();
            }
            Key::Char('x') => {
                self.toggle_sprint_done()?;
            }
            Key::Enter => self.enter_sprint_issue()?,
            Key::Char('O') => self.open_selected_notes()?,
            Key::Char('r') => {
                self.restart_note_index()?;
                self.reload()?;
                self.status.get_or_insert_with(|| i18n::tui_labels(self.lang).refreshed.to_owned());
            }
            Key::Char('?') => self.modal = Some(Modal::Help(HelpDialog::new(HelpPage::Keys))),
            Key::Char('q') => self.quit = true,
            _ => {}
        }
        Ok(())
    }

    fn handle_planning_key(&mut self, key: Key) -> AppResult<()> {
        if is_direction_key(key, Key::Left, self.keymap.left) {
            self.planning_focus = PlanningFocus::Backlog;
            return Ok(());
        }
        if is_direction_key(key, Key::Right, self.keymap.right) {
            self.planning_focus = PlanningFocus::Sprint;
            return Ok(());
        }
        if let Some(step) = self.movement(key) {
            match self.planning_focus {
                PlanningFocus::Backlog => {
                    let cursor = moved(self.planning_backlog.cursor(), step, self.planning_backlog.row_count());
                    self.planning_backlog.set_cursor(cursor);
                }
                PlanningFocus::Sprint => {
                    self.planning_sprint_selected = moved(self.planning_sprint_selected, step, self.planning_sprint.len());
                }
            }
            return Ok(());
        }
        match key {
            Key::Esc if !self.planning_backlog.filter().is_empty() => self.planning_backlog.clear_filter(),
            Key::Char('[') => self.cycle_sprint(-1)?,
            Key::Char(']') => self.cycle_sprint(1)?,
            Key::Enter | Key::Char(' ') if self.planning_focus == PlanningFocus::Backlog && self.planning_backlog.toggle_selected_group() => {}
            Key::Char(' ') => self.toggle_planning_mark(),
            Key::Char('m') => match self.planning_focus {
                PlanningFocus::Backlog => self.move_planning_to_sprint()?,
                PlanningFocus::Sprint => self.move_planning_to_backlog()?,
            },
            Key::Char('o') => self.planning_backlog.cycle_sort(),
            Key::Char('p') => self.planning_backlog.toggle_grouping(),
            Key::Char('z') => self.planning_backlog.set_all_open(false),
            Key::Char('Z') => self.planning_backlog.set_all_open(true),
            Key::Char('V') => {
                self.planning_show_velocity = !self.planning_show_velocity;
                if self.all_stores && self.planning_show_velocity {
                    self.reload_ledger_sprint_rows()?;
                }
            }
            Key::Char('/') => {
                self.planning_focus = PlanningFocus::Backlog;
                self.planning_backlog.begin_search();
            }
            Key::Enter => self.enter_planning_issue()?,
            Key::Char('O') => self.open_selected_notes()?,
            Key::Char('r') => {
                self.restart_note_index()?;
                self.reload()?;
                self.status.get_or_insert_with(|| i18n::tui_labels(self.lang).refreshed.to_owned());
            }
            Key::Char('?') => self.modal = Some(Modal::Help(HelpDialog::new(HelpPage::Keys))),
            Key::Char('q') => self.quit = true,
            _ => {}
        }
        Ok(())
    }

    fn handle_wbs_key(&mut self, key: Key) -> AppResult<()> {
        if key == Key::Char('T') {
            self.center_wbs_window(crate::clock::today()?);
            return Ok(());
        }
        if is_direction_key(key, Key::Right, self.keymap.right) {
            self.expand_wbs_selected()?;
            return Ok(());
        }
        if is_direction_key(key, Key::Left, self.keymap.left) {
            self.collapse_wbs_or_select_parent()?;
            return Ok(());
        }
        if let Some(step) = self.movement(key) {
            self.wbs_selected = moved(self.wbs_selected, step, self.wbs_rows.len());
            return Ok(());
        }
        match key {
            Key::Char('[') => self.wbs_window = shift_window(self.wbs_window, -7.0),
            Key::Char(']') => self.wbs_window = shift_window(self.wbs_window, 7.0),
            Key::Char(' ') => self.toggle_wbs_selected()?,
            Key::Char('z') => {
                self.collapse_all_wbs();
                self.rebuild_wbs_rows()?;
            }
            Key::Char('Z') => {
                self.wbs_collapsed.clear();
                self.rebuild_wbs_rows()?;
            }
            Key::Char('+') => {
                self.wbs_zoom = self.wbs_zoom.saturating_sub(1);
                self.center_wbs_window(crate::clock::today()?);
            }
            Key::Char('-') => {
                self.wbs_zoom = (self.wbs_zoom + 1).min(WBS_ZOOM_DAYS.len() - 1);
                self.center_wbs_window(crate::clock::today()?);
            }
            Key::Char('a') => self.set_wbs_all(),
            Key::Char('t') => self.center_wbs_window(crate::clock::today()?),
            Key::Char('v') => self.toggle_wbs_source()?,
            Key::Char('x') if self.wbs_source == WbsSource::Sprint => self.toggle_sprint_done()?,
            Key::Enter => self.enter_wbs_issue()?,
            Key::Char('r') => {
                self.restart_note_index()?;
                self.reload()?;
                self.status.get_or_insert_with(|| i18n::tui_labels(self.lang).refreshed.to_owned());
            }
            Key::Char('?') => self.modal = Some(Modal::Help(HelpDialog::new(HelpPage::Keys))),
            Key::Char('q') => self.quit = true,
            _ => {}
        }
        Ok(())
    }

    fn handle_calendar_key(&mut self, key: Key) -> AppResult<()> {
        if key == Key::Char('T') {
            self.calendar_date = self.today;
            self.calendar_selected = 0;
            return Ok(());
        }
        if is_direction_key(key, Key::Left, self.keymap.left) {
            self.move_calendar_day(-1);
            return Ok(());
        }
        if is_direction_key(key, Key::Right, self.keymap.right) {
            self.move_calendar_day(1);
            return Ok(());
        }
        if self.calendar_mode == CalendarMode::Week
            && let Some(step) = self.movement(key)
        {
            let rows = self.calendar_week_indices().len();
            self.calendar_selected = moved(self.calendar_selected, step, rows);
            return Ok(());
        }
        if self.calendar_mode == CalendarMode::Month
            && let Some(step) = self.movement(key)
        {
            self.calendar_date = match step {
                isize::MIN => calendar::first_of_month(self.calendar_date),
                isize::MAX => calendar::last_of_month(self.calendar_date),
                _ => add_calendar_days(self.calendar_date, step.saturating_mul(7)),
            };
            return Ok(());
        }
        match key {
            Key::Char('[') => {
                self.calendar_date = match self.calendar_mode {
                    CalendarMode::Month => calendar::shift_month(self.calendar_date, -1),
                    CalendarMode::Week => add_calendar_days(self.calendar_date, -7),
                };
                self.calendar_selected = 0;
            }
            Key::Char(']') => {
                self.calendar_date = match self.calendar_mode {
                    CalendarMode::Month => calendar::shift_month(self.calendar_date, 1),
                    CalendarMode::Week => add_calendar_days(self.calendar_date, 7),
                };
                self.calendar_selected = 0;
            }
            Key::Char('t') => {
                self.calendar_date = self.today;
                self.calendar_selected = 0;
            }
            Key::Char('m') => {
                self.calendar_mode = match self.calendar_mode {
                    CalendarMode::Month => CalendarMode::Week,
                    CalendarMode::Week => CalendarMode::Month,
                };
                self.calendar_selected = 0;
            }
            Key::Char('v') if self.all_stores => self.not_in_all_stores(),
            Key::Char('v') => self.open_calendar_views()?,
            Key::Esc if self.calendar_view.is_some() => {
                self.calendar_view = None;
                self.reload_calendar()?;
            }
            Key::Enter => self.enter_calendar_issue()?,
            Key::Char('r') => {
                self.restart_note_index()?;
                self.reload()?;
                self.status.get_or_insert_with(|| i18n::tui_labels(self.lang).refreshed.to_owned());
            }
            Key::Char('?') => self.modal = Some(Modal::Help(HelpDialog::new(HelpPage::Keys))),
            Key::Char('q') => self.quit = true,
            _ => {}
        }
        Ok(())
    }

    fn move_calendar_day(&mut self, days: isize) {
        self.calendar_date = add_calendar_days(self.calendar_date, days);
        if self.calendar_mode == CalendarMode::Week {
            self.calendar_selected = self.calendar_selected.min(self.calendar_week_indices().len().saturating_sub(1));
        }
    }

    fn enter_calendar_issue(&mut self) -> AppResult<()> {
        let issues = match self.calendar_mode {
            CalendarMode::Week => self.calendar_week_indices(),
            CalendarMode::Month => calendar::sorted_issue_indices(&self.calendar_issues, self.calendar_date, self.calendar_date),
        };
        let selected = match self.calendar_mode {
            CalendarMode::Week => issues.get(self.calendar_selected).copied(),
            CalendarMode::Month if issues.len() == 1 => issues.first().copied(),
            CalendarMode::Month if issues.len() > 1 => {
                self.calendar_issue_action = CalendarIssueAction::Detail;
                self.modal = Some(Modal::CalendarIssues { issues, selected: 0 });
                return Ok(());
            }
            CalendarMode::Month => None,
        };
        if let Some(selected) = selected {
            self.open_calendar_detail(selected)?;
        }
        Ok(())
    }

    fn open_calendar_status(&mut self) -> AppResult<()> {
        let issues = match self.calendar_mode {
            CalendarMode::Week => self.calendar_week_indices(),
            CalendarMode::Month => calendar::sorted_issue_indices(&self.calendar_issues, self.calendar_date, self.calendar_date),
        };
        let selected = match self.calendar_mode {
            CalendarMode::Week => issues.get(self.calendar_selected).copied(),
            CalendarMode::Month if issues.len() == 1 => issues.first().copied(),
            CalendarMode::Month if issues.len() > 1 => {
                self.calendar_issue_action = CalendarIssueAction::Status;
                self.modal = Some(Modal::CalendarIssues { issues, selected: 0 });
                return Ok(());
            }
            CalendarMode::Month => None,
        };
        if let Some(selected) = selected {
            self.open_calendar_status_at(selected)?;
        } else {
            self.command_unavailable();
        }
        Ok(())
    }

    fn open_calendar_status_at(&mut self, index: usize) -> AppResult<()> {
        let Some(display_key) = self.calendar_issues.get(index).map(|issue| issue.key.clone()) else {
            self.command_unavailable();
            return Ok(());
        };
        if self.all_stores
            && let Some(name) = split_row_key(&display_key).0.map(str::to_owned)
        {
            self.focus(&name)?;
        }
        let key = split_row_key(&display_key).1.to_owned();
        let version = self.store.issue(&key, false, false)?.version;
        self.open_status_for(key, version)
    }

    fn open_calendar_detail(&mut self, index: usize) -> AppResult<()> {
        let Some(display_key) = self.calendar_issues.get(index).map(|issue| issue.key.clone()) else {
            return Ok(());
        };
        if self.all_stores
            && let Some(name) = split_row_key(&display_key).0.map(str::to_owned)
        {
            self.focus(&name)?;
        }
        let key = split_row_key(&display_key).1.to_owned();
        self.detail = Some(self.store.issue(&key, true, true)?);
        self.detail_notes = self.notes_for_key(&key)?;
        self.detail_scroll = 0;
        self.detail_return = Screen::Calendar;
        self.screen = Screen::Detail;
        Ok(())
    }

    fn open_calendar_views(&mut self) -> AppResult<()> {
        let projects = self.store.projects()?.projects;
        let show_project = projects.len() > 1;
        let mut views = Vec::new();
        for project in projects {
            views.extend(self.store.views(&project.key)?);
        }
        views.sort_by(|left, right| {
            left.project
                .cmp(&right.project)
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
                .then_with(|| left.name.cmp(&right.name))
        });
        self.modal = Some(Modal::CalendarViews {
            views,
            selected: 0,
            show_project,
        });
        Ok(())
    }

    fn handle_settings_key(&mut self, key: Key) -> AppResult<()> {
        let items = self.settings_items();
        if let Some(step) = self.movement(key) {
            self.settings_selected = moved(self.settings_selected, step, items.len());
            return Ok(());
        }
        match key {
            Key::Enter | Key::Char('e') => {
                let loaded = config::load(&self.database)?;
                let Some(item) = items.get(self.settings_selected).cloned() else {
                    return Ok(());
                };
                self.modal = match item {
                    SettingsItem::Editor => Some(Modal::EditorSetting {
                        value: loaded.tui.editor.unwrap_or_default(),
                    }),
                    SettingsItem::Footer => Some(Modal::FooterSetting {
                        selected: match self.footer_mode {
                            config::FooterMode::Full => 0,
                            config::FooterMode::Compact => 1,
                            config::FooterMode::Hidden => 2,
                        },
                    }),
                    SettingsItem::Obsidian(field) => Some(Modal::ObsidianSetting {
                        value: match field {
                            ObsidianSettingField::VaultName => loaded.obsidian.vault_name.unwrap_or_default(),
                            ObsidianSettingField::VaultPath => loaded.obsidian.vault_path.unwrap_or_default(),
                            ObsidianSettingField::FrontmatterKeys => loaded.obsidian.frontmatter_keys.join(", "),
                        },
                        field,
                    }),
                    SettingsItem::CreateDestination => {
                        self.create_settings_target = match self.create_settings_target {
                            config::CreateConfigTarget::Shared => config::CreateConfigTarget::Ledger,
                            config::CreateConfigTarget::Ledger => config::CreateConfigTarget::Shared,
                        };
                        self.status = Some(match (self.lang, self.create_settings_target) {
                            (Lang::En, config::CreateConfigTarget::Shared) => "Create settings will be saved in the shared config".to_owned(),
                            (Lang::En, config::CreateConfigTarget::Ledger) => "Create settings will be saved for this ledger".to_owned(),
                            (Lang::Ja, config::CreateConfigTarget::Shared) => "起票設定の保存先を共有にしました".to_owned(),
                            (Lang::Ja, config::CreateConfigTarget::Ledger) => "起票設定の保存先をこの台帳にしました".to_owned(),
                        });
                        None
                    }
                    SettingsItem::DefaultStart => Some(Modal::CreateDateSetting {
                        start: true,
                        value: create_date_editor_value(&loaded.create, self.create_settings_target, true),
                    }),
                    SettingsItem::DefaultDue => Some(Modal::CreateDateSetting {
                        start: false,
                        value: create_date_editor_value(&loaded.create, self.create_settings_target, false),
                    }),
                    SettingsItem::DescriptionTemplate(issue_type) => {
                        self.edit_create_template(&issue_type)?;
                        None
                    }
                };
            }
            Key::Char('r') => {
                self.restart_note_index()?;
                self.reload()?;
                self.status.get_or_insert_with(|| i18n::tui_labels(self.lang).refreshed.to_owned());
            }
            Key::Char('?') => self.modal = Some(Modal::Help(HelpDialog::new(HelpPage::Keys))),
            Key::Char('q') => self.quit = true,
            _ => {}
        }
        Ok(())
    }

    fn handle_modal(&mut self, key: Key) -> AppResult<()> {
        let up_key = self.keymap.up;
        let down_key = self.keymap.down;
        let Some(mut modal) = self.modal.take() else { return Ok(()) };
        if let Modal::GroupSprint(dialog) = modal {
            return self.handle_group_dialog(dialog, key);
        }
        if let Modal::PointSuggestions(mut dialog) = modal {
            match dialog.key(key, self.keymap) {
                SuggestionAction::Keep => self.modal = Some(Modal::PointSuggestions(dialog)),
                SuggestionAction::Close => {}
                SuggestionAction::Apply => self.apply_point_suggestions(dialog)?,
            }
            return Ok(());
        }
        if key == Key::Esc {
            match &mut modal {
                Modal::Properties {
                    editor: editor @ Some(PropertyEditor::Parent { .. }),
                    ..
                } => {
                    *editor = None;
                    self.modal = Some(modal);
                }
                Modal::Create(dialog) if dialog.view == CreateView::Confirm => {
                    dialog.view = CreateView::Form;
                    self.modal = Some(modal);
                }
                _ => {}
            }
            return Ok(());
        }
        let keep = match &mut modal {
            Modal::PointSuggestions(_) => unreachable!("point suggestions handle their own keys"),
            Modal::Help(dialog) => dialog.handle_key(key, self.keymap),
            Modal::LedgerChoice { options, selected } => match key {
                key if is_direction_key(key, Key::Up, up_key) => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    *selected = (*selected + 1).min(options.len().saturating_sub(1));
                    true
                }
                Key::Char('g') => {
                    *selected = 0;
                    true
                }
                Key::Char('G') => {
                    *selected = options.len().saturating_sub(1);
                    true
                }
                Key::Enter => {
                    match options.get(*selected).cloned() {
                        Some(Some(name)) => self.switch_ledger(&name)?,
                        Some(None) => self.set_all_stores(true)?,
                        None => {}
                    }
                    false
                }
                _ => true,
            },
            Modal::Status {
                key: issue_key,
                version,
                current_category,
                options,
                selected,
            } => match key {
                key if is_direction_key(key, Key::Up, up_key) => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    *selected = (*selected + 1).min(options.len().saturating_sub(1));
                    true
                }
                Key::Char('g') => {
                    *selected = 0;
                    true
                }
                Key::Char('G') => {
                    *selected = options.len().saturating_sub(1);
                    true
                }
                Key::Enter if !options.is_empty() => {
                    let (status, category) = &options[*selected];
                    let descendants = if current_category != "done" && category == "done" {
                        self.store.unfinished_descendants(issue_key)?
                    } else {
                        Vec::new()
                    };
                    if descendants.is_empty() {
                        let result = self.store.transition_issue_with_descendants(issue_key, status, Some(*version), "tui");
                        self.finish_write(result.map(|_| ()))?;
                    } else {
                        self.modal = Some(Modal::CompletionConfirm {
                            key: issue_key.clone(),
                            version: *version,
                            status: status.clone(),
                            descendants,
                        });
                    }
                    false
                }
                _ => true,
            },
            Modal::CompletionConfirm {
                key: issue_key,
                version,
                status,
                ..
            } => match key {
                Key::Char('y') => {
                    match self.store.transition_issue_with_descendants(issue_key, status, Some(*version), "tui") {
                        Ok((_, completed_descendants)) => {
                            let message = i18n::tui_completion_succeeded(self.lang, issue_key, completed_descendants.len());
                            self.finish_write(Ok(()))?;
                            if self.status.is_none() {
                                self.status = Some(message);
                            }
                        }
                        Err(error) => self.finish_write(Err(error))?,
                    }
                    false
                }
                Key::Char('n') => false,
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
            Modal::Properties {
                key: issue_key,
                project,
                hierarchy,
                version,
                issue_types,
                priorities,
                values,
                selected,
                editor,
            } => {
                let field = PropertyField::from_index(*selected);
                match editor {
                    None => match key {
                        key if is_direction_key(key, Key::Up, up_key) => {
                            *selected = selected.saturating_sub(1);
                            true
                        }
                        key if is_direction_key(key, Key::Down, down_key) => {
                            *selected = (*selected + 1).min(PropertyField::COUNT - 1);
                            true
                        }
                        Key::Char('g') => {
                            *selected = 0;
                            true
                        }
                        Key::Char('G') => {
                            *selected = PropertyField::COUNT - 1;
                            true
                        }
                        Key::Enter => {
                            if field == PropertyField::Parent {
                                if *hierarchy == 1 {
                                    self.status = Some(i18n::tui_labels(self.lang).epic_parent_reason.to_owned());
                                } else {
                                    *editor = Some(self.parent_editor(project, *hierarchy, values.parent.as_deref(), false)?);
                                }
                            } else {
                                *editor = Some(property_editor(field, values, issue_types, priorities));
                            }
                            true
                        }
                        _ => true,
                    },
                    Some(PropertyEditor::Text(value)) => match key {
                        Key::Backspace => {
                            value.pop();
                            true
                        }
                        Key::Char(character) => {
                            value.push(character);
                            true
                        }
                        Key::Enter => {
                            let outcome = self.save_property_text(issue_key, *version, field, value, values)?;
                            update_properties_after_save(outcome, &self.detail, version, values, editor)
                        }
                        _ => true,
                    },
                    Some(PropertyEditor::Choice { options, selected }) => match key {
                        key if is_direction_key(key, Key::Up, up_key) => {
                            *selected = selected.saturating_sub(1);
                            true
                        }
                        key if is_direction_key(key, Key::Down, down_key) => {
                            *selected = (*selected + 1).min(options.len().saturating_sub(1));
                            true
                        }
                        Key::Char('g') => {
                            *selected = 0;
                            true
                        }
                        Key::Char('G') => {
                            *selected = options.len().saturating_sub(1);
                            true
                        }
                        Key::Enter if !options.is_empty() => {
                            let outcome = self.save_property_choice(issue_key, *version, field, options[*selected].clone())?;
                            update_properties_after_save(outcome, &self.detail, version, values, editor)
                        }
                        _ => true,
                    },
                    Some(PropertyEditor::Parent {
                        query,
                        candidates,
                        selected,
                        include_done,
                        allow_none,
                    }) => match key {
                        Key::Backspace => {
                            query.pop();
                            *selected = 0;
                            true
                        }
                        Key::Char(character) => {
                            query.push(character);
                            *selected = 0;
                            true
                        }
                        Key::Up => {
                            *selected = selected.saturating_sub(1);
                            true
                        }
                        Key::Down => {
                            let count = parent_choice_indices(query, candidates, *allow_none, i18n::tui_labels(self.lang).no_parent).len();
                            *selected = (*selected + 1).min(count.saturating_sub(1));
                            true
                        }
                        Key::Tab => {
                            *include_done = !*include_done;
                            *candidates = self.parent_candidates(project, *hierarchy, values.parent.as_deref(), *include_done)?;
                            *selected = 0;
                            true
                        }
                        Key::Enter => {
                            let choices = parent_choice_indices(query, candidates, *allow_none, i18n::tui_labels(self.lang).no_parent);
                            if let Some(choice) = choices.get(*selected).copied() {
                                let parent = choice.map(|index| candidates[index].key.clone());
                                let outcome = self.save_parent_choice(issue_key, *version, parent)?;
                                update_properties_after_save(outcome, &self.detail, version, values, editor)
                            } else {
                                true
                            }
                        }
                        _ => true,
                    },
                }
            }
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
            Modal::Filter(editor) => match key {
                Key::Tab | Key::Right => {
                    editor.change_field(editor.field.next());
                    true
                }
                Key::BackTab | Key::Left => {
                    editor.change_field(editor.field.previous());
                    true
                }
                // Text input comes first so that configured movement letters are typed, not used to move.
                Key::Backspace if editor.field == FilterField::Label && editor.label_input => {
                    editor.label_query.pop();
                    editor.selected = 0;
                    true
                }
                Key::Backspace if editor.field == FilterField::Text => {
                    editor.draft.text.pop();
                    true
                }
                Key::Char(character) if editor.field == FilterField::Label && editor.label_input => {
                    editor.label_query.push(character);
                    editor.selected = 0;
                    true
                }
                Key::Char(character) if editor.field == FilterField::Text => {
                    editor.draft.text.push(character);
                    true
                }
                key if is_direction_key(key, Key::Up, up_key) => {
                    editor.move_candidate(false);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    editor.move_candidate(true);
                    true
                }
                Key::Char(' ') => {
                    editor.toggle_selected();
                    true
                }
                Key::Char('c') => {
                    editor.draft = ListFilter::default();
                    editor.label_query.clear();
                    editor.selected = 0;
                    true
                }
                Key::Enter => {
                    self.apply_filter(editor.draft.clone())?;
                    false
                }
                _ => true,
            },
            Modal::Sort(editor) => match key {
                key if is_direction_key(key, Key::Up, up_key) => {
                    editor.selected = editor.selected.saturating_sub(1);
                    update_sort_editor_direction(editor, self.list_sort);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    editor.selected = (editor.selected + 1).min(ListSortField::ALL.len());
                    update_sort_editor_direction(editor, self.list_sort);
                    true
                }
                Key::Char('g' | 'G') => {
                    editor.selected = if key == Key::Char('g') { 0 } else { ListSortField::ALL.len() };
                    update_sort_editor_direction(editor, self.list_sort);
                    true
                }
                Key::Tab | Key::Char('r') if editor.selected < ListSortField::ALL.len() => {
                    editor.direction = editor.direction.toggle();
                    editor.direction_changed = true;
                    true
                }
                Key::Enter => {
                    let sort = if editor.selected == ListSortField::ALL.len() {
                        ListSort::Default
                    } else {
                        let field = ListSortField::ALL[editor.selected];
                        let direction = match self.list_sort {
                            ListSort::Custom { field: current, direction } if current == field && !editor.direction_changed => direction.toggle(),
                            _ => editor.direction,
                        };
                        ListSort::Custom { field, direction }
                    };
                    self.apply_sort(sort)?;
                    false
                }
                _ => true,
            },
            Modal::Views { project, views, selected } => match key {
                key if is_direction_key(key, Key::Up, up_key) => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    *selected = (*selected + 1).min(views.len().saturating_sub(1));
                    true
                }
                Key::Char('g') => {
                    *selected = 0;
                    true
                }
                Key::Char('G') => {
                    *selected = views.len().saturating_sub(1);
                    true
                }
                Key::Enter if !views.is_empty() => {
                    let view = views[*selected].clone();
                    self.apply_saved_view(&view)?;
                    false
                }
                Key::Char('d') if !views.is_empty() => {
                    self.modal = Some(Modal::ViewDelete {
                        project: project.clone(),
                        name: views[*selected].name.clone(),
                    });
                    false
                }
                Key::Char('r') if !views.is_empty() => {
                    self.modal = Some(Modal::ViewRename {
                        project: project.clone(),
                        old: views[*selected].name.clone(),
                        value: String::new(),
                    });
                    false
                }
                _ => true,
            },
            Modal::CalendarViews { views, selected, .. } => match key {
                key if is_direction_key(key, Key::Up, up_key) => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    *selected = (*selected + 1).min(views.len().saturating_sub(1));
                    true
                }
                Key::Char('g') => {
                    *selected = 0;
                    true
                }
                Key::Char('G') => {
                    *selected = views.len().saturating_sub(1);
                    true
                }
                Key::Enter if !views.is_empty() => {
                    self.calendar_view = Some(views[*selected].clone());
                    self.reload_calendar()?;
                    false
                }
                _ => true,
            },
            Modal::CalendarIssues { issues, selected } => match key {
                key if is_direction_key(key, Key::Up, up_key) => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    *selected = (*selected + 1).min(issues.len().saturating_sub(1));
                    true
                }
                Key::Char('g') => {
                    *selected = 0;
                    true
                }
                Key::Char('G') => {
                    *selected = issues.len().saturating_sub(1);
                    true
                }
                Key::Enter if !issues.is_empty() => {
                    match self.calendar_issue_action {
                        CalendarIssueAction::Detail => self.open_calendar_detail(issues[*selected])?,
                        CalendarIssueAction::Status => self.open_calendar_status_at(issues[*selected])?,
                    }
                    false
                }
                _ => true,
            },
            Modal::ViewName { value } => match key {
                Key::Backspace => {
                    value.pop();
                    true
                }
                Key::Char(character) => {
                    value.push(character);
                    true
                }
                Key::Enter if !value.trim().is_empty() => {
                    let project = self.current_project()?;
                    let name = value.trim().to_owned();
                    let definition = self.current_view_definition()?;
                    if self.store.view(&project, &name).is_ok() {
                        self.modal = Some(Modal::ViewOverwrite { project, name, definition });
                    } else {
                        self.save_current_view(&project, &name, definition, false)?;
                    }
                    false
                }
                _ => true,
            },
            Modal::ViewOverwrite { project, name, definition } => match key {
                Key::Char('y') => {
                    self.save_current_view(project, name, definition.clone(), true)?;
                    false
                }
                Key::Char('n') => false,
                _ => true,
            },
            Modal::ViewRename { project, old, value } => match key {
                Key::Backspace => {
                    value.pop();
                    true
                }
                Key::Char(character) => {
                    value.push(character);
                    true
                }
                Key::Enter if !value.trim().is_empty() => {
                    let new = value.trim();
                    let renamed = self.store.rename_view(project, old, new, "tui");
                    match renamed {
                        Ok(_) => {
                            self.after_view_write()?;
                            if let Some(active) = &mut self.active_view
                                && active.name == *old
                            {
                                active.name = new.to_owned();
                            }
                        }
                        Err(error) => self.status = Some(error.render(false, self.lang)),
                    }
                    false
                }
                _ => true,
            },
            Modal::ViewDelete { project, name } => match key {
                Key::Char('y') => {
                    match self.store.delete_view(project, name, "tui") {
                        Ok(_) => {
                            self.after_view_write()?;
                            if self.active_view.as_ref().is_some_and(|active| active.name == *name) {
                                self.active_view = None;
                            }
                        }
                        Err(error) => self.status = Some(error.render(false, self.lang)),
                    }
                    false
                }
                Key::Char('n') => false,
                _ => true,
            },
            Modal::SprintSearch { value, selected } => match key {
                Key::Backspace => {
                    value.pop();
                    *selected = 0;
                    true
                }
                Key::Char(character) => {
                    value.push(character);
                    *selected = 0;
                    true
                }
                Key::Up => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                Key::Down => {
                    let result_count = self.sprint_search_results(value).len();
                    *selected = (*selected + 1).min(result_count.saturating_sub(1));
                    true
                }
                Key::Enter => {
                    if self.all_stores {
                        self.select_ledger_sprint_from_search(value, *selected)?;
                        return Ok(());
                    }
                    let selected_id = self.sprint_search_results(value).get(*selected).map(|(_, sprint)| sprint.row);
                    if let Some(id) = selected_id {
                        self.selected_sprint_row = Some(id);
                        self.sprint_selected_from_search = true;
                        self.sprint_selected = 0;
                        self.reload_sprint_rows()?;
                        false
                    } else {
                        true
                    }
                }
                _ => true,
            },
            Modal::EditorSetting { value } => match key {
                Key::Backspace => {
                    value.pop();
                    true
                }
                Key::Char(character) => {
                    value.push(character);
                    true
                }
                Key::Enter => !self.save_editor_setting(value)?,
                _ => true,
            },
            Modal::CreateDateSetting { start, value } => match key {
                Key::Backspace => {
                    value.pop();
                    true
                }
                Key::Char(character) => {
                    value.push(character);
                    true
                }
                Key::Enter => !self.save_create_date_setting(*start, value)?,
                _ => true,
            },
            Modal::FooterSetting { selected } => match key {
                key if is_direction_key(key, Key::Up, up_key) => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    *selected = (*selected + 1).min(2);
                    true
                }
                Key::Enter => {
                    let mode = [config::FooterMode::Full, config::FooterMode::Compact, config::FooterMode::Hidden][*selected];
                    self.set_footer_mode(mode);
                    false
                }
                _ => true,
            },
            Modal::ObsidianSetting { field, value } => match key {
                Key::Backspace => {
                    value.pop();
                    true
                }
                Key::Char(character) => {
                    value.push(character);
                    true
                }
                Key::Enter => {
                    let mut loaded = config::load(&self.database)?;
                    match field {
                        ObsidianSettingField::VaultName => loaded.obsidian.vault_name = (!value.trim().is_empty()).then(|| value.trim().to_owned()),
                        ObsidianSettingField::VaultPath => loaded.obsidian.vault_path = (!value.trim().is_empty()).then(|| value.trim().to_owned()),
                        ObsidianSettingField::FrontmatterKeys => {
                            let values = value
                                .split([',', ' '])
                                .map(str::trim)
                                .filter(|value| !value.is_empty())
                                .map(ToOwned::to_owned)
                                .collect::<Vec<_>>();
                            loaded.obsidian.frontmatter_keys = if values.is_empty() { vec!["tickets".to_owned()] } else { values };
                        }
                    }
                    config::save(&self.database, &loaded)?;
                    self.restart_note_index()?;
                    self.status = Some(i18n::tui_labels(self.lang).settings_saved.to_owned());
                    false
                }
                _ => true,
            },
            Modal::PlanningPoints {
                key: issue_key,
                version,
                value,
                pristine,
            } => match key {
                Key::Backspace => {
                    *pristine = false;
                    value.pop();
                    true
                }
                Key::Char(character) => {
                    if std::mem::take(pristine) {
                        value.clear();
                    }
                    value.push(character);
                    true
                }
                Key::Enter => {
                    let points = if value.trim().is_empty() {
                        Some(None)
                    } else if let Ok(points) = value.trim().parse::<f64>()
                        && points.is_finite()
                        && points >= 0.0
                    {
                        Some(Some(points))
                    } else {
                        self.status = Some(i18n::tui_labels(self.lang).points_invalid.to_owned());
                        return Ok(());
                    };
                    let result = self.store.edit_issue(
                        issue_key,
                        EditIssueInput {
                            points,
                            if_version: Some(*version),
                            ..EditIssueInput::default()
                        },
                        "tui",
                    );
                    self.finish_planning_write(result.map(|_| ()))?;
                    false
                }
                _ => true,
            },
            Modal::NoteChoice { notes, selected } => match key {
                key if is_direction_key(key, Key::Up, up_key) => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    *selected = (*selected + 1).min(notes.len().saturating_sub(1));
                    true
                }
                Key::Char('g') => {
                    *selected = 0;
                    true
                }
                Key::Char('G') => {
                    *selected = notes.len().saturating_sub(1);
                    true
                }
                Key::Char(character) if character.is_ascii_digit() && character != '0' => {
                    let index = character.to_digit(10).unwrap_or_default() as usize - 1;
                    if let Some(note) = notes.get(index) {
                        self.open_note(note.clone())?;
                        false
                    } else {
                        true
                    }
                }
                Key::Enter if !notes.is_empty() => {
                    self.open_note(notes[*selected].clone())?;
                    false
                }
                _ => true,
            },
            Modal::Create(dialog) => self.handle_create_dialog(dialog, key)?,
            Modal::SprintCreate {
                editing,
                name,
                start,
                end,
                goal,
                field,
            } => match key {
                Key::Tab => {
                    *field = field.next();
                    true
                }
                Key::BackTab => {
                    *field = field.previous();
                    true
                }
                Key::Backspace => {
                    active_sprint_create(name, start, end, goal, *field).pop();
                    true
                }
                Key::Char(character) => {
                    active_sprint_create(name, start, end, goal, *field).push(character);
                    true
                }
                Key::Enter if editing.is_some() => {
                    let row = editing.unwrap_or_default();
                    let result = self.store.edit_sprint_at(
                        SprintAt::Row(row),
                        EditSprintInput {
                            name: Some(name.trim().to_owned()),
                            start: Some((!start.trim().is_empty()).then(|| start.trim().to_owned())),
                            end: Some((!end.trim().is_empty()).then(|| end.trim().to_owned())),
                            goal: Some(goal.clone()),
                        },
                        "tui",
                    );
                    match result {
                        // Keep the window open with the typed values so a bad date can be fixed.
                        Err(error @ (AppError::Invalid(_) | AppError::Workflow(_))) => {
                            self.status = Some(error.to_string());
                            true
                        }
                        result => {
                            self.finish_write(result.map(|_| ()))?;
                            false
                        }
                    }
                }
                Key::Enter => {
                    let project = self.current_project()?;
                    crate::store::git_sync::fetch_before_create(&mut self.store);
                    let created = self.store.create_sprint(
                        CreateSprintInput {
                            project,
                            name: (!name.trim().is_empty()).then(|| name.clone()),
                            start: (!start.is_empty()).then(|| start.clone()),
                            end: (!end.is_empty()).then(|| end.clone()),
                            goal: (!goal.is_empty()).then(|| goal.clone()),
                        },
                        "tui",
                    );
                    match created {
                        Ok(created) => {
                            let id = created.sprint.row;
                            self.finish_write(Ok(()))?;
                            if self.sprints.iter().any(|sprint| sprint.row == id) {
                                self.selected_sprint_row = Some(id);
                                self.sprint_selected_from_search = false;
                                self.reload_sprint_rows()?;
                            }
                        }
                        Err(error) => self.finish_write(Err(error))?,
                    }
                    false
                }
                _ => true,
            },
            Modal::GroupSprint(_) => unreachable!(),
            Modal::SprintDelete { id, .. } => match key {
                Key::Char('y') => {
                    let number = self.sprints.iter().find(|sprint| sprint.row == *id).map(|sprint| sprint.id);
                    let result = self.store.delete_sprint_at(SprintAt::Row(*id), "tui").map(|_| ());
                    if result.is_ok() && self.wbs_source == WbsSource::Sprint && number.is_some() && self.wbs_sprint_id == number {
                        self.wbs_source = WbsSource::Issues;
                        self.wbs_sprint_id = None;
                    }
                    self.finish_write(result)?;
                    false
                }
                Key::Char('n') => false,
                _ => true,
            },
            Modal::SprintChoice {
                kind,
                issue_key,
                options,
                selected,
            } => match key {
                key if is_direction_key(key, Key::Up, up_key) => {
                    *selected = selected.saturating_sub(1);
                    true
                }
                key if is_direction_key(key, Key::Down, down_key) => {
                    *selected = (*selected + 1).min(options.len().saturating_sub(1));
                    true
                }
                Key::Char('g') => {
                    *selected = 0;
                    true
                }
                Key::Char('G') => {
                    *selected = options.len().saturating_sub(1);
                    true
                }
                Key::Enter if !options.is_empty() => {
                    let target = options[*selected].1;
                    let result = match *kind {
                        SprintChoiceKind::Complete(id) => match target {
                            SprintTarget::NewSprint => self.store.complete_sprint_into_new_at(SprintAt::Row(id), "tui").map(|_| ()),
                            SprintTarget::Backlog => self.store.complete_sprint_at(SprintAt::Row(id), None, "tui").map(|_| ()),
                            SprintTarget::Sprint(target) => self
                                .store
                                .complete_sprint_at(SprintAt::Row(id), Some(SprintAt::Row(target)), "tui")
                                .map(|_| ()),
                        },
                        SprintChoiceKind::Move => {
                            let keys = vec![issue_key.clone().unwrap_or_default()];
                            match target {
                                SprintTarget::Sprint(row) => self.store.add_to_sprint_at(SprintAt::Row(row), &keys, "tui").map(|_| ()),
                                SprintTarget::Backlog | SprintTarget::NewSprint => self.store.remove_from_sprints(&keys, "tui").map(|_| ()),
                            }
                        }
                    };
                    self.finish_write(result)?;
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
        let next = moved(current, delta, self.rows.len());
        self.selected = Some(self.rows[next].key.clone());
    }

    fn expand_selected(&mut self) -> AppResult<()> {
        let Some(row) = self.selected_row() else { return Ok(()) };
        if row.expandable {
            self.expanded.insert(row.key.clone());
            self.rebuild_rows()?;
        }
        Ok(())
    }

    fn enter_selected(&mut self) -> AppResult<()> {
        let Some(row) = self.selected_row().cloned() else { return Ok(()) };
        if row.expandable && !self.expanded.contains(&row.key) {
            self.expanded.insert(row.key);
            self.rebuild_rows()?;
            return Ok(());
        }
        let key = split_row_key(&row.key).1.to_owned();
        self.detail = Some(self.store.issue(&key, true, true)?);
        self.detail_notes = self.notes_for_key(&key)?;
        self.detail_scroll = 0;
        self.detail_return = Screen::List;
        self.screen = Screen::Detail;
        Ok(())
    }

    /// Space on the list: open a closed parent row, close an open one; other rows are left alone.
    fn toggle_selected_fold(&mut self) -> AppResult<()> {
        let Some(row) = self.selected_row().cloned() else { return Ok(()) };
        if self.expanded.remove(&row.key) {
            self.rebuild_rows()?;
        } else if row.expandable {
            self.expanded.insert(row.key);
            self.rebuild_rows()?;
        }
        Ok(())
    }

    fn collapse_or_parent(&mut self) -> AppResult<()> {
        let Some(row) = self.selected_row().cloned() else { return Ok(()) };
        if self.expanded.remove(&row.key) {
            self.rebuild_rows()?;
        } else if let Some(parent) = row.parent {
            self.selected = Some(parent);
        }
        Ok(())
    }

    fn close_detail(&mut self) {
        self.screen = self.detail_return;
        self.detail = None;
        self.detail_notes.clear();
        self.detail_scroll = 0;
    }

    fn switch_screen(&mut self, screen: Screen) -> AppResult<()> {
        if self.all_stores && matches!(screen, Screen::Wbs | Screen::Settings) {
            self.set_all_stores(false)?;
        }
        self.detail = None;
        self.detail_notes.clear();
        self.detail_scroll = 0;
        self.screen = screen;
        if self.all_stores && matches!(screen, Screen::Sprint | Screen::Planning) {
            self.reload_ledger_sprints()?;
            self.append_sprint_status(self.unavailable_ledgers.clone());
        } else if screen == Screen::Sprint {
            self.reload_sprints()?;
        } else if screen == Screen::Planning {
            self.reload_planning_rows()?;
            self.reload_planning_velocity()?;
        } else if screen == Screen::Wbs && self.wbs_source == WbsSource::Sprint {
            self.reload_wbs_tree()?;
            self.rebuild_wbs_rows()?;
        } else if screen == Screen::Calendar {
            self.reload_calendar()?;
        }
        Ok(())
    }

    fn save_editor_setting(&mut self, value: &str) -> AppResult<bool> {
        let editor = (!value.trim().is_empty()).then(|| value.to_owned());
        if editor
            .as_deref()
            .is_some_and(|command| !command_exists(command, self.editor_environment.path.as_deref()))
        {
            self.status = Some(i18n::tui_labels(self.lang).editor_not_found.to_owned());
            return Ok(false);
        }
        let mut loaded = config::load(&self.database)?;
        loaded.tui.editor = editor;
        config::save(&self.database, &loaded)?;
        self.status = Some(i18n::tui_labels(self.lang).settings_saved.to_owned());
        Ok(true)
    }

    fn save_create_date_setting(&mut self, start: bool, value: &str) -> AppResult<bool> {
        let value = value.trim();
        let parsed = if value.is_empty() {
            None
        } else {
            let result = if start {
                config::CreateDateDefault::parse_start(value)
            } else {
                config::CreateDateDefault::parse_due(value)
            };
            match result {
                Ok(value) => Some(value),
                Err(_) => {
                    self.status = Some(i18n::tui_create_date_setting_invalid(self.lang, start).to_owned());
                    return Ok(false);
                }
            }
        };
        let mut loaded = config::load(&self.database)?;
        let layer = loaded
            .create
            .layer_mut(self.create_settings_target)
            .ok_or_else(|| AppError::Invalid("this database has no ledger-local create settings".to_owned()))?;
        if start {
            layer.default_start = parsed;
            layer.invalid_default_start = None;
        } else {
            layer.default_due = parsed;
            layer.invalid_default_due = None;
        }
        config::save(&self.database, &loaded)?;
        self.status = Some(create_setting_saved_message(
            self.lang,
            self.create_settings_target,
            if start {
                loaded.create.start_source()
            } else {
                loaded.create.due_source()
            },
        ));
        Ok(true)
    }

    fn edit_create_template(&mut self, issue_type: &str) -> AppResult<()> {
        let loaded = config::load(&self.database)?;
        let current = loaded
            .create
            .layer(self.create_settings_target)
            .and_then(|layer| layer.template(issue_type))
            .or_else(|| loaded.create.template(issue_type))
            .unwrap_or_default()
            .to_owned();
        let edited = self.editor.edit(&current);
        self.request_full_redraw();
        match edited {
            Ok(Some(template)) => {
                let mut loaded = config::load(&self.database)?;
                let template = (!template.trim().is_empty()).then_some(template);
                loaded
                    .create
                    .layer_mut(self.create_settings_target)
                    .ok_or_else(|| AppError::Invalid("this database has no ledger-local create settings".to_owned()))?
                    .set_template(issue_type, template);
                config::save(&self.database, &loaded)?;
                self.status = Some(create_setting_saved_message(
                    self.lang,
                    self.create_settings_target,
                    loaded.create.template_source(issue_type),
                ));
            }
            Ok(None) => {}
            Err(error) => {
                self.status = Some(format!("{}: {error}", i18n::tui_labels(self.lang).editor_failed));
            }
        }
        Ok(())
    }

    fn set_footer_mode(&mut self, mode: config::FooterMode) {
        self.footer_mode = mode;
        let labels = i18n::tui_labels(self.lang);
        let name = match mode {
            config::FooterMode::Full => labels.footer_full,
            config::FooterMode::Compact => labels.footer_compact,
            config::FooterMode::Hidden => labels.footer_hidden,
        };
        self.status = Some(match self.lang {
            Lang::En => format!("Guide: {name}"),
            Lang::Ja => format!("案内: {name}"),
        });
        let saved = config::load(&self.database).and_then(|mut loaded| {
            loaded.tui.footer = mode;
            loaded.tui.invalid_footer = None;
            config::save(&self.database, &loaded)
        });
        if let Err(error) = saved {
            self.report_error(&error);
        }
    }

    fn current_project(&self) -> AppResult<String> {
        self.selected_row()
            .map(|row| row.project.clone())
            .or_else(|| self.sprint_rows.first().map(|issue| issue.project.clone()))
            .or_else(|| self.planning_backlog.all().next().map(|issue| issue.project.clone()))
            .or_else(|| self.planning_sprint.first().map(|issue| issue.project.clone()))
            .or_else(|| self.wbs_rows.first().map(|row| row.project.clone()))
            .or_else(|| self.calendar_issues.first().map(|issue| issue.project.clone()))
            .or_else(|| {
                self.store
                    .projects()
                    .ok()
                    .and_then(|projects| projects.projects.first().map(|project| project.key.clone()))
            })
            .ok_or_else(|| AppError::NotFound("project".to_owned()))
    }

    fn reload_sprints(&mut self) -> AppResult<()> {
        let selected_id = self.selected_sprint_row;
        let project = match self.current_project() {
            Ok(project) => project,
            Err(_) => {
                self.sprints.clear();
                self.navigable_sprint_rows.clear();
                self.selected_sprint_row = None;
                self.sprint_selected_from_search = false;
                self.sprint_rows.clear();
                return Ok(());
            }
        };
        self.sprints = self.store.sprints(&project, &[])?.sprints;
        self.navigable_sprint_rows = self
            .sprints
            .iter()
            .filter(|sprint| matches!(sprint.state.as_str(), "active" | "future"))
            .map(|sprint| sprint.row)
            .collect();
        let selected_exists = selected_id.is_some_and(|row| self.sprints.iter().any(|sprint| sprint.row == row));
        let selected_is_navigable = selected_id.is_some_and(|id| self.navigable_sprint_rows.contains(&id));
        if !(selected_exists && (selected_is_navigable || self.sprint_selected_from_search)) {
            self.selected_sprint_row = self.navigable_sprint_rows.first().copied();
            self.sprint_selected_from_search = false;
        }
        self.reload_sprint_rows()?;
        Ok(())
    }

    fn cycle_sprint(&mut self, delta: isize) -> AppResult<()> {
        if self.all_stores {
            return self.cycle_ledger_sprint(delta);
        }
        if self.navigable_sprint_rows.is_empty() {
            return Ok(());
        }
        let next = match self
            .selected_sprint_row
            .and_then(|id| self.navigable_sprint_rows.iter().position(|candidate| *candidate == id))
        {
            Some(current) if delta < 0 => current.checked_sub(1).unwrap_or(self.navigable_sprint_rows.len() - 1),
            Some(current) => (current + 1) % self.navigable_sprint_rows.len(),
            None if delta < 0 => self.navigable_sprint_rows.len() - 1,
            None => 0,
        };
        self.selected_sprint_row = Some(self.navigable_sprint_rows[next]);
        self.sprint_selected_from_search = false;
        self.sprint_selected = 0;
        if self.screen == Screen::Planning {
            self.reload_planning_sprint_rows()?;
        } else {
            self.reload_sprint_rows()?;
        }
        Ok(())
    }

    fn reload_planning_rows(&mut self) -> AppResult<()> {
        let project = self
            .selected_sprint()
            .map(|sprint| sprint.project.clone())
            .or_else(|| self.store.projects().ok()?.projects.first().map(|project| project.key.clone()));
        let (issues, parents) = match project {
            Some(project) => (
                self.store.planning_backlog_issues(&project)?,
                self.store.planning_parent_summaries(&project)?,
            ),
            None => (Vec::new(), HashMap::new()),
        };
        let today = crate::clock::today()?;
        let keys = issues.iter().map(|issue| issue.key.as_str()).collect::<BTreeSet<_>>();
        self.planning_backlog_marks.retain(|key| keys.contains(key.as_str()));
        self.planning_backlog.replace(issues, parents, today, self.active_store.as_deref());
        self.reload_planning_sprint_rows()?;
        Ok(())
    }

    fn reload_planning_sprint_rows(&mut self) -> AppResult<()> {
        let selected = self.planning_sprint.get(self.planning_sprint_selected).map(|issue| issue.key.clone());
        self.planning_sprint = match self.selected_sprint_row {
            Some(row) => self.store.planning_sprint_issues(SprintAt::Row(row))?,
            None => Vec::new(),
        };
        self.planning_sprint_selected = selected
            .as_deref()
            .and_then(|key| self.planning_sprint.iter().position(|issue| issue.key == key))
            .unwrap_or(self.planning_sprint_selected.min(self.planning_sprint.len().saturating_sub(1)));
        self.planning_sprint_marks
            .retain(|key| self.planning_sprint.iter().any(|issue| &issue.key == key));
        Ok(())
    }

    fn reload_planning_velocity(&mut self) -> AppResult<()> {
        self.planning_velocity = self.selected_sprint().map(|sprint| self.store.velocity(&sprint.project, 6)).transpose()?;
        Ok(())
    }

    fn planning_selected_issue(&self) -> Option<&ListIssue> {
        match self.planning_focus {
            PlanningFocus::Backlog => self.planning_backlog.selected_issue(),
            PlanningFocus::Sprint => self.planning_sprint.get(self.planning_sprint_selected),
        }
    }

    fn toggle_planning_mark(&mut self) {
        let key = self.planning_selected_issue().map(|issue| issue.key.clone());
        if let Some(key) = key {
            let marks = match self.planning_focus {
                PlanningFocus::Backlog => &mut self.planning_backlog_marks,
                PlanningFocus::Sprint => &mut self.planning_sprint_marks,
            };
            if !marks.remove(&key) {
                marks.insert(key);
            }
        }
    }

    fn move_planning_to_sprint(&mut self) -> AppResult<()> {
        if self.all_stores {
            return self.move_ledger_planning_issues(false, None);
        }
        let Some(row) = self.selected_sprint_row else {
            self.status = Some(i18n::tui_labels(self.lang).planning_no_sprint.to_owned());
            return Ok(());
        };
        let cursor = self.planning_backlog.cursor();
        let selected = self.planning_backlog.selected_issue().map(|issue| issue.key.clone());
        let keys = if self.planning_backlog_marks.is_empty() {
            selected.iter().cloned().collect()
        } else {
            self.planning_backlog_marks.iter().cloned().collect::<Vec<_>>()
        };
        let Some(first) = keys.first() else {
            self.command_unavailable();
            return Ok(());
        };
        let result = self.store.add_to_sprint_at(SprintAt::Row(row), &keys, "tui");
        if let Some(sprint) = self.finish_planning_write(result)? {
            self.planning_backlog
                .set_cursor(cursor.min(self.planning_backlog.row_count().saturating_sub(1)));
            let target = selected.as_ref().filter(|key| keys.contains(key)).unwrap_or(first);
            if let Some(index) = self.planning_sprint.iter().position(|issue| &issue.key == target) {
                self.planning_sprint_selected = index;
            }
            self.status
                .get_or_insert_with(|| i18n::planning_added_to_sprint(self.lang, &keys, &sprint.sprint.name));
        }
        Ok(())
    }

    fn move_planning_to_backlog(&mut self) -> AppResult<()> {
        if self.all_stores {
            return self.move_ledger_planning_issues(true, None);
        }
        let cursor = self.planning_sprint_selected;
        let candidates = if self.planning_sprint_marks.is_empty() {
            self.planning_sprint.get(cursor).into_iter().collect::<Vec<_>>()
        } else {
            self.planning_sprint
                .iter()
                .filter(|issue| self.planning_sprint_marks.contains(&issue.key))
                .collect()
        };
        if candidates.is_empty() {
            self.command_unavailable();
            return Ok(());
        }
        let skipped = candidates.iter().filter(|issue| issue.category == "done").count();
        let keys = candidates
            .into_iter()
            .filter(|issue| issue.category != "done")
            .map(|issue| issue.key.clone())
            .collect::<Vec<_>>();
        if !keys.is_empty() {
            let selected = self.planning_sprint.get(cursor).map(|issue| issue.key.clone());
            let result = self.store.remove_from_sprints(&keys, "tui");
            match self.finish_planning_write(result) {
                Ok(Some(moved)) if !moved.is_empty() => {
                    self.planning_sprint_selected = cursor.min(self.planning_sprint.len().saturating_sub(1));
                    let moved_keys = moved.iter().map(String::as_str).collect::<BTreeSet<_>>();
                    let target = self
                        .planning_backlog
                        .matching()
                        .filter(|issue| moved_keys.contains(issue.key.as_str()))
                        .min_by_key(|issue| selected.as_ref() != Some(&issue.key))
                        .map(|issue| issue.key.clone());
                    if let Some(target) = target {
                        self.planning_backlog.select_issue(&target);
                    }
                    self.status.get_or_insert_with(|| i18n::planning_moved_to_backlog(self.lang, &moved));
                }
                Err(error) if skipped > 0 => self.report_error(&error),
                Err(error) => return Err(error),
                Ok(_) => {}
            }
        }
        if skipped > 0 {
            let skipped = i18n::planning_skipped_completed(self.lang, skipped);
            self.status = Some(match self.status.take() {
                Some(status) => format!("{status} · {skipped}"),
                None => skipped,
            });
        }
        Ok(())
    }

    fn open_planning_points(&mut self) {
        if let Some(issue) = self.planning_selected_issue() {
            self.modal = Some(Modal::PlanningPoints {
                key: split_row_key(&issue.key).1.to_owned(),
                version: issue.version,
                value: issue.story_points.map_or_else(String::new, crate::text::format_points),
                pristine: true,
            });
        }
    }

    fn enter_planning_issue(&mut self) -> AppResult<()> {
        let Some(key) = self.planning_selected_issue().map(|issue| issue.key.clone()) else {
            return Ok(());
        };
        let key = self.focus_issue_key(&key)?;
        self.detail = Some(self.store.issue(&key, true, true)?);
        self.detail_notes = self.notes_for_key(&key)?;
        self.detail_return = Screen::Planning;
        self.screen = Screen::Detail;
        self.detail_scroll = 0;
        Ok(())
    }

    fn reload_sprint_rows(&mut self) -> AppResult<()> {
        let Some(id) = self.selected_sprint_row else {
            self.sprint_rows.clear();
            self.sprint_selected = 0;
            return Ok(());
        };
        let today = crate::clock::today()?;
        self.sprint_rows = self
            .store
            .sprint_by_row(id, true)?
            .issues
            .unwrap_or_default()
            .into_iter()
            .filter(|issue| issue.hierarchy == 0 && (self.sprint_show_done.contains(&id) || issue.category != "done"))
            .map(|issue| list_issue_from_view(issue, today))
            .collect();
        self.sort_sprint_rows();
        self.sprint_selected = self.sprint_selected.min(self.sprint_rows.len().saturating_sub(1));
        Ok(())
    }

    fn sort_sprint_rows(&mut self) {
        let sort = self.sprint_sort;
        self.sprint_rows.sort_by(|left, right| sprint_row_order(left, right, sort));
        let mut pinned = Vec::new();
        let mut unpinned = Vec::new();
        for issue in self.sprint_rows.drain(..) {
            if issue.pinned {
                pinned.push(issue);
            } else {
                unpinned.push(issue);
            }
        }
        let mut parents = Vec::<Option<String>>::new();
        for issue in &unpinned {
            if issue.parent.is_some() && !parents.contains(&issue.parent) {
                parents.push(issue.parent.clone());
            }
        }
        if unpinned.iter().any(|issue| issue.parent.is_none()) {
            parents.push(None);
        }
        self.sprint_rows = pinned;
        for parent in parents {
            let mut index = 0;
            while index < unpinned.len() {
                if unpinned[index].parent == parent {
                    self.sprint_rows.push(unpinned.remove(index));
                } else {
                    index += 1;
                }
            }
        }
    }

    fn toggle_sprint_done(&mut self) -> AppResult<()> {
        if self.all_stores {
            self.ledger_sprints.toggle_done();
            return self.reload_ledger_sprint_rows();
        }
        let Some(id) = self.selected_sprint_row else {
            return Ok(());
        };
        if !self.sprint_show_done.remove(&id) {
            self.sprint_show_done.insert(id);
        }
        self.reload_sprint_rows()?;
        if self.wbs_source == WbsSource::Sprint {
            self.reload_wbs_tree()?;
            self.rebuild_wbs_rows()?;
        }
        Ok(())
    }

    fn open_sprint_complete(&mut self, sprint: &SprintData, sprints: &[SprintData]) {
        self.modal = Some(Modal::SprintChoice {
            kind: SprintChoiceKind::Complete(sprint.row),
            issue_key: None,
            options: local_completion_choices(self.lang, sprint, sprints),
            selected: 0,
        });
    }

    fn open_sprint_edit(&mut self, sprint: &SprintData) {
        if sprint.state == "closed" {
            self.status = Some(i18n::tui_labels(self.lang).closed_sprint_edit.to_owned());
            return;
        }
        self.modal = Some(Modal::SprintCreate {
            editing: Some(sprint.row),
            name: sprint.name.clone(),
            start: sprint.start.clone().unwrap_or_default(),
            end: sprint.end.clone().unwrap_or_default(),
            goal: sprint.goal.clone(),
            field: SprintCreateField::Name,
        });
    }

    fn open_sprint_delete(&mut self, sprint: &SprintData) -> AppResult<()> {
        if sprint.state == "closed" {
            self.status = Some(i18n::tui_labels(self.lang).closed_sprint_delete.to_owned());
            return Ok(());
        }
        let id = sprint.row;
        let name = sprint.name.clone();
        let issue_count = self.store.sprint_issue_count_at(SprintAt::Row(id))?;
        self.modal = Some(Modal::SprintDelete { id, name, issue_count });
        Ok(())
    }

    fn open_sprint_move(&mut self) -> AppResult<()> {
        if self.all_stores {
            return self.open_issue_sprint_move();
        }
        let Some(issue) = self.sprint_rows.get(self.sprint_selected) else {
            return Ok(());
        };
        let mut options = vec![(i18n::tui_labels(self.lang).backlog.to_owned(), SprintTarget::Backlog)];
        options.extend(
            self.sprints
                .iter()
                .filter(|sprint| matches!(sprint.state.as_str(), "future" | "active"))
                .map(|sprint| (sprint_choice_label(sprint), SprintTarget::Sprint(sprint.row))),
        );
        self.modal = Some(Modal::SprintChoice {
            kind: SprintChoiceKind::Move,
            issue_key: Some(issue.key.clone()),
            options,
            selected: 0,
        });
        Ok(())
    }

    fn open_issue_sprint_move(&mut self) -> AppResult<()> {
        self.focus_issue_for_command()?;
        let Some((key, _)) = self.selected_identity() else {
            return Ok(());
        };
        let issue = self.store.issue(&key, false, false)?;
        let labels = i18n::tui_labels(self.lang);
        match issue.hierarchy {
            -1 => {
                self.status = Some(labels.subtask_sprint_reason.to_owned());
                return Ok(());
            }
            1 => {
                self.status = Some(labels.epic_sprint_reason.to_owned());
                return Ok(());
            }
            _ => {}
        }

        let sprints = self
            .store
            .sprints(&issue.project, &[])?
            .sprints
            .into_iter()
            .filter(|sprint| matches!(sprint.state.as_str(), "future" | "active"))
            .collect::<Vec<_>>();
        if sprints.is_empty() {
            self.status = Some(labels.no_available_sprints.to_owned());
            return Ok(());
        }

        let current_row = issue.sprint.as_ref().map(|sprint| sprint.row);
        let mut options = Vec::new();
        if current_row.is_some() {
            options.push((labels.move_to_backlog.to_owned(), SprintTarget::Backlog));
        }
        options.extend(sprints.into_iter().map(|sprint| {
            let label = sprint_choice_label(&sprint);
            let name = if current_row == Some(sprint.row) {
                format!("{label} {}", labels.current_sprint)
            } else {
                label
            };
            (name, SprintTarget::Sprint(sprint.row))
        }));
        self.modal = Some(Modal::SprintChoice {
            kind: SprintChoiceKind::Move,
            issue_key: Some(issue.key),
            options,
            selected: 0,
        });
        Ok(())
    }

    fn enter_sprint_issue(&mut self) -> AppResult<()> {
        let Some(key) = self.sprint_rows.get(self.sprint_selected).map(|issue| issue.key.clone()) else {
            return Ok(());
        };
        self.selected = Some(key.clone());
        let key = self.focus_issue_key(&key)?;
        self.detail = Some(self.store.issue(&key, true, true)?);
        self.detail_notes = self.notes_for_key(&key)?;
        self.detail_return = Screen::Sprint;
        self.screen = Screen::Detail;
        Ok(())
    }

    fn enter_wbs_issue(&mut self) -> AppResult<()> {
        let Some(key) = self.wbs_rows.get(self.wbs_selected).map(|row| row.key.clone()) else {
            return Ok(());
        };
        self.selected = Some(key.clone());
        self.detail = Some(self.store.issue(&key, true, true)?);
        self.detail_notes = self.notes_for_key(&key)?;
        self.detail_return = Screen::Wbs;
        self.screen = Screen::Detail;
        Ok(())
    }

    fn notes_for_key(&mut self, key: &str) -> AppResult<Vec<IssueNote>> {
        self.poll_note_index()?;
        let key = self.store.resolve_issue_key(key)?;
        if self.note_cache_loaded
            && let Some(notes) = self.note_cache.get(&key)
        {
            return Ok(notes.clone());
        }
        let configured = config::load(&self.database)?;
        let (_, notes) = crate::obsidian::description_notes_for_issue(&self.store, &configured.obsidian, &key)?;
        if self.note_indexing {
            self.status = Some(note_indexing_message(self.lang).to_owned());
        }
        Ok(notes)
    }

    fn restart_note_index(&mut self) -> AppResult<()> {
        self.note_index_generation = self.note_index_generation.wrapping_add(1);
        let generation = self.note_index_generation;
        self.note_cache.clear();
        self.note_cache_loaded = false;
        self.note_index_receiver = None;
        self.note_indexing = false;
        let configured = config::load(&self.database)?;
        if configured.obsidian.vault_path.is_none() {
            self.note_cache_loaded = true;
            return Ok(());
        }
        let database = self.database.clone();
        let names = self.store.names().clone();
        let obsidian = configured.obsidian;
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let result = Store::open(&database).and_then(|mut store| {
                store.set_names(names);
                crate::obsidian::all_notes(&store, &obsidian)
            });
            let _ = sender.send((generation, result));
        });
        self.note_index_receiver = Some(receiver);
        self.note_indexing = true;
        Ok(())
    }

    fn poll_note_index(&mut self) -> AppResult<bool> {
        let received = match self.note_index_receiver.as_ref().map(Receiver::try_recv) {
            Some(Ok(message)) => Some(message),
            Some(Err(TryRecvError::Empty)) | None => return Ok(false),
            Some(Err(TryRecvError::Disconnected)) => {
                self.note_index_receiver = None;
                self.note_indexing = false;
                return Ok(false);
            }
        };
        self.note_index_receiver = None;
        self.note_indexing = false;
        let Some((generation, result)) = received else { return Ok(false) };
        if generation != self.note_index_generation {
            return Ok(false);
        }
        match result {
            Ok(notes) => {
                self.note_cache = notes;
                self.note_cache_loaded = true;
                if self.screen == Screen::Detail
                    && let Some(key) = self.detail.as_ref().map(|issue| issue.key.clone())
                {
                    let key = self.store.resolve_issue_key(&key)?;
                    self.detail_notes = self.note_cache.get(&key).cloned().unwrap_or_default();
                }
            }
            Err(error) => {
                self.status = Some(error.render(false, self.lang));
            }
        }
        Ok(true)
    }

    fn open_selected_notes(&mut self) -> AppResult<()> {
        self.focus_issue_for_command()?;
        let Some((key, _)) = self.selected_identity() else {
            if self.screen == Screen::Planning {
                self.command_unavailable();
            }
            return Ok(());
        };
        let notes = self.notes_for_key(&key)?;
        match notes.len() {
            0 => {
                if !self.note_indexing {
                    self.status = Some(match self.lang {
                        Lang::En => "No notes".to_owned(),
                        Lang::Ja => "ノートがありません".to_owned(),
                    });
                }
            }
            1 => self.open_note(notes[0].clone())?,
            _ => self.modal = Some(Modal::NoteChoice { notes, selected: 0 }),
        }
        Ok(())
    }

    fn open_note(&mut self, note: IssueNote) -> AppResult<()> {
        let Some(uri) = note.uri.as_deref() else {
            self.status = Some(match self.lang {
                Lang::En => format!("Cannot open without a vault name: {}", note.label),
                Lang::Ja => format!("vault_name がないため開けません: {}", note.label),
            });
            return Ok(());
        };
        let configured = config::load(&self.database)?;
        match crate::obsidian::open_uri(uri, configured.obsidian.opener.as_deref()) {
            Ok(()) => {
                let mut status = match self.lang {
                    Lang::En => format!("Opened: {}", note.label),
                    Lang::Ja => format!("開きました: {}", note.label),
                };
                if self.note_indexing {
                    status.push_str(" · ");
                    status.push_str(note_indexing_message(self.lang));
                }
                self.status = Some(status);
            }
            Err(error) => self.status = Some(error.render(false, self.lang)),
        }
        Ok(())
    }

    fn center_wbs_window(&mut self, center: Date) {
        let days = WBS_ZOOM_DAYS[self.wbs_zoom];
        let left = days / 2;
        self.wbs_window = Window {
            from: crate::time::saturating_add_days(center, -left),
            to: crate::time::saturating_add_days(center, days - left),
        };
    }

    fn set_wbs_all(&mut self) {
        let items = self
            .wbs_all_rows
            .iter()
            .map(|row| {
                DateSpan::new(
                    row.start.as_deref().and_then(crate::viz::geometry::parse_day),
                    row.due.as_deref().and_then(crate::viz::geometry::parse_day),
                )
            })
            .collect::<Vec<_>>();
        if let Ok(today) = crate::clock::today() {
            self.wbs_window = gantt_window("all", today, &items);
        }
    }

    fn open_status(&mut self) -> AppResult<()> {
        if self.screen == Screen::Calendar {
            return self.open_calendar_status();
        }
        let Some((key, version)) = self.selected_identity() else { return Ok(()) };
        self.open_status_for(key, version)
    }

    fn open_status_for(&mut self, key: String, version: i64) -> AppResult<()> {
        let issue = self.store.issue(&key, false, false)?;
        let transitions = self.store.transitions(&key)?;
        self.modal = Some(Modal::Status {
            key,
            version,
            current_category: issue.category,
            options: transitions
                .available
                .into_iter()
                .map(|transition| (transition.status, transition.category))
                .collect(),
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

    fn open_properties(&mut self) -> AppResult<()> {
        let loaded;
        let issue = if let Some(issue) = self.detail.as_ref() {
            issue
        } else if let Some((key, _)) = self.selected_identity() {
            loaded = self.store.issue(&key, false, false)?;
            &loaded
        } else {
            self.command_unavailable();
            return Ok(());
        };
        let project = self.store.project(&issue.project)?;
        let issue_types = project.issue_types.into_iter().map(|issue_type| issue_type.name).collect();
        let priorities = project.priorities.into_iter().map(|priority| priority.name).collect();
        self.modal = Some(Modal::Properties {
            key: issue.key.clone(),
            project: issue.project.clone(),
            hierarchy: issue.hierarchy,
            version: issue.version,
            issue_types,
            priorities,
            values: PropertyValues::from_issue(issue),
            selected: 0,
            editor: None,
        });
        Ok(())
    }

    fn parent_editor(&self, project: &str, hierarchy: i64, current: Option<&str>, include_done: bool) -> AppResult<PropertyEditor> {
        Ok(PropertyEditor::Parent {
            query: String::new(),
            candidates: self.parent_candidates(project, hierarchy, current, include_done)?,
            selected: 0,
            include_done,
            allow_none: hierarchy == 0,
        })
    }

    fn parent_candidates(&self, project: &str, hierarchy: i64, current: Option<&str>, include_done: bool) -> AppResult<Vec<ParentCandidate>> {
        let candidate_hierarchy = match hierarchy {
            0 => 1,
            -1 => 0,
            _ => return Ok(Vec::new()),
        };
        let mut candidates = self
            .store
            .parent_candidates(project, candidate_hierarchy, include_done)?
            .into_iter()
            .map(|(key, summary, _done)| ParentCandidate {
                current: current == Some(key.as_str()),
                key,
                summary,
            })
            .collect::<Vec<_>>();
        if let Some(current) = current {
            let current_candidate = candidates
                .iter()
                .position(|candidate| candidate.key == current)
                .map(|index| candidates.remove(index))
                .or_else(|| {
                    self.store.issue(current, false, false).ok().map(|issue| ParentCandidate {
                        key: issue.key,
                        summary: issue.summary,
                        current: true,
                    })
                });
            if let Some(mut candidate) = current_candidate {
                candidate.current = true;
                candidates.insert(0, candidate);
            }
        }
        Ok(candidates)
    }

    fn save_property_text(
        &mut self,
        key: &str,
        version: i64,
        field: PropertyField,
        value: &str,
        values: &PropertyValues,
    ) -> AppResult<PropertyWriteOutcome> {
        let labels = i18n::tui_labels(self.lang);
        let mut input = EditIssueInput {
            if_version: Some(version),
            ..EditIssueInput::default()
        };
        match field {
            PropertyField::Summary => {
                if value.trim().is_empty() {
                    self.status = Some(labels.summary_empty.to_owned());
                    return Ok(PropertyWriteOutcome::Rejected);
                }
                input.summary = Some(value.to_owned());
            }
            PropertyField::Points => {
                input.points = if value.trim().is_empty() {
                    Some(None)
                } else {
                    let Ok(points) = value.trim().parse::<f64>() else {
                        self.status = Some(labels.points_invalid.to_owned());
                        return Ok(PropertyWriteOutcome::Rejected);
                    };
                    if !points.is_finite() || points < 0.0 {
                        self.status = Some(labels.points_invalid.to_owned());
                        return Ok(PropertyWriteOutcome::Rejected);
                    }
                    Some(Some(points))
                };
            }
            PropertyField::Labels => {
                let old = values.labels.iter().cloned().collect::<BTreeSet<_>>();
                let new = value.split_whitespace().map(str::to_owned).collect::<BTreeSet<_>>();
                input.add_labels = new.difference(&old).cloned().collect();
                input.remove_labels = old.difference(&new).cloned().collect();
            }
            PropertyField::IssueType | PropertyField::Priority | PropertyField::Parent => return Ok(PropertyWriteOutcome::Rejected),
        }
        self.write_property(key, input)
    }

    fn save_parent_choice(&mut self, key: &str, version: i64, parent: Option<String>) -> AppResult<PropertyWriteOutcome> {
        self.write_property(
            key,
            EditIssueInput {
                parent: Some(parent),
                if_version: Some(version),
                ..EditIssueInput::default()
            },
        )
    }

    fn save_property_choice(&mut self, key: &str, version: i64, field: PropertyField, value: Option<String>) -> AppResult<PropertyWriteOutcome> {
        let mut input = EditIssueInput {
            if_version: Some(version),
            ..EditIssueInput::default()
        };
        match field {
            PropertyField::IssueType => input.issue_type = value,
            PropertyField::Priority => input.priority = Some(value),
            PropertyField::Summary | PropertyField::Points | PropertyField::Labels | PropertyField::Parent => {
                return Ok(PropertyWriteOutcome::Rejected);
            }
        }
        self.write_property(key, input)
    }

    fn write_property(&mut self, key: &str, input: EditIssueInput) -> AppResult<PropertyWriteOutcome> {
        let result = self.store.edit_issue(key, input, "tui");
        let outcome = match &result {
            Ok(_) => PropertyWriteOutcome::Saved,
            Err(AppError::Conflict { .. }) => PropertyWriteOutcome::Conflict,
            Err(_) => PropertyWriteOutcome::Rejected,
        };
        let rendered_error = match &result {
            Err(error) if !matches!(error, AppError::Conflict { .. }) => Some(error.render(false, self.lang)),
            _ => None,
        };
        self.finish_write(result.map(|_| ()))?;
        if let Some(error) = rendered_error {
            self.status = Some(error);
        }
        Ok(outcome)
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
        let mut dialog = self.create_dialog(project, None)?;
        dialog.parent = selected
            .filter(|row| {
                self.store
                    .validate_create_parent(&dialog.project, dialog.issue_type().hierarchy, Some(&row.key))
                    .is_ok()
            })
            .map_or_else(String::new, |row| row.key);
        self.modal = Some(Modal::Create(dialog));
        Ok(())
    }

    fn open_duplicate(&mut self, arguments: &[String]) -> AppResult<()> {
        let targets = self.command_targets();
        if targets.len() > 1 {
            self.status = Some(i18n::tui_duplicate_select_one(self.lang).to_owned());
            return Ok(());
        }
        let Some((key, _)) = targets.into_iter().next() else {
            self.command_unavailable();
            return Ok(());
        };
        let key = self.focus_issue_key(&key)?;
        let source = self.store.issue(&key, false, false)?;
        let mut dialog = self.create_dialog(source.project, Some(&source.issue_type))?;
        dialog.summary = if arguments.is_empty() { source.summary } else { arguments.join(" ") };
        dialog.priority_index = source
            .priority
            .as_ref()
            .and_then(|priority| dialog.priorities.iter().position(|candidate| candidate == priority))
            .map_or(0, |index| index + 1);
        dialog.parent = source.parent.unwrap_or_default();
        dialog.description = source.description;
        dialog.description_edited = true;
        dialog.points_input = source.story_points.map_or_else(String::new, crate::text::format_points);
        dialog.duplicate = Some(DuplicateDraft {
            source: source.key,
            points: source.story_points,
            labels: source.labels,
        });
        self.modal = Some(Modal::Create(dialog));
        Ok(())
    }

    fn create_dialog(&mut self, project: String, issue_type: Option<&str>) -> AppResult<CreateDialog> {
        let loaded_config = config::load(&self.database)?;
        if let Some(warning) = config_warnings(&loaded_config, self.lang) {
            self.status = Some(warning);
        }
        let create_config = loaded_config.create;
        let configured = self.store.project(&project)?;
        let issue_types = configured
            .issue_types
            .into_iter()
            .map(|issue_type| CreateIssueType {
                description_template: create_config.template(&issue_type.name).map(ToOwned::to_owned),
                name: issue_type.name,
                hierarchy: issue_type.hierarchy,
            })
            .collect::<Vec<_>>();
        let issue_type_index = issue_types
            .iter()
            .position(|candidate| candidate.name.eq_ignore_ascii_case(issue_type.unwrap_or("TASK")))
            .or_else(|| issue_types.iter().position(|candidate| candidate.hierarchy == 0))
            .unwrap_or(0);
        let hierarchy = issue_types
            .get(issue_type_index)
            .ok_or_else(|| AppError::Invalid(format!("project {project} has no issue types")))?
            .hierarchy;
        let priorities = configured.priorities.into_iter().map(|priority| priority.name).collect();
        let candidates = self.store.create_parent_candidates(&project, hierarchy)?;
        let creation_day = crate::clock::today()?;
        let start_date = match create_config.effective_start().resolve(creation_day) {
            Ok(start) => start,
            Err(_) => {
                self.status = Some(crate::time::SUPPORTED_DATE_RANGE.to_owned());
                None
            }
        };
        let due_default = create_config.effective_due();
        // Without a Start, Due counts from today until a Start is entered.
        let due_date = match due_default.resolve(start_date.unwrap_or(creation_day)) {
            Ok(due) => due,
            Err(_) => {
                self.status = Some(crate::time::SUPPORTED_DATE_RANGE.to_owned());
                None
            }
        };
        let description = issue_types[issue_type_index].description_template.clone().unwrap_or_default();
        Ok(CreateDialog {
            duplicate: None,
            ledger: self.active_store().map(str::to_owned),
            project,
            issue_types,
            issue_type_index,
            priorities,
            priority_index: 0,
            summary: String::new(),
            parent: String::new(),
            parent_summary: None,
            start: start_date.map(|date| date.to_string()).unwrap_or_default(),
            due: due_date.map(|date| date.to_string()).unwrap_or_default(),
            points_input: String::new(),
            description,
            description_edited: false,
            start_pristine: true,
            due_pristine: true,
            due_default,
            field: CreateField::Summary,
            candidates,
            candidate_selected: 0,
            candidates_open: false,
            warnings: Vec::new(),
            view: CreateView::Form,
        })
    }

    fn open_create_prefilled(&mut self, arguments: &[String]) -> AppResult<()> {
        self.open_create()?;
        let Some(Modal::Create(dialog)) = self.modal.as_mut() else {
            return Ok(());
        };
        if let Some(issue_type) = arguments.first() {
            let index = dialog
                .issue_types
                .iter()
                .position(|candidate| candidate.name.eq_ignore_ascii_case(issue_type))
                .ok_or_else(|| AppError::Invalid(i18n::tui_command_unknown_issue_type(self.lang, issue_type)))?;
            dialog.issue_type_index = index;
            dialog.candidates = self.store.create_parent_candidates(&dialog.project, dialog.issue_type().hierarchy)?;
            dialog.description = dialog.issue_type().description_template.clone().unwrap_or_default();
        }
        if arguments.len() > 1 {
            dialog.summary = arguments[1..].join(" ");
        }
        Ok(())
    }

    fn handle_create_dialog(&mut self, dialog: &mut CreateDialog, key: Key) -> AppResult<bool> {
        if dialog.view == CreateView::Confirm {
            return match key {
                Key::Char('n') => {
                    dialog.view = CreateView::Form;
                    Ok(true)
                }
                Key::Char('y') | Key::Enter => self.create_confirmed_issue(dialog),
                _ => Ok(true),
            };
        }

        match key {
            Key::Tab | Key::BackTab => {
                dialog.candidates_open = false;
                dialog.field = if key == Key::Tab { dialog.field.next() } else { dialog.field.previous() };
                if dialog.field == CreateField::Parent {
                    dialog.candidates_open = true;
                    dialog.candidate_selected = 0;
                }
            }
            Key::Left if dialog.field == CreateField::Type => self.cycle_create_type(dialog, -1)?,
            Key::Right | Key::Char(' ') if dialog.field == CreateField::Type => self.cycle_create_type(dialog, 1)?,
            Key::Left if dialog.field == CreateField::Priority => {
                dialog.priority_index = wrapped_index(dialog.priority_index, dialog.priorities.len() + 1, -1);
                dialog.clear_warnings();
            }
            Key::Right | Key::Char(' ') if dialog.field == CreateField::Priority => {
                dialog.priority_index = wrapped_index(dialog.priority_index, dialog.priorities.len() + 1, 1);
                dialog.clear_warnings();
            }
            Key::Up if dialog.field == CreateField::Parent && dialog.candidates_open => {
                dialog.candidate_selected = dialog.candidate_selected.saturating_sub(1);
            }
            Key::Down if dialog.field == CreateField::Parent && dialog.candidates_open => {
                let count = dialog.filtered_candidate_indices().len();
                dialog.candidate_selected = (dialog.candidate_selected + 1).min(count.saturating_sub(1));
            }
            Key::Char('e' | ' ') if dialog.field == CreateField::Description => {
                let edited = self.editor.edit(&dialog.description);
                self.request_full_redraw();
                match edited {
                    Ok(Some(description)) => {
                        dialog.description = description;
                        dialog.description_edited = true;
                        dialog.clear_warnings();
                    }
                    Ok(None) => {}
                    Err(error) => {
                        self.status = Some(format!("{}: {error}", i18n::tui_labels(self.lang).editor_failed));
                    }
                }
            }
            Key::Backspace if dialog.field == CreateField::Start => {
                dialog.start_pristine = false;
                dialog.start.pop();
                dialog.clear_warnings();
                self.update_create_due(dialog);
            }
            Key::Char(character) if dialog.field == CreateField::Start => {
                if std::mem::take(&mut dialog.start_pristine) {
                    dialog.start.clear();
                }
                dialog.start.push(character);
                dialog.clear_warnings();
                self.update_create_due(dialog);
            }
            Key::Backspace if dialog.field == CreateField::Due => {
                dialog.due_pristine = false;
                dialog.due.pop();
                dialog.clear_warnings();
            }
            Key::Char(character) if dialog.field == CreateField::Due => {
                if std::mem::take(&mut dialog.due_pristine) {
                    dialog.due.clear();
                }
                dialog.due.push(character);
                dialog.clear_warnings();
            }
            Key::Backspace
                if !matches!(
                    dialog.field,
                    CreateField::Type | CreateField::Priority | CreateField::Start | CreateField::Due | CreateField::Description
                ) =>
            {
                active_create(dialog).pop();
                dialog.clear_warnings();
                if dialog.field == CreateField::Parent {
                    dialog.candidates_open = true;
                    dialog.candidate_selected = 0;
                }
            }
            Key::Char(character)
                if !matches!(
                    dialog.field,
                    CreateField::Type | CreateField::Priority | CreateField::Start | CreateField::Due | CreateField::Description
                ) =>
            {
                active_create(dialog).push(character);
                dialog.clear_warnings();
                if dialog.field == CreateField::Parent {
                    dialog.candidates_open = true;
                    dialog.candidate_selected = 0;
                }
            }
            Key::Enter if dialog.field == CreateField::Parent && dialog.candidates_open => {
                let filtered = dialog.filtered_candidate_indices();
                if let Some(index) = filtered.get(dialog.candidate_selected).copied() {
                    let candidate = &dialog.candidates[index];
                    dialog.parent.clone_from(&candidate.key);
                    dialog.parent_summary = Some(candidate.summary.clone());
                    dialog.candidates_open = false;
                    dialog.clear_warnings();
                } else if self.validate_create_dialog(dialog)? {
                    dialog.view = CreateView::Confirm;
                }
            }
            Key::Enter if self.validate_create_dialog(dialog)? => {
                dialog.view = CreateView::Confirm;
            }
            _ => {}
        }
        Ok(true)
    }

    fn cycle_create_type(&mut self, dialog: &mut CreateDialog, step: isize) -> AppResult<()> {
        dialog.issue_type_index = wrapped_index(dialog.issue_type_index, dialog.issue_types.len(), step);
        dialog.candidates = self.store.create_parent_candidates(&dialog.project, dialog.issue_type().hierarchy)?;
        if !dialog.description_edited {
            dialog.description = dialog.issue_type().description_template.clone().unwrap_or_default();
        }
        dialog.candidate_selected = 0;
        dialog.clear_warnings();
        Ok(())
    }

    fn update_create_due(&mut self, dialog: &mut CreateDialog) {
        if !dialog.due_pristine {
            return;
        }
        let Some(start) = crate::time::parse_date(dialog.start.trim()) else {
            return;
        };
        match dialog.due_default.resolve(start) {
            Ok(Some(due)) => dialog.due = due.to_string(),
            Ok(None) => dialog.due.clear(),
            Err(_) => self.status = Some(crate::time::SUPPORTED_DATE_RANGE.to_owned()),
        }
    }

    pub(crate) fn create_rule_points(&self, dialog: &CreateDialog) -> Option<f64> {
        if !dialog.points_input.trim().is_empty() || dialog.duplicate.as_ref().is_some_and(|draft| draft.points.is_some()) {
            return None;
        }
        let parent = dialog.parent.trim();
        self.store.preview_rule_points(
            &dialog.project,
            &dialog.issue_type().name,
            &dialog.summary,
            (!parent.is_empty()).then_some(parent),
        )
    }

    fn validate_create_dialog(&self, dialog: &mut CreateDialog) -> AppResult<bool> {
        let labels = i18n::tui_labels(self.lang);
        let issue_labels = i18n::issue_labels(self.lang);
        let configured = match self.store.project(&dialog.project) {
            Ok(project) => project,
            Err(error) => {
                dialog.warnings = vec![CreateWarning {
                    field: dialog.field,
                    message: error.render(false, self.lang),
                }];
                return Ok(false);
            }
        };
        dialog.warnings.clear();
        dialog.parent_summary = None;

        if dialog.summary.trim().is_empty() {
            push_create_warning(&mut dialog.warnings, CreateField::Summary, labels.create_summary_blank);
        }
        let issue_type_name = dialog.issue_type().name.clone();
        let issue_type_hierarchy = dialog.issue_type().hierarchy;
        if !configured
            .issue_types
            .iter()
            .any(|configured| configured.name.eq_ignore_ascii_case(&issue_type_name))
        {
            push_create_warning(&mut dialog.warnings, CreateField::Type, labels.create_type_invalid);
        }
        if let Some(priority) = dialog.priority()
            && !configured
                .priorities
                .iter()
                .any(|configured| configured.name.eq_ignore_ascii_case(priority))
        {
            push_create_warning(&mut dialog.warnings, CreateField::Priority, labels.create_priority_invalid);
        }
        let parent = (!dialog.parent.trim().is_empty()).then(|| dialog.parent.trim().to_owned());
        if let Err(error) = self
            .store
            .validate_create_parent(&dialog.project, issue_type_hierarchy, parent.as_deref())
        {
            let message = if matches!(error, AppError::NotFound(_)) {
                labels.create_parent_missing
            } else {
                labels.create_parent_invalid
            };
            push_create_warning(&mut dialog.warnings, CreateField::Parent, message);
        } else if let Some(parent) = &parent {
            dialog.parent_summary = Some(self.store.issue(parent, false, false)?.summary);
        }

        let parsed_start = validate_create_date(&mut dialog.warnings, CreateField::Start, dialog.start.trim(), labels.create_start_invalid);
        let parsed_due = validate_create_date(&mut dialog.warnings, CreateField::Due, dialog.due.trim(), labels.create_due_invalid);
        if let (Some(start), Some(due)) = (parsed_start, parsed_due)
            && start > due
        {
            push_create_warning(&mut dialog.warnings, CreateField::Start, labels.create_start_after_due);
        }

        let required = configured
            .required_fields
            .iter()
            .filter(|required| required.issue_type.eq_ignore_ascii_case(&issue_type_name))
            .map(|required| required.field.as_str())
            .collect::<BTreeSet<_>>();
        if required.contains("priority") && dialog.priority().is_none() {
            push_create_warning(
                &mut dialog.warnings,
                CreateField::Priority,
                &i18n::tui_create_required(self.lang, issue_labels.priority),
            );
        }
        if required.contains("start_date") && dialog.start.trim().is_empty() {
            push_create_warning(&mut dialog.warnings, CreateField::Start, labels.create_start_required);
        }
        if required.contains("due_date") && dialog.due.trim().is_empty() {
            push_create_warning(&mut dialog.warnings, CreateField::Due, labels.create_due_required);
        }
        if !dialog.points_input.trim().is_empty() && dialog.points().is_none() {
            push_create_warning(&mut dialog.warnings, CreateField::Points, i18n::invalid_create_points(self.lang));
        } else if required.contains("story_points") && dialog.points().or_else(|| self.create_rule_points(dialog)).is_none() {
            push_create_warning(
                &mut dialog.warnings,
                CreateField::Points,
                &i18n::tui_create_required(self.lang, issue_labels.points),
            );
        }
        if required.contains("description") && dialog.description.trim().is_empty() {
            push_create_warning(
                &mut dialog.warnings,
                CreateField::Description,
                &i18n::tui_create_required(self.lang, issue_labels.description),
            );
        }
        if let Some(warning) = dialog.warnings.first() {
            dialog.field = warning.field;
            dialog.candidates_open = dialog.field == CreateField::Parent;
        }
        Ok(dialog.warnings.is_empty())
    }

    fn create_confirmed_issue(&mut self, dialog: &mut CreateDialog) -> AppResult<bool> {
        crate::store::git_sync::fetch_before_create(&mut self.store);
        let input = CreateIssueInput {
            project: dialog.project.clone(),
            issue_type: dialog.issue_type().name.clone(),
            summary: dialog.summary.clone(),
            parent: (!dialog.parent.trim().is_empty()).then(|| dialog.parent.trim().to_owned()),
            priority: dialog.priority().map(str::to_owned),
            start: (!dialog.start.trim().is_empty()).then(|| dialog.start.trim().to_owned()),
            due: (!dialog.due.trim().is_empty()).then(|| dialog.due.trim().to_owned()),
            points: dialog.points(),
            labels: Vec::new(),
            description: dialog.description.clone(),
        };
        let result = if let Some(draft) = &dialog.duplicate {
            self.store
                .duplicate_issue(
                    &draft.source,
                    DuplicateIssueInput {
                        issue_type: Some(input.issue_type),
                        summary: Some(input.summary),
                        parent: Some(input.parent),
                        priority: Some(input.priority),
                        start: input.start,
                        due: input.due,
                        points: Some(input.points),
                        labels: Some(draft.labels.clone()),
                        description: Some(input.description),
                        link: false,
                    },
                    "tui",
                )
                .map(|_| ())
        } else {
            self.store.create_issue(input, "tui").map(|_| ())
        };
        match result {
            Ok(_) => {
                self.finish_write(Ok(()))?;
                Ok(false)
            }
            Err(error) => {
                dialog.view = CreateView::Form;
                dialog.warnings = vec![CreateWarning {
                    field: dialog.field,
                    message: error.render(false, self.lang),
                }];
                Ok(true)
            }
        }
    }

    fn edit_description(&mut self) -> AppResult<()> {
        let Some((key, version)) = self.selected_identity() else { return Ok(()) };
        let issue = self.store.issue(&key, false, false)?;
        let edited = self.editor.edit(&issue.description);
        self.request_full_redraw();
        match edited {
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
        let edited = self.editor.edit("");
        self.request_full_redraw();
        match edited {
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
        // Taken for every outcome: when several issues are written and a later one fails, the
        // earlier ones have been moved.
        let skipped = i18n::start_dates_skipped_warning(self.lang, &self.store.take_skipped_start_dates());
        self.show_write_result(result)?;
        let notices = self.store.take_point_notices();
        self.show_point_notices(&notices);
        if let Some(skipped) = skipped {
            self.status = Some(match self.status.take() {
                Some(status) => format!("{status} · {skipped}"),
                None => skipped,
            });
        }
        Ok(())
    }

    fn show_point_notices(&mut self, notices: &[crate::store::points::PointNotice]) {
        use crate::store::points::PointNotice;
        let parents = notices.iter().filter(|notice| matches!(notice, PointNotice::Parent(_))).count();
        let mut messages = notices
            .iter()
            .filter(|notice| parents <= 1 || matches!(notice, PointNotice::Rule { .. }))
            .map(|notice| i18n::point_notice(self.lang, notice))
            .collect::<Vec<_>>();
        if parents > 1 {
            messages.push(i18n::tui_parent_points_updated(self.lang, parents));
        }
        if !messages.is_empty() {
            if let Some(status) = self.status.take() {
                messages.insert(0, status);
            }
            self.status = Some(messages.join(" · "));
        }
    }

    fn show_write_result(&mut self, result: AppResult<()>) -> AppResult<()> {
        match result {
            Ok(()) => {
                let warning = self.after_write();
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
                    _ if self.lang == Lang::Ja => labels.operation_failed.to_owned(),
                    _ => error.render(false, self.lang),
                });
                Ok(())
            }
        }
    }

    fn finish_planning_write<T>(&mut self, result: AppResult<T>) -> AppResult<Option<T>> {
        match result {
            Ok(value) => {
                let warning = self.after_write();
                if self.all_stores {
                    self.reload_ledger_sprint_rows()?;
                } else {
                    self.reload_planning_rows()?;
                }
                self.revision = self.combined_revision()?;
                self.status = warning;
                let notices = self.store.take_point_notices();
                self.show_point_notices(&notices);
                Ok(Some(value))
            }
            Err(AppError::Conflict { .. }) => {
                if self.all_stores {
                    self.reload_ledger_sprint_rows()?;
                } else {
                    self.reload_planning_rows()?;
                }
                self.revision = self.combined_revision()?;
                self.status = Some(i18n::tui_labels(self.lang).changed_elsewhere.to_owned());
                Ok(None)
            }
            Err(error) => {
                self.status = Some(error.render(false, self.lang));
                Ok(None)
            }
        }
    }

    fn apply_search(&mut self, input: &str) -> AppResult<()> {
        let query = if crate::query::parse(input).is_ok() {
            input.to_owned()
        } else {
            format!("summary ~ \"{}\"", escape_query_string(input))
        };
        let before = (self.query.clone(), self.backlog_previous_query.clone());
        if self.set_query(query)? {
            // A second search still goes back to the list before the first one.
            self.search_previous.get_or_insert(before);
            self.backlog_previous_query = None;
        }
        Ok(())
    }

    /// Esc on the list: goes back from a search to the list before it, else drops the filter.
    /// Does nothing when neither is shown.
    fn clear_search(&mut self) -> AppResult<()> {
        if let Some((query, backlog)) = self.search_previous.take() {
            if self.set_query(query)? {
                self.backlog_previous_query = backlog;
            }
        } else if !self.list_filter.is_empty() {
            self.apply_filter(ListFilter::default())?;
        }
        Ok(())
    }

    fn open_filter(&mut self) -> AppResult<()> {
        let (issue_types, statuses, priority_names) = if self.all_stores {
            let mut issue_types = Vec::new();
            let mut statuses = Vec::new();
            let mut priorities = Vec::new();
            let mut seen_types = BTreeSet::new();
            let mut seen_statuses = BTreeSet::new();
            let mut seen_priorities = BTreeSet::new();
            for entry in &self.ledgers.ledgers {
                let Some(store) = self.store_named(&entry.name) else { continue };
                for summary in store.projects()?.projects {
                    let project = store.project(&summary.key)?;
                    for issue_type in project.issue_types.into_iter().filter(|issue_type| issue_type.hierarchy == 1) {
                        if seen_types.insert(issue_type.name.clone()) {
                            issue_types.push(issue_type.name);
                        }
                    }
                    for status in project.statuses {
                        if seen_statuses.insert(status.name.clone()) {
                            statuses.push(status.name);
                        }
                    }
                    for priority in project.priorities {
                        if seen_priorities.insert(priority.name.clone()) {
                            priorities.push(priority.name);
                        }
                    }
                }
            }
            (issue_types, statuses, priorities)
        } else {
            let project = self.store.project(&self.current_project()?)?;
            (
                project
                    .issue_types
                    .into_iter()
                    .filter(|issue_type| issue_type.hierarchy == 1)
                    .map(|issue_type| issue_type.name)
                    .collect(),
                project.statuses.into_iter().map(|status| status.name).collect(),
                project.priorities.into_iter().map(|priority| priority.name).collect(),
            )
        };
        let mut statement = self
            .store
            .connection()
            .prepare("SELECT DISTINCT label FROM labels ORDER BY LOWER(label), label")?;
        let labels = statement.query_map([], |row| row.get(0))?.collect::<Result<Vec<String>, _>>()?;
        self.modal = Some(Modal::Filter(FilterEditor {
            draft: self.list_filter.clone(),
            candidates: FilterCandidates {
                issue_types,
                statuses,
                priorities: priority_names.into_iter().map(Some).chain(std::iter::once(None)).collect(),
                labels,
            },
            field: FilterField::IssueType,
            selected: 0,
            label_query: String::new(),
            label_input: false,
        }));
        Ok(())
    }

    fn open_views(&mut self) -> AppResult<()> {
        let project = self.current_project()?;
        let views = self.store.views(&project)?;
        self.modal = Some(Modal::Views { project, views, selected: 0 });
        Ok(())
    }

    fn open_view_save(&mut self) {
        self.modal = Some(Modal::ViewName {
            value: self.active_view.as_ref().map_or_else(String::new, |active| active.name.clone()),
        });
    }

    fn current_view_definition(&self) -> AppResult<ViewDefinition> {
        let query = self.backlog_previous_query.as_deref().unwrap_or(&self.query);
        Ok(ViewDefinition {
            version: 1,
            query: Some(remove_done_filter(query)),
            filter: self.list_filter.clone(),
            sort: self.list_sort.into(),
            show_done: self.show_done,
            backlog: self.backlog_previous_query.is_some(),
        })
    }

    fn save_current_view(&mut self, project: &str, name: &str, definition: ViewDefinition, overwrite: bool) -> AppResult<()> {
        match self.store.save_view(project, name, &definition, overwrite, "tui") {
            Ok(_) => {
                self.after_view_write()?;
                self.active_view = Some(ActiveView {
                    name: name.to_owned(),
                    state: self.current_view_definition()?,
                });
            }
            Err(error) => self.status = Some(error.render(false, self.lang)),
        }
        Ok(())
    }

    fn after_view_write(&mut self) -> AppResult<()> {
        let warning = self.after_write();
        self.reload()?;
        self.status = warning;
        Ok(())
    }

    fn apply_saved_view(&mut self, view: &StoredView) -> AppResult<()> {
        self.search_previous = None;
        let resolved = view_jql(&self.store, &view.project, &view.definition, None, self.today)?;
        let list_sort = view.definition.sort.map_or(ListSort::Default, ListSort::from);
        let mut tree = self.store.issue_tree(&resolved.jql, None, false)?;
        sort_tree(&mut tree, list_sort, &self.status_ranks);

        let base = view.definition.query.as_deref().unwrap_or("");
        let mut normal_clauses = vec![format!("project = {}", view.project)];
        if !view.definition.show_done {
            normal_clauses.push("statusCategory != Done".to_owned());
        }
        let normal_query = crate::query::compose(base, Some(&normal_clauses.join(" AND ")), None)?;
        self.query = if view.definition.backlog {
            let mut backlog_clauses = normal_clauses;
            backlog_clauses.push("sprint is EMPTY".to_owned());
            self.backlog_previous_query = Some(normal_query);
            crate::query::compose(base, Some(&backlog_clauses.join(" AND ")), None)?
        } else {
            self.backlog_previous_query = None;
            normal_query
        };
        self.show_done = view.definition.show_done;
        self.list_filter = resolved.filter;
        self.list_sort = list_sort;
        self.tree = tree;
        self.rebuild_rows()?;
        self.active_view = Some(ActiveView {
            name: view.name.clone(),
            state: self.current_view_definition()?,
        });
        self.status = (!resolved.warnings.is_empty()).then(|| resolved.warnings.join(" · "));
        Ok(())
    }

    fn open_sort(&mut self) {
        let (selected, direction) = match self.list_sort {
            ListSort::Default => (0, ListSortField::Due.default_direction()),
            ListSort::Custom { field, direction } => (
                ListSortField::ALL.iter().position(|candidate| *candidate == field).unwrap_or_default(),
                direction,
            ),
        };
        self.modal = Some(Modal::Sort(SortEditor {
            selected,
            direction,
            direction_changed: false,
        }));
    }

    fn apply_filter(&mut self, filter: ListFilter) -> AppResult<()> {
        let reveal_matches = !filter.is_empty();
        let effective = self.effective_query_with(&self.query, &filter, self.list_sort)?;
        match self.store.issue_tree(&effective, None, false) {
            Ok(mut tree) => {
                sort_tree(&mut tree, self.list_sort, &self.status_ranks);
                self.list_filter = filter;
                self.tree = tree;
                if reveal_matches {
                    self.selected = reveal_filter_matches(&self.tree, &mut self.expanded);
                }
                self.rebuild_rows()?;
            }
            Err(error) => self.status = Some(error.render(false, self.lang)),
        }
        Ok(())
    }

    fn apply_sort(&mut self, sort: ListSort) -> AppResult<()> {
        let effective = self.effective_query_with(&self.query, &self.list_filter, sort)?;
        match self.store.issue_tree(&effective, None, false) {
            Ok(mut tree) => {
                sort_tree(&mut tree, sort, &self.status_ranks);
                self.list_sort = sort;
                self.tree = tree;
                self.rebuild_rows()?;
            }
            Err(error) => self.status = Some(error.render(false, self.lang)),
        }
        Ok(())
    }

    fn effective_query_with(&self, query: &str, filter: &ListFilter, sort: ListSort) -> AppResult<String> {
        let project = match self.current_project() {
            Ok(project) => project,
            Err(_) if filter.is_empty() => {
                let order = sort.order_by();
                return crate::query::compose(query, None, order.as_deref());
            }
            Err(error) => return Err(error),
        };
        let query = if filter_includes_done_status(&self.store, &project, filter)? {
            remove_done_filter(query)
        } else {
            query.to_owned()
        };
        let definition = ViewDefinition {
            version: 1,
            query: Some(query),
            filter: filter.clone(),
            sort: sort.into(),
            // The live query already contains the done/backlog clauses. These flags are applied
            // only when a persisted definition is recalled.
            show_done: true,
            backlog: false,
        };
        Ok(view_jql(&self.store, &project, &definition, None, self.today)?.jql)
    }

    fn toggle_done(&mut self) -> AppResult<()> {
        let query = if has_done_filter(&self.query) {
            remove_done_filter(&self.query)
        } else {
            add_done_filter(&self.query)
        };
        self.set_query(query).map(|_| ())
    }

    fn toggle_backlog(&mut self) -> AppResult<()> {
        self.search_previous = None;
        if let Some(previous) = self.backlog_previous_query.clone() {
            if self.set_query(previous)? {
                self.backlog_previous_query = None;
            }
            return Ok(());
        }

        let previous = self.query.clone();
        let project = self.current_project()?;
        let query = format!("project = {project} AND sprint is EMPTY AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC");
        if self.set_query(query)? {
            self.backlog_previous_query = Some(previous);
        }
        Ok(())
    }

    fn set_query(&mut self, query: String) -> AppResult<bool> {
        let effective = self.effective_query_with(&query, &self.list_filter, self.list_sort)?;
        match self.store.issue_tree(&effective, None, false) {
            Ok(mut tree) => {
                sort_tree(&mut tree, self.list_sort, &self.status_ranks);
                if self.wbs_source == WbsSource::Issues {
                    self.wbs_tree = self.store.issue_tree(&query, None, false)?;
                    self.rebuild_wbs_rows()?;
                }
                self.query = query;
                self.show_done = !has_done_filter(&self.query);
                self.tree = tree;
                self.rebuild_rows()?;
                Ok(true)
            }
            Err(error) => {
                self.status = Some(error.render(false, self.lang));
                Ok(false)
            }
        }
    }

    fn reload(&mut self) -> AppResult<()> {
        let selected = self.selected.clone();
        let detail_key = (self.screen == Screen::Detail)
            .then(|| self.detail.as_ref().map(|issue| issue.key.clone()))
            .flatten();
        self.status_ranks = load_status_ranks(&self.store)?;
        if self.all_stores {
            self.all_store_trees = self.load_all_store_trees();
        } else {
            let effective = self.effective_query_with(&self.query, &self.list_filter, self.list_sort)?;
            self.tree = self.store.issue_tree(&effective, None, false)?;
            sort_tree(&mut self.tree, self.list_sort, &self.status_ranks);
        }
        self.rebuild_rows()?;
        if self.all_stores && self.showing_ledger_sprints() {
            self.reload_ledger_sprints()?;
        } else if !self.all_stores {
            self.reload_wbs_tree()?;
            self.rebuild_wbs_rows()?;
            self.reload_sprints()?;
        }
        self.reload_calendar()?;
        if !self.all_stores && (self.screen == Screen::Planning || (self.screen == Screen::Detail && self.detail_return == Screen::Planning)) {
            self.reload_planning_rows()?;
            self.reload_planning_velocity()?;
        }
        if selected.as_ref().is_some_and(|key| self.rows.iter().any(|row| &row.key == key)) {
            self.selected = selected;
        }
        if self.screen == Screen::Detail {
            self.detail = detail_key.as_deref().map(|key| self.store.issue(key, true, true)).transpose()?;
            self.detail_notes = if let Some(key) = detail_key.as_deref() {
                self.notes_for_key(key)?
            } else {
                Vec::new()
            };
            if self.detail.is_none() {
                self.close_detail();
            }
        }
        self.revision = self.combined_revision()?;
        self.clamp_settings_selection();
        Ok(())
    }

    fn clamp_settings_selection(&mut self) {
        self.settings_selected = self.settings_selected.min(self.settings_items().len().saturating_sub(1));
    }

    fn reset_create_settings_target(&mut self) {
        self.create_settings_target = if config::load(&self.database)
            .ok()
            .and_then(|config| config.create.ledger)
            .is_some_and(|layer| layer.has_any_value())
        {
            config::CreateConfigTarget::Ledger
        } else {
            config::CreateConfigTarget::Shared
        };
    }

    fn reload_calendar(&mut self) -> AppResult<()> {
        const DEFAULT_QUERY: &str = "statusCategory != Done ORDER BY key ASC";
        let selected_key = self
            .calendar_week_indices()
            .get(self.calendar_selected)
            .and_then(|index| self.calendar_issues.get(*index))
            .map(|issue| issue.key.clone());
        let mut dated = Vec::new();
        let mut undated = 0;
        if self.all_stores {
            let mut failures = Vec::new();
            for entry in &self.ledgers.ledgers {
                let Some(store) = self.store_named(&entry.name) else { continue };
                match store.list_issues(DEFAULT_QUERY, None, false) {
                    Ok(list) => append_calendar_issues(&mut dated, &mut undated, list.issues, Some(&entry.name)),
                    Err(error) => failures.push(format!("{}: {}", entry.name, error.render(false, self.lang))),
                }
            }
            if !failures.is_empty() {
                self.status = Some(failures.join(" · "));
            }
        } else {
            let query = match &self.calendar_view {
                Some(view) => view_jql(&self.store, &view.project, &view.definition, None, self.today)?.jql,
                None => DEFAULT_QUERY.to_owned(),
            };
            let list = self.store.list_issues(&query, None, false)?;
            append_calendar_issues(&mut dated, &mut undated, list.issues, None);
        }
        self.calendar_issues = dated;
        self.calendar_undated = undated;
        let indices = self.calendar_week_indices();
        self.calendar_selected = selected_key
            .as_ref()
            .and_then(|key| {
                indices
                    .iter()
                    .position(|index| self.calendar_issues.get(*index).is_some_and(|issue| &issue.key == key))
            })
            .unwrap_or_else(|| self.calendar_selected.min(indices.len().saturating_sub(1)));
        Ok(())
    }

    fn rebuild_rows(&mut self) -> AppResult<()> {
        if self.all_stores {
            return self.rebuild_all_store_rows();
        }
        let progress = self.store.descendant_category_counts(&self.progress_parent_keys())?;
        let mut rows = Vec::new();
        for group in &self.tree.groups {
            if let Some(epic) = &group.epic {
                rows.push(row_from_issue(
                    epic,
                    0,
                    !group.tasks.is_empty(),
                    progress.get(&epic.key).copied().map(progress_counts),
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
                    progress.get(&task.issue.key).copied().map(progress_counts),
                ));
                if self.expanded.contains(&task.issue.key) {
                    rows.extend(task.subtasks.iter().map(|subtask| row_from_issue(subtask, task_depth + 1, false, None)));
                }
            }
        }
        // When the selected issue drops out of the list (for example after it is completed),
        // keep the cursor at the same position instead of jumping back to the first row.
        let previous_index = self
            .selected
            .as_ref()
            .and_then(|key| self.rows.iter().position(|row| &row.key == key))
            .unwrap_or_default();
        self.rows = rows;
        if self.selected.as_ref().is_none_or(|key| !self.rows.iter().any(|row| &row.key == key)) {
            let index = previous_index.min(self.rows.len().saturating_sub(1));
            self.selected = self.rows.get(index).map(|row| row.key.clone());
        }
        Ok(())
    }

    fn rebuild_wbs_rows(&mut self) -> AppResult<()> {
        let selected_key = self.wbs_rows.get(self.wbs_selected).map(|row| row.key.clone());
        let progress = self.store.descendant_category_counts(&self.wbs_progress_parent_keys())?;
        let mut rows = Vec::new();
        let mut numbers = Vec::new();
        for (group_index, group) in self.wbs_tree.groups.iter().enumerate() {
            let top = (group_index + 1).to_string();
            if let Some(epic) = &group.epic {
                let mut row = row_from_issue(epic, 0, !group.tasks.is_empty(), progress.get(&epic.key).copied().map(progress_counts));
                if row.start.is_none() || row.due.is_none() {
                    let dates = group
                        .tasks
                        .iter()
                        .flat_map(|task| std::iter::once(&task.issue).chain(task.subtasks.iter()))
                        .flat_map(|issue| [issue.start.as_deref(), issue.due.as_deref()])
                        .flatten()
                        .filter_map(crate::viz::geometry::parse_day)
                        .collect::<Vec<_>>();
                    if row.start.is_none() {
                        row.start = dates.iter().min().map(ToString::to_string);
                    }
                    if row.due.is_none() {
                        row.due = dates.iter().max().map(ToString::to_string);
                    }
                }
                rows.push(row);
                numbers.push(top.clone());
            }
            for (task_index, task) in group.tasks.iter().enumerate() {
                let middle = format!("{top}.{}", task_index + 1);
                rows.push(row_from_issue(
                    &task.issue,
                    usize::from(group.epic.is_some()),
                    !task.subtasks.is_empty(),
                    progress.get(&task.issue.key).copied().map(progress_counts),
                ));
                numbers.push(middle.clone());
                for (subtask_index, subtask) in task.subtasks.iter().enumerate() {
                    rows.push(row_from_issue(subtask, usize::from(group.epic.is_some()) + 1, false, None));
                    numbers.push(format!("{middle}.{}", subtask_index + 1));
                }
            }
        }

        for index in 0..rows.len() {
            if rows[index].expandable && self.wbs_collapsed.contains(&rows[index].key) {
                let depth = rows[index].depth;
                rows[index].hidden_descendants = rows[index + 1..].iter().take_while(|row| row.depth > depth).count();
            }
        }
        self.wbs_all_rows = rows.clone();

        let mut visible_rows = Vec::new();
        let mut visible_numbers = Vec::new();
        let mut hidden_below = None;
        for (row, number) in rows.into_iter().zip(numbers) {
            if let Some(depth) = hidden_below {
                if row.depth > depth {
                    continue;
                }
                hidden_below = None;
            }
            if row.expandable && self.wbs_collapsed.contains(&row.key) {
                hidden_below = Some(row.depth);
            }
            visible_rows.push(row);
            visible_numbers.push(number);
        }
        self.wbs_rows = visible_rows;
        self.wbs_numbers = visible_numbers;

        let mut candidate = selected_key;
        let mut selected = None;
        while let Some(key) = candidate {
            if let Some(index) = self.wbs_rows.iter().position(|row| row.key == key) {
                selected = Some(index);
                break;
            }
            candidate = self.wbs_all_rows.iter().find(|row| row.key == key).and_then(|row| row.parent.clone());
        }
        self.wbs_selected = selected.unwrap_or(0);
        Ok(())
    }

    fn toggle_wbs_selected(&mut self) -> AppResult<()> {
        let Some(row) = self.wbs_rows.get(self.wbs_selected) else {
            return Ok(());
        };
        if !row.expandable {
            return Ok(());
        }
        if !self.wbs_collapsed.remove(&row.key) {
            self.wbs_collapsed.insert(row.key.clone());
        }
        self.rebuild_wbs_rows()
    }

    fn expand_wbs_selected(&mut self) -> AppResult<()> {
        let Some(row) = self.wbs_rows.get(self.wbs_selected) else {
            return Ok(());
        };
        if row.expandable && self.wbs_collapsed.remove(&row.key) {
            self.rebuild_wbs_rows()?;
        }
        Ok(())
    }

    fn collapse_wbs_or_select_parent(&mut self) -> AppResult<()> {
        let Some(row) = self.wbs_rows.get(self.wbs_selected).cloned() else {
            return Ok(());
        };
        if row.expandable && !self.wbs_collapsed.contains(&row.key) {
            self.wbs_collapsed.insert(row.key);
            self.rebuild_wbs_rows()?;
        } else if let Some(parent) = row.parent
            && let Some(index) = self.wbs_rows.iter().position(|candidate| candidate.key == parent)
        {
            self.wbs_selected = index;
        }
        Ok(())
    }

    fn collapse_all_wbs(&mut self) {
        self.wbs_collapsed
            .extend(self.wbs_all_rows.iter().filter(|row| row.expandable).map(|row| row.key.clone()));
    }

    fn toggle_wbs_source(&mut self) -> AppResult<()> {
        match self.wbs_source {
            WbsSource::Issues => {
                let Some(sprint_id) = self.selected_sprint_id() else {
                    self.status = Some(i18n::wbs_no_sprint(self.lang).to_owned());
                    return Ok(());
                };
                let project = self.current_project()?;
                let query = self.wbs_sprint_query(&project, sprint_id, self.selected_sprint_row);
                self.wbs_tree = self.store.issue_tree(&query, None, false)?;
                self.wbs_source = WbsSource::Sprint;
                self.wbs_sprint_id = Some(sprint_id);
                self.align_wbs_window_to_sprint();
            }
            WbsSource::Sprint => {
                self.wbs_tree = self.store.issue_tree(&self.query, None, false)?;
                self.wbs_source = WbsSource::Issues;
                self.wbs_sprint_id = None;
            }
        }
        self.wbs_selected = 0;
        self.rebuild_wbs_rows()
    }

    fn reload_wbs_tree(&mut self) -> AppResult<()> {
        match self.wbs_source {
            WbsSource::Issues => self.wbs_tree = self.store.issue_tree(&self.query, None, false)?,
            WbsSource::Sprint => {
                let Some(sprint_id) = self.selected_sprint_id() else {
                    self.wbs_source = WbsSource::Issues;
                    self.wbs_sprint_id = None;
                    self.wbs_tree = self.store.issue_tree(&self.query, None, false)?;
                    return Ok(());
                };
                if self.wbs_sprint_id != Some(sprint_id) {
                    self.wbs_sprint_id = Some(sprint_id);
                    self.align_wbs_window_to_sprint();
                }
                let project = self.current_project()?;
                let query = self.wbs_sprint_query(&project, sprint_id, self.selected_sprint_row);
                self.wbs_tree = self.store.issue_tree(&query, None, false)?;
            }
        }
        Ok(())
    }

    fn align_wbs_window_to_sprint(&mut self) {
        let Some(sprint) = self.selected_sprint() else {
            return;
        };
        let (Some(from), Some(to)) = (
            sprint.start.as_deref().and_then(crate::viz::geometry::parse_day),
            sprint.end.as_deref().and_then(crate::viz::geometry::parse_day),
        ) else {
            return;
        };
        self.wbs_window = Window { from, to };
    }

    /// The WBS query of sprint number `sprint_id`; `row` (its row id) says whether completed
    /// issues are shown. JQL names sprints by number.
    fn wbs_sprint_query(&self, project: &str, sprint_id: i64, row: Option<i64>) -> String {
        let done_filter = if row.is_some_and(|row| self.sprint_show_done.contains(&row)) {
            ""
        } else {
            " AND statusCategory != Done"
        };
        format!("project = {project} AND sprint = {sprint_id}{done_filter} ORDER BY due ASC, priority DESC, created DESC")
    }

    fn progress_parent_keys(&self) -> Vec<String> {
        self.tree
            .groups
            .iter()
            .flat_map(|group| {
                group
                    .epic
                    .iter()
                    .map(|epic| epic.key.clone())
                    .chain(group.tasks.iter().map(|task| task.issue.key.clone()))
            })
            .collect()
    }

    fn wbs_progress_parent_keys(&self) -> Vec<String> {
        self.wbs_tree
            .groups
            .iter()
            .flat_map(|group| {
                group
                    .epic
                    .iter()
                    .map(|epic| epic.key.clone())
                    .chain(group.tasks.iter().map(|task| task.issue.key.clone()))
            })
            .collect()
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
        match self.screen {
            Screen::Sprint => self
                .sprint_rows
                .get(self.sprint_selected)
                .map(|issue| (split_row_key(&issue.key).1.to_owned(), issue.version)),
            Screen::Planning => self
                .planning_selected_issue()
                .map(|issue| (split_row_key(&issue.key).1.to_owned(), issue.version)),
            Screen::Wbs => self.wbs_rows.get(self.wbs_selected).map(|row| (row.key.clone(), row.version)),
            Screen::Calendar => None,
            // The detail screen acts on the issue it shows. It may have been opened from the
            // sprint or WBS screen, where the issue is often not a visible row of the list.
            Screen::Detail => self.detail.as_ref().map(|issue| (issue.key.clone(), issue.version)),
            Screen::List => self.selected_row().map(|row| (split_row_key(&row.key).1.to_owned(), row.version)),
            Screen::Settings => None,
        }
    }
}

// --- ledgers: switching, the view of every ledger, and sync (05 §7.4, §9.4) -------------------

impl App {
    /// The ledger the TUI shows (none for a single file).
    pub fn current_store(&self) -> Option<&str> {
        self.ledgers.current.as_deref()
    }

    /// The ledger the issue acted on last belongs to.
    pub fn active_store(&self) -> Option<&str> {
        self.active_store.as_deref()
    }

    /// Whether the list shows the issues of every ledger.
    pub fn is_all_stores(&self) -> bool {
        self.all_stores
    }

    /// The names of the registered ledgers, in name order.
    pub fn ledger_names(&self) -> Vec<&str> {
        self.ledgers.ledgers.iter().map(|entry| entry.name.as_str()).collect()
    }

    /// The ledger the tab row names at its right: the ledger shown, or every ledger in the view of
    /// every ledger; none for a single file.
    pub fn ledger_label(&self) -> Option<String> {
        if self.all_stores {
            return Some(
                match self.lang {
                    Lang::En => "All ledgers",
                    Lang::Ja => "全台帳",
                }
                .to_owned(),
            );
        }
        self.ledgers.current.clone().or_else(|| {
            self.store
                .ledger_root()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
        })
    }

    /// The sync part of the status line (05 §7.4); none for a single file.
    pub fn sync_status_line(&self) -> Option<String> {
        let glance = self.sync_glance?;
        let label = if self.all_stores {
            match self.lang {
                Lang::En => "all ledgers".to_owned(),
                Lang::Ja => "全台帳".to_owned(),
            }
        } else {
            self.ledgers
                .current
                .clone()
                .or_else(|| {
                    self.store
                        .ledger_root()
                        .and_then(Path::file_name)
                        .map(|name| name.to_string_lossy().into_owned())
                })
                .unwrap_or_default()
        };
        Some(sync_status_text(self.lang, &label, &glance))
    }

    pub(crate) fn ledger_choice_label(&self, choice: Option<&str>) -> String {
        match choice {
            Some(name) => {
                let mut label = name.to_owned();
                if self.ledgers.default.as_deref() == Some(name) {
                    label.push_str(match self.lang {
                        Lang::En => " (default)",
                        Lang::Ja => "（既定）",
                    });
                }
                if !self.all_stores && self.ledgers.current.as_deref() == Some(name) {
                    label.push_str(" *");
                }
                label
            }
            None => {
                let mut label = match self.lang {
                    Lang::En => "All ledgers".to_owned(),
                    Lang::Ja => "全台帳".to_owned(),
                };
                if self.all_stores {
                    label.push_str(" *");
                }
                label
            }
        }
    }

    /// The ledgers whose sync the TUI follows: every ledger in the view of every ledger, else the
    /// one shown. (label, ledger directory, how `rs-tickets sync` finds it again).
    fn shown_ledgers(&self) -> Vec<(String, PathBuf, Vec<OsString>)> {
        if self.all_stores {
            return self
                .ledgers
                .ledgers
                .iter()
                .filter_map(|entry| {
                    let root = crate::store::ledger::root_of_database(&entry.database)?;
                    Some((entry.name.clone(), root, vec!["--store".into(), entry.name.clone().into()]))
                })
                .collect();
        }
        let (database, name) = match self.ledgers.current.as_deref() {
            Some(name) => match self.ledgers.database_of(name) {
                Some(database) => (database.to_owned(), Some(name)),
                None => (self.database.clone(), None),
            },
            None => (self.database.clone(), None),
        };
        let Some(root) = crate::store::ledger::root_of_database(&database) else {
            return Vec::new();
        };
        let selector = match name {
            Some(name) => vec!["--store".into(), name.into()],
            None => vec!["--db".into(), database.clone().into_os_string()],
        };
        vec![(name.map_or_else(|| database.display().to_string(), str::to_owned), root, selector)]
    }

    /// Starts the background sync of every ledger shown whose interval (`[sync]
    /// tui_fetch_minutes`, 5 minutes by default) has passed since its last start, or of every one
    /// when `force` (at start-up, 05 §7.4). The sync runs in another process; the revision check
    /// shows what it imported.
    pub fn launch_due_syncs(&mut self, now: Instant, force: bool) {
        for (label, root, selector) in self.shown_ledgers() {
            let due = force
                || crate::store::git_sync::tui_fetch_interval(&root).is_some_and(|interval| {
                    self.last_sync_launch
                        .get(&label)
                        .is_none_or(|last| now.saturating_duration_since(*last) >= interval)
                });
            if due {
                if force && crate::store::git_sync::tui_import_inbox_enabled(&root) {
                    self.sync_launcher.launch_importing_inbox(&root, &selector);
                } else {
                    self.sync_launcher.launch(&root, &selector);
                }
                self.last_sync_launch.insert(label, now);
            }
        }
    }

    /// Reads the sync state of the ledgers shown: unpushed commits (summed) and whether any fails.
    fn read_sync_glance(&mut self, now: Instant) {
        self.last_sync_glance = Some(now);
        let shown = self.shown_ledgers();
        if shown.is_empty() {
            self.sync_glance = None;
            return;
        }
        let mut glance = crate::store::git_sync::SyncGlance::default();
        let mut notices = Vec::new();
        for (_, root, _) in shown {
            let one = crate::store::git_sync::glance(&root);
            if let Some(unpushed) = one.unpushed {
                glance.unpushed = Some(glance.unpushed.unwrap_or_default() + unpushed);
            }
            glance.failing |= one.failing;
            glance.inbox_failing |= one.inbox_failing;
            notices.extend(
                crate::store::git_sync::take_inbox_point_changes(&root)
                    .into_iter()
                    .map(crate::store::points::PointNotice::Parent),
            );
        }
        self.sync_glance = Some(glance);
        self.show_point_notices(&notices);
    }

    /// After a successful write, as on the command line (05 §3.2, §6.2): renumbers what this
    /// replica lost, writes the snapshot, commits the files the write touched and starts the
    /// background sync. Returns the warnings to show; none of this fails the write.
    fn after_write(&mut self) -> Option<String> {
        let warning = after_store_write(
            &mut self.store,
            &self.database,
            self.active_store.as_deref(),
            self.lang,
            &mut *self.sync_launcher,
            &mut self.last_sync_launch,
        );
        if self.store.ledger_root().is_some() {
            self.read_sync_glance(Instant::now());
        }
        warning
    }

    /// The revision of every ledger shown, to see writes of other processes (a sync, the CLI).
    fn combined_revision(&self) -> AppResult<i64> {
        let mut revision = self.store.revision()?;
        if self.all_stores {
            for store in self.parked.values() {
                revision += store.revision()?;
            }
        }
        Ok(revision)
    }

    fn ledger_unavailable(&mut self) {
        self.status = Some(match self.lang {
            Lang::En => "No ledgers: this is a single file".to_owned(),
            Lang::Ja => "台帳がありません（単一ファイル）".to_owned(),
        });
    }

    fn not_in_all_stores(&mut self) {
        self.status = Some(match self.lang {
            Lang::En => "Not available in the view of every ledger (A to leave it)".to_owned(),
            Lang::Ja => "全台帳の表示では使えません（A で戻る）".to_owned(),
        });
    }

    fn open_ledger_choice(&mut self) {
        if self.ledgers.ledgers.is_empty() {
            self.ledger_unavailable();
            return;
        }
        let mut options = self.ledgers.ledgers.iter().map(|entry| Some(entry.name.clone())).collect::<Vec<_>>();
        options.push(None);
        let selected = if self.all_stores {
            options.len() - 1
        } else {
            options
                .iter()
                .position(|option| option.as_deref() == self.ledgers.current.as_deref())
                .unwrap_or(0)
        };
        self.modal = Some(Modal::LedgerChoice { options, selected });
    }

    /// Opens the store of ledger `name` with its names set.
    fn open_ledger_store(&self, name: &str) -> AppResult<Store> {
        let database = self
            .ledgers
            .database_of(name)
            .ok_or_else(|| AppError::NotFound(format!("ledger {name}")))?;
        if self.ledgers.registry_file.is_some()
            && let Some(root) = database.parent().and_then(Path::parent)
        {
            crate::store::ledger::read_ledger(root).map_err(|error| {
                if matches!(&error, AppError::Io(io) if io.kind() == std::io::ErrorKind::NotFound) {
                    AppError::NotFound(root.join(crate::store::ledger::LEDGER_FILE).display().to_string())
                } else {
                    error
                }
            })?;
        }
        let mut store = Store::open(database)?;
        store.set_names(self.ledgers.names(Some(name)));
        Ok(store)
    }

    /// Makes ledger `name` the one `store` belongs to; the others stay open while the view of every
    /// ledger is shown.
    fn focus(&mut self, name: &str) -> AppResult<()> {
        if self.active_store.as_deref() == Some(name) {
            return Ok(());
        }
        let store = match self.parked.remove(name) {
            Some(store) => store,
            None => self.open_ledger_store(name)?,
        };
        let previous = std::mem::replace(&mut self.store, store);
        if let Some(previous_name) = self.active_store.replace(name.to_owned())
            && self.all_stores
        {
            self.parked.insert(previous_name, previous);
        }
        if let Some(database) = self.ledgers.database_of(name) {
            self.database = database.to_owned();
        }
        self.reset_create_settings_target();
        self.clamp_settings_selection();
        self.editor.set_database(&self.database);
        self.restart_note_index()?;
        Ok(())
    }

    /// In the view of every ledger, makes the ledger of the selected row the one written to.
    fn focus_selected_row(&mut self) -> AppResult<()> {
        if !self.all_stores {
            return Ok(());
        }
        let Some(name) = self.selected.as_deref().and_then(|key| split_row_key(key).0).map(str::to_owned) else {
            return Ok(());
        };
        self.focus(&name)
    }

    /// Shows ledger `name` alone, as the TUI would have opened it.
    pub fn switch_ledger(&mut self, name: &str) -> AppResult<()> {
        if self.ledgers.database_of(name).is_none() {
            return Err(AppError::NotFound(format!("ledger {name}")));
        }
        self.all_stores = false;
        self.focus(name)?;
        self.parked.clear();
        self.all_store_trees.clear();
        self.unavailable_ledgers.clear();
        self.ledgers.current = Some(name.to_owned());
        self.query = match config::load(&self.database)?.tui.default_jql {
            Some(query) => query,
            None => default_query(&self.store)?,
        };
        self.show_done = !has_done_filter(&self.query);
        self.reset_view_state();
        self.reload()?;
        let now = Instant::now();
        self.launch_due_syncs(now, true);
        self.read_sync_glance(now);
        self.status = Some(match self.lang {
            Lang::En => format!("Ledger: {name}"),
            Lang::Ja => format!("台帳: {name}"),
        });
        Ok(())
    }

    /// Shows the issues of every ledger (`on`) or of the current one again.
    pub fn set_all_stores(&mut self, on: bool) -> AppResult<()> {
        if self.ledgers.ledgers.is_empty() {
            self.ledger_unavailable();
            return Ok(());
        }
        if on == self.all_stores {
            return Ok(());
        }
        if on {
            self.all_stores = true;
            let mut failures = Vec::new();
            for entry in self.ledgers.ledgers.clone() {
                if self.active_store.as_deref() == Some(entry.name.as_str()) || self.parked.contains_key(&entry.name) {
                    continue;
                }
                match self.open_ledger_store(&entry.name) {
                    Ok(store) => {
                        self.parked.insert(entry.name, store);
                    }
                    Err(error) => failures.push(format!("{}: {}", entry.name, error.render(false, self.lang))),
                }
            }
            self.all_stores_query = ALL_STORES_QUERY.to_owned();
            self.reset_view_state();
            self.reload()?;
            self.unavailable_ledgers = failures;
            self.append_sprint_status(self.unavailable_ledgers.clone());
        } else {
            let current = self.ledgers.current.clone();
            self.all_stores = false;
            if let Some(current) = current {
                self.focus(&current)?;
            }
            self.parked.clear();
            self.all_store_trees.clear();
            self.unavailable_ledgers.clear();
            self.reset_view_state();
            self.reload()?;
        }
        let now = Instant::now();
        self.launch_due_syncs(now, false);
        self.read_sync_glance(now);
        Ok(())
    }

    fn reset_view_state(&mut self) {
        self.backlog_previous_query = None;
        self.search_previous = None;
        self.list_filter = ListFilter::default();
        self.list_sort = ListSort::default();
        self.active_view = None;
        self.expanded.clear();
        self.selected = None;
        self.rows.clear();
        // current_project() falls back on these rows: rows of another ledger name its projects.
        self.sprint_rows.clear();
        self.planning_backlog.clear_ledger();
        self.planning_sprint.clear();
        self.wbs_rows.clear();
        self.calendar_issues.clear();
        self.calendar_undated = 0;
        self.calendar_view = None;
        self.selected_sprint_row = None;
        self.ledger_sprints = ledger_sprints::View::default();
        self.sprint_selected_from_search = false;
        self.sprint_selected = 0;
        self.planning_backlog_marks.clear();
        self.planning_sprint_marks.clear();
        self.planning_sprint_selected = 0;
        self.wbs_source = WbsSource::Issues;
        self.wbs_sprint_id = None;
        self.wbs_selected = 0;
        self.wbs_collapsed.clear();
        self.detail = None;
        self.detail_notes.clear();
        self.detail_scroll = 0;
        if self.screen == Screen::Detail {
            self.screen = self.detail_return;
        }
        if self.all_stores && !matches!(self.screen, Screen::Calendar | Screen::Sprint | Screen::Planning) {
            self.screen = Screen::List;
        }
    }

    fn toggle_all_stores_done(&mut self) -> AppResult<()> {
        self.all_stores_query = if self.all_stores_query == ALL_STORES_QUERY {
            ALL_STORES_QUERY_WITH_DONE.to_owned()
        } else {
            ALL_STORES_QUERY.to_owned()
        };
        self.reload()
    }

    /// The store of ledger `name` while the view of every ledger is shown.
    fn store_named(&self, name: &str) -> Option<&Store> {
        if self.active_store.as_deref() == Some(name) {
            Some(&self.store)
        } else {
            self.parked.get(name)
        }
    }

    /// The tree of each ledger for the view of every ledger. A ledger that cannot be read is left
    /// out and named in the status line.
    fn load_all_store_trees(&mut self) -> Vec<(String, TreeView)> {
        let mut trees = Vec::new();
        let mut failures = Vec::new();
        for entry in &self.ledgers.ledgers {
            let Some(store) = self.store_named(&entry.name) else { continue };
            match store.issue_tree(&self.all_stores_query, None, false) {
                Ok(tree) => trees.push((entry.name.clone(), tree)),
                Err(error) => failures.push(format!("{}: {}", entry.name, error.render(false, self.lang))),
            }
        }
        if !failures.is_empty() {
            self.status = Some(failures.join(" · "));
        }
        trees
    }

    /// The rows of the view of every ledger: each ledger's tree in name order, keys and parents
    /// with the ledger's name (`work:TASK-12`).
    fn rebuild_all_store_rows(&mut self) -> AppResult<()> {
        let mut rows = Vec::new();
        for (name, tree) in &self.all_store_trees {
            let Some(store) = self.store_named(name) else { continue };
            let parents = tree
                .groups
                .iter()
                .flat_map(|group| {
                    group
                        .epic
                        .iter()
                        .map(|epic| epic.key.clone())
                        .chain(group.tasks.iter().map(|task| task.issue.key.clone()))
                })
                .collect::<Vec<_>>();
            let progress = store.descendant_category_counts(&parents)?;
            let named = |key: &str| format!("{name}:{key}");
            let row = |issue: &ListIssue, depth: usize, expandable: bool| {
                let mut row = row_from_issue(issue, depth, expandable, progress.get(&issue.key).copied().map(progress_counts));
                row.key = named(&issue.key);
                row.parent = issue.parent.as_deref().map(named);
                row
            };
            for group in &tree.groups {
                if let Some(epic) = &group.epic {
                    rows.push(row(epic, 0, !group.tasks.is_empty()));
                    if !self.expanded.contains(&named(&epic.key)) {
                        continue;
                    }
                }
                let task_depth = usize::from(group.epic.is_some());
                for task in &group.tasks {
                    rows.push(row(&task.issue, task_depth, !task.subtasks.is_empty()));
                    if self.expanded.contains(&named(&task.issue.key)) {
                        rows.extend(task.subtasks.iter().map(|subtask| {
                            let mut row = row_from_issue(subtask, task_depth + 1, false, None);
                            row.key = named(&subtask.key);
                            row.parent = subtask.parent.as_deref().map(named);
                            row
                        }));
                    }
                }
            }
        }
        let previous_index = self
            .selected
            .as_ref()
            .and_then(|key| self.rows.iter().position(|row| &row.key == key))
            .unwrap_or_default();
        self.rows = rows;
        if self.selected.as_ref().is_none_or(|key| !self.rows.iter().any(|row| &row.key == key)) {
            let index = previous_index.min(self.rows.len().saturating_sub(1));
            self.selected = self.rows.get(index).map(|row| row.key.clone());
        }
        Ok(())
    }

    fn expand_all_stores(&mut self) {
        for (name, tree) in &self.all_store_trees {
            for group in &tree.groups {
                if let Some(epic) = &group.epic
                    && !group.tasks.is_empty()
                {
                    self.expanded.insert(format!("{name}:{}", epic.key));
                }
                for task in &group.tasks {
                    if !task.subtasks.is_empty() {
                        self.expanded.insert(format!("{name}:{}", task.issue.key));
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PropertyWriteOutcome {
    Saved,
    Rejected,
    Conflict,
}

fn property_editor(field: PropertyField, values: &PropertyValues, issue_types: &[String], priorities: &[String]) -> PropertyEditor {
    match field {
        PropertyField::Summary => PropertyEditor::Text(values.summary.clone()),
        PropertyField::IssueType => {
            let options = issue_types.iter().cloned().map(Some).collect::<Vec<_>>();
            let selected = options
                .iter()
                .position(|option| option.as_deref() == Some(&values.issue_type))
                .unwrap_or_default();
            PropertyEditor::Choice { options, selected }
        }
        PropertyField::Priority => {
            let options = priorities.iter().cloned().map(Some).chain(std::iter::once(None)).collect::<Vec<_>>();
            let selected = options.iter().position(|option| option == &values.priority).unwrap_or(options.len() - 1);
            PropertyEditor::Choice { options, selected }
        }
        PropertyField::Points => PropertyEditor::Text(values.points.map_or_else(String::new, crate::text::format_points)),
        PropertyField::Labels => PropertyEditor::Text(values.labels.join(" ")),
        PropertyField::Parent => unreachable!("parent uses the candidate picker"),
    }
}

pub(crate) fn parent_choice_indices(query: &str, candidates: &[ParentCandidate], allow_none: bool, no_parent: &str) -> Vec<Option<usize>> {
    let needle = query.to_lowercase();
    let mut choices = Vec::new();
    if allow_none && (needle.is_empty() || no_parent.to_lowercase().contains(&needle)) {
        choices.push(None);
    }
    choices.extend(candidates.iter().enumerate().filter_map(|(index, candidate)| {
        let matches = needle.is_empty() || candidate.key.to_lowercase().contains(&needle) || candidate.summary.to_lowercase().contains(&needle);
        matches.then_some(Some(index))
    }));
    choices
}

fn update_properties_after_save(
    outcome: PropertyWriteOutcome,
    detail: &Option<IssueView>,
    version: &mut i64,
    values: &mut PropertyValues,
    editor: &mut Option<PropertyEditor>,
) -> bool {
    match outcome {
        PropertyWriteOutcome::Saved => {
            if let Some(issue) = detail {
                *version = issue.version;
                *values = PropertyValues::from_issue(issue);
            }
            *editor = None;
            true
        }
        PropertyWriteOutcome::Rejected => true,
        PropertyWriteOutcome::Conflict => false,
    }
}

/// Defaults for a new sprint starting on the selected project's next available day.
pub fn default_sprint_fields(start: Date) -> (String, String, String) {
    let (name, start, end) = crate::store::sprints::next_sprint_fields(None, start);
    (name, start.to_string(), end.to_string())
}

fn add_calendar_days(day: Date, days: isize) -> Date {
    let days = i64::try_from(days).unwrap_or(if days.is_negative() { i64::MIN } else { i64::MAX });
    crate::time::saturating_add_days(day, days)
}

fn movement(key: Key, keymap: config::TuiKeyMap, half_page: isize) -> Option<isize> {
    match key {
        Key::Up => Some(-1),
        Key::Down => Some(1),
        Key::Char(character) if character == keymap.up => Some(-1),
        Key::Char(character) if character == keymap.down => Some(1),
        Key::Ctrl('d') => Some(half_page),
        Key::Ctrl('u') => Some(-half_page),
        Key::Char('g') => Some(isize::MIN),
        Key::Char('G') => Some(isize::MAX),
        _ => None,
    }
}

fn is_direction_key(key: Key, arrow: Key, configured: char) -> bool {
    key == arrow || key == Key::Char(configured)
}

fn config_warnings(config: &config::Config, lang: Lang) -> Option<String> {
    let mut warnings = Vec::new();
    if let Some(value) = config.tui.invalid_footer.as_deref() {
        warnings.push(match lang {
            Lang::En => format!("Unknown key guide setting {value:?}; using 1 line"),
            Lang::Ja => format!("案内の設定値 {value:?} は不明です．1 行を使います"),
        });
    }
    if let Some(value) = config.tui.invalid_layout.as_deref() {
        warnings.push(match lang {
            Lang::En => format!("Unknown keyboard layout {value:?}; using qwerty"),
            Lang::Ja => format!("キーボード配列 {value:?} は不明です．qwerty を使います"),
        });
    }
    if let Some(value) = config.tui.invalid_keys.as_deref() {
        warnings.push(match lang {
            Lang::En => format!("Invalid TUI key setting {value}; using layout defaults"),
            Lang::Ja => format!("TUI キー設定 {value} は不正です．配列の既定値を使います"),
        });
    }
    if let Some(value) = config.create.invalid_ledger_default_start() {
        warnings.push(match lang {
            Lang::En => format!(
                "Invalid ledger create.default_start {value:?}; using {} from the lower layer",
                config.create.effective_start().as_str()
            ),
            Lang::Ja => format!(
                "台帳の create.default_start の値 {value:?} は不正です．下位層の {} を使います",
                config.create.effective_start().as_str()
            ),
        });
    }
    if let Some(value) = config.create.invalid_ledger_default_due() {
        warnings.push(match lang {
            Lang::En => format!(
                "Invalid ledger create.default_due {value:?}; using {} from the lower layer",
                config.create.effective_due().as_str()
            ),
            Lang::Ja => format!(
                "台帳の create.default_due の値 {value:?} は不正です．下位層の {} を使います",
                config.create.effective_due().as_str()
            ),
        });
    }
    if let Some(value) = config.create.shared.invalid_default_start.as_deref() {
        warnings.push(match lang {
            Lang::En => format!("Invalid create.default_start {value:?}; using today"),
            Lang::Ja => format!("create.default_start の値 {value:?} は不正です．today を使います"),
        });
    }
    if let Some(value) = config.create.shared.invalid_default_due.as_deref() {
        warnings.push(match lang {
            Lang::En => format!("Invalid create.default_due {value:?}; using +7d"),
            Lang::Ja => format!("create.default_due の値 {value:?} は不正です．+7d を使います"),
        });
    }
    (!warnings.is_empty()).then(|| warnings.join(" · "))
}

fn create_date_editor_value(create: &config::CreateConfig, target: config::CreateConfigTarget, start: bool) -> String {
    let layer = create.layer(target);
    let (configured, invalid, effective) = if start {
        (
            layer.and_then(|layer| layer.default_start),
            layer.and_then(|layer| layer.invalid_default_start.as_deref()),
            create.effective_start(),
        )
    } else {
        (
            layer.and_then(|layer| layer.default_due),
            layer.and_then(|layer| layer.invalid_default_due.as_deref()),
            create.effective_due(),
        )
    };
    invalid
        .map(str::to_owned)
        .or_else(|| configured.map(config::CreateDateDefault::as_str))
        .unwrap_or_else(|| effective.as_str())
}

fn create_setting_saved_message(lang: Lang, target: config::CreateConfigTarget, effective_source: config::CreateValueSource) -> String {
    if target == config::CreateConfigTarget::Shared && effective_source == config::CreateValueSource::Ledger {
        return match lang {
            Lang::En => "Saved in the shared config; this ledger's value still takes precedence".to_owned(),
            Lang::Ja => "共有設定に保存しましたが，この台帳の値が引き続き優先されます".to_owned(),
        };
    }
    i18n::tui_labels(lang).settings_saved.to_owned()
}

fn append_calendar_issues(output: &mut Vec<CalendarIssue>, undated: &mut usize, issues: Vec<ListIssue>, ledger: Option<&str>) {
    for issue in issues {
        let start = issue.start.as_deref().and_then(crate::viz::geometry::parse_day);
        let due = issue.due.as_deref().and_then(crate::viz::geometry::parse_day);
        let key = ledger.map_or_else(|| issue.key.clone(), |ledger| format!("{ledger}:{}", issue.key));
        match CalendarIssue::from_dates(key, issue.project, issue.summary, issue.status, issue.category, start, due) {
            Some(issue) => output.push(issue),
            None => *undated += 1,
        }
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

fn toggle_set_value(values: &mut BTreeSet<String>, value: Option<&String>) {
    let Some(value) = value else { return };
    if !values.remove(value) {
        values.insert(value.clone());
    }
}

fn command_optional_value(arguments: &[String], lang: Lang) -> AppResult<Option<String>> {
    let [value] = arguments else {
        return Err(AppError::Invalid(i18n::tui_command_expected_one_value(lang).to_owned()));
    };
    Ok((!value.eq_ignore_ascii_case("none")).then(|| value.clone()))
}

fn command_points(arguments: &[String], lang: Lang) -> AppResult<Option<f64>> {
    let value = one_argument(arguments, lang)?;
    if value.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let points = value
        .parse::<f64>()
        .map_err(|_| AppError::Invalid(i18n::tui_command_points_value(lang).to_owned()))?;
    if !points.is_finite() || points < 0.0 {
        return Err(AppError::Invalid(i18n::tui_command_points_value(lang).to_owned()));
    }
    Ok(Some(points))
}

fn one_argument(arguments: &[String], lang: Lang) -> AppResult<String> {
    let [value] = arguments else {
        return Err(AppError::Invalid(i18n::tui_command_expected_one_value(lang).to_owned()));
    };
    Ok(value.clone())
}

pub(crate) fn command_screen(screen: Screen) -> command::CommandScreen {
    match screen {
        Screen::List => command::CommandScreen::List,
        Screen::Detail => command::CommandScreen::Detail,
        Screen::Sprint => command::CommandScreen::Sprint,
        Screen::Planning => command::CommandScreen::Planning,
        Screen::Wbs => command::CommandScreen::Wbs,
        Screen::Calendar => command::CommandScreen::Calendar,
        Screen::Settings => command::CommandScreen::Settings,
    }
}

fn join_values(values: &BTreeSet<String>) -> String {
    values.iter().cloned().collect::<Vec<_>>().join(",")
}

fn matched_group_count(group: &TreeGroup) -> usize {
    usize::from(group.epic.is_some() && !group.extra)
        + group
            .tasks
            .iter()
            .map(|task| usize::from(!task.extra) + task.subtasks.len())
            .sum::<usize>()
}

fn load_status_ranks(store: &Store) -> AppResult<HashMap<(String, String), (i64, i64)>> {
    let mut ranks = HashMap::new();
    for project in store.projects()?.projects {
        for status in store.project(&project.key)?.statuses {
            ranks.insert(
                (project.key.clone(), status.name),
                (status_category_rank(&status.category), status.position),
            );
        }
    }
    Ok(ranks)
}

fn status_category_rank(category: &str) -> i64 {
    match category {
        "new" => 0,
        "indeterminate" => 1,
        "done" => 2,
        _ => 3,
    }
}

fn reveal_filter_matches(tree: &TreeView, expanded: &mut BTreeSet<String>) -> Option<String> {
    let mut first_match = None;
    for group in &tree.groups {
        let epic_key = group.epic.as_ref().map(|epic| epic.key.as_str());
        if !group.extra {
            first_match = first_match.or_else(|| epic_key.map(str::to_owned));
        }
        for task in &group.tasks {
            if !task.extra {
                if let Some(epic_key) = epic_key {
                    expanded.insert(epic_key.to_owned());
                }
                first_match.get_or_insert_with(|| task.issue.key.clone());
            }
            for subtask in &task.subtasks {
                if let Some(epic_key) = epic_key {
                    expanded.insert(epic_key.to_owned());
                }
                expanded.insert(task.issue.key.clone());
                first_match.get_or_insert_with(|| subtask.key.clone());
            }
        }
    }
    first_match
}

fn sort_tree(tree: &mut TreeView, sort: ListSort, status_ranks: &HashMap<(String, String), (i64, i64)>) {
    let ListSort::Custom { field, direction } = sort else { return };
    tree.groups.sort_by(|left, right| match (&left.epic, &right.epic) {
        (Some(left), Some(right)) => issue_order(left, right, field, direction, status_ranks),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => match (left.tasks.first(), right.tasks.first()) {
            (Some(left), Some(right)) => issue_order(&left.issue, &right.issue, field, direction, status_ranks),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        },
    });
    for group in &mut tree.groups {
        group
            .tasks
            .sort_by(|left, right| issue_order(&left.issue, &right.issue, field, direction, status_ranks));
        for task in &mut group.tasks {
            task.subtasks
                .sort_by(|left, right| issue_order(left, right, field, direction, status_ranks));
        }
    }
}

fn issue_order(
    left: &ListIssue,
    right: &ListIssue,
    field: ListSortField,
    direction: SortDirection,
    status_ranks: &HashMap<(String, String), (i64, i64)>,
) -> Ordering {
    let primary = match field {
        ListSortField::Due => optional_order(left.due.as_deref(), right.due.as_deref(), direction),
        ListSortField::Start => optional_order(left.start.as_deref(), right.start.as_deref(), direction),
        ListSortField::Priority => priority_order(left, right, direction),
        ListSortField::Status => {
            let left_rank = status_ranks
                .get(&(left.project.clone(), left.status.clone()))
                .copied()
                .unwrap_or((status_category_rank(&left.category), i64::MAX));
            let right_rank = status_ranks
                .get(&(right.project.clone(), right.status.clone()))
                .copied()
                .unwrap_or((status_category_rank(&right.category), i64::MAX));
            directed(left_rank.cmp(&right_rank), direction)
        }
        ListSortField::IssueType => directed(left.issue_type.to_lowercase().cmp(&right.issue_type.to_lowercase()), direction),
        ListSortField::Updated => directed(left.updated.cmp(&right.updated), direction),
        ListSortField::Created => directed(left.created.cmp(&right.created), direction),
        ListSortField::Key => directed((left.project.as_str(), left.seq).cmp(&(right.project.as_str(), right.seq)), direction),
        ListSortField::Summary => directed(left.summary.to_lowercase().cmp(&right.summary.to_lowercase()), direction),
    };
    primary.then_with(|| default_issue_order(left, right))
}

fn default_issue_order(left: &ListIssue, right: &ListIssue) -> Ordering {
    optional_order(left.due.as_deref(), right.due.as_deref(), SortDirection::Asc)
        .then_with(|| priority_order(left, right, SortDirection::Desc))
        .then_with(|| right.created.cmp(&left.created))
        .then_with(|| (left.project.as_str(), left.seq).cmp(&(right.project.as_str(), right.seq)))
}

fn optional_order<T: Ord>(left: Option<T>, right: Option<T>, direction: SortDirection) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => directed(left.cmp(&right), direction),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn directed(ordering: Ordering, direction: SortDirection) -> Ordering {
    if direction == SortDirection::Desc {
        ordering.reverse()
    } else {
        ordering
    }
}

fn priority_order(left: &ListIssue, right: &ListIssue, direction: SortDirection) -> Ordering {
    let position_direction = if direction == SortDirection::Desc {
        SortDirection::Asc
    } else {
        SortDirection::Desc
    };
    optional_order(left.priority_position, right.priority_position, position_direction)
}

fn note_indexing_message(lang: Lang) -> &'static str {
    i18n::tui_labels(lang).notes_indexing
}

fn update_sort_editor_direction(editor: &mut SortEditor, sort: ListSort) {
    editor.direction_changed = false;
    let Some(field) = ListSortField::ALL.get(editor.selected).copied() else {
        return;
    };
    editor.direction = match sort {
        ListSort::Custom { field: current, direction } if current == field => direction,
        _ => field.default_direction(),
    };
}

fn list_sort_field_label(labels: &i18n::TuiLabels, field: ListSortField) -> &'static str {
    match field {
        ListSortField::Due => labels.col_due,
        ListSortField::Start => labels.sort_start,
        ListSortField::Priority => labels.col_priority,
        ListSortField::Status => labels.col_status,
        ListSortField::IssueType => labels.col_type,
        ListSortField::Updated => labels.sort_updated,
        ListSortField::Created => labels.sort_created,
        ListSortField::Key => labels.col_key,
        ListSortField::Summary => labels.col_summary,
    }
}

/// A sprint in a choice: its name, and its provisional number while it shares one (05 §6.2).
fn sprint_choice_label(sprint: &SprintData) -> String {
    match &sprint.provisional_id {
        Some(provisional) => format!("{} ({provisional})", sprint.name),
        None => sprint.name.clone(),
    }
}

fn row_from_issue(issue: &ListIssue, depth: usize, expandable: bool, progress: Option<ProgressCounts>) -> Row {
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
        start: issue.start.clone(),
        due: issue.due.clone(),
        due_state: issue.due_state,
        version: issue.version,
        depth,
        expandable,
        hidden_descendants: 0,
        progress,
    }
}

fn list_issue_from_view(issue: IssueView, today: Date) -> ListIssue {
    let due_state = crate::store::query::due_state(issue.due.as_deref(), today);
    ListIssue {
        schema: issue.schema,
        key: issue.key,
        project: issue.project,
        seq: issue.seq,
        issue_type: issue.issue_type,
        hierarchy: issue.hierarchy,
        parent: issue.parent,
        summary: issue.summary,
        status: issue.status,
        category: issue.category,
        pinned: issue.pinned,
        priority: issue.priority,
        priority_position: None,
        start: issue.start,
        due: issue.due,
        due_state,
        story_points: issue.story_points,
        labels: issue.labels,
        links: issue.links,
        sprint: issue.sprint,
        closed_sprints: issue.closed_sprints,
        created: issue.created,
        updated: issue.updated,
        resolved: issue.resolved,
        archived: issue.archived,
        version: issue.version,
    }
}

fn sprint_row_order(left: &ListIssue, right: &ListIssue, sort: SprintSort) -> std::cmp::Ordering {
    match sort {
        SprintSort::Key => left.key.cmp(&right.key),
        SprintSort::Summary => left.summary.cmp(&right.summary).then_with(|| left.key.cmp(&right.key)),
        SprintSort::Due => left.due.cmp(&right.due).then_with(|| left.key.cmp(&right.key)),
        SprintSort::Status => left.status.cmp(&right.status).then_with(|| left.key.cmp(&right.key)),
    }
}

fn progress_counts(counts: DescendantCategoryCounts) -> ProgressCounts {
    ProgressCounts {
        done: counts.done,
        in_progress: counts.indeterminate,
        not_started: counts.new,
    }
}

fn active_date<'a>(start: &'a mut String, due: &'a mut String, field: DateField) -> &'a mut String {
    match field {
        DateField::Start => start,
        DateField::Due => due,
    }
}

fn active_create(dialog: &mut CreateDialog) -> &mut String {
    match dialog.field {
        CreateField::Summary => &mut dialog.summary,
        CreateField::Parent => &mut dialog.parent,
        CreateField::Start => &mut dialog.start,
        CreateField::Due => &mut dialog.due,
        CreateField::Points => &mut dialog.points_input,
        CreateField::Type | CreateField::Priority | CreateField::Description => {
            unreachable!("choice and editor fields are not text editable")
        }
    }
}

fn wrapped_index(current: usize, len: usize, step: isize) -> usize {
    if len == 0 {
        return 0;
    }
    (current as isize + step).rem_euclid(len as isize) as usize
}

fn push_create_warning(warnings: &mut Vec<CreateWarning>, field: CreateField, message: &str) {
    if warnings.iter().all(|warning| warning.field != field) {
        warnings.push(CreateWarning {
            field,
            message: message.to_owned(),
        });
    }
}

fn validate_create_date(warnings: &mut Vec<CreateWarning>, field: CreateField, value: &str, invalid_message: &str) -> Option<Date> {
    if value.is_empty() {
        return None;
    }
    match crate::time::parse_date(value) {
        Some(date) if date.to_string() == value => Some(date),
        _ => {
            push_create_warning(warnings, field, invalid_message);
            None
        }
    }
}

fn local_completion_choices(lang: Lang, sprint: &SprintData, sprints: &[SprintData]) -> Vec<(String, SprintTarget)> {
    let labels = i18n::tui_labels(lang);
    let previous_end = sprint.end.as_deref().and_then(crate::time::parse_date);
    let today = crate::clock::today().unwrap_or_default();
    let (name, start, end) = crate::store::sprints::next_sprint_fields(previous_end, today);
    let mut options = vec![
        (
            labels
                .carry_to_new_sprint
                .replace("{name}", &name)
                .replace("{start}", &start.to_string())
                .replace("{end}", &end.to_string()),
            SprintTarget::NewSprint,
        ),
        (labels.backlog.to_owned(), SprintTarget::Backlog),
    ];
    options.extend(
        sprints
            .iter()
            .filter(|other| other.row != sprint.row && other.state == "future")
            .map(|other| (sprint_choice_label(other), SprintTarget::Sprint(other.row))),
    );
    options
}

fn after_store_write(
    store: &mut Store,
    database: &Path,
    name: Option<&str>,
    lang: Lang,
    launcher: &mut dyn SyncLauncher,
    last_sync_launch: &mut BTreeMap<String, Instant>,
) -> Option<String> {
    let mut warnings = Vec::new();
    let root = store.ledger_root().map(Path::to_owned);
    if let Some(root) = &root {
        match store.rekey_losers("tui") {
            Ok(rekeyed) => {
                crate::store::git_sync::record_rekeys(root, &rekeyed, false);
                warnings.extend(rekeyed.iter().map(crate::store::rekey::Rekeyed::line));
            }
            Err(error) => crate::store::git_sync::append_log(root, "rekey-failed", &error.to_string()),
        }
    }
    if let Err(error) = snapshot::write_configured(store) {
        warnings.push(i18n::snapshot_warning(lang, &error.to_string()));
    }
    if let Some(root) = &root {
        let writes = store.take_ledger_writes();
        match crate::store::git_sync::commit_writes(root, &writes) {
            crate::store::git_sync::CommitOutcome::Nothing => {}
            crate::store::git_sync::CommitOutcome::GitMissing => warnings.push(i18n::sync_disabled_no_git(lang).to_owned()),
            crate::store::git_sync::CommitOutcome::Committed | crate::store::git_sync::CommitOutcome::Failed(_) => {
                let (label, selector) = match name {
                    Some(name) => (name.to_owned(), vec![OsString::from("--store"), OsString::from(name)]),
                    None => (
                        database.display().to_string(),
                        vec![OsString::from("--db"), database.as_os_str().to_owned()],
                    ),
                };
                launcher.launch(root, &selector);
                last_sync_launch.insert(label, Instant::now());
            }
        }
    }
    (!warnings.is_empty()).then(|| warnings.join(" · "))
}

fn active_sprint_create<'a>(
    name: &'a mut String,
    start: &'a mut String,
    end: &'a mut String,
    goal: &'a mut String,
    field: SprintCreateField,
) -> &'a mut String {
    match field {
        SprintCreateField::Name => name,
        SprintCreateField::Start => start,
        SprintCreateField::End => end,
        SprintCreateField::Goal => goal,
    }
}

/// The row `step` rows from `current` among `len` rows, kept on the list; `isize::MIN` and
/// `isize::MAX` reach the first and the last row.
fn moved(current: usize, step: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    match step {
        isize::MIN => 0,
        isize::MAX => len - 1,
        _ => current.saturating_add_signed(step).min(len - 1),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_marked_parents_and_children_orders_the_writes_and_keeps_manual_points() {
        let temporary = tempfile::tempdir().unwrap();
        let database = temporary.path().join("tickets.db");
        std::fs::write(temporary.path().join("config.toml"), "[points]\nsum_children=true\n").unwrap();
        let mut store = Store::open(&database).unwrap();
        store.create_project("PROJ", "Project", "tui").unwrap();
        for (kind, parent, points) in [
            ("Task", None, None),
            ("Subtask", Some("PROJ-1"), Some(3.0)),
            ("Subtask", Some("PROJ-1"), Some(2.0)),
        ] {
            store
                .create_issue(
                    CreateIssueInput {
                        project: "PROJ".to_owned(),
                        issue_type: kind.to_owned(),
                        summary: kind.to_owned(),
                        parent: parent.map(str::to_owned),
                        priority: None,
                        start: None,
                        due: parent.map(|_| "2026-12-03".to_owned()),
                        points,
                        labels: Vec::new(),
                        description: String::new(),
                    },
                    "tui",
                )
                .unwrap();
        }
        drop(store);
        let mut app = App::open_with_editor(
            &database,
            None,
            GraphicsPreference::Off,
            Lang::En,
            Box::new(crate::tui::editor::NoopEditor),
        )
        .unwrap();
        app.handle_key(Key::Char('3')).unwrap();
        // Planning normally lists sprint-eligible issues. Exercise the command with a mixed target
        // list, with the child ahead of the parent in the view.
        for points in [4.0, 6.0] {
            if points == 4.0 {
                app.store
                    .edit_issue(
                        "PROJ-1",
                        EditIssueInput {
                            points: Some(Some(4.0)),
                            ..EditIssueInput::default()
                        },
                        "test",
                    )
                    .unwrap();
                app.store
                    .edit_issue(
                        "PROJ-2",
                        EditIssueInput {
                            points: Some(Some(2.0)),
                            ..EditIssueInput::default()
                        },
                        "test",
                    )
                    .unwrap();
            }
            let mut rows = app.store.list_issues("project = PROJ ORDER BY key DESC", None, false).unwrap().issues;
            rows.retain(|issue| issue.key != "PROJ-3");
            app.planning_backlog.replace(rows, HashMap::new(), crate::clock::today().unwrap(), None);
            app.planning_backlog_marks = BTreeSet::from(["PROJ-1".to_owned(), "PROJ-2".to_owned()]);
            assert_eq!(app.command_targets().first().unwrap().0, "PROJ-2");
            app.execute_command_text(&format!("points {points}")).unwrap();
            assert_eq!(app.store.issue("PROJ-1", false, false).unwrap().story_points, Some(points));
            assert_eq!(app.store.issue("PROJ-2", false, false).unwrap().story_points, Some(points));
            assert!(app.status_message().is_none(), "{:?}", app.status_message());
        }
        let operations = app.store.operations(2, false).unwrap().operations;
        assert_eq!(operations[0].summary, "edit PROJ-2");
        assert_eq!(operations[1].summary, "edit PROJ-1");
    }

    #[test]
    fn calendar_day_movement_stops_at_jiff_boundaries() {
        assert_eq!(add_calendar_days(Date::MIN, -1), Date::MIN);
        assert_eq!(add_calendar_days(Date::MAX, 1), Date::MAX);
        assert_eq!(add_calendar_days(Date::MIN, isize::MIN), Date::MIN);
        assert_eq!(add_calendar_days(Date::MAX, isize::MAX), Date::MAX);
    }
}
