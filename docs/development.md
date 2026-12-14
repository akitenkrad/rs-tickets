**English** | [日本語](development.ja.md)

# Development

## Build and test

The project is a single Rust package using edition 2024. Its dependencies are available from the local Cargo cache, so development checks can run without network access.

```sh
cargo build --locked --offline
cargo fmt --check
cargo clippy --all-targets --locked --offline -- -D warnings
cargo clippy --all-targets --locked --offline --no-default-features -- -D warnings
cargo test --locked --offline
```

Integration tests always point the application at a temporary database. They never use the normal database under `$HOME`.

## Source layout

| Path | Responsibility |
|---|---|
| `src/main.rs` | Parse the CLI, dispatch commands, and map errors to exit codes |
| `src/cli.rs` | Define global options and subcommands |
| `src/i18n.rs` | Hold English and Japanese user-facing messages |
| `src/error.rs` | Define application errors, stable codes, and exit statuses |
| `src/clock.rs` | Provide application time and the deterministic test override |
| `src/config.rs` | Read and comment-preservingly update `config.toml` beside the selected database |
| `src/snapshot.rs` | Build deterministic dashboard snapshots and replace files atomically |
| `src/jira.rs` | Fetch Jira JSON through a replaceable client and convert `import_raw` offline |
| `src/markdown/` | Convert ADF to Markdown and extract Obsidian note links |
| `src/archive.rs` | Write and restore deterministic JSON Lines exports |
| `src/backup.rs` | Create online backups, mirror them, and apply retention |
| `src/model/` | Define database-independent domain values and validation |
| `src/query.rs` | Parse the supported JQL subset and compile validated AST nodes to parameterized SQL |
| `src/commands/` | Dispatch CLI arguments to store operations and output formatting |
| `src/output.rs` | Serialize stable JSON command results |
| `src/doctor.rs` | Run database integrity checks and format their results |
| `src/store/` | Resolve the database path, configure SQLite, migrate schemas, and run transactional persistence operations |
| `src/tui/` | Keep TUI state and key handling separate from ratatui drawing, editor suspension, and the terminal event loop |
| `src/viz/` | Compute calendar geometry, draw the three pixel/text charts, cache terminal image protocols, and export PNG files |
| `tests/all/` | Exercise the CLI and store through one integration-test executable |
| `tests/perf/` | Measure the release-build list query with 4,000 issues |

CI (`.github/workflows/ci.yml`) runs format and clippy on Linux, and the tests on Linux, macOS and Windows. Linux runs every test target, the performance tests and doctests included, with the default features and with all features. macOS runs the library, binary and integration tests (`--lib --bins --test all`) with both feature sets. Windows, where one run of the integration tests takes about ten minutes, runs the same targets once, with all features.

CI does not run on pushes or pull requests. It runs as the first stage of the release workflow (`.github/workflows/release.yml`), which starts when a `v*` tag is pushed, and it can be started by hand from the Actions tab. The release workflow then checks that the tag matches the version in `Cargo.toml`, builds the binaries for Linux (x86_64, aarch64), macOS (Apple silicon, Intel) and Windows (x86_64), and publishes them with SHA-256 sums and the version's CHANGELOG section as a GitHub release. Run `cargo fmt --all -- --check`, clippy and the tests locally before pushing.

Before tagging a release, check the dependencies in `Cargo.lock`: `cargo audit` (install it with `cargo install cargo-audit --locked`) must report no vulnerabilities and no yanked versions, and `cargo update --dry-run` shows the compatible updates that are available. The published crate includes `Cargo.lock`, so `cargo install rs-tickets --locked` builds with exactly these versions.

## Requirement coverage: issues and the CLI

All listed tests invoke the CLI with `--json`, a temporary database, and a fixed `RS_TICKETS_NOW` value.

| Requirement | Integration tests |
|---|---|
| F-IS-01 | `create::create_allocates_monotonic_keys_defaults_and_created_history`, `required::rejected_create_does_not_consume_the_project_sequence` |
| F-IS-02 | `project::project_create_installs_default_types_aliases_and_statuses`, `create::create_resolves_case_insensitive_alias_and_reads_description_from_stdin` |
| F-IS-03 | `hierarchy::create_rejects_every_invalid_parent_combination`, `hierarchy::edit_allows_same_level_type_change_and_rejects_cross_level_change`, `edit::edit_changes_each_field_labels_description_and_records_history` |
| F-IS-04 | `edit::edit_changes_each_field_labels_description_and_records_history`, `edit::edit_clears_parent_priority_dates_and_story_points`, `labels::labels_add_remove_sort_validate_and_no_op` |
| F-IS-05 | `required::missing_required_fields_are_reported_in_canonical_order`, `required::required_field_cannot_be_cleared_by_edit` |
| F-IS-06 | `dates::create_rejects_impossible_malformed_and_reversed_dates`, `dates::edit_validates_the_complete_resulting_date_pair` |
| F-IS-07 | `comments::comments_are_returned_oldest_first_and_stdin_is_supported` |
| F-IS-08 | `links::all_link_types_expose_direction_and_verbs`, `links::relates_is_symmetric_idempotent_and_unlink_removes_it`, `links::self_link_is_invalid` |
| F-IS-09 | `create::create_allocates_monotonic_keys_defaults_and_created_history`, `edit::edit_changes_each_field_labels_description_and_records_history`, `comments::comments_are_returned_oldest_first_and_stdin_is_supported`, `links::relates_is_symmetric_idempotent_and_unlink_removes_it` |
| F-IS-10 | `edit::optimistic_lock_accepts_match_and_rejects_mismatch_without_mutation`, `transition::transition_enforces_workflow_and_optimistic_lock` |
| F-WF-01 | `project::project_create_installs_default_types_aliases_and_statuses`, `project::project_configuration_commands_cover_require_status_pin_workflow_and_list` |
| F-WF-02 | `project::project_configuration_commands_cover_require_status_pin_workflow_and_list`, `transition::transition_enforces_workflow_and_optimistic_lock` |
| F-WF-03 | `transition::transitions_lists_default_and_configured_candidates` |
| F-WF-04 | `transition::transition_sets_clears_resolved_and_same_status_is_no_op` |

## Test coverage: query language

All query-language integration tests inspect JSON CLI output except the localized human-output test. Query values are covered as bound SQL parameters, and the performance test uses the public `Store` API only for fixture creation.

| File | Covered behavior | Integration tests |
|---|---|---|
| `query_parse.rs` | Boolean grammar, parentheses, `IN`, `IS EMPTY`, escapes, Japanese bare words, character positions, and bound-value injection resistance | `query_parser_accepts_boolean_precedence_parentheses_not_in_empty_escapes_and_japanese_bare_words`, `query_parser_reports_position_found_and_expected_for_each_error_class`, `query_error_positions_count_unicode_characters_not_utf8_bytes`, `query_values_are_bound_and_cannot_change_the_sql_statement` |
| `query_eval.rs` | Fields, aliases, operators, label-set semantics, relative/local dates, text/comment search, empty sprints, list shape, limits, and archives | `query_evaluates_scalar_alias_category_hierarchy_parent_and_date_fields`, `labels_equal_in_and_negative_operators_use_set_membership`, `text_search_covers_summary_description_and_comments_case_insensitively`, `empty_sprint_storage_makes_all_sprint_functions_match_nothing`, `invalid_non_ascii_and_non_padded_dates_return_query_errors_without_panicking`, `list_limit_preserves_total_and_list_issue_shape_omits_description`, `archived_issues_are_excluded_unless_explicitly_requested` |
| `query_order.rs` | NULL-last date/priority ordering in both directions, priority rank, status rank, and stable key ties | `date_and_priority_nulls_sort_last_in_both_directions`, `priority_status_and_key_ties_follow_the_defined_stable_order` |
| `query_compat.rs` | The eight existing dashboard JQL strings | `dashboard_jql_queries_all_parse_and_execute` |
| `tree.rs` | Epic/task/subtask construction, no-epic-last ordering, parent supplementation, `extra` exclusion, group statistics, latest updates, and subtask progress | `tree_builds_epic_task_subtask_and_puts_no_epic_group_last`, `tree_fetches_missing_parents_as_extra_and_excludes_them_from_every_count`, `tree_stats_match_due_done_nearest_counts_updated_and_ignore_completed_due`, `subtask_progress_rounds_percentage_and_empty_tree_is_safe`, `tree_updated_uses_the_latest_non_extra_descendant` |
| `due_state.rs` | None/overdue/today/7-day/8-day boundaries and local-date behavior across the UTC date boundary | `due_state_covers_none_overdue_today_seven_day_and_eight_day_boundaries`, `due_state_uses_local_calendar_date_when_utc_is_still_previous_day` |
| `stats.rs` | Category counts, independent pinned/due counts, epic/done exclusion, and JQL filtering | `stats_counts_categories_pinned_and_due_open_independently_without_epics_or_done`, `stats_applies_jql_before_counting` |
| `pick.rs` | Key-prefix and summary matching, open-first/newest-first ordering, and limits | `pick_matches_key_prefix_or_summary_and_orders_open_then_recent` |
| `human_output.rs` | Localized list/tree/stats/pick tables and due marks | `human_list_tree_stats_and_pick_use_localized_tables_and_due_marks` |
| `tests/perf/main.rs` | Release latency with 4,000 issues and the dashboard's default open-issue query | `list_four_thousand_issues_with_dashboard_query` |

## Test coverage: Jira import

| File | Covered behavior | Integration tests |
|---|---|---|
| `adf.rs` | The 18 representable `adfToText` cases and all three `findLossy` cases from the JavaScript source, plus the import warning comment | `empty_description_is_empty_text` through `find_lossy_tolerates_invalid_inputs`, `imported_markdown_appends_lossy_node_types_in_one_comment_line` |
| `note_links.rs` | URI decoding, wikilinks, deduplication, malformed escapes, and the five-link limit | `clean_note_path_removes_markdown_escapes_and_trailing_punctuation`, `note_links_decode_uris_extract_wikilinks_deduplicate_and_stop_at_five`, `note_links_keep_malformed_percent_encoding_without_panicking` |
| `import_convert.rs` | DEMO fixture counts, aliases, UTC timestamps, sprint dates, link direction, comments, history, note links, and lossy ADF | `fixture_conversion_imports_project_issues_comments_links_sprints_dates_and_history` |
| `import_idempotent.rs` | Repeated conversion, local-write blocking, missing Jira issues, and rollback-only dry runs | `converting_the_same_raw_rows_twice_changes_no_issue_version_timestamp_or_event`, `local_writes_after_import_block_conversion_and_missing_jira_issues_are_only_reported`, `dry_run_reports_conversion_without_writing_any_converted_rows` |
| `import_fields.rs` | Automatic and explicit custom fields, ambiguity errors, environment credentials, and redacted Debug output | `custom_fields_are_detected_from_real_v3_field_shapes_and_can_be_overridden`, `ambiguous_or_missing_custom_fields_are_invalid_and_list_candidates`, `environment_credentials_take_precedence_and_debug_always_redacts_secrets` |
| `export_restore.rs` | Deterministic bytes, column/key order, REAL values, and nonempty restore rejection | `export_restore_export_is_byte_identical_and_preserves_real_values`, `restore_rejects_a_database_with_user_data_without_mutating_it` |
| `backup.rs` | Forty-day retention, owned-name-only deletion, skipped mirrors, same-day replacement, and pre-migration backup | `backup_writes_database_jsonl_prunes_only_owned_names_and_skips_missing_mirror_parent`, `opening_an_existing_older_database_writes_a_pre_migration_online_backup` |

## Test coverage: sprints, WBS, and charts

All sprint and chart integration tests inspect JSON CLI output from a temporary database with a fixed local date.

| Test file | Covered behavior | Integration tests |
|---|---|---|
| `sprint_create.rs` | Defaults across ISO week years and existing open sprint end dates; malformed and reversed dates | `sprint_create_defaults_follow_local_iso_weeks_and_existing_open_end_dates`, `sprint_create_rejects_invalid_or_reversed_dates_without_writing` |
| `sprint_lifecycle.rs` | Start conditions, active-sprint precheck, missing start date, closed edit rejection, clamped `days_left`, list ordering, and state filters | `sprint_start_prechecks_active_conflicts_and_fills_a_missing_start`, `sprint_days_left_is_clamped_and_closed_sprints_cannot_be_edited`, `sprint_list_orders_states_and_dates_and_filters_repeated_state_options` |
| `sprint_membership.rs` | Hierarchy constraints, reassignment, idempotent re-add, inherited subtask sprint, and backlog removal | `sprint_membership_reassigns_only_level_zero_and_subtasks_follow_the_parent` |
| `sprint_complete.rs` | Carry-over to a future sprint and backlog, completed issue retention, history, and complete rollback for closed, self, cross-project, and missing targets | `sprint_complete_carries_incomplete_issues_and_keeps_done_issues_in_the_closed_sprint`, `sprint_complete_rolls_back_everything_for_each_invalid_carry_over_target` |
| `sprint_query.rs` | Sprint ID/name, `openSprints()`, `futureSprints()`, `closedSprints()`, and open-sprint `IS EMPTY` semantics | `sprint_queries_use_real_open_future_closed_and_empty_memberships` |
| `burndown.rs` | Five local end-of-day snapshots reconstructed from membership and transition events | `burndown_reconstructs_five_local_end_of_day_snapshots_from_membership_and_transitions` |

| Requirement | Integration tests |
|---|---|
| F-SP-01 | `sprint_create::sprint_create_defaults_follow_local_iso_weeks_and_existing_open_end_dates` |
| F-SP-02 | `sprint_lifecycle::sprint_start_prechecks_active_conflicts_and_fills_a_missing_start` |
| F-SP-03 | `sprint_membership::sprint_membership_reassigns_only_level_zero_and_subtasks_follow_the_parent` |
| F-SP-04 | `sprint_complete::sprint_complete_carries_incomplete_issues_and_keeps_done_issues_in_the_closed_sprint`, `sprint_complete::sprint_complete_rolls_back_everything_for_each_invalid_carry_over_target` |
| F-SP-05 | `sprint_create::sprint_create_rejects_invalid_or_reversed_dates_without_writing`, `sprint_lifecycle::sprint_days_left_is_clamped_and_closed_sprints_cannot_be_edited` |
| F-SP-06 | `burndown::burndown_reconstructs_five_local_end_of_day_snapshots_from_membership_and_transitions` |

## Test coverage: configuration, snapshots, backups, and JSON

The automatic snapshot hook is selected once by `commands::writes_database`; successful write commands then call the public `snapshot::write_configured` entry point. Read commands and failed commands do not reach that call.

| Test file | Covered behavior | Integration tests |
|---|---|---|
| `config.rs` | Database-adjacent lookup, absent-file defaults, snapshot and backup values, and comment/unknown-section preservation on write | `config_is_loaded_beside_the_selected_database_and_missing_config_uses_defaults`, `config_write_preserves_comments_and_unknown_sections` |
| `snapshot.rs` | Automatic writes after create/edit/transition/sprint changes, no writes after reads or failures, revision growth, compact content without description bodies, note/comment metadata, deterministic bytes, warning-only write failure, temporary-file cleanup, missing-path validation, and centralized command classification | `automatic_snapshot_follows_successful_writes_but_not_reads_or_failures`, `snapshot_content_is_complete_compact_and_byte_deterministic`, `snapshot_write_failure_warns_keeps_json_valid_and_removes_the_temporary_file`, `snapshot_without_an_output_or_configured_path_is_invalid`, `write_command_classification_is_centralized_and_covers_every_command_family` |
| `json_contract.rs` | Machine-read key tables for all 16 core schemas and the three additional schemas emitted by existing commands | `documented_json_schema_key_lists_match_every_p5_contract` |

Automatic snapshots follow successful `project create/require/unrequire`, `create`, `edit` (including label changes), `transition`, `comment`, `link`, `unlink`, status changes, workflow changes, `restore`, mutating Jira import phases, and sprint create/edit/start/complete/add/remove commands. `import jira --phase convert --dry-run` is read-only.

## Test coverage: terminal UI

TUI integration tests construct `App` over temporary databases, send its terminal-independent `Key` values, and render through `ratatui::backend::TestBackend`. They do not open a real terminal. Editor tests replace `HOME`, capture `EDITOR` from a temporary script, and inject a no-op terminal-mode switch.

| Test file | Covered behavior | Integration tests |
|---|---|---|
| `tui_list.rs` | Tree indentation and markers, due and pinned marks, display-width truncation, default/configured/explicit queries, completed toggle, fold/open all, JQL and text search, errors, navigation, help, empty lists, and quit | `list_draws_tree_markers_due_markers_pinned_marker_and_width_safe_summary`, `navigation_open_close_detail_parent_and_all_fold_keys_work`, `default_query_done_toggle_search_jql_text_and_error_are_visible`, `empty_list_and_movement_boundaries_do_not_panic_and_help_closes_with_escape`, `configured_default_query_is_used_and_explicit_query_wins` |
| `tui_detail.rs` | Fields, minimally styled Markdown, comments, history, scrolling, Japanese labels, and return-to-list behavior | `detail_draws_fields_markdown_comments_and_history_in_english`, `detail_uses_japanese_labels_scrolls_and_q_returns_to_list` |
| `tui_actions.rs` | Transition, date validation/editing, creation, description/comment editors, `tui` actor, configured snapshots, unchanged content, temporary-file cleanup, optimistic conflict, and reload | `status_dates_and_creation_write_as_tui_and_update_snapshot`, `date_dialog_rejects_start_after_due_without_writing`, `description_and_comment_use_editor_arguments_remove_temp_files_and_record_tui_actor`, `unchanged_editor_content_does_not_write`, `optimistic_conflict_reports_reload_message_and_refreshes_issue` |
| `tui_refresh.rs` | Two-second max-event-id polling, forced refresh, external transition, and preservation of selection and expansion | `periodic_revision_check_reloads_only_after_change_and_preserves_selection_and_expansion`, `r_forces_refresh_and_all_documented_non_modal_keys_are_accepted` |

## P7 test coverage

All terminal integration tests use the text fallback through `TestBackend`. Pixel tests inspect deterministic `tiny-skia` pixels, while PNG tests write only beneath temporary directories.

| Test file | Covered behavior | Integration tests |
|---|---|---|
| `viz_geometry.rs` | All 29 `wbs.test.mjs` cases, with percentage positions expressed as fractional days | `parse_day_reads_a_calendar_day_and_rejects_invalid_input` through `span_days_counts_both_ends` |
| `viz_pixels.rs` | Fractional day edges, exact cell-height rows, today/weekend/week lines, overdue color, burndown ideal/actual marks, image-cache reuse, version/today invalidation, and graphics-off behavior | `gantt_pixels_keep_fractional_day_edges_and_row_cell_height`, `gantt_pixels_draw_today_weekends_week_boundaries_and_overdue`, `gantt_rows_use_exactly_one_cell_height_each`, `burndown_pixels_include_ideal_endpoints_and_actual_points`, `image_cache_key_reuses_unchanged_issues_and_changes_for_version_or_today`, `graphics_off_never_builds_an_image` |
| `viz_text.rs` | Gantt, burndown, and three-state progress text rendered through `TestBackend` | `text_gantt_has_bars_points_clipping_and_today`, `text_burndown_uses_actual_points_and_an_ideal_line`, `text_progress_uses_three_segments_and_exact_display_width` |
| `tui_sprint.rs` | Localized text layout, sprint switching/sorting, create/start/complete/membership writes, `tui` actor, and snapshots | `sprint_screen_draws_card_issue_table_and_text_burndown_in_both_languages`, `sprint_create_start_complete_and_membership_use_tui_actor_and_snapshot`, `sprint_brackets_switch_cards_and_o_cycles_sorting` |
| `tui_wbs.rs` | Localized text layout, WBS numbering, window movement/scales/all/today, date writes, and screen cycling | `wbs_screen_draws_terminal_headings_numbers_and_text_gantt`, `wbs_moves_zooms_shows_all_and_returns_to_today`, `wbs_date_edit_writes_through_store_with_tui_actor`, `tab_cycles_list_sprint_and_wbs` |
| `render.rs` | Pure configured/default font selection, localized font errors, WBS and burndown PNG dimensions when a host font is available, and same-directory temporary cleanup | `configured_font_path_wins_over_default_candidates`, `first_existing_and_loadable_default_candidate_wins`, `no_usable_default_font_reports_every_tried_path`, `unreadable_configured_font_is_an_error_and_does_not_fall_back`, `configured_font_failure_is_localized_and_names_the_path`, `render_wbs_writes_requested_width_atomically`, `render_burndown_writes_a_png_with_requested_width` |
