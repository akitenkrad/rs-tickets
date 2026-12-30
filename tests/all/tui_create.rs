use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::error::{AppError, AppResult};
use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, EditorEnvironment, Key, LedgerEntry, SyncLauncher, TuiLedgers};
use rs_tickets::tui::editor::{Editor, NoopEditor};

const PROJECT: &str = "NTTTASK";

fn configure_project(store: &mut Store, required_dates: bool) {
    store.create_project(PROJECT, "NTT tasks", "test").unwrap();
    for (old, new) in [("Epic", "EPIC"), ("Task", "TASK"), ("Bug", "BUG"), ("Subtask", "SUBTASK")] {
        store.rename_issue_type(PROJECT, old, new, "test").unwrap();
    }
    store.add_issue_type(PROJECT, "THEME", 1, None, "test").unwrap();
    for name in ["Highest", "High", "Medium", "Low", "Lowest"] {
        store.remove_priority(PROJECT, name, false, "test").unwrap();
    }
    store.add_priority(PROJECT, "必ずやる", None, "test").unwrap();
    store.add_priority(PROJECT, "できればやる", None, "test").unwrap();
    if required_dates {
        for issue_type in ["TASK", "BUG", "SUBTASK"] {
            store
                .set_required_fields(PROJECT, issue_type, &["start_date".to_owned(), "due_date".to_owned()], true, "test")
                .unwrap();
        }
        for issue_type in ["EPIC", "THEME"] {
            store
                .set_required_fields(PROJECT, issue_type, &["due_date".to_owned()], true, "test")
                .unwrap();
        }
    }
}

fn issue(store: &mut Store, issue_type: &str, summary: &str, parent: Option<&str>) -> String {
    store
        .create_issue(
            CreateIssueInput {
                project: PROJECT.to_owned(),
                issue_type: issue_type.to_owned(),
                summary: summary.to_owned(),
                parent: parent.map(str::to_owned),
                priority: None,
                start: Some("2026-01-01".to_owned()),
                due: Some("2026-01-31".to_owned()),
                points: None,
                labels: Vec::new(),
                description: String::new(),
            },
            "test",
        )
        .unwrap()
        .key
}

fn fixture(required_dates: bool, lang: Lang) -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    std::fs::write(
        temp.path().join("config.toml"),
        "[create]\ndefault_start = \"none\"\ndefault_due = \"none\"\n",
    )
    .unwrap();
    let mut store = Store::open(&db).unwrap();
    configure_project(&mut store, required_dates);
    drop(store);
    let app = open(&db, "key = NTTTASK-999", lang);
    (temp, db, app)
}

enum CreateEditOutcome {
    Append(&'static str),
    Failed,
}

struct CreateEditor(CreateEditOutcome);

impl Editor for CreateEditor {
    fn edit(&mut self, initial: &str) -> AppResult<Option<String>> {
        match self.0 {
            CreateEditOutcome::Append(text) => Ok(Some(format!("{initial}{text}"))),
            CreateEditOutcome::Failed => Err(AppError::Internal("test editor failed".into())),
        }
    }
}

struct CaptureEditor(Rc<RefCell<Vec<String>>>);

impl Editor for CaptureEditor {
    fn edit(&mut self, initial: &str) -> AppResult<Option<String>> {
        self.0.borrow_mut().push(initial.to_owned());
        Ok(None)
    }
}

struct NoSync;

impl SyncLauncher for NoSync {
    fn launch(&mut self, _root: &Path, _selector: &[std::ffi::OsString]) -> bool {
        false
    }
}

pub(super) fn create_ledger_database(data: &Path, name: &str) -> PathBuf {
    let root = data.join("stores").join(name);
    std::fs::create_dir_all(root.join("local")).unwrap();
    std::fs::create_dir_all(root.join("ops")).unwrap();
    std::fs::write(
        root.join("ledger.toml"),
        format!("ledger_id = \"{name}-id\"\nname = \"{name}\"\nformat = 1\n"),
    )
    .unwrap();
    let db = root.join("local/tickets.db");
    let mut store = Store::open(&db).unwrap();
    configure_project(&mut store, false);
    issue(&mut store, "TASK", &format!("{name} row"), None);
    db
}

pub(super) fn ledger_app(data: &Path, current: &str, editor: Box<dyn Editor>) -> App {
    let ledgers = TuiLedgers {
        current: Some(current.into()),
        default: Some("personal".into()),
        ledgers: ["personal", "work"]
            .into_iter()
            .map(|name| LedgerEntry {
                name: name.into(),
                database: data.join("stores").join(name).join("local/tickets.db"),
            })
            .collect(),
    };
    App::open_with_ledgers(
        &data.join("stores").join(current).join("local/tickets.db"),
        None,
        GraphicsPreference::Off,
        Lang::En,
        editor,
        EditorEnvironment::new(None, None, None),
        ledgers,
        Box::new(NoSync),
    )
    .unwrap()
}

fn configured_fixture(config_text: &str, required_dates: bool, editor: Box<dyn Editor>) -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    std::fs::write(temp.path().join("config.toml"), config_text).unwrap();
    let mut store = Store::open(&db).unwrap();
    configure_project(&mut store, required_dates);
    drop(store);
    let app = App::open_with_editor(&db, Some("key = NTTTASK-999".into()), GraphicsPreference::Off, Lang::En, editor).unwrap();
    (temp, db, app)
}

fn open(db: &std::path::Path, query: &str, lang: Lang) -> App {
    App::open_with_editor(db, Some(query.to_owned()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap()
}

pub(super) fn press(app: &mut App, keys: &[Key]) {
    for key in keys {
        app.handle_key(*key).unwrap();
    }
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
}

pub(super) fn screen(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| rs_tickets::tui::ui::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| {
            let mut line = String::new();
            let mut skip = 0;
            for x in 0..width {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let symbol = buffer[(x, y)].symbol();
                line.push_str(symbol);
                skip = unicode_width::UnicodeWidthStr::width(symbol).saturating_sub(1);
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn open_create(app: &mut App) {
    super::support::tui_command(app, "create");
}

#[test]
fn create_defaults_use_local_today_and_due_is_exactly_seven_days_after_start() {
    let (_temp, _db, mut app) = configured_fixture("", false, Box::new(NoopEditor));
    open_create(&mut app);

    let today = rs_tickets::clock::today().unwrap();
    let due = rs_tickets::time::checked_add_days(today, 7).unwrap();
    let shown = screen(&app, 80, 24);
    assert!(shown.contains(&format!("Start: {today}")), "{shown}");
    assert!(shown.contains(&format!("Due: {due}")), "{shown}");
}

#[test]
fn create_reads_today_when_the_dialog_opens_instead_of_when_the_tui_started() {
    let _guard = super::support::environment_lock();
    let previous = std::env::var_os("RS_TICKETS_NOW");
    // Around midnight in the time zone of the machine, whatever that is.
    let local = |day, hour, minute| {
        let time = jiff::civil::date(2026, 12, day).at(hour, minute, 0, 0);
        time.to_zoned_datetime(jiff::tz::TimeZone::system()).unwrap().timestamp().to_string()
    };
    unsafe { std::env::set_var("RS_TICKETS_NOW", local(25, 23, 59)) };
    let (_temp, _db, mut app) = configured_fixture("", false, Box::new(NoopEditor));
    unsafe { std::env::set_var("RS_TICKETS_NOW", local(26, 0, 1)) };

    open_create(&mut app);
    let shown = screen(&app, 80, 24);
    assert!(shown.contains("Start: 2026-12-26"), "{shown}");
    assert!(shown.contains("Due: 2027-01-02"), "{shown}");

    match previous {
        Some(value) => unsafe { std::env::set_var("RS_TICKETS_NOW", value) },
        None => unsafe { std::env::remove_var("RS_TICKETS_NOW") },
    }
}

#[test]
fn every_create_field_hint_keeps_esc_visible_at_eighty_columns_in_both_languages() {
    for lang in [Lang::En, Lang::Ja] {
        let (_temp, _db, mut app) = fixture(false, lang);
        open_create(&mut app);
        for field in 0..8 {
            let shown = screen(&app, 80, 24);
            assert!(
                shown.lines().any(|line| line.contains("Esc")),
                "field {field} in {lang:?} clipped Esc:\n{shown}"
            );
            app.handle_key(Key::Tab).unwrap();
        }
    }
}

#[test]
fn create_uses_the_destination_ledgers_itemwise_defaults_after_switching_and_in_all_ledgers() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path();
    let _personal = create_ledger_database(data, "personal");
    let _work = create_ledger_database(data, "work");
    std::fs::write(
        data.join("config.toml"),
        "[create]\ndefault_start = \"today\"\ndefault_due = \"+8d\"\n\n[create.templates]\nTASK = \"shared task\"\nBUG = \"shared bug\"\n",
    )
    .unwrap();
    std::fs::write(
        data.join("stores/personal/local/config.toml"),
        "[create]\ndefault_start = \"+1d\"\n\n[create.templates]\nTASK = \"personal task\"\n",
    )
    .unwrap();
    std::fs::write(
        data.join("stores/work/local/config.toml"),
        "[create]\ndefault_due = \"none\"\n\n[create.templates]\nTASK = \"\"\n",
    )
    .unwrap();
    let captured = Rc::new(RefCell::new(Vec::new()));
    let mut app = ledger_app(data, "personal", Box::new(CaptureEditor(captured.clone())));
    let today = rs_tickets::clock::today().unwrap();
    let personal_start = rs_tickets::time::checked_add_days(today, 1).unwrap();
    let personal_due = rs_tickets::time::checked_add_days(personal_start, 8).unwrap();

    open_create(&mut app);
    let shown = screen(&app, 80, 24);
    assert!(shown.contains(&format!("Start: {personal_start}")), "{shown}");
    assert!(shown.contains(&format!("Due: {personal_due}")), "{shown}");
    for _ in 0..7 {
        app.handle_key(Key::Tab).unwrap();
    }
    app.handle_key(Key::Char('e')).unwrap();
    assert_eq!(captured.borrow().as_slice(), ["personal task"]);
    app.handle_key(Key::Esc).unwrap();

    app.switch_ledger("work").unwrap();
    open_create(&mut app);
    let shown = screen(&app, 80, 24);
    assert!(shown.contains(&format!("Start: {today}")), "{shown}");
    assert!(shown.contains("Due: "), "{shown}");
    assert!(shown.contains("Description: None"), "{shown}");
    app.handle_key(Key::Esc).unwrap();
    super::support::tui_command(&mut app, "create BUG inherited");
    for _ in 0..7 {
        app.handle_key(Key::Tab).unwrap();
    }
    app.handle_key(Key::Char('e')).unwrap();
    assert_eq!(captured.borrow().last().map(String::as_str), Some("shared bug"));
    app.handle_key(Key::Esc).unwrap();

    app.set_all_stores(true).unwrap();
    super::support::tui_command(&mut app, "create");
    let shown = screen(&app, 80, 24);
    assert_eq!(app.active_store(), Some("personal"));
    assert!(shown.contains(&format!("Start: {personal_start}")), "{shown}");
}

#[test]
fn invalid_ledger_date_warns_and_falls_back_to_the_shared_item() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path();
    create_ledger_database(data, "personal");
    create_ledger_database(data, "work");
    std::fs::write(data.join("config.toml"), "[create]\ndefault_start = \"+4d\"\n").unwrap();
    std::fs::write(data.join("stores/personal/local/config.toml"), "[create]\ndefault_start = \"tomorrow\"\n").unwrap();
    let mut app = ledger_app(data, "personal", Box::new(NoopEditor));
    assert!(
        app.status_message()
            .is_some_and(|message| message.contains("tomorrow") && message.contains("+4d") && message.contains("lower layer"))
    );
    open_create(&mut app);
    let expected = rs_tickets::time::checked_add_days(rs_tickets::clock::today().unwrap(), 4).unwrap();
    assert!(screen(&app, 80, 24).contains(&format!("Start: {expected}")));
}

#[test]
fn invalid_or_out_of_range_create_defaults_warn_without_stopping_the_tui() {
    for (value, expected) in [("tomorrow", "tomorrow"), ("+9223372036854775807d", "supported range")] {
        let config = format!("[create]\ndefault_start = \"{value}\"\ndefault_due = \"+7d\"\n");
        let (_temp, _db, mut app) = configured_fixture(&config, false, Box::new(NoopEditor));
        if value == "tomorrow" {
            assert!(app.status_message().is_some_and(|message| message.contains(expected)));
        }
        open_create(&mut app);
        assert!(app.status_message().is_some_and(|message| message.contains(expected)));
        assert!(screen(&app, 80, 24).contains("Create issue"));
    }
}

#[test]
fn pristine_dates_replace_on_first_character_and_due_tracks_start_until_edited() {
    let (_temp, _db, mut app) = configured_fixture("", false, Box::new(NoopEditor));
    open_create(&mut app);
    press(&mut app, &[Key::Tab, Key::Tab, Key::Tab, Key::Tab]);

    app.handle_key(Key::Char('2')).unwrap();
    let replaced = screen(&app, 80, 24);
    assert!(replaced.contains("> Start: 2"), "{replaced}");
    app.handle_key(Key::Backspace).unwrap();
    type_text(&mut app, "2026-12-20");
    let tracked_due = rs_tickets::time::checked_add_days(rs_tickets::time::parse_date("2026-12-20").unwrap(), 7).unwrap();
    let tracked = screen(&app, 80, 24);
    assert!(tracked.contains(&format!("Due: {tracked_due}")), "{tracked}");

    app.handle_key(Key::Tab).unwrap();
    app.handle_key(Key::Char('9')).unwrap();
    assert!(screen(&app, 80, 24).contains("> Due: 9"));
    app.handle_key(Key::BackTab).unwrap();
    app.handle_key(Key::Backspace).unwrap();
    app.handle_key(Key::Char('1')).unwrap();
    let stopped = screen(&app, 80, 24);
    assert!(stopped.contains("Due: 9"), "{stopped}");
}

#[test]
fn template_follows_type_until_description_is_edited_and_prefilled_type_uses_its_template() {
    let config =
        "[create]\ndefault_start = \"none\"\ndefault_due = \"none\"\n\n[create.templates]\nTASK = \"Task template\\n\"\nBUG = \"Bug template\\n\"\n";
    let (_temp, db, mut app) = configured_fixture(config, false, Box::new(CreateEditor(CreateEditOutcome::Append("edited"))));
    super::support::tui_command(&mut app, "create BUG Prefilled bug");
    let prefilled = screen(&app, 80, 24);
    assert!(prefilled.contains("Type: BUG"), "{prefilled}");
    assert!(prefilled.contains("Description: 1 line · template"), "{prefilled}");

    press(&mut app, &[Key::Tab, Key::Tab, Key::Tab, Key::Tab, Key::Tab, Key::Tab, Key::Tab]);
    app.handle_key(Key::Char('e')).unwrap();
    assert!(app.take_full_redraw());
    let edited = screen(&app, 80, 24);
    assert!(edited.contains("Description: 2 lines · edited"), "{edited}");

    for _ in 0..6 {
        app.handle_key(Key::BackTab).unwrap();
    }
    app.handle_key(Key::Left).unwrap();
    for _ in 0..6 {
        app.handle_key(Key::Tab).unwrap();
    }
    assert!(screen(&app, 80, 24).contains("Description: 2 lines · edited"));
    app.handle_key(Key::Enter).unwrap();
    assert!(screen(&app, 80, 24).contains("Description: 2 lines · edited"));
    app.handle_key(Key::Char('y')).unwrap();
    assert_eq!(
        Store::open(&db).unwrap().issue("NTTTASK-1", false, false).unwrap().description,
        "Bug template\nedited"
    );
}

#[test]
fn changing_type_replaces_an_unedited_template() {
    let config = "[create]\ndefault_start = \"none\"\ndefault_due = \"none\"\n\n[create.templates]\nTASK = \"one\"\nBUG = \"first\\nsecond\"\n";
    let (_temp, _db, mut app) = configured_fixture(config, false, Box::new(NoopEditor));
    open_create(&mut app);
    assert!(screen(&app, 80, 24).contains("Description: 1 line · template"));
    app.handle_key(Key::Tab).unwrap();
    app.handle_key(Key::Right).unwrap();
    assert!(screen(&app, 80, 24).contains("Description: 2 lines · template"));
}

#[test]
fn description_editor_failure_keeps_the_dialog_and_all_values() {
    let config = "[create]\ndefault_start = \"none\"\ndefault_due = \"none\"\n\n[create.templates]\nTASK = \"template\"\n";
    let (_temp, _db, mut app) = configured_fixture(config, false, Box::new(CreateEditor(CreateEditOutcome::Failed)));
    open_create(&mut app);
    type_text(&mut app, "Kept summary");
    for _ in 0..7 {
        app.handle_key(Key::Tab).unwrap();
    }
    app.handle_key(Key::Char('e')).unwrap();
    assert!(app.take_full_redraw());
    assert!(app.status_message().is_some_and(|message| message.contains("test editor failed")));
    let shown = screen(&app, 80, 24);
    assert!(
        shown.contains("Kept summary") && shown.contains("> Description: 1 line · template"),
        "{shown}"
    );
}

#[test]
fn required_description_warns_only_when_blank_and_focuses_description() {
    let (_temp, db, _app) = fixture(false, Lang::En);
    Store::open(&db)
        .unwrap()
        .set_required_fields(PROJECT, "TASK", &["description".into()], true, "test")
        .unwrap();
    let mut blank = App::open_with_editor(
        &db,
        Some("key = NTTTASK-999".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    open_create(&mut blank);
    type_text(&mut blank, "Needs body");
    blank.handle_key(Key::Enter).unwrap();
    let shown = screen(&blank, 80, 24);
    assert!(shown.contains("Description is required"), "{shown}");
    assert!(shown.contains("> Description: None"), "{shown}");
}

#[test]
fn required_description_treats_whitespace_only_template_as_blank() {
    let config = "[create]\ndefault_start = \"none\"\ndefault_due = \"none\"\n\n[create.templates]\nTASK = \" \\n\\t\"\n";
    let (_temp, db, _app) = configured_fixture(config, false, Box::new(NoopEditor));
    Store::open(&db)
        .unwrap()
        .set_required_fields(PROJECT, "TASK", &["description".into()], true, "test")
        .unwrap();
    let mut app = open(&db, "key = NTTTASK-999", Lang::En);
    open_create(&mut app);
    type_text(&mut app, "Whitespace body");
    app.handle_key(Key::Enter).unwrap();
    let shown = screen(&app, 80, 24);
    assert!(
        shown.contains("Description is required") && shown.contains("> Description: None"),
        "{shown}"
    );
}

#[test]
fn shift_tab_visits_every_create_field_and_wraps_to_summary() {
    let (_temp, _db, mut app) = fixture(false, Lang::En);
    open_create(&mut app);
    for expected in ["Description", "Points", "Due", "Start", "Parent", "Priority", "Type", "Summary"] {
        app.handle_key(Key::BackTab).unwrap();
        let shown = screen(&app, 100, 28);
        assert!(shown.contains(&format!("> {expected}:")), "expected {expected}:\n{shown}");
        if expected == "Parent" {
            assert!(shown.contains("No matches"), "parent candidates did not open:\n{shown}");
        } else if expected == "Priority" {
            assert!(!shown.contains("No matches"), "parent candidates stayed open:\n{shown}");
        }
    }
}

#[test]
fn task_is_the_default_and_only_a_valid_selected_parent_is_prefilled() {
    let (_temp, db, mut no_rows) = fixture(false, Lang::En);
    open_create(&mut no_rows);
    let empty = screen(&no_rows, 80, 24);
    assert!(empty.contains("Type: TASK"), "{empty}");

    let mut store = Store::open(&db).unwrap();
    let epic = issue(&mut store, "EPIC", "Selected epic", None);
    let task = issue(&mut store, "TASK", "Selected task", Some(&epic));
    drop(store);

    let mut on_epic = open(&db, &format!("key = {epic}"), Lang::En);
    open_create(&mut on_epic);
    let shown = screen(&on_epic, 80, 24);
    assert!(shown.contains("Type: TASK"), "{shown}");
    assert!(shown.contains(&format!("Parent: {epic}")), "{shown}");

    let mut on_task = open(&db, &format!("key = {task}"), Lang::En);
    open_create(&mut on_task);
    let shown = screen(&on_task, 80, 24);
    assert!(shown.contains("Type: TASK"), "{shown}");
    assert!(shown.contains("Parent: "), "{shown}");
    assert!(!shown.contains(&format!("Parent: {task}")), "{shown}");
}

#[test]
fn type_and_priority_are_project_ordered_choices() {
    let (_temp, _db, mut app) = fixture(false, Lang::En);
    open_create(&mut app);
    app.handle_key(Key::Tab).unwrap();
    app.handle_key(Key::Left).unwrap();
    assert!(screen(&app, 80, 24).contains("Type: EPIC"));
    app.handle_key(Key::Right).unwrap();
    assert!(screen(&app, 80, 24).contains("Type: TASK"));
    type_text(&mut app, "BUG");
    assert!(screen(&app, 80, 24).contains("Type: TASK"));

    app.handle_key(Key::Tab).unwrap();
    assert!(screen(&app, 80, 24).contains("Priority: None"));
    app.handle_key(Key::Right).unwrap();
    assert!(screen(&app, 80, 24).contains("Priority: 必ずやる"));
    app.handle_key(Key::Char(' ')).unwrap();
    assert!(screen(&app, 80, 24).contains("Priority: できればやる"));
    app.handle_key(Key::Right).unwrap();
    assert!(screen(&app, 80, 24).contains("Priority: None"));
    app.handle_key(Key::Left).unwrap();
    assert!(screen(&app, 80, 24).contains("Priority: できればやる"));
}

fn candidate_fixture() -> (TempDir, std::path::PathBuf, App, Vec<String>) {
    let (temp, db, _app) = fixture(false, Lang::En);
    let mut store = Store::open(&db).unwrap();
    let epic = issue(&mut store, "EPIC", "Roadmap Alpha", None);
    let theme = issue(&mut store, "THEME", "Delivery Alpha", None);
    let finished = issue(&mut store, "EPIC", "Finished roadmap", None);
    let finished_version = store.issue(&finished, false, false).unwrap().version;
    store.transition_issue(&finished, "Done", Some(finished_version), "test").unwrap();
    let task = issue(&mut store, "TASK", "Implementation Alpha", Some(&epic));
    let bug = issue(&mut store, "BUG", "Beta regression", Some(&theme));
    drop(store);
    let app = open(&db, "key = NTTTASK-999", Lang::En);
    (temp, db, app, vec![epic, theme, finished, task, bug])
}

fn focus_parent(app: &mut App) {
    open_create(app);
    press(app, &[Key::Tab, Key::Tab, Key::Tab]);
}

#[test]
fn parent_search_filters_and_reloads_for_the_selected_type() {
    let (_temp, _db, mut app, keys) = candidate_fixture();
    focus_parent(&mut app);
    let all = screen(&app, 100, 28);
    assert!(all.contains("Roadmap Alpha") && all.contains("Delivery Alpha"), "{all}");
    assert!(
        !all.contains("Finished roadmap") && !all.contains("Implementation Alpha") && !all.contains("Beta regression"),
        "{all}"
    );

    type_text(&mut app, "delivery");
    let summary_match = screen(&app, 100, 28);
    assert!(summary_match.contains(&format!("{}  Delivery Alpha", keys[1])), "{summary_match}");
    assert!(!summary_match.contains("Roadmap Alpha"), "{summary_match}");
    for _ in 0.."delivery".len() {
        app.handle_key(Key::Backspace).unwrap();
    }
    type_text(&mut app, "-1");
    let key_match = screen(&app, 100, 28);
    assert!(key_match.contains(&format!("{}  Roadmap Alpha", keys[0])), "{key_match}");

    press(&mut app, &[Key::Backspace, Key::Backspace]);
    press(&mut app, &[Key::BackTab, Key::BackTab, Key::Right, Key::Right, Key::Tab, Key::Tab]);
    let subtask_parents = screen(&app, 100, 28);
    assert!(
        subtask_parents.contains("Implementation Alpha") && subtask_parents.contains("Beta regression"),
        "{subtask_parents}"
    );
    assert!(
        !subtask_parents.contains("Roadmap Alpha") && !subtask_parents.contains("Delivery Alpha"),
        "{subtask_parents}"
    );
}

#[test]
fn parent_arrows_and_enter_pick_without_creating() {
    let (_temp, db, mut app, keys) = candidate_fixture();
    let before = Store::open(&db)
        .unwrap()
        .list_issues(&format!("project = {PROJECT}"), None, true)
        .unwrap()
        .total;
    focus_parent(&mut app);
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    let picked = screen(&app, 100, 28);
    assert!(picked.contains(&format!("Parent: {}", keys[0])), "{picked}");
    assert!(!picked.contains("Delivery Alpha"), "candidate list stayed open: {picked}");
    let after = Store::open(&db)
        .unwrap()
        .list_issues(&format!("project = {PROJECT}"), None, true)
        .unwrap()
        .total;
    assert_eq!(after, before);
}

#[test]
fn parent_candidates_and_warning_leave_the_full_hint_visible_at_eighty_by_twenty_four() {
    let (_temp, _db, mut app, _keys) = candidate_fixture();
    focus_parent(&mut app);
    type_text(&mut app, "NTTTASK-404");
    app.handle_key(Key::Enter).unwrap();
    let shown = screen(&app, 80, 24);
    assert!(shown.contains("Parent does not exist"), "{shown}");
    assert!(shown.lines().any(|line| line.contains("Esc")), "{shown}");
    assert!(shown.contains('└') && shown.contains('┘'), "{shown}");
}

#[test]
fn create_validation_keeps_values_reports_warnings_and_focuses_the_first_problem() {
    let (_temp, db, mut app) = fixture(true, Lang::En);
    open_create(&mut app);
    app.handle_key(Key::Enter).unwrap();
    let blank = screen(&app, 100, 28);
    assert!(blank.contains("Summary must not be blank"), "{blank}");
    assert!(blank.contains("> Summary:"), "{blank}");
    assert_eq!(
        Store::open(&db)
            .unwrap()
            .list_issues(&format!("project = {PROJECT}"), None, true)
            .unwrap()
            .total,
        0
    );

    type_text(&mut app, "Dates required");
    app.handle_key(Key::Enter).unwrap();
    let missing = screen(&app, 100, 28);
    assert!(missing.contains("Start is required") && missing.contains("Due is required"), "{missing}");
    assert!(missing.contains("> Start:"), "{missing}");
    assert!(missing.contains("Dates required"), "{missing}");
    assert_eq!(
        Store::open(&db)
            .unwrap()
            .list_issues(&format!("project = {PROJECT}"), None, true)
            .unwrap()
            .total,
        0
    );
}

#[test]
fn create_validation_rejects_date_order_invalid_dates_and_invalid_parent() {
    let (_temp, db, mut ordered) = fixture(true, Lang::En);
    open_create(&mut ordered);
    type_text(&mut ordered, "Wrong order");
    press(&mut ordered, &[Key::Tab, Key::Tab, Key::Tab, Key::Tab]);
    type_text(&mut ordered, "2026-12-20");
    ordered.handle_key(Key::Tab).unwrap();
    type_text(&mut ordered, "2026-12-10");
    ordered.handle_key(Key::Enter).unwrap();
    let shown = screen(&ordered, 100, 28);
    assert!(shown.contains("Start must not be after Due"), "{shown}");
    assert!(shown.contains("> Start: 2026-12-20"), "{shown}");

    let mut invalid_date = open(&db, "key = NTTTASK-999", Lang::En);
    open_create(&mut invalid_date);
    type_text(&mut invalid_date, "Bad date");
    press(&mut invalid_date, &[Key::Tab, Key::Tab, Key::Tab, Key::Tab]);
    type_text(&mut invalid_date, "2026-02-30");
    invalid_date.handle_key(Key::Tab).unwrap();
    type_text(&mut invalid_date, "2026-12-10");
    invalid_date.handle_key(Key::Enter).unwrap();
    let shown = screen(&invalid_date, 100, 28);
    assert!(shown.contains("Start must be YYYY-MM-DD"), "{shown}");
    assert!(shown.contains("> Start: 2026-02-30"), "{shown}");

    let mut invalid_parent = open(&db, "key = NTTTASK-999", Lang::En);
    open_create(&mut invalid_parent);
    type_text(&mut invalid_parent, "Bad parent");
    press(&mut invalid_parent, &[Key::Tab, Key::Tab, Key::Tab]);
    type_text(&mut invalid_parent, "NTTTASK-404");
    invalid_parent.handle_key(Key::Enter).unwrap();
    let shown = screen(&invalid_parent, 100, 28);
    assert!(shown.contains("Parent does not exist"), "{shown}");
    assert!(shown.contains("> Parent: NTTTASK-404"), "{shown}");
    assert!(shown.contains("Bad parent"), "{shown}");
    assert_eq!(
        Store::open(&db)
            .unwrap()
            .list_issues(&format!("project = {PROJECT}"), None, true)
            .unwrap()
            .total,
        0
    );
}

#[test]
fn confirmation_can_return_to_the_form_and_then_creates_exactly_once() {
    let (temp, db, _app) = fixture(true, Lang::En);
    let mut store = Store::open(&db).unwrap();
    let epic = issue(&mut store, "EPIC", "Roadmap parent", None);
    drop(store);
    let mut app = open(&db, "key = NTTTASK-999", Lang::En);
    open_create(&mut app);
    type_text(&mut app, "Confirmed issue");
    app.handle_key(Key::Tab).unwrap();
    app.handle_key(Key::Right).unwrap();
    app.handle_key(Key::Tab).unwrap();
    app.handle_key(Key::Right).unwrap();
    app.handle_key(Key::Tab).unwrap();
    type_text(&mut app, "Roadmap");
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Tab).unwrap();
    type_text(&mut app, "2026-12-10");
    app.handle_key(Key::Tab).unwrap();
    type_text(&mut app, "2026-12-20");
    app.handle_key(Key::Enter).unwrap();

    let confirmation = screen(&app, 100, 28);
    assert!(confirmation.contains("Confirm issue creation"), "{confirmation}");
    for expected in [
        "Project: NTTTASK",
        "Type: BUG",
        "Priority: 必ずやる",
        "Summary: Confirmed issue",
        &format!("Parent: {epic}  Roadmap parent"),
        "Start: 2026-12-10",
        "Due: 2026-12-20",
    ] {
        assert!(confirmation.contains(expected), "missing {expected:?}: {confirmation}");
    }
    app.handle_key(Key::Char('n')).unwrap();
    let form = screen(&app, 100, 28);
    assert!(
        form.contains("Summary: Confirmed issue") && form.contains("Type: BUG") && form.contains("Priority: 必ずやる"),
        "{form}"
    );
    assert!(
        form.contains(&format!("Parent: {epic}")) && form.contains("Start: 2026-12-10") && form.contains("Due: 2026-12-20"),
        "{form}"
    );
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('y')).unwrap();

    let store = Store::open(&db).unwrap();
    let listed = store.list_issues(&format!("project = {PROJECT}"), None, true).unwrap();
    assert_eq!(listed.total, 2);
    let created = store.issue("NTTTASK-2", false, false).unwrap();
    assert_eq!(created.issue_type, "BUG");
    assert_eq!(created.priority.as_deref(), Some("必ずやる"));
    assert_eq!(created.parent.as_deref(), Some(epic.as_str()));
    assert_eq!(created.start.as_deref(), Some("2026-12-10"));
    assert_eq!(created.due.as_deref(), Some("2026-12-20"));
    drop(temp);
}

#[test]
fn a_write_rejected_after_confirmation_returns_to_the_form_with_the_store_message() {
    let (_temp, db, mut app) = fixture(false, Lang::En);
    open_create(&mut app);
    type_text(&mut app, "Concurrent priority change");
    press(&mut app, &[Key::Tab, Key::Tab, Key::Right]);
    app.handle_key(Key::Enter).unwrap();
    assert!(screen(&app, 100, 28).contains("Confirm issue creation"));

    Store::open(&db).unwrap().remove_priority(PROJECT, "必ずやる", false, "other").unwrap();
    app.handle_key(Key::Char('y')).unwrap();

    let form = screen(&app, 100, 28);
    assert!(
        form.contains("Concurrent priority change") && form.contains("Priority: 必ずやる"),
        "{form}"
    );
    assert!(form.contains("priority 必ずやる is not defined"), "{form}");
    assert_eq!(
        Store::open(&db)
            .unwrap()
            .list_issues(&format!("project = {PROJECT}"), None, true)
            .unwrap()
            .total,
        0
    );
}

#[test]
fn japanese_create_dialog_fits_at_eighty_by_twenty_four() {
    let (_temp, _db, mut app) = fixture(false, Lang::Ja);
    open_create(&mut app);
    let shown = screen(&app, 80, 24);
    assert!(
        shown.contains("課題の作成") && shown.contains("件名:") && shown.contains("種別: TASK"),
        "{shown}"
    );
    assert!(shown.contains("優先度: なし") && shown.contains("Tab: 項目切替"), "{shown}");
    assert!(
        shown.contains('┌') && shown.contains('┐') && shown.contains('└') && shown.contains('┘'),
        "{shown}"
    );
}

#[test]
fn without_a_default_start_due_counts_from_today_and_then_follows_start() {
    let today = rs_tickets::clock::today().unwrap();
    for (config, days) in [("", 7), ("default_due = \"+3d\"\n", 3)] {
        let config = format!("[create]\ndefault_start = \"none\"\n{config}");
        let (_temp, _db, mut app) = configured_fixture(&config, false, Box::new(NoopEditor));
        open_create(&mut app);
        let due = rs_tickets::time::checked_add_days(today, days).unwrap();
        let shown = screen(&app, 80, 24);
        assert!(shown.contains(&format!("Due: {due}")), "{shown}");
        assert!(!shown.contains(&format!("Start: {today}")), "{shown}");

        press(&mut app, &[Key::Tab, Key::Tab, Key::Tab, Key::Tab]);
        type_text(&mut app, "2026-12-20");
        let tracked = rs_tickets::time::checked_add_days(rs_tickets::time::parse_date("2026-12-20").unwrap(), days).unwrap();
        let shown = screen(&app, 80, 24);
        assert!(shown.contains(&format!("Due: {tracked}")), "{shown}");
    }
}

#[test]
fn transitions_use_the_start_date_setting_of_the_ledger_written_to() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path();
    let personal = create_ledger_database(data, "personal");
    let work = create_ledger_database(data, "work");
    std::fs::write(data.join("config.toml"), "[transition]\nset_start_date = true\n").unwrap();
    std::fs::write(data.join("stores/personal/local/config.toml"), "[transition]\nset_start_date = false\n").unwrap();
    for db in [&personal, &work] {
        let mut store = Store::open(db).unwrap();
        let input = rs_tickets::store::issues::EditIssueInput {
            due: Some(None),
            ..Default::default()
        };
        store.edit_issue("NTTTASK-1", input, "test").unwrap();
    }
    let start = |db: &Path| Store::open(db).unwrap().issue("NTTTASK-1", false, false).unwrap().start.unwrap();
    let mut app = ledger_app(data, "personal", Box::new(NoopEditor));
    super::support::tui_command(&mut app, "transition In Progress");
    assert_eq!(start(&personal), "2026-01-01");
    app.switch_ledger("work").unwrap();
    super::support::tui_command(&mut app, "transition In Progress");
    assert_eq!(start(&work), rs_tickets::clock::today().unwrap().to_string());
}
