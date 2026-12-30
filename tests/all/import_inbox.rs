use std::fs;
use std::process::{Command, Output};

use clap::Parser as _;
use rusqlite::Connection;
use serde_json::Value;

use rs_tickets::i18n::Lang;
use rs_tickets::store::git_sync;
use rs_tickets::tui::app::sync_status_text;

use crate::support::set_test_time_zone;
use crate::sync_p3_git::{Machine, Remote};
use crate::sync_test_env::isolate;

fn git_ok(machine: &Machine, store: &str, args: &[&str]) {
    let output = machine.git(store, args);
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

fn commit_inbox(machine: &Machine, store: &str, files: &[(&str, &[u8])]) {
    let root = machine.ledger(store);
    fs::create_dir_all(root.join("inbox")).unwrap();
    for (name, contents) in files {
        let path = root.join("inbox").join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }
    git_ok(machine, store, &["add", "--", "inbox"]);
    git_ok(
        machine,
        store,
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-q",
            "-m",
            "Add inbox fixtures",
            "--",
            "inbox",
        ],
    );
    git_ok(machine, store, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
}

fn setup(remote: &Remote, store: &str) -> Machine {
    let machine = Machine::new(remote);
    machine.init(store, Some(remote));
    machine.ok(store, &["project", "create", "MYTASK", "--name", "MYTASK"]);
    machine.sync(store);
    machine
}

fn inbox_report(output: &Output) -> Value {
    let bytes = if output.status.success() {
        &output.stdout
    } else {
        assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));
        &output.stderr
    };
    serde_json::from_slice(bytes).unwrap_or_else(|error| {
        panic!(
            "{error}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn remote_has(machine: &Machine, store: &str, path: &str) -> bool {
    machine
        .git(store, &["cat-file", "-e", &format!("refs/remotes/origin/main:{path}")])
        .status
        .success()
}

fn issue_summaries(machine: &Machine, store: &str) -> Vec<String> {
    let mut summaries = machine.ok(store, &["list"])["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["summary"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    summaries.sort();
    summaries
}

fn human(machine: &Machine, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command.args(args).env("RS_TICKETS_NOW", crate::support::NOW);
    isolate(&mut command, machine.home.path());
    set_test_time_zone(&mut command);
    command.output().unwrap()
}

#[test]
fn imports_tracked_direct_file_archives_and_pushes_only_its_deletion() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    let body = br#"[{"summary":"From inbox","project":"MYTASK"}]"#;
    commit_inbox(&machine, "personal", &[("one.json", body)]);

    let report = inbox_report(&machine.on("personal", &["import", "inbox"]));

    assert_eq!(report["schema"], "rs-tickets.import-inbox/v1");
    assert_eq!(report["store"], "personal");
    assert_eq!(report["dry_run"], false);
    assert_eq!(report["files"][0]["path"], "inbox/one.json");
    assert_eq!(report["files"][0]["format"], "json");
    assert_eq!(report["files"][0]["status"], "imported");
    assert_eq!(report["files"][0]["created"][0]["summary"], "From inbox");
    assert_eq!(report["files"][0]["problems"], serde_json::json!([]));
    let archive = report["files"][0]["archive"].as_str().unwrap();
    assert_eq!(archive, "local/inbox-archive/20261202T030405Z-one.json");
    assert_eq!(fs::read(machine.ledger("personal").join(archive)).unwrap(), body);
    assert!(!machine.ledger("personal").join("inbox/one.json").exists());
    assert!(!remote_has(&machine, "personal", "inbox/one.json"));
    assert_eq!(issue_summaries(&machine, "personal"), ["From inbox"]);

    let claim = machine.git_text("personal", &["log", "--format=%H", "--grep=^import inbox: one.json$", "-1"]);
    assert!(!claim.is_empty());
    assert_eq!(
        machine.git_text("personal", &["diff-tree", "--no-commit-id", "--name-only", "-r", &claim]),
        "inbox/one.json"
    );
}

#[test]
fn background_sync_with_import_inbox_imports_and_pushes_in_one_process() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(
        &machine,
        "personal",
        &[("from-tui.yaml", b"issues:\n  - summary: From TUI inbox\n    project: MYTASK\n")],
    );

    let output = machine.on("personal", &["sync", "--background", "--import-inbox"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(!machine.ledger("personal").join("inbox/from-tui.yaml").exists());
    assert!(!remote_has(&machine, "personal", "inbox/from-tui.yaml"));
    assert_eq!(issue_summaries(&machine, "personal"), ["From TUI inbox"]);

    let clone = Machine::new(&remote);
    clone.clone_from("personal", &remote);
    assert_eq!(issue_summaries(&clone, "personal"), ["From TUI inbox"]);
}

#[test]
fn rejected_background_inbox_file_is_recorded_and_shown_in_both_languages() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(&machine, "personal", &[("invalid.yaml", b"issues:\n  - summary: Missing project\n")]);

    let output = machine.on("personal", &["sync", "--background", "--import-inbox"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(machine.ledger("personal").join("inbox/invalid.yaml").is_file());
    assert!(remote_has(&machine, "personal", "inbox/invalid.yaml"));

    let state = git_sync::read_state(&machine.ledger("personal"));
    assert!(state.failing);
    assert!(
        state
            .last_failure
            .as_ref()
            .is_some_and(|failure| failure.message.starts_with("inbox import failed:")),
        "{state:?}"
    );
    let glance = git_sync::glance(&machine.ledger("personal"));
    assert!(glance.inbox_failing, "{glance:?}");
    assert!(sync_status_text(Lang::En, "personal", &glance).contains("inbox import failing"));
    assert!(sync_status_text(Lang::Ja, "personal", &glance).contains("inbox取り込み失敗"));
}

#[test]
fn busy_background_inbox_sync_is_not_recorded_as_a_failure() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(
        &machine,
        "personal",
        &[("later.yaml", b"issues:\n  - summary: Later\n    project: MYTASK\n")],
    );
    let lock = git_sync::SyncLock::acquire(&machine.ledger("personal"))
        .unwrap()
        .expect("the test owns the lock");

    let output = machine.on("personal", &["sync", "--background", "--import-inbox"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(!git_sync::read_state(&machine.ledger("personal")).failing);
    assert!(machine.ledger("personal").join("inbox/later.yaml").is_file());
    drop(lock);
}

#[test]
fn invalid_file_stays_while_another_file_is_imported_and_ignored_files_are_reported() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(
        &machine,
        "personal",
        &[
            ("a-invalid.json", br#"[{"summary":"No project"}]"#),
            ("b-valid.json", br#"[{"summary":"Valid","project":"MYTASK"}]"#),
            (".gitkeep", b""),
            ("_README.md", b"ignored"),
            ("notes.txt", b"ignored"),
            ("nested/deep.json", br#"[{"summary":"Nested","project":"MYTASK"}]"#),
        ],
    );
    fs::write(
        machine.ledger("personal").join("inbox/untracked.json"),
        br#"[{"summary":"Untracked","project":"MYTASK"}]"#,
    )
    .unwrap();

    let output = machine.on("personal", &["import", "inbox"]);
    let report = inbox_report(&output);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["files"].as_array().unwrap().len(), 2);
    assert_eq!(report["files"][0]["path"], "inbox/a-invalid.json");
    assert_eq!(report["files"][0]["status"], "invalid");
    assert!(
        report["files"][0]["problems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|problem| problem["field"] == "project")
    );
    assert_eq!(report["files"][1]["path"], "inbox/b-valid.json");
    assert_eq!(report["files"][1]["status"], "imported");
    assert!(remote_has(&machine, "personal", "inbox/a-invalid.json"));
    assert!(!remote_has(&machine, "personal", "inbox/b-valid.json"));
    assert!(machine.ledger("personal").join("inbox/untracked.json").is_file());
    assert_eq!(issue_summaries(&machine, "personal"), ["Valid"]);
    let ignored = report["ignored"].as_array().unwrap();
    for path in ["inbox/.gitkeep", "inbox/_README.md", "inbox/notes.txt", "inbox/nested"] {
        assert!(ignored.iter().any(|item| item["path"] == path), "missing ignored {path}: {ignored:?}");
    }
    assert!(!ignored.iter().any(|item| item["path"] == "inbox/untracked.json"));
}

#[test]
fn dry_run_fetches_and_validates_without_claim_archive_or_issue() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(&machine, "personal", &[("dry.json", br#"[{"summary":"Dry","project":"MYTASK"}]"#)]);
    let before = remote.commits();

    let report = inbox_report(&machine.on("personal", &["import", "inbox", "--dry-run"]));

    assert_eq!(report["dry_run"], true);
    assert_eq!(report["files"][0]["status"], "imported");
    assert_eq!(report["files"][0]["created"][0]["summary"], "Dry");
    assert!(report["files"][0]["archive"].is_null());
    assert_eq!(remote.commits(), before);
    assert!(remote_has(&machine, "personal", "inbox/dry.json"));
    assert!(machine.ledger("personal").join("inbox/dry.json").is_file());
    assert!(!machine.ledger("personal").join("local/inbox-archive").exists());
    assert!(issue_summaries(&machine, "personal").is_empty());
}

#[test]
fn dry_run_human_output_says_would_import() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(&machine, "personal", &[("dry.json", br#"[{"summary":"Dry","project":"MYTASK"}]"#)]);

    let output = human(&machine, &["--store", "personal", "--lang", "en", "import", "inbox", "--dry-run"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("inbox/dry.json: would import"), "{stdout:?}");
    assert!(stdout.contains("personal: 1 would be imported"), "{stdout:?}");
    assert!(!stdout.contains("inbox/dry.json: imported"), "{stdout:?}");
}

#[test]
fn human_output_uses_import_file_problem_formatting() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(
        &machine,
        "personal",
        &[("invalid.yaml", b"issues:\n  - summary: Invalid\n    project: NOPE\n")],
    );

    let output = human(&machine, &["--store", "personal", "--lang", "en", "import", "inbox"]);

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("issue #1, field project: not found: project NOPE"), "{stderr:?}");
}

#[test]
fn dry_run_keys_across_files_match_the_real_import() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(
        &machine,
        "personal",
        &[
            (
                "a.json",
                br#"[{"summary":"First","project":"MYTASK"},{"summary":"Second","project":"MYTASK"}]"#,
            ),
            ("b.yaml", b"issues:\n  - summary: Third\n    project: MYTASK\n"),
        ],
    );

    let dry = inbox_report(&machine.on("personal", &["import", "inbox", "--dry-run"]));
    let planned = dry["files"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|file| file["created"].as_array().unwrap())
        .map(|issue| issue["key"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();

    let actual = inbox_report(&machine.on("personal", &["import", "inbox"]));
    let created = actual["files"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|file| file["created"].as_array().unwrap())
        .map(|issue| issue["key"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();

    assert_eq!(planned, ["MYTASK-1", "MYTASK-2", "MYTASK-3"]);
    assert_eq!(planned, created);
}

#[test]
fn staged_only_inbox_contents_are_not_read_and_the_claim_is_left_unmade() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    let head = br#"[{"summary":"From HEAD","project":"MYTASK"}]"#;
    let staged = br#"[{"summary":"From index","project":"MYTASK"}]"#;
    commit_inbox(&machine, "personal", &[("staged.json", head)]);
    let path = machine.ledger("personal").join("inbox/staged.json");
    fs::write(&path, staged).unwrap();
    git_ok(&machine, "personal", &["add", "--", "inbox/staged.json"]);

    let output = machine.on("personal", &["import", "inbox"]);
    let report = inbox_report(&output);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["files"][0]["status"], "push_failed");
    let archive = report["files"][0]["archive"].as_str().unwrap();
    assert_eq!(fs::read(machine.ledger("personal").join(archive)).unwrap(), head);
    assert_eq!(fs::read(&path).unwrap(), staged);
    assert!(remote_has(&machine, "personal", "inbox/staged.json"));
    assert!(issue_summaries(&machine, "personal").is_empty());
    assert!(!report.to_string().contains("From index"));
}

#[test]
fn rejects_single_database_and_ledger_without_remote() {
    let remote = Remote::new();
    let no_remote = Machine::new(&remote);
    no_remote.init("local", None);
    let ledger = no_remote.on("local", &["import", "inbox"]);
    assert_eq!(ledger.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&ledger.stderr).unwrap();
    assert_eq!(error["schema"], "rs-tickets.error/v1");
    assert_eq!(error["code"], "invalid");
    assert!(error["message"].as_str().unwrap().contains("remote"));

    let db = no_remote.home.path().join("single.db");
    let single = no_remote.run(&["--db", db.to_str().unwrap(), "import", "inbox"]);
    assert_eq!(single.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&single.stderr).unwrap();
    assert_eq!(error["code"], "invalid");
    assert!(error["message"].as_str().unwrap().contains("ledger"));
}

#[test]
fn store_option_processes_only_the_selected_non_default_ledger() {
    let personal_remote = Remote::new();
    let work_remote = Remote::new();
    let machine = setup(&personal_remote, "personal");
    machine.init("work", Some(&work_remote));
    machine.ok("work", &["project", "create", "MYTASK", "--name", "MYTASK"]);
    machine.sync("work");
    commit_inbox(
        &machine,
        "personal",
        &[("personal.json", br#"[{"summary":"Personal","project":"MYTASK"}]"#)],
    );
    commit_inbox(&machine, "work", &[("work.json", br#"[{"summary":"Work","project":"MYTASK"}]"#)]);

    let report = inbox_report(&machine.run(&["--store", "work", "import", "inbox"]));

    assert_eq!(report["store"], "work");
    assert!(!remote_has(&machine, "work", "inbox/work.json"));
    assert!(remote_has(&machine, "personal", "inbox/personal.json"));
    assert_eq!(issue_summaries(&machine, "work"), ["Work"]);
    assert!(issue_summaries(&machine, "personal").is_empty());
}

#[test]
fn file_over_ten_mib_is_invalid_without_archive_and_stays_tracked() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    let large = vec![b' '; 10 * 1024 * 1024 + 1];
    commit_inbox(&machine, "personal", &[("large.json", &large)]);

    let output = machine.on("personal", &["import", "inbox"]);
    let report = inbox_report(&output);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["files"][0]["status"], "invalid");
    assert!(report["files"][0]["problems"][0]["message"].as_str().unwrap().contains("too large"));
    assert!(report["files"][0]["archive"].is_null());
    assert!(machine.ledger("personal").join("inbox/large.json").is_file());
    assert!(remote_has(&machine, "personal", "inbox/large.json"));
}

#[cfg(unix)]
#[test]
fn symlink_outside_the_ledger_is_ignored_without_reading_its_target() {
    use std::os::unix::fs::symlink;

    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    let secret = "MUST_NOT_BECOME_AN_ISSUE_8d7a";
    let outside = machine.home.path().join("outside-secret.json");
    fs::write(&outside, format!(r#"[{{"summary":"{secret}","project":"MYTASK"}}]"#)).unwrap();
    fs::create_dir_all(machine.ledger("personal").join("inbox")).unwrap();
    symlink(&outside, machine.ledger("personal").join("inbox/outside.json")).unwrap();
    git_ok(&machine, "personal", &["add", "--", "inbox/outside.json"]);
    git_ok(
        &machine,
        "personal",
        &[
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-q",
            "-m",
            "Add outside symlink",
            "--",
            "inbox/outside.json",
        ],
    );
    git_ok(&machine, "personal", &["push", "-q", "origin", "HEAD:refs/heads/main"]);

    let report = inbox_report(&machine.on("personal", &["import", "inbox"]));

    assert!(report["files"].as_array().unwrap().is_empty());
    assert_eq!(report["ignored"][0]["path"], "inbox/outside.json");
    assert_eq!(report["ignored"][0]["reason"], "symlink");
    assert!(!report.to_string().contains(secret));
    assert!(issue_summaries(&machine, "personal").is_empty());
    assert!(!machine.ledger("personal").join("local/inbox-archive").exists());
}

#[test]
fn stale_second_machine_uses_reset_and_keeps_its_prior_operation_commit() {
    let remote = Remote::new();
    let a = setup(&remote, "personal");
    commit_inbox(&a, "personal", &[("race.json", br#"[{"summary":"Inbox once","project":"MYTASK"}]"#)]);
    let b = Machine::new(&remote);
    b.clone_from("personal", &remote);
    b.ok(
        "personal",
        &["create", "--project", "MYTASK", "--type", "Task", "--summary", "B local operation"],
    );
    let own_commit = b.git_text("personal", &["rev-parse", "HEAD"]);
    let imported = inbox_report(&a.on("personal", &["import", "inbox"]));
    assert_eq!(imported["files"][0]["status"], "imported");

    let mut command = b.command(&["--store", "personal", "import", "inbox"]);
    command.env("RS_TICKETS_TEST_INBOX_SKIP_FETCH", "1");
    let claimed = inbox_report(&command.output().unwrap());

    assert_eq!(claimed["files"][0]["status"], "claimed_elsewhere");
    assert!(b.git("personal", &["merge-base", "--is-ancestor", &own_commit, "HEAD"]).status.success());
    assert!(issue_summaries(&b, "personal").contains(&"B local operation".to_owned()));
    assert!(
        !b.git_text("personal", &["log", "--format=%s"])
            .contains("Revert \"import inbox: race.json\"")
    );

    b.sync("personal");
    a.sync("personal");
    b.sync("personal");
    a.sync("personal");
    assert_eq!(
        issue_summaries(&a, "personal")
            .iter()
            .filter(|summary| summary.as_str() == "Inbox once")
            .count(),
        1
    );
    assert_eq!(a.canonical("personal"), b.canonical("personal"));
}

#[cfg(unix)]
#[test]
fn stale_second_machine_uses_revert_when_a_hook_commits_an_operation_after_claim() {
    use std::os::unix::fs::PermissionsExt as _;

    let remote = Remote::new();
    let a = setup(&remote, "personal");
    commit_inbox(&a, "personal", &[("race.json", br#"[{"summary":"Inbox once","project":"MYTASK"}]"#)]);
    let b = Machine::new(&remote);
    b.clone_from("personal", &remote);
    inbox_report(&a.on("personal", &["import", "inbox"]));

    let hook = b.ledger("personal").join(".git/hooks/pre-push");
    let marker = b.home.path().join("inbox-hook-ran");
    let script = format!(
        "#!/bin/sh\nif test ! -e '{}'; then\n  touch '{}'\n  '{}' --store personal create --project MYTASK --type Task --summary 'Hook operation' >/dev/null 2>&1 || exit 1\nfi\n",
        marker.display(),
        marker.display(),
        env!("CARGO_BIN_EXE_rs-tickets")
    );
    fs::write(&hook, script).unwrap();
    let mut permissions = fs::metadata(&hook).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&hook, permissions).unwrap();

    let mut command = b.command(&["--store", "personal", "import", "inbox"]);
    command.env("RS_TICKETS_TEST_INBOX_SKIP_FETCH", "1");
    let claimed = inbox_report(&command.output().unwrap());

    assert_eq!(claimed["files"][0]["status"], "claimed_elsewhere");
    assert!(marker.is_file());
    assert!(
        b.git_text("personal", &["log", "--format=%s"])
            .contains("Revert \"import inbox: race.json\"")
    );
    assert!(issue_summaries(&b, "personal").contains(&"Hook operation".to_owned()));
}

#[cfg(unix)]
#[test]
fn human_output_sanitizes_control_characters_in_inbox_file_names() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    let name = "control\u{1b}.json";
    commit_inbox(&machine, "personal", &[(name, br#"[{"summary":"Control","project":"MYTASK"}]"#)]);

    let output = human(&machine, &["--store", "personal", "--lang", "en", "import", "inbox", "--dry-run"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains('\u{1b}'));
    assert!(stdout.contains(r"control\u{1b}.json"), "{stdout:?}");
}

#[test]
fn inbox_command_classification_matches_write_and_numbering_rules() {
    let dry = rs_tickets::cli::Cli::try_parse_from(["rs-tickets", "import", "inbox", "--dry-run"]).unwrap();
    assert!(!rs_tickets::commands::writes_database(&dry.command));
    assert!(rs_tickets::commands::creates_numbered_entity(&dry.command));

    let actual = rs_tickets::cli::Cli::try_parse_from(["rs-tickets", "import", "inbox"]).unwrap();
    assert!(rs_tickets::commands::writes_database(&actual.command));
    assert!(rs_tickets::commands::creates_numbered_entity(&actual.command));
}

#[cfg(unix)]
#[test]
fn failed_after_claim_reports_archive_and_does_not_restore_the_inbox_file() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::{Duration, Instant};

    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(
        &machine,
        "personal",
        &[("late-failure.json", br#"[{"summary":"Late failure","project":"MYTASK"}]"#)],
    );
    let ready = machine.home.path().join("inbox-hook-ready");
    let resume = machine.home.path().join("inbox-hook-resume");
    let hook = machine.ledger("personal").join(".git/hooks/pre-push");
    let script = format!(
        "#!/bin/sh\ntouch '{}'\nwhile test ! -e '{}'; do sleep 0.01; done\n",
        ready.display(),
        resume.display()
    );
    fs::write(&hook, script).unwrap();
    let mut permissions = fs::metadata(&hook).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&hook, permissions).unwrap();

    let child = machine
        .command(&["--store", "personal", "import", "inbox"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ready.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(ready.exists(), "pre-push hook did not start");
    let connection = Connection::open(machine.database("personal")).unwrap();
    connection
        .execute_batch("PRAGMA foreign_keys=OFF; DELETE FROM projects WHERE key='MYTASK';")
        .unwrap();
    fs::write(&resume, b"").unwrap();
    let output = child.wait_with_output().unwrap();
    let report = inbox_report(&output);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["files"][0]["status"], "failed_after_claim");
    let archive = report["files"][0]["archive"].as_str().unwrap();
    assert!(machine.ledger("personal").join(archive).is_file());
    assert!(!machine.ledger("personal").join("inbox/late-failure.json").exists());
    assert!(!remote_has(&machine, "personal", "inbox/late-failure.json"));
}

#[cfg(unix)]
#[test]
fn non_race_push_failure_undoes_claim_and_leaves_the_file() {
    use std::os::unix::fs::PermissionsExt as _;

    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(
        &machine,
        "personal",
        &[("push-fails.json", br#"[{"summary":"Not yet","project":"MYTASK"}]"#)],
    );
    let hook = machine.ledger("personal").join(".git/hooks/pre-push");
    fs::write(&hook, "#!/bin/sh\necho deliberate push failure >&2\nexit 1\n").unwrap();
    let mut permissions = fs::metadata(&hook).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&hook, permissions).unwrap();

    let output = machine.on("personal", &["import", "inbox"]);
    let report = inbox_report(&output);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["files"][0]["status"], "push_failed");
    assert!(
        report["files"][0]["problems"][0]["message"]
            .as_str()
            .unwrap()
            .contains("deliberate push failure")
    );
    assert!(report["files"][0]["archive"].as_str().is_some());
    assert!(machine.ledger("personal").join("inbox/push-fails.json").is_file());
    assert!(remote_has(&machine, "personal", "inbox/push-fails.json"));
    assert!(issue_summaries(&machine, "personal").is_empty());
}

#[test]
fn initial_fetch_discovers_a_file_pushed_after_this_machine_cloned() {
    let remote = Remote::new();
    let a = setup(&remote, "personal");
    let b = Machine::new(&remote);
    b.clone_from("personal", &remote);
    commit_inbox(&a, "personal", &[("new.json", br#"[{"summary":"Fetched inbox","project":"MYTASK"}]"#)]);

    let report = inbox_report(&b.on("personal", &["import", "inbox"]));

    assert_eq!(report["files"][0]["status"], "imported");
    assert_eq!(report["files"][0]["created"][0]["summary"], "Fetched inbox");
    assert!(!remote_has(&b, "personal", "inbox/new.json"));
}

#[test]
fn human_output_sanitizes_control_characters_in_the_ledger_name() {
    let remote = Remote::new();
    let machine = setup(&remote, "personal");
    commit_inbox(&machine, "personal", &[("named.json", br#"[{"summary":"Named","project":"MYTASK"}]"#)]);
    // ledger.toml is committed to the ledger repository, so anyone who can push can rename it.
    let ledger_toml = machine.ledger("personal").join("ledger.toml");
    let text = fs::read_to_string(&ledger_toml).unwrap();
    let renamed = text.replace("name = \"personal\"", r#"name = "per\u001b[31msonal""#);
    assert_ne!(text, renamed, "ledger.toml should name the ledger: {text}");
    fs::write(&ledger_toml, renamed).unwrap();

    let output = human(&machine, &["--store", "personal", "--lang", "en", "import", "inbox", "--dry-run"]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains('\u{1b}'), "{stdout:?}");
    assert!(stdout.contains(r"per\u{1b}[31msonal: 1 would be imported"), "{stdout:?}");
}

#[test]
fn inbox_point_rule_is_previewed_and_applied_with_the_parent_total() {
    let remote = Remote::new();
    let machine = Machine::new(&remote);
    machine.init("work", Some(&remote));
    machine.ok("work", &["project", "create", "PROJ", "--name", "Project"]);
    machine.ok("work", &["create", "--project", "PROJ", "--type", "Task", "--summary", "Parent"]);
    machine.ok("work", &["project", "require", "PROJ", "--type", "Subtask", "--field", "story_points"]);
    machine.ok("work", &["config", "set", "--ledger", "points.sum_children", "true"]);
    machine.ok("work", &["points", "rules", "add", "--parent", "PROJ-1", "--points", "8"]);
    machine.sync("work");
    commit_inbox(
        &machine,
        "work",
        &[(
            "child.json",
            br#"[{"summary":"From inbox","project":"PROJ","type":"Subtask","parent":"PROJ-1"}]"#,
        )],
    );

    let preview = machine.ok("work", &["import", "inbox", "--dry-run"]);
    assert_eq!(preview["files"][0]["created"][0]["rule_points"], 8.0);
    assert!(machine.ok("work", &["show", "PROJ-1"])["story_points"].is_null());
    let report = machine.ok("work", &["import", "inbox"]);
    assert_eq!(report["files"][0]["created"][0]["rule_points"], 8.0);
    assert_eq!(machine.ok("work", &["show", "PROJ-1"])["story_points"], 8.0);
    assert_eq!(machine.ok("work", &["show", "PROJ-2"])["story_points"], 8.0);
    machine.sync("work");
    commit_inbox(
        &machine,
        "work",
        &[(
            "next.json",
            br#"[{"summary":"Second child","project":"PROJ","type":"Subtask","parent":"PROJ-1"}]"#,
        )],
    );
    let background = machine.on("work", &["sync", "--background", "--import-inbox"]);
    assert!(background.status.success(), "{}", String::from_utf8_lossy(&background.stderr));
    let app = rs_tickets::tui::app::App::open_with_editor(
        &machine.database("work"),
        None,
        term_graphics::graphics::GraphicsPreference::Off,
        Lang::En,
        Box::new(rs_tickets::tui::editor::NoopEditor),
    )
    .unwrap();
    assert!(app.status_message().unwrap_or_default().contains("Updated parent PROJ-1 Point: 8 → 16"));
    assert_eq!(machine.ok("work", &["show", "PROJ-1"])["story_points"], 16.0);
    machine.assert_verified("work");
}
