use serde_json::json;
use tempfile::TempDir;

use rs_tickets::store::Store;
use rs_tickets::store::issues::{CreateIssueInput, IssueView};

use crate::support::{NOW, create_project, create_task, error_json, json, run, run_at, run_human};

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

fn issue(store: &Store, key: &str) -> IssueView {
    store.issue(key, false, true).unwrap()
}

fn cli_completion_fixture(db: &std::path::Path, child_count: usize) -> serde_json::Value {
    create_project(db, "MYTASK");
    let parent = json(&run(db, &["create", "--project", "MYTASK", "--type", "Epic", "--summary", "Parent"]));
    for index in 0..child_count {
        json(&run(
            db,
            &[
                "create",
                "--project",
                "MYTASK",
                "--type",
                "Task",
                "--summary",
                &format!("Child {index}"),
                "--parent",
                "MYTASK-1",
            ],
        ));
    }
    parent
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
    let (completed, descendants) = store
        .transition_issue_with_descendants("MYTASK-1", "Done", Some(1), "alias-actor")
        .unwrap();
    assert_eq!(completed.key, "WORK-1");
    assert_eq!(descendants, vec!["WORK-3"]);
}

#[test]
fn transition_with_descendants_completes_only_unfinished_descendants_and_records_events() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let theme = create_store_issue(&mut store, "Epic", "Theme", None);
    let open_task = create_store_issue(&mut store, "Task", "Open task", Some(theme.clone()));
    let done_task = create_store_issue(&mut store, "Task", "Done task", Some(theme.clone()));
    let open_subtask = create_store_issue(&mut store, "Subtask", "Open subtask", Some(done_task.clone()));
    store.transition_issue(&done_task, "Done", Some(1), "setup").unwrap();
    let done_before = issue(&store, &done_task);

    let (completed_theme, completed_descendants) = store.transition_issue_with_descendants(&theme, "Done", Some(1), "bulk-actor").unwrap();

    assert_eq!(completed_theme.status, "Done");
    assert_eq!(completed_descendants, vec![open_task.clone(), open_subtask.clone()]);
    for key in [&theme, &open_task, &open_subtask] {
        let completed = issue(&store, key);
        assert_eq!(completed.status, "Done", "{key}");
        assert_eq!(completed.version, 2, "{key}");
        assert!(completed.resolved.is_some(), "{key}");
        let transitioned = completed
            .history
            .unwrap()
            .into_iter()
            .filter(|event| event.kind == "transitioned")
            .collect::<Vec<_>>();
        assert_eq!(transitioned.len(), 1, "{key}");
        assert_eq!(transitioned[0].actor, "bulk-actor", "{key}");
    }
    let done_after = issue(&store, &done_task);
    assert_eq!(done_after.version, done_before.version);
    assert_eq!(done_after.resolved, done_before.resolved);
    assert_eq!(done_after.history.unwrap().len(), done_before.history.unwrap().len());
}

#[test]
fn descendant_workflow_failure_rolls_back_issues_and_events() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    let parent = create_store_issue(&mut store, "Epic", "Parent", None);
    let allowed_child = create_store_issue(&mut store, "Task", "Allowed", Some(parent.clone()));
    let forbidden_child = create_store_issue(&mut store, "Task", "Forbidden", Some(parent.clone()));
    store.transition_issue(&forbidden_child, "In Progress", Some(1), "setup").unwrap();
    store.allow_transition("MYTASK", Some("To Do"), "Done", None, "test").unwrap();
    let before = [&parent, &allowed_child, &forbidden_child]
        .into_iter()
        .map(|key| {
            let issue = issue(&store, key);
            (key.clone(), issue.status, issue.version, issue.history.unwrap().len())
        })
        .collect::<Vec<_>>();

    let error = store
        .transition_issue_with_descendants(&parent, "Done", Some(1), "bulk-actor")
        .unwrap_err();

    assert!(error.to_string().contains(&forbidden_child), "{error}");
    for (key, status, version, event_count) in before {
        let after = issue(&store, &key);
        assert_eq!(after.status, status, "{key}");
        assert_eq!(after.version, version, "{key}");
        assert_eq!(after.history.unwrap().len(), event_count, "{key}");
    }
}

#[test]
fn non_done_and_already_done_parent_transitions_do_not_touch_descendants() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "Tasks", "test").unwrap();
    store.add_status("MYTASK", "Closed", "done", false, None, "test").unwrap();
    let parent = create_store_issue(&mut store, "Epic", "Parent", None);
    let child = create_store_issue(&mut store, "Task", "Child", Some(parent.clone()));

    let (_, first_descendants) = store.transition_issue_with_descendants(&parent, "In Progress", Some(1), "actor").unwrap();
    assert!(first_descendants.is_empty());
    assert_eq!(issue(&store, &child).status, "To Do");
    store.transition_issue(&parent, "Done", Some(2), "setup").unwrap();
    let child_before = issue(&store, &child);

    let (_, second_descendants) = store.transition_issue_with_descendants(&parent, "Closed", Some(3), "actor").unwrap();

    assert!(second_descendants.is_empty());
    let child_after = issue(&store, &child);
    assert_eq!(child_after.status, child_before.status);
    assert_eq!(child_after.version, child_before.version);
    assert_eq!(child_after.history.unwrap().len(), child_before.history.unwrap().len());
}

#[test]
fn cli_transition_to_done_completes_descendants_in_text_and_json_modes() {
    for json_mode in [false, true] {
        let temp = TempDir::new().unwrap();
        let db = temp.path().join("tickets.db");
        let parent = cli_completion_fixture(&db, 4);

        let output = if json_mode {
            run(&db, &["transition", "MYTASK-1", "Done"])
        } else {
            run_human(&db, "en", &["transition", "MYTASK-1", "Done"])
        };
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            "completed 4 unfinished child issues of MYTASK-1 (MYTASK-2, MYTASK-3, MYTASK-4, …)\n"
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
        for sequence in 2..=5 {
            assert_eq!(json(&run(&db, &["show", &format!("MYTASK-{sequence}")]))["status"], "Done");
        }
    }
}

#[test]
fn japanese_completed_descendants_info_is_localized() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    cli_completion_fixture(&db, 1);
    json(&run(&db, &["status", "add", "MYTASK", "完了", "--category", "done"]));

    let output = run_human(&db, "ja", &["transition", "MYTASK-1", "完了"]);
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "MYTASK-1: To Do → 完了\n");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "MYTASK-1 の未完了の子課題 1 件を完了にしました（MYTASK-2）\n"
    );
    assert_eq!(json(&run(&db, &["show", "MYTASK-2"]))["status"], "完了");
}

fn start_date_fixture(config: &str) -> (TempDir, std::path::PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    std::fs::write(temp.path().join("config.toml"), config).unwrap();
    create_project(&db, "MYTASK");
    json(&run(
        &db,
        &["status", "add", "MYTASK", "今日やる", "--category", "indeterminate", "--pinned"],
    ));
    (temp, db)
}

const SET_START: &str = "[transition]\nset_start_date = true\n";

fn create_dated(db: &std::path::Path, dates: &[&str]) -> serde_json::Value {
    let mut arguments = vec!["create", "--project", "MYTASK", "--type", "Task", "--summary", "Dated"];
    arguments.extend_from_slice(dates);
    json(&run(db, &arguments))
}

/// Moves the issue at noon (Tokyo) of `day` and returns it, checking that nothing was warned.
fn move_on(db: &std::path::Path, day: &str, key: &str, status: &str) -> serde_json::Value {
    let output = run_at(db, &format!("{day}T03:00:00Z"), &["transition", key, status]);
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    json(&output)
}

#[test]
fn start_dates_do_not_follow_transitions_by_default() {
    // Off, absent, of another type, or in a file that cannot be read: nothing changes.
    for config in [
        "",
        "[transition]\nset_start_date = false\n",
        "[transition]\nset_start_date = \"true\"\n",
        "[transition\n",
    ] {
        let (temp, db) = start_date_fixture("");
        create_dated(&db, &[]);
        create_dated(&db, &["--start", "2026-12-20", "--due", "2026-12-25"]);
        std::fs::write(temp.path().join("config.toml"), config).unwrap();
        for (key, start) in [("MYTASK-1", json!(null)), ("MYTASK-2", json!("2026-12-20"))] {
            let moved = json(&run_at(&db, "2026-12-29T03:00:00Z", &["transition", key, "In Progress"]));
            assert_eq!(moved["start"], start, "{config:?}");
            assert_eq!(moved["version"], 2);
        }
    }
}

#[test]
fn starting_an_issue_without_a_start_date_sets_it_in_the_same_change() {
    let (_temp, db) = start_date_fixture(SET_START);
    create_dated(&db, &[]);
    create_dated(&db, &[]);
    let moved = move_on(&db, "2026-12-10", "MYTASK-1", "in progress");
    assert_eq!(moved["start"], "2026-12-10");
    assert_eq!(moved["version"], 2);
    let shown = json(&run(&db, &["show", "MYTASK-1", "--history"]));
    let changes = shown["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["kind"] != "created")
        .map(|event| (event["field"].clone(), event["old"].clone(), event["new"].clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        changes,
        [
            (json!("status"), json!("To Do"), json!("In Progress")),
            (json!("start_date"), json!(null), json!("2026-12-10")),
        ]
    );

    // The category decides, not the name; `done` is another way in when there is no start date.
    json(&run(&db, &["transition", "MYTASK-2", "Done"]));
    assert_eq!(json(&run(&db, &["show", "MYTASK-2"]))["start"], json!(null));
    assert_eq!(move_on(&db, "2026-12-11", "MYTASK-2", "今日やる")["start"], "2026-12-11");
}

#[test]
fn the_first_start_replaces_a_planned_date_and_later_moves_keep_it() {
    let (_temp, db) = start_date_fixture(SET_START);
    for planned in ["2026-12-01", "2026-12-20"] {
        let key = create_dated(&db, &["--start", planned])["key"].as_str().unwrap().to_owned();
        assert_eq!(move_on(&db, "2026-12-10", &key, "In Progress")["start"], "2026-12-10");
        for (day, status) in [
            ("2026-12-11", "今日やる"),
            ("2026-12-12", "To Do"),
            ("2026-12-13", "In Progress"),
            ("2026-12-14", "Done"),
            ("2026-12-15", "In Progress"),
        ] {
            assert_eq!(move_on(&db, day, &key, status)["start"], "2026-12-10", "{day} {status}");
        }
    }
}

#[test]
fn an_issue_created_in_progress_counts_as_started() {
    let (_temp, db) = start_date_fixture(SET_START);
    create_dated(&db, &["--start", "2026-12-01"]);
    // As the import of a Jira issue leaves it: in progress, with no status change recorded.
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute("UPDATE issues SET status = 'In Progress'", [])
        .unwrap();
    assert_eq!(json(&run(&db, &["show", "MYTASK-1"]))["status"], "In Progress");
    move_on(&db, "2026-12-10", "MYTASK-1", "To Do");
    assert_eq!(move_on(&db, "2026-12-11", "MYTASK-1", "In Progress")["start"], "2026-12-01");
}

#[test]
fn a_past_due_date_keeps_the_start_date_and_warns_without_failing() {
    let (_temp, db) = start_date_fixture(SET_START);
    create_dated(&db, &["--due", "2026-12-09"]);
    create_dated(&db, &["--start", "2026-12-01", "--due", "2026-12-09"]);
    create_dated(&db, &["--due", "2026-12-10"]);
    for (key, start) in [("MYTASK-1", json!(null)), ("MYTASK-2", json!("2026-12-01"))] {
        let output = run_at(&db, "2026-12-10T03:00:00Z", &["transition", key, "In Progress"]);
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            format!("warning: start date unchanged for {key} (due 2026-12-09): today (2026-12-10) is after the due date\n")
        );
        let moved = json(&output);
        assert_eq!(moved["status"], "In Progress");
        assert_eq!(moved["start"], start);
        assert_eq!(moved["version"], 2);
    }
    assert_eq!(move_on(&db, "2026-12-10", "MYTASK-3", "In Progress")["start"], "2026-12-10");

    create_dated(&db, &["--due", "2026-12-01"]);
    let japanese = run_human(&db, "ja", &["transition", "MYTASK-4", "In Progress"]);
    assert_eq!(
        String::from_utf8(japanese.stderr).unwrap(),
        "警告: MYTASK-4 (期限 2026-12-01) の開始日は変えませんでした．今日 (2026-12-02) が期限を過ぎています\n"
    );
}

// Windows does not honor TZ, so the local date there is not under the test's control.
#[cfg(unix)]
#[test]
fn the_start_date_is_the_local_date_of_the_transition() {
    let (_temp, db) = start_date_fixture(SET_START);
    create_dated(&db, &["--due", "2026-12-11"]);
    let moved = json(&run_at(&db, "2026-12-10T15:30:00Z", &["transition", "MYTASK-1", "In Progress"]));
    assert_eq!(moved["start"], "2026-12-11");
}
