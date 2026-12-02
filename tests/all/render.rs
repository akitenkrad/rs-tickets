use std::fs;

use tempfile::tempdir;

use super::support::{create_project, json, run, run_at, run_human};

fn png_dimensions(path: &std::path::Path) -> (u32, u32) {
    image::image_dimensions(path).unwrap()
}

#[test]
fn render_wbs_writes_requested_width_atomically_without_a_font() {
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
    fs::write(
        directory.path().join("config.toml"),
        "[render]\nfont = \"/definitely/missing/font.ttf\"\n",
    )
    .unwrap();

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
    let warning = String::from_utf8(result.stderr).unwrap();
    assert!(warning.contains("警告"), "{warning}");
    assert!(warning.contains("文字なし"), "{warning}");
    assert!(!warning.contains("warning:"), "Japanese output leaked English: {warning}");
    assert!(
        !fs::read_dir(directory.path())
            .unwrap()
            .any(|entry| entry.unwrap().file_name().to_string_lossy().contains(".tmp-"))
    );
}

#[test]
fn render_burndown_writes_a_png_with_requested_width() {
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
    fs::write(
        directory.path().join("config.toml"),
        "[render]\nfont = \"/definitely/missing/font.ttf\"\n",
    )
    .unwrap();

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
    let Some(font) = std::env::var_os("RS_TICKETS_TEST_FONT") else { return };
    if !std::path::Path::new(&font).is_file() {
        return;
    }
    let directory = tempdir().unwrap();
    let db = directory.path().join("tickets.db");
    let output = directory.path().join("font.png");
    create_project(&db, "MYTASK");
    fs::write(
        directory.path().join("config.toml"),
        format!("[render]\nfont = {:?}\n", font.to_string_lossy()),
    )
    .unwrap();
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
