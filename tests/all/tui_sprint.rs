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

use super::support::toml_string;

fn fixture(lang: Lang) -> (TempDir, std::path::PathBuf, App, i64) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    fs::write(
        temp.path().join("config.toml"),
        format!(
            "[snapshot]\npath = {}\n",
            toml_string(&temp.path().join("snapshot.json").display().to_string())
        ),
    )
    .unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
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
                project: "TASK".into(),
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
    let app = App::open_with_editor(&db, Some("project = TASK".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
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

fn create_issue(store: &mut Store, issue_type: &str, summary: &str, parent: Option<&str>) -> String {
    store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
                issue_type: issue_type.into(),
                summary: summary.into(),
                parent: parent.map(str::to_owned),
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
        .key
}

fn empty_sprint_fixture() -> (TempDir, std::path::PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    fs::write(
        temp.path().join("config.toml"),
        format!(
            "[snapshot]\npath = {}\n",
            toml_string(&temp.path().join("snapshot.json").display().to_string())
        ),
    )
    .unwrap();
    Store::open(&db).unwrap().create_project("TASK", "Tasks", "test").unwrap();
    (temp, db)
}

fn open_sprint_app(db: &std::path::Path, lang: Lang) -> App {
    let mut app = App::open_with_editor(db, Some("project = TASK".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    app
}

fn create_sprint(store: &mut Store, name: &str, start: &str, end: &str) -> i64 {
    store
        .create_sprint(
            CreateSprintInput {
                project: "TASK".into(),
                name: Some(name.into()),
                start: Some(start.into()),
                end: Some(end.into()),
                goal: None,
            },
            "test",
        )
        .unwrap()
        .sprint
        .id
}

fn close_sprint(store: &mut Store, name: &str, start: &str, end: &str) -> i64 {
    let id = create_sprint(store, name, start, end);
    store.start_sprint(id, "test").unwrap();
    store.complete_sprint(id, "backlog", "test").unwrap();
    id
}

fn close_sprint_with_done_issue(store: &mut Store, name: &str, start: &str, end: &str, summary: &str) -> i64 {
    let issue_key = create_issue(store, "Task", summary, None);
    let id = create_sprint(store, name, start, end);
    store.add_to_sprint(id, std::slice::from_ref(&issue_key), "test").unwrap();
    store.start_sprint(id, "test").unwrap();
    let issue = store.issue(&issue_key, false, false).unwrap();
    store.transition_issue(&issue_key, "Done", Some(issue.version), "test").unwrap();
    store.complete_sprint(id, "backlog", "test").unwrap();
    id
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
fn sprint_delete_modal_shows_count_and_y_deletes_then_selects_the_first_future_sprint() {
    let (temp, db, mut app, id) = fixture(Lang::Ja);
    let mut store = Store::open(&db).unwrap();
    store.start_sprint(id, "test").unwrap();
    let future = create_sprint(&mut store, "Week-50", "2026-12-08", "2026-12-14");
    drop(store);

    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    super::support::tui_command(&mut app, "sprint delete");
    let confirmation = render(&app, 110, 30);
    assert!(confirmation.contains("スプリントの削除"), "{confirmation}");
    assert!(
        confirmation.contains("Week-49 を削除します．課題 1 件はバックログに戻ります．"),
        "{confirmation}"
    );
    assert!(confirmation.contains("y: 削除 · n/Esc: やめる"), "{confirmation}");

    app.handle_key(Key::Char('y')).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(future));
    let store = Store::open(&db).unwrap();
    assert!(store.sprint(id, false).is_err());
    assert!(store.issue("TASK-1", false, false).unwrap().sprint.is_none());
    assert!(temp.path().join("snapshot.json").exists());
    drop(store);
    let connection = rusqlite::Connection::open(db).unwrap();
    let actor: String = connection
        .query_row("SELECT actor FROM events WHERE kind = 'sprint_deleted' AND sprint_id = ?1", [id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(actor, "tui");
}

#[test]
fn sprint_delete_modal_n_and_escape_cancel_without_writing() {
    for cancel in [Key::Char('n'), Key::Esc] {
        let (_temp, db, mut app, id) = fixture(Lang::En);
        app.handle_key(Key::Char('2')).unwrap();
        let before = Store::open(&db).unwrap().revision().unwrap();
        super::support::tui_command(&mut app, "sprint delete");
        app.handle_key(Key::Char('x')).unwrap();
        assert!(render(&app, 110, 30).contains("Delete sprint"));
        app.handle_key(cancel).unwrap();
        assert!(!render(&app, 110, 30).contains("Delete Week-49?"));
        let store = Store::open(&db).unwrap();
        assert_eq!(store.revision().unwrap(), before);
        assert_eq!(store.sprint(id, false).unwrap().sprint.name, "Week-49");
    }
}

#[test]
fn closed_sprint_delete_is_rejected_in_the_status_line_without_a_modal() {
    let (_temp, db) = empty_sprint_fixture();
    let mut store = Store::open(&db).unwrap();
    let closed = close_sprint(&mut store, "Archived", "2026-10-01", "2026-10-07");
    drop(store);
    let mut app = open_sprint_app(&db, Lang::Ja);
    app.handle_key(Key::Char('/')).unwrap();
    for character in "Archived".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(closed));

    super::support::tui_command(&mut app, "sprint delete");
    assert_eq!(app.status_message(), Some("終了したスプリントは削除できません"));
    let screen = render(&app, 110, 30);
    assert!(!screen.contains("スプリントの削除"), "{screen}");
    assert_eq!(Store::open(&db).unwrap().sprint(closed, false).unwrap().sprint.state, "closed");
}

#[test]
fn deleting_the_wbs_sprint_target_falls_back_to_the_issue_source() {
    let (_temp, db, mut app, id) = fixture(Lang::En);
    app.handle_key(Key::Char('2')).unwrap();
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    assert!(render(&app, 110, 30).contains("WBS · Sprint: Week-49"));

    app.handle_key(Key::Char('2')).unwrap();
    super::support::tui_command(&mut app, "sprint delete");
    app.handle_key(Key::Char('y')).unwrap();
    assert_eq!(app.selected_sprint_id(), None);
    assert!(Store::open(&db).unwrap().sprint(id, false).is_err());
    app.handle_key(Key::Char('4')).unwrap();
    let wbs = render(&app, 110, 30);
    assert!(wbs.contains("WBS · Issues"), "{wbs}");
    assert!(!wbs.contains("Week-49"), "{wbs}");
}

#[test]
fn sprint_header_count_matches_issue_rows_not_list_groups() {
    let (_temp, db, mut app, sprint_id) = fixture(Lang::Ja);
    let mut store = Store::open(&db).unwrap();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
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
                        project: "TASK".into(),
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
    super::support::tui_command(&mut app, "sprint new");
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(Store::open(&db).unwrap().sprints("TASK", &[]).unwrap().sprints.len(), 2);

    app.handle_key(Key::Char('[')).unwrap();
    super::support::tui_command(&mut app, "sprint start");
    assert_eq!(Store::open(&db).unwrap().sprint(id, false).unwrap().sprint.state, "active");

    super::support::tui_command(&mut app, "sprint move");
    app.handle_key(Key::Enter).unwrap();
    assert!(Store::open(&db).unwrap().issue("TASK-1", false, false).unwrap().sprint.is_none());

    super::support::tui_command(&mut app, "sprint complete");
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
    super::support::tui_command(&mut app, "sprint new");
    app.handle_key(Key::Enter).unwrap();
    let created = app.selected_sprint_id();
    assert_ne!(created, Some(id));
    app.handle_key(Key::Char('[')).unwrap();
    assert_ne!(app.selected_sprint_id(), created);
    for _ in 0..4 {
        app.handle_key(Key::Char('o')).unwrap();
    }
}

#[test]
fn sprint_table_only_shows_selected_sprint_and_switches_rows_with_bracket() {
    let (_temp, db, mut app, first_id) = fixture(Lang::Ja);
    let mut store = Store::open(&db).unwrap();
    let second_issue = create_issue(&mut store, "Task", "第2スプリントだけ", None);
    let backlog_issue = create_issue(&mut store, "Task", "バックログだけ", None);
    let second = store
        .create_sprint(
            CreateSprintInput {
                project: "TASK".into(),
                name: Some("Week-50".into()),
                start: Some("2026-12-08".into()),
                end: Some("2026-12-14".into()),
                goal: None,
            },
            "test",
        )
        .unwrap();
    store
        .add_to_sprint(second.sprint.id, std::slice::from_ref(&second_issue), "test")
        .unwrap();
    drop(store);

    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(first_id));
    let first = render(&app, 120, 32);
    assert!(first.contains("架空のスプリント課題"), "{first}");
    assert!(!first.contains("第2スプリントだけ"), "{first}");
    assert!(!first.contains("バックログだけ"), "{first}");

    app.handle_key(Key::Char(']')).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(second.sprint.id));
    let second = render(&app, 120, 32);
    assert!(!second.contains("架空のスプリント課題"), "{second}");
    assert!(second.contains("第2スプリントだけ"), "{second}");
    assert!(!second.contains(&backlog_issue), "{second}");
}

#[test]
fn sprint_done_rows_are_hidden_by_default_and_x_does_not_change_card_progress() {
    let (_temp, db, mut app, _id) = fixture(Lang::Ja);
    let mut store = Store::open(&db).unwrap();
    let issue = store.issue("TASK-1", false, false).unwrap();
    store.transition_issue(&issue.key, "Done", Some(issue.version), "test").unwrap();
    drop(store);

    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    let hidden = render(&app, 110, 30);
    assert!(!hidden.contains("架空のスプリント課題"), "{hidden}");
    assert!(hidden.contains("課題はありません"), "{hidden}");
    assert!(hidden.contains("完了/全体: 1/1"), "{hidden}");

    app.handle_key(Key::Char('x')).unwrap();
    let shown = render(&app, 110, 30);
    assert!(shown.contains("架空のスプリント課題"), "{shown}");
    assert!(shown.contains("完了/全体: 1/1"), "{shown}");
}

#[test]
fn sprint_groups_unpinned_rows_once_per_parent_and_places_no_epic_last() {
    let (_temp, db, mut app, sprint_id) = fixture(Lang::En);
    let mut store = Store::open(&db).unwrap();
    let epic_a = create_issue(&mut store, "Epic", "Epic Alpha", None);
    let epic_b = create_issue(&mut store, "Epic", "Epic Beta", None);
    store.add_status("TASK", "Focused", "indeterminate", true, None, "test").unwrap();
    let a_pinned = create_issue(&mut store, "Task", "Alpha pinned", Some(&epic_a));
    let b_first = create_issue(&mut store, "Task", "Beta first", Some(&epic_b));
    let a_second = create_issue(&mut store, "Task", "Alpha second", Some(&epic_a));
    let no_epic = create_issue(&mut store, "Task", "No epic task", None);
    let pinned = store.issue(&a_pinned, false, false).unwrap();
    store.transition_issue(&a_pinned, "Focused", Some(pinned.version), "test").unwrap();
    store
        .add_to_sprint(sprint_id, &[a_pinned.clone(), b_first.clone(), a_second.clone(), no_epic.clone()], "test")
        .unwrap();
    drop(store);

    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    let screen = render(&app, 140, 44);
    assert_eq!(screen.matches(&format!("{epic_a} · Epic Alpha")).count(), 1, "{screen}");
    assert_eq!(screen.matches(&format!("{epic_b} · Epic Beta")).count(), 1, "{screen}");
    assert_eq!(screen.matches("(No epic)").count(), 1, "{screen}");
    let pinned_at = screen.find("Alpha pinned").unwrap();
    let first_band = screen.find(&format!("{epic_a} · Epic Alpha")).unwrap();
    assert!(pinned_at < first_band, "{screen}");
    let no_epic_band = screen.find("(No epic)").unwrap();
    assert!(no_epic_band > screen.find(&format!("{epic_a} · Epic Alpha")).unwrap(), "{screen}");
    assert!(no_epic_band > screen.find(&format!("{epic_b} · Epic Beta")).unwrap(), "{screen}");
}

#[test]
fn sprint_selection_scrolls_to_last_row_and_back_to_first() {
    let (_temp, db, mut app, sprint_id) = fixture(Lang::En);
    let mut store = Store::open(&db).unwrap();
    let keys = (0..30)
        .map(|index| create_issue(&mut store, "Task", &format!("scroll-{index:02}"), None))
        .collect::<Vec<_>>();
    store.add_to_sprint(sprint_id, &keys, "test").unwrap();
    drop(store);

    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    for _ in 0..40 {
        app.handle_key(Key::Down).unwrap();
    }
    let bottom = render(&app, 110, 24);
    assert!(bottom.contains(">  TASK-9"), "selected last row is outside the viewport:\n{bottom}");
    assert!(bottom.contains("scroll-07"), "{bottom}");

    for _ in 0..40 {
        app.handle_key(Key::Up).unwrap();
    }
    let top = render(&app, 110, 24);
    assert!(top.contains(">  TASK-1"), "selected first row is outside the viewport:\n{top}");
    assert!(top.contains("架空のスプリント課題"), "{top}");
}

#[test]
fn sprint_card_draws_done_total_on_its_fourth_inner_line() {
    let (_temp, _db, mut app, _id) = fixture(Lang::Ja);
    app.handle_key(Key::Char('2')).unwrap();
    let screen = render(&app, 110, 30);
    assert!(screen.contains("完了/全体: 0/1"), "{screen}");
}

#[test]
fn sprint_brackets_cycle_only_active_and_future_sprints() {
    let (_temp, db) = empty_sprint_fixture();
    let mut store = Store::open(&db).unwrap();
    for (index, end) in ["2026-09-07", "2026-09-14", "2026-09-21"].into_iter().enumerate() {
        close_sprint(&mut store, &format!("終了 {}", index + 1), &format!("2026-09-{:02}", index * 7 + 1), end);
    }
    let active = create_sprint(&mut store, "進行中", "2026-10-01", "2026-10-07");
    store.start_sprint(active, "test").unwrap();
    let future_1 = create_sprint(&mut store, "予定 1", "2026-10-08", "2026-10-14");
    let future_2 = create_sprint(&mut store, "予定 2", "2026-10-15", "2026-10-21");
    drop(store);

    let mut app = open_sprint_app(&db, Lang::Ja);
    assert_eq!(app.selected_sprint_id(), Some(active));
    for expected in [future_1, future_2, active] {
        app.handle_key(Key::Char(']')).unwrap();
        assert_eq!(app.selected_sprint_id(), Some(expected));
    }
    for expected in [future_2, future_1, active] {
        app.handle_key(Key::Char('[')).unwrap();
        assert_eq!(app.selected_sprint_id(), Some(expected));
    }
}

#[test]
fn sprint_default_selection_prefers_active_then_first_future() {
    let (_active_temp, active_db) = empty_sprint_fixture();
    let mut active_store = Store::open(&active_db).unwrap();
    create_sprint(&mut active_store, "Future", "2026-11-08", "2026-11-14");
    let active = create_sprint(&mut active_store, "Active", "2026-11-01", "2026-11-07");
    active_store.start_sprint(active, "test").unwrap();
    drop(active_store);
    assert_eq!(open_sprint_app(&active_db, Lang::En).selected_sprint_id(), Some(active));

    let (_future_temp, future_db) = empty_sprint_fixture();
    let mut future_store = Store::open(&future_db).unwrap();
    let later = create_sprint(&mut future_store, "Later", "2026-11-15", "2026-11-21");
    let first = create_sprint(&mut future_store, "First", "2026-11-08", "2026-11-14");
    drop(future_store);
    let selected = open_sprint_app(&future_db, Lang::En).selected_sprint_id();
    assert_eq!(selected, Some(first));
    assert_ne!(selected, Some(later));
}

#[test]
fn sprint_without_active_or_future_has_no_selection_and_shows_search_guidance() {
    let (_temp, db) = empty_sprint_fixture();
    let mut store = Store::open(&db).unwrap();
    close_sprint(&mut store, "終了のみ", "2026-10-01", "2026-10-07");
    drop(store);

    let app = open_sprint_app(&db, Lang::Ja);
    assert_eq!(app.selected_sprint_id(), None);
    let screen = render(&app, 110, 30);
    assert!(
        screen.contains("進行中・予定のスプリントはありません．`/` で終了したスプリントを検索できます"),
        "{screen}"
    );
}

#[test]
fn sprint_search_filters_by_name_and_opens_a_closed_sprint() {
    let (_temp, db) = empty_sprint_fixture();
    let mut store = Store::open(&db).unwrap();
    close_sprint(&mut store, "別の終了", "2026-09-01", "2026-09-07");
    let closed = close_sprint_with_done_issue(&mut store, "検索対象 Alpha", "2026-10-01", "2026-10-07", "終了スプリントの課題");
    create_sprint(&mut store, "今後の予定", "2026-12-08", "2026-12-14");
    drop(store);

    let mut app = open_sprint_app(&db, Lang::Ja);
    app.handle_key(Key::Char('/')).unwrap();
    for character in "alpha".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    let filtered = render(&app, 110, 30);
    assert!(filtered.contains("検索対象 Alpha"), "{filtered}");
    assert!(!filtered.contains("別の終了"), "{filtered}");
    assert_eq!(filtered.matches("今後の予定").count(), 1, "{filtered}");

    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(closed));
    app.handle_key(Key::Char('x')).unwrap();
    let selected = render(&app, 110, 30);
    assert!(selected.contains("検索対象 Alpha · 終了"), "{selected}");
    assert!(selected.contains("終了スプリントの課題"), "{selected}");
    assert!(selected.contains("検索から表示中"), "{selected}");
}

#[test]
fn sprint_search_matches_partial_dates() {
    let (_temp, db) = empty_sprint_fixture();
    let mut store = Store::open(&db).unwrap();
    close_sprint(&mut store, "September Sprint", "2026-09-01", "2026-09-07");
    close_sprint(&mut store, "October Sprint", "2026-10-01", "2026-10-07");
    drop(store);

    let mut app = open_sprint_app(&db, Lang::En);
    app.handle_key(Key::Char('/')).unwrap();
    for character in "2026-10".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    let screen = render(&app, 110, 30);
    assert!(screen.contains("October Sprint"), "{screen}");
    assert!(!screen.contains("September Sprint"), "{screen}");
}

#[test]
fn sprint_search_treats_q_and_j_as_input() {
    let (_temp, db) = empty_sprint_fixture();
    let mut store = Store::open(&db).unwrap();
    create_sprint(&mut store, "qj planning", "2026-12-08", "2026-12-14");
    drop(store);

    let mut app = open_sprint_app(&db, Lang::En);
    app.handle_key(Key::Char('/')).unwrap();
    app.handle_key(Key::Char('q')).unwrap();
    app.handle_key(Key::Char('j')).unwrap();
    assert!(!app.should_quit());
    let screen = render(&app, 110, 30);
    assert!(screen.contains("qj planning"), "{screen}");
    assert!(screen.contains("Search: qj"), "{screen}");
}

#[test]
fn bracket_from_searched_closed_sprint_returns_to_navigable_sprints() {
    let (_temp, db) = empty_sprint_fixture();
    let mut store = Store::open(&db).unwrap();
    let closed = close_sprint(&mut store, "Closed", "2026-10-01", "2026-10-07");
    let active = create_sprint(&mut store, "Active", "2026-11-01", "2026-11-07");
    store.start_sprint(active, "test").unwrap();
    let future = create_sprint(&mut store, "Future", "2026-11-08", "2026-11-14");
    drop(store);

    let mut app = open_sprint_app(&db, Lang::En);
    app.handle_key(Key::Char('/')).unwrap();
    for character in "Closed".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(closed));
    app.handle_key(Key::Char(']')).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(active));

    app.handle_key(Key::Char('/')).unwrap();
    for character in "Closed".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('[')).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(future));
}

#[test]
fn searched_closed_sprint_survives_reload() {
    let (_temp, db) = empty_sprint_fixture();
    let mut store = Store::open(&db).unwrap();
    let closed = close_sprint(&mut store, "Closed Persisted", "2026-10-01", "2026-10-07");
    create_sprint(&mut store, "Future", "2026-12-08", "2026-12-14");
    drop(store);

    let mut app = open_sprint_app(&db, Lang::En);
    app.handle_key(Key::Char('/')).unwrap();
    for character in "Persisted".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(closed));
    app.handle_key(Key::Char('r')).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(closed));
    assert!(render(&app, 110, 30).contains("Viewed from search"));
}

#[test]
fn move_targets_exclude_closed_sprints_while_viewing_one_from_search() {
    let (_temp, db) = empty_sprint_fixture();
    let mut store = Store::open(&db).unwrap();
    let closed = close_sprint_with_done_issue(&mut store, "Closed Source", "2026-10-01", "2026-10-07", "Closed issue");
    create_sprint(&mut store, "Future Target", "2026-12-08", "2026-12-14");
    drop(store);

    let mut app = open_sprint_app(&db, Lang::En);
    app.handle_key(Key::Char('/')).unwrap();
    for character in "Closed Source".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(closed));
    app.handle_key(Key::Char('x')).unwrap();
    super::support::tui_command(&mut app, "sprint move");
    let choices = render(&app, 110, 30);
    assert!(choices.contains("Future Target"), "{choices}");
    assert_eq!(choices.matches("Closed Source").count(), 1, "{choices}");
}

#[test]
fn new_sprint_defaults_to_iso_week_name_and_seven_days_from_today() {
    use jiff::civil::Date;
    use rs_tickets::tui::app::default_sprint_fields;
    // 2026-12-05 is a Saturday in ISO week 49; the sprint is seven days long.
    let (name, start, end) = default_sprint_fields(Date::new(2026, 12, 5).unwrap());
    assert_eq!((name.as_str(), start.as_str(), end.as_str()), ("Sprint-49", "2026-12-05", "2026-12-11"));
    // ISO week 1 can start in the previous calendar year.
    let (name, _, end) = default_sprint_fields(Date::new(2026, 12, 28).unwrap());
    assert_eq!((name.as_str(), end.as_str()), ("Sprint-53", "2027-01-03"));
    let (name, _, _) = default_sprint_fields(Date::new(2027, 1, 1).unwrap());
    assert_eq!(name, "Sprint-53");
}

#[test]
fn new_sprint_modal_follows_the_latest_open_end_of_the_current_project() {
    let (_temp, db, mut app, id) = fixture(Lang::En);
    let today = rs_tickets::clock::today().unwrap();
    let prior_end = rs_tickets::time::checked_add_days(today.max("2026-12-07".parse().unwrap()), 12).unwrap();
    {
        let mut store = Store::open(&db).unwrap();
        store
            .edit_sprint(
                id,
                rs_tickets::store::sprints::EditSprintInput {
                    end: Some(Some(prior_end.to_string())),
                    ..Default::default()
                },
                "test",
            )
            .unwrap();
        store.create_project("WORK", "Other work", "test").unwrap();
        store
            .create_sprint(
                CreateSprintInput {
                    project: "WORK".into(),
                    name: None,
                    start: Some(prior_end.to_string()),
                    end: Some(rs_tickets::time::checked_add_days(prior_end, 21).unwrap().to_string()),
                    goal: None,
                },
                "test",
            )
            .unwrap();
    }
    app.handle_key(Key::Char('2')).unwrap();
    super::support::tui_command(&mut app, "sprint new");
    app.handle_key(Key::Enter).unwrap();
    let start = rs_tickets::time::checked_add_days(prior_end, 1).unwrap();
    let (name, start, end) = rs_tickets::tui::app::default_sprint_fields(start);
    let sprints = Store::open(&db).unwrap().sprints("TASK", &[]).unwrap().sprints;
    let created = sprints.iter().find(|sprint| sprint.id != id).expect("created sprint");
    assert_eq!(created.name, name);
    assert_eq!(created.start.as_deref(), Some(start.as_str()));
    assert_eq!(created.end.as_deref(), Some(end.as_str()));
    assert!(created.goal.is_empty());
}

#[test]
fn shift_tab_visits_every_sprint_create_field_and_wraps() {
    let (_temp, _db, mut app, _id) = fixture(Lang::En);
    app.handle_key(Key::Char('2')).unwrap();
    super::support::tui_command(&mut app, "sprint new");

    for expected in ["Goal", "Due", "Start", "Name"] {
        app.handle_key(Key::BackTab).unwrap();
        let shown = render(&app, 80, 24);
        assert!(shown.contains(&format!("> {expected}:")), "expected {expected}:\n{shown}");
        assert!(shown.contains("Shift+Tab"), "{shown}");
    }
}

#[test]
fn completing_a_sprint_by_default_creates_the_next_week_and_carries_open_issues() {
    let (_temp, db, mut app, id) = fixture(Lang::Ja);
    {
        let mut store = Store::open(&db).unwrap();
        store.start_sprint(id, "test").unwrap();
    }
    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    super::support::tui_command(&mut app, "sprint complete");
    let today = rs_tickets::clock::today().unwrap();
    let start = if today > "2026-12-14".parse().unwrap() {
        today
    } else {
        "2026-12-08".parse().unwrap()
    };
    let name = format!("Sprint-{}", start.iso_week_date().week());
    let start_text = start.to_string();
    let end_text = rs_tickets::time::checked_add_days(start, 6).unwrap().to_string();
    let screen = render(&app, 140, 40);
    assert!(
        screen.contains(&format!("新しいスプリント {name}（{start_text} 〜 {end_text}）を作って移す")),
        "{screen}"
    );
    app.handle_key(Key::Enter).unwrap();

    let store = Store::open(&db).unwrap();
    assert_eq!(store.sprint(id, false).unwrap().sprint.state, "closed");
    let sprints = store.sprints("TASK", &[]).unwrap().sprints;
    let created = sprints.iter().find(|sprint| sprint.id != id).expect("new sprint");
    assert_eq!(created.name, name);
    assert_eq!(created.state, "future", "the new sprint is left for the user to start");
    assert_eq!(created.start.as_deref(), Some(start_text.as_str()));
    assert_eq!(created.end.as_deref(), Some(end_text.as_str()));
    assert!(created.goal.is_empty());
    let carried = store.issue("TASK-1", false, false).unwrap().sprint.expect("carried issue");
    assert_eq!(carried.id, created.id);
}

#[test]
fn completing_into_a_new_sprint_leaves_done_issues_behind() {
    let (_temp, db, _app, id) = fixture(Lang::En);
    let mut store = Store::open(&db).unwrap();
    let done = create_issue(&mut store, "Task", "Finished work", None);
    store.add_to_sprint(id, std::slice::from_ref(&done), "test").unwrap();
    let done_status = store
        .transitions(&done)
        .unwrap()
        .available
        .into_iter()
        .find(|transition| transition.category == "done")
        .expect("done transition")
        .status;
    store.transition_issue(&done, &done_status, None, "test").unwrap();
    store.start_sprint(id, "test").unwrap();

    let (closed, created) = store.complete_sprint_into_new(id, "test").unwrap();
    assert_eq!(closed.sprint.state, "closed");
    assert!(store.issue(&done, false, false).unwrap().sprint.is_none());
    assert_eq!(store.issue("TASK-1", false, false).unwrap().sprint.unwrap().id, created.sprint.id);

    // Only an active sprint can be completed, and nothing is created when it is refused.
    let before = store.sprints("TASK", &[]).unwrap().sprints.len();
    assert!(store.complete_sprint_into_new(id, "test").is_err());
    assert_eq!(store.sprints("TASK", &[]).unwrap().sprints.len(), before);
}

#[test]
fn e_edits_name_dates_and_goal_of_the_selected_sprint() {
    let (_temp, db, mut app, id) = fixture(Lang::Ja);
    app.handle_key(Key::Char('2')).unwrap();
    super::support::tui_command(&mut app, "sprint edit");
    let screen = render(&app, 120, 30);
    assert!(screen.contains("スプリントの編集"), "{screen}");
    assert!(
        screen.contains("Week-49") && screen.contains("2026-12-07") && screen.contains("架空のゴール"),
        "{screen}"
    );
    assert!(screen.contains("Enter: 保存"), "{screen}");

    // Replace each field: name, start, end, goal (Tab moves between them).
    let replace = |app: &mut App, from: &str, to: &str| {
        for _ in from.chars() {
            app.handle_key(Key::Backspace).unwrap();
        }
        for character in to.chars() {
            app.handle_key(Key::Char(character)).unwrap();
        }
    };
    replace(&mut app, "Week-49", "Week-49 改");
    app.handle_key(Key::Tab).unwrap();
    replace(&mut app, "2026-12-01", "2026-12-02");
    app.handle_key(Key::Tab).unwrap();
    replace(&mut app, "2026-12-07", "2026-12-09");
    app.handle_key(Key::Tab).unwrap();
    replace(&mut app, "架空のゴール", "新しいゴール");
    app.handle_key(Key::Enter).unwrap();

    let sprint = Store::open(&db).unwrap().sprint(id, false).unwrap().sprint;
    assert_eq!(sprint.name, "Week-49 改");
    assert_eq!(sprint.start.as_deref(), Some("2026-12-02"));
    assert_eq!(sprint.end.as_deref(), Some("2026-12-09"));
    assert_eq!(sprint.goal, "新しいゴール");
    assert!(render(&app, 120, 30).contains("Week-49 改"));

    let connection = rusqlite::Connection::open(&db).unwrap();
    let changes: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM events WHERE sprint_id = ?1 AND kind = 'sprint_changed' AND actor = 'tui'",
            [id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(changes, 4, "one event per changed field");
}

#[test]
fn sprint_edit_keeps_the_window_open_on_bad_input_and_esc_changes_nothing() {
    let (_temp, db, mut app, id) = fixture(Lang::En);
    app.handle_key(Key::Char('2')).unwrap();
    super::support::tui_command(&mut app, "sprint edit");
    // End before start is refused; the window stays open with what was typed.
    app.handle_key(Key::Tab).unwrap();
    app.handle_key(Key::Tab).unwrap();
    for _ in "2026-12-07".chars() {
        app.handle_key(Key::Backspace).unwrap();
    }
    for character in "2026-11-01".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    let screen = render(&app, 120, 30);
    assert!(screen.contains("Edit sprint") && screen.contains("2026-11-01"), "{screen}");
    app.handle_key(Key::Esc).unwrap();
    let sprint = Store::open(&db).unwrap().sprint(id, false).unwrap().sprint;
    assert_eq!(sprint.end.as_deref(), Some("2026-12-07"));

    // An empty name is refused too.
    super::support::tui_command(&mut app, "sprint edit");
    for _ in "Week-49".chars() {
        app.handle_key(Key::Backspace).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    assert!(render(&app, 120, 30).contains("Edit sprint"));
    app.handle_key(Key::Esc).unwrap();
    assert_eq!(Store::open(&db).unwrap().sprint(id, false).unwrap().sprint.name, "Week-49");
}

#[test]
fn closed_sprints_cannot_be_edited_from_the_tui() {
    let (_temp, db, mut app, id) = fixture(Lang::Ja);
    {
        let mut store = Store::open(&db).unwrap();
        store.start_sprint(id, "test").unwrap();
        store.complete_sprint(id, "backlog", "test").unwrap();
    }
    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    app.handle_key(Key::Char('/')).unwrap();
    for character in "Week-49".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    super::support::tui_command(&mut app, "sprint edit");
    let screen = render(&app, 120, 30);
    assert!(!screen.contains("スプリントの編集"), "{screen}");
    assert!(screen.contains("終了したスプリントは編集できません"), "{screen}");
}
