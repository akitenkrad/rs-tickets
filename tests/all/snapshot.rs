use std::fs;

use clap::Parser as _;
use rs_tickets::cli::Cli;
use rs_tickets::commands;

use crate::support::{NOW, error_json, json, run, run_at, toml_string};

fn configure(db: &std::path::Path, snapshot: &std::path::Path) {
    fs::write(
        db.parent().unwrap().join("config.toml"),
        format!("[snapshot]\npath = {}\n", toml_string(&snapshot.display().to_string())),
    )
    .unwrap();
}

fn assert_automatic_write(db: &std::path::Path, snapshot: &std::path::Path, args: &[&str]) -> serde_json::Value {
    fs::write(snapshot, "sentinel").unwrap();
    json(&run(db, args));
    serde_json::from_slice(&fs::read(snapshot).unwrap()).unwrap()
}

#[test]
fn automatic_snapshot_follows_successful_writes_but_not_reads_or_failures() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let snapshot = directory.path().join("snapshot.json");
    configure(&db, &snapshot);

    let project = assert_automatic_write(&db, &snapshot, &["project", "create", "MYTASK", "--name", "My tasks"]);
    let project_revision = project["revision"].as_i64().unwrap();
    let created = assert_automatic_write(
        &db,
        &snapshot,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Snapshot task",
            "--description",
            "Body [[Notes/Page]]",
        ],
    );
    assert!(created["revision"].as_i64().unwrap() > project_revision);

    let edited = assert_automatic_write(&db, &snapshot, &["edit", "MYTASK-1", "--summary", "Edited"]);
    let transitioned = assert_automatic_write(&db, &snapshot, &["transition", "MYTASK-1", "In Progress"]);
    let sprint = assert_automatic_write(&db, &snapshot, &["sprint", "create", "--project", "MYTASK"]);
    assert!(edited["revision"].as_i64() < transitioned["revision"].as_i64());
    assert!(transitioned["revision"].as_i64() < sprint["revision"].as_i64());
    let undone = assert_automatic_write(&db, &snapshot, &["undo", "--yes"]);
    assert!(
        undone["revision"].as_i64().unwrap() > sprint["revision"].as_i64().unwrap(),
        "sprint revision {}, undo revision {}",
        sprint["revision"],
        undone["revision"]
    );

    fs::write(&snapshot, "read sentinel").unwrap();
    json(&run(&db, &["list"]));
    assert_eq!(fs::read_to_string(&snapshot).unwrap(), "read sentinel");

    fs::write(&snapshot, "failure sentinel").unwrap();
    let failure = run(&db, &["edit", "MISSING-1", "--summary", "No"]);
    assert_eq!(failure.status.code(), Some(1));
    assert_eq!(fs::read_to_string(&snapshot).unwrap(), "failure sentinel");
}

#[test]
fn snapshot_content_is_complete_compact_and_byte_deterministic() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let configured = directory.path().join("configured.json");
    let first = directory.path().join("first.json");
    let second = directory.path().join("second.json");
    configure(&db, &configured);
    json(&run(&db, &["project", "create", "MYTASK", "--name", "My tasks"]));
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "Snapshot task",
            "--due",
            "2026-12-02",
            "--description",
            "Secret body [[Notes/Page]]",
        ],
    ));
    json(&run(&db, &["comment", "MYTASK-1", "--body", "First comment"]));
    json(&run(&db, &["sprint", "create", "--project", "MYTASK"]));

    json(&run_at(&db, NOW, &["snapshot", "--out", first.to_str().unwrap()]));
    json(&run_at(&db, NOW, &["snapshot", "--out", second.to_str().unwrap()]));
    assert_eq!(fs::read(&first).unwrap(), fs::read(&second).unwrap());

    let value: serde_json::Value = serde_json::from_slice(&fs::read(first).unwrap()).unwrap();
    assert_eq!(value["schema"], "rs-tickets.snapshot/v1");
    assert_eq!(value["generated_at"], NOW);
    assert_eq!(value["today"], "2026-12-02");
    assert_eq!(value["projects"][0]["key"], "MYTASK");
    assert_eq!(
        value["projects"][0]["priorities"],
        serde_json::json!([
            {"name":"Highest","position":0},
            {"name":"High","position":1},
            {"name":"Medium","position":2},
            {"name":"Low","position":3},
            {"name":"Lowest","position":4}
        ])
    );
    let issue = &value["issues"][0];
    assert_eq!(issue["schema"], "rs-tickets.issue/v1");
    assert!(issue.get("description").is_none());
    assert_eq!(issue["has_description"], true);
    assert_eq!(issue["comment_count"], 1);
    assert_eq!(issue["note_links"], serde_json::json!(["Notes/Page"]));
    assert_eq!(issue["due_state"], "today");
    assert_eq!(value["sprints"][0]["schema"], "rs-tickets.sprint/v1");
    assert!(value["links"].as_array().unwrap().is_empty());
}

#[test]
fn snapshot_issues_use_project_then_numeric_sequence_order() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    json(&run(&db, &["project", "create", "MYTASK", "--name", "My tasks"]));
    for sequence in 1..=11 {
        json(&run(
            &db,
            &[
                "create",
                "--project",
                "MYTASK",
                "--type",
                "Task",
                "--summary",
                &format!("Task {sequence}"),
            ],
        ));
    }
    let snapshot = json(&run(
        &db,
        &["snapshot", "--out", directory.path().join("snapshot.json").to_str().unwrap()],
    ));
    let keys = snapshot["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["key"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    let expected = (1..=11).map(|sequence| format!("MYTASK-{sequence}")).collect::<Vec<_>>();
    assert_eq!(keys, expected);
}

#[test]
fn snapshot_write_failure_warns_keeps_json_valid_and_removes_the_temporary_file() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let destination = directory.path().join("snapshot-target");
    fs::create_dir(&destination).unwrap();
    configure(&db, &destination);

    let output = run(&db, &["project", "create", "MYTASK", "--name", "My tasks"]);
    assert!(output.status.success());
    let stdout: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stdout["schema"], "rs-tickets.project/v1");
    assert!(String::from_utf8_lossy(&output.stderr).contains("warning"));
    let temporary_prefix = ".snapshot-target.tmp-";
    assert!(
        !fs::read_dir(directory.path())
            .unwrap()
            .any(|entry| entry.unwrap().file_name().to_string_lossy().starts_with(temporary_prefix))
    );
}

#[test]
fn snapshot_without_an_output_or_configured_path_is_invalid() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let error = error_json(&run(&db, &["snapshot"]), 1);
    assert_eq!(error["code"], "invalid");
}

#[test]
fn write_command_classification_is_centralized_and_covers_every_command_family() {
    let writes = [
        &["project", "create", "P", "--name", "P"][..],
        &["project", "require", "P", "--type", "Task", "--field", "due_date"],
        &["project", "unrequire", "P", "--type", "Task", "--field", "due_date"],
        &["create", "--project", "P", "--type", "Task", "--summary", "S"],
        &["edit", "P-1", "--summary", "S"],
        &["transition", "P-1", "Done"],
        &["comment", "P-1", "--body", "B"],
        &["link", "P-1", "--relates", "P-2"],
        &["unlink", "P-1", "--relates", "P-2"],
        &["status", "add", "P", "Review", "--category", "new"],
        &["status", "pin", "P", "Review"],
        &["status", "unpin", "P", "Review"],
        &["workflow", "allow", "P", "--to", "Done"],
        &["workflow", "clear", "P"],
        &["restore", "/tmp/export"],
        &["import", "jira", "--site", "site", "--project", "P", "--phase", "fetch"],
        &["import", "jira", "--site", "site", "--project", "P", "--phase", "convert"],
        &["sprint", "create", "--project", "P"],
        &["sprint", "edit", "1", "--name", "S"],
        &["sprint", "start", "1"],
        &["sprint", "complete", "1", "--carry-over", "backlog"],
        &["sprint", "add", "1", "P-1"],
        &["sprint", "remove", "P-1"],
        &["undo", "--yes"],
        &["view", "save", "--project", "P", "V", "--jql", "project = P"],
        &["view", "rename", "--project", "P", "V", "W"],
        &["view", "delete", "--project", "P", "W", "--yes"],
    ];
    for args in writes {
        let cli = Cli::try_parse_from(std::iter::once("rs-tickets").chain(args.iter().copied())).unwrap();
        assert!(commands::writes_database(&cli.command), "expected write command: {args:?}");
    }

    let reads = [
        &["doctor"][..],
        &["project", "show", "P"],
        &["project", "list"],
        &["show", "P-1"],
        &["transitions", "P-1"],
        &["list"],
        &["stats"],
        &["pick", "S"],
        &["export", "--format", "jsonl", "--out", "/tmp/export"],
        &["backup", "--dir", "/tmp/backup"],
        &["import", "verify", "--site", "site", "--project", "P"],
        &["sprint", "list", "--project", "P"],
        &["sprint", "show", "1"],
        &["sprint", "burndown", "1"],
        &["snapshot", "--out", "/tmp/snapshot.json"],
        &["undo"],
        &["undo", "--list"],
        &["view", "list", "--project", "P"],
        &["view", "show", "--project", "P", "V"],
        &["view", "delete", "--project", "P", "V"],
    ];
    for args in reads {
        let cli = Cli::try_parse_from(std::iter::once("rs-tickets").chain(args.iter().copied())).unwrap();
        assert!(!commands::writes_database(&cli.command), "expected read command: {args:?}");
    }
}
