use std::fs;
use std::process::Command;

use tempfile::tempdir;

use super::support::{NOW, create_project};

fn backup(db: &std::path::Path, out: &std::path::Path, now: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rs-tickets"))
        .arg("--db")
        .arg(db)
        .arg("--json")
        .args(["backup", "--dir"])
        .arg(out)
        .env("RS_TICKETS_NOW", now)
        .env("TZ", "Asia/Tokyo")
        .output()
        .unwrap()
}

#[test]
fn backup_writes_database_jsonl_prunes_only_owned_names_and_skips_missing_mirror_parent() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("data/tickets.db");
    let backups = temp.path().join("backups");
    create_project(&db, "DEMO");
    fs::write(
        db.parent().unwrap().join("config.toml"),
        format!("[backup]\nmirrors = [\"{}\"]\n", temp.path().join("not-mounted/mirror").display()),
    )
    .unwrap();
    fs::create_dir_all(&backups).unwrap();
    fs::write(backups.join("keep-me.txt"), "unrelated").unwrap();
    fs::write(backups.join("tickets-not-a-date.db"), "unrelated").unwrap();

    for day in 1..=40 {
        let now = format!("2026-10-{day:02}T03:04:05.678Z");
        // October has only 31 days; continue in November.
        let now = if day <= 31 {
            now
        } else {
            format!("2026-11-{:02}T03:04:05.678Z", day - 31)
        };
        let output = backup(&db, &backups, &now);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["schema"], "rs-tickets.backup/v1");
        assert_eq!(report["skipped_mirrors"].as_array().unwrap().len(), 1);
    }

    assert!(backups.join("keep-me.txt").exists());
    assert!(backups.join("tickets-not-a-date.db").exists());
    assert!(backups.join("tickets-20261109.db").exists());
    assert!(backups.join("jsonl-20261109/manifest.json").exists());
    assert!(!backups.join("tickets-20261015.db").exists());
    assert!(
        backups.join("tickets-20261001.db").exists(),
        "the first retained backup of October is monthly"
    );

    let same_day = backup(&db, &backups, NOW);
    assert!(same_day.status.success());
}

#[test]
fn opening_an_existing_older_database_writes_a_pre_migration_online_backup() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("tickets.db");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute("CREATE TABLE legacy(value TEXT)", [])
        .unwrap();
    let _store = rs_tickets::store::Store::open(&db).unwrap();
    let names = fs::read_dir(temp.path().join("backups"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    assert!(names.iter().any(|name| name.starts_with("pre-migrate-v1-") && name.ends_with(".db")));
}
