use std::fs;
use std::process::Command;

use tempfile::tempdir;

use super::support::{NOW, create_project, set_test_time_zone, toml_string};

fn backup(db: &std::path::Path, out: &std::path::Path, now: &str) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rs-tickets"));
    command
        .arg("--db")
        .arg(db)
        .arg("--json")
        .args(["backup", "--dir"])
        .arg(out)
        .env("RS_TICKETS_NOW", now);
    set_test_time_zone(&mut command);
    command.output().unwrap()
}

#[test]
fn backup_writes_database_jsonl_prunes_only_owned_names_and_skips_missing_mirror_parent() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("data/tickets.db");
    let backups = temp.path().join("backups");
    create_project(&db, "DEMO");
    fs::write(
        db.parent().unwrap().join("config.toml"),
        format!(
            "[backup]\nmirrors = [{}]\n",
            toml_string(&temp.path().join("not-mounted/mirror").display().to_string())
        ),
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

#[test]
fn backup_copies_the_local_files_to_a_mounted_mirror_without_leaving_partials() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("data/tickets.db");
    let backups = temp.path().join("backups");
    let mirror = temp.path().join("share/rs-tickets-backups");
    fs::create_dir_all(mirror.parent().unwrap()).unwrap();
    create_project(&db, "DEMO");
    fs::write(
        db.parent().unwrap().join("config.toml"),
        format!("[backup]\nmirrors = [{}]\n", toml_string(&mirror.display().to_string())),
    )
    .unwrap();

    // Run twice on the same day: the second run replaces the mirror's copies in place.
    for _ in 0..2 {
        let output = backup(&db, &backups, NOW);
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(report["skipped_mirrors"].as_array().unwrap().is_empty());
    }

    assert_eq!(
        fs::read(mirror.join("tickets-20261202.db")).unwrap(),
        fs::read(backups.join("tickets-20261202.db")).unwrap(),
        "the mirror holds a byte copy of the local backup"
    );
    let mut local = fs::read_dir(backups.join("jsonl-20261202"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect::<Vec<_>>();
    local.sort();
    for name in &local {
        assert_eq!(
            fs::read(mirror.join("jsonl-20261202").join(name)).unwrap(),
            fs::read(backups.join("jsonl-20261202").join(name)).unwrap()
        );
    }
    let leftovers = fs::read_dir(&mirror)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with('.') || name.ends_with("-journal"))
        .collect::<Vec<_>>();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}
