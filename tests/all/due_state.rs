use tempfile::TempDir;

use crate::support::{create_project, json, run_at};

#[test]
fn due_state_covers_none_overdue_today_seven_day_and_eight_day_boundaries() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let now = "2026-08-25T12:30:00+09:00";
    create_project(&db, "MYTASK");
    for (summary, due) in [
        ("none", None),
        ("yesterday", Some("2026-08-24")),
        ("today", Some("2026-08-25")),
        ("seven", Some("2026-09-01")),
        ("eight", Some("2026-09-02")),
    ] {
        let mut args = vec!["create", "--project", "MYTASK", "--type", "Task", "--summary", summary];
        if let Some(due) = due {
            args.extend(["--due", due]);
        }
        json(&run_at(&db, now, &args));
    }
    let listed = json(&run_at(&db, now, &["list"]));
    let states = listed["issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|issue| issue["due_state"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(states, ["none", "overdue", "today", "soon", "later"]);
}

#[test]
#[cfg(unix)]
// chrono::Local honors TZ on Unix, while Windows always uses the system time zone.
fn due_state_uses_local_calendar_date_when_utc_is_still_previous_day() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let now = "2026-08-25T00:30:00+09:00";
    create_project(&db, "MYTASK");
    json(&run_at(
        &db,
        now,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "local today",
            "--due",
            "2026-08-25",
        ],
    ));
    json(&run_at(&db, now, &["transition", "MYTASK-1", "Done"]));
    let issue = &json(&run_at(&db, now, &["list"]))["issues"][0];
    assert_eq!(issue["due_state"], "today");
    assert_eq!(issue["category"], "done");

    let late = &json(&run_at(&db, "2026-08-25T23:30:00+09:00", &["list"]))["issues"][0];
    assert_eq!(late["due_state"], "today");
}
