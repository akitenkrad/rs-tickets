# Development

## Build and test

The project is a single Rust package using edition 2024. Its dependencies are available from the local Cargo cache, so development checks can run without network access.

```sh
cargo build --locked --offline
cargo fmt --check
cargo clippy --all-targets --locked --offline -- -D warnings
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
| `src/model/` | Define database-independent domain values and validation |
| `src/query.rs` | Parse the supported JQL subset and compile validated AST nodes to parameterized SQL |
| `src/commands/` | Dispatch CLI arguments to store operations and output formatting |
| `src/output.rs` | Serialize stable JSON command results |
| `src/doctor.rs` | Run database integrity checks and format their results |
| `src/store/` | Resolve the database path, configure SQLite, migrate schemas, and run transactional persistence operations |
| `tests/all/` | Exercise the CLI and store through one integration-test executable |
| `tests/perf/` | Measure the release-build list query with 4,000 issues |

## P1 requirement coverage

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

## P2 test coverage

All P2 integration tests inspect JSON CLI output except the localized human-output test. Query values are covered as bound SQL parameters, and the performance test uses the public `Store` API only for fixture creation.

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
