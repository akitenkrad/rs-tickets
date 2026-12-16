//! P6 (05 §9.5, §9.6): a snapshot per ledger (`store`, `default_store`), written where the
//! ledger's `local/config.toml` says and again after a sync imported operations; `config` for the
//! ledger's settings; and notes whose frontmatter names keys of the default ledger (`TASK-1`) or of
//! another one (`work:TASK-1`).
//!
//! Every command runs with `HOME` in a temporary directory (`sync_test_env::isolate`).

use std::fs;
use std::path::Path;

use serde_json::Value;
use tempfile::tempdir;

use super::support::{run, toml_string};
use super::sync_p3_git::{Machine, Remote, create, json, ok};

fn configure_snapshot(machine: &Machine, name: &str, snapshot: &Path) {
    let local = machine.ledger(name).join("local");
    fs::create_dir_all(&local).unwrap();
    fs::write(
        local.join("config.toml"),
        format!("[snapshot]\npath = {}\n", toml_string(&snapshot.display().to_string())),
    )
    .unwrap();
}

fn read_snapshot(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))).unwrap()
}

fn summaries(snapshot: &Value) -> Vec<String> {
    let mut summaries = snapshot["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["summary"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    summaries.sort();
    summaries
}

/// Two ledgers without a remote, personal the default, each with project TASK.
fn two_ledgers() -> (Remote, Machine) {
    let remote = Remote::new();
    let machine = Machine::new(&remote);
    machine.init("personal", None);
    machine.init("work", None);
    json(&machine.run(&["store", "default", "personal"]));
    for name in ["personal", "work"] {
        machine.ok(name, &["project", "create", "TASK", "--name", "Tasks"]);
    }
    (remote, machine)
}

#[test]
fn a_write_in_a_ledger_writes_the_snapshot_named_in_its_local_config_with_its_name_and_the_default() {
    let (_remote, machine) = two_ledgers();
    let out = tempdir().unwrap();
    let personal = out.path().join("rs-tickets.personal.snapshot.json");
    configure_snapshot(&machine, "personal", &personal);

    machine.ok("personal", &["create", "--project", "TASK", "--type", "Task", "--summary", "mine"]);
    let snapshot = read_snapshot(&personal);
    assert_eq!(snapshot["schema"], "rs-tickets.snapshot/v1");
    assert_eq!(snapshot["store"], "personal", "{snapshot}");
    assert_eq!(snapshot["default_store"], "personal", "{snapshot}");
    assert_eq!(summaries(&snapshot), ["mine"]);
    assert_eq!(snapshot["issues"][0]["key"], "TASK-1", "keys carry no ledger name: {snapshot}");

    // work has no snapshot.path: nothing is written, not even beside the data directory.
    machine.ok("work", &["create", "--project", "TASK", "--type", "Task", "--summary", "theirs"]);
    let written = fs::read_dir(out.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    assert_eq!(written, [std::ffi::OsString::from("rs-tickets.personal.snapshot.json")]);
    assert_eq!(
        summaries(&read_snapshot(&personal)),
        ["mine"],
        "work's write does not touch personal's snapshot"
    );

    // A snapshot of work, once configured, names work and still the default personal.
    let work = out.path().join("rs-tickets.work.snapshot.json");
    configure_snapshot(&machine, "work", &work);
    machine.ok("work", &["edit", "TASK-1", "--summary", "theirs, edited"]);
    let snapshot = read_snapshot(&work);
    assert_eq!(snapshot["store"], "work", "{snapshot}");
    assert_eq!(snapshot["default_store"], "personal", "{snapshot}");
    assert_eq!(summaries(&snapshot), ["theirs, edited"]);
}

#[test]
fn a_single_file_snapshot_has_a_null_store_and_default_store() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let snapshot = directory.path().join("snapshot.json");
    fs::write(
        directory.path().join("config.toml"),
        format!("[snapshot]\npath = {}\n", toml_string(&snapshot.display().to_string())),
    )
    .unwrap();
    ok(&run(&db, &["project", "create", "MYTASK", "--name", "My tasks"]));
    let value = read_snapshot(&snapshot);
    let object = value.as_object().unwrap();
    assert!(object.contains_key("store") && object["store"].is_null(), "{value}");
    assert!(object.contains_key("default_store") && object["default_store"].is_null(), "{value}");
}

#[test]
fn a_sync_that_imports_operations_of_another_replica_writes_the_snapshot_again() {
    let remote = Remote::new();
    let a = Machine::new(&remote);
    let b = Machine::new(&remote);
    a.init("personal", Some(&remote));
    a.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    create(&a, "personal", "first from a");
    a.sync("personal");
    b.clone_from("personal", &remote);
    json(&b.run(&["store", "default", "personal"]));

    let out = tempdir().unwrap();
    let snapshot = out.path().join("b.json");
    configure_snapshot(&b, "personal", &snapshot);

    // Nothing to import: the snapshot is not written.
    let synced = b.sync("personal");
    assert_eq!(synced["imported_groups"], 0, "{synced}");
    assert!(!snapshot.exists(), "a sync that imported nothing wrote the snapshot");

    // A foreground sync that imports a's issue writes it.
    create(&a, "personal", "second from a");
    a.sync("personal");
    let synced = b.sync("personal");
    assert_eq!(synced["imported_groups"], 1, "{synced}");
    let value = read_snapshot(&snapshot);
    assert_eq!(summaries(&value), ["first from a", "second from a"]);
    assert_eq!(value["store"], "personal", "{value}");
    assert_eq!(value["default_store"], "personal", "{value}");

    // So does the background sync a write starts (run here in the foreground, as the child would).
    create(&a, "personal", "third from a");
    a.sync("personal");
    ok(&b.on("personal", &["sync", "--background"]));
    assert_eq!(summaries(&read_snapshot(&snapshot)), ["first from a", "second from a", "third from a"]);
}

#[test]
fn config_sets_reads_and_removes_the_snapshot_path_of_a_ledger_and_of_a_single_file() {
    let (_remote, machine) = two_ledgers();
    let out = tempdir().unwrap();
    let target = out.path().join("work.json");
    let target_text = target.display().to_string();

    let set = machine.ok("work", &["config", "set", "snapshot.path", &target_text]);
    assert_eq!(set["schema"], "rs-tickets.config/v1", "{set}");
    assert_eq!(set["value"], target_text.as_str(), "{set}");
    let local = machine.ledger("work").join("local").join("config.toml");
    assert_eq!(Path::new(set["file"].as_str().unwrap()), local);
    let written = fs::read_to_string(&local).unwrap();
    let document = written.parse::<toml::Table>().unwrap();
    assert_eq!(document["snapshot"]["path"].as_str(), Some(target_text.as_str()), "{written}");
    assert!(!machine.ledger("personal").join("local").join("config.toml").exists());

    assert_eq!(machine.ok("work", &["config", "get", "snapshot.path"])["value"], target_text.as_str());
    machine.ok("work", &["create", "--project", "TASK", "--type", "Task", "--summary", "configured"]);
    assert_eq!(read_snapshot(&target)["store"], "work");

    let unset = machine.ok("work", &["config", "unset", "snapshot.path"]);
    assert!(unset["value"].is_null(), "{unset}");
    assert!(machine.ok("work", &["config", "get", "snapshot.path"])["value"].is_null());

    // Ledger settings of the sync are refused for a single file; snapshot.path is not.
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let refused = run(&db, &["config", "set", "sync.tui_fetch_minutes", "1"]);
    assert_eq!(refused.status.code(), Some(1), "{}", String::from_utf8_lossy(&refused.stdout));
    let single = json(&run(&db, &["config", "set", "snapshot.path", &target_text]));
    assert_eq!(Path::new(single["file"].as_str().unwrap()), directory.path().join("config.toml"));

    let minutes = machine.ok("work", &["config", "set", "sync.tui_fetch_minutes", "1"]);
    assert_eq!(minutes["value"], 1, "{minutes}");
    let unknown = machine.on("work", &["config", "set", "snapshot.nowhere", "x"]);
    assert_eq!(unknown.status.code(), Some(1));
}

#[test]
fn config_gets_and_sets_tui_import_inbox_and_rejects_non_boolean_values() {
    let (_remote, machine) = two_ledgers();

    let missing = machine.ok("work", &["config", "get", "sync.tui_import_inbox"]);
    assert!(missing["value"].is_null(), "{missing}");

    let set = machine.ok("work", &["config", "set", "sync.tui_import_inbox", "true"]);
    assert_eq!(set["schema"], "rs-tickets.config/v1", "{set}");
    assert_eq!(set["key"], "sync.tui_import_inbox", "{set}");
    assert_eq!(set["value"], true, "{set}");
    assert_eq!(machine.ok("work", &["config", "get", "sync.tui_import_inbox"])["value"], true);
    let config = fs::read_to_string(machine.ledger("work").join("local/config.toml")).unwrap();
    assert_eq!(
        config.parse::<toml::Table>().unwrap()["sync"]["tui_import_inbox"].as_bool(),
        Some(true),
        "{config}"
    );

    let invalid = machine.on("work", &["config", "set", "sync.tui_import_inbox", "yes"]);
    assert_eq!(invalid.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&invalid.stderr).unwrap();
    assert!(error["message"].as_str().unwrap().contains("must be true or false"), "{error}");
}

#[test]
fn a_bare_key_in_a_note_belongs_to_the_default_ledger_and_a_named_key_to_its_ledger() {
    let (_remote, machine) = two_ledgers();
    for name in ["personal", "work"] {
        machine.ok(name, &["create", "--project", "TASK", "--type", "Task", "--summary", name]);
    }
    let vault = tempdir().unwrap();
    fs::write(vault.path().join("Personal note.md"), "---\njira:\n  - TASK-1\n---\nbody\n").unwrap();
    fs::write(vault.path().join("Work note.md"), "---\njira:\n  - work:TASK-1\n---\nbody\n").unwrap();
    fs::write(vault.path().join("Both.md"), "---\njira: [TASK-1, 'work:TASK-1']\n---\n").unwrap();
    fs::write(vault.path().join("Elsewhere.md"), "---\njira:\n  - other:TASK-1\n---\n").unwrap();
    // [obsidian] does not depend on the ledger: it is read from the data directory (05 §9.6).
    fs::write(
        machine.data().join("config.toml"),
        format!(
            "[obsidian]\nvault_name = \"Vault\"\nvault_path = {}\nfrontmatter_keys = [\"jira\"]\n",
            toml_string(&vault.path().display().to_string())
        ),
    )
    .unwrap();

    let paths = |value: Value| {
        let mut paths = value["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|note| note["path"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>();
        paths.sort();
        paths
    };
    assert_eq!(paths(machine.ok("personal", &["notes", "TASK-1"])), ["Both", "Personal note"]);
    assert_eq!(paths(machine.ok("work", &["notes", "TASK-1"])), ["Both", "Work note"]);
    // The same through a key with a ledger name, from wherever.
    assert_eq!(paths(json(&machine.run(&["notes", "work:TASK-1"]))), ["Both", "Work note"]);
    assert_eq!(paths(json(&machine.run(&["notes", "TASK-1"]))), ["Both", "Personal note"]);
}

#[test]
fn a_backup_without_a_directory_goes_to_the_ledgers_own_local_backups() {
    // Two ledgers back up on the same day: each keeps its own files in `<ledger>/local/backups/`,
    // and neither touches the data directory's `backups/` (which holds the single file's backups).
    let (_remote, machine) = two_ledgers();
    machine.ok("personal", &["create", "--project", "TASK", "--type", "Task", "--summary", "mine"]);
    machine.ok("work", &["create", "--project", "TASK", "--type", "Task", "--summary", "theirs"]);

    for name in ["personal", "work"] {
        let report = json(&machine.run(&["--store", name, "backup"]));
        let expected = machine.ledger(name).join("local").join("backups");
        assert_eq!(
            Path::new(report["directory"].as_str().unwrap()).canonicalize().unwrap(),
            expected.canonicalize().unwrap(),
            "{report}"
        );
        let database = expected.join(report["database"].as_str().unwrap());
        assert!(database.exists(), "{}", database.display());
    }
    let shared = super::sync_test_env::data_dir(machine.home.path()).join("backups");
    assert!(!shared.exists(), "a ledger's backup must not write {}", shared.display());
}
