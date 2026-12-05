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
    let height = 30;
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

#[test]
fn summary_save_records_tui_history_and_keeps_updated_properties_open() {
    let mut fixture = fixture(Lang::En);
    fixture.app.handle_key(Key::Char('p')).unwrap();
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
    fixture.app.handle_key(Key::Char('p')).unwrap();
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
    fixture.app.handle_key(Key::Char('p')).unwrap();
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
    fixture.app.handle_key(Key::Char('p')).unwrap();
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
fn parent_can_be_replaced_cleared_and_invalid_key_keeps_input_without_writing() {
    let mut fixture = fixture(Lang::En);
    fixture.app.handle_key(Key::Char('p')).unwrap();
    move_down(&mut fixture.app, 5);
    fixture.app.handle_key(Key::Enter).unwrap();
    clear_input(&mut fixture.app);
    type_text(&mut fixture.app, "MYTASK-2");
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

    fixture.app.handle_key(Key::Enter).unwrap();
    clear_input(&mut fixture.app);
    fixture.app.handle_key(Key::Enter).unwrap();
    let detached = Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap();
    assert_eq!(detached.parent, None);
    let version = detached.version;

    fixture.app.handle_key(Key::Enter).unwrap();
    type_text(&mut fixture.app, "MYTASK-404");
    fixture.app.handle_key(Key::Enter).unwrap();
    assert!(fixture.app.status_message().unwrap().contains("not found"));
    assert!(render(&fixture.app).contains("MYTASK-404"));
    let unchanged = Store::open(&fixture.db).unwrap().issue("MYTASK-3", false, false).unwrap();
    assert_eq!(unchanged.parent, None);
    assert_eq!(unchanged.version, version);
}

#[test]
fn issue_type_can_change_to_same_hierarchy_choice() {
    let mut fixture = fixture(Lang::En);
    fixture.app.handle_key(Key::Char('p')).unwrap();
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
    fixture.app.handle_key(Key::Char('p')).unwrap();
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
    fixture.app.handle_key(Key::Char('p')).unwrap();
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
    fixture.app.handle_key(Key::Char('p')).unwrap();
    fixture.app.handle_key(Key::Enter).unwrap();
    fixture.app.handle_key(Key::Char('q')).unwrap();

    assert!(!fixture.app.should_quit());
    assert!(fixture.app.is_detail());
    assert!(render(&fixture.app).contains("Property targetq"));
}

#[test]
fn p_does_not_open_properties_from_list() {
    let mut fixture = fixture(Lang::En);
    fixture.app.handle_key(Key::Esc).unwrap();
    assert!(!fixture.app.is_detail());
    fixture.app.handle_key(Key::Char('p')).unwrap();
    assert!(!render(&fixture.app).contains("Properties"));
}

#[test]
fn property_footer_and_help_are_localized_in_english_and_japanese() {
    for (lang, footer, help) in [(Lang::En, "properties", "p properties"), (Lang::Ja, "プロパティ", "p プロパティ")] {
        let mut fixture = fixture(lang);
        let detail = render_at_width(&fixture.app, 180);
        assert!(detail.contains(footer), "{detail}");
        fixture.app.handle_key(Key::Char('?')).unwrap();
        assert!(render(&fixture.app).contains(help));
    }
}
