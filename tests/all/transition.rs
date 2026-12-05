use serde_json::json;
use tempfile::TempDir;

use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;

use crate::support::{NOW, create_project, create_task, error_json, json, run, run_human};

fn create_store_issue(store: &mut Store, issue_type: &str, summary: &str, parent: Option<String>) -> String {
    store
        .create_issue(
            CreateIssueInput {
                project: "MYTASK".into(),
                issue_type: issue_type.into(),
                summary: summary.into(),
                parent,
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
        .key
}

#[test]
fn transitions_lists_default_and_configured_candidates() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "Flow");
    let defaults = json(&run(&db, &["transitions", "MYTASK-1"]));
    assert_eq!(defaults["current"], "To Do");
    assert_eq!(defaults["available"].as_array().unwrap().len(), 2);
    json(&run(
        &db,
        &["workflow", "allow", "MYTASK", "--from", "To Do", "--to", "In Progress", "--name", "Start"],
    ));
    let configured = json(&run(&db, &["transitions", "MYTASK-1"]));
    assert_eq!(
        configured["available"],
        json!([{"status":"In Progress","category":"indeterminate","name":"Start"}])
    );
}

#[test]
fn transition_sets_clears_resolved_and_same_status_is_no_op() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "Flow");
    let done = json(&run(&db, &["transition", "MYTASK-1", "Done"]));
    assert_eq!(done["resolved"], NOW);
    assert_eq!(done["version"], 2);
    let same = json(&run(&db, &["transition", "MYTASK-1", "Done", "--if-version", "2"]));
    assert_eq!(same["version"], 2);
    let reopened = json(&run(&db, &["transition", "MYTASK-1", "To Do"]));
    assert_eq!(reopened["resolved"], json!(null));
    assert_eq!(reopened["version"], 3);
}

#[test]
fn transition_enforces_workflow_and_optimistic_lock() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    create_task(&db, "Flow");
    json(&run(&db, &["workflow", "allow", "MYTASK", "--from", "To Do", "--to", "In Progress"]));
    assert_eq!(error_json(&run(&db, &["transition", "MYTASK-1", "Done"]), 1)["code"], "workflow");
    assert_eq!(
        error_json(&run(&db, &["transition", "MYTASK-1", "In Progress", "--if-version", "7"]), 2)["code"],
        "conflict"
    );
    let shown = json(&run(&db, &["show", "MYTASK-1"]));
    assert_eq!(shown["status"], "To Do");
    assert_eq!(shown["version"], 1);
}

#[test]
fn unfinished_descendants_resolves_aliases_and_excludes_done_issues() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let epic = create_store_issue(&mut store, "Epic", "Epic", None);
    let task = create_store_issue(&mut store, "Task", "Done task", Some(epic.clone()));
    let subtask = create_store_issue(&mut store, "Subtask", "Open subtask", Some(task.clone()));
    let task_version = store.issue(&task, false, false).unwrap().version;
    store.transition_issue(&task, "Done", Some(task_version), "test").unwrap();
    store.rename_project("MYTASK", "WORK", None, "test").unwrap();

    assert_eq!(
        store.unfinished_descendants("MYTASK-1").unwrap(),
        vec![(subtask.replace("MYTASK", "WORK"), "To Do".to_owned())]
    );
}

#[test]
fn transition_to_done_warns_on_stderr_in_text_and_json_modes() {
    for json_mode in [false, true] {
        let temp = TempDir::new().unwrap();
        let db = temp.path().join("tickets.db");
        create_project(&db, "MYTASK");
        let parent = json(&run(&db, &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "Parent"]));
        json(&run(
            &db,
            &[
                "create",
                "--project",
                "MYTASK",
                "--type",
                "Task",
                "--summary",
                "Child",
                "--parent",
                "MYTASK-1",
            ],
        ));

        let output = if json_mode {
            run(&db, &["transition", "MYTASK-1", "Done"])
        } else {
            run_human(&db, "en", &["transition", "MYTASK-1", "Done"])
        };
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "warning: MYTASK-1 has 1 unfinished child issue (MYTASK-2)\n"
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        if json_mode {
            assert_eq!(stdout.lines().count(), 1, "{stdout}");
            let transitioned: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            assert_eq!(transitioned["status"], "Done");
            assert_eq!(
                transitioned.as_object().unwrap().keys().collect::<Vec<_>>(),
                parent.as_object().unwrap().keys().collect::<Vec<_>>()
            );
        } else {
            assert_eq!(stdout, "MYTASK-1: To Do → Done\n");
        }
        assert_eq!(json(&run(&db, &["show", "MYTASK-1"]))["status"], "Done");
    }
}

#[test]
fn japanese_transition_warning_is_localized() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    json(&run(&db, &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "Parent"]));
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Child",
            "--parent",
            "MYTASK-1",
        ],
    ));

    let output = run_human(&db, "ja", &["transition", "MYTASK-1", "Done"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "警告: MYTASK-1 には未完了の子課題が 1 件あります（MYTASK-2）\n"
    );
}
