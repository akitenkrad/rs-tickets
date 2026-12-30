use std::path::Path;

use tempfile::TempDir;

use rs_tickets::i18n::Lang;
use rs_tickets::tui::{
    app::{App, Key},
    editor::NoopEditor,
};
use serde_json::Value;
use term_graphics::graphics::GraphicsPreference;

use crate::support::{create_project, error_json, json, run, run_human, run_with_stdin, text, tui_command};
use crate::sync_p3_git::{Machine, Remote};

#[test]
fn rules_apply_to_create_and_preserve_explicit_points() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "PROJ");
    std::fs::write(
        temp.path().join("config.toml"),
        "[[points.rules]]\nparent = 'PROJ-999'\npoints = 77\n\
[[points.rules]]\nsummary = 'W.*'\npoints = 6\n\
[[points.rules]]\ntype = 'task'\nsummary = 'Weekly'\npoints = 8\n",
    )
    .unwrap();
    let create = ["create", "--project", "PROJ", "--type", "tAsK", "--summary", "WEEKLY report"];
    assert_eq!(json(&run(&db, &create))["story_points"], 8.0);
    assert_eq!(self::create(&db, "Task", "W.*", &[])["story_points"], 6.0);
    assert_eq!(json(&run(&db, &[create.as_slice(), &["--points", "0"]].concat()))["story_points"], 0.0);
}

#[test]
fn creating_a_child_updates_the_parent() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "PROJ");
    std::fs::write(temp.path().join("config.toml"), "[points]\nsum_children = true\n").unwrap();
    run(&db, &["create", "--project", "PROJ", "--type", "Task", "--summary", "Parent"]);
    run(
        &db,
        &[
            "create",
            "--project",
            "PROJ",
            "--type",
            "Subtask",
            "--summary",
            "Child",
            "--parent",
            "PROJ-1",
            "--points",
            "3",
        ],
    );
    let parent = json(&run(&db, &["show", "PROJ-1", "--history"]));
    assert_eq!(parent["story_points"], 3.0);
    assert_eq!(parent["version"], 2);
    let copy = json(&run(&db, &["duplicate", "PROJ-2"]));
    assert_eq!(copy["story_points"], 3.0);
    assert_eq!(show(&db, "PROJ-1")["story_points"], 6.0);
}

fn fixture() -> (TempDir, std::path::PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "PROJ");
    (temp, db)
}

fn create(db: &Path, kind: &str, summary: &str, extra: &[&str]) -> Value {
    json(&run(
        db,
        &[&["create", "--project", "PROJ", "--type", kind, "--summary", summary], extra].concat(),
    ))
}

fn show(db: &Path, key: &str) -> Value {
    json(&run(db, &["show", key, "--history"]))
}

fn subtask(db: &Path, parent: &str, points: &str) -> Value {
    create(db, "Subtask", "Child", &["--parent", parent, "--points", points])
}

fn edit(db: &Path, key: &str, args: &[&str]) -> Value {
    json(&run(db, &[&["edit", key], args].concat()))
}

#[test]
fn list_and_edit_rules_preserves_comments_and_reports_bad_entries() {
    let (temp, db) = fixture();
    let path = temp.path().join("config.toml");
    let config = "\
# settings\n[points]\nsum_children = false # keep this\n\
[[points.rules]]\nparent = 7\npoints = 1\n\
[[points.rules]]\nsummary = 'x'\n\
[[points.rules]]\ntype = 'Task'\npoints = -1\n\
[[points.rules]]\npoints = 2\n\
[[points.rules]]\ntype = 'Task'\npoints = 'wrong'\n\
[[points.rules]]\nsummary = 'Weekly' # keep this too\npoints = 3\n";
    std::fs::write(&path, config).unwrap();

    let report = json(&run(&db, &["points", "rules"]));
    assert_eq!(report["schema"], "rs-tickets.points-rules/v1");
    let rows = report["rules"].as_array().unwrap();
    assert_eq!(rows.len(), 6);
    for (index, message) in ["parent", "required", "non-negative", "at least one", "finite"].iter().enumerate() {
        assert_eq!(rows[index]["number"], index + 1);
        assert!(rows[index]["reason"].as_str().unwrap().contains(message), "{:?}", rows[index]);
    }
    assert!(rows[5]["reason"].is_null());
    assert_eq!(create(&db, "Task", "Weekly", &[])["story_points"], 3.0);

    for args in [
        &["--points", "8"][..],
        &["--parent", "PROJ-999", "--points", "8"],
        &["--type", "Missing", "--points", "8"],
        &["--type", "Task", "--points", "-8"],
    ] {
        assert!(!run(&db, &[&["points", "rules", "add"], args].concat()).status.success());
    }
    let added = json(&run(&db, &["points", "rules", "add", "--type", "タスク", "--points", "8"]));
    assert_eq!(added["rules"][6]["points"], 8.0);
    for _ in 0..5 {
        json(&run(&db, &["points", "rules", "remove", "1"]));
    }
    assert_eq!(create(&db, "TASK", "Other", &[])["story_points"], 8.0);
    let before_save = std::fs::read_to_string(&path).unwrap();
    assert!(before_save.contains("sum_children = false # keep this"));
    assert!(before_save.contains("'Weekly' # keep this too"));
    assert!(before_save.contains("# settings"));
    let config = rs_tickets::config::load(&db).unwrap();
    rs_tickets::config::save(&db, &config).unwrap();
    let after = json(&run(&db, &["points", "rules"]));
    assert_eq!(after["rules"].as_array().unwrap().len(), 2);
    let after_save = std::fs::read_to_string(&path).unwrap();
    assert!(after_save.contains("sum_children = false # keep this"));
    assert!(after_save.contains("'Weekly' # keep this too"));
}

#[test]
fn parent_alias_and_type_alias_match_and_rules_run_before_required_field_checks() {
    let (_temp, db) = fixture();
    create(&db, "Task", "First parent", &[]);
    create(&db, "Bug", "Second parent", &[]);
    json(&run(
        &db,
        &[
            "points",
            "rules",
            "add",
            "--parent",
            "PROJ-1",
            "--type",
            "sub-task",
            "--summary",
            "Weekly",
            "--points",
            "8",
        ],
    ));
    json(&run(&db, &["points", "rules", "add", "--parent", "PROJ-1", "--points", "7"]));
    json(&run(&db, &["project", "rename", "PROJ", "DEMO", "--yes"]));
    json(&run(&db, &["project", "require", "DEMO", "--type", "SUBTASK", "--field", "story_points"]));

    let create = ["create", "--project", "DEMO", "--type", "Subtask"];
    let matches = [&create[..], &["--parent", "DEMO-1", "--summary", "WEEKLY"]].concat();
    let first = json(&run(&db, &matches));
    assert_eq!(first["story_points"], 8.0);
    let human = text(&run_human(&db, "ja", &matches));
    assert!(human.contains("規則で Point を 8 にした"), "{human}");
    assert_eq!(
        json(&run(&db, &[&create[..], &["--parent", "DEMO-1", "--summary", "Other"]].concat()))["story_points"],
        7.0
    );
    let result = run(&db, &[&create[..], &["--parent", "DEMO-2", "--summary", "Weekly"]].concat());
    assert_eq!(error_json(&result, 1)["code"], "missing_fields");
}

#[test]
fn duplicate_only_defaults_an_unestimated_source() {
    let (temp, db) = fixture();
    create(&db, "Task", "Missing points", &[]);
    create(&db, "Task", "Has points", &["--points", "0"]);
    std::fs::write(temp.path().join("config.toml"), "[[points.rules]]\ntype='Task'\npoints=8\n").unwrap();
    json(&run(&db, &["project", "require", "PROJ", "--type", "Task", "--field", "story_points"]));
    assert_eq!(json(&run(&db, &["duplicate", "PROJ-1"]))["story_points"], 8.0);
    assert_eq!(json(&run(&db, &["duplicate", "PROJ-2"]))["story_points"], 0.0);
    assert!(show(&db, "PROJ-1")["story_points"].is_null());
}

#[test]
fn file_import_defaults_children_and_writes_the_batch_total_once() {
    let (temp, db) = fixture();
    std::fs::write(
        temp.path().join("config.toml"),
        "[points]\nsum_children=true\n[[points.rules]]\nsummary='Weekly'\npoints=8\n",
    )
    .unwrap();
    json(&run(&db, &["project", "require", "PROJ", "--type", "Subtask", "--field", "story_points"]));
    let content = r#"[
        {"ref":"parent", "summary":"Parent"},
        {"parent_ref":"parent", "summary":"Weekly one"},
        {"parent_ref":"parent", "summary":"Weekly two", "points":2},
        {"parent_ref":"parent", "summary":"Weekly three"}
    ]"#;
    let args = ["import", "file", "-", "--format", "json", "--project", "PROJ"];
    let dry = json(&run_with_stdin(&db, &[args.as_slice(), &["--dry-run"]].concat(), content));
    assert_eq!(dry["created"][1]["rule_points"], 8.0);
    assert!(!dry["created"][2].as_object().unwrap().contains_key("rule_points"));
    assert_eq!(json(&run(&db, &["list"]))["issues"], serde_json::json!([]));

    let imported = json(&run_with_stdin(&db, &args, content));
    assert_eq!(dry["created"], imported["created"]);
    assert_eq!(show(&db, "PROJ-2")["story_points"], 8.0);
    assert_eq!(show(&db, "PROJ-3")["story_points"], 2.0);
    let parent = show(&db, "PROJ-1");
    assert_eq!(parent["story_points"], 18.0);
    assert_eq!(parent["version"], 2);
    assert_eq!(
        parent["history"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["field"] == "story_points")
            .count(),
        1
    );
}

#[test]
fn recurring_generation_uses_rendered_summary_and_preserves_definition_points() {
    let (temp, db) = fixture();
    create(&db, "Task", "Parent", &[]);
    std::fs::write(
        temp.path().join("config.toml"),
        "\
[points]\nsum_children=true\n\
[[points.rules]]\nparent='PROJ-1'\nsummary='Weekly 1'\npoints=8\n\
[[points.rules]]\ntype='SUBTASK'\npoints=3\n",
    )
    .unwrap();

    json(&run(&db, &["project", "require", "PROJ", "--type", "Subtask", "--field", "story_points"]));
    let args = [
        "--project",
        "PROJ",
        "--type",
        "Subtask",
        "--parent",
        "PROJ-1",
        "--summary",
        "Weekly {n}",
        "--every",
        "daily",
        "--from",
        "2026-12-02",
        "--horizon",
        "1",
    ];
    let implicit = json(&run(&db, &[&["recur", "add", "implicit"], &args[..]].concat()));
    assert!(implicit["story_points"].is_null());
    json(&run(&db, &[&["recur", "add", "explicit"], &args[..], &["--points", "2"]].concat()));
    let dry = json(&run(&db, &["recur", "run", "--today", "2026-12-02", "--dry-run"]));
    assert_eq!(dry["created"][2]["rule_points"], 8.0);
    assert_eq!(dry["created"][3]["rule_points"], 3.0);
    assert!(show(&db, "PROJ-1")["story_points"].is_null());

    let actual = json(&run(&db, &["recur", "run", "--today", "2026-12-02"]));
    assert_eq!(actual["created"], dry["created"]);
    for (key, points) in [("PROJ-2", 2.0), ("PROJ-3", 2.0), ("PROJ-4", 8.0), ("PROJ-5", 3.0)] {
        assert_eq!(show(&db, key)["story_points"], points);
    }
    assert_eq!(show(&db, "PROJ-1")["story_points"], 15.0);
}

#[test]
fn editing_and_moving_children_preserves_manual_values_and_never_rolls_up_to_epics() {
    let (_temp, db) = fixture();
    json(&run(&db, &["config", "set", "points.sum_children", "true"]));
    create(&db, "Epic", "Epic", &[]);
    create(&db, "Task", "First parent", &["--parent", "PROJ-1"]);
    create(&db, "Bug", "Second parent", &[]);
    create(&db, "Task", "Manual parent", &["--points", "21"]);

    // Required fields added to an existing parent must not prevent a point-only parent update.
    json(&run(
        &db,
        &[
            "project",
            "require",
            "PROJ",
            "--type",
            "Task",
            "--field",
            "story_points",
            "--field",
            "start_date",
        ],
    ));
    subtask(&db, "PROJ-2", "0.1");
    subtask(&db, "PROJ-2", "0.2");
    json(&run(&db, &["transition", "PROJ-5", "Done"]));
    let parent = show(&db, "PROJ-2");
    assert!((parent["story_points"].as_f64().unwrap() - 0.3).abs() < 1e-12);
    // A manually entered value that differs only by rounding still tracks the total.
    edit(&db, "PROJ-2", &["--points", "0.3"]);
    edit(&db, "PROJ-6", &["--points", "0.4"]);
    assert_eq!(show(&db, "PROJ-2")["story_points"], 0.5);
    let moved = text(&run_human(&db, "ja", &["edit", "PROJ-6", "--parent", "PROJ-3"]));
    assert!(moved.contains("親 PROJ-2 の Point を 0.5 → 0.1 にした"), "{moved}");
    assert!(moved.contains("親 PROJ-3 の Point を"), "{moved}");
    assert_eq!(show(&db, "PROJ-3")["story_points"], 0.4);
    edit(&db, "PROJ-6", &["--parent", "PROJ-4", "--points", "5"]);
    assert_eq!(show(&db, "PROJ-3")["story_points"], 0.4);
    assert_eq!(show(&db, "PROJ-4")["story_points"], 21.0);
    assert!(show(&db, "PROJ-1")["story_points"].is_null());
}

#[test]
fn recalc_previews_and_applies_with_auto_sum_disabled() {
    let (_temp, db) = fixture();
    assert_eq!(json(&run(&db, &["config", "get", "points.sum_children"]))["value"], false);
    json(&run(&db, &["config", "set", "points.sum_children", "false"]));
    create(&db, "Task", "Manual parent", &["--points", "21"]);
    create(&db, "Bug", "Blank parent", &[]);
    create(&db, "Task", "Done parent", &[]);
    create(&db, "Task", "No estimated children", &[]);
    subtask(&db, "PROJ-1", "5");
    subtask(&db, "PROJ-2", "0");
    subtask(&db, "PROJ-3", "8");
    create(&db, "Subtask", "Blank child", &["--parent", "PROJ-4"]);
    json(&run(&db, &["transition", "PROJ-3", "Done"]));
    let before = [show(&db, "PROJ-1"), show(&db, "PROJ-2")];
    assert_eq!(before[0]["story_points"], 21.0);
    assert!(before[1]["story_points"].is_null());

    let dry = json(&run(&db, &["points", "recalc", "--project", "PROJ"]));
    assert_eq!(
        dry["changes"],
        serde_json::json!([
            {"key":"PROJ-1","old":21.0,"total":5.0}, {"key":"PROJ-2","old":null,"total":0.0}
        ])
    );
    assert_eq!(dry["applied"], false);
    assert_eq!([show(&db, "PROJ-1"), show(&db, "PROJ-2")], before);
    let keyed = json(&run(&db, &["points", "recalc", "PROJ-3"]));
    assert_eq!(keyed["changes"][0]["total"], 8.0);
    let applied = json(&run(&db, &["points", "recalc", "--apply"]));
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["changes"], dry["changes"]);
    assert_eq!(show(&db, "PROJ-1")["story_points"], 5.0);
    assert_eq!(show(&db, "PROJ-2")["story_points"], 0.0);
    assert_eq!(json(&run(&db, &["points", "recalc"]))["changes"], serde_json::json!([]));
}

fn app(db: &Path, lang: Lang) -> App {
    App::open_with_editor(
        db,
        Some("project = PROJ ORDER BY key ASC".to_owned()),
        GraphicsPreference::Off,
        lang,
        Box::new(NoopEditor),
    )
    .unwrap()
}

fn screen(app: &App) -> String {
    crate::tui_create::screen(app, 100, 28)
}

#[test]
fn tui_create_displays_rule_default_and_uses_it_for_required_points() {
    let (temp, db) = fixture();
    std::fs::write(temp.path().join("config.toml"), "[[points.rules]]\nsummary='Weekly'\npoints=8\n").unwrap();
    json(&run(&db, &["project", "require", "PROJ", "--type", "Task", "--field", "story_points"]));
    let mut app = app(&db, Lang::Ja);
    tui_command(&mut app, "create Task WEEKLY output");
    let shown = screen(&app);
    assert!(shown.contains("規則で 8"), "{shown}");
    app.handle_key(Key::Enter).unwrap();
    let shown = screen(&app);
    assert!(shown.contains("規則で 8"), "{shown}");
    app.handle_key(Key::Char('y')).unwrap();
    assert_eq!(show(&db, "PROJ-1")["story_points"], 8.0);

    tui_command(&mut app, "create Task Weekly override");
    for _ in 0..6 {
        app.handle_key(Key::Tab).unwrap();
    }
    app.handle_key(Key::Char('0')).unwrap();
    assert!(!screen(&app).contains("規則で 8"));
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('y')).unwrap();
    assert_eq!(show(&db, "PROJ-2")["story_points"], 0.0);
}

#[test]
fn tui_duplicate_uses_a_point_rule_when_the_source_is_unestimated() {
    let (temp, db) = fixture();
    create(&db, "Task", "Source", &[]);
    std::fs::write(temp.path().join("config.toml"), "[[points.rules]]\nsummary='Weekly'\npoints=8\n").unwrap();
    let mut app = app(&db, Lang::En);
    tui_command(&mut app, "duplicate Weekly copy");
    assert!(screen(&app).contains("8 by rule"));
    app.handle_key(Key::Enter).unwrap();
    app.handle_key(Key::Char('y')).unwrap();
    assert_eq!(show(&db, "PROJ-2")["story_points"], 8.0);
    assert!(show(&db, "PROJ-1")["story_points"].is_null());
}

#[test]
fn tui_point_edit_reports_the_parent_update() {
    let (_temp, db) = fixture();
    json(&run(&db, &["config", "set", "points.sum_children", "true"]));
    create(&db, "Task", "Parent", &[]);
    subtask(&db, "PROJ-1", "3");
    let mut app = App::open_with_editor(
        &db,
        Some("key = PROJ-2".to_owned()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    tui_command(&mut app, "goto PROJ-2");
    assert!(app.is_detail());
    tui_command(&mut app, "prop");
    for key in [Key::Down, Key::Down, Key::Down, Key::Enter, Key::Backspace, Key::Char('6'), Key::Enter] {
        app.handle_key(key).unwrap();
    }
    assert!(app.status_message().unwrap_or_default().contains("Updated parent PROJ-1 Point: 3 → 6"));
    assert_eq!(show(&db, "PROJ-1")["story_points"], 6.0);
}

#[test]
fn ledger_layers_and_replay_keep_the_values_written_by_the_origin() {
    let remote = Remote::new();
    let origin = Machine::new(&remote);
    origin.init("work", Some(&remote));
    origin.ok("work", &["project", "create", "PROJ", "--name", "Project"]);
    std::fs::write(
        origin.data().join("config.toml"),
        "[points]\nsum_children=true\n[[points.rules]]\ntype='Task'\npoints=99\n",
    )
    .unwrap();
    assert_eq!(origin.ok("work", &["config", "get", "points.sum_children"])["value"], true);
    origin.ok("work", &["config", "set", "--ledger", "points.sum_children", "false"]);
    assert_eq!(origin.ok("work", &["config", "get", "points.sum_children"])["value"], false);
    origin.ok("work", &["config", "unset", "--ledger", "points.sum_children"]);
    assert_eq!(origin.ok("work", &["config", "get", "points.sum_children"])["value"], true);

    let parent = origin.ok("work", &["create", "--project", "PROJ", "--type", "Task", "--summary", "Parent"]);
    assert!(parent["story_points"].is_null());
    origin.ok("work", &["points", "rules", "add", "--parent", "PROJ-1", "--points", "8"]);
    let child = origin.ok(
        "work",
        &[
            "create",
            "--project",
            "PROJ",
            "--type",
            "Subtask",
            "--summary",
            "Child",
            "--parent",
            "PROJ-1",
        ],
    );
    assert_eq!(child["story_points"], 8.0);
    origin.ok("work", &["edit", "PROJ-2", "--points", "3"]);
    assert_eq!(origin.ok("work", &["show", "PROJ-1"])["story_points"], 3.0);

    let replica = origin.replica("work");
    let log = origin.ledger("work").join("ops").join(replica).join("2026-12.jsonl");
    let groups = rs_tickets::sync::read_log(&log).unwrap();
    assert_eq!(groups.len(), 4);
    for group in &groups[2..] {
        assert_eq!(group.len(), 2, "{group:?}");
        let rs_tickets::sync::Operation::IssueSet { fields } = &group[1].action else {
            panic!("missing parent update: {group:?}");
        };
        assert_eq!(fields.keys().map(String::as_str).collect::<Vec<_>>(), ["$at", "story_points"]);
    }
    origin.ok("work", &["edit", "PROJ-1", "--points", "21"]);
    let recalc = origin.ok("work", &["points", "recalc", "PROJ-1", "--apply"]);
    assert_eq!(recalc["changes"][0]["total"], 3.0);
    origin.assert_verified("work");
    origin.sync("work");

    let target = Machine::new(&remote);
    target.clone_from("work", &remote);
    std::fs::write(
        target.ledger("work").join("local/config.toml"),
        "[points]\nsum_children=false\n[[points.rules]]\nsummary='Child'\npoints=99\n",
    )
    .unwrap();
    target.ok("work", &["sync", "rebuild"]);
    assert_eq!(target.ok("work", &["show", "PROJ-1"])["story_points"], 3.0);
    assert_eq!(target.ok("work", &["show", "PROJ-2"])["story_points"], 3.0);
    target.assert_verified("work");
    assert_eq!(target.canonical("work"), origin.canonical("work"));
}

#[test]
fn totals_ignore_archived_children_and_recalc_excludes_archived_parents_by_default() {
    let (_temp, db) = fixture();
    create(&db, "Task", "Active parent", &[]);
    create(&db, "Task", "Archived parent", &[]);
    subtask(&db, "PROJ-1", "5");
    subtask(&db, "PROJ-2", "8");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute(
            "UPDATE issues SET archived_at = ?1 WHERE key IN ('PROJ-2', 'PROJ-3')",
            [crate::support::NOW],
        )
        .unwrap();
    json(&run(&db, &["config", "set", "points.sum_children", "true"]));
    subtask(&db, "PROJ-1", "3");
    assert_eq!(show(&db, "PROJ-1")["story_points"], 3.0);
    assert_eq!(json(&run(&db, &["points", "recalc"]))["changes"], serde_json::json!([]));
    assert_eq!(json(&run(&db, &["points", "recalc", "PROJ-2"]))["changes"][0]["total"], 8.0);
}

#[test]
fn restoring_an_archive_and_generating_genesis_preserve_empty_points() {
    let (temp, db) = fixture();
    create(&db, "Task", "Parent", &[]);
    subtask(&db, "PROJ-1", "5");
    create(&db, "Task", "No points", &[]);

    let export = temp.path().join("export");
    json(&run(&db, &["export", "--format", "jsonl", "--out", export.to_str().unwrap()]));
    let restore_to = temp.path().join("restored.db");
    let config = "[points]\nsum_children=true\n[[points.rules]]\ntype='Task'\npoints=8\n";
    std::fs::write(temp.path().join("config.toml"), config).unwrap();
    json(&run(&restore_to, &["restore", export.to_str().unwrap()]));
    assert!(show(&restore_to, "PROJ-1")["story_points"].is_null());
    assert!(show(&restore_to, "PROJ-3")["story_points"].is_null());

    let remote = Remote::new();
    let machine = Machine::new(&remote);
    // The shared flag is enabled during genesis.
    std::fs::create_dir_all(machine.data()).unwrap();
    std::fs::write(machine.data().join("config.toml"), config).unwrap();
    json(&machine.run(&["store", "init", "work", "--from", db.to_str().unwrap()]));
    assert!(machine.ok("work", &["show", "PROJ-1"])["story_points"].is_null());
    assert!(machine.ok("work", &["show", "PROJ-3"])["story_points"].is_null());
    machine.assert_verified("work");
}
