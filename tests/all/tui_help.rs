use std::collections::BTreeSet;
use std::process::Command;

use clap::CommandFactory as _;
use ratatui::{Terminal, backend::TestBackend};
use rs_tickets::cli::Cli;
use rs_tickets::i18n::Lang;
use rs_tickets::store::{Store, issues::CreateIssueInput};
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::command::{COMMANDS, CommandScreen};
use rs_tickets::tui::{editor::NoopEditor, ui};
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;
use unicode_width::UnicodeWidthStr as _;

use super::support::tui_command;

fn fixture(lang: Lang, config: &str) -> (TempDir, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("HELP", "Help sample", "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "HELP".into(),
                issue_type: "Task".into(),
                summary: "Help sample".into(),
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
    std::fs::write(rs_tickets::config::path(&db), config).unwrap();
    let app = App::open_with_editor(&db, None, GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap();
    (temp, app)
}

fn key(app: &mut App, key: Key) {
    app.handle_key(key).unwrap();
}

// Extract only the modal, skipping the continuation cells of double-width characters.
fn popup(app: &App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    let display_row = |y, mut x, end| {
        let mut row = String::new();
        while x < end {
            let symbol = buffer[(x, y)].symbol();
            row.push_str(symbol);
            x += u16::try_from(symbol.width().max(1)).unwrap();
        }
        row
    };
    let mut bounds = None;
    let mut lines = Vec::new();
    for y in 0..height {
        if bounds.is_none() {
            let row = display_row(y, 0, width);
            if let Some((left, prefix, popup)) = ["┌ Help ", "┌ ヘルプ "]
                .into_iter()
                .find_map(|left| row.split_once(left).map(|(prefix, popup)| (left, prefix, popup)))
                && let Some((top, _)) = popup.split_once('┐')
            {
                let start = prefix.width();
                let end = start + left.width() + top.width() + 1;
                bounds = Some((u16::try_from(start).unwrap(), u16::try_from(end).unwrap()));
            }
        }
        if let Some((start, end)) = bounds {
            let row = display_row(y, start, end);
            let bottom = row.starts_with('└');
            lines.push(row);
            if bottom {
                break;
            }
        }
    }
    lines
}

fn interior(lines: &[String]) -> impl Iterator<Item = &str> {
    lines
        .iter()
        .filter_map(|line| line.strip_prefix('│')?.strip_suffix('│'))
        .map(str::trim_end)
}

#[test]
fn all_screens_open_the_requested_page_and_switch_with_each_key() {
    for screen in [
        None,
        Some(Key::Enter),
        Some(Key::Char('2')),
        Some(Key::Char('3')),
        Some(Key::Char('4')),
        Some(Key::Char('5')),
        Some(Key::Char('6')),
    ] {
        let (_temp, mut app) = fixture(Lang::En, "");
        if let Some(screen) = screen {
            key(&mut app, screen);
        }
        key(&mut app, Key::Char('?'));
        let keys = popup(&app, 80, 24);
        assert!(keys.join("\n").contains("[Keys]"), "{keys:#?}");
        assert!(!interior(&keys).any(|line| line.starts_with(':')));
        for (next, previous) in [(Key::Tab, Key::BackTab), (Key::Right, Key::Left), (Key::Char('l'), Key::Char('h'))] {
            key(&mut app, next);
            let commands = popup(&app, 80, 24);
            assert!(commands.join("\n").contains("[Commands]"), "{commands:#?}");
            assert!(interior(&commands).any(|line| line.starts_with(':')), "{commands:#?}");
            key(&mut app, previous);
            assert_eq!(popup(&app, 80, 24), keys);
        }
        key(&mut app, Key::Char('q'));
        assert!(!app.should_quit());
        tui_command(&mut app, "help");
        assert!(popup(&app, 80, 24).join("\n").contains("[Commands]"));
        key(&mut app, Key::Esc);
        assert!(!popup(&app, 80, 24).join("\n").contains("[Commands]"));
    }
}

#[test]
fn command_pages_show_classified_commands_in_order_and_cover_the_registry() {
    let groups: &[(&str, &[&str])] = &[
        ("Issue", &["create", "duplicate", "edit", "comment", "open", "goto"]),
        (
            "Fields",
            &["transition", "priority", "due", "start", "dates", "prop", "points", "points suggest"],
        ),
        (
            "Sprint",
            &[
                "sprint add",
                "sprint move",
                "backlog",
                "sprint new",
                "sprint edit",
                "sprint start",
                "sprint complete",
                "sprint delete",
                "sprint link",
                "sprint unlink",
            ],
        ),
        ("View", &["filter", "sort", "view", "view save"]),
        ("Ledger", &["store", "store all", "inbox"]),
        ("General", &["set", "set footer", "reload", "help", "q"]),
    ];
    let mut seen = BTreeSet::new();
    for (select, screen) in [
        (Key::Char('1'), CommandScreen::List),
        (Key::Enter, CommandScreen::Detail),
        (Key::Char('2'), CommandScreen::Sprint),
        (Key::Char('3'), CommandScreen::Planning),
        (Key::Char('4'), CommandScreen::Wbs),
        (Key::Char('5'), CommandScreen::Calendar),
        (Key::Char('6'), CommandScreen::Settings),
    ] {
        let (_temp, mut app) = fixture(Lang::En, "");
        key(&mut app, select);
        tui_command(&mut app, "help");
        let commands = popup(&app, 80, 70);
        let mut expected_body = Vec::new();
        for (heading, names) in groups {
            let entries: Vec<_> = names
                .iter()
                .filter_map(|name| COMMANDS.iter().find(|spec| spec.name == *name && spec.screens.contains(&screen)))
                .collect();
            if entries.is_empty() {
                continue;
            }
            if !expected_body.is_empty() {
                expected_body.push(String::new());
            }
            expected_body.push((*heading).to_owned());
            for spec in entries {
                seen.insert(spec.name);
                let aliases = if spec.aliases.is_empty() {
                    String::new()
                } else {
                    format!(" (:{})", spec.aliases.join(", :"))
                };
                expected_body.push(format!(":{}{aliases}", spec.usage));
                if screen == CommandScreen::Settings && spec.name == "set" {
                    expected_body.push(":set default-start/-due VALUE".to_owned());
                }
            }
        }
        let mut aligned_at = None;
        let actual: Vec<_> = interior(&commands)
            .skip(1)
            .take_while(|row| !row.starts_with("Tab/"))
            .filter(|row| !row.starts_with(' '))
            .map(|row| {
                if let Some((usage, description)) = row.split_once("  ") {
                    let column = row.width() - description.trim_start().width();
                    assert_eq!(*aligned_at.get_or_insert(column), column, "{row}");
                    usage
                } else {
                    row
                }
            })
            .collect();
        assert_eq!(actual, expected_body, "{commands:#?}");
    }
    assert_eq!(seen, COMMANDS.iter().map(|spec| spec.name).collect());
}

#[test]
fn eighty_column_scroll_reaches_all_wrapped_rows_and_keeps_page_positions() {
    let (_temp, mut app) = fixture(Lang::Ja, "");
    tui_command(&mut app, "help");
    let first = popup(&app, 80, 24);
    let fixed_tabs = &first[1];
    let footer = interior(&first).last().unwrap();
    assert!(
        footer.contains("Tab/Shift+Tab") && footer.contains("↑↓/jk g/G Ctrl+d/u") && footer.ends_with("Esc/q 閉じる"),
        "{footer}"
    );
    assert!(footer.contains("1-20/"), "{footer}");
    let all = popup(&app, 80, 70);
    let mut reached = BTreeSet::new();
    for _ in 0..all.len() {
        let page = popup(&app, 80, 24);
        assert_eq!(page.first(), first.first());
        assert_eq!(&page[1], fixed_tabs);
        assert!(interior(&page).last().unwrap().ends_with("Esc/q 閉じる"));
        reached.extend(page);
        key(&mut app, Key::Down);
    }
    for line in all.iter().filter(|line| line.starts_with('│')).skip(1).take(all.len().saturating_sub(4)) {
        assert!(reached.contains(line), "unreachable: {line:?}");
    }
    key(&mut app, Key::Char('G'));
    let end = popup(&app, 80, 24);
    assert!(end.join("\n").contains(":q (:quit)"), "{end:#?}");
    key(&mut app, Key::Tab);
    let keys = popup(&app, 80, 24);
    assert!(keys.join("\n").contains("[キー]"));
    key(&mut app, Key::Tab);
    assert_eq!(popup(&app, 80, 24), end);
    key(&mut app, Key::Char('g'));
    assert_eq!(popup(&app, 80, 24), first);
    key(&mut app, Key::Ctrl('d'));
    assert_ne!(popup(&app, 80, 24), first);
    key(&mut app, Key::Ctrl('u'));
    assert_eq!(popup(&app, 80, 24), first);
}

#[test]
fn resize_clamps_scroll_and_forty_columns_wrap_japanese_descriptions() {
    let (_temp, mut app) = fixture(Lang::Ja, "");
    tui_command(&mut app, "help");
    let small = popup(&app, 40, 12);
    assert!(small.join("\n").contains("[コマンド]"), "{small:#?}");
    let description = rs_tickets::i18n::tui_command_description(Lang::Ja, "create");
    let rows: Vec<_> = interior(&small).skip_while(|row| !row.starts_with(":create")).collect();
    let (usage, padding_and_description) = rows[0].split_once("  ").unwrap();
    let column = rows[0].width() - padding_and_description.trim_start().width();
    let actual = rows
        .iter()
        .take(1)
        .chain(rows.iter().skip(1).take_while(|row| !row.starts_with(':')))
        .map(|row| {
            let (index, _) = row.char_indices().find(|(index, _)| row[..*index].width() == column).unwrap();
            assert!(!row[index..].starts_with(' '), "{row:?}");
            &row[index..]
        })
        .collect::<String>();
    assert_eq!(usage, ":create [type]", "{small:#?}");
    assert_eq!(actual, description, "{small:#?}");
    key(&mut app, Key::Char('G'));
    let small_end = popup(&app, 40, 12);
    assert!(small_end.join("\n").contains(":q (:quit)"), "{small_end:#?}");
    let larger = popup(&app, 80, 24);
    assert!(larger.join("\n").contains(":q (:quit)"), "{larger:#?}");
    key(&mut app, Key::Char('G'));
    assert_eq!(popup(&app, 80, 24), larger);
    key(&mut app, Key::Down);
    assert_eq!(popup(&app, 80, 24), larger);
    let narrower = popup(&app, 40, 12);
    let (_, position) = interior(&narrower).last().unwrap().rsplit_once(' ').unwrap();
    assert!(!position.starts_with("1-"), "{narrower:#?}");
    key(&mut app, Key::Char('G'));
    assert_eq!(popup(&app, 40, 12), small_end);

    key(&mut app, Key::Tab);
    let keys_start = popup(&app, 40, 12);
    key(&mut app, Key::Char('G'));
    let keys_end = popup(&app, 40, 12);
    assert_ne!(keys_end, keys_start);
    key(&mut app, Key::Tab);
    assert_eq!(popup(&app, 40, 12), small_end);
    key(&mut app, Key::Tab);
    assert_eq!(popup(&app, 40, 12), keys_end);
}

#[test]
fn compact_help_footer_accounts_for_every_fixed_row() {
    let (_temp, mut app) = fixture(Lang::Ja, "");
    key(&mut app, Key::Char('6'));
    tui_command(&mut app, "help");
    let full = popup(&app, 38, 70);
    assert_eq!(interior(&full).last(), Some("Esc/q 閉じる"));
    let height = u16::try_from(full.len() - 1).unwrap();
    let short = popup(&app, 38, height);
    let footer = interior(&short).last().unwrap();
    assert!(
        footer.split_whitespace().any(|part| part.starts_with("1-") && part.contains('/')),
        "{short:#?}"
    );
    key(&mut app, Key::Char('G'));
    assert!(popup(&app, 38, height).join("\n").contains(":q (:quit)"));
}

#[test]
fn help_uses_dvorak_and_custom_movement_keys() {
    for (config, up, down, left, right) in [
        ("[tui]\nlayout = 'dvorak'\n", 't', 'h', 'd', 'n'),
        (
            "[tui]\nlayout = 'dvorak'\n[tui.keys]\nup = 'i'\ndown = 'y'\nleft = 'a'\nright = 'p'\n",
            'i',
            'y',
            'a',
            'p',
        ),
    ] {
        let (_temp, mut app) = fixture(Lang::En, config);
        key(&mut app, Key::Char('?'));
        key(&mut app, Key::Char(right));
        let first = popup(&app, 80, 24);
        let text = first.join("\n");
        assert!(
            text.contains("[Commands]") && text.contains(&format!("←→/{left}{right}")) && text.contains(&format!("↑↓/{up}{down}")),
            "{text}"
        );
        key(&mut app, Key::Char(down));
        assert_ne!(popup(&app, 80, 24), first);
        key(&mut app, Key::Char(up));
        assert_eq!(popup(&app, 80, 24), first);
        key(&mut app, Key::Char(left));
        assert!(popup(&app, 80, 24).join("\n").contains("[Keys]"));
    }
}

#[test]
fn settings_and_single_command_help_keep_their_notes_at_small_sizes() {
    let (_temp, mut app) = fixture(Lang::En, "");
    key(&mut app, Key::Char('6'));
    key(&mut app, Key::Char('?'));
    assert!(popup(&app, 80, 24).join("\n").contains("Saving an empty field"));
    key(&mut app, Key::Tab);
    let text = popup(&app, 80, 24).join("\n");
    assert!(
        text.contains("General") && text.contains(":set default-start/-due VALUE") && text.contains("edit selected destination"),
        "{text}"
    );
    key(&mut app, Key::Esc);
    tui_command(&mut app, "help create");
    let first = popup(&app, 40, 12);
    assert!(!first.join("\n").contains("[Commands]"));
    key(&mut app, Key::Tab);
    assert_eq!(popup(&app, 40, 12), first);
    key(&mut app, Key::Char('G'));
    let end = popup(&app, 40, 12).join("\n");
    let end = end.lines().map(|line| line.trim_matches('│').trim()).collect::<Vec<_>>().join(" ");
    assert!(end.contains("first matching point rule."), "{end}");
}

#[test]
fn cli_help_groups_every_subcommand_exactly_once_for_each_entry_point() {
    let groups = [
        ("Issues:", "create duplicate show edit transition transitions comment link unlink"),
        ("Find and report:", "tui list pick view stats render log"),
        ("Planning:", "sprint recur points"),
        ("Obsidian notes:", "notes open"),
        ("Project setup:", "project status priority workflow"),
        ("Data:", "import export restore backup snapshot doctor"),
        ("Ledgers and configuration:", "store sync config"),
    ];
    let mut clap = Cli::command();
    clap.build();
    let registered: BTreeSet<_> = clap.get_subcommands().map(|command| command.get_name()).collect();
    for (args, status, stderr) in [(&["--help"][..], 0, false), (&["-h"], 0, false), (&["help"], 0, false), (&[], 1, true)] {
        let output = Command::new(env!("CARGO_BIN_EXE_rs-tickets")).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(status), "{args:?}");
        let (help, empty) = if stderr {
            (output.stderr, output.stdout)
        } else {
            (output.stdout, output.stderr)
        };
        assert!(empty.is_empty(), "{args:?}");
        let help = String::from_utf8(help).unwrap();
        assert!(!help.contains('\u{1b}'), "{help}");
        let (commands, options) = help.split_once("\nOptions:\n").unwrap();
        // clap names the running file, which ends in .exe on Windows.
        let usage = format!("Usage: rs-tickets{} [OPTIONS] <COMMAND>", std::env::consts::EXE_SUFFIX);
        assert!(commands.contains(&usage), "{help}");
        assert!(options.contains("--lang <LANG>") && options.contains("--version"), "{help}");
        let mut lines = commands
            .lines()
            .skip_while(|line| *line != "Commands:")
            .skip(1)
            .filter(|line| !line.is_empty());
        let mut shown = BTreeSet::new();
        for (heading, names) in groups {
            assert_eq!(lines.next().map(str::trim), Some(heading), "{help}");
            for name in names.split_whitespace() {
                let row = lines.next().unwrap().trim();
                assert_eq!(row.split_whitespace().next(), Some(name), "{row}");
                assert!(shown.insert(name), "duplicate {name}");
                let about = clap.find_subcommand(name).unwrap().get_about().unwrap().to_string();
                assert!(row.strip_prefix(name).unwrap().trim_start() == about, "{row}");
            }
        }
        assert_eq!(lines.next().unwrap().split_whitespace().next(), Some("help"));
        assert!(shown.insert("help"));
        assert!(lines.next().is_none(), "{help}");
        assert_eq!(shown, registered);
    }

    let help = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_rs-tickets")).args(args).output().unwrap().stdout;
    let create = help(&["create", "--help"]);
    assert_eq!(create, help(&["help", "create"]));
    assert!(!String::from_utf8(create).unwrap().contains("Issues:"));
}
