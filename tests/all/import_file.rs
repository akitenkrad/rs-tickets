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

    let unsupported = error_json(&run_with_stdin(&db, &["import", "file", "-", "--format", "csv", "--dry-run"], input), 1);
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
