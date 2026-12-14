use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

use crate::support::{NOW, json, run, run_human, set_test_time_zone, text};

const HOSTILE: &str = "red\u{1b}[31m\rbreak\u{9b}end";

fn assert_human_output_is_sanitized(output: std::process::Output) -> String {
    let output = text(&output);
    assert!(!output.contains('\u{1b}'), "raw ESC in {output:?}");
    assert!(!output.contains('\r'), "raw CR in {output:?}");
    assert!(!output.contains('\u{9b}'), "raw C1 in {output:?}");
    for escaped in [r"\u{1b}", r"\u{d}", r"\u{9b}"] {
        assert!(output.contains(escaped), "missing {escaped:?} in {output:?}");
    }
    output
}

fn populated_database() -> (TempDir, std::path::PathBuf, String) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    json(&run(&db, &["project", "create", "MYTASK", "--name", HOSTILE]));
    let description = format!("first line\nsecond\tline {HOSTILE}");
    json(&run(
        &db,
        &[
            "--actor",
            HOSTILE,
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            HOSTILE,
            "--description",
            &description,
        ],
    ));
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection
        .execute("INSERT INTO labels(issue_key, label) VALUES ('MYTASK-1', ?1)", [HOSTILE])
        .unwrap();
    drop(connection);
    json(&run(&db, &["comment", "MYTASK-1", "--body", HOSTILE]));
    let sprint = json(&run(
        &db,
        &["sprint", "create", "--project", "MYTASK", "--name", HOSTILE, "--goal", HOSTILE],
    ));
    (temp, db, sprint["id"].as_i64().unwrap().to_string())
}

#[test]
fn human_stdout_sanitizes_show_lists_sprint_project_messages_and_log() {
    let (_temp, db, sprint_id) = populated_database();

    let shown = assert_human_output_is_sanitized(run_human(&db, "en", &["show", "MYTASK-1", "--comments"]));
    assert!(shown.contains("first line\nsecond\tline"), "newlines and tabs changed: {shown:?}");

    for args in [vec!["list"], vec!["list", "--tree"], vec!["project", "list"]] {
        assert_human_output_is_sanitized(run_human(&db, "en", &args));
    }
    assert_human_output_is_sanitized(run_human(&db, "en", &["sprint", "show", &sprint_id]));
    assert_human_output_is_sanitized(run_human(&db, "en", &["log"]));

    assert_human_output_is_sanitized(run_human(
        &db,
        "en",
        &["create", "--project", "MYTASK", "--type", "Task", "--summary", HOSTILE],
    ));
    let edited = format!("{HOSTILE} edited");
    assert_human_output_is_sanitized(run_human(&db, "en", &["edit", "MYTASK-2", "--summary", &edited]));
}

#[test]
fn json_output_round_trips_original_control_characters() {
    let (_temp, db, _sprint_id) = populated_database();

    let shown = json(&run(&db, &["show", "MYTASK-1", "--comments"]));
    assert_eq!(shown["summary"], HOSTILE);
    assert_eq!(shown["description"], format!("first line\nsecond\tline {HOSTILE}"));
    assert_eq!(shown["labels"], serde_json::json!([HOSTILE]));
    assert_eq!(shown["comments"][0]["body"], HOSTILE);
}

#[test]
fn human_stderr_sanitizes_values_in_errors() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let missing = format!("MISSING{HOSTILE}");
    let output = run_human(&db, "en", &["show", &missing]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!stderr.contains('\u{1b}'), "raw ESC in {stderr:?}");
    assert!(!stderr.contains('\r'), "raw CR in {stderr:?}");
    assert!(!stderr.contains('\u{9b}'), "raw C1 in {stderr:?}");
    assert!(stderr.contains(r"\u{1b}"), "{stderr:?}");
    assert!(stderr.contains(r"\u{d}"), "{stderr:?}");
    assert!(stderr.contains(r"\u{9b}"), "{stderr:?}");
}

#[test]
fn json_errors_remain_json_and_restore_original_values() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let missing = format!("MISSING{HOSTILE}");
    let output = run(&db, &["show", &missing]);
    assert_eq!(output.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert!(error["message"].as_str().unwrap().contains(&missing));
}

#[test]
fn terminal_text_preserves_layout_controls_and_does_not_double_escape() {
    let sanitized = rs_tickets::output::sanitize_terminal(HOSTILE);
    assert_eq!(rs_tickets::output::sanitize_terminal_text(&sanitized), sanitized);
    assert_eq!(
        rs_tickets::output::sanitize_terminal_text("line one\n\tline two\r"),
        "line one\n\tline two\\u{d}"
    );
}

#[test]
fn parse_errors_with_control_characters_are_sanitized_for_humans() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command.args(["--lang", HOSTILE, "list"]).env("RS_TICKETS_NOW", NOW);
    set_test_time_zone(&mut command);
    let output = command.output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!stderr.contains('\u{1b}'), "raw ESC in {stderr:?}");
    assert!(!stderr.contains('\r'), "raw CR in {stderr:?}");
    assert!(!stderr.contains('\u{9b}'), "raw C1 in {stderr:?}");
}
