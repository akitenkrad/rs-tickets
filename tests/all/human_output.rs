use tempfile::TempDir;

use crate::support::{create_project, json, run, run_human, text};

fn compact_table(value: &str) -> String {
    value
        .lines()
        .map(|line| line.split('|').map(str::trim).collect::<Vec<_>>().join(" | "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn populated_issue() -> (TempDir, std::path::PathBuf) {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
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
            "Import data",
            "--priority",
            "High",
            "--start",
            "2026-12-01",
            "--due",
            "2026-12-31",
            "--points",
            "3.5",
            "--label",
            "alpha",
            "--description",
            "# Details\nMarkdown body",
        ],
    ));
    json(&run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Dependency"]));
    json(&run(&db, &["comment", "MYTASK-1", "--body", "First comment"]));
    json(&run(&db, &["link", "MYTASK-1", "--blocks", "MYTASK-2"]));
    json(&run(&db, &["transition", "MYTASK-1", "Done"]));
    (temp, db)
}

#[test]
fn human_show_renders_english_details_sections_and_local_times() {
    let (_temp, db) = populated_issue();
    let output = text(&run_human(&db, "en", &["show", "MYTASK-1", "--comments", "--history"]));

    for expected in [
        "MYTASK-1  Import data",
        "Type: Task",
        "Status: Done (done)",
        "Priority: High",
        "Start: 2026-12-01",
        "Due: 2026-12-31",
        "Points: 3.5",
        "Labels: alpha",
        "Parent: -",
        "Created:",
        "Updated:",
        "Resolved:",
        "Version: 2",
        "Links:",
        "blocks MYTASK-2",
        "Description:",
        "# Details\nMarkdown body",
        "Comments:",
        "First comment",
        "History:",
        "cli  created",
        "To Do → Done",
    ] {
        assert!(output.contains(expected), "missing {expected:?}:\n{output}");
    }
    // chrono::Local honors TZ on Unix, while Windows always uses the system time zone.
    #[cfg(unix)]
    for expected in [
        "Created: 2026-12-02 12:04",
        "Updated: 2026-12-02 12:04",
        "Resolved: 2026-12-02 12:04",
        "2026-12-02 12:04  First comment",
        "2026-12-02 12:04  cli  created",
    ] {
        assert!(output.contains(expected), "missing {expected:?}:\n{output}");
    }
}

#[test]
fn human_show_renders_japanese_labels_and_values() {
    let (_temp, db) = populated_issue();
    let output = text(&run_human(&db, "ja", &["show", "MYTASK-1", "--comments", "--history"]));

    for expected in [
        "MYTASK-1  Import data",
        "種別: Task",
        "ステータス: Done (done)",
        "優先度: High",
        "開始日: 2026-12-01",
        "期限: 2026-12-31",
        "ポイント: 3.5",
        "ラベル: alpha",
        "親: -",
        "作成:",
        "更新:",
        "解決:",
        "版: 2",
        "リンク:",
        "説明:",
        "コメント:",
        "履歴:",
    ] {
        assert!(output.contains(expected), "missing {expected:?}:\n{output}");
    }
    // chrono::Local honors TZ on Unix, while Windows always uses the system time zone.
    #[cfg(unix)]
    for expected in ["作成: 2026-12-02 12:04", "更新: 2026-12-02 12:04", "解決: 2026-12-02 12:04"] {
        assert!(output.contains(expected), "missing {expected:?}:\n{output}");
    }
}

#[test]
fn human_show_uses_dashes_for_empty_values_and_only_requested_sections() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    json(&run(&db, &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Minimal"]));

    let output = text(&run_human(&db, "en", &["show", "MYTASK-1"]));
    for expected in [
        "Priority: -",
        "Start: -",
        "Due: -",
        "Points: -",
        "Labels: -",
        "Parent: -",
        "Resolved: -",
        "Links:\n  -",
        "Description:\n-",
    ] {
        assert!(output.contains(expected), "missing {expected:?}:\n{output}");
    }
    assert!(!output.contains("Comments:"), "{output}");
    assert!(!output.contains("History:"), "{output}");
}

#[test]
fn human_write_commands_explain_actions_and_no_changes_in_english() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");

    assert_eq!(
        text(&run_human(
            &db,
            "en",
            &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Work"]
        )),
        "Created MYTASK-1: Work\n"
    );
    assert_eq!(
        text(&run_human(&db, "en", &["edit", "MYTASK-1", "--summary", "Updated"])),
        "Updated MYTASK-1: Updated\n"
    );
    assert_eq!(text(&run_human(&db, "en", &["edit", "MYTASK-1", "--summary", "Updated"])), "No changes\n");
    assert_eq!(
        text(&run_human(&db, "en", &["transition", "MYTASK-1", "In Progress"])),
        "MYTASK-1: To Do → In Progress\n"
    );
    assert_eq!(
        text(&run_human(&db, "en", &["comment", "MYTASK-1", "--body", "Note"])),
        "Commented on MYTASK-1\n"
    );
    assert_eq!(
        text(&run_human(
            &db,
            "en",
            &["create", "--project", "MYTASK", "--type", "Task", "--summary", "Other"]
        )),
        "Created MYTASK-2: Other\n"
    );
    assert_eq!(
        text(&run_human(&db, "en", &["link", "MYTASK-1", "--blocks", "MYTASK-2"])),
        "MYTASK-1 blocks MYTASK-2\n"
    );
    assert_eq!(text(&run_human(&db, "en", &["link", "MYTASK-1", "--blocks", "MYTASK-2"])), "No changes\n");
    assert_eq!(
        text(&run_human(&db, "en", &["unlink", "MYTASK-1", "--blocks", "MYTASK-2"])),
        "Removed link: MYTASK-1 blocks MYTASK-2\n"
    );
}

#[test]
fn human_write_commands_explain_actions_and_no_changes_in_japanese() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");

    assert_eq!(
        text(&run_human(
            &db,
            "ja",
            &["create", "--project", "MYTASK", "--type", "Task", "--summary", "作業"]
        )),
        "MYTASK-1 を作成しました: 作業\n"
    );
    assert_eq!(
        text(&run_human(&db, "ja", &["edit", "MYTASK-1", "--summary", "更新"])),
        "MYTASK-1 を更新しました: 更新\n"
    );
    assert_eq!(
        text(&run_human(&db, "ja", &["edit", "MYTASK-1", "--summary", "更新"])),
        "変更はありません\n"
    );
    assert_eq!(
        text(&run_human(&db, "ja", &["transition", "MYTASK-1", "In Progress"])),
        "MYTASK-1: To Do → In Progress\n"
    );
    assert_eq!(
        text(&run_human(&db, "ja", &["comment", "MYTASK-1", "--body", "注記"])),
        "MYTASK-1 にコメントしました\n"
    );
    assert_eq!(
        text(&run_human(
            &db,
            "ja",
            &["create", "--project", "MYTASK", "--type", "Task", "--summary", "相手"]
        )),
        "MYTASK-2 を作成しました: 相手\n"
    );
    assert_eq!(
        text(&run_human(&db, "ja", &["link", "MYTASK-1", "--blocks", "MYTASK-2"])),
        "MYTASK-1 が MYTASK-2 をブロックしました\n"
    );
    assert_eq!(
        text(&run_human(&db, "ja", &["unlink", "MYTASK-1", "--blocks", "MYTASK-2"])),
        "リンクを解除しました: MYTASK-1 が MYTASK-2 をブロック\n"
    );
}

#[test]
fn human_project_configuration_commands_are_single_line_in_both_languages() {
    for (lang, expected) in [
        (
            "en",
            [
                "Required fields",
                "Added status",
                "Pinned status",
                "Unpinned status",
                "Allowed transition",
                "Cleared workflow",
            ],
        ),
        (
            "ja",
            [
                "必須項目",
                "ステータスを追加",
                "固定表示",
                "固定表示を解除",
                "遷移を許可",
                "ワークフローを消去",
            ],
        ),
    ] {
        let temp = TempDir::new().unwrap();
        let db = temp.path().join("tickets.db");
        create_project(&db, "MYTASK");
        let commands = [
            vec!["project", "require", "MYTASK", "--type", "Task", "--field", "due_date", "start_date"],
            vec!["status", "add", "MYTASK", "Review", "--category", "indeterminate"],
            vec!["status", "pin", "MYTASK", "Review"],
            vec!["status", "unpin", "MYTASK", "Review"],
            vec!["workflow", "allow", "MYTASK", "--from", "To Do", "--to", "Review"],
            vec!["workflow", "clear", "MYTASK"],
        ];
        for (args, needle) in commands.iter().zip(expected) {
            let output = text(&run_human(&db, lang, args));
            assert!(output.contains(needle), "{lang} {args:?}: {output}");
            assert_eq!(output.lines().count(), 1, "{lang} {args:?}: {output}");
            assert!(!output.contains("\"schema\""), "{output}");
        }
        let unrequire = text(&run_human(
            &db,
            lang,
            &["project", "unrequire", "MYTASK", "--type", "Task", "--field", "due_date", "start_date"],
        ));
        assert_eq!(unrequire.lines().count(), 1);
        assert!(unrequire.contains(if lang == "en" { "No longer required" } else { "必須項目を解除" }));
    }
}

#[test]
fn human_project_show_renders_english_and_japanese_tables() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
    create_project(&db, "MYTASK");
    json(&run(&db, &["project", "require", "MYTASK", "--type", "Task", "--field", "due_date"]));
    json(&run(
        &db,
        &["status", "add", "MYTASK", "Review", "--category", "indeterminate", "--pinned"],
    ));
    json(&run(
        &db,
        &["workflow", "allow", "MYTASK", "--from", "To Do", "--to", "Review", "--name", "Review it"],
    ));

    let english = text(&run_human(&db, "en", &["project", "show", "MYTASK"]));
    let english_compact = compact_table(&english);
    for expected in [
        "MYTASK  MYTASK",
        "Issue types",
        "Name | Hierarchy | Aliases",
        "Task | 0 | タスク",
        "Statuses",
        "Review | indeterminate | 3 | true",
        "Transitions",
        "To Do | Review | Review it",
        "Required fields",
        "Task | due_date",
    ] {
        assert!(english_compact.contains(expected), "missing {expected:?}:\n{english}");
    }
    let japanese = text(&run_human(&db, "ja", &["project", "show", "MYTASK"]));
    let japanese_compact = compact_table(&japanese);
    for expected in [
        "MYTASK  MYTASK",
        "種別",
        "名前 | 階層 | 別名",
        "Task | 0 | タスク",
        "ステータス",
        "Review | indeterminate | 3 | true",
        "遷移",
        "To Do | Review | Review it",
        "必須項目",
        "Task | due_date",
    ] {
        assert!(japanese_compact.contains(expected), "missing {expected:?}:\n{japanese}");
    }
}

#[test]
fn human_list_tree_stats_and_pick_use_localized_tables_and_due_marks() {
    let temp = TempDir::new().unwrap();
    let db = temp.path().join("tickets.db");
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
            "Today",
            "--due",
            "2026-12-02",
        ],
    ));

    let english = text(&run_human(&db, "en", &["list"]));
    assert!(
        compact_table(&english).contains("Key | Type | Status | Priority | Due | Summary"),
        "{english}"
    );
    assert!(english.contains("* 2026-12-02 today"), "{english}");
    let japanese = text(&run_human(&db, "ja", &["list"]));
    assert!(
        compact_table(&japanese).contains("キー | 種別 | ステータス | 優先度 | 期限 | 件名"),
        "{japanese}"
    );
    assert!(japanese.contains("* 2026-12-02 今日"), "{japanese}");

    let tree = text(&run_human(&db, "ja", &["list", "--tree"]));
    assert!(tree.contains("(エピックなし)"), "{tree}");
    assert!(tree.contains("完了/全体: 0/1"), "{tree}");
    assert!(tree.contains("  MYTASK-1"), "{tree}");

    let stats = text(&run_human(&db, "ja", &["stats"]));
    assert!(compact_table(&stats).contains("カテゴリ | 件数"), "{stats}");
    assert!(compact_table(&stats).contains("期限切れ・今日期限の未完了 | 1"), "{stats}");

    let pick = text(&run_human(&db, "ja", &["pick", "Today"]));
    assert!(compact_table(&pick).contains("キー | 種別 | ステータス | カテゴリ | 件名"), "{pick}");
    assert!(compact_table(&pick).contains("MYTASK-1 | Task | To Do | new | Today"), "{pick}");
}
