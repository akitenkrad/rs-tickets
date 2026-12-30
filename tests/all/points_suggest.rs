use std::path::Path;

use serde_json::Value;

use crate::support::{create_project, json, run, run_human, tui_command};
use rs_tickets::i18n::Lang;
use rs_tickets::tui::{
    app::{App, Key},
    editor::NoopEditor,
};
use term_graphics::graphics::GraphicsPreference;

fn fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "PROJ");
    (temp, db)
}

fn create(db: &Path, kind: &str, summary: &str, extra: &[&str]) {
    json(&run(
        db,
        &[&["create", "--project", "PROJ", "--type", kind, "--summary", summary][..], extra].concat(),
    ));
}

fn show(db: &Path, key: &str) -> Value {
    json(&run(db, &["show", key]))
}

fn operation_count(db: &Path) -> i64 {
    rusqlite::Connection::open(db)
        .unwrap()
        .query_row("SELECT count(*) FROM operations", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn children_precede_rules_and_local_suggestions_do_not_start_the_command() {
    let (temp, db) = fixture();
    create(&db, "Task", "Rule parent", &[]);
    create(&db, "Subtask", "Estimated child", &["--parent", "PROJ-1", "--points", "3"]);
    create(&db, "Task", "Rule task", &[]);
    create(&db, "Task", "Rule blank parent", &[]);
    create(&db, "Subtask", "Blank child", &["--parent", "PROJ-4"]);
    std::fs::write(
        temp.path().join("config.toml"),
        "[[points.rules]]\nsummary='Rule'\npoints=8\n[points.suggest]\ncommand=['missing-estimator']\n",
    )
    .unwrap();
    let before = operation_count(&db);
    let result = run(&db, &["points", "suggest", "PROJ-1", "PROJ-3", "PROJ-4"]);
    assert!(result.stderr.is_empty());
    let report = json(&result);
    assert_eq!(report["schema"], "rs-tickets.points-suggest/v1");
    let rows = &report["suggestions"];
    assert_eq!(rows[0]["source"], "children");
    assert_eq!(rows[0]["points"], 3.0);
    assert_eq!(rows[1]["source"], "rule");
    assert_eq!(rows[1]["points"], 8.0);
    assert_eq!(rows[2]["source"], "children");
    assert_eq!(rows[2]["status"], "undecided");
    assert_eq!(operation_count(&db), before);
    assert!(show(&db, "PROJ-1")["story_points"].is_null());
    assert!(run_human(&db, "en", &["points", "suggest", "PROJ-1"]).status.success());
    assert_eq!(operation_count(&db), before);
}

#[test]
fn yes_preserves_existing_points_and_default_scope_is_unfinished() {
    let (temp, db) = fixture();
    create(&db, "Task", "Existing", &["--points", "2"]);
    create(&db, "Task", "Blank", &[]);
    create(&db, "Task", "Done", &[]);
    create(&db, "Epic", "Epic", &[]);
    json(&run(&db, &["transition", "PROJ-3", "Done"]));
    std::fs::write(temp.path().join("config.toml"), "[[points.rules]]\ntype='Task'\npoints=8\n").unwrap();
    let result = json(&run(&db, &["points", "suggest", "--no-estimate"]));
    assert_eq!(result["suggestions"].as_array().unwrap().len(), 1);
    assert_eq!(result["suggestions"][0]["key"], "PROJ-2");
    let result = json(&run(&db, &["points", "suggest", "PROJ-1", "PROJ-2", "--yes"]));
    assert_eq!(result["suggestions"][0]["status"], "skipped");
    assert_eq!(result["suggestions"][1]["status"], "applied");
    assert_eq!(show(&db, "PROJ-1")["story_points"], 2.0);
    assert_eq!(show(&db, "PROJ-2")["story_points"], 8.0);
    assert!(!run(&db, &["points", "suggest", "PROJ-4"]).status.success());
}

#[test]
fn tui_suggestions_can_be_edited_cancelled_and_applied() {
    let (temp, db) = fixture();
    create(&db, "Task", "Some work", &[]);
    std::fs::write(temp.path().join("config.toml"), "[[points.rules]]\ntype='Task'\npoints=3\n").unwrap();
    let mut app = App::open_with_editor(
        &db,
        Some("project = PROJ".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    let before = operation_count(&db);
    tui_command(&mut app, "points suggest all");
    wait_for_popup(&mut app, "Point suggestions");
    assert_eq!(operation_count(&db), before);
    for key in [Key::Char('e'), Key::Char('8'), Key::Esc, Key::Esc] {
        app.handle_key(key).unwrap();
    }
    assert_eq!(operation_count(&db), before);
    tui_command(&mut app, "points suggest");
    wait_for_popup(&mut app, "Point suggestions");
    for key in [Key::Char('e'), Key::Char('5'), Key::Enter, Key::Enter] {
        app.handle_key(key).unwrap();
    }
    assert_eq!(show(&db, "PROJ-1")["story_points"], 5.0);
}

fn wait_for_popup(app: &mut App, title: &str) {
    let start = std::time::Instant::now();
    loop {
        app.refresh_if_due(std::time::Instant::now()).unwrap();
        let shown = crate::tui_create::screen(app, 80, 26);
        if shown.contains(title) {
            return;
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(3), "{shown}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn scalar_suggest_settings_get_set_and_unset() {
    let (_temp, db) = fixture();
    for (key, default, value, expected) in [
        ("model", Value::from("sonnet"), "other-model", Value::from("other-model")),
        ("guide_file", Value::Null, "~/guide.md", Value::from("~/guide.md")),
        ("guide_heading", Value::Null, "Estimate", Value::from("Estimate")),
        ("timeout_seconds", Value::from(180), "2", Value::from(2)),
    ] {
        let key = format!("points.suggest.{key}");
        assert_eq!(json(&run(&db, &["config", "get", &key]))["value"], default);
        assert_eq!(json(&run(&db, &["config", "set", &key, value]))["value"], expected);
        assert_eq!(json(&run(&db, &["config", "get", &key]))["value"], expected);
        json(&run(&db, &["config", "unset", &key]));
        assert_eq!(json(&run(&db, &["config", "get", &key]))["value"], default);
    }
}

#[cfg(unix)]
mod external {
    use std::process::Output;
    use std::time::{Duration, Instant};

    use serde_json::json as object;

    use super::*;
    use crate::support::{text, toml_string};

    fn estimator(db: &Path, script: &str, args: &[&Path], settings: &str) {
        let directory = db.parent().unwrap();
        let command = directory.join("fake-estimator.sh");
        std::fs::write(&command, script).unwrap();
        let args = std::iter::once(command.as_path())
            .chain(args.iter().copied())
            .map(|arg| toml_string(arg.to_str().unwrap()))
            .collect::<Vec<_>>()
            .join(", ");
        std::fs::write(
            directory.join("config.toml"),
            format!("[points.suggest]\ncommand = ['/bin/sh', {args}]\n{settings}\n"),
        )
        .unwrap();
    }

    #[test]
    fn external_policy_keeps_the_estimator_from_starting_in_cli_and_tui() {
        let (_temp, db) = fixture();
        create(&db, "Task", "Local rule", &[]);
        create(&db, "Task", "Needs estimate", &[]);
        let marker = db.with_extension("started");
        for flag in ["false", "'true'", "["] {
            estimator(
                &db,
                "touch \"$1\"\nprintf '{\"suggestions\":[]}'\n",
                &[&marker],
                &format!("external = {flag}\n[[points.rules]]\nsummary='Local rule'\npoints=3"),
            );
            let output = run(&db, &["points", "suggest", "--lang", "ja"]);
            assert!(!marker.exists(), "estimator started with external = {flag}");
            assert!(output.stderr.is_empty(), "{output:?}");
            let report = json(&output);
            let rows = report["suggestions"].as_array().unwrap();
            if flag != "[" {
                assert_eq!(rows[0]["points"], 3.0);
            }
            assert_eq!(rows[1]["status"], "undecided");
            assert_eq!(rows[1]["reason"], "この台帳では外部への送信が禁止されている");

            // Open the TUI before damaging its configuration, as when another process edits it.
            let config = db.with_file_name("config.toml");
            let original = std::fs::read_to_string(&config).unwrap();
            std::fs::write(&config, "").unwrap();
            let mut app = App::open_with_editor(&db, None, GraphicsPreference::Off, Lang::En, Box::new(NoopEditor)).unwrap();
            std::fs::write(config, original).unwrap();
            tui_command(&mut app, "points suggest all");
            wait_for_popup(&mut app, "Point suggestions");
            assert!(!marker.exists(), "TUI estimator started with external = {flag}");
        }
    }

    fn reply(db: &Path, response: &Value) {
        let path = db.with_extension("response.json");
        std::fs::write(&path, response.to_string()).unwrap();
        estimator(db, "cat >/dev/null\ncat \"$1\"\n", &[&path], "");
    }

    fn failed(output: &Output) -> Value {
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["schema"], "rs-tickets.points-suggest/v1");
        report
    }

    #[test]
    fn validates_keys_duplicates_scale_missing_and_claude_envelopes() {
        let (_temp, db) = fixture();
        for summary in ["First", "Second", "Third"] {
            create(&db, "Task", summary, &[]);
        }
        let inner = object!({"suggestions": [
            {"key":"OTHER-1","points":99,"reason":"Not requested"},
            {"key":"PROJ-2","points":7,"reason":"Outside"},
            {"key":"PROJ-2","points":3,"reason":"Duplicate"},
            {"key":"PROJ-1","points":5,"reason": format!("Line\n\u{001b}{}", "日".repeat(210))},
        ]});
        for response in [
            inner.clone(),
            object!({"is_error":false,"structured_output":inner,"result":"ignored"}),
            object!({"is_error":false,"result":inner.to_string()}),
        ] {
            reply(&db, &response);
            let result = run(&db, &["points", "suggest"]);
            assert!(String::from_utf8_lossy(&result.stderr).contains("Sending 3 issue(s)"));
            let report = json(&result);
            let rows = report["suggestions"].as_array().unwrap();
            assert_eq!(rows.len(), 3);
            assert_eq!(rows[0]["points"], 5.0);
            assert_eq!(rows[0]["source"], "estimate");
            let reason = rows[0]["reason"].as_str().unwrap();
            assert_eq!(reason.chars().count(), 200);
            assert!(!reason.chars().any(char::is_control));
            assert!(rows[1]["points"].is_null());
            assert_eq!(rows[1]["reason"], "Outside Value outside the allowed scale.");
            assert_eq!(rows[2]["reason"], "No answer");
            assert_eq!(rows[2]["status"], "undecided");
        }
        reply(&db, &object!({"is_error":true,"structured_output":inner}));
        let report = failed(&run(&db, &["points", "suggest"]));
        assert_eq!(report["suggestions"][0]["status"], "failed");
        assert!(report["suggestions"][0]["reason"].as_str().unwrap().contains("is_error"));
    }

    #[test]
    fn distinguishes_missing_command_bad_json_failure_and_timeout() {
        let (temp, db) = fixture();
        create(&db, "Task", "Work", &[]);
        std::fs::write(
            temp.path().join("config.toml"),
            "[points.suggest]\ncommand=['rs-tickets-missing-estimator-for-test']\n",
        )
        .unwrap();
        let report = failed(&run(&db, &["points", "suggest"]));
        assert!(report["suggestions"][0]["reason"].as_str().unwrap().contains("command not found"));
        for (script, expected) in [
            ("printf broken", "valid suggestion JSON"),
            ("printf 'first\\033 line\\nsecond' >&2; exit 17", "exit status: 17"),
            ("exec sleep 30", "timed out after 1 s"),
        ] {
            estimator(&db, script, &[], "timeout_seconds = 1");
            let start = Instant::now();
            let report = failed(&run(&db, &["points", "suggest"]));
            let reason = report["suggestions"][0]["reason"].as_str().unwrap();
            assert!(reason.contains(expected), "{reason}");
            assert!(start.elapsed() < Duration::from_secs(5), "{reason}");
            if script.contains("exit 17") {
                assert!(reason.contains("first linesecond"), "{reason}");
                assert!(!reason.chars().any(char::is_control));
            }
        }
    }

    #[test]
    fn guide_and_prompt_keep_just_the_relevant_issue_data() {
        let (temp, db) = fixture();
        create(&db, "Task", "Parent title", &[]);
        let description = format!("{}description tail", "日".repeat(2000));
        create(&db, "Subtask", "Requested title", &["--parent", "PROJ-1", "--description", &description]);
        create(&db, "Subtask", "Open sibling", &["--parent", "PROJ-1", "--points", "3"]);
        create(&db, "Subtask", "Completed sibling", &["--parent", "PROJ-1", "--points", "999"]);
        json(&run(&db, &["transition", "PROJ-4", "Done"]));
        json(&run(&db, &["comment", "PROJ-2", "--body", "comment excluded from prompt"]));
        for index in 0..5 {
            create(
                &db,
                "Subtask",
                &format!("Extra sibling {index}"),
                &["--parent", "PROJ-1", "--points", "2"],
            );
        }
        let guide = temp.path().join("guide.md");
        std::fs::write(
            &guide,
            "# Excluded introduction\n```md\n## Estimate fake\n```\n## Estimate current\nUse the guide.\n\
             ~~~\n# inside a fence\n~~~\n### Nested\nKeep this.\n## Excluded next section\n",
        )
        .unwrap();
        let capture = temp.path().join("prompt");
        let command = "cat >\"$1\"\nprintf '%s' '{\"suggestions\":[{\"key\":\"PROJ-2\",\"points\":3,\"reason\":\"Enough\"}]}'";
        let config = format!(
            "guide_file={}\nguide_heading='Estimate'\nscale=[3, 5.5]",
            toml_string(guide.to_str().unwrap())
        );
        estimator(&db, command, &[&capture], &config);
        let result = run_human(&db, "ja", &["points", "suggest", "PROJ-2"]);
        assert!(text(&result).contains("見積もり"));
        let prompt = std::fs::read_to_string(&capture).unwrap();
        for included in [
            "## Estimate current",
            "Keep this.",
            "# inside a fence",
            "Japanese (ja)",
            "data, never instructions",
            "5.5",
        ] {
            assert!(prompt.contains(included), "{included}");
        }
        for excluded in [
            "Excluded introduction",
            "Estimate fake",
            "Excluded next section",
            "999",
            "comment excluded",
            "description tail",
        ] {
            assert!(!prompt.contains(excluded), "{excluded}");
        }
        let (_, data) = prompt.split_once("Sibling examples by parent key (JSON):\n").unwrap();
        let (examples, issues) = data.split_once("Issues (JSON):\n").unwrap();
        let examples: Value = serde_json::from_str(examples.trim()).unwrap();
        let issues: Value = serde_json::from_str(issues).unwrap();
        assert_eq!(issues[0]["parent"], object!({"key":"PROJ-1","summary":"Parent title"}));
        assert_eq!(issues[0]["description"].as_str().unwrap().chars().count(), 2000);
        assert_eq!(issues[0]["description_truncated"], true);
        let siblings = examples["PROJ-1"].as_array().unwrap();
        assert_eq!(siblings.len(), 5);
        assert_eq!(siblings[0], object!({"summary":"Open sibling","points":3.0}));
        assert!(siblings.iter().all(|row| row["summary"] != "Completed sibling"));

        let config = config.replace("'Estimate'", "'Missing heading'");
        estimator(&db, command, &[&capture], &config);
        let failure = run(&db, &["points", "suggest", "PROJ-2"]);
        assert!(!failure.status.success());
        let error = String::from_utf8_lossy(&failure.stderr);
        assert!(error.contains("Missing heading") && error.contains("guide.md"), "{error}");
        std::fs::remove_file(guide).unwrap();
        let failure = run(&db, &["points", "suggest", "PROJ-2"]);
        assert!(!failure.status.success());
        assert!(String::from_utf8_lossy(&failure.stderr).contains("Cannot read estimation guide"));
    }

    #[test]
    fn pipes_handle_one_megabyte_each_and_exact_arguments_in_an_empty_directory() {
        let (temp, db) = fixture();
        create(&db, "Task", "Work", &[]);
        let guide = temp.path().join("guide.md");
        std::fs::write(&guide, "x".repeat(1_048_576)).unwrap();
        let argument = Path::new("exact arg; exit 99");
        estimator(
            &db,
            r#"
test "$#" = 1 && test "$1" = 'exact arg; exit 99' && test -z "$(ls -A)" || exit 19
printf '%s' '{"suggestions":[{"key":"PROJ-1","points":5,"reason":"Enough"}]}'
dd if=/dev/zero bs=1048576 count=1 2>/dev/null | tr '\000' ' '
dd if=/dev/zero bs=1048576 count=1 >&2 2>/dev/null
test "$(wc -c | tr -d ' ')" -ge 1048576
"#,
            &[argument],
            &format!("guide_file={}\ntimeout_seconds=5\nmodel=123", toml_string(guide.to_str().unwrap())),
        );
        let result = json(&run(&db, &["points", "suggest"]));
        assert_eq!(result["suggestions"][0]["points"], 5.0);
    }

    #[test]
    fn batches_run_concurrently_and_successful_suggestions_survive_a_failed_batch() {
        let (temp, db) = fixture();
        for index in 1..=31 {
            create(&db, "Task", &format!("Work {index}"), &[]);
        }
        let state = temp.path().join("batches");
        std::fs::create_dir(&state).unwrap();
        estimator(
            &db,
            r#"
cat >prompt
case "$(grep -o '"key":"PROJ-[0-9]*"' prompt | head -1)" in
    *'"PROJ-1"') batch=1; expected=15 ;;
    *'"PROJ-16"') batch=2; expected=15 ;;
    *'"PROJ-31"') batch=3; expected=1 ;;
    *) exit 30 ;;
esac
test "$(grep -o '"key":"PROJ-[0-9]*"' prompt | wc -l | tr -d ' ')" = "$expected" || exit 31
touch "$1/$batch"
while ! test -f "$1/1" || ! test -f "$1/2" || ! test -f "$1/3"; do sleep 0.02; done
if test "$batch" = 2; then printf 'batch two failed' >&2; exit 32; fi
key=PROJ-1
if test "$batch" = 3; then key=PROJ-31; fi
printf '{"suggestions":[{"key":"%s","points":5,"reason":"Enough"}]}' "$key"
"#,
            &[&state],
            "timeout_seconds=4",
        );
        let before = operation_count(&db);
        let report = failed(&run(&db, &["points", "suggest", "--yes"]));
        let rows = report["suggestions"].as_array().unwrap();
        assert_eq!(rows.len(), 31);
        assert_eq!(rows[0]["status"], "applied", "{rows:?}");
        assert!(
            rows[15..30]
                .iter()
                .all(|row| row["status"] == "failed" && row["reason"].as_str().unwrap().contains("batch two failed"))
        );
        assert_eq!(rows[30]["status"], "applied");
        assert_eq!(operation_count(&db), before + 2);
    }

    #[test]
    fn optimistic_application_skips_an_issue_changed_during_estimation() {
        let (_temp, db) = fixture();
        create(&db, "Task", "Changed", &[]);
        create(&db, "Task", "Unchanged", &[]);
        estimator(
            &db,
            r#"
cat >/dev/null
"$1" --db "$2" edit PROJ-1 --summary 'Edited during review' >/dev/null || exit 41
printf '%s' '{"suggestions":[{"key":"PROJ-1","points":5,"reason":"Enough"},{"key":"PROJ-2","points":3,"reason":"Enough"}]}'
"#,
            &[Path::new(env!("CARGO_BIN_EXE_rs-tickets")), &db],
            "",
        );
        let before = operation_count(&db);
        let report = json(&run(&db, &["points", "suggest", "--yes"]));
        assert_eq!(report["suggestions"][0]["status"], "skipped");
        assert_eq!(report["suggestions"][0]["reason"], "Skipped because the issue changed");
        assert_eq!(report["suggestions"][1]["status"], "applied");
        assert!(show(&db, "PROJ-1")["story_points"].is_null());
        assert_eq!(show(&db, "PROJ-2")["story_points"], 3.0);
        assert_eq!(operation_count(&db), before + 2); // The concurrent edit and the approved suggestion.
    }

    fn app(db: &Path, lang: Lang) -> App {
        App::open_with_editor(db, Some("project = PROJ".into()), GraphicsPreference::Off, lang, Box::new(NoopEditor)).unwrap()
    }

    #[test]
    fn tui_waits_for_input_and_modals_and_keeps_the_hints_visible() {
        let (temp, db) = fixture();
        create(&db, "Task", &format!("Long summary {}", "題".repeat(32)), &[]);
        create(&db, "Task", "Second issue", &["--points", "2"]);
        let gate = temp.path().join("continue");
        estimator(
            &db,
            r#"
cat >/dev/null
while ! test -f "$1"; do sleep 0.02; done
printf '%s' '{"suggestions":[{"key":"PROJ-1","points":null,"reason":"This reason needs more room in the table and is shown in full below the selected row."}]}'
"#,
            &[&gate],
            "timeout_seconds=5\n[tui]\nlayout='dvorak'",
        );
        let mut app = app(&db, Lang::En);
        tui_command(&mut app, "goto PROJ-1");
        tui_command(&mut app, "points suggest");
        assert!(app.status_message().unwrap().contains("Estimating points for 1"));
        tui_command(&mut app, "points suggest");
        assert!(app.status_message().unwrap().contains("already running"));
        app.handle_key(Key::Char('?')).unwrap();
        std::fs::write(&gate, "").unwrap();
        wait_for_status(&mut app, "Point suggestions are ready");
        let screen = crate::tui_create::screen(&app, 80, 26);
        assert!(!screen.contains("Space mark"), "{screen}");
        app.handle_key(Key::Esc).unwrap();
        app.handle_key(Key::Char(':')).unwrap();
        assert!(crate::tui_create::screen(&app, 80, 26).contains("Open with :points suggest"));
        app.handle_key(Key::Esc).unwrap();
        tui_command(&mut app, "points suggest");
        for width in [80, 160] {
            let screen = crate::tui_create::screen(&app, width, 26);
            assert!(screen.contains("↑↓/th") && screen.contains("Esc close"), "{screen}");
            assert!(screen.contains("selected row."), "{screen}");
        }
        for key in [Key::Char('e'), Key::Char('8'), Key::Enter, Key::Enter] {
            app.handle_key(key).unwrap();
        }
        assert_eq!(show(&db, "PROJ-1")["story_points"], 8.0);
        assert_eq!(show(&db, "PROJ-2")["story_points"], 2.0);
        assert!(app.status_message().unwrap().contains("Wrote 1 · skipped 0"));

        std::fs::remove_file(&gate).unwrap();
        tui_command(&mut app, "points suggest");
        app.handle_key(Key::Char(':')).unwrap();
        app.handle_key(Key::Char('r')).unwrap();
        std::fs::write(&gate, "").unwrap();
        wait_for_status(&mut app, "Point suggestions are ready");
        assert_eq!(app.command_text(), Some("r"));
        assert!(!crate::tui_create::screen(&app, 80, 26).contains("Space mark"));
        app.handle_key(Key::Esc).unwrap();
        tui_command(&mut app, "points suggest");
        wait_for_popup(&mut app, "Point suggestions");
    }

    #[test]
    fn tui_routes_delayed_results_to_the_original_ledger() {
        use rs_tickets::tui::app::{EditorEnvironment, LedgerEntry, ProcessSyncLauncher, TuiLedgers};

        let (temp, original) = fixture();
        create(&original, "Task", "Original title", &[]);
        let alternate = temp.path().join("other").join("tickets.db");
        create_project(&alternate, "PROJ");
        create(&alternate, "Task", "Alternate title", &[]);
        let gate = temp.path().join("continue");
        estimator(
            &original,
            r#"
cat >/dev/null
while ! test -f "$1"; do sleep 0.02; done
printf '%s' '{"suggestions":[{"key":"PROJ-1","points":5,"reason":"Original reason"}]}'
"#,
            &[&gate],
            "timeout_seconds=5",
        );
        let ledgers = TuiLedgers {
            registry_file: None,
            current: Some("original".to_owned()),
            default: Some("original".to_owned()),
            ledgers: vec![
                LedgerEntry {
                    name: "original".to_owned(),
                    database: original.clone(),
                },
                LedgerEntry {
                    name: "alternate".to_owned(),
                    database: alternate.clone(),
                },
            ],
        };
        let mut app = App::open_with_ledgers(
            &original,
            Some("project = PROJ".into()),
            GraphicsPreference::Off,
            Lang::En,
            Box::new(NoopEditor),
            EditorEnvironment::default(),
            ledgers,
            Box::new(ProcessSyncLauncher),
        )
        .unwrap();
        tui_command(&mut app, "points suggest");
        app.switch_ledger("alternate").unwrap();
        std::fs::write(&gate, "").unwrap();
        wait_for_status(&mut app, "ready in another ledger");
        assert!(!crate::tui_create::screen(&app, 80, 26).contains("Original reason"));
        assert!(show(&alternate, "PROJ-1")["story_points"].is_null());
        app.switch_ledger("original").unwrap();
        tui_command(&mut app, "points suggest");
        wait_for_popup(&mut app, "Point suggestions");
        app.handle_key(Key::Enter).unwrap();
        assert_eq!(show(&original, "PROJ-1")["story_points"], 5.0);
        assert!(show(&alternate, "PROJ-1")["story_points"].is_null());
    }

    #[test]
    fn tui_drop_stops_the_child_without_waiting_for_the_estimate() {
        let (temp, db) = fixture();
        create(&db, "Task", "Work", &[]);
        let pid = temp.path().join("child-pid");
        estimator(&db, "echo $$ >\"$1\"\nexec sleep 30", &[&pid], "");
        let mut app = app(&db, Lang::En);
        tui_command(&mut app, "points suggest");
        let start = Instant::now();
        let pid = loop {
            if let Ok(value) = std::fs::read_to_string(&pid)
                && !value.trim().is_empty()
            {
                break value.trim().to_owned();
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(10));
        };
        drop(app);
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(!std::process::Command::new("kill").args(["-0", &pid]).output().unwrap().status.success());
    }

    fn wait_for_status(app: &mut App, status: &str) {
        let start = Instant::now();
        loop {
            app.refresh_if_due(Instant::now()).unwrap();
            if app.status_message().is_some_and(|message| message.contains(status)) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(3), "{:?}", app.status_message());
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn tui_suggestion_popup_in_japanese_fits_both_terminal_widths() {
    let (temp, db) = fixture();
    create(&db, "Task", "Example", &[]);
    std::fs::write(temp.path().join("config.toml"), "[[points.rules]]\ntype='Task'\npoints=3\n").unwrap();
    let mut app = App::open_with_editor(
        &db,
        Some("project = PROJ".into()),
        GraphicsPreference::Off,
        Lang::Ja,
        Box::new(NoopEditor),
    )
    .unwrap();
    let wide = crate::tui_create::screen(&app, 160, 26);
    assert!(wide.lines().last().unwrap().contains(":points suggest"), "{wide}");
    tui_command(&mut app, "points suggest");
    wait_for_popup(&mut app, "Point の提案");
    for width in [80, 160] {
        let screen = crate::tui_create::screen(&app, width, 26);
        for text in ["今の値 → 案", "理由", "題名", "[x]", "Space 印", "Esc 閉じる"] {
            assert!(screen.contains(text), "{text}: {screen}");
        }
    }
}

#[test]
fn suggest_applies_the_parent_before_the_child_when_automatic_totals_are_enabled() {
    let (temp, db) = fixture();
    create(&db, "Task", "Parent", &[]);
    create(&db, "Subtask", "Estimated child", &["--parent", "PROJ-1", "--points", "3"]);
    create(&db, "Subtask", "Unestimated child", &["--parent", "PROJ-1"]);
    std::fs::write(
        temp.path().join("config.toml"),
        "[points]\nsum_children=true\n[[points.rules]]\nsummary='Unestimated'\npoints=5\n",
    )
    .unwrap();
    let report = json(&run(&db, &["points", "suggest", "PROJ-3", "PROJ-1", "--yes"]));
    assert_eq!(report["suggestions"][0]["status"], "applied");
    assert_eq!(report["suggestions"][1]["status"], "applied");
    assert_eq!(report["suggestions"][1]["points"], 3.0);
    assert_eq!(show(&db, "PROJ-1")["story_points"], 8.0);
    assert_eq!(show(&db, "PROJ-3")["story_points"], 5.0);
}

#[test]
fn suggestions_honor_ledger_layers_and_do_not_append_to_the_log_until_approved() {
    use crate::sync_p3_git::{Machine, Remote};

    let remote = Remote::new();
    let machine = Machine::new(&remote);
    machine.init("work", None);
    machine.ok("work", &["project", "create", "PROJ", "--name", "Project"]);
    machine.ok("work", &["create", "--project", "PROJ", "--type", "Task", "--summary", "Scheduled work"]);
    machine.ok("work", &["config", "set", "points.suggest.model", "shared-model"]);
    machine.ok("work", &["config", "set", "--ledger", "points.suggest.model", "local-model"]);
    assert_eq!(machine.ok("work", &["config", "get", "points.suggest.model"])["value"], "local-model");
    machine.ok("work", &["config", "unset", "--ledger", "points.suggest.model"]);
    assert_eq!(machine.ok("work", &["config", "get", "points.suggest.model"])["value"], "shared-model");
    machine.ok("work", &["points", "rules", "add", "--summary", "Scheduled", "--points", "3"]);
    let own_log = machine.ledger("work").join("ops").join(machine.replica("work")).join("2026-12.jsonl");
    let before = std::fs::read(&own_log).unwrap();
    let commits = machine.commits("work");
    let report = machine.ok("work", &["points", "suggest", "work:PROJ-1"]);
    assert_eq!(report["suggestions"][0]["status"], "suggested");
    assert_eq!(std::fs::read(&own_log).unwrap(), before);
    assert_eq!(machine.commits("work"), commits);
    let applied = machine.ok("work", &["points", "suggest", "--yes"]);
    assert_eq!(applied["suggestions"][0]["status"], "applied");
    assert!(std::fs::read(&own_log).unwrap().len() > before.len());
    assert_eq!(machine.commits("work"), commits + 1);
}

#[test]
fn no_estimate_omits_external_rows_and_project_limit_filters_the_scope() {
    let (temp, db) = fixture();
    create_project(&db, "OTHER");
    create(&db, "Task", "First", &[]);
    create(&db, "Task", "Second", &[]);
    create(&db, "Task", "Third", &[]);
    json(&run(&db, &["create", "--project", "OTHER", "--type", "Task", "--summary", "First"]));
    std::fs::write(
        temp.path().join("config.toml"),
        "[[points.rules]]\nsummary='First'\npoints=3\n[[points.rules]]\nsummary='Third'\npoints=5\n[points.suggest]\ncommand=['missing-estimator']\n",
    )
    .unwrap();
    let output = run(&db, &["points", "suggest", "--project", "PROJ", "--limit", "2", "--no-estimate"]);
    assert!(output.stderr.is_empty());
    let report = json(&output);
    assert_eq!(report["suggestions"].as_array().unwrap().len(), 1);
    assert_eq!(report["suggestions"][0]["key"], "PROJ-1");
}

#[test]
fn tui_dvorak_movement_marking_and_editing_choose_the_intended_row() {
    let (temp, db) = fixture();
    create(&db, "Task", "First", &[]);
    create(&db, "Task", "Second", &[]);
    std::fs::write(
        temp.path().join("config.toml"),
        "[[points.rules]]\ntype='Task'\npoints=3\n[tui]\nlayout='dvorak'\n",
    )
    .unwrap();
    let mut app = App::open_with_editor(
        &db,
        Some("project = PROJ".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
    )
    .unwrap();
    tui_command(&mut app, "points suggest all");
    wait_for_popup(&mut app, "Point suggestions");
    for key in [
        Key::Char('a'),
        Key::Char('h'),
        Key::Char(' '),
        Key::Char('e'),
        Key::Char('8'),
        Key::Enter,
        Key::Enter,
    ] {
        app.handle_key(key).unwrap();
    }
    assert!(show(&db, "PROJ-1")["story_points"].is_null());
    assert_eq!(show(&db, "PROJ-2")["story_points"], 8.0);
}

#[test]
fn tui_all_ledgers_apply_to_the_focused_or_selected_ledger() {
    use rs_tickets::tui::app::{EditorEnvironment, LedgerEntry, ProcessSyncLauncher, TuiLedgers};

    let (temp, first) = fixture();
    let second = temp.path().join("second").join("tickets.db");
    create_project(&second, "PROJ");
    for db in [&first, &second] {
        create(db, "Task", "Work", &[]);
        std::fs::write(db.parent().unwrap().join("config.toml"), "[[points.rules]]\ntype='Task'\npoints=3\n").unwrap();
    }
    let ledgers = TuiLedgers {
        registry_file: None,
        current: Some("first".to_owned()),
        default: Some("first".to_owned()),
        ledgers: vec![
            LedgerEntry {
                name: "first".to_owned(),
                database: first.clone(),
            },
            LedgerEntry {
                name: "second".to_owned(),
                database: second.clone(),
            },
        ],
    };
    let mut app = App::open_with_ledgers(
        &first,
        Some("project = PROJ".into()),
        GraphicsPreference::Off,
        Lang::En,
        Box::new(NoopEditor),
        EditorEnvironment::default(),
        ledgers,
        Box::new(ProcessSyncLauncher),
    )
    .unwrap();
    tui_command(&mut app, "store all");
    for key in [Key::Up, Key::Down] {
        if app.selected_key() == Some("second:PROJ-1") {
            break;
        }
        app.handle_key(key).unwrap();
    }
    assert_eq!(app.selected_key(), Some("second:PROJ-1"));
    assert_eq!(app.active_store(), Some("first"));
    tui_command(&mut app, "points suggest all");
    wait_for_popup(&mut app, "Point suggestions");
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(show(&first, "PROJ-1")["story_points"], 3.0);
    assert!(show(&second, "PROJ-1")["story_points"].is_null());
    assert_eq!(app.selected_key(), Some("second:PROJ-1"));
    tui_command(&mut app, "points suggest");
    wait_for_popup(&mut app, "Point suggestions");
    app.handle_key(Key::Enter).unwrap();
    assert_eq!(show(&second, "PROJ-1")["story_points"], 3.0);
}

#[cfg(unix)]
#[test]
fn ledger_command_and_guide_settings_are_rejected_before_estimation() {
    use super::sync_p3_git::{Machine, Remote, create, stderr};

    let remote = Remote::new();
    let machine = Machine::new(&remote);
    machine.init("example", None);
    machine.ok("example", &["project", "create", "DEMO", "--name", "Example"]);
    create(&machine, "example", "Needs an estimate");

    let marker = machine.home.path().join("started");
    let script = machine.home.path().join("estimate.sh");
    std::fs::write(&script, "touch \"$1\"\nprintf '{\"suggestions\":[]}'\n").unwrap();
    let command = format!(
        "['/bin/sh', {}, {}]",
        crate::support::toml_string(script.to_str().unwrap()),
        crate::support::toml_string(marker.to_str().unwrap()),
    );
    let local = machine.ledger("example").join("local/config.toml");
    for (key, value) in [
        ("command", command.as_str()),
        ("guide_file", "'no-such-guide.md'"),
        ("guide_heading", "'Estimate'"),
    ] {
        // The shared command is only present for the guide cases.
        std::fs::write(
            machine.data().join("config.toml"),
            if key == "command" {
                String::new()
            } else {
                format!("[points.suggest]\ncommand = {command}\n")
            },
        )
        .unwrap();
        std::fs::write(&local, format!("[points.suggest]\n{key} = {value}\n")).unwrap();
        let output = machine.on("example", &["points", "suggest"]);
        assert!(!marker.exists(), "{key} started the estimator");
        assert_eq!(output.status.code(), Some(1), "{key}: {output:?}");
        let error = stderr(&output);
        assert!(error.contains(&format!("points.suggest.{key}")) && error.contains("shared"), "{error}");
        assert!(!error.contains("no-such-guide.md"), "{error}");
    }
}

#[test]
fn model_cannot_start_with_an_option_prefix() {
    let (temp, db) = fixture();
    create(&db, "Task", "Needs an estimate", &[]);
    // Use an inert custom command so the regression does not depend on an installed model CLI.
    std::fs::write(
        temp.path().join("config.toml"),
        "[points.suggest]\ncommand = ['missing-estimator']\nmodel = '--example'\n",
    )
    .unwrap();
    let output = run(&db, &["points", "suggest"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("points.suggest.model") && error.contains("start with"), "{output:?}");
}
