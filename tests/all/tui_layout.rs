use jiff::ToSpan as _;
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
    store.create_project("TASK", "幅検査", "test").unwrap();
    store.add_status("TASK", "今日やる", "new", true, None, "test").unwrap();
    store.allow_transition("TASK", Some("To Do"), "今日やる", None, "test").unwrap();
    store.allow_transition("TASK", Some("To Do"), "In Progress", None, "test").unwrap();
    let today = rs_tickets::clock::today().unwrap();
    let epic = store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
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
                project: "TASK".into(),
                issue_type: "Task".into(),
                summary: "JIRA から全件を取り込んで照合する".into(),
                parent: Some(epic.key.clone()),
                priority: Some("High".into()),
                start: Some(today.checked_sub(3.days()).unwrap().to_string()),
                due: Some(today.checked_add(2.days()).unwrap().to_string()),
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
                project: "TASK".into(),
                issue_type: "Task".into(),
                summary: "TUI の一覧と詳細を実装する".into(),
                parent: Some(epic.key),
                priority: Some("Medium".into()),
                start: Some(today.checked_sub(1.day()).unwrap().to_string()),
                due: Some(today.checked_add(4.days()).unwrap().to_string()),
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
                    project: "TASK".into(),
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
                project: "TASK".into(),
                name: Some("Week-49・日本語".into()),
                start: Some(today.checked_sub(3.days()).unwrap().to_string()),
                end: Some(today.checked_add(3.days()).unwrap().to_string()),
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
        Some("project = TASK ORDER BY key ASC".into()),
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

fn footer_text(buffer: &Buffer, width: u16, height: u16) -> String {
    [height - 4, height - 3, height - 2, height - 1]
        .into_iter()
        .map(|y| line_text(buffer, width, y))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_styled_heading(buffer: &Buffer, width: u16, height: u16, heading: &str) {
    let (column, row) = [height - 4, height - 3, height - 2, height - 1]
        .into_iter()
        .flat_map(|row| (0..width).map(move |column| (column, row)))
        .find(|&(column, row)| {
            let style = &buffer[(column, row)];
            if style.fg != Color::DarkGray || !style.modifier.contains(Modifier::BOLD) {
                return false;
            }
            let mut current = column;
            heading.chars().all(|character| {
                let matches = current < width && buffer[(current, row)].symbol() == character.to_string();
                current += u16::try_from(unicode_width::UnicodeWidthChar::width(character).unwrap_or(0)).unwrap();
                matches
            })
        })
        .unwrap_or_else(|| panic!("missing footer heading {heading:?}:\n{}", footer_text(buffer, width, height)));
    let style = &buffer[(column, row)];
    assert_eq!(style.fg, Color::DarkGray, "footer heading {heading:?}");
    assert!(style.modifier.contains(Modifier::BOLD), "footer heading {heading:?}");
}

fn assert_header_tabs(buffer: &Buffer, width: u16, lang: Lang, active: usize) {
    let tabs = match lang {
        Lang::En => ["1 Issues", "2 Sprint", "3 Planning", "4 WBS", "5 Calendar", "6 Settings"],
        Lang::Ja => ["1 課題", "2 スプリント", "3 計画", "4 WBS", "5 カレンダー", "6 設定"],
    };
    for (index, tab) in tabs.into_iter().enumerate() {
        let column = find_text(buffer, width, 0, tab).unwrap_or_else(|| panic!("missing tab {tab:?}: {}", line_text(buffer, width, 0)));
        if index == active {
            assert_eq!(buffer[(column, 0)].fg, Color::Cyan, "active tab {tab:?}");
            assert_eq!(buffer[(column, 0)].bg, Color::Reset, "active tab {tab:?}");
            assert!(buffer[(column, 0)].modifier.contains(Modifier::BOLD), "active tab {tab:?}");
            assert!(!buffer[(column, 0)].modifier.contains(Modifier::REVERSED), "active tab {tab:?}");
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
    // The modal is centred, so its corner is the lowest one off the left edge (panels such as
    // the burndown start higher up or at column 0).
    let (left, top) = *corners.iter().max_by_key(|(x, y)| (*y, *x)).expect("modal top-left border");
    // Most windows are 64 columns; the sprint choice widens to fit its longest option.
    let right = ((left + 1)..width)
        .find(|&x| buffer[(x, top)].symbol() == "┐")
        .expect("modal top-right border");
    assert!(right >= left + 63_u16.min(width - 1 - left), "modal narrower than 64 columns");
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
        vec!["TASK-1".to_owned(), "今日やる".to_owned(), "日本語".to_owned()],
        vec!["TASK-10".to_owned(), "In Progress".to_owned(), "English".to_owned()],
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
fn header_tabs_mark_current_screen_and_the_list_for_details_in_both_languages() {
    for lang in [Lang::En, Lang::Ja] {
        for (keys, active) in [
            (vec![], 0),
            (vec![Key::Char('2')], 1),
            (vec![Key::Char('3')], 2),
            (vec![Key::Char('4')], 3),
            (vec![Key::Char('5')], 4),
            (vec![Key::Char('6')], 5),
            // The details mark the list, wherever they were opened from.
            (vec![Key::Enter], 0),
            (vec![Key::Char('2'), Key::Enter], 0),
            (vec![Key::Char('3'), Key::Enter], 0),
            (vec![Key::Char('4'), Key::Enter], 0),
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
    let (_temp, mut app) = fixture_with_lang(Lang::En);
    super::support::show_full_footer(&mut app);
    let width = 110;
    let height = 28;
    let buffer = draw(&app, width, height);
    let footer = height - 4;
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
    let (_temp, mut app) = fixture_with_lang(Lang::En);
    super::support::show_full_footer(&mut app);
    let width = 24;
    let height = 14;
    let buffer = draw(&app, width, height);
    assert!(line_text(&buffer, width, height - 2).starts_with(" ↑↓/jk  move"));
    // The shared line keeps `?` even when only some keys fit.
    let shared = line_text(&buffer, width, height - 1);
    assert!(shared.contains(" ? "), "{shared:?}");
}

#[test]
fn wide_list_footer_keeps_view_key_and_moves_save_to_commands() {
    for (lang, views, command) in [(Lang::En, "views", "command"), (Lang::Ja, "ビュー", "コマンド")] {
        let (_temp, mut app) = fixture_with_lang(lang);
        super::support::show_full_footer(&mut app);
        let width = 240;
        let height = 28;
        let footer = footer_text(&draw(&app, width, height), width, height);
        assert!(footer.contains(&format!("v  {views}")), "{footer}");
        assert!(!footer.contains(" V "), "{footer}");
        assert!(footer.contains(&format!(":  {command}")), "{footer}");
    }
}

#[test]
fn wide_sprint_footer_contains_only_viewing_keys() {
    let (_temp, mut app) = fixture();
    super::support::show_full_footer(&mut app);
    app.handle_key(Key::Char('2')).unwrap();
    let width = 160;
    let height = 28;
    let buffer = draw(&app, width, height);
    let movement = line_text(&buffer, width, height - 4);
    let issue = line_text(&buffer, width, height - 3);
    let view = line_text(&buffer, width, height - 2);
    let shared = line_text(&buffer, width, height - 1);

    for heading in ["移動", "課題", "表示", "共通"] {
        assert_styled_heading(&buffer, width, height, heading);
    }
    for (row, expected) in [
        (&movement, &["↑↓", "行", "[]", "スプリント"][..]),
        (&issue, &["Enter", "詳細", "O", "ノート", "s", "ステータス"]),
        (&view, &["/", "検索", "o", "並べ替え", "x", "完了済み"]),
        (&shared, &["共通", "Tab", "r", "再読込", "?", "ヘルプ", ":", "コマンド", "q", "終了"]),
    ] {
        for text in expected {
            assert!(row.contains(text), "missing {text:?}: {row:?}");
        }
        assert!(!row.contains('│'), "{row:?}");
    }
}

#[test]
fn eighty_column_footer_keeps_each_group_lead_help_and_omission_marks() {
    let (_temp, mut app) = fixture();
    super::support::show_full_footer(&mut app);
    let width = 80;
    let height = 24;
    let buffer = draw(&app, width, height);
    let footer = footer_text(&buffer, width, height);

    for expected in [
        "移動",
        "↑↓",
        "移動",
        "課題",
        "Enter",
        "詳細",
        "表示",
        "/  検索",
        "r",
        "再読込",
        "?",
        "ヘルプ",
    ] {
        assert!(footer.contains(expected), "missing {expected:?}:\n{footer}");
    }
    let view = line_text(&buffer, width, height - 2);
    assert!(view.starts_with("表示") && view.trim_end().ends_with('…'), "{view}");
    assert!(!view.contains("v  ビュー"), "{view}");
}

#[test]
fn short_terminal_uses_the_single_line_footer_fallback() {
    let (_temp, mut app) = fixture_with_lang(Lang::En);
    super::support::show_full_footer(&mut app);
    let width = 80;
    let height = 18;
    let buffer = draw(&app, width, height);
    let status_row = line_text(&buffer, width, height - 3);
    let footer_row = line_text(&buffer, width, height - 2);
    let shared_row = line_text(&buffer, width, height - 1);

    assert!(
        status_row.contains("Guide: Full"),
        "status row should stay above the footer: {status_row:?}"
    );
    assert!(footer_row.contains("↑↓/jk"), "{footer_row:?}");
    assert!(shared_row.contains("help"), "{shared_row:?}");
    assert!(
        !footer_row.contains("Move"),
        "compact footer must not show group headings: {footer_row:?}"
    );
}

#[test]
fn full_footer_has_one_aligned_row_per_group_at_each_width() {
    let cases: &[(&[Key], &[&str], &[&str])] = &[
        (&[], &["Move", "Issue", "View", "General"], &["移動", "課題", "表示", "共通"]),
        (&[Key::Enter], &["Move", "Issue", "General"], &["移動", "課題", "共通"]),
        (
            &[Key::Char('2')],
            &["Move", "Issue", "View", "General"],
            &["移動", "課題", "表示", "共通"],
        ),
        (
            &[Key::Char('3')],
            &["Move", "Issue", "Plan", "General"],
            &["移動", "課題", "計画", "共通"],
        ),
        (
            &[Key::Char('4')],
            &["Move", "Issue", "View", "General"],
            &["移動", "課題", "表示", "共通"],
        ),
        (
            &[Key::Char('4'), Key::Char('v')],
            &["Move", "Issue", "View", "General"],
            &["移動", "課題", "表示", "共通"],
        ),
        (
            &[Key::Char('5')],
            &["Move", "Issue", "View", "General"],
            &["移動", "課題", "表示", "共通"],
        ),
        (&[Key::Char('6')], &["Move", "Settings", "General"], &["移動", "設定", "共通"]),
    ];

    for lang in [Lang::En, Lang::Ja] {
        for (keys, english, japanese) in cases {
            let (_temp, mut app) = fixture_with_lang(lang);
            for key in *keys {
                app.handle_key(*key).unwrap();
            }
            super::support::show_full_footer(&mut app);
            let height = 28;
            let headings = if lang == Lang::En { english } else { japanese };
            let start = height - u16::try_from(headings.len()).unwrap();
            for width in [240, 160, 110, 80, 40, 140] {
                let buffer = draw(&app, width, height);
                let mut key_column = None;
                for (y, heading) in (start..height).zip(*headings) {
                    let row = line_text(&buffer, width, y);
                    assert!(row.starts_with(heading), "wrong row for {heading:?} at {width}: {row}");
                    assert!(!row.contains('│'), "{row}");
                    assert_styled_heading(&buffer, width, height, heading);
                    let first_key = (0..width)
                        .find(|&x| buffer[(x, y)].modifier.contains(Modifier::REVERSED))
                        .unwrap_or_else(|| panic!("missing first key in {row}"));
                    assert_eq!(*key_column.get_or_insert(first_key), first_key, "{row}");
                }
                let status = line_text(&buffer, width, start - 1);
                let status_prefix = if lang == Lang::En { "Guide: Full" } else { "案内: すべて" };
                assert!(status.starts_with(status_prefix), "misplaced footer status at {width}: {status}");
                assert!(line_text(&buffer, width, height - 1).contains(" ? "));
                if width == 140 && std::env::var_os("RS_TICKETS_PRINT_FOOTERS").is_some() {
                    println!("{lang:?} {keys:?}");
                    for y in start - 1..height {
                        println!("{}", line_text(&buffer, width, y).trim_end());
                    }
                }
            }
        }
    }
}

#[test]
fn full_footer_omission_is_independent_for_each_row() {
    let (_temp, mut app) = fixture_with_lang(Lang::Ja);
    super::support::show_full_footer(&mut app);
    let (height, wide, narrow) = (28, 240, 80);
    let before = draw(&app, wide, height);
    let after = draw(&app, narrow, height);
    for y in [height - 4, height - 3] {
        assert_eq!(line_text(&before, wide, y).trim_end(), line_text(&after, narrow, y).trim_end());
    }
    let shared_wide = line_text(&before, wide, height - 1);
    let shared_narrow = line_text(&after, narrow, height - 1);
    assert_eq!(
        shared_wide.trim_end().strip_suffix("  :points suggest").unwrap(),
        shared_narrow.trim_end()
    );
    let view = line_text(&after, narrow, height - 2);
    assert!(
        view.starts_with("表示") && view.contains("/  検索") && view.trim_end().ends_with('…'),
        "{view}"
    );
    assert!(!view.contains("ビュー"), "{view}");
}

#[test]
fn header_brand_gap_matches_tab_gap_without_hiding_eighty_column_content() {
    for (lang, first, second, hint, count) in [
        (Lang::En, "1 Issues", "2 Sprint", "Tab switch", "issues"),
        (Lang::Ja, "1 課題", "2 スプリント", "Tab 切替", "件"),
    ] {
        let (_temp, app) = fixture_with_lang(lang);
        for width in [140, 80] {
            let buffer = draw(&app, width, 28);
            let header = line_text(&buffer, width, 0);
            let first_at = header.find(first).unwrap();
            let second_at = header.find(second).unwrap();
            let gap = second_at - (first_at + first.len());
            if let Some(brand) = header.find("rs-tickets") {
                assert_eq!(first_at - (brand + "rs-tickets".len()), gap, "{header}");
            } else {
                assert_eq!((lang, width), (Lang::En, 80), "{header}");
                assert_eq!(first_at, 0, "{header}");
            }
            assert!(header.trim_end().ends_with(count), "{header}");
            if width == 140 {
                assert_eq!(gap, 3, "{header}");
                assert!(header.contains(hint), "{header}");
            }
            assert_header_tabs(&buffer, width, lang, 0);
        }
    }
}

#[test]
fn full_footer_and_help_show_every_group_and_pair_for_each_screen_and_language() {
    type Groups<'a> = &'a [(&'a str, &'a [(&'a str, &'a str)])];
    let screens: &[(&[Key], Groups<'_>, Groups<'_>)] = &[
        (
            &[],
            &[
                ("Move", &[("↑↓/jk", "move"), ("Space", "fold"), ("→/l", "open"), ("←/h", "fold")]),
                ("Issue", &[("Enter", "details"), ("O", "notes"), ("s", "status")]),
                (
                    "View",
                    &[
                        ("/", "search"),
                        ("f", "filter"),
                        ("o", "sort"),
                        ("x", "completed"),
                        ("z/Z", "fold/open all"),
                        ("b", "Backlog"),
                        ("v", "views"),
                    ],
                ),
            ],
            &[
                ("移動", &[("↑↓/jk", "移動"), ("Space", "折畳"), ("→/l", "開く"), ("←/h", "畳む")]),
                ("課題", &[("Enter", "詳細"), ("O", "ノート"), ("s", "ステータス")]),
                (
                    "表示",
                    &[
                        ("/", "検索"),
                        ("f", "フィルタ"),
                        ("o", "並び"),
                        ("x", "完了済み"),
                        ("z/Z", "全部畳む/開く"),
                        ("b", "バックログ"),
                        ("v", "ビュー"),
                    ],
                ),
            ],
        ),
        (
            &[Key::Enter],
            &[
                ("Move", &[("↑↓/jk", "scroll"), ("Esc/h", "back")]),
                ("Issue", &[("O", "notes"), ("s", "status")]),
            ],
            &[
                ("移動", &[("↑↓/jk", "スクロール"), ("Esc/h", "戻る")]),
                ("課題", &[("O", "ノート"), ("s", "ステータス")]),
            ],
        ),
        (
            &[Key::Char('2')],
            &[
                ("Move", &[("↑↓/jk", "row"), ("[]", "sprint")]),
                ("Issue", &[("Enter", "details"), ("O", "notes"), ("s", "status")]),
                ("View", &[("/", "search"), ("o", "sort"), ("x", "completed"), ("A", "all ledgers")]),
            ],
            &[
                ("移動", &[("↑↓/jk", "行"), ("[]", "スプリント")]),
                ("課題", &[("Enter", "詳細"), ("O", "ノート"), ("s", "ステータス")]),
                ("表示", &[("/", "検索"), ("o", "並べ替え"), ("x", "完了済み"), ("A", "全台帳")]),
            ],
        ),
        (
            &[Key::Char('3')],
            &[
                ("Move", &[("↑↓/jk", "row"), ("←→/hl", "table"), ("[]", "sprint")]),
                ("Issue", &[("Enter", "details/fold"), ("O", "notes"), ("s", "status")]),
                (
                    "Plan",
                    &[
                        ("Space", "mark/fold"),
                        ("m", "move"),
                        ("p", "group"),
                        ("z/Z", "fold/open all"),
                        ("o", "sort"),
                        ("/", "filter"),
                        ("Esc", "cancel/clear filter"),
                        ("V", "velocity"),
                        ("A", "all ledgers"),
                    ],
                ),
            ],
            &[
                ("移動", &[("↑↓/jk", "行"), ("←→/hl", "表"), ("[]", "スプリント")]),
                ("課題", &[("Enter", "詳細/開閉"), ("O", "ノート"), ("s", "ステータス")]),
                (
                    "計画",
                    &[
                        ("Space", "印/開閉"),
                        ("m", "入れる/戻す"),
                        ("p", "グループ"),
                        ("z/Z", "すべて畳む/開く"),
                        ("o", "並び"),
                        ("/", "絞込"),
                        ("Esc", "絞込の取消/解除"),
                        ("V", "velocity"),
                        ("A", "全台帳"),
                    ],
                ),
            ],
        ),
        (
            &[Key::Char('4')],
            &[
                (
                    "Move",
                    &[("↑↓/jk", "row"), ("←→/hl", "fold/open"), ("Space", "fold"), ("z/Z", "fold/open all")],
                ),
                ("Issue", &[("Enter", "details"), ("s", "status")]),
                (
                    "View",
                    &[("[]", "7 days"), ("+/-", "zoom"), ("a", "all"), ("t/T", "today"), ("v", "source")],
                ),
            ],
            &[
                (
                    "移動",
                    &[("↑↓/jk", "行"), ("←→/hl", "畳む/開く"), ("Space", "折畳"), ("z/Z", "全部畳む/開く")],
                ),
                ("課題", &[("Enter", "詳細"), ("s", "ステータス")]),
                (
                    "表示",
                    &[("[]", "7日移動"), ("+/-", "拡大縮小"), ("a", "全期間"), ("t/T", "今日"), ("v", "対象")],
                ),
            ],
        ),
        (
            &[Key::Char('4'), Key::Char('v')],
            &[
                (
                    "Move",
                    &[("↑↓/jk", "row"), ("←→/hl", "fold/open"), ("Space", "fold"), ("z/Z", "fold/open all")],
                ),
                ("Issue", &[("Enter", "details"), ("s", "status")]),
                (
                    "View",
                    &[
                        ("[]", "7 days"),
                        ("+/-", "zoom"),
                        ("a", "all"),
                        ("t/T", "today"),
                        ("v", "source"),
                        ("x", "completed"),
                    ],
                ),
            ],
            &[
                (
                    "移動",
                    &[("↑↓/jk", "行"), ("←→/hl", "畳む/開く"), ("Space", "折畳"), ("z/Z", "全部畳む/開く")],
                ),
                ("課題", &[("Enter", "詳細"), ("s", "ステータス")]),
                (
                    "表示",
                    &[
                        ("[]", "7日移動"),
                        ("+/-", "拡大縮小"),
                        ("a", "全期間"),
                        ("t/T", "今日"),
                        ("v", "対象"),
                        ("x", "完了済み"),
                    ],
                ),
            ],
        ),
        (
            &[Key::Char('5')],
            &[
                ("Move", &[("←→/hl", "day"), ("↑↓/jk", "week/row"), ("g/G", "first/last")]),
                ("Issue", &[("Enter", "details"), ("s", "status")]),
                (
                    "View",
                    &[
                        ("[]", "prev/next"),
                        ("t/T", "today"),
                        ("m", "month⇄week"),
                        ("v", "saved view"),
                        ("Esc", "clear view"),
                    ],
                ),
            ],
            &[
                ("移動", &[("←→/hl", "日"), ("↑↓/jk", "週/行"), ("g/G", "先頭/末尾")]),
                ("課題", &[("Enter", "詳細"), ("s", "ステータス")]),
                (
                    "表示",
                    &[
                        ("[]", "前/次"),
                        ("t/T", "今日"),
                        ("m", "月⇄週"),
                        ("v", "保存ビュー"),
                        ("Esc", "ビュー解除"),
                    ],
                ),
            ],
        ),
        (
            &[Key::Char('6')],
            &[("Move", &[("↑↓/jk", "move")]), ("Settings", &[("Enter/e", "change")])],
            &[("移動", &[("↑↓/jk", "移動")]), ("設定", &[("Enter/e", "変更")])],
        ),
    ];

    for lang in [Lang::En, Lang::Ja] {
        for (keys, english, japanese) in screens {
            let (_temp, mut app) = fixture_with_lang(lang);
            for key in *keys {
                app.handle_key(*key).unwrap();
            }
            super::support::show_full_footer(&mut app);
            let mut groups = if lang == Lang::En { english.to_vec() } else { japanese.to_vec() };
            let back = *keys == [Key::Enter];
            let shared_labels = if lang == Lang::En {
                (
                    "General",
                    [
                        ("Tab", "next screen"),
                        ("r", "refresh"),
                        ("?", "help"),
                        (":", "command"),
                        ("q", if back { "back" } else { "quit" }),
                    ],
                )
            } else {
                (
                    "共通",
                    [
                        ("Tab", "次の画面"),
                        ("r", "再読込"),
                        ("?", "ヘルプ"),
                        (":", "コマンド"),
                        ("q", if back { "戻る" } else { "終了" }),
                    ],
                )
            };
            groups.push((shared_labels.0, &shared_labels.1));
            let footer = draw(&app, 240, 32);
            let start = 32 - u16::try_from(groups.len()).unwrap();
            for (y, (heading, pairs)) in (start..32).zip(&groups) {
                let row = line_text(&footer, 240, y);
                let mut expected = pairs
                    .iter()
                    .map(|(key, description)| format!(" {key}  {description}"))
                    .collect::<Vec<_>>()
                    .join("  ");
                if y == 31 && *keys != [Key::Char('5')] && *keys != [Key::Char('6')] {
                    expected.push_str("  :points suggest");
                }
                assert_eq!(row.strip_prefix(heading).unwrap().trim(), expected.trim(), "{row}");
            }

            // The Keys page describes the same screen pairs and the shared screen-switching keys.
            groups.pop();
            app.handle_key(Key::Char('?')).unwrap();
            let screen = screen_text(&draw(&app, 110, 32), 110, 32);
            let common_heading = if lang == Lang::En { "Movement" } else { "移動（全画面）" };
            if let Some(common) = screen.lines().position(|line| line.contains(common_heading)) {
                let preceding = screen.lines().nth(common - 1).unwrap();
                let inside = preceding.split('│').max_by_key(|part| part.len()).unwrap();
                assert!(inside.trim().is_empty(), "missing blank line above {common_heading:?}:\n{screen}");
            }
            let (heading, common_pairs) = if lang == Lang::En {
                (
                    "Movement",
                    if back {
                        [("g/G", "top/end"), ("Ctrl+d/u", "half page down/up")]
                    } else {
                        [("g/G", "first/last row"), ("Ctrl+d/u", "half page down/up")]
                    },
                )
            } else {
                (
                    "移動（全画面）",
                    [("g/G", if back { "先頭/末尾" } else { "先頭/末尾の行" }), ("Ctrl+d/u", "半ページ下/上")],
                )
            };
            if *keys != [Key::Char('6')] {
                groups.push((heading, &common_pairs));
            }
            groups.push((shared_labels.0, &shared_labels.1[1..]));
            for (heading, pairs) in groups {
                assert!(screen.contains(heading), "missing help heading {heading:?}:\n{screen}");
                for (key, description) in pairs {
                    let pair = format!("{key} {description}");
                    assert!(screen.contains(&pair), "missing help pair {pair:?}:\n{screen}");
                }
            }
        }
    }
}

#[test]
fn help_modal_mentions_screen_switching_in_both_languages() {
    for (lang, expected_switching, expected_settings) in [
        (
            Lang::En,
            "Tab/Shift+Tab next/previous screen",
            "1-6 Issues, Sprint, Planning, WBS, Calendar, Settings",
        ),
        (Lang::Ja, "Tab/Shift+Tab 次/前の画面", "1-6 課題・スプリント・計画・WBS・カレンダー・設定"),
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
    // The due dates of the fixture, which may fall in different years.
    let today = rs_tickets::clock::today().unwrap();
    let ja_year = format!("{}-", today.checked_add(2.days()).unwrap().year());
    let en_year = format!("{}-", today.checked_add(4.days()).unwrap().year());
    for (width, height) in [(110, 28), (80, 26)] {
        let (_temp, mut app) = fixture();
        let list = draw(&app, width, height);
        let ja_row = row_with(&list, width, height, "TASK-2");
        let en_row = row_with(&list, width, height, "TASK-3");
        assert_eq!(find_symbol(&list, width, ja_row, "今"), find_ascii(&list, width, en_row, "In Progress"));
        assert_eq!(find_ascii(&list, width, ja_row, "High"), find_ascii(&list, width, en_row, "Medium"));
        assert_eq!(find_ascii(&list, width, ja_row, &ja_year), find_ascii(&list, width, en_row, &en_year));

        app.handle_key(Key::Enter).unwrap();
        let detail = draw(&app, width, height);
        for y in 2..height - 4 {
            assert!(matches!(detail[(width - 1, y)].symbol(), "┐" | "│" | "┘"));
        }
        app.handle_key(Key::Esc).unwrap();

        app.handle_key(Key::Char('2')).unwrap();
        app.handle_key(Key::Char('o')).unwrap();
        app.handle_key(Key::Char('o')).unwrap();
        app.handle_key(Key::Char('o')).unwrap();
        let sprint = draw(&app, width, height);
        let ja_row = row_with(&sprint, width, height, "TASK-2");
        let en_row = row_with(&sprint, width, height, "TASK-3");
        assert_eq!(
            find_symbol(&sprint, width, ja_row, "今"),
            find_ascii(&sprint, width, en_row, "In Progress")
        );
        assert_eq!(find_ascii(&sprint, width, ja_row, &ja_year), find_ascii(&sprint, width, en_row, &en_year));
        assert_eq!(find_ascii(&sprint, width, ja_row, "JIRA"), find_ascii(&sprint, width, en_row, "TUI"));
        for y in 2..7 {
            assert!(matches!(sprint[(width - 1, y)].symbol(), "┐" | "│" | "┘"));
        }

        app.handle_key(Key::Char('4')).unwrap();
        let wbs = draw(&app, width, height);
        let short = row_with(&wbs, width, height, "TASK-2");
        let long = row_with(&wbs, width, height, "TASK-10");
        assert_eq!(find_ascii(&wbs, width, short, "TASK"), find_ascii(&wbs, width, long, "TASK"));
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
        for y in 5..(5 + 10).min(height - 4) {
            assert_eq!(wbs[(today_column, y)].symbol(), "│", "today line moved at row {y}");
        }
    }
}

#[test]
fn every_modal_keeps_its_right_border_at_110_and_80_cells() {
    #[derive(Clone, Copy)]
    enum Action {
        Key(Key),
        Command(&'static str),
    }
    use Action::{Command, Key as Press};
    let paths: &[&[Action]] = &[
        &[Press(Key::Char('?'))],
        &[Command("transition")],
        &[Command("dates")],
        &[Press(Key::Char('/'))],
        &[Command("create")],
        &[Press(Key::Char('2')), Command("sprint new")],
        &[Press(Key::Char('2')), Command("sprint delete")],
        &[Press(Key::Char('2')), Command("sprint move")],
        &[Press(Key::Char('2')), Command("sprint complete")],
        &[
            Press(Key::Down),
            Press(Key::Enter),
            Command("prop"),
            Press(Key::Down),
            Press(Key::Down),
            Press(Key::Down),
            Press(Key::Down),
            Press(Key::Down),
            Press(Key::Enter),
        ],
    ];
    for (width, height) in [(110, 28), (80, 24)] {
        for keys in paths {
            let (_temp, mut app) = fixture();
            for action in *keys {
                match action {
                    Press(key) => app.handle_key(*key).unwrap(),
                    Command(command) => super::support::tui_command(&mut app, command),
                }
            }
            assert_modal_border(&app, width, height);
        }
    }
}

#[test]
fn footer_aligns_first_keys_and_packs_later_keys_within_each_row() {
    let (_temp, mut app) = fixture_with_lang(Lang::En);
    super::support::show_full_footer(&mut app);
    let (width, height) = (160, 28);
    let buffer = draw(&app, width, height);
    let (movement, issue, view, shared) = (height - 4, height - 3, height - 2, height - 1);
    let first_key = find_symbol(&buffer, width, movement, "↑").unwrap() - 1;
    for (row, heading, cap) in [(issue, "Issue", " Enter "), (view, "View", " / "), (shared, "General", " Tab ")] {
        let heading_end = find_ascii(&buffer, width, row, heading).unwrap() + u16::try_from(heading.len()).unwrap();
        assert_eq!(buffer[(heading_end, row)].symbol(), " ");
        assert_eq!(find_ascii(&buffer, width, row, cap), Some(first_key));
        assert!(first_key > heading_end);
    }
    assert!(
        line_text(&buffer, width, movement).contains("move   Space"),
        "{}",
        footer_text(&buffer, width, height)
    );
    assert!(
        line_text(&buffer, width, issue).contains("details   O"),
        "{}",
        footer_text(&buffer, width, height)
    );
    assert_ne!(find_ascii(&buffer, width, movement, " Space "), find_ascii(&buffer, width, issue, " O "));
}

#[test]
fn list_filter_and_sort_summary_appears_disappears_and_fits_eighty_columns() {
    let (_temp, mut app) = fixture_with_lang(Lang::En);
    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('o')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();

    let width = 80;
    let height = 24;
    let active = draw(&app, width, height);
    let summary = line_text(&active, width, 2);
    assert!(summary.contains("Filter: Type Epic"), "{summary:?}");
    assert!(summary.contains("Sort: Priority ↓"), "{summary:?}");
    assert!(unicode_width::UnicodeWidthStr::width(summary.as_str()) <= usize::from(width));

    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Char('c')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(line_text(&draw(&app, width, height), width, 2).contains("Sort: Priority ↓"));

    app.handle_key(Key::Char('o')).unwrap();
    for _ in 0..7 {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    let cleared = draw(&app, width, height);
    assert!(line_text(&cleared, width, 2).contains("Key"));
    assert!(!screen_text(&cleared, width, height).contains("Filter:"));
    assert!(!screen_text(&cleared, width, height).contains("Sort:"));
}

#[test]
fn list_help_and_new_filter_sort_modals_are_localized_and_keep_their_borders() {
    for (lang, filter, sort) in [(Lang::En, "f filter", "o sort"), (Lang::Ja, "f フィルタ", "o 並び")] {
        let (_temp, mut app) = fixture_with_lang(lang);
        app.handle_key(Key::Char('?')).unwrap();
        let help = screen_text(&draw(&app, 110, 32), 110, 32);
        assert!(help.contains(filter), "missing {filter:?}:\n{help}");
        assert!(help.contains(sort), "missing {sort:?}:\n{help}");

        app.handle_key(Key::Esc).unwrap();
        app.handle_key(Key::Char('f')).unwrap();
        assert_modal_border(&app, 80, 24);
        app.handle_key(Key::Esc).unwrap();
        app.handle_key(Key::Char('o')).unwrap();
        assert_modal_border(&app, 80, 24);
    }
}

#[test]
fn filter_modal_shows_complete_enter_and_escape_hints_at_wide_and_narrow_widths() {
    for (lang, enter_hint, escape_hint) in [(Lang::En, "Enter: apply", "Esc: cancel"), (Lang::Ja, "Enter: 適用", "Esc: 中止")] {
        let (_temp, mut app) = fixture_with_lang(lang);
        app.handle_key(Key::Char('f')).unwrap();

        for (width, height) in [(120, 28), (80, 28)] {
            let buffer = draw(&app, width, height);
            let screen = screen_text(&buffer, width, height);
            assert!(screen.contains(enter_hint), "missing {enter_hint:?} at width {width}:\n{screen}");
            assert!(screen.contains(escape_hint), "missing {escape_hint:?} at width {width}:\n{screen}");
            assert_modal_border(&app, width, height);
        }
    }
}
