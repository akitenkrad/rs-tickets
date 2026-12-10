//! P5: several ledgers (05 §9.1〜§9.4) — how the ledger of a command is chosen, the `store`
//! subcommands, keys with a ledger name (`work:TASK-12`), and `--all-stores`.
//!
//! Every command runs with `HOME` (and `APPDATA`) in a temporary directory and with its working
//! directory set inside it, so neither the user's data nor a `.rs-tickets.toml` above the
//! repository is ever read.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use serde_json::Value;
use tempfile::{TempDir, tempdir};

use super::support::{NOW, set_test_time_zone};
use super::sync_p3_git::{Remote, wait_for};
use super::sync_test_env::{data_dir, isolate};

struct Env {
    home: TempDir,
}

impl Env {
    fn new() -> Self {
        let env = Self { home: tempdir().unwrap() };
        fs::create_dir_all(env.cwd()).unwrap();
        env
    }

    fn data(&self) -> PathBuf {
        data_dir(self.home.path())
    }

    fn ledger(&self, name: &str) -> PathBuf {
        self.data().join("stores").join(name)
    }

    /// The default working directory: inside the temporary home, without `.rs-tickets.toml`.
    fn cwd(&self) -> PathBuf {
        self.home.path().join("cwd")
    }

    fn command_in(&self, cwd: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
        command.args(args).env("RS_TICKETS_NOW", NOW).current_dir(cwd);
        isolate(&mut command, self.home.path());
        set_test_time_zone(&mut command);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command_in(&self.cwd(), args).output().unwrap()
    }

    fn run_in(&self, cwd: &Path, args: &[&str]) -> Output {
        self.command_in(cwd, args).output().unwrap()
    }

    fn run_env(&self, variable: &str, value: &str, args: &[&str]) -> Output {
        let mut command = self.command_in(&self.cwd(), args);
        command.env(variable, value);
        command.output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> Value {
        let mut all = vec!["--json"];
        all.extend_from_slice(args);
        json(&self.run(&all))
    }

    fn init(&self, name: &str) {
        self.ok(&["store", "init", name]);
    }

    /// A ledger with project TASK and one issue whose summary is `summary`.
    fn ledger_with_issue(&self, name: &str, summary: &str) {
        self.init(name);
        self.ok(&["--store", name, "project", "create", "TASK", "--name", "Tasks"]);
        self.ok(&["--store", name, "create", "--project", "TASK", "--type", "Task", "--summary", summary]);
    }

    fn create_at(&self, store: &str, now: &str, summary: &str) -> String {
        let mut command = self.command_in(
            &self.cwd(),
            &[
                "--json",
                "--store",
                store,
                "create",
                "--project",
                "TASK",
                "--type",
                "Task",
                "--summary",
                summary,
            ],
        );
        command.env("RS_TICKETS_NOW", now);
        json(&command.output().unwrap())["key"].as_str().unwrap().to_owned()
    }

    fn stores_toml(&self) -> PathBuf {
        self.data().join("stores.toml")
    }
}

fn json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)))
}

fn text(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Exit code 1 and the message on standard error.
fn failure(output: &Output) -> String {
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn summaries(value: &Value) -> Vec<String> {
    value["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["summary"].as_str().unwrap().to_owned())
        .collect()
}

/// The summaries `list` shows, run in `cwd` with `extra` arguments before `list`.
fn listed(env: &Env, cwd: &Path, extra: &[&str], variables: &[(&str, &str)]) -> Vec<String> {
    let mut args = vec!["--json"];
    args.extend_from_slice(extra);
    args.push("list");
    let mut command = env.command_in(cwd, &args);
    for (variable, value) in variables {
        command.env(variable, value);
    }
    summaries(&json(&command.output().unwrap()))
}

fn which(env: &Env, cwd: &Path, extra: &[&str], variables: &[(&str, &str)]) -> Value {
    let mut args = vec!["--json"];
    args.extend_from_slice(extra);
    args.extend(["store", "which"]);
    let mut command = env.command_in(cwd, &args);
    for (variable, value) in variables {
        command.env(variable, value);
    }
    json(&command.output().unwrap())
}

fn canonical(path: &str) -> PathBuf {
    fs::canonicalize(path).unwrap()
}

/// The single file of the data directory with one issue, `single`.
fn single_file_with_issue(env: &Env) -> PathBuf {
    let single = env.data().join("tickets.db");
    let db = single.display().to_string();
    env.ok(&["--db", &db, "project", "create", "TASK", "--name", "Tasks"]);
    env.ok(&["--db", &db, "create", "--project", "TASK", "--type", "Task", "--summary", "single"]);
    single
}

// --- 1. the six stages -----------------------------------------------------------------------

/// The summary of `key` as `show` finds it, run in `cwd` with `extra` arguments before `show`.
fn shown(env: &Env, cwd: &Path, extra: &[&str], variables: &[(&str, &str)], key: &str) -> String {
    let mut args = vec!["--json"];
    args.extend_from_slice(extra);
    args.extend(["show", key]);
    let mut command = env.command_in(cwd, &args);
    for (variable, value) in variables {
        command.env(variable, value);
    }
    json(&command.output().unwrap())["summary"].as_str().unwrap().to_owned()
}

/// What is on the command line always comes before the environment (05 §9.2, as revised for P5):
/// `--db` > `--store` > key with a ledger name > `RS_TICKETS_DB` > `RS_TICKETS_STORE` >
/// `.rs-tickets.toml` > `default` > the single file.
#[test]
fn each_stage_chooses_the_ledger_and_an_earlier_stage_wins() {
    let env = Env::new();
    let single = single_file_with_issue(&env);
    for name in ["a", "b", "c", "d"] {
        env.ledger_with_issue(name, name);
    }
    let other = env.home.path().join("other.db");
    let other_db = other.display().to_string();
    env.ok(&["--db", &other_db, "project", "create", "TASK", "--name", "Tasks"]);
    env.ok(&["--db", &other_db, "create", "--project", "TASK", "--type", "Task", "--summary", "other"]);
    let single_db = single.display().to_string();

    // 8. Nothing named: the single file.
    let cwd = env.cwd();
    assert_eq!(listed(&env, &cwd, &[], &[]), ["single"]);
    let chosen = which(&env, &cwd, &[], &[]);
    assert_eq!(chosen["source"], "single-file", "{chosen}");
    assert_eq!(chosen["store"], Value::Null);
    assert_eq!(PathBuf::from(chosen["database"].as_str().unwrap()), single);

    // 7. stores.toml's default beats the single file.
    env.ok(&["store", "default", "d"]);
    assert_eq!(listed(&env, &cwd, &[], &[]), ["d"]);
    let chosen = which(&env, &cwd, &[], &[]);
    assert_eq!(chosen["source"], "default", "{chosen}");
    assert_eq!(chosen["store"], "d");
    assert_eq!(PathBuf::from(chosen["file"].as_str().unwrap()), env.stores_toml());

    // 6. .rs-tickets.toml in a parent of the working directory beats the default.
    let project = env.home.path().join("project");
    let nested = project.join("src").join("deep");
    fs::create_dir_all(&nested).unwrap();
    fs::write(project.join(".rs-tickets.toml"), "store = \"c\"\n").unwrap();
    assert_eq!(listed(&env, &nested, &[], &[]), ["c"]);
    let chosen = which(&env, &nested, &[], &[]);
    assert_eq!(chosen["source"], "project-file", "{chosen}");
    assert_eq!(chosen["store"], "c");
    assert_eq!(
        canonical(chosen["file"].as_str().unwrap()),
        fs::canonicalize(project.join(".rs-tickets.toml")).unwrap()
    );
    // The nearest file wins over one further up.
    fs::write(project.join("src").join(".rs-tickets.toml"), "store = \"a\"\n").unwrap();
    assert_eq!(listed(&env, &nested, &[], &[]), ["a"]);
    fs::remove_file(project.join("src").join(".rs-tickets.toml")).unwrap();

    // 5. RS_TICKETS_STORE beats .rs-tickets.toml.
    let store_variable = [("RS_TICKETS_STORE", "b")];
    assert_eq!(listed(&env, &nested, &[], &store_variable), ["b"]);
    let chosen = which(&env, &nested, &[], &store_variable);
    assert_eq!(chosen["source"], "store-env", "{chosen}");
    assert_eq!(chosen["variable"], "RS_TICKETS_STORE");
    assert_eq!(chosen["store"], "b");

    // 4. RS_TICKETS_DB beats RS_TICKETS_STORE.
    let both = [("RS_TICKETS_STORE", "b"), ("RS_TICKETS_DB", other_db.as_str())];
    assert_eq!(listed(&env, &nested, &[], &both), ["other"]);
    let chosen = which(&env, &nested, &[], &both);
    assert_eq!(chosen["source"], "db-env", "{chosen}");
    assert_eq!(chosen["variable"], "RS_TICKETS_DB");
    assert_eq!(chosen["store"], Value::Null);

    // 3. A key with a ledger name beats RS_TICKETS_DB and RS_TICKETS_STORE (and everything below).
    assert_eq!(shown(&env, &nested, &[], &both, "a:TASK-1"), "a");
    assert_eq!(shown(&env, &nested, &[], &store_variable, "a:TASK-1"), "a");
    assert_eq!(shown(&env, &nested, &[], &[("RS_TICKETS_DB", other_db.as_str())], "a:TASK-1"), "a");

    // 2. --store beats RS_TICKETS_DB and RS_TICKETS_STORE.
    assert_eq!(listed(&env, &nested, &["--store", "a"], &both), ["a"]);
    let chosen = which(&env, &nested, &["--store", "a"], &both);
    assert_eq!(chosen["source"], "store-flag", "{chosen}");
    assert_eq!(chosen["store"], "a");
    // --store with a key of the same ledger is fine; of another ledger, an error.
    assert_eq!(shown(&env, &nested, &["--store", "a"], &both, "a:TASK-1"), "a");
    let message = failure(&env.run_in(&nested, &["--store", "a", "show", "b:TASK-1"]));
    assert!(message.contains("--store") && message.contains('b'), "{message}");

    // 1. --db beats every variable and file.
    assert_eq!(listed(&env, &nested, &["--db", &single_db], &both), ["single"]);
    let chosen = which(&env, &nested, &["--db", &single_db], &both);
    assert_eq!(chosen["source"], "db-flag", "{chosen}");
    assert_eq!(chosen["store"], Value::Null);
    // --db with --store, or with a key with a ledger name, is an error.
    let message = failure(&env.run(&["--db", &single_db, "--store", "a", "list"]));
    assert!(message.contains("--store"), "{message}");
    let message = failure(&env.run(&["--db", &single_db, "show", "a:TASK-1"]));
    assert!(message.contains("--db"), "{message}");
}

#[test]
fn each_stage_alone_chooses_its_ledger() {
    let env = Env::new();
    let single = single_file_with_issue(&env);
    env.ledger_with_issue("a", "a");
    let cwd = env.cwd();
    // Only RS_TICKETS_DB.
    let single_db = single.display().to_string();
    env.ok(&["store", "default", "a"]);
    assert_eq!(listed(&env, &cwd, &[], &[("RS_TICKETS_DB", single_db.as_str())]), ["single"]);
    // Re-register a without the default for the other stages.
    env.ok(&["store", "remove", "a"]);
    let mut stores = fs::read_to_string(env.stores_toml()).unwrap();
    stores.push_str(&format!(
        "\n[stores.a]\npath = {}\n",
        toml_edit::value(env.ledger("a").display().to_string())
    ));
    fs::write(env.stores_toml(), stores).unwrap();
    // Only RS_TICKETS_STORE.
    assert_eq!(listed(&env, &cwd, &[], &[("RS_TICKETS_STORE", "a")]), ["a"]);
    // Only .rs-tickets.toml (in the working directory itself).
    let project = env.home.path().join("only-file");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".rs-tickets.toml"), "# chosen for this tree\nstore = \"a\"\n").unwrap();
    assert_eq!(listed(&env, &project, &[], &[]), ["a"]);
    // Only a key with a ledger name.
    assert_eq!(shown(&env, &cwd, &[], &[], "a:TASK-1"), "a");
    // Only --store.
    assert_eq!(listed(&env, &cwd, &["--store", "a"], &[]), ["a"]);
    // And without any of them, still the single file: `store init` does not set a default.
    assert_eq!(listed(&env, &cwd, &[], &[]), ["single"]);
}

#[test]
fn a_broken_stores_toml_stops_with_exit_code_1_and_names_the_file() {
    let env = Env::new();
    single_file_with_issue(&env);
    fs::write(env.stores_toml(), "default = [\n").unwrap();
    let message = failure(&env.run(&["list"]));
    assert!(message.contains(&env.stores_toml().display().to_string()), "{message}");
    // --db does not read it.
    let single = env.data().join("tickets.db").display().to_string();
    json(&env.run(&["--json", "--db", &single, "list"]));
}

// --- 2. names that are not registered, a broken .rs-tickets.toml --------------------------------

#[test]
fn a_name_that_is_not_registered_stops_with_exit_code_1_at_every_stage() {
    let env = Env::new();
    env.init("a");
    let check = |message: String| {
        assert!(message.contains("zz"), "{message}");
        assert!(message.contains("store clone"), "{message}");
    };
    check(failure(&env.run(&["--store", "zz", "list"])));
    check(failure(&env.run_env("RS_TICKETS_STORE", "zz", &["list"])));
    let project = env.home.path().join("project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".rs-tickets.toml"), "store = \"zz\"\n").unwrap();
    let message = failure(&env.run_in(&project, &["list"]));
    check(message.clone());
    assert!(message.contains(".rs-tickets.toml"), "{message}");
    let mut stores = fs::read_to_string(env.stores_toml()).unwrap();
    stores.insert_str(0, "default = \"zz\"\n");
    fs::write(env.stores_toml(), stores).unwrap();
    check(failure(&env.run(&["list"])));
    // JSON errors carry the same message.
    let output = env.run(&["--json", "--store", "zz", "list"]);
    let message = failure(&output);
    let value: Value = serde_json::from_str(&message).unwrap();
    assert!(value["message"].as_str().unwrap().contains("store clone"), "{value}");
    // Nothing was created for the missing name.
    assert!(!env.ledger("zz").exists());
}

#[test]
fn a_broken_project_file_stops_with_exit_code_1_and_names_the_file() {
    let env = Env::new();
    env.init("a");
    let project = env.home.path().join("broken");
    let nested = project.join("inner");
    fs::create_dir_all(&nested).unwrap();
    for content in ["store = \n", "store = 3\n", "name = \"a\"\n", "store = \"Not-A-Name\"\n"] {
        fs::write(project.join(".rs-tickets.toml"), content).unwrap();
        let message = failure(&env.run_in(&nested, &["list"]));
        assert!(message.contains(".rs-tickets.toml"), "{content}: {message}");
        assert!(message.contains("broken"), "{content}: {message}");
    }
    // A stage above the file decides without reading it.
    json(&env.run_in(&nested, &["--json", "--store", "a", "list"]));
}

// --- 3. store list / default / remove / which -------------------------------------------------

#[test]
fn store_list_default_remove_and_which() {
    let env = Env::new();
    env.init("personal");
    env.init("work");

    let list = env.ok(&["store", "list"]);
    assert_eq!(list["schema"], "rs-tickets.store-list/v1");
    let stores = list["stores"].as_array().unwrap();
    assert_eq!(stores.len(), 2, "{list}");
    assert_eq!(stores[0]["name"], "personal");
    assert_eq!(stores[1]["name"], "work");
    assert_eq!(PathBuf::from(stores[1]["path"].as_str().unwrap()), env.ledger("work"));
    assert_eq!(stores[0]["default"], false);
    assert_eq!(stores[0]["current"], false);
    assert_eq!(stores[0]["remote"], Value::Null);
    assert_eq!(list["current"]["source"], "single-file", "{list}");

    // default
    let changed = env.ok(&["store", "default", "work"]);
    assert_eq!(changed["default"], "work", "{changed}");
    let toml = fs::read_to_string(env.stores_toml()).unwrap();
    assert!(toml.contains("default = \"work\""), "{toml}");
    let list = env.ok(&["store", "list"]);
    assert_eq!(list["stores"][1]["default"], true);
    assert_eq!(list["stores"][1]["current"], true);
    assert_eq!(list["current"]["source"], "default");
    let message = failure(&env.run(&["store", "default", "nope"]));
    assert!(message.contains("nope"), "{message}");
    assert!(fs::read_to_string(env.stores_toml()).unwrap().contains("default = \"work\""));

    // text output: a mark on the current ledger and how it was chosen
    let human = text(&env.run(&["--lang", "en", "store", "list"]));
    let work_line = human.lines().find(|line| line.contains("work")).unwrap();
    assert!(work_line.starts_with('*'), "{human}");
    let personal_line = human.lines().find(|line| line.contains("personal")).unwrap();
    assert!(!personal_line.starts_with('*'), "{human}");
    assert!(human.contains("default"), "{human}");
    let human = text(&env.run(&["--lang", "en", "--store", "personal", "store", "list"]));
    assert!(human.lines().find(|line| line.contains("personal")).unwrap().starts_with('*'), "{human}");
    assert!(human.contains("--store"), "{human}");

    // which (text and JSON)
    let human = text(&env.run(&["--lang", "en", "store", "which"]));
    assert!(human.contains("work"), "{human}");
    assert!(human.contains("stores.toml"), "{human}");
    let human = text(&env.run(&["--lang", "ja", "store", "which"]));
    assert!(human.contains("work"), "{human}");
    let chosen = env.ok(&["store", "which"]);
    assert_eq!(chosen["schema"], "rs-tickets.store-which/v1");
    assert_eq!(chosen["store"], "work");
    assert_eq!(
        PathBuf::from(chosen["database"].as_str().unwrap()),
        env.ledger("work").join("local").join("tickets.db")
    );

    // remove the default: the registration and the default go, the directory stays
    let removed = env.ok(&["store", "remove", "work"]);
    assert_eq!(removed["name"], "work", "{removed}");
    assert_eq!(removed["was_default"], true, "{removed}");
    assert!(env.ledger("work").join("ledger.toml").is_file());
    let toml = fs::read_to_string(env.stores_toml()).unwrap();
    assert!(!toml.contains("default"), "{toml}");
    assert!(!toml.contains("work"), "{toml}");
    let list = env.ok(&["store", "list"]);
    assert_eq!(list["stores"].as_array().unwrap().len(), 1);
    assert_eq!(list["current"]["source"], "single-file");
    let human = text(&env.run(&["--lang", "en", "store", "remove", "personal"]));
    assert!(human.contains(&env.ledger("personal").display().to_string()), "{human}");
    assert!(env.ledger("personal").join("ledger.toml").is_file());
    failure(&env.run(&["store", "remove", "personal"]));
    let human = text(&env.run(&["--lang", "en", "store", "which"]));
    assert!(human.contains(&env.data().join("tickets.db").display().to_string()), "{human}");
    // which never creates the database it names
    assert!(!env.data().join("tickets.db").exists());
}

#[test]
fn store_list_still_lists_when_the_current_ledger_cannot_be_chosen() {
    let env = Env::new();
    env.init("a");
    let list = json(&env.run_env("RS_TICKETS_STORE", "zz", &["--json", "store", "list"]));
    assert_eq!(list["stores"].as_array().unwrap().len(), 1);
    assert_eq!(list["current"], Value::Null);
    assert!(list["error"].as_str().unwrap().contains("zz"), "{list}");
    failure(&env.run_env("RS_TICKETS_STORE", "zz", &["store", "which"]));
}

// --- 4. keys with a ledger name ---------------------------------------------------------------

#[test]
fn a_key_with_a_ledger_name_opens_that_ledger_for_reads_and_writes() {
    let env = Env::new();
    env.ledger_with_issue("personal", "p1");
    env.ledger_with_issue("work", "w1");
    env.ok(&["--store", "work", "create", "--project", "TASK", "--type", "Task", "--summary", "w2"]);
    env.ok(&["store", "default", "personal"]);

    assert_eq!(env.ok(&["show", "TASK-1"])["summary"], "p1");
    assert_eq!(env.ok(&["show", "work:TASK-1"])["summary"], "w1");
    // It wins over the stages below it; with --store it must name the same ledger.
    assert_eq!(env.ok(&["--store", "work", "show", "work:TASK-1"])["summary"], "w1");
    failure(&env.run(&["--store", "personal", "show", "work:TASK-1"]));

    let edited = env.ok(&["edit", "work:TASK-1", "--summary", "w1 edited"]);
    assert_eq!(edited["summary"], "w1 edited");
    assert_eq!(env.ok(&["--store", "work", "show", "TASK-1"])["summary"], "w1 edited");
    assert_eq!(env.ok(&["--store", "personal", "show", "TASK-1"])["summary"], "p1");

    let moved = env.ok(&["transition", "work:TASK-1", "In Progress"]);
    assert_eq!(moved["status"], "In Progress");
    assert_eq!(env.ok(&["show", "TASK-1"])["status"], "To Do");

    env.ok(&["comment", "work:TASK-1", "--body", "from personal's directory"]);
    let shown = env.ok(&["show", "work:TASK-1", "--comments"]);
    assert_eq!(shown["comments"].as_array().unwrap().len(), 1, "{shown}");
    assert_eq!(env.ok(&["show", "TASK-1", "--comments"])["comments"].as_array().unwrap().len(), 0);

    // A key without a name is looked up in the ledger of the named one.
    let linked = env.ok(&["link", "work:TASK-1", "--relates", "TASK-2"]);
    assert_eq!(linked["links"].as_array().unwrap().len(), 1, "{linked}");
    assert_eq!(env.ok(&["show", "work:TASK-2"])["links"].as_array().unwrap().len(), 1);
    assert_eq!(env.ok(&["show", "TASK-1"])["links"].as_array().unwrap().len(), 0);
    // Several keys of one ledger are fine.
    env.ok(&["link", "work:TASK-1", "--blocks", "work:TASK-2"]);

    // Keys of two ledgers in one command are refused.
    let message = failure(&env.run(&["link", "personal:TASK-1", "--relates", "work:TASK-2"]));
    assert!(message.contains("personal") && message.contains("work"), "{message}");
    // With --db, a key with a ledger name is refused.
    let db = env.home.path().join("x.db").display().to_string();
    let message = failure(&env.run(&["--db", &db, "show", "work:TASK-1"]));
    assert!(message.contains("--db"), "{message}");
    // An unknown or malformed ledger name.
    let message = failure(&env.run(&["show", "nope:TASK-1"]));
    assert!(message.contains("store clone"), "{message}");
    failure(&env.run(&["show", "Work:TASK-1"]));
}

// --- 5. --all-stores ---------------------------------------------------------------------------

#[test]
fn list_stats_and_pick_across_all_stores() {
    let env = Env::new();
    for name in ["personal", "work"] {
        env.init(name);
        env.ok(&["--store", name, "project", "create", "TASK", "--name", "Tasks"]);
    }
    env.create_at("personal", "2026-12-02T01:00:00.000Z", "p first");
    env.create_at("work", "2026-12-02T02:00:00.000Z", "w first");
    env.create_at("personal", "2026-12-02T03:00:00.000Z", "p second");
    env.create_at("work", "2026-12-02T04:00:00.000Z", "w second");
    env.ok(&["--store", "work", "transition", "TASK-1", "Done"]);

    let all = env.ok(&["list", "--all-stores"]);
    assert_eq!(all["total"], 4, "{all}");
    let issues = all["issues"].as_array().unwrap();
    let pairs = issues
        .iter()
        .map(|issue| format!("{}:{}", issue["store"].as_str().unwrap(), issue["key"].as_str().unwrap()))
        .collect::<Vec<_>>();
    // The default order (project, number) is applied after merging; the ledgers in name order break ties.
    assert_eq!(pairs, ["personal:TASK-1", "work:TASK-1", "personal:TASK-2", "work:TASK-2"], "{all}");
    // Existing fields are unchanged: the key has no ledger name in JSON.
    assert_eq!(issues[0]["project"], "TASK");
    assert_eq!(issues[0]["schema"], "rs-tickets.issue/v1");

    // --limit after merging, with the order of the JQL
    let newest = env.ok(&["list", "--all-stores", "--limit", "3", "--jql", "ORDER BY created DESC"]);
    assert_eq!(summaries(&newest), ["w second", "p second", "w first"], "{newest}");
    assert_eq!(newest["total"], 4);
    let filtered = env.ok(&["list", "--all-stores", "--jql", "status = Done"]);
    assert_eq!(summaries(&filtered), ["w first"]);
    assert_eq!(filtered["issues"][0]["store"], "work");

    let human = text(&env.run(&["--lang", "en", "list", "--all-stores"]));
    for key in ["personal:TASK-1", "personal:TASK-2", "work:TASK-1", "work:TASK-2"] {
        assert!(human.contains(key), "{key}: {human}");
    }

    // stats: per ledger and in total
    let stats = env.ok(&["stats", "--all-stores"]);
    assert_eq!(stats["schema"], "rs-tickets.stats-all-stores/v1", "{stats}");
    assert_eq!(stats["stores"][0]["store"], "personal");
    assert_eq!(stats["stores"][0]["by_category"]["new"], 2);
    assert_eq!(stats["stores"][1]["store"], "work");
    assert_eq!(stats["stores"][1]["by_category"]["done"], 1);
    assert_eq!(stats["total"]["by_category"]["new"], 3);
    assert_eq!(stats["total"]["by_category"]["done"], 1);
    let human = text(&env.run(&["--lang", "en", "stats", "--all-stores"]));
    assert!(human.contains("personal") && human.contains("work"), "{human}");

    // pick: merged by the pick order (open first, then the most recently updated), limit after merging
    let picked = env.ok(&["pick", "first", "--all-stores"]);
    let pairs = picked["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| format!("{}:{}", issue["store"].as_str().unwrap(), issue["key"].as_str().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(pairs, ["personal:TASK-1", "work:TASK-1"], "{picked}");
    let picked = env.ok(&["pick", "second", "--all-stores", "--limit", "1"]);
    assert_eq!(picked["issues"].as_array().unwrap().len(), 1);
    assert_eq!(picked["issues"][0]["store"], "work", "{picked}");
    let human = text(&env.run(&["--lang", "en", "pick", "TASK-2", "--all-stores"]));
    assert!(human.contains("personal:TASK-2") && human.contains("work:TASK-2"), "{human}");

    // A ledger that cannot be opened: one warning line, the others still answer.
    let mut stores = fs::read_to_string(env.stores_toml()).unwrap();
    stores.push_str(&format!(
        "\n[stores.broken]\npath = {}\n",
        toml_edit::value(env.home.path().join("nowhere").display().to_string())
    ));
    fs::write(env.stores_toml(), stores).unwrap();
    let output = env.run(&["--json", "list", "--all-stores"]);
    let value = json(&output);
    assert_eq!(value["total"], 4);
    let warning = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(warning.lines().count(), 1, "{warning}");
    assert!(warning.contains("broken"), "{warning}");
    assert!(!env.home.path().join("nowhere").exists());

    // Writes never take --all-stores.
    assert_eq!(
        env.run(&["create", "--all-stores", "--project", "TASK", "--type", "Task", "--summary", "x"])
            .status
            .code(),
        Some(1)
    );
}

// --- 6. nothing registered ---------------------------------------------------------------------

#[test]
fn without_any_ledger_the_single_file_opens_as_before() {
    let env = Env::new();
    let doctor = env.ok(&["doctor"]);
    assert_eq!(PathBuf::from(doctor["db"].as_str().unwrap()), env.data().join("tickets.db"));
    assert!(!env.stores_toml().exists());
    assert!(!env.data().join("stores").exists());
    env.ok(&["project", "create", "TASK", "--name", "Tasks"]);
    env.ok(&["create", "--project", "TASK", "--type", "Task", "--summary", "solo"]);
    // --all-stores with no ledger lists the single file.
    let all = env.ok(&["list", "--all-stores"]);
    assert_eq!(summaries(&all), ["solo"]);
    assert_eq!(all["issues"][0]["store"], Value::Null);
    let list = env.ok(&["store", "list"]);
    assert_eq!(list["stores"].as_array().unwrap().len(), 0);
    assert_eq!(list["current"]["source"], "single-file");
}

// --- 7. the background sync of a ledger chosen without --store ----------------------------------

/// Waits until no sync holds the lock of `ledger`.
fn wait_unlocked(ledger: &Path) {
    let lock = ledger.join("local").join("sync.lock");
    assert!(wait_for(Duration::from_secs(60), || {
        !lock.exists()
            || fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&lock)
                .is_ok_and(|file| file.try_lock().is_ok())
    }));
}

#[test]
fn a_write_in_a_ledger_chosen_by_the_project_file_or_a_key_syncs_that_ledger() {
    let work_remote = Remote::new();
    let personal_remote = Remote::new();
    let env = Env::new();
    for (name, remote) in [("work", &work_remote), ("personal", &personal_remote)] {
        env.ok(&["store", "init", name, "--remote", &remote.url()]);
        env.ok(&["--store", name, "project", "create", "TASK", "--name", "Tasks"]);
    }
    env.ok(&["store", "default", "personal"]);
    let work_before = work_remote.commits();
    let personal_before = personal_remote.commits();

    // .rs-tickets.toml chooses work.
    let project = env.home.path().join("work-project");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(".rs-tickets.toml"), "store = \"work\"\n").unwrap();
    let mut command = env.command_in(
        &project,
        &["--json", "create", "--project", "TASK", "--type", "Task", "--summary", "pushed"],
    );
    command.env_remove("RS_TICKETS_NO_AUTO_SYNC");
    assert_eq!(json(&command.output().unwrap())["key"], "TASK-1");
    assert!(
        wait_for(Duration::from_secs(60), || work_remote.commits() > work_before),
        "the background sync did not push work: {} commits",
        work_remote.commits()
    );
    wait_unlocked(&env.ledger("work"));
    let work_after = work_remote.commits();

    // A key with a ledger name, from a directory whose ledger is personal.
    let mut command = env.command_in(&env.cwd(), &["--json", "edit", "work:TASK-1", "--summary", "pushed again"]);
    command.env_remove("RS_TICKETS_NO_AUTO_SYNC");
    json(&command.output().unwrap());
    assert!(
        wait_for(Duration::from_secs(60), || work_remote.commits() > work_after),
        "the background sync did not push work after a key with a ledger name: {} commits",
        work_remote.commits()
    );
    wait_unlocked(&env.ledger("work"));
    wait_unlocked(&env.ledger("personal"));
    assert_eq!(personal_remote.commits(), personal_before);
    let log = work_remote.git(&work_remote.bare(), &["log", "--format=%s", "main"]);
    assert!(log.status.success());
}
