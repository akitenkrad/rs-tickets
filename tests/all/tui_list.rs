use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};

fn fixture() -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "My tasks", "test").unwrap();
    let today = rs_tickets::clock::today().unwrap();
    let yesterday = today.pred_opt().unwrap().to_string();
    let today = today.to_string();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "日本語の長いエピック件名".into(),
                parent: None,
                priority: Some("High".into()),
                start: None,
                due: Some(yesterday),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    let task = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Pinned task".into(),
                parent: Some(epic.key),
                priority: Some("Medium".into()),
                start: None,
                due: Some(today),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    store.pin_status("MYTASK", "To Do", true, "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Subtask".into(),
                summary: "Child".into(),
                parent: Some(task.key),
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
    let app = App::open_with_editor(&db, None, GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    (temp, app)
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

fn draw_buffer(app: &App, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    terminal.backend().buffer().clone()
}

fn ascii_column(buffer: &Buffer, width: u16, y: u16, needle: &str) -> Option<u16> {
    let needle = needle.as_bytes();
    (0..width).find(|&x| {
        needle.iter().enumerate().all(|(offset, expected)| {
            x.checked_add(u16::try_from(offset).unwrap())
                .filter(|column| *column < width)
                .is_some_and(|column| buffer[(column, y)].symbol().as_bytes() == [*expected])
        })
    })
}

fn row_with(buffer: &Buffer, width: u16, height: u16, needle: &str) -> u16 {
    (0..height)
        .find(|&y| ascii_column(buffer, width, y, needle).is_some())
        .unwrap_or_else(|| panic!("row containing {needle:?} was not rendered"))
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
}

#[test]
fn list_draws_tree_markers_due_markers_pinned_marker_and_width_safe_summary() {
    let (_temp, mut app) = fixture();
    app.handle_key(Key::Char('Z')).unwrap();
    let screen = render(&app, 86, 18);
    assert!(screen.contains("▼ MYTASK-1"), "{screen}");
    assert!(screen.contains("  ▼ MYTASK-2"), "{screen}");
    assert!(screen.contains("    · MYTASK-3"), "{screen}");
    assert!(screen.contains('!'), "overdue marker: {screen}");
    assert!(screen.contains('*'), "today marker: {screen}");
    assert!(screen.contains('▶'), "pinned marker: {screen}");
    let narrow = render(&app, 42, 12);
    assert!(narrow.contains('…'), "{narrow}");
    assert!(narrow.lines().all(|line| unicode_width::UnicodeWidthStr::width(line) <= 42));
}

#[test]
fn japanese_and_english_statuses_align_priority_and_due_display_columns() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "My tasks", "test").unwrap();
    store.add_status("MYTASK", "今日やる", "new", true, None, "test").unwrap();
    store.allow_transition("MYTASK", Some("To Do"), "今日やる", None, "test").unwrap();
    let due = rs_tickets::clock::today().unwrap().to_string();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "English status".into(),
                parent: None,
                priority: Some("Low".into()),
                start: None,
                due: Some(due.clone()),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    let japanese = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Japanese status".into(),
                parent: None,
                priority: Some("High".into()),
                start: None,
                due: Some(due),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    store.transition_issue(&japanese.key, "今日やる", Some(japanese.version), "test").unwrap();
    drop(store);

    let app = App::open_with_editor(
        &db,
        Some("project = MYTASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    let (width, height) = (110, 28);
    let buffer = draw_buffer(&app, width, height);
    let english_row = row_with(&buffer, width, height, "MYTASK-1");
    let japanese_row = row_with(&buffer, width, height, "MYTASK-2");

    assert_eq!(
        ascii_column(&buffer, width, english_row, "Low"),
        ascii_column(&buffer, width, japanese_row, "High"),
        "priority columns must start at the same display cell"
    );
    assert_eq!(
        ascii_column(&buffer, width, english_row, "2026-"),
        ascii_column(&buffer, width, japanese_row, "2026-"),
        "due columns must start at the same display cell"
    );
}

#[test]
fn wide_status_is_truncated_inside_the_pinned_status_column() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "My tasks", "test").unwrap();
    store.add_status("MYTASK", "今日やる予定です", "new", true, None, "test").unwrap();
    store.allow_transition("MYTASK", Some("To Do"), "今日やる予定です", None, "test").unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Long status".into(),
                parent: None,
                priority: Some("High".into()),
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    store
        .transition_issue(&issue.key, "今日やる予定です", Some(issue.version), "test")
        .unwrap();
    drop(store);

    let app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    let screen = render(&app, 110, 28);
    assert!(screen.contains("▶今日やる予…"), "{screen}");
    assert!(!screen.contains("今日やる予定です"), "{screen}");
}

#[test]
fn zero_total_progress_is_not_rendered() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "My tasks", "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "No subtasks".into(),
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
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "No tasks".into(),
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
    let app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    let screen = render(&app, 110, 28);
    assert!(screen.contains("No subtasks"), "{screen}");
    assert!(screen.contains("No tasks"), "{screen}");
    assert!(!screen.contains("0/0"), "{screen}");
}

#[test]
fn navigation_open_close_detail_parent_and_all_fold_keys_work() {
    let (_temp, mut app) = fixture();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1"]);
    app.handle_key(Key::Right).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2"]);
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char('l')).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2", "MYTASK-3"]);
    app.handle_key(Key::Left).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2"]);
    app.handle_key(Key::Char('l')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Up).unwrap();
    assert_eq!(app.selected_key(), Some("MYTASK-2"));
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_detail());
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Char('h')).unwrap();
    assert_eq!(app.selected_key(), Some("MYTASK-2"));
    app.handle_key(Key::Char('z')).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1"]);
    app.handle_key(Key::Char('Z')).unwrap();
    assert_eq!(app.visible_keys().len(), 3);
}

#[test]
fn list_header_count_includes_collapsed_issues() {
    let (_temp, mut app) = fixture();
    app.handle_key(Key::Char('z')).unwrap();

    let screen = render(&app, 110, 28);
    assert!(screen.contains("rs-tickets · Issues 3 issues"), "{screen}");
    assert_eq!(app.visible_keys(), vec!["MYTASK-1"]);
}

#[test]
fn default_query_done_toggle_search_jql_text_and_error_are_visible() {
    let (_temp, mut app) = fixture();
    assert_eq!(
        app.query(),
        "project = MYTASK AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC"
    );
    app.handle_key(Key::Char('x')).unwrap();
    assert!(!app.query().contains("statusCategory != Done"));
    app.handle_key(Key::Char('/')).unwrap();
    type_text(&mut app, "project = MYTASK ORDER BY key DESC");
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.query(), "project = MYTASK ORDER BY key DESC");
    app.handle_key(Key::Char('/')).unwrap();
    type_text(&mut app, "Pinned");
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.query(), "summary ~ \"Pinned\"");
    app.handle_key(Key::Char('/')).unwrap();
    type_text(&mut app, "due = not-a-date");
    app.handle_key(Key::Enter).unwrap();
    assert!(app.status_message().unwrap().contains("query"));
}

#[test]
fn empty_list_and_movement_boundaries_do_not_panic_and_help_closes_with_escape() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    Store::open(&db).unwrap();
    let mut app = App::open_with_editor(&db, Some("".into()), GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    for key in [Key::Up, Key::Down, Key::Left, Key::Right, Key::Enter] {
        app.handle_key(key).unwrap();
    }
    assert!(app.visible_keys().is_empty());
    app.handle_key(Key::Char('?')).unwrap();
    assert!(render(&app, 70, 14).contains("Key help"));
    app.handle_key(Key::Esc).unwrap();
    assert!(!render(&app, 70, 14).contains("Key help"));
    app.handle_key(Key::Char('q')).unwrap();
    assert!(app.should_quit());
}

#[test]
fn configured_default_query_is_used_and_explicit_query_wins() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    std::fs::write(temp.path().join("config.toml"), "[tui]\ndefault_jql = 'summary ~ configured'\n").unwrap();
    Store::open(&db).unwrap();
    let configured = App::open_with_editor(&db, None, GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    assert_eq!(configured.query(), "summary ~ configured");
    let explicit = App::open_with_editor(
        &db,
        Some("summary ~ explicit".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    assert_eq!(explicit.query(), "summary ~ explicit");
}
