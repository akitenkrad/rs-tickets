use std::fs;
use std::path::{Path, PathBuf};

use chrono::Days;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};

use super::support;
use super::sync_p3_git::{Machine, Remote};

fn create_database(issue_count: usize) -> (TempDir, PathBuf) {
    let directory = TempDir::new().unwrap();
    let db = directory.path().join("tickets.db");
    let today = rs_tickets::clock::today().unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    for index in 0..issue_count {
        store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".into(),
                    issue_type: "Task".into(),
                    summary: format!("Task {index:02}"),
                    parent: None,
                    priority: None,
                    start: Some(today.to_string()),
                    due: Some(today.checked_add_days(Days::new(2)).unwrap().to_string()),
                    points: None,
                    labels: vec![],
                    description: String::new(),
                },
                "test",
            )
            .unwrap();
    }
    drop(store);
    (directory, db)
}

fn open(db: &Path, lang: Lang) -> App {
    App::open_with_editor(
        db,
        Some("project = MYTASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        lang,
        Box::new(NoopEditor),
    )
    .unwrap()
}

fn draw(app: &App, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    terminal.backend().buffer().clone()
}

fn render(app: &App, width: u16, height: u16) -> String {
    let buffer = draw(app, width, height);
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

fn assert_in_order(line: &str, expected: &[&str]) {
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut from = 0;
    for item in expected {
        let item = item.split_whitespace().collect::<Vec<_>>().join(" ");
        let offset = line[from..]
            .find(&item)
            .unwrap_or_else(|| panic!("missing {item:?} after column {from}:\n{line}"));
        from += offset + item.len();
    }
}

fn last_line(screen: &str) -> &str {
    screen.lines().last().unwrap()
}

#[test]
fn tui_footer_defaults_to_compact_on_all_seven_screens() {
    let (_directory, db) = create_database(1);
    let cases: &[(Option<char>, &[&str])] = &[
        (None, &["Enter 詳細", "/ 検索", "f フィルタ", "v ビュー", "s 状態", "n 作成"]),
        (Some('d'), &["Esc 戻る", "s 状態", "d 日付", "e 説明", "c コメント"]),
        (Some('2'), &["Enter 詳細", "m 出し入れ", "s 状態", "[] スプリント"]),
        (Some('3'), &["Space 印", ">/< 移動", "[] スプリント", "Enter 詳細"]),
        (Some('4'), &["Enter 詳細", "[] 7日移動", "+/- 拡大縮小", "t 今日"]),
        (Some('5'), &["Enter 詳細", "m 月⇄週", "[] 前/次", "v 保存ビュー"]),
        (Some('6'), &["Enter/e 変更"]),
    ];
    for (screen, expected) in cases {
        let mut app = open(&db, Lang::Ja);
        match screen {
            Some('d') => app.handle_key(Key::Enter).unwrap(),
            Some(key) => app.handle_key(Key::Char(*key)).unwrap(),
            None => {}
        }
        let screen = render(&app, 110, 30);
        let footer = last_line(&screen);
        assert_in_order(footer, expected);
        assert_in_order(footer, &["Tab 画面", "? ヘルプ", "F 案内"]);
        assert_eq!(screen.lines().rev().take(2).filter(|line| !line.trim().is_empty()).count(), 1, "{screen}");
    }
}

#[test]
fn tui_footer_cycles_full_compact_hidden_full_and_changes_page_height() {
    let (_directory, db) = create_database(60);
    fs::write(db.with_file_name("config.toml"), "[tui]\nfooter = \"full\"\n").unwrap();
    let mut app = open(&db, Lang::Ja);

    let mut half_pages = Vec::new();
    for (index, (expected, next)) in [
        ("共通", Some((Key::Char('F'), "案内: 1 行"))),
        ("F 案内", Some((Key::Char('F'), "案内: 隠す"))),
        ("? F", Some((Key::Char('F'), "案内: すべて"))),
        ("共通", None),
    ]
    .into_iter()
    .enumerate()
    {
        let screen = render(&app, 110, 30);
        if index < 3 && std::env::var_os("RS_TICKETS_PRINT_FOOTERS").is_some() {
            println!("--- {expected} 110x30 ---\n{screen}");
        }
        assert_in_order(&screen, &[expected]);
        app.handle_key(Key::Char('g')).unwrap();
        app.handle_key(Key::Ctrl('d')).unwrap();
        half_pages.push(app.cursor());
        app.handle_key(Key::Char('g')).unwrap();
        if let Some((key, status)) = next {
            app.handle_key(key).unwrap();
            assert_eq!(app.status_message(), Some(status));
        }
    }
    assert_eq!(half_pages, [11, 12, 13, 11]);
}

#[test]
fn tui_footer_hidden_keeps_dim_question_and_f_before_the_ledger_status() {
    let (_directory, db) = create_database(1);
    fs::write(db.with_file_name("config.toml"), "[tui]\nfooter = \"hidden\"\n").unwrap();
    let app = open(&db, Lang::Ja);
    let buffer = draw(&app, 110, 30);
    let screen = (0..30)
        .map(|y| (0..110).map(|x| buffer[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(last_line(&screen).contains("? F"), "{screen}");
    assert!(!screen.contains("F 案内"), "{screen}");
    let question = (0..110).find(|x| buffer[(*x, 29)].symbol() == "?").unwrap();
    assert_eq!(buffer[(question, 29)].fg, Color::DarkGray);
}

#[test]
fn tui_footer_compact_fits_eighty_sixty_and_forty_columns_without_losing_help_or_toggle() {
    let (_directory, db) = create_database(1);
    let app = open(&db, Lang::Ja);
    let eighty = render(&app, 80, 30);
    let eighty = last_line(&eighty);
    assert!(eighty.contains("…"), "{eighty:?}");
    assert_in_order(eighty, &["? ヘルプ", "F 案内"]);

    // Pairs of the screen are left out before the words are.
    let sixty = render(&app, 60, 30);
    let sixty = last_line(&sixty);
    assert!(sixty.contains("…"), "{sixty:?}");
    assert_in_order(sixty, &["? ヘルプ", "F 案内"]);

    let forty = render(&app, 40, 30);
    let forty = last_line(&forty);
    assert_in_order(forty, &["?", "F"]);
    assert!(!forty.contains("ヘルプ") && !forty.contains("案内"), "{forty:?}");
}

#[test]
fn tui_footer_toggle_persists_without_losing_other_tui_settings() {
    let (_directory, db) = create_database(1);
    let path = db.with_file_name("config.toml");
    fs::write(&path, "# keep\n[tui]\neditor = \"vi\"\n").unwrap();
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('F')).unwrap();
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# keep") && written.contains("editor = \"vi\""), "{written}");
    assert!(written.contains("footer = \"hidden\""), "{written}");

    let reopened = open(&db, Lang::En);
    let screen = render(&reopened, 110, 30);
    assert!(last_line(&screen).contains("? F"), "{screen}");
}

#[test]
fn tui_footer_f_is_text_in_search_and_does_not_toggle_inside_a_modal() {
    let (_directory, db) = create_database(1);
    let path = db.with_file_name("config.toml");
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('/')).unwrap();
    app.handle_key(Key::Char('F')).unwrap();
    assert!(render(&app, 110, 30).contains('F'));
    assert!(!path.exists());
    app.handle_key(Key::Esc).unwrap();
    assert_in_order(last_line(&render(&app, 110, 30)), &["F guide"]);

    app.handle_key(Key::Char('s')).unwrap();
    app.handle_key(Key::Char('F')).unwrap();
    assert!(!path.exists());
    app.handle_key(Key::Esc).unwrap();
    assert_in_order(last_line(&render(&app, 110, 30)), &["F guide"]);
}

#[test]
fn tui_footer_config_cli_sets_gets_and_rejects_invalid_values() {
    let (_directory, db) = create_database(0);
    let set = support::json(&support::run(&db, &["config", "set", "tui.footer", "hidden"]));
    assert_eq!(set["value"], "hidden");
    let get = support::json(&support::run(&db, &["config", "get", "tui.footer"]));
    assert_eq!(get["value"], "hidden");
    let invalid = support::run(&db, &["config", "set", "tui.footer", "wide"]);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("full, compact, or hidden"));
    let unset = support::json(&support::run(&db, &["config", "unset", "tui.footer"]));
    assert!(unset["value"].is_null());
}

#[test]
fn tui_footer_config_cli_uses_the_data_directory_for_a_ledger() {
    let remote = Remote::new();
    let machine = Machine::new(&remote);
    machine.init("personal", None);
    let set = machine.ok("personal", &["config", "set", "tui.footer", "full"]);
    let shared = machine.data().join("config.toml");
    assert_eq!(Path::new(set["file"].as_str().unwrap()), shared);
    assert!(fs::read_to_string(&shared).unwrap().contains("footer = \"full\""));
    let local = machine.ledger("personal").join("local").join("config.toml");
    assert!(!local.exists() || !fs::read_to_string(local).unwrap().contains("footer"));
}

#[test]
fn tui_footer_can_be_changed_from_settings() {
    let (_directory, db) = create_database(1);
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('6')).unwrap();
    app.handle_key(Key::Char('j')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('j')).unwrap();
    app.handle_key(Key::Enter).unwrap();

    let written = fs::read_to_string(db.with_file_name("config.toml")).unwrap();
    assert!(written.contains("footer = \"hidden\""), "{written}");
    assert!(last_line(&render(&app, 110, 30)).contains("? F"));
}

#[test]
fn tui_footer_compact_renders_in_english_and_japanese() {
    let (_directory, db) = create_database(1);
    let english = render(&open(&db, Lang::En), 110, 30);
    assert_in_order(last_line(&english), &["Enter details", "/ search", "? help", "F guide"]);
    let japanese = render(&open(&db, Lang::Ja), 110, 30);
    assert_in_order(last_line(&japanese), &["Enter 詳細", "/ 検索", "? ヘルプ", "F 案内"]);
}

#[test]
fn tui_footer_help_always_shows_the_toggle_in_both_languages() {
    let (_directory, db) = create_database(1);
    for (lang, expected) in [(Lang::En, "F toggle guide"), (Lang::Ja, "F 案内の切替")] {
        let mut app = open(&db, lang);
        app.handle_key(Key::Char('?')).unwrap();
        assert_in_order(&render(&app, 110, 30), &[expected]);
    }
}

#[test]
fn tui_footer_unknown_config_value_uses_compact_and_reports_it() {
    let (_directory, db) = create_database(1);
    fs::write(db.with_file_name("config.toml"), "[tui]\nfooter = \"wide\"\n").unwrap();
    let app = open(&db, Lang::Ja);
    assert_eq!(app.status_message(), Some("案内の設定値 \"wide\" は不明です．1 行を使います"));
    assert_in_order(last_line(&render(&app, 110, 30)), &["Enter 詳細", "F 案内"]);
}

#[test]
#[cfg(unix)]
fn tui_footer_write_error_keeps_the_new_mode_and_reports_the_error() {
    use std::os::unix::fs::PermissionsExt as _;

    let (_directory, db) = create_database(1);
    let path = db.with_file_name("config.toml");
    fs::write(&path, "[tui]\nfooter = \"compact\"\n").unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o444);
    fs::set_permissions(&path, permissions).unwrap();

    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('F')).unwrap();
    let screen = render(&app, 110, 30);
    assert!(last_line(&screen).contains("? F"), "{screen}");
    assert!(app.status_message().is_some_and(|message| !message.contains("Guide: Hidden")));

    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o644);
    fs::set_permissions(path, permissions).unwrap();
}

#[test]
fn tui_footer_calendar_lanes_follow_full_compact_and_hidden_content_heights() {
    let (_directory, db) = create_database(40);
    fs::write(db.with_file_name("config.toml"), "[tui]\nfooter = \"full\"\n").unwrap();
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('5')).unwrap();
    app.handle_key(Key::Char('m')).unwrap();

    let full = render(&app, 110, 30).matches("MYTASK-").count();
    app.handle_key(Key::Char('F')).unwrap();
    let compact = render(&app, 110, 30).matches("MYTASK-").count();
    app.handle_key(Key::Char('F')).unwrap();
    let hidden = render(&app, 110, 30).matches("MYTASK-").count();
    assert_eq!((full, compact, hidden), (23, 25, 26));
}

#[test]
fn tui_footer_full_shared_line_says_how_to_fold_the_guide_when_it_fits() {
    let (_directory, db) = create_database(1);
    let mut app = open(&db, Lang::Ja);
    // compact → hidden → full
    app.handle_key(Key::Char('F')).unwrap();
    app.handle_key(Key::Char('F')).unwrap();
    let wide = render(&app, 160, 30);
    assert_in_order(last_line(&wide), &["? ヘルプ", "F 案内の切替", "q 終了"]);
    // At 80 columns the words of the shared keys come first; `?` still lists `F`.
    let narrow = render(&app, 80, 30);
    assert!(last_line(&narrow).contains("更新"), "{narrow}");
}

#[test]
fn tui_footer_full_japanese_shared_line_has_no_undo_key() {
    // undo was removed; the Japanese shared keys once kept its `u 取消` pair.
    let (_directory, db) = create_database(5);
    fs::write(db.with_file_name("config.toml"), "[tui]\nfooter = \"full\"\n").unwrap();
    for lang in [Lang::Ja, Lang::En] {
        let screen = render(&open(&db, lang), 200, 30);
        assert!(!screen.contains("取消") && !screen.contains(" u "), "{screen}");
    }
}
