use std::collections::BTreeSet;
use std::fs;

use rs_tickets::jira::{ImportReport, VerifyReport};

use crate::support::{error_json, json, run};

struct Contract {
    required: BTreeSet<String>,
    allowed: BTreeSet<String>,
}

fn documented_contracts() -> std::collections::BTreeMap<String, Contract> {
    let text = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/json.md")).unwrap();
    let marker = "| Schema | Top-level keys in serialization order |";
    let start = text.find(marker).expect("docs/json.md must contain the machine-read contract table");
    let mut rows = text[start..].lines().skip(2);
    let mut contracts = std::collections::BTreeMap::new();
    for line in rows.by_ref() {
        if !line.starts_with('|') {
            break;
        }
        let cells = line.split('|').map(str::trim).collect::<Vec<_>>();
        if cells.len() < 4 {
            continue;
        }
        let schema = cells[1].trim_matches('`');
        let entries = cells[2]
            .split(',')
            .map(|key| key.trim().trim_matches('`').to_owned())
            .filter(|key| !key.is_empty())
            .collect::<Vec<_>>();
        let allowed = entries.iter().map(|key| key.trim_end_matches('?').to_owned()).collect();
        let required = entries.iter().filter(|key| !key.ends_with('?')).cloned().collect();
        contracts.insert(schema.to_owned(), Contract { required, allowed });
    }
    contracts
}

fn assert_contract(contracts: &std::collections::BTreeMap<String, Contract>, value: &serde_json::Value) {
    let object = value.as_object().unwrap();
    let schema = object["schema"].as_str().unwrap();
    let actual = object.keys().cloned().collect::<BTreeSet<_>>();
    let contract = &contracts[schema];
    assert!(
        contract.required.is_subset(&actual),
        "schema {schema} is missing documented required keys"
    );
    assert!(actual.is_subset(&contract.allowed), "schema {schema} emitted undocumented keys");
}

#[test]
fn documented_json_schema_key_lists_match_every_p5_contract() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let contracts = documented_contracts();
    let required = [
        "rs-tickets.issue/v1",
        "rs-tickets.list/v1",
        "rs-tickets.tree/v1",
        "rs-tickets.stats/v1",
        "rs-tickets.pick/v1",
        "rs-tickets.transitions/v1",
        "rs-tickets.project/v1",
        "rs-tickets.sprint/v1",
        "rs-tickets.sprints/v1",
        "rs-tickets.burndown/v1",
        "rs-tickets.snapshot/v1",
        "rs-tickets.view/v1",
        "rs-tickets.views/v1",
        "rs-tickets.view-deleted/v1",
        "rs-tickets.import-report/v1",
        "rs-tickets.import-verify/v1",
        "rs-tickets.export/v1",
        "rs-tickets.doctor/v1",
        "rs-tickets.error/v1",
        "rs-tickets.projects/v1",
        "rs-tickets.backup/v1",
        "rs-tickets.sprint-membership/v1",
        "rs-tickets.recur-rule/v1",
        "rs-tickets.recur-rules/v1",
        "rs-tickets.recur-show/v1",
        "rs-tickets.recur-removed/v1",
        "rs-tickets.recur-run/v1",
        "rs-tickets.operations/v1",
        "rs-tickets.undo/v1",
    ];
    for schema in required {
        assert!(contracts.contains_key(schema), "missing documented schema {schema}");
    }

    let project = json(&run(&db, &["project", "create", "MYTASK", "--name", "My tasks"]));
    let projects = json(&run(&db, &["project", "list"]));
    let issue = json(&run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Contract"]));
    let list = json(&run(&db, &["list"]));
    let tree = json(&run(&db, &["list", "--tree"]));
    let stats = json(&run(&db, &["stats"]));
    let pick = json(&run(&db, &["pick", "Contract"]));
    let transitions = json(&run(&db, &["transitions", "MYTASK-1"]));
    let sprint = json(&run(&db, &["sprint", "create", "--project", "MYTASK"]));
    let sprints = json(&run(&db, &["sprint", "list", "--project", "MYTASK"]));
    let burndown = json(&run(&db, &["sprint", "burndown", "1"]));
    let membership = json(&run(&db, &["sprint", "remove", "MYTASK-1"]));
    let operations = json(&run(&db, &["undo", "--list"]));
    let undo = json(&run(&db, &["undo"]));
    let snapshot = json(&run(
        &db,
        &["snapshot", "--out", directory.path().join("snapshot.json").to_str().unwrap()],
    ));
    let view = json(&run(
        &db,
        &["view", "save", "--project", "MYTASK", "contract", "--jql", "priority = High"],
    ));
    let views = json(&run(&db, &["view", "list", "--project", "MYTASK"]));
    let view_deleted = json(&run(&db, &["view", "delete", "--project", "MYTASK", "contract", "--yes"]));
    let export = json(&run(
        &db,
        &["export", "--format", "jsonl", "--out", directory.path().join("export").to_str().unwrap()],
    ));
    let doctor = json(&run(&db, &["doctor"]));
    let backup = json(&run(&db, &["backup", "--dir", directory.path().join("backup").to_str().unwrap()]));
    let error = error_json(&run(&db, &["show", "MISSING-1"]), 1);
    let import = serde_json::to_value(ImportReport::default()).unwrap();
    let verify = serde_json::to_value(VerifyReport {
        schema: "rs-tickets.import-verify/v1",
        project: "MYTASK".to_owned(),
        jira_total: 1,
        database_total: 1,
        jira_done: 0,
        database_done: 0,
        matches: true,
    })
    .unwrap();

    for value in [
        issue,
        list,
        tree,
        stats,
        pick,
        transitions,
        project,
        projects,
        sprint,
        sprints,
        burndown,
        membership,
        operations,
        undo,
        snapshot,
        view,
        views,
        view_deleted,
        import,
        verify,
        export,
        doctor,
        backup,
        error,
    ] {
        assert_contract(&contracts, &value);
    }
}
