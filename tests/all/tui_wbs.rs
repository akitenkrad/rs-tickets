use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};

fn fixture() -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "架空のエピック".into(),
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
                issue_type: "Task".into(),
                summary: "架空の作業".into(),
                parent: Some(epic.key),
                priority: None,
                start: Some("2026-11-25".into()),
                due: Some("2026-12-08".into()),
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
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    (temp, db, app)
}

fn render(app: &App) -> String {
    let (width, height) = (110, 28);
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
fn wbs_screen_draws_terminal_headings_numbers_and_text_gantt() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('3')).unwrap();
    assert!(app.is_wbs());
    let screen = render(&app);
    assert!(screen.contains("1 "), "{screen}");
    assert!(screen.contains("1.1"), "{screen}");
    assert!(screen.contains("架空の作業"), "{screen}");
    assert!(screen.contains('█') || screen.contains('▕'), "{screen}");
    assert!(screen.contains("2026/"), "{screen}");
    assert!(!screen.contains("Window"), "Japanese screen leaked English: {screen}");
}

#[test]
fn wbs_header_count_matches_all_issue_rows() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('3')).unwrap();

    let screen = render(&app);
    assert!(screen.lines().next().unwrap().contains("2 件"), "{screen}");
    assert!(screen.contains("MYTASK-1") && screen.contains("MYTASK-2"), "{screen}");
}

#[test]
fn wbs_moves_zooms_shows_all_and_returns_to_today() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('3')).unwrap();
    let initial = app.wbs_window();
    app.handle_key(Key::Right).unwrap();
    assert_eq!((app.wbs_window().from - initial.from).num_days(), 7);
    app.handle_key(Key::Left).unwrap();
    assert_eq!(app.wbs_window(), initial);
    app.handle_key(Key::Char('+')).unwrap();
    assert!((app.wbs_window().to - app.wbs_window().from).num_days() < (initial.to - initial.from).num_days());
    app.handle_key(Key::Char('-')).unwrap();
    app.handle_key(Key::Char('a')).unwrap();
    assert!(app.wbs_window().from <= chrono::NaiveDate::parse_from_str("2026-11-18", "%Y-%m-%d").unwrap());
    app.handle_key(Key::Char('t')).unwrap();
    assert!(app.wbs_window().from <= rs_tickets::clock::today().unwrap());
    assert!(app.wbs_window().to >= rs_tickets::clock::today().unwrap());
}

#[test]
fn wbs_date_edit_writes_through_store_with_tui_actor() {
    let (_temp, db, mut app) = fixture();
    app.handle_key(Key::Char('3')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char('d')).unwrap();
    for _ in 0..10 {
        app.handle_key(Key::Backspace).unwrap();
    }
    for character in "2026-12-01".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    let issue = Store::open(&db).unwrap().issue("MYTASK-2", false, true).unwrap();
    assert_eq!(issue.start.as_deref(), Some("2026-12-01"));
    assert_eq!(issue.history.unwrap().last().unwrap().actor, "tui");
}

#[test]
fn tab_cycles_list_sprint_and_wbs() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_sprint());
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_wbs());
    app.handle_key(Key::Tab).unwrap();
    assert!(!app.is_sprint() && !app.is_wbs());
}

#[test]
fn wbs_progress_includes_done_subtasks_excluded_by_the_search() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let task = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Task with filtered children".into(),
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
    for (index, status) in ["Done", "Done", "In Progress"].into_iter().enumerate() {
        let child = store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Subtask".into(),
                    summary: format!("Child {index}"),
                    parent: Some(task.key.clone()),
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
        store.transition_issue(&child.key, status, Some(child.version), "test").unwrap();
    }
    drop(store);

    let mut app = App::open_with_editor(&db, None, GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    assert!(app.query().contains("statusCategory != Done"));
    app.handle_key(Key::Char('3')).unwrap();

    assert_eq!(
        app.wbs_progress(&task.key),
        Some(rs_tickets::viz::progress::ProgressCounts {
            done: 2,
            in_progress: 1,
            not_started: 0,
        })
    );
}

#[test]
fn wbs_scrolls_to_keep_the_selected_row_visible_and_draws_only_visible_rows() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    for index in 0..60 {
        store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Task".into(),
                    summary: format!("架空の作業 {index:02}"),
                    parent: None,
                    priority: None,
                    start: Some("2026-11-25".into()),
                    due: Some("2026-12-08".into()),
                    points: None,
                    labels: vec![],
                    description: String::new(),
                },
                "test",
            )
            .unwrap();
    }
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('3')).unwrap();
    for _ in 0..50 {
        app.handle_key(Key::Down).unwrap();
    }
    let screen = render(&app);
    let selected = screen
        .lines()
        .find(|line| line.starts_with("> "))
        .unwrap_or_else(|| panic!("selected row is off screen:\n{screen}"));
    assert!(selected.contains("51"), "{screen}");
    let bars = screen.lines().filter(|line| line.contains('█')).count();
    let rows = screen.lines().filter(|line| line.contains("MYTASK-")).count();
    assert_eq!(bars, rows, "every visible row and only visible rows get a bar:\n{screen}");
}
