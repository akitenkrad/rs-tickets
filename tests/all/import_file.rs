use rusqlite::Connection;
use tempfile::TempDir;

use crate::support::{create_project, error_json, json, run, run_human, run_with_stdin, text};
use crate::sync_p3_git::{Machine, Remote};

#[test]
fn json_array_dry_run_reports_planned_issue() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("issues.json");
    create_project(&db, "MYTASK");
    std::fs::write(&input, r#"[{"summary":"Imported","project":"MYTASK"}]"#).unwrap();

    let report = json(&run(&db, &["import", "file", input.to_str().unwrap(), "--dry-run"]));
    assert_eq!(report["schema"], "rs-tickets.import-file/v1");
    assert_eq!(report["source"], input.to_str().unwrap());
    assert_eq!(report["format"], "json");
    assert_eq!(report["dry_run"], true);
    assert_eq!(report["created"][0]["key"], "MYTASK-1");
    assert_eq!(report["created"][0]["summary"], "Imported");
    assert_eq!(report["created"][0]["type"], "Task");
    assert!(report["created"][0]["parent"].is_null());
    assert!(report["created"][0]["ref"].is_null());
}

#[test]
fn json_object_and_jsonl_create_the_same_issues() {
    let temp = TempDir::new().unwrap();
    let object_db = temp.path().join("object.db");
    let jsonl_db = temp.path().join("jsonl.db");
    let object = temp.path().join("issues.json");
    let jsonl = temp.path().join("issues.jsonl");
    create_project(&object_db, "MYTASK");
    create_project(&jsonl_db, "MYTASK");
    std::fs::write(
        &object,
        r#"{"defaults":{"project":"MYTASK","labels":["paper"]},"issues":[{"summary":"One"},{"summary":"Two","labels":[]}]}"#,
    )
    .unwrap();
    std::fs::write(
        &jsonl,
        "\n{\"summary\":\"One\",\"project\":\"MYTASK\",\"labels\":[\"paper\"]}\n\n{\"summary\":\"Two\",\"project\":\"MYTASK\",\"labels\":[]}\n",
    )
    .unwrap();

    let object_report = json(&run(&object_db, &["import", "file", object.to_str().unwrap()]));
    let jsonl_report = json(&run(&jsonl_db, &["import", "file", jsonl.to_str().unwrap()]));
    assert_eq!(object_report["created"], jsonl_report["created"]);
    assert_eq!(json(&run(&object_db, &["show", "MYTASK-1"]))["labels"], serde_json::json!(["paper"]));
    assert_eq!(json(&run(&object_db, &["show", "MYTASK-2"]))["labels"], serde_json::json!([]));
}

#[test]
fn standard_input_requires_supported_explicit_format() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let input = r#"{"summary":"From stdin","project":"MYTASK"}"#;

    let report = json(&run_with_stdin(&db, &["import", "file", "-", "--format", "jsonl", "--dry-run"], input));
    assert_eq!(report["source"], "-");
    assert_eq!(report["format"], "jsonl");
    assert_eq!(report["created"][0]["key"], "MYTASK-1");

    let missing = error_json(&run_with_stdin(&db, &["import", "file", "-", "--dry-run"], input), 1);
    assert_eq!(missing["code"], "invalid");
    assert!(missing["message"].as_str().unwrap().contains("--format"));

    let csv_report = json(&run_with_stdin(
        &db,
        &["import", "file", "-", "--format", "csv", "--dry-run"],
        "summary,project\nFrom CSV stdin,MYTASK\n",
    ));
    assert_eq!(csv_report["format"], "csv");
    assert_eq!(csv_report["created"][0]["summary"], "From CSV stdin");

    let unsupported = error_json(&run_with_stdin(&db, &["import", "file", "-", "--format", "xml", "--dry-run"], input), 1);
    assert_eq!(unsupported["code"], "invalid");
    assert!(unsupported["message"].as_str().unwrap().contains("unsupported"));
}

#[test]
fn jsonl_problems_use_one_based_source_line_numbers() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let input = "\n{\"summary\":\"Good\",\"project\":\"MYTASK\"}\n{\"summary\":3,\"project\":\"MYTASK\",\"labal\":[]}\n";

    let error = error_json(&run_with_stdin(&db, &["import", "file", "-", "--format", "jsonl"], input), 1);
    assert_eq!(error["code"], "invalid");
    assert_eq!(error["details"]["problems"].as_array().unwrap().len(), 2);
    assert!(
        error["details"]["problems"]
            .as_array()
            .unwrap()
            .iter()
            .all(|problem| problem["position"] == 3)
    );
    assert!(run(&db, &["show", "MYTASK-1"]).status.code() == Some(1));
}

#[test]
fn record_file_and_command_defaults_have_the_documented_precedence_for_all_nine_fields() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("defaults.json");
    let command_input = temp.path().join("command.json");
    create_project(&db, "MYTASK");
    create_project(&db, "OTHER");
    create_project(&db, "THIRD");
    let command_parent = json(&run(
        &db,
        &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "Command parent"],
    ));
    let file_parent = json(&run(
        &db,
        &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "File parent"],
    ));
    let record_parent = json(&run(
        &db,
        &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "Record parent"],
    ));
    std::fs::write(
        &input,
        format!(
            r#"{{
  "defaults": {{
    "project": "MYTASK", "parent": "{}", "type": "Task",
    "due": "2026-12-20", "start": "2026-12-10", "priority": "High",
    "points": 5, "description": "file description", "labels": ["file"]
  }},
  "issues": [
    {{
      "summary": "Record values", "project": "MYTASK", "parent": "{}", "type": "Bug",
      "due": "2026-12-19", "start": "2026-12-09", "priority": "Highest",
      "points": 3, "description": "record description", "labels": ["record"]
    }},
    {{"summary": "File values"}}
  ]
}}"#,
            file_parent["key"].as_str().unwrap(),
            record_parent["key"].as_str().unwrap()
        ),
    )
    .unwrap();
    let shared_args = [
        "--project",
        "OTHER",
        "--parent",
        command_parent["key"].as_str().unwrap(),
        "--default-type",
        "Subtask",
        "--default-due",
        "2026-12-31",
        "--default-start",
        "2026-12-01",
        "--default-priority",
        "Low",
        "--default-points",
        "8",
        "--default-description",
        "command description",
        "--default-label",
        "command",
    ];
    let mut args = vec!["import", "file", input.to_str().unwrap()];
    args.extend(shared_args);
    let report = json(&run(&db, &args));
    let record = json(&run(&db, &["show", report["created"][0]["key"].as_str().unwrap()]));
    let file = json(&run(&db, &["show", report["created"][1]["key"].as_str().unwrap()]));
    assert_issue_values(
        &record,
        "MYTASK",
        record_parent["key"].as_str().unwrap(),
        "Bug",
        "2026-12-19",
        "2026-12-09",
        "Highest",
        3.0,
        "record description",
        &["record"],
    );
    assert_issue_values(
        &file,
        "MYTASK",
        file_parent["key"].as_str().unwrap(),
        "Task",
        "2026-12-20",
        "2026-12-10",
        "High",
        5.0,
        "file description",
        &["file"],
    );

    std::fs::write(&command_input, r#"[{"summary":"Command values"}]"#).unwrap();
    let command_args = [
        "import",
        "file",
        command_input.to_str().unwrap(),
        "--project",
        "MYTASK",
        "--parent",
        command_parent["key"].as_str().unwrap(),
        "--default-type",
        "Bug",
        "--default-due",
        "2026-12-31",
        "--default-start",
        "2026-12-01",
        "--default-priority",
        "Low",
        "--default-points",
        "8",
        "--default-description",
        "command description",
        "--default-label",
        "command",
    ];
    let command_report = json(&run(&db, &command_args));
    let command = json(&run(&db, &["show", command_report["created"][0]["key"].as_str().unwrap()]));
    assert_issue_values(
        &command,
        "MYTASK",
        command_parent["key"].as_str().unwrap(),
        "Bug",
        "2026-12-31",
        "2026-12-01",
        "Low",
        8.0,
        "command description",
        &["command"],
    );

    let projects = temp.path().join("projects.json");
    std::fs::write(
        &projects,
        r#"{"defaults":{"project":"MYTASK"},"issues":[{"summary":"Record project","project":"THIRD"},{"summary":"File project"}]}"#,
    )
    .unwrap();
    let projects_report = json(&run(
        &db,
        &["import", "file", projects.to_str().unwrap(), "--project", "OTHER", "--dry-run"],
    ));
    assert_eq!(projects_report["created"][0]["key"], "THIRD-1");
    assert!(projects_report["created"][1]["key"].as_str().unwrap().starts_with("MYTASK-"));
}

#[allow(clippy::too_many_arguments)]
fn assert_issue_values(
    issue: &serde_json::Value,
    project: &str,
    parent: &str,
    issue_type: &str,
    due: &str,
    start: &str,
    priority: &str,
    points: f64,
    description: &str,
    labels: &[&str],
) {
    assert_eq!(issue["project"], project);
    assert_eq!(issue["parent"], parent);
    assert_eq!(issue["type"], issue_type);
    assert_eq!(issue["due"], due);
    assert_eq!(issue["start"], start);
    assert_eq!(issue["priority"], priority);
    assert_eq!(issue["story_points"], points);
    assert_eq!(issue["description"], description);
    assert_eq!(
        issue["labels"],
        serde_json::Value::Array(labels.iter().map(|label| serde_json::Value::String((*label).to_owned())).collect())
    );
}

#[test]
fn required_fields_and_invalid_default_dates_are_reported_without_writes() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let missing = temp.path().join("missing.json");
    let dates = temp.path().join("dates.json");
    create_project(&db, "MYTASK");
    json(&run(
        &db,
        &[
            "project",
            "require",
            "MYTASK",
            "--type",
            "Task",
            "--field",
            "due_date",
            "--field",
            "start_date",
            "--field",
            "priority",
            "--field",
            "story_points",
            "--field",
            "description",
        ],
    ));
    std::fs::write(&missing, r#"[{"summary":"Incomplete","project":"MYTASK"}]"#).unwrap();
    let missing_error = error_json(&run(&db, &["import", "file", missing.to_str().unwrap()]), 1);
    let fields = missing_error["details"]["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| problem["field"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(fields, ["due", "start", "priority", "points", "description"]);

    std::fs::write(
        &dates,
        r#"{"defaults":{"project":"MYTASK","start":"2026-12-31","due":"2026-12-01","priority":"High","points":1,"description":"x"},"issues":[{"summary":"Bad dates"}]}"#,
    )
    .unwrap();
    let date_error = error_json(&run(&db, &["import", "file", dates.to_str().unwrap()]), 1);
    assert!(
        date_error["details"]["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|problem| problem["field"] == "start")
    );
    assert_eq!(
        json(&run(&db, &["list", "--jql", "project = MYTASK"]))["issues"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn validation_aggregates_unknown_fields_references_hierarchy_and_priority_and_is_atomic() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("invalid.json");
    create_project(&db, "MYTASK");
    let existing_epic = json(&run(&db, &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "Existing"]));
    std::fs::write(
        &input,
        format!(
            r#"{{
  "defaults": {{"project":"MYTASK","unknown_default":true}},
  "issues": [
    {{"summary":"Epic", "type":"Epic", "ref":"epic"}},
    {{"summary":"Both", "parent":"{}", "parent_ref":"epic"}},
    {{"summary":"Duplicate one", "ref":"duplicate"}},
    {{"summary":"Duplicate two", "ref":"duplicate"}},
    {{"summary":"Undefined", "parent_ref":"missing"}},
    {{"summary":"Cycle one", "ref":"cycle-one", "parent_ref":"cycle-two"}},
    {{"summary":"Cycle two", "ref":"cycle-two", "parent_ref":"cycle-one"}},
    {{"summary":"Task parent", "type":"Task", "ref":"task-parent"}},
    {{"summary":"Wrong hierarchy", "type":"Task", "parent_ref":"task-parent"}},
    {{"summary":"Bad priority", "priority":"Impossible", "labal":["typo"]}},
    {{"summary":"Valid last"}}
  ]
}}"#,
            existing_epic["key"].as_str().unwrap()
        ),
    )
    .unwrap();

    let error = error_json(&run(&db, &["import", "file", input.to_str().unwrap()]), 1);
    assert_eq!(error["code"], "invalid");
    let problems = error["details"]["problems"].as_array().unwrap();
    for field in ["unknown_default", "labal", "parent", "ref", "parent_ref", "priority"] {
        assert!(problems.iter().any(|problem| problem["field"] == field), "missing {field}: {problems:?}");
    }
    assert!(problems.iter().filter(|problem| problem["field"] == "ref").count() >= 2);
    assert!(problems.iter().filter(|problem| problem["field"] == "parent_ref").count() >= 4);
    assert_eq!(
        json(&run(&db, &["list", "--jql", "project = MYTASK"]))["issues"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_problem_only_in_the_last_record_keeps_the_entire_file_unwritten() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("atomic.json");
    create_project(&db, "MYTASK");
    std::fs::write(
        &input,
        r#"[{"summary":"First","project":"MYTASK"},{"summary":"Second","project":"MYTASK"},{"summary":"Last","project":"MYTASK","priority":"No such priority"}]"#,
    )
    .unwrap();

    let error = error_json(&run(&db, &["import", "file", input.to_str().unwrap()]), 1);
    assert_eq!(error["details"]["problems"][0]["position"], 2);
    assert_eq!(
        json(&run(&db, &["list", "--jql", "project = MYTASK"]))["issues"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let created = json(&run(
        &db,
        &["create", "--project", "MYTASK", "--type", "Task", "--summary", "After rejection"],
    ));
    assert_eq!(created["key"], "MYTASK-1");
}

#[test]
fn dry_run_keys_match_one_atomic_operation_group() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("planned.json");
    create_project(&db, "MYTASK");
    std::fs::write(&input, r#"[{"summary":"One","project":"MYTASK"},{"summary":"Two","project":"MYTASK"}]"#).unwrap();

    let dry = json(&run(&db, &["import", "file", input.to_str().unwrap(), "--dry-run"]));
    let actual = json(&run(&db, &["import", "file", input.to_str().unwrap()]));
    assert_eq!(dry["created"], actual["created"]);
    assert_eq!(dry["dry_run"], true);
    assert_eq!(actual["dry_run"], false);
    let connection = Connection::open(db).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM operations WHERE kind='import_file'", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn file_parent_uid_and_stable_topological_order_survive_sync_rebuild() {
    let remote = Remote::new();
    let machine = Machine::new(&remote);
    let input = machine.home.path().join("family.json");
    machine.init("personal", None);
    machine.ok("personal", &["project", "create", "MYTASK", "--name", "MYTASK"]);
    std::fs::write(
        &input,
        r#"[
  {"summary":"Child first","project":"MYTASK","ref":"child","parent_ref":"parent"},
  {"summary":"Independent","project":"MYTASK"},
  {"summary":"Parent later","project":"MYTASK","type":"Task","ref":"parent"}
]"#,
    )
    .unwrap();

    let report = machine.ok("personal", &["import", "file", input.to_str().unwrap()]);
    assert_eq!(report["created"][0]["summary"], "Independent");
    assert_eq!(report["created"][0]["key"], "MYTASK-1");
    assert_eq!(report["created"][1]["summary"], "Parent later");
    assert_eq!(report["created"][1]["key"], "MYTASK-2");
    assert_eq!(report["created"][2]["summary"], "Child first");
    assert_eq!(report["created"][2]["key"], "MYTASK-3");
    assert_eq!(report["created"][2]["type"], "Subtask");
    assert_eq!(report["created"][2]["parent"], "MYTASK-2");
    let before = machine.ok("personal", &["show", "MYTASK-3"]);
    assert_eq!(before["parent"], "MYTASK-2");

    machine.ok("personal", &["sync", "rebuild"]);
    let rebuilt = machine.ok("personal", &["show", "MYTASK-3"]);
    assert_eq!(rebuilt["parent"], "MYTASK-2");
    assert_eq!(rebuilt["type"], "Subtask");
    machine.assert_verified("personal");
}

#[test]
fn task_or_bug_file_parent_forces_subtask_before_type_defaults() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("types.json");
    create_project(&db, "MYTASK");
    std::fs::write(
        &input,
        r#"{
  "defaults":{"project":"MYTASK","type":"Epic"},
  "issues":[
    {"summary":"Task parent","type":"タスク","ref":"task"},
    {"summary":"Bug parent","type":"バグ","ref":"bug"},
    {"summary":"Task child","parent_ref":"task"},
    {"summary":"Bug child","parent_ref":"bug"},
    {"summary":"Default epic"}
  ]
}"#,
    )
    .unwrap();

    let report = json(&run(
        &db,
        &["import", "file", input.to_str().unwrap(), "--default-type", "Bug", "--dry-run"],
    ));
    let by_summary = report["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| (issue["summary"].as_str().unwrap(), issue["type"].as_str().unwrap()))
        .collect::<std::collections::BTreeMap<_, _>>();
    assert_eq!(by_summary["Task child"], "Subtask");
    assert_eq!(by_summary["Bug child"], "Subtask");
    assert_eq!(by_summary["Default epic"], "Epic");
}

#[test]
fn human_output_lists_each_key_and_the_count() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("human.json");
    create_project(&db, "MYTASK");
    std::fs::write(&input, r#"[{"summary":"One","project":"MYTASK"},{"summary":"Two","project":"MYTASK"}]"#).unwrap();

    let output = text(&run_human(&db, "ja", &["import", "file", input.to_str().unwrap(), "--dry-run"]));
    assert_eq!(output, "MYTASK-1\nMYTASK-2\n2 件の課題を作成する予定です\n");
}

#[test]
fn parser_boundaries_reject_null_types_and_non_finite_defaults_atomically() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let empty = temp.path().join("empty.json");
    let invalid = temp.path().join("invalid-types.json");
    create_project(&db, "MYTASK");
    std::fs::write(&empty, "[]").unwrap();
    let empty_report = json(&run(&db, &["import", "file", empty.to_str().unwrap()]));
    assert_eq!(empty_report["created"], serde_json::json!([]));

    std::fs::write(
        &invalid,
        r#"[
  {"summary":null,"project":"MYTASK"},
  {"summary":"Bad labels","project":"MYTASK","labels":["good",3]}
]"#,
    )
    .unwrap();
    let invalid_error = error_json(&run(&db, &["import", "file", invalid.to_str().unwrap()]), 1);
    let problems = invalid_error["details"]["problems"].as_array().unwrap();
    assert!(problems.iter().any(|problem| problem["position"] == 0 && problem["field"] == "summary"));
    assert!(problems.iter().any(|problem| problem["position"] == 1 && problem["field"] == "labels"));

    let non_finite = error_json(
        &run(
            &db,
            &[
                "import",
                "file",
                invalid.to_str().unwrap(),
                "--project",
                "MYTASK",
                "--default-points",
                "NaN",
            ],
        ),
        1,
    );
    assert!(
        non_finite["details"]["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|problem| problem["field"] == "points")
    );
    assert_eq!(
        json(&run(&db, &["list", "--jql", "project = MYTASK"]))["issues"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
}

#[test]
fn independent_field_problems_are_reported_even_when_project_is_missing() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("independent-errors.json");
    std::fs::write(
        &input,
        r#"[{"summary":" ","start":"not-a-date","due":"also-not-a-date","points":"many","labels":["bad label"]}]"#,
    )
    .unwrap();

    let error = error_json(&run(&db, &["import", "file", input.to_str().unwrap()]), 1);
    let fields = error["details"]["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| problem["field"].as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        fields,
        std::collections::BTreeSet::from(["summary", "project", "start", "due", "points", "labels"])
    );
}

#[test]
fn priority_problem_is_reported_even_when_type_is_invalid() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("project-errors.json");
    create_project(&db, "MYTASK");
    std::fs::write(
        &input,
        r#"[{"summary":"Bad configuration","project":"MYTASK","type":"Unknown","priority":"Impossible"}]"#,
    )
    .unwrap();

    let error = error_json(&run(&db, &["import", "file", input.to_str().unwrap()]), 1);
    let fields = error["details"]["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| problem["field"].as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(fields, std::collections::BTreeSet::from(["type", "priority"]));
}

#[test]
fn human_import_errors_list_every_csv_line_problem_in_english_and_japanese() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("bad.csv");
    create_project(&db, "MYTASK");
    std::fs::write(&input, "summary,project,points,typo\nGood,MYTASK,1,x\nBad,MYTASK,many,x\n").unwrap();

    for (lang, summary, line_one, line_three) in [
        (
            "en",
            "import data has 2 problem(s)",
            "line 1, field typo: unknown field",
            "line 3, field points: must be a number",
        ),
        (
            "ja",
            "取り込みデータに 2 件の問題があります",
            "1 行目，フィールド typo: unknown field",
            "3 行目，フィールド points: must be a number",
        ),
    ] {
        let error = human_error(&run_human(&db, lang, &["import", "file", input.to_str().unwrap()]));
        assert_eq!(error.lines().collect::<Vec<_>>(), [summary, line_one, line_three]);
    }

    let json_error = error_json(&run(&db, &["import", "file", input.to_str().unwrap()]), 1);
    assert_eq!(json_error["message"], "import data has 2 problem(s)");
    assert_eq!(json_error["details"]["problems"][0]["position"], 1);
    assert_eq!(json_error["details"]["problems"][1]["position"], 3);
}

#[test]
fn human_import_errors_render_toml_indexes_as_one_based_issue_numbers() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("bad.toml");
    create_project(&db, "MYTASK");
    std::fs::write(
        &input,
        r#"[[issue]]
summary = 123
project = "MYTASK"

[[issue]]
summary = "Bad points"
project = "MYTASK"
points = "many"
"#,
    )
    .unwrap();

    for (lang, summary, issue_one, issue_two) in [
        (
            "en",
            "import data has 2 problem(s)",
            "issue #1, field summary: must be a string",
            "issue #2, field points: must be a number",
        ),
        (
            "ja",
            "取り込みデータに 2 件の問題があります",
            "issue #1，フィールド summary: must be a string",
            "issue #2，フィールド points: must be a number",
        ),
    ] {
        let error = human_error(&run_human(&db, lang, &["import", "file", input.to_str().unwrap()]));
        assert_eq!(error.lines().collect::<Vec<_>>(), [summary, issue_one, issue_two]);
    }

    let json_error = error_json(&run(&db, &["import", "file", input.to_str().unwrap()]), 1);
    assert_eq!(json_error["message"], "import data has 2 problem(s)");
    assert_eq!(json_error["details"]["problems"][0]["position"], 0);
    assert_eq!(json_error["details"]["problems"][1]["position"], 1);
}

#[test]
fn human_import_errors_keep_named_input_and_defaults_positions() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("named.toml");
    create_project(&db, "MYTASK");
    std::fs::write(
        &input,
        r#"unexpected = true

[defaults]
ref = "not allowed"

[[issue]]
summary = "Valid record"
project = "MYTASK"
"#,
    )
    .unwrap();

    for (lang, summary, input_line, defaults_line) in [
        (
            "en",
            "import data has 2 problem(s)",
            "input, field unexpected: unknown field",
            "defaults, field ref: field is not allowed in defaults",
        ),
        (
            "ja",
            "取り込みデータに 2 件の問題があります",
            "input，フィールド unexpected: unknown field",
            "defaults，フィールド ref: field is not allowed in defaults",
        ),
    ] {
        let error = human_error(&run_human(&db, lang, &["import", "file", input.to_str().unwrap()]));
        assert_eq!(error.lines().collect::<Vec<_>>(), [summary, input_line, defaults_line]);
    }
}

#[test]
fn human_import_errors_sanitize_control_characters_but_json_preserves_values() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let csv = temp.path().join("control.csv");
    let json_input = temp.path().join("control.json");
    create_project(&db, "MYTASK");

    let hostile_field = "bad\u{1b}[31m\u{85}field";
    std::fs::write(&csv, format!("summary,project,{hostile_field}\nBad,MYTASK,value\n")).unwrap();
    let human = human_error(&run_human(&db, "en", &["import", "file", csv.to_str().unwrap()]));
    assert!(!human.as_bytes().contains(&0x1b));
    assert!(!human.contains('\u{85}'));
    assert!(human.contains(r"bad\u{1b}[31m\u{85}field"), "{human:?}");

    let csv_json = run(&db, &["import", "file", csv.to_str().unwrap()]);
    let csv_json_text = String::from_utf8(csv_json.stderr.clone()).unwrap();
    assert!(csv_json_text.contains(r"bad\u001b[31m"));
    let csv_error = error_json(&csv_json, 1);
    assert_eq!(csv_error["details"]["problems"][0]["field"], hostile_field);

    let hostile_ref = "root\u{1b}[31m\nx";
    std::fs::write(
        &json_input,
        serde_json::json!([
            {"summary": "One", "project": "MYTASK", "ref": hostile_ref},
            {"summary": "Two", "project": "MYTASK", "ref": hostile_ref}
        ])
        .to_string(),
    )
    .unwrap();
    let human = human_error(&run_human(&db, "ja", &["import", "file", json_input.to_str().unwrap()]));
    assert!(!human.as_bytes().contains(&0x1b));
    assert!(human.contains(r"duplicate ref root\u{1b}[31m\u{a}x"), "{human:?}");

    let json_output = run(&db, &["import", "file", json_input.to_str().unwrap()]);
    let json_text = String::from_utf8(json_output.stderr.clone()).unwrap();
    assert!(json_text.contains(r"root\u001b[31m\nx"));
    let error = error_json(&json_output, 1);
    assert_eq!(error["details"]["problems"][0]["message"], format!("duplicate ref {hostile_ref}"));
}

#[test]
fn named_import_problem_positions_are_sanitized_for_human_output() {
    let rendered = rs_tickets::i18n::import_problems(
        rs_tickets::i18n::Lang::En,
        &[rs_tickets::import::record::ImportProblem {
            position: rs_tickets::import::record::Position::Named("in\u{1b}put\nname".to_owned()),
            field: "field".to_owned(),
            message: "message".to_owned(),
        }],
    );
    assert_eq!(
        rendered,
        concat!("import data has 1 problem(s)\n", r"in\u{1b}put\u{a}name, field field: message")
    );
}

fn human_error(output: &std::process::Output) -> String {
    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stdout.is_empty());
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn five_file_formats_create_the_same_issue_set() {
    let temp = TempDir::new().unwrap();
    let inputs = [
        (
            "json",
            r#"{"defaults":{"project":"MYTASK"},"issues":[{"summary":"Parent","type":"Epic","ref":"root","start":"2026-12-10","due":"2026-12-31","points":8,"labels":["paper","figure"],"description":"Line one\nLine two"},{"summary":"Child","type":"Task","parent_ref":"root","start":"2026-12-11","due":"2026-12-20","points":3,"labels":["draft"],"description":"Child text"}]}"#,
        ),
        (
            "jsonl",
            r#"{"summary":"Parent","type":"Epic","ref":"root","start":"2026-12-10","due":"2026-12-31","points":8,"labels":["paper","figure"],"description":"Line one\nLine two"}
{"summary":"Child","type":"Task","parent_ref":"root","start":"2026-12-11","due":"2026-12-20","points":3,"labels":["draft"],"description":"Child text"}"#,
        ),
        (
            "csv",
            "summary,type,ref,parent_ref,start,due,points,labels,description\nParent,Epic,root,,2026-12-10,2026-12-31,8,paper;figure,\"Line one\nLine two\"\nChild,Task,,root,2026-12-11,2026-12-20,3,draft,Child text\n",
        ),
        (
            "toml",
            r#"[defaults]
project = "MYTASK"

[[issue]]
summary = "Parent"
type = "Epic"
ref = "root"
start = 2026-12-10
due = "2026-12-31"
points = 8
labels = ["paper", "figure"]
description = "Line one\nLine two"

[[issue]]
summary = "Child"
type = "Task"
parent_ref = "root"
start = "2026-12-11"
due = 2026-12-20
points = 3.0
labels = ["draft"]
description = "Child text"
"#,
        ),
        (
            "yaml",
            r#"defaults:
  project: MYTASK
issues:
  - summary: Parent
    type: Epic
    ref: root
    start: 2026-12-10
    due: 2026-12-31
    points: 8
    labels: [paper, figure]
    description: |-
      Line one
      Line two
  - summary: Child
    type: Task
    parent_ref: root
    start: 2026-12-11
    due: 2026-12-20
    points: 3.0
    labels: [draft]
    description: Child text
"#,
        ),
    ];

    let mut expected = None;
    for (index, (extension, contents)) in inputs.iter().enumerate() {
        let db = temp.path().join(format!("format-{index}.db"));
        let input = temp.path().join(format!("issues.{extension}"));
        create_project(&db, "MYTASK");
        std::fs::write(&input, contents).unwrap();
        let report = json(&run(&db, &["import", "file", input.to_str().unwrap(), "--project", "MYTASK"]));
        let actual = imported_issue_projection(&db, &report);
        if let Some(expected) = &expected {
            assert_eq!(&actual, expected, "format {extension}");
        } else {
            expected = Some(actual);
        }
    }
}

fn imported_issue_projection(db: &std::path::Path, report: &serde_json::Value) -> Vec<serde_json::Value> {
    report["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|created| {
            let issue = json(&run(db, &["show", created["key"].as_str().unwrap()]));
            serde_json::json!({
                "key": issue["key"],
                "summary": issue["summary"],
                "type": issue["type"],
                "parent": issue["parent"],
                "start": issue["start"],
                "due": issue["due"],
                "labels": issue["labels"],
                "points": issue["story_points"],
                "description": issue["description"],
            })
        })
        .collect()
}

#[test]
fn csv_handles_bom_defaults_labels_and_physical_record_lines() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let valid = temp.path().join("valid.CSV");
    let invalid = temp.path().join("invalid.csv");
    create_project(&db, "MYTASK");
    std::fs::write(
        &valid,
        "\u{feff}summary,type,due,labels,description\nCSV task,,2026-12-20,\" paper ; ;figure \" ,\"first\nsecond\"\n",
    )
    .unwrap();
    let report = json(&run(
        &db,
        &["import", "file", valid.to_str().unwrap(), "--project", "MYTASK", "--default-type", "Bug"],
    ));
    let issue = json(&run(&db, &["show", report["created"][0]["key"].as_str().unwrap()]));
    assert_eq!(issue["type"], "Bug");
    assert_eq!(issue["labels"], serde_json::json!(["figure", "paper"]));
    assert_eq!(issue["description"], "first\nsecond");

    std::fs::write(
        &invalid,
        "summary,project,points\n\"multi\nline\",MYTASK,1\nBad points,MYTASK,many\nToo,few\n",
    )
    .unwrap();
    let error = error_json(&run(&db, &["import", "file", invalid.to_str().unwrap()]), 1);
    let problems = error["details"]["problems"].as_array().unwrap();
    assert!(problems.iter().any(|problem| problem["position"] == 4 && problem["field"] == "points"));
    assert!(problems.iter().any(|problem| problem["position"] == 5 && problem["field"] == ""));
    assert_eq!(imported_count(&db), 1);
}

#[test]
fn csv_rejects_unknown_and_duplicate_headers_at_line_one_without_writes() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("headers.csv");
    create_project(&db, "MYTASK");
    std::fs::write(&input, "summary, summary,defaults\nOne,Two,MYTASK\n").unwrap();

    let error = error_json(&run(&db, &["import", "file", input.to_str().unwrap(), "--project", "MYTASK"]), 1);
    let problems = error["details"]["problems"].as_array().unwrap();
    assert!(
        problems.iter().any(|problem| {
            problem["position"] == 1 && problem["field"] == "summary" && problem["message"].as_str().unwrap().contains("duplicate")
        })
    );
    assert!(problems.iter().any(|problem| problem["position"] == 1 && problem["field"] == "defaults"));
    assert_eq!(imported_count(&db), 0);
}

#[test]
fn toml_accepts_dates_and_rejects_datetimes_and_unknown_root_keys_atomically() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let valid = temp.path().join("valid.toml");
    let invalid = temp.path().join("invalid.toml");
    create_project(&db, "MYTASK");
    std::fs::write(
        &valid,
        r#"[defaults]
project = "MYTASK"
start = 2026-12-15

[[issue]]
summary = "Bare date"
due = 2026-12-31

[[issue]]
summary = "String date"
due = "2026-12-20"
"#,
    )
    .unwrap();
    let report = json(&run(&db, &["import", "file", valid.to_str().unwrap()]));
    assert_eq!(report["created"].as_array().unwrap().len(), 2);
    for created in report["created"].as_array().unwrap() {
        let issue = json(&run(&db, &["show", created["key"].as_str().unwrap()]));
        assert_eq!(issue["start"], "2026-12-15");
    }

    std::fs::write(
        &invalid,
        r#"unexpected = true

[[issue]]
summary = "Timestamp"
project = "MYTASK"
due = 2026-12-31T10:00:00

[[issue]]
summary = 2026-12-01
project = "MYTASK"
labels = [2026-12-02]
"#,
    )
    .unwrap();
    let error = error_json(&run(&db, &["import", "file", invalid.to_str().unwrap()]), 1);
    let problems = error["details"]["problems"].as_array().unwrap();
    assert!(
        problems
            .iter()
            .any(|problem| problem["position"] == "input" && problem["field"] == "unexpected")
    );
    assert!(problems.iter().any(|problem| problem["position"] == 0 && problem["field"] == "due"));
    assert!(problems.iter().any(|problem| problem["position"] == 1 && problem["field"] == "summary"));
    assert!(problems.iter().any(|problem| problem["position"] == 1 && problem["field"] == "labels"));
    assert_eq!(imported_count(&db), 2);
}

#[test]
fn toml_start_and_due_reject_every_time_bearing_value_with_date_guidance() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("times.toml");
    create_project(&db, "MYTASK");
    std::fs::write(
        &input,
        r#"[[issue]]
summary = "Local date-time"
project = "MYTASK"
due = 2026-12-31T10:00:00

[[issue]]
summary = "Local time"
project = "MYTASK"
start = 10:00:00

[[issue]]
summary = "Offset date-time"
project = "MYTASK"
due = 2026-12-31T10:00:00+09:00
"#,
    )
    .unwrap();

    let error = error_json(&run(&db, &["import", "file", input.to_str().unwrap()]), 1);
    let problems = error["details"]["problems"].as_array().unwrap();
    assert_eq!(problems.len(), 3);
    for (index, field) in [(0, "due"), (1, "start"), (2, "due")] {
        let problem = problems
            .iter()
            .find(|problem| problem["position"] == index && problem["field"] == field)
            .unwrap();
        assert_eq!(problem["message"], "TOML date-times and times are not supported; use a YYYY-MM-DD date");
    }
    assert_eq!(imported_count(&db), 0);
}

#[test]
fn yaml_accepts_array_and_object_forms_and_rejects_bad_roots_documents_and_types() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    let array = temp.path().join("array.yaml");
    let object = temp.path().join("object.yml");
    std::fs::write(&array, "- summary: Array form\n  project: MYTASK\n  due: 2026-12-31\n").unwrap();
    std::fs::write(
        &object,
        "defaults:\n  project: MYTASK\n  labels: [yaml]\nissues:\n  - summary: Object form\n",
    )
    .unwrap();
    json(&run(&db, &["import", "file", array.to_str().unwrap()]));
    let object_report = json(&run(&db, &["import", "file", object.to_str().unwrap()]));
    let object_issue = json(&run(&db, &["show", object_report["created"][0]["key"].as_str().unwrap()]));
    assert_eq!(object_issue["labels"], serde_json::json!(["yaml"]));

    let invalid_cases = [
        ("unknown.yaml", "defaults: {project: MYTASK}\nissues: []\nextra: true\n", "extra"),
        (
            "multiple.yaml",
            "- {summary: One, project: MYTASK}\n---\n- {summary: Two, project: MYTASK}\n",
            "",
        ),
        ("type.yaml", "- {summary: 123, project: MYTASK}\n", "summary"),
    ];
    for (name, contents, field) in invalid_cases {
        let input = temp.path().join(name);
        std::fs::write(&input, contents).unwrap();
        let error = error_json(&run(&db, &["import", "file", input.to_str().unwrap()]), 1);
        assert!(
            error["details"]["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|problem| problem["field"] == field)
        );
    }
    assert_eq!(imported_count(&db), 2);
}

#[test]
fn new_formats_are_selected_by_alias_case_insensitive_extension_and_stdin() {
    let temp = TempDir::new().unwrap();
    let formats = [
        ("upper.CSV", "summary,project\nCSV,MYTASK\n", None),
        ("upper.TOML", "[[issue]]\nsummary='TOML'\nproject='MYTASK'\n", None),
        ("upper.YAML", "- {summary: YAML, project: MYTASK}\n", None),
        ("upper.YML", "- {summary: YML extension, project: MYTASK}\n", None),
        ("alias.data", "- {summary: YML, project: MYTASK}\n", Some("yml")),
    ];
    for (index, (name, contents, requested)) in formats.iter().enumerate() {
        let db = temp.path().join(format!("selection-{index}.db"));
        let input = temp.path().join(name);
        create_project(&db, "MYTASK");
        std::fs::write(&input, contents).unwrap();
        let mut args = vec!["import", "file", input.to_str().unwrap(), "--dry-run"];
        if let Some(requested) = requested {
            args.extend(["--format", requested]);
        }
        let report = json(&run(&db, &args));
        let extension = name.rsplit('.').next().unwrap();
        let expected = if requested == &Some("yml") || extension.eq_ignore_ascii_case("yml") {
            "yaml".to_owned()
        } else {
            extension.to_ascii_lowercase()
        };
        assert_eq!(report["format"], expected);
    }

    for (format, contents) in [
        ("toml", "[[issue]]\nsummary='stdin TOML'\nproject='MYTASK'\n"),
        ("yaml", "- {summary: stdin YAML, project: MYTASK}\n"),
        ("yml", "- {summary: stdin YML, project: MYTASK}\n"),
    ] {
        let db = temp.path().join(format!("stdin-{format}.db"));
        create_project(&db, "MYTASK");
        let report = json(&run_with_stdin(&db, &["import", "file", "-", "--format", format, "--dry-run"], contents));
        assert_eq!(report["format"], if format == "yml" { "yaml" } else { format });
    }
}

#[test]
fn invalid_utf8_is_an_input_problem_and_writes_nothing() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let input = temp.path().join("invalid.yaml");
    create_project(&db, "MYTASK");
    std::fs::write(&input, b"- summary: \xff\n  project: MYTASK\n").unwrap();

    let error = error_json(&run(&db, &["import", "file", input.to_str().unwrap()]), 1);
    assert!(
        error["details"]["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|problem| problem["position"] == "input")
    );
    assert_eq!(imported_count(&db), 0);
}

fn imported_count(db: &std::path::Path) -> usize {
    json(&run(db, &["list", "--jql", "project = MYTASK"]))["issues"].as_array().unwrap().len()
}
