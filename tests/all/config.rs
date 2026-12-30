use std::fs;
use std::path::Path;

use rs_tickets::config;

use super::support;

fn ledger_database(data: &std::path::Path, name: &str) -> std::path::PathBuf {
    let root = data.join("stores").join(name);
    fs::create_dir_all(root.join("local")).unwrap();
    fs::write(
        root.join("ledger.toml"),
        format!("ledger_id = \"{name}-id\"\nname = \"{name}\"\nformat = 1\n"),
    )
    .unwrap();
    root.join("local/tickets.db")
}

fn keymap_tuple(config: &config::Config) -> (char, char, char, char, char) {
    let keys = config.tui.keymap();
    (keys.up, keys.down, keys.left, keys.right, keys.transition)
}

#[test]
fn config_is_loaded_beside_the_selected_database_and_missing_config_uses_defaults() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let first_db = first.path().join("tickets.db");
    let second_db = second.path().join("tickets.db");
    fs::write(
        first.path().join("config.toml"),
        "[backup]\nmirrors = [\"/tmp/mirror\"]\n\n[snapshot]\npath = \"/tmp/snapshot.json\"\n",
    )
    .unwrap();

    let loaded = config::load(&first_db).unwrap();
    assert_eq!(loaded.backup.mirrors, ["/tmp/mirror"]);
    assert_eq!(loaded.snapshot.path.as_deref(), Some("/tmp/snapshot.json"));

    let defaults = config::load(&second_db).unwrap();
    assert!(defaults.backup.mirrors.is_empty());
    assert!(defaults.snapshot.path.is_none());
    assert!(defaults.tui.editor.is_none());
    assert!(defaults.render.font.is_none());
    assert_eq!(defaults.create.effective_start().as_str(), "today");
    assert_eq!(defaults.create.effective_due().as_str(), "+7d");
}

#[test]
fn create_date_defaults_parse_format_and_reject_invalid_boundaries() {
    use config::CreateDateDefault;

    assert_eq!(CreateDateDefault::parse_start("today").unwrap().as_str(), "today");
    assert_eq!(CreateDateDefault::parse_start("+0d").unwrap().as_str(), "+0d");
    assert_eq!(CreateDateDefault::parse_due("+0d").unwrap().as_str(), "+0d");
    assert_eq!(CreateDateDefault::parse_start("none").unwrap().as_str(), "none");
    assert_eq!(CreateDateDefault::parse_due("none").unwrap().as_str(), "none");
    for invalid in ["", "0d", "+d", "+-1d", "+1", "Today", "+18446744073709551616d"] {
        assert!(CreateDateDefault::parse_start(invalid).is_err(), "accepted start {invalid:?}");
    }
    assert!(CreateDateDefault::parse_due("today").is_err());
}

#[test]
fn create_config_loads_defaults_templates_and_invalid_strings_without_aborting() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let path = directory.path().join("config.toml");
    fs::write(
        &path,
        "[create]\ndefault_start = \"tomorrow\"\ndefault_due = \"later\"\n\n[create.templates]\nTASK = \"## Background\\n\"\n\"技術 調査\" = \"本文\"\n",
    )
    .unwrap();

    let loaded = config::load(&db).unwrap();
    assert_eq!(loaded.create.effective_start().as_str(), "today");
    assert_eq!(loaded.create.effective_due().as_str(), "+7d");
    assert_eq!(loaded.create.invalid_default_start.as_deref(), Some("tomorrow"));
    assert_eq!(loaded.create.invalid_default_due.as_deref(), Some("later"));
    assert_eq!(loaded.create.template("task"), Some("## Background\n"));
    assert_eq!(loaded.create.template("技術 調査"), Some("本文"));

    for invalid in [
        "create = \"not a table\"\n",
        "[create]\ndefault_start = 1\n",
        "[create]\ndefault_due = false\n",
        "[create]\ntemplates = \"not a table\"\n",
        "[create.templates]\nTASK = 1\n",
    ] {
        fs::write(&path, invalid).unwrap();
        assert!(config::load(&db).is_err(), "accepted invalid create config: {invalid}");
    }
}

#[test]
fn save_does_not_materialize_create_defaults_or_rewrite_invalid_unchanged_values() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let path = directory.path().join("config.toml");
    fs::write(
        &path,
        "# keep\n[create]\ndefault_start = \"tomorrow\" # keep invalid\nunknown = 42\n\n[custom]\nvalue = true\n",
    )
    .unwrap();

    let mut loaded = config::load(&db).unwrap();
    loaded.snapshot.path = Some("snapshot.json".into());
    config::save(&db, &loaded).unwrap();
    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("default_start = \"tomorrow\" # keep invalid"), "{written}");
    assert!(written.contains("unknown = 42"), "{written}");
    assert!(written.contains("[custom]\nvalue = true"), "{written}");

    fs::write(&path, "[tui]\nfooter = \"compact\"\n").unwrap();
    let loaded = config::load(&db).unwrap();
    config::save(&db, &loaded).unwrap();
    let written = fs::read_to_string(path).unwrap();
    assert!(!written.contains("[create]"), "{written}");
}

#[test]
fn ledger_create_settings_resolve_each_item_across_local_shared_and_builtin_layers() {
    let directory = tempfile::tempdir().unwrap();
    let db = ledger_database(directory.path(), "work");
    fs::write(
        directory.path().join("config.toml"),
        "[create]\ndefault_start = \"+2d\"\ndefault_due = \"+9d\"\n\n[create.templates]\nTASK = \"shared task\"\nBUG = \"shared bug\"\n",
    )
    .unwrap();
    fs::write(
        directory.path().join("stores/work/local/config.toml"),
        "[create]\ndefault_start = \"bad\"\ndefault_due = \"none\"\n\n[create.templates]\nTASK = \"\"\nEpic = \"local epic\"\n",
    )
    .unwrap();

    let loaded = config::load(&db).unwrap();
    assert_eq!(loaded.create.effective_start().as_str(), "+2d");
    assert_eq!(loaded.create.start_source(), config::CreateValueSource::Shared);
    assert_eq!(loaded.create.effective_due().as_str(), "none");
    assert_eq!(loaded.create.due_source(), config::CreateValueSource::Ledger);
    assert_eq!(loaded.create.template("TASK"), None, "an empty local template masks the shared template");
    assert_eq!(loaded.create.template_source("task"), config::CreateValueSource::Ledger);
    assert_eq!(loaded.create.template("bug"), Some("shared bug"));
    assert_eq!(loaded.create.template_source("BUG"), config::CreateValueSource::Shared);
    assert_eq!(loaded.create.template("EPIC"), Some("local epic"));
    assert_eq!(loaded.create.invalid_ledger_default_start(), Some("bad"));
}

#[test]
fn saving_an_unrelated_setting_preserves_both_create_layers_and_literal_string_formatting() {
    let directory = tempfile::tempdir().unwrap();
    let db = ledger_database(directory.path(), "work");
    let shared = directory.path().join("config.toml");
    let local = directory.path().join("stores/work/local/config.toml");
    let shared_text = "[create.templates]\nTASK = '''shared\ntext'''\n";
    let local_text = "[create.templates]\nBUG = \"\"\"local\ntext\"\"\"\n";
    fs::write(&shared, shared_text).unwrap();
    fs::write(&local, local_text).unwrap();

    let mut loaded = config::load(&db).unwrap();
    loaded.tui.footer = config::FooterMode::Full;
    config::save(&db, &loaded).unwrap();

    let written_local = fs::read_to_string(&local).unwrap();
    assert!(written_local.contains("BUG = \"\"\"local\ntext\"\"\""), "{written_local}");
    assert!(!written_local.contains("shared\ntext"), "{written_local}");
    let written_shared = fs::read_to_string(&shared).unwrap();
    assert!(written_shared.starts_with(shared_text), "{written_shared}");
    assert!(written_shared.contains("TASK = '''shared\ntext'''"), "{written_shared}");
    assert!(!written_shared.contains("local\ntext"), "{written_shared}");
}

#[test]
fn config_cli_ledger_create_values_override_and_unset_back_to_shared() {
    let directory = tempfile::tempdir().unwrap();
    let db = ledger_database(directory.path(), "work");
    fs::write(directory.path().join("config.toml"), "[create]\ndefault_due = \"+8d\"\n").unwrap();

    let set = support::json(&support::run(&db, &["config", "set", "--ledger", "create.default_due", "none"]));
    assert_eq!(set["value"], "none");
    assert!(Path::new(set["file"].as_str().unwrap()).ends_with("stores/work/local/config.toml"));
    let effective = support::json(&support::run(&db, &["config", "get", "create.default_due"]));
    assert_eq!(effective["value"], "none");
    assert!(Path::new(effective["file"].as_str().unwrap()).ends_with("stores/work/local/config.toml"));

    let masked = support::json(&support::run(&db, &["config", "set", "--ledger", "create.templates.TASK", ""]));
    assert_eq!(masked["value"], "");
    let raw_mask = support::json(&support::run(&db, &["config", "get", "--ledger", "create.templates.task"]));
    assert_eq!(raw_mask["value"], "");
    assert!(Path::new(raw_mask["file"].as_str().unwrap()).ends_with("stores/work/local/config.toml"));

    support::json(&support::run(&db, &["config", "unset", "--ledger", "create.default_due"]));
    let inherited = support::json(&support::run(&db, &["config", "get", "create.default_due"]));
    assert_eq!(inherited["value"], "+8d");
    assert!(inherited["file"].as_str().unwrap().ends_with("config.toml"));
    assert!(!inherited["file"].as_str().unwrap().contains("stores/work/local"));
}

#[test]
fn config_cli_rejects_ledger_for_single_files_and_non_create_settings() {
    let directory = tempfile::tempdir().unwrap();
    let single = directory.path().join("single.db");
    let output = support::run(&single, &["config", "set", "--ledger", "create.default_start", "today"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--ledger"));

    let db = ledger_database(directory.path(), "work");
    let output = support::run(&db, &["config", "set", "--ledger", "tui.footer", "full"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--ledger"));
}

#[test]
fn config_help_documents_create_keys_values_precedence_and_ledger_target() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    for args in [["config", "--help"].as_slice(), ["config", "set", "--help"].as_slice()] {
        let output = support::run(&db, args);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let help = String::from_utf8(output.stdout).unwrap();
        assert!(help.contains("create.default_start"), "{help}");
        assert!(help.contains("create.default_due"), "{help}");
        assert!(help.contains("create.templates.<TYPE>"), "{help}");
        assert!(help.contains("today") && help.contains("+Nd") && help.contains("none"), "{help}");
        assert!(help.contains("ledger") && help.contains("shared") && help.contains("default"), "{help}");
        assert!(help.contains("--ledger"), "{help}");
    }
}

#[test]
fn template_updates_reuse_case_insensitive_keys() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let path = directory.path().join("config.toml");
    fs::write(&path, "[create.templates]\nTask = \"old\"\n").unwrap();

    let mut loaded = config::load(&db).unwrap();
    loaded.create.set_template("TASK", Some("new".into()));
    config::save(&db, &loaded).unwrap();

    let written = fs::read_to_string(path).unwrap();
    assert_eq!(written.matches("Task =").count(), 1, "{written}");
    assert!(!written.contains("TASK ="), "{written}");
    assert_eq!(config::load(&db).unwrap().create.template("task"), Some("new"));
}

#[test]
fn config_cli_handles_create_dates_and_nested_template_keys() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");

    for (key, value) in [("create.default_start", "+2d"), ("create.default_due", "+0d")] {
        let set = support::json(&support::run(&db, &["config", "set", key, value]));
        assert_eq!(set["value"], value);
        assert_eq!(support::json(&support::run(&db, &["config", "get", key]))["value"], value);
    }
    let key = "create.templates.技術 調査";
    assert_eq!(
        support::json(&support::run(&db, &["config", "set", key, "## 背景\n"]))["value"],
        "## 背景\n"
    );
    assert_eq!(
        support::json(&support::run(&db, &["config", "get", "create.templates.技術 調査"]))["value"],
        "## 背景\n"
    );
    support::json(&support::run(&db, &["config", "set", "create.templates.技術 調査", "更新"]));
    let written = fs::read_to_string(directory.path().join("config.toml")).unwrap();
    assert_eq!(written.matches("技術 調査").count(), 1, "{written}");

    support::json(&support::run(&db, &["config", "set", "create.templates.Task", "first"]));
    support::json(&support::run(&db, &["config", "set", "create.templates.TASK", "second"]));
    let loaded = config::load(&db).unwrap();
    assert_eq!(loaded.create.template("task"), Some("second"));
    assert_eq!(loaded.create.templates.keys().filter(|name| name.eq_ignore_ascii_case("task")).count(), 1);

    assert_eq!(
        support::json(&support::run(&db, &["config", "unset", "create.templates.技術 調査"]))["value"],
        serde_json::Value::Null
    );
    assert_eq!(
        support::json(&support::run(&db, &["config", "unset", "create.default_start"]))["value"],
        serde_json::Value::Null
    );

    for (key, value) in [("create.default_start", "tomorrow"), ("create.default_due", "today")] {
        let output = support::run(&db, &["config", "set", key, value]);
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains(key));
    }
}

#[test]
fn config_write_preserves_comments_and_unknown_sections() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let path = directory.path().join("config.toml");
    fs::write(
        &path,
        "# owner note\n[backup]\n# keep mirror note\nmirrors = [\"/tmp/one\"]\n\n[snapshot]\n# keep path note\npath = \"/tmp/old.json\"\n\n[custom]\nkeep = 42\n",
    )
    .unwrap();

    let mut loaded = config::load(&db).unwrap();
    loaded.snapshot.path = Some("/tmp/new.json".to_owned());
    config::save(&db, &loaded).unwrap();

    let written = fs::read_to_string(path).unwrap();
    assert!(written.contains("# owner note"));
    assert!(written.contains("# keep mirror note"));
    assert!(written.contains("# keep path note"));
    assert!(written.contains("[custom]\nkeep = 42"));
    assert!(written.contains("path = \"/tmp/new.json\""));
}

#[test]
fn invalid_config_value_types_are_rejected_instead_of_using_defaults() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let path = directory.path().join("config.toml");

    for invalid in [
        "backup = \"not a table\"\n",
        "[backup]\nmirrors = \"not an array\"\n",
        "[backup]\nmirrors = [1]\n",
        "snapshot = \"not a table\"\n",
        "[snapshot]\npath = 1\n",
        "[render]\nfont = 1\n",
        "[tui]\neditor = 1\n",
    ] {
        fs::write(&path, invalid).unwrap();
        assert!(config::load(&db).is_err(), "accepted invalid config: {invalid}");
    }
}

#[test]
fn editor_write_and_removal_preserve_existing_sections_and_comments() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let path = directory.path().join("config.toml");
    fs::write(
        &path,
        "# owner note\n[backup]\n# backup note\nmirrors = [\"/tmp/one\"]\n\n[snapshot]\n# snapshot note\npath = \"/tmp/snapshot.json\"\n",
    )
    .unwrap();

    let mut loaded = config::load(&db).unwrap();
    loaded.tui.editor = Some("code --wait".to_owned());
    config::save(&db, &loaded).unwrap();
    assert_eq!(config::load(&db).unwrap().tui.editor.as_deref(), Some("code --wait"));

    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# owner note"));
    assert!(written.contains("# backup note"));
    assert!(written.contains("# snapshot note"));
    assert!(written.contains("[backup]"));
    assert!(written.contains("[snapshot]"));

    loaded.tui.editor = None;
    config::save(&db, &loaded).unwrap();
    let written = fs::read_to_string(path).unwrap();
    assert!(!written.contains("editor ="));
    assert!(written.contains("# owner note"));
    assert!(written.contains("# backup note"));
    assert!(written.contains("# snapshot note"));
}

#[test]
fn config_write_round_trips_windows_paths_and_editor_commands() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let windows_path = r"C:\Users\runneradmin\AppData\Local\rs-tickets";
    let mut configured = config::Config::default();
    configured.backup.mirrors = vec![format!(r"{windows_path}\backups")];
    configured.snapshot.path = Some(format!(r"{windows_path}\snapshot.json"));
    configured.tui.editor = Some(r"C:\Program Files\Editor\editor.exe --wait".to_owned());
    configured.render.font = Some(format!(r"{windows_path}\font.ttf"));

    config::save(&db, &configured).unwrap();
    let loaded = config::load(&db).unwrap();

    assert_eq!(loaded.backup.mirrors, configured.backup.mirrors);
    assert_eq!(loaded.snapshot.path, configured.snapshot.path);
    assert_eq!(loaded.tui.editor, configured.tui.editor);
    assert_eq!(loaded.render.font, configured.render.font);
}

#[test]
fn tui_keymap_defaults_to_qwerty_when_layout_and_keys_are_absent() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");

    let loaded = config::load(&db).unwrap();

    assert_eq!(loaded.tui.layout, config::TuiLayout::Qwerty);
    assert_eq!(keymap_tuple(&loaded), ('k', 'j', 'h', 'l', 's'));
}

#[test]
fn tui_keymap_dvorak_layout_uses_the_physical_hjkl_positions() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    fs::write(directory.path().join("config.toml"), "[tui]\nlayout = \"dvorak\"\n").unwrap();

    let loaded = config::load(&db).unwrap();

    assert_eq!(loaded.tui.layout, config::TuiLayout::Dvorak);
    assert_eq!(keymap_tuple(&loaded), ('t', 'h', 'd', 'n', 's'));
}

#[test]
fn each_tui_key_override_replaces_only_its_dvorak_preset_binding() {
    let cases = [
        ("up", ('u', 'h', 'd', 'n', 's')),
        ("down", ('t', 'u', 'd', 'n', 's')),
        ("left", ('t', 'h', 'u', 'n', 's')),
        ("right", ('t', 'h', 'd', 'u', 's')),
        ("transition", ('t', 'h', 'd', 'n', 'u')),
    ];
    for (name, expected) in cases {
        let directory = tempfile::tempdir().unwrap();
        let db = directory.path().join("tickets.db");
        fs::write(
            directory.path().join("config.toml"),
            format!("[tui]\nlayout = \"dvorak\"\n\n[tui.keys]\n{name} = \"u\"\n"),
        )
        .unwrap();

        let loaded = config::load(&db).unwrap();

        assert_eq!(keymap_tuple(&loaded), expected, "override {name}");
    }
}

#[test]
fn invalid_layout_falls_back_to_the_qwerty_keymap() {
    let directory = tempfile::tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    fs::write(directory.path().join("config.toml"), "[tui]\nlayout = \"colemak\"\n").unwrap();

    let loaded = config::load(&db).unwrap();

    assert_eq!(loaded.tui.layout, config::TuiLayout::Qwerty);
    assert_eq!(keymap_tuple(&loaded), ('k', 'j', 'h', 'l', 's'));
}

#[test]
fn invalid_tui_key_values_fall_back_to_the_selected_layout_binding() {
    let invalid_values = ["", " ", ":", "1", "2", "3", "4", "5", "6", "?", "q", "ab", "\\t", "\\n"];
    for value in invalid_values {
        let directory = tempfile::tempdir().unwrap();
        let db = directory.path().join("tickets.db");
        fs::write(
            directory.path().join("config.toml"),
            format!("[tui]\nlayout = \"dvorak\"\n\n[tui.keys]\nup = \"{value}\"\n"),
        )
        .unwrap();

        let loaded = config::load(&db).unwrap();

        assert_eq!(keymap_tuple(&loaded), ('t', 'h', 'd', 'n', 's'), "accepted {value:?}");
    }
}

#[test]
fn duplicate_tui_key_overrides_fall_back_without_leaving_a_duplicate_keymap() {
    let cases = [
        "[tui]\nlayout = \"dvorak\"\n\n[tui.keys]\nup = \"x\"\ndown = \"x\"\n",
        "[tui]\nlayout = \"dvorak\"\n\n[tui.keys]\ntransition = \"t\"\n",
    ];
    for text in cases {
        let directory = tempfile::tempdir().unwrap();
        let db = directory.path().join("tickets.db");
        fs::write(directory.path().join("config.toml"), text).unwrap();

        let loaded = config::load(&db).unwrap();

        assert_eq!(keymap_tuple(&loaded), ('t', 'h', 'd', 'n', 's'), "config:\n{text}");
    }
}

#[test]
fn transition_start_date_resolves_ledger_then_shared_then_off() {
    let directory = tempfile::tempdir().unwrap();
    let db = ledger_database(directory.path(), "work");
    let shared = directory.path().join("config.toml");
    let local = directory.path().join("stores/work/local/config.toml");
    let effective = || config::transition_set_start_date(&db);
    assert_eq!(effective(), (false, config::CreateValueSource::Default));
    fs::write(&shared, "[transition]\nset_start_date = true\n").unwrap();
    assert_eq!(effective(), (true, config::CreateValueSource::Shared));
    fs::write(&local, "[transition]\nset_start_date = false\n").unwrap();
    assert_eq!(effective(), (false, config::CreateValueSource::Ledger));
    fs::write(&local, "[transition]\nset_start_date = \"no\"\n").unwrap();
    assert_eq!(effective(), (true, config::CreateValueSource::Shared));

    // Saving other settings keeps the value of each file.
    let mut loaded = config::load(&db).unwrap();
    loaded.tui.footer = config::FooterMode::Full;
    config::save(&db, &loaded).unwrap();
    assert!(fs::read_to_string(&shared).unwrap().contains("set_start_date = true"));
    assert!(fs::read_to_string(&local).unwrap().contains("set_start_date = \"no\""));
}

#[test]
fn config_cli_reads_and_writes_the_transition_start_date_in_both_layers() {
    let key = "transition.set_start_date";
    let directory = tempfile::tempdir().unwrap();
    let db = ledger_database(directory.path(), "work");
    let config = |args: &[&str]| {
        let mut all = vec!["config"];
        all.extend_from_slice(args);
        let value = support::json(&support::run(&db, &all));
        let local = value["file"]
            .as_str()
            .unwrap()
            .replace('\\', "/")
            .ends_with("stores/work/local/config.toml");
        (value["value"].clone(), local)
    };
    assert_eq!(config(&["get", key]), (serde_json::Value::Null, false));
    assert_eq!(config(&["set", key, "true"]), (true.into(), false));
    assert_eq!(config(&["get", key]), (true.into(), false));
    assert_eq!(config(&["set", "--ledger", key, "false"]), (false.into(), true));
    assert_eq!(config(&["get", key]), (false.into(), true));
    assert_eq!(config(&["unset", "--ledger", key]), (serde_json::Value::Null, true));
    assert_eq!(config(&["get", key]), (true.into(), false));
    assert_eq!(config(&["unset", key]), (serde_json::Value::Null, false));

    let rejected = support::run(&db, &["config", "set", key, "yes"]);
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("true or false"));
    let help = String::from_utf8(support::run(&db, &["config", "--help"]).stdout).unwrap();
    assert!(help.contains(key), "{help}");
}

#[test]
fn ledger_only_unset_can_remove_old_shared_point_suggest_keys() {
    let directory = tempfile::tempdir().unwrap();
    let db = ledger_database(directory.path(), "work");
    let local = db.with_file_name("config.toml");
    for (key, raw, value) in [
        ("command", "['example']", "['example']"),
        ("guide_file", "'example.md'", "example.md"),
        ("guide_heading", "'Example'", "Example"),
    ] {
        let full_key = format!("points.suggest.{key}");
        let contents = format!("[points.suggest]\n{key} = {raw}\n");
        fs::write(&local, &contents).unwrap();
        let set = support::run(&db, &["config", "set", "--ledger", &full_key, value]);
        assert_eq!(set.status.code(), Some(1), "{set:?}");
        let error = String::from_utf8_lossy(&set.stderr);
        assert!(error.contains(&full_key) && error.contains("shared"), "{set:?}");
        assert_eq!(fs::read_to_string(&local).unwrap(), contents);
        let get = support::run(&db, &["config", "get", &full_key]);
        assert_eq!(get.status.code(), Some(1), "{get:?}");
        assert!(String::from_utf8_lossy(&get.stderr).contains("shared"), "{get:?}");
        assert_eq!(
            support::json(&support::run(&db, &["config", "unset", "--ledger", &full_key]))["value"],
            serde_json::Value::Null
        );
    }
    let key = "points.suggest.command";
    fs::write(&local, "[points]\nsuggest = { command = ['old'], external = false }\n").unwrap();
    support::json(&support::run(&db, &["config", "unset", "--ledger", key]));
    assert_eq!(
        support::json(&support::run(&db, &["config", "get", "points.suggest.external"]))["value"],
        false
    );
    let command = "['example', '--json']";
    let set = support::json(&support::run(&db, &["config", "set", key, command]));
    assert_eq!(set["value"], command);
    assert_eq!(Path::new(set["file"].as_str().unwrap()), directory.path().join("config.toml"));
    assert_eq!(support::json(&support::run(&db, &["config", "get", key]))["value"], command);

    let set = support::run(&db, &["config", "set", "--ledger", "points.suggest.model", "--", "-example"]);
    assert_eq!(set.status.code(), Some(1), "{set:?}");
    assert!(String::from_utf8_lossy(&set.stderr).contains("start with"), "{set:?}");
}
