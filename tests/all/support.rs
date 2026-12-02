use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

pub const NOW: &str = "2026-12-02T03:04:05.678Z";

pub fn run(db: &Path, args: &[&str]) -> Output {
    command(db, args).output().unwrap()
}

pub fn run_at(db: &Path, now: &str, args: &[&str]) -> Output {
    let mut command = command(db, args);
    command.env("RS_TICKETS_NOW", now);
    command.output().unwrap()
}

pub fn run_with_stdin(db: &Path, args: &[&str], stdin: &str) -> Output {
    let mut child = command(db, args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

pub fn run_human(db: &Path, lang: &str, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command
        .arg("--db")
        .arg(db)
        .args(["--lang", lang])
        .args(args)
        .env("RS_TICKETS_NOW", NOW)
        .env("TZ", "Asia/Tokyo");
    command.output().unwrap()
}

pub fn text(output: &Output) -> String {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout.clone()).unwrap()
}

pub fn json(output: &Output) -> serde_json::Value {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice(&output.stdout).unwrap()
}

pub fn issue_keys(value: &serde_json::Value) -> Vec<String> {
    value["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["key"].as_str().unwrap().to_owned())
        .collect()
}

pub fn error_json(output: &Output, code: i32) -> serde_json::Value {
    assert_eq!(output.status.code(), Some(code), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stdout.is_empty());
    serde_json::from_slice(&output.stderr).unwrap()
}

pub fn create_project(db: &Path, key: &str) {
    json(&run(db, &["project", "create", key, "--name", key]));
}

pub fn create_task(db: &Path, summary: &str) -> serde_json::Value {
    json(&run(db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", summary]))
}

fn command(db: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command
        .arg("--db")
        .arg(db)
        .arg("--json")
        .args(args)
        .env("RS_TICKETS_NOW", NOW)
        .env("TZ", "Asia/Tokyo");
    command
}
