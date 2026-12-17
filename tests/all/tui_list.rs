use jiff::ToSpan as _;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use tempfile::TempDir;
use term_graphics::graphics::{CellPixels, GraphicsDetection, GraphicsMode, GraphicsPreference, GraphicsReason};

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::{CreateIssueInput, EditIssueInput};
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};

fn fixture() -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "My tasks", "test").unwrap();
    let today = rs_tickets::clock::today().unwrap();
    let yesterday = today.yesterday().unwrap().to_string();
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

fn text_column(buffer: &Buffer, width: u16, y: u16, needle: &str) -> Option<u16> {
    (0..width).find(|&x| {
        let mut column = x;
        for character in needle.chars() {
            if column >= width || buffer[(column, y)].symbol() != character.to_string() {
                return false;
            }
            column += u16::try_from(unicode_width::UnicodeWidthChar::width(character).unwrap_or(0)).unwrap();
        }
        true
    })
}

fn buffer_line(buffer: &Buffer, width: u16, y: u16) -> String {
    (0..width).map(|x| buffer[(x, y)].symbol()).collect()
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

fn completion_fixture(child_done: bool, with_grandchild: bool) -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Completion", "test").unwrap();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "Parent epic".into(),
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
    let child = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Child task".into(),
                parent: Some(epic.key),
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
    if with_grandchild {
        store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Subtask".into(),
                    summary: "Grandchild subtask".into(),
                    parent: Some(child.key.clone()),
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
    }
    if child_done {
        store.transition_issue(&child.key, "Done", Some(child.version), "test").unwrap();
    }
    drop(store);
    let app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    (temp, db, app)
}

fn completion_tree_fixture(lang: Lang) -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Completion tree", "test").unwrap();
    let theme = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "Theme".into(),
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
                summary: "Open task".into(),
                parent: Some(theme.key.clone()),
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
    let done_task = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Done task".into(),
                parent: Some(theme.key),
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
                issue_type: "Subtask".into(),
                summary: "Open subtask".into(),
                parent: Some(done_task.key.clone()),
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
    store.transition_issue(&done_task.key, "Done", Some(done_task.version), "setup").unwrap();
    drop(store);
    let app = App::open_with_editor(&db, Some("project = MYTASK".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    (temp, db, app)
}

fn choose_done(app: &mut App) {
    super::support::tui_command(app, "transition");
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
}

fn filter_sort_fixture() -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Filter and sort", "test").unwrap();
    let today = rs_tickets::clock::today().unwrap();
    let yesterday = today.checked_sub(1.day()).unwrap().to_string();
    let tomorrow = today.checked_add(1.day()).unwrap().to_string();
    let later = today.checked_add(3.days()).unwrap().to_string();

    let first_epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "First epic".into(),
                parent: None,
                priority: Some("High".into()),
                start: None,
                due: Some(later.clone()),
                points: None,
                labels: vec!["roadmap".into()],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    let first_bug = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Bug".into(),
                summary: "Parser crash".into(),
                parent: Some(first_epic.key.clone()),
                priority: Some("Highest".into()),
                start: None,
                due: Some(yesterday.clone()),
                points: None,
                labels: vec!["review".into()],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    for (summary, priority, due) in [
        ("Later high task", "High", later.clone()),
        ("Earlier high task", "High", today.to_string()),
        ("Overdue low task", "Low", yesterday.clone()),
    ] {
        store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Task".into(),
                    summary: summary.into(),
                    parent: Some(first_epic.key.clone()),
                    priority: Some(priority.into()),
                    start: None,
                    due: Some(due),
                    points: None,
                    labels: vec![],
                    description: String::new(),
                },
                "test",
            )
            .unwrap();
    }
    for (summary, priority) in [("High subtask", "High"), ("Low subtask", "Low")] {
        store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Subtask".into(),
                    summary: summary.into(),
                    parent: Some(first_bug.key.clone()),
                    priority: Some(priority.into()),
                    start: None,
                    due: Some(tomorrow.clone()),
                    points: None,
                    labels: vec![],
                    description: String::new(),
                },
                "test",
            )
            .unwrap();
    }
    let second_epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "Second epic".into(),
                parent: None,
                priority: Some("Highest".into()),
                start: None,
                due: Some(later),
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
                issue_type: "Bug".into(),
                summary: "Needle target".into(),
                parent: Some(second_epic.key.clone()),
                priority: Some("Low".into()),
                start: None,
                due: Some(today.to_string()),
                points: None,
                labels: vec!["review".into()],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    let done_bug = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Bug".into(),
                summary: "Completed overdue bug".into(),
                parent: Some(second_epic.key),
                priority: Some("Highest".into()),
                start: None,
                due: Some(yesterday),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    store.transition_issue(&done_bug.key, "Done", Some(done_bug.version), "test").unwrap();
    drop(store);

    let app = App::open_with_editor(
        &db,
        Some("project = MYTASK AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    (temp, app)
}

fn done_status_filter_fixture() -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Done status filter", "test").unwrap();
    store.add_status("MYTASK", "Released", "done", false, None, "test").unwrap();
    store.allow_transition("MYTASK", Some("To Do"), "Released", None, "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Open issue".into(),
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
    let released = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Released issue".into(),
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
    store.transition_issue(&released.key, "Released", Some(released.version), "test").unwrap();
    drop(store);

    let app = App::open_with_editor(
        &db,
        Some("project = MYTASK AND statusCategory != Done ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    (temp, app)
}

fn top_level_type_filter_fixture() -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Top-level filters", "test").unwrap();
    store.add_issue_type("MYTASK", "THEME", 1, None, "test").unwrap();
    store.add_issue_type("MYTASK", "EMPTY", 1, None, "test").unwrap();

    let theme = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "THEME".into(),
                summary: "Fictional theme".into(),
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
    let theme_task = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Theme task".into(),
                parent: Some(theme.key),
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
        .transition_issue(&theme_task.key, "In Progress", Some(theme_task.version), "test")
        .unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Subtask".into(),
                summary: "Theme subtask".into(),
                parent: Some(theme_task.key),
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
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "Fictional epic".into(),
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
    let epic_task = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Epic task".into(),
                parent: Some(epic.key),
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
        .transition_issue(&epic_task.key, "In Progress", Some(epic_task.version), "test")
        .unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Orphan task".into(),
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
        Some("project = MYTASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    (temp, app)
}

#[test]
fn list_headings_align_with_issue_columns_in_english_and_japanese() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "My tasks", "test").unwrap();
    store.pin_status("MYTASK", "To Do", true, "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Aligned summary".into(),
                parent: None,
                priority: Some("High".into()),
                start: None,
                due: Some(rs_tickets::clock::today().unwrap().to_string()),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    drop(store);

    for (lang, headings) in [
        (Lang::En, ["Key", "Type", "Status", "Priority", "Due", "Summary", "Progress"]),
        (Lang::Ja, ["キー", "種別", "ステータス", "優先度", "期限", "件名", "進捗"]),
    ] {
        let app = App::open_with_editor(&db, Some("project = MYTASK".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
        let width = 110;
        let buffer = draw_buffer(&app, width, 12);
        let heading_row = 2;
        let issue_row = row_with(&buffer, width, 12, "MYTASK-1");
        let heading_columns = headings.map(|heading| {
            ascii_column(&buffer, width, heading_row, heading)
                .or_else(|| text_column(&buffer, width, heading_row, heading))
                .unwrap_or_else(|| panic!("missing heading {heading:?}"))
        });

        assert_eq!(&heading_columns[..6], &[1, 22, 32, 46, 55, 68]);
        // Every heading after the first must be separated from the one before
        // it; "Priority" once ran straight into "Due".
        for column in &heading_columns[1..6] {
            assert_eq!(
                buffer[(column - 1, heading_row)].symbol(),
                " ",
                "heading at {column} touches the previous one"
            );
        }
        assert_eq!(text_column(&buffer, width, issue_row, "·"), Some(1));
        assert_eq!(ascii_column(&buffer, width, issue_row, "Task"), Some(22));
        assert_eq!(buffer[(32, issue_row)].symbol(), "▶");
        assert_eq!(ascii_column(&buffer, width, issue_row, "High"), Some(46));
        assert_eq!(buffer[(55, issue_row)].symbol(), "*");
        assert_eq!(ascii_column(&buffer, width, issue_row, "Aligned summary"), Some(68));
        assert!(heading_columns[6] > heading_columns[5]);
        assert_eq!(buffer[(heading_columns[0], heading_row)].fg, ratatui::style::Color::DarkGray);
        assert!(
            buffer[(heading_columns[0], heading_row)]
                .modifier
                .contains(ratatui::style::Modifier::BOLD)
        );
    }
}

#[test]
fn empty_list_still_draws_column_headings() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    Store::open(&db).unwrap();
    let app = App::open_with_editor(&db, Some(String::new()), GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();

    let screen = render(&app, 90, 12);
    assert!(screen.contains("Key"), "{screen}");
    assert!(screen.contains("No issues"), "{screen}");
}

#[test]
fn progress_includes_done_subtasks_excluded_by_the_search() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "My tasks", "test").unwrap();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "Epic".into(),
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
    let task = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Task with filtered children".into(),
                parent: Some(epic.key),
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
    app.handle_key(Key::Char('Z')).unwrap();
    let width = 120;
    let buffer = draw_buffer(&app, width, 16);
    let task_row = row_with(&buffer, width, 16, &task.key);
    let line = buffer_line(&buffer, width, task_row);
    assert!(line.contains("2/3"), "{line}");
}

#[test]
fn progress_text_bar_is_only_used_without_image_graphics() {
    let (_temp, mut app) = fixture();
    let width = 110;
    let text_buffer = draw_buffer(&app, width, 14);
    let row = row_with(&text_buffer, width, 14, "MYTASK-1");
    let text_line = buffer_line(&text_buffer, width, row);
    assert!(text_line.contains("0/2"), "{text_line}");
    assert!(text_line.contains('░'), "{text_line}");

    app.set_graphics_detection(GraphicsDetection {
        mode: GraphicsMode::Kitty,
        cell_pixels: Some(CellPixels::new(10, 20)),
        reason: GraphicsReason::Explicit(GraphicsMode::Kitty),
    });
    let image_buffer = draw_buffer(&app, width, 14);
    let row = row_with(&image_buffer, width, 14, "MYTASK-1");
    let image_line = buffer_line(&image_buffer, width, row);
    assert!(image_line.contains("0/2"), "{image_line}");
    assert!(
        !image_line.contains('█') && !image_line.contains('▓') && !image_line.contains('░'),
        "{image_line}"
    );
    assert_eq!(ascii_column(&image_buffer, width, 2, "Progress"), Some(width - 10));
}

#[test]
fn selected_last_issue_remains_visible_below_the_heading() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "My tasks", "test").unwrap();
    for index in 1..=8 {
        store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Task".into(),
                    summary: format!("Issue {index}"),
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
    }
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    for _ in 1..8 {
        app.handle_key(Key::Down).unwrap();
    }

    let (width, height) = (90, 9);
    let buffer = draw_buffer(&app, width, height);
    assert_eq!(ascii_column(&buffer, width, 2, "Key"), Some(1));
    let selected_row = row_with(&buffer, width, height, "MYTASK-8");
    assert!((3..height - 2).contains(&selected_row));
    assert!(buffer[(0, selected_row)].modifier.contains(ratatui::style::Modifier::REVERSED));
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
    assert!(screen.lines().next().unwrap().contains("3 issues"), "{screen}");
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
    assert!(render(&app, 70, 14).contains("Help"));
    app.handle_key(Key::Esc).unwrap();
    assert!(!render(&app, 70, 14).contains("Help"));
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

#[test]
fn space_toggles_the_selected_row_open_and_closed_on_the_list() {
    let (_temp, mut app) = fixture();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1"]);
    app.handle_key(Key::Char(' ')).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2"]);
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2", "MYTASK-3"]);
    // Closing an open row keeps the selection on it.
    app.handle_key(Key::Char(' ')).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2"]);
    assert_eq!(app.selected_key(), Some("MYTASK-2"));
    // A leaf row is left alone: no selection jump to the parent, nothing opens.
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    assert_eq!(app.selected_key(), Some("MYTASK-3"));
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2", "MYTASK-3"]);
    assert!(!app.is_detail());
    app.handle_key(Key::Up).unwrap();
    app.handle_key(Key::Up).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1"]);
}

#[test]
fn list_filter_by_label_keeps_parent_headings_and_counts_matches() {
    let (_temp, mut app) = filter_sort_fixture();
    let original_query = app.query().to_owned();

    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Tab).unwrap();
    }
    type_text(&mut app, "rev");
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(app.query(), original_query);
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2", "MYTASK-8", "MYTASK-9"]);
    let screen = render(&app, 110, 28);
    assert!(screen.lines().next().unwrap().contains("2 issues"), "{screen}");
    assert!(screen.contains("Filter: Labels review"), "{screen}");

    // The parent headings are extras, but custom sorting still uses each parent's own priority.
    app.handle_key(Key::Char('o')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-8", "MYTASK-9", "MYTASK-1", "MYTASK-2"]);
}

#[test]
fn top_level_type_filter_keeps_only_selected_subtrees_and_excludes_orphans() {
    let (_temp, mut app) = top_level_type_filter_fixture();

    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2", "MYTASK-3"]);
    let theme_only = render(&app, 110, 28);
    assert!(theme_only.contains("Filter: Type THEME"), "{theme_only}");
    assert!(!theme_only.contains("MYTASK-4"), "{theme_only}");
    assert!(!theme_only.contains("MYTASK-5"), "{theme_only}");
    assert!(!theme_only.contains("MYTASK-6"), "{theme_only}");

    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2", "MYTASK-3", "MYTASK-4", "MYTASK-5"]);
    assert!(!render(&app, 110, 28).contains("MYTASK-6"));
}

#[test]
fn type_filter_candidates_include_only_hierarchy_one_types_in_project_order() {
    let (_temp, mut app) = top_level_type_filter_fixture();
    app.handle_key(Key::Char('f')).unwrap();

    let screen = render(&app, 80, 24);
    let epic = screen.find("[ ] Epic").unwrap();
    let theme = screen.find("[ ] THEME").unwrap();
    let empty = screen.find("[ ] EMPTY").unwrap();
    assert!(epic < theme && theme < empty, "{screen}");
    assert!(!screen.contains("[ ] Task"), "{screen}");
    assert!(!screen.contains("[ ] Bug"), "{screen}");
    assert!(!screen.contains("[ ] Subtask"), "{screen}");
}

#[test]
fn top_level_type_filter_with_no_issues_matches_nothing() {
    let (_temp, mut app) = top_level_type_filter_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..2 {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();

    assert!(app.visible_keys().is_empty());
    assert!(render(&app, 110, 28).contains("Filter: Type EMPTY"));
}

#[test]
fn top_level_type_filter_combines_with_status_without_other_root_headings() {
    let (_temp, mut app) = top_level_type_filter_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Tab).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2"]);
    let screen = render(&app, 110, 28);
    assert!(screen.contains("Filter: Type THEME · Status In Progress"), "{screen}");
    assert!(!screen.contains("MYTASK-4"), "{screen}");
    assert!(!screen.contains("MYTASK-5"), "{screen}");
}

#[test]
fn overdue_filter_excludes_today_and_completed_issues() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..4 {
        app.handle_key(Key::Tab).unwrap();
    }
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2", "MYTASK-5"]);
    let screen = render(&app, 110, 28);
    assert!(screen.lines().next().unwrap().contains("2 issues"), "{screen}");
    assert!(!screen.contains("Completed overdue bug"), "{screen}");
    assert!(!screen.contains("Needle target"), "today is not overdue: {screen}");
}

#[test]
fn text_filter_matches_summary_substrings() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..5 {
        app.handle_key(Key::Tab).unwrap();
    }
    type_text(&mut app, "crash");
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2"]);
    assert!(render(&app, 110, 28).lines().next().unwrap().contains("1 issues"));
}

#[test]
fn text_filter_matches_key_substrings() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..5 {
        app.handle_key(Key::Tab).unwrap();
    }
    type_text(&mut app, "TASK-9");
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(app.visible_keys(), vec!["MYTASK-8", "MYTASK-9"]);
    assert!(render(&app, 110, 28).lines().next().unwrap().contains("1 issues"));
}

#[test]
fn label_filter_input_narrows_candidates_before_space_selects_one() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Tab).unwrap();
    }
    type_text(&mut app, "rev");
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2", "MYTASK-8", "MYTASK-9"]);
    let screen = render(&app, 110, 28);
    assert!(screen.contains("Filter: Labels review"), "{screen}");
    assert!(screen.lines().next().unwrap().contains("2 issues"), "{screen}");
}

#[test]
fn status_filter_quotes_japanese_values_with_spaces() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Quoted status", "test").unwrap();
    store.add_status("MYTASK", "進行 中", "indeterminate", false, None, "test").unwrap();
    store.allow_transition("MYTASK", Some("To Do"), "進行 中", None, "test").unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Quoted status issue".into(),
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
    store.transition_issue(&issue.key, "進行 中", Some(issue.version), "test").unwrap();
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();

    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Tab).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();

    assert_eq!(app.visible_keys(), vec!["MYTASK-1"]);
    assert!(render(&app, 110, 28).contains("フィルタ: ステータス 進行 中"));
}

#[test]
fn done_status_filter_temporarily_overrides_default_done_exclusion() {
    let (_temp, mut app) = done_status_filter_fixture();
    let original_query = app.query().to_owned();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1"]);

    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Tab).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();

    assert_eq!(app.query(), original_query);
    assert_eq!(app.visible_keys(), vec!["MYTASK-2"]);
    assert!(render(&app, 110, 28).contains("Released issue"));

    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Tab).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();

    assert_eq!(app.query(), original_query);
    assert_eq!(app.visible_keys(), vec!["MYTASK-1"]);

    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Tab).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();

    assert_eq!(app.query(), original_query);
    assert_eq!(app.visible_keys(), vec!["MYTASK-1"]);
    assert!(!render(&app, 110, 28).contains("Released issue"));
}

#[test]
fn filter_modal_scrolls_many_label_candidates_to_the_selection() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Many labels", "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Many labels".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: (0..16).map(|index| format!("label{index:02}")).collect(),
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();

    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Tab).unwrap();
    }
    app.handle_key(Key::Down).unwrap();
    for _ in 0..12 {
        app.handle_key(Key::Down).unwrap();
    }

    let screen = render(&app, 80, 24);
    assert!(screen.contains("label12"), "selected label candidate must remain visible:\n{screen}");
}

#[test]
fn list_filter_survives_backlog_done_and_search_changes_and_c_clears_it() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Tab).unwrap();
    }
    type_text(&mut app, "rev");
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();

    app.handle_key(Key::Char('b')).unwrap();
    assert!(render(&app, 110, 28).contains("Filter: Labels review"));
    app.handle_key(Key::Char('x')).unwrap();
    assert!(render(&app, 110, 28).contains("Filter: Labels review"));
    app.handle_key(Key::Char('/')).unwrap();
    type_text(&mut app, "project = MYTASK ORDER BY key DESC");
    app.handle_key(Key::Enter).unwrap();
    assert!(render(&app, 110, 28).contains("Filter: Labels review"));

    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Char('c')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    let cleared = render(&app, 110, 28);
    assert!(!cleared.contains("Filter:"));
    assert!(cleared.lines().next().unwrap().contains("10 issues"), "{cleared}");
}

#[test]
fn list_priority_sort_orders_each_sibling_level_and_toggles_direction() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('o')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(
        app.visible_keys(),
        vec![
            "MYTASK-8", "MYTASK-9", "MYTASK-1", "MYTASK-2", "MYTASK-6", "MYTASK-7", "MYTASK-4", "MYTASK-3", "MYTASK-5",
        ]
    );
    assert!(render(&app, 110, 28).contains("Sort: Priority ↓"));

    app.handle_key(Key::Char('o')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();
    assert_eq!(app.visible_keys()[..3], ["MYTASK-1", "MYTASK-5", "MYTASK-4"]);
    assert!(render(&app, 110, 28).contains("Sort: Priority ↑"));
}

#[test]
fn resetting_list_sort_restores_the_search_order_by() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('/')).unwrap();
    type_text(&mut app, "project = MYTASK AND statusCategory != Done ORDER BY key DESC");
    app.handle_key(Key::Enter).unwrap();

    app.handle_key(Key::Char('o')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('o')).unwrap();
    for _ in 0..7 {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('Z')).unwrap();

    assert_eq!(
        app.visible_keys(),
        vec![
            "MYTASK-8", "MYTASK-9", "MYTASK-1", "MYTASK-2", "MYTASK-7", "MYTASK-6", "MYTASK-5", "MYTASK-4", "MYTASK-3",
        ]
    );
    assert!(!render(&app, 110, 28).contains("Sort:"));
}

#[test]
fn applying_filter_reveals_matches_once_and_selects_the_first_match() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Tab).unwrap();
    }
    type_text(&mut app, "rev");
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();

    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-2", "MYTASK-8", "MYTASK-9"]);
    assert_eq!(app.selected_key(), Some("MYTASK-2"));

    app.handle_key(Key::Char('z')).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-8"]);

    app.handle_key(Key::Char('r')).unwrap();
    assert_eq!(app.visible_keys(), vec!["MYTASK-1", "MYTASK-8"]);
}

#[test]
fn completing_a_tree_confirms_and_completes_all_unfinished_descendants() {
    let (_temp, db, mut app) = completion_tree_fixture(Lang::Ja);
    assert_eq!(app.selected_key(), Some("MYTASK-1"));
    let done_before = Store::open(&db).unwrap().issue("MYTASK-3", false, false).unwrap();

    choose_done(&mut app);
    let confirmation = render(&app, 100, 24);
    assert!(confirmation.contains("MYTASK-1 と未完了の子課題 2 件を完了にします．"), "{confirmation}");
    assert!(confirmation.contains("MYTASK-2 · MYTASK-4"), "{confirmation}");
    assert!(confirmation.contains("y: すべて完了にする · n/Esc: やめる"), "{confirmation}");
    app.handle_key(Key::Char('y')).unwrap();

    let store = Store::open(&db).unwrap();
    for key in ["MYTASK-1", "MYTASK-2", "MYTASK-3", "MYTASK-4"] {
        assert_eq!(store.issue(key, false, false).unwrap().status, "Done", "{key}");
    }
    let done_after = store.issue("MYTASK-3", false, false).unwrap();
    assert_eq!(done_after.version, done_before.version);
    assert_eq!(done_after.resolved, done_before.resolved);
    assert_eq!(app.status_message(), Some("MYTASK-1 と子課題 2 件を完了にしました"));
}

#[test]
fn cancelling_tree_completion_changes_nothing() {
    let (_temp, db, mut app) = completion_tree_fixture(Lang::En);
    let before = (1..=4)
        .map(|sequence| {
            let key = format!("MYTASK-{sequence}");
            let issue = Store::open(&db).unwrap().issue(&key, false, false).unwrap();
            (key, issue.status, issue.version, issue.resolved)
        })
        .collect::<Vec<_>>();

    choose_done(&mut app);
    app.handle_key(Key::Char('n')).unwrap();

    for (key, status, version, resolved) in before {
        let issue = Store::open(&db).unwrap().issue(&key, false, false).unwrap();
        assert_eq!(issue.status, status, "{key}");
        assert_eq!(issue.version, version, "{key}");
        assert_eq!(issue.resolved, resolved, "{key}");
    }
}

#[test]
fn completing_without_unfinished_descendants_transitions_immediately() {
    let (_temp, db, mut app) = completion_fixture(true, false);

    choose_done(&mut app);

    assert!(!render(&app, 80, 24).contains("Confirm completion"));
    assert_eq!(Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().status, "Done");
}

#[test]
fn moving_to_a_non_done_status_never_asks_for_confirmation() {
    let (_temp, db, mut app) = completion_fixture(false, false);

    super::support::tui_command(&mut app, "transition");
    app.handle_key(Key::Enter).unwrap();

    assert!(!render(&app, 80, 24).contains("Confirm completion"));
    assert_eq!(Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().status, "In Progress");
}

#[test]
fn completion_confirmation_keeps_the_original_version_for_conflict_detection() {
    let (_temp, db, mut app) = completion_tree_fixture(Lang::En);
    choose_done(&mut app);
    let mut outside = Store::open(&db).unwrap();
    outside
        .edit_issue(
            "MYTASK-1",
            EditIssueInput {
                summary: Some("Changed elsewhere".into()),
                if_version: Some(1),
                ..EditIssueInput::default()
            },
            "outside",
        )
        .unwrap();

    app.handle_key(Key::Char('y')).unwrap();

    assert_eq!(app.status_message(), Some("Issue changed elsewhere; reloaded"));
    let store = Store::open(&db).unwrap();
    assert_eq!(store.issue("MYTASK-1", false, false).unwrap().status, "To Do");
    assert_eq!(store.issue("MYTASK-2", false, false).unwrap().status, "To Do");
    assert_eq!(store.issue("MYTASK-3", false, false).unwrap().status, "Done");
    assert_eq!(store.issue("MYTASK-4", false, false).unwrap().status, "To Do");
}

#[test]
fn completing_a_row_that_leaves_the_list_keeps_the_cursor_at_the_same_position() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('Z')).unwrap();
    let before: Vec<String> = app.visible_keys().into_iter().map(str::to_owned).collect();
    // MYTASK-4 is a task without subtasks in the middle of the tree.
    let index = before.iter().position(|key| key == "MYTASK-4").unwrap();
    for _ in 0..index {
        app.handle_key(Key::Down).unwrap();
    }
    let completed = app.selected_key().unwrap().to_owned();
    assert_eq!(completed, before[index]);

    choose_done(&mut app);

    let after: Vec<String> = app.visible_keys().into_iter().map(str::to_owned).collect();
    assert!(!after.contains(&completed), "{after:?}");
    assert_eq!(app.selected_key(), Some(after[index.min(after.len() - 1)].as_str()));
    assert_ne!(app.selected_key(), after.first().map(String::as_str));
}

#[test]
fn filter_text_fields_accept_j_and_k_as_letters() {
    let (_temp, mut app) = filter_sort_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    for _ in 0..5 {
        app.handle_key(Key::Tab).unwrap();
    }
    for character in "jk".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    let screen = render(&app, 110, 30);
    // The footer also shows `jk`, so look at the filter's own text line.
    assert!(screen.lines().any(|line| line.contains("Text: jk")), "{screen}");
}

#[test]
fn in_progress_rows_are_light_blue_and_pinned_rows_light_magenta() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Colors", "test").unwrap();
    let later = rs_tickets::clock::today().unwrap().checked_add(10.days()).unwrap().to_string();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Working on it".into(),
                parent: None,
                priority: None,
                start: None,
                due: Some(later),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    store.transition_issue(&issue.key, "In Progress", Some(issue.version), "test").unwrap();
    // A pinned status (like «今日やる») gets its own colour.
    store.pin_status("MYTASK", "To Do", true, "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Doing it today".into(),
                parent: None,
                priority: None,
                start: None,
                due: Some(rs_tickets::clock::today().unwrap().checked_add(10.days()).unwrap().to_string()),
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
    // The only row is selected; selection adds REVERSED and BOLD but keeps the category colour.
    let buffer = draw_buffer(&app, 110, 12);
    let row = row_with(&buffer, 110, 12, "MYTASK-1");
    let column = ascii_column(&buffer, 110, row, "MYTASK-1").unwrap();
    assert_eq!(buffer[(column, row)].fg, ratatui::style::Color::LightBlue);
    let pinned_row = row_with(&buffer, 110, 12, "MYTASK-2");
    let pinned_column = ascii_column(&buffer, 110, pinned_row, "MYTASK-2").unwrap();
    assert_eq!(buffer[(pinned_column, pinned_row)].fg, ratatui::style::Color::LightMagenta);
}
