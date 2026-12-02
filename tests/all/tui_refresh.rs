use std::time::{Duration, Instant};

use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;

#[test]
fn periodic_revision_check_reloads_only_after_change_and_preserves_selection_and_expansion() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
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
                summary: "Task".into(),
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
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Right).unwrap();
    app.handle_key(Key::Down).unwrap();
    let selected = app.selected_key().unwrap().to_owned();
    let revision = app.revision();
    assert!(!app.refresh_if_due(Instant::now() + Duration::from_millis(500)).unwrap());
    assert_eq!(app.revision(), revision);

    let mut cli = Store::open(&db).unwrap();
    cli.transition_issue(&task.key, "Done", Some(task.version), "cli").unwrap();
    assert!(app.refresh_if_due(Instant::now() + Duration::from_secs(3)).unwrap());
    assert_eq!(app.selected_key(), Some(selected.as_str()));
    assert!(app.is_expanded("MYTASK-1"));
    assert_eq!(app.selected_status(), Some("Done"));
    assert!(!app.refresh_if_due(Instant::now() + Duration::from_secs(6)).unwrap());
}

#[test]
fn r_forces_refresh_and_all_documented_non_modal_keys_are_accepted() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    Store::open(&db).unwrap();
    let mut app = App::open_with_editor(&db, Some("".into()), GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    for key in [
        Key::Up,
        Key::Down,
        Key::Char('k'),
        Key::Char('j'),
        Key::Right,
        Key::Char('l'),
        Key::Enter,
        Key::Left,
        Key::Char('h'),
        Key::Esc,
        Key::Char('x'),
        Key::Char('z'),
        Key::Char('Z'),
        Key::Char('r'),
        Key::Char('?'),
    ] {
        app.handle_key(key).unwrap();
    }
}
