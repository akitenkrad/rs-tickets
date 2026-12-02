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
| `src/commands/` | Dispatch CLI arguments to store operations and output formatting |
| `src/output.rs` | Serialize stable JSON command results |
| `src/doctor.rs` | Run database integrity checks and format their results |
| `src/store/` | Resolve the database path, configure SQLite, migrate schemas, and run transactional persistence operations |
| `tests/all/` | Exercise the CLI and store through one integration-test executable |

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
