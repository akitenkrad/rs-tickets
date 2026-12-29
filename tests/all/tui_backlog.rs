use std::path::{Path, PathBuf};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::store::sprints::CreateSprintInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};

fn project_fixture() -> (TempDir, PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    Store::open(&db).unwrap().create_project("MYTASK", "Tasks", "test").unwrap();
    (temp, db)
}

fn create_issue(store: &mut Store, issue_type: &str, summary: &str, parent: Option<String>) -> String {
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: issue_type.into(),
                summary: summary.into(),
                parent,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap()
        .key
}

fn create_sprint(store: &mut Store, name: &str) -> i64 {
    store
        .create_sprint(
            CreateSprintInput {
                project: "MYTASK".into(),
                name: Some(name.into()),
                start: None,
                end: None,
                goal: None,
            },
            "test",
        )
        .unwrap()
        .sprint
        .id
}

fn open_app(db: &Path, query: &str, lang: Lang) -> App {
    App::open_with_editor(db, Some(query.into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap()
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
}

fn render(app: &App, width: u16, height: u16) -> String {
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
fn backlog_key_filters_restores_and_search_clears_the_backlog_mode() {
    let (_temp, db) = project_fixture();
    let mut store = Store::open(&db).unwrap();
    let backlog = create_issue(&mut store, "Task", "Backlog issue", None);
    let sprint_issue = create_issue(&mut store, "Task", "Sprint issue", None);
    let done = create_issue(&mut store, "Task", "Done issue", None);
    let done_version = store.issue(&done, false, false).unwrap().version;
    store.transition_issue(&done, "Done", Some(done_version), "test").unwrap();
    let sprint = create_sprint(&mut store, "Week-48");
    store.add_to_sprint(sprint, std::slice::from_ref(&sprint_issue), "test").unwrap();
    drop(store);

    let original = "project = MYTASK ORDER BY key ASC";
    let mut app = open_app(&db, original, Lang::En);
    app.handle_key(Key::Char('b')).unwrap();
    assert_eq!(
        app.query(),
        "project = MYTASK AND sprint is EMPTY AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC"
    );
    assert_eq!(app.visible_keys(), vec![backlog.as_str()]);
    assert!(render(&app, 110, 28).lines().nth(1).unwrap().trim_start().starts_with("Backlog"));

    app.handle_key(Key::Char('b')).unwrap();
    assert_eq!(app.query(), original);
    assert!(app.visible_keys().contains(&sprint_issue.as_str()));

    app.handle_key(Key::Char('b')).unwrap();
    app.handle_key(Key::Char('/')).unwrap();
    type_text(&mut app, original);
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.query(), original);
    assert!(!render(&app, 110, 28).lines().nth(1).unwrap().contains("Backlog"));
    app.handle_key(Key::Char('b')).unwrap();
    assert!(app.query().contains("sprint is EMPTY"));
}

#[test]
fn backlog_uses_the_parent_sprint_for_subtasks() {
    let (_temp, db) = project_fixture();
    let mut store = Store::open(&db).unwrap();
    let parent = create_issue(&mut store, "Task", "Parent in sprint", None);
    let subtask = create_issue(&mut store, "Subtask", "Inherited sprint", Some(parent.clone()));
    let visible = create_issue(&mut store, "Task", "Backlog task", None);
    let sprint = create_sprint(&mut store, "Week-48");
    store.add_to_sprint(sprint, std::slice::from_ref(&parent), "test").unwrap();
    drop(store);

    let mut app = open_app(&db, "project = MYTASK ORDER BY key ASC", Lang::En);
    app.handle_key(Key::Char('b')).unwrap();
    assert_eq!(app.visible_keys(), vec![visible.as_str()]);
    assert!(!app.visible_keys().contains(&parent.as_str()));
    assert!(!app.visible_keys().contains(&subtask.as_str()));
}

#[test]
fn list_issue_can_be_added_to_a_future_sprint_and_disappears_from_backlog() {
    let (_temp, db) = project_fixture();
    let mut store = Store::open(&db).unwrap();
    let issue = create_issue(&mut store, "Task", "Plan me", None);
    let sprint = create_sprint(&mut store, "Week-49");
    drop(store);

    let mut app = open_app(&db, "project = MYTASK", Lang::En);
    app.handle_key(Key::Char('b')).unwrap();
    super::support::tui_command(&mut app, "sprint move");
    assert!(render(&app, 90, 24).contains("Week-49"));
    app.handle_key(Key::Enter).unwrap();

    assert!(app.visible_keys().is_empty());
    assert_eq!(Store::open(&db).unwrap().issue(&issue, false, false).unwrap().sprint.unwrap().id, sprint);
}

#[test]
fn detail_uses_the_displayed_issue_when_adding_a_nested_issue_to_a_sprint() {
    let (_temp, db) = project_fixture();
    let mut store = Store::open(&db).unwrap();
    let epic = create_issue(&mut store, "Epic", "Folded epic", None);
    let task = create_issue(&mut store, "Task", "Nested task", Some(epic));
    let sprint = create_sprint(&mut store, "Detail target");
    drop(store);

    let mut app = open_app(&db, "project = MYTASK ORDER BY key ASC", Lang::En);
    app.handle_key(Key::Char('l')).unwrap();
    app.handle_key(Key::Down).unwrap();
    assert_eq!(app.selected_key(), Some(task.as_str()));
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_detail());
    super::support::tui_command(&mut app, "sprint move");
    assert!(render(&app, 90, 24).contains("Detail target"));
    app.handle_key(Key::Enter).unwrap();

    assert!(app.is_detail());
    assert_eq!(Store::open(&db).unwrap().issue(&task, false, false).unwrap().sprint.unwrap().id, sprint);
}

#[test]
fn current_sprint_choice_marks_current_and_can_move_the_issue_to_backlog() {
    let (_temp, db) = project_fixture();
    let mut store = Store::open(&db).unwrap();
    let issue = create_issue(&mut store, "Task", "Already planned", None);
    let sprint = create_sprint(&mut store, "Current sprint");
    store.add_to_sprint(sprint, std::slice::from_ref(&issue), "test").unwrap();
    drop(store);

    let mut app = open_app(&db, "project = MYTASK", Lang::En);
    super::support::tui_command(&mut app, "sprint move");
    let modal = render(&app, 90, 24);
    assert!(modal.contains("Move to backlog"), "{modal}");
    assert!(modal.contains("Current sprint (current)"), "{modal}");
    app.handle_key(Key::Enter).unwrap();

    assert!(Store::open(&db).unwrap().issue(&issue, false, false).unwrap().sprint.is_none());
}

#[test]
fn epic_and_subtask_report_why_they_cannot_be_added_to_a_sprint() {
    let (_temp, db) = project_fixture();
    let mut store = Store::open(&db).unwrap();
    let epic = create_issue(&mut store, "Epic", "Epic", None);
    let task = create_issue(&mut store, "Task", "Parent", Some(epic));
    let subtask = create_issue(&mut store, "Subtask", "Subtask", Some(task));
    create_sprint(&mut store, "Week-50");
    drop(store);

    let mut app = open_app(&db, "project = MYTASK ORDER BY key ASC", Lang::Ja);
    super::support::tui_command(&mut app, "sprint move");
    assert_eq!(app.status_message(), Some("エピックはスプリントに入れられません"));

    app.handle_key(Key::Char('l')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char('l')).unwrap();
    app.handle_key(Key::Down).unwrap();
    assert_eq!(app.selected_key(), Some(subtask.as_str()));
    super::support::tui_command(&mut app, "sprint move");
    assert_eq!(app.status_message(), Some("サブタスクは親のタスクを入れてください"));
}

#[test]
fn issue_move_reports_when_no_active_or_future_sprint_exists() {
    let (_temp, db) = project_fixture();
    let mut store = Store::open(&db).unwrap();
    create_issue(&mut store, "Task", "Unplanned", None);
    drop(store);

    let mut app = open_app(&db, "project = MYTASK", Lang::Ja);
    super::support::tui_command(&mut app, "sprint move");
    assert_eq!(
        app.status_message(),
        Some("入れられるスプリントがありません．スプリント画面の N で作れます")
    );
    assert!(!render(&app, 90, 24).contains("課題の出し入れ"));
}

#[test]
fn detail_shows_open_sprint_name_and_dash_for_backlog_or_closed_sprint() {
    let (_temp, db) = project_fixture();
    let mut store = Store::open(&db).unwrap();
    let open_issue = create_issue(&mut store, "Task", "Open sprint issue", None);
    let backlog_issue = create_issue(&mut store, "Task", "Backlog issue", None);
    let closed_issue = create_issue(&mut store, "Task", "Closed sprint issue", None);
    let open_sprint = create_sprint(&mut store, "Week-48");
    store.add_to_sprint(open_sprint, std::slice::from_ref(&open_issue), "test").unwrap();
    let closed_sprint = create_sprint(&mut store, "Old sprint");
    store.add_to_sprint(closed_sprint, std::slice::from_ref(&closed_issue), "test").unwrap();
    let version = store.issue(&closed_issue, false, false).unwrap().version;
    store.transition_issue(&closed_issue, "Done", Some(version), "test").unwrap();
    store.start_sprint(closed_sprint, "test").unwrap();
    store.complete_sprint(closed_sprint, "backlog", "test").unwrap();
    drop(store);

    let mut app = open_app(&db, "project = MYTASK ORDER BY key ASC", Lang::En);
    app.handle_key(Key::Enter).unwrap();
    let open = render(&app, 90, 32);
    assert!(open.contains("Sprint: Week-48"), "{open}");
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Down).unwrap();
    assert_eq!(app.selected_key(), Some(backlog_issue.as_str()));
    app.handle_key(Key::Enter).unwrap();
    let backlog = render(&app, 90, 32);
    assert!(backlog.contains("Sprint: -"), "{backlog}");
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Down).unwrap();
    assert_eq!(app.selected_key(), Some(closed_issue.as_str()));
    app.handle_key(Key::Enter).unwrap();
    let closed = render(&app, 90, 32);
    assert!(closed.contains("Sprint: -"), "{closed}");
    assert!(!closed.contains("Old sprint"), "{closed}");
}

#[test]
fn list_and_detail_help_moves_sprint_writes_to_commands() {
    let (_temp, db) = project_fixture();
    let mut store = Store::open(&db).unwrap();
    create_issue(&mut store, "Task", "Help target", None);
    drop(store);

    let mut app = open_app(&db, "project = MYTASK", Lang::En);
    super::support::show_full_footer(&mut app);
    let list = render(&app, 160, 28);
    assert!(!list.contains("m  sprint") && list.contains("b  Backlog"), "{list}");
    app.handle_key(Key::Char('?')).unwrap();
    let keys = render(&app, 160, 32);
    assert!(keys.contains("b Backlog"), "{keys}");
    app.handle_key(Key::Tab).unwrap();
    let commands = render(&app, 160, 32);
    assert!(commands.contains(":sprint move"), "{commands}");

    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('?')).unwrap();
    let keys = render(&app, 160, 32);
    assert!(!keys.contains("m sprint"), "{keys}");
    app.handle_key(Key::Tab).unwrap();
    let commands = render(&app, 160, 32);
    assert!(commands.contains(":sprint move"), "{commands}");
}
