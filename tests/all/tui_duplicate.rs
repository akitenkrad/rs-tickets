use std::path::{Path, PathBuf};

use rs_tickets::error::AppResult;
use rs_tickets::i18n::{Lang, issue_labels};
use rs_tickets::store::Store;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::command::{CommandScreen, CompletionValues, complete, spec_named};
use rs_tickets::tui::editor::{Editor, NoopEditor};
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use crate::support::{create_project, environment_lock, json, run, tui_command};
use crate::tui_create::{create_ledger_database, ledger_app, press, screen};

const BODY: &str = "  # Original\n\n本文 with trailing space \n\n";

fn fixture() -> (TempDir, PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    (temp, db)
}

fn open(db: &Path, query: &str, lang: Lang, editor: Box<dyn Editor>) -> App {
    App::open_with_editor(db, Some(query.into()), GraphicsPreference::Off, lang, editor).unwrap()
}

fn source_with_parent(db: &Path) {
    json(&run(
        db,
        &["create", "--project", "DEMO", "--type", "Epic", "--summary", "Completed parent"],
    ));
    json(&run(db, &["transition", "DEMO-1", "Done"]));
    json(&run(
        db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "Original summary",
            "--parent",
            "DEMO-1",
            "--priority",
            "High",
            "--points",
            "3.5",
            "--label",
            "alpha",
            "--label",
            "beta",
            "--description",
            BODY,
            "--start",
            "2026-01-01",
            "--due",
            "2026-01-30",
        ],
    ));
}

#[test]
fn tui_duplicate_prefills_fields_uses_destination_date_defaults_and_confirms_at_eighty_columns() {
    let _guard = environment_lock();
    let (_temp, db) = fixture();
    std::fs::write(
        db.with_file_name("config.toml"),
        "[create]\ndefault_start = \"+2d\"\ndefault_due = \"+4d\"\n",
    )
    .unwrap();
    source_with_parent(&db);
    json(&run(&db, &["project", "require", "DEMO", "--type", "Task", "--field", "story_points"]));
    let today = rs_tickets::clock::today().unwrap();
    let start = rs_tickets::time::checked_add_days(today, 2).unwrap().to_string();
    let due = rs_tickets::time::checked_add_days(today, 6).unwrap().to_string();

    for (lang, title, confirm) in [
        (Lang::En, "Duplicate (DEMO-2)", "Confirm duplicate (DEMO-2)"),
        (Lang::Ja, "複製 (DEMO-2)", "複製の確認 (DEMO-2)"),
    ] {
        let mut app = open(&db, "key = DEMO-2", lang, Box::new(NoopEditor));
        press(&mut app, &[Key::Right, Key::Down]);
        assert_eq!(app.selected_key(), Some("DEMO-2"));
        tui_command(&mut app, "duplicate");
        let form = screen(&app, 80, 24);
        let labels = issue_labels(lang);
        for field in [
            title.to_owned(),
            "Original summary".into(),
            format!("{}: Task", labels.issue_type),
            format!("{}: High", labels.priority),
            format!("{}: DEMO-1", labels.parent),
            format!("{}: {start}", labels.start),
            format!("{}: {due}", labels.due),
        ] {
            assert!(form.contains(&field), "{field}\n{form}");
        }
        for _ in 0..7 {
            assert!(screen(&app, 80, 24).lines().any(|line| line.contains("Esc")));
            app.handle_key(Key::Tab).unwrap();
        }
        app.handle_key(Key::Enter).unwrap();
        let confirmation = screen(&app, 80, 24);
        for field in [
            confirm.to_owned(),
            "DEMO-1  Completed parent".into(),
            format!("{}: 3.5", labels.points),
            format!("{}: alpha, beta", labels.labels),
            "Esc".into(),
        ] {
            assert!(confirmation.contains(&field), "{field}\n{confirmation}");
        }
        assert!(Store::open(&db).unwrap().issue("DEMO-3", false, false).is_err());
        if lang == Lang::En {
            press(&mut app, &[Key::Esc, Key::Esc]);
        } else {
            app.handle_key(Key::Char('y')).unwrap();
        }
    }

    let store = Store::open(&db).unwrap();
    let copy = store.issue("DEMO-3", false, false).unwrap();
    assert_eq!(copy.summary, "Original summary");
    assert_eq!(copy.issue_type, "Task");
    assert_eq!(copy.priority.as_deref(), Some("High"));
    assert_eq!(copy.parent.as_deref(), Some("DEMO-1"));
    assert_eq!(copy.description, BODY);
    assert_eq!(copy.story_points, Some(3.5));
    assert_eq!(copy.labels, ["alpha", "beta"]);
    assert_eq!(copy.start.as_deref(), Some(start.as_str()));
    assert_eq!(copy.due.as_deref(), Some(due.as_str()));
    assert!(copy.links.is_empty());
    let log = store.operations(1, false).unwrap();
    assert_eq!(log.operations[0].kind, "duplicate");
    assert_eq!(log.operations[0].summary, "duplicate DEMO-2 as DEMO-3");
    assert_eq!(log.operations[0].actor, "tui");
}

struct AppendEditor;

impl Editor for AppendEditor {
    fn edit(&mut self, initial: &str) -> AppResult<Option<String>> {
        assert_eq!(initial, BODY);
        Ok(Some(format!("{initial}Edited\n")))
    }
}

#[test]
fn tui_duplicate_uses_the_detail_issue_and_keeps_its_description_when_type_changes() {
    let (_temp, db) = fixture();
    source_with_parent(&db);
    std::fs::write(
        db.with_file_name("config.toml"),
        "[create]\ndefault_start = \"none\"\ndefault_due = \"none\"\n[create.templates]\nBug = \"Bug template\"\n",
    )
    .unwrap();
    let mut app = open(&db, "key = DEMO-1", Lang::En, Box::new(AppendEditor));
    tui_command(&mut app, "goto DEMO-2");
    assert!(app.is_detail());
    tui_command(&mut app, r#"dup "Replacement summary""#);

    press(&mut app, &[Key::Tab, Key::Right, Key::Tab, Key::Right]);
    let form = screen(&app, 80, 24);
    assert!(form.contains("Type: Bug") && form.contains("Priority: Medium"), "{form}");
    assert!(form.contains("· edited"), "{form}");
    press(
        &mut app,
        &[
            Key::Tab,
            Key::Tab,
            Key::Tab,
            Key::Tab,
            Key::Tab,
            Key::Char('e'),
            Key::Enter,
            Key::Char('y'),
        ],
    );

    let copy = Store::open(&db).unwrap().issue("DEMO-3", false, false).unwrap();
    assert_eq!(copy.summary, "Replacement summary");
    assert_eq!(copy.issue_type, "Bug");
    assert_eq!(copy.priority.as_deref(), Some("Medium"));
    assert_eq!(copy.description, format!("{BODY}Edited\n"));
    assert!(copy.start.is_none() && copy.due.is_none());
}

#[test]
fn tui_duplicate_refuses_multiple_planning_marks_and_handles_an_empty_screen() {
    let (_temp, db) = fixture();
    for summary in ["First", "Second"] {
        json(&run(&db, &["create", "--project", "DEMO", "--type", "Task", "--summary", summary]));
    }
    json(&run(&db, &["sprint", "create", "--project", "DEMO", "--name", "Sprint"]));
    let mut app = open(&db, "project = DEMO", Lang::En, Box::new(NoopEditor));
    press(&mut app, &[Key::Char('3'), Key::Char(' '), Key::Down, Key::Char(' ')]);
    tui_command(&mut app, "duplicate");
    assert_eq!(app.status_message(), Some("Select only one issue to duplicate"));
    assert!(!screen(&app, 80, 24).contains("Duplicate ("));
    assert!(Store::open(&db).unwrap().issue("DEMO-3", false, false).is_err());

    // One mark wins over the row under the cursor; without marks the cursor row is used.
    press(&mut app, &[Key::Char(' ')]);
    tui_command(&mut app, "duplicate");
    assert!(screen(&app, 80, 24).contains("Duplicate (DEMO-1)"));
    press(&mut app, &[Key::Esc, Key::Up, Key::Char(' '), Key::Down]);
    tui_command(&mut app, "duplicate");
    assert!(screen(&app, 80, 24).contains("Duplicate (DEMO-2)"));

    let mut empty = open(&db, "key = DEMO-99", Lang::En, Box::new(NoopEditor));
    tui_command(&mut empty, "dup");
    assert_eq!(empty.status_message(), Some("Command is not available on this screen"));
}

#[test]
fn tui_duplicate_writes_to_the_selected_ledger_in_the_all_ledger_list() {
    let temp = TempDir::new().unwrap();
    let first = create_ledger_database(temp.path(), "personal");
    let second = create_ledger_database(temp.path(), "work");
    let mut app = ledger_app(temp.path(), "personal", Box::new(NoopEditor));
    tui_command(&mut app, "store all");
    app.handle_key(Key::Down).unwrap();
    assert_eq!(app.selected_key(), Some("work:NTTTASK-1"));
    tui_command(&mut app, "duplicate");
    app.handle_key(Key::Enter).unwrap();
    let confirmation = screen(&app, 80, 24);
    assert!(confirmation.contains("Ledger: work"), "{confirmation}");
    app.handle_key(Key::Char('y')).unwrap();

    assert!(Store::open(&first).unwrap().issue("NTTTASK-2", false, false).is_err());
    let work = Store::open(&second).unwrap();
    let copy = work.issue("NTTTASK-2", false, false).unwrap();
    assert_eq!(copy.summary, "work row");
    assert_eq!(work.operations(1, false).unwrap().operations[0].kind, "duplicate");
}

#[test]
fn tui_duplicate_appears_in_help_and_completion_and_is_limited_to_issue_screens() {
    use CommandScreen::{Detail, List, Planning, Sprint, Wbs};

    assert_eq!(spec_named("dup").unwrap().screens, &[List, Detail, Sprint, Planning, Wbs]);
    assert_eq!(
        complete("dup", &CompletionValues::default())
            .into_iter()
            .map(|candidate| candidate.value)
            .collect::<Vec<_>>(),
        ["duplicate", "dup"]
    );
    let (_temp, db) = fixture();
    for (lang, description, unavailable) in [
        (Lang::En, "Duplicate the selected issue", "Command is not available on this screen"),
        (Lang::Ja, "選択した課題の複製画面を開く", "この画面では使えません"),
    ] {
        let mut app = open(&db, "project = DEMO", lang, Box::new(NoopEditor));
        tui_command(&mut app, "help dup");
        let help = screen(&app, 80, 24);
        assert!(
            help.contains(":duplicate [summary]") && help.contains(":dup") && help.contains(description),
            "{help}"
        );
        press(&mut app, &[Key::Esc, Key::Char('6')]);
        tui_command(&mut app, "duplicate");
        assert_eq!(app.status_message(), Some(unavailable));
    }
}
