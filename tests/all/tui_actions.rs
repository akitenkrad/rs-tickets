use std::fs;
use std::os::unix::fs::PermissionsExt as _;

use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::{CreateIssueInput, EditIssueInput};
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::{NoopTerminalMode, ProcessEditor};

use super::support;

fn app_with_script(script_body: &str) -> (TempDir, std::path::PathBuf, App) {
    app_with_script_in_language(script_body, Lang::En)
}

fn app_with_script_in_language(script_body: &str, lang: Lang) -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let snapshot_path = temp.path().join("snapshot.json");
    fs::write(
        temp.path().join("config.toml"),
        format!("[snapshot]\npath = {}\n", support::toml_string(&snapshot_path.display().to_string())),
    )
    .unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Action target".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: "old description".into(),
            },
            "test",
        )
        .unwrap();
    let script = temp.path().join("editor-script.sh");
    fs::write(&script, format!("#!/bin/sh\n{script_body}\n")).unwrap();
    let mut permissions = fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&script, permissions).unwrap();
    let editor_command = format!("{} --wait", script.display());
    let environment_lock = support::environment_lock();
    let old_home = std::env::var_os("HOME");
    let old_editor = std::env::var_os("EDITOR");
    // SAFETY: the mutex serializes this file's environment changes, and both values are restored before the lock is released.
    unsafe {
        std::env::set_var("HOME", temp.path());
        std::env::set_var("EDITOR", &editor_command);
    }
    let editor = ProcessEditor::from_environment(NoopTerminalMode);
    // SAFETY: see the serialized environment update above.
    unsafe {
        match old_home {
            Some(value) => std::env::set_var("HOME", value),
            None => std::env::remove_var("HOME"),
        }
        match old_editor {
            Some(value) => std::env::set_var("EDITOR", value),
            None => std::env::remove_var("EDITOR"),
        }
    }
    drop(environment_lock);
    let app = App::open_with_editor(&db, Some("project = MYTASK".into()), GraphicsPreference::Off, lang, Box::new(editor)).unwrap();
    (temp, db, app)
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
}

#[test]
fn status_dates_and_creation_write_as_tui_and_update_snapshot() {
    let (_temp, db, mut app) = app_with_script("printf '%s' 'edited' > \"$1\"");
    app.handle_key(Key::Char('s')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('d')).unwrap();
    type_text(&mut app, "2026-12-01");
    app.handle_key(Key::Tab).unwrap();
    type_text(&mut app, "2026-12-05");
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('n')).unwrap();
    type_text(&mut app, "Created in TUI");
    app.handle_key(Key::Enter).unwrap();

    assert!(db.parent().unwrap().join("snapshot.json").exists());
    let store = Store::open(&db).unwrap();
    let issue = store.issue("MYTASK-1", false, true).unwrap();
    assert_eq!(issue.status, "In Progress");
    assert_eq!(issue.start.as_deref(), Some("2026-12-01"));
    assert_eq!(issue.due.as_deref(), Some("2026-12-05"));
    assert!(
        issue
            .history
            .unwrap()
            .iter()
            .filter(|event| event.kind != "created")
            .all(|event| event.actor == "tui")
    );
    let created = store.issue("MYTASK-2", false, true).unwrap();
    assert_eq!(created.summary, "Created in TUI");
    assert_eq!(created.history.unwrap()[0].actor, "tui");
}

#[test]
fn undo_confirmation_reverts_status_and_preserves_list_cursor() {
    let (_temp, db, mut app) = app_with_script("exit 0");
    let selected = app.selected_key().unwrap().to_owned();
    app.handle_key(Key::Char('s')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().issue(&selected, false, false).unwrap().status, "In Progress");

    app.handle_key(Key::Char('u')).unwrap();
    app.handle_key(Key::Char('y')).unwrap();

    assert_eq!(Store::open(&db).unwrap().issue(&selected, false, false).unwrap().status, "To Do");
    assert_eq!(app.selected_key(), Some(selected.as_str()));
}

#[test]
fn date_dialog_rejects_start_after_due_without_writing() {
    let (_temp, db, mut app) = app_with_script("exit 0");
    app.handle_key(Key::Char('d')).unwrap();
    type_text(&mut app, "2026-12-10");
    app.handle_key(Key::Tab).unwrap();
    type_text(&mut app, "2026-12-01");
    app.handle_key(Key::Enter).unwrap();
    assert!(app.status_message().unwrap().contains("start date"));
    let issue = Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap();
    assert_eq!(issue.version, 1);
}

#[test]
fn japanese_date_error_is_localized() {
    let (_temp, _db, mut app) = app_with_script_in_language("exit 0", Lang::Ja);
    app.handle_key(Key::Char('d')).unwrap();
    type_text(&mut app, "2026-12-10");
    app.handle_key(Key::Tab).unwrap();
    type_text(&mut app, "2026-12-01");
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.status_message(), Some("開始日は期限より後にできません"));
}

#[test]
fn description_and_comment_use_editor_arguments_remove_temp_files_and_record_tui_actor() {
    let (temp, db, mut app) = app_with_script("test \"$1\" = --wait && shift; printf '%s' 'from editor' > \"$1\"");
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('s')).unwrap();
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Char('d')).unwrap();
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Char('e')).unwrap();
    app.handle_key(Key::Char('c')).unwrap();
    let issue = Store::open(&db).unwrap().issue("MYTASK-1", true, true).unwrap();
    assert_eq!(issue.description, "from editor");
    assert_eq!(issue.comments.unwrap()[0].body, "from editor");
    assert!(
        issue
            .history
            .unwrap()
            .iter()
            .filter(|event| event.kind != "created")
            .all(|event| event.actor == "tui")
    );
    assert!(
        fs::read_dir(temp.path())
            .unwrap()
            .all(|entry| !entry.unwrap().file_name().to_string_lossy().starts_with("rs-tickets-editor-"))
    );
}

#[test]
fn unchanged_editor_content_does_not_write() {
    let (_temp, db, mut app) = app_with_script("exit 0");
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('e')).unwrap();
    assert_eq!(Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().version, 1);
}

#[test]
fn optimistic_conflict_reports_reload_message_and_refreshes_issue() {
    let (_temp, db, mut app) = app_with_script("exit 0");
    app.handle_key(Key::Char('s')).unwrap();
    let mut outside = Store::open(&db).unwrap();
    outside
        .edit_issue(
            "MYTASK-1",
            EditIssueInput {
                summary: Some("Outside change".into()),
                if_version: Some(1),
                ..EditIssueInput::default()
            },
            "cli",
        )
        .unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.status_message().unwrap().contains("changed elsewhere"));
    assert_eq!(app.selected_summary(), Some("Outside change"));
}
