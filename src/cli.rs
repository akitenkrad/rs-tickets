//! Command-line argument definitions.

use std::fmt::Write as _;
use std::path::PathBuf;

use clap::{ArgGroup, Args, CommandFactory, Parser, Subcommand};

use crate::build_info;
use crate::i18n::Lang;
use term_graphics::graphics::GraphicsPreference;

#[derive(Debug, Parser)]
#[command(name = "rs-tickets", version = build_info::short_version())]
pub struct Cli {
    /// SQLite database path (a single file that does not sync).
    #[arg(long, global = true)]
    pub db: Option<PathBuf>,

    /// Ledger to open, by its name in stores.toml.
    #[arg(long, global = true)]
    pub store: Option<String>,

    /// Emit machine-readable JSON.
    #[arg(long, global = true)]
    pub json: bool,

    /// Display language.
    #[arg(long, default_value = "en", global = true)]
    pub lang: Lang,

    /// Name recorded for write operations.
    #[arg(long, default_value = "cli", global = true)]
    pub actor: String,

    #[command(subcommand)]
    pub command: Command,
}

const HELP_GROUPS: &[(&str, &[&str])] = &[
    (
        "Issues",
        &[
            "create",
            "duplicate",
            "show",
            "edit",
            "transition",
            "transitions",
            "comment",
            "link",
            "unlink",
        ],
    ),
    ("Find and report", &["tui", "list", "pick", "view", "stats", "render", "log"]),
    ("Planning", &["sprint", "recur", "points"]),
    ("Obsidian notes", &["notes", "open"]),
    ("Project setup", &["project", "status", "priority", "workflow"]),
    ("Data", &["import", "export", "restore", "backup", "snapshot", "doctor"]),
    ("Ledgers and configuration", &["store", "sync", "config"]),
];

impl Cli {
    /// Supplies the grouped command list while keeping clap's usage, options and help dispatch.
    pub fn command_with_help() -> clap::Command {
        let mut command = Self::command();
        command.build(); // Includes clap's generated `help` command and its description.
        let heading = command.get_styles().get_header();
        let literal = command.get_styles().get_literal();
        let width = command.get_subcommands().map(|subcommand| subcommand.get_name().len()).max().unwrap_or(0);
        let mut list = format!("{heading}Commands:{heading:#}\n");
        for (title, names) in HELP_GROUPS {
            let _ = writeln!(list, "  {heading}{title}:{heading:#}");
            for name in *names {
                let subcommand = command.find_subcommand(name).expect("registered help subcommand");
                let about = subcommand.get_about().unwrap_or_default().ansi();
                let _ = writeln!(
                    list,
                    "    {literal}{name}{literal:#}{:padding$}  {about}",
                    "",
                    padding = width - name.len()
                );
            }
            list.push('\n');
        }
        let help = command.find_subcommand("help").expect("clap help subcommand");
        let about = help.get_about().unwrap_or_default();
        let _ = write!(
            list,
            "  {literal}help{literal:#}{:padding$}  {}",
            "",
            about.ansi(),
            padding = width - "help".len()
        );
        let template = format!("{{about-with-newline}}{{usage-heading}} {{usage}}\n\n{{before-help}}{heading}Options:{heading:#}\n{{options}}");
        command.before_help(list).help_template(template)
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check the database schema and integrity.
    Doctor,
    /// Manage projects and their issue configuration.
    Project(ProjectArgs),
    /// Add a new issue.
    Create(CreateArgs),
    /// Duplicate an issue in its project.
    Duplicate(DuplicateArgs),
    /// Show one issue.
    Show {
        key: String,
        #[arg(long)]
        comments: bool,
        #[arg(long)]
        history: bool,
    },
    /// Edit an issue.
    Edit(EditArgs),
    /// Manage story point rules and recalculate parent totals.
    Points(PointsArgs),
    /// List transitions available for an issue.
    Transitions { key: String },
    /// Move an issue to another status.
    Transition {
        key: String,
        status: String,
        #[arg(long)]
        if_version: Option<i64>,
    },
    /// Add a comment to an issue.
    Comment(CommentArgs),
    /// Add an issue link.
    Link(LinkArgs),
    /// Remove an issue link.
    Unlink(LinkArgs),
    /// List recent write operations, newest first.
    Log(LogArgs),
    /// Manage project statuses.
    Status(StatusArgs),
    /// Manage project priorities.
    Priority(PriorityArgs),
    /// Manage allowed workflow transitions.
    Workflow(WorkflowArgs),
    /// List issues matching a JQL query.
    List(ListArgs),
    /// Manage named issue-list views.
    View(ViewArgs),
    /// Summarize issues matching a JQL query.
    Stats(StatsArgs),
    /// Find issues quickly by key or summary.
    Pick(PickArgs),
    /// Export every database table as deterministic JSON Lines.
    Export(ExportArgs),
    /// Restore a deterministic export into an empty database.
    Restore { directory: PathBuf },
    /// Create and rotate an online database backup and JSON Lines export.
    Backup(BackupArgs),
    /// Import issues from files, a ledger's inbox, or Jira Cloud.
    Import(ImportArgs),
    /// Manage project sprints.
    Sprint(SprintArgs),
    /// List Obsidian notes linked to an issue.
    Notes { key: String },
    /// Open an Obsidian note linked to an issue.
    Open {
        key: String,
        #[arg(default_value_t = 1)]
        number: usize,
        #[arg(long)]
        print: bool,
    },
    /// Manage recurring issue rules.
    Recur(RecurArgs),
    /// Write a deterministic dashboard snapshot.
    Snapshot(SnapshotArgs),
    /// Open the interactive issue browser.
    Tui(TuiArgs),
    /// Write a chart as a PNG image.
    Render(RenderArgs),
    /// Manage ledgers (synchronized stores).
    Store(StoreArgs),
    /// Synchronize a ledger through git, or check or rebuild its database from its operation log.
    Sync(SyncArgs),
    /// Read or change configuration, including create defaults, transition behavior, and points.
    ///
    /// create.*, transition.*, points.sum_children, and points.suggest.* resolve each value in this order: this ledger, shared, built-in default.
    #[command(
        long_about = "Read or change configuration. Create keys are create.default_start (today | +Nd | none), create.default_due (+Nd | none), and create.templates.<TYPE> (Markdown). transition.set_start_date (true | false, default false) sets Start to today when an issue moves to an in-progress status. points.sum_children (true | false, default false) maintains direct child point totals. The scalar points.suggest.* keys are model, guide_file, guide_heading, and timeout_seconds. Each of these values resolves independently in this order: this ledger, shared, built-in default. Use --ledger on get/set/unset to target this ledger's local/config.toml; without it, set and unset target the shared config.toml."
    )]
    Config(ConfigArgs),
}

#[derive(Debug, Args)]
#[command(
    long_about = "Read or change configuration. Create keys are create.default_start (today | +Nd | none), create.default_due (+Nd | none), and create.templates.<TYPE> (Markdown). transition.set_start_date (true | false, default false) sets Start to today when an issue moves to an in-progress status. points.sum_children (true | false, default false) maintains direct child point totals. The scalar points.suggest.* keys are model, guide_file, guide_heading, and timeout_seconds. Each of these values resolves independently in this order: this ledger, shared, built-in default. Use --ledger on get/set/unset to target this ledger's local/config.toml; without it, set and unset target the shared config.toml."
)]
pub struct ConfigArgs {
    #[command(subcommand)]
    pub command: ConfigCommand,
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Print a documented snapshot.*, sync.*, tui.*, create.*, transition.*, points.sum_children, or points.suggest.* setting and its source file.
    Get {
        /// Read the raw create.*, transition.*, points.sum_children, or points.suggest.* value in this ledger's local/config.toml.
        #[arg(long)]
        ledger: bool,
        key: String,
    },
    /// Change a setting. create.default_start accepts today, +Nd, or none; default_due accepts +Nd or none;
    /// transition.set_start_date and points.sum_children accept true or false.
    #[command(
        long_about = "Set KEY to VALUE. Create keys are create.default_start (today | +Nd | none), create.default_due (+Nd | none), and create.templates.<TYPE> (Markdown). transition.set_start_date (true | false, default false) sets Start to today when an issue moves to an in-progress status. points.sum_children (true | false, default false) maintains direct child point totals. The scalar points.suggest.* keys are model, guide_file, guide_heading, and timeout_seconds. These values resolve per item in this order: this ledger, shared, built-in default. The shared config is written by default; --ledger writes this ledger's local/config.toml."
    )]
    Set {
        /// Write create.*, transition.*, points.sum_children, or points.suggest.* to this ledger's local/config.toml instead of the shared config.toml.
        #[arg(long)]
        ledger: bool,
        key: String,
        value: String,
    },
    /// Remove a setting, so that its default applies.
    Unset {
        /// Remove create.*, transition.*, points.sum_children, or points.suggest.* from this ledger's local/config.toml, revealing the shared value.
        #[arg(long)]
        ledger: bool,
        key: String,
    },
}

#[derive(Debug, Args)]
pub struct PointsArgs {
    #[command(subcommand)]
    pub command: PointsCommand,
}

#[derive(Debug, Subcommand)]
pub enum PointsCommand {
    /// List or change the story point rules in this ledger's configuration.
    Rules {
        #[command(subcommand)]
        command: Option<PointRulesCommand>,
    },
    /// Propose story points and write the estimates you approve.
    #[command(long_about = crate::i18n::POINT_SUGGEST_CLI_HELP)]
    Suggest(SuggestPointsArgs),
    /// List hierarchy-0 parents whose points differ from their direct children's total.
    Recalc {
        keys: Vec<String>,
        #[arg(long)]
        project: Option<String>,
        /// Write the recalculated totals.
        #[arg(long)]
        apply: bool,
    },
}

#[derive(Debug, Args)]
pub struct SuggestPointsArgs {
    pub keys: Vec<String>,
    #[arg(long)]
    pub project: Option<String>,
    #[arg(long)]
    pub limit: Option<usize>,
    /// Use child totals and rules only.
    #[arg(long)]
    pub no_estimate: bool,
    /// Apply suggestions to issues without points without prompting.
    #[arg(long)]
    pub yes: bool,
}

#[derive(Debug, Subcommand)]
pub enum PointRulesCommand {
    /// Append a rule. Supply at least one condition.
    Add {
        #[arg(long)]
        parent: Option<String>,
        #[arg(long = "type")]
        issue_type: Option<String>,
        #[arg(long)]
        summary: Option<String>,
        #[arg(long, allow_hyphen_values = true)]
        points: f64,
    },
    /// Remove a rule by its one-based number.
    Remove { number: usize },
}

#[derive(Debug, Args)]
pub struct StoreArgs {
    #[command(subcommand)]
    pub command: StoreCommand,
}

#[derive(Debug, Subcommand)]
pub enum StoreCommand {
    /// Create a ledger, optionally from an existing database (which is only read).
    Init {
        /// Ledger name: [a-z][a-z0-9-]*.
        name: String,
        /// Existing database whose whole state becomes the ledger's genesis.
        #[arg(long)]
        from: Option<PathBuf>,
        /// git remote (for example a private GitHub repository) to push the ledger to.
        #[arg(long)]
        remote: Option<String>,
    },
    /// Clone an existing ledger from its git remote and build its database.
    Clone {
        /// Ledger name: [a-z][a-z0-9-]*.
        name: String,
        /// git URL of the ledger's repository.
        url: String,
    },
    /// List the registered ledgers, marking the current one and how it was chosen.
    List,
    /// Make a registered ledger the default.
    Default {
        /// Ledger name.
        name: String,
    },
    /// Remove a ledger from stores.toml. Its directory is kept.
    Remove {
        /// Ledger name.
        name: String,
    },
    /// Show the ledger chosen in the current directory, and why.
    Which,
}

/// Without a subcommand, `sync` synchronizes the ledger with its remote: commit, fetch, merge,
/// apply, push.
#[derive(Debug, Args)]
pub struct SyncArgs {
    #[command(subcommand)]
    pub command: Option<SyncCommand>,

    /// Run as the background sync started by a write (prints nothing).
    #[arg(long, hide = true)]
    pub background: bool,

    /// Import the ledger inbox before syncing (used by the TUI at start-up and on ledger switch).
    #[arg(long, hide = true, requires = "background")]
    pub import_inbox: bool,
}

#[derive(Debug, Subcommand)]
pub enum SyncCommand {
    /// Show unpushed commits, the last success and failure, and the known replicas.
    Status,
    /// Rebuild a temporary database from the operation log and compare it with the local one.
    Verify,
    /// Replace the local database with one rebuilt from the operation log.
    Rebuild,
}

#[derive(Debug, Args)]
pub struct RecurArgs {
    #[command(subcommand)]
    pub command: RecurCommand,
}

#[derive(Debug, Subcommand)]
pub enum RecurCommand {
    /// Add a recurrence rule.
    Add(RecurAddArgs),
    /// List recurrence rules.
    List {
        #[arg(long)]
        project: Option<String>,
    },
    /// Show a recurrence rule and five upcoming occurrences.
    Show {
        #[arg(long)]
        project: String,
        name: String,
    },
    /// Edit a recurrence rule. Existing issues are not changed.
    Edit(RecurEditArgs),
    /// Pause a recurrence rule.
    Pause {
        #[arg(long)]
        project: String,
        name: String,
    },
    /// Resume a recurrence rule.
    Resume {
        #[arg(long)]
        project: String,
        name: String,
    },
    /// Remove a recurrence rule while keeping its issues.
    Remove {
        #[arg(long)]
        project: String,
        name: String,
        #[arg(long)]
        yes: bool,
    },
    /// Create due recurring issue occurrences.
    Run {
        #[arg(long)]
        today: Option<String>,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        rule: Option<String>,
    },
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("recur_description_source").args(["description", "description_file"]).multiple(false)))]
pub struct RecurAddArgs {
    #[arg(long)]
    pub project: String,
    pub name: String,
    #[arg(long)]
    pub summary: String,
    #[arg(long = "type")]
    pub issue_type: String,
    #[arg(long)]
    pub parent: Option<String>,
    #[arg(long)]
    pub priority: Option<String>,
    #[arg(long)]
    pub label: Vec<String>,
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long)]
    pub description_file: Option<PathBuf>,
    #[arg(long)]
    pub points: Option<f64>,
    #[arg(long = "every", value_parser = ["daily", "weekly", "monthly"])]
    pub frequency: String,
    #[arg(long, default_value_t = 1)]
    pub interval: i64,
    #[arg(long)]
    pub weekday: Option<String>,
    #[arg(long)]
    pub month_day: Option<u32>,
    #[arg(long)]
    pub duration: Option<i64>,
    #[arg(long = "from")]
    pub first_date: String,
    #[arg(long)]
    pub until: Option<String>,
    #[arg(long, default_value_t = 14)]
    pub horizon: i64,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("recur_edit_description_source").args(["description", "description_file"]).multiple(false)))]
pub struct RecurEditArgs {
    #[arg(long)]
    pub project: String,
    pub name: String,
    #[arg(long)]
    pub summary: Option<String>,
    #[arg(long = "type")]
    pub issue_type: Option<String>,
    #[arg(long)]
    pub parent: Option<String>,
    #[arg(long)]
    pub priority: Option<String>,
    #[arg(long)]
    pub label: Vec<String>,
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long)]
    pub description_file: Option<PathBuf>,
    #[arg(long)]
    pub points: Option<f64>,
    #[arg(long = "every", value_parser = ["daily", "weekly", "monthly"])]
    pub frequency: Option<String>,
    #[arg(long)]
    pub interval: Option<i64>,
    #[arg(long)]
    pub weekday: Option<String>,
    #[arg(long)]
    pub month_day: Option<u32>,
    #[arg(long)]
    pub duration: Option<i64>,
    #[arg(long = "from")]
    pub first_date: Option<String>,
    #[arg(long)]
    pub until: Option<String>,
    #[arg(long)]
    pub horizon: Option<i64>,
}

#[derive(Debug, Args)]
pub struct LogArgs {
    /// Maximum number of operations shown.
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    /// Also list the genesis records written when the ledger was made from a database.
    #[arg(long)]
    pub include_genesis: bool,
}

#[derive(Debug, Args)]
pub struct RenderArgs {
    #[command(subcommand)]
    pub command: RenderCommand,
}

#[derive(Debug, Subcommand)]
pub enum RenderCommand {
    /// Render a WBS Gantt chart.
    Wbs {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value = "")]
        jql: String,
        #[arg(long, requires = "to", conflicts_with = "all")]
        from: Option<String>,
        #[arg(long, requires = "from", conflicts_with = "all")]
        to: Option<String>,
        #[arg(long)]
        all: bool,
        #[arg(long, default_value_t = 1200)]
        width: u32,
    },
    /// Render a sprint burndown chart.
    Burndown {
        id: i64,
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 960)]
        width: u32,
    },
}

#[derive(Debug, Args)]
pub struct TuiArgs {
    #[arg(long)]
    pub jql: Option<String>,
    #[arg(long, default_value = "auto")]
    pub graphics: GraphicsPreference,
}

#[derive(Debug, Args)]
pub struct SnapshotArgs {
    #[arg(long)]
    pub out: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct SprintArgs {
    #[command(subcommand)]
    pub command: SprintCommand,
}

#[derive(Debug, Subcommand)]
pub enum SprintCommand {
    /// List project sprints.
    List {
        #[arg(long)]
        project: String,
        #[arg(long, value_parser = ["future", "active", "closed"])]
        state: Vec<String>,
    },
    /// Show one sprint.
    Show {
        id: i64,
        #[arg(long)]
        issues: bool,
    },
    /// Create a future sprint.
    Create {
        #[arg(long)]
        project: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        start: Option<String>,
        #[arg(long)]
        end: Option<String>,
        #[arg(long)]
        goal: Option<String>,
    },
    /// Edit a future or active sprint.
    Edit(SprintEditArgs),
    /// Start a future sprint.
    Start { id: i64 },
    /// Complete an active sprint.
    Complete {
        id: i64,
        #[arg(long)]
        carry_over: String,
    },
    /// Delete a future or active sprint.
    Delete {
        id: i64,
        #[arg(long)]
        yes: bool,
    },
    /// Add level-zero issues to a sprint.
    Add {
        id: i64,
        #[arg(required = true, num_args = 1..)]
        keys: Vec<String>,
    },
    /// Remove level-zero issues from their open sprint.
    Remove {
        #[arg(required = true, num_args = 1..)]
        keys: Vec<String>,
    },
    /// Reconstruct daily sprint progress.
    Burndown { id: i64 },
    /// Show completed-point velocity for closed sprints.
    Velocity {
        #[arg(long, default_value = "TASK")]
        project: String,
        #[arg(long, default_value_t = 6)]
        last: usize,
    },
}

#[derive(Debug, Args)]
#[command(
    group(ArgGroup::new("sprint_start").args(["start", "clear_start"]).multiple(false)),
    group(ArgGroup::new("sprint_end").args(["end", "clear_end"]).multiple(false))
)]
pub struct SprintEditArgs {
    pub id: i64,
    #[arg(long)]
    pub name: Option<String>,
    #[arg(long)]
    pub start: Option<String>,
    #[arg(long)]
    pub clear_start: bool,
    #[arg(long)]
    pub end: Option<String>,
    #[arg(long)]
    pub clear_end: bool,
    #[arg(long)]
    pub goal: Option<String>,
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    #[arg(long, value_parser = ["jsonl"])]
    pub format: String,
    #[arg(long)]
    pub out: PathBuf,
}

#[derive(Debug, Args)]
pub struct BackupArgs {
    #[arg(long)]
    pub dir: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct ImportArgs {
    #[command(subcommand)]
    pub command: ImportCommand,
}

#[derive(Debug, Subcommand)]
pub enum ImportCommand {
    /// Describe supported external issue-file formats.
    Formats {
        /// Format to describe: csv, json, jsonl, toml, yaml, or yml.
        format: Option<String>,
    },
    /// Create issues from a CSV, JSON, JSONL, TOML, or YAML file (`-` reads standard input).
    File(FileImportArgs),
    /// Import tracked files from the selected ledger's inbox directory.
    Inbox(InboxImportArgs),
    /// Fetch and convert Jira Cloud issues.
    Jira(JiraImportArgs),
    /// Compare issue counts with Jira Cloud.
    Verify(JiraVerifyArgs),
}

#[derive(Debug, Args)]
pub struct InboxImportArgs {
    /// Project for records that name none.
    #[arg(long)]
    pub project: Option<String>,
    /// Existing parent issue for records without parent or parent_ref.
    #[arg(long)]
    pub parent: Option<String>,
    /// Issue type for records that name none.
    #[arg(long = "default-type")]
    pub default_type: Option<String>,
    /// Due date (YYYY-MM-DD) for records without one.
    #[arg(long = "default-due")]
    pub default_due: Option<String>,
    /// Start date (YYYY-MM-DD) for records without one.
    #[arg(long = "default-start")]
    pub default_start: Option<String>,
    /// Priority for records without one.
    #[arg(long = "default-priority")]
    pub default_priority: Option<String>,
    /// Story points for records without them.
    #[arg(long = "default-points")]
    pub default_points: Option<f64>,
    /// Description for records without one.
    #[arg(long = "default-description")]
    pub default_description: Option<String>,
    /// Label for records without labels; repeat for several.
    #[arg(long = "default-label")]
    pub default_labels: Vec<String>,
    /// Check every file and show the keys that would be created, without removing or creating anything.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct FileImportArgs {
    /// File to import, or `-` for standard input (then --format is required).
    pub path: PathBuf,
    /// Input format: csv, json, jsonl, toml, yaml, or yml.
    #[arg(long)]
    pub format: Option<String>,
    /// Project for records that name none.
    #[arg(long)]
    pub project: Option<String>,
    /// Existing parent issue for records without parent or parent_ref.
    #[arg(long)]
    pub parent: Option<String>,
    /// Issue type for records that name none.
    #[arg(long = "default-type")]
    pub default_type: Option<String>,
    /// Due date (YYYY-MM-DD) for records without one.
    #[arg(long = "default-due")]
    pub default_due: Option<String>,
    /// Start date (YYYY-MM-DD) for records without one.
    #[arg(long = "default-start")]
    pub default_start: Option<String>,
    /// Priority for records without one.
    #[arg(long = "default-priority")]
    pub default_priority: Option<String>,
    /// Story points for records without them.
    #[arg(long = "default-points")]
    pub default_points: Option<f64>,
    /// Description for records without one.
    #[arg(long = "default-description")]
    pub default_description: Option<String>,
    /// Label for records without labels; repeat for several.
    #[arg(long = "default-label")]
    pub default_labels: Vec<String>,
    /// Check the file and show the keys that would be created, without creating anything.
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct JiraImportArgs {
    #[arg(long)]
    pub site: String,
    #[arg(long)]
    pub project: String,
    #[arg(long, default_value = "all", value_parser = ["fetch", "convert", "all"])]
    pub phase: String,
    #[arg(long)]
    pub since: Option<String>,
    #[arg(long)]
    pub start_field: Option<String>,
    #[arg(long)]
    pub sprint_field: Option<String>,
    #[arg(long)]
    pub points_field: Option<String>,
    #[arg(long)]
    pub dry_run: bool,
}

#[derive(Debug, Args)]
pub struct JiraVerifyArgs {
    #[arg(long)]
    pub site: String,
    #[arg(long)]
    pub project: String,
}

#[derive(Debug, Args)]
pub struct ListArgs {
    #[arg(long, default_value = "")]
    pub jql: String,
    #[arg(long)]
    pub tree: bool,
    #[arg(long)]
    pub limit: Option<usize>,
    #[arg(long)]
    pub include_archived: bool,
    /// Apply a saved view before the optional JQL (the two filters are combined with AND).
    #[arg(long)]
    pub view: Option<String>,
    /// Project containing --view; required when the name is not unique.
    #[arg(long, requires = "view")]
    pub project: Option<String>,
    /// List the issues of every registered ledger, with keys prefixed by the ledger's name.
    #[arg(long, conflicts_with_all = ["tree", "view"])]
    pub all_stores: bool,
}

#[derive(Debug, Args)]
pub struct ViewArgs {
    #[command(subcommand)]
    pub command: ViewCommand,
}

#[derive(Debug, Subcommand)]
pub enum ViewCommand {
    /// List a project's saved views.
    List {
        #[arg(long)]
        project: String,
    },
    /// Show a saved definition and its resulting JQL.
    Show {
        #[arg(long)]
        project: String,
        name: String,
    },
    /// Save a query as a named view.
    Save {
        #[arg(long)]
        project: String,
        name: String,
        #[arg(long)]
        jql: String,
        #[arg(long)]
        sort: Option<String>,
        #[arg(long)]
        show_done: bool,
        #[arg(long)]
        backlog: bool,
        /// Overwrite an existing view with the same name.
        #[arg(long)]
        yes: bool,
    },
    /// Rename a saved view.
    Rename {
        #[arg(long)]
        project: String,
        old: String,
        new: String,
    },
    /// Preview or delete a saved view.
    Delete {
        #[arg(long)]
        project: String,
        name: String,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Args)]
pub struct StatsArgs {
    #[arg(long, default_value = "")]
    pub jql: String,
    /// Count the issues of every registered ledger: per ledger and in total.
    #[arg(long)]
    pub all_stores: bool,
}

#[derive(Debug, Args)]
pub struct PickArgs {
    pub text: String,
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
    /// Search every registered ledger, with keys prefixed by the ledger's name.
    #[arg(long)]
    pub all_stores: bool,
}

#[derive(Debug, Args)]
pub struct ProjectArgs {
    #[command(subcommand)]
    pub command: ProjectCommand,
}

#[derive(Debug, Subcommand)]
pub enum ProjectCommand {
    /// Create a project with the default issue types and statuses.
    Create {
        key: String,
        #[arg(long)]
        name: String,
    },
    /// Show a project's complete configuration.
    Show { key: String },
    /// List projects.
    List,
    /// Rename a project and all of its issue keys.
    Rename {
        old: String,
        new: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        yes: bool,
    },
    /// Manage a project's issue types.
    Type(ProjectTypeArgs),
    /// Mark fields as required for an issue type.
    Require(RequiredFieldsArgs),
    /// Stop requiring fields for an issue type.
    Unrequire(RequiredFieldsArgs),
}

#[derive(Debug, Args)]
pub struct ProjectTypeArgs {
    #[command(subcommand)]
    pub command: ProjectTypeCommand,
}

#[derive(Debug, Subcommand)]
pub enum ProjectTypeCommand {
    /// Add an issue type.
    Add {
        project: String,
        name: String,
        #[arg(long, allow_hyphen_values = true, value_parser = clap::value_parser!(i64).range(-1..=1))]
        hierarchy: i64,
        #[arg(long)]
        position: Option<i64>,
    },
    /// Rename an issue type while preserving its old name as an alias.
    Rename { project: String, old: String, new: String },
}

#[derive(Debug, Args)]
pub struct RequiredFieldsArgs {
    pub key: String,
    #[arg(long = "type")]
    pub issue_type: String,
    #[arg(long, required = true, num_args = 1.., action = clap::ArgAction::Append)]
    pub field: Vec<String>,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("description_source").args(["description", "description_file"]).multiple(false)))]
pub struct CreateArgs {
    #[arg(long)]
    pub project: String,
    #[arg(long = "type")]
    pub issue_type: String,
    #[arg(long)]
    pub summary: String,
    #[arg(long)]
    pub parent: Option<String>,
    #[arg(long)]
    pub priority: Option<String>,
    #[arg(long)]
    pub start: Option<String>,
    #[arg(long)]
    pub due: Option<String>,
    #[arg(long)]
    pub points: Option<f64>,
    #[arg(long)]
    pub label: Vec<String>,
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long)]
    pub description_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("parent_change").args(["parent", "no_parent"]).multiple(false)))]
pub struct DuplicateArgs {
    pub key: String,
    #[arg(long)]
    pub summary: Option<String>,
    #[arg(long)]
    pub parent: Option<String>,
    #[arg(long)]
    pub no_parent: bool,
    #[arg(long)]
    pub start: Option<String>,
    #[arg(long)]
    pub due: Option<String>,
    #[arg(long)]
    pub link: bool,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("parent_change").args(["parent", "no_parent"]).multiple(false)))]
#[command(group(ArgGroup::new("priority_change").args(["priority", "clear_priority"]).multiple(false)))]
#[command(group(ArgGroup::new("start_change").args(["start", "clear_start"]).multiple(false)))]
#[command(group(ArgGroup::new("due_change").args(["due", "clear_due"]).multiple(false)))]
#[command(group(ArgGroup::new("points_change").args(["points", "clear_points"]).multiple(false)))]
#[command(group(ArgGroup::new("description_source").args(["description", "description_file"]).multiple(false)))]
pub struct EditArgs {
    pub key: String,
    #[arg(long)]
    pub summary: Option<String>,
    #[arg(long = "type")]
    pub issue_type: Option<String>,
    #[arg(long)]
    pub parent: Option<String>,
    #[arg(long)]
    pub no_parent: bool,
    #[arg(long)]
    pub priority: Option<String>,
    #[arg(long)]
    pub clear_priority: bool,
    #[arg(long)]
    pub start: Option<String>,
    #[arg(long)]
    pub clear_start: bool,
    #[arg(long)]
    pub due: Option<String>,
    #[arg(long)]
    pub clear_due: bool,
    #[arg(long)]
    pub points: Option<f64>,
    #[arg(long)]
    pub clear_points: bool,
    #[arg(long)]
    pub add_label: Vec<String>,
    #[arg(long)]
    pub remove_label: Vec<String>,
    #[arg(long)]
    pub description: Option<String>,
    #[arg(long)]
    pub description_file: Option<PathBuf>,
    #[arg(long)]
    pub if_version: Option<i64>,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("body_source").args(["body", "body_file"]).required(true).multiple(false)))]
pub struct CommentArgs {
    pub key: String,
    #[arg(long)]
    pub body: Option<String>,
    #[arg(long)]
    pub body_file: Option<PathBuf>,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("link_type").args(["relates", "blocks", "duplicates", "clones"]).required(true).multiple(false)))]
pub struct LinkArgs {
    pub key: String,
    #[arg(long)]
    pub relates: bool,
    #[arg(long)]
    pub blocks: bool,
    #[arg(long)]
    pub duplicates: bool,
    #[arg(long)]
    pub clones: bool,
    pub other: String,
}

#[derive(Debug, Args)]
pub struct StatusArgs {
    #[command(subcommand)]
    pub command: StatusCommand,
}

#[derive(Debug, Subcommand)]
pub enum StatusCommand {
    Add {
        key: String,
        name: String,
        #[arg(long)]
        category: String,
        #[arg(long)]
        pinned: bool,
        #[arg(long)]
        position: Option<i64>,
    },
    Pin {
        key: String,
        name: String,
    },
    Unpin {
        key: String,
        name: String,
    },
    Remove {
        key: String,
        name: String,
    },
}

#[derive(Debug, Args)]
pub struct PriorityArgs {
    #[command(subcommand)]
    pub command: PriorityCommand,
}

#[derive(Debug, Subcommand)]
pub enum PriorityCommand {
    List {
        key: String,
    },
    Add {
        key: String,
        name: String,
        #[arg(long)]
        position: Option<i64>,
    },
    Move {
        key: String,
        name: String,
        position: i64,
    },
    Remove {
        key: String,
        name: String,
        #[arg(long)]
        clear: bool,
        #[arg(long, requires = "clear")]
        yes: bool,
    },
}

#[derive(Debug, Args)]
pub struct WorkflowArgs {
    #[command(subcommand)]
    pub command: WorkflowCommand,
}

#[derive(Debug, Subcommand)]
pub enum WorkflowCommand {
    Allow {
        key: String,
        #[arg(long)]
        to: String,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        name: Option<String>,
    },
    Clear {
        key: String,
    },
}
