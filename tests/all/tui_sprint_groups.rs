use std::path::{Path, PathBuf};
use std::process::Command;

use ratatui::{Terminal, backend::TestBackend};
use rs_tickets::i18n::Lang;
use rs_tickets::store::{Store, ledger, sprints::CreateSprintInput};
use rs_tickets::tui::{
    app::{App, EditorEnvironment, Key, SyncLauncher, TuiLedgers},
    editor::NoopEditor,
    ui,
};
use tempfile::{TempDir, tempdir};
use term_graphics::graphics::GraphicsPreference;

use super::support::{json, tui_command};

struct NoSync;

impl SyncLauncher for NoSync {
    fn launch(&mut self, _: &Path, _: &[std::ffi::OsString]) -> bool {
        false
    }
}

struct Fixture(TempDir);

impl Fixture {
    fn new() -> Self {
        Self::with_registration_order([("alpha", "TASK"), ("beta", "WORK")])
    }

    fn with_registration_order(ledgers: [(&str, &str); 2]) -> Self {
        let fixture = Self(tempdir().unwrap());
        for (name, project) in ledgers {
            fixture.run(&["store", "init", name]);
            fixture.run(&["--store", name, "project", "create", project, "--name", project]);
            fixture.run(&[
                "--store",
                name,
                "create",
                "--project",
                project,
                "--type",
                "Task",
                "--summary",
                "Example issue",
            ]);
        }
        fixture
    }

    fn data(&self) -> PathBuf {
        super::sync_test_env::data_dir(self.0.path())
    }

    fn run(&self, args: &[&str]) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
        command.current_dir(self.0.path()).args(["--json", "--lang", "en"]).args(args);
        super::sync_test_env::isolate(&mut command, self.0.path());
        json(&command.output().unwrap());
    }

    fn database(&self, name: &str) -> PathBuf {
        ledger::database_of(&self.data().join("stores").join(name))
    }

    fn app(&self, lang: Lang) -> App {
        let registry = ledger::Registry {
            file: self.data().join("stores.toml"),
            default: Some("alpha".into()),
            stores: ["alpha", "beta"]
                .map(|name| ledger::RegisteredStore {
                    name: name.into(),
                    path: self.data().join("stores").join(name),
                })
                .into(),
        };
        App::open_with_ledgers(
            &self.database("alpha"),
            None,
            GraphicsPreference::Off,
            lang,
            Box::new(NoopEditor),
            EditorEnvironment::new(None, None, None),
            TuiLedgers::from_registry("alpha", &registry),
            Box::new(NoSync),
        )
        .unwrap()
    }

    fn sprint(&self, name: &str, project: &str, title: &str) -> (i64, i64) {
        let mut store = Store::open(&self.database(name)).unwrap();
        let view = store
            .create_sprint(
                CreateSprintInput {
                    project: project.into(),
                    name: Some(title.into()),
                    start: None,
                    end: None,
                    goal: None,
                },
                "test",
            )
            .unwrap();
        (view.sprint.id, view.sprint.row)
    }
}

fn press(app: &mut App, keys: impl IntoIterator<Item = Key>) {
    for key in keys {
        app.handle_key(key).unwrap();
    }
}

fn render(app: &App, width: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, 32)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    (0..32)
        .map(|y| {
            let mut line = String::new();
            let mut x = 0;
            while x < width {
                let symbol = terminal.backend().buffer()[(x, y)].symbol();
                line.push_str(symbol);
                x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn planning_and_sprint_preserve_all_ledgers_and_distinguish_equal_rows() {
    let fixture = Fixture::new();
    let alpha = fixture.sprint("alpha", "TASK", "Alpha sprint");
    assert_eq!(alpha, fixture.sprint("beta", "WORK", "Beta sprint"));
    for (name, key) in [("alpha", "TASK-1"), ("beta", "WORK-1")] {
        Store::open(&fixture.database(name))
            .unwrap()
            .add_to_sprint(alpha.0, &[key.into()], "test")
            .unwrap();
    }
    let mut app = fixture.app(Lang::En);
    tui_command(&mut app, "store all");
    press(&mut app, [Key::Char('3')]);
    assert!(app.is_all_stores());
    assert_eq!(app.planning_sprint_keys(), ["alpha:TASK-1"]);
    press(&mut app, [Key::Char(']')]);
    assert_eq!(app.planning_sprint_keys(), ["beta:WORK-1"]);
    press(&mut app, [Key::Char('2')]);
    assert!(app.is_all_stores());
    assert!(render(&app, 80).contains("beta:WORK-1"));
    press(&mut app, [Key::Char('4')]);
    assert!(!app.is_all_stores());
    assert!(!fixture.data().join("sprint-groups.toml").exists());
    assert!(!fixture.data().join("sprint-groups.lock").exists());
}

#[test]
fn planning_search_matches_exact_ledger_names() {
    let fixture = Fixture::new();
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('3'), Key::Char('A'), Key::Char('/')]);
    press(&mut app, "store:BeTa type:task".chars().map(Key::Char));
    press(&mut app, [Key::Enter]);
    assert_eq!(app.planning_backlog_keys(), ["beta:WORK-1"]);
    for filter in ["store:bet", "store:beta type:epic", "store:alpha store:beta"] {
        press(&mut app, [Key::Esc, Key::Char('/')]);
        press(&mut app, filter.chars().map(Key::Char));
        press(&mut app, [Key::Enter]);
        assert!(app.planning_backlog_keys().is_empty(), "{filter}");
    }
    press(&mut app, [Key::Esc, Key::Char('A'), Key::Char('/')]);
    press(&mut app, "store:ALPHA".chars().map(Key::Char));
    press(&mut app, [Key::Enter]);
    assert_eq!(app.planning_backlog_keys(), ["TASK-1"]);
}

#[test]
fn corrupt_group_file_keeps_each_sprint_visible_in_both_languages() {
    let fixture = Fixture::new();
    fixture.sprint("alpha", "TASK", "Alpha sprint");
    fixture.sprint("beta", "WORK", "Beta sprint");
    let file = fixture.data().join("sprint-groups.toml");
    std::fs::write(&file, "not valid TOML[").unwrap();
    for lang in [Lang::En, Lang::Ja] {
        let mut app = fixture.app(lang);
        press(&mut app, [Key::Char('3'), Key::Char('A')]);
        assert!(app.status_message().is_some_and(|status| status.contains("sprint-groups.toml")));
        for width in [80, 120] {
            assert!(render(&app, width).contains("alpha:Alpha sprint"));
        }
        press(&mut app, [Key::Char(']')]);
        assert!(render(&app, 80).contains("beta:Beta sprint"));
    }
    assert_eq!(std::fs::read_to_string(file).unwrap(), "not valid TOML[");
}

fn selected_backlog(app: &mut App, key: &str) {
    press(app, [Key::Char('/')]);
    press(app, key.chars().map(Key::Char));
    press(app, [Key::Enter, Key::Char('g')]);
    if app.planning_selected_key().is_none() {
        press(app, [Key::Down]);
    }
    assert_eq!(app.planning_selected_key(), Some(key));
}

#[test]
fn marked_moves_batch_each_ledger_and_keep_marks_for_failed_ledgers() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Shared");
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('3'), Key::Char('A')]);
    selected_backlog(&mut app, "alpha:TASK-1");
    press(&mut app, [Key::Char(' ')]);
    press(&mut app, [Key::Esc]);
    selected_backlog(&mut app, "beta:WORK-1");
    press(&mut app, [Key::Char(' '), Key::Esc, Key::Char('m')]);
    assert_eq!(app.planning_sprint_keys(), ["alpha:TASK-1"]);
    let status = app.status_message().unwrap();
    assert!(
        status.contains("Moved 1") && status.contains("beta") && status.contains(":sprint link"),
        "{status}"
    );
    assert!(
        Store::open(&fixture.database("beta"))
            .unwrap()
            .issue("WORK-1", false, false)
            .unwrap()
            .sprint
            .is_none()
    );

    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    press(&mut app, [Key::Char('r')]);
    let connection = rusqlite::Connection::open(fixture.database("beta")).unwrap();
    connection
        .execute_batch("CREATE TRIGGER block_sprint_insert BEFORE INSERT ON sprint_issues BEGIN SELECT RAISE(ABORT,'blocked'); END;")
        .unwrap();
    press(&mut app, [Key::Char('m')]);
    assert!(app.status_message().unwrap().contains("blocked"));
    connection.execute_batch("DROP TRIGGER block_sprint_insert").unwrap();
    press(&mut app, [Key::Char('m')]);
    assert_eq!(app.planning_sprint_keys(), ["alpha:TASK-1", "beta:WORK-1"]);
}

#[test]
fn linked_card_shows_ledger_status_and_withholds_load_without_all_velocities() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Different");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    for (lang, no_velocity) in [(Lang::En, "No velocity"), (Lang::Ja, "velocity 未計測")] {
        let mut app = fixture.app(lang);
        press(&mut app, [Key::Char('3'), Key::Char('A')]);
        for columns in [80, 120] {
            let card = render(&app, columns);
            assert!(card.contains("alpha") && card.contains("beta") && card.contains("Different"), "{card}");
            assert!(card.contains(no_velocity) && !card.contains('%'), "{card}");
        }
    }
}

#[test]
fn creation_dialog_retries_with_local_goals_and_no_duplicate_sprints() {
    let fixture = Fixture::new();
    let connection = rusqlite::Connection::open(fixture.database("beta")).unwrap();
    connection
        .execute_batch("CREATE TRIGGER block_create BEFORE INSERT ON sprints BEGIN SELECT RAISE(ABORT,'blocked'); END;")
        .unwrap();
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('3'), Key::Char('A')]);
    tui_command(&mut app, "sprint new");
    assert!(render(&app, 120).contains("all selected ledgers"));
    press(&mut app, [Key::Tab, Key::Tab, Key::Tab]);
    press(&mut app, "alpha goal example".chars().map(Key::Char));
    press(&mut app, [Key::Tab]);
    press(&mut app, "beta goal example".chars().map(Key::Char));
    press(&mut app, [Key::Enter]);
    assert!(app.status_message().unwrap().contains("blocked"));
    connection.execute_batch("DROP TRIGGER block_create").unwrap();
    press(&mut app, [Key::Enter]);
    let mut expected_name = None;
    for (name, project, goal, other_name, other_goal, other_key) in [
        ("alpha", "TASK", "alpha goal example", "beta", "beta goal example", "WORK-1"),
        ("beta", "WORK", "beta goal example", "alpha", "alpha goal example", "TASK-1"),
    ] {
        let store = Store::open(&fixture.database(name)).unwrap();
        let sprints = store.sprints(project, &[]).unwrap().sprints;
        assert_eq!(sprints.len(), 1);
        assert_eq!(sprints[0].goal, goal);
        if let Some(expected_name) = &expected_name {
            assert_eq!(&sprints[0].name, expected_name);
        }
        expected_name = Some(sprints[0].name.clone());
        let ops = fixture.data().join("stores").join(name).join("ops");
        let text = std::fs::read_dir(ops)
            .unwrap()
            .flat_map(|dir| rs_tickets::sync::log_files(&dir.unwrap().path()).unwrap())
            .map(|path| std::fs::read_to_string(path).unwrap())
            .collect::<String>();
        assert!(text.contains(goal), "{text}");
        for foreign in [other_name, other_goal, other_key] {
            assert!(!text.contains(foreign), "{text}");
        }
    }
}

#[test]
fn deletion_requires_selecting_a_ledger_then_confirming() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Shared");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2'), Key::Char('A')]);
    tui_command(&mut app, "sprint delete");
    press(&mut app, [Key::Enter]);
    assert!(app.status_message().unwrap().contains("Select at least one"));
    assert!(Store::open(&fixture.database("alpha")).unwrap().sprint(id, false).is_ok());
    press(&mut app, [Key::Char(' '), Key::Enter]);
    assert!(Store::open(&fixture.database("alpha")).unwrap().sprint(id, false).is_ok());
    press(&mut app, [Key::Down, Key::Enter]);
    assert!(Store::open(&fixture.database("alpha")).unwrap().sprint(id, false).is_err());
    assert!(Store::open(&fixture.database("beta")).unwrap().sprint(id, false).is_ok());
}

#[test]
fn single_ledger_linked_start_offers_local_or_group_scope() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Shared");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2')]);
    tui_command(&mut app, "sprint start");
    let dialog = render(&app, 120);
    assert!(dialog.contains("All sides") && dialog.contains("This ledger only"), "{dialog}");
    press(&mut app, [Key::Down, Key::Enter]);
    assert_eq!(
        Store::open(&fixture.database("alpha")).unwrap().sprint(id, false).unwrap().sprint.state,
        "active"
    );
    assert_eq!(
        Store::open(&fixture.database("beta")).unwrap().sprint(id, false).unwrap().sprint.state,
        "future"
    );
    tui_command(&mut app, "sprint start");
    press(&mut app, [Key::Enter]);
    assert_eq!(
        Store::open(&fixture.database("beta")).unwrap().sprint(id, false).unwrap().sprint.state,
        "active"
    );
}

fn sprint_states(fixture: &Fixture, id: i64) -> [String; 2] {
    ["alpha", "beta"].map(|name| Store::open(&fixture.database(name)).unwrap().sprint(id, false).unwrap().sprint.state)
}

#[test]
fn start_and_complete_retry_only_failed_side_and_reuse_the_next_period() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Shared");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    let connection = rusqlite::Connection::open(fixture.database("beta")).unwrap();
    let block = |state| {
        connection
            .execute_batch(&format!(
                "CREATE TRIGGER block_change BEFORE UPDATE ON sprints WHEN NEW.state = '{state}'
         BEGIN SELECT RAISE(ABORT,'blocked'); END;"
            ))
            .unwrap()
    };
    let unblock = || connection.execute_batch("DROP TRIGGER block_change").unwrap();
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2'), Key::Char('A')]);

    block("active");
    tui_command(&mut app, "sprint start");
    assert_eq!(sprint_states(&fixture, id), ["active", "future"]);
    let status = app.status_message().unwrap();
    assert!(
        status.contains("alpha: applied") && status.contains("beta:") && status.contains("blocked"),
        "{status}"
    );
    unblock();
    press(&mut app, [Key::Esc]);
    tui_command(&mut app, "sprint start");
    press(&mut app, [Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["active", "active"]);
    assert!(app.status_message().unwrap().contains("alpha: already applied"));

    block("closed");
    tui_command(&mut app, "sprint complete");
    press(&mut app, [Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["closed", "active"]);
    assert!(app.status_message().unwrap().contains("blocked"));
    unblock();
    press(&mut app, [Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["closed", "closed"]);
    let mut next = Vec::new();
    for (name, project) in [("alpha", "TASK"), ("beta", "WORK")] {
        let sprints = Store::open(&fixture.database(name)).unwrap().sprints(project, &[]).unwrap().sprints;
        assert_eq!(sprints.len(), 2);
        let future = sprints.into_iter().find(|sprint| sprint.state == "future").unwrap();
        next.push((future.name, future.start, future.end));
    }
    assert_eq!(next[0], next[1]);
}

#[test]
fn refresh_keeps_the_group_after_the_other_terminal_completes_one_side() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Shared");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('3'), Key::Char('A')]);
    tui_command(&mut app, "sprint start");
    fixture.run(&["--store", "beta", "sprint", "complete", &id.to_string(), "--carry-over", "backlog"]);
    assert!(app.refresh_if_due(std::time::Instant::now() + std::time::Duration::from_secs(5)).unwrap());
    for (lang, active, closed) in [(Lang::En, "alpha active", "beta closed"), (Lang::Ja, "alpha 進行中", "beta 終了")] {
        let app = if lang == Lang::En {
            &app
        } else {
            // Open a fresh view in the other language after the same external write.
            &{
                let mut localized = fixture.app(lang);
                press(&mut localized, [Key::Char('3'), Key::Char('A')]);
                localized
            }
        };
        for width in [80, 120] {
            let screen = render(app, width);
            assert!(screen.contains(active) && screen.contains(closed), "{screen}");
            let missing = if lang == Lang::En {
                "No velocity alpha"
            } else {
                "velocity 未計測 alpha"
            };
            assert!(screen.contains(missing) && !screen.contains('%'), "{screen}");
        }
    }
    tui_command(&mut app, "sprint complete");
    press(&mut app, [Key::Down, Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["closed", "closed"]);
    assert!(render(&app, 80).contains("No sprint selected"));
}

#[test]
fn link_from_a_single_ledger_can_create_start_and_unlink_the_other_side() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2')]);
    tui_command(&mut app, "sprint start");
    tui_command(&mut app, "sprint link");
    assert!(render(&app, 80).contains("Create with the same name and dates"));
    press(&mut app, [Key::Enter]);
    assert!(Store::open(&fixture.database("beta")).unwrap().sprint(id, false).is_err());
    press(&mut app, [Key::Down, Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["active", "future"]);
    assert!(render(&app, 80).contains("Start the added side"));
    press(&mut app, [Key::Down, Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["active", "active"]);
    tui_command(&mut app, "sprint unlink");
    press(&mut app, [Key::Down, Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["active", "active"]);
    let text = std::fs::read_to_string(fixture.data().join("sprint-groups.toml")).unwrap();
    assert!(!text.contains("members"), "{text}");
}

#[cfg(unix)]
#[test]
fn cross_ledger_suggestions_never_send_a_blocked_ledgers_issue() {
    use rs_tickets::store::issues::EditIssueInput;

    let fixture = Fixture::new();
    for (name, key, summary, description) in [
        ("alpha", "TASK-1", "Allowed issue title", "Allowed description"),
        ("beta", "WORK-1", "Blocked ledger issue title", "Blocked description"),
    ] {
        Store::open(&fixture.database(name))
            .unwrap()
            .edit_issue(
                key,
                EditIssueInput {
                    summary: Some(summary.to_owned()),
                    description: Some(description.to_owned()),
                    ..EditIssueInput::default()
                },
                "test",
            )
            .unwrap();
    }
    fixture.run(&["--store", "beta", "config", "set", "--ledger", "points.suggest.external", "false"]);
    let prompt = fixture.0.path().join("prompt.txt");
    let estimator = fixture.0.path().join("estimator.sh");
    std::fs::write(&estimator, "cat > \"$1\"\nprintf '%s' '{\"suggestions\":[]}'\n").unwrap();
    std::fs::write(
        fixture.data().join("config.toml"),
        format!(
            "[points.suggest]\ncommand = ['/bin/sh', {}, {}]\n",
            super::support::toml_string(estimator.to_str().unwrap()),
            super::support::toml_string(prompt.to_str().unwrap()),
        ),
    )
    .unwrap();
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('3'), Key::Char('A')]);
    selected_backlog(&mut app, "alpha:TASK-1");
    press(&mut app, [Key::Char(' '), Key::Esc]);
    selected_backlog(&mut app, "beta:WORK-1");
    press(&mut app, [Key::Char(' '), Key::Esc]);
    tui_command(&mut app, "points suggest");
    let start = std::time::Instant::now();
    while app.status_message().is_some_and(|status| status.contains("Running")) || !prompt.is_file() {
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "{:?}", app.status_message());
        app.refresh_if_due(std::time::Instant::now()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // The second ledger is processed separately, including the locally blocked suggestion.
    for _ in 0..15 {
        app.refresh_if_due(std::time::Instant::now()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let text = std::fs::read_to_string(prompt).unwrap();
    assert!(text.contains("Allowed issue title") && text.contains("Allowed description"), "{text}");
    for forbidden in ["WORK-1", "Blocked ledger issue title", "Blocked description"] {
        assert!(!text.contains(forbidden), "{text}");
    }
}

#[test]
fn sprint_move_and_transition_target_the_selected_ledgers_issue() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Shared");
    for (name, key) in [("alpha", "TASK-1"), ("beta", "WORK-1")] {
        Store::open(&fixture.database(name))
            .unwrap()
            .add_to_sprint(id, &[key.into()], "test")
            .unwrap();
    }
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    fixture.sprint("alpha", "TASK", "Alpha destination");
    fixture.sprint("beta", "WORK", "Beta destination");
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2'), Key::Char('A'), Key::Down, Key::Enter]);
    assert!(render(&app, 120).contains("WORK-1"));
    press(&mut app, [Key::Esc]);
    tui_command(&mut app, "transition Done");
    let beta = Store::open(&fixture.database("beta")).unwrap();
    let alpha = Store::open(&fixture.database("alpha")).unwrap();
    assert_eq!(beta.issue("WORK-1", false, false).unwrap().category, "done");
    assert_ne!(alpha.issue("TASK-1", false, false).unwrap().category, "done");
    press(&mut app, [Key::Char('x'), Key::Down]);
    tui_command(&mut app, "sprint move");
    let shown = render(&app, 120);
    assert!(shown.contains("Beta destination") && !shown.contains("Alpha destination"), "{shown}");
    press(&mut app, [Key::Down, Key::Down, Key::Enter]);
    assert_eq!(beta.issue("WORK-1", false, false).unwrap().sprint.unwrap().id, id + 1);
    assert_eq!(alpha.issue("TASK-1", false, false).unwrap().sprint.unwrap().id, id);
}

#[test]
fn linked_goal_edits_apply_only_changed_fields_and_single_scope_can_complete_locally() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Alpha name");
    fixture.sprint("beta", "WORK", "Beta name");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('3')]);
    tui_command(&mut app, "sprint edit");
    press(&mut app, [Key::Enter, Key::Tab, Key::Tab, Key::Tab, Key::Tab]);
    press(&mut app, "beta goal only".chars().map(Key::Char));
    press(&mut app, [Key::Enter]);
    let alpha = Store::open(&fixture.database("alpha")).unwrap();
    let beta = Store::open(&fixture.database("beta")).unwrap();
    let side = |store: &Store| store.sprint(id, false).unwrap().sprint;
    assert_eq!(side(&alpha).goal, "");
    assert_eq!(side(&beta).goal, "beta goal only");
    assert_eq!(side(&alpha).name, "Alpha name");
    assert_eq!(side(&beta).name, "Beta name");

    tui_command(&mut app, "sprint start");
    press(&mut app, [Key::Enter]);
    tui_command(&mut app, "sprint complete");
    press(&mut app, [Key::Down, Key::Enter, Key::Down, Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["closed", "active"]);
}

#[test]
fn unavailable_ledger_is_still_reported_when_entering_planning() {
    let fixture = Fixture::new();
    std::fs::rename(fixture.data().join("stores/beta"), fixture.data().join("missing-beta")).unwrap();
    let mut app = fixture.app(Lang::En);
    tui_command(&mut app, "store all");
    press(&mut app, [Key::Char('3')]);
    assert!(app.is_all_stores());
    assert_eq!(app.planning_backlog_keys(), ["alpha:TASK-1"]);
    let status = app.status_message().unwrap();
    assert!(status.contains("beta") && status.contains("ledger.toml"), "{status}");
}

#[test]
fn creating_for_one_checked_ledger_does_not_record_a_group() {
    let fixture = Fixture::new();
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('3'), Key::Char('A')]);
    tui_command(&mut app, "sprint new");
    press(&mut app, [Key::BackTab, Key::Char(' '), Key::Enter]);
    assert!(!fixture.data().join("sprint-groups.toml").exists());
    let alpha = Store::open(&fixture.database("alpha")).unwrap();
    let beta = Store::open(&fixture.database("beta")).unwrap();
    assert_eq!(alpha.sprints("TASK", &[]).unwrap().sprints.len(), 1);
    assert!(beta.sprints("WORK", &[]).unwrap().sprints.is_empty());
}

#[test]
fn sprint_search_can_select_a_closed_group_by_the_name_of_either_side() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Alpha search");
    fixture.sprint("beta", "WORK", "Beta search");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2'), Key::Char('A')]);
    tui_command(&mut app, "sprint start");
    tui_command(&mut app, "sprint complete");
    press(&mut app, [Key::Down, Key::Enter, Key::Char('/')]);
    press(&mut app, "beta search".chars().map(Key::Char));
    let shown = render(&app, 80);
    assert!(shown.contains("Alpha search"), "{shown}");
    assert_eq!(shown.matches("Alpha search").count(), 1, "{shown}");
    press(&mut app, [Key::Enter]);
    assert!(render(&app, 80).contains("alpha closed · beta closed"));
    assert_eq!(app.selected_sprint_id(), Some(id));
}

#[test]
fn sprint_navigation_breaks_equal_dates_by_registration_order() {
    let fixture = Fixture::with_registration_order([("beta", "WORK"), ("alpha", "TASK")]);
    let (alpha, _) = fixture.sprint("alpha", "TASK", "Alpha sprint");
    let (beta, _) = fixture.sprint("beta", "WORK", "Beta sprint");
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2'), Key::Char('A')]);
    assert!(render(&app, 80).contains("beta:Beta sprint"));
    press(&mut app, [Key::Char(']')]);
    assert!(render(&app, 80).contains("alpha:Alpha sprint"));
    fixture.run(&["--store", "alpha", "sprint", "start", &alpha.to_string()]);
    press(&mut app, [Key::Char('A'), Key::Char('A')]);
    assert!(render(&app, 80).contains("alpha:Alpha sprint"));
    fixture.run(&["--store", "beta", "sprint", "start", &beta.to_string()]);
    app.refresh_if_due(std::time::Instant::now() + std::time::Duration::from_secs(5)).unwrap();
    assert!(render(&app, 80).contains("alpha:Alpha sprint"));
}

#[test]
fn linked_completion_offers_an_existing_group_and_carries_only_local_issues() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "This week");
    fixture.sprint("beta", "WORK", "This week");
    let (target, _) = fixture.sprint("alpha", "TASK", "Next week");
    fixture.sprint("beta", "WORK", "Next week");
    for number in [id, target] {
        fixture.run(&["sprint", "link", &format!("alpha:{number}"), &format!("beta:{number}")]);
    }
    for (name, key) in [("alpha", "TASK-1"), ("beta", "WORK-1")] {
        Store::open(&fixture.database(name))
            .unwrap()
            .add_to_sprint(id, &[key.into()], "test")
            .unwrap();
    }
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('3'), Key::Char('A')]);
    tui_command(&mut app, "sprint start");
    tui_command(&mut app, "sprint complete");
    let screen = render(&app, 80);
    assert!(screen.contains("Next week"), "{screen}");
    press(&mut app, [Key::Down, Key::Down, Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["closed", "closed"]);
    for (name, key) in [("alpha", "TASK-1"), ("beta", "WORK-1")] {
        let issue = Store::open(&fixture.database(name)).unwrap().issue(key, false, false).unwrap();
        assert_eq!(issue.sprint.unwrap().id, target);
    }
}

#[test]
fn completion_options_show_the_new_and_existing_periods_in_both_scopes() {
    for (lang, all_stores) in [(Lang::En, true), (Lang::Ja, false)] {
        let fixture = Fixture::new();
        let (id, _) = fixture.sprint("alpha", "TASK", "This week");
        fixture.sprint("beta", "WORK", "This week");
        let (target, _) = fixture.sprint("alpha", "TASK", "Next week");
        fixture.sprint("beta", "WORK", "Next week");
        for number in [id, target] {
            fixture.run(&["sprint", "link", &format!("alpha:{number}"), &format!("beta:{number}")]);
        }
        let mut app = fixture.app(lang);
        press(&mut app, [Key::Char('2'), Key::Char('A')]);
        tui_command(&mut app, "sprint start");
        if !all_stores {
            press(&mut app, [Key::Char('A')]);
        }
        tui_command(&mut app, "sprint complete");
        if !all_stores {
            press(&mut app, [Key::Enter]);
        }
        let screen = render(&app, 80);
        press(&mut app, [Key::Enter]);
        let alpha = Store::open(&fixture.database("alpha")).unwrap();
        let existing = alpha.sprint(target, false).unwrap().sprint;
        let next = alpha.sprint(target + 1, false).unwrap().sprint;
        for (sprint, selected) in [(existing, false), (next, true)] {
            let line = screen
                .lines()
                .find(|line| line.contains(&sprint.name) && line.contains('│'))
                .unwrap_or_else(|| panic!("{} missing from {screen}", sprint.name));
            assert_eq!(line.contains('>'), selected, "{line}");
            assert!(line.contains(sprint.start.as_deref().unwrap()), "{line}");
            assert!(line.contains(sprint.end.as_deref().unwrap()), "{line}");
        }
    }
}

#[test]
fn completion_requires_a_new_choice_if_the_source_period_changed() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Shared");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2'), Key::Char('A')]);
    tui_command(&mut app, "sprint start");
    tui_command(&mut app, "sprint complete");

    let later = rs_tickets::clock::today().unwrap().checked_add(jiff::Span::new().days(14)).unwrap();
    let next_start = later.checked_add(jiff::Span::new().days(1)).unwrap().to_string();
    fixture.run(&["--store", "beta", "sprint", "edit", &id.to_string(), "--end", &later.to_string()]);
    press(&mut app, [Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["active", "active"]);
    let alpha = Store::open(&fixture.database("alpha")).unwrap();
    assert_eq!(alpha.sprints("TASK", &[]).unwrap().sprints.len(), 1);
    let screen = render(&app, 80);
    assert!(screen.contains(&next_start), "{screen}");
    press(&mut app, [Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["closed", "closed"]);
    assert_eq!(alpha.sprint(id + 1, false).unwrap().sprint.start.as_deref(), Some(next_start.as_str()));
}

#[test]
fn completion_requires_a_new_choice_if_group_membership_changed() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Shared");
    let (replacement, _) = fixture.sprint("beta", "WORK", "Replacement");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2'), Key::Char('A')]);
    tui_command(&mut app, "sprint start");
    tui_command(&mut app, "sprint complete");
    fixture.run(&["sprint", "unlink", &format!("beta:{id}")]);
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{replacement}")]);
    fixture.run(&["--store", "beta", "sprint", "complete", &id.to_string(), "--carry-over", "backlog"]);
    fixture.run(&["--store", "beta", "sprint", "start", &replacement.to_string()]);
    press(&mut app, [Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["active", "closed"]);
    let screen = render(&app, 80);
    assert!(screen.contains("Choose a carry-over option again"), "{screen}");
    press(&mut app, [Key::Enter]);
    assert_eq!(sprint_states(&fixture, id), ["closed", "closed"]);
    assert_eq!(
        Store::open(&fixture.database("beta"))
            .unwrap()
            .sprint(replacement, false)
            .unwrap()
            .sprint
            .state,
        "closed"
    );
}

#[test]
fn completion_retry_shows_the_recorded_period() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
    fixture.sprint("beta", "WORK", "Shared");
    fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
    let connection = rusqlite::Connection::open(fixture.database("beta")).unwrap();
    connection
        .execute_batch("CREATE TRIGGER block_next BEFORE INSERT ON sprints BEGIN SELECT RAISE(ABORT,'blocked'); END;")
        .unwrap();
    let mut app = fixture.app(Lang::Ja);
    press(&mut app, [Key::Char('2'), Key::Char('A')]);
    tui_command(&mut app, "sprint start");
    tui_command(&mut app, "sprint complete");
    press(&mut app, [Key::Enter, Key::Esc]);
    let next = Store::open(&fixture.database("alpha")).unwrap().sprint(id + 1, false).unwrap().sprint;
    let later = rs_tickets::clock::today()
        .unwrap()
        .checked_add(jiff::Span::new().days(14))
        .unwrap()
        .to_string();
    fixture.run(&["--store", "beta", "sprint", "edit", &id.to_string(), "--end", &later]);
    tui_command(&mut app, "sprint complete");
    let screen = render(&app, 80);
    let line = screen
        .lines()
        .find(|line| line.contains(&next.name) && line.contains('│'))
        .unwrap_or_else(|| panic!("{} missing from {screen}", next.name));
    assert!(
        line.contains(next.start.as_deref().unwrap()) && line.contains(next.end.as_deref().unwrap()),
        "{line}"
    );

    let mut app = fixture.app(Lang::Ja);
    press(&mut app, [Key::Char('2'), Key::Char('A')]);
    tui_command(&mut app, "sprint complete");
    let screen = render(&app, 80);
    assert!(
        screen.contains(next.start.as_deref().unwrap()) && screen.contains(next.end.as_deref().unwrap()),
        "{screen}"
    );
    connection.execute_batch("DROP TRIGGER block_next").unwrap();
    press(&mut app, [Key::Enter]);
    let resumed = Store::open(&fixture.database("beta")).unwrap().sprint(id + 1, false).unwrap().sprint;
    assert_eq!((resumed.name, resumed.start, resumed.end), (next.name, next.start, next.end));
}

#[test]
fn create_preflight_shows_full_results_and_restores_the_form() {
    let bad_date = format!("{} reason-tail", "invalid ".repeat(18));
    for (lang, retry, applied) in [
        (Lang::En, "Enter to retry", "alpha: applied"),
        (Lang::Ja, "Enter で再試行", "alpha: 適用しました"),
    ] {
        let fixture = Fixture::new();
        let mut app = fixture.app(lang);
        press(&mut app, [Key::Char('3'), Key::Char('A')]);
        tui_command(&mut app, "sprint new");
        press(&mut app, [Key::Ctrl('u')]);
        press(&mut app, "Example group".chars().map(Key::Char));
        press(&mut app, [Key::Tab, Key::Ctrl('u')]);
        press(&mut app, bad_date.chars().map(Key::Char));
        press(&mut app, [Key::Tab, Key::Tab]);
        press(&mut app, "alpha goal example".chars().map(Key::Char));
        press(&mut app, [Key::Tab]);
        press(&mut app, "beta goal example".chars().map(Key::Char));
        press(&mut app, [Key::Enter]);
        let screen = render(&app, 80);
        for expected in [retry, "alpha:", "beta:"] {
            assert!(screen.contains(expected), "{screen}");
        }
        assert_eq!(screen.matches("reason-tail").count(), 2, "{screen}");
        assert!(!fixture.data().join("sprint-groups.toml").exists());

        press(&mut app, [Key::Esc]);
        let screen = render(&app, 80);
        for expected in ["Example group", "alpha goal example", "beta goal example"] {
            assert!(screen.contains(expected), "{screen}");
        }
        press(&mut app, [Key::BackTab, Key::BackTab, Key::BackTab, Key::Ctrl('u'), Key::Enter]);
        let screen = render(&app, 80);
        assert!(screen.contains(applied) && !screen.contains(retry), "{screen}");
        for (ledger, goal) in [("alpha", "alpha goal example"), ("beta", "beta goal example")] {
            let sprint = Store::open(&fixture.database(ledger)).unwrap().sprint(1, false).unwrap().sprint;
            assert_eq!(sprint.name, "Example group");
            assert_eq!(sprint.goal, goal);
        }
    }
}

#[test]
fn long_move_failure_shows_full_results_at_80_columns() {
    for (lang, moved) in [(Lang::En, "Moved 1 issues"), (Lang::Ja, "1 件移動しました")] {
        let fixture = Fixture::new();
        let (id, _) = fixture.sprint("alpha", "TASK", "Shared");
        fixture.sprint("beta", "WORK", "Shared");
        fixture.run(&["sprint", "link", &format!("alpha:{id}"), &format!("beta:{id}")]);
        let connection = rusqlite::Connection::open(fixture.database("beta")).unwrap();
        connection
            .execute_batch(&format!(
                "CREATE TRIGGER block_move BEFORE INSERT ON sprint_issues BEGIN SELECT RAISE(ABORT,'{} move-tail'); END;",
                "blocked ".repeat(18)
            ))
            .unwrap();
        let mut app = fixture.app(lang);
        press(&mut app, [Key::Char('3'), Key::Char('A')]);
        selected_backlog(&mut app, "alpha:TASK-1");
        press(&mut app, [Key::Char(' '), Key::Esc]);
        selected_backlog(&mut app, "beta:WORK-1");
        press(&mut app, [Key::Char(' '), Key::Esc]);
        render(&app, 80);
        press(&mut app, [Key::Char('m')]);
        assert_eq!(app.planning_sprint_keys(), ["alpha:TASK-1"]);
        let screen = render(&app, 80);
        assert!(
            screen.contains(&format!("alpha: {moved}")) && screen.contains("beta:") && screen.contains("move-tail"),
            "{screen}"
        );
        connection.execute_batch("DROP TRIGGER block_move").unwrap();
        press(&mut app, [Key::Esc, Key::Char('m')]);
        assert_eq!(app.planning_sprint_keys(), ["alpha:TASK-1", "beta:WORK-1"]);
    }
}

#[test]
fn all_ledgers_delete_reports_a_failure_for_an_unlinked_sprint() {
    let fixture = Fixture::new();
    let (id, _) = fixture.sprint("alpha", "TASK", "Example");
    let connection = rusqlite::Connection::open(fixture.database("alpha")).unwrap();
    connection
        .execute_batch("CREATE TRIGGER block_delete BEFORE DELETE ON sprints BEGIN SELECT RAISE(ABORT,'deletion blocked'); END;")
        .unwrap();
    let mut app = fixture.app(Lang::En);
    press(&mut app, [Key::Char('2'), Key::Char('A')]);
    tui_command(&mut app, "sprint delete");
    press(&mut app, [Key::Char(' '), Key::Enter, Key::Down, Key::Enter]);
    let screen = render(&app, 80);
    assert!(
        screen.contains("Enter to retry") && screen.contains("alpha:") && screen.contains("deletion blocked"),
        "{screen}"
    );
    connection.execute_batch("DROP TRIGGER block_delete").unwrap();
    press(&mut app, [Key::Enter]);
    assert!(Store::open(&fixture.database("alpha")).unwrap().sprint(id, false).is_err());
}
