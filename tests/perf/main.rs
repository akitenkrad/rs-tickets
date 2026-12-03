use std::process::Command;
use std::time::Instant;

use rs_tickets::store::Store;
use rs_tickets::store::issues::CreateIssueInput;
use rs_tickets::store::sprints::CreateSprintInput;
use tempfile::TempDir;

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
