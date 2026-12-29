use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use rs_tickets::config::{self, ObsidianConfig};
use rs_tickets::i18n::Lang;
use rs_tickets::markdown::notes::{extract_note_links, extract_openable_note_links};
use rs_tickets::obsidian::{NoteSource, notes_for_issue};
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use rs_tickets::tui::ui;
use term_graphics::graphics::GraphicsPreference;

use super::support::{json, run};

#[test]
fn description_links_keep_original_uri_and_encode_wikilinks_without_changing_note_links() {
    let description = "obsidian://open?vault=Other&file=Folder%2FExisting%20Note\n[[Folder/日本 語]]";
    assert_eq!(extract_note_links(description), vec!["Folder/Existing Note", "Folder/日本 語"]);

    let links = extract_openable_note_links(description, Some("My Vault"));
    assert_eq!(links[0].label, "Folder/Existing Note");
    assert_eq!(links[0].uri.as_deref(), Some("obsidian://open?vault=Other&file=Folder%2FExisting%20Note"));
    assert_eq!(
        links[1].uri.as_deref(),
        Some("obsidian://open?vault=My%20Vault&file=Folder/%E6%97%A5%E6%9C%AC%20%E8%AA%9E")
    );

    let without_vault = extract_openable_note_links("[[Folder/Note]]", None);
    assert_eq!(without_vault[0].label, "Folder/Note");
    assert_eq!(without_vault[0].uri, None);
}

#[test]
fn frontmatter_scan_accepts_list_scalar_and_inline_list_aliases_excludes_and_deduplicates() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let vault = temp.path().join("MyVault");
    fs::create_dir_all(vault.join("Folder")).unwrap();
    fs::create_dir_all(vault.join(".obsidian")).unwrap();
    fs::create_dir_all(vault.join(".git/objects")).unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let old_key = store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: "Task".into(),
                summary: "Obsidian target".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: "[[Folder/Same]]".into(),
            },
            "test",
        )
        .unwrap()
        .key;
    store.rename_project("MYTASK", "TASK", None, "test").unwrap();
    let key = old_key.replacen("MYTASK", "TASK", 1);

    fs::write(vault.join("One.md"), "---\ntickets:\n  - MYTASK-1\n---\n").unwrap();
    fs::write(vault.join("Two.md"), "---\ntickets: TASK-1\n---\n").unwrap();
    fs::write(vault.join("Three.md"), "---\ntickets: [OTHER-9, TASK-1]\n---\n").unwrap();
    fs::write(vault.join("Folder/Same.md"), "---\ntickets: TASK-1\n---\n").unwrap();
    fs::write(vault.join(".obsidian/Hidden.md"), "---\ntickets: TASK-1\n---\n").unwrap();
    fs::write(vault.join(".git/objects/AlsoHidden.md"), "---\ntickets: TASK-1\n---\n").unwrap();

    let settings = ObsidianConfig {
        vault_name: Some("MyVault".into()),
        vault_path: Some(vault.display().to_string()),
        ..ObsidianConfig::default()
    };
    let notes = notes_for_issue(&store, &settings, &key).unwrap();
    assert_eq!(
        notes.iter().map(|note| note.path.as_str()).collect::<Vec<_>>(),
        ["Folder/Same", "One", "Three", "Two"]
    );
    assert_eq!(notes[0].source, NoteSource::Description);
    assert!(notes[1..].iter().all(|note| note.source == NoteSource::Frontmatter));
}

#[test]
fn notes_json_and_open_print_use_configured_vault() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let vault = temp.path().join("MyVault");
    fs::create_dir(&vault).unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    let key = store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
                issue_type: "Task".into(),
                summary: "CLI target".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: "[[Folder/CLI Note]]".into(),
            },
            "test",
        )
        .unwrap()
        .key;
    let mut loaded = config::load(&db).unwrap();
    loaded.obsidian.vault_name = Some("MyVault".into());
    loaded.obsidian.vault_path = Some(vault.display().to_string());
    config::save(&db, &loaded).unwrap();
    drop(store);

    let value = json(&run(&db, &["notes", &key]));
    assert_eq!(value["key"], key);
    assert_eq!(value["notes"][0]["source"], "description");
    let printed = super::support::text(&run(&db, &["open", &key, "--print"]));
    assert_eq!(printed.trim(), "obsidian://open?vault=MyVault&file=Folder/CLI%20Note");
}

#[test]
fn open_returns_exit_one_when_no_note_exists() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    let key = store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
                issue_type: "Task".into(),
                summary: "No notes".into(),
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
        .unwrap()
        .key;
    drop(store);
    let output = run(&db, &["open", &key, "--print"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("no notes"));
}

#[test]
fn notes_with_no_matches_are_empty_json_and_localized_human_message() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    let key = store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
                issue_type: "Task".into(),
                summary: "No linked note".into(),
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
        .unwrap()
        .key;
    drop(store);

    let value = json(&run(&db, &["notes", &key]));
    assert_eq!(value["notes"], serde_json::json!([]));
    let english = super::support::text(&super::support::run_human(&db, "en", &["notes", &key]));
    let japanese = super::support::text(&super::support::run_human(&db, "ja", &["notes", &key]));
    assert_eq!(english, "No notes\n");
    assert_eq!(japanese, "ノートがありません\n");
}

#[test]
fn detail_renders_linked_notes_with_source() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
                issue_type: "Task".into(),
                summary: "TUI notes".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: "[[Design/Architecture]]".into(),
            },
            "test",
        )
        .unwrap();
    let mut configured = config::load(&db).unwrap();
    configured.obsidian.vault_name = Some("MyVault".into());
    config::save(&db, &configured).unwrap();
    drop(store);
    let mut app = App::open_with_editor(
        &db,
        Some("project = TASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Enter).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    let rendered = (0..30)
        .map(|y| (0..100).map(|x| terminal.backend().buffer()[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(rendered.contains("Notes"), "{rendered}");
    assert!(rendered.contains("Architecture"), "{rendered}");
    assert!(rendered.contains("description"), "{rendered}");
}

#[test]
fn tui_builds_vault_index_in_background_and_keeps_description_notes_available() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let vault = temp.path().join("MyVault");
    fs::create_dir(&vault).unwrap();
    let mut store = Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    let key = store
        .create_issue(
            CreateIssueInput {
                project: "TASK".into(),
                issue_type: "Task".into(),
                summary: "Background index".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: "[[Immediate/Description]]".into(),
            },
            "test",
        )
        .unwrap()
        .key;
    for index in 0..3_000 {
        let body = if index == 0 {
            format!("---\ntickets: {key}\n---\n")
        } else {
            "plain note\n".to_owned()
        };
        fs::write(vault.join(format!("note-{index:04}.md")), body).unwrap();
    }
    let mut configured = config::load(&db).unwrap();
    configured.obsidian.vault_name = Some("MyVault".into());
    configured.obsidian.vault_path = Some(vault.display().to_string());
    config::save(&db, &configured).unwrap();
    drop(store);

    let started = Instant::now();
    let mut app = App::open_with_editor(
        &db,
        Some("project = TASK".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    assert!(started.elapsed() < Duration::from_secs(1), "TUI startup blocked on vault scan");
    assert!(app.note_index_in_progress());
    app.handle_key(Key::Enter).unwrap();
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    let first = (0..30)
        .map(|y| (0..100).map(|x| terminal.backend().buffer()[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(first.contains("Description"), "{first}");
    assert_eq!(app.status_message(), Some("Building note index…"));

    let deadline = Instant::now() + Duration::from_secs(10);
    while app.note_index_in_progress() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        app.refresh_if_due(Instant::now()).unwrap();
    }
    assert!(!app.note_index_in_progress(), "background index did not finish");
    terminal.draw(|frame| ui::draw(frame, &app)).unwrap();
    let finished = (0..30)
        .map(|y| (0..100).map(|x| terminal.backend().buffer()[(x, y)].symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(finished.contains("note-0000"), "{finished}");

    let refresh_started = Instant::now();
    app.handle_key(Key::Char('r')).unwrap();
    assert!(refresh_started.elapsed() < Duration::from_secs(1), "TUI refresh blocked on vault scan");
    assert!(app.note_index_in_progress());
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.note_index_in_progress() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        app.refresh_if_due(Instant::now()).unwrap();
    }
    assert!(!app.note_index_in_progress(), "background refresh did not finish");
}

#[test]
#[cfg(unix)]
fn rs_tickets_opener_receives_uri_as_one_argument() {
    let _lock = super::support::environment_lock();
    let temp = tempfile::tempdir().unwrap();
    let script = temp.path().join("opener");
    let captured = temp.path().join("captured.txt");
    fs::write(&script, format!("#!/bin/sh\nprintf '%s' \"$1\" > '{}'\n", captured.display())).unwrap();
    let mut permissions = fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&script, permissions).unwrap();
    unsafe { std::env::set_var("RS_TICKETS_OPENER", &script) };
    rs_tickets::obsidian::open_uri("obsidian://open?vault=My%20Vault&file=One", None).unwrap();
    unsafe { std::env::remove_var("RS_TICKETS_OPENER") };
    // The shell creates the file before printf fills it, so wait for the content, not the file.
    let mut received = String::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while received.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
        received = fs::read_to_string(&captured).unwrap_or_default();
    }
    assert_eq!(received, "obsidian://open?vault=My%20Vault&file=One");
}

#[test]
fn markdown_link_parenthesis_is_not_part_of_the_uri() {
    let links = rs_tickets::markdown::notes::extract_openable_note_links(
        "See [plan](obsidian://open?vault=Demo&file=Plans%2FRoadmap.md). Also obsidian://open?vault=Demo&file=A%20(draft), done",
        Some("Demo"),
    );
    let uris: Vec<_> = links.iter().filter_map(|link| link.uri.clone()).collect();
    assert_eq!(
        uris,
        vec![
            "obsidian://open?vault=Demo&file=Plans%2FRoadmap.md".to_owned(),
            "obsidian://open?vault=Demo&file=A%20(draft)".to_owned(),
        ]
    );
}

#[test]
fn opener_refuses_uris_that_are_not_plain_obsidian_uris() {
    use rs_tickets::obsidian::validate_uri;
    assert!(validate_uri("obsidian://open?vault=Demo&file=Plans%2FRoadmap").is_ok());
    for bad in [
        "https://example.com",
        "-a Calculator",
        "obsidian://open?vault=Demo&file=x\" & calc",
        "obsidian://open?vault=Demo&file=a b",
        "obsidian://open?vault=Demo&file=a\nb",
    ] {
        assert!(validate_uri(bad).is_err(), "{bad:?} should be refused");
    }
}
