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
    app_with_lang(db, Lang::En)
}

fn app_with_lang(db: &std::path::Path, lang: Lang) -> App {
    App::open_with_editor(
        db,
        Some("project = TASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        lang,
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
    press(&mut app, &[Key::Char('3')]);
    let narrow = render(&app, 100, 24);
    let first = narrow.lines().position(|line| line.contains("No issues. Press m in")).unwrap();
    assert!(narrow.lines().skip(first + 1).any(|line| line.contains("Backlog to add")), "{narrow}");
    press(&mut app, &[Key::Right]);
    let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    let message = "No issues. Press m in Backlog to add";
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
    press(&mut japanese, &[Key::Char('3'), Key::Right]);
    let mut terminal = Terminal::new(TestBackend::new(160, 24)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &japanese)).unwrap();
    let buffer = terminal.backend().buffer();
    let message = "課題がありません．Backlog で m を押して追加";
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
fn planning_screen_moves_marked_issues_as_one_operation() {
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
    super::support::tui_command(&mut app, "sprint add");
    assert!(app.planning_backlog_keys().is_empty());
    assert_eq!(app.planning_sprint_keys(), vec![first.as_str(), second.as_str()]);
    assert_eq!(Store::open(&db).unwrap().sprint(sprint_id, true).unwrap().issues.unwrap().len(), 2);
    assert_eq!(Store::open(&db).unwrap().operations(1, false).unwrap().operations[0].kind, "sprint_add");
}

#[test]
fn planning_move_key_moves_marked_issues_as_one_operation() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = issue(&mut store, "First", Some(2.0));
    let second = issue(&mut store, "Second", Some(3.0));
    let third = issue(&mut store, "Third", None);
    let sprint_id = sprint(&mut store, "Sprint-50");
    let previous_op = store.operations(1, false).unwrap().operations[0].id;
    drop(store);

    let mut app = app(&db);
    press(
        &mut app,
        &[Key::Char('3'), Key::Char(' '), Key::Down, Key::Char(' '), Key::Down, Key::Char('m')],
    );
    assert_eq!(app.planning_backlog_keys(), vec![third.as_str()]);
    assert_eq!(app.planning_sprint_keys(), vec![first.as_str(), second.as_str()]);
    assert_eq!(app.planning_selected_key(), Some(third.as_str()));
    assert_eq!(app.status_message(), Some("Added 2 issues to Sprint-50"));
    assert!(!render(&app, 120, 24).contains("marked"));
    press(&mut app, &[Key::Right]);
    assert_eq!(app.planning_selected_key(), Some(first.as_str()));
    let store = Store::open(&db).unwrap();
    assert_eq!(store.sprint(sprint_id, true).unwrap().issues.unwrap().len(), 2);
    let operations = store.operations(2, false).unwrap().operations;
    assert_eq!(operations[0].kind, "sprint_add");
    assert_eq!(operations[1].id, previous_op);
}

#[test]
fn planning_move_key_round_trip_keeps_source_focus_and_selects_the_destination_issue() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let already_in_sprint = issue(&mut store, "Already in sprint", None);
    let first = issue(&mut store, "First", None);
    let next = issue(&mut store, "Next", None);
    let next_in_sprint = issue(&mut store, "Next in sprint", None);
    let sprint_id = sprint(&mut store, "Sprint-50");
    store
        .add_to_sprint(sprint_id, &[already_in_sprint.clone(), next_in_sprint.clone()], "test")
        .unwrap();
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3'), Key::Char('m')]);
    assert_eq!(app.status_message(), Some("Added TASK-2 to Sprint-50"));
    assert_eq!(app.planning_selected_key(), Some(next.as_str()));
    press(&mut app, &[Key::Right]);
    assert_eq!(app.planning_selected_key(), Some(first.as_str()));
    press(&mut app, &[Key::Char('m')]);
    assert_eq!(app.status_message(), Some("Moved TASK-2 to Backlog"));
    assert_eq!(app.cursor(), 1);
    assert_eq!(app.planning_selected_key(), Some(next_in_sprint.as_str()));
    assert_eq!(app.planning_sprint_keys(), vec![&already_in_sprint, &next_in_sprint]);
    assert_eq!(app.planning_backlog_keys(), vec![&first, &next]);
    press(&mut app, &[Key::Left]);
    assert_eq!(app.planning_selected_key(), Some(first.as_str()));
}

#[test]
fn planning_move_key_repeats_at_the_same_backlog_row() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = issue(&mut store, "First", None);
    let second = issue(&mut store, "Second", None);
    let third = issue(&mut store, "Third", None);
    sprint(&mut store, "Sprint-50");
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3'), Key::Down, Key::Char('m')]);
    assert_eq!(app.cursor(), 1);
    assert_eq!(app.planning_selected_key(), Some(third.as_str()));
    press(&mut app, &[Key::Char('m')]);
    assert_eq!(app.cursor(), 0);
    assert_eq!(app.planning_selected_key(), Some(first.as_str()));
    assert_eq!(app.planning_sprint_keys(), vec![&second, &third]);
}

#[test]
fn planning_move_without_a_sprint_explains_how_to_create_one() {
    let (_temp, db) = fixture();
    let first = issue(&mut Store::open(&db).unwrap(), "First", None);
    for (lang, message) in [
        (Lang::En, "No sprint selected. Use :sprint new to create one"),
        (Lang::Ja, "スプリントが選択されていません．:sprint new で作成できます"),
    ] {
        let mut app = app_with_lang(&db, lang);
        press(&mut app, &[Key::Char('3'), Key::Char('m')]);
        assert_eq!(app.status_message(), Some(message));
        super::support::tui_command(&mut app, "sprint add");
        assert_eq!(app.status_message(), Some(message));
        assert_eq!(app.planning_backlog_keys(), vec![first.as_str()]);
    }
}

#[test]
fn planning_move_key_on_empty_sprint_is_unavailable() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = issue(&mut store, "First", None);
    let sprint_id = sprint(&mut store, "Sprint-50");
    let previous_op = store.operations(1, false).unwrap().operations[0].id;
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3'), Key::Right, Key::Char('m')]);
    assert_eq!(app.status_message(), Some(rs_tickets::i18n::tui_command_unavailable(Lang::En)));
    assert_eq!(app.planning_backlog_keys(), vec![first.as_str()]);
    let store = Store::open(&db).unwrap();
    assert!(store.sprint(sprint_id, true).unwrap().issues.unwrap().is_empty());
    assert_eq!(store.operations(1, false).unwrap().operations[0].id, previous_op);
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
    super::support::tui_command(&mut app, "points");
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
    super::support::tui_command(&mut app, "backlog");
    assert_eq!(app.planning_sprint_keys(), vec![key.as_str()]);
    assert!(app.status_message().unwrap().contains("Skipped 1"));
}

#[test]
fn planning_move_reports_success_and_skipped_issues_together() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let done = issue(&mut store, "Completed", None);
    let todo = issue(&mut store, "Still to do", None);
    let sprint_id = sprint(&mut store, "Sprint-50");
    store.add_to_sprint(sprint_id, &[done.clone(), todo.clone()], "test").unwrap();
    let version = store.issue(&done, false, false).unwrap().version;
    store.transition_issue(&done, "Done", Some(version), "test").unwrap();
    let previous_op = store.operations(1, false).unwrap().operations[0].id;
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3'), Key::Right, Key::Char('m')]);
    assert_eq!(app.status_message(), Some("Skipped 1 completed issue(s)"));
    assert_eq!(app.planning_sprint_keys(), vec![&done, &todo]);
    assert_eq!(Store::open(&db).unwrap().operations(1, false).unwrap().operations[0].id, previous_op);

    press(&mut app, &[Key::Char(' '), Key::Down, Key::Char(' '), Key::Up, Key::Char('m')]);
    assert_eq!(app.status_message(), Some("Moved TASK-2 to Backlog · Skipped 1 completed issue(s)"));
    assert_eq!(app.planning_sprint_keys(), vec![done.as_str()]);
    assert_eq!(app.planning_selected_key(), Some(done.as_str()));
    press(&mut app, &[Key::Left]);
    assert_eq!(app.planning_selected_key(), Some(todo.as_str()));
}

#[test]
fn planning_move_commands_keep_focus_and_report_results_in_japanese() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = issue(&mut store, "First", None);
    let second = issue(&mut store, "Second", None);
    let third = issue(&mut store, "Third", None);
    let fourth = issue(&mut store, "Fourth", None);
    sprint(&mut store, "Sprint-50");
    drop(store);

    let mut app = app_with_lang(&db, Lang::Ja);
    press(&mut app, &[Key::Char('3')]);
    super::support::tui_command(&mut app, "sprint add");
    assert_eq!(app.status_message(), Some("TASK-1 を Sprint-50 に入れました"));
    assert_eq!(app.planning_selected_key(), Some(second.as_str()));

    press(&mut app, &[Key::Char(' '), Key::Down, Key::Char(' ')]);
    super::support::tui_command(&mut app, "sprint add");
    assert_eq!(app.status_message(), Some("2 件を Sprint-50 に入れました"));
    assert_eq!(app.planning_selected_key(), Some(fourth.as_str()));
    press(&mut app, &[Key::Right]);
    assert_eq!(app.planning_selected_key(), Some(third.as_str()));

    super::support::tui_command(&mut app, "backlog");
    assert_eq!(app.status_message(), Some("TASK-3 を Backlog に戻しました"));
    assert_eq!(app.planning_selected_key(), Some(second.as_str()));
    press(&mut app, &[Key::Char(' '), Key::Up, Key::Char(' ')]);
    super::support::tui_command(&mut app, "backlog");
    assert_eq!(app.status_message(), Some("2 件を Backlog に戻しました"));
    assert_eq!(app.planning_selected_key(), None);
    assert!(app.planning_sprint_keys().is_empty());
    assert_eq!(app.planning_backlog_keys(), vec![&first, &second, &third, &fourth]);
}

#[test]
fn planning_move_reports_the_write_error_alongside_skipped_issues() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let done = issue(&mut store, "Completed", None);
    let todo = issue(&mut store, "Still to do", None);
    let sprint_id = sprint(&mut store, "Sprint-50");
    store.add_to_sprint(sprint_id, &[done.clone(), todo.clone()], "test").unwrap();
    let version = store.issue(&done, false, false).unwrap().version;
    store.transition_issue(&done, "Done", Some(version), "test").unwrap();
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3'), Key::Right, Key::Char(' '), Key::Down, Key::Char(' ')]);
    Connection::open(&db)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_planning_move BEFORE UPDATE ON sprint_issues
             BEGIN SELECT RAISE(ABORT, 'rejected planning move'); END;",
        )
        .unwrap();
    press(&mut app, &[Key::Char('m')]);
    let status = app.status_message().unwrap();
    assert!(status.contains("rejected planning move"), "{status}");
    assert!(status.contains("Skipped 1 completed issue(s)"), "{status}");
    assert!(!status.contains("Moved"), "{status}");
    assert_eq!(app.planning_sprint_keys(), vec![&done, &todo]);
}

#[test]
fn planning_move_shows_the_after_write_warning_and_skipped_count() {
    let (temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let done = issue(&mut store, "Completed", None);
    let todo = issue(&mut store, "Still to do", None);
    let sprint_id = sprint(&mut store, "Sprint-50");
    store.add_to_sprint(sprint_id, &[done.clone(), todo.clone()], "test").unwrap();
    let version = store.issue(&done, false, false).unwrap().version;
    store.transition_issue(&done, "Done", Some(version), "test").unwrap();
    drop(store);
    let path = super::support::toml_string(temp.path().to_str().unwrap());
    std::fs::write(rs_tickets::config::path(&db), format!("[snapshot]\npath = {path}\n")).unwrap();

    let mut app = app(&db);
    press(
        &mut app,
        &[Key::Char('3'), Key::Right, Key::Char(' '), Key::Down, Key::Char(' '), Key::Char('m')],
    );
    let status = app.status_message().unwrap();
    let warning = rs_tickets::i18n::snapshot_warning(Lang::En, "");
    assert!(status.starts_with(&warning), "{status}");
    assert!(status.ends_with(" · Skipped 1 completed issue(s)"), "{status}");
    assert!(!status.contains("Moved"), "{status}");
    assert_eq!(app.planning_backlog_keys(), vec![todo.as_str()]);
    assert_eq!(app.planning_sprint_keys(), vec![done.as_str()]);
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
    super::support::tui_command(&mut app, "points");
    app.handle_key(Key::Char('8')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().issue(&key, false, false).unwrap().story_points, Some(8.0));

    // Backspace edits the current value instead of replacing it.
    super::support::tui_command(&mut app, "points");
    app.handle_key(Key::Backspace).unwrap();
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().issue(&key, false, false).unwrap().story_points, Some(5.0));
}

fn planning_issue(store: &mut Store, kind: &str, summary: &str, parent: Option<&str>, due: Option<String>, labels: &[&str]) -> String {
    store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
                issue_type: kind.into(),
                summary: summary.into(),
                parent: parent.map(str::to_owned),
                due,
                labels: labels.iter().map(|label| (*label).to_owned()).collect(),
                priority: None,
                start: None,
                points: None,
                description: String::new(),
            },
            "test",
        )
        .unwrap()
        .key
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

#[test]
fn planning_groups_start_by_due_state_and_headings_never_target_issues() {
    let _clock = super::support::environment_lock();
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let urgent = planning_issue(&mut store, "Epic", "Urgent parent", None, None, &[]);
    let quiet = planning_issue(&mut store, "Epic", "Quiet parent", None, None, &[]);
    let future = planning_issue(&mut store, "Task", "Quiet child", Some(&quiet), None, &[]);
    let today = rs_tickets::clock::today().unwrap();
    let soon = planning_issue(
        &mut store,
        "Task",
        "Soon child",
        Some(&urgent),
        Some(rs_tickets::time::saturating_add_days(today, 1).to_string()),
        &[],
    );
    let overdue = planning_issue(
        &mut store,
        "Task",
        "Overdue child",
        Some(&urgent),
        Some(rs_tickets::time::saturating_add_days(today, -1).to_string()),
        &[],
    );
    let orphan = issue(&mut store, "Orphan", None);
    let sprint_id = sprint(&mut store, "Plan");
    let version = store.issue(&urgent, false, false).unwrap().version;
    store.transition_issue(&urgent, "Done", Some(version), "test").unwrap();
    drop(store);
    let connection = Connection::open(&db).unwrap();
    connection
        .execute("UPDATE issues SET archived_at = updated_at WHERE key = ?1", [&urgent])
        .unwrap();
    drop(connection);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3')]);
    let screen = render(&app, 120, 26);
    assert!(screen.contains(&format!("▾ {urgent} Urgent parent  2  overdue 1")), "{screen}");
    assert!(
        screen.contains(&format!("▸ {quiet} Quiet parent  1")) && screen.contains("▸ (no parent)"),
        "{screen}"
    );
    assert!(!screen.contains("Quiet child"), "{screen}");
    assert_eq!(app.planning_backlog_keys(), vec![&overdue, &soon, &future, &orphan]);
    assert_eq!(app.planning_selected_key(), None);
    press(&mut app, &[Key::Down, Key::Up]);
    for command in ["sprint add", "sprint add 1", "points", "points 9"] {
        super::support::tui_command(&mut app, command);
        assert_eq!(
            app.status_message(),
            Some(rs_tickets::i18n::tui_command_unavailable(Lang::En)),
            "{command}"
        );
    }
    for key in ['s', 'O', 'm'] {
        press(&mut app, &[Key::Char(key)]);
        assert_eq!(app.status_message(), Some(rs_tickets::i18n::tui_command_unavailable(Lang::En)));
    }
    assert!(Store::open(&db).unwrap().sprint(sprint_id, true).unwrap().issues.unwrap().is_empty());
    assert_eq!(Store::open(&db).unwrap().issue(&overdue, false, false).unwrap().story_points, None);

    press(&mut app, &[Key::Down, Key::Char('p')]);
    assert_eq!(app.planning_selected_key(), Some(overdue.as_str()));
    press(&mut app, &[Key::Char('p')]);
    assert_eq!(app.planning_selected_key(), Some(overdue.as_str()));
    press(&mut app, &[Key::Char('z'), Key::Char('G')]);
    assert_eq!(app.planning_selected_key(), None);
    press(&mut app, &[Key::Enter, Key::Down]);
    assert_eq!(app.planning_selected_key(), Some(orphan.as_str()));
    press(&mut app, &[Key::Char('g'), Key::Char('Z')]);
    render(&app, 120, 16);
    press(&mut app, &[Key::Ctrl('d')]);
    assert!(app.cursor() > 0);
    press(&mut app, &[Key::Ctrl('u')]);
    assert_eq!(app.cursor(), 0);
    press(&mut app, &[Key::Char('o'), Key::Char('o')]);
    assert_eq!(app.planning_backlog_keys(), vec![&future, &soon, &overdue, &orphan]);
    press(&mut app, &[Key::Char('o'), Key::Char('o')]);
    assert_eq!(app.planning_backlog_keys(), vec![&overdue, &soon, &future, &orphan]);
}

#[test]
fn planning_search_is_live_and_restores_folds_and_filter_on_escape() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = planning_issue(&mut store, "Epic", "first", None, None, &[]);
    let second = planning_issue(&mut store, "Epic", "設計 見直し", None, None, &[]);
    let marked = planning_issue(&mut store, "Task", "Hidden child", Some(&first), None, &[]);
    let found = planning_issue(&mut store, "Task", "Match TODAY", Some(&second), None, &["team-blue"]);
    let sprint_id = sprint(&mut store, "Plan");
    drop(store);
    let mut app = app(&db);
    press(
        &mut app,
        &[Key::Char('3'), Key::Char(' '), Key::Down, Key::Char(' '), Key::Up, Key::Enter],
    );
    let folded = render(&app, 120, 26);
    assert!(folded.contains("▸ ") && folded.contains("*1"), "{folded}");
    press(&mut app, &[Key::Char('1'), Key::Char('3'), Key::Char('r'), Key::Char('/')]);
    type_text(&mut app, "parent:\"設計 見直し\"　label:TEAM-BLUE today");
    assert_eq!(app.planning_backlog_keys(), vec![found.as_str()]);
    let searching = render(&app, 120, 26);
    assert!(
        searching.contains("Backlog 1/2") && searching.contains("marked 1") && searching.contains("Match TODAY"),
        "{searching}"
    );
    assert!(searching.lines().last().unwrap().contains("1 / 2"), "{searching}");
    assert!(!searching.contains("Hidden child"), "{searching}");
    press(&mut app, &[Key::Enter, Key::Char('/')]);
    type_text(&mut app, " missing");
    assert!(app.planning_backlog_keys().is_empty());
    press(&mut app, &[Key::Esc]);
    assert_eq!(app.planning_backlog_keys(), vec![found.as_str()]);
    press(&mut app, &[Key::Esc]);
    let cleared = render(&app, 120, 26);
    assert!(
        cleared.contains(&format!("▸ {first} first  1  *1")) && cleared.contains(&format!("▸ {second}")),
        "{cleared}"
    );
    press(&mut app, &[Key::Char('/')]);
    type_text(&mut app, "\"設計 見直し");
    assert_eq!(app.planning_backlog_keys(), vec![found.as_str()]);
    press(&mut app, &[Key::Enter]);
    super::support::tui_command(&mut app, "points 7");
    let store = Store::open(&db).unwrap();
    assert_eq!(store.issue(&marked, false, false).unwrap().story_points, Some(7.0));
    assert_eq!(store.issue(&found, false, false).unwrap().story_points, None);
    drop(store);
    super::support::tui_command(&mut app, "sprint add");
    assert_eq!(app.planning_sprint_keys(), vec![marked.as_str()]);
    assert_eq!(Store::open(&db).unwrap().sprint(sprint_id, true).unwrap().issues.unwrap().len(), 1);
}

#[test]
fn planning_search_checks_exact_parent_numbers_and_due_boundaries() {
    let _clock = super::support::environment_lock();
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = planning_issue(&mut store, "Epic", "first", None, None, &[]);
    let second = planning_issue(&mut store, "Epic", "second", None, None, &[]);
    drop(store);
    let connection = Connection::open(&db).unwrap();
    for (key, seq) in [(first, 268), (second, 2681)] {
        connection
            .execute(
                "UPDATE issues SET key = ?1, seq = ?2 WHERE key = ?3",
                params![format!("TASK-{seq}"), seq, key],
            )
            .unwrap();
    }
    drop(connection);
    let mut store = Store::open(&db).unwrap();
    let today = rs_tickets::clock::today().unwrap();
    let date = |offset| Some(rs_tickets::time::saturating_add_days(today, offset).to_string());
    let overdue = planning_issue(&mut store, "Task", "tool rs-tickets: cli", Some("TASK-268"), date(-1), &[]);
    let boundary = planning_issue(&mut store, "Task", "Boundary", Some("TASK-2681"), date(14), &[]);
    let later = planning_issue(&mut store, "Task", "Later", Some("TASK-2681"), date(15), &[]);
    let none = issue(&mut store, "Without due", None);
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3')]);
    for (query, expected) in [
        ("parent:268", vec![&overdue]),
        ("PARENT:2681", vec![&boundary, &later]),
        ("due:2w TYPE:as status:\"TO DO\" priority:none", vec![&overdue, &boundary]),
        ("due:0d", vec![&overdue]),
        ("due:overdue", vec![&overdue]),
        ("due:none parent:none", vec![&none]),
        ("rs-tickets:", vec![&overdue]),
        ("due:abc due: label:", vec![&overdue, &boundary, &later, &none]),
    ] {
        press(&mut app, &[Key::Char('/')]);
        type_text(&mut app, query);
        assert_eq!(app.planning_backlog_keys(), expected, "{query}");
        if query.starts_with("due:abc") {
            assert!(render(&app, 120, 26).lines().last().unwrap().contains("ignored"));
        }
        press(&mut app, &[Key::Esc]);
    }
}

#[test]
fn planning_focus_and_filter_keep_columns_based_on_unfiltered_rows() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let due = planning_issue(&mut store, "Task", "Earlier", None, Some("2020-06-15".to_owned()), &[]);
    store.add_issue_type("TASK", "Defect", 0, None, "test").unwrap();
    let undated = planning_issue(&mut store, "Defect", "Undated", None, None, &[]);
    let sprint_id = sprint(&mut store, "Plan");
    let member = issue(&mut store, "Sprint member", None);
    store.add_to_sprint(sprint_id, &[member], "test").unwrap();
    drop(store);
    let connection = Connection::open(&db).unwrap();
    connection.execute("UPDATE issues SET priority = 'High' WHERE key = ?1", [&due]).unwrap();
    connection
        .execute("UPDATE issues SET story_points = 2 WHERE key = ?1", [&undated])
        .unwrap();
    drop(connection);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3')]);
    assert_eq!(app.planning_backlog_keys(), vec![&due, &undated]);
    let screen = render(&app, 120, 24);
    let heading = screen.lines().find(|line| line.contains("Backlog 2")).unwrap();
    assert_eq!(heading.chars().position(|character| character == '┐'), Some(89), "{screen}");
    assert!(heading.contains("sort: due") && heading.contains("Sprint 1"), "{screen}");
    let columns = screen.lines().find(|line| line.contains("Priority")).unwrap();
    assert!(columns.split('│').nth(1).unwrap().contains("Type"), "{screen}");
    assert!(!columns.split('│').nth(3).unwrap().contains("Type"), "{screen}");
    assert!(screen.contains("2020-06-15"), "{screen}");
    press(&mut app, &[Key::Char('/'), Key::Char('U'), Key::Enter]);
    let filtered = render(&app, 120, 24);
    assert!(
        filtered
            .lines()
            .any(|line| line.contains("Priority") && line.contains("Type") && line.contains("Due")),
        "{filtered}"
    );
    press(&mut app, &[Key::Esc, Key::Char('o')]);
    assert_eq!(app.planning_backlog_keys(), vec![&undated, &due]);
    press(&mut app, &[Key::Char('l')]);
    let focused = render(&app, 120, 24);
    let heading = focused.lines().find(|line| line.contains("Backlog 2")).unwrap();
    assert_eq!(heading.chars().position(|character| character == '┐'), Some(29), "{focused}");
    let columns = focused.lines().find(|line| line.contains("Points")).unwrap();
    assert!(!columns.contains("Priority") && !columns.contains("Type"), "{focused}");
    let backlog_columns = columns.split('│').nth(1).unwrap();
    assert!(
        backlog_columns.contains("Key") && !backlog_columns.contains("Points") && !backlog_columns.contains("Due"),
        "{focused}"
    );
    assert_eq!(columns.matches("Summary").count(), 2, "{focused}");
}

#[test]
fn planning_returns_sprint_issue_to_its_folded_group() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let parent = planning_issue(&mut store, "Epic", "Parent", None, None, &[]);
    let returning = planning_issue(&mut store, "Task", "Returning", Some(&parent), None, &[]);
    let staying = planning_issue(&mut store, "Task", "Staying", Some(&parent), None, &[]);
    let sprint_id = sprint(&mut store, "Plan");
    store.add_to_sprint(sprint_id, std::slice::from_ref(&returning), "test").unwrap();
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3'), Key::Right]);
    super::support::tui_command(&mut app, "backlog");
    assert_eq!(app.planning_selected_key(), None);
    press(&mut app, &[Key::Left]);
    assert_eq!(app.planning_selected_key(), Some(returning.as_str()));
    assert_eq!(app.planning_backlog_keys(), vec![&returning, &staying]);
    let screen = render(&app, 120, 24);
    assert!(screen.contains(&format!("▾ {parent} Parent  2")), "{screen}");
}

#[test]
fn planning_velocity_toggles_history_while_summary_stays_visible() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let closed = sprint(&mut store, "Previous sprint");
    sprint(&mut store, "Current sprint");
    drop(store);
    let connection = Connection::open(&db).unwrap();
    connection
        .execute(
            "UPDATE sprints SET state = 'closed', completed_at = '2026-01-08T00:00:00Z' WHERE id = ?1",
            [closed],
        )
        .unwrap();
    drop(connection);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3')]);
    let hidden = render(&app, 120, 30);
    assert!(!hidden.contains("Previous sprint") && hidden.contains("velocity "), "{hidden}");
    press(&mut app, &[Key::Char('V')]);
    let shown = render(&app, 120, 30);
    assert!(
        shown.contains("Previous sprint") && shown.contains("Planned 0 · completed 0 · velocity"),
        "{shown}"
    );
    let short = render(&app, 120, 21);
    assert!(
        !short.contains("Previous sprint") && short.contains("Planned 0 · completed 0 · velocity"),
        "{short}"
    );
    press(&mut app, &[Key::Char('1'), Key::Char('3')]);
    assert!(render(&app, 120, 30).contains("Previous sprint"));
    press(&mut app, &[Key::Char('V')]);
    assert!(!render(&app, 120, 30).contains("Previous sprint"));
}

#[test]
fn planning_due_dates_align_and_overdue_spans_keep_selection_style() {
    use ratatui::style::{Color, Modifier};

    let _clock = super::support::environment_lock();
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let parent = planning_issue(&mut store, "Epic", "Parent", None, None, &[]);
    let old = planning_issue(&mut store, "Task", "Old due", Some(&parent), Some("2020-06-15".into()), &[]);
    let today = rs_tickets::clock::today().unwrap();
    let current = today.to_string();
    let same_year = planning_issue(&mut store, "Task", "This year", Some(&parent), Some(current.clone()), &[]);
    let without = planning_issue(&mut store, "Task", "No due", Some(&parent), None, &[]);
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3')]);
    let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    let (column, row) = (0..24)
        .find_map(|row| {
            let line = (0..120).map(|column| buffer[(column, row)].symbol()).collect::<String>();
            line.find("overdue 1").map(|start| (u16::try_from(start).unwrap(), row))
        })
        .unwrap();
    assert_eq!(buffer[(column, row)].fg, Color::Red);
    assert!(buffer[(column, row)].modifier.contains(Modifier::REVERSED));

    press(&mut app, &[Key::Down]);
    assert_eq!(app.planning_selected_key(), Some(old.as_str()));
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    let rows = [old, same_year, without].map(|key| {
        (0..24)
            .find_map(|row| {
                let line = (0..120).map(|column| buffer[(column, row)].symbol()).collect::<String>();
                line.contains(&key).then_some((row, line))
            })
            .unwrap()
    });
    let due_start = rows[0].1.find("2020-06-15").unwrap();
    let date_cell = &buffer[(u16::try_from(due_start).unwrap(), rows[0].0)];
    assert_eq!(date_cell.fg, Color::Red);
    assert!(date_cell.modifier.contains(Modifier::REVERSED));
    assert!(rows[1].1[due_start..].starts_with(&current[5..]), "{rows:?}");
    assert!(rows[2].1[due_start..].starts_with("- "), "{rows:?}");
    assert_eq!(rows[0].1.find("Old due"), rows[1].1.find("This year"));
    assert_eq!(rows[1].1.find("This year"), rows[2].1.find("No due"));
}

#[test]
fn planning_configured_keys_take_precedence_over_screen_actions() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = issue(&mut store, "First", None);
    let second = issue(&mut store, "Second", None);
    let sprint_id = sprint(&mut store, "Plan");
    drop(store);

    std::fs::write(
        rs_tickets::config::path(&db),
        "[tui]\nlayout = \"dvorak\"\n[tui.keys]\nup = \"p\"\ntransition = \"z\"\n",
    )
    .unwrap();
    let mut app = app(&db);
    press(&mut app, &[Key::Char('3'), Key::Char('h')]);
    assert_eq!(app.planning_selected_key(), Some(second.as_str()));
    press(&mut app, &[Key::Char('p')]);
    assert_eq!(app.planning_selected_key(), Some(first.as_str()));
    press(&mut app, &[Key::Char('z')]);
    let screen = render(&app, 120, 26);
    assert!(screen.contains("Select status"), "{screen}");
    press(&mut app, &[Key::Esc, Key::Char('n')]);
    assert_eq!(app.planning_selected_key(), None);
    press(&mut app, &[Key::Char('d')]);
    assert_eq!(app.planning_selected_key(), Some(first.as_str()));
    assert!(Store::open(&db).unwrap().sprint(sprint_id, true).unwrap().issues.unwrap().is_empty());
}

#[test]
fn planning_group_with_an_issue_due_today_starts_open() {
    let _clock = super::support::environment_lock();
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let parent = planning_issue(&mut store, "Epic", "Parent", None, None, &[]);
    let today = rs_tickets::clock::today().unwrap().to_string();
    planning_issue(&mut store, "Task", "Due today", Some(&parent), Some(today), &[]);
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3')]);
    let screen = render(&app, 120, 26);
    assert!(screen.contains(&format!("▾ {parent} Parent  1")), "{screen}");
    assert!(screen.contains("Due today"), "{screen}");
}

#[test]
fn planning_move_keeps_parent_open_after_removing_its_only_due_soon_issue() {
    let _clock = super::support::environment_lock();
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let parent = planning_issue(&mut store, "Epic", "Parent", None, None, &[]);
    let today = rs_tickets::clock::today().unwrap().to_string();
    let due = planning_issue(&mut store, "Task", "Due today", Some(&parent), Some(today), &[]);
    let undated = planning_issue(&mut store, "Task", "Undated", Some(&parent), None, &[]);
    sprint(&mut store, "Sprint-50");
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3'), Key::Down]);
    assert_eq!(app.planning_selected_key(), Some(due.as_str()));
    press(&mut app, &[Key::Char('m')]);
    assert_eq!(app.planning_sprint_keys(), vec![due.as_str()]);
    assert_eq!(app.planning_selected_key(), Some(undated.as_str()));
    let screen = render(&app, 120, 26);
    assert!(screen.contains(&format!("▾ {parent} Parent  1")), "{screen}");
}

#[test]
fn planning_move_key_is_search_text_until_the_filter_is_confirmed() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = issue(&mut store, "Match first", None);
    let second = issue(&mut store, "Match second", None);
    let hidden = issue(&mut store, "Other", None);
    sprint(&mut store, "Sprint-50");
    drop(store);

    let mut app = app(&db);
    press(&mut app, &[Key::Char('3'), Key::Char('/'), Key::Char('m')]);
    assert_eq!(app.planning_backlog_keys(), vec![&first, &second]);
    assert!(app.planning_sprint_keys().is_empty());
    type_text(&mut app, "atch");
    press(&mut app, &[Key::Enter, Key::Char('m')]);
    assert_eq!(app.planning_sprint_keys(), vec![first.as_str()]);
    assert_eq!(app.planning_backlog_keys(), vec![second.as_str()]);
    assert!(render(&app, 120, 24).contains("match"));
    press(&mut app, &[Key::Esc]);
    assert_eq!(app.planning_backlog_keys(), vec![&second, &hidden]);
}

#[test]
fn planning_move_key_yields_to_configured_movement_and_transition() {
    let (_temp, db) = fixture();
    let mut store = Store::open(&db).unwrap();
    let first = issue(&mut store, "First", None);
    let second = issue(&mut store, "Second", None);
    sprint(&mut store, "Sprint-50");
    drop(store);

    let config = rs_tickets::config::path(&db);
    std::fs::write(&config, "[tui.keys]\ndown = \"m\"\n").unwrap();
    let mut movement = app(&db);
    press(&mut movement, &[Key::Char('3'), Key::Char('m')]);
    assert_eq!(movement.planning_selected_key(), Some(second.as_str()));
    assert!(movement.planning_sprint_keys().is_empty());

    std::fs::write(&config, "[tui.keys]\ntransition = \"m\"\n").unwrap();
    let mut transition = app(&db);
    press(&mut transition, &[Key::Char('3'), Key::Char('m')]);
    assert_eq!(transition.planning_selected_key(), Some(first.as_str()));
    let screen = render(&transition, 120, 24);
    assert!(screen.contains("Select status"), "{screen}");
    assert!(transition.planning_sprint_keys().is_empty());
}
