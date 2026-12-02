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
| `src/query.rs` | 対応する JQL 部分集合の解析と，検証済み AST からバインド SQL への変換 |
| `src/commands/` | CLI 引数から store 操作と出力整形への振り分け |
| `src/output.rs` | 安定した JSON コマンド結果の直列化 |
| `src/doctor.rs` | DB の整合性検査と結果の整形 |
| `src/store/` | DB パスの解決，SQLite の設定，スキーマ移行，トランザクション内の永続化操作 |
| `tests/all/` | 1 つの結合テスト実行ファイルから CLI と store を検査 |
| `tests/perf/` | 4,000 件で release ビルドの一覧検索時間を計測 |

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

## P2 のテスト対応

P2 の結合テストは，ローカライズした人向け出力のテストを除き，CLI の JSON 出力を検査します．クエリ値は SQL のバインド変数として検査し，性能テストでは fixture 作成に限って公開 `Store` API を使います．

| ファイル | 観点 | 結合テスト |
|---|---|---|
| `query_parse.rs` | 論理文法，括弧，`IN`，`IS EMPTY`，エスケープ，日本語の裸の語，文字位置，バインド値による注入耐性 | `query_parser_accepts_boolean_precedence_parentheses_not_in_empty_escapes_and_japanese_bare_words`，`query_parser_reports_position_found_and_expected_for_each_error_class`，`query_error_positions_count_unicode_characters_not_utf8_bytes`，`query_values_are_bound_and_cannot_change_the_sql_statement` |
| `query_eval.rs` | フィールド，別名，演算子，ラベル集合，相対日付・ローカル日付，本文・コメント検索，空のスプリント，一覧の形，件数制限，アーカイブ | `query_evaluates_scalar_alias_category_hierarchy_parent_and_date_fields`，`labels_equal_in_and_negative_operators_use_set_membership`，`text_search_covers_summary_description_and_comments_case_insensitively`，`empty_sprint_storage_makes_all_sprint_functions_match_nothing`，`invalid_non_ascii_and_non_padded_dates_return_query_errors_without_panicking`，`list_limit_preserves_total_and_list_issue_shape_omits_description`，`archived_issues_are_excluded_unless_explicitly_requested` |
| `query_order.rs` | 日付・優先度の NULL 末尾，昇順・降順，優先度順，ステータス順，キーによる安定順 | `date_and_priority_nulls_sort_last_in_both_directions`，`priority_status_and_key_ties_follow_the_defined_stable_order` |
| `query_compat.rs` | ダッシュボードで使っている 8 本の JQL | `dashboard_jql_queries_all_parse_and_execute` |
| `tree.rs` | エピック・タスク・サブタスク，エピックなしを末尾にする順序，親の補完，`extra` の非計上，グループ集計，最新更新時刻，サブタスク進捗 | `tree_builds_epic_task_subtask_and_puts_no_epic_group_last`，`tree_fetches_missing_parents_as_extra_and_excludes_them_from_every_count`，`tree_stats_match_due_done_nearest_counts_updated_and_ignore_completed_due`，`subtask_progress_rounds_percentage_and_empty_tree_is_safe`，`tree_updated_uses_the_latest_non_extra_descendant` |
| `due_state.rs` | 期限なし・超過・今日・7 日目・8 日目の境界，UTC の日付境界をまたぐローカル日付 | `due_state_covers_none_overdue_today_seven_day_and_eight_day_boundaries`，`due_state_uses_local_calendar_date_when_utc_is_still_previous_day` |
| `stats.rs` | カテゴリ，固定中と期限間近の独立した件数，エピック・完了の除外，JQL 絞り込み | `stats_counts_categories_pinned_and_due_open_independently_without_epics_or_done`，`stats_applies_jql_before_counting` |
| `pick.rs` | キー前方一致・件名部分一致，未完了優先・更新順，件数制限 | `pick_matches_key_prefix_or_summary_and_orders_open_then_recent` |
| `human_output.rs` | 一覧・木・集計・pick の日本語・英語表と期限印 | `human_list_tree_stats_and_pick_use_localized_tables_and_due_marks` |
| `tests/perf/main.rs` | 4,000 件とダッシュボード既定の未完了検索による release 時間 | `list_four_thousand_issues_with_dashboard_query` |
