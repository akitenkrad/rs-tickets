use std::collections::BTreeSet;

use chrono::NaiveDate;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use rs_tickets::tui::ui;
use rs_tickets::views::{ListFilter, ViewDefinition, view_jql};
use rusqlite::Connection;
use serde_json::{Value, json as json_value};
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use super::support::{error_json, json, run};
use super::sync_p3_git::{Machine, Remote};

fn priority_names(value: &Value) -> Vec<&str> {
    value["priorities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|priority| priority["name"].as_str().unwrap())
        .collect()
}

fn create_project(db: &std::path::Path) {
    json(&run(db, &["project", "create", "DEMO", "--name", "Demo"]));
}

#[test]
fn saved_view_priority_filters_are_canonicalized_and_drop_unknown_names() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db);
    json(&run(&db, &["priority", "add", "DEMO", "OPTIONAL"]));

    let definition = ViewDefinition {
        version: 1,
        query: None,
        filter: ListFilter {
            priorities: BTreeSet::from(["optional".to_owned(), "missing".to_owned()]),
            ..ListFilter::default()
        },
        sort: None,
        show_done: true,
        backlog: false,
    };
    let store = Store::open(&db).unwrap();
    let resolved = view_jql(&store, "DEMO", &definition, None, NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()).unwrap();

    assert_eq!(resolved.filter.priorities, BTreeSet::from(["OPTIONAL".to_owned()]));
    assert_eq!(resolved.warnings, ["view dropped unknown priority missing"]);
}

#[test]
fn priority_list_on_a_new_project_has_the_legacy_five() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db);

    let listed = json(&run(&db, &["priority", "list", "DEMO"]));
    assert_eq!(listed["schema"], "rs-tickets.priorities/v1");
    assert_eq!(listed["project"], "DEMO");
    assert_eq!(priority_names(&listed), ["Highest", "High", "Medium", "Low", "Lowest"]);
    assert_eq!(json(&run(&db, &["project", "show", "DEMO"]))["priorities"], listed["priorities"]);
}

#[test]
fn priority_add_move_remove_changes_order_and_query_order() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db);

    json(&run(&db, &["priority", "add", "DEMO", "Urgent", "--position", "1"]));
    json(&run(&db, &["priority", "move", "DEMO", "Lowest", "0"]));
    json(&run(&db, &["priority", "remove", "DEMO", "Medium"]));
    let listed = json(&run(&db, &["priority", "list", "DEMO"]));
    assert_eq!(priority_names(&listed), ["Lowest", "Highest", "Urgent", "High", "Low"]);

    for (summary, priority) in [("lowest", "Lowest"), ("urgent", "Urgent"), ("high", "High")] {
        json(&run(
            &db,
            &[
                "create",
                "--project",
                "DEMO",
                "--type",
                "Task",
                "--summary",
                summary,
                "--priority",
                priority,
            ],
        ));
    }
    let ordered = json(&run(&db, &["list", "--jql", "project = DEMO ORDER BY priority DESC"]));
    let summaries: Vec<_> = ordered["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["summary"].as_str().unwrap())
        .collect();
    assert_eq!(summaries, ["lowest", "urgent", "high"]);
}

#[test]
fn custom_priorities_are_canonicalized_and_queries_accept_japanese_names() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db);
    for name in ["Highest", "High", "Medium", "Low", "Lowest"] {
        json(&run(&db, &["priority", "remove", "DEMO", name]));
    }
    json(&run(&db, &["priority", "add", "DEMO", "必ずやる"]));
    json(&run(&db, &["priority", "add", "DEMO", "できればやる"]));
    json(&run(&db, &["priority", "add", "DEMO", "OPTIONAL"]));

    let must = json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "must",
            "--priority",
            "必ずやる",
        ],
    ));
    let optional = json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "optional",
            "--priority",
            "optional",
        ],
    ));
    assert_eq!(optional["priority"], "OPTIONAL");

    let edited = json(&run(&db, &["edit", must["key"].as_str().unwrap(), "--priority", "できればやる"]));
    assert_eq!(edited["priority"], "できればやる");
    let rejected = error_json(&run(&db, &["edit", must["key"].as_str().unwrap(), "--priority", "Medium"]), 1);
    let message = rejected["message"].as_str().unwrap();
    assert!(message.contains("必ずやる") && message.contains("できればやる") && message.contains("OPTIONAL"));

    let matching = json(&run(&db, &["list", "--jql", "priority = できればやる"]));
    assert_eq!(matching["issues"].as_array().unwrap().len(), 1);
    let empty = json(&run(&db, &["list", "--jql", "priority IS EMPTY"]));
    assert!(empty["issues"].as_array().unwrap().is_empty());
}

#[test]
fn priority_remove_clear_requires_yes_and_reports_affected_values() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db);
    let issue = json(&run(
        &db,
        &[
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "task",
            "--priority",
            "Medium",
        ],
    ));
    json(&run(
        &db,
        &[
            "recur",
            "add",
            "--project",
            "DEMO",
            "daily",
            "--summary",
            "daily",
            "--type",
            "Task",
            "--priority",
            "Medium",
            "--every",
            "daily",
            "--from",
            "2026-12-12",
        ],
    ));

    let refused = error_json(&run(&db, &["priority", "remove", "DEMO", "Medium"]), 1);
    assert!(refused["message"].as_str().unwrap().contains("1 issue"));
    let preview = error_json(&run(&db, &["priority", "remove", "DEMO", "Medium", "--clear"]), 1);
    let message = preview["message"].as_str().unwrap();
    assert!(message.contains("1 issue"), "{message}");
    assert!(message.contains("1 recurring template"), "{message}");
    assert!(message.contains("Re-run with --yes"), "{message}");
    assert!(priority_names(&json(&run(&db, &["priority", "list", "DEMO"]))).contains(&"Medium"));
    assert_eq!(
        json(&run(&db, &["show", issue["key"].as_str().unwrap()]))["priority"],
        json_value!("Medium")
    );

    let removed = json(&run(&db, &["priority", "remove", "DEMO", "Medium", "--clear", "--yes"]));
    assert!(!priority_names(&removed).contains(&"Medium"));
    assert!(json(&run(&db, &["show", issue["key"].as_str().unwrap()]))["priority"].is_null());
    assert!(json(&run(&db, &["recur", "show", "--project", "DEMO", "daily"]))["rule"]["priority"].is_null());
}

#[test]
fn migration_from_v6_keeps_priority_values_and_fills_legacy_lists() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let connection = Connection::open(&db).unwrap();
    for schema in [
        include_str!("../../src/store/schema_v1.sql"),
        include_str!("../../src/store/schema_v2.sql"),
        include_str!("../../src/store/schema_v3.sql"),
        include_str!("../../src/store/schema_v4.sql"),
        include_str!("../../src/store/schema_v5.sql"),
        include_str!("../../src/store/schema_v6.sql"),
    ] {
        connection.execute_batch(schema).unwrap();
    }
    connection.pragma_update(None, "user_version", 6).unwrap();
    connection
        .execute_batch(
            "INSERT INTO projects(key,name,created_at,uid) VALUES ('DEMO','Demo','2026-12-01T00:00:00.000Z','01ARZ3NDEKTSV4RRFFQ69G5FAV');
             INSERT INTO issue_types(project_key,name,hierarchy,position) VALUES ('DEMO','Task',0,0);
             INSERT INTO statuses(project_key,name,category,position) VALUES ('DEMO','Open','new',0);
             INSERT INTO issues(key,project_key,seq,issue_type,summary,status,priority,created_at,updated_at,uid)
             VALUES ('DEMO-1','DEMO',1,'Task','Kept','Open','Medium','2026-12-01T00:00:00.000Z','2026-12-01T00:00:00.000Z','01ARZ3NDEKTSV4RRFFQ69G5FAW');",
        )
        .unwrap();
    drop(connection);

    drop(Store::open(&db).unwrap());
    let connection = Connection::open(&db).unwrap();
    assert_eq!(connection.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap(), 7);
    assert_eq!(
        connection
            .query_row("SELECT priority FROM issues WHERE key='DEMO-1'", [], |row| row.get::<_, String>(0))
            .unwrap(),
        "Medium"
    );
    let priorities = connection
        .prepare("SELECT name FROM priorities WHERE project_key='DEMO' ORDER BY position")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(priorities, ["Highest", "High", "Medium", "Low", "Lowest"]);
}

#[test]
fn tui_renders_a_wide_priority_at_80_columns_and_properties_use_the_project_list() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("DEMO", "Demo", "test").unwrap();
    for name in ["Highest", "High", "Medium", "Low", "Lowest"] {
        store.remove_priority("DEMO", name, false, "test").unwrap();
    }
    store.add_priority("DEMO", "必ずやる", None, "test").unwrap();
    store.add_priority("DEMO", "できればやる", None, "test").unwrap();
    store
        .create_issue(
            CreateIssueInput {
                project: "DEMO".to_owned(),
                issue_type: "Task".to_owned(),
                summary: "wide priority row".to_owned(),
                parent: None,
                priority: Some("できればやる".to_owned()),
                start: None,
                due: None,
                points: None,
                labels: Vec::new(),
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    drop(store);

    let mut app = App::open_with_editor(
        &db,
        Some("key = DEMO-1".to_owned()),
        GraphicsPreference::Off,
        rs_tickets::i18n::Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    let render = |app: &App| {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| ui::draw(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..24)
            .map(|y| {
                let mut line = String::new();
                let mut skip = 0;
                for x in 0..80 {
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
    };
    let list = render(&app);
    assert!(list.contains("wide pr"), "{list}");
    assert!(list.contains("できればやる"), "{list}");

    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_detail());
    super::support::tui_command(&mut app, "prop");
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    let properties = render(&app);
    assert!(properties.contains("必ずやる"), "{properties}");
    assert!(properties.contains("できればやる"), "{properties}");
}

#[test]
fn replicas_converge_when_one_removes_a_priority_while_another_assigns_it() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    let b = Machine::new(&remote);
    a.init("personal", Some(&remote));
    a.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    for name in ["Highest", "High", "Medium", "Low", "Lowest"] {
        a.ok("personal", &["priority", "remove", "DEMO", name]);
    }
    a.ok("personal", &["priority", "add", "DEMO", "必ずやる"]);
    a.ok("personal", &["priority", "add", "DEMO", "できればやる"]);
    a.ok("personal", &["create", "--project", "DEMO", "--type", "Task", "--summary", "concurrent"]);
    a.sync("personal");
    b.clone_from("personal", &remote);

    a.ok("personal", &["priority", "remove", "DEMO", "できればやる"]);
    b.ok("personal", &["edit", "DEMO-1", "--priority", "できればやる"]);
    a.sync("personal");
    b.sync("personal");
    a.sync("personal");

    for machine in [&a, &b] {
        machine.assert_verified("personal");
        assert_eq!(machine.ok("personal", &["show", "DEMO-1"])["priority"], "できればやる");
    }
    assert_eq!(a.canonical("personal"), b.canonical("personal"));
}
