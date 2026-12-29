use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::store::sprints::CreateSprintInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::command::{CommandId, CompletionValues, History, ParseError, complete, parse};
use rs_tickets::tui::editor::NoopEditor;
use rs_tickets::tui::ui;

fn fixture(lang: Lang) -> (TempDir, std::path::PathBuf, App) {
    let directory = TempDir::new().unwrap();
    let db = directory.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Command target".into(),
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
    let app = App::open_with_editor(&db, Some("project = MYTASK".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    (directory, db, app)
}

fn planning_fixture(issue_count: usize) -> (TempDir, std::path::PathBuf, App, i64) {
    let directory = TempDir::new().unwrap();
    let db = directory.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    for index in 0..issue_count {
        store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Task".into(),
                    summary: format!("Planning {index}"),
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
    let sprint = store
        .create_sprint(
            CreateSprintInput {
                project: "MYTASK".into(),
                name: Some("Command sprint".into()),
                start: Some("2026-12-01".into()),
                end: Some("2026-12-07".into()),
                goal: None,
            },
            "test",
        )
        .unwrap()
        .sprint
        .id;
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('3')).unwrap();
    (directory, db, app, sprint)
}

fn type_command(app: &mut App, command: &str) {
    app.handle_key(Key::Char(':')).unwrap();
    for character in command.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
}

fn render(app: &App) -> String {
    render_size(app, 100, 30)
}

fn render_size(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    (0..height)
        .map(|y| {
            let mut line = String::new();
            let mut skip = 0;
            for x in 0..width {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let symbol = terminal.backend().buffer()[(x, y)].symbol();
                line.push_str(symbol);
                skip = unicode_width::UnicodeWidthStr::width(symbol).saturating_sub(1);
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn parses_quotes_aliases_and_reports_a_nearby_unknown_command() {
    let parsed = parse(r#"create Task "summary with spaces""#).unwrap();
    assert_eq!(parsed.id, CommandId::Create);
    assert_eq!(parsed.args, ["Task", "summary with spaces"]);

    let alias = parse("st In Progress").unwrap();
    assert_eq!(alias.id, CommandId::Transition);
    assert_eq!(alias.args, ["In", "Progress"]);

    assert_eq!(
        parse("transiton Done"),
        Err(ParseError::Unknown {
            name: "transiton".into(),
            suggestion: Some("transition"),
        })
    );
}

#[test]
fn completion_covers_commands_and_context_values() {
    let values = CompletionValues {
        statuses: vec!["In Progress".into(), "Done".into()],
        issue_types: vec!["Task".into(), "Story".into()],
        priorities: vec!["High".into(), "Low".into()],
        ledgers: vec!["personal".into(), "work".into()],
        sprint_numbers: vec!["12".into(), "13".into()],
        issue_keys: vec!["MYTASK-1".into(), "MYTASK-2".into()],
        settings: vec!["editor".into(), "default-start".into(), "default-due".into()],
        ..CompletionValues::default()
    };

    assert!(complete("tr", &values).iter().any(|candidate| candidate.value == "transition"));
    assert_eq!(complete("transition In", &values)[0].value, r#"transition "In Progress""#);
    assert_eq!(complete("st In", &values)[0].value, r#"st "In Progress""#);
    assert_eq!(complete("create Sto", &values)[0].value, "create Story");
    assert_eq!(complete("priority H", &values)[0].value, "priority High");
    assert_eq!(complete("store per", &values)[0].value, "store personal");
    assert!(complete("store ", &values).iter().any(|candidate| candidate.value == "store all"));
    assert_eq!(complete("inb", &values)[0].value, "inbox");
    assert_eq!(complete("goto MYTASK-2", &values)[0].value, "goto MYTASK-2");
    assert_eq!(complete("sprint add 1", &values)[0].value, "sprint add 12");
    assert_eq!(complete("set default-s", &values)[0].value, "set default-start");
    assert_eq!(complete("set default-d", &values)[0].value, "set default-due");

    assert_eq!(
        parse("sprint delte"),
        Err(ParseError::Unknown {
            name: "sprint delte".into(),
            suggestion: Some("sprint delete"),
        })
    );
}

#[test]
fn history_walks_up_and_down_without_leaking_between_instances() {
    let mut history = History::default();
    history.push("transition Done");
    history.push("priority High");
    assert_eq!(history.older("draft"), Some("priority High"));
    assert_eq!(history.older("ignored"), Some("transition Done"));
    assert_eq!(history.newer(), Some("priority High"));
    assert_eq!(history.newer(), Some("draft"));
    assert_eq!(history.newer(), None);

    assert_eq!(History::default().older(""), None);
}

#[test]
fn argumentless_command_opens_the_existing_dialog_and_arguments_execute_immediately() {
    let (_directory, db, mut app) = fixture(Lang::En);

    type_command(&mut app, "transition");
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().status, "In Progress");

    type_command(&mut app, "due 2026-12-24");
    assert_eq!(
        Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().due.as_deref(),
        Some("2026-12-24")
    );
    type_command(&mut app, "transition Done");
    assert_eq!(Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().status, "Done");
}

#[test]
fn command_history_is_session_local_and_removed_write_keys_do_nothing() {
    let (_directory, db, mut app) = fixture(Lang::En);
    type_command(&mut app, "due 2026-12-24");

    app.handle_key(Key::Char(':')).unwrap();
    app.handle_key(Key::Up).unwrap();
    assert_eq!(app.command_text(), Some("due 2026-12-24"));
    app.handle_key(Key::Down).unwrap();
    assert_eq!(app.command_text(), Some(""));
    app.handle_key(Key::Esc).unwrap();

    let version = Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().version;
    for key in ['d', 'n', 'm', 'p', 'e', 'c', 'N', 'E', 'S', 'C', 'D', '>', '<', 'V', 'L', 'A', 'F'] {
        app.handle_key(Key::Char(key)).unwrap();
    }
    assert_eq!(Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().version, version);
    assert_eq!(app.command_text(), None);

    app.handle_key(Key::Char('2')).unwrap();
    assert!(app.is_sprint());
    app.handle_key(Key::Char('P')).unwrap();
    assert!(app.is_sprint());
}

#[test]
fn empty_backspace_closes_and_errors_are_localized_and_close_the_line() {
    let (_directory, _db, mut app) = fixture(Lang::Ja);
    app.handle_key(Key::Char(':')).unwrap();
    app.handle_key(Key::Backspace).unwrap();
    assert_eq!(app.command_text(), None);

    type_command(&mut app, "transiton Done");
    assert_eq!(app.command_text(), None);
    assert!(
        app.status_message()
            .is_some_and(|message| message.contains("不明なコマンド") && message.contains("transition"))
    );

    app.handle_key(Key::Char('6')).unwrap();
    type_command(&mut app, "transition");
    assert_eq!(app.status_message(), Some("この画面では使えません"));
}

#[test]
fn help_for_one_command_opens_its_localized_description() {
    let (_directory, _db, mut app) = fixture(Lang::Ja);
    type_command(&mut app, "help transition");
    let help = render(&app);
    assert!(help.contains(":transition <status>"), "{help}");
    assert!(help.contains("選択した課題の状態を変更"), "{help}");
    assert!(!help.contains(":priority <name|none>"), "{help}");
}

#[test]
fn create_command_help_explains_tui_defaults_and_editing_at_eighty_by_twenty_four() {
    for lang in [Lang::En, Lang::Ja] {
        let (_directory, _db, mut app) = fixture(lang);
        type_command(&mut app, "help create");
        let help = render_size(&app, 80, 24);
        match lang {
            Lang::En => {
                assert!(help.contains("Due follows valid Start"), "{help}");
                assert!(help.contains("Shift+Tab moves backward"), "{help}");
                assert!(help.contains("not the rs-tickets create CLI"), "{help}");
            }
            Lang::Ja => {
                assert!(help.contains("Due 自体を編集するまで"), "{help}");
                assert!(help.contains("Shift+Tab で前へ"), "{help}");
                assert!(help.contains("CLI の create には適用しません"), "{help}");
            }
        }
    }
}

#[test]
fn inbox_is_listed_in_english_and_japanese_help() {
    for (lang, description) in [
        (Lang::En, "Import the inbox of every ledger shown"),
        (Lang::Ja, "表示中の全台帳の inbox を取り込む"),
    ] {
        let (_directory, _db, mut app) = fixture(lang);
        type_command(&mut app, "help inbox");
        let help = render(&app);
        assert!(help.contains(":inbox"), "{help}");
        assert!(help.contains(description), "{help}");
    }
}

#[test]
fn command_line_draws_filtered_candidates_and_tab_completes() {
    let (_directory, _db, mut app) = fixture(Lang::En);
    app.handle_key(Key::Char(':')).unwrap();
    app.handle_key(Key::Char('t')).unwrap();
    app.handle_key(Key::Char('r')).unwrap();
    let screen = render(&app);
    assert!(screen.contains("transition"), "{screen}");
    assert!(screen.lines().last().unwrap().contains(":tr"), "{screen}");

    app.handle_key(Key::Tab).unwrap();
    assert_eq!(app.command_text(), Some("transition "));
    assert!(render(&app).contains("In Progress"));
}

#[test]
fn footer_has_only_the_command_key_and_help_has_keys_and_commands_in_both_languages() {
    for (lang, command_label, keys_heading, commands_heading) in [
        (Lang::En, ":  command", "Keys", "Commands"),
        (Lang::Ja, ":  コマンド", "キー", "コマンド"),
    ] {
        let (_directory, _db, mut app) = fixture(lang);
        let footer = render(&app);
        assert!(footer.contains(command_label), "{footer}");
        assert!(!footer.contains("transition"), "{footer}");

        app.handle_key(Key::Char('?')).unwrap();
        let help = render(&app);
        assert!(help.contains(&format!("[{keys_heading}]")), "{help}");
        assert!(help.contains(commands_heading), "{help}");
        app.handle_key(Key::Tab).unwrap();
        let commands = render(&app);
        assert!(commands.contains(&format!("[{commands_heading}]")), "{commands}");
        assert!(commands.contains("transition"), "{commands}");
    }
}

#[test]
fn immediate_priority_points_sprint_backlog_and_goto_use_existing_store_writes() {
    let (_directory, db, mut app, sprint) = planning_fixture(1);
    type_command(&mut app, "priority High");
    type_command(&mut app, "points 5");
    type_command(&mut app, &format!("sprint add {sprint}"));

    let issue = Store::open(&db).unwrap().issue("MYTASK-1", false, true).unwrap();
    assert_eq!(issue.priority.as_deref(), Some("High"));
    assert_eq!(issue.story_points, Some(5.0));
    assert_eq!(issue.sprint.as_ref().map(|sprint| sprint.id), Some(sprint));
    assert!(issue.history.unwrap().iter().skip(1).all(|event| event.actor == "tui"));

    app.handle_key(Key::Right).unwrap();
    type_command(&mut app, "backlog");
    assert!(Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().sprint.is_none());

    type_command(&mut app, "goto MYTASK-1");
    assert!(app.is_detail());
    assert_eq!(app.selected_key(), Some("MYTASK-1"));
}

#[test]
fn planning_marks_apply_an_immediate_command_to_every_marked_issue() {
    let (_directory, db, mut app, _sprint) = planning_fixture(2);
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    type_command(&mut app, "due 2026-12-31");

    let store = Store::open(&db).unwrap();
    assert_eq!(store.issue("MYTASK-1", false, false).unwrap().due.as_deref(), Some("2026-12-31"));
    assert_eq!(store.issue("MYTASK-2", false, false).unwrap().due.as_deref(), Some("2026-12-31"));
}

#[test]
fn create_command_help_lines_are_not_cut_at_eighty_columns() {
    for (lang, endings) in [
        (Lang::En, ["prefill type", "Backspace deletes one character.", "keeps edited text."]),
        (Lang::Ja, ["種類と要約は省略可）", "1 文字消します．", "編集済み本文は保ちます．"]),
    ] {
        let (_directory, _db, mut app) = fixture(lang);
        type_command(&mut app, "help create");
        let shown = render_size(&app, 80, 24);
        for ending in endings {
            assert!(shown.contains(ending), "missing {ending:?}: {shown}");
        }
    }
}
