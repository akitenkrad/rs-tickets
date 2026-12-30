//! User-facing English and Japanese messages.

use std::path::Path;

use clap::ValueEnum;

use crate::config::TuiKeyMap;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, ValueEnum)]
pub enum Lang {
    #[default]
    En,
    Ja,
}

pub type KeyHelpPair = (&'static str, &'static str);
pub type KeyHelpGroup = (&'static str, &'static [KeyHelpPair]);

/// Resolves the movement and action-key tokens used by TUI help and hints.
pub fn tui_key_hint(text: &str, keys: TuiKeyMap) -> String {
    // Preserve the long-standing QWERTY display order (`jk`) while showing configured
    // and Dvorak bindings in their up/down order.
    let vertical = if (keys.up, keys.down) == ('k', 'j') {
        "↑↓/jk".to_owned()
    } else {
        format!("↑↓/{}{}", keys.up, keys.down)
    };
    let horizontal = format!("←→/{}{}", keys.left, keys.right);
    let right = format!("→/{}", keys.right);
    let left = format!("←/{}", keys.left);
    let detail_back = format!("Esc/{}/q", keys.left);
    let back = format!("Esc/{}", keys.left);
    let today = if [keys.up, keys.down, keys.left, keys.right, keys.transition].contains(&'t') {
        "T"
    } else {
        "t/T"
    };
    text.replace("↑↓/jk", &vertical)
        .replace("←→/hl", &horizontal)
        .replace("→/l", &right)
        .replace("←/h", &left)
        .replace("Esc/h/q", &detail_back)
        .replace("Esc/h", &back)
        .replace("{transition}", &keys.transition.to_string())
        .replace("{today}", today)
}

pub struct IssueLabels {
    pub issue_type: &'static str,
    pub status: &'static str,
    pub priority: &'static str,
    pub start: &'static str,
    pub due: &'static str,
    pub sprint: &'static str,
    pub points: &'static str,
    pub labels: &'static str,
    pub parent: &'static str,
    pub created: &'static str,
    pub updated: &'static str,
    pub resolved: &'static str,
    pub version: &'static str,
    pub links: &'static str,
    pub notes: &'static str,
    pub description: &'static str,
    pub comments: &'static str,
    pub history: &'static str,
}

pub struct ProjectLabels {
    pub issue_types: &'static str,
    pub statuses: &'static str,
    pub transitions: &'static str,
    pub required_fields: &'static str,
    pub name: &'static str,
    pub hierarchy: &'static str,
    pub aliases: &'static str,
    pub category: &'static str,
    pub position: &'static str,
    pub pinned: &'static str,
    pub from: &'static str,
    pub to: &'static str,
    pub transition_name: &'static str,
    pub issue_type: &'static str,
    pub field: &'static str,
    pub projects: &'static str,
    pub key: &'static str,
    pub next_sequence: &'static str,
}

pub struct QueryLabels {
    pub key: &'static str,
    pub issue_type: &'static str,
    pub status: &'static str,
    pub priority: &'static str,
    pub due: &'static str,
    pub summary: &'static str,
    pub progress: &'static str,
    pub no_epic: &'static str,
    pub category: &'static str,
    pub count: &'static str,
    pub pinned_open: &'static str,
    pub due_open: &'static str,
}

pub struct ImportFormatsLabels {
    pub list_heading: &'static str,
    pub format_heading: &'static str,
    pub name: &'static str,
    pub extensions: &'static str,
    pub defaults: &'static str,
    pub yes: &'static str,
    pub no: &'static str,
    pub defaults_yes: &'static str,
    pub defaults_no: &'static str,
    pub defaults_no_detail: &'static str,
    pub details_hint: &'static str,
    pub fields: &'static str,
    pub field_name: &'static str,
    pub field_type: &'static str,
    pub required: &'static str,
    pub description: &'static str,
    pub default_keys: &'static str,
    pub no_defaults: &'static str,
    pub precedence: &'static str,
    pub precedence_value: &'static str,
    pub notes: &'static str,
    pub example: &'static str,
}

pub struct TuiLabels {
    pub title: &'static str,
    pub query: &'static str,
    pub view: &'static str,
    pub views: &'static str,
    pub view_name: &'static str,
    pub views_hint: &'static str,
    pub view_name_hint: &'static str,
    pub view_overwrite: &'static str,
    pub view_overwrite_hint: &'static str,
    pub view_rename: &'static str,
    pub view_delete: &'static str,
    pub view_delete_hint: &'static str,
    pub no_views: &'static str,
    pub issues: &'static str,
    pub tab_issues: &'static str,
    pub tab_sprint: &'static str,
    pub tab_planning: &'static str,
    pub tab_wbs: &'static str,
    pub tab_calendar: &'static str,
    pub tab_settings: &'static str,
    pub tab_switch: &'static str,
    pub list_help: &'static [KeyHelpGroup],
    pub detail_help: &'static [KeyHelpGroup],
    pub list_compact: &'static [KeyHelpPair],
    pub detail_compact: &'static [KeyHelpPair],
    pub sprint_compact: &'static [KeyHelpPair],
    pub planning_compact: &'static [KeyHelpPair],
    pub wbs_compact: &'static [KeyHelpPair],
    pub calendar_compact: &'static [KeyHelpPair],
    pub settings_compact: &'static [KeyHelpPair],
    pub compact_shared: &'static [KeyHelpPair],
    pub key_help: &'static str,
    pub keys_heading: &'static str,
    pub commands_heading: &'static str,
    /// The heading of the keys every screen shares (screen, refresh, help, command, quit).
    pub shared_heading: &'static str,
    /// The shared keys of the footer. `q` quits, except on the details (`detail_back`).
    pub shared_help: &'static [KeyHelpPair],
    pub detail_back: KeyHelpPair,
    /// The shared keys with shorter words, for the footer when the full ones do not fit.
    pub shared_help_short: &'static [KeyHelpPair],
    /// The heading and keys of the movement every screen shares, shown by the help.
    pub movement_heading: &'static str,
    pub movement_help: &'static [KeyHelpPair],
    pub detail_movement_help: &'static [KeyHelpPair],
    /// The screen switching keys the help shows before the shared keys.
    pub screen_switch_help: &'static [KeyHelpPair],
    pub status: &'static str,
    pub completion_confirm: &'static str,
    pub completion_confirm_hint: &'static str,
    pub dates: &'static str,
    pub properties: &'static str,
    pub choose_parent: &'static str,
    pub create: &'static str,
    pub search: &'static str,
    pub filter: &'static str,
    pub sort: &'static str,
    pub filter_type: &'static str,
    pub filter_status: &'static str,
    pub filter_priority: &'static str,
    pub filter_labels: &'static str,
    pub filter_due: &'static str,
    pub filter_text: &'static str,
    pub due_all: &'static str,
    pub due_overdue: &'static str,
    pub due_week: &'static str,
    pub due_none: &'static str,
    pub sort_default: &'static str,
    pub filter_hint: &'static str,
    pub filter_label_hint: &'static str,
    pub sort_hint: &'static str,
    pub sort_start: &'static str,
    pub sort_updated: &'static str,
    pub sort_created: &'static str,
    pub sprint_search: &'static str,
    pub sprint_search_input: &'static str,
    pub summary: &'static str,
    pub parent: &'static str,
    pub no_items: &'static str,
    pub changed_elsewhere: &'static str,
    pub refreshed: &'static str,
    pub start_after_due: &'static str,
    pub invalid_date: &'static str,
    pub summary_empty: &'static str,
    pub points_invalid: &'static str,
    pub editor_failed: &'static str,
    pub dates_hint: &'static str,
    pub properties_hint: &'static str,
    pub property_input_hint: &'static str,
    pub property_choice_hint: &'static str,
    pub parent_choice_hint: &'static str,
    pub parent_filter: &'static str,
    pub no_parent: &'static str,
    pub current_parent: &'static str,
    pub parent_incomplete_only: &'static str,
    pub parent_including_done: &'static str,
    pub epic_parent_reason: &'static str,
    pub none: &'static str,
    pub search_hint: &'static str,
    pub sprint_search_hint: &'static str,
    pub create_hint: &'static str,
    pub create_type_hint: &'static str,
    pub create_priority_hint: &'static str,
    pub create_parent_hint: &'static str,
    pub create_description_hint: &'static str,
    pub create_confirm: &'static str,
    pub create_confirm_hint: &'static str,
    pub create_ledger: &'static str,
    pub create_project: &'static str,
    pub create_summary_blank: &'static str,
    pub create_type_invalid: &'static str,
    pub create_priority_invalid: &'static str,
    pub create_parent_missing: &'static str,
    pub create_parent_invalid: &'static str,
    pub create_start_invalid: &'static str,
    pub create_due_invalid: &'static str,
    pub create_start_after_due: &'static str,
    pub create_start_required: &'static str,
    pub create_due_required: &'static str,
    pub sprint: &'static str,
    pub wbs: &'static str,
    pub goal: &'static str,
    pub period: &'static str,
    pub remaining: &'static str,
    pub done_total: &'static str,
    pub backlog: &'static str,
    pub move_to_backlog: &'static str,
    pub carry_to_new_sprint: &'static str,
    pub current_sprint: &'static str,
    pub no_available_sprints: &'static str,
    pub subtask_sprint_reason: &'static str,
    pub epic_sprint_reason: &'static str,
    pub no_navigable_sprints: &'static str,
    pub no_matches: &'static str,
    pub viewed_from_search: &'static str,
    pub sprint_help: &'static [KeyHelpGroup],
    pub planning_help: &'static [KeyHelpGroup],
    pub planning_backlog_title: &'static str,
    pub planning_sprint_title: &'static str,
    pub planning_group_parent: &'static str,
    pub planning_group_flat: &'static str,
    pub planning_sort_due: &'static str,
    pub planning_sort_priority: &'static str,
    pub planning_sort_points: &'static str,
    pub planning_sort_key: &'static str,
    pub planning_marked: &'static str,
    pub planning_no_parent: &'static str,
    pub planning_overdue: &'static str,
    pub planning_ignored: &'static str,
    pub planning_key_column: &'static str,
    pub planning_type_column: &'static str,
    pub planning_priority_column: &'static str,
    pub planning_points_column: &'static str,
    pub planning_due_column: &'static str,
    pub planning_summary_column: &'static str,
    pub planning_no_issues: &'static str,
    pub planning_no_backlog_issues: &'static str,
    pub planning_no_sprint: &'static str,
    pub planning_load: &'static str,
    pub planning_unestimated: &'static str,
    pub notes_indexing: &'static str,
    pub wbs_help: &'static [KeyHelpGroup],
    pub wbs_sprint_help: &'static [KeyHelpGroup],
    pub calendar_help: &'static [KeyHelpGroup],
    pub calendar_month: &'static str,
    pub calendar_week: &'static str,
    pub calendar_incomplete_all: &'static str,
    pub calendar_undated: &'static str,
    pub calendar_views_hint: &'static str,
    pub calendar_issue_choice: &'static str,
    pub calendar_issue_choice_hint: &'static str,
    pub calendar_weekdays: [&'static str; 7],
    pub settings_help: &'static [KeyHelpGroup],
    pub sprint_create: &'static str,
    pub sprint_edit: &'static str,
    pub edit_hint: &'static str,
    pub closed_sprint_edit: &'static str,
    pub sprint_delete: &'static str,
    pub sprint_delete_hint: &'static str,
    pub closed_sprint_delete: &'static str,
    pub carry_over: &'static str,
    pub move_issue: &'static str,
    pub sprint_name: &'static str,
    pub burndown: &'static str,
    pub operation_failed: &'static str,
    pub settings: &'static str,
    pub key_guide: &'static str,
    pub footer_full: &'static str,
    pub footer_compact: &'static str,
    pub footer_hidden: &'static str,
    pub footer_setting_hint: &'static str,
    pub editor: &'static str,
    pub config_path: &'static str,
    pub source_config: &'static str,
    pub source_visual: &'static str,
    pub source_editor: &'static str,
    pub source_default: &'static str,
    pub editor_setting_hint: &'static str,
    pub editor_not_found: &'static str,
    pub settings_saved: &'static str,
    pub col_key: &'static str,
    pub col_type: &'static str,
    pub col_status: &'static str,
    pub col_priority: &'static str,
    pub col_due: &'static str,
    pub col_summary: &'static str,
    pub col_progress: &'static str,
}

pub fn tui_labels(lang: Lang) -> TuiLabels {
    match lang {
        Lang::En => TuiLabels {
            title: "Issues",
            query: "Query",
            view: "View",
            views: "Saved views",
            view_name: "View name",
            views_hint: "↑↓/jk: select · Enter: apply · r: rename · d: delete · Esc: close",
            view_name_hint: "Enter: save · Esc: cancel",
            view_overwrite: "Overwrite view",
            view_overwrite_hint: "y: overwrite · n/Esc: cancel",
            view_rename: "Rename view",
            view_delete: "Delete view",
            view_delete_hint: "y: delete · n/Esc: cancel",
            no_views: "No saved views",
            issues: "issues",
            tab_issues: "Issues",
            tab_sprint: "Sprint",
            tab_planning: "Planning",
            tab_wbs: "WBS",
            tab_calendar: "Calendar",
            tab_settings: "Settings",
            tab_switch: "Tab switch",
            list_help: &[
                ("Move", &[("↑↓/jk", "move"), ("Space", "fold"), ("→/l", "open"), ("←/h", "fold")]),
                ("Issue", &[("Enter", "details"), ("O", "notes"), ("{transition}", "status")]),
                (
                    "View",
                    &[
                        ("/", "search"),
                        ("f", "filter"),
                        ("o", "sort"),
                        ("x", "completed"),
                        ("z/Z", "fold/open all"),
                        ("b", "Backlog"),
                        ("v", "views"),
                    ],
                ),
            ],
            detail_help: &[
                ("Move", &[("↑↓/jk", "scroll"), ("Esc/h", "back")]),
                ("Issue", &[("O", "notes"), ("{transition}", "status")]),
            ],
            list_compact: &[
                ("Enter", "details"),
                ("/", "search"),
                ("f", "filter"),
                ("v", "views"),
                ("{transition}", "status"),
            ],
            detail_compact: &[("Esc", "back"), ("O", "notes"), ("{transition}", "status")],
            sprint_compact: &[("Enter", "details"), ("x", "completed"), ("[]", "sprint"), ("{transition}", "status")],
            planning_compact: &[
                ("Space", "mark/fold"),
                ("m", "move"),
                ("/", "filter"),
                ("[]", "sprint"),
                ("Enter", "details/fold"),
                ("p", "group"),
                ("V", "velocity"),
                ("z/Z", "fold/open all"),
                ("{transition}", "status"),
            ],
            wbs_compact: &[
                ("Enter", "details"),
                ("[]", "7 days"),
                ("+/-", "zoom"),
                ("{today}", "today"),
                ("{transition}", "status"),
            ],
            calendar_compact: &[
                ("Enter", "details"),
                ("m", "month⇄week"),
                ("[]", "prev/next"),
                ("v", "saved view"),
                ("{transition}", "status"),
            ],
            settings_compact: &[("Enter/e", "change")],
            compact_shared: &[("Tab", "screen"), ("?", "help"), (":", "command")],
            key_help: "Help",
            keys_heading: "Keys",
            commands_heading: "Commands",
            shared_heading: "General",
            shared_help: &[("Tab", "next screen"), ("r", "refresh"), ("?", "help"), (":", "command"), ("q", "quit")],
            detail_back: ("q", "back"),
            shared_help_short: &[("Tab", "screen"), ("r", "reload"), ("?", "help"), (":", "command"), ("q", "quit")],
            movement_heading: "Movement",
            movement_help: &[
                ("↑↓/jk", "one row"),
                ("g/G", "first/last row"),
                ("Ctrl+d/u", "half page down/up"),
                ("Enter", "details"),
                ("Esc", "back, or clear the search"),
            ],
            detail_movement_help: &[
                ("↑↓/jk", "one line"),
                ("g/G", "top/end"),
                ("Ctrl+d/u", "half page down/up"),
                ("Esc/h/q", "back"),
            ],
            screen_switch_help: &[
                ("Tab/Shift+Tab", "next/previous screen"),
                ("1-6", "Issues, Sprint, Planning, WBS, Calendar, Settings"),
            ],
            status: "Select status",
            completion_confirm: "Confirm completion",
            completion_confirm_hint: "y: complete all · n/Esc: cancel",
            dates: "Edit dates",
            properties: "Properties",
            choose_parent: "Choose parent",
            create: "Create issue",
            search: "Search (JQL or summary text)",
            filter: "Filter",
            sort: "Sort",
            filter_type: "Type",
            filter_status: "Status",
            filter_priority: "Priority",
            filter_labels: "Labels",
            filter_due: "Due",
            filter_text: "Text",
            due_all: "All",
            due_overdue: "Overdue",
            due_week: "Within 7 days",
            due_none: "No due date",
            sort_default: "Reset to default",
            filter_hint: "Tab/←→: field · ↑↓: choice · Space: toggle · c: clear · Enter: apply · Esc: cancel",
            filter_label_hint: "Type: narrow labels · ↓: choices · Space: toggle",
            sort_hint: "↑↓: select · Tab/r: direction · Enter: apply · Esc: cancel",
            sort_start: "Start",
            sort_updated: "Updated",
            sort_created: "Created",
            sprint_search: "Sprint search",
            sprint_search_input: "Search",
            summary: "Summary",
            parent: "Parent",
            no_items: "No issues",
            changed_elsewhere: "Issue changed elsewhere; reloaded",
            refreshed: "Reloaded",
            start_after_due: "start date must not be after due date",
            invalid_date: "date must be YYYY-MM-DD",
            summary_empty: "Summary must not be empty",
            points_invalid: "Points must be a non-negative number",
            editor_failed: "Editor failed",
            dates_hint: "Tab: field · Enter: save · Esc: cancel",
            properties_hint: "↑↓/jk: select · Enter: change · Esc: close",
            property_input_hint: "Enter: save · Esc: close",
            property_choice_hint: "↑↓/jk: select · Enter: save · Esc: close",
            parent_choice_hint: "Type: filter · ↑↓: select · Tab: completed · Enter: save · Esc: back",
            parent_filter: "Filter",
            no_parent: "No parent",
            current_parent: "(current)",
            parent_incomplete_only: "Incomplete only",
            parent_including_done: "Including completed",
            epic_parent_reason: "Epics cannot have a parent",
            none: "None",
            search_hint: "Enter: apply · Esc: cancel",
            sprint_search_hint: "↑↓: select · Enter: open · Esc: cancel",
            create_hint: "Tab: field · Shift+Tab: previous · Enter: create · Esc: cancel",
            create_type_hint: "←/→: type · Space: next · Tab: field · Shift+Tab: previous · Enter: create · Esc: cancel",
            create_priority_hint: "←/→: priority · Space: next · Tab: field · Shift+Tab: previous · Enter: create · Esc: cancel",
            create_parent_hint: "↑/↓: choose · Enter: pick · Tab: field · Shift+Tab: previous · Esc: cancel",
            create_description_hint: "e/Space: edit · Tab: field · Shift+Tab: previous · Enter: create · Esc: cancel",
            create_confirm: "Confirm issue creation",
            create_confirm_hint: "y/Enter: create · n/Esc: back",
            create_ledger: "Ledger",
            create_project: "Project",
            create_summary_blank: "Summary must not be blank",
            create_type_invalid: "Type does not exist",
            create_priority_invalid: "Priority does not exist",
            create_parent_missing: "Parent does not exist",
            create_parent_invalid: "Parent is not valid for the selected type",
            create_start_invalid: "Start must be YYYY-MM-DD",
            create_due_invalid: "Due must be YYYY-MM-DD",
            create_start_after_due: "Start must not be after Due",
            create_start_required: "Start is required",
            create_due_required: "Due is required",
            sprint: "Sprint",
            wbs: "WBS",
            goal: "Goal",
            period: "Period",
            remaining: "Remaining",
            done_total: "Done/Total",
            backlog: "Backlog",
            move_to_backlog: "Move to backlog",
            carry_to_new_sprint: "New sprint {name} ({start} – {end})",
            current_sprint: "(current)",
            no_available_sprints: "No available sprints. Press N on the Sprint screen to create one",
            subtask_sprint_reason: "Add the parent task to a sprint",
            epic_sprint_reason: "Epics cannot be added to sprints",
            no_navigable_sprints: "No active or future sprints. Press `/` to search closed sprints",
            no_matches: "No matches",
            viewed_from_search: "Viewed from search",
            sprint_help: &[
                ("Move", &[("↑↓/jk", "row"), ("[]", "sprint")]),
                ("Issue", &[("Enter", "details"), ("O", "notes"), ("{transition}", "status")]),
                ("View", &[("/", "search"), ("o", "sort"), ("x", "completed"), ("A", "all ledgers")]),
            ],
            planning_help: &[
                ("Move", &[("↑↓/jk", "row"), ("←→/hl", "table"), ("[]", "sprint")]),
                ("Issue", &[("Enter", "details/fold"), ("O", "notes"), ("{transition}", "status")]),
                (
                    "Plan",
                    &[
                        ("Space", "mark/fold"),
                        ("m", "move"),
                        ("p", "group"),
                        ("z/Z", "fold/open all"),
                        ("o", "sort"),
                        ("/", "filter"),
                        ("Esc", "cancel/clear filter"),
                        ("V", "velocity"),
                        ("A", "all ledgers"),
                    ],
                ),
            ],
            planning_backlog_title: "Backlog",
            planning_sprint_title: "Sprint",
            planning_group_parent: "group: parent",
            planning_group_flat: "group: flat",
            planning_sort_due: "sort: due",
            planning_sort_priority: "sort: priority",
            planning_sort_points: "sort: points",
            planning_sort_key: "sort: key",
            planning_marked: "marked",
            planning_no_parent: "(no parent)",
            planning_overdue: "overdue",
            planning_ignored: "ignored",
            planning_key_column: "Key",
            planning_type_column: "Type",
            planning_priority_column: "Priority",
            planning_points_column: "Points",
            planning_due_column: "Due",
            planning_summary_column: "Summary",
            planning_no_issues: "No issues. Press m in Backlog to add",
            planning_no_backlog_issues: "No issues",
            planning_no_sprint: "No sprint selected. Use :sprint new to create one",
            planning_load: "Load",
            planning_unestimated: "Unestimated",
            notes_indexing: "Building note index…",
            wbs_help: &[
                (
                    "Move",
                    &[("↑↓/jk", "row"), ("←→/hl", "fold/open"), ("Space", "fold"), ("z/Z", "fold/open all")],
                ),
                ("Issue", &[("Enter", "details"), ("{transition}", "status")]),
                (
                    "View",
                    &[("[]", "7 days"), ("+/-", "zoom"), ("a", "all"), ("{today}", "today"), ("v", "source")],
                ),
            ],
            wbs_sprint_help: &[
                (
                    "Move",
                    &[("↑↓/jk", "row"), ("←→/hl", "fold/open"), ("Space", "fold"), ("z/Z", "fold/open all")],
                ),
                ("Issue", &[("Enter", "details"), ("{transition}", "status")]),
                (
                    "View",
                    &[
                        ("[]", "7 days"),
                        ("+/-", "zoom"),
                        ("a", "all"),
                        ("{today}", "today"),
                        ("v", "source"),
                        ("x", "completed"),
                    ],
                ),
            ],
            calendar_help: &[
                ("Move", &[("←→/hl", "day"), ("↑↓/jk", "week/row"), ("g/G", "first/last")]),
                ("Issue", &[("Enter", "details"), ("{transition}", "status")]),
                (
                    "View",
                    &[
                        ("[]", "prev/next"),
                        ("{today}", "today"),
                        ("m", "month⇄week"),
                        ("v", "saved view"),
                        ("Esc", "clear view"),
                    ],
                ),
            ],
            calendar_month: "Month",
            calendar_week: "Week",
            calendar_incomplete_all: "All incomplete",
            calendar_undated: "undated",
            calendar_views_hint: "↑↓/jk: select · g/G: first/last · Enter: apply · Esc: close",
            calendar_issue_choice: "Issues on this date",
            calendar_issue_choice_hint: "↑↓/jk: select · g/G: first/last · Enter: details · Esc: close",
            calendar_weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
            settings_help: &[("Move", &[("↑↓/jk", "move")]), ("Settings", &[("Enter/e", "change")])],
            sprint_create: "Create sprint",
            sprint_edit: "Edit sprint",
            edit_hint: "Tab: field · Shift+Tab: previous · Enter: save · Esc: cancel",
            closed_sprint_edit: "Closed sprints cannot be edited",
            sprint_delete: "Delete sprint",
            sprint_delete_hint: "y: delete · n/Esc: cancel",
            closed_sprint_delete: "Closed sprints cannot be deleted",
            carry_over: "Carry over",
            move_issue: "Move issue",
            sprint_name: "Name",
            burndown: "Burndown",
            operation_failed: "Operation failed",
            settings: "Settings",
            key_guide: "Key guide",
            footer_full: "Full",
            footer_compact: "1 line",
            footer_hidden: "Hidden",
            footer_setting_hint: "↑↓/jk: select · Enter: save · Esc: cancel",
            editor: "Editor",
            config_path: "Config file",
            source_config: "(configuration file)",
            source_visual: "($VISUAL)",
            source_editor: "($EDITOR)",
            source_default: "(default)",
            editor_setting_hint: "Enter: save · Esc: cancel",
            editor_not_found: "Editor command not found",
            settings_saved: "Settings saved",
            col_key: "Key",
            col_type: "Type",
            col_status: "Status",
            col_priority: "Priority",
            col_due: "Due",
            col_summary: "Summary",
            col_progress: "Progress",
        },
        Lang::Ja => TuiLabels {
            title: "課題",
            query: "検索条件",
            view: "ビュー",
            views: "保存済みビュー",
            view_name: "ビュー名",
            views_hint: "↑↓/jk: 選択 · Enter: 適用 · r: 名前変更 · d: 削除 · Esc: 閉じる",
            view_name_hint: "Enter: 保存 · Esc: 中止",
            view_overwrite: "ビューの上書き",
            view_overwrite_hint: "y: 上書き · n/Esc: 中止",
            view_rename: "ビュー名の変更",
            view_delete: "ビューの削除",
            view_delete_hint: "y: 削除 · n/Esc: 中止",
            no_views: "保存済みビューはありません",
            issues: "件",
            tab_issues: "課題",
            tab_sprint: "スプリント",
            tab_planning: "計画",
            tab_wbs: "WBS",
            tab_calendar: "カレンダー",
            tab_settings: "設定",
            tab_switch: "Tab 切替",
            list_help: &[
                ("移動", &[("↑↓/jk", "移動"), ("Space", "折畳"), ("→/l", "開く"), ("←/h", "畳む")]),
                ("課題", &[("Enter", "詳細"), ("O", "ノート"), ("{transition}", "ステータス")]),
                (
                    "表示",
                    &[
                        ("/", "検索"),
                        ("f", "フィルタ"),
                        ("o", "並び"),
                        ("x", "完了済み"),
                        ("z/Z", "全部畳む/開く"),
                        ("b", "バックログ"),
                        ("v", "ビュー"),
                    ],
                ),
            ],
            detail_help: &[
                ("移動", &[("↑↓/jk", "スクロール"), ("Esc/h", "戻る")]),
                ("課題", &[("O", "ノート"), ("{transition}", "ステータス")]),
            ],
            list_compact: &[
                ("Enter", "詳細"),
                ("/", "検索"),
                ("f", "フィルタ"),
                ("v", "ビュー"),
                ("{transition}", "ステータス"),
            ],
            detail_compact: &[("Esc", "戻る"), ("O", "ノート"), ("{transition}", "ステータス")],
            sprint_compact: &[("Enter", "詳細"), ("x", "完了済み"), ("[]", "スプリント"), ("{transition}", "ステータス")],
            planning_compact: &[
                ("Space", "印/開閉"),
                ("m", "入れる/戻す"),
                ("/", "絞込"),
                ("[]", "スプリント"),
                ("Enter", "詳細/開閉"),
                ("p", "グループ"),
                ("V", "velocity"),
                ("z/Z", "すべて畳む/開く"),
                ("{transition}", "ステータス"),
            ],
            wbs_compact: &[
                ("Enter", "詳細"),
                ("[]", "7日移動"),
                ("+/-", "拡大縮小"),
                ("{today}", "今日"),
                ("{transition}", "ステータス"),
            ],
            calendar_compact: &[
                ("Enter", "詳細"),
                ("m", "月⇄週"),
                ("[]", "前/次"),
                ("v", "保存ビュー"),
                ("{transition}", "ステータス"),
            ],
            settings_compact: &[("Enter/e", "変更")],
            compact_shared: &[("Tab", "画面"), ("?", "ヘルプ"), (":", "コマンド")],
            key_help: "ヘルプ",
            keys_heading: "キー",
            commands_heading: "コマンド",
            shared_heading: "共通",
            shared_help: &[("Tab", "次の画面"), ("r", "再読込"), ("?", "ヘルプ"), (":", "コマンド"), ("q", "終了")],
            detail_back: ("q", "戻る"),
            shared_help_short: &[("Tab", "画面"), ("r", "更新"), ("?", "ヘルプ"), (":", "コマンド"), ("q", "終了")],
            movement_heading: "移動（全画面）",
            movement_help: &[
                ("↑↓/jk", "1 行"),
                ("g/G", "先頭/末尾の行"),
                ("Ctrl+d/u", "半ページ下/上"),
                ("Enter", "詳細"),
                ("Esc", "戻る・検索を消す"),
            ],
            detail_movement_help: &[
                ("↑↓/jk", "1 行"),
                ("g/G", "先頭/末尾"),
                ("Ctrl+d/u", "半ページ下/上"),
                ("Esc/h/q", "戻る"),
            ],
            screen_switch_help: &[("Tab/Shift+Tab", "次/前の画面"), ("1-6", "課題・スプリント・計画・WBS・カレンダー・設定")],
            status: "ステータスの選択",
            completion_confirm: "完了の確認",
            completion_confirm_hint: "y: すべて完了にする · n/Esc: やめる",
            dates: "日付の編集",
            properties: "プロパティ",
            choose_parent: "親の選択",
            create: "課題の作成",
            search: "検索（JQL または件名）",
            filter: "フィルタ",
            sort: "並び",
            filter_type: "種類",
            filter_status: "ステータス",
            filter_priority: "優先度",
            filter_labels: "ラベル",
            filter_due: "期限",
            filter_text: "文字列",
            due_all: "すべて",
            due_overdue: "期限切れ",
            due_week: "7 日以内",
            due_none: "期限なし",
            sort_default: "既定に戻す",
            filter_hint: "Tab/←→: 項目 · ↑↓: 候補 · Space: 切替 · c: 全消去 · Enter: 適用 · Esc: 中止",
            filter_label_hint: "文字: ラベルを絞る · ↓: 候補 · Space: 切替",
            sort_hint: "↑↓: 選択 · Tab/r: 向き · Enter: 適用 · Esc: 中止",
            sort_start: "開始日",
            sort_updated: "更新日",
            sort_created: "作成日",
            sprint_search: "スプリント検索",
            sprint_search_input: "検索",
            summary: "件名",
            parent: "親",
            no_items: "課題はありません",
            changed_elsewhere: "他で変更されました．取り直しました",
            refreshed: "取り直しました",
            start_after_due: "開始日は期限より後にできません",
            invalid_date: "日付は YYYY-MM-DD で入力してください",
            summary_empty: "件名は空にできません",
            points_invalid: "ポイントは 0 以上の数値で入力してください",
            editor_failed: "エディタを起動できませんでした",
            dates_hint: "Tab: 項目切替 · Enter: 保存 · Esc: 中止",
            properties_hint: "↑↓/jk: 選択 · Enter: 変更 · Esc: 閉じる",
            property_input_hint: "Enter: 保存 · Esc: 閉じる",
            property_choice_hint: "↑↓/jk: 選択 · Enter: 保存 · Esc: 閉じる",
            parent_choice_hint: "文字: 絞り込み · ↑↓: 選択 · Tab: 完了済み · Enter: 保存 · Esc: 戻る",
            parent_filter: "絞り込み",
            no_parent: "親なし",
            current_parent: "（現在）",
            parent_incomplete_only: "未完了のみ",
            parent_including_done: "完了済みを含む",
            epic_parent_reason: "エピックには親を付けられません",
            none: "なし",
            search_hint: "Enter: 適用 · Esc: 中止",
            sprint_search_hint: "↑↓: 選択 · Enter: 開く · Esc: 中止",
            create_hint: "Tab: 項目切替 · Shift+Tab: 前へ · Enter: 作成 · Esc: 中止",
            create_type_hint: "←/→: 種類 · Space: 次へ · Tab: 項目切替 · Shift+Tab: 前へ · Enter: 作成 · Esc: 中止",
            create_priority_hint: "←/→: 優先度 · Space: 次へ · Tab: 項目切替 · Shift+Tab: 前へ · Enter: 作成 · Esc: 中止",
            create_parent_hint: "↑/↓: 選択 · Enter: 決定 · Tab: 項目切替 · Shift+Tab: 前へ · Esc: 中止",
            create_description_hint: "e/Space: 編集 · Tab: 項目切替 · Shift+Tab: 前へ · Enter: 作成 · Esc: 中止",
            create_confirm: "課題作成の確認",
            create_confirm_hint: "y/Enter: 作成 · n/Esc: 戻る",
            create_ledger: "台帳",
            create_project: "プロジェクト",
            create_summary_blank: "件名を入力してください",
            create_type_invalid: "種類が存在しません",
            create_priority_invalid: "優先度が存在しません",
            create_parent_missing: "親が存在しません",
            create_parent_invalid: "選択した種類では指定した親を使えません",
            create_start_invalid: "開始日は YYYY-MM-DD で入力してください",
            create_due_invalid: "期限は YYYY-MM-DD で入力してください",
            create_start_after_due: "開始日は期限より後にできません",
            create_start_required: "開始日は必須です",
            create_due_required: "期限は必須です",
            sprint: "スプリント",
            wbs: "WBS",
            goal: "ゴール",
            period: "期間",
            remaining: "残り",
            done_total: "完了/全体",
            backlog: "バックログ",
            move_to_backlog: "バックログに戻す",
            carry_to_new_sprint: "新しいスプリント {name}（{start} 〜 {end}）を作って移す",
            current_sprint: "（現在）",
            no_available_sprints: "入れられるスプリントがありません．スプリント画面の N で作れます",
            subtask_sprint_reason: "サブタスクは親のタスクを入れてください",
            epic_sprint_reason: "エピックはスプリントに入れられません",
            no_navigable_sprints: "進行中・予定のスプリントはありません．`/` で終了したスプリントを検索できます",
            no_matches: "該当なし",
            viewed_from_search: "検索から表示中",
            sprint_help: &[
                ("移動", &[("↑↓/jk", "行"), ("[]", "スプリント")]),
                ("課題", &[("Enter", "詳細"), ("O", "ノート"), ("{transition}", "ステータス")]),
                ("表示", &[("/", "検索"), ("o", "並べ替え"), ("x", "完了済み"), ("A", "全台帳")]),
            ],
            planning_help: &[
                ("移動", &[("↑↓/jk", "行"), ("←→/hl", "表"), ("[]", "スプリント")]),
                ("課題", &[("Enter", "詳細/開閉"), ("O", "ノート"), ("{transition}", "ステータス")]),
                (
                    "計画",
                    &[
                        ("Space", "印/開閉"),
                        ("m", "入れる/戻す"),
                        ("p", "グループ"),
                        ("z/Z", "すべて畳む/開く"),
                        ("o", "並び"),
                        ("/", "絞込"),
                        ("Esc", "絞込の取消/解除"),
                        ("V", "velocity"),
                        ("A", "全台帳"),
                    ],
                ),
            ],
            planning_backlog_title: "Backlog",
            planning_sprint_title: "スプリント",
            planning_group_parent: "グループ: 親",
            planning_group_flat: "グループ: なし",
            planning_sort_due: "並び順: 期限",
            planning_sort_priority: "並び順: 優先度",
            planning_sort_points: "並び順: ポイント",
            planning_sort_key: "並び順: キー",
            planning_marked: "印",
            planning_no_parent: "（親なし）",
            planning_overdue: "期限切れ",
            planning_ignored: "無視した条件",
            planning_key_column: "キー",
            planning_type_column: "種類",
            planning_priority_column: "優先度",
            planning_points_column: "ポイント",
            planning_due_column: "期限",
            planning_summary_column: "件名",
            planning_no_issues: "課題がありません．Backlog で m を押して追加",
            planning_no_backlog_issues: "課題がありません",
            planning_no_sprint: "スプリントが選択されていません．:sprint new で作成できます",
            planning_load: "負荷",
            planning_unestimated: "未見積",
            notes_indexing: "ノートの索引を作成中…",
            wbs_help: &[
                (
                    "移動",
                    &[("↑↓/jk", "行"), ("←→/hl", "畳む/開く"), ("Space", "折畳"), ("z/Z", "全部畳む/開く")],
                ),
                ("課題", &[("Enter", "詳細"), ("{transition}", "ステータス")]),
                (
                    "表示",
                    &[
                        ("[]", "7日移動"),
                        ("+/-", "拡大縮小"),
                        ("a", "全期間"),
                        ("{today}", "今日"),
                        ("v", "対象"),
                    ],
                ),
            ],
            wbs_sprint_help: &[
                (
                    "移動",
                    &[("↑↓/jk", "行"), ("←→/hl", "畳む/開く"), ("Space", "折畳"), ("z/Z", "全部畳む/開く")],
                ),
                ("課題", &[("Enter", "詳細"), ("{transition}", "ステータス")]),
                (
                    "表示",
                    &[
                        ("[]", "7日移動"),
                        ("+/-", "拡大縮小"),
                        ("a", "全期間"),
                        ("{today}", "今日"),
                        ("v", "対象"),
                        ("x", "完了済み"),
                    ],
                ),
            ],
            calendar_help: &[
                ("移動", &[("←→/hl", "日"), ("↑↓/jk", "週/行"), ("g/G", "先頭/末尾")]),
                ("課題", &[("Enter", "詳細"), ("{transition}", "ステータス")]),
                (
                    "表示",
                    &[
                        ("[]", "前/次"),
                        ("{today}", "今日"),
                        ("m", "月⇄週"),
                        ("v", "保存ビュー"),
                        ("Esc", "ビュー解除"),
                    ],
                ),
            ],
            calendar_month: "月",
            calendar_week: "週",
            calendar_incomplete_all: "未完了すべて",
            calendar_undated: "日付なし",
            calendar_views_hint: "↑↓/jk: 選択 · g/G: 先頭/末尾 · Enter: 適用 · Esc: 閉じる",
            calendar_issue_choice: "この日の課題",
            calendar_issue_choice_hint: "↑↓/jk: 選択 · g/G: 先頭/末尾 · Enter: 詳細 · Esc: 閉じる",
            calendar_weekdays: ["月", "火", "水", "木", "金", "土", "日"],
            settings_help: &[("移動", &[("↑↓/jk", "移動")]), ("設定", &[("Enter/e", "変更")])],
            sprint_create: "スプリントの作成",
            sprint_edit: "スプリントの編集",
            edit_hint: "Tab: 項目切替 · Shift+Tab: 前へ · Enter: 保存 · Esc: 中止",
            closed_sprint_edit: "終了したスプリントは編集できません",
            sprint_delete: "スプリントの削除",
            sprint_delete_hint: "y: 削除 · n/Esc: やめる",
            closed_sprint_delete: "終了したスプリントは削除できません",
            carry_over: "持ち越し先",
            move_issue: "課題の出し入れ",
            sprint_name: "名前",
            burndown: "バーンダウン",
            operation_failed: "操作できませんでした",
            settings: "設定",
            key_guide: "キー案内",
            footer_full: "すべて",
            footer_compact: "1 行",
            footer_hidden: "隠す",
            footer_setting_hint: "↑↓/jk: 選択 · Enter: 保存 · Esc: 中止",
            editor: "エディタ",
            config_path: "設定ファイル",
            source_config: "（設定ファイル）",
            source_visual: "（$VISUAL）",
            source_editor: "（$EDITOR）",
            source_default: "（既定）",
            editor_setting_hint: "Enter: 保存 · Esc: 中止",
            editor_not_found: "エディタのコマンドが見つかりません",
            settings_saved: "設定を保存しました",
            col_key: "キー",
            col_type: "種別",
            col_status: "ステータス",
            col_priority: "優先度",
            col_due: "期限",
            col_summary: "件名",
            col_progress: "進捗",
        },
    }
}

pub fn tui_settings_help_notes(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::En => &[
            "Create values resolve per item: This ledger → Shared → Default.",
            "Enter on Save create settings to switches the file they are written to.",
            "Saving an empty field removes that layer; none explicitly means no date.",
            "An empty ledger template masks the shared template.",
            "To mask only this ledger, use:",
            "config set --ledger create.templates.<TYPE> \"\"",
        ],
        Lang::Ja => &[
            "起票設定は項目ごとに この台帳 → 共有 → 既定 の順で決まります．",
            "保存先の行で Enter を押すと，起票設定を書き込む層を切り替えます．",
            "空で保存するとその層を消し，none は明示的な日付なしを表します．",
            "台帳側の空テンプレートは共有テンプレートを打ち消します．",
            "この台帳だけの打ち消しは次のコマンドで設定します．",
            "config set --ledger create.templates.<TYPE> \"\"",
        ],
    }
}

pub fn tui_create_help_notes(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::En => &[
            "TUI create starts with configured dates and the selected type's template.",
            "Due follows valid Start changes until Due itself is edited.",
            "Typing replaces an untouched date; Backspace deletes one character.",
            "Changing Type swaps an untouched template but keeps edited text.",
            "Press e or Space on Description to edit it in the external editor.",
            "Tab moves forward and Shift+Tab moves backward through every field.",
            "Date and description defaults are for the TUI create dialog.",
            "An empty Points field previews and uses the first matching point rule.",
        ],
        Lang::Ja => &[
            "TUI の起票は，設定された日付と選択した種別のテンプレートで始まります．",
            "Due は，Due 自体を編集するまで，有効な Start の変更に追従します．",
            "未編集の日付は最初の 1 文字で置換し，Backspace は 1 文字消します．",
            "種別変更は未編集のテンプレートを差し替え，編集済み本文は保ちます．",
            "Description で e または Space を押すと外部エディタで編集します．",
            "Tab で次へ，Shift+Tab で前へ移動し，全項目を一周します．",
            "日付と本文の既定値は TUI の作成画面で使います．",
            "ポイントが空欄なら，最初に合う規則の値を表示して使います．",
        ],
    }
}

pub fn tui_create_date_setting_invalid(lang: Lang, start: bool) -> &'static str {
    match (lang, start) {
        (Lang::En, true) => "Default start must be today, +Nd (N is 0 or more), or none",
        (Lang::En, false) => "Default due must be +Nd (N is 0 or more), or none",
        (Lang::Ja, true) => "既定の開始日は today，+Nd（N は 0 以上の整数），none のいずれかです",
        (Lang::Ja, false) => "既定の期限は +Nd（N は 0 以上の整数），none のいずれかです",
    }
}

pub fn tui_create_required(lang: Lang, field: &str) -> String {
    match lang {
        Lang::En => format!("{field} is required"),
        Lang::Ja => format!("{field}は必須です"),
    }
}

pub fn query_labels(lang: Lang) -> QueryLabels {
    match lang {
        Lang::En => QueryLabels {
            key: "Key",
            issue_type: "Type",
            status: "Status",
            priority: "Priority",
            due: "Due",
            summary: "Summary",
            progress: "Done/Total",
            no_epic: "(No epic)",
            category: "Category",
            count: "Count",
            pinned_open: "Pinned open",
            due_open: "Due open",
        },
        Lang::Ja => QueryLabels {
            key: "キー",
            issue_type: "種別",
            status: "ステータス",
            priority: "優先度",
            due: "期限",
            summary: "件名",
            progress: "完了/全体",
            no_epic: "(エピックなし)",
            category: "カテゴリ",
            count: "件数",
            pinned_open: "固定中の未完了",
            due_open: "期限切れ・今日期限の未完了",
        },
    }
}

pub fn tui_command_description(lang: Lang, name: &str) -> &'static str {
    match (lang, name) {
        (Lang::En, "create") => "Open issue creation; arguments prefill type and summary",
        (Lang::En, "duplicate") => "Duplicate the selected issue",
        (Lang::En, "transition") => "Change the selected issue status",
        (Lang::En, "priority") => "Change priority",
        (Lang::En, "due") => "Change or clear the due date",
        (Lang::En, "start") => "Change or clear the start date",
        (Lang::En, "dates") => "Open the dates dialog",
        (Lang::En, "prop") => "Open issue properties",
        (Lang::En, "points") => "Change or clear story points",
        (Lang::En, "points suggest") => "Review point suggestions for the selected issues or the project (all)",
        (Lang::En, "edit") => "Edit the description",
        (Lang::En, "comment") => "Add a comment",
        (Lang::En, "sprint add") => "Move issues to a sprint",
        (Lang::En, "sprint move") => "Open the sprint move dialog",
        (Lang::En, "backlog") => "Return issues to the backlog",
        (Lang::En, "sprint new") => "Create a sprint",
        (Lang::En, "sprint edit") => "Edit the selected sprint",
        (Lang::En, "sprint start") => "Start the selected sprint",
        (Lang::En, "sprint complete") => "Complete the selected sprint",
        (Lang::En, "sprint link") => "Add a side in another ledger",
        (Lang::En, "sprint unlink") => "Unlink the selected sprint group",
        (Lang::En, "sprint delete") => "Delete the selected sprint after confirmation",
        (Lang::En, "store") => "Switch ledger",
        (Lang::En, "store all") => "Toggle the view of every ledger",
        (Lang::En, "inbox") => "Import the inbox of every ledger shown",
        (Lang::En, "filter") => "Open filters",
        (Lang::En, "sort") => "Change sorting",
        (Lang::En, "view") => "Open or apply a saved view",
        (Lang::En, "view save") => "Save the current view",
        (Lang::En, "goto") => "Open an issue by key",
        (Lang::En, "set footer") => "Open footer settings",
        (Lang::En, "set") => "Change a setting",
        (Lang::En, "open") => "Open a linked note",
        (Lang::En, "reload") => "Reload data",
        (Lang::En, "help") => "Open help",
        (Lang::En, "q") => "Quit",
        (Lang::Ja, "create") => "課題作成画面を開く（種類と要約は省略可）",
        (Lang::Ja, "duplicate") => "選択した課題の複製画面を開く（件名は省略可）",
        (Lang::Ja, "transition") => "選択した課題の状態を変更",
        (Lang::Ja, "priority") => "優先度を変更",
        (Lang::Ja, "due") => "期限を変更または解除",
        (Lang::Ja, "start") => "開始日を変更または解除",
        (Lang::Ja, "dates") => "日付画面を開く",
        (Lang::Ja, "prop") => "課題の属性画面を開く",
        (Lang::Ja, "points") => "ポイントを変更または解除",
        (Lang::Ja, "points suggest") => "選択した課題の Point の案を確認（all はプロジェクト全体）",
        (Lang::Ja, "edit") => "説明を編集",
        (Lang::Ja, "comment") => "コメントを追加",
        (Lang::Ja, "sprint add") => "課題をスプリントへ移す",
        (Lang::Ja, "sprint move") => "スプリントの移動画面を開く",
        (Lang::Ja, "backlog") => "課題をバックログへ戻す",
        (Lang::Ja, "sprint new") => "スプリントを作成",
        (Lang::Ja, "sprint edit") => "選択したスプリントを編集",
        (Lang::Ja, "sprint start") => "選択したスプリントを開始",
        (Lang::Ja, "sprint complete") => "選択したスプリントを終了",
        (Lang::Ja, "sprint link") => "別の台帳のスプリントを組に追加",
        (Lang::Ja, "sprint unlink") => "選択したスプリントの組を解く",
        (Lang::Ja, "sprint delete") => "確認後に選択したスプリントを削除",
        (Lang::Ja, "store") => "台帳を切り替える",
        (Lang::Ja, "store all") => "全台帳の表示を切り替える",
        (Lang::Ja, "inbox") => "表示中の全台帳の inbox を取り込む",
        (Lang::Ja, "filter") => "フィルタ画面を開く",
        (Lang::Ja, "sort") => "並び順を変更",
        (Lang::Ja, "view") => "保存済みビューを開く・適用",
        (Lang::Ja, "view save") => "現在のビューを保存",
        (Lang::Ja, "goto") => "課題キーを指定して開く",
        (Lang::Ja, "set footer") => "フッタ設定を開く",
        (Lang::Ja, "set") => "設定を変更",
        (Lang::Ja, "open") => "関連ノートを開く",
        (Lang::Ja, "reload") => "再読込",
        (Lang::Ja, "help") => "ヘルプを開く",
        (Lang::Ja, "q") => "終了",
        _ => "",
    }
}

pub fn tui_command_expected_one_value(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "expected one value",
        Lang::Ja => "値を1つ指定してください",
    }
}

pub fn tui_command_expected_no_values(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "this command does not take arguments",
        Lang::Ja => "このコマンドには引数を指定できません",
    }
}

pub fn tui_command_unterminated_quote(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Unterminated quoted value",
        Lang::Ja => "引用符が閉じていません",
    }
}

pub fn tui_command_unknown(lang: Lang, name: &str, suggestion: Option<&str>) -> String {
    match (lang, suggestion) {
        (Lang::En, Some(suggestion)) => format!("Unknown command: {name} (did you mean {suggestion}?)"),
        (Lang::En, None) => format!("Unknown command: {name}"),
        (Lang::Ja, Some(suggestion)) => format!("不明なコマンドです: {name}（{suggestion} ですか？）"),
        (Lang::Ja, None) => format!("不明なコマンドです: {name}"),
    }
}

pub fn tui_command_unavailable(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Command is not available on this screen",
        Lang::Ja => "この画面では使えません",
    }
}

pub(crate) fn planning_added_to_sprint(lang: Lang, keys: &[String], sprint: &str) -> String {
    match (lang, keys) {
        (Lang::En, [key]) => format!("Added {key} to {sprint}"),
        (Lang::En, _) => format!("Added {} issues to {sprint}", keys.len()),
        (Lang::Ja, [key]) => format!("{key} を {sprint} に入れました"),
        (Lang::Ja, _) => format!("{} 件を {sprint} に入れました", keys.len()),
    }
}

pub(crate) fn planning_moved_to_backlog(lang: Lang, keys: &[String]) -> String {
    match (lang, keys) {
        (Lang::En, [key]) => format!("Moved {key} to Backlog"),
        (Lang::En, _) => format!("Moved {} issues to Backlog", keys.len()),
        (Lang::Ja, [key]) => format!("{key} を Backlog に戻しました"),
        (Lang::Ja, _) => format!("{} 件を Backlog に戻しました", keys.len()),
    }
}

pub(crate) fn planning_skipped_completed(lang: Lang, count: usize) -> String {
    match lang {
        Lang::En => format!("Skipped {count} completed issue(s)"),
        Lang::Ja => format!("完了済み {count} 件をスキップしました"),
    }
}

pub fn tui_duplicate_select_one(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Select only one issue to duplicate",
        Lang::Ja => "複製する課題を1件だけ選んでください",
    }
}

pub fn tui_duplicate_title(lang: Lang, source: &str, confirm: bool) -> String {
    let title = match (lang, confirm) {
        (Lang::En, false) => "Duplicate",
        (Lang::En, true) => "Confirm duplicate",
        (Lang::Ja, false) => "複製",
        (Lang::Ja, true) => "複製の確認",
    };
    format!("{title} ({source})")
}

pub fn tui_command_points_value(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "points must be a non-negative number or none",
        Lang::Ja => "ポイントには0以上の数値または none を指定してください",
    }
}

pub fn tui_command_sprint_number(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "sprint number must be an integer",
        Lang::Ja => "スプリント番号には整数を指定してください",
    }
}

pub fn tui_command_setting_value(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "expected a setting and value",
        Lang::Ja => "設定項目と値を指定してください",
    }
}

pub fn tui_command_footer_value(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "footer must be full, compact, or hidden",
        Lang::Ja => "footer には full，compact，hidden のいずれかを指定してください",
    }
}

pub fn tui_command_unknown_setting(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("unknown setting {name}"),
        Lang::Ja => format!("不明な設定項目です: {name}"),
    }
}

pub fn tui_command_unknown_issue_type(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("unknown issue type {name}"),
        Lang::Ja => format!("不明な課題の種類です: {name}"),
    }
}

pub fn issue_labels(lang: Lang) -> IssueLabels {
    match lang {
        Lang::En => IssueLabels {
            issue_type: "Type",
            status: "Status",
            priority: "Priority",
            start: "Start",
            due: "Due",
            sprint: "Sprint",
            points: "Points",
            labels: "Labels",
            parent: "Parent",
            created: "Created",
            updated: "Updated",
            resolved: "Resolved",
            version: "Version",
            links: "Links",
            notes: "Notes",
            description: "Description",
            comments: "Comments",
            history: "History",
        },
        Lang::Ja => IssueLabels {
            issue_type: "種別",
            status: "ステータス",
            priority: "優先度",
            start: "開始日",
            due: "期限",
            sprint: "スプリント",
            points: "ポイント",
            labels: "ラベル",
            parent: "親",
            created: "作成",
            updated: "更新",
            resolved: "解決",
            version: "版",
            links: "リンク",
            notes: "ノート",
            description: "説明",
            comments: "コメント",
            history: "履歴",
        },
    }
}

pub fn project_labels(lang: Lang) -> ProjectLabels {
    match lang {
        Lang::En => ProjectLabels {
            issue_types: "Issue types",
            statuses: "Statuses",
            transitions: "Transitions",
            required_fields: "Required fields",
            name: "Name",
            hierarchy: "Hierarchy",
            aliases: "Aliases",
            category: "Category",
            position: "Position",
            pinned: "Pinned",
            from: "From",
            to: "To",
            transition_name: "Name",
            issue_type: "Type",
            field: "Field",
            projects: "Projects",
            key: "Key",
            next_sequence: "Next sequence",
        },
        Lang::Ja => ProjectLabels {
            issue_types: "種別",
            statuses: "ステータス",
            transitions: "遷移",
            required_fields: "必須項目",
            name: "名前",
            hierarchy: "階層",
            aliases: "別名",
            category: "カテゴリ",
            position: "位置",
            pinned: "固定表示",
            from: "遷移元",
            to: "遷移先",
            transition_name: "名前",
            issue_type: "種別",
            field: "項目",
            projects: "プロジェクト",
            key: "キー",
            next_sequence: "次の連番",
        },
    }
}

pub fn issue_created(lang: Lang, key: &str, summary: &str) -> String {
    match lang {
        Lang::En => format!("Created {key}: {summary}"),
        Lang::Ja => format!("{key} を作成しました: {summary}"),
    }
}

pub fn issue_duplicated(lang: Lang, source: &str, key: &str, summary: &str) -> String {
    match lang {
        Lang::En => format!("Duplicated {source} as {key}: {summary}"),
        Lang::Ja => format!("{source} を複製して {key} を作成しました: {summary}"),
    }
}

pub fn issue_updated(lang: Lang, key: &str, summary: &str) -> String {
    match lang {
        Lang::En => format!("Updated {key}: {summary}"),
        Lang::Ja => format!("{key} を更新しました: {summary}"),
    }
}

pub fn no_changes(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "No changes",
        Lang::Ja => "変更はありません",
    }
}

pub fn issue_transitioned(key: &str, old: &str, new: &str) -> String {
    format!("{key}: {old} → {new}")
}

pub fn completed_descendants_info(lang: Lang, key: &str, descendants: &[String]) -> String {
    let count = descendants.len();
    let mut shown_keys = descendants.iter().take(3).map(String::as_str).collect::<Vec<_>>();
    if count > shown_keys.len() {
        shown_keys.push("…");
    }
    match lang {
        Lang::En => {
            let noun = if count == 1 { "issue" } else { "issues" };
            format!("completed {count} unfinished child {noun} of {key} ({})", shown_keys.join(", "))
        }
        Lang::Ja => format!("{key} の未完了の子課題 {count} 件を完了にしました（{}）", shown_keys.join("，")),
    }
}

/// The warning for the issues whose start date a transition left alone because today is after their
/// due date; none when there are none.
pub fn start_dates_skipped_warning(lang: Lang, skipped: &[crate::store::issues::SkippedStartDate]) -> Option<String> {
    let today = skipped.first()?.today;
    Some(match lang {
        Lang::En => {
            let issues = skipped
                .iter()
                .map(|issue| format!("{} (due {})", issue.key, issue.due))
                .collect::<Vec<_>>()
                .join(", ");
            format!("warning: start date unchanged for {issues}: today ({today}) is after the due date")
        }
        Lang::Ja => {
            let issues = skipped
                .iter()
                .map(|issue| format!("{} (期限 {})", issue.key, issue.due))
                .collect::<Vec<_>>()
                .join("，");
            format!("警告: {issues} の開始日は変えませんでした．今日 ({today}) が期限を過ぎています")
        }
    })
}

pub fn tui_completion_message(lang: Lang, key: &str, count: usize) -> String {
    match lang {
        Lang::En => {
            let noun = if count == 1 { "issue" } else { "issues" };
            format!("This completes {key} and its {count} unfinished child {noun}.")
        }
        Lang::Ja => format!("{key} と未完了の子課題 {count} 件を完了にします．"),
    }
}

pub fn tui_completion_succeeded(lang: Lang, key: &str, count: usize) -> String {
    match lang {
        Lang::En => {
            let noun = if count == 1 { "issue" } else { "issues" };
            format!("Completed {key} and {count} child {noun}")
        }
        Lang::Ja => format!("{key} と子課題 {count} 件を完了にしました"),
    }
}

pub fn operation_summary(lang: Lang, summary: &str) -> String {
    if lang == Lang::En {
        return summary.to_owned();
    }
    for (english, japanese) in [
        ("sprint complete ", "スプリント終了 "),
        ("sprint create ", "スプリント作成 "),
        ("sprint delete ", "スプリント削除 "),
        ("sprint edit ", "スプリント編集 "),
        ("sprint start ", "スプリント開始 "),
        ("sprint add ", "スプリント追加 "),
        ("sprint remove ", "スプリント除外 "),
        ("view save ", "ビュー保存 "),
        ("view overwrite ", "ビュー上書き "),
        ("view rename ", "ビュー名変更 "),
        ("view delete ", "ビュー削除 "),
        ("transition ", "遷移 "),
        ("create ", "作成 "),
        ("edit ", "編集 "),
        ("comment ", "コメント "),
        ("unlink ", "リンク解除 "),
        ("link ", "リンク "),
        ("import ", "取り込み "),
        ("project ", "プロジェクト "),
        ("issue type ", "課題種類 "),
    ] {
        if let Some(rest) = summary.strip_prefix(english) {
            return format!("{japanese}{rest}");
        }
    }
    summary.to_owned()
}

pub fn issue_commented(lang: Lang, key: &str) -> String {
    match lang {
        Lang::En => format!("Commented on {key}"),
        Lang::Ja => format!("{key} にコメントしました"),
    }
}

pub fn issue_linked(lang: Lang, key: &str, other: &str, link_type: &str, outward_verb: &str, add: bool) -> String {
    match (lang, link_type, add) {
        (Lang::En, _, true) => format!("{key} {outward_verb} {other}"),
        (Lang::En, _, false) => format!("Removed link: {key} {outward_verb} {other}"),
        (Lang::Ja, "Relates", true) => format!("{key} を {other} に関連付けました"),
        (Lang::Ja, "Blocks", true) => format!("{key} が {other} をブロックしました"),
        (Lang::Ja, "Duplicate", true) => format!("{key} を {other} の重複としてリンクしました"),
        (Lang::Ja, "Cloners", true) => format!("{key} が {other} を複製しました"),
        (Lang::Ja, "Relates", false) => format!("リンクを解除しました: {key} と {other} の関連"),
        (Lang::Ja, "Blocks", false) => format!("リンクを解除しました: {key} が {other} をブロック"),
        (Lang::Ja, "Duplicate", false) => format!("リンクを解除しました: {key} は {other} の重複"),
        (Lang::Ja, "Cloners", false) => format!("リンクを解除しました: {key} が {other} を複製"),
        (Lang::Ja, _, _) => format!("リンクを変更しました: {key} {outward_verb} {other}"),
    }
}

pub fn project_created(lang: Lang, key: &str, name: &str) -> String {
    match lang {
        Lang::En => format!("Created project {key}: {name}"),
        Lang::Ja => format!("プロジェクト {key} を作成しました: {name}"),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn project_rename_confirmation(
    lang: Lang,
    old: &str,
    new: &str,
    issues: usize,
    sprints: usize,
    comments: usize,
    labels: usize,
    links: usize,
    events: usize,
) -> String {
    match lang {
        Lang::En => format!(
            "Add --yes to rename {old} to {new}; issues: {issues}, sprints: {sprints}, comments: {comments}, labels: {labels}, links: {links}, events: {events}"
        ),
        Lang::Ja => format!(
            "--yes を付けると {old} を {new} に改名します．課題 {issues} 件，スプリント {sprints} 件，コメント {comments} 件，ラベル {labels} 件，リンク {links} 件，履歴 {events} 件が対象です"
        ),
    }
}

pub fn project_renamed(lang: Lang, old: &str, new: &str) -> String {
    match lang {
        Lang::En => format!("Renamed project {old} to {new}"),
        Lang::Ja => format!("プロジェクト {old} を {new} に改名しました"),
    }
}

pub fn issue_type_added(lang: Lang, project: &str, name: &str, hierarchy: i64) -> String {
    match lang {
        Lang::En => format!("Added issue type {name} to {project} at hierarchy {hierarchy}"),
        Lang::Ja => format!("{project} に課題の種類 {name}（階層 {hierarchy}）を追加しました"),
    }
}

pub fn issue_type_renamed(lang: Lang, project: &str, old: &str, new: &str) -> String {
    match lang {
        Lang::En => format!("Renamed issue type {old} to {new} in {project}"),
        Lang::Ja => format!("{project} の課題の種類 {old} を {new} に改名しました"),
    }
}

pub fn renamed_project_import(lang: Lang, old: &str, current: &str) -> String {
    match lang {
        Lang::En => format!("{old} was renamed to {current}; importing it would create duplicates"),
        Lang::Ja => format!("{old} は {current} に改名済みです．取り込むと重複します"),
    }
}

pub fn required_fields_changed(lang: Lang, key: &str, issue_type: &str, fields: &[String], required: bool) -> String {
    let fields = fields.join(", ");
    match (lang, required) {
        (Lang::En, true) => format!("Required fields for {issue_type} in {key}: {fields}"),
        (Lang::En, false) => format!("No longer required for {issue_type} in {key}: {fields}"),
        (Lang::Ja, true) => format!("{key} の {issue_type} の必須項目を設定しました: {fields}"),
        (Lang::Ja, false) => format!("{key} の {issue_type} の必須項目を解除しました: {fields}"),
    }
}

pub fn status_added(lang: Lang, key: &str, name: &str) -> String {
    match lang {
        Lang::En => format!("Added status {name} to {key}"),
        Lang::Ja => format!("{key} にステータスを追加しました: {name}"),
    }
}

pub fn status_removed(lang: Lang, key: &str, name: &str) -> String {
    match lang {
        Lang::En => format!("Removed status {name} from {key}"),
        Lang::Ja => format!("{key} からステータスを削除しました: {name}"),
    }
}

pub fn status_pinned(lang: Lang, key: &str, name: &str, pinned: bool) -> String {
    match (lang, pinned) {
        (Lang::En, true) => format!("Pinned status {name} in {key}"),
        (Lang::En, false) => format!("Unpinned status {name} in {key}"),
        (Lang::Ja, true) => format!("{key} の {name} を固定表示にしました"),
        (Lang::Ja, false) => format!("{key} の {name} の固定表示を解除しました"),
    }
}

pub fn workflow_allowed(lang: Lang, key: &str, from: Option<&str>, to: &str) -> String {
    let from = from.unwrap_or("*");
    match lang {
        Lang::En => format!("Allowed transition {from} → {to} in {key}"),
        Lang::Ja => format!("{key} で遷移を許可しました: {from} → {to}"),
    }
}

pub fn workflow_cleared(lang: Lang, key: &str) -> String {
    match lang {
        Lang::En => format!("Cleared workflow for {key}"),
        Lang::Ja => format!("{key} のワークフローを消去しました"),
    }
}

pub fn exported(lang: Lang, directory: &str) -> String {
    match lang {
        Lang::En => format!("Exported database to {directory}"),
        Lang::Ja => format!("DB を {directory} へ書き出しました"),
    }
}

pub fn restored(lang: Lang, directory: &str) -> String {
    match lang {
        Lang::En => format!("Restored database from {directory}"),
        Lang::Ja => format!("{directory} から DB を復元しました"),
    }
}

pub fn backup_written(lang: Lang, directory: &str) -> String {
    match lang {
        Lang::En => format!("Backup written to {directory}"),
        Lang::Ja => format!("バックアップを {directory} へ保存しました"),
    }
}

pub fn snapshot_written(lang: Lang, path: &str) -> String {
    match lang {
        Lang::En => format!("Snapshot written to {path}"),
        Lang::Ja => format!("スナップショットを {path} へ保存しました"),
    }
}

pub fn snapshot_warning(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("warning: could not write snapshot: {detail}"),
        Lang::Ja => format!("警告: スナップショットを書き出せませんでした: {detail}"),
    }
}

pub fn skipped_mirror(lang: Lang, mirror: &str) -> String {
    match lang {
        Lang::En => format!("Warning: skipped unavailable backup mirror {mirror}"),
        Lang::Ja => format!("警告: 利用できないバックアップの写し先を飛ばしました: {mirror}"),
    }
}

pub fn jira_fetched(lang: Lang, project: &str) -> String {
    match lang {
        Lang::En => format!("Fetched Jira project {project}"),
        Lang::Ja => format!("Jira プロジェクト {project} を取得しました"),
    }
}

pub fn jira_imported(lang: Lang, count: u64) -> String {
    match lang {
        Lang::En => format!("Imported {count} Jira issues"),
        Lang::Ja => format!("Jira の課題を {count} 件取り込みました"),
    }
}

pub fn import_formats_labels(lang: Lang) -> ImportFormatsLabels {
    match lang {
        Lang::En => ImportFormatsLabels {
            list_heading: "Import formats:",
            format_heading: "Import format",
            name: "Name",
            extensions: "Extensions",
            defaults: "File defaults",
            yes: "yes",
            no: "no",
            defaults_yes: "yes",
            defaults_no: "no",
            defaults_no_detail: "no",
            details_hint: "Run rs-tickets import formats <FORMAT> for details.",
            fields: "Fields:",
            field_name: "Name",
            field_type: "Type",
            required: "Required",
            description: "Description",
            default_keys: "File defaults keys",
            no_defaults: "This format cannot contain defaults; use command arguments.",
            precedence: "Default precedence",
            precedence_value: "Record → file defaults → command arguments",
            notes: "Format notes",
            example: "Example:",
        },
        Lang::Ja => ImportFormatsLabels {
            list_heading: "取り込み形式：",
            format_heading: "取り込み形式",
            name: "名前",
            extensions: "拡張子",
            defaults: "defaults",
            yes: "はい",
            no: "いいえ",
            defaults_yes: "使える",
            defaults_no: "使えない",
            defaults_no_detail: "使えない（引数を使う）",
            details_hint: "詳細は rs-tickets import formats <FORMAT> で表示します．",
            fields: "フィールド：",
            field_name: "名前",
            field_type: "型",
            required: "必須",
            description: "説明",
            default_keys: "defaults のキー",
            no_defaults: "この形式は defaults を持てません．コマンド引数を使います．",
            precedence: "既定値の優先順位",
            precedence_value: "レコード → ファイルの defaults → コマンド引数",
            notes: "形式の注意",
            example: "例：",
        },
    }
}

pub fn import_field_description(lang: Lang, name: &str) -> Option<&'static str> {
    match (lang, name) {
        (Lang::En, "summary") => Some("Issue summary"),
        (Lang::En, "type") => Some("Issue type; aliases are accepted"),
        (Lang::En, "project") => Some("Project key"),
        (Lang::En, "parent") => Some("Existing issue key to use as the parent"),
        (Lang::En, "ref") => Some("Name used to refer to this record within the file"),
        (Lang::En, "parent_ref") => Some("Parent record's ref within the same file"),
        (Lang::En, "priority") => Some("Priority name configured for the project"),
        (Lang::En, "start") => Some("Start date in YYYY-MM-DD form"),
        (Lang::En, "due") => Some("Due date in YYYY-MM-DD form"),
        (Lang::En, "points") => Some("Numeric story-point estimate"),
        (Lang::En, "labels") => Some("Issue labels"),
        (Lang::En, "description") => Some("Markdown description"),
        (Lang::Ja, "summary") => Some("題"),
        (Lang::Ja, "type") => Some("種類．タスクなどの別名も受け付けます"),
        (Lang::Ja, "project") => Some("プロジェクトキー"),
        (Lang::Ja, "parent") => Some("親にする既存の課題キー"),
        (Lang::Ja, "ref") => Some("ファイル内でこのレコードを参照する名前"),
        (Lang::Ja, "parent_ref") => Some("同じファイル内にある親レコードの ref"),
        (Lang::Ja, "priority") => Some("プロジェクトに設定された優先度の名前"),
        (Lang::Ja, "start") => Some("YYYY-MM-DD 形式の開始日"),
        (Lang::Ja, "due") => Some("YYYY-MM-DD 形式の期限"),
        (Lang::Ja, "points") => Some("数値の見積もり"),
        (Lang::Ja, "labels") => Some("ラベルの列"),
        (Lang::Ja, "description") => Some("Markdown の説明"),
        _ => None,
    }
}

pub fn import_format_note(lang: Lang, name: &str) -> Option<&'static str> {
    match (lang, name) {
        (Lang::En, "csv") => {
            Some("The first row is a header. Separate labels within one cell with ; and use CSV quoting for description line breaks.")
        }
        (Lang::En, "json") => Some("Use an array of records or an object with defaults and issues; labels are arrays of strings."),
        (Lang::En, "jsonl") => Some("Write one record per line; blank lines are ignored and labels are arrays of strings."),
        (Lang::En, "toml") => Some("Use [defaults] and [[issue]]; TOML date values and quoted date strings are both accepted."),
        (Lang::En, "yaml") => Some("Use a record sequence or a mapping with defaults and issues; YAML dates are strings."),
        (Lang::Ja, "csv") => Some("1 行目を見出しにします．1 つのセル内のラベルは ; で区切り，説明の改行には CSV の引用符を使います．"),
        (Lang::Ja, "json") => Some("レコードの配列，または defaults と issues を持つオブジェクトを使います．labels は文字列の配列です．"),
        (Lang::Ja, "jsonl") => Some("1 行に 1 レコードを書きます．空行は読み飛ばし，labels は文字列の配列にします．"),
        (Lang::Ja, "toml") => Some("[defaults] と [[issue]] を使います．TOML の日付型と引用した日付文字列の両方を受け付けます．"),
        (Lang::Ja, "yaml") => Some("レコードの列，または defaults と issues を持つ対応表を使います．YAML の日付は文字列です．"),
        _ => None,
    }
}

pub fn unsupported_import_format(lang: Lang, requested: &str) -> String {
    match lang {
        Lang::En => format!("unsupported import format {requested}; supported formats: csv, json, jsonl, toml, yaml"),
        Lang::Ja => format!("未対応の取り込み形式です: {requested}．使用できる形式: csv，json，jsonl，toml，yaml"),
    }
}

pub fn import_invalid(lang: Lang, count: usize) -> String {
    match lang {
        Lang::En => format!("import data has {count} problem(s)"),
        Lang::Ja => format!("取り込みデータに {count} 件の問題があります"),
    }
}

pub fn import_problems(lang: Lang, problems: &[crate::import::record::ImportProblem]) -> String {
    let mut lines = vec![import_invalid(lang, problems.len())];
    lines.extend(problems.iter().map(|problem| import_problem(lang, problem)));
    lines.join("\n")
}

pub fn import_problem(lang: Lang, problem: &crate::import::record::ImportProblem) -> String {
    use crate::import::record::Position;

    let position = match (&problem.position, lang) {
        (Position::Line(line), Lang::En) => format!("line {line}"),
        (Position::Line(line), Lang::Ja) => format!("{line} 行目"),
        (Position::Index(index), _) => format!("issue #{}", index + 1),
        (Position::Named(name), _) => name.clone(),
    };
    let position = crate::output::sanitize_terminal(&position);
    let field = crate::output::sanitize_terminal(&problem.field);
    let message = crate::output::sanitize_terminal(&problem.message);
    if problem.field.is_empty() {
        format!("{position}: {message}")
    } else {
        match lang {
            Lang::En => format!("{position}, field {field}: {message}"),
            Lang::Ja => format!("{position}，フィールド {field}: {message}"),
        }
    }
}

pub fn import_file_completed(lang: Lang, created: &[crate::import::record::ImportedIssue], dry_run: bool) -> String {
    let mut lines = Vec::new();
    for issue in created {
        lines.push(issue.key.clone());
        if dry_run && let Some(points) = issue.rule_points {
            lines.push(point_rule_applied(lang, &issue.key, points, true));
        }
    }
    lines.push(match (lang, dry_run) {
        (Lang::En, false) => format!("Created {} issue(s)", created.len()),
        (Lang::En, true) => format!("Would create {} issue(s)", created.len()),
        (Lang::Ja, false) => format!("{} 件の課題を作成しました", created.len()),
        (Lang::Ja, true) => format!("{} 件の課題を作成する予定です", created.len()),
    });
    lines.join("\n")
}

pub fn import_inbox_completed(lang: Lang, report: &crate::import::record::ImportInboxReport) -> String {
    let mut lines = Vec::new();
    for file in &report.files {
        let path = crate::output::sanitize_terminal(&file.path);
        let status = if report.dry_run && file.status == "imported" {
            match lang {
                Lang::En => "would import",
                Lang::Ja => "取り込み予定",
            }
        } else {
            file.status.as_str()
        };
        lines.push(format!("{path}: {status}"));
        for created in &file.created {
            lines.push(format!("  {}", created.key));
            if report.dry_run
                && let Some(points) = created.rule_points
            {
                lines.push(format!("  {}", point_rule_applied(lang, &created.key, points, true)));
            }
        }
        for problem in &file.problems {
            lines.push(format!("  {}", import_problem(lang, problem)));
        }
        if let Some(archive) = &file.archive {
            lines.push(format!("  archive: {}", crate::output::sanitize_terminal(archive)));
        }
    }
    for ignored in &report.ignored {
        lines.push(format!(
            "{}: ignored ({})",
            crate::output::sanitize_terminal(&ignored.path),
            crate::output::sanitize_terminal(&ignored.reason)
        ));
    }
    let imported = report.files.iter().filter(|file| file.status == "imported").count();
    let invalid = report.files.iter().filter(|file| file.status == "invalid").count();
    let claimed = report.files.iter().filter(|file| file.status == "claimed_elsewhere").count();
    let failed = report
        .files
        .iter()
        .filter(|file| matches!(file.status.as_str(), "failed_after_claim" | "push_failed"))
        .count();
    lines.push(match (lang, report.dry_run) {
        (Lang::En, true) => format!(
            "{}: {imported} would be imported, {invalid} invalid, {claimed} claimed elsewhere, {failed} failed, {} ignored",
            crate::output::sanitize_terminal(&report.store),
            report.ignored.len()
        ),
        (Lang::Ja, true) => format!(
            "{}: {imported} 件を取り込み予定，不合格 {invalid} 件，他端末で処理済み {claimed} 件，失敗 {failed} 件，無視 {} 件",
            crate::output::sanitize_terminal(&report.store),
            report.ignored.len()
        ),
        (Lang::En, false) => format!(
            "{}: {imported} imported, {invalid} invalid, {claimed} claimed elsewhere, {failed} failed, {} ignored",
            crate::output::sanitize_terminal(&report.store),
            report.ignored.len()
        ),
        (Lang::Ja, false) => format!(
            "{}: 取り込み {imported} 件，不合格 {invalid} 件，他端末で処理済み {claimed} 件，失敗 {failed} 件，無視 {} 件",
            crate::output::sanitize_terminal(&report.store),
            report.ignored.len()
        ),
    });
    lines.join("\n")
}

pub fn jira_verified(lang: Lang, project: &str) -> String {
    match lang {
        Lang::En => format!("Verified Jira project {project}"),
        Lang::Ja => format!("Jira プロジェクト {project} の件数を照合しました"),
    }
}

pub fn sprint_created(lang: Lang, id: i64, name: &str) -> String {
    match lang {
        Lang::En => format!("Created sprint {id}: {name}"),
        Lang::Ja => format!("スプリント {id} を作成しました: {name}"),
    }
}

pub fn sprint_updated(lang: Lang, id: i64, name: &str) -> String {
    match lang {
        Lang::En => format!("Updated sprint {id}: {name}"),
        Lang::Ja => format!("スプリント {id} を更新しました: {name}"),
    }
}

pub fn sprint_started(lang: Lang, id: i64, name: &str) -> String {
    match lang {
        Lang::En => format!("Started sprint {id}: {name}"),
        Lang::Ja => format!("スプリント {id} を開始しました: {name}"),
    }
}

pub fn sprint_completed(lang: Lang, id: i64, name: &str) -> String {
    match lang {
        Lang::En => format!("Completed sprint {id}: {name}"),
        Lang::Ja => format!("スプリント {id} を完了しました: {name}"),
    }
}

pub fn sprint_delete_confirmation(lang: Lang, count: usize) -> String {
    match lang {
        Lang::En => format!("Add --yes to delete; {count} issues will return to the backlog"),
        Lang::Ja => format!("--yes を付けると削除します．課題 {count} 件はバックログに戻ります"),
    }
}

pub fn sprint_deleted(lang: Lang, id: i64, name: &str, count: usize) -> String {
    match lang {
        Lang::En => format!("Deleted sprint {id}: {name}; {count} issues returned to the backlog"),
        Lang::Ja => format!("スプリント {id}（{name}）を削除しました．課題 {count} 件をバックログに戻しました"),
    }
}

pub fn tui_sprint_delete_message(lang: Lang, name: &str, count: usize) -> String {
    match lang {
        Lang::En => format!("Delete {name}? {count} issues return to the backlog."),
        Lang::Ja => format!("{name} を削除します．課題 {count} 件はバックログに戻ります．"),
    }
}

pub fn sprint_added(lang: Lang, count: usize, id: i64, name: &str) -> String {
    match lang {
        Lang::En => format!("Added {count} issues to sprint {id}: {name}"),
        Lang::Ja => format!("スプリント {id}（{name}）に課題を {count} 件追加しました"),
    }
}

pub fn sprint_removed(lang: Lang, count: usize) -> String {
    match lang {
        Lang::En => format!("Moved {count} issues to the backlog"),
        Lang::Ja => format!("課題を {count} 件バックログへ移しました"),
    }
}

pub fn render_written(lang: Lang, path: &str) -> String {
    match lang {
        Lang::En => format!("PNG written to {path}"),
        Lang::Ja => format!("PNG を {path} へ保存しました"),
    }
}

pub fn render_configured_font_error(lang: Lang, path: &str, reason: &str) -> String {
    match lang {
        Lang::En => format!("configured render font {path} could not be read or parsed ({reason}); fix [render] font in config.toml"),
        Lang::Ja => {
            format!("設定した描画用フォント {path} を読み込み，解析できませんでした（{reason}）．config.toml の [render] font を直してください")
        }
    }
}

pub fn render_no_font_error(lang: Lang, tried: &str) -> String {
    match lang {
        Lang::En => format!("no usable render font was found; tried: {tried}; set [render] font in config.toml"),
        Lang::Ja => format!("描画に使えるフォントが見つかりませんでした．確認したパス: {tried}．config.toml に [render] font を設定してください"),
    }
}

pub fn sprint_state(lang: Lang, state: &str) -> &str {
    match (lang, state) {
        (Lang::Ja, "future") => "予定",
        (Lang::Ja, "active") => "進行中",
        (Lang::Ja, "closed") => "終了",
        _ => state,
    }
}

pub fn render_wbs_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "WBS / Gantt",
        Lang::Ja => "WBS / ガント",
    }
}

pub fn render_burndown_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Burndown",
        Lang::Ja => "バーンダウン",
    }
}

pub fn wbs_number(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "No.",
        Lang::Ja => "番号",
    }
}

pub fn wbs_no_sprint(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "No sprint is available; WBS source was not changed",
        Lang::Ja => "スプリントがないため，対象を切り替えられません",
    }
}

pub fn tui_wbs_title(lang: Lang, sprint: Option<&str>) -> String {
    match (lang, sprint) {
        (Lang::En, Some(name)) => format!("WBS · Sprint: {name}"),
        (Lang::Ja, Some(name)) => format!("WBS · スプリント: {name}"),
        (Lang::En, None) => "WBS · Issues".to_owned(),
        (Lang::Ja, None) => "WBS · 課題一覧".to_owned(),
    }
}

pub fn invalid(lang: Lang, detail: &str) -> String {
    // An operation this version does not know was written by a newer rs-tickets (05 §4).
    let newer = detail.contains("unknown operation type") || detail.contains("unsupported operation version");
    match (lang, newer) {
        (Lang::En, false) => format!("invalid input: {detail}"),
        (Lang::Ja, false) => format!("入力が正しくありません: {detail}"),
        (Lang::En, true) => format!("invalid input: {detail}. It was written by a newer rs-tickets; update rs-tickets."),
        (Lang::Ja, true) => format!("入力が正しくありません: {detail}．新しい版の rs-tickets が書いた操作です．rs-tickets を更新してください．"),
    }
}

pub fn not_found(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("not found: {detail}"),
        Lang::Ja => format!("見つかりません: {detail}"),
    }
}

pub fn missing_fields(lang: Lang, fields: &[String]) -> String {
    match lang {
        Lang::En => format!("missing required fields: {}", fields.join(", ")),
        Lang::Ja => format!("必須項目がありません: {}", fields.join("，")),
    }
}

pub fn hierarchy(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("invalid issue hierarchy: {detail}"),
        Lang::Ja => format!("課題の階層が正しくありません: {detail}"),
    }
}

pub fn workflow(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("workflow rejected the operation: {detail}"),
        Lang::Ja => format!("ワークフローが操作を拒否しました: {detail}"),
    }
}

pub fn query(lang: Lang, position: usize, found: &str, expected: &str, reason: &str) -> String {
    match lang {
        Lang::En => format!("query error at character {position}: {reason}; found {found:?}, expected {expected}"),
        Lang::Ja => format!("クエリの {position} 文字目が正しくありません: {reason}（{found:?}，期待値: {expected}）"),
    }
}

pub fn conflict(lang: Lang, key: &str, expected: i64, actual: i64) -> String {
    match lang {
        Lang::En => format!("version conflict for {key}: expected {expected}, found {actual}"),
        Lang::Ja => format!("{key} の版が競合しました: 期待値 {expected}，実際の値 {actual}"),
    }
}

pub fn internal(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("internal error: {detail}"),
        Lang::Ja => format!("内部エラー: {detail}"),
    }
}

pub fn data_directory_missing(lang: Lang, variable: &str) -> String {
    match lang {
        Lang::En => format!("internal error: {variable} is not set"),
        Lang::Ja => format!("内部エラー: {variable} が設定されていません"),
    }
}

pub fn invalid_now(lang: Lang, detail: &str) -> String {
    match lang {
        Lang::En => format!("RS_TICKETS_NOW must be an RFC 3339 timestamp: {detail}"),
        Lang::Ja => format!("RS_TICKETS_NOW は RFC 3339 の時刻で指定してください: {detail}"),
    }
}

pub fn newer_schema(lang: Lang, found: i64, supported: i64) -> String {
    match lang {
        Lang::En => format!("database schema version {found} is newer than supported version {supported}"),
        Lang::Ja => format!("DB のスキーマ版 {found} は対応する版 {supported} より新しいため開けません"),
    }
}

pub fn doctor_report(db: &str, schema_version: i64, integrity: &str, violations: usize, lang: Lang) -> String {
    match lang {
        Lang::En => format!("database: {db}\nschema version: {schema_version}\nintegrity: {integrity}\nforeign key violations: {violations}"),
        Lang::Ja => format!("DB: {db}\nスキーマ版: {schema_version}\n整合性: {integrity}\n外部キー違反: {violations}"),
    }
}

pub fn store_initialized(lang: Lang, name: &str, path: &str, groups: usize, operations: usize) -> String {
    match lang {
        Lang::En => {
            format!("Created ledger {name} at {path} (genesis: {groups} groups, {operations} operations; the genesis alone rebuilds the same state)")
        }
        Lang::Ja => format!(
            "台帳 {name} を {path} に作りました（genesis: {groups} グループ・{operations} 操作．genesis だけから同じ状態を作り直せることを確かめました）"
        ),
    }
}

pub fn sync_verified(lang: Lang, ledger: &str, groups: usize) -> String {
    match lang {
        Lang::En => format!("The database of ledger {ledger} matches its operation log ({groups} groups)"),
        Lang::Ja => format!("台帳 {ledger} の DB は操作ログ（{groups} グループ）と一致しています"),
    }
}

pub(crate) fn sync_tracked_local(lang: Lang, entry: &str) -> String {
    match lang {
        Lang::En => format!("The commit tracks {entry} at the repository root. Remove it from the remote ledger before syncing or cloning."),
        Lang::Ja => format!("コミットがリポジトリの最上位で {entry} を追跡しています．同期や clone の前に，同期元の台帳から取り除いてください．"),
    }
}

pub(crate) fn sync_head_tracks_local(lang: Lang, entry: &str) -> String {
    match lang {
        Lang::En => format!("Warning: HEAD tracks {entry} at the repository root. This path is reserved for local data."),
        Lang::Ja => format!("警告．HEAD がリポジトリの最上位で {entry} を追跡しています．このパスは手元のデータ専用です．"),
    }
}

pub fn sync_verify_failed(lang: Lang, ledger: &str) -> String {
    match lang {
        Lang::En => format!("The database of ledger {ledger} differs from its operation log (run sync rebuild to replace it):"),
        Lang::Ja => format!("台帳 {ledger} の DB は操作ログと一致しません（sync rebuild で作り直せます）:"),
    }
}

pub fn sync_rebuilt(lang: Lang, ledger: &str, groups: usize, backup: Option<&str>) -> String {
    let backup = backup.unwrap_or("-");
    match lang {
        Lang::En => format!("Rebuilt the database of ledger {ledger} from {groups} groups (previous database: {backup})"),
        Lang::Ja => format!("台帳 {ledger} の DB を {groups} グループから作り直しました（以前の DB: {backup}）"),
    }
}

pub fn store_init_changes(lang: Lang) -> String {
    match lang {
        Lang::En => "Rows that differ from the source database (table.column: rows; sync clocks and tags are replaced by the genesis):".to_owned(),
        Lang::Ja => "元の DB と異なる行（テーブル.列: 行数．同期用の時計とタグは genesis のものに置き換わります）:".to_owned(),
    }
}

pub fn store_pushed(lang: Lang, remote: &str) -> String {
    match lang {
        Lang::En => format!("Pushed the ledger to {remote}"),
        Lang::Ja => format!("台帳を {remote} に push しました"),
    }
}

pub fn warning_line(lang: Lang, warning: &str) -> String {
    match lang {
        Lang::En => format!("warning: {warning}"),
        Lang::Ja => format!("警告: {warning}"),
    }
}

pub fn store_cloned(lang: Lang, name: &str, path: &str, groups: usize) -> String {
    match lang {
        Lang::En => format!("Cloned ledger {name} into {path} and built its database from {groups} groups"),
        Lang::Ja => format!("台帳 {name} を {path} に clone し，{groups} グループから DB を作りました"),
    }
}

pub fn sync_busy(lang: Lang, ledger: &str) -> String {
    match lang {
        Lang::En => format!("Another sync of ledger {ledger} is running; it will go round once more"),
        Lang::Ja => format!("台帳 {ledger} の別の同期が実行中です．その同期がもう 1 周します"),
    }
}

pub fn sync_done(lang: Lang, ledger: &str, imported: usize, pushed: u64, remote: bool) -> String {
    match (lang, remote) {
        (Lang::En, true) => format!("Synced ledger {ledger}: imported {imported} groups, pushed {pushed} commits"),
        (Lang::En, false) => format!("Ledger {ledger} has no remote: committed local writes only"),
        (Lang::Ja, true) => format!("台帳 {ledger} を同期しました（取り込み {imported} グループ・push {pushed} コミット）"),
        (Lang::Ja, false) => format!("台帳 {ledger} には remote がありません．手元の commit だけを行いました"),
    }
}

/// One line on standard error when the last sync of the ledger failed.
pub fn sync_failing_warning(lang: Lang, at: &str, message: &str) -> String {
    let message: String = message.chars().take(200).collect();
    match lang {
        Lang::En => format!("warning: the last sync failed at {at} (run rs-tickets sync, or see local/sync.log): {message}"),
        Lang::Ja => format!("警告: 直近の同期が {at} に失敗しています（rs-tickets sync で再試行．詳細は local/sync.log）: {message}"),
    }
}

pub fn sync_disabled_no_git(lang: Lang) -> String {
    match lang {
        Lang::En => "warning: git was not found, so sync is disabled; the write was saved locally and will be committed by the next sync".to_owned(),
        Lang::Ja => "警告: git が見つからないため同期は無効です．書き込みは手元に保存し，次の同期で commit します（sync disabled）".to_owned(),
    }
}

/// The one-time notice of renumberings a background sync made (05 §6.2, step 5).
pub fn rekeys_announcement(lang: Lang, count: usize) -> String {
    match lang {
        Lang::En => format!(
            "note: {count} issue key{} renumbered (see rs-tickets sync status)",
            if count == 1 { " was" } else { "s were" }
        ),
        Lang::Ja => format!("{count} 件の課題キーが振り直されました（rs-tickets sync status で確認）"),
    }
}

pub struct SyncStatusLabels {
    pub ledger: &'static str,
    pub remote: &'static str,
    pub no_remote: &'static str,
    pub no_git: &'static str,
    pub unpushed: &'static str,
    pub last_success: &'static str,
    pub last_failure: &'static str,
    pub replicas: &'static str,
    pub rekeys: &'static str,
    pub own: &'static str,
    pub none: &'static str,
}

pub fn sync_status_labels(lang: Lang) -> SyncStatusLabels {
    match lang {
        Lang::En => SyncStatusLabels {
            ledger: "ledger",
            remote: "remote",
            no_remote: "(no remote)",
            no_git: "(git not available)",
            unpushed: "unpushed commits",
            last_success: "last success",
            last_failure: "last failure",
            replicas: "replicas",
            rekeys: "recent renumberings",
            own: " (this machine)",
            none: "-",
        },
        Lang::Ja => SyncStatusLabels {
            ledger: "台帳",
            remote: "remote",
            no_remote: "（remote 無し）",
            no_git: "（git が使えません）",
            unpushed: "未 push の commit",
            last_success: "最後の成功",
            last_failure: "直近の失敗",
            replicas: "レプリカ",
            rekeys: "直近の振り直し",
            own: "（このマシン）",
            none: "-",
        },
    }
}

// --- several ledgers (05 §9) ---------------------------------------------------------------

/// How the current ledger was chosen, in words (`store list`, `store which`).
pub fn store_source(lang: Lang, selection: &crate::store::selection::Selection) -> String {
    use crate::store::selection::Source;
    let file = selection.file.as_ref().map(|file| file.display().to_string()).unwrap_or_default();
    match (lang, selection.source) {
        (_, Source::DbFlag) => "--db".to_owned(),
        (_, Source::StoreFlag) => "--store".to_owned(),
        (Lang::En, Source::Key) => "the ledger name in the key".to_owned(),
        (Lang::Ja, Source::Key) => "キーに付いた台帳名".to_owned(),
        (Lang::En, Source::DbEnv) => "the environment variable RS_TICKETS_DB".to_owned(),
        (Lang::Ja, Source::DbEnv) => "環境変数 RS_TICKETS_DB".to_owned(),
        (Lang::En, Source::StoreEnv) => "the environment variable RS_TICKETS_STORE".to_owned(),
        (Lang::Ja, Source::StoreEnv) => "環境変数 RS_TICKETS_STORE".to_owned(),
        (Lang::En, Source::ProjectFile) => format!("store in {file}"),
        (Lang::Ja, Source::ProjectFile) => format!("{file} の store"),
        (Lang::En, Source::Default) => format!("default in {file}"),
        (Lang::Ja, Source::Default) => format!("{file} の default"),
        (Lang::En, Source::SingleFile) => "no ledger is named, so the single file in the data directory".to_owned(),
        (Lang::Ja, Source::SingleFile) => "台帳の指定が無いため，データディレクトリの単一ファイル".to_owned(),
    }
}

/// `store which`.
pub fn store_which(lang: Lang, selection: &crate::store::selection::Selection) -> String {
    let source = store_source(lang, selection);
    let database = selection.database.display();
    match (lang, &selection.store) {
        (Lang::En, Some(name)) => format!("Ledger: {name}\nDatabase: {database}\nChosen by: {source}"),
        (Lang::En, None) => format!("Ledger: none (a single file)\nDatabase: {database}\nChosen by: {source}"),
        (Lang::Ja, Some(name)) => format!("台帳: {name}\nDB: {database}\n決まり方: {source}"),
        (Lang::Ja, None) => format!("台帳: なし（単一ファイル）\nDB: {database}\n決まり方: {source}"),
    }
}

/// The last line of `store list`.
pub fn store_list_current(lang: Lang, selection: Result<&crate::store::selection::Selection, &str>) -> String {
    match (lang, selection) {
        (Lang::En, Ok(selection)) => format!(
            "Current: {} (chosen by {})",
            selection
                .store
                .clone()
                .unwrap_or_else(|| format!("the single file {}", selection.database.display())),
            store_source(lang, selection)
        ),
        (Lang::Ja, Ok(selection)) => format!(
            "現在の台帳: {}（決まり方: {}）",
            selection
                .store
                .clone()
                .unwrap_or_else(|| format!("単一ファイル {}", selection.database.display())),
            store_source(lang, selection)
        ),
        (Lang::En, Err(error)) => format!("Current: cannot be chosen: {error}"),
        (Lang::Ja, Err(error)) => format!("現在の台帳: 決められません: {error}"),
    }
}

pub fn store_list_empty(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "No ledgers are registered.",
        Lang::Ja => "登録された台帳はありません．",
    }
}

pub fn store_default_word(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "default",
        Lang::Ja => "既定",
    }
}

pub fn store_default_set(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("The default ledger is now {name}"),
        Lang::Ja => format!("既定の台帳を {name} にしました"),
    }
}

pub fn store_removed(lang: Lang, name: &str, path: &str, was_default: bool) -> String {
    let mut text = match lang {
        Lang::En => format!("Removed ledger {name} from stores.toml; its directory {path} was not deleted"),
        Lang::Ja => format!("台帳 {name} の登録を stores.toml から外しました．ディレクトリ {path} は消していません"),
    };
    if was_default {
        text.push_str(match lang {
            Lang::En => "\nIt was the default ledger; no ledger is the default now",
            Lang::Ja => "\n既定の台帳だったため，既定の指定も外しました",
        });
    }
    text
}

/// One line for a ledger that `--all-stores` could not open.
pub fn all_stores_skipped(lang: Lang, name: &str, error: &str) -> String {
    match lang {
        Lang::En => format!("warning: ledger {name} was skipped: {error}"),
        Lang::Ja => format!("警告: 台帳 {name} を開けないため飛ばしました: {error}"),
    }
}

pub fn all_stores_total(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "total",
        Lang::Ja => "合計",
    }
}

pub(crate) fn point_rule_problem(lang: Lang, problem: crate::store::points::RuleProblem) -> &'static str {
    use crate::store::points::RuleProblem;
    match (lang, problem) {
        (Lang::En, RuleProblem::List) => "points.rules must be an array of tables",
        (Lang::Ja, RuleProblem::List) => "points.rules はテーブルの配列で指定してください",
        (Lang::En, RuleProblem::Table) => "each point rule must be a table",
        (Lang::Ja, RuleProblem::Table) => "Point の規則はテーブルで指定してください",
        (Lang::En, RuleProblem::Text("parent")) => "parent must be a string",
        (Lang::Ja, RuleProblem::Text("parent")) => "parent は文字列で指定してください",
        (Lang::En, RuleProblem::Text("type")) => "type must be a string",
        (Lang::Ja, RuleProblem::Text("type")) => "type は文字列で指定してください",
        (Lang::En, RuleProblem::Text(_)) => "summary must be a string",
        (Lang::Ja, RuleProblem::Text(_)) => "summary は文字列で指定してください",
        (Lang::En, RuleProblem::MissingPoints) => "points is required",
        (Lang::Ja, RuleProblem::MissingPoints) => "points が必要です",
        (Lang::En, RuleProblem::InvalidPoints) => "points must be a finite non-negative number",
        (Lang::Ja, RuleProblem::InvalidPoints) => "points は 0 以上の有限な数で指定してください",
        (Lang::En, RuleProblem::NoConditions) => "at least one of parent, type, and summary is required",
        (Lang::Ja, RuleProblem::NoConditions) => "parent，type，summary のうち少なくとも 1 つが必要です",
    }
}

pub(crate) fn point_rule_unknown_type(lang: Lang, name: &str) -> String {
    match lang {
        Lang::En => format!("Unknown issue type {name} for this point rule"),
        Lang::Ja => format!("Point の規則で指定された種類 {name} が見つかりません"),
    }
}

pub(crate) fn point_rule_unknown_number(lang: Lang, number: usize) -> String {
    match lang {
        Lang::En => format!("No point rule with number {number}"),
        Lang::Ja => format!("{number} 番の Point の規則が見つかりません"),
    }
}

pub(crate) fn points_section_invalid(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "points must be a table",
        Lang::Ja => "points はテーブルで指定してください",
    }
}

pub(crate) fn point_rule_changed(lang: Lang, number: usize, added: bool) -> String {
    match (lang, added) {
        (Lang::En, true) => format!("Added point rule {number}"),
        (Lang::En, false) => format!("Removed point rule {number}"),
        (Lang::Ja, true) => format!("{number} 番に Point の規則を追加しました"),
        (Lang::Ja, false) => format!("{number} 番の Point の規則を削除しました"),
    }
}

pub(crate) fn point_rules_empty(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "No point rules",
        Lang::Ja => "Point の規則はありません",
    }
}

fn shown_points(value: Option<f64>) -> String {
    value.map_or_else(|| "—".to_owned(), crate::text::format_points)
}

pub(crate) fn point_rule_row(lang: Lang, number: usize, conditions: &str, points: Option<f64>, reason: Option<&str>) -> String {
    let value = shown_points(points);
    let suffix = match (lang, reason) {
        (_, None) => String::new(),
        (Lang::En, Some(reason)) => format!("  (invalid: {reason})"),
        (Lang::Ja, Some(reason)) => format!("  （無効: {reason}）"),
    };
    format!("{number}  {conditions}  Point {value}{suffix}")
}

pub(crate) fn point_rule_applied(lang: Lang, key: &str, value: f64, dry_run: bool) -> String {
    let value = crate::text::format_points(value);
    match (lang, dry_run) {
        (Lang::En, false) => format!("{key}: Set Point to {value} by rule"),
        (Lang::En, true) => format!("{key}: Would set Point to {value} by rule"),
        (Lang::Ja, false) => format!("{key} は規則で Point を {value} にした"),
        (Lang::Ja, true) => format!("{key} は規則で Point を {value} にする予定"),
    }
}

pub(crate) fn point_rule_preview(lang: Lang, value: f64) -> String {
    let value = crate::text::format_points(value);
    match lang {
        Lang::En => format!("{value} by rule"),
        Lang::Ja => format!("規則で {value}"),
    }
}

pub(crate) fn invalid_create_points(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Point must be a finite number",
        Lang::Ja => "Point は有限な数で入力してください",
    }
}

pub(crate) fn points_recalc_empty(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "No parent point totals to update",
        Lang::Ja => "更新対象の親の Point はありません",
    }
}

pub(crate) fn points_recalc_row(lang: Lang, change: &crate::store::points::PointChange, applied: bool) -> String {
    let old = shown_points(change.old);
    let new = crate::text::format_points(change.total);
    let key = &change.key;
    match (lang, applied) {
        (_, false) => format!("{key}  {old} → {new}"),
        (Lang::En, true) => format!("Updated parent {key} Point: {old} → {new}"),
        (Lang::Ja, true) => format!("親 {key} の Point を {old} → {new} にした"),
    }
}

pub(crate) fn point_notice(lang: Lang, notice: &crate::store::points::PointNotice) -> String {
    use crate::store::points::PointNotice;
    match notice {
        PointNotice::Rule { key, points } => point_rule_applied(lang, key, *points, false),
        PointNotice::Parent(change) => points_recalc_row(lang, change, true),
    }
}

pub(crate) fn tui_parent_points_updated(lang: Lang, count: usize) -> String {
    match lang {
        Lang::En => format!("Updated Point on {count} parents"),
        Lang::Ja => format!("{count} 件の親の Point を更新しました"),
    }
}

pub(crate) fn point_suggest_shared_setting(lang: Lang, key: &str) -> String {
    match lang {
        Lang::En => format!("points.suggest.{key} cannot be set in a ledger's configuration. Set it in the shared config.toml."),
        Lang::Ja => format!("points.suggest.{key} は台帳の設定では指定できません．共有の config.toml に書いてください．"),
    }
}

pub(crate) fn point_suggest_model_option(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "points.suggest.model must not start with '-'",
        Lang::Ja => "points.suggest.model の先頭に '-' は使えません",
    }
}

pub(crate) fn point_suggest_command_array(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "points.suggest.command must be a TOML array of strings starting with the executable",
        Lang::Ja => "points.suggest.command は，実行ファイルを先頭にした TOML の文字列配列で指定してください",
    }
}

pub(crate) fn point_suggest_config(lang: Lang, path: &std::path::Path, key: &str) -> String {
    let file = path.display();
    let key = if key.starts_with("points") {
        key.to_owned()
    } else {
        format!("points.suggest.{key}")
    };
    match lang {
        Lang::En => format!("Invalid setting {key} in {file}"),
        Lang::Ja => format!("{file} の設定 {key} が不正です"),
    }
}

pub(crate) fn point_suggest_hierarchy(lang: Lang, key: &str) -> String {
    match lang {
        Lang::En => format!("{key} is above hierarchy 0"),
        Lang::Ja => format!("{key} は階層 1 以上のため見積もりの対象外です"),
    }
}

pub(crate) fn point_suggest_children(lang: Lang, has_points: bool) -> &'static str {
    match (lang, has_points) {
        (Lang::En, true) => "Total of direct child points",
        (Lang::En, false) => "No child has points",
        (Lang::Ja, true) => "直接の子の Point の合計",
        (Lang::Ja, false) => "子に Point が無い",
    }
}

pub(crate) fn point_suggest_rule(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Matched a point rule",
        Lang::Ja => "Point の規則に一致",
    }
}

pub fn point_suggest_external_blocked(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "External sending is disabled for this ledger",
        Lang::Ja => "この台帳では外部への送信が禁止されている",
    }
}

pub(crate) fn point_suggest_no_answer(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "No answer",
        Lang::Ja => "回答なし",
    }
}

pub(crate) fn point_suggest_changed(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Skipped because the issue changed",
        Lang::Ja => "変更されたので飛ばした",
    }
}

pub(crate) fn point_suggest_outside_scale(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Value outside the allowed scale.",
        Lang::Ja => "許可された値の範囲外です．",
    }
}

pub(crate) fn point_suggest_invalid_json(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Estimator did not return valid suggestion JSON",
        Lang::Ja => "見積もりコマンドの出力が有効な提案 JSON ではありません",
    }
}

pub(crate) fn point_suggest_reported_error(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Estimator reported a failure (is_error)",
        Lang::Ja => "見積もりコマンドが失敗を返しました（is_error）",
    }
}

pub(crate) fn point_suggest_guide_missing(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "points.suggest.guide_heading requires points.suggest.guide_file",
        Lang::Ja => "points.suggest.guide_heading に対応する points.suggest.guide_file がありません",
    }
}

pub(crate) fn point_suggest_guide_read(lang: Lang, path: &std::path::Path, error: &std::io::Error) -> String {
    let path = path.display();
    match lang {
        Lang::En => format!("Cannot read estimation guide {path} ({error})"),
        Lang::Ja => format!("見積もりの基準 {path} を読めません（{error}）"),
    }
}

pub(crate) fn point_suggest_guide_heading(lang: Lang, path: &std::path::Path, heading: &str) -> String {
    let path = path.display();
    match lang {
        Lang::En => format!("No heading starting with {heading:?} in estimation guide {path}"),
        Lang::Ja => format!("見積もりの基準 {path} に {heading:?} で始まる見出しがありません"),
    }
}

pub(crate) fn point_suggest_process_io(lang: Lang, error: &std::io::Error) -> String {
    match lang {
        Lang::En => format!("Estimator I/O failed ({error})"),
        Lang::Ja => format!("見積もりコマンドの入出力に失敗しました（{error}）"),
    }
}

pub(crate) fn point_suggest_start_error(lang: Lang, program: &str, error: &std::io::Error) -> String {
    match (lang, error.kind()) {
        (Lang::En, std::io::ErrorKind::NotFound) => format!("Estimator command not found ({program})"),
        (Lang::Ja, std::io::ErrorKind::NotFound) => format!("見積もりコマンドが見つかりません（{program}）"),
        (Lang::En, _) => format!("Cannot start estimator command {program} ({error})"),
        (Lang::Ja, _) => format!("見積もりコマンド {program} を起動できません（{error}）"),
    }
}

pub(crate) fn point_suggest_exit(lang: Lang, status: std::process::ExitStatus) -> String {
    match lang {
        Lang::En => format!("Estimator exited unsuccessfully ({status})"),
        Lang::Ja => format!("見積もりコマンドが異常終了しました（{status}）"),
    }
}

pub(crate) fn point_suggest_timeout(lang: Lang, seconds: u32) -> String {
    match lang {
        Lang::En => format!("Estimator timed out after {seconds} s"),
        Lang::Ja => format!("見積もりコマンドが {seconds} 秒でタイムアウトしました"),
    }
}

pub(crate) fn point_suggest_cancelled(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Estimation cancelled",
        Lang::Ja => "見積もりを取り消しました",
    }
}

pub(crate) const POINT_SUGGEST_CLI_HELP: &str = "Propose story points and write the estimates you approve. Issue titles, descriptions, and parent and sibling titles are sent externally through the configured estimator command (Claude Code by default) only when you run this command with external estimation enabled. Use --no-estimate for child totals and rules only.\n\n課題の題名・説明，親と兄弟の課題の題名は，このコマンドで見積もりを依頼したときだけ，設定した外部コマンド（既定は Claude Code）を通じて外部へ送られます．";

pub(crate) const CONFIG_CLI_HELP: &str = concat!(
    "Read or change configuration. Create keys are create.default_start (today | +Nd | none), ",
    "create.default_due (+Nd | none), and create.templates.<TYPE> (Markdown). ",
    "transition.set_start_date and points.sum_children are Boolean and default to false. ",
    "These settings and points.suggest.external, model, and timeout_seconds resolve by ledger, ",
    "shared configuration, then built-in default. Use --ledger to target local/config.toml. ",
    "Set points.suggest.command (TOML string array), guide_file, and guide_heading in the shared config.toml. ",
    "Use config unset --ledger to remove legacy ledger values for those keys.\n\n",
    "台帳固有の設定は --ledger で指定します．points.suggest.command（TOML の文字列配列），",
    "guide_file，guide_heading は共有の config.toml に書いてください．",
    "台帳側の古い値は config unset --ledger で削除できます．"
);

pub(crate) const SPRINT_UNLINK_FORCE_HELP: &str = "Discard pending creation that blocks unlinking / 作成予定を取り消して組から外す";
pub(crate) const SPRINT_GROUPS_ALL_HELP: &str = "Include groups whose sprints have all closed / すべてのスプリントが終了した組も表示する";

pub(crate) fn point_suggest_values(current: Option<f64>, points: Option<f64>) -> String {
    let value = |point: Option<f64>| point.map_or_else(|| "–".to_owned(), crate::text::format_points);
    format!("{} → {}", value(current), value(points))
}

pub(crate) fn point_suggest_source(
    lang: Lang,
    source: crate::store::points::suggest::Source,
    status: crate::store::points::suggest::Status,
) -> String {
    use crate::store::points::suggest::{Source, Status};
    let source = match (lang, source) {
        (Lang::En, Source::Children) => "children",
        (Lang::En, Source::Rule) => "rule",
        (Lang::En, Source::Estimate) => "estimate",
        (Lang::Ja, Source::Children) => "子の合計",
        (Lang::Ja, Source::Rule) => "規則",
        (Lang::Ja, Source::Estimate) => "見積もり",
    };
    let status = match (lang, status) {
        (Lang::En, Status::Applied) => "applied",
        (Lang::En, Status::Skipped) => "skipped",
        (Lang::En, Status::Failed) => "failed",
        (Lang::Ja, Status::Applied) => "適用",
        (Lang::Ja, Status::Skipped) => "見送り",
        (Lang::Ja, Status::Failed) => "失敗",
        _ => return source.to_owned(),
    };
    format!("{source} / {status}")
}

pub(crate) fn point_suggest_sending(lang: Lang, count: usize) -> String {
    match lang {
        Lang::En => format!("Sending {count} issue(s) to the point estimator"),
        Lang::Ja => format!("{count} 件を Point の見積もりコマンドに送ります"),
    }
}

pub(crate) fn point_suggest_existing(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Skipped because the issue already has points",
        Lang::Ja => "Point があるので飛ばした",
    }
}

pub(crate) fn point_suggest_select(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Write rows (e.g. 1,3-5, a = all, Enter = none): ",
        Lang::Ja => "書き込む番号（例 1,3-5，a = すべて，Enter = 何もしない）: ",
    }
}

pub(crate) fn point_suggest_selection_invalid(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Enter row numbers or ranges, or a for all",
        Lang::Ja => "一覧の番号，範囲，または a を入力してください",
    }
}

pub(crate) fn point_suggest_empty(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "No point suggestions",
        Lang::Ja => "Point の提案はありません",
    }
}

pub(crate) fn point_suggest_applied(lang: Lang, applied: usize, skipped: usize) -> String {
    match lang {
        Lang::En => format!("Wrote {applied} · skipped {skipped}"),
        Lang::Ja => format!("{applied} 件を書き込み，{skipped} 件を見送りました"),
    }
}

pub(crate) fn tui_point_suggest_running(lang: Lang, count: usize) -> String {
    match lang {
        Lang::En => format!("Estimating points for {count} issue(s)"),
        Lang::Ja => format!("{count} 件を見積もり中"),
    }
}

pub(crate) fn tui_point_suggest_busy(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Point estimation is already running",
        Lang::Ja => "Point の見積もりを実行中です",
    }
}

pub(crate) fn tui_point_suggest_ready(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Point suggestions are ready. Open with :points suggest",
        Lang::Ja => "見積もりが届いた．:points suggest で開く",
    }
}

pub(crate) fn tui_point_suggest_other_ledger(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Point suggestions are ready in another ledger",
        Lang::Ja => "別の台帳の見積もりが届きました",
    }
}

pub(crate) fn tui_point_suggest_worker_error(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Point estimator stopped before returning a report",
        Lang::Ja => "見積もり結果を受け取る前に処理が終了しました",
    }
}

pub(crate) fn tui_point_suggest_usage(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Use :points suggest or :points suggest all",
        Lang::Ja => ":points suggest または :points suggest all を使ってください",
    }
}

pub(crate) struct PointSuggestionLabels {
    pub title: &'static str,
    pub key: &'static str,
    pub values: &'static str,
    pub summary: &'static str,
    pub reason: &'static str,
    pub edit: &'static str,
    pub edit_hint: &'static str,
    pub detail_hint: &'static str,
    pub hint: &'static str,
    pub failed: &'static str,
}

pub(crate) fn point_suggestion_labels(lang: Lang) -> PointSuggestionLabels {
    match lang {
        Lang::En => PointSuggestionLabels {
            title: "Point suggestions",
            key: "Key",
            values: "Now → Proposal",
            summary: "Summary",
            reason: "Reason",
            edit: "Points",
            edit_hint: "Enter keep edit  Esc undo edit",
            detail_hint: "Ctrl+u/d scroll details",
            hint: "Space mark  a all  e edit  Enter write  Esc close",
            failed: "Failed",
        },
        Lang::Ja => PointSuggestionLabels {
            title: "Point の提案",
            key: "キー",
            values: "今の値 → 案",
            summary: "題名",
            reason: "理由",
            edit: "Point",
            edit_hint: "Enter 確定  Esc 編集取消",
            detail_hint: "Ctrl+u/d 詳細をスクロール",
            hint: "Space 印  a 全件  e 編集  Enter 書込  Esc 閉じる",
            failed: "失敗",
        },
    }
}

pub(crate) enum SprintGroupMessage<'a> {
    InvalidFile(&'a Path, &'a str),
    InvalidMembers,
    DuplicateUid,
    InvalidPlan,
    BadReference(&'a str),
    BadNumber(&'a str),
    BadStoreProject(&'a str),
    DistinctStores,
    ProjectRequired(&'a str),
    Unavailable,
    Unregistered(&'a str),
    SameLedger,
    BelongsToOtherGroup,
    NoGroup,
    PendingCreation,
    CarryOverGroup,
    CarryOverRef,
    PreflightStopped,
    SprintReferenceRequired,
    ConflictingSelectors,
    LocalGoal,
    OtherSidesUnchanged,
    Mismatch,
    Candidate,
    Group,
    NoGroups,
    Already,
    Applied,
    Failed,
    DeleteCount(usize),
    DeletedCount(usize),
    CreationPending,
    ConfirmDelete,
    LinkPeriod,
}

pub(crate) fn sprint_group_message(lang: Lang, message: SprintGroupMessage<'_>) -> String {
    use SprintGroupMessage::*;
    match (lang, message) {
        (Lang::En, InvalidFile(path, reason)) => format!("Invalid {}: {reason}", path.display()),
        (Lang::Ja, InvalidFile(path, reason)) => format!("{} を読み込めません（{reason}）", path.display()),
        (Lang::En, InvalidMembers) => "Invalid sprint group members".into(),
        (Lang::Ja, InvalidMembers) => "組に属するスプリントの記録が不正です".into(),
        (Lang::En, DuplicateUid) => "A sprint UID appears in multiple groups".into(),
        (Lang::Ja, DuplicateUid) => "同じスプリントの UID が複数の組にあります".into(),
        (Lang::En, InvalidPlan) => "Invalid planned sprint creation".into(),
        (Lang::Ja, InvalidPlan) => "スプリントの作成予定が不正です".into(),
        (Lang::En, BadNumber(value)) => format!("Invalid sprint number {value}"),
        (Lang::Ja, BadNumber(value)) => format!("スプリントの番号 {value} が不正です"),
        (Lang::En, BadReference(value)) => format!("Invalid sprint reference {value}; use <store>:<id>"),
        (Lang::Ja, BadReference(value)) => format!("スプリントの指定 {value} が不正です．<台帳名>:<番号> で指定してください"),
        (Lang::En, BadStoreProject(value)) => format!("Invalid ledger and project {value}; use <store>[:<project>]"),
        (Lang::Ja, BadStoreProject(value)) => format!("台帳とプロジェクトの指定 {value} が不正です．<台帳名>[:<プロジェクト>] で指定してください"),
        (Lang::En, DistinctStores) => "Specify at least two distinct ledgers".into(),
        (Lang::Ja, DistinctStores) => "異なる台帳を 2 つ以上指定してください".into(),
        (Lang::En, ProjectRequired(store)) => format!("Specify the project for {store} as {store}:PROJECT"),
        (Lang::Ja, ProjectRequired(store)) => format!("{store}:PROJECT の形式で {store} のプロジェクトを指定してください"),
        (Lang::En, Unavailable) => "Unavailable".into(),
        (Lang::Ja, Unavailable) => "利用できない".into(),
        (Lang::En, Unregistered(store)) => format!("Ledger {store} is not registered"),
        (Lang::Ja, Unregistered(store)) => format!("台帳 {store} は登録されていません"),
        (Lang::En, SameLedger) => "The names refer to the same ledger".into(),
        (Lang::Ja, SameLedger) => "指定した名前が同じ台帳を指しています".into(),
        (Lang::En, BelongsToOtherGroup) => "A sprint already belongs to a different group".into(),
        (Lang::Ja, BelongsToOtherGroup) => "別の組に属するスプリントがあります".into(),
        (Lang::En, NoGroup) => "This sprint does not belong to a group".into(),
        (Lang::Ja, NoGroup) => "このスプリントは組に属していません".into(),
        (Lang::En, PendingCreation) => "Retry the pending creation, or use sprint unlink <store>:<id> --force to discard it".into(),
        (Lang::Ja, PendingCreation) => "作成途中の操作をやり直すか，sprint unlink <台帳名>:<番号> --force で作成予定を取り消してください".into(),
        (Lang::En, CarryOverGroup) => "The carry-over group must have a sprint in every source ledger".into(),
        (Lang::Ja, CarryOverGroup) => "移し先の組には移し元の全台帳のスプリントが必要です".into(),
        (Lang::En, CarryOverRef) => "Use new, backlog, or a carry-over sprint in the source ledger's group operation".into(),
        (Lang::Ja, CarryOverRef) => "移し先には new，backlog，または移し元の台帳のスプリントを指定してください".into(),
        (Lang::En, PreflightStopped) => "An error in another ledger halted the operation before writing".into(),
        (Lang::Ja, PreflightStopped) => "別の台帳の検査でエラーが発生したため，書き込みを中止しました".into(),
        (Lang::En, SprintReferenceRequired) => "Use <store>:<id> for a linked sprint operation".into(),
        (Lang::Ja, SprintReferenceRequired) => "組の操作では <台帳名>:<番号> で指定してください".into(),
        (Lang::En, ConflictingSelectors) => "This command selects ledgers by name and cannot be used with --db or --store".into(),
        (Lang::Ja, ConflictingSelectors) => "この操作では台帳を名前で指定します．--db や --store は併用できません".into(),
        (Lang::En, LocalGoal) => "Set the goal in each ledger with sprint edit".into(),
        (Lang::Ja, LocalGoal) => "ゴールは台帳ごとに sprint edit で設定してください".into(),
        (Lang::En, OtherSidesUnchanged) => "Other sides were not changed".into(),
        (Lang::Ja, OtherSidesUnchanged) => "ほかの側は変えていない".into(),
        (Lang::En, Mismatch) => "Sprint fields differ".into(),
        (Lang::Ja, Mismatch) => "スプリントの項目に食い違いがあります".into(),
        (Lang::En, Candidate) => "Candidate".into(),
        (Lang::Ja, Candidate) => "候補".into(),
        (Lang::En, Group) => "Group".into(),
        (Lang::Ja, Group) => "組".into(),
        (Lang::En, NoGroups) => "No sprint groups or candidates".into(),
        (Lang::Ja, NoGroups) => "組や候補はありません".into(),
        (Lang::En, Already) => "Already done".into(),
        (Lang::Ja, Already) => "実施済み".into(),
        (Lang::En, Applied) => "Applied".into(),
        (Lang::Ja, Applied) => "実施".into(),
        (Lang::En, Failed) => "Failed".into(),
        (Lang::Ja, Failed) => "失敗".into(),
        (Lang::En, DeleteCount(count)) => format!("{count} issue(s) would return to the backlog"),
        (Lang::Ja, DeleteCount(count)) => format!("{count} 件の課題がバックログに戻ります"),
        (Lang::En, DeletedCount(count)) => format!("{count} issue(s) returned to the backlog"),
        (Lang::Ja, DeletedCount(count)) => format!("{count} 件の課題がバックログに戻りました"),
        (Lang::En, CreationPending) => "Creation pending".into(),
        (Lang::Ja, CreationPending) => "作成予定".into(),
        (Lang::En, LinkPeriod) => "The sprint to link must be unfinished and have the same dates".into(),
        (Lang::Ja, LinkPeriod) => "追加する側は未終了で，元のスプリントと期間が同じ必要があります".into(),
        (Lang::En, ConfirmDelete) => "Use --yes to confirm deletion".into(),
        (Lang::Ja, ConfirmDelete) => "--yes を付けて削除を確定してください".into(),
    }
}

pub(crate) enum LedgerSprintText<'a> {
    MissingSide,
    MissingVelocity,
    NoSprint,
    Moved(usize),
    Unavailable,
    SharedFields,
    ChooseLedgers,
    ChooseScope,
    CarryToNewGroup(&'a str, Option<&'a str>, Option<&'a str>),
    CarryToGroup(&'a str, Option<&'a str>, Option<&'a str>),
    CarryOverChanged,
    WholeGroup,
    ThisLedger,
    Link,
    LinkCreate,
    LinkConfirm,
    LinkStart,
    UnlinkConfirm,
    DeleteChoose,
    Confirm,
    Cancel,
    Retry,
    CloseResult,
    ScrollResult,
    Already,
    Applied,
    NoLinkTarget,
    NoDeleteTarget,
    Goal(&'a str),
}

pub(crate) fn ledger_sprint_text(lang: Lang, text: LedgerSprintText<'_>) -> String {
    use LedgerSprintText::*;
    match (lang, text) {
        (Lang::En, MissingSide) => "No side in this ledger. Use :sprint link.".into(),
        (Lang::Ja, MissingSide) => "この台帳に側がありません．:sprint link で追加できます．".into(),
        (Lang::En, MissingVelocity) => "No velocity".into(),
        (Lang::Ja, MissingVelocity) => "velocity 未計測".into(),
        (Lang::En, NoSprint) => "No sprint selected. Use :sprint new.".into(),
        (Lang::Ja, NoSprint) => "スプリントが選択されていません．:sprint new で作成できます．".into(),
        (Lang::En, Moved(count)) => format!("Moved {count} issues"),
        (Lang::Ja, Moved(count)) => format!("{count} 件移動しました"),
        (Lang::En, Unavailable) => "Unavailable".into(),
        (Lang::Ja, Unavailable) => "利用不可".into(),
        (Lang::En, SharedFields) => "Write the name and dates to all selected ledgers".into(),
        (Lang::Ja, SharedFields) => "名前と期間を選んだすべての台帳に書き込みます".into(),
        (Lang::En, ChooseLedgers) => "Ledgers (Space to select)".into(),
        (Lang::Ja, ChooseLedgers) => "台帳（Space で選択）".into(),
        (Lang::En, CarryToNewGroup(name, start, end)) => {
            format!("New group {name} ({} – {})", start.unwrap_or("—"), end.unwrap_or("—"))
        }
        (Lang::Ja, CarryToNewGroup(name, start, end)) => {
            format!("次の組 {name}（{} 〜 {}）を作って移す", start.unwrap_or("—"), end.unwrap_or("—"))
        }
        (Lang::En, CarryToGroup(name, start, end)) => format!("{name} ({} – {})", start.unwrap_or("—"), end.unwrap_or("—")),
        (Lang::Ja, CarryToGroup(name, start, end)) => format!("{name}（{} 〜 {}）", start.unwrap_or("—"), end.unwrap_or("—")),
        (Lang::En, CarryOverChanged) => "The group or dates changed. Choose a carry-over option again.".into(),
        (Lang::Ja, CarryOverChanged) => "組または期間が変わりました．移し先を選び直してください．".into(),
        (Lang::En, ChooseScope) => "Apply to which ledgers?".into(),
        (Lang::Ja, ChooseScope) => "どの台帳に適用しますか？".into(),
        (Lang::En, WholeGroup) => "All sides".into(),
        (Lang::Ja, WholeGroup) => "両方（すべての側）".into(),
        (Lang::En, ThisLedger) => "This ledger only".into(),
        (Lang::Ja, ThisLedger) => "この台帳だけ".into(),
        (Lang::En, Link) => "Link a sprint".into(),
        (Lang::Ja, Link) => "スプリントを組にする".into(),
        (Lang::En, LinkCreate) => "Create with the same name and dates".into(),
        (Lang::Ja, LinkCreate) => "同じ名前と期間で作る".into(),
        (Lang::En, LinkConfirm) => "Link these sprint sides?".into(),
        (Lang::Ja, LinkConfirm) => "このスプリントを組にしますか？".into(),
        (Lang::En, LinkStart) => "Start the added side?".into(),
        (Lang::Ja, LinkStart) => "足した側も開始しますか？".into(),
        (Lang::En, UnlinkConfirm) => "Unlink these sprints? The sprints will be kept.".into(),
        (Lang::Ja, UnlinkConfirm) => "組を解きますか？ スプリントは残ります．".into(),
        (Lang::En, DeleteChoose) => "Select ledgers to delete from (Space), then press Enter to confirm".into(),
        (Lang::Ja, DeleteChoose) => "削除する台帳を Space で選び，Enter で確認へ進みます".into(),
        (Lang::En, Confirm) => "Confirm".into(),
        (Lang::Ja, Confirm) => "実行する".into(),
        (Lang::En, Cancel) => "Cancel".into(),
        (Lang::Ja, Cancel) => "キャンセル".into(),
        (Lang::En, Retry) => "Enter to retry · Esc to close".into(),
        (Lang::Ja, Retry) => "Enter で再試行 · Esc で閉じる".into(),
        (Lang::En, CloseResult) => "Esc to close".into(),
        (Lang::Ja, CloseResult) => "Esc で閉じる".into(),
        (Lang::En, ScrollResult) => "↑↓ to scroll".into(),
        (Lang::Ja, ScrollResult) => "↑↓ でスクロール".into(),
        (Lang::En, Already) => "already applied".into(),
        (Lang::Ja, Already) => "適用済み".into(),
        (Lang::En, Applied) => "applied".into(),
        (Lang::Ja, Applied) => "適用しました".into(),
        (Lang::En, NoLinkTarget) => "No other ledger can be linked".into(),
        (Lang::Ja, NoLinkTarget) => "追加できる台帳がありません".into(),
        (Lang::En, NoDeleteTarget) => "Select at least one ledger".into(),
        (Lang::Ja, NoDeleteTarget) => "台帳を 1 つ以上選んでください".into(),
        (Lang::En, Goal(name)) => format!("{name} goal"),
        (Lang::Ja, Goal(name)) => format!("{name} のゴール"),
    }
}
