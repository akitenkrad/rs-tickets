use std::collections::BTreeSet;
use std::process::Command;

use clap::Parser as _;
use tempfile::TempDir;

use rs_tickets::cli::Cli;
use rs_tickets::commands;

use crate::support::{create_project, error_json, json, run, run_human, run_with_stdin, text};

const FORMAT_NAMES: [&str; 5] = ["csv", "json", "jsonl", "toml", "yaml"];

#[test]
fn formats_list_is_available_without_opening_or_creating_a_database() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("must-not-exist.db");

    let value = json(&run(&db, &["import", "formats"]));

    assert_eq!(value["schema"], "rs-tickets.import-formats/v1");
    assert_eq!(
        value["formats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|format| format["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        FORMAT_NAMES
    );
    assert_eq!(value["formats"][0]["extensions"], serde_json::json!([".csv"]));
    assert_eq!(value["formats"][4]["extensions"], serde_json::json!([".yaml", ".yml"]));
    assert_eq!(value["formats"][0]["defaults"], false);
    assert_eq!(value["formats"][1]["defaults"], true);
    assert!(!db.exists(), "import formats created {}", db.display());
}

#[test]
fn format_details_follow_field_definitions_and_are_localized() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("unused.db");

    for name in FORMAT_NAMES {
        let value = json(&run(&db, &["import", "formats", name]));
        assert_eq!(value["schema"], "rs-tickets.import-formats/v1");
        assert_eq!(value["name"], name);
        assert!(!value["example"].as_str().unwrap().is_empty());
        let fields = value["fields"].as_array().unwrap();
        assert_eq!(fields.len(), rs_tickets::import::record::FIELD_DEFINITIONS.len());
        for (actual, definition) in fields.iter().zip(rs_tickets::import::record::FIELD_DEFINITIONS) {
            assert_eq!(actual["name"], definition.name);
            assert_eq!(actual["required"], definition.required);
            assert!(!actual["type"].as_str().unwrap().is_empty());
            assert!(!actual["description"].as_str().unwrap().is_empty());
        }
        let expected_defaults = rs_tickets::import::record::FIELD_DEFINITIONS
            .iter()
            .filter(|field| !matches!(name, "csv" | "jsonl") && field.allowed_in_defaults)
            .map(|field| field.name)
            .collect::<Vec<_>>();
        assert_eq!(
            value["default_keys"]
                .as_array()
                .unwrap()
                .iter()
                .map(|key| key.as_str().unwrap())
                .collect::<Vec<_>>(),
            expected_defaults
        );
    }

    let english = text(&run_human(&db, "en", &["import", "formats", "toml"]));
    assert!(english.contains("Import format: toml"));
    assert!(english.contains("Fields:"));
    assert!(english.contains("Record → file defaults → command arguments"));
    assert!(english.contains("TOML date values and quoted date strings"));
    assert!(english.contains("[[issue]]"));

    let japanese = text(&run_human(&db, "ja", &["import", "formats", "toml"]));
    assert!(japanese.contains("取り込み形式：toml"));
    assert!(japanese.contains("defaults：使える"));
    assert!(japanese.contains("フィールド："));
    assert!(
        japanese.lines().any(|line| line.starts_with("summary") && line.contains("| はい")),
        "{japanese}"
    );
    assert!(
        japanese.lines().any(|line| line.starts_with("type") && line.contains("| いいえ")),
        "{japanese}"
    );
    assert!(!japanese.contains("| 可"));
    assert!(!japanese.contains("| 不可"));
    assert!(japanese.contains("レコード → ファイルの defaults → コマンド引数"));
    assert!(japanese.contains("TOML の日付型と引用した日付文字列"));
    assert!(japanese.contains("[[issue]]"));

    let japanese_csv = text(&run_human(&db, "ja", &["import", "formats", "csv"]));
    assert!(japanese_csv.contains("defaults：使えない（引数を使う）"));
}

#[test]
fn human_format_list_is_localized_and_points_to_details() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("unused.db");

    let english = text(&run_human(&db, "en", &["import", "formats"]));
    for name in FORMAT_NAMES {
        assert!(english.lines().any(|line| line.starts_with(name)), "{english}");
    }
    assert!(english.contains("rs-tickets import formats <FORMAT>"));
    assert!(english.contains("yes"));
    assert!(english.contains("no"));

    let japanese = text(&run_human(&db, "ja", &["import", "formats"]));
    for name in FORMAT_NAMES {
        assert!(japanese.lines().any(|line| line.starts_with(name)), "{japanese}");
    }
    assert!(japanese.contains("rs-tickets import formats <FORMAT>"));
    let csv = japanese.lines().find(|line| line.starts_with("csv")).unwrap();
    let json = japanese.lines().find(|line| line.starts_with("json ")).unwrap();
    assert_eq!(csv.split('|').next_back().unwrap().trim(), "使えない");
    assert_eq!(json.split('|').next_back().unwrap().trim(), "使える");
    assert!(!japanese.contains("不可"));
}

#[test]
fn yml_is_an_alias_and_unknown_format_lists_supported_names() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("unused.db");

    let yaml = json(&run(&db, &["import", "formats", "yaml"]));
    let yml = json(&run(&db, &["import", "formats", "yml"]));
    assert_eq!(yml, yaml);

    let error = error_json(&run(&db, &["import", "formats", "xml"]), 1);
    assert_eq!(error["code"], "invalid");
    let message = error["message"].as_str().unwrap();
    for name in FORMAT_NAMES {
        assert!(message.contains(name), "{message}");
    }
}

#[test]
fn every_documented_example_dry_runs_to_the_same_issue_tree() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "DEMO");
    let mut trees = Vec::new();

    for name in FORMAT_NAMES {
        let details = json(&run(&db, &["import", "formats", name]));
        let example = details["example"].as_str().unwrap();
        let report = json(&run_with_stdin(&db, &["import", "file", "-", "--format", name, "--dry-run"], example));
        assert_eq!(report["created"].as_array().unwrap().len(), 3, "{name}");
        trees.push(
            report["created"]
                .as_array()
                .unwrap()
                .iter()
                .map(|issue| {
                    (
                        issue["key"].as_str().unwrap().to_owned(),
                        issue["type"].as_str().unwrap().to_owned(),
                        issue["parent"].as_str().map(str::to_owned),
                    )
                })
                .collect::<BTreeSet<_>>(),
        );
    }

    assert!(trees.windows(2).all(|pair| pair[0] == pair[1]), "{trees:#?}");
    assert_eq!(
        trees[0],
        BTreeSet::from([
            ("DEMO-1".to_owned(), "Epic".to_owned(), None),
            ("DEMO-2".to_owned(), "Task".to_owned(), Some("DEMO-1".to_owned()),),
            ("DEMO-3".to_owned(), "Task".to_owned(), Some("DEMO-1".to_owned()),),
        ])
    );
}

#[test]
fn formats_is_a_read_command_that_creates_no_numbered_entity() {
    let cli = Cli::try_parse_from(["rs-tickets", "import", "formats"]).unwrap();
    assert!(!commands::writes_database(&cli.command));
    assert!(!commands::creates_numbered_entity(&cli.command));
}

#[test]
fn formats_help_describes_the_optional_format_argument() {
    let output = Command::new(env!("CARGO_BIN_EXE_rs-tickets"))
        .args(["import", "formats", "--help"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let help = String::from_utf8(output.stdout).unwrap();
    assert!(help.contains("FORMAT"));
    assert!(help.contains("csv"));
    assert!(help.contains("yaml"));
}
