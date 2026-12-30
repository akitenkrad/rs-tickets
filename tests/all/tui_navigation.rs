//! Navigation shared by every TUI screen: the screen numbers in the order of the work, Tab and
//! Shift+Tab, the movement keys (g/G, Ctrl+d/Ctrl+u), Esc, the tab row with the ledger, the
//! shared footer group, and the help of the current screen only.

use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::store::sprints::CreateSprintInput;
use rs_tickets::tui::app::{App, EditorEnvironment, Key, LedgerEntry, SyncLauncher, TuiLedgers};
use rs_tickets::tui::{editor::NoopEditor, ui};

const ISSUES: usize = 40;
const SPRINT_ISSUES: usize = 15;

fn task(summary: String, description: String) -> CreateIssueInput {
    CreateIssueInput {
        project: "TASK".into(),
        issue_type: "Task".into(),
        summary,
        parent: None,
        priority: Some("Medium".into()),
        start: Some("2026-12-01".into()),
        due: Some("2026-12-20".into()),
        points: Some(1.0),
        labels: vec![],
        description,
    }
}

/// Forty top-level tasks; the first fifteen in a started sprint. The first task has a long
/// description so that its details scroll.
fn seed(db: &std::path::Path) {
    let mut store = Store::open(db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    let mut keys = Vec::new();
    for index in 0..ISSUES {
        let description = if index == 0 {
            (1..=80).map(|line| format!("line {line}")).collect::<Vec<_>>().join("\n")
        } else {
            String::new()
        };
        let issue = store.create_issue(task(format!("Task number {index:02}"), description), "test").unwrap();
        keys.push(issue.key);
    }
    let sprint = store
        .create_sprint(
            CreateSprintInput {
                project: "TASK".into(),
                name: Some("Week-49".into()),
                start: Some("2026-12-01".into()),
                end: Some("2026-12-14".into()),
                goal: None,
            },
            "test",
        )
        .unwrap();
    store.add_to_sprint(sprint.sprint.id, &keys[..SPRINT_ISSUES], "test").unwrap();
    store.start_sprint(sprint.sprint.id, "test").unwrap();
}

fn fixture(lang: Lang) -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    seed(&db);
    let app = App::open_with_editor(&db, Some("project = TASK".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    (temp, app)
}

fn fixture_with_config(lang: Lang, config: &str) -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    seed(&db);
    std::fs::write(temp.path().join("config.toml"), config).unwrap();
    let app = App::open_with_editor(&db, Some("project = TASK".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    (temp, app)
}

struct NoSync;

impl SyncLauncher for NoSync {
    fn launch(&mut self, _root: &std::path::Path, _selector: &[std::ffi::OsString]) -> bool {
        false
    }
}

/// Ledgers personal (shown) and work, each a database of its own.
fn ledger_fixture(lang: Lang) -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let personal = temp.path().join("personal.db");
    let work = temp.path().join("work.db");
    seed(&personal);
    seed(&work);
    let ledgers = TuiLedgers {
        registry_file: None,
        current: Some("personal".into()),
        default: Some("personal".into()),
        ledgers: vec![
            LedgerEntry {
                name: "personal".into(),
                database: personal.clone(),
            },
            LedgerEntry {
                name: "work".into(),
                database: work,
            },
        ],
    };
    let app = App::open_with_ledgers(
        &personal,
        None,
        GraphicsPreference::Off,
        lang,
        Box::new(NoopEditor),
        EditorEnvironment::new(None, None, None),
        ledgers,
        Box::new(NoSync),
    )
    .unwrap();
    (temp, app)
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

fn footer(screen: &str) -> String {
    let lines = screen.lines().collect::<Vec<_>>();
    lines[lines.len() - 3..].join("\n")
}

fn press(app: &mut App, keys: &[Key]) {
    for key in keys {
        app.handle_key(*key).unwrap();
    }
}

fn wait_for_note_index(app: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.note_index_in_progress() && Instant::now() < deadline {
        app.refresh_if_due(Instant::now()).unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!app.note_index_in_progress());
}

#[test]
fn number_keys_open_the_screens_in_the_order_of_the_work() {
    let (_temp, mut app) = fixture(Lang::En);
    press(&mut app, &[Key::Char('2')]);
    assert!(app.is_sprint());
    press(&mut app, &[Key::Char('3')]);
    assert!(app.is_planning());
    press(&mut app, &[Key::Char('4')]);
    assert!(app.is_wbs());
    press(&mut app, &[Key::Char('5')]);
    assert!(app.is_calendar());
    press(&mut app, &[Key::Char('6')]);
    assert!(app.is_settings());
    press(&mut app, &[Key::Char('1')]);
    assert!(!app.is_sprint() && !app.is_planning() && !app.is_wbs() && !app.is_settings() && !app.is_detail());
}

#[test]
fn tab_goes_forward_and_shift_tab_goes_back_around_the_six_screens() {
    let (_temp, mut app) = fixture(Lang::En);
    let forward: [fn(&App) -> bool; 6] = [App::is_sprint, App::is_planning, App::is_wbs, App::is_calendar, App::is_settings, |app| {
        !app.is_sprint() && !app.is_planning() && !app.is_wbs() && !app.is_calendar() && !app.is_settings()
    }];
    for check in forward {
        press(&mut app, &[Key::Tab]);
        assert!(check(&app));
    }
    let backward: [fn(&App) -> bool; 6] = [App::is_settings, App::is_calendar, App::is_wbs, App::is_planning, App::is_sprint, |app| {
        !app.is_sprint() && !app.is_planning() && !app.is_wbs() && !app.is_calendar() && !app.is_settings()
    }];
    for check in backward {
        press(&mut app, &[Key::BackTab]);
        assert!(check(&app));
    }
}

#[test]
fn the_details_switch_screens_with_numbers_tab_and_shift_tab() {
    let (_temp, mut app) = fixture(Lang::En);
    press(&mut app, &[Key::Enter]);
    assert!(app.is_detail());
    press(&mut app, &[Key::Char('4')]);
    assert!(app.is_wbs());

    press(&mut app, &[Key::Char('1'), Key::Enter]);
    assert!(app.is_detail());
    press(&mut app, &[Key::Tab]);
    assert!(app.is_sprint());

    press(&mut app, &[Key::Char('1'), Key::Enter, Key::BackTab]);
    assert!(app.is_settings());
}

#[test]
fn g_and_shift_g_and_half_pages_move_on_the_list() {
    let (_temp, mut app) = fixture(Lang::En);
    let screen = render(&app, 110, 28);
    // 28 rows: the header (2), the column heading (1) and the compact footer (2) leave 23 rows.
    assert!(screen.contains("Task number 00"), "{screen}");
    let visible = 23;
    assert_eq!(app.cursor(), 0);
    press(&mut app, &[Key::Ctrl('d')]);
    assert_eq!(app.cursor(), visible / 2);
    press(&mut app, &[Key::Ctrl('d')]);
    assert_eq!(app.cursor(), visible / 2 * 2);
    press(&mut app, &[Key::Ctrl('u')]);
    assert_eq!(app.cursor(), visible / 2);
    press(&mut app, &[Key::Char('G')]);
    assert_eq!(app.cursor(), ISSUES - 1);
    press(&mut app, &[Key::Ctrl('d')]);
    assert_eq!(app.cursor(), ISSUES - 1);
    press(&mut app, &[Key::Char('g')]);
    assert_eq!(app.cursor(), 0);
    press(&mut app, &[Key::Ctrl('u')]);
    assert_eq!(app.cursor(), 0);
}

#[test]
fn dvorak_uses_h_for_down_and_t_for_up_on_the_list() {
    let (_temp, mut app) = fixture_with_config(Lang::En, "[tui]\nlayout = \"dvorak\"\n");
    assert_eq!(app.cursor(), 0);
    press(&mut app, &[Key::Char('h'), Key::Char('h')]);
    assert_eq!(app.cursor(), 2);
    press(&mut app, &[Key::Char('t')]);
    assert_eq!(app.cursor(), 1);
}

#[test]
fn qwerty_keeps_j_for_down_and_k_for_up_on_the_list() {
    let (_temp, mut app) = fixture_with_config(Lang::En, "[tui]\nlayout = \"qwerty\"\n");
    assert_eq!(app.cursor(), 0);
    press(&mut app, &[Key::Char('j'), Key::Char('j')]);
    assert_eq!(app.cursor(), 2);
    press(&mut app, &[Key::Char('k')]);
    assert_eq!(app.cursor(), 1);
}

#[test]
fn dvorak_movement_letters_are_text_while_search_is_being_edited() {
    let (_temp, mut app) = fixture_with_config(Lang::En, "[tui]\nlayout = \"dvorak\"\n");
    press(&mut app, &[Key::Char('/'), Key::Char('h'), Key::Char('t')]);
    let search = render(&app, 110, 28);
    assert!(search.contains("ht"), "{search}");
    assert_eq!(app.cursor(), 0);
}

#[test]
fn transition_shortcut_opens_status_from_issue_screens() {
    for keys in [vec![], vec![Key::Char('2')], vec![Key::Char('3')], vec![Key::Char('4')]] {
        let (_temp, mut app) = fixture(Lang::En);
        press(&mut app, &keys);
        press(&mut app, &[Key::Char('s')]);
        let status = render(&app, 110, 28);
        assert!(status.contains("Select status"), "keys {keys:?}: {status}");
    }
}

#[test]
fn configured_transition_shortcut_replaces_s() {
    let (_temp, mut app) = fixture_with_config(Lang::En, "[tui.keys]\ntransition = \"u\"\n");
    press(&mut app, &[Key::Char('s')]);
    assert!(!render(&app, 110, 28).contains("Select status"));
    press(&mut app, &[Key::Char('u')]);
    assert!(render(&app, 110, 28).contains("Select status"));
}

#[test]
fn transition_shortcut_matches_the_command_in_all_ledgers() {
    let (_shortcut_temp, mut shortcut) = ledger_fixture(Lang::En);
    super::support::tui_command(&mut shortcut, "store all");
    press(&mut shortcut, &[Key::Char('s')]);

    let (_command_temp, mut command) = ledger_fixture(Lang::En);
    super::support::tui_command(&mut command, "store all");
    super::support::tui_command(&mut command, "transition");

    assert_eq!(shortcut.status_message(), command.status_message());
    assert_eq!(shortcut.is_all_stores(), command.is_all_stores());
    assert!(render(&shortcut, 110, 28).contains("Select status"));
    assert!(render(&command, 110, 28).contains("Select status"));
}

#[test]
fn g_and_shift_g_and_half_pages_move_on_every_screen() {
    for (screen_key, fixed_rows) in [
        ('2', Some(SPRINT_ISSUES)),
        ('3', Some(ISSUES - SPRINT_ISSUES)),
        ('4', Some(ISSUES)),
        ('6', None),
    ] {
        let (temp, mut app) = fixture(Lang::En);
        let rows = fixed_rows.unwrap_or_else(|| {
            let issue_types = Store::open(&temp.path().join("tickets.db"))
                .unwrap()
                .project("TASK")
                .unwrap()
                .issue_types
                .len();
            7 + issue_types
        });
        press(&mut app, &[Key::Char(screen_key)]);
        render(&app, 110, 28);
        assert_eq!(app.cursor(), 0, "screen {screen_key}");
        press(&mut app, &[Key::Char('G')]);
        assert_eq!(app.cursor(), rows - 1, "screen {screen_key}");
        press(&mut app, &[Key::Char('g')]);
        assert_eq!(app.cursor(), 0, "screen {screen_key}");
        press(&mut app, &[Key::Ctrl('d')]);
        let half = app.cursor();
        assert!(half > 0, "screen {screen_key}");
        // Settings can have more than eight dynamic rows while the whole list still fits in the
        // viewport, so a half-page move correctly reaches its last row.
        assert!(screen_key == '6' || rows < 8 || half < rows - 1, "screen {screen_key}: {half}");
        press(&mut app, &[Key::Ctrl('u')]);
        assert_eq!(app.cursor(), 0, "screen {screen_key}");
        // The same keys move without having been drawn.
        press(&mut app, &[Key::Char('j'), Key::Char('k')]);
        assert_eq!(app.cursor(), 0, "screen {screen_key}");
    }
}

#[test]
fn the_planning_sprint_table_moves_with_the_same_keys() {
    let (_temp, mut app) = fixture(Lang::En);
    press(&mut app, &[Key::Char('3'), Key::Char('l')]);
    render(&app, 110, 28);
    press(&mut app, &[Key::Char('G')]);
    assert_eq!(app.cursor(), SPRINT_ISSUES - 1);
    press(&mut app, &[Key::Ctrl('u')]);
    assert!(app.cursor() < SPRINT_ISSUES - 1);
    press(&mut app, &[Key::Char('g')]);
    assert_eq!(app.cursor(), 0);
    press(&mut app, &[Key::Ctrl('d')]);
    assert!(app.cursor() > 0);
}

#[test]
fn the_details_scroll_with_g_shift_g_and_half_pages() {
    let (_temp, mut app) = fixture(Lang::En);
    press(&mut app, &[Key::Enter]);
    assert!(app.is_detail());
    render(&app, 100, 24);
    assert_eq!(app.cursor(), 0);
    press(&mut app, &[Key::Char('G')]);
    let end = app.cursor();
    assert!(end > 40, "{end}");
    press(&mut app, &[Key::Char('g')]);
    assert_eq!(app.cursor(), 0);
    press(&mut app, &[Key::Ctrl('d')]);
    let half = app.cursor();
    assert!(half > 1 && half < end, "{half}");
    press(&mut app, &[Key::Ctrl('u')]);
    assert_eq!(app.cursor(), 0);
    press(&mut app, &[Key::Char('j')]);
    assert_eq!(app.cursor(), 1);
}

#[test]
fn modals_with_choices_jump_to_the_first_and_last_choice() {
    let (_temp, mut app) = fixture(Lang::En);
    super::support::tui_command(&mut app, "transition");
    press(&mut app, &[Key::Char('G')]);
    let screen = render(&app, 110, 28);
    let selected = screen.lines().find(|line| line.contains("│>")).unwrap_or_default().to_owned();
    assert!(selected.contains("Done"), "{screen}");
    press(&mut app, &[Key::Char('g')]);
    let screen = render(&app, 110, 28);
    let selected = screen.lines().find(|line| line.contains("│>")).unwrap_or_default().to_owned();
    assert!(selected.contains("In Progress"), "{screen}");
}

#[test]
fn wbs_moves_the_period_with_brackets_and_folds_with_arrows_and_hl_alike() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    let mut epic = task("Epic".into(), String::new());
    epic.issue_type = "Epic".into();
    let epic = store.create_issue(epic, "test").unwrap();
    let mut child = task("Child".into(), String::new());
    child.parent = Some(epic.key.clone());
    store.create_issue(child, "test").unwrap();
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some("project = TASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    press(&mut app, &[Key::Char('4')]);
    assert!(app.is_wbs());

    let initial = app.wbs_window();
    press(&mut app, &[Key::Char(']')]);
    assert_eq!(rs_tickets::time::days_between(app.wbs_window().from, initial.from), 7);
    press(&mut app, &[Key::Char('[')]);
    assert_eq!(app.wbs_window(), initial);
    press(&mut app, &[Key::Char('['), Key::Char('[')]);
    assert_eq!(rs_tickets::time::days_between(app.wbs_window().from, initial.from), -14);

    let window = app.wbs_window();
    press(&mut app, &[Key::Left]);
    assert_eq!(app.wbs_window(), window, "← no longer moves the period");
    let folded_by_arrow = render(&app, 110, 28);
    press(&mut app, &[Key::Right]);
    let opened_by_arrow = render(&app, 110, 28);
    press(&mut app, &[Key::Char('h')]);
    let folded_by_h = render(&app, 110, 28);
    press(&mut app, &[Key::Char('l')]);
    let opened_by_l = render(&app, 110, 28);
    assert_eq!(app.wbs_window(), window);
    assert!(!folded_by_arrow.contains("Child"), "{folded_by_arrow}");
    assert!(opened_by_arrow.contains("Child"), "{opened_by_arrow}");
    assert_eq!(folded_by_arrow, folded_by_h);
    assert_eq!(opened_by_arrow, opened_by_l);
}

#[test]
fn shift_o_opens_notes_from_the_details_and_o_does_nothing() {
    let (_temp, mut app) = fixture(Lang::En);
    wait_for_note_index(&mut app);
    press(&mut app, &[Key::Enter]);
    press(&mut app, &[Key::Char('o')]);
    assert_eq!(app.status_message(), None);
    assert!(app.is_detail());
    press(&mut app, &[Key::Char('O')]);
    assert_eq!(app.status_message(), Some("No notes"));
}

#[test]
fn view_save_command_opens_the_dialog_and_old_shift_keys_do_not() {
    let (_temp, mut app) = fixture(Lang::En);
    press(&mut app, &[Key::Char('S')]);
    assert!(!render(&app, 110, 28).contains("View name"));
    press(&mut app, &[Key::Char('V')]);
    assert!(!render(&app, 110, 28).contains("View name"));
    super::support::tui_command(&mut app, "view save");
    assert!(render(&app, 110, 28).contains("View name"));
}

#[test]
fn esc_leaves_the_details_and_clears_a_search_on_the_list() {
    let (_temp, mut app) = fixture(Lang::En);
    let query = app.query().to_owned();
    press(&mut app, &[Key::Enter, Key::Esc]);
    assert!(!app.is_detail());

    press(&mut app, &[Key::Char('/')]);
    for character in "number 07".chars() {
        press(&mut app, &[Key::Char(character)]);
    }
    press(&mut app, &[Key::Enter]);
    assert_eq!(app.visible_keys().len(), 1);
    assert_ne!(app.query(), query);
    press(&mut app, &[Key::Esc]);
    assert_eq!(app.visible_keys().len(), ISSUES);
    assert_eq!(app.query(), query);
    // Nothing left to clear: Esc does nothing.
    press(&mut app, &[Key::Esc]);
    assert_eq!(app.visible_keys().len(), ISSUES);
    assert!(!app.should_quit());
}

#[test]
fn esc_clears_the_planning_filter() {
    let (_temp, mut app) = fixture(Lang::En);
    press(&mut app, &[Key::Char('3'), Key::Char('/')]);
    for character in "number 3".chars() {
        press(&mut app, &[Key::Char(character)]);
    }
    press(&mut app, &[Key::Enter]);
    // "3" can match either the issue key or the summary once the terms are split.
    let matches = [23, 24].into_iter().chain(30..=40).map(|seq| format!("TASK-{seq}")).collect::<Vec<_>>();
    assert_eq!(app.planning_backlog_keys(), matches);
    press(&mut app, &[Key::Esc]);
    assert_eq!(app.planning_backlog_keys().len(), ISSUES - SPRINT_ISSUES);
    assert!(app.is_planning());
}

#[test]
fn the_tab_row_numbers_the_screens_and_names_the_ledger() {
    for (lang, tabs, all) in [
        (
            Lang::En,
            ["1 Issues", "2 Sprint", "3 Planning", "4 WBS", "5 Calendar", "6 Settings"],
            "All ledgers",
        ),
        (
            Lang::Ja,
            ["1 課題", "2 スプリント", "3 計画", "4 WBS", "5 カレンダー", "6 設定"],
            "全台帳",
        ),
    ] {
        let (_temp, mut app) = ledger_fixture(lang);
        for width in [110, 80] {
            let screen = render(&app, width, 28);
            let top = screen.lines().next().unwrap();
            let mut column = 0;
            for tab in tabs {
                let at = top[column..].find(tab).unwrap_or_else(|| panic!("{tab:?} at {width}: {top}"));
                column += at + tab.len();
            }
            assert!(top.trim_end().ends_with("personal"), "{top}");
        }
        super::support::tui_command(&mut app, "store all");
        assert!(app.is_all_stores());
        let top = render(&app, 110, 28).lines().next().unwrap().to_owned();
        assert!(top.trim_end().ends_with(all), "{top}");
    }

    // A single file names no ledger.
    let (_temp, app) = fixture(Lang::En);
    let top = render(&app, 110, 28).lines().next().unwrap().to_owned();
    assert!(!top.contains("personal"), "{top}");
}

#[test]
fn the_tab_row_stays_on_one_line_on_a_narrow_terminal() {
    let (_temp, app) = ledger_fixture(Lang::En);
    for width in [60, 40] {
        let screen = render(&app, width, 20);
        let top = screen.lines().next().unwrap();
        assert!(top.contains("1 Issues"), "{top}");
        assert!(unicode_width::UnicodeWidthStr::width(top) <= usize::from(width));
    }
}

#[test]
fn every_footer_offers_the_shared_keys_and_never_binds_u() {
    let (_temp, mut app) = ledger_fixture(Lang::En);
    super::support::show_full_footer(&mut app);
    for keys in [
        vec![],
        vec![Key::Char('2')],
        vec![Key::Char('3')],
        vec![Key::Char('4')],
        vec![Key::Char('5')],
        vec![Key::Char('6')],
        vec![Key::Char('1'), Key::Enter],
    ] {
        press(&mut app, &keys);
        let screen = render(&app, 240, 28);
        let footer = footer(&screen);
        for key in [" Tab ", " : ", " ? ", " q "] {
            assert!(footer.contains(key), "{key:?} missing:\n{footer}");
        }
        assert!(!footer.contains(" u "), "{footer}");
    }
    press(&mut app, &[Key::Char('1')]);
    super::support::tui_command(&mut app, "store all");
    let footer = footer(&render(&app, 240, 28));
    for key in [" Tab ", " : ", " ? "] {
        assert!(footer.contains(key), "{key:?} missing:\n{footer}");
    }
    assert!(!footer.contains(" u "), "{footer}");
}

#[test]
fn q_on_the_details_footer_says_back() {
    let (_temp, mut app) = fixture(Lang::En);
    super::support::show_full_footer(&mut app);
    press(&mut app, &[Key::Enter]);
    let footer = footer(&render(&app, 240, 28));
    assert!(footer.contains(" q  back"), "{footer}");
    assert!(!footer.contains(" q  quit"), "{footer}");
}

#[test]
fn help_shows_the_keys_of_the_current_screen_movement_and_the_shared_keys() {
    for lang in [Lang::En, Lang::Ja] {
        let (_temp, mut app) = fixture(lang);
        press(&mut app, &[Key::Char('?')]);
        let list = render(&app, 120, 50);
        assert!(!list.contains("+/-"), "{list}");
        assert!(list.contains("Ctrl+d/u"), "{list}");
        assert!(list.contains("Shift+Tab"), "{list}");
        press(&mut app, &[Key::Tab]);
        let list_commands = render(&app, 120, 50);
        assert!(list_commands.contains(":view save"), "{list_commands}");
        press(&mut app, &[Key::Esc, Key::Char('4'), Key::Char('?')]);
        let wbs = render(&app, 120, 50);
        assert!(wbs.contains("+/-"), "{wbs}");
        assert!(wbs.contains("Ctrl+d/u"), "{wbs}");
        press(&mut app, &[Key::Tab]);
        let wbs_commands = render(&app, 120, 50);
        assert!(!wbs_commands.contains(":view save"), "{wbs_commands}");
        let (movement, shared) = match lang {
            Lang::En => ("Movement", "General"),
            Lang::Ja => ("移動（全画面）", "共通"),
        };
        assert!(wbs.contains(movement) && wbs.contains(shared), "{wbs}");
    }
}

#[test]
fn the_shared_keys_have_a_line_of_their_own_at_80_and_110_columns() {
    for lang in [Lang::En, Lang::Ja] {
        for width in [80, 110] {
            let (_temp, mut app) = fixture(lang);
            super::support::show_full_footer(&mut app);
            for keys in [vec![], vec![Key::Char('4')]] {
                press(&mut app, &keys);
                let screen = render(&app, width, 28);
                let lines = screen.lines().collect::<Vec<_>>();
                let shared = lines[lines.len() - 1];
                for key in [" Tab ", " : ", " ? ", " q "] {
                    assert!(shared.contains(key), "{key:?} missing at {width}:\n{screen}");
                }
                let screen_rows = lines[lines.len() - 4..lines.len() - 1].join("\n");
                assert!(!screen_rows.contains(" Tab "), "{screen_rows}");
            }
            // The WBS keeps its own `v` in the rows of the screen's keys.
            let screen = render(&app, width, 28);
            let lines = screen.lines().collect::<Vec<_>>();
            let screen_rows = lines[lines.len() - 4..lines.len() - 1].join("\n");
            assert!(screen_rows.contains(" v "), "`v` missing at {width}:\n{screen}");
        }
    }
}

#[test]
fn a_failing_key_shows_the_error_in_the_status_line_and_keeps_the_tui_open() {
    let (temp, mut app) = ledger_fixture(Lang::En);
    // The work ledger cannot be opened: switching to it fails.
    std::fs::write(temp.path().join("work.db"), b"not a database, only some bytes that sqlite rejects").unwrap();
    super::support::tui_command(&mut app, "store");
    app.handle_key_or_report(Key::Char('j'));
    app.handle_key_or_report(Key::Enter);
    assert_eq!(app.current_store(), Some("personal"));
    let status = app.status_message().expect("the error is in the status line").to_owned();
    assert!(status.contains("not a database"), "{status}");
    assert!(!app.should_quit());
    // The TUI goes on: the next key works and clears the error.
    app.handle_key_or_report(Key::Char('j'));
    assert_eq!(app.status_message(), None);
    assert!(render(&app, 110, 30).contains("personal"));
}
