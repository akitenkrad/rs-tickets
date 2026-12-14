[English](development.md) | **日本語**

# 開発

## ビルドとテスト

このプロジェクトは Rust edition 2024 を使う単一パッケージです．依存はローカルの Cargo キャッシュから取得できるため，ネットワークに接続せず検査できます．

```sh
cargo build --locked --offline
cargo fmt --check
cargo clippy --all-targets --locked --offline -- -D warnings
cargo clippy --all-targets --locked --offline --no-default-features -- -D warnings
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
| `src/config.rs` | 選択した DB の隣にある `config.toml` を読み，コメントを保って更新する |
| `src/snapshot.rs` | 決定的なダッシュボード用スナップショットを組み立て，原子的に置き換える |
| `src/jira.rs` | 差し替え可能なクライアントで Jira JSON を取得し，`import_raw` をオフライン変換 |
| `src/markdown/` | ADF から Markdown への変換と Obsidian ノートリンクの抽出 |
| `src/archive.rs` | 決定的な JSON Lines の書き出しと復元 |
| `src/backup.rs` | オンラインバックアップ，写し，世代管理 |
| `src/model/` | DB に依存しないドメイン値と検証 |
| `src/query.rs` | 対応する JQL 部分集合の解析と，検証済み AST からバインド SQL への変換 |
| `src/commands/` | CLI 引数から store 操作と出力整形への振り分け |
| `src/output.rs` | 安定した JSON コマンド結果の直列化 |
| `src/doctor.rs` | DB の整合性検査と結果の整形 |
| `src/store/` | DB パスの解決，SQLite の設定，スキーマ移行，トランザクション内の永続化操作 |
| `src/tui/` | TUI の状態・キー処理を，ratatui 描画・エディタ用の端末切り替え・イベントループから分離 |
| `src/viz/` | 暦日の座標計算，3 図の画像版・文字版，端末画像のキャッシュ，PNG 書き出し |
| `tests/all/` | 1 つの結合テスト実行ファイルから CLI と store を検査 |
| `tests/perf/` | 4,000 件で release ビルドの一覧検索時間を計測 |

CI（`.github/workflows/ci.yml`）は，整形と clippy を Linux で，テストを Linux・macOS・Windows で走らせます．Linux はテストのすべての対象（性能テストと doctest を含む）を，既定の機能と全機能の両方で走らせます．macOS はライブラリ・バイナリ・結合テスト（`--lib --bins --test all`）を両方の機能で走らせます．Windows は結合テスト 1 回に約 10 分かかるため，同じ対象を全機能で 1 回だけ走らせます．

CI は push や pull request では動きません．`v*` タグの push で始まるリリースのワークフロー（`.github/workflows/release.yml`）の最初の段として走るほか，Actions タブから手で起動できます．リリースのワークフローは続いて，タグが `Cargo.toml` の版と一致するかを確かめ，Linux（x86_64，aarch64）・macOS（Apple シリコン，Intel）・Windows（x86_64）向けのバイナリをビルドし，SHA-256 の一覧とその版の CHANGELOG の節を添えて GitHub リリースとして公開します．push の前に，`cargo fmt --all -- --check`・clippy・テストを手元で走らせてください．

リリースのタグを付ける前に，`Cargo.lock` の依存を確かめてください．`cargo audit`（`cargo install cargo-audit --locked` で入れます）が脆弱性も yanked の版も報告しないこと，`cargo update --dry-run` で互換性のある更新が出ていないかを見ます．公開するクレートには `Cargo.lock` が入るので，`cargo install rs-tickets --locked` はちょうどこの版でビルドされます．

## 要件の対応: 課題と CLI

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

## テストの対応: 検索言語

検索言語の結合テストは，ローカライズした人向け出力のテストを除き，CLI の JSON 出力を検査します．クエリ値は SQL のバインド変数として検査し，性能テストでは fixture 作成に限って公開 `Store` API を使います．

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

## テストの対応: Jira の取り込み

| ファイル | 観点 | 結合テスト |
|---|---|---|
| `adf.rs` | JavaScript 原典のうち Rust で表せる `adfToText` 18 ケース，`findLossy` 3 ケース，取り込みコメント | `empty_description_is_empty_text` から `find_lossy_tolerates_invalid_inputs`，`imported_markdown_appends_lossy_node_types_in_one_comment_line` |
| `note_links.rs` | URI のデコード，wikilink，重複除去，壊れたエスケープ，5 件の上限 | `clean_note_path_removes_markdown_escapes_and_trailing_punctuation`，`note_links_decode_uris_extract_wikilinks_deduplicate_and_stop_at_five`，`note_links_keep_malformed_percent_encoding_without_panicking` |
| `import_convert.rs` | DEMO の件数，別名，UTC 時刻，スプリント日付，リンク方向，コメント，履歴，ノートリンク，非可逆 ADF | `fixture_conversion_imports_project_issues_comments_links_sprints_dates_and_history` |
| `import_idempotent.rs` | 再変換，ローカル更新の停止，Jira から消えた課題，dry-run のロールバック | `converting_the_same_raw_rows_twice_changes_no_issue_version_timestamp_or_event`，`local_writes_after_import_block_conversion_and_missing_jira_issues_are_only_reported`，`dry_run_reports_conversion_without_writing_any_converted_rows` |
| `import_fields.rs` | カスタムフィールドの自動決定と上書き，曖昧さのエラー，環境変数の認証，`Debug` の伏せ字 | `custom_fields_are_detected_from_real_v3_field_shapes_and_can_be_overridden`，`ambiguous_or_missing_custom_fields_are_invalid_and_list_candidates`，`environment_credentials_take_precedence_and_debug_always_redacts_secrets` |
| `export_restore.rs` | 決定的なバイト列，列・キー順，REAL 値，空でない DB への復元拒否 | `export_restore_export_is_byte_identical_and_preserves_real_values`，`restore_rejects_a_database_with_user_data_without_mutating_it` |
| `backup.rs` | 40 日分の世代管理，所有する名前だけの削除，写し先のスキップ，同日上書き，移行前バックアップ | `backup_writes_database_jsonl_prunes_only_owned_names_and_skips_missing_mirror_parent`，`opening_an_existing_older_database_writes_a_pre_migration_online_backup` |

## テストの対応: スプリント・WBS・図

スプリントと図の結合テストはすべて，一時 DB と固定したローカル日付を使い，CLI の JSON 出力を検査します．

| テストファイル | 観点 | 結合テスト |
|---|---|---|
| `sprint_create.rs` | ISO 週の年またぎと既存の開いたスプリント終了日に基づく既定値，不正日付と逆転日付 | `sprint_create_defaults_follow_local_iso_weeks_and_existing_open_end_dates`，`sprint_create_rejects_invalid_or_reversed_dates_without_writing` |
| `sprint_lifecycle.rs` | 開始条件，active の事前検査，開始日の補完，closed の編集拒否，0 未満にならない `days_left`，一覧順，状態の絞り込み | `sprint_start_prechecks_active_conflicts_and_fills_a_missing_start`，`sprint_days_left_is_clamped_and_closed_sprints_cannot_be_edited`，`sprint_list_orders_states_and_dates_and_filters_repeated_state_options` |
| `sprint_membership.rs` | 階層制約，付け替え，再投入の冪等性，サブタスクによる親の継承，バックログへの移動 | `sprint_membership_reassigns_only_level_zero_and_subtasks_follow_the_parent` |
| `sprint_complete.rs` | future と backlog への持ち越し，完了課題の保持，履歴，closed・自分自身・別プロジェクト・不存在の持ち越し先に対する終了全体の取り消し | `sprint_complete_carries_incomplete_issues_and_keeps_done_issues_in_the_closed_sprint`，`sprint_complete_rolls_back_everything_for_each_invalid_carry_over_target` |
| `sprint_query.rs` | スプリント ID・名前，`openSprints()`，`futureSprints()`，`closedSprints()`，開いたスプリントに基づく `IS EMPTY` | `sprint_queries_use_real_open_future_closed_and_empty_memberships` |
| `burndown.rs` | 所属と遷移イベントから復元するローカル日末5日分 | `burndown_reconstructs_five_local_end_of_day_snapshots_from_membership_and_transitions` |

| 要件 | 結合テスト |
|---|---|
| F-SP-01 | `sprint_create::sprint_create_defaults_follow_local_iso_weeks_and_existing_open_end_dates` |
| F-SP-02 | `sprint_lifecycle::sprint_start_prechecks_active_conflicts_and_fills_a_missing_start` |
| F-SP-03 | `sprint_membership::sprint_membership_reassigns_only_level_zero_and_subtasks_follow_the_parent` |
| F-SP-04 | `sprint_complete::sprint_complete_carries_incomplete_issues_and_keeps_done_issues_in_the_closed_sprint`，`sprint_complete::sprint_complete_rolls_back_everything_for_each_invalid_carry_over_target` |
| F-SP-05 | `sprint_create::sprint_create_rejects_invalid_or_reversed_dates_without_writing`，`sprint_lifecycle::sprint_days_left_is_clamped_and_closed_sprints_cannot_be_edited` |
| F-SP-06 | `burndown::burndown_reconstructs_five_local_end_of_day_snapshots_from_membership_and_transitions` |

## テストの対応: 設定・スナップショット・バックアップ・JSON

自動スナップショットの発火条件は `commands::writes_database` で一度だけ判定します．書き込みコマンドが成功した後，共通の公開入口 `snapshot::write_configured` を呼びます．読み取りコマンドと失敗したコマンドは，この呼び出しへ到達しません．

| テストファイル | 観点 | 結合テスト |
|---|---|---|
| `config.rs` | DB と同じディレクトリからの読み込み，ファイルが無い場合の既定値，snapshot と backup の値，書き戻し時のコメントと未知セクションの保持 | `config_is_loaded_beside_the_selected_database_and_missing_config_uses_defaults`，`config_write_preserves_comments_and_unknown_sections` |
| `snapshot.rs` | create・edit・transition・sprint 変更後の自動出力，読み取り・失敗後の非出力，revision の増加，説明本文を除いた小さい内容，ノート・コメント情報，決定的なバイト列，書き出し失敗を警告だけにすること，一時ファイルの除去，出力先が無い場合の検査，コマンド分類の一元化 | `automatic_snapshot_follows_successful_writes_but_not_reads_or_failures`，`snapshot_content_is_complete_compact_and_byte_deterministic`，`snapshot_write_failure_warns_keeps_json_valid_and_removes_the_temporary_file`，`snapshot_without_an_output_or_configured_path_is_invalid`，`write_command_classification_is_centralized_and_covers_every_command_family` |
| `json_contract.rs` | 中心となる16スキーマと，既存コマンドが出力する追加3スキーマについて，文書から読み取ったキー一覧との一致 | `documented_json_schema_key_lists_match_every_p5_contract` |

自動スナップショットの対象は，成功した `project create/require/unrequire`，`create`，`edit`（ラベル変更を含む），`transition`，`comment`，`link`，`unlink`，status 変更，workflow 変更，`restore`，DB を変更する Jira import phase，sprint create/edit/start/complete/add/remove です．`import jira --phase convert --dry-run` は読み取りとして扱います．

## テストの対応: TUI

TUI の結合テストは，一時 DB 上で `App` を作り，端末に依存しない `Key` を送り，`ratatui::backend::TestBackend` へ描画します．実端末は開きません．エディタのテストでは `HOME` を一時ディレクトリへ差し替え，`EDITOR` から一時スクリプトを取り込み，端末切り替えを何もしない実装へ差し替えます．

| テストファイル | 観点 | 結合テスト |
|---|---|---|
| `tui_list.rs` | 木の字下げと印，期限・固定表示の印，表示幅による切り詰め，既定・設定・明示 JQL，完了切り替え，全て畳む・開く，JQL・文字列検索，エラー，移動，ヘルプ，空一覧，終了 | `list_draws_tree_markers_due_markers_pinned_marker_and_width_safe_summary`，`navigation_open_close_detail_parent_and_all_fold_keys_work`，`default_query_done_toggle_search_jql_text_and_error_are_visible`，`empty_list_and_movement_boundaries_do_not_panic_and_help_closes_with_escape`，`configured_default_query_is_used_and_explicit_query_wins` |
| `tui_detail.rs` | 項目，Markdown の最低限の装飾，コメント，履歴，スクロール，日本語ラベル，一覧への復帰 | `detail_draws_fields_markdown_comments_and_history_in_english`，`detail_uses_japanese_labels_scrolls_and_q_returns_to_list` |
| `tui_actions.rs` | 遷移，日付の検査・編集，作成，説明・コメントのエディタ，`tui` actor，設定済みスナップショット，無変更，一時ファイル除去，楽観ロック競合，再読込 | `status_dates_and_creation_write_as_tui_and_update_snapshot`，`date_dialog_rejects_start_after_due_without_writing`，`description_and_comment_use_editor_arguments_remove_temp_files_and_record_tui_actor`，`unchanged_editor_content_does_not_write`，`optimistic_conflict_reports_reload_message_and_refreshes_issue` |
| `tui_refresh.rs` | 2 秒ごとの最大 event id 検査，強制再読込，外部遷移，選択・開閉の保持 | `periodic_revision_check_reloads_only_after_change_and_preserves_selection_and_expansion`，`r_forces_refresh_and_all_documented_non_modal_keys_are_accepted` |

## P7 のテスト対応

端末の結合テストはすべて，`TestBackend` で文字版を描きます．画素テストは決定的な `tiny-skia` の画素を調べ，PNG のテストは一時ディレクトリの下だけへ書きます．

| テストファイル | 観点 | 結合テスト |
|---|---|---|
| `viz_geometry.rs` | `wbs.test.mjs` の29ケース全て．% の位置は窓左端からの小数の日数に置換 | `parse_day_reads_a_calendar_day_and_rejects_invalid_input` から `span_days_counts_both_ends` |
| `viz_pixels.rs` | 小数の日境界，セル高と一致する行，今日・週末・週境界，期限切れ色，バーンダウンの理想線・実績点，画像キャッシュの再利用，version・今日による無効化，画像無効時の非構築 | `gantt_pixels_keep_fractional_day_edges_and_row_cell_height`，`gantt_pixels_draw_today_weekends_week_boundaries_and_overdue`，`gantt_rows_use_exactly_one_cell_height_each`，`burndown_pixels_include_ideal_endpoints_and_actual_points`，`image_cache_key_reuses_unchanged_issues_and_changes_for_version_or_today`，`graphics_off_never_builds_an_image` |
| `viz_text.rs` | `TestBackend` に描くガント，バーンダウン，3状態の進捗 | `text_gantt_has_bars_points_clipping_and_today`，`text_burndown_uses_actual_points_and_an_ideal_line`，`text_progress_uses_three_segments_and_exact_display_width` |
| `tui_sprint.rs` | 日本語・英語の文字版，切り替え・並べ替え，作成・開始・終了・出し入れ，`tui` actor，スナップショット | `sprint_screen_draws_card_issue_table_and_text_burndown_in_both_languages`，`sprint_create_start_complete_and_membership_use_tui_actor_and_snapshot`，`sprint_brackets_switch_cards_and_o_cycles_sorting` |
| `tui_wbs.rs` | 日本語の文字版，WBS番号，窓の移動・段・全期間・今日，日付書き込み，画面切り替え | `wbs_screen_draws_terminal_headings_numbers_and_text_gantt`，`wbs_moves_zooms_shows_all_and_returns_to_today`，`wbs_date_edit_writes_through_store_with_tui_actor`，`tab_cycles_list_sprint_and_wbs` |
| `render.rs` | 設定・既定フォントの純粋な選択，フォントエラーの英日表示，ホストでフォントを使える場合の WBS・バーンダウン PNG 寸法，同じディレクトリの一時ファイル除去 | `configured_font_path_wins_over_default_candidates`，`first_existing_and_loadable_default_candidate_wins`，`no_usable_default_font_reports_every_tried_path`，`unreadable_configured_font_is_an_error_and_does_not_fall_back`，`configured_font_failure_is_localized_and_names_the_path`，`render_wbs_writes_requested_width_atomically`，`render_burndown_writes_a_png_with_requested_width` |
