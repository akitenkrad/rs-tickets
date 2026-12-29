use ratatui::Terminal;
use ratatui::backend::TestBackend;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};

#[cfg(unix)]
use super::support;

fn detailed_app(lang: Lang) -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Detailed issue".into(),
                parent: None,
                priority: Some("High".into()),
                start: Some("2026-12-01".into()),
                due: Some("2026-12-03".into()),
                points: Some(3.0),
                labels: vec!["ui".into()],
                description: "# Heading\n- bullet\n`code`\nline 4\nline 5\nline 6\nline 7\nline 8".into(),
            },
            "test",
        )
        .unwrap();
    store.add_comment(&issue.key, "A comment", "commenter").unwrap();
    store.transition_issue(&issue.key, "In Progress", Some(issue.version), "worker").unwrap();
    let mut app = App::open_with_editor(&db, Some("project = MYTASK".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    app.handle_key(Key::Enter).unwrap();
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

#[test]
fn detail_draws_fields_markdown_comments_and_history_in_english() {
    let (_temp, app) = detailed_app(Lang::En);
    let screen = render(&app, 90, 48);
    for expected in [
        "Detailed issue",
        "Type",
        "Status",
        "Priority",
        "Start",
        "Due",
        "Description",
        "Heading",
        "bullet",
        "code",
        "Comments",
        "A comment",
        "History",
        "worker",
    ] {
        assert!(screen.contains(expected), "missing {expected:?}: {screen}");
    }
}

#[test]
fn detail_uses_japanese_labels_scrolls_and_q_returns_to_list() {
    let (_temp, mut app) = detailed_app(Lang::Ja);
    let before = render(&app, 70, 12);
    assert!(before.contains("種別") && before.contains("ステータス"), "{before}");
    app.handle_key(Key::Char('r')).unwrap();
    assert!(app.is_detail());
    app.handle_key(Key::Char('?')).unwrap();
    assert!(render(&app, 70, 12).contains("ヘルプ"));
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char('j')).unwrap();
    let after = render(&app, 70, 12);
    assert_ne!(before, after);
    app.handle_key(Key::Char('q')).unwrap();
    assert!(!app.is_detail());
    assert!(!app.should_quit());
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('h')).unwrap();
    assert!(!app.is_detail());
}

#[test]
fn transition_shortcut_opens_status_for_the_displayed_detail_issue() {
    let (_temp, mut app) = detailed_app(Lang::En);
    app.handle_key(Key::Char('s')).unwrap();
    let status = render(&app, 90, 28);
    assert!(status.contains("Select status"), "{status}");
}

#[test]
#[cfg(unix)]
// Unix honors TZ, while Windows always uses the system time zone.
fn detail_formats_utc_timestamps_in_asia_tokyo() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Timestamp issue".into(),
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
    drop(store);
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection
        .execute(
            "UPDATE issues SET created_at = ?1, updated_at = ?1, resolved_at = ?1 WHERE key = ?2",
            ("2026-12-02T22:41:42.696Z", &issue.key),
        )
        .unwrap();
    connection
        .execute("UPDATE events SET at = ?1 WHERE issue_key = ?2", ("2026-12-02T22:41:42.696Z", &issue.key))
        .unwrap();
    drop(connection);

    let environment_lock = support::environment_lock();
    let old_tz = std::env::var_os("TZ");
    // SAFETY: the shared test mutex serializes environment changes, and TZ is restored below.
    unsafe { std::env::set_var("TZ", "Asia/Tokyo") };
    let mut app = App::open_with_editor(
        &db,
        Some("project = MYTASK".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Enter).unwrap();
    let screen = render(&app, 110, 42);
    // SAFETY: see the serialized environment update above.
    unsafe {
        match old_tz {
            Some(value) => std::env::set_var("TZ", value),
            None => std::env::remove_var("TZ"),
        }
    }
    drop(environment_lock);

    assert!(screen.contains("作成: 2026-12-03 07:41"), "{screen}");
    assert!(screen.contains("更新: 2026-12-03 07:41"), "{screen}");
    assert!(screen.contains("解決: 2026-12-03 07:41"), "{screen}");
    assert!(screen.contains("2026-12-03 07:41  test  created"), "{screen}");
    assert!(!screen.contains("2026-12-02T22:41:42.696Z"), "{screen}");
}

#[test]
fn detail_shows_parent_summary_truncated_to_the_available_width() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let parent_summary = "A parent summary that is much too long for the narrow detail panel";
    let parent = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Epic".into(),
                summary: parent_summary.into(),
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
    let child = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Child".into(),
                parent: Some(parent.key),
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
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some(format!("key = {}", child.key)),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Right).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();

    let screen = render(&app, 42, 30);
    let parent_line = screen.lines().find(|line| line.contains("Parent:")).expect("parent detail line");
    assert!(parent_line.contains("Parent: MYTASK-1 ·"), "{parent_line}");
    assert!(parent_line.contains('…'), "{parent_line}");
    assert!(!parent_line.contains(parent_summary), "{parent_line}");
}

#[test]
fn japanese_modals_and_help_have_no_english_fixed_labels() {
    let (_temp, mut app) = detailed_app(Lang::Ja);
    super::support::tui_command(&mut app, "dates");
    let dates = render(&app, 110, 28);
    assert!(dates.contains("開始日:") && dates.contains("期限:"), "{dates}");
    assert_no_english_dialog_text(&dates);
    app.handle_key(Key::Esc).unwrap();
    super::support::tui_command(&mut app, "transition");
    let status = render(&app, 110, 28);
    assert!(status.contains("ステータスの選択"), "{status}");
    assert_no_english_dialog_text(&status);
    app.handle_key(Key::Esc).unwrap();
    super::support::tui_command(&mut app, "prop");
    for _ in 0..5 {
        app.handle_key(Key::Down).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    let parent = render(&app, 110, 28);
    assert!(parent.contains("親の選択") && parent.contains("絞り込み:"), "{parent}");
    assert_no_english_dialog_text(&parent);
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Char('?')).unwrap();
    let help = render(&app, 110, 28);
    assert!(
        help.contains("[キー]") && help.contains("コマンド") && help.contains("スクロール") && help.contains("移動（全画面）"),
        "{help}"
    );
    assert_no_english_dialog_text(&help);
    app.handle_key(Key::Tab).unwrap();
    let commands = render(&app, 110, 28);
    assert!(commands.contains("[コマンド]") && commands.contains("状態と属性"), "{commands}");
    assert_no_english_dialog_text(&commands);
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Char('q')).unwrap();

    super::support::tui_command(&mut app, "create");
    let create = render(&app, 110, 28);
    assert!(create.contains("課題の作成") && create.contains("件名:"), "{create}");
    assert_no_english_dialog_text(&create);
    app.handle_key(Key::Esc).unwrap();
    app.handle_key(Key::Char('/')).unwrap();
    let search = render(&app, 110, 28);
    assert!(search.contains("検索（JQL または件名）"), "{search}");
    assert_no_english_dialog_text(&search);
}

fn assert_no_english_dialog_text(screen: &str) {
    for forbidden in [
        "Start:",
        "Due:",
        "Tab: field",
        "Enter: save",
        "Enter: create",
        "Enter: apply",
        "Esc: cancel",
        "Key help",
        "move or scroll",
        "Select status",
        "Choose parent",
        "Filter:",
    ] {
        assert!(!screen.contains(forbidden), "found {forbidden:?}: {screen}");
    }
}
