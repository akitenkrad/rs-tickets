use std::fs;
use std::path::{Path, PathBuf};

use jiff::ToSpan as _;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::config;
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
                    due: Some(today.checked_add(2.days()).unwrap().to_string()),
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

fn set_footer(app: &mut App, selected: usize) {
    support::tui_command(app, "set footer");
    for _ in 0..3 {
        app.handle_key(Key::Up).unwrap();
    }
    for _ in 0..selected {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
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
        (None, &["Enter 詳細", "/ 検索", "f フィルタ", "v ビュー"]),
        (Some('d'), &["Esc 戻る", "O ノート"]),
        (Some('2'), &["Enter 詳細", "x 完了済み", "[] スプリント"]),
        (Some('3'), &["Space 印/開閉", "m 入れる/戻す", "/ 絞込", "[] スプリント", "…"]),
        (Some('4'), &["Enter 詳細", "[] 7日移動", "+/- 拡大縮小", "t/T 今日"]),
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
        assert_in_order(footer, &["Tab 画面", "? ヘルプ", ": コマンド"]);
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
        ("共通", Some((1, "案内: 1 行"))),
        (": コマンド", Some((2, "案内: 隠す"))),
        ("? :", Some((0, "案内: すべて"))),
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
        if let Some((mode, status)) = next {
            set_footer(&mut app, mode);
            assert_eq!(app.status_message(), Some(status));
        }
    }
    assert_eq!(half_pages, [11, 12, 13, 11]);
}

#[test]
fn tui_footer_hidden_keeps_dim_question_and_colon_before_the_ledger_status() {
    let (_directory, db) = create_database(1);
    fs::write(db.with_file_name("config.toml"), "[tui]\nfooter = \"hidden\"\n").unwrap();
    let app = open(&db, Lang::Ja);
    let buffer = draw(&app, 110, 30);
    let screen = (0..30)
        .map(|y| (0..110).map(|x| buffer[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(last_line(&screen).contains("? :"), "{screen}");
    assert!(!screen.contains(": コマンド"), "{screen}");
    let question = (0..110).find(|x| buffer[(*x, 29)].symbol() == "?").unwrap();
    assert_eq!(buffer[(question, 29)].fg, Color::DarkGray);
}

#[test]
fn tui_footer_compact_fits_eighty_sixty_and_forty_columns_without_losing_help_or_command() {
    let (_directory, db) = create_database(1);
    let app = open(&db, Lang::Ja);
    let eighty = render(&app, 80, 30);
    let eighty = last_line(&eighty);
    assert!(eighty.contains("…"), "{eighty:?}");
    assert_in_order(eighty, &["? ヘルプ", ": コマンド"]);

    // Pairs of the screen are left out before the words are.
    let sixty = render(&app, 60, 30);
    let sixty = last_line(&sixty);
    assert!(sixty.contains("…"), "{sixty:?}");
    assert_in_order(sixty, &["? ヘルプ", ": コマンド"]);

    let forty = render(&app, 40, 30);
    let forty = last_line(&forty);
    assert_in_order(forty, &["?", ":"]);
    assert!(!forty.contains("ヘルプ") && !forty.contains("案内"), "{forty:?}");
}

#[test]
fn tui_footer_toggle_persists_without_losing_other_tui_settings() {
    let (_directory, db) = create_database(1);
    let path = db.with_file_name("config.toml");
    fs::write(&path, "# keep\n[tui]\neditor = \"vi\"\n").unwrap();
    let mut app = open(&db, Lang::En);
    set_footer(&mut app, 2);
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# keep") && written.contains("editor = \"vi\""), "{written}");
    assert!(written.contains("footer = \"hidden\""), "{written}");

    let reopened = open(&db, Lang::En);
    let screen = render(&reopened, 110, 30);
    assert!(last_line(&screen).contains("? :"), "{screen}");
}

#[test]
fn tui_footer_f_is_unbound_and_is_text_inside_a_modal() {
    let (_directory, db) = create_database(1);
    let path = db.with_file_name("config.toml");
    let mut app = open(&db, Lang::En);
    app.handle_key(Key::Char('/')).unwrap();
    app.handle_key(Key::Char('F')).unwrap();
    assert!(render(&app, 110, 30).contains('F'));
    assert!(!path.exists());
    app.handle_key(Key::Esc).unwrap();
    assert_in_order(last_line(&render(&app, 110, 30)), &[": command"]);

    support::tui_command(&mut app, "transition");
    app.handle_key(Key::Char('F')).unwrap();
    assert!(!path.exists());
    app.handle_key(Key::Esc).unwrap();
    assert_in_order(last_line(&render(&app, 110, 30)), &[": command"]);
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
    assert!(last_line(&render(&app, 110, 30)).contains("? :"));
}

#[test]
fn tui_footer_compact_renders_in_english_and_japanese() {
    let (_directory, db) = create_database(1);
    let english = render(&open(&db, Lang::En), 110, 30);
    assert_in_order(last_line(&english), &["Enter details", "/ search", "? help", ": command"]);
    let japanese = render(&open(&db, Lang::Ja), 110, 30);
    assert_in_order(last_line(&japanese), &["Enter 詳細", "/ 検索", "? ヘルプ", ": コマンド"]);
}

#[test]
fn tui_footer_help_always_shows_commands_in_both_languages() {
    let (_directory, db) = create_database(1);
    for (lang, expected) in [(Lang::En, "Commands"), (Lang::Ja, "コマンド")] {
        let mut app = open(&db, lang);
        app.handle_key(Key::Char('?')).unwrap();
        app.handle_key(Key::Tab).unwrap();
        let _ = render(&app, 110, 30);
        app.handle_key(Key::Char('G')).unwrap();
        let help = render(&app, 110, 30);
        assert_in_order(&help, &[&format!("[{expected}]"), ":set footer"]);
    }
}

#[test]
fn tui_footer_unknown_config_value_uses_compact_and_reports_it() {
    let (_directory, db) = create_database(1);
    fs::write(db.with_file_name("config.toml"), "[tui]\nfooter = \"wide\"\n").unwrap();
    let app = open(&db, Lang::Ja);
    assert_eq!(app.status_message(), Some("案内の設定値 \"wide\" は不明です．1 行を使います"));
    assert_in_order(last_line(&render(&app, 110, 30)), &["Enter 詳細", ": コマンド"]);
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
    set_footer(&mut app, 2);
    let screen = render(&app, 110, 30);
    assert!(last_line(&screen).contains("? :"), "{screen}");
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
    set_footer(&mut app, 1);
    let compact = render(&app, 110, 30).matches("MYTASK-").count();
    set_footer(&mut app, 2);
    let hidden = render(&app, 110, 30).matches("MYTASK-").count();
    assert_eq!((full, compact, hidden), (22, 25, 26));
}

#[test]
fn tui_footer_full_shared_line_lists_the_command_key_when_it_fits() {
    let (_directory, db) = create_database(1);
    let mut app = open(&db, Lang::Ja);
    set_footer(&mut app, 0);
    let wide = render(&app, 160, 30);
    assert_in_order(last_line(&wide), &["? ヘルプ", ": コマンド", "q 終了"]);
    // At 80 columns the shared keys still include refresh and command mode.
    let narrow = render(&app, 80, 30);
    assert!(last_line(&narrow).contains("再読込"), "{narrow}");
    assert!(last_line(&narrow).contains(":  コマンド"), "{narrow}");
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

#[test]
fn tui_layout_config_cli_sets_gets_unsets_and_rejects_unknown_layouts() {
    let (_directory, db) = create_database(0);
    let set = support::json(&support::run(&db, &["config", "set", "tui.layout", "dvorak"]));
    assert_eq!(set["value"], "dvorak");
    let get = support::json(&support::run(&db, &["config", "get", "tui.layout"]));
    assert_eq!(get["value"], "dvorak");

    let invalid = support::run(&db, &["config", "set", "tui.layout", "colemak"]);
    assert_eq!(invalid.status.code(), Some(1));
    let error = String::from_utf8_lossy(&invalid.stderr);
    assert!(error.contains("qwerty") && error.contains("dvorak"), "{error}");

    let unset = support::json(&support::run(&db, &["config", "unset", "tui.layout"]));
    assert!(unset["value"].is_null());
}

#[test]
fn invalid_tui_layout_and_key_report_a_warning_while_using_fallback_keys() {
    let (_directory, db) = create_database(1);
    let path = db.with_file_name("config.toml");
    fs::write(&path, "[tui]\nlayout = \"colemak\"\n").unwrap();
    let invalid_layout = open(&db, Lang::En);
    assert_eq!(config::load(&db).unwrap().tui.keymap().up, 'k');
    assert!(
        invalid_layout.status_message().is_some_and(|message| message.contains("colemak")),
        "{:?}",
        invalid_layout.status_message()
    );

    fs::write(&path, "[tui]\nlayout = \"dvorak\"\n\n[tui.keys]\nup = \"q\"\n").unwrap();
    let invalid_key = open(&db, Lang::En);
    assert_eq!(config::load(&db).unwrap().tui.keymap().up, 't');
    assert!(
        invalid_key.status_message().is_some_and(|message| message.contains('q')),
        "{:?}",
        invalid_key.status_message()
    );
}

#[test]
fn configured_keys_are_shown_in_english_and_japanese_help_and_footers() {
    let (_directory, db) = create_database(1);
    fs::write(
        db.with_file_name("config.toml"),
        "[tui]\nlayout = \"dvorak\"\n\n[tui.keys]\ntransition = \"u\"\n",
    )
    .unwrap();

    for (lang, status) in [(Lang::En, "u status"), (Lang::Ja, "u ステータス")] {
        let mut app = open(&db, lang);
        let footer = render(&app, 160, 30);
        assert_in_order(last_line(&footer), &[status]);

        app.handle_key(Key::Char('3')).unwrap();
        app.handle_key(Key::Char('?')).unwrap();
        let help = render(&app, 160, 30);
        assert!(help.contains("↑↓/th"), "{help}");
        assert!(help.contains("←→/dn"), "{help}");
        assert!(help.contains(status), "{help}");
    }
}
