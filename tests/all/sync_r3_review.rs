//! P1 review, round 3 (07 §4): migration counters, sprint numbers, aliases, and `doctor`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::sync::{CommandHeader, EntityUid, Hlc, Op, OpId, Operation};
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use rusqlite::Connection;
use serde_json::Value;
use tempfile::{TempDir, tempdir};
use term_graphics::graphics::GraphicsPreference;

use super::support::set_test_time_zone;
use super::sync_r2_determinism::{assert_same_dump, dump};

/// A CLI session on a temporary database and operation log; the clock steps one minute per command.
struct Cli {
    temp: TempDir,
    minute: u32,
}

impl Cli {
    fn new() -> Self {
        Self {
            temp: tempdir().unwrap(),
            minute: 0,
        }
    }

    fn db(&self) -> PathBuf {
        self.temp.path().join("tickets.db")
    }

    /// The operation log of the main database. Every other database gets its own log next to it.
    fn oplog(&self) -> PathBuf {
        self.db().with_extension("jsonl")
    }

    fn command(&mut self, db: &Path, args: &[&str], json: bool) -> Output {
        self.minute += 1;
        let now = format!("2026-12-09T{:02}:{:02}:00Z", 1 + self.minute / 60, self.minute % 60);
        let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
        command.arg("--db").arg(db);
        if json {
            command.arg("--json");
        }
        command
            .args(args)
            .env("RS_TICKETS_NOW", now)
            .env("RS_TICKETS_OPLOG", db.with_extension("jsonl"))
            .env("RS_TICKETS_CONFIG", self.temp.path().join("config.toml"))
            .env_remove("RS_TICKETS_DB");
        set_test_time_zone(&mut command);
        command.output().unwrap()
    }

    fn any(&mut self, args: &[&str]) -> Output {
        let db = self.db();
        self.command(&db, args, true)
    }

    fn ok(&mut self, args: &[&str]) -> Value {
        let output = self.any(args);
        assert!(
            output.status.success(),
            "command {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap_or(Value::Null)
    }

    /// Runs a command that must fail with `code`, and returns its error message.
    fn fails(&mut self, args: &[&str], code: i32) -> String {
        let output = self.any(args);
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(code), "command {args:?}: {stderr}");
        stderr
    }

    fn connection(&self) -> Connection {
        Connection::open(self.db()).unwrap()
    }

    fn scalar<T: rusqlite::types::FromSql>(&self, sql: &str) -> T {
        self.connection().query_row(sql, [], |row| row.get(0)).unwrap()
    }
}

const AT: &str = "2026-12-01T00:00:00.000Z";

/// A schema-v5 database (the version before the operation log) with one project and two issues.
fn v5_database(path: &Path) -> Connection {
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
            "INSERT INTO projects(key,name,next_seq,created_at) VALUES ('DEMO','Demo',3,'{AT}');
             INSERT INTO issue_types(project_key,name,hierarchy,position) VALUES ('DEMO','Task',0,0);
             INSERT INTO statuses(project_key,name,category,position) VALUES ('DEMO','Open','new',0),('DEMO','Done','done',1);
             INSERT INTO issues(key,project_key,seq,issue_type,summary,status,created_at,updated_at)
               VALUES ('DEMO-1','DEMO',1,'Task','One','Open','{AT}','{AT}'),
                      ('DEMO-2','DEMO',2,'Task','Two','Open','{AT}','{AT}');"
        ))
        .unwrap();
    connection
}

/// H7: the v6 migration rebuilds `views` and `recur_rules`; their AUTOINCREMENT counters survive,
/// so a view or rule created after the migration never takes the id of one deleted before it.
#[test]
fn sync_r3_h7_migration_keeps_the_autoincrement_counters() {
    let mut cli = Cli::new();
    let connection = v5_database(&cli.db());
    connection
        .execute_batch(&format!(
            "INSERT INTO views(project_key,name,definition,created_at,updated_at)
               VALUES ('DEMO','a','{{}}','{AT}','{AT}'),('DEMO','b','{{}}','{AT}','{AT}');
             INSERT INTO recur_rules(project_key,name,summary_template,issue_type,labels,frequency,duration_days,first_date,created_at,updated_at)
               VALUES ('DEMO','r1','R1','Task','[]','daily',1,'2026-12-01','{AT}','{AT}'),
                      ('DEMO','r2','R2','Task','[]','daily',1,'2026-12-01','{AT}','{AT}');"
        ))
        .unwrap();
    connection.execute("DELETE FROM views WHERE id=2", []).unwrap();
    connection.execute("DELETE FROM recur_rules WHERE id=2", []).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT seq FROM sqlite_sequence WHERE name='views'", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        2
    );
    drop(connection);

    cli.ok(&["view", "save", "--project", "DEMO", "c", "--jql", "status = Done"]);
    cli.ok(&[
        "recur",
        "add",
        "--project",
        "DEMO",
        "r3",
        "--summary",
        "R3 {n}",
        "--type",
        "Task",
        "--every",
        "daily",
        "--from",
        "2026-12-01",
        "--horizon",
        "0",
    ]);
    assert_eq!(
        cli.scalar::<i64>("SELECT id FROM views WHERE name='c'"),
        3,
        "a new view reused a deleted id"
    );
    assert_eq!(
        cli.scalar::<i64>("SELECT id FROM recur_rules WHERE name='r3'"),
        3,
        "a new rule reused a deleted id"
    );
    assert_eq!(cli.scalar::<String>("SELECT name FROM views WHERE id=3"), "c");
    assert_eq!(cli.scalar::<i64>("SELECT COUNT(*) FROM views"), 2);
}

/// M9: export and restore carry the AUTOINCREMENT counters, so the restored database does not
/// hand out a sprint number, a view id or a rule id that the source had already used.
#[test]
fn sync_r3_m9_restore_keeps_the_sequence_counters() {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S1"]);
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S2"]);
    cli.ok(&["sprint", "delete", "2", "--yes"]);
    cli.ok(&["view", "save", "--project", "DEMO", "a", "--jql", "status = Done"]);
    cli.ok(&["view", "save", "--project", "DEMO", "b", "--jql", "status = Done"]);
    cli.ok(&["view", "delete", "--project", "DEMO", "b", "--yes"]);
    let export = cli.temp.path().join("export");
    cli.ok(&["export", "--format", "jsonl", "--out", export.to_str().unwrap()]);
    let restored = cli.temp.path().join("restored.db");
    let output = cli.command(&restored, &["restore", export.to_str().unwrap()], true);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let source_sprint = cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S3"]);
    let output = cli.command(&restored, &["sprint", "create", "--project", "DEMO", "--name", "S3"], true);
    let restored_sprint: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(source_sprint["id"], 3);
    assert_eq!(restored_sprint["id"], 3, "the restored database reused sprint number 2");
    let output = cli.command(&restored, &["view", "save", "--project", "DEMO", "c", "--jql", "status = Done"], true);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let id: i64 = Connection::open(&restored)
        .unwrap()
        .query_row("SELECT id FROM views WHERE name='c'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(id, 3, "the restored database reused view id 2");
}

/// Recreates a deleted sprint number with an ordinary operation, as can happen when replicas
/// concurrently create sprints with the same number.
fn apply_recreated_sprint(path: &Path, seq: u64, name: &str) {
    let mut connection = Connection::open(path).unwrap();
    let (project, issue, replica, last_hlc): (String, String, String, String) = connection
        .query_row(
            "SELECT p.uid,i.uid,(SELECT replica_id FROM local_replica),(SELECT MAX(hlc) FROM applied_ops)
             FROM projects p JOIN issues i ON i.key='DEMO-1' WHERE p.key='DEMO'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    let replica = replica.parse().unwrap();
    let last_hlc = last_hlc.parse::<Hlc>().unwrap();
    let target = EntityUid::from_u128(0xe102);
    let group = OpId::from_u128(0xe103);
    let create = Op {
        id: OpId::from_u128(0xe101),
        hlc: Hlc {
            wall_ms: last_hlc.wall_ms,
            counter: last_hlc.counter + 1,
            replica,
        },
        action: Operation::SprintCreate {
            project,
            seq,
            fields: [("name".to_owned(), serde_json::json!(name))].into(),
            external_id: None,
        },
        target,
        group,
        actor: "replica".to_owned(),
        replica,
        cmd: Some(CommandHeader {
            kind: "sprint_create".to_owned(),
            summary: format!("sprint create {name}"),
            n: 2,
            undoes: None,
        }),
    };
    let add = Op {
        id: OpId::from_u128(0xe104),
        hlc: Hlc {
            wall_ms: last_hlc.wall_ms,
            counter: last_hlc.counter + 2,
            replica,
        },
        action: Operation::SprintMemberAdd {
            issue: issue.parse().unwrap(),
        },
        target,
        group,
        actor: "replica".to_owned(),
        replica,
        cmd: None,
    };
    rs_tickets::store::SqliteApplier::new(&mut connection)
        .apply_group(&[create, add])
        .unwrap();
}

/// Builds S1〜S3, deletes S2, then receives another ordinary create for sprint number 2, so the
/// replacement has id 4 and number 2.
fn recreated_sprint_session() -> Cli {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    cli.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "A"]);
    for name in ["S1", "S2", "S3"] {
        cli.ok(&["sprint", "create", "--project", "DEMO", "--name", name]);
    }
    cli.ok(&["sprint", "add", "2", "DEMO-1"]);
    cli.ok(&["sprint", "delete", "2", "--yes"]);
    apply_recreated_sprint(&cli.db(), 2, "S2 replacement");
    assert_eq!(cli.scalar::<i64>("SELECT id FROM sprints WHERE seq=2"), 4);
    cli
}

/// M3: once a sprint's id and number differ, every user-facing path uses the number.
#[test]
fn sync_r3_m3_sprint_numbers_are_used_everywhere() {
    let mut cli = recreated_sprint_session();
    let snapshot_path = cli.temp.path().join("snapshot.json");
    cli.ok(&["snapshot", "--out", snapshot_path.to_str().unwrap()]);
    let snapshot: Value = serde_json::from_slice(&std::fs::read(&snapshot_path).unwrap()).unwrap();
    let numbers = snapshot["sprints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|sprint| sprint["id"].as_i64().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(numbers, vec![1, 2, 3]);

    let listed = cli.ok(&["list", "--jql", "sprint = 2"]);
    assert_eq!(listed["issues"][0]["key"], "DEMO-1", "{listed}");
    let listed = cli.ok(&["list", "--jql", "sprint in (2)"]);
    assert_eq!(listed["issues"][0]["key"], "DEMO-1", "{listed}");
    assert_eq!(cli.ok(&["list", "--jql", "sprint = 4"])["issues"].as_array().unwrap().len(), 0);

    cli.ok(&["sprint", "start", "2"]);
    let message = cli.fails(&["sprint", "start", "3"], 1);
    assert!(message.contains("active sprint 2"), "{message}");
}

/// M3: the planning screen of the TUI shows the members of a sprint whose id and number differ.
#[test]
fn sync_r3_m3_planning_screen_uses_the_sprint_number() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("DEMO", "Demo", "test").unwrap();
    let issue = store
        .create_issue(
            rs_tickets::store::issues::CreateIssueInput {
                project: "DEMO".into(),
                issue_type: "Task".into(),
                summary: "Member".into(),
                parent: None,
                priority: None,
                start: None,
                due: None,
                points: None,
                labels: vec![],
                description: String::new(),
            },
            "test",
        )
        .unwrap();
    let sprint = store
        .create_sprint(
            rs_tickets::store::sprints::CreateSprintInput {
                project: "DEMO".into(),
                name: Some("S1".into()),
                start: None,
                end: None,
                goal: None,
            },
            "test",
        )
        .unwrap();
    store.add_to_sprint(sprint.sprint.id, std::slice::from_ref(&issue.key), "test").unwrap();
    store.delete_sprint(sprint.sprint.id, "test").unwrap();
    drop(store);
    apply_recreated_sprint(&db, 1, "S1 replacement");
    let id: i64 = Connection::open(&db)
        .unwrap()
        .query_row("SELECT id FROM sprints WHERE seq=1", [], |row| row.get(0))
        .unwrap();
    assert_eq!(id, 2);

    let mut app = App::open_with_editor(&db, None, GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
    app.handle_key(Key::Char('3')).unwrap();
    assert!(app.is_planning());
    assert_eq!(app.planning_sprint_keys(), vec![issue.key.as_str()]);
}

/// M4: the non-unique indexes that replace the removed unique constraints exist, and `doctor`
/// reports duplicates that got in anyway (for example from two replicas).
#[test]
fn sync_r3_m4_doctor_reports_duplicates() {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    let doctor = cli.ok(&["doctor"]);
    assert!(doctor.get("duplicates").is_none(), "{doctor}");
    let connection = cli.connection();
    for index in ["issues_project_seq", "views_project_name", "recur_rules_project_name", "sprints_seq"] {
        let exists: i64 = connection
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1", [index], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(exists, 1, "index {index} is missing");
    }
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S1"]);
    cli.ok(&["sprint", "create", "--project", "DEMO", "--name", "S2"]);
    cli.ok(&["view", "save", "--project", "DEMO", "mine", "--jql", "priority = High"]);
    connection
        .execute_batch(&format!(
            "UPDATE sprints SET state='active';
             INSERT INTO views(project_key,name,definition,created_at,updated_at) VALUES ('DEMO','mine','{{}}','{AT}','{AT}');"
        ))
        .unwrap();
    drop(connection);
    let doctor = cli.ok(&["doctor"]);
    let duplicates = doctor["duplicates"].as_array().unwrap_or_else(|| panic!("{doctor}"));
    let kinds = duplicates.iter().map(|row| row["kind"].as_str().unwrap()).collect::<Vec<_>>();
    assert!(kinds.contains(&"active_sprint"), "{doctor}");
    assert!(kinds.contains(&"view_name"), "{doctor}");
    let human = cli.command(&cli.db(), &["doctor"], false);
    let human = String::from_utf8(human.stdout).unwrap();
    assert!(human.contains("duplicate"), "{human}");
}

/// Low (M12): renaming a project records the alias at the time of the rename, in any delivery
/// order of the log; renaming the type twice gives the same aliases in any order.
#[test]
fn sync_r3_aliases_do_not_depend_on_the_delivery_order() {
    let mut cli = Cli::new();
    cli.ok(&["project", "create", "DEMO", "--name", "Demo"]);
    cli.ok(&["create", "--project", "DEMO", "--type", "Task", "--summary", "A"]);
    cli.ok(&["project", "rename", "DEMO", "WORK", "--name", "Work", "--yes"]);
    cli.ok(&["project", "type", "rename", "WORK", "Task", "Chore"]);
    cli.ok(&["create", "--project", "WORK", "--type", "Chore", "--summary", "B"]);
    cli.ok(&["project", "type", "rename", "WORK", "Chore", "Job"]);
    cli.ok(&["project", "rename", "WORK", "TEAM", "--name", "Team", "--yes"]);
    let created = cli
        .connection()
        .prepare("SELECT alias||' '||created_at FROM project_aliases ORDER BY alias")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(created, vec!["DEMO 2026-12-09T01:03:00.000Z", "WORK 2026-12-09T01:07:00.000Z"]);
    let source = dump(&cli.connection());
    let groups = rs_tickets::sync::read_log(&cli.oplog()).unwrap();
    for order in [vec![6, 5, 4, 3, 2, 1, 0], vec![0, 6, 2, 4, 1, 5, 3], vec![0, 1, 6, 5, 3, 4, 2]] {
        let path = cli.temp.path().join(format!("rebuilt-{order:?}.db"));
        drop(Store::open(&path).unwrap());
        let mut connection = Connection::open(&path).unwrap();
        {
            let mut applier = rs_tickets::store::SqliteApplier::new(&mut connection);
            for index in &order {
                applier.apply_group(&groups[*index]).unwrap();
            }
        }
        let pending: i64 = connection.query_row("SELECT COUNT(*) FROM pending_ops", [], |row| row.get(0)).unwrap();
        assert_eq!(pending, 0);
        assert_same_dump(&source, &dump(&connection), &format!("order {order:?}"));
    }
}
