use tempfile::TempDir;

use super::support::{create_project, json, run, run_human, text};
use super::sync_p3_git::{Machine, Remote};

#[test]
fn log_lists_recent_operations_as_json_and_human_text() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    for index in 0..22 {
        json(&run(
            &db,
            &["create", "--project", "DEMO", "--type", "Task", "--summary", &format!("task {index}")],
        ));
    }

    let default = json(&run(&db, &["log"]));
    assert_eq!(default["schema"], "rs-tickets.log/v1");
    assert_eq!(default["operations"].as_array().unwrap().len(), 20);
    assert_eq!(default["operations"][0]["kind"], "create");
    assert_eq!(default["operations"][0]["summary"], "create DEMO-22");
    assert_eq!(default["operations"][0]["actor"], "cli");
    assert!(default["operations"][0].get("undoable").is_none());
    assert!(default["operations"][0].get("undone").is_none());

    let limited = json(&run(&db, &["log", "--limit", "1"]));
    assert_eq!(limited["operations"].as_array().unwrap().len(), 1);

    let human = text(&run_human(&db, "en", &["log", "--limit", "1"]));
    assert!(human.contains("create"), "{human}");
    assert!(human.contains("create DEMO-22"), "{human}");
    assert!(!human.to_ascii_lowercase().contains("undo"), "{human}");
}

#[test]
fn log_works_for_an_explicit_store() {
    let remote = Remote::new();
    let machine = Machine::new(&remote);
    machine.init("personal", None);
    machine.ok("personal", &["project", "create", "DEMO", "--name", "Demo"]);

    let logged = machine.ok("personal", &["log", "--limit", "1"]);
    assert_eq!(logged["schema"], "rs-tickets.log/v1");
    assert_eq!(logged["operations"][0]["kind"], "project");
}

#[test]
fn log_orders_by_time_and_leaves_out_genesis_records_unless_asked() {
    let temp = tempfile::TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    let connection = rusqlite::Connection::open(&db).unwrap();
    drop(connection);
    let mut store = rs_tickets::store::Store::open(&db).unwrap();
    store.create_project("DEMO", "Demo", "test").unwrap();
    drop(store);
    let connection = rusqlite::Connection::open(&db).unwrap();
    // A genesis record with a higher id but an older time, as `store init --from` writes them.
    connection
        .execute(
            "INSERT INTO operations(at,actor,kind,summary) VALUES ('2000-01-01T00:00:00.000Z','cli','genesis','genesis DEMO')",
            [],
        )
        .unwrap();
    drop(connection);
    let store = rs_tickets::store::Store::open(&db).unwrap();
    let kinds = |include| {
        store
            .operations(10, include)
            .unwrap()
            .operations
            .into_iter()
            .map(|operation| operation.kind)
            .collect::<Vec<_>>()
    };
    assert!(!kinds(false).contains(&"genesis".to_owned()));
    let all = kinds(true);
    assert_eq!(all.last().map(String::as_str), Some("genesis"), "{all:?}");
}
