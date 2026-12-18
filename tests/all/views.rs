use ratatui::Terminal;
use ratatui::backend::TestBackend;
use rusqlite::Connection;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use super::support::{create_project, error_json, issue_keys, json, run, run_at};
use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::{editor::NoopEditor, ui};
use rs_tickets::views::{ListFilter, ViewDefinition, view_jql};

fn save(db: &std::path::Path, name: &str, jql: &str) -> serde_json::Value {
    json(&run(db, &["view", "save", "--project", "DEMO", name, "--jql", jql]))
}

fn render(app: &App) -> String {
    let mut terminal = Terminal::new(TestBackend::new(110, 28)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    terminal.backend().buffer().content().iter().map(|cell| cell.symbol()).collect::<String>()
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
}

fn tui_fixture() -> (TempDir, std::path::PathBuf, App) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("DEMO", "Demo", "test").unwrap();
    store.rename_issue_type("DEMO", "Epic", "EPIC", "test").unwrap();
    store.add_issue_type("DEMO", "THEME", 1, Some(1), "test").unwrap();
    for (issue_type, summary, priority) in [("EPIC", "Epic root", "High"), ("THEME", "Theme root", "Low"), ("Task", "Task", "Highest")] {
        store
            .create_issue(
                CreateIssueInput {
                    project: "DEMO".to_owned(),
                    issue_type: issue_type.to_owned(),
                    summary: summary.to_owned(),
                    parent: None,
                    priority: Some(priority.to_owned()),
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
    drop(store);
    let app = App::open_with_editor(
        &db,
        Some("project = DEMO ORDER BY key ASC".to_owned()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    (temp, db, app)
}

#[test]
fn cli_views_save_list_show_and_list_view_compose_with_jql() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "Alpha",
            "--priority",
            "High",
        ],
    ));
    json(&run(
        &db,
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "Beta", "--priority", "Low"],
    ));

    let saved = save(&db, "high", "priority = High");
    assert_eq!(saved["schema"], "rs-tickets.view/v1");
    assert_eq!(saved["project"], "DEMO");
    assert_eq!(saved["name"], "high");
    assert_eq!(saved["definition"]["version"], 1);
    assert_eq!(saved["definition"]["query"], "priority = High");
    assert_eq!(saved["definition"]["filter"]["types"], serde_json::json!([]));

    let listed = json(&run(&db, &["view", "list", "--project", "DEMO"]));
    assert_eq!(listed["schema"], "rs-tickets.views/v1");
    assert_eq!(listed["views"][0]["name"], "high");
    assert!(listed["views"][0]["summary"].as_str().is_some_and(|value| value.contains("priority")));

    let shown = json(&run(&db, &["view", "show", "--project", "DEMO", "high"]));
    assert_eq!(shown["resulting_jql"], saved["resulting_jql"]);

    assert_eq!(issue_keys(&json(&run(&db, &["list", "--view", "high"]))), vec!["DEMO-1"]);
    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--view", "high", "--jql", "summary ~ Alpha"],))),
        vec!["DEMO-1"]
    );
    assert!(
        json(&run(&db, &["list", "--view", "high", "--jql", "summary ~ Beta"],))["issues"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        issue_keys(&json(&run(
            &db,
            &["list", "--view", "high", "--jql", "summary ~ Alpha ORDER BY key DESC",],
        ))),
        vec!["DEMO-1"]
    );
}

#[test]
fn view_name_without_project_must_be_unique() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    create_project(&db, "OTHER");
    save(&db, "same", "project = DEMO");
    json(&run(&db, &["view", "save", "--project", "OTHER", "same", "--jql", "project = OTHER"]));

    let error = error_json(&run(&db, &["list", "--view", "same"]), 1);
    assert_eq!(error["code"], "invalid");
    assert!(error["message"].as_str().unwrap().contains("--project"));
    assert!(run(&db, &["list", "--view", "same", "--project", "DEMO"]).status.success());
}

#[test]
fn overwrite_rename_and_delete_require_their_confirmations_and_persist() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");

    save(&db, "mine", "priority = High");
    let refused = run(&db, &["view", "save", "--project", "DEMO", "mine", "--jql", "priority = Low"]);
    assert_eq!(refused.status.code(), Some(1));
    assert_eq!(
        json(&run(&db, &["view", "show", "--project", "DEMO", "mine"]))["definition"]["query"],
        "priority = High"
    );
    json(&run(
        &db,
        &["view", "save", "--project", "DEMO", "mine", "--jql", "priority = Low", "--yes"],
    ));
    assert_eq!(
        json(&run(&db, &["view", "show", "--project", "DEMO", "mine"]))["definition"]["query"],
        "priority = Low"
    );

    json(&run(&db, &["view", "rename", "--project", "DEMO", "mine", "renamed"]));
    assert_eq!(json(&run(&db, &["view", "show", "--project", "DEMO", "renamed"]))["name"], "renamed");

    let preview = error_json(&run(&db, &["view", "delete", "--project", "DEMO", "renamed"]), 1);
    assert!(preview["message"].as_str().unwrap().contains("--yes"));
    assert_eq!(json(&run(&db, &["view", "show", "--project", "DEMO", "renamed"]))["name"], "renamed");
    let deleted = json(&run(&db, &["view", "delete", "--project", "DEMO", "renamed", "--yes"]));
    assert_eq!(deleted["deleted"], true);
    assert_eq!(
        error_json(&run(&db, &["view", "show", "--project", "DEMO", "renamed"]), 1)["code"],
        "not_found"
    );
}

#[test]
fn v3_migration_keeps_data_and_project_rename_cascades_to_views() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let connection = Connection::open(&db).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v1.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v2.sql")).unwrap();
    connection.execute_batch(include_str!("../../src/store/schema_v3.sql")).unwrap();
    connection.pragma_update(None, "user_version", 3).unwrap();
    connection
        .execute(
            "INSERT INTO projects(key, name, created_at) VALUES ('DEMO', 'Demo', '2026-12-02T03:04:05.678Z')",
            [],
        )
        .unwrap();
    drop(connection);

    save(&db, "mine", "project = DEMO");
    assert_eq!(
        Connection::open(&db)
            .unwrap()
            .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        7
    );
    json(&run_at(&db, "2026-12-03T04:05:06.789Z", &["project", "rename", "DEMO", "NEW", "--yes"]));
    assert_eq!(json(&run(&db, &["view", "show", "--project", "NEW", "mine"]))["project"], "NEW");
}

#[test]
fn tui_saves_reopens_and_applies_type_sort_and_backlog_view_matching_cli() {
    let (_temp, db, mut app) = tui_fixture();
    app.handle_key(Key::Char('f')).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Char(' ')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('o')).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('b')).unwrap();
    let before = app.visible_keys().into_iter().map(str::to_owned).collect::<Vec<_>>();

    super::support::tui_command(&mut app, "view save");
    type_text(&mut app, "roots");
    app.handle_key(Key::Enter).unwrap();
    assert!(render(&app).contains("View: roots"));
    drop(app);

    let mut reopened = App::open_with_editor(
        &db,
        Some("project = DEMO ORDER BY key ASC".to_owned()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    reopened.handle_key(Key::Char('v')).unwrap();
    assert!(render(&reopened).contains("roots"));
    reopened.handle_key(Key::Enter).unwrap();
    assert_eq!(reopened.visible_keys(), before.iter().map(String::as_str).collect::<Vec<_>>());
    assert!(render(&reopened).contains("View: roots"));

    let cli = issue_keys(&json(&run(&db, &["list", "--view", "roots", "--project", "DEMO"])));
    assert_eq!(cli, before);
    reopened.handle_key(Key::Char('x')).unwrap();
    assert!(render(&reopened).contains("View: roots*"));
}

#[test]
fn tui_overwrite_delete_confirmations_and_rename_change_persisted_views() {
    let (_temp, db, mut app) = tui_fixture();
    super::support::tui_command(&mut app, "view save");
    type_text(&mut app, "mine");
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('x')).unwrap();

    super::support::tui_command(&mut app, "view save");
    app.handle_key(Key::Enter).unwrap();
    assert!(render(&app).contains("Overwrite"));
    app.handle_key(Key::Char('n')).unwrap();
    assert!(Store::open(&db).unwrap().view("DEMO", "mine").unwrap().definition.show_done);
    super::support::tui_command(&mut app, "view save");
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('y')).unwrap();
    assert!(!Store::open(&db).unwrap().view("DEMO", "mine").unwrap().definition.show_done);

    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Char('r')).unwrap();
    type_text(&mut app, "renamed");
    app.handle_key(Key::Enter).unwrap();
    assert!(Store::open(&db).unwrap().view("DEMO", "renamed").is_ok());

    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Char('d')).unwrap();
    assert!(render(&app).contains("Delete"));
    app.handle_key(Key::Char('n')).unwrap();
    assert!(Store::open(&db).unwrap().view("DEMO", "renamed").is_ok());
    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Char('d')).unwrap();
    app.handle_key(Key::Char('y')).unwrap();
    assert!(Store::open(&db).unwrap().view("DEMO", "renamed").is_err());
}

#[test]
fn dvorak_saved_view_modal_keeps_d_as_delete() {
    let (temp, db, mut app) = tui_fixture();
    super::support::tui_command(&mut app, "view save");
    type_text(&mut app, "mine");
    app.handle_key(Key::Enter).unwrap();
    drop(app);

    std::fs::write(temp.path().join("config.toml"), "[tui]\nlayout = \"dvorak\"\n").unwrap();
    let mut app = App::open_with_editor(
        &db,
        Some("project = DEMO ORDER BY key ASC".to_owned()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Char('d')).unwrap();
    let confirmation = render(&app);
    assert!(confirmation.contains("Delete"), "{confirmation}");
}

#[test]
fn renamed_type_alias_resolves_and_removed_status_is_dropped_with_warning() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("DEMO", "Demo", "test").unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "DEMO".to_owned(),
                issue_type: "Epic".to_owned(),
                summary: "Aliased type".to_owned(),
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
    store.add_status("DEMO", "Review", "indeterminate", false, None, "test").unwrap();
    let mut type_filter = ListFilter::default();
    type_filter.issue_types.insert("Epic".to_owned());
    let type_view = ViewDefinition {
        version: 1,
        query: Some("project = DEMO".to_owned()),
        filter: type_filter,
        sort: None,
        show_done: true,
        backlog: false,
    };
    store.save_view("DEMO", "old type", &type_view, false, "test").unwrap();
    let mut status_filter = ListFilter::default();
    status_filter.statuses.insert("Review".to_owned());
    let status_view = ViewDefinition {
        filter: status_filter,
        ..type_view.clone()
    };
    store.save_view("DEMO", "old status", &status_view, false, "test").unwrap();
    store.rename_issue_type("DEMO", "Epic", "Initiative", "test").unwrap();
    drop(store);
    Connection::open(&db)
        .unwrap()
        .execute("DELETE FROM statuses WHERE project_key = 'DEMO' AND name = 'Review'", [])
        .unwrap();

    assert_eq!(
        issue_keys(&json(&run(&db, &["list", "--view", "old type", "--project", "DEMO"]))),
        vec![issue.key]
    );
    let output = run(&db, &["list", "--view", "old status", "--project", "DEMO"]);
    assert!(output.status.success());
    assert!(String::from_utf8(output.stderr).unwrap().contains("unknown status Review"));

    let mut app = App::open_with_editor(
        &db,
        Some("project = DEMO".to_owned()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.status_message().is_some_and(|message| message.contains("unknown status Review")));
}

#[test]
fn view_jql_omits_done_exclusion_only_for_resolved_done_statuses() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("DEMO", "Demo", "test").unwrap();
    store.add_status("DEMO", "Released", "done", false, None, "test").unwrap();
    store.add_status("DEMO", "Review", "indeterminate", false, None, "test").unwrap();
    let today = rs_tickets::clock::today().unwrap();

    let definition = |status: &str| {
        let mut filter = ListFilter::default();
        filter.statuses.insert(status.to_owned());
        ViewDefinition {
            version: 1,
            query: None,
            filter,
            sort: None,
            show_done: false,
            backlog: false,
        }
    };

    let released = view_jql(&store, "DEMO", &definition("Released"), None, today).unwrap();
    assert!(!released.jql.contains("statusCategory != Done"), "{}", released.jql);
    assert!(released.jql.contains("status in (\"Released\")"), "{}", released.jql);

    let review = view_jql(&store, "DEMO", &definition("Review"), None, today).unwrap();
    assert!(review.jql.contains("statusCategory != Done"), "{}", review.jql);
}

#[test]
fn tui_saved_view_done_status_filter_survives_effective_query_rebuild() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("DEMO", "Demo", "test").unwrap();
    store.add_status("DEMO", "Released", "done", false, None, "test").unwrap();
    store.allow_transition("DEMO", Some("To Do"), "Released", None, "test").unwrap();
    let issue = store
        .create_issue(
            CreateIssueInput {
                project: "DEMO".to_owned(),
                issue_type: "Task".to_owned(),
                summary: "Released issue".to_owned(),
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
    store.transition_issue(&issue.key, "Released", Some(issue.version), "test").unwrap();
    let mut filter = ListFilter::default();
    filter.statuses.insert("Released".to_owned());
    store
        .save_view(
            "DEMO",
            "released",
            &ViewDefinition {
                version: 1,
                query: None,
                filter,
                sort: None,
                show_done: false,
                backlog: false,
            },
            false,
            "test",
        )
        .unwrap();
    drop(store);

    let mut app = App::open_with_editor(
        &db,
        Some("project = DEMO AND statusCategory != Done ORDER BY key ASC".to_owned()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('v')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.query().contains("statusCategory != Done"));
    assert_eq!(app.visible_keys(), vec!["DEMO-1"]);

    app.handle_key(Key::Char('o')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.query().contains("statusCategory != Done"));
    assert_eq!(app.visible_keys(), vec!["DEMO-1"]);
}

#[test]
fn snapshot_contains_saved_views_with_resulting_jql() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    save(&db, "mine", "priority = High");

    let snapshot = json(&run(&db, &["snapshot", "--out", temp.path().join("snapshot.json").to_str().unwrap()]));
    assert_eq!(snapshot["views"][0]["project"], "DEMO");
    assert_eq!(snapshot["views"][0]["name"], "mine");
    assert!(snapshot["views"][0]["jql"].as_str().unwrap().contains("priority = High"));
}
