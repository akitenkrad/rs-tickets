use std::fs;
use std::path::{Path, PathBuf};

use rs_tickets::i18n::Lang;
use rs_tickets::viz::png::{FontSelectionError, default_font_candidates, select_font};
use tempfile::tempdir;

use super::support::{create_project, json, run, run_at, run_human, toml_string};

fn png_dimensions(path: &std::path::Path) -> (u32, u32) {
    image::image_dimensions(path).unwrap()
}

fn usable_test_font() -> Option<PathBuf> {
    std::env::var_os("RS_TICKETS_TEST_FONT")
        .map(PathBuf::from)
        .into_iter()
        .chain(default_font_candidates())
        .find(|path| fs::read(path).ok().is_some_and(|bytes| skrifa::FontRef::from_index(&bytes, 0).is_ok()))
}

fn configure_font(database: &Path, font: &Path) {
    fs::write(
        database.parent().unwrap().join("config.toml"),
        format!("[render]\nfont = {}\n", toml_string(&font.to_string_lossy())),
    )
    .unwrap();
}

#[test]
fn configured_font_path_wins_over_default_candidates() {
    let configured = Path::new("configured.ttf");
    let candidates = [PathBuf::from("first.ttf"), PathBuf::from("second.ttf")];
    let selected = select_font(
        Some(configured),
        &candidates,
        |_| true,
        |path| Ok::<_, &'static str>(path.as_os_str().as_encoded_bytes().to_vec()),
    )
    .unwrap();

    assert_eq!(selected.path, configured);
    assert_eq!(selected.bytes, b"configured.ttf");
}

#[test]
fn first_existing_and_loadable_default_candidate_wins() {
    let candidates = [
        PathBuf::from("missing.ttf"),
        PathBuf::from("first-existing.ttf"),
        PathBuf::from("second-existing.ttf"),
    ];
    let selected = select_font(
        None,
        &candidates,
        |path| path != Path::new("missing.ttf"),
        |path| Ok::<_, &'static str>(path.as_os_str().as_encoded_bytes().to_vec()),
    )
    .unwrap();

    assert_eq!(selected.path, Path::new("first-existing.ttf"));
}

#[test]
fn no_usable_default_font_reports_every_tried_path() {
    let candidates = [PathBuf::from("missing.ttf"), PathBuf::from("broken.ttf")];
    let error = select_font(
        None,
        &candidates,
        |path| path == Path::new("broken.ttf"),
        |_| Err::<Vec<u8>, _>("invalid font"),
    )
    .unwrap_err();

    assert_eq!(error, FontSelectionError::NoUsableCandidates { tried: candidates.to_vec() });
    let message = error.localized_message(Lang::En);
    assert!(message.contains("missing.ttf"), "{message}");
    assert!(message.contains("broken.ttf"), "{message}");
    assert!(message.contains("[render] font"), "{message}");
}

#[test]
fn unreadable_configured_font_is_an_error_and_does_not_fall_back() {
    let configured = Path::new("unreadable.ttf");
    let candidates = [PathBuf::from("fallback.ttf")];
    let error = select_font(
        Some(configured),
        &candidates,
        |_| true,
        |path| {
            if path == configured {
                Err("permission denied")
            } else {
                Ok(vec![1, 2, 3])
            }
        },
    )
    .unwrap_err();

    assert_eq!(
        error,
        FontSelectionError::ConfiguredFont {
            path: configured.to_owned(),
            reason: "permission denied".to_owned(),
        }
    );
    let message = error.localized_message(Lang::Ja);
    assert!(message.contains("unreadable.ttf"), "{message}");
}

#[test]
fn render_wbs_writes_requested_width_atomically() {
    let Some(font) = usable_test_font() else { return };
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let output = directory.path().join("wbs.png");
    create_project(&db, "MYTASK");
    json(&run(
        &db,
        &[
            "create",
            "--project",
            "MYTASK",
            "--type",
            "Task",
            "--summary",
            "架空の課題",
            "--start",
            "2026-11-20",
            "--due",
            "2026-12-10",
        ],
    ));
    configure_font(&db, &font);

    let result = run_human(
        &db,
        "ja",
        &[
            "render",
            "wbs",
            "--out",
            output.to_str().unwrap(),
            "--jql",
            "project = MYTASK",
            "--from",
            "2026-11-15",
            "--to",
            "2026-12-15",
            "--width",
            "640",
        ],
    );
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(png_dimensions(&output).0, 640);
    assert!(result.stderr.is_empty(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(
        !fs::read_dir(directory.path())
            .unwrap()
            .any(|entry| entry.unwrap().file_name().to_string_lossy().contains(".tmp-"))
    );
}

#[test]
fn render_burndown_writes_a_png_with_requested_width() {
    let Some(font) = usable_test_font() else { return };
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let output = directory.path().join("burndown.png");
    create_project(&db, "MYTASK");
    let task = json(&run_at(
        &db,
        "2026-11-30T03:00:00.000Z",
        &["create", "--project", "MYTASK", "--type", "Task", "--summary", "架空の課題"],
    ));
    let sprint = json(&run_at(
        &db,
        "2026-11-30T03:00:00.000Z",
        &["sprint", "create", "--project", "MYTASK", "--start", "2026-11-30", "--end", "2026-12-06"],
    ));
    let id = sprint["id"].as_i64().unwrap().to_string();
    json(&run_at(
        &db,
        "2026-11-30T04:00:00.000Z",
        &["sprint", "add", &id, task["key"].as_str().unwrap()],
    ));
    configure_font(&db, &font);

    let result = run_human(
        &db,
        "en",
        &["render", "burndown", &id, "--out", output.to_str().unwrap(), "--width", "480"],
    );
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let dimensions = png_dimensions(&output);
    assert_eq!(dimensions.0, 480);
    assert!(dimensions.1 > 100);
}

#[test]
fn render_uses_an_optional_test_font_when_available() {
    let Some(font) = usable_test_font() else { return };
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let output = directory.path().join("font.png");
    create_project(&db, "MYTASK");
    configure_font(&db, &font);
    let result = run_human(
        &db,
        "en",
        &[
            "render",
            "wbs",
            "--out",
            output.to_str().unwrap(),
            "--jql",
            "project = MYTASK",
            "--width",
            "320",
        ],
    );
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(result.stderr.is_empty(), "{}", String::from_utf8_lossy(&result.stderr));
}

#[test]
fn configured_font_failure_is_localized_and_names_the_path() {
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let output = directory.path().join("font-error.png");
    let missing = directory.path().join("missing-font.ttf");
    create_project(&db, "MYTASK");
    configure_font(&db, &missing);

    let result = run_human(
        &db,
        "ja",
        &[
            "render",
            "wbs",
            "--out",
            output.to_str().unwrap(),
            "--jql",
            "project = MYTASK",
            "--width",
            "320",
        ],
    );

    assert_eq!(result.status.code(), Some(1));
    let error = String::from_utf8(result.stderr).unwrap();
    assert!(error.contains(&missing.display().to_string()), "{error}");
    assert!(error.contains("config.toml"), "{error}");
    assert!(!output.exists());
}
