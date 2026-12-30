use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::{TempDir, tempdir};

use super::support::{json, set_test_time_zone};

struct Ledgers(TempDir);

impl Ledgers {
    fn new() -> Self {
        let env = Self(tempdir().unwrap());
        for (store, project) in [("alpha", "TASK"), ("beta", "WORK")] {
            env.ok(&["store", "init", store]);
            env.ok(&["--store", store, "project", "create", project, "--name", "Example"]);
        }
        env
    }

    fn data(&self) -> PathBuf {
        super::sync_test_env::data_dir(self.0.path())
    }

    fn root(&self, store: &str) -> PathBuf {
        self.data().join("stores").join(store)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
        command
            .current_dir(self.0.path())
            .args(["--json", "--lang", "en"])
            .args(args)
            .env("RS_TICKETS_NOW", "2026-12-02T03:04:05.678Z");
        super::sync_test_env::isolate(&mut command, self.0.path());
        set_test_time_zone(&mut command);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> Value {
        json(&self.run(args))
    }

    fn list(&self, store: &str) -> Vec<Value> {
        let project = if store == "alpha" { "TASK" } else { "WORK" };
        self.ok(&["--store", store, "sprint", "list", "--project", project])["sprints"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn create(&self, store: &str, project: &str, end: &str, goal: &str) -> Value {
        self.ok(&[
            "--store",
            store,
            "sprint",
            "create",
            "--project",
            project,
            "--name",
            "Shared sprint",
            "--start",
            "2026-12-02",
            "--end",
            end,
            "--goal",
            goal,
        ])
    }

    fn fail_writes_on_beta(&self, event: &str) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(self.root("beta").join("local/tickets.db")).unwrap();
        conn.execute_batch(&format!(
            "CREATE TRIGGER fail_sprint BEFORE {event} ON sprints
            BEGIN SELECT RAISE(ABORT, 'write blocked for test'); END;"
        ))
        .unwrap();
        conn
    }
}

fn failed(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn statuses(report: &Value) -> [String; 2] {
    std::array::from_fn(|i| report["results"][i]["status"].as_str().unwrap().to_owned())
}

fn logs(path: &Path) -> String {
    fs::read_dir(path)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() { logs(&path) } else { fs::read_to_string(path).unwrap() }
        })
        .collect()
}

#[test]
fn groups_use_uids_across_different_numbers_and_keep_local_data_private() {
    let env = Ledgers::new();
    env.create("beta", "WORK", "2026-12-11", "private-beta");
    let created = env.ok(&["sprint", "create", "--stores", "alpha:TASK,beta:WORK", "--start", "2026-12-14"]);
    assert_eq!(statuses(&created), ["applied", "applied"]);
    assert_eq!(created["results"][0]["sprint"]["id"], 1);
    assert_eq!(created["results"][1]["sprint"]["id"], 2);
    assert_eq!(created["results"][0]["sprint"]["name"], created["results"][1]["sprint"]["name"]);
    for (store, project, id, goal) in [("alpha", "TASK", "1", "private-alpha"), ("beta", "WORK", "2", "private-beta")] {
        let issue = env.ok(&[
            "--store",
            store,
            "create",
            "--project",
            project,
            "--type",
            "Task",
            "--summary",
            "Example task",
        ]);
        env.ok(&["--store", store, "sprint", "add", id, issue["key"].as_str().unwrap()]);
        env.ok(&["--store", store, "sprint", "edit", id, "--goal", goal]);
    }
    let edited = env.run(&["--store", "alpha", "sprint", "edit", "1", "--end", "2026-12-19"]);
    assert!(edited.status.success(), "{edited:?}");
    assert!(String::from_utf8_lossy(&edited.stderr).contains("Other sides were not changed"));
    let groups = env.ok(&["sprint", "groups"]);
    assert_eq!(groups["groups"].as_array().unwrap().len(), 1);
    assert_eq!(groups["groups"][0]["mismatch"], true);

    env.ok(&["sprint", "edit", "alpha:1", "--linked", "--end", "2026-12-21"]);
    env.ok(&["sprint", "start", "alpha:1", "--linked"]);
    env.ok(&["--store", "alpha", "sprint", "complete", "1", "--carry-over", "backlog"]);
    let report = env.ok(&["sprint", "complete", "alpha:1", "--linked", "--carry-over", "new"]);
    assert_eq!(statuses(&report), ["applied", "applied"]);
    assert_eq!(env.list("alpha").len(), 2);
    assert_eq!(env.list("beta").len(), 3);
    for (store, other, other_key) in [("alpha", "beta", "WORK-1"), ("beta", "alpha", "TASK-1")] {
        let ops = logs(&env.root(store).join("ops"));
        for forbidden in [other, &format!("private-{other}"), other_key] {
            assert!(!ops.contains(forbidden), "{store} contains {forbidden}");
        }
    }
    env.ok(&["sprint", "unlink", "alpha:1"]);
    assert_eq!(env.list("alpha").len(), 2);
}

#[test]
fn shows_candidates_then_links_and_unlinks_without_changing_sprints() {
    let env = Ledgers::new();
    env.create("alpha", "TASK", "2026-12-08", "alpha goal");
    env.create("beta", "WORK", "2026-12-08", "beta goal");
    let groups = env.ok(&["sprint", "groups"]);
    assert!(groups["groups"].as_array().unwrap().is_empty());
    assert_eq!(groups["candidates"].as_array().unwrap().len(), 1);
    env.ok(&["--store", "beta", "sprint", "edit", "1", "--end", "2026-12-10"]);
    let linked = env.ok(&["sprint", "link", "alpha:1", "beta:1"]);
    assert_eq!(linked["mismatch"], true);
    assert_eq!(env.list("beta")[0]["end"], "2026-12-10");
    env.ok(&["sprint", "unlink", "alpha:1"]);
    assert_eq!(env.list("alpha").len(), 1);
    assert_eq!(env.list("beta").len(), 1);
    assert_eq!(statuses(&env.ok(&["sprint", "link", "alpha:1", "beta:1"])), ["applied", "applied"]);
}

#[test]
fn preflight_leaves_both_ledgers_unchanged_and_a_broken_file_is_preserved() {
    let env = Ledgers::new();
    env.ok(&["sprint", "create", "--stores", "alpha,beta"]);
    env.create("beta", "WORK", "2026-12-10", "");
    env.ok(&["--store", "beta", "sprint", "start", "2"]);
    let before = [env.list("alpha"), env.list("beta")];
    let report = failed(&env.run(&["sprint", "start", "alpha:1", "--linked"]));
    assert_eq!(statuses(&report), ["failed", "failed"]);
    assert_eq!([env.list("alpha"), env.list("beta")], before);

    let file = env.data().join("sprint-groups.toml");
    for broken in ["groups = [", "[[groups]]\n[members]\nalpha = 'not-a-uid'\n"] {
        fs::write(&file, broken).unwrap();
        assert!(!env.run(&["sprint", "create", "--stores", "alpha,beta"]).status.success());
        assert_eq!(fs::read_to_string(&file).unwrap(), broken);
        assert_eq!([env.list("alpha"), env.list("beta")], before);
    }
}

#[test]
fn group_create_retries_only_the_failed_ledger() {
    let env = Ledgers::new();
    let conn = env.fail_writes_on_beta("INSERT");
    let args = ["sprint", "create", "--stores", "alpha,beta"];
    let report = failed(&env.run(&args));
    assert_eq!(statuses(&report), ["applied", "failed"]);
    assert!(report["results"][1]["reason"].as_str().unwrap().contains("write blocked"));
    assert!(env.list("beta").is_empty());
    let first = env.list("alpha");
    assert_eq!(first.len(), 1);
    // The original target project is kept even if omission would now be ambiguous.
    env.ok(&["--store", "beta", "project", "create", "EXTRA", "--name", "Example"]);
    conn.execute_batch("DROP TRIGGER fail_sprint").unwrap();
    assert_eq!(statuses(&env.ok(&args)), ["already", "applied"]);
    assert_eq!(env.list("alpha"), first);
    assert_eq!(env.list("beta")[0]["start"], first[0]["start"]);
    assert_eq!(env.list("beta").len(), 1);
}

#[test]
fn link_create_reuses_its_planned_fields_even_if_the_source_was_edited() {
    let env = Ledgers::new();
    env.create("alpha", "TASK", "2026-12-08", "local goal");
    let conn = env.fail_writes_on_beta("INSERT");
    let args = ["sprint", "link", "alpha:1", "--create", "beta"];
    assert_eq!(statuses(&failed(&env.run(&args))), ["already", "failed"]);
    env.ok(&["--store", "alpha", "sprint", "edit", "1", "--end", "2026-12-09"]);
    conn.execute_batch("DROP TRIGGER fail_sprint").unwrap();
    assert_eq!(statuses(&env.ok(&args)), ["already", "applied"]);
    assert_eq!(env.list("beta")[0]["end"], "2026-12-08");
    assert_eq!(env.list("beta")[0]["goal"], "");
    assert_eq!(statuses(&env.ok(&args)), ["already", "already"]);
    assert_eq!(env.list("beta").len(), 1);
}

#[test]
fn complete_new_retries_atomically_per_ledger_with_the_original_dates() {
    let env = Ledgers::new();
    env.create("alpha", "TASK", "2026-12-08", "");
    env.create("beta", "WORK", "2026-12-10", "");
    env.ok(&["sprint", "link", "alpha:1", "beta:1"]);
    env.ok(&["sprint", "start", "alpha:1", "--linked"]);
    let conn = env.fail_writes_on_beta("INSERT");
    let args = ["sprint", "complete", "alpha:1", "--linked", "--carry-over", "new"];
    assert_eq!(statuses(&failed(&env.run(&args))), ["applied", "failed"]);
    assert_eq!(env.list("beta")[0]["state"], "active");
    conn.execute_batch("DROP TRIGGER fail_sprint").unwrap();
    let retry = env.command(&args).env("RS_TICKETS_NOW", "2027-01-02T03:04:05.678Z").output().unwrap();
    assert_eq!(statuses(&json(&retry)), ["already", "applied"]);
    for store in ["alpha", "beta"] {
        let sprints = env.list(store);
        assert_eq!(sprints.len(), 2);
        assert_eq!(sprints[0]["start"], "2026-12-11");
        assert_eq!(sprints[0]["end"], "2026-12-17");
        assert_eq!(sprints[1]["state"], "closed");
    }
    assert_eq!(statuses(&env.ok(&args)), ["already", "already"]);
}

#[test]
fn shared_point_send_settings_allow_a_ledger_local_override() {
    let env = Ledgers::new();
    let key = "points.suggest.external";
    assert_eq!(env.ok(&["--store", "alpha", "config", "get", key])["value"], true);
    env.ok(&["--store", "alpha", "config", "set", key, "false"]);
    assert_eq!(env.ok(&["--store", "beta", "config", "get", key])["value"], false);
    env.ok(&["--store", "beta", "config", "set", "--ledger", key, "true"]);
    assert_eq!(env.ok(&["--store", "beta", "config", "get", key])["value"], true);
    assert_eq!(env.ok(&["--store", "beta", "config", "get", "--ledger", key])["value"], true);
    env.ok(&["--store", "beta", "config", "unset", "--ledger", key]);
    assert_eq!(env.ok(&["--store", "beta", "config", "get", key])["value"], false);
}

#[test]
fn carry_over_uses_each_project_of_a_linked_destination_and_recovers_mixed_states() {
    let env = Ledgers::new();
    env.create("beta", "WORK", "2026-12-08", "");
    env.ok(&["sprint", "create", "--stores", "alpha,beta"]);
    env.ok(&["sprint", "create", "--stores", "alpha,beta", "--name", "Next"]);
    let issue = env.ok(&["--store", "beta", "create", "--project", "WORK", "--type", "Task", "--summary", "Example"]);
    let issue = issue["key"].as_str().unwrap();
    env.ok(&["--store", "beta", "sprint", "add", "2", issue]);
    env.ok(&["--store", "alpha", "sprint", "start", "1"]);
    env.ok(&["--store", "alpha", "sprint", "complete", "1", "--carry-over", "backlog"]);

    assert!(
        !env.run(&["sprint", "complete", "alpha:1", "--linked", "--carry-over", "beta:1"])
            .status
            .success()
    );
    assert_eq!(env.ok(&["--store", "beta", "sprint", "show", "2"])["state"], "future");
    let output = env.ok(&["sprint", "complete", "alpha:1", "--linked", "--carry-over", "2"]);
    assert_eq!(statuses(&output), ["already", "applied"]);
    assert_eq!(env.ok(&["--store", "beta", "show", issue])["sprint"]["id"], 3);
}

#[test]
fn delete_requires_confirmation_and_can_retry_using_a_deleted_source_number() {
    let env = Ledgers::new();
    env.ok(&["sprint", "create", "--stores", "alpha,beta"]);
    env.ok(&["--store", "beta", "create", "--project", "WORK", "--type", "Task", "--summary", "Example"]);
    env.ok(&["--store", "beta", "sprint", "add", "1", "WORK-1"]);
    let preview = failed(&env.run(&["sprint", "delete", "alpha:1", "--linked"]));
    assert_eq!(preview["results"][0]["issue_count"], 0);
    assert_eq!(preview["results"][1]["issue_count"], 1);
    assert_eq!([env.list("alpha").len(), env.list("beta").len()], [1, 1]);

    let conn = env.fail_writes_on_beta("DELETE");
    let args = ["sprint", "delete", "alpha:1", "--linked", "--yes"];
    assert_eq!(statuses(&failed(&env.run(&args))), ["applied", "failed"]);
    assert!(env.list("alpha").is_empty());
    assert_eq!(env.list("beta").len(), 1);
    conn.execute_batch("DROP TRIGGER fail_sprint").unwrap();
    assert_eq!(statuses(&env.ok(&args)), ["already", "applied"]);
    assert!(env.list("beta").is_empty());
}

#[test]
fn lists_a_deleted_or_unregistered_side_alongside_the_available_sprint() {
    let env = Ledgers::new();
    env.ok(&["sprint", "create", "--stores", "alpha,beta"]);
    env.ok(&["--store", "beta", "sprint", "delete", "1", "--yes"]);
    let report = env.ok(&["sprint", "groups"]);
    assert!(report["groups"][0]["sides"][1]["sprint"].is_null());
    assert_eq!(report["groups"][0]["sides"][1]["reason"], "Unavailable");
    assert_eq!(report["groups"][0]["sides"][0]["sprint"]["id"], 1);
    env.ok(&["store", "remove", "beta"]);
    let report = env.ok(&["sprint", "groups"]);
    assert!(report["groups"][0]["sides"][1]["sprint"].is_null());
    assert_eq!(report["groups"][0]["sides"][0]["sprint"]["id"], 1);
    env.ok(&["--store", "alpha", "sprint", "start", "1"]);
}

#[cfg(unix)]
#[test]
fn each_ledger_applies_its_external_send_policy_before_starting_the_process() {
    let env = Ledgers::new();
    let script = env.0.path().join("estimate.sh");
    let marker = env.0.path().join("started");
    fs::write(&script, "touch \"$1\"\ncat >/dev/null\nprintf '{\"suggestions\":[]}'\n").unwrap();
    let config = env.data().join("config.toml");
    fs::write(
        &config,
        format!(
            "[points.suggest]\ncommand=['/bin/sh', {}, {}]\n",
            super::support::toml_string(script.to_str().unwrap()),
            super::support::toml_string(marker.to_str().unwrap())
        ),
    )
    .unwrap();
    for (store, project) in [("alpha", "TASK"), ("beta", "WORK")] {
        env.ok(&["--store", store, "create", "--project", project, "--type", "Task", "--summary", "Example"]);
    }
    env.ok(&["--store", "alpha", "config", "set", "--ledger", "points.suggest.external", "false"]);
    assert_eq!(
        env.ok(&["--store", "alpha", "points", "suggest"])["suggestions"][0]["status"],
        "undecided"
    );
    assert!(!marker.exists());
    env.ok(&["--store", "beta", "points", "suggest"]);
    assert!(marker.exists());
    fs::remove_file(&marker).unwrap();
    let local = env.root("alpha").join("local/config.toml");
    for contents in ["[points.suggest]\nexternal = 7", "[points.suggest\n"] {
        fs::write(&local, contents).unwrap();
        let output = env.run(&["--store", "alpha", "points", "suggest"]);
        assert_eq!(json(&output)["suggestions"][0]["status"], "undecided");
        assert!(output.stderr.is_empty(), "{output:?}");
        assert!(!marker.exists());
    }
}

#[test]
fn create_without_start_creates_a_new_group_on_the_next_week() {
    let env = Ledgers::new();
    let args = ["sprint", "create", "--stores", "alpha,beta"];
    let first = env.ok(&args);
    let next = json(&env.command(&args).env("RS_TICKETS_NOW", "2026-12-09T03:04:05.678Z").output().unwrap());
    assert_eq!(statuses(&next), ["applied", "applied"]);
    for i in 0..2 {
        assert_ne!(first["results"][i]["sprint"]["id"], next["results"][i]["sprint"]["id"]);
        assert_eq!(next["results"][i]["sprint"]["start"], "2026-12-09");
    }
}

#[test]
fn create_with_explicit_start_reuses_a_complete_group_only_while_all_sides_exist() {
    let env = Ledgers::new();
    let args = ["sprint", "create", "--stores", "alpha,beta", "--start", "2026-12-02"];
    assert_eq!(statuses(&env.ok(&args)), ["applied", "applied"]);
    assert_eq!(statuses(&env.ok(&args)), ["already", "already"]);
    env.ok(&["--store", "beta", "sprint", "delete", "1", "--yes"]);
    let output = env.run(&args);
    assert!(output.status.success(), "{output:?}");
    let replacement = json(&output);
    assert_eq!(statuses(&replacement), ["applied", "applied"]);
    assert_eq!(replacement["results"][0]["sprint"]["id"], 2);
    assert_eq!(statuses(&env.ok(&args)), ["already", "already"]);
    assert_eq!([env.list("alpha").len(), env.list("beta").len()], [2, 1]);
}

#[test]
fn legacy_single_sided_group_does_not_prevent_relinking() {
    let env = Ledgers::new();
    env.create("alpha", "TASK", "2026-12-08", "");
    env.create("beta", "WORK", "2026-12-08", "");
    env.ok(&["sprint", "link", "alpha:1", "beta:1"]);
    let file = env.data().join("sprint-groups.toml");
    let data = fs::read_to_string(&file).unwrap();
    let one_side = data.lines().filter(|line| !line.starts_with("beta =")).collect::<Vec<_>>().join("\n");
    assert_ne!(data.trim_end(), one_side);
    fs::write(file, one_side).unwrap();
    assert!(env.ok(&["sprint", "groups"])["groups"].as_array().unwrap().is_empty());
    assert_eq!(statuses(&env.ok(&["sprint", "link", "alpha:1", "beta:1"])), ["applied", "applied"]);
}

#[test]
fn force_unlink_clears_pending_creation_when_one_ledger_is_unavailable() {
    let env = Ledgers::new();
    let _conn = env.fail_writes_on_beta("INSERT");
    let args = ["sprint", "create", "--stores", "alpha,beta"];
    assert_eq!(statuses(&failed(&env.run(&args))), ["applied", "failed"]);
    env.ok(&["store", "remove", "beta"]);
    let before = env.list("alpha");
    let rejected = env.run(&["sprint", "unlink", "alpha:1"]);
    assert!(!rejected.status.success());
    let error = String::from_utf8_lossy(&rejected.stderr);
    assert!(error.contains("Retry") && error.contains("--force"), "{rejected:?}");
    env.ok(&["sprint", "unlink", "alpha:1", "--force"]);
    assert!(env.ok(&["sprint", "groups", "--all"])["groups"].as_array().unwrap().is_empty());
    assert_eq!(env.list("alpha"), before);
}

#[test]
fn groups_hides_only_groups_with_every_side_closed_by_default() {
    let env = Ledgers::new();
    env.ok(&["sprint", "create", "--stores", "alpha,beta"]);
    env.ok(&["sprint", "start", "alpha:1", "--linked"]);
    env.ok(&["--store", "alpha", "sprint", "complete", "1", "--carry-over", "backlog"]);
    let mixed = env.ok(&["sprint", "groups"]);
    assert_eq!(mixed["groups"].as_array().unwrap().len(), 1);
    env.ok(&["--store", "beta", "sprint", "complete", "1", "--carry-over", "backlog"]);
    assert!(env.ok(&["sprint", "groups"])["groups"].as_array().unwrap().is_empty());
    let all = env.ok(&["sprint", "groups", "--all"]);
    assert_eq!(all["groups"].as_array().unwrap().len(), 1);
    assert_eq!(all["groups"][0]["sides"][0]["sprint"]["state"], "closed");
    assert_eq!(all["groups"][0]["sides"][1]["sprint"]["state"], "closed");
}
