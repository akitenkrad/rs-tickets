use std::process::Command;
use std::time::Instant;

use rs_tickets::i18n::Lang;
use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::store::sprints::CreateSprintInput;
use rs_tickets::tui::app::{App, Key};
use rs_tickets::tui::editor::NoopEditor;
use tempfile::TempDir;
use term_graphics::graphics::GraphicsPreference;

#[test]
fn planning_switch_and_move_three_thousand_issues() {
    unsafe {
        std::env::set_var("RS_TICKETS_NOW", "2026-12-02T03:04:05.678Z");
        std::env::set_var("TZ", "Asia/Tokyo");
    }
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    Store::open(&db).unwrap().create_project("TASK", "TASK", "perf").unwrap();
    let mut connection = rusqlite::Connection::open(&db).unwrap();
    let transaction = connection.transaction().unwrap();
    for index in 1..=3_000 {
        transaction
            .execute(
                "INSERT INTO issues(key, project_key, seq, issue_type, summary, status, priority, story_points, created_at, updated_at)
                 VALUES (?1, 'TASK', ?2, 'Task', ?3, 'To Do', ?4, ?5, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                rusqlite::params![
                    format!("TASK-{index}"),
                    index,
                    format!("Planning performance issue {index}"),
                    (index % 3 == 0).then_some("High"),
                    (index % 5 != 0).then_some((index % 13) as f64),
                ],
            )
            .unwrap();
    }
    for index in 0..96 {
        transaction
            .execute(
                "INSERT INTO sprints(project_key, name, state, start_date, end_date, goal, created_at, completed_at)
                 VALUES ('TASK', ?1, ?2, '2026-01-01', '2026-01-07', '', '2026-01-01T00:00:00Z', ?3)",
                rusqlite::params![
                    format!("Sprint {index}"),
                    if index == 95 { "future" } else { "closed" },
                    (index != 95).then_some("2026-01-08T00:00:00Z"),
                ],
            )
            .unwrap();
    }
    let target = transaction.last_insert_rowid();
    for index in 1..=1_000 {
        transaction
            .execute(
                "INSERT INTO sprint_issues(sprint_id, issue_key, added_at) VALUES (?1, ?2, '2026-01-01T00:00:00Z')",
                rusqlite::params![target, format!("TASK-{index}")],
            )
            .unwrap();
    }
    for index in 1..=3_000 {
        for sprint_id in [(index % 95 + 1) as i64, (index * 7 % 95 + 1) as i64] {
            transaction
                .execute(
                    "INSERT OR IGNORE INTO sprint_issues(sprint_id, issue_key, added_at) VALUES (?1, ?2, '2025-01-01T00:00:00Z')",
                    rusqlite::params![sprint_id, format!("TASK-{index}")],
                )
                .unwrap();
        }
    }
    transaction.commit().unwrap();
    drop(connection);

    let mut app = App::open_with_editor(
        &db,
        Some("project = TASK ORDER BY key ASC".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    let switch_started = Instant::now();
    app.handle_key(Key::Char('5')).unwrap();
    let switch_elapsed = switch_started.elapsed();
    let move_started = Instant::now();
    app.handle_key(Key::Char('>')).unwrap();
    let move_elapsed = move_started.elapsed();
    let memory_started = Instant::now();
    app.handle_key(Key::Char('o')).unwrap();
    app.handle_key(Key::Char('/')).unwrap();
    for character in "issue 299".chars() {
        app.handle_key(Key::Char(character)).unwrap();
    }
    app.handle_key(Key::Enter).unwrap();
    let memory_elapsed = memory_started.elapsed();
    eprintln!(
        "planning 3,000 issues: switch {:.3} ms, move {:.3} ms, sort+filter {:.3} ms",
        switch_elapsed.as_secs_f64() * 1_000.0,
        move_elapsed.as_secs_f64() * 1_000.0,
        memory_elapsed.as_secs_f64() * 1_000.0,
    );
    if !cfg!(debug_assertions) {
        assert!(switch_elapsed.as_millis() < 1_000, "planning switch took {switch_elapsed:?}");
        assert!(move_elapsed.as_millis() < 1_000, "planning move took {move_elapsed:?}");
        assert!(memory_elapsed.as_millis() < 250, "in-memory planning sort/filter took {memory_elapsed:?}");
    }
}

#[test]
fn list_four_thousand_issues_with_dashboard_query() {
    unsafe {
        std::env::set_var("RS_TICKETS_NOW", "2026-12-02T03:04:05.678Z");
        std::env::set_var("TZ", "Asia/Tokyo");
    }
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("MYTASK", "MYTASK", "perf").unwrap();
    let mut sprint_issue_keys = Vec::new();
    for index in 0..4_000 {
        let issue = store
            .create_issue(
                CreateIssueInput {
                    project: "MYTASK".to_owned(),
                    issue_type: "Task".to_owned(),
                    summary: format!("Performance issue {index}"),
                    parent: None,
                    priority: (index % 2 == 0).then(|| "High".to_owned()),
                    start: None,
                    due: (index % 3 != 0).then(|| format!("2026-12-{:02}", index % 28 + 1)),
                    points: None,
                    labels: Vec::new(),
                    description: String::new(),
                },
                "perf",
            )
            .unwrap();
        if index % 10 == 0 {
            sprint_issue_keys.push(issue.key);
        }
    }
    let sprint = store
        .create_sprint(
            CreateSprintInput {
                project: "MYTASK".to_owned(),
                name: Some("Performance sprint".to_owned()),
                start: None,
                end: None,
                goal: None,
            },
            "perf",
        )
        .unwrap();
    store.add_to_sprint(sprint.sprint.id, &sprint_issue_keys, "perf").unwrap();
    drop(store);

    // macOS のテストプロセスからの初回 spawn にだけ掛かる準備時間を測定対象から外す．
    let warmup = Command::new(env!("CARGO_BIN_EXE_rs-tickets")).arg("--version").output().unwrap();
    assert!(warmup.status.success());

    let started = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_rs-tickets"))
        .arg("--db")
        .arg(&db)
        .arg("--json")
        .args([
            "list",
            "--jql",
            "project = MYTASK AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC",
        ])
        .env("RS_TICKETS_NOW", "2026-12-02T03:04:05.678Z")
        .env("TZ", "Asia/Tokyo")
        .output()
        .unwrap();
    let elapsed = started.elapsed();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["total"], 4_000);
    eprintln!("list 4,000 issues: {:.3} ms", elapsed.as_secs_f64() * 1_000.0);
    if !cfg!(debug_assertions) {
        assert!(elapsed.as_millis() < 100, "release list took {elapsed:?}");
    }
}

#[test]
fn render_wbs_gantt_image_for_a_full_screen() {
    use chrono::NaiveDate;
    use rs_tickets::viz::gantt::{GanttItem, render_gantt};
    use rs_tickets::viz::geometry::Window;
    use term_graphics::graphics::CellPixels;

    // A tall terminal (120 rows of 20 px) and a wide Gantt area (2,400 px) over the default 181-day window.
    let cell = CellPixels { width: 10, height: 20 };
    let from = NaiveDate::from_ymd_opt(2026, 9, 3).unwrap();
    let to = NaiveDate::from_ymd_opt(2027, 3, 2).unwrap();
    let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
    let items: Vec<GanttItem> = (0..120)
        .map(|index| {
            let start = from + chrono::Days::new((index * 7 % 170) as u64);
            GanttItem {
                key: format!("MYTASK-{index}"),
                version: 1,
                start: (index % 4 != 0).then_some(start),
                due: Some(start + chrono::Days::new((index % 21) as u64)),
                category: ["new", "indeterminate", "done"][index % 3].to_owned(),
                is_epic: index % 10 == 0,
            }
        })
        .collect();
    let started = Instant::now();
    let pixmap = render_gantt(&items, Window { from, to }, today, 2_400, cell);
    let elapsed = started.elapsed();
    assert_eq!(pixmap.height(), 120 * 20);
    eprintln!("render WBS Gantt 120 rows x 2,400 px: {:.3} ms", elapsed.as_secs_f64() * 1_000.0);
    if !cfg!(debug_assertions) {
        assert!(elapsed.as_millis() < 200, "WBS Gantt image took {elapsed:?}");
    }
}

/// 07 §4 M11: renaming the issue type of a project with 2,000 issues stays under 0.5 s in a release
/// build. Each issue is rewritten by one operation of the same group, so this measures the cost of
/// applying one issue operation (the issue keys must not be recomputed for the whole database).
#[test]
fn rename_issue_type_of_two_thousand_issues() {
    unsafe {
        std::env::set_var("RS_TICKETS_NOW", "2026-12-02T03:04:05.678Z");
        std::env::set_var("TZ", "Asia/Tokyo");
    }
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    store.create_project("DEMO", "DEMO", "perf").unwrap();
    let created_started = Instant::now();
    let mut first_half = std::time::Duration::ZERO;
    for index in 0..2_000 {
        if index == 1_000 {
            first_half = created_started.elapsed();
        }
        store
            .create_issue(
                CreateIssueInput {
                    project: "DEMO".to_owned(),
                    issue_type: "Task".to_owned(),
                    summary: format!("Rename performance issue {index}"),
                    parent: None,
                    priority: None,
                    start: None,
                    due: None,
                    points: None,
                    labels: Vec::new(),
                    description: String::new(),
                },
                "perf",
            )
            .unwrap();
    }
    let created_elapsed = created_started.elapsed();
    let type_started = Instant::now();
    store.rename_issue_type("DEMO", "Task", "Chore", "perf").unwrap();
    let type_elapsed = type_started.elapsed();
    let project_started = Instant::now();
    store.rename_project("DEMO", "WORK", Some("Work"), "perf").unwrap();
    let project_elapsed = project_started.elapsed();
    eprintln!(
        "2,000 issues: create first 1,000 {:.3} ms, last 1,000 {:.3} ms, type rename {:.3} ms, project rename {:.3} ms",
        first_half.as_secs_f64() * 1_000.0,
        (created_elapsed - first_half).as_secs_f64() * 1_000.0,
        type_elapsed.as_secs_f64() * 1_000.0,
        project_elapsed.as_secs_f64() * 1_000.0,
    );
    if !cfg!(debug_assertions) {
        assert!(type_elapsed.as_millis() < 500, "release type rename took {type_elapsed:?}");
    }
}
