use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::config;
use rs_tickets::error::{AppError, AppResult};
use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, EditorEnvironment, Key};
use rs_tickets::tui::editor::{Editor, EditorCommandSource, NoopEditor, resolve_editor_command};
#[cfg(unix)]
use rs_tickets::tui::editor::{NoopTerminalMode, ProcessEditor};
use rs_tickets::tui::ui;

fn create_database(directory: &TempDir) -> PathBuf {
    let db = directory.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Settings target".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: "old".into(),
            },
            "test",
        )
        .unwrap();
    db
}

fn environment(visual: Option<&str>, editor: Option<&str>, path: &Path) -> EditorEnvironment {
    EditorEnvironment::new(
        visual.map(ToOwned::to_owned),
        editor.map(ToOwned::to_owned),
        Some(path.as_os_str().to_owned()),
    )
}

fn app_with_environment(directory: &TempDir, visual: Option<&str>, editor: Option<&str>) -> (PathBuf, App) {
    let db = create_database(directory);
    let app = App::open_with_editor_and_environment(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
        environment(visual, editor, directory.path()),
    )
    .unwrap();
    (db, app)
}

fn render(app: &App) -> String {
    let (width, height) = (100, 20);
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

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
}

#[cfg(unix)]
fn executable(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    let mut permissions = fs::metadata(path).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(path, permissions).unwrap();
}

enum EditOutcome {
    Changed,
    Unchanged,
    Failed,
}

struct OutcomeEditor(EditOutcome);

impl Editor for OutcomeEditor {
    fn edit(&mut self, initial: &str) -> AppResult<Option<String>> {
        match self.0 {
            EditOutcome::Changed => Ok(Some(format!("{initial}changed"))),
            EditOutcome::Unchanged => Ok(None),
            EditOutcome::Failed => Err(AppError::Internal("test editor failed".into())),
        }
    }
}

#[test]
fn description_and_comment_request_one_full_redraw_for_every_editor_outcome() {
    for command in ["edit", "comment"] {
        for outcome in [EditOutcome::Changed, EditOutcome::Unchanged, EditOutcome::Failed] {
            let directory = tempfile::tempdir().unwrap();
            let db = create_database(&directory);
            let mut app = App::open_with_editor(
                &db,
                Some("project = MYTASK".into()),
                GraphicsPreference::Off,
                Lang::En,
                Box::new(OutcomeEditor(outcome)),
            )
            .unwrap();
            app.handle_key(Key::Enter).unwrap();
            super::support::tui_command(&mut app, command);
            assert!(app.take_full_redraw(), "missing redraw for {command}");
            assert!(!app.take_full_redraw(), "redraw flag did not clear for {command}");
        }
    }
}

#[test]
fn six_opens_settings_and_tab_cycles_wbs_calendar_settings_list() {
    let directory = tempfile::tempdir().unwrap();
    let (_db, mut app) = app_with_environment(&directory, None, None);
    app.handle_key(Key::Char('6')).unwrap();
    assert!(app.is_settings());
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_calendar());
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_settings());
    app.handle_key(Key::Tab).unwrap();
    assert!(!app.is_settings() && !app.is_wbs() && !app.is_sprint());
}

#[test]
fn editor_source_priority_and_settings_display_cover_all_four_sources() {
    let cases = [
        (
            Some("config-editor"),
            Some("visual-editor"),
            Some("env-editor"),
            "config-editor",
            EditorCommandSource::Config,
            "configuration file",
        ),
        (
            None,
            Some("visual-editor"),
            Some("env-editor"),
            "visual-editor",
            EditorCommandSource::Visual,
            "$VISUAL",
        ),
        (None, None, Some("env-editor"), "env-editor", EditorCommandSource::Editor, "$EDITOR"),
        (None, None, None, "vi", EditorCommandSource::Default, "default"),
    ];
    for (configured, visual, editor, expected, source, source_label) in cases {
        let choice = resolve_editor_command(configured, visual, editor);
        assert_eq!(choice.command, expected);
        assert_eq!(choice.source, source);

        let directory = tempfile::tempdir().unwrap();
        let (db, mut app) = app_with_environment(&directory, visual, editor);
        if let Some(configured) = configured {
            let mut loaded = config::load(&db).unwrap();
            loaded.tui.editor = Some(configured.to_owned());
            config::save(&db, &loaded).unwrap();
        }
        app.handle_key(Key::Char('6')).unwrap();
        let screen = render(&app);
        assert!(screen.contains(expected), "missing value {expected:?}:\n{screen}");
        assert!(screen.contains(source_label), "missing source {source_label:?}:\n{screen}");
        assert!(
            screen.contains(&config::path(&db).display().to_string()),
            "missing config path:\n{screen}"
        );
    }
}

#[test]
#[cfg(unix)]
fn settings_input_saves_and_removes_editor_without_losing_existing_content() {
    let directory = tempfile::tempdir().unwrap();
    let (db, mut app) = app_with_environment(&directory, None, None);
    let config_path = config::path(&db);
    fs::write(
        &config_path,
        "# keep owner\n[backup]\n# keep backup\nmirrors = [\"/tmp/mirror\"]\n\n[snapshot]\n# keep snapshot\npath = \"/tmp/snapshot.json\"\n",
    )
    .unwrap();
    let executable_path = directory.path().join("editor-command");
    executable(&executable_path, "exit 0");
    let command = "editor-command --wait";

    app.handle_key(Key::Char('6')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    type_text(&mut app, command);
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(config::load(&db).unwrap().tui.editor.as_deref(), Some(command));
    let written = fs::read_to_string(&config_path).unwrap();
    for expected in ["# keep owner", "# keep backup", "# keep snapshot", "[backup]", "[snapshot]"] {
        assert!(written.contains(expected), "lost {expected:?}:\n{written}");
    }

    app.handle_key(Key::Enter).unwrap();
    for _ in 0..command.chars().count() {
        app.handle_key(Key::Backspace).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    assert!(config::load(&db).unwrap().tui.editor.is_none());
    let written = fs::read_to_string(config_path).unwrap();
    assert!(!written.contains("editor ="));
    assert!(written.contains("# keep owner"));
    assert!(written.contains("# keep backup"));
    assert!(written.contains("# keep snapshot"));
}

#[test]
fn missing_editor_is_not_saved_and_reports_a_localized_reason() {
    let directory = tempfile::tempdir().unwrap();
    let (db, mut app) = app_with_environment(&directory, None, None);
    app.handle_key(Key::Char('6')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    type_text(&mut app, "definitely-missing-editor --wait");
    app.handle_key(Key::Enter).unwrap();
    assert!(config::load(&db).unwrap().tui.editor.is_none());
    assert!(app.status_message().unwrap().contains("not found"));
}

#[test]
#[cfg(unix)]
fn editor_saved_in_settings_is_used_by_the_next_description_edit() {
    let directory = tempfile::tempdir().unwrap();
    let db = create_database(&directory);
    let command = directory.path().join("new-editor");
    executable(&command, "printf '%s' 'new editor used' > \"$1\"");
    let editor = ProcessEditor::from_environment(NoopTerminalMode);
    let mut app = App::open_with_editor_and_environment(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(editor),
        environment(None, None, directory.path()),
    )
    .unwrap();

    app.handle_key(Key::Char('6')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    type_text(&mut app, &command.display().to_string());
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('1')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    super::support::tui_command(&mut app, "edit");

    let issue = Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap();
    assert_eq!(issue.description, "new editor used");
}
