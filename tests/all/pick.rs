use tempfile::TempDir;

use crate::support::{create_project, json, run_at};

#[test]
fn pick_matches_key_prefix_or_summary_and_orders_open_then_recent() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    for (now, summary) in [
        ("2026-12-01T00:00:00Z", "Needle old"),
        ("2026-12-02T00:00:00Z", "Needle recent"),
        ("2026-12-03T00:00:00Z", "Needle done"),
        ("2026-12-04T00:00:00Z", "Other"),
    ] {
        json(&run_at(
            &db,
            now,
            &["create", "--project", "MYTASK", "--type", "Task", "--summary", summary],
        ));
    }
    json(&run_at(&db, "2026-12-05T00:00:00Z", &["transition", "MYTASK-3", "Done"]));

    let picked = json(&run_at(&db, "2026-12-06T00:00:00Z", &["pick", "needle", "--limit", "2"]));
    assert_eq!(picked["schema"], "rs-tickets.pick/v1");
    assert_eq!(picked["issues"][0]["key"], "MYTASK-2");
    assert_eq!(picked["issues"][1]["key"], "MYTASK-1");
    assert_eq!(picked["issues"][0]["type"], "Task");

    let key = json(&run_at(&db, "2026-12-06T00:00:00Z", &["pick", "MYTASK-4"]));
    assert_eq!(key["issues"][0]["summary"], "Other");
}
