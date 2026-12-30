//! P6 (05 §7.4, §9.4): the TUI on ledgers — switching ledgers, the view of every ledger
//! (`<ledger>:<key>`), writing from it to the issue's ledger, the local commit and background sync
//! after a TUI write, the periodic background sync, and the sync state in the status line — and
//! the sprint screen while two sprints share a number (05 §6.2).
//!
//! The ledgers are made by the rs-tickets binary with `HOME` in a temporary directory; the TUI runs
//! in this process on their databases, with the background sync replaced by a recorder.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::rc::Rc;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use rusqlite::Connection;
use serde_json::Value;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

use rs_tickets::i18n::Lang;
use rs_tickets::tui::app::{App, EditorEnvironment, Key, LedgerEntry, SyncLauncher, TuiLedgers};
use rs_tickets::tui::{editor::NoopEditor, ui};

use super::sync_p3_git::{Machine, Remote, json, ok};

#[derive(Clone, Debug, Eq, PartialEq)]
struct Launch {
    root: PathBuf,
    selector: Vec<OsString>,
    import_inbox: bool,
}

type Launches = Rc<RefCell<Vec<Launch>>>;

/// Records the background syncs the TUI starts instead of starting them.
struct Recorder {
    launches: Launches,
    starts: bool,
}

impl SyncLauncher for Recorder {
    fn launch(&mut self, root: &Path, selector: &[OsString]) -> bool {
        self.launches.borrow_mut().push(Launch {
            root: root.to_owned(),
            selector: selector.to_owned(),
            import_inbox: false,
        });
        self.starts
    }

    fn launch_importing_inbox(&mut self, root: &Path, selector: &[OsString]) -> bool {
        self.launches.borrow_mut().push(Launch {
            root: root.to_owned(),
            selector: selector.to_owned(),
            import_inbox: true,
        });
        self.starts
    }
}

struct WorkRejectingRecorder(Launches);

impl SyncLauncher for WorkRejectingRecorder {
    fn launch(&mut self, root: &Path, selector: &[OsString]) -> bool {
        self.0.borrow_mut().push(Launch {
            root: root.to_owned(),
            selector: selector.to_owned(),
            import_inbox: false,
        });
        true
    }

    fn launch_importing_inbox(&mut self, root: &Path, selector: &[OsString]) -> bool {
        self.0.borrow_mut().push(Launch {
            root: root.to_owned(),
            selector: selector.to_owned(),
            import_inbox: true,
        });
        selector.last().is_none_or(|value| value != "work")
    }
}

fn ledgers(machine: &Machine, current: &str) -> TuiLedgers {
    TuiLedgers {
        registry_file: None,
        current: Some(current.to_owned()),
        default: Some("personal".to_owned()),
        ledgers: ["personal", "work"]
            .into_iter()
            .filter(|name| machine.ledger(name).exists())
            .map(|name| LedgerEntry {
                name: name.to_owned(),
                database: machine.database(name),
            })
            .collect(),
    }
}

fn open(machine: &Machine, current: &str) -> (App, Launches) {
    open_with_result(machine, current, true)
}

fn open_with_result(machine: &Machine, current: &str, starts: bool) -> (App, Launches) {
    let launches = Launches::default();
    let app = App::open_with_ledgers(
        &machine.database(current),
        None,
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
        EditorEnvironment::new(None, None, None),
        ledgers(machine, current),
        Box::new(Recorder {
            launches: launches.clone(),
            starts,
        }),
    )
    .unwrap();
    (app, launches)
}

/// Ledgers personal (the default) and work, each with project TASK and issue TASK-1.
fn two_ledgers(remote: Option<&Remote>) -> (Remote, Machine) {
    let own = Remote::new();
    let machine = Machine::new(&own);
    machine.init("personal", remote);
    machine.init("work", None);
    json(&machine.run(&["store", "default", "personal"]));
    for (name, summary) in [("personal", "personal one"), ("work", "work one")] {
        machine.ok(name, &["project", "create", "TASK", "--name", "Tasks"]);
        machine.ok(name, &["create", "--project", "TASK", "--type", "Task", "--summary", summary]);
    }
    (own, machine)
}

fn status_of(machine: &Machine, name: &str, key: &str) -> String {
    machine.ok(name, &["show", key])["status"].as_str().unwrap().to_owned()
}

fn screen(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    (0..height)
        .map(|y| {
            let mut line = String::new();
            let mut skip = 0;
            for x in 0..width {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let symbol = buffer[(x, y)].symbol();
                line.push_str(symbol);
                skip = unicode_width::UnicodeWidthStr::width(symbol).saturating_sub(1);
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_ledger_choice_switches_the_ledger_shown() {
    let (_remote, machine) = two_ledgers(None);
    let (mut app, _launches) = open(&machine, "personal");
    assert_eq!(app.current_store(), Some("personal"));
    assert_eq!(app.visible_keys(), ["TASK-1"]);
    assert_eq!(app.selected_summary(), Some("personal one"));

    super::support::tui_command(&mut app, "store");
    let choice = screen(&app, 100, 30);
    assert!(choice.contains("personal (default) *"), "{choice}");
    assert!(choice.contains("All ledgers"), "{choice}");
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.current_store(), Some("work"));
    assert!(!app.is_all_stores());
    assert_eq!(app.visible_keys(), ["TASK-1"]);
    assert_eq!(app.selected_summary(), Some("work one"));

    super::support::tui_command(&mut app, "store");
    app.handle_key(Key::Up).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(app.current_store(), Some("personal"));
    assert_eq!(app.selected_summary(), Some("personal one"));
}

#[test]
fn the_view_of_every_ledger_names_keys_with_their_ledger_and_is_left_again() {
    let (_remote, machine) = two_ledgers(None);
    let (mut app, _launches) = open(&machine, "personal");
    super::support::tui_command(&mut app, "store all");
    assert!(app.is_all_stores());
    assert_eq!(app.visible_keys(), ["personal:TASK-1", "work:TASK-1"]);
    let shown = screen(&app, 110, 30);
    assert!(shown.contains("work:TASK-1"), "{shown}");
    assert!(shown.contains("All ledgers: personal, work"), "{shown}");

    for screen in ['3', '2', '1'] {
        app.handle_key(Key::Char(screen)).unwrap();
        assert!(app.is_all_stores());
    }

    // The choice offers the view of every ledger too.
    super::support::tui_command(&mut app, "store all");
    assert!(!app.is_all_stores());
    assert_eq!(app.visible_keys(), ["TASK-1"]);
    super::support::tui_command(&mut app, "store");
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Down).unwrap();
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_all_stores());
    assert_eq!(app.visible_keys(), ["personal:TASK-1", "work:TASK-1"]);

    // Create targets the ledger of the selected row even while every ledger is shown.
    super::support::tui_command(&mut app, "create");
    assert_eq!(app.active_store(), Some("personal"));
    assert!(screen(&app, 110, 30).contains("Create issue"));
}

#[test]
fn an_edit_in_the_view_of_every_ledger_writes_to_the_ledger_of_the_issue_commits_and_starts_its_sync() {
    let (_remote, machine) = two_ledgers(None);
    let (mut app, launches) = open(&machine, "personal");
    let work_commits = machine.commits("work");
    let personal_commits = machine.commits("personal");
    launches.borrow_mut().clear();

    super::support::tui_command(&mut app, "store all");
    app.handle_key(Key::Down).unwrap();
    assert_eq!(app.selected_key(), Some("work:TASK-1"));
    // Its details are work's issue.
    app.handle_key(Key::Enter).unwrap();
    assert!(app.is_detail());
    assert!(screen(&app, 110, 30).contains("work one"));
    app.handle_key(Key::Esc).unwrap();

    super::support::tui_command(&mut app, "transition");
    app.handle_key(Key::Enter).unwrap();
    assert_ne!(status_of(&machine, "work", "TASK-1"), "To Do");
    assert_eq!(status_of(&machine, "personal", "TASK-1"), "To Do");
    assert_eq!(app.visible_keys(), ["personal:TASK-1", "work:TASK-1"], "the view stays on every ledger");

    // The write was committed in work, and work's background sync was started (05 §3.2).
    assert_eq!(machine.commits("work"), work_commits + 1);
    assert_eq!(machine.commits("personal"), personal_commits);
    let started = launches.borrow().clone();
    assert!(
        started
            .iter()
            .any(|launch| launch.root == machine.ledger("work") && launch.selector == ["--store", "work"]),
        "{started:?}"
    );
}

#[test]
fn a_write_in_the_tui_commits_like_the_command_line() {
    let (_remote, machine) = two_ledgers(None);
    let (mut app, launches) = open(&machine, "work");
    let before = machine.commits("work");
    super::support::tui_command(&mut app, "transition");
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(machine.commits("work"), before + 1, "the TUI's write was not committed");
    assert!(machine.git_text("work", &["status", "--porcelain"]).is_empty());
    assert!(launches.borrow().iter().any(|launch| launch.selector == ["--store", "work"]));
}

#[test]
fn the_status_line_shows_unpushed_commits_and_a_failing_sync() {
    let remote = Remote::new();
    let (_own, machine) = two_ledgers(Some(&remote));
    // The project and the issue were committed but not pushed: no background sync in the tests.
    let (mut app, _launches) = open(&machine, "personal");
    let line = app.sync_status_line().expect("a ledger has a sync state");
    assert!(line.starts_with("[personal]"), "{line}");
    assert!(line.contains("unpushed 2"), "{line}");
    assert!(!line.contains("failing"), "{line}");
    assert!(screen(&app, 110, 30).contains("[personal] · unpushed 2"));

    super::support::tui_command(&mut app, "transition");
    app.handle_key(Key::Enter).unwrap();
    assert!(app.sync_status_line().unwrap().contains("unpushed 3"), "{:?}", app.sync_status_line());

    fs::write(
        machine.ledger("personal").join("local").join("sync-state.json"),
        r#"{"last_success":null,"last_failure":{"at":"2026-12-02T03:04:05.678Z","message":"unreachable"},"failing":true}"#,
    )
    .unwrap();
    // The state is read again at most every 30 seconds.
    app.refresh_if_due(Instant::now() + Duration::from_secs(31)).unwrap();
    let line = app.sync_status_line().unwrap();
    assert!(line.contains("sync failing"), "{line}");

    // work has no remote: no unpushed count, only the ledger.
    app.switch_ledger("work").unwrap();
    assert_eq!(app.sync_status_line().as_deref(), Some("[work]"));
}

#[test]
fn the_tui_starts_a_sync_at_start_up_and_again_each_interval() {
    let (_remote, machine) = two_ledgers(None);
    let started = Instant::now();
    let (mut app, launches) = open(&machine, "personal");
    let count = || launches.borrow().len();
    assert_eq!(count(), 1, "a sync at start-up");
    assert_eq!(launches.borrow()[0].selector, ["--store", "personal"]);
    assert!(!launches.borrow()[0].import_inbox);

    app.refresh_if_due(started + Duration::from_secs(4 * 60)).unwrap();
    assert_eq!(count(), 1);
    app.refresh_if_due(started + Duration::from_secs(5 * 60 + 1)).unwrap();
    assert_eq!(count(), 2, "five minutes by default");
    app.refresh_if_due(started + Duration::from_secs(5 * 60 + 30)).unwrap();
    assert_eq!(count(), 2);

    // [sync] tui_fetch_minutes changes the interval.
    machine.ok("personal", &["config", "set", "sync.tui_fetch_minutes", "1"]);
    app.refresh_if_due(started + Duration::from_secs(6 * 60 + 2)).unwrap();
    assert_eq!(count(), 3);
    // 0 turns the periodic sync off.
    machine.ok("personal", &["config", "set", "sync.tui_fetch_minutes", "0"]);
    app.refresh_if_due(started + Duration::from_secs(60 * 60)).unwrap();
    assert_eq!(count(), 3);
}

#[test]
fn tui_import_inbox_is_only_used_for_forced_launches_when_enabled() {
    let (_remote, machine) = two_ledgers(None);
    for store in ["personal", "work"] {
        machine.ok(store, &["config", "set", "sync.tui_import_inbox", "true"]);
    }

    let started = Instant::now();
    let (mut app, launches) = open(&machine, "personal");
    assert_eq!(launches.borrow().len(), 1);
    assert!(launches.borrow()[0].import_inbox, "start-up must import the inbox");

    launches.borrow_mut().clear();
    app.switch_ledger("work").unwrap();
    assert_eq!(launches.borrow().len(), 1);
    assert!(launches.borrow()[0].import_inbox, "switching ledgers must import the inbox");

    launches.borrow_mut().clear();
    app.refresh_if_due(started + Duration::from_secs(6 * 60)).unwrap();
    assert_eq!(launches.borrow().len(), 1);
    assert!(!launches.borrow()[0].import_inbox, "periodic syncs must not import the inbox");
}

#[test]
fn tui_import_inbox_disabled_keeps_start_up_and_switch_launches_unchanged() {
    let (_remote, machine) = two_ledgers(None);
    let (mut app, launches) = open(&machine, "personal");
    assert_eq!(launches.borrow().len(), 1);
    assert!(!launches.borrow()[0].import_inbox);

    launches.borrow_mut().clear();
    app.switch_ledger("work").unwrap();
    assert_eq!(launches.borrow().len(), 1);
    assert!(!launches.borrow()[0].import_inbox);
}

#[test]
fn inbox_command_ignores_the_auto_import_setting_and_delays_the_next_periodic_sync() {
    let (_remote, machine) = two_ledgers(None);
    let started = Instant::now();
    let (mut app, launches) = open(&machine, "personal");
    launches.borrow_mut().clear();

    super::support::tui_command(&mut app, "inbox");

    assert_eq!(
        launches.borrow().as_slice(),
        [Launch {
            root: machine.ledger("personal"),
            selector: vec!["--store".into(), "personal".into()],
            import_inbox: true,
        }]
    );
    assert_eq!(app.status_message(), Some("Importing the inbox of personal"));

    app.refresh_if_due(started + Duration::from_secs(4 * 60 + 59)).unwrap();
    assert_eq!(launches.borrow().len(), 1, "the explicit import updates last_sync_launch");
}

#[test]
fn inbox_command_imports_every_ledger_in_the_every_ledger_view() {
    let (_remote, machine) = two_ledgers(None);
    let (mut app, launches) = open(&machine, "personal");
    super::support::tui_command(&mut app, "store all");
    launches.borrow_mut().clear();

    super::support::tui_command(&mut app, "inbox");

    let started = launches.borrow().clone();
    assert_eq!(started.len(), 2, "{started:?}");
    assert!(started.iter().all(|launch| launch.import_inbox), "{started:?}");
    assert_eq!(started[0].selector, ["--store", "personal"]);
    assert_eq!(started[1].selector, ["--store", "work"]);
    assert_eq!(app.status_message(), Some("Importing the inbox of personal, work"));
}

#[test]
fn inbox_command_reports_when_the_launcher_cannot_start() {
    let (_remote, machine) = two_ledgers(None);
    let (mut app, launches) = open_with_result(&machine, "personal", false);
    launches.borrow_mut().clear();

    super::support::tui_command(&mut app, "inbox");

    assert_eq!(launches.borrow().len(), 1);
    assert!(launches.borrow()[0].import_inbox);
    assert_eq!(
        app.status_message(),
        Some("Could not start the inbox import of personal (sync is off or there is no remote)")
    );
}

#[test]
fn inbox_command_reports_started_and_failed_ledgers_together() {
    let (_remote, machine) = two_ledgers(None);
    let launches = Launches::default();
    let mut app = App::open_with_ledgers(
        &machine.database("personal"),
        None,
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
        EditorEnvironment::new(None, None, None),
        ledgers(&machine, "personal"),
        Box::new(WorkRejectingRecorder(launches.clone())),
    )
    .unwrap();
    super::support::tui_command(&mut app, "store all");
    launches.borrow_mut().clear();

    super::support::tui_command(&mut app, "inbox");

    assert_eq!(launches.borrow().len(), 2);
    assert_eq!(
        app.status_message(),
        Some("Importing the inbox of personal; could not start the inbox import of work (sync is off or there is no remote)")
    );
}

#[test]
fn what_a_sync_imports_is_shown_through_the_revision_check() {
    let (_remote, machine) = two_ledgers(None);
    let (mut app, _launches) = open(&machine, "personal");
    // Another process (here the command line) writes to the ledger.
    machine.ok(
        "personal",
        &["create", "--project", "TASK", "--type", "Task", "--summary", "from elsewhere"],
    );
    assert!(app.refresh_if_due(Instant::now() + Duration::from_secs(3)).unwrap());
    assert!(app.visible_keys().contains(&"TASK-2"), "{:?}", app.visible_keys());
}

#[test]
fn ledger_keys_do_nothing_but_say_so_for_a_single_file() {
    let directory = TempDir::new().unwrap();
    let db = directory.path().join("tickets.db");
    let mut store = rs_tickets::store::Store::open(&db).unwrap();
    store.create_project("TASK", "Tasks", "test").unwrap();
    drop(store);
    let launches = Launches::default();
    let mut app = App::open_with_ledgers(
        &db,
        None,
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
        EditorEnvironment::new(None, None, None),
        TuiLedgers::default(),
        Box::new(Recorder {
            launches: launches.clone(),
            starts: true,
        }),
    )
    .unwrap();
    assert_eq!(app.current_store(), None);
    assert_eq!(app.sync_status_line(), None);
    for command in ["store", "store all"] {
        super::support::tui_command(&mut app, command);
        assert!(!app.is_all_stores());
        assert!(app.status_message().unwrap().contains("single file"), "{:?}", app.status_message());
    }
    super::support::tui_command(&mut app, "inbox");
    assert!(launches.borrow().is_empty());
    assert_eq!(app.status_message(), Some("inbox import needs a ledger"));

    super::support::tui_command(&mut app, "inbox foo");
    assert!(launches.borrow().is_empty());
    assert_eq!(app.status_message(), Some("invalid input: this command does not take arguments"));

    super::support::tui_command(&mut app, "help");
    let _ = screen(&app, 110, 32);
    app.handle_key(Key::Char('G')).unwrap();
    let help = screen(&app, 110, 32);
    assert!(help.contains(":store <name>") && help.contains(":store all"), "{help}");
}

/// A single file where two future sprints share number 1: `keeper` claimed it first, `loser`
/// holds DEMO-1 (as in `sync_p4_rekey`).
fn shared_sprint_number_database(dir: &Path) -> PathBuf {
    use rs_tickets::sync::{CommandHeader, EntityUid, Hlc, Op, OpId, Operation, ReplicaId};
    let db = dir.join("tickets.db");
    for args in [
        &["project", "create", "DEMO", "--name", "Demo"][..],
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "one"][..],
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "two"][..],
    ] {
        ok(&in_database(&db, args));
    }
    let mut connection = Connection::open(&db).unwrap();
    let project: String = connection
        .query_row("SELECT uid FROM projects WHERE key='DEMO'", [], |row| row.get(0))
        .unwrap();
    let issue: String = connection
        .query_row("SELECT uid FROM issues WHERE key='DEMO-1'", [], |row| row.get(0))
        .unwrap();
    let sprint = |n: u128| EntityUid::from_u128(0xB000 + n);
    let mut id = 0x7000_u128;
    let mut op = |wall: u64, replica: u128, target: EntityUid, action: Operation| {
        id += 1;
        Op {
            id: OpId::from_u128(id),
            hlc: Hlc {
                wall_ms: 1_764_000_000_000 + wall,
                counter: 0,
                replica: ReplicaId::from_u128(replica),
            },
            action,
            target,
            group: OpId::from_u128(id + 0x1000),
            actor: "test".to_owned(),
            replica: ReplicaId::from_u128(replica),
            cmd: Some(CommandHeader {
                kind: "test".to_owned(),
                summary: "test".to_owned(),
                n: 1,
                undoes: None,
            }),
        }
    };
    let create = |name: &str| Operation::SprintCreate {
        project: project.clone(),
        seq: 1,
        fields: BTreeMap::from([
            ("name".to_owned(), Value::from(name)),
            ("state".to_owned(), Value::from("future")),
            ("start_date".to_owned(), Value::Null),
            ("end_date".to_owned(), Value::Null),
            ("goal".to_owned(), Value::from("")),
            ("completed_at".to_owned(), Value::Null),
        ]),
        external_id: None,
    };
    let operations = [
        op(1, 1, sprint(2), create("keeper")),
        op(2, 2, sprint(1), create("loser")),
        op(
            3,
            2,
            sprint(1),
            Operation::SprintMemberAdd {
                issue: issue.parse().unwrap(),
            },
        ),
    ];
    let mut applier = rs_tickets::store::SqliteApplier::new(&mut connection);
    for operation in &operations {
        applier.apply_group(std::slice::from_ref(operation)).unwrap();
    }
    db
}

fn in_database(db: &Path, args: &[&str]) -> Output {
    let home = db.parent().unwrap().join("home");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command
        .arg("--json")
        .arg("--db")
        .arg(db)
        .args(["--lang", "en"])
        .args(args)
        .env("RS_TICKETS_NOW", super::support::NOW);
    super::sync_test_env::isolate(&mut command, &home);
    command.output().unwrap()
}

#[test]
fn the_sprint_screen_opens_the_sprint_chosen_while_two_share_a_number() {
    let directory = TempDir::new().unwrap();
    let db = shared_sprint_number_database(directory.path());
    let mut app = App::open_with_editor(
        &db,
        Some("project = DEMO".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    app.handle_key(Key::Char('2')).unwrap();
    let mut seen = BTreeMap::new();
    for _ in 0..2 {
        let shown = screen(&app, 110, 30);
        let header = shown
            .lines()
            .find(|line| line.contains("keeper") || line.contains("loser"))
            .unwrap_or_default()
            .to_owned();
        let name = if header.contains("loser") { "loser" } else { "keeper" };
        seen.insert(name, (header, shown.contains("DEMO-1")));
        app.handle_key(Key::Char(']')).unwrap();
    }
    let (loser_header, loser_shows_member) = seen.get("loser").cloned().unwrap_or_else(|| panic!("the loser never opened: {seen:?}"));
    assert!(loser_shows_member, "the loser's issue DEMO-1 is not listed: {seen:?}");
    assert!(loser_header.contains("(1~"), "no provisional number: {loser_header}");
    let (_, keeper_shows_member) = seen["keeper"].clone();
    assert!(!keeper_shows_member, "{seen:?}");

    // The issue's own reference to its sprint carries the provisional number too.
    let shown = json(&in_database(&db, &["show", "DEMO-1"]));
    assert!(
        shown["sprint"]["provisional_id"].as_str().is_some_and(|id| id.starts_with("1~")),
        "{shown}"
    );
    app.handle_key(Key::Char('1')).unwrap();
    app.handle_key(Key::Enter).unwrap();
    let detail = screen(&app, 110, 30);
    assert!(detail.contains("loser (1~"), "{detail}");
}

/// Ledgers personal (project TASK) and work (project WORK), each with one issue.
fn ledgers_with_different_projects() -> (Remote, Machine) {
    let own = Remote::new();
    let machine = Machine::new(&own);
    machine.init("personal", None);
    machine.init("work", None);
    json(&machine.run(&["store", "default", "personal"]));
    for (name, project) in [("personal", "TASK"), ("work", "WORK")] {
        machine.ok(name, &["project", "create", project, "--name", "Tasks"]);
        machine.ok(name, &["create", "--project", project, "--type", "Task", "--summary", "one"]);
    }
    (own, machine)
}

#[test]
fn switching_to_a_ledger_without_the_current_project_works_on_every_screen() {
    let (_remote, machine) = ledgers_with_different_projects();
    for start in ['1', '2', '3', '4', '5', '6'] {
        let (mut app, _launches) = open(&machine, "personal");
        app.handle_key(Key::Char(start)).unwrap();
        app.switch_ledger("work").unwrap_or_else(|error| panic!("screen {start}: {error}"));
        assert_eq!(app.current_store(), Some("work"));
        app.switch_ledger("personal")
            .unwrap_or_else(|error| panic!("screen {start} back: {error}"));
    }
}
