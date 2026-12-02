# 開発

## ビルドとテスト

このプロジェクトは Rust edition 2024 を使う単一パッケージです．依存はローカルの Cargo キャッシュから取得できるため，ネットワークに接続せず検査できます．

```sh
cargo build --locked --offline
cargo fmt --check
cargo clippy --all-targets --locked --offline -- -D warnings
cargo test --locked --offline
```

結合テストは常に一時 DB をアプリケーションへ渡します．`$HOME` 配下の通常の DB は使いません．

## ソース構成

| パス | 役割 |
|---|---|
| `src/main.rs` | CLI の解析，コマンドの振り分け，エラーから終了コードへの変換 |
| `src/cli.rs` | global オプションとサブコマンドの定義 |
| `src/i18n.rs` | 利用者向けの英語と日本語の文言 |
| `src/error.rs` | アプリケーションエラー，安定したコード，終了状態の定義 |
| `src/clock.rs` | アプリケーション時刻とテスト用の固定時刻 |
| `src/model/` | DB に依存しないドメイン値と検証 |
| `src/commands/` | CLI 引数から store 操作と出力整形への振り分け |
| `src/output.rs` | 安定した JSON コマンド結果の直列化 |
| `src/doctor.rs` | DB の整合性検査と結果の整形 |
| `src/store/` | DB パスの解決，SQLite の設定，スキーマ移行，トランザクション内の永続化操作 |
| `tests/all/` | 1 つの結合テスト実行ファイルから CLI と store を検査 |

## P1 要件の対応

次のテストはすべて，一時 DB と固定した `RS_TICKETS_NOW` を使い，CLI を `--json` で起動します．

| 要件 | 結合テスト |
|---|---|
| F-IS-01 | `create::create_allocates_monotonic_keys_defaults_and_created_history`，`required::rejected_create_does_not_consume_the_project_sequence` |
| F-IS-02 | `project::project_create_installs_default_types_aliases_and_statuses`，`create::create_resolves_case_insensitive_alias_and_reads_description_from_stdin` |
| F-IS-03 | `hierarchy::create_rejects_every_invalid_parent_combination`，`hierarchy::edit_allows_same_level_type_change_and_rejects_cross_level_change`，`edit::edit_changes_each_field_labels_description_and_records_history` |
| F-IS-04 | `edit::edit_changes_each_field_labels_description_and_records_history`，`edit::edit_clears_parent_priority_dates_and_story_points`，`labels::labels_add_remove_sort_validate_and_no_op` |
| F-IS-05 | `required::missing_required_fields_are_reported_in_canonical_order`，`required::required_field_cannot_be_cleared_by_edit` |
| F-IS-06 | `dates::create_rejects_impossible_malformed_and_reversed_dates`，`dates::edit_validates_the_complete_resulting_date_pair` |
| F-IS-07 | `comments::comments_are_returned_oldest_first_and_stdin_is_supported` |
| F-IS-08 | `links::all_link_types_expose_direction_and_verbs`，`links::relates_is_symmetric_idempotent_and_unlink_removes_it`，`links::self_link_is_invalid` |
| F-IS-09 | `create::create_allocates_monotonic_keys_defaults_and_created_history`，`edit::edit_changes_each_field_labels_description_and_records_history`，`comments::comments_are_returned_oldest_first_and_stdin_is_supported`，`links::relates_is_symmetric_idempotent_and_unlink_removes_it` |
| F-IS-10 | `edit::optimistic_lock_accepts_match_and_rejects_mismatch_without_mutation`，`transition::transition_enforces_workflow_and_optimistic_lock` |
| F-WF-01 | `project::project_create_installs_default_types_aliases_and_statuses`，`project::project_configuration_commands_cover_require_status_pin_workflow_and_list` |
| F-WF-02 | `project::project_configuration_commands_cover_require_status_pin_workflow_and_list`，`transition::transition_enforces_workflow_and_optimistic_lock` |
| F-WF-03 | `transition::transitions_lists_default_and_configured_candidates` |
| F-WF-04 | `transition::transition_sets_clears_resolved_and_same_status_is_no_op` |
