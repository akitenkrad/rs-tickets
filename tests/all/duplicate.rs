use std::path::{Path, PathBuf};

use rs_tickets::sync::{Operation, log_files, read_log};
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::support::{create_project, error_json, json, run, run_at, run_human, text};
use crate::sync_p3_git::{Machine, Remote};

fn fixture() -> (TempDir, PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    (temp, db)
}

fn create(db: &Path, issue_type: &str, summary: &str, options: &[&str]) -> Value {
    let mut args = vec!["create", "--project", "DEMO", "--type", issue_type, "--summary", summary];
    args.extend_from_slice(options);
    json(&run(db, &args))
}

#[test]
fn duplicate_copies_only_the_creation_fields_from_a_done_and_archived_source() {
    let (_temp, db) = fixture();
    let body = "  # 日本語\r\n\r\nBody\twith [[Note]] and trailing space \n\n";
    create(&db, "Epic", "Parent", &[]);
    create(
        &db,
        "Bug",
        "Source",
        &[
            "--parent",
            "DEMO-1",
            "--priority",
            "High",
            "--points",
            "3.5",
            "--label",
            "zeta",
            "--label",
            "alpha",
            "--description",
            body,
            "--start",
            "2026-12-10",
            "--due",
            "2026-12-31",
        ],
    );
    create(&db, "Subtask", "Child", &["--parent", "DEMO-2"]);
    json(&run(&db, &["comment", "DEMO-2", "--body", "Old comment"]));
    json(&run(&db, &["link", "DEMO-2", "--blocks", "DEMO-1"]));
    json(&run(&db, &["sprint", "create", "--project", "DEMO", "--name", "Sprint"]));
    json(&run(&db, &["sprint", "add", "1", "DEMO-2"]));
    json(&run(&db, &["transition", "DEMO-2", "Done"]));
    json(&run(&db, &["status", "pin", "DEMO", "Done"]));
    json(&run(&db, &["status", "add", "DEMO", "Backlog", "--category", "new", "--position", "0"]));
    let connection = Connection::open(&db).unwrap();
    connection
        .execute("UPDATE issues SET archived_at='2026-12-03T00:00:00.000Z' WHERE key='DEMO-2'", [])
        .unwrap();

    let source = json(&run(&db, &["show", "DEMO-2", "--comments", "--history"]));
    assert_eq!(source["category"], "done");
    assert_eq!(source["pinned"], true);
    assert!(!source["resolved"].is_null() && !source["archived"].is_null());
    assert_eq!(source["sprint"]["id"], 1);

    let copy = json(&run_at(&db, "2026-12-04T00:00:00Z", &["duplicate", "DEMO-2"]));
    assert_eq!(copy["schema"], "rs-tickets.issue/v1");
    assert_eq!(copy["key"], "DEMO-4");
    for field in [
        "project",
        "type",
        "summary",
        "parent",
        "priority",
        "story_points",
        "labels",
        "description",
    ] {
        assert_eq!(copy[field], source[field], "{field}");
    }
    assert_eq!(copy["description"], body);
    assert_eq!(copy["status"], "Backlog");
    assert_eq!(copy["category"], "new");
    assert_eq!(copy["pinned"], false);
    assert_eq!(copy["version"], 1);
    assert_ne!(copy["created"], source["created"]);
    for field in ["start", "due", "sprint", "resolved", "archived"] {
        assert!(copy[field].is_null(), "{field}");
    }
    for field in ["links", "closed_sprints"] {
        assert_eq!(copy[field], json!([]), "{field}");
    }
    assert!(copy.get("comments").is_none() && copy.get("history").is_none());
    let shown = json(&run(&db, &["show", "DEMO-4", "--comments", "--history"]));
    assert_eq!(shown["comments"], json!([]));
    let history = shown["history"].as_array().unwrap();
    assert!(history.iter().any(|event| event["kind"] == "created"));
    assert!(history.iter().all(|event| event["at"] == copy["created"]), "{history:?}");
    assert_eq!(json(&run(&db, &["show", "DEMO-2", "--comments", "--history"])), source);
    assert_eq!(json(&run(&db, &["show", "DEMO-3"]))["parent"], "DEMO-2");
    assert_eq!(json(&run(&db, &["list", "--jql", "parent = DEMO-4"]))["total"], 0);
}

#[test]
fn duplicate_applies_summary_parent_and_date_options() {
    let (_temp, db) = fixture();
    create(&db, "Epic", "First parent", &[]);
    create(&db, "Epic", "Second parent", &[]);
    create(
        &db,
        "Task",
        "Source",
        &["--parent", "DEMO-1", "--start", "2026-12-10", "--due", "2026-12-31"],
    );

    let bad = error_json(&run(&db, &["duplicate", "DEMO-3", "--parent", "DEMO-2", "--no-parent"]), 1);
    assert_eq!(bad["code"], "invalid");
    assert!(bad["message"].as_str().unwrap().contains("--no-parent"));
    let copy = json(&run(
        &db,
        &[
            "duplicate",
            "DEMO-3",
            "--parent",
            "DEMO-2",
            "--summary",
            "Replacement",
            "--start",
            "2027-01-01",
            "--due",
            "2027-01-02",
        ],
    ));
    assert_eq!(copy["key"], "DEMO-4");
    assert_eq!(copy["parent"], "DEMO-2");
    assert_eq!(copy["summary"], "Replacement");
    assert_eq!(copy["start"], "2027-01-01");
    assert_eq!(copy["due"], "2027-01-02");
    let detached = json(&run(&db, &["duplicate", "DEMO-3", "--no-parent", "--start", "2027-01-03"]));
    assert!(detached["parent"].is_null());
    assert_eq!(detached["start"], "2027-01-03");
    assert!(detached["due"].is_null());
}

#[test]
fn duplicate_reports_missing_fields_without_consuming_a_number() {
    let (_temp, db) = fixture();
    create(&db, "Task", "Source", &["--start", "2026-12-01", "--due", "2026-12-31"]);
    std::fs::write(
        db.with_file_name("config.toml"),
        "[create]\ndefault_start = \"today\"\ndefault_due = \"+7d\"\n",
    )
    .unwrap();
    json(&run(&db, &["project", "require", "DEMO", "--type", "Task", "--field", "due_date"]));

    let expected = error_json(&run(&db, &["create", "--project", "DEMO", "--type", "Task", "--summary", "Missing"]), 1);
    assert_eq!(expected["code"], "missing_fields");
    assert_eq!(expected["details"]["fields"], json!(["due_date"]));
    assert_eq!(error_json(&run(&db, &["duplicate", "DEMO-1", "--link"]), 1), expected);
    let copy = json(&run(&db, &["duplicate", "DEMO-1", "--due", "2027-01-31"]));
    assert_eq!(copy["key"], "DEMO-2");
    assert_eq!(copy["due"], "2027-01-31");
    assert!(copy["start"].is_null());
}

#[test]
fn duplicate_resolves_an_old_key_and_localizes_the_success_message() {
    let (_temp, db) = fixture();
    create(&db, "Task", "元の件名", &[]);
    assert_eq!(error_json(&run(&db, &["duplicate", "DEMO-99"]), 1)["code"], "not_found");
    json(&run(&db, &["project", "rename", "DEMO", "NEXT", "--yes"]));

    let en = text(&run_human(&db, "en", &["duplicate", "DEMO-1"]));
    assert_eq!(en.trim_end(), "Duplicated NEXT-1 as NEXT-2: 元の件名");
    let ja = text(&run_human(&db, "ja", &["duplicate", "NEXT-1", "--summary", "新しい件名"]));
    assert_eq!(ja.trim_end(), "NEXT-1 を複製して NEXT-3 を作成しました: 新しい件名");
}

#[test]
fn duplicate_rolls_back_issue_labels_and_log_when_link_insertion_fails() {
    let (_temp, db) = fixture();
    create(&db, "Task", "Source", &["--label", "keep"]);
    let before = json(&run(&db, &["log"]));
    let connection = Connection::open(&db).unwrap();
    connection
        .execute_batch("CREATE TRIGGER reject_link BEFORE INSERT ON links BEGIN SELECT RAISE(ABORT, 'test link failure'); END;")
        .unwrap();

    let error = error_json(&run(&db, &["duplicate", "DEMO-1", "--link"]), 3);
    assert!(error["message"].as_str().unwrap().contains("test link failure"));
    assert_eq!(json(&run(&db, &["log"])), before);
    assert_eq!(error_json(&run(&db, &["show", "DEMO-2"]), 1)["code"], "not_found");
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM label_tags", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    connection.execute_batch("DROP TRIGGER reject_link").unwrap();
    let retry = json(&run(&db, &["duplicate", "DEMO-1", "--link"]));
    assert_eq!(retry["key"], "DEMO-2");
    assert_eq!(retry["labels"], json!(["keep"]));
}

#[test]
fn duplicate_with_link_uses_one_log_group_and_verifies_in_the_named_ledger() {
    let remote = Remote::new();
    let machine = Machine::new(&remote);
    for name in ["personal", "work"] {
        machine.init(name, None);
        machine.ok(name, &["project", "create", "DEMO", "--name", "Demo"]);
    }
    machine.ok(
        "personal",
        &["create", "--project", "DEMO", "--type", "Epic", "--summary", "Other ledger"],
    );
    machine.ok("work", &["create", "--project", "DEMO", "--type", "Epic", "--summary", "Parent"]);
    machine.ok(
        "work",
        &["create", "--project", "DEMO", "--type", "Task", "--summary", "Source", "--label", "keep"],
    );
    let before = machine.ok("work", &["log"]);
    let source = machine.ok("work", &["show", "DEMO-2", "--history"]);

    let conflict = error_json(&machine.run(&["duplicate", "work:DEMO-2", "--parent", "personal:DEMO-1"]), 1);
    assert_eq!(conflict["code"], "invalid");
    let copy = json(
        &machine
            .command(&["duplicate", "work:DEMO-2", "--parent", "work:DEMO-1", "--link"])
            .env("RS_TICKETS_NOW", "2026-12-04T00:00:00Z")
            .output()
            .unwrap(),
    );
    assert_eq!(copy["key"], "DEMO-3");
    assert_eq!(copy["parent"], "DEMO-1");
    assert_eq!(copy["labels"], json!(["keep"]));
    assert_eq!(
        copy["links"],
        json!([{"type":"Cloners","direction":"outward","verb":"clones","key":"DEMO-2"}])
    );
    let mut after = machine.ok("work", &["show", "DEMO-2", "--history"]);
    assert_eq!(
        after["links"],
        json!([{"type":"Cloners","direction":"inward","verb":"is cloned by","key":"DEMO-3"}])
    );
    after["links"] = json!([]);
    assert_eq!(after, source);

    let log = machine.ok("work", &["log"]);
    let operations = log["operations"].as_array().unwrap();
    assert_eq!(operations[0]["kind"], "duplicate");
    assert_eq!(operations[0]["summary"], "duplicate DEMO-2 as DEMO-3");
    assert_eq!(&operations[1..], before["operations"].as_array().unwrap());
    let replica_dir = machine.ledger("work").join("ops").join(machine.replica("work"));
    let groups = log_files(&replica_dir)
        .unwrap()
        .into_iter()
        .flat_map(|file| read_log(&file).unwrap())
        .collect::<Vec<_>>();
    let group = groups.last().unwrap();
    assert_eq!(group[0].cmd.as_ref().unwrap().n, 3);
    assert!(matches!(group[0].action, Operation::IssueCreate { .. }));
    assert!(matches!(&group[1].action, Operation::LabelAdd { label } if label == "keep"));
    assert!(matches!(&group[2].action, Operation::LinkAdd { link_type, .. } if link_type == "Cloners"));
    assert!(group.iter().all(|op| op.group == group[0].group && op.target == group[0].target));

    // A qualified parent alone must also select the destination ledger.
    let second = json(&machine.run(&["duplicate", "DEMO-2", "--parent", "work:DEMO-1"]));
    assert_eq!(second["key"], "DEMO-4");
    machine.assert_verified("work");
    assert_eq!(machine.ok("personal", &["list", "--jql", "project = DEMO"])["total"], 1);
}
