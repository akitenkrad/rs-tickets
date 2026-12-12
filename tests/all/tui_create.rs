use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;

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
    let mut store = Store::open(&db).unwrap();
    configure_project(&mut store, required_dates);
    drop(store);
    let app = open(&db, "key = NTTTASK-999", lang);
    (temp, db, app)
}

fn open(db: &std::path::Path, query: &str, lang: Lang) -> App {
    App::open_with_editor(db, Some(query.to_owned()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap()
}

fn press(app: &mut App, keys: &[Key]) {
    for key in keys {
        app.handle_key(*key).unwrap();
    }
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
}

fn screen(app: &App, width: u16, height: u16) -> String {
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
    press(
        &mut app,
        &[Key::Tab, Key::Tab, Key::Tab, Key::Tab, Key::Right, Key::Right, Key::Tab, Key::Tab],
    );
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
