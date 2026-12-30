use std::fs;

use rs_tickets::store::Store;
use tempfile::tempdir;

#[cfg(not(feature = "jira-import"))]
use super::support::error_json;
use super::support::{fetch_demo, json, run};

#[cfg(not(feature = "jira-import"))]
#[test]
fn network_import_phases_remain_available_but_explain_how_to_enable_them() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");

    for arguments in [
        &[
            "import",
            "jira",
            "--site",
            "example.atlassian.net",
            "--project",
            "DEMO",
            "--phase",
            "fetch",
        ][..],
        &["import", "verify", "--site", "example.atlassian.net", "--project", "DEMO"],
    ] {
        let error = error_json(&run(&db, arguments), 1);
        let message = error["message"].as_str().unwrap();
        assert!(message.contains("cargo install rs-tickets --features jira-import"), "{message}");
    }
}

#[test]
fn fixture_conversion_imports_project_issues_comments_links_sprints_dates_and_history() {
    let temp = tempdir().unwrap();
    fs::write(
        temp.path().join("config.toml"),
        "[points]\nsum_children=true\n[[points.rules]]\ntype='Task'\npoints=99\n",
    )
    .unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    fetch_demo(&mut store);
    drop(store);
    let report = json(&run(
        &db,
        &[
            "import",
            "jira",
            "--site",
            "example.atlassian.net",
            "--project",
            "DEMO",
            "--phase",
            "convert",
        ],
    ));
    assert_eq!(report["schema"], "rs-tickets.import-report/v1");
    assert_eq!(report["issue_types"]["Epic"], 2);
    assert_eq!(report["issue_types"]["Task"], 5);
    assert_eq!(report["issue_types"]["Subtask"], 4);
    assert_eq!(report["issue_types"]["Bug"], 1);
    assert_eq!(report["comments"], 2);
    assert_eq!(report["links"], 1);
    assert_eq!(
        report["sprints"]
            .as_object()
            .unwrap()
            .values()
            .map(|value| value.as_u64().unwrap())
            .sum::<u64>(),
        3
    );
    assert_eq!(report["lossy_adf"][0]["issue"], "DEMO-3");
    assert_eq!(
        report["unmapped_priorities"],
        serde_json::json!(["DEMO-4: Critical (appended to project priorities)"])
    );

    let project = json(&run(&db, &["project", "show", "DEMO"]));
    assert_eq!(project["next_seq"], 13);
    assert!(
        project["issue_types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|value| value["name"] == "Subtask")
            .unwrap()["aliases"]
            .as_array()
            .unwrap()
            .iter()
            .any(|value| value == "サブタスク")
    );
    let issue = json(&run(&db, &["show", "DEMO-3", "--comments", "--history"]));
    assert_eq!(issue["created"], "2026-11-10T00:00:00.000Z");
    assert_eq!(issue["updated"], "2026-12-02T03:34:56.789Z");
    assert_eq!(issue["start"], "2026-11-10");
    assert_eq!(issue["story_points"], 3.5);
    assert!(json(&run(&db, &["show", "DEMO-6"]))["story_points"].is_null());
    assert_eq!(issue["links"][0]["direction"], "outward");
    assert_eq!(issue["links"][0]["verb"], "blocks");
    assert_eq!(issue["comments"].as_array().unwrap().len(), 2);
    assert_eq!(issue["note_links"], serde_json::json!(["設計書/Demo"]));
    assert!(
        issue["description"]
            .as_str()
            .unwrap()
            .ends_with("<!-- rs-tickets: imported from Jira; lossy nodes: mention, media -->")
    );
    assert!(
        issue["history"]
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["kind"] == "transitioned" && event["actor"] == "jira")
    );

    let export = temp.path().join("export");
    json(&run(&db, &["export", "--format", "jsonl", "--out", export.to_str().unwrap()]));
    let sprints = fs::read_to_string(export.join("sprints.jsonl")).unwrap();
    assert!(sprints.contains(r#""external_id":"10""#));
    assert!(sprints.contains(r#""end_date":"2026-12-07""#));
    let links = fs::read_to_string(export.join("links.jsonl")).unwrap();
    assert_eq!(links.lines().count(), 1);
    assert!(links.contains(r#""source_key":"DEMO-3","target_key":"DEMO-4""#));
}

#[test]
fn verify_counts_jira_issues_with_post_and_matches_the_converted_database() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    let mut store = Store::open(&db).unwrap();
    fetch_demo(&mut store);
    drop(store);
    run(
        &db,
        &[
            "import",
            "jira",
            "--site",
            "example.atlassian.net",
            "--project",
            "DEMO",
            "--phase",
            "convert",
        ],
    );
    let store = Store::open(&db).unwrap();
    let report = rs_tickets::jira::verify(&store, &super::support::FixtureJiraClient, "DEMO").unwrap();
    assert_eq!(report.jira_total, 12);
    assert_eq!(report.database_total, 12);
    assert_eq!(report.jira_done, 3);
    assert_eq!(report.database_done, 3);
    assert!(report.matches);
}
