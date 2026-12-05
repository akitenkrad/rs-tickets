use std::fs;

use rs_tickets::config;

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
