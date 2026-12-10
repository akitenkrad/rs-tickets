use ratatui::Terminal;
use ratatui::backend::TestBackend;
use rusqlite::{Connection, params};
use tempfile::tempdir;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::store::sprints::CreateSprintInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use rs_tickets::tui::ui;
use term_graphics::graphics::GraphicsPreference;

use super::support::{json, run};

fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    Store::open(&db).unwrap().create_project("TASK", "Tasks", "test").unwrap();
    (temp, db)
}

fn issue(store: &mut Store, summary: &str, points: Option<f64>) -> String {
    store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
                issue_type: "Task".into(),
                summary: summary.into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap()
        .key
}

fn sprint(store: &mut Store, name: &str) -> i64 {
    store
        .create_sprint(
            CreateSprintInput {
                project: "TASK".into(),
                name: Some(name.into()),
                start: Some("2026-01-01".into()),
                end: Some("2026-01-07".into()),
                goal: None,
            },
            "test",
        )
        .unwrap()
        .sprint
        .id
}

#[test]
fn velocity_uses_current_membership_and_resolution_at_completion_without_added_at_filter() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let counted = issue(&mut store, "Counted", Some(5.0));
    let late = issue(&mut store, "Resolved later", Some(8.0));
    let removed = issue(&mut store, "Removed", Some(13.0));
    let no_points = issue(&mut store, "No points", None);
    let sprint_id = sprint(&mut store, "Sprint 1");
    drop(store);

    let connection = Connection::open(&db).unwrap();
    connection
        .execute(
            "UPDATE sprints SET state = 'closed', completed_at = '2026-02-01T00:00:00Z' WHERE id = ?1",
            [sprint_id],
        )
        .unwrap();
    for key in [&counted, &late, &removed, &no_points] {
        connection
            .execute(
                "INSERT INTO sprint_issues(sprint_id, issue_key, added_at) VALUES (?1, ?2, '2026-03-01T00:00:00Z')",
                params![sprint_id, key],
            )
            .unwrap();
    }
    connection
        .execute(
            "UPDATE sprint_issues SET removed_at = '2026-01-20T00:00:00Z' WHERE issue_key = ?1",
            [&removed],
        )
        .unwrap();
    connection
        .execute(
            "UPDATE issues SET resolved_at = '2026-01-31T23:59:59Z' WHERE key IN (?1, ?2)",
            params![counted, no_points],
        )
        .unwrap();
    connection
        .execute("UPDATE issues SET resolved_at = '2026-02-01T00:00:01Z' WHERE key = ?1", [&late])
        .unwrap();
    drop(connection);

    let view = Store::open(&db).unwrap().velocity("TASK", 6).unwrap();
    assert_eq!(view.sprints.len(), 1);
    assert_eq!(view.sprints[0].completed_points, 5.0);
    assert_eq!(view.sprints[0].completed_issues, 2);
    assert_eq!(view.average_last_3, Some(5.0));
}

#[test]
fn sprint_velocity_json_has_the_documented_shape() {
    let (_temp, db) = fixture();
    let value = json(&run(&db, &["sprint", "velocity", "--project", "TASK"]));
    assert_eq!(value["sprints"], serde_json::json!([]));
    assert!(value["average_last_3"].is_null());
}

fn app(db: &std::path::Path) -> App {
    App::open_with_editor(
        db,
        Some("project = TASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap()
}

fn render(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    (0..height)
        .map(|y| (0..width).map(|x| terminal.backend().buffer()[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn point_formatting_normalizes_negative_zero() {
    assert_eq!(rs_tickets::text::format_points(-0.0), "0");
    assert_eq!(rs_tickets::text::format_points(0.0), "0");
    assert_eq!(rs_tickets::text::format_points(2.5), "2.5");
    assert_eq!(rs_tickets::text::format_points_one_decimal(-0.0), "0.0");
}

#[test]
fn planning_summary_shows_load_bar_unestimated_and_no_negative_zero() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let planned = issue(&mut store, "Planned", Some(12.0));
    let unestimated = issue(&mut store, "Unestimated", None);
    let completed = issue(&mut store, "Completed", Some(10.0));
    let target = sprint(&mut store, "Target");
    let closed = sprint(&mut store, "Closed");
    store.add_to_sprint(target, &[planned, unestimated], "test").unwrap();
    store.add_to_sprint(closed, std::slice::from_ref(&completed), "test").unwrap();
    drop(store);
    let connection = Connection::open(&db).unwrap();
    connection
        .execute(
            "UPDATE sprints SET state = 'closed', completed_at = '2026-01-08T00:00:00Z' WHERE id = ?1",
            [closed],
        )
        .unwrap();
    connection
        .execute("UPDATE issues SET resolved_at = '2026-01-07T00:00:00Z' WHERE key = ?1", [&completed])
        .unwrap();
    drop(connection);

    let mut app = app(&db);
    app.handle_key(Key::Char('3')).unwrap();
    let screen = render(&app, 120, 30);
    assert!(screen.contains("Planned 12 · completed 0 · velocity 10.0"), "{screen}");
    assert!(screen.contains("Load 120%"), "{screen}");
    assert!(screen.contains("████████████████████"), "{screen}");
    assert!(screen.contains("Unestimated 1"), "{screen}");
    assert!(!screen.contains("Planned -0"), "{screen}");
    assert!(!screen.contains("completed -0"), "{screen}");

    let connection = Connection::open(&db).unwrap();
    connection.execute("UPDATE sprints SET state = 'future' WHERE id = ?1", [closed]).unwrap();
    drop(connection);
    let redrawn = render(&app, 120, 30);
    assert!(
        redrawn.contains("velocity 10.0"),
        "drawing must use the velocity cached at planning-screen entry: {redrawn}"
    );

    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    for label in ["Load", "Unestimated"] {
        let (column, row) = (0..30)
            .find_map(|row| {
                (0..120).find_map(|column| {
                    label
                        .chars()
                        .enumerate()
                        .all(|(offset, character)| {
                            column + (offset as u16) < 120 && buffer[(column + offset as u16, row)].symbol() == character.to_string()
                        })
                        .then_some((column, row))
                })
            })
            .unwrap_or_else(|| panic!("missing styled label {label}"));
        assert_eq!(buffer[(column, row)].fg, ratatui::style::Color::Yellow, "{label}");
    }
}

#[test]
fn empty_planning_sprint_shows_actionable_dim_message() {
    let (_temp, db) = fixture();
    sprint(&mut Store::open(&db).unwrap(), "Empty");
    let mut app = app(&db);
    app.handle_key(Key::Char('3')).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    let message = "No issues. Press > in Backlog to add";
    let row = (0..24)
        .find(|&y| (0..120).map(|x| buffer[(x, y)].symbol()).collect::<String>().contains(message))
        .expect("empty sprint message");
    let column = (0..120).find(|&x| buffer[(x, row)].symbol() == "N").expect("message start");
    assert_eq!(buffer[(column, row)].fg, ratatui::style::Color::DarkGray);

    let mut japanese = App::open_with_editor(
        &db,
        Some("project = TASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    japanese.handle_key(Key::Char('3')).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(160, 24)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &japanese)).unwrap();
    let buffer = terminal.backend().buffer();
    let message = "課題がありません．Backlog で > を押して追加";
    assert!((0..24).any(|row| {
        (0..160).any(|start| {
            let mut column = start;
            message.chars().all(|character| {
                let matches = column < 160 && buffer[(column, row)].symbol() == character.to_string();
                column += u16::try_from(unicode_width::UnicodeWidthChar::width(character).unwrap_or(0)).unwrap();
                matches
            })
        })
    }));
}

#[test]
fn planning_screen_moves_marked_issues_as_one_operation_and_undoes_together() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = issue(&mut store, "First", Some(2.0));
    let second = issue(&mut store, "Second", Some(3.0));
    let sprint_id = sprint(&mut store, "Sprint plan");
    drop(store);

    let mut app = app(&db);
    app.handle_key(Key::Char('3')).unwrap();
    assert!(app.is_planning());
    assert_eq!(app.planning_backlog_keys(), vec![first.as_str(), second.as_str()]);
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Char('>')).unwrap();
    assert!(app.planning_backlog_keys().is_empty());
    assert_eq!(app.planning_sprint_keys(), vec![first.as_str(), second.as_str()]);
    assert_eq!(Store::open(&db).unwrap().sprint(sprint_id, true).unwrap().issues.unwrap().len(), 2);

    app.handle_key(Key::Char('u')).unwrap();
    app.handle_key(Key::Char('y')).unwrap();
    assert_eq!(app.planning_backlog_keys(), vec![first.as_str(), second.as_str()]);
}

#[test]
fn planning_points_filter_and_cursor_identity_survive_edits() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let alpha = issue(&mut store, "Alpha target", None);
    let beta = issue(&mut store, "Beta", Some(3.0));
    sprint(&mut store, "Sprint plan");
    drop(store);
    let mut app = app(&db);
    app.handle_key(Key::Char('3')).unwrap();
    app.handle_key(Key::Char('p')).unwrap();
    app.handle_key(Key::Char('8')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().issue(&alpha, false, false).unwrap().story_points, Some(8.0));
    assert_eq!(app.planning_selected_key(), Some(alpha.as_str()));

    let connection = Connection::open(&db).unwrap();
    connection
        .execute("UPDATE issues SET summary = 'Changed in database' WHERE key = ?1", [&beta])
        .unwrap();
    drop(connection);

    app.handle_key(Key::Char('/')).unwrap();
    for character in "Beta".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.planning_backlog_keys(), vec![beta.as_str()]);
}

#[test]
fn planning_does_not_remove_completed_issue_from_sprint() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let key = issue(&mut store, "Completed", Some(5.0));
    let sprint_id = sprint(&mut store, "Sprint plan");
    store.add_to_sprint(sprint_id, std::slice::from_ref(&key), "test").unwrap();
    let version = store.issue(&key, false, false).unwrap().version;
    store.transition_issue(&key, "Done", Some(version), "test").unwrap();
    drop(store);

    let mut app = app(&db);
    app.handle_key(Key::Char('3')).unwrap();
    app.handle_key(Key::Right).unwrap();
    app.handle_key(Key::Char('<')).unwrap();
    assert_eq!(app.planning_sprint_keys(), vec![key.as_str()]);
    assert!(app.status_message().unwrap().contains("Skipped 1"));
}

#[test]
fn planning_points_typing_replaces_the_current_value() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let key = issue(&mut store, "Estimated", Some(3.0));
    sprint(&mut store, "Sprint plan");
    drop(store);
    let mut app = app(&db);
    app.handle_key(Key::Char('3')).unwrap();
    app.handle_key(Key::Char('p')).unwrap();
    app.handle_key(Key::Char('8')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().issue(&key, false, false).unwrap().story_points, Some(8.0));

    // Backspace edits the current value instead of replacing it.
    app.handle_key(Key::Char('p')).unwrap();
    app.handle_key(Key::Backspace).unwrap();
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().issue(&key, false, false).unwrap().story_points, Some(5.0));
}
