use chrono::Days;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::store::sprints::CreateSprintInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};

fn fixture() -> (TempDir, App) {
    fixture_with_lang(Lang::Ja)
}

fn fixture_with_lang(lang: Lang) -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "幅検査", "test").unwrap();
    store.add_status("MYTASK", "今日やる", "new", true, None, "test").unwrap();
    store.allow_transition("MYTASK", Some("To Do"), "今日やる", None, "test").unwrap();
    store.allow_transition("MYTASK", Some("To Do"), "In Progress", None, "test").unwrap();
    let today = rs_tickets::clock::today().unwrap();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: "ローカルチケット管理への移行".into(),
                parent: None,
                priority: Some("Highest".into()),
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: "日本語の詳細説明です．".into(),
            },
            "test",
        )
        .unwrap();
    let japanese = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "JIRA から全件を取り込んで照合する".into(),
                parent: Some(epic.key.clone()),
                priority: Some("High".into()),
                start: Some(today.checked_sub_days(Days::new(3)).unwrap().to_string()),
                due: Some(today.checked_add_days(Days::new(2)).unwrap().to_string()),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    store.transition_issue(&japanese.key, "今日やる", Some(japanese.version), "test").unwrap();
    let english = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "TUI の一覧と詳細を実装する".into(),
                parent: Some(epic.key),
                priority: Some("Medium".into()),
                start: Some(today.checked_sub_days(Days::new(1)).unwrap().to_string()),
                due: Some(today.checked_add_days(Days::new(4)).unwrap().to_string()),
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    store
        .transition_issue(&english.key, "In Progress", Some(english.version), "test")
        .unwrap();
    for index in 0..7 {
        store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Task".into(),
                    summary: if index == 6 {
                        "日付を持たない十番目の課題".into()
                    } else {
                        format!("追加課題{index}")
                    },
                    parent: None,
                    priority: Some("Low".into()),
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
                name: Some("Week-49・日本語".into()),
                start: Some(today.checked_sub_days(Days::new(3)).unwrap().to_string()),
                end: Some(today.checked_add_days(Days::new(3)).unwrap().to_string()),
                goal: Some("日本語を含む長いスプリントゴール".into()),
            },
            "test",
        )
        .unwrap();
    store.add_to_sprint(sprint.sprint.id, &[japanese.key, english.key], "test").unwrap();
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
    app.handle_key(Key::Char('Z')).unwrap();
    (temp, app)
}

fn draw(app: &App, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    terminal.backend().buffer().clone()
}

fn find_ascii(buffer: &Buffer, width: u16, y: u16, needle: &str) -> Option<u16> {
    (0..width).find(|&x| {
        needle.as_bytes().iter().enumerate().all(|(offset, expected)| {
            let column = x + u16::try_from(offset).unwrap();
            column < width && buffer[(column, y)].symbol().as_bytes() == [*expected]
        })
    })
}

fn find_symbol(buffer: &Buffer, width: u16, y: u16, symbol: &str) -> Option<u16> {
    (0..width).find(|&x| buffer[(x, y)].symbol() == symbol)
}

fn find_text(buffer: &Buffer, width: u16, y: u16, needle: &str) -> Option<u16> {
    (0..width).find(|&x| {
        let mut column = x;
        for character in needle.chars() {
            if column >= width || buffer[(column, y)].symbol() != character.to_string() {
                return false;
            }
            column += u16::try_from(unicode_width::UnicodeWidthChar::width(character).unwrap_or(0)).unwrap();
        }
        true
    })
}

fn line_text(buffer: &Buffer, width: u16, y: u16) -> String {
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
}

fn screen_text(buffer: &Buffer, width: u16, height: u16) -> String {
    (0..height).map(|y| line_text(buffer, width, y)).collect::<Vec<_>>().join("\n")
}

fn assert_header_tabs(buffer: &Buffer, width: u16, lang: Lang, active: usize) {
    let tabs = match lang {
        Lang::En => ["1 Issues", "2 Sprint", "3 WBS", "4 Settings"],
        Lang::Ja => ["1 課題", "2 スプリント", "3 WBS", "4 設定"],
    };
    for (index, tab) in tabs.into_iter().enumerate() {
        let column = find_text(buffer, width, 0, tab).unwrap_or_else(|| panic!("missing tab {tab:?}: {}", line_text(buffer, width, 0)));
        if index == active {
            // Reversed instead of a fixed black text colour: themes map Black
            // close to the highlight colour and the label vanished in Ghostty.
            assert_eq!(buffer[(column, 0)].fg, Color::Cyan, "active tab {tab:?}");
            assert_eq!(buffer[(column, 0)].bg, Color::Reset, "active tab {tab:?}");
            assert!(
                buffer[(column, 0)].modifier.contains(Modifier::REVERSED | Modifier::BOLD),
                "active tab {tab:?}"
            );
        } else {
            assert!(!buffer[(column, 0)].modifier.contains(Modifier::REVERSED), "inactive tab {tab:?}");
            assert_eq!(buffer[(column, 0)].fg, Color::Cyan, "inactive tab number {tab:?}");
        }
    }
}

fn row_with(buffer: &Buffer, width: u16, height: u16, needle: &str) -> u16 {
    (0..height).find(|&y| find_ascii(buffer, width, y, needle).is_some()).unwrap_or_else(|| {
        let screen = (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        panic!("row containing {needle:?} was not drawn:\n{screen}")
    })
}

fn assert_modal_border(app: &App, width: u16, height: u16) {
    let buffer = draw(app, width, height);
    let mut corners = Vec::new();
    for y in 0..height {
        for x in 1..width {
            if buffer[(x, y)].symbol() == "┌" {
                corners.push((x, y));
            }
        }
    }
    let (left, top) = *corners.iter().max_by_key(|(x, _)| *x).expect("modal top-left border");
    let right = left + 63_u16.min(width - 1 - left);
    assert_eq!(buffer[(right, top)].symbol(), "┐");
    let bottom = ((top + 1)..height)
        .find(|&y| buffer[(left, y)].symbol() == "└")
        .expect("modal bottom-left border");
    assert_eq!(buffer[(right, bottom)].symbol(), "┘");
    for y in top + 1..bottom {
        assert_eq!(buffer[(right, y)].symbol(), "│", "right modal border moved at row {y}");
    }
}

#[test]
fn display_width_helpers_pad_and_truncate_full_width_text() {
    assert_eq!(rs_tickets::text::pad_to_width("今日", 6), "今日  ");
    assert_eq!(rs_tickets::text::truncate_to_width("今日やる", 5), "今日…");
    assert_eq!(
        unicode_width::UnicodeWidthStr::width(rs_tickets::text::pad_to_width("今日やる", 8).as_str()),
        8
    );
}

#[test]
fn display_table_aligns_columns_with_japanese_and_english_cells() {
    let rows = vec![
        vec!["キー".to_owned(), "ステータス".to_owned(), "件名".to_owned()],
        vec!["MYTASK-1".to_owned(), "今日やる".to_owned(), "日本語".to_owned()],
        vec!["MYTASK-10".to_owned(), "In Progress".to_owned(), "English".to_owned()],
    ];
    let lines = rs_tickets::text::format_table(&rows);
    let separators = lines
        .iter()
        .map(|line| {
            line.match_indices('|')
                .map(|(byte, _)| unicode_width::UnicodeWidthStr::width(&line[..byte]))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    assert!(separators.windows(2).all(|pair| pair[0] == pair[1]), "{lines:#?}");
}

#[test]
fn header_tabs_mark_current_screen_and_detail_origin_in_both_languages() {
    for lang in [Lang::En, Lang::Ja] {
        for (keys, active) in [
            (vec![], 0),
            (vec![Key::Char('2')], 1),
            (vec![Key::Char('3')], 2),
            (vec![Key::Char('4')], 3),
            (vec![Key::Enter], 0),
            (vec![Key::Char('2'), Key::Enter], 1),
            (vec![Key::Char('3'), Key::Enter], 2),
        ] {
            let (_temp, mut app) = fixture_with_lang(lang);
            for key in keys {
                app.handle_key(key).unwrap();
            }
            assert_header_tabs(&draw(&app, 110, 28), 110, lang, active);
        }
    }
}

#[test]
fn header_keeps_all_tabs_at_eighty_columns() {
    for lang in [Lang::En, Lang::Ja] {
        let (_temp, app) = fixture_with_lang(lang);
        assert_header_tabs(&draw(&app, 80, 24), 80, lang, 0);
    }
}

#[test]
fn footer_styles_keys_and_descriptions_separately() {
    let (_temp, app) = fixture_with_lang(Lang::En);
    let width = 110;
    let height = 28;
    let buffer = draw(&app, width, height);
    let footer = height - 1;
    let key = find_text(&buffer, width, footer, "↑↓/jk").expect("movement key");
    // Reversed so the key text takes the terminal background colour; a fixed
    // Black on DarkGray was invisible in themes where the two are close.
    assert_eq!(buffer[(key, footer)].fg, Color::Gray);
    assert_eq!(buffer[(key, footer)].bg, Color::Reset);
    assert!(buffer[(key, footer)].modifier.contains(Modifier::REVERSED | Modifier::BOLD));
    let description = find_text(&buffer, width, footer, "move").expect("movement description");
    assert_eq!(buffer[(description, footer)].fg, Color::Gray);
    assert!(!buffer[(description, footer)].modifier.contains(Modifier::REVERSED));
}

#[test]
fn narrow_footer_omits_whole_pairs_and_keeps_help() {
    let (_temp, app) = fixture_with_lang(Lang::En);
    let width = 24;
    let height = 14;
    let buffer = draw(&app, width, height);
    assert_eq!(line_text(&buffer, width, height - 1).trim_end(), " ↑↓/jk  move   ?  help");
}

#[test]
fn help_modal_mentions_screen_switching_in_both_languages() {
    for (lang, expected_switching, expected_settings) in [
        (Lang::En, "1/2/3 switch screen (Issues, Sprint, WBS)  Tab next screen", "4 Settings"),
        (Lang::Ja, "1/2/3 画面切替（課題・スプリント・WBS）  Tab 次の画面", "4 設定"),
    ] {
        let (_temp, mut app) = fixture_with_lang(lang);
        app.handle_key(Key::Char('?')).unwrap();
        let width = 110;
        let height = 28;
        let buffer = draw(&app, width, height);
        let screen = screen_text(&buffer, width, height);
        assert!(screen.contains(expected_switching), "missing {expected_switching:?}:\n{screen}");
        assert!(screen.contains(expected_settings), "missing {expected_settings:?}:\n{screen}");
    }
}

#[test]
fn list_detail_sprint_and_wbs_keep_columns_and_borders_at_110_and_80_cells() {
    for (width, height) in [(110, 28), (80, 24)] {
        let (_temp, mut app) = fixture();
        let list = draw(&app, width, height);
        let ja_row = row_with(&list, width, height, "MYTASK-2");
        let en_row = row_with(&list, width, height, "MYTASK-3");
        assert_eq!(find_symbol(&list, width, ja_row, "今"), find_ascii(&list, width, en_row, "In Progress"));
        assert_eq!(find_ascii(&list, width, ja_row, "High"), find_ascii(&list, width, en_row, "Medium"));
        assert_eq!(find_ascii(&list, width, ja_row, "2026-"), find_ascii(&list, width, en_row, "2026-"));

        app.handle_key(Key::Enter).unwrap();
        let detail = draw(&app, width, height);
        for y in 2..height - 2 {
            assert!(matches!(detail[(width - 1, y)].symbol(), "┐" | "│" | "┘"));
        }
        app.handle_key(Key::Esc).unwrap();

        app.handle_key(Key::Char('2')).unwrap();
        app.handle_key(Key::Char('o')).unwrap();
        app.handle_key(Key::Char('o')).unwrap();
        app.handle_key(Key::Char('o')).unwrap();
        let sprint = draw(&app, width, height);
        let ja_row = row_with(&sprint, width, height, "MYTASK-2");
        let en_row = row_with(&sprint, width, height, "MYTASK-3");
        assert_eq!(
            find_symbol(&sprint, width, ja_row, "今"),
            find_ascii(&sprint, width, en_row, "In Progress")
        );
        assert_eq!(find_ascii(&sprint, width, ja_row, "2026-"), find_ascii(&sprint, width, en_row, "2026-"));
        assert_eq!(find_ascii(&sprint, width, ja_row, "JIRA"), find_ascii(&sprint, width, en_row, "TUI"));
        for y in 2..7 {
            assert!(matches!(sprint[(width - 1, y)].symbol(), "┐" | "│" | "┘"));
        }

        app.handle_key(Key::Char('3')).unwrap();
        let wbs = draw(&app, width, height);
        let short = row_with(&wbs, width, height, "MYTASK-2");
        let long = row_with(&wbs, width, height, "MYTASK-10");
        assert_eq!(find_ascii(&wbs, width, short, "MYTASK"), find_ascii(&wbs, width, long, "MYTASK"));
        assert_eq!(find_symbol(&wbs, width, short, "J"), find_symbol(&wbs, width, long, "日"));
        let month_header = (48..width).map(|x| wbs[(x, 2)].symbol()).collect::<String>();
        let starts = month_header.match_indices("20").map(|(start, _)| start).collect::<Vec<_>>();
        for (index, start) in starts.iter().copied().enumerate() {
            let end = starts.get(index + 1).copied().unwrap_or(month_header.len());
            let label = month_header[start..end].trim();
            let (year, month) = label
                .split_once('/')
                .unwrap_or_else(|| panic!("partial month label {label:?}: {month_header:?}"));
            assert_eq!(year.len(), 4, "partial month label: {month_header:?}");
            assert!((1..=2).contains(&month.len()), "partial month label: {month_header:?}");
        }
        let today_column = (48..width).find(|&x| wbs[(x, short)].symbol() == "│").expect("today line");
        for y in 5..(5 + 10).min(height - 3) {
            assert_eq!(wbs[(today_column, y)].symbol(), "│", "today line moved at row {y}");
        }
    }
}

#[test]
fn every_modal_keeps_its_right_border_at_110_and_80_cells() {
    let paths: &[&[Key]] = &[
        &[Key::Char('?')],
        &[Key::Char('s')],
        &[Key::Char('d')],
        &[Key::Char('/')],
        &[Key::Char('n')],
        &[Key::Char('2'), Key::Char('N')],
        &[Key::Char('2'), Key::Char('m')],
        &[Key::Char('2'), Key::Char('C')],
    ];
    for (width, height) in [(110, 28), (80, 24)] {
        for keys in paths {
            let (_temp, mut app) = fixture();
            for key in *keys {
                app.handle_key(*key).unwrap();
            }
            assert_modal_border(&app, width, height);
        }
    }
}
