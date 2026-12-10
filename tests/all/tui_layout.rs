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

fn footer_text(buffer: &Buffer, width: u16, height: u16) -> String {
    [height - 3, height - 2, height - 1]
        .into_iter()
        .map(|y| line_text(buffer, width, y))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_styled_heading(buffer: &Buffer, width: u16, height: u16, heading: &str) {
    let (column, row) = [height - 3, height - 2, height - 1]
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
    let footer = height - 3;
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
fn wide_list_footer_includes_saved_view_actions() {
    for (lang, views, save_view) in [(Lang::En, "views", "save view"), (Lang::Ja, "ビュー", "ビュー保存")] {
        let (_temp, mut app) = fixture_with_lang(lang);
        super::support::show_full_footer(&mut app);
        let width = 240;
        let height = 28;
        let footer = footer_text(&draw(&app, width, height), width, height);
        assert!(footer.contains(&format!("v  {views}")), "{footer}");
        assert!(footer.contains(&format!("V  {save_view}")), "{footer}");
    }
}

#[test]
fn wide_sprint_footer_uses_two_aligned_grouped_rows_with_all_pairs() {
    let (_temp, mut app) = fixture();
    super::support::show_full_footer(&mut app);
    app.handle_key(Key::Char('2')).unwrap();
    let width = 160;
    let height = 28;
    let buffer = draw(&app, width, height);
    let first = line_text(&buffer, width, height - 3);
    let second = line_text(&buffer, width, height - 2);
    let shared = line_text(&buffer, width, height - 1);

    for heading in ["移動", "課題", "スプリント", "共通"] {
        assert_styled_heading(&buffer, width, height, heading);
    }
    for expected in [
        "↑↓",
        "行",
        "[]",
        "スプリント",
        "/",
        "検索",
        "Enter",
        "詳細",
        "m",
        "出し入れ",
        "x",
        "完了済み",
        "o",
        "並べ替え",
    ] {
        assert!(first.contains(expected), "missing {expected:?}: {first:?}");
    }
    for expected in ["N", "作成", "S", "開始", "C", "終了", "D", "削除"] {
        assert!(second.contains(expected), "missing {expected:?}: {second:?}");
    }
    for expected in ["共通", "Tab", "r", "再読込", "?", "ヘルプ", "q", "終了"] {
        assert!(shared.contains(expected), "missing {expected:?}: {shared:?}");
    }
    // The second row has no right cell now that the shared keys have a line of their own.
    assert!(find_symbol(&buffer, width, height - 3, "│").is_some(), "{first}");
    assert_eq!(find_symbol(&buffer, width, height - 2, "│"), None, "{second}");
}

#[test]
fn eighty_column_footer_keeps_each_group_lead_help_and_omission_marks() {
    let (_temp, mut app) = fixture();
    super::support::show_full_footer(&mut app);
    app.handle_key(Key::Char('2')).unwrap();
    let width = 80;
    let height = 24;
    let buffer = draw(&app, width, height);
    let footer = footer_text(&buffer, width, height);

    for expected in [
        "移動",
        "↑↓",
        "行",
        "課題",
        "Enter",
        "詳細",
        "スプリント",
        "N",
        "作成",
        // The shared keys, on a line of their own.
        "r",
        "再読込",
        "?",
        "ヘルプ",
    ] {
        assert!(footer.contains(expected), "missing {expected:?}:\n{footer}");
    }
    let first = footer.lines().next().unwrap();
    assert!(
        first.contains('…'),
        "the row with omitted issue actions needs an omission mark:\n{footer}"
    );
    assert!(!first.contains("並べ替え"), "the width boundary did not omit a trailing pair:\n{footer}");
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

    assert!(status_row.trim().is_empty(), "status row should stay above the footer: {status_row:?}");
    assert!(footer_row.contains("↑↓/jk"), "{footer_row:?}");
    assert!(shared_row.contains("help"), "{shared_row:?}");
    assert!(
        !footer_row.contains("Move"),
        "compact footer must not show group headings: {footer_row:?}"
    );
}

#[test]
fn every_screen_footer_uses_its_localized_group_headings() {
    let cases: &[(&[Key], &[&str], &[&str])] = &[
        (&[], &["Move", "Issue", "View", "General"], &["移動", "課題", "表示", "共通"]),
        (&[Key::Enter], &["Move", "Edit", "Body", "General"], &["移動", "編集", "本文", "共通"]),
        (
            &[Key::Char('2')],
            &["Move", "Issue", "Sprint", "General"],
            &["移動", "課題", "スプリント", "共通"],
        ),
        (
            &[Key::Char('3')],
            &["Move", "Plan", "Sprint", "General"],
            &["移動", "計画", "スプリント", "共通"],
        ),
        (
            &[Key::Char('4')],
            &["Move", "Period", "Edit", "General"],
            &["移動", "期間", "編集", "共通"],
        ),
        (
            &[Key::Char('4'), Key::Char('v')],
            &["Move", "Period", "View", "General"],
            &["移動", "期間", "表示", "共通"],
        ),
        (
            &[Key::Char('5')],
            &["Move", "Period", "View", "General"],
            &["移動", "期間", "表示", "共通"],
        ),
        (&[Key::Char('6')], &["Move", "Settings", "General"], &["移動", "設定", "共通"]),
    ];

    for lang in [Lang::En, Lang::Ja] {
        for (keys, english, japanese) in cases {
            let (_temp, mut app) = fixture_with_lang(lang);
            super::support::show_full_footer(&mut app);
            for key in *keys {
                app.handle_key(*key).unwrap();
            }
            let buffer = draw(&app, 160, 28);
            let headings = if lang == Lang::En { english } else { japanese };
            for heading in *headings {
                assert_styled_heading(&buffer, 160, 28, heading);
            }
        }
    }
}

#[test]
fn help_modal_contains_every_footer_group_and_pair_for_each_screen_and_language() {
    type Groups<'a> = &'a [(&'a str, &'a [(&'a str, &'a str)])];
    let screens: &[(&[Key], Groups<'_>, Groups<'_>)] = &[
        (
            &[],
            &[
                ("Move", &[("↑↓/jk", "move"), ("Space", "fold"), ("→/l", "open"), ("←/h", "fold")]),
                ("Issue", &[("s", "status"), ("d", "dates"), ("n", "new"), ("m", "sprint"), ("O", "notes")]),
                (
                    "View",
                    &[
                        ("/", "search"),
                        ("f", "filter"),
                        ("o", "sort"),
                        ("b", "Backlog"),
                        ("v", "views"),
                        ("V", "save view"),
                    ],
                ),
                ("Movement", &[("g/G", "first/last row"), ("Ctrl+d/u", "half page down/up")]),
                (
                    "General",
                    &[("L", "ledger"), ("u", "undo"), ("r", "refresh"), ("?", "help"), ("q", "quit")],
                ),
            ],
            &[
                ("移動", &[("↑↓/jk", "移動"), ("Space", "折畳"), ("→/l", "開く"), ("←/h", "畳む")]),
                (
                    "課題",
                    &[("s", "状態"), ("d", "日付"), ("n", "作成"), ("m", "スプリント"), ("O", "ノート")],
                ),
                (
                    "表示",
                    &[
                        ("/", "検索"),
                        ("f", "フィルタ"),
                        ("o", "並び"),
                        ("b", "バックログ"),
                        ("v", "ビュー"),
                        ("V", "ビュー保存"),
                    ],
                ),
                ("移動（全画面）", &[("g/G", "先頭/末尾の行"), ("Ctrl+d/u", "半ページ下/上")]),
                (
                    "共通",
                    &[("L", "台帳の切替"), ("u", "取消"), ("r", "再読込"), ("?", "ヘルプ"), ("q", "終了")],
                ),
            ],
        ),
        (
            &[Key::Enter],
            &[
                ("Move", &[("↑↓/jk", "scroll"), ("Esc/h", "back")]),
                ("Edit", &[("s", "status"), ("d", "dates"), ("p", "properties")]),
                ("Body", &[("e", "description"), ("c", "comment"), ("O", "notes")]),
                ("Movement", &[("g/G", "top/end"), ("Ctrl+d/u", "half page down/up")]),
                ("General", &[("?", "help"), ("q", "back")]),
            ],
            &[
                ("移動", &[("↑↓/jk", "スクロール"), ("Esc/h", "戻る")]),
                ("編集", &[("s", "状態"), ("d", "日付"), ("p", "プロパティ")]),
                ("本文", &[("e", "説明"), ("c", "コメント"), ("O", "ノート")]),
                ("移動（全画面）", &[("g/G", "先頭/末尾"), ("Ctrl+d/u", "半ページ下/上")]),
                ("共通", &[("?", "ヘルプ"), ("q", "戻る")]),
            ],
        ),
        (
            &[Key::Char('2')],
            &[
                ("Move", &[("↑↓/jk", "row"), ("[]", "sprint"), ("/", "search")]),
                ("Issue", &[("Enter", "details"), ("m", "move"), ("x", "completed"), ("o", "sort")]),
                (
                    "Sprint",
                    &[
                        ("N", "new"),
                        ("E", "edit"),
                        ("S", "start"),
                        ("C", "complete"),
                        ("D", "delete"),
                        ("3", "planning"),
                    ],
                ),
                ("General", &[("r", "refresh"), ("?", "help"), ("q", "quit")]),
            ],
            &[
                ("移動", &[("↑↓/jk", "行"), ("[]", "スプリント"), ("/", "検索")]),
                ("課題", &[("Enter", "詳細"), ("m", "出し入れ"), ("x", "完了済み"), ("o", "並べ替え")]),
                (
                    "スプリント",
                    &[("N", "作成"), ("E", "編集"), ("S", "開始"), ("C", "終了"), ("D", "削除"), ("3", "計画")],
                ),
                ("共通", &[("r", "再読込"), ("?", "ヘルプ"), ("q", "終了")]),
            ],
        ),
        (
            &[Key::Char('3')],
            &[
                ("Move", &[("↑↓/jk", "row"), ("←→/hl", "table"), ("[]", "sprint")]),
                ("Plan", &[("Space", "mark"), (">/<", "move"), ("p", "points"), ("Esc", "clear filter")]),
                ("Sprint", &[("N", "new"), ("Enter", "details"), ("O", "notes")]),
                ("General", &[("r", "refresh"), ("?", "help"), ("q", "quit")]),
            ],
            &[
                ("移動", &[("↑↓/jk", "行"), ("←→/hl", "表"), ("[]", "スプリント")]),
                ("計画", &[("Space", "印"), (">/<", "移動"), ("p", "ポイント"), ("Esc", "絞込を消す")]),
                ("スプリント", &[("N", "作成"), ("Enter", "詳細"), ("O", "ノート")]),
                ("共通", &[("r", "再読込"), ("?", "ヘルプ"), ("q", "終了")]),
            ],
        ),
        (
            &[Key::Char('4')],
            &[
                (
                    "Move",
                    &[
                        ("↑↓/jk", "row"),
                        ("←→/hl", "fold/open"),
                        ("Space", "fold"),
                        ("z/Z", "fold/open all"),
                        ("Enter", "details"),
                    ],
                ),
                ("Period", &[("[]", "7 days"), ("+/-", "zoom"), ("a", "all"), ("t", "today")]),
                ("Edit", &[("d", "dates"), ("v", "source")]),
                ("General", &[("r", "refresh"), ("?", "help"), ("q", "quit")]),
            ],
            &[
                (
                    "移動",
                    &[
                        ("↑↓/jk", "行"),
                        ("←→/hl", "畳む/開く"),
                        ("Space", "折畳"),
                        ("z/Z", "全部畳む/開く"),
                        ("Enter", "詳細"),
                    ],
                ),
                ("期間", &[("[]", "7日移動"), ("+/-", "拡大縮小"), ("a", "全期間"), ("t", "今日")]),
                ("編集", &[("d", "日付"), ("v", "対象")]),
                ("共通", &[("r", "再読込"), ("?", "ヘルプ"), ("q", "終了")]),
            ],
        ),
        (
            &[Key::Char('4'), Key::Char('v')],
            &[
                ("Move", &[("↑↓/jk", "row"), ("Space", "fold"), ("Enter", "details")]),
                ("Period", &[("[]", "7 days"), ("+/-", "zoom"), ("a", "all"), ("t", "today")]),
                ("View", &[("v", "source"), ("x", "completed"), ("d", "dates")]),
                ("General", &[("r", "refresh"), ("?", "help"), ("q", "quit")]),
            ],
            &[
                ("移動", &[("↑↓/jk", "行"), ("Space", "折畳"), ("Enter", "詳細")]),
                ("期間", &[("[]", "7日移動"), ("+/-", "拡大縮小"), ("a", "全期間"), ("t", "今日")]),
                ("表示", &[("v", "対象"), ("x", "完了済み"), ("d", "日付")]),
                ("共通", &[("r", "再読込"), ("?", "ヘルプ"), ("q", "終了")]),
            ],
        ),
        (
            &[Key::Char('5')],
            &[
                ("Move", &[("←→/hl", "day"), ("↑↓/jk", "week/row"), ("g/G", "first/last")]),
                ("Period", &[("[]", "prev/next"), ("t", "today"), ("m", "month⇄week")]),
                ("View", &[("v", "saved view"), ("Esc", "clear view"), ("Enter", "details")]),
                ("General", &[("r", "refresh"), ("?", "help"), ("q", "quit")]),
            ],
            &[
                ("移動", &[("←→/hl", "日"), ("↑↓/jk", "週/行"), ("g/G", "先頭/末尾")]),
                ("期間", &[("[]", "前/次"), ("t", "今日"), ("m", "月⇄週")]),
                ("表示", &[("v", "保存ビュー"), ("Esc", "ビュー解除"), ("Enter", "詳細")]),
                ("共通", &[("r", "再読込"), ("?", "ヘルプ"), ("q", "終了")]),
            ],
        ),
        (
            &[Key::Char('6')],
            &[
                ("Move", &[("↑↓/jk", "move")]),
                ("Settings", &[("Enter/e", "change")]),
                ("General", &[("r", "refresh"), ("?", "help"), ("q", "quit")]),
            ],
            &[
                ("移動", &[("↑↓/jk", "移動")]),
                ("設定", &[("Enter/e", "変更")]),
                ("共通", &[("r", "再読込"), ("?", "ヘルプ"), ("q", "終了")]),
            ],
        ),
    ];

    for lang in [Lang::En, Lang::Ja] {
        for (keys, english, japanese) in screens {
            let (_temp, mut app) = fixture_with_lang(lang);
            for key in *keys {
                app.handle_key(*key).unwrap();
            }
            app.handle_key(Key::Char('?')).unwrap();
            let screen = screen_text(&draw(&app, 110, 32), 110, 32);
            let groups = if lang == Lang::En { english } else { japanese };
            for (heading, pairs) in *groups {
                assert!(screen.contains(heading), "missing help heading {heading:?}:\n{screen}");
                for (key, description) in *pairs {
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
    for (width, height) in [(110, 28), (80, 26)] {
        let (_temp, mut app) = fixture();
        let list = draw(&app, width, height);
        let ja_row = row_with(&list, width, height, "MYTASK-2");
        let en_row = row_with(&list, width, height, "MYTASK-3");
        assert_eq!(find_symbol(&list, width, ja_row, "今"), find_ascii(&list, width, en_row, "In Progress"));
        assert_eq!(find_ascii(&list, width, ja_row, "High"), find_ascii(&list, width, en_row, "Medium"));
        assert_eq!(find_ascii(&list, width, ja_row, "2026-"), find_ascii(&list, width, en_row, "2026-"));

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

        app.handle_key(Key::Char('4')).unwrap();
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
        for y in 5..(5 + 10).min(height - 4) {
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
        &[Key::Char('2'), Key::Char('D')],
        &[Key::Char('2'), Key::Char('m')],
        &[Key::Char('2'), Key::Char('C')],
        &[
            Key::Down,
            Key::Enter,
            Key::Char('p'),
            Key::Down,
            Key::Down,
            Key::Down,
            Key::Down,
            Key::Down,
            Key::Enter,
        ],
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

#[test]
fn footer_headings_are_padded_and_pairs_line_up_across_rows() {
    let (_temp, mut app) = fixture_with_lang(Lang::En);
    super::support::show_full_footer(&mut app);
    app.handle_key(Key::Char('2')).unwrap();
    let (width, height) = (160, 28);
    let buffer = draw(&app, width, height);
    let (first, second) = (height - 3, height - 2);

    // Each heading is followed by at least one blank before the first key cap,
    // and both rows of a column start their key caps at the same position.
    let move_end = find_ascii(&buffer, width, first, "Move").unwrap() + 4;
    let sprint_end = find_ascii(&buffer, width, second, "Sprint").unwrap() + 6;
    assert_eq!(buffer[(move_end, first)].symbol(), " ");
    assert_eq!(buffer[(sprint_end, second)].symbol(), " ");
    let first_key = find_symbol(&buffer, width, first, "↑").unwrap();
    let second_key = find_ascii(&buffer, width, second, " N ").unwrap();
    assert_eq!(first_key - 1, second_key, "first key caps of the left column");
    assert!(first_key > sprint_end, "key cap must not touch the heading");

    // The second and third pairs of each row start in the same column.
    assert_eq!(find_ascii(&buffer, width, first, " [] "), find_ascii(&buffer, width, second, " E "));
    assert_eq!(find_ascii(&buffer, width, first, " / "), find_ascii(&buffer, width, second, " S "));

    // The right column holds only the issue keys; the shared keys have the line below.
    assert!(find_ascii(&buffer, width, first, "Issue").is_some());
    assert!(find_ascii(&buffer, width, height - 1, "General").is_some());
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
