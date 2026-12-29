use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::{CreateIssueInput, EditIssueInput};
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use rs_tickets::tui::ui;

struct Fixture {
    _temp: TempDir,
    db: std::path::PathBuf,
    app: App,
}

fn fixture(lang: Lang) -> Fixture {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let first_epic = store.create_issue(issue("Epic", "First epic", None, None, None, &[]), "test").unwrap();
    store.create_issue(issue("Epic", "Second epic", None, None, None, &[]), "test").unwrap();
    store
        .create_issue(
            issue("Task", "Property target", Some(first_epic.key), Some("High"), Some(1.5), &["a", "b"]),
            "test",
        )
        .unwrap();
    let mut app = App::open_with_editor(&db, Some("key = MYTASK-3".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    app.handle_key(Key::Right).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_detail());
    Fixture { _temp: temp, db, app }
}

fn issue(issue_type: &str, summary: &str, parent: Option<String>, priority: Option<&str>, points: Option<f64>, labels: &[&str]) -> CreateIssueInput {
    CreateIssueInput {
        project: "MYTASK".into(),
        issue_type: issue_type.into(),
        summary: summary.into(),
        parent,
        priority: priority.map(str::to_owned),
        start: None,
        due: None,
        points,
        labels: labels.iter().map(|label| (*label).to_owned()).collect(),
        description: String::new(),
    }
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
}

fn clear_input(app: &mut App) {
    for _ in 0..80 {
        app.handle_key(Key::Backspace).unwrap();
    }
}

fn move_down(app: &mut App, count: usize) {
    for _ in 0..count {
        app.handle_key(Key::Down).unwrap();
    }
}

fn render(app: &App) -> String {
    render_at_width(app, 110)
}

fn render_at_width(app: &App, width: u16) -> String {
    render_at_size(app, width, 30)
}

fn render_at_size(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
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

fn open_parent_picker(app: &mut App) {
    super::support::tui_command(app, "prop");
    move_down(app, 5);
    app.handle_key(Key::Enter).unwrap();
}

fn open_filtered_detail(db: &std::path::Path, key: &str, hierarchy: i64, lang: Lang) -> App {
    let mut app = App::open_with_editor(db, Some(format!("key = {key}")), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    if hierarchy <= 0 {
        app.handle_key(Key::Right).unwrap();
        app.handle_key(Key::Down).unwrap();
    }
    if hierarchy < 0 {
        app.handle_key(Key::Right).unwrap();
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_detail());
    app
}

#[test]
fn summary_save_records_tui_history_and_keeps_updated_properties_open() {
    let mut fixture = fixture(Lang::En);
    super::support::tui_command(&mut fixture.app, "prop");
    fixture.app.handle_key(Key::Enter).unwrap();
    clear_input(&mut fixture.app);
    fixture.app.handle_key(Key::Enter).unwrap();
    assert!(fixture.app.status_message().unwrap().contains("must not be empty"));
    assert_eq!(Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap().version, 1);

    type_text(&mut fixture.app, "Edited property");
    fixture.app.handle_key(Key::Enter).unwrap();

    let issue = Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, true).unwrap();
    assert_eq!(issue.summary, "Edited property");
    assert!(
        issue
            .history
            .unwrap()
            .iter()
            .any(|event| event.actor == "tui" && event.field.as_deref() == Some("summary"))
    );
    let screen = render(&fixture.app);
    assert!(screen.contains("Properties") && screen.contains("Summary: Edited property"), "{screen}");
}

#[test]
fn priority_can_be_selected_and_cleared_with_none() {
    let mut fixture = fixture(Lang::En);
    super::support::tui_command(&mut fixture.app, "prop");
    move_down(&mut fixture.app, 2);
    fixture.app.handle_key(Key::Enter).unwrap();
    fixture.app.handle_key(Key::Down).unwrap();
    fixture.app.handle_key(Key::Enter).unwrap();
    assert_eq!(
        Store::open(&fixture.db)
            .unwrap()
            .issue("MYTASK-3", false, false)
            .unwrap()
            .priority
            .as_deref(),
        Some("Medium")
    );

    fixture.app.handle_key(Key::Enter).unwrap();
    move_down(&mut fixture.app, 3);
    fixture.app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap().priority, None);
    assert!(render(&fixture.app).contains("Priority: None"));
}

#[test]
fn points_accept_decimal_clear_to_none_and_reject_invalid_or_negative_input() {
    let mut fixture = fixture(Lang::En);
    super::support::tui_command(&mut fixture.app, "prop");
    move_down(&mut fixture.app, 3);
    fixture.app.handle_key(Key::Enter).unwrap();
    clear_input(&mut fixture.app);
    type_text(&mut fixture.app, "2.75");
    fixture.app.handle_key(Key::Enter).unwrap();
    assert_eq!(
        Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap().story_points,
        Some(2.75)
    );

    fixture.app.handle_key(Key::Enter).unwrap();
    clear_input(&mut fixture.app);
    fixture.app.handle_key(Key::Enter).unwrap();
    let cleared = Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap();
    assert_eq!(cleared.story_points, None);
    let version = cleared.version;

    fixture.app.handle_key(Key::Enter).unwrap();
    type_text(&mut fixture.app, "not-a-number");
    fixture.app.handle_key(Key::Enter).unwrap();
    assert!(fixture.app.status_message().unwrap().contains("non-negative number"));
    assert!(render(&fixture.app).contains("not-a-number"));
    assert_eq!(
        Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap().version,
        version
    );

    clear_input(&mut fixture.app);
    type_text(&mut fixture.app, "-1");
    fixture.app.handle_key(Key::Enter).unwrap();
    assert!(fixture.app.status_message().unwrap().contains("non-negative number"));
    assert_eq!(
        Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap().version,
        version
    );
}

#[test]
fn labels_are_saved_as_additions_and_removals() {
    let mut fixture = fixture(Lang::En);
    super::support::tui_command(&mut fixture.app, "prop");
    move_down(&mut fixture.app, 4);
    fixture.app.handle_key(Key::Enter).unwrap();
    clear_input(&mut fixture.app);
    type_text(&mut fixture.app, "b c");
    fixture.app.handle_key(Key::Enter).unwrap();

    let issue = Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, true).unwrap();
    assert_eq!(issue.labels, vec!["b", "c"]);
    let history = issue.history.unwrap();
    assert!(
        history
            .iter()
            .any(|event| event.kind == "label_removed" && event.old.as_deref() == Some("a"))
    );
    assert!(
        history
            .iter()
            .any(|event| event.kind == "label_added" && event.new.as_deref() == Some("c"))
    );
}

#[test]
fn parent_can_be_filtered_by_summary_and_replaced_with_history_and_detail_summary() {
    let mut fixture = fixture(Lang::En);
    open_parent_picker(&mut fixture.app);
    assert!(render(&fixture.app).contains("Choose parent"));
    type_text(&mut fixture.app, "jk");
    let no_matches = render(&fixture.app);
    assert!(no_matches.contains("Filter: jk"), "{no_matches}");
    assert!(no_matches.contains("No matches"), "{no_matches}");
    fixture.app.handle_key(Key::Enter).unwrap();
    assert!(render(&fixture.app).contains("Choose parent"));
    fixture.app.handle_key(Key::Backspace).unwrap();
    fixture.app.handle_key(Key::Backspace).unwrap();
    type_text(&mut fixture.app, "second");
    let filtered = render(&fixture.app);
    assert!(filtered.contains("MYTASK-2  Second epic"), "{filtered}");
    assert!(!filtered.contains("MYTASK-1  First epic"), "{filtered}");
    fixture.app.handle_key(Key::Enter).unwrap();

    let issue = Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, true).unwrap();
    assert_eq!(issue.parent.as_deref(), Some("MYTASK-2"));
    assert!(
        issue
            .history
            .unwrap()
            .iter()
            .any(|event| event.actor == "tui" && event.field.as_deref() == Some("parent"))
    );
    let screen = render(&fixture.app);
    assert!(screen.contains("Properties"), "{screen}");
    fixture.app.handle_key(Key::Esc).unwrap();
    let detail = render(&fixture.app);
    assert!(detail.contains("Parent: MYTASK-2 · Second epic"), "{detail}");
}

#[test]
fn task_can_choose_no_parent() {
    let mut fixture = fixture(Lang::En);
    let mut store = Store::open(&fixture.db).unwrap();
    let descendant = store
        .create_issue(issue("Subtask", "Must not be a parent", Some("MYTASK-3".into()), None, None, &[]), "test")
        .unwrap();
    store.create_project("OTHER", "Other project", "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "OTHER".into(),
                issue_type: "Epic".into(),
                summary: "Wrong project".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    drop(store);
    open_parent_picker(&mut fixture.app);
    let picker = render(&fixture.app);
    assert!(picker.contains("> No parent"), "{picker}");
    assert!(!picker.contains("MYTASK-3  Property target"), "{picker}");
    assert!(!picker.contains(&descendant.key), "{picker}");
    assert!(!picker.contains("OTHER-1"), "{picker}");
    fixture.app.handle_key(Key::Enter).unwrap();

    assert_eq!(Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap().parent, None);
    assert!(render(&fixture.app).contains("Parent: None"));
}

#[test]
fn subtask_candidates_are_tasks_and_bugs_without_no_parent() {
    let mut fixture = fixture(Lang::En);
    let bug = Store::open(&fixture.db)
        .unwrap()
        .create_issue(issue("Bug", "Bug parent", Some("MYTASK-1".into()), None, None, &[]), "test")
        .unwrap();
    let subtask = Store::open(&fixture.db)
        .unwrap()
        .create_issue(issue("Subtask", "Nested target", Some("MYTASK-3".into()), None, None, &[]), "test")
        .unwrap();
    fixture.app = open_filtered_detail(&fixture.db, &subtask.key, -1, Lang::En);

    open_parent_picker(&mut fixture.app);
    let picker = render(&fixture.app);
    assert!(picker.contains("MYTASK-3  Property target"), "{picker}");
    assert!(picker.contains(&format!("{}  Bug parent", bug.key)), "{picker}");
    assert!(!picker.contains("No parent"), "{picker}");
    assert!(!picker.contains("MYTASK-1  First epic"), "{picker}");
}

#[test]
fn epic_parent_change_is_rejected_without_opening_picker() {
    let fixture = fixture(Lang::Ja);
    let mut app = open_filtered_detail(&fixture.db, "MYTASK-1", 1, Lang::Ja);
    open_parent_picker(&mut app);

    let screen = render(&app);
    assert!(!screen.contains("親の選択"), "{screen}");
    assert!(app.status_message().unwrap().contains("エピックには親を付けられません"));
    assert!(screen.contains("プロパティ"), "{screen}");
}

#[test]
fn done_candidates_are_toggled_and_done_current_parent_stays_first() {
    let mut fixture = fixture(Lang::En);
    let mut store = Store::open(&fixture.db).unwrap();
    let open = store
        .create_issue(issue("Epic", "Newest open epic", None, None, None, &[]), "test")
        .unwrap();
    for key in ["MYTASK-1", "MYTASK-2"] {
        let version = store.issue(key, false, false).unwrap().version;
        store.transition_issue(key, "Done", Some(version), "test").unwrap();
    }
    drop(store);

    open_parent_picker(&mut fixture.app);
    let default = render(&fixture.app);
    assert!(default.contains("MYTASK-1  First epic (current)"), "{default}");
    assert!(default.contains(&format!("{}  Newest open epic", open.key)), "{default}");
    assert!(default.find("MYTASK-1").unwrap() < default.find(&open.key).unwrap(), "{default}");
    assert!(!default.contains("MYTASK-2  Second epic"), "{default}");
    fixture.app.handle_key(Key::Tab).unwrap();
    let including_done = render(&fixture.app);
    assert!(including_done.contains("Including completed"), "{including_done}");
    assert!(including_done.contains("MYTASK-2  Second epic"), "{including_done}");
}

#[test]
fn escape_from_parent_picker_returns_without_writing() {
    let mut fixture = fixture(Lang::En);
    let before = Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap().version;
    open_parent_picker(&mut fixture.app);
    type_text(&mut fixture.app, "second");
    fixture.app.handle_key(Key::Esc).unwrap();

    let unchanged = Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap();
    assert_eq!(unchanged.parent.as_deref(), Some("MYTASK-1"));
    assert_eq!(unchanged.version, before);
    let screen = render(&fixture.app);
    assert!(screen.contains("Properties"), "{screen}");
    assert!(!screen.contains("Choose parent"), "{screen}");
}

#[test]
fn issue_hidden_in_folded_list_can_change_parent_from_wbs_detail() {
    let mut fixture = fixture(Lang::En);
    fixture.app.handle_key(Key::Esc).unwrap();
    fixture.app.handle_key(Key::Char('z')).unwrap();
    fixture.app.handle_key(Key::Char('4')).unwrap();
    fixture.app.handle_key(Key::Down).unwrap();
    fixture.app.handle_key(Key::Enter).unwrap();
    assert!(fixture.app.is_detail());

    open_parent_picker(&mut fixture.app);
    type_text(&mut fixture.app, "second");
    fixture.app.handle_key(Key::Enter).unwrap();

    assert_eq!(
        Store::open(&fixture.db)
            .unwrap()
            .issue("MYTASK-3", false, false)
            .unwrap()
            .parent
            .as_deref(),
        Some("MYTASK-2")
    );
}

#[test]
fn parent_picker_scrolls_to_keep_a_selection_visible_with_many_candidates() {
    let mut fixture = fixture(Lang::En);
    let mut store = Store::open(&fixture.db).unwrap();
    for index in 0..40 {
        store
            .create_issue(issue("Epic", &format!("Candidate {index:02}"), None, None, None, &[]), "test")
            .unwrap();
    }
    drop(store);
    open_parent_picker(&mut fixture.app);
    move_down(&mut fixture.app, 42);

    let screen = render_at_size(&fixture.app, 80, 16);
    assert!(screen.contains("> MYTASK-2  Second epic"), "{screen}");
}

#[test]
fn issue_type_can_change_to_same_hierarchy_choice() {
    let mut fixture = fixture(Lang::En);
    super::support::tui_command(&mut fixture.app, "prop");
    fixture.app.handle_key(Key::Down).unwrap();
    fixture.app.handle_key(Key::Enter).unwrap();
    fixture.app.handle_key(Key::Down).unwrap();
    fixture.app.handle_key(Key::Enter).unwrap();

    assert_eq!(
        Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap().issue_type,
        "Bug"
    );
    assert!(render(&fixture.app).contains("Type: Bug"));
}

#[test]
fn consecutive_property_saves_use_the_new_version() {
    let mut fixture = fixture(Lang::En);
    super::support::tui_command(&mut fixture.app, "prop");
    fixture.app.handle_key(Key::Enter).unwrap();
    clear_input(&mut fixture.app);
    type_text(&mut fixture.app, "First save");
    fixture.app.handle_key(Key::Enter).unwrap();
    move_down(&mut fixture.app, 3);
    fixture.app.handle_key(Key::Enter).unwrap();
    clear_input(&mut fixture.app);
    type_text(&mut fixture.app, "3.5");
    fixture.app.handle_key(Key::Enter).unwrap();

    let issue = Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap();
    assert_eq!(issue.summary, "First save");
    assert_eq!(issue.story_points, Some(3.5));
    assert_eq!(issue.version, 3);
    assert!(render(&fixture.app).contains("Properties"));
}

#[test]
fn property_save_conflict_does_not_overwrite_and_closes_modal_after_reload() {
    let mut fixture = fixture(Lang::En);
    super::support::tui_command(&mut fixture.app, "prop");
    fixture.app.handle_key(Key::Enter).unwrap();
    clear_input(&mut fixture.app);
    type_text(&mut fixture.app, "TUI change");
    let mut outside = Store::open(&fixture.db).unwrap();
    outside
        .edit_issue(
            "MYTASK-3",
            EditIssueInput {
                summary: Some("Outside change".into()),
                if_version: Some(1),
                ..EditIssueInput::default()
            },
            "cli",
        )
        .unwrap();

    fixture.app.handle_key(Key::Enter).unwrap();

    assert!(fixture.app.status_message().unwrap().contains("changed elsewhere"));
    assert_eq!(
        Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap().summary,
        "Outside change"
    );
    let screen = render(&fixture.app);
    assert!(!screen.contains("Properties"), "{screen}");
    assert!(screen.contains("Outside change"), "{screen}");
}

#[test]
fn q_is_inserted_while_property_text_input_is_open() {
    let mut fixture = fixture(Lang::En);
    super::support::tui_command(&mut fixture.app, "prop");
    fixture.app.handle_key(Key::Enter).unwrap();
    fixture.app.handle_key(Key::Char('q')).unwrap();

    assert!(!fixture.app.should_quit());
    assert!(fixture.app.is_detail());
    assert!(render(&fixture.app).contains("Property targetq"));
}

#[test]
fn prop_opens_properties_from_list() {
    let mut fixture = fixture(Lang::En);
    fixture.app.handle_key(Key::Esc).unwrap();
    assert!(!fixture.app.is_detail());
    super::support::tui_command(&mut fixture.app, "prop");
    assert!(render(&fixture.app).contains("Properties"));
}

#[test]
fn property_footer_and_help_are_localized_in_english_and_japanese() {
    for (lang, help) in [(Lang::En, ":prop"), (Lang::Ja, ":prop")] {
        let mut fixture = fixture(lang);
        super::support::show_full_footer(&mut fixture.app);
        let detail = render_at_width(&fixture.app, 180);
        assert!(!detail.contains(" p "), "{detail}");
        fixture.app.handle_key(Key::Char('?')).unwrap();
        fixture.app.handle_key(Key::Tab).unwrap();
        assert!(render(&fixture.app).contains(help));
    }
}
