use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use jiff::ToSpan as _;
use jiff::civil::Date;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use rusqlite::Connection;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, EditorEnvironment, Key, LedgerEntry, SyncLauncher, TuiLedgers};
use rs_tickets::tui::{editor::NoopEditor, ui};
use rs_tickets::views::{ListFilter, ViewDefinition};

fn task(summary: &str, start: Option<Date>, due: Option<Date>) -> CreateIssueInput {
    CreateIssueInput {
        project: "CAL".into(),
        issue_type: "Task".into(),
        summary: summary.into(),
        parent: None,
        priority: None,
        start: start.map(|date| date.to_string()),
        due: due.map(|date| date.to_string()),
        points: None,
        labels: vec![],
        description: String::new(),
    }
}

fn create(store: &mut Store, summary: &str, start: Option<Date>, due: Option<Date>) -> String {
    store.create_issue(task(summary, start, due), "test").unwrap().key
}

fn open(db: &Path, lang: Lang) -> App {
    App::open_with_editor(db, None, GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap()
}

fn fixture() -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("CAL", "Calendar", "test").unwrap();
    drop(store);
    let app = open(&db, Lang::En);
    (temp, db, app)
}

fn view_definition(show_done: bool) -> ViewDefinition {
    ViewDefinition {
        version: 1,
        query: None,
        filter: ListFilter::default(),
        sort: None,
        show_done,
        backlog: false,
    }
}

fn draw(app: &App, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    terminal.backend().buffer().clone()
}

fn text(buffer: &Buffer) -> String {
    let area = buffer.area;
    (area.y..area.bottom())
        .map(|y| {
            let mut line = String::new();
            let mut skip = 0;
            for x in area.x..area.right() {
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

fn render(app: &App, width: u16, height: u16) -> String {
    text(&draw(app, width, height))
}

fn find(buffer: &Buffer, needle: &str) -> Option<(u16, u16)> {
    for y in buffer.area.y..buffer.area.bottom() {
        let mut line = String::new();
        let mut columns = Vec::new();
        for x in buffer.area.x..buffer.area.right() {
            columns.push((line.len(), x));
            line.push_str(buffer[(x, y)].symbol());
        }
        if let Some(offset) = line.find(needle) {
            return columns.into_iter().find(|(byte, _)| *byte == offset).map(|(_, x)| (x, y));
        }
    }
    None
}

fn first_of_month(day: Date) -> Date {
    day.with().day(1).build().unwrap()
}

fn last_of_month(day: Date) -> Date {
    let first = first_of_month(day);
    let next = if first.month() == 12 {
        Date::new(first.year() + 1, 1, 1).unwrap()
    } else {
        Date::new(first.year(), first.month() + 1, 1).unwrap()
    };
    next.checked_sub(1.day()).unwrap()
}

fn week_start(day: Date) -> Date {
    day.checked_sub(i64::from(day.weekday().to_monday_zero_offset()).days()).unwrap()
}

fn first_monday_in_month(today: Date) -> Date {
    let first = first_of_month(today);
    let offset = (7 - first.weekday().to_monday_zero_offset()) % 7;
    first.checked_add(i64::from(offset).days()).unwrap()
}

fn month_week_count(day: Date) -> usize {
    let from = week_start(first_of_month(day));
    let to = week_start(last_of_month(day)).checked_add(6.days()).unwrap();
    usize::try_from(rs_tickets::time::days_between(to, from) / 7 + 1).unwrap()
}

#[test]
fn month_draws_single_and_cross_week_bands_at_both_sizes() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let today = rs_tickets::clock::today().unwrap();
    let monday = first_monday_in_month(today);
    let mut store = Store::open(&db).unwrap();
    store.create_project("CAL", "Calendar", "test").unwrap();
    let single = create(
        &mut store,
        "single week",
        Some(monday.checked_add(1.day()).unwrap()),
        Some(monday.checked_add(2.days()).unwrap()),
    );
    let crossing = create(
        &mut store,
        "crosses week",
        Some(monday.checked_add(4.days()).unwrap()),
        Some(monday.checked_add(10.days()).unwrap()),
    );
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();

    for (width, height) in [(110, 30), (80, 24)] {
        let screen = render(&app, width, height);
        assert!(screen.contains(&single), "{screen}");
        assert!(screen.matches(&crossing).count() >= 2, "{screen}");
        assert!(screen.contains('‹') && screen.contains('›'), "{screen}");
        let line = screen.lines().find(|line| line.contains(&single)).unwrap();
        let column = unicode_width::UnicodeWidthStr::width(&line[..line.find(&single).unwrap()]);
        let expected = usize::from(width) / 7;
        assert!(column.abs_diff(expected) <= 1, "band starts in the wrong day column at {width}: {line}");
        if width == 110 && std::env::var_os("RS_TICKETS_PRINT_CALENDAR").is_some() {
            println!("--- MONTH 110x30 ---\n{screen}");
        }
    }
}

#[test]
fn greedy_lanes_are_deterministic_and_overlaps_use_different_rows() {
    let (_temp, db, _) = fixture();
    let today = rs_tickets::clock::today().unwrap();
    let monday = first_monday_in_month(today);
    let mut store = Store::open(&db).unwrap();
    let long = create(&mut store, "long", Some(monday), Some(monday.checked_add(4.days()).unwrap()));
    let short = create(&mut store, "short", Some(monday), Some(monday.checked_add(1.day()).unwrap()));
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    let first = render(&app, 110, 30);
    let second = render(&app, 110, 30);
    assert_eq!(first, second);
    let long_row = first.lines().position(|line| line.contains(&long)).unwrap();
    let short_row = first.lines().position(|line| line.contains(&short)).unwrap();
    assert!(short_row < long_row, "{first}");
}

#[test]
fn one_visible_lane_prefers_a_one_day_band_over_a_long_band() {
    let (_temp, db, _) = fixture();
    let today = rs_tickets::clock::today().unwrap();
    let monday = week_start(first_of_month(today));
    let sunday = monday.checked_add(6.days()).unwrap();
    let short_day = monday.checked_add(2.days()).unwrap();
    let mut store = Store::open(&db).unwrap();
    let long = create(&mut store, "year-long", Some(monday), Some(sunday));
    let short = create(&mut store, "one day", Some(short_day), Some(short_day));
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();

    // Header (2) + compact footer (3) + weekday heading (1) + one date row
    // per week + one lane in the first week.
    let height = u16::try_from(month_week_count(today) + 7).unwrap();
    let screen = render(&app, 110, height);
    assert!(screen.contains(&short), "{screen}");
    assert!(!screen.contains(&long), "{screen}");
    assert!(screen.contains(&format!("{} +1", short_day.day())), "{screen}");
}

#[test]
fn hidden_lanes_add_the_exact_overflow_count_to_the_date() {
    let (_temp, db, _) = fixture();
    let today = rs_tickets::clock::today().unwrap();
    let day = first_of_month(today);
    let mut store = Store::open(&db).unwrap();
    for index in 0..8 {
        create(&mut store, &format!("overlap {index}"), Some(day), Some(day));
    }
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    let height = 24usize;
    let content_height = height - 2 - 4 - 1;
    let lanes = content_height.div_ceil(month_week_count(today)) - 1;
    let screen = render(&app, 80, u16::try_from(height).unwrap());
    assert!(screen.contains(&format!("{} +{}", day.day(), 8 - lanes)), "{screen}");
}

#[test]
fn week_orders_numeric_issue_keys_naturally() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let today = rs_tickets::clock::today().unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    for index in 1..=10 {
        store
            .create_issue(
                CreateIssueInput {
                    project: "TASK".into(),
                    issue_type: "Task".into(),
                    summary: format!("row {index}"),
                    parent: None,
                    priority: None,
                    start: Some(today.to_string()),
                    due: Some(today.to_string()),
                    points: None,
                    labels: vec![],
                    description: String::new(),
                },
                "test",
            )
            .unwrap();
    }
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Char('m')).unwrap();
    let screen = render(&app, 110, 30);
    let task_2 = screen.find("TASK-2 ").unwrap();
    let task_10 = screen.find("TASK-10 ").unwrap();
    assert!(task_2 < task_10, "{screen}");
}

#[test]
fn month_has_a_weekday_heading_at_both_sizes() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('5')).unwrap();
    for (width, height) in [(110, 30), (80, 24)] {
        let screen = render(&app, width, height);
        let heading = screen.lines().nth(2).unwrap();
        for (index, weekday) in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].into_iter().enumerate() {
            let column = usize::from(width) * index / 7;
            assert_eq!(&heading[column..column + weekday.len()], weekday, "{width}x{height}:\n{screen}");
        }
    }
}

#[test]
fn calendar_footer_and_help_distinguish_period_navigation_from_mode_switching() {
    for (lang, previous_next, mode) in [(Lang::En, "prev/next", "month⇄week"), (Lang::Ja, "前/次", "月⇄週")] {
        let (_temp, db, _) = fixture();
        let mut app = open(&db, lang);
        app.handle_key(Key::Char('5')).unwrap();
        let footer = render(&app, 160, 30);
        assert!(footer.contains(&format!("[]  {previous_next}")), "{footer}");
        assert!(footer.contains(&format!("m  {mode}")), "{footer}");
        app.handle_key(Key::Char('?')).unwrap();
        let help = render(&app, 160, 30);
        assert!(help.contains(&format!("[] {previous_next}")), "{help}");
        assert!(help.contains(&format!("m {mode}")), "{help}");
    }
}

#[test]
fn one_sided_inverted_and_missing_dates_are_normalized() {
    let (_temp, db, _) = fixture();
    let today = rs_tickets::clock::today().unwrap();
    let monday = first_monday_in_month(today);
    let mut store = Store::open(&db).unwrap();
    let start_only = create(&mut store, "start only", Some(monday), None);
    let due_only = create(&mut store, "due only", None, Some(monday.checked_add(1.day()).unwrap()));
    let inverted = create(
        &mut store,
        "inverted",
        Some(monday.checked_add(2.days()).unwrap()),
        Some(monday.checked_add(3.days()).unwrap()),
    );
    let undated = create(&mut store, "undated", None, None);
    drop(store);
    Connection::open(&db)
        .unwrap()
        .execute(
            "UPDATE issues SET start_date = ?1, due_date = ?2 WHERE key = ?3",
            (
                monday.checked_add(5.days()).unwrap().to_string(),
                monday.checked_add(4.days()).unwrap().to_string(),
                &inverted,
            ),
        )
        .unwrap();
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    let screen = render(&app, 110, 30);
    for key in [start_only, due_only, inverted] {
        assert!(screen.contains(&key), "{key}:\n{screen}");
    }
    assert!(!screen.contains(&undated), "{screen}");
    assert!(screen.contains("1 undated issues"), "{screen}");
}

#[test]
fn default_hides_done_saved_view_filters_and_escape_restores_default() {
    let (_temp, db, _) = fixture();
    let today = rs_tickets::clock::today().unwrap();
    let mut store = Store::open(&db).unwrap();
    let red = store
        .create_issue(
            CreateIssueInput {
                labels: vec!["red".into()],
                ..task("red open", Some(today), Some(today))
            },
            "test",
        )
        .unwrap();
    let blue = store
        .create_issue(
            CreateIssueInput {
                labels: vec!["blue".into()],
                ..task("blue open", Some(today), Some(today))
            },
            "test",
        )
        .unwrap();
    let done = store
        .create_issue(
            CreateIssueInput {
                labels: vec!["blue".into()],
                ..task("blue done", Some(today), Some(today))
            },
            "test",
        )
        .unwrap();
    store.transition_issue(&done.key, "Done", Some(done.version), "test").unwrap();
    let mut labels = BTreeSet::new();
    labels.insert("blue".to_owned());
    store
        .save_view(
            "CAL",
            "Blue",
            &ViewDefinition {
                version: 1,
                query: None,
                filter: ListFilter {
                    labels,
                    ..ListFilter::default()
                },
                sort: None,
                show_done: true,
                backlog: false,
            },
            false,
            "test",
        )
        .unwrap();
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    let default = render(&app, 110, 30);
    assert!(default.contains(&red.key) && default.contains(&blue.key), "{default}");
    assert!(!default.contains(&done.key), "{default}");
    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    let viewed = render(&app, 110, 30);
    assert!(!viewed.contains(&red.key), "{viewed}");
    assert!(viewed.contains(&blue.key) && viewed.contains(&done.key), "{viewed}");
    assert!(viewed.contains("View: Blue"), "{viewed}");
    app.handle_key(Key::Esc).unwrap();
    let restored = render(&app, 110, 30);
    assert!(restored.contains(&red.key) && !restored.contains(&done.key), "{restored}");
    assert!(restored.contains("All incomplete"), "{restored}");
}

#[test]
fn week_keeps_the_date_scrolls_selection_and_detail_returns_to_same_row() {
    let (_temp, db, _) = fixture();
    let today = rs_tickets::clock::today().unwrap();
    let mut store = Store::open(&db).unwrap();
    let mut keys = Vec::new();
    for index in 0..24 {
        keys.push(create(&mut store, &format!("week row {index:02}"), Some(today), Some(today)));
    }
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    let selected_date = app.calendar_date();
    app.handle_key(Key::Char('m')).unwrap();
    assert!(app.calendar_is_week());
    assert_eq!(app.calendar_date(), selected_date);
    app.handle_key(Key::Char('j')).unwrap();
    assert_eq!(app.cursor(), 1);
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_detail());
    app.handle_key(Key::Char('q')).unwrap();
    assert!(app.is_calendar() && app.calendar_is_week());
    assert_eq!(app.calendar_date(), selected_date);
    assert_eq!(app.cursor(), 1);
    app.handle_key(Key::Char('G')).unwrap();
    let screen = render(&app, 110, 30);
    assert!(screen.contains(keys.iter().max().unwrap()), "{screen}");
    if std::env::var_os("RS_TICKETS_PRINT_CALENDAR").is_some() {
        println!("--- WEEK 110x30 ---\n{screen}");
    }
}

#[test]
fn month_enter_opens_one_chooses_many_and_ignores_empty_dates() {
    let today = rs_tickets::clock::today().unwrap();

    let (_temp, db, _) = fixture();
    let mut store = Store::open(&db).unwrap();
    create(&mut store, "only today", Some(today), Some(today));
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_detail());

    let (_temp, db, _) = fixture();
    let mut store = Store::open(&db).unwrap();
    create(&mut store, "first today", Some(today), Some(today));
    create(&mut store, "second today", Some(today), Some(today));
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    let choices = render(&app, 110, 30);
    assert!(
        choices.contains("Issues on this date") && choices.contains("first today") && choices.contains("second today"),
        "{choices}"
    );
    app.handle_key(Key::Char('G')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_detail());
    assert!(render(&app, 110, 30).contains("second today"));

    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_calendar());
}

#[test]
fn calendar_navigation_moves_days_months_weeks_and_today() {
    let (_temp, _db, mut app) = fixture();
    let today = app.calendar_date();
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Char('g')).unwrap();
    let first = first_of_month(today);
    assert_eq!(app.calendar_date(), first);
    app.handle_key(Key::Char('l')).unwrap();
    assert_eq!(app.calendar_date(), first.checked_add(1.day()).unwrap());
    app.handle_key(Key::Char('h')).unwrap();
    assert_eq!(app.calendar_date(), first);
    app.handle_key(Key::Char('j')).unwrap();
    assert_eq!(app.calendar_date(), first.checked_add(7.days()).unwrap());
    app.handle_key(Key::Char('k')).unwrap();
    assert_eq!(app.calendar_date(), first);
    app.handle_key(Key::Char('G')).unwrap();
    let last = last_of_month(today);
    assert_eq!(app.calendar_date(), last);
    app.handle_key(Key::Char('l')).unwrap();
    assert_eq!(app.calendar_date(), last.checked_add(1.day()).unwrap());
    app.handle_key(Key::Char('[')).unwrap();
    assert_eq!(app.calendar_date().month(), today.month());
    app.handle_key(Key::Char(']')).unwrap();
    assert_ne!(app.calendar_date().month(), today.month());
    app.handle_key(Key::Char('t')).unwrap();
    assert_eq!(app.calendar_date(), today);
    app.handle_key(Key::Char('m')).unwrap();
    app.handle_key(Key::Char(']')).unwrap();
    assert_eq!(app.calendar_date(), today.checked_add(7.days()).unwrap());
    app.handle_key(Key::Char('[')).unwrap();
    assert_eq!(app.calendar_date(), today);
}

#[test]
fn dvorak_calendar_uses_t_for_up_and_shift_t_for_today() {
    let (temp, db, app) = fixture();
    drop(app);
    std::fs::write(temp.path().join("config.toml"), "[tui]\nlayout = \"dvorak\"\n").unwrap();
    let mut app = open(&db, Lang::En);
    let today = app.calendar_date();
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Char('g')).unwrap();
    let first = first_of_month(today);
    app.handle_key(Key::Char('h')).unwrap();
    assert_eq!(app.calendar_date(), first.checked_add(7.days()).unwrap());
    app.handle_key(Key::Char('t')).unwrap();
    assert_eq!(app.calendar_date(), first);

    app.handle_key(Key::Char(']')).unwrap();
    assert_ne!(app.calendar_date(), today);
    app.handle_key(Key::Char('T')).unwrap();
    assert_eq!(app.calendar_date(), today);
}

#[test]
fn transition_shortcut_opens_status_for_the_calendar_issue() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let today = rs_tickets::clock::today().unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("CAL", "Calendar", "test").unwrap();
    create(&mut store, "selected today", Some(today), Some(today));
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Char('s')).unwrap();
    let status = render(&app, 110, 30);
    assert!(status.contains("Select status"), "{status}");
}

#[test]
fn calendar_transition_command_and_shortcut_choose_among_multiple_issues() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let today = rs_tickets::clock::today().unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("CAL", "Calendar", "test").unwrap();
    create(&mut store, "first today", Some(today), Some(today));
    create(&mut store, "second today", Some(today), Some(today));
    drop(store);

    for shortcut in [false, true] {
        let mut app = open(&db, Lang::En);
        app.handle_key(Key::Char('5')).unwrap();
        if shortcut {
            app.handle_key(Key::Char('s')).unwrap();
        } else {
            super::support::tui_command(&mut app, "transition");
        }
        let choices = render(&app, 110, 30);
        assert!(choices.contains("Issues on this date"), "{choices}");
        app.handle_key(Key::Enter).unwrap();
        let status = render(&app, 110, 30);
        assert!(status.contains("Select status"), "{status}");
    }
}

#[test]
fn number_keys_five_and_six_and_tabs_include_calendar() {
    let (_temp, _db, mut app) = fixture();
    app.handle_key(Key::Char('5')).unwrap();
    assert!(app.is_calendar());
    app.handle_key(Key::Char('6')).unwrap();
    assert!(app.is_settings());
    app.handle_key(Key::Char('4')).unwrap();
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_calendar());
    app.handle_key(Key::Tab).unwrap();
    assert!(app.is_settings());
    app.handle_key(Key::BackTab).unwrap();
    assert!(app.is_calendar());
}

struct NoSync;

impl SyncLauncher for NoSync {
    fn launch(&mut self, _root: &Path, _selector: &[OsString]) -> bool {
        false
    }
}

fn ledger_app(temp: &TempDir) -> App {
    let personal = temp.path().join("personal.db");
    let work = temp.path().join("work.db");
    let today = rs_tickets::clock::today().unwrap();
    for (db, project, summary) in [(&personal, "CAL", "personal issue"), (&work, "WORK", "work issue")] {
        let mut store = Store::open(db).unwrap();
        store.create_project(project, project, "test").unwrap();
        store
            .create_issue(
                CreateIssueInput {
                    project: project.into(),
                    issue_type: "Task".into(),
                    summary: summary.into(),
                    parent: None,
                    priority: None,
                    start: Some(today.to_string()),
                    due: Some(today.to_string()),
                    points: None,
                    labels: vec![],
                    description: String::new(),
                },
                "test",
            )
            .unwrap();
    }
    let mut store = Store::open(&personal).unwrap();
    store.save_view("CAL", "Personal", &view_definition(false), false, "test").unwrap();
    drop(store);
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
    App::open_with_ledgers(
        &personal,
        None,
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
        EditorEnvironment::new(None, None, None),
        ledgers,
        Box::new(NoSync),
    )
    .unwrap()
}

#[test]
fn ledger_switch_clears_view_and_all_ledgers_prefix_keys_and_reject_views() {
    let temp = TempDir::new().unwrap();
    let mut app = ledger_app(&temp);
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(render(&app, 110, 30).contains("View: Personal"));
    app.switch_ledger("work").unwrap();
    let work = render(&app, 110, 30);
    assert!(app.is_calendar() && work.contains("WORK-1") && work.contains("All incomplete"), "{work}");
    super::support::tui_command(&mut app, "store all");
    assert!(app.is_all_stores() && app.is_calendar());
    let all = render(&app, 110, 30);
    assert!(all.contains("personal:CAL-1") && all.contains("work:WORK-1"), "{all}");
    assert!(all.find("personal:CAL-1").unwrap() < all.find("work:WORK-1").unwrap(), "{all}");
    app.handle_key(Key::Char('v')).unwrap();
    assert!(app.status_message().is_some_and(|message| message.contains("Not available")));
}

#[test]
fn calendar_styles_overdue_today_and_done_and_periodic_reload_updates_rows() {
    let (_temp, db, _) = fixture();
    let today = rs_tickets::clock::today().unwrap();
    let yesterday = today.checked_sub(1.day()).unwrap();
    let mut store = Store::open(&db).unwrap();
    let overdue = store.create_issue(task("overdue", Some(yesterday), Some(yesterday)), "test").unwrap();
    let done = store.create_issue(task("done", Some(today), Some(today)), "test").unwrap();
    store.transition_issue(&done.key, "Done", Some(done.version), "test").unwrap();
    store.save_view("CAL", "Everything", &view_definition(true), false, "test").unwrap();
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    let buffer = draw(&app, 110, 30);
    let (overdue_x, overdue_y) = find(&buffer, &overdue.key).unwrap();
    assert_eq!(buffer[(overdue_x, overdue_y)].fg, Color::Red);
    let (done_x, done_y) = find(&buffer, &done.key).unwrap();
    assert!(buffer[(done_x, done_y)].modifier.contains(Modifier::DIM));
    // The single-day issue is in the first lane, just below its date.
    let today_y = done_y - 1;
    let day = today.day().to_string();
    let label = (done_x..done_x + u16::try_from(day.len()).unwrap())
        .map(|x| buffer[(x, today_y)].symbol())
        .collect::<String>();
    assert_eq!(label, day);
    assert!(buffer[(done_x, today_y)].modifier.contains(Modifier::BOLD | Modifier::REVERSED));

    let mut outside = Store::open(&db).unwrap();
    let added = create(&mut outside, "added outside", Some(today), Some(today));
    drop(outside);
    assert!(app.refresh_if_due(Instant::now() + Duration::from_secs(3)).unwrap());
    assert!(render(&app, 110, 30).contains(&added));
}

#[test]
fn calendar_view_picker_prefixes_projects_when_there_are_several() {
    let (_temp, db, _) = fixture();
    let mut store = Store::open(&db).unwrap();
    store.create_project("OTHER", "Other", "test").unwrap();
    store.save_view("CAL", "Mine", &view_definition(false), false, "test").unwrap();
    store.save_view("OTHER", "Theirs", &view_definition(false), false, "test").unwrap();
    drop(store);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    let picker = render(&app, 110, 30);
    assert!(picker.contains("CAL: Mine") && picker.contains("OTHER: Theirs"), "{picker}");
}
