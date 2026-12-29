//! P2: ledgers (`store init [--from]`, the genesis, `ops/<replica>/YYYY-MM.jsonl`, `sync verify` /
//! `sync rebuild`). Every test points `HOME` and `APPDATA` at a temporary directory
//! (`super::sync_test_env::isolate`), so the data directory and `stores.toml` are the test's own.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use rusqlite::Connection;
use serde_json::Value;
use tempfile::{TempDir, tempdir};

use super::support::{NOW, set_test_time_zone};
use super::sync_test_env::{data_dir, isolate};

const AT: &str = "2026-11-20T09:00:00.000Z";

struct Env {
    home: TempDir,
}

impl Env {
    fn new() -> Self {
        Self { home: tempdir().unwrap() }
    }

    fn data(&self) -> PathBuf {
        data_dir(self.home.path())
    }

    fn ledger(&self, name: &str) -> PathBuf {
        self.data().join("stores").join(name)
    }

    fn database(&self, name: &str) -> PathBuf {
        self.ledger(name).join("local").join("tickets.db")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
        command.arg("--json").args(args).env("RS_TICKETS_NOW", NOW);
        isolate(&mut command, self.home.path());
        set_test_time_zone(&mut command);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn run_at(&self, now: &str, args: &[&str]) -> Output {
        let mut command = self.command(args);
        command.env("RS_TICKETS_NOW", now);
        command.output().unwrap()
    }

    /// Runs a command on ledger `name`.
    fn on(&self, name: &str, args: &[&str]) -> Output {
        let mut all = vec!["--store", name];
        all.extend_from_slice(args);
        self.run(&all)
    }

    fn ok(&self, name: &str, args: &[&str]) -> Value {
        json(&self.on(name, args))
    }

    fn verify(&self, name: &str) -> (Option<i32>, Value) {
        let output = self.on(name, &["sync", "verify"]);
        let value =
            serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("verify printed no JSON: {}", String::from_utf8_lossy(&output.stderr)));
        (output.status.code(), value)
    }

    fn assert_verified(&self, name: &str) {
        let (code, value) = self.verify(name);
        assert_eq!(code, Some(0), "{value}");
        assert_eq!(value["same"], true, "{value}");
    }

    fn init(&self, name: &str, from: Option<&Path>) -> Value {
        let mut args = vec!["store".to_owned(), "init".to_owned(), name.to_owned()];
        if let Some(from) = from {
            args.push("--from".to_owned());
            args.push(from.display().to_string());
        }
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        json(&self.run(&args))
    }

    /// Registers an existing ledger directory under another name (what `store clone` will do in
    /// P5 without git).
    fn register(&self, name: &str, root: &Path) {
        let file = self.data().join("stores.toml");
        let mut text = fs::read_to_string(&file).unwrap_or_default();
        text.push_str(&format!("\n[stores.{name}]\npath = {}\n", toml_edit::value(root.display().to_string())));
        fs::write(file, text).unwrap();
    }
}

fn json(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn failure(output: &Output) -> String {
    assert!(!output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn replica_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = fs::read_dir(root.join("ops"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    dirs.sort();
    dirs
}

fn file_names(dir: &Path) -> Vec<String> {
    let mut names = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    names.sort();
    names
}

/// The log files of a replica directory (`replica.toml`, added in P3, is left out).
fn log_names(dir: &Path) -> Vec<String> {
    file_names(dir).into_iter().filter(|name| name.ends_with(".jsonl")).collect()
}

fn count(connection: &Connection, sql: &str) -> i64 {
    connection.query_row(sql, [], |row| row.get(0)).unwrap()
}

fn replica_of(database: &Path) -> String {
    Connection::open(database)
        .unwrap()
        .query_row("SELECT replica_id FROM local_replica", [], |row| row.get(0))
        .unwrap()
}

/// A few writes of every kind.
fn write_some(env: &Env, name: &str) {
    env.ok(name, &["project", "create", "DEMO", "--name", "Demo"]);
    env.ok(
        name,
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "one", "--label", "x"],
    );
    env.ok(name, &["create", "--project", "DEMO", "--type", "Task", "--summary", "two"]);
    env.ok(name, &["edit", "DEMO-1", "--summary", "first", "--add-label", "y"]);
    env.ok(name, &["comment", "DEMO-1", "--body", "hello"]);
    env.ok(name, &["link", "DEMO-1", "--blocks", "DEMO-2"]);
    env.ok(
        name,
        &["sprint", "create", "--project", "DEMO", "--start", "2026-12-01", "--end", "2026-12-14"],
    );
    env.ok(name, &["sprint", "add", "1", "DEMO-2"]);
}

/// A schema v5 database (before the operation log) holding every kind of row that a genesis
/// carries, plus events, commands, and `import_raw`, which it does not.
fn v5_database(path: &Path) {
    let connection = Connection::open(path).unwrap();
    for sql in [
        include_str!("../../src/store/schema_v1.sql"),
        include_str!("../../src/store/schema_v2.sql"),
        include_str!("../../src/store/schema_v3.sql"),
        include_str!("../../src/store/schema_v4.sql"),
        include_str!("../../src/store/schema_v5.sql"),
    ] {
        connection.execute_batch(sql).unwrap();
    }
    connection.pragma_update(None, "user_version", 5).unwrap();
    connection
        .execute_batch(&format!(
            "INSERT INTO projects(key,name,next_seq,created_at) VALUES ('DEMO','Demo',4,'2026-11-01T00:00:00.000Z');
             INSERT INTO project_aliases(alias,project_key,created_at) VALUES ('OLD','DEMO','2026-11-10T00:00:00.000Z');
             INSERT INTO issue_types(project_key,name,hierarchy,position) VALUES ('DEMO','Epic',1,0),('DEMO','Task',0,1);
             INSERT INTO statuses(project_key,name,category,position) VALUES ('DEMO','Open','new',0),('DEMO','Done','done',1);
             INSERT INTO transitions(project_key,from_status,to_status,name) VALUES ('DEMO',NULL,'Done','Finish');
             INSERT INTO issues(key,project_key,seq,issue_type,parent_key,summary,description_md,status,priority,start_date,due_date,story_points,created_at,updated_at)
               VALUES ('DEMO-1','DEMO',1,'Epic',NULL,'Epic one','body','Open','High','2026-11-01','2026-12-31',NULL,'{AT}','2026-11-21T00:00:00.000Z'),
                      ('DEMO-2','DEMO',2,'Task','DEMO-1','Child','','Done',NULL,NULL,NULL,3.0,'2026-11-20T10:00:00.000Z','2026-11-22T00:00:00.000Z'),
                      ('DEMO-3','DEMO',3,'Task',NULL,'Lone','','Open',NULL,NULL,NULL,NULL,'2026-11-20T11:00:00.000Z','2026-11-20T11:00:00.000Z');
             INSERT INTO issue_key_aliases(alias,issue_key,created_at) VALUES
               ('OLD-1','DEMO-1','2026-11-10T00:00:00.000Z'),('OLD-2','DEMO-2','2026-11-10T00:00:00.000Z'),('OLD-3','DEMO-3','2026-11-10T00:00:00.000Z');
             INSERT INTO labels(issue_key,label) VALUES ('DEMO-1','alpha'),('DEMO-2','beta');
             INSERT INTO comments(issue_key,body_md,created_at,updated_at) VALUES
               ('DEMO-1','first','2026-11-20T12:00:00.000Z','2026-11-20T12:00:00.000Z'),
               ('DEMO-1','edited','2026-11-20T13:00:00.000Z','2026-11-21T13:00:00.000Z');
             INSERT INTO links(link_type,source_key,target_key,created_at) VALUES ('Blocks','DEMO-2','DEMO-3','2026-11-20T14:00:00.000Z');
             INSERT INTO sprints(project_key,name,state,start_date,end_date,goal,created_at,completed_at) VALUES
               ('DEMO','Sprint 1','closed','2026-11-01','2026-11-14','ship','2026-10-31T00:00:00.000Z','2026-11-14T10:00:00.000Z'),
               ('DEMO','Sprint 2','active','2026-11-15','2026-11-28','','2026-11-14T11:00:00.000Z',NULL);
             INSERT INTO sprint_issues(sprint_id,issue_key,added_at,removed_at) VALUES
               (1,'DEMO-2','2026-11-01T00:00:00.000Z','2026-11-14T10:00:00.000Z'),
               (2,'DEMO-2','2026-11-14T10:00:00.000Z',NULL),
               (2,'DEMO-3','2026-11-15T00:00:00.000Z',NULL);
             INSERT INTO operations(at,actor,kind,summary) VALUES ('{AT}','legacy','issue_created','Created DEMO-1');
             INSERT INTO events(at,actor,issue_key,sprint_id,kind,field,old_value,new_value,operation_id) VALUES
               ('{AT}','legacy','DEMO-1',NULL,'created',NULL,NULL,'Epic one',1),
               ('2026-11-14T10:00:00.000Z','legacy','DEMO-2',2,'sprint_added',NULL,NULL,'2',NULL);
             INSERT INTO import_raw(source,entity,entity_id,fetched_at,json) VALUES
               ('jira','issue','10001','{AT}','{{\"key\":\"DEMO-1\"}}'),('jira','issue','10002','{AT}','{{\"key\":\"DEMO-2\"}}');"
        ))
        .unwrap();
}

fn sha(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap()
}

#[test]
fn init_lays_out_a_ledger_and_writes_verify() {
    let env = Env::new();
    let report = env.init("personal", None);
    assert_eq!(report["name"], "personal");
    let root = env.ledger("personal");
    assert!(root.join("ops").is_dir());
    assert!(root.join("local").join("tickets.db").is_file());
    assert_eq!(fs::read_to_string(root.join(".gitattributes")).unwrap(), "* -text\n");
    assert_eq!(fs::read_to_string(root.join(".gitignore")).unwrap(), "local/\n");
    let ledger = fs::read_to_string(root.join("ledger.toml")).unwrap().parse::<toml::Table>().unwrap();
    assert_eq!(ledger["name"].as_str(), Some("personal"));
    assert_eq!(ledger["format"].as_integer(), Some(1));
    assert_eq!(ledger["ledger_id"].as_str(), report["ledger_id"].as_str());
    assert!(!root.join("local").join("replica.toml").exists());
    let stores = fs::read_to_string(env.data().join("stores.toml"))
        .unwrap()
        .parse::<toml::Table>()
        .unwrap();
    assert_eq!(stores["stores"]["personal"]["path"].as_str().map(PathBuf::from), Some(root.clone()));

    write_some(&env, "personal");
    env.assert_verified("personal");
    let listed = env.ok("personal", &["list", "--jql", "project = DEMO"]);
    assert_eq!(listed["issues"].as_array().unwrap().len(), 2);

    // The writes went to this replica's month file; nothing else was created.
    let dirs = replica_dirs(&root);
    assert_eq!(dirs.len(), 1);
    assert_eq!(dirs[0].file_name().unwrap().to_string_lossy(), replica_of(&env.database("personal")));
    assert_eq!(log_names(&dirs[0]), ["0000-genesis.jsonl", "2026-12.jsonl"]);

    // A second init of the same name, and a bad name, are refused.
    failure(&env.run(&["store", "init", "personal"]));
    failure(&env.run(&["store", "init", "Personal"]));
    failure(&env.run(&["store", "init", "9lives"]));
}

#[test]
fn a_new_month_starts_a_new_file() {
    let env = Env::new();
    env.init("personal", None);
    env.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    json(&env.run_at(
        "2027-01-01T00:00:01.000Z",
        &[
            "--store",
            "personal",
            "create",
            "--project",
            "DEMO",
            "--type",
            "Task",
            "--summary",
            "january",
        ],
    ));
    let dirs = replica_dirs(&env.ledger("personal"));
    assert_eq!(log_names(&dirs[0]), ["0000-genesis.jsonl", "2026-12.jsonl", "2027-01.jsonl"]);
    env.assert_verified("personal");
}

#[test]
fn init_from_a_v5_database_keeps_the_source_and_the_genesis_alone_rebuilds_it() {
    let env = Env::new();
    let source_dir = tempdir().unwrap();
    let source = source_dir.path().join("tickets.db");
    v5_database(&source);
    let before = sha(&source);
    let listing_before = file_names(source_dir.path());

    let report = env.init("personal", Some(&source));
    assert_eq!(report["comparison"]["same"], true, "{report}");
    assert!(report["genesis"]["groups"].as_u64().unwrap() > 0);
    assert_eq!(sha(&source), before, "the source database was modified");
    assert_eq!(file_names(source_dir.path()), listing_before, "files appeared next to the source");

    // Every genesis group is a `genesis` command, and nothing else is in the log.
    let dirs = replica_dirs(&env.ledger("personal"));
    assert_eq!(dirs.len(), 1);
    assert_eq!(log_names(&dirs[0]), ["0000-genesis.jsonl"]);
    let genesis = fs::read_to_string(dirs[0].join("0000-genesis.jsonl")).unwrap();
    let headers = genesis
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter_map(|op| op.get("cmd").cloned())
        .collect::<Vec<_>>();
    assert!(!headers.is_empty());
    assert!(headers.iter().all(|cmd| cmd["kind"] == "genesis"), "{headers:?}");

    env.assert_verified("personal");
    let issue = env.ok("personal", &["show", "OLD-2"]);
    assert_eq!(issue["key"], "DEMO-2");
    assert_eq!(issue["parent"], "DEMO-1");

    // The local database kept the machine-local data of the source.
    let connection = Connection::open(env.database("personal")).unwrap();
    assert_eq!(count(&connection, "SELECT COUNT(*) FROM import_raw"), 2);
    assert_eq!(count(&connection, "SELECT COUNT(*) FROM events WHERE op_id IS NULL"), 2);
    // Applying the genesis does not tell the source's history a second time.
    assert_eq!(count(&connection, "SELECT COUNT(*) FROM events"), 2);
    assert_eq!(
        count(
            &connection,
            "SELECT COUNT(*) FROM comments WHERE created_at='2026-11-20T13:00:00.000Z' AND updated_at='2026-11-21T13:00:00.000Z'"
        ),
        1
    );
}

#[test]
fn a_genesis_that_cannot_carry_the_source_fails_init_and_leaves_nothing() {
    let env = Env::new();
    let source_dir = tempdir().unwrap();
    let source = source_dir.path().join("tickets.db");
    v5_database(&source);
    // An issue key alias that no project alias derives: the genesis has no operation for it.
    Connection::open(&source)
        .unwrap()
        .execute(
            "INSERT INTO issue_key_aliases(alias,issue_key,created_at) VALUES ('STRAY-9','DEMO-1','2026-11-10T00:00:00.000Z')",
            [],
        )
        .unwrap();
    let output = env.run(&["store", "init", "personal", "--from", &source.display().to_string()]);
    let message = failure(&output);
    assert!(message.contains("STRAY-9"), "{message}");
    assert!(!env.ledger("personal").exists());
    assert!(!env.data().join("stores").exists());
    let stores = fs::read_to_string(env.data().join("stores.toml")).unwrap_or_default();
    assert!(!stores.contains("personal"), "{stores}");
}

/// The origin of rows imported from JIRA travels in the genesis: the ledger, a second machine that
/// builds its database from the log, and `sync rebuild` all keep it.
#[test]
fn imported_origins_survive_init_a_second_machine_and_rebuild() {
    let env = Env::new();
    let source_dir = tempdir().unwrap();
    let source = source_dir.path().join("tickets.db");
    v5_database(&source);
    Connection::open(&source)
        .unwrap()
        .execute_batch(
            "UPDATE comments SET source='jira', external_id='10501' WHERE body_md='first';
             UPDATE links SET external_id='20501';
             UPDATE sprints SET external_id='31' WHERE name='Sprint 1';",
        )
        .unwrap();
    let before = sha(&source);
    let report = env.init("personal", Some(&source));
    assert_eq!(report["comparison"]["same"], true, "{report}");
    assert_eq!(sha(&source), before);
    env.assert_verified("personal");

    let origins = |database: &Path| -> Vec<String> {
        let connection = Connection::open(database).unwrap();
        connection
            .prepare(
                "SELECT 'comment '||source||' '||COALESCE(external_id,'-') FROM comments
                 UNION ALL SELECT 'link '||COALESCE(external_id,'-') FROM links
                 UNION ALL SELECT 'sprint '||name||' '||COALESCE(external_id,'-') FROM sprints
                 ORDER BY 1",
            )
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    let expected = vec![
        "comment jira 10501".to_owned(),
        "comment local -".to_owned(),
        "link 20501".to_owned(),
        "sprint Sprint 1 31".to_owned(),
        "sprint Sprint 2 -".to_owned(),
    ];
    assert_eq!(origins(&env.database("personal")), expected);

    // A second machine: the log only.
    let root = env.ledger("personal");
    let clone_parent = tempdir().unwrap();
    let clone = clone_parent.path().join("personal");
    fs::create_dir_all(clone.join("ops")).unwrap();
    fs::copy(root.join("ledger.toml"), clone.join("ledger.toml")).unwrap();
    for dir in replica_dirs(&root) {
        let target = clone.join("ops").join(dir.file_name().unwrap());
        fs::create_dir_all(&target).unwrap();
        for name in file_names(&dir) {
            fs::copy(dir.join(&name), target.join(&name)).unwrap();
        }
    }
    env.register("laptop", &clone);
    env.ok("laptop", &["list", "--jql", "project = DEMO"]);
    assert_eq!(origins(&clone.join("local").join("tickets.db")), expected);
    env.assert_verified("laptop");

    env.ok("personal", &["sync", "rebuild"]);
    assert_eq!(origins(&env.database("personal")), expected);
    env.assert_verified("personal");
}

#[test]
fn another_replicas_log_is_applied_and_its_torn_tail_left_alone() {
    let env = Env::new();
    env.init("personal", None);
    write_some(&env, "personal");
    let root = env.ledger("personal");

    // A second machine: the same ledger directory without local/, registered under another name.
    let clone_parent = tempdir().unwrap();
    let clone = clone_parent.path().join("personal");
    fs::create_dir_all(clone.join("ops")).unwrap();
    fs::copy(root.join("ledger.toml"), clone.join("ledger.toml")).unwrap();
    for dir in replica_dirs(&root) {
        let target = clone.join("ops").join(dir.file_name().unwrap());
        fs::create_dir_all(&target).unwrap();
        for name in file_names(&dir) {
            fs::copy(dir.join(&name), target.join(&name)).unwrap();
        }
    }
    env.register("laptop", &clone);
    env.ok("laptop", &["comment", "DEMO-2", "--body", "from the laptop"]);
    env.ok("laptop", &["edit", "DEMO-2", "--summary", "renamed on the laptop"]);
    env.assert_verified("laptop");
    let own = replica_of(&env.database("personal"));
    let other = replica_of(&clone.join("local").join("tickets.db"));
    assert_ne!(own, other);

    // Its directory is placed in the first ledger by hand (what a git pull will do in P3).
    let other_dir = root.join("ops").join(&other);
    fs::create_dir_all(&other_dir).unwrap();
    for name in file_names(&clone.join("ops").join(&other)) {
        fs::copy(clone.join("ops").join(&other).join(&name), other_dir.join(&name)).unwrap();
    }
    let shown = env.ok("personal", &["show", "DEMO-2"]);
    assert_eq!(shown["summary"], "renamed on the laptop");
    env.assert_verified("personal");

    // A torn tail in the other replica's file is ignored, never truncated or moved.
    let file = other_dir.join("2026-12.jsonl");
    let mut bytes = fs::read(&file).unwrap();
    bytes.extend_from_slice(b"{\"id\":\"01");
    fs::write(&file, &bytes).unwrap();
    env.ok("personal", &["edit", "DEMO-1", "--summary", "after the torn tail"]);
    env.assert_verified("personal");
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(log_names(&other_dir), ["2026-12.jsonl"]);
}

#[test]
fn a_database_of_another_ledger_is_refused() {
    let env = Env::new();
    env.init("personal", None);
    write_some(&env, "personal");
    let file = env.ledger("personal").join("ledger.toml");
    let text = fs::read_to_string(&file).unwrap();
    let id = text.parse::<toml::Table>().unwrap()["ledger_id"].as_str().unwrap().to_owned();
    fs::write(&file, text.replace(&id, "01M9ZZZZZZZZZZZZZZZZZZZZZZ")).unwrap();
    let message = failure(&env.on("personal", &["list", "--jql", "project = DEMO"]));
    assert!(message.contains("ledger"), "{message}");
}

#[test]
fn an_operation_log_of_another_replica_is_refused() {
    let temp = tempdir().unwrap();
    let (db1, log1) = (temp.path().join("one.db"), temp.path().join("one.jsonl"));
    let (db2, log2) = (temp.path().join("two.db"), temp.path().join("two.jsonl"));
    let run = |db: &Path, log: &Path, args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
        command.arg("--db").arg(db).arg("--json").args(args).env("RS_TICKETS_NOW", NOW);
        isolate(&mut command, temp.path());
        command.env("RS_TICKETS_OPLOG", log);
        set_test_time_zone(&mut command);
        command.output().unwrap()
    };
    json(&run(&db1, &log1, &["project", "create", "ONE", "--name", "One"]));
    json(&run(&db2, &log2, &["project", "create", "TWO", "--name", "Two"]));
    let before = super::sync_r2_determinism::dump(&Connection::open(&db2).unwrap());
    let message = failure(&run(&db2, &log1, &["list", "--jql", "project = TWO"]));
    assert!(message.contains("replica"), "{message}");
    let after = super::sync_r2_determinism::dump(&Connection::open(&db2).unwrap());
    assert_eq!(before, after);
    let projects = count(&Connection::open(&db2).unwrap(), "SELECT COUNT(*) FROM projects WHERE key='ONE'");
    assert_eq!(projects, 0);

    // A ledger takes no test log.
    let env = Env::new();
    env.init("personal", None);
    let mut command = env.command(&["--store", "personal", "list"]);
    command.env("RS_TICKETS_OPLOG", temp.path().join("three.jsonl"));
    failure(&command.output().unwrap());
}

#[test]
fn rebuild_keeps_local_data_and_the_replica() {
    let env = Env::new();
    let source_dir = tempdir().unwrap();
    let source = source_dir.path().join("tickets.db");
    v5_database(&source);
    env.init("personal", Some(&source));
    env.ok("personal", &["comment", "DEMO-3", "--body", "after init"]);
    env.ok("personal", &["edit", "DEMO-3", "--summary", "Lone and edited"]);
    let database = env.database("personal");
    let replica = replica_of(&database);
    let (old_events, old_first): (i64, String) = Connection::open(&database)
        .unwrap()
        .query_row(
            "SELECT COUNT(*),(SELECT kind FROM events ORDER BY id LIMIT 1) FROM events WHERE op_id IS NULL",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();

    let old_total = count(&Connection::open(&database).unwrap(), "SELECT COUNT(*) FROM events");
    let report = env.ok("personal", &["sync", "rebuild"]);
    let backup = PathBuf::from(report["backup"].as_str().unwrap());
    assert!(backup.is_file());
    assert!(backup.file_name().unwrap().to_string_lossy().starts_with("pre-rebuild-"));
    assert_eq!(backup.parent().unwrap(), env.ledger("personal").join("local").join("backups"));
    env.assert_verified("personal");

    let connection = Connection::open(&database).unwrap();
    assert_eq!(replica_of(&database), replica);
    assert_eq!(count(&connection, "SELECT COUNT(*) FROM import_raw"), 2);
    assert_eq!(count(&connection, "SELECT COUNT(*) FROM events WHERE op_id IS NULL"), old_events);
    let first: String = connection
        .query_row("SELECT kind FROM events ORDER BY id LIMIT 1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(first, old_first, "the events from before the genesis come first");
    assert_eq!(count(&connection, "SELECT COUNT(*) FROM events"), old_total);
    drop(connection);

    // The rebuilt database keeps working: a new write lands and verifies.
    env.ok("personal", &["edit", "DEMO-1", "--summary", "after rebuild"]);
    env.assert_verified("personal");
    assert_eq!(replica_dirs(&env.ledger("personal")).len(), 1);
}

#[test]
fn a_corrupted_database_fails_verify_and_rebuild_repairs_it() {
    let env = Env::new();
    env.init("personal", None);
    write_some(&env, "personal");
    let database = env.database("personal");
    Connection::open(&database)
        .unwrap()
        .execute_batch("DELETE FROM comments; UPDATE issues SET summary='tampered' WHERE key='DEMO-2';")
        .unwrap();

    let (code, report) = env.verify("personal");
    assert_eq!(code, Some(1), "{report}");
    assert_eq!(report["same"], false);
    let tables = report["comparison"]["differences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|difference| difference["table"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert!(tables.contains(&"comments".to_owned()), "{report}");
    assert!(tables.contains(&"issues".to_owned()), "{report}");
    let human = env.run(&["--store", "personal", "--lang", "en", "sync", "verify"]);
    assert_eq!(human.status.code(), Some(1));

    env.ok("personal", &["sync", "rebuild"]);
    env.assert_verified("personal");
    let issue = env.ok("personal", &["show", "DEMO-2"]);
    assert_eq!(issue["summary"], "two");
}

#[test]
fn genesis_commands_are_listed_and_the_ledger_verifies() {
    let env = Env::new();
    let source_dir = tempdir().unwrap();
    let source = source_dir.path().join("tickets.db");
    v5_database(&source);
    env.init("personal", Some(&source));
    // Genesis records repeat the operations they copy, so `log` shows them only when asked.
    let plain = env.ok("personal", &["log", "--limit", "50"]);
    assert!(
        plain["operations"]
            .as_array()
            .unwrap()
            .iter()
            .all(|operation| operation["kind"] != "genesis"),
        "{plain}"
    );
    let list = env.ok("personal", &["log", "--limit", "50", "--include-genesis"]);
    let genesis = list["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|operation| operation["kind"] == "genesis")
        .cloned()
        .collect::<Vec<_>>();
    assert!(!genesis.is_empty(), "{list}");
    env.assert_verified("personal");
}

#[test]
fn db_and_store_cannot_be_combined_and_sync_needs_a_ledger() {
    let env = Env::new();
    env.init("personal", None);
    let single = env.home.path().join("single.db");
    let message = failure(&env.run(&["--db", &single.display().to_string(), "--store", "personal", "list"]));
    assert!(message.contains("--store"), "{message}");
    let message = failure(&env.run(&["--db", &single.display().to_string(), "sync", "verify"]));
    assert!(message.contains("ledger"), "{message}");
    failure(&env.run(&["--store", "missing", "list"]));
    // Without --store nothing changes: the single file in the data directory.
    json(&env.run(&["project", "create", "SOLO", "--name", "Solo"]));
    assert!(env.data().join("tickets.db").is_file());
    assert!(!env.data().join("stores").join("personal").join("ops").join("x").exists());
}

/// The date set by `transition.set_start_date` is in the log; applying the log does not consult the
/// setting or the clock.
#[test]
fn a_start_date_set_by_a_transition_survives_a_rebuild_with_the_setting_off() {
    let env = Env::new();
    env.ok("personal", &["store", "init", "personal"]);
    env.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);
    for _ in 0..2 {
        env.ok("personal", &["create", "--project", "DEMO", "--type", "Task", "--summary", "One"]);
    }
    let key = "transition.set_start_date";
    env.ok("personal", &["config", "set", "--ledger", key, "true"]);
    env.ok("personal", &["transition", "DEMO-1", "In Progress"]);
    env.ok("personal", &["config", "set", "--ledger", key, "false"]);
    env.ok("personal", &["transition", "DEMO-2", "In Progress"]);
    env.ok("personal", &["config", "set", "--ledger", key, "true"]);
    env.assert_verified("personal");
    let rebuilt = env.run_at("2026-12-20T03:00:00Z", &["--store", "personal", "sync", "rebuild"]);
    assert!(rebuilt.status.success(), "{}", String::from_utf8_lossy(&rebuilt.stderr));
    assert_eq!(env.ok("personal", &["show", "DEMO-1"])["start"], "2026-12-02");
    assert_eq!(env.ok("personal", &["show", "DEMO-2"])["start"], Value::Null);
    env.assert_verified("personal");
}
