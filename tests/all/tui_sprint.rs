use std::fs;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::{CellPixels, GraphicsDetection, GraphicsMode, GraphicsPreference, GraphicsReason};

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::store::sprints::CreateSprintInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};

fn fixture(lang: Lang) -> (TempDir, std::path::PathBuf, App, i64) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    fs::write(
        temp.path().join("config.toml"),
        format!("[snapshot]\npath = {:?}\n", temp.path().join("snapshot.json").display().to_string()),
    )
    .unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "架空のスプリント課題".into(),
                parent: None,
                priority: Some("High".into()),
                start: Some("2026-12-01".into()),
                due: Some("2026-12-05".into()),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    let sprint = store
        .create_sprint(
            CreateSprintInput {
                project: "MYTASK".into(),
                name: Some("Week-49".into()),
                start: Some("2026-12-01".into()),
                end: Some("2026-12-07".into()),
                goal: Some("架空のゴール".into()),
            },
            "test",
        )
        .unwrap();
    store.add_to_sprint(sprint.sprint.id, &[issue.key], "test").unwrap();
    drop(store);
    let app = App::open_with_editor(&db, Some("project = MYTASK".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    (temp, db, app, sprint.sprint.id)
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

#[test]
fn sprint_screen_draws_card_issue_table_and_text_burndown_in_both_languages() {
    for lang in [Lang::En, Lang::Ja] {
        let (_temp, _db, mut app, _id) = fixture(lang);
        app.handle_key(Key::Char('2')).unwrap();
        assert!(app.is_sprint());
        let screen = render(&app, 110, 30);
        assert!(screen.contains("Week-49"), "{screen}");
        assert!(screen.contains("架空のスプリント課題"), "{screen}");
        assert!(screen.contains('·') || screen.contains('•'), "{screen}");
        match lang {
            Lang::En => assert!(screen.contains("Goal"), "{screen}"),
            Lang::Ja => {
                assert!(screen.contains("ゴール"), "{screen}");
                assert!(!screen.contains("Goal"), "Japanese screen leaked English: {screen}");
                assert!(!screen.contains("Remaining"), "Japanese screen leaked English: {screen}");
            }
        }
    }
}

#[test]
fn sprint_header_count_matches_issue_rows_not_list_groups() {
    let (_temp, db, mut app, sprint_id) = fixture(Lang::Ja);
    let mut store = Store::open(&db).unwrap();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "追加エピック".into(),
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
    let mut keys = Vec::new();
    for summary in ["追加課題 A", "追加課題 B"] {
        keys.push(
            store
                .create_issue(
                    CreateIssueInput {
                        project: "MYTASK".into(),
                        issue_type: "Task".into(),
                        summary: summary.into(),
                        parent: Some(epic.key.clone()),
                        priority: None,
                        start: None,
                        due: None,
                        points: None,
                        labels: vec![],
                        description: String::new(),
                    },
                    "test",
                )
                .unwrap()
                .key,
        );
    }
    store.add_to_sprint(sprint_id, &keys, "test").unwrap();
    drop(store);

    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    let screen = render(&app, 110, 36);
    assert!(screen.lines().next().unwrap().contains("3 件"), "{screen}");
    assert!(screen.contains("追加課題 A") && screen.contains("追加課題 B"), "{screen}");
}

#[test]
fn sprint_image_axis_keeps_narrow_date_labels_whole() {
    let (_temp, _db, mut app, _id) = fixture(Lang::Ja);
    app.set_graphics_detection(GraphicsDetection {
        mode: GraphicsMode::Kitty,
        cell_pixels: Some(CellPixels::new(10, 20)),
        reason: GraphicsReason::Explicit(GraphicsMode::Kitty),
    });
    app.handle_key(Key::Char('2')).unwrap();

    let screen = render(&app, 40, 24);
    assert!(screen.contains("12/03"), "narrow date label was clipped:\n{screen}");
}

#[test]
fn sprint_create_start_complete_and_membership_use_tui_actor_and_snapshot() {
    let (temp, db, mut app, id) = fixture(Lang::En);
    app.handle_key(Key::Char('2')).unwrap();
    app.handle_key(Key::Char('N')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().sprints("MYTASK", &[]).unwrap().sprints.len(), 2);

    app.handle_key(Key::Char('[')).unwrap();
    app.handle_key(Key::Char('S')).unwrap();
    assert_eq!(Store::open(&db).unwrap().sprint(id, false).unwrap().sprint.state, "active");

    app.handle_key(Key::Char('m')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().sprint.is_none());

    app.handle_key(Key::Char('C')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().sprint(id, false).unwrap().sprint.state, "closed");
    assert!(temp.path().join("snapshot.json").exists());

    let connection = rusqlite::Connection::open(db).unwrap();
    let tui_events: i64 = connection
        .query_row("SELECT COUNT(*) FROM events WHERE kind LIKE 'sprint_%' AND actor = 'tui'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(tui_events >= 4, "expected create/start/move/complete events, found {tui_events}");
}

#[test]
fn sprint_brackets_switch_cards_and_o_cycles_sorting() {
    let (_temp, _db, mut app, id) = fixture(Lang::En);
    app.handle_key(Key::Char('2')).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(id));
    app.handle_key(Key::Char('N')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    let created = app.selected_sprint_id();
    assert_ne!(created, Some(id));
    app.handle_key(Key::Char('[')).unwrap();
    assert_ne!(app.selected_sprint_id(), created);
    for _ in 0..4 {
        app.handle_key(Key::Char('o')).unwrap();
    }
}
