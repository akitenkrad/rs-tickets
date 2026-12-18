use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::store::sprints::CreateSprintInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};

fn fixture() -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "架空のエピック".into(),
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
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "架空の作業".into(),
                parent: Some(epic.key),
                priority: None,
                start: Some("2026-11-25".into()),
                due: Some("2026-12-08".into()),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    drop(store);
    let app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    (temp, db, app)
}

fn render(app: &App) -> String {
    render_at(app, 110, 28)
}

fn render_at(app: &App, width: u16, height: u16) -> String {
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

fn display_column(line: &str, needle: &str) -> usize {
    let byte = line.find(needle).unwrap_or_else(|| panic!("{needle:?} not found in {line:?}"));
    unicode_width::UnicodeWidthStr::width(&line[..byte])
}

fn sprint_fixture(lang: Lang) -> (TempDir, std::path::PathBuf, App, i64) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "スプリントの親".into(),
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
    let sprint_issue = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "スプリント内の課題".into(),
                parent: Some(epic.key),
                priority: None,
                start: Some("2026-11-25".into()),
                due: Some("2026-11-30".into()),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "スプリント外の課題".into(),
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
    let sprint = store
        .create_sprint(
            CreateSprintInput {
                project: "MYTASK".into(),
                name: Some("Week-48".into()),
                start: Some("2026-11-24".into()),
                end: Some("2026-11-30".into()),
                goal: None,
            },
            "test",
        )
        .unwrap();
    store.add_to_sprint(sprint.sprint.id, &[sprint_issue.key], "test").unwrap();
    store.start_sprint(sprint.sprint.id, "test").unwrap();
    drop(store);
    let app = App::open_with_editor(
        &db,
        Some("project = MYTASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        lang,
        Box::new(NoopEditor),
    )
    .unwrap();
    (temp, db, app, sprint.sprint.id)
}

fn year_boundary_fixture(lang: Lang) -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "架空の年またぎ作業".into(),
                parent: None,
                priority: None,
                start: Some("2020-12-28".into()),
                due: Some("2021-01-10".into()),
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
                name: Some("Year boundary".into()),
                start: Some("2020-12-28".into()),
                end: Some("2021-01-10".into()),
                goal: None,
            },
            "test",
        )
        .unwrap();
    store.add_to_sprint(sprint.sprint.id, &[issue.key], "test").unwrap();
    store.start_sprint(sprint.sprint.id, "test").unwrap();
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        lang,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    (temp, app)
}

fn folding_fixture(lang: Lang) -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let epic_one = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "Epic One With A Summary That Must Be Truncated".into(),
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
    let task_one = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Task One".into(),
                parent: Some(epic_one.key.clone()),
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
    let _subtask_one = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Subtask".into(),
                summary: "Subtask One".into(),
                parent: Some(task_one.key.clone()),
                priority: None,
                start: Some("2026-11-25".into()),
                due: Some("2026-11-26".into()),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    let _subtask_two = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Subtask".into(),
                summary: "Subtask Two".into(),
                parent: Some(task_one.key.clone()),
                priority: None,
                start: Some("2026-11-27".into()),
                due: Some("2026-11-28".into()),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    let task_two = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Task Two".into(),
                parent: Some(epic_one.key.clone()),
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
    let epic_two = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "Epic Two".into(),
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
    let task_three = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Task Three".into(),
                parent: Some(epic_two.key.clone()),
                priority: None,
                start: Some("2026-12-01".into()),
                due: Some("2026-12-02".into()),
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
                name: Some("Fold Sprint".into()),
                start: Some("2026-11-24".into()),
                end: Some("2026-12-05".into()),
                goal: None,
            },
            "test",
        )
        .unwrap();
    store
        .add_to_sprint(sprint.sprint.id, &[task_one.key, task_two.key, task_three.key], "test")
        .unwrap();
    store.start_sprint(sprint.sprint.id, "test").unwrap();
    drop(store);
    let app = App::open_with_editor(
        &db,
        Some("project = MYTASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        lang,
        Box::new(NoopEditor),
    )
    .unwrap();
    (temp, db, app)
}

fn selected_wbs_line(screen: &str) -> &str {
    screen
        .lines()
        .find(|line| line.starts_with('>'))
        .unwrap_or_else(|| panic!("selected WBS row not found:\n{screen}"))
}

#[test]
fn wbs_screen_draws_terminal_headings_numbers_and_text_gantt() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('4')).unwrap();
    assert!(app.is_wbs());
    let screen = render(&app);
    assert!(screen.contains("1 "), "{screen}");
    assert!(screen.contains("1.1"), "{screen}");
    assert!(screen.contains("架空の作業"), "{screen}");
    assert!(screen.contains('█') || screen.contains('▕'), "{screen}");
    assert!(screen.contains("2026/"), "{screen}");
    assert!(!screen.contains("Window"), "Japanese screen leaked English: {screen}");
}

#[test]
fn wbs_header_count_matches_all_issue_rows() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('4')).unwrap();

    let screen = render(&app);
    assert!(screen.lines().next().unwrap().contains("2 件"), "{screen}");
    assert!(screen.contains("MYTASK-1") && screen.contains("MYTASK-2"), "{screen}");
}

#[test]
fn wbs_v_switches_between_issue_list_and_selected_sprint_tree() {
    let (_temp, _db, mut app, _sprint_id) = sprint_fixture(Lang::Ja);
    app.handle_key(Key::Char('4')).unwrap();
    let issues = render(&app);
    assert!(issues.contains("MYTASK-1"), "{issues}");
    assert!(issues.contains("MYTASK-2"), "{issues}");
    assert!(issues.contains("MYTASK-3"), "{issues}");

    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    let sprint = render(&app);
    assert!(sprint.contains("MYTASK-1"), "{sprint}");
    assert!(sprint.contains("MYTASK-2"), "{sprint}");
    assert!(!sprint.contains("MYTASK-3"), "{sprint}");
    assert!(
        sprint.lines().find(|line| line.starts_with('>')).unwrap().contains("MYTASK-1"),
        "{sprint}"
    );

    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    let issues_again = render(&app);
    assert!(issues_again.contains("MYTASK-3"), "{issues_again}");
    assert!(
        issues_again.lines().find(|line| line.starts_with('>')).unwrap().contains("MYTASK-1"),
        "{issues_again}"
    );
}

#[test]
fn wbs_sprint_source_follows_sprint_screen_selection() {
    let (_temp, db, mut app, first_id) = sprint_fixture(Lang::Ja);
    let mut store = Store::open(&db).unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "次のスプリントだけ".into(),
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
    let second = store
        .create_sprint(
            CreateSprintInput {
                project: "MYTASK".into(),
                name: Some("Week-49".into()),
                start: Some("2026-12-01".into()),
                end: Some("2026-12-07".into()),
                goal: None,
            },
            "test",
        )
        .unwrap();
    store.add_to_sprint(second.sprint.id, &[issue.key], "test").unwrap();
    drop(store);

    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(first_id));
    app.handle_key(Key::Char(']')).unwrap();
    assert_eq!(app.selected_sprint_id(), Some(second.sprint.id));
    app.handle_key(Key::Char('4')).unwrap();

    let screen = render(&app);
    assert!(screen.contains("WBS · スプリント: Week-49"), "{screen}");
    assert!(screen.contains("次のスプリントだけ"), "{screen}");
    assert!(!screen.contains("スプリント内の課題"), "{screen}");
    assert_eq!(app.wbs_window().from.to_string(), "2026-12-01");
    assert_eq!(app.wbs_window().to.to_string(), "2026-12-07");
}

#[test]
fn wbs_sprint_source_survives_refresh_and_date_edit_reload() {
    let (_temp, db, mut app, _sprint_id) = sprint_fixture(Lang::Ja);
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Char('r')).unwrap();
    assert!(render(&app).contains("WBS · スプリント: Week-48"));

    super::support::tui_command(&mut app, "dates");
    for character in "2026-11-24".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();

    let screen = render(&app);
    assert!(screen.contains("WBS · スプリント: Week-48"), "{screen}");
    assert!(screen.contains("スプリント内の課題"), "{screen}");
    assert_eq!(
        Store::open(&db).unwrap().issue("MYTASK-1", false, false).unwrap().start.as_deref(),
        Some("2026-11-24")
    );
}

#[test]
fn wbs_sprint_done_visibility_is_shared_with_sprint_screen() {
    let (_temp, db, mut app, _sprint_id) = sprint_fixture(Lang::Ja);
    let mut store = Store::open(&db).unwrap();
    let issue = store.issue("MYTASK-2", false, false).unwrap();
    store.transition_issue(&issue.key, "Done", Some(issue.version), "test").unwrap();
    drop(store);

    app.handle_key(Key::Char('r')).unwrap();
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    let hidden = render(&app);
    assert!(!hidden.contains("スプリント内の課題"), "{hidden}");

    app.handle_key(Key::Char('x')).unwrap();
    let shown = render(&app);
    assert!(shown.contains("スプリント内の課題"), "{shown}");

    app.handle_key(Key::Char('2')).unwrap();
    let sprint_shown = render(&app);
    assert!(sprint_shown.contains("スプリント内の課題"), "{sprint_shown}");

    app.handle_key(Key::Char('x')).unwrap();
    app.handle_key(Key::Char('4')).unwrap();
    let hidden_again = render(&app);
    assert!(!hidden_again.contains("スプリント内の課題"), "{hidden_again}");
}

#[test]
fn wbs_sprint_source_uses_sprint_start_and_end_as_window() {
    let (_temp, _db, mut app, _sprint_id) = sprint_fixture(Lang::Ja);
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();

    assert_eq!(app.wbs_window().from.to_string(), "2026-11-24");
    assert_eq!(app.wbs_window().to.to_string(), "2026-11-30");
}

#[test]
fn wbs_v_without_sprints_keeps_issue_source_and_reports_reason() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();

    assert_eq!(app.status_message(), Some("スプリントがないため，対象を切り替えられません"));
    let screen = render(&app);
    assert!(screen.contains("MYTASK-1") && screen.contains("MYTASK-2"), "{screen}");
}

#[test]
fn wbs_status_header_and_row_values_share_a_display_column() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('4')).unwrap();
    let screen = render(&app);
    let header = screen
        .lines()
        .find(|line| line.contains("ステータス"))
        .unwrap_or_else(|| panic!("{screen}"));
    let row = screen
        .lines()
        .find(|line| line.contains("MYTASK-1"))
        .unwrap_or_else(|| panic!("{screen}"));

    assert!(row.contains("To Do"), "{screen}");
    assert_eq!(display_column(header, "ステータス"), display_column(row, "To Do"));
}

#[test]
fn wbs_sprint_header_count_matches_sprint_tree_rows() {
    let (_temp, _db, mut app, _sprint_id) = sprint_fixture(Lang::Ja);
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    let screen = render(&app);

    assert!(screen.lines().next().unwrap().contains("2 件"), "{screen}");
    assert_eq!(screen.lines().filter(|line| line.contains("MYTASK-")).count(), 2, "{screen}");
}

#[test]
fn wbs_heading_names_issue_and_sprint_sources_in_both_languages() {
    for (lang, issues_title, sprint_title) in [
        (Lang::Ja, "WBS · 課題一覧", "WBS · スプリント: Week-48"),
        (Lang::En, "WBS · Issues", "WBS · Sprint: Week-48"),
    ] {
        let (_temp, _db, mut app, _sprint_id) = sprint_fixture(lang);
        app.handle_key(Key::Char('4')).unwrap();
        let issues = render(&app);
        assert!(issues.contains(issues_title), "{issues}");

        app.handle_key(Key::Char('v')).unwrap();
        let sprint = render(&app);
        assert!(sprint.contains(sprint_title), "{sprint}");
    }
}

#[test]
fn wbs_footer_shows_source_and_only_offers_done_for_sprint_source() {
    let (_temp, _db, mut app, _sprint_id) = sprint_fixture(Lang::Ja);
    super::support::show_full_footer(&mut app);
    app.handle_key(Key::Char('4')).unwrap();
    let issues = render_at(&app, 110, 28);
    let issues_footer = issues.lines().rev().nth(1).unwrap();
    assert!(issues_footer.contains("v  対象"), "{issues}");
    assert!(!issues_footer.contains("x  完了済み"), "{issues}");

    app.handle_key(Key::Char('x')).unwrap();
    assert_eq!(render_at(&app, 110, 28), issues);

    app.handle_key(Key::Char('v')).unwrap();
    let sprint = render_at(&app, 110, 28);
    let sprint_footer = sprint.lines().rev().nth(1).unwrap();
    assert!(sprint_footer.contains("v  対象"), "{sprint}");
    assert!(sprint_footer.contains("x  完了済み"), "{sprint}");
}

#[test]
fn wbs_help_mentions_source_and_sprint_done_keys_in_both_languages() {
    for (lang, source, done) in [(Lang::Ja, "v 対象", "x 完了済み"), (Lang::En, "v source", "x completed")] {
        let (_temp, _db, mut app, _sprint_id) = sprint_fixture(lang);
        app.handle_key(Key::Char('4')).unwrap();
        // The help shows the keys of the source shown: `x` only for the sprint.
        app.handle_key(Key::Char('?')).unwrap();
        let issues = render(&app);
        assert!(issues.contains(source), "{issues}");
        assert!(!issues.contains(done), "{issues}");
        app.handle_key(Key::Esc).unwrap();
        app.handle_key(Key::Char('v')).unwrap();
        app.handle_key(Key::Char('?')).unwrap();
        let screen = render(&app);
        assert!(screen.contains(source), "{screen}");
        assert!(screen.contains(done), "{screen}");
    }
}

#[test]
fn wbs_moves_zooms_shows_all_and_returns_to_today() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('4')).unwrap();
    let initial = app.wbs_window();
    app.handle_key(Key::Char(']')).unwrap();
    assert_eq!(rs_tickets::time::days_between(app.wbs_window().from, initial.from), 7);
    app.handle_key(Key::Char('[')).unwrap();
    assert_eq!(app.wbs_window(), initial);
    app.handle_key(Key::Char('+')).unwrap();
    assert!(rs_tickets::time::days_between(app.wbs_window().to, app.wbs_window().from) < rs_tickets::time::days_between(initial.to, initial.from));
    app.handle_key(Key::Char('-')).unwrap();
    app.handle_key(Key::Char('a')).unwrap();
    assert!(app.wbs_window().from <= rs_tickets::time::parse_date("2026-11-18").unwrap());
    app.handle_key(Key::Char('t')).unwrap();
    assert!(app.wbs_window().from <= rs_tickets::clock::today().unwrap());
    assert!(app.wbs_window().to >= rs_tickets::clock::today().unwrap());
}

#[test]
fn dvorak_wbs_uses_t_for_up_and_shift_t_for_today() {
    let (temp, db, app) = fixture();
    drop(app);
    std::fs::write(temp.path().join("config.toml"), "[tui]\nlayout = \"dvorak\"\n").unwrap();
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('4')).unwrap();

    app.handle_key(Key::Char('h')).unwrap();
    assert_eq!(app.cursor(), 1);
    let before_up = app.wbs_window();
    app.handle_key(Key::Char('t')).unwrap();
    assert_eq!(app.cursor(), 0);
    assert_eq!(app.wbs_window(), before_up, "lowercase t must move up, not jump to today");

    for _ in 0..40 {
        app.handle_key(Key::Char(']')).unwrap();
    }
    let today = rs_tickets::clock::today().unwrap();
    assert!(app.wbs_window().from > today);
    app.handle_key(Key::Char('T')).unwrap();
    assert!(app.wbs_window().from <= today);
    assert!(app.wbs_window().to >= today);
}

#[test]
fn wbs_shift_t_stays_today_when_transition_is_bound_to_shift_t() {
    let (temp, db, app) = fixture();
    drop(app);
    std::fs::write(temp.path().join("config.toml"), "[tui.keys]\ntransition = \"T\"\n").unwrap();
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('4')).unwrap();
    for _ in 0..40 {
        app.handle_key(Key::Char(']')).unwrap();
    }
    let today = rs_tickets::clock::today().unwrap();
    assert!(app.wbs_window().from > today);
    app.handle_key(Key::Char('T')).unwrap();
    assert!(app.wbs_window().from <= today && app.wbs_window().to >= today);
    assert!(!render(&app).contains("ステータスの選択"));
}

#[test]
fn configured_lowercase_t_transition_uses_shift_t_as_the_wbs_today_fallback() {
    let (temp, db, app) = fixture();
    drop(app);
    std::fs::write(temp.path().join("config.toml"), "[tui.keys]\ntransition = \"t\"\n").unwrap();
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('4')).unwrap();

    app.handle_key(Key::Char('?')).unwrap();
    let help = render(&app);
    assert!(help.contains("T 今日"), "{help}");
    assert!(!help.contains("t/T  今日"), "{help}");
    app.handle_key(Key::Esc).unwrap();

    app.handle_key(Key::Char('t')).unwrap();
    assert!(render(&app).contains("ステータスの選択"));
    app.handle_key(Key::Esc).unwrap();

    for _ in 0..40 {
        app.handle_key(Key::Char(']')).unwrap();
    }
    let today = rs_tickets::clock::today().unwrap();
    assert!(app.wbs_window().from > today);
    app.handle_key(Key::Char('T')).unwrap();
    assert!(app.wbs_window().from <= today && app.wbs_window().to >= today);
}

#[test]
fn wbs_zoom_reaches_fourteen_days_and_only_then_draws_the_day_header() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('4')).unwrap();
    assert_eq!(rs_tickets::time::days_between(app.wbs_window().to, app.wbs_window().from), 180);
    let distant = render(&app);
    assert!(
        distant.lines().nth(4).unwrap().trim().is_empty(),
        "180-day day header must be empty:\n{distant}"
    );

    for _ in 0..4 {
        app.handle_key(Key::Char('+')).unwrap();
    }
    assert_eq!(rs_tickets::time::days_between(app.wbs_window().to, app.wbs_window().from), 14);
    let close = render(&app);
    let days = close.lines().nth(4).unwrap();
    assert!(
        days.contains(&app.wbs_window().from.day().to_string()),
        "first day missing from header: {close}"
    );
    assert!(days.chars().filter(char::is_ascii_digit).count() >= 15, "daily labels missing: {close}");
}

#[test]
fn wbs_week_header_uses_iso_week_numbers_at_monday_columns_across_years() {
    for lang in [Lang::Ja, Lang::En] {
        let (_temp, app) = year_boundary_fixture(lang);
        let screen = render(&app);
        let weeks = screen.lines().nth(3).unwrap();
        assert!(weeks.contains("W53 12/28"), "W53 Monday label missing: {screen}");
        assert!(weeks.contains("W01 1/4"), "W01 Monday label missing: {screen}");
        assert_eq!(display_column(weeks, "W53"), 60);
        assert_eq!(display_column(weeks, "W01"), 85);
    }
}

#[test]
fn wbs_date_edit_writes_through_store_with_tui_actor() {
    let (_temp, db, mut app) = fixture();
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Down).unwrap();
    super::support::tui_command(&mut app, "dates");
    for _ in 0..10 {
        app.handle_key(Key::Backspace).unwrap();
    }
    for character in "2026-12-01".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    let issue = Store::open(&db).unwrap().issue("MYTASK-2", false, true).unwrap();
    assert_eq!(issue.start.as_deref(), Some("2026-12-01"));
    assert_eq!(issue.history.unwrap().last().unwrap().actor, "tui");
}

#[test]
fn tab_cycles_list_sprint_planning_wbs_calendar_settings_and_list() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_sprint());
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_planning());
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_wbs());
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_calendar());
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_settings());
    app.handle_key(Key::Tab).unwrap();
    assert!(!app.is_sprint() && !app.is_planning() && !app.is_wbs());
}

#[test]
fn wbs_progress_includes_done_subtasks_excluded_by_the_search() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let task = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Task with filtered children".into(),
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
    for (index, status) in ["Done", "Done", "In Progress"].into_iter().enumerate() {
        let child = store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Subtask".into(),
                    summary: format!("Child {index}"),
                    parent: Some(task.key.clone()),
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
        store.transition_issue(&child.key, status, Some(child.version), "test").unwrap();
    }
    drop(store);

    let mut app = App::open_with_editor(&db, None, GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    assert!(app.query().contains("statusCategory != Done"));
    app.handle_key(Key::Char('4')).unwrap();

    assert_eq!(
        app.wbs_progress(&task.key),
        Some(rs_tickets::viz::progress::ProgressCounts {
            done: 2,
            in_progress: 1,
            not_started: 0,
        })
    );
}

#[test]
fn wbs_scrolls_to_keep_the_selected_row_visible_and_draws_only_visible_rows() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    for index in 0..60 {
        store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Task".into(),
                    summary: format!("架空の作業 {index:02}"),
                    parent: None,
                    priority: None,
                    start: Some("2026-11-25".into()),
                    due: Some("2026-12-08".into()),
                    points: None,
                    labels: vec![],
                    description: String::new(),
                },
                "test",
            )
            .unwrap();
    }
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('4')).unwrap();
    for _ in 0..50 {
        app.handle_key(Key::Down).unwrap();
    }
    let screen = render(&app);
    let selected = screen
        .lines()
        .find(|line| line.starts_with('>'))
        .unwrap_or_else(|| panic!("selected row is off screen:\n{screen}"));
    assert!(selected.contains("51"), "{screen}");
    let bars = screen.lines().filter(|line| line.contains('█')).count();
    let rows = screen.lines().filter(|line| line.contains("MYTASK-")).count();
    assert_eq!(bars, rows, "every visible row and only visible rows get a bar:\n{screen}");
}

#[test]
fn wbs_space_toggles_an_epic_and_shows_hidden_descendant_count() {
    let (_temp, _db, mut app) = folding_fixture(Lang::En);
    app.handle_key(Key::Char('4')).unwrap();
    let expanded = render(&app);
    assert!(selected_wbs_line(&expanded).contains("▾ 1"), "{expanded}");
    assert!(expanded.contains("Subtask One"), "{expanded}");

    app.handle_key(Key::Char(' ')).unwrap();
    let collapsed = render(&app);
    assert!(selected_wbs_line(&collapsed).contains("▸ 1"), "{collapsed}");
    assert!(selected_wbs_line(&collapsed).contains("(+4)"), "{collapsed}");
    assert!(!collapsed.contains("Task One"), "{collapsed}");
    assert!(!collapsed.contains("Subtask One"), "{collapsed}");

    app.handle_key(Key::Char(' ')).unwrap();
    let expanded_again = render(&app);
    assert!(selected_wbs_line(&expanded_again).contains("▾ 1"), "{expanded_again}");
    assert!(expanded_again.contains("Subtask One"), "{expanded_again}");
}

#[test]
fn wbs_space_on_a_task_hides_only_its_subtasks() {
    let (_temp, _db, mut app) = folding_fixture(Lang::En);
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();

    let screen = render(&app);
    assert!(selected_wbs_line(&screen).contains("▸ 1.1"), "{screen}");
    assert!(selected_wbs_line(&screen).contains("Task One (+2)"), "{screen}");
    assert!(!screen.contains("Subtask One"), "{screen}");
    assert!(!screen.contains("Subtask Two"), "{screen}");
    assert!(screen.contains("Task Two"), "{screen}");

    app.handle_key(Key::Down).unwrap();
    let childless = render(&app);
    assert!(selected_wbs_line(&childless).contains("Task Two"), "{childless}");
    app.handle_key(Key::Char(' ')).unwrap();
    assert_eq!(render(&app), childless);
}

#[test]
fn wbs_z_folds_everything_moves_selection_to_the_epic_and_uppercase_z_restores_rows() {
    let (_temp, _db, mut app) = folding_fixture(Lang::En);
    app.handle_key(Key::Char('4')).unwrap();
    for _ in 0..3 {
        app.handle_key(Key::Down).unwrap();
    }
    assert!(selected_wbs_line(&render(&app)).contains("MYTASK-4"));

    app.handle_key(Key::Char('z')).unwrap();
    let collapsed = render(&app);
    assert!(selected_wbs_line(&collapsed).contains("MYTASK-1"), "{collapsed}");
    assert_eq!(collapsed.lines().filter(|line| line.contains("MYTASK-")).count(), 2, "{collapsed}");
    assert!(collapsed.contains("MYTASK-6"), "{collapsed}");

    app.handle_key(Key::Char('Z')).unwrap();
    let expanded = render(&app);
    assert_eq!(expanded.lines().filter(|line| line.contains("MYTASK-")).count(), 7, "{expanded}");
    assert!(expanded.contains("MYTASK-3") && expanded.contains("MYTASK-7"), "{expanded}");
}

#[test]
fn wbs_h_collapses_an_expanded_parent_or_moves_a_child_to_its_parent_and_l_expands() {
    let (_temp, _db, mut app) = folding_fixture(Lang::En);
    app.handle_key(Key::Char('4')).unwrap();

    app.handle_key(Key::Char('h')).unwrap();
    assert!(selected_wbs_line(&render(&app)).contains("▸ 1"));
    app.handle_key(Key::Char('l')).unwrap();
    assert!(selected_wbs_line(&render(&app)).contains("▾ 1"));

    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char('h')).unwrap();
    assert!(selected_wbs_line(&render(&app)).contains("▸ 1.1"));
    app.handle_key(Key::Char('l')).unwrap();
    app.handle_key(Key::Down).unwrap();
    assert!(selected_wbs_line(&render(&app)).contains("MYTASK-3"));
    app.handle_key(Key::Char('h')).unwrap();
    assert!(selected_wbs_line(&render(&app)).contains("MYTASK-2"));
}

#[test]
fn wbs_fold_keeps_original_numbers_and_header_total() {
    let (_temp, _db, mut app) = folding_fixture(Lang::En);
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();

    let screen = render(&app);
    assert!(screen.lines().next().unwrap().contains("7 issues"), "{screen}");
    let second_epic = screen.lines().find(|line| line.contains("MYTASK-6")).unwrap();
    assert!(second_epic.contains("▾ 2"), "{screen}");
}

#[test]
fn wbs_detail_and_date_edit_target_the_selected_visible_row_after_a_fold() {
    let (_temp, db, mut app) = folding_fixture(Lang::En);
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Down).unwrap();
    assert!(selected_wbs_line(&render(&app)).contains("MYTASK-5"));

    app.handle_key(Key::Enter).unwrap();
    let detail = render(&app);
    assert!(detail.contains("MYTASK-5 · Task Two"), "{detail}");
    app.handle_key(Key::Char('h')).unwrap();
    super::support::tui_command(&mut app, "dates");
    for character in "2026-12-03".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();

    let issue = Store::open(&db).unwrap().issue("MYTASK-5", false, false).unwrap();
    assert_eq!(issue.start.as_deref(), Some("2026-12-03"));
    assert!(!render(&app).contains("Subtask One"));
    assert_eq!(
        Store::open(&db).unwrap().issue("MYTASK-3", false, false).unwrap().start.as_deref(),
        Some("2026-11-25")
    );
}

#[test]
fn wbs_fold_state_survives_refresh_and_source_round_trip() {
    let (_temp, _db, mut app) = folding_fixture(Lang::En);
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    assert!(!render(&app).contains("Task One"));

    app.handle_key(Key::Char('r')).unwrap();
    assert!(!render(&app).contains("Task One"));
    app.handle_key(Key::Char('v')).unwrap();
    let sprint = render(&app);
    assert!(sprint.contains("WBS · Sprint: Fold Sprint"), "{sprint}");
    assert!(!sprint.contains("Task One"), "{sprint}");
    app.handle_key(Key::Char('x')).unwrap();
    assert!(!render(&app).contains("Task One"));
    app.handle_key(Key::Char('v')).unwrap();
    assert!(!render(&app).contains("Task One"));
}

#[test]
fn wbs_header_and_rows_align_columns_with_mixed_fold_markers() {
    let (_temp, _db, mut app) = folding_fixture(Lang::Ja);
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    let screen = render(&app);
    let header = screen
        .lines()
        .find(|line| line.contains("番号") && line.contains("キー"))
        .unwrap_or_else(|| panic!("{screen}"));
    let key_column = display_column(header, "キー");
    let status_column = display_column(header, "ステータス");
    let summary_column = display_column(header, "件名");
    for (key, summary) in [
        ("MYTASK-1", "Epic One"),
        ("MYTASK-2", "Task One"),
        ("MYTASK-5", "Task Two"),
        ("MYTASK-6", "Epic Two"),
        ("MYTASK-7", "Task Three"),
    ] {
        let row = screen.lines().find(|line| line.contains(key)).unwrap_or_else(|| panic!("{screen}"));
        assert_eq!(display_column(row, key), key_column, "{row:?}");
        assert_eq!(display_column(row, "To Do"), status_column, "{row:?}");
        assert_eq!(display_column(row, summary), summary_column, "{row:?}");
    }
}

#[test]
fn wbs_footer_and_help_describe_fold_keys_in_both_languages() {
    for (lang, footer, space, horizontal, all) in [
        (Lang::Ja, "Space  折畳", "Space 折畳", "←→/hl 畳む/開く", "z/Z 全部畳む/開く"),
        (Lang::En, "Space  fold", "Space fold", "←→/hl fold/open", "z/Z fold/open all"),
    ] {
        let (_temp, _db, mut app) = folding_fixture(lang);
        super::support::show_full_footer(&mut app);
        app.handle_key(Key::Char('4')).unwrap();
        let screen = render_at(&app, 110, 28);
        assert!(screen.lines().rev().take(3).any(|line| line.contains(footer)), "{screen}");
        app.handle_key(Key::Char('?')).unwrap();
        let help = render(&app);
        assert!(help.contains(space), "{help}");
        assert!(help.contains(horizontal), "{help}");
        assert!(help.contains(all), "{help}");
    }
}

struct FixedEditor(&'static str);

impl rs_tickets::tui::editor::Editor for FixedEditor {
    fn edit(&mut self, _initial: &str) -> rs_tickets::error::AppResult<Option<String>> {
        Ok(Some(self.0.to_owned()))
    }
}

#[test]
fn detail_opened_from_wbs_edits_and_comments_on_the_shown_issue() {
    let (_temp, db, _app) = fixture();
    for (command, editor_text) in [("comment", "架空のコメント"), ("edit", "架空の説明")] {
        let mut app = App::open_with_editor(
            &db,
            Some("project = MYTASK".into()),
            GraphicsPreference::Off,
            Lang::Ja,
            Box::new(FixedEditor(editor_text)),
        )
        .unwrap();
        // The task sits under a collapsed epic on the list screen, so it is not a list row.
        app.handle_key(Key::Char('4')).unwrap();
        app.handle_key(Key::Down).unwrap();
        app.handle_key(Key::Enter).unwrap();
        super::support::tui_command(&mut app, command);
    }
    let store = Store::open(&db).unwrap();
    let task = store.issue("MYTASK-2", true, true).unwrap();
    assert_eq!(task.description, "架空の説明");
    let comments = task.comments.unwrap_or_default();
    assert!(
        comments.iter().any(|comment| comment.body == "架空のコメント"),
        "comments: {}",
        comments.len()
    );
    let epic = store.issue("MYTASK-1", true, true).unwrap();
    assert!(epic.description.is_empty() && epic.comments.unwrap_or_default().is_empty());
}
