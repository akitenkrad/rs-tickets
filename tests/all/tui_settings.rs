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
use rs_tickets::tui::app::{App, EditorEnvironment, Key, LedgerEntry, SyncLauncher, TuiLedgers};
use rs_tickets::tui::editor::{Editor, EditorCommandSource, NoopEditor, resolve_editor_command};
#[cfg(unix)]
use rs_tickets::tui::editor::{NoopTerminalMode, ProcessEditor};
use rs_tickets::tui::ui;

fn create_database(directory: &TempDir) -> PathBuf {
    let db = directory.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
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
        Some("project = TASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
        environment(visual, editor, directory.path()),
    )
    .unwrap();
    (db, app)
}

fn render(app: &App) -> String {
    render_size(app, 100, 20)
}

fn render_size(app: &App, width: u16, height: u16) -> String {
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
    Whitespace,
}

struct OutcomeEditor(EditOutcome);

impl Editor for OutcomeEditor {
    fn edit(&mut self, initial: &str) -> AppResult<Option<String>> {
        match self.0 {
            EditOutcome::Changed => Ok(Some(format!("{initial}changed"))),
            EditOutcome::Unchanged => Ok(None),
            EditOutcome::Failed => Err(AppError::Internal("test editor failed".into())),
            EditOutcome::Whitespace => Ok(Some(" \n\t".into())),
        }
    }
}

struct NoSync;

impl SyncLauncher for NoSync {
    fn launch(&mut self, _root: &Path, _selector: &[std::ffi::OsString]) -> bool {
        false
    }
}

fn create_ledger_database(data: &Path, name: &str) -> PathBuf {
    let root = data.join("stores").join(name);
    fs::create_dir_all(root.join("local")).unwrap();
    fs::create_dir_all(root.join("ops")).unwrap();
    fs::write(
        root.join("ledger.toml"),
        format!("ledger_id = \"{name}-id\"\nname = \"{name}\"\nformat = 1\n"),
    )
    .unwrap();
    let db = root.join("local/tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    db
}

fn ledger_app(data: &Path, current: &str, names: &[&str], lang: Lang) -> App {
    let ledgers = TuiLedgers {
        registry_file: None,
        current: Some(current.into()),
        default: Some(current.into()),
        ledgers: names
            .iter()
            .map(|name| LedgerEntry {
                name: (*name).into(),
                database: data.join("stores").join(name).join("local/tickets.db"),
            })
            .collect(),
    };
    App::open_with_ledgers(
        &data.join("stores").join(current).join("local/tickets.db"),
        Some("project = TASK".into()),
        GraphicsPreference::Off,
        lang,
        Box::new(NoopEditor),
        EditorEnvironment::new(None, None, None),
        ledgers,
        Box::new(NoSync),
    )
    .unwrap()
}

#[test]
fn settings_show_effective_create_defaults_templates_and_keep_selection_visible() {
    let directory = tempfile::tempdir().unwrap();
    let (db, mut app) = app_with_environment(&directory, None, None);
    let mut loaded = config::load(&db).unwrap();
    loaded.create.set_template("Task", Some("one\ntwo".into()));
    config::save(&db, &loaded).unwrap();

    app.handle_key(Key::Char('6')).unwrap();
    let first = render(&app);
    assert!(
        first.contains("Default start") && first.contains("today") && first.contains("default"),
        "{first}"
    );
    assert!(first.contains("Default due") && first.contains("+7d"), "{first}");

    app.handle_key(Key::Char('G')).unwrap();
    let last = render(&app);
    assert!(last.contains("> Description template"), "{last}");
    assert!(
        last.contains(&config::path(&db).display().to_string()),
        "config path was overwritten:\n{last}"
    );
}

#[test]
fn settings_scroll_above_the_config_path_on_a_low_eighty_column_terminal() {
    let directory = tempfile::tempdir().unwrap();
    let (_db, mut app) = app_with_environment(&directory, None, None);
    app.handle_key(Key::Char('6')).unwrap();
    app.handle_key(Key::Char('G')).unwrap();

    let shown = render_size(&app, 80, 12);
    let lines = shown.lines().collect::<Vec<_>>();
    let selected = lines
        .iter()
        .position(|line| line.contains("> Description template"))
        .expect("selected row");
    let path = lines.iter().position(|line| line.contains("Config file:")).expect("config path");
    assert!(selected < path, "selected row overlaps config path:\n{shown}");
}

#[test]
fn date_settings_validate_in_place_save_and_unset_to_defaults() {
    let directory = tempfile::tempdir().unwrap();
    let (db, mut app) = app_with_environment(&directory, None, None);
    app.handle_key(Key::Char('6')).unwrap();
    for _ in 0..5 {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    for _ in 0.."today".len() {
        app.handle_key(Key::Backspace).unwrap();
    }
    type_text(&mut app, "tomorrow");
    app.handle_key(Key::Enter).unwrap();
    assert!(config::load(&db).unwrap().create.default_start.is_none());
    assert!(
        app.status_message()
            .is_some_and(|message| message.contains("today") && message.contains("+Nd"))
    );
    assert!(render(&app).contains("tomorrow"), "invalid input closed the dialog");

    for _ in 0.."tomorrow".len() {
        app.handle_key(Key::Backspace).unwrap();
    }
    type_text(&mut app, "+2d");
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(config::load(&db).unwrap().create.default_start.unwrap().as_str(), "+2d");

    app.handle_key(Key::Enter).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Backspace).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    let loaded = config::load(&db).unwrap();
    assert!(loaded.create.default_start.is_none());
    assert_eq!(loaded.create.effective_start().as_str(), "today");
}

#[test]
fn invalid_create_date_reason_is_localized_in_japanese() {
    let directory = tempfile::tempdir().unwrap();
    let db = create_database(&directory);
    let mut app = App::open_with_editor(
        &db,
        Some("project = TASK".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('6')).unwrap();
    for _ in 0..5 {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    type_text(&mut app, "tomorrow");
    app.handle_key(Key::Enter).unwrap();
    let message = app.status_message().unwrap();
    assert!(message.contains("既定の開始日") && message.contains("0 以上"), "{message}");
    assert!(!message.contains("must be"), "{message}");
}

#[test]
fn ledger_settings_choose_a_save_layer_show_sources_and_warn_when_local_still_wins() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path();
    let db = create_ledger_database(data, "work");
    fs::write(data.join("config.toml"), "[create]\ndefault_start = \"today\"\ndefault_due = \"+8d\"\n").unwrap();
    fs::write(data.join("stores/work/local/config.toml"), "[create]\ndefault_start = \"+2d\"\n").unwrap();
    let mut app = ledger_app(data, "work", &["work"], Lang::En);
    app.handle_key(Key::Char('6')).unwrap();
    for _ in 0..5 {
        app.handle_key(Key::Down).unwrap();
    }
    let shown = render_size(&app, 80, 24);
    assert!(shown.contains("Save create settings to") && shown.contains("This ledger"), "{shown}");
    assert!(
        shown.contains("This ledger") && shown.contains("Shared") && shown.contains("Default"),
        "{shown}"
    );

    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    for _ in 0.."today".len() {
        app.handle_key(Key::Backspace).unwrap();
    }
    type_text(&mut app, "+3d");
    app.handle_key(Key::Enter).unwrap();
    assert!(
        app.status_message().is_some_and(|message| message.contains("still takes precedence")),
        "{:?}",
        app.status_message()
    );
    let loaded = config::load(&db).unwrap();
    assert_eq!(loaded.create.shared.default_start.unwrap().as_str(), "+3d");
    assert_eq!(loaded.create.ledger.unwrap().default_start.unwrap().as_str(), "+2d");

    app.handle_key(Key::Up).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Backspace).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    let loaded = config::load(&db).unwrap();
    assert!(loaded.create.ledger.as_ref().unwrap().default_start.is_none());
    assert_eq!(loaded.create.effective_start().as_str(), "+3d");
}

#[test]
fn switching_to_a_ledger_with_fewer_setting_rows_clamps_the_selection() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path();
    let personal = create_ledger_database(data, "personal");
    let _work = create_ledger_database(data, "work");
    let mut store = Store::open(&personal).unwrap();
    for index in 0..8 {
        store.add_issue_type("TASK", &format!("Extra {index}"), 0, None, "test").unwrap();
    }
    drop(store);
    let mut app = ledger_app(data, "personal", &["personal", "work"], Lang::En);
    app.handle_key(Key::Char('6')).unwrap();
    app.handle_key(Key::Char('G')).unwrap();
    app.switch_ledger("work").unwrap();

    let shown = render_size(&app, 80, 24);
    assert!(shown.lines().any(|line| line.contains("> Description template")), "{shown}");
}

#[test]
fn settings_descriptions_and_help_explain_layering_at_eighty_by_twenty_four_in_both_languages() {
    for lang in [Lang::En, Lang::Ja] {
        let directory = tempfile::tempdir().unwrap();
        let data = directory.path();
        create_ledger_database(data, "work");
        let mut app = ledger_app(data, "work", &["work"], lang);
        app.handle_key(Key::Char('6')).unwrap();
        for _ in 0..5 {
            app.handle_key(Key::Down).unwrap();
        }
        let destination = render_size(&app, 80, 24);
        match lang {
            Lang::En => {
                assert!(destination.contains("This ledger → Shared → Default"), "{destination}");
                assert!(destination.contains("Current destination:"), "{destination}");
            }
            Lang::Ja => {
                assert!(destination.contains("この台帳 → 共有 → 既定"), "{destination}");
                assert!(destination.contains("現在の保存先:"), "{destination}");
            }
        }

        app.handle_key(Key::Char('?')).unwrap();
        let help = render_size(&app, 80, 24);
        match lang {
            Lang::En => {
                assert!(help.contains("Saving an empty field"), "{help}");
                assert!(help.contains("config set --ledger create.templates.<TYPE> \"\""), "{help}");
            }
            Lang::Ja => {
                assert!(help.contains("none は明示的な日付なし"), "{help}");
                assert!(help.contains("config set --ledger create.templates.<TYPE> \"\""), "{help}");
            }
        }
        app.handle_key(Key::Tab).unwrap();
        let commands = render_size(&app, 80, 24);
        assert!(commands.contains(":reload"), "{commands}");
    }
}

#[test]
fn template_setting_uses_editor_saves_content_and_whitespace_removes_it() {
    let directory = tempfile::tempdir().unwrap();
    let db = create_database(&directory);
    let mut changed = App::open_with_editor(
        &db,
        Some("project = TASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(OutcomeEditor(EditOutcome::Changed)),
    )
    .unwrap();
    changed.handle_key(Key::Char('6')).unwrap();
    changed.handle_key(Key::Char('G')).unwrap();
    changed.handle_key(Key::Enter).unwrap();
    assert!(changed.take_full_redraw());
    let configured = config::load(&db).unwrap();
    assert_eq!(configured.create.templates.len(), 1);
    assert_eq!(configured.create.templates.values().next().map(String::as_str), Some("changed"));

    let mut whitespace = App::open_with_editor(
        &db,
        Some("project = TASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(OutcomeEditor(EditOutcome::Whitespace)),
    )
    .unwrap();
    whitespace.handle_key(Key::Char('6')).unwrap();
    whitespace.handle_key(Key::Char('G')).unwrap();
    whitespace.handle_key(Key::Char('e')).unwrap();
    assert!(whitespace.take_full_redraw());
    assert!(config::load(&db).unwrap().create.templates.is_empty());
}

#[test]
fn settings_without_a_project_have_only_global_rows_and_do_not_panic() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    Store::open(&db).unwrap();
    let mut app = App::open_with_editor(&db, None, GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    app.handle_key(Key::Char('6')).unwrap();
    app.handle_key(Key::Char('G')).unwrap();
    let shown = render(&app);
    assert!(shown.contains("Default due"), "{shown}");
    assert!(!shown.contains("Description template"), "{shown}");
}

#[test]
fn set_command_accepts_create_date_defaults_and_rejects_invalid_values() {
    let directory = tempfile::tempdir().unwrap();
    let (db, mut app) = app_with_environment(&directory, None, None);
    super::support::tui_command(&mut app, "set default-start +3d");
    super::support::tui_command(&mut app, "set default-due none");
    let loaded = config::load(&db).unwrap();
    assert_eq!(loaded.create.default_start.unwrap().as_str(), "+3d");
    assert_eq!(loaded.create.default_due.unwrap().as_str(), "none");

    super::support::tui_command(&mut app, "set default-due today");
    assert!(app.status_message().is_some_and(|message| message.contains("+Nd")));
    assert_eq!(config::load(&db).unwrap().create.default_due.unwrap().as_str(), "none");
}

#[test]
fn description_and_comment_request_one_full_redraw_for_every_editor_outcome() {
    for command in ["edit", "comment"] {
        for outcome in [EditOutcome::Changed, EditOutcome::Unchanged, EditOutcome::Failed] {
            let directory = tempfile::tempdir().unwrap();
            let db = create_database(&directory);
            let mut app = App::open_with_editor(
                &db,
                Some("project = TASK".into()),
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
        Some("project = TASK".into()),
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

    let issue = Store::open(&db).unwrap().issue("TASK-1", false, false).unwrap();
    assert_eq!(issue.description, "new editor used");
}

#[test]
fn create_date_inputs_show_every_accepted_form_and_key_at_eighty_columns() {
    let directory = TempDir::new().unwrap();
    let (_db, mut app) = app_with_environment(&directory, None, None);
    app.handle_key(Key::Char('6')).unwrap();
    for _ in 0..5 {
        app.handle_key(Key::Down).unwrap();
    }
    for forms in ["today | +Nd | none", "│+Nd | none"] {
        app.handle_key(Key::Enter).unwrap();
        let shown = render_size(&app, 80, 24);
        for expected in [forms, "empty: remove from this layer", "Enter: save · Esc: cancel"] {
            assert!(shown.contains(expected), "missing {expected:?}: {shown}");
        }
        app.handle_key(Key::Esc).unwrap();
        app.handle_key(Key::Down).unwrap();
    }
}
