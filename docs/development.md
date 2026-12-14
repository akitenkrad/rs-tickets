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
| `src/lib.rs` | Expose the modules as the library used by the binary and the integration tests |
| `src/build_info.rs` | Hold the version and git hash embedded by `build.rs` |
| `src/i18n.rs` | Hold English and Japanese user-facing messages |
| `src/error.rs` | Define application errors, stable codes, and exit statuses |
| `src/clock.rs` | Provide application time and the deterministic test override |
| `src/time.rs` | Parse, format, and compute dates and timestamps with jiff, keeping stored and displayed formats stable |
| `src/text.rs` | Fit text to the terminal display width and format story points |
| `src/file.rs` | Replace files atomically on every platform |
| `src/config.rs` | Read and comment-preservingly update `config.toml` beside the selected database |
| `src/snapshot.rs` | Build deterministic dashboard snapshots and replace files atomically |
| `src/jira.rs` | Fetch Jira JSON through a replaceable client and convert `import_raw` offline |
| `src/markdown/` | Convert ADF to Markdown and extract Obsidian note links |
| `src/archive.rs` | Write and restore deterministic JSON Lines exports |
| `src/backup.rs` | Create online backups, mirror them, and apply retention |
| `src/model/` | Define database-independent domain values and validation |
| `src/query.rs` | Parse the supported JQL subset and compile validated AST nodes to parameterized SQL |
| `src/views.rs` | Define saved views and the JQL they produce, shared by the CLI and TUI |
| `src/obsidian.rs` | Resolve Obsidian description links and vault frontmatter, and start the opener |
| `src/commands/` | Dispatch CLI arguments to store operations and output formatting |
| `src/output.rs` | Format JSON and human-readable output, and escape control characters in text shown on the terminal |
| `src/doctor.rs` | Run database integrity checks and format their results |
| `src/store/` | Resolve the database path, configure SQLite, migrate schemas, run transactional persistence operations, and manage ledgers, their operation logs, git sync, and issue imports |
| `src/sync/` | Define the operations of the operation log, hybrid logical clocks, ids, and the merge model |
| `src/git.rs` | Run the `git` command as a child process for ledger sync |
| `src/import/` | Parse issue files (CSV, JSON, JSONL, TOML, YAML) into the format-independent import model, and describe each format |
| `src/tui/` | Keep TUI state and key handling separate from ratatui drawing, editor suspension, and the terminal event loop |
| `src/viz/` | Compute calendar geometry, draw the three pixel/text charts, cache terminal image protocols, and export PNG files |
| `tests/all/` | Exercise the CLI and store through one integration-test executable |
| `tests/perf/` | Measure the release-build list query with 4,000 issues |

## CI and releases

CI (`.github/workflows/ci.yml`) runs format and clippy on Linux, and the tests on Linux, macOS and Windows. Linux runs every test target, the performance tests and doctests included, with the default features and with all features. macOS runs the library, binary and integration tests (`--lib --bins --test all`) with both feature sets. Windows, where one run of the integration tests takes about ten minutes, runs the same targets once, with all features.

CI does not run on pushes or pull requests. It runs as the first stage of the release workflow (`.github/workflows/release.yml`), which starts when a `v*` tag is pushed, and it can be started by hand from the Actions tab. The release workflow then checks that the tag matches the version in `Cargo.toml`, builds the binaries for Linux (x86_64, aarch64), macOS (Apple silicon, Intel) and Windows (x86_64), and publishes them with SHA-256 sums and the version's CHANGELOG section as a GitHub release. Run `cargo fmt --all -- --check`, clippy and the tests locally before pushing.

Before tagging a release, check the dependencies in `Cargo.lock`: `cargo audit` (install it with `cargo install cargo-audit --locked`) must report no vulnerabilities and no yanked versions, and `cargo update --dry-run` shows the compatible updates that are available. The published crate includes `Cargo.lock`, so `cargo install rs-tickets --locked` builds with exactly these versions.

A release takes these steps:

1. Set the new version in `Cargo.toml` and run `cargo update -p rs-tickets` so that `Cargo.lock` follows. In `CHANGELOG.md`, turn `## [Unreleased]` into `## [X.Y.Z] - YYYY-MM-DD` and point its link at `compare/vPREVIOUS...vX.Y.Z`.
2. Run format, clippy, the tests, `cargo audit`, and `cargo publish --dry-run --locked`.
3. Commit as `Release X.Y.Z` and push `main`.
4. Create the annotated tag `vX.Y.Z` and push it. This starts the release workflow.
5. When every job of the workflow has succeeded and the GitHub release carries the five archives and `SHA256SUMS`, run `cargo publish --locked`.

Publishing to crates.io is not part of the workflow. It cannot be undone, so it comes last: a failed workflow can still be fixed and the tag moved before anything reaches crates.io.

## Tests

`cargo test` runs three kinds of tests:

- Unit tests in `src/`, next to the code they check.
- Integration tests in `tests/all/`. Every file there is a module of one test executable (`tests/all/main.rs`); add new files there with `mod`, not as new files under `tests/`, so that the tests link once. Most of them run the CLI against a temporary database, many with a fixed `RS_TICKETS_NOW`.
- The performance test in `tests/perf/`, which measures the release-build list query with 4,000 issues and the dashboard's default query.

`cargo test --test all <module>::` runs one file, and `cargo test -- --list` lists every test by name. The tables below say what each file of `tests/all/` checks.

### Issues and the command line

| File | What it checks |
|---|---|
| `create.rs` | Key allocation, defaults, type aliases, descriptions from standard input, and the created history |
| `edit.rs` | Editing every field, clearing values, no-op edits, and optimistic locking with `--if-version` |
| `hierarchy.rs` | Valid and invalid parents, and type changes within and across levels |
| `required.rs` | Required fields at creation and edit, including fields made required later |
| `dates.rs` | Date validation, the start/due pair, accepted date spellings, and the supported date range |
| `transition.rs` | Available transitions, workflow rules, and the resolved time |
| `labels.rs` | Adding, removing, sorting, and validating labels |
| `links.rs` | Link types, their direction and verbs, symmetry of `relates`, and self-links |
| `comments.rs` | Comment order and comments from standard input |
| `pick.rs` | Matching by key prefix or summary and its ordering |
| `stats.rs` | Category, pinned, and due counts, with and without JQL |
| `tree.rs` | The epic/task/subtask tree, missing parents, and group statistics |
| `due_state.rs` | Due-state boundaries and local dates across the UTC date boundary |
| `errors.rs` | Exit statuses and the error schema |
| `human_output.rs` | Human-readable tables and details in English and Japanese |
| `terminal_sanitize.rs` | Control characters in values are escaped in human-readable output and the TUI, and kept as they are in JSON |
| `log.rs` | The recent-operation history and the format of its timestamps |
| `version.rs` | `--version` names the package version and the git hash |
| `paths.rs` | The default database path on each platform and `RS_TICKETS_DB` |

### Projects and configuration

| File | What it checks |
|---|---|
| `project.rs` | Project creation, default types and statuses, and the project configuration commands |
| `priorities.rs` | Per-project priorities, their order, and removing names in use |
| `status_remove.rs` | Removing statuses and the cases that are refused |
| `rename.rs` | Project renames, historical keys, and migration of old databases |
| `views.rs` | Saved views from the CLI and their use in the TUI |
| `recur.rs` | Recurrence rules, their schedules and date edges, and idempotent runs |
| `config.rs` | Reading and writing `config.toml` while keeping comments and unknown sections |
| `obsidian.rs` | Description links, vault frontmatter lookup, and the opener |
| `note_links.rs` | Extracting and decoding note links from descriptions |

### Query language

| File | What it checks |
|---|---|
| `query_parse.rs` | Grammar, precedence, error positions in characters, and bound values |
| `query_eval.rs` | Every field and operator, label sets, and text search |
| `query_order.rs` | Sort order, nulls, and ties |
| `query_compat.rs` | The dashboard's queries parse and run |

### Sprints and charts

| File | What it checks |
|---|---|
| `sprint_create.rs` | Default names and dates, invalid dates, and dates at the end of the supported range |
| `sprint_lifecycle.rs` | Starting, days left, editing, and listing sprints |
| `sprint_complete.rs` | Completion with carry-over to the backlog or another sprint, and its rollback |
| `sprint_membership.rs` | Adding and removing issues, and subtasks following their parent |
| `sprint_query.rs` | Sprint values in issue output and queries |
| `burndown.rs` | Daily burndown reconstruction, including renamed statuses from Jira |
| `planning.rs` | Two-table planning and velocity |
| `viz_geometry.rs` | Calendar geometry of the Gantt chart |
| `viz_pixels.rs` | Pixel output of the Gantt and burndown charts and the image cache |
| `viz_text.rs` | Text output of the Gantt, burndown, and progress charts |
| `render.rs` | Font selection and PNG output |

### Storage, backups, and JSON

| File | What it checks |
|---|---|
| `migrate.rs` | Schema migrations from every earlier version, and repeated opening |
| `doctor.rs` | Integrity checks and their report |
| `backup.rs` | Online backups, retention, and mirrors |
| `export_restore.rs` | Byte-identical export after restore, including key aliases |
| `snapshot.rs` | Dashboard snapshots: when they are written and their deterministic content |
| `json_contract.rs` | The key lists in [JSON output contract](json.md) match the output |

### Importing issues

| File | What it checks |
|---|---|
| `import_file.rs` | `import file` in every format, defaults and their precedence, checks before writing, and `--dry-run` |
| `import_formats.rs` | `import formats`, its localization, and that its examples import |
| `import_inbox.rs` | `import inbox`: claiming files through git, invalid and ignored files, two machines, and `--dry-run` |
| `adf.rs` | Converting Jira's ADF to Markdown |
| `import_convert.rs` | Converting a Jira fixture into projects, issues, comments, links, sprints, and history |
| `import_fields.rs` | Detecting Jira custom fields and handling credentials |
| `import_idempotent.rs` | Converting the same Jira data twice changes nothing |
| `import_since.rs` | Incremental Jira fetches with `--since` |

### Ledgers and sync

| File | What it checks |
|---|---|
| `sync_hlc.rs` | Hybrid logical clocks: monotonic ticks, clocks that go back, and text order |
| `sync_op.rs` | Operations round-trip byte for byte, and unknown operations are refused |
| `sync_model.rs` | The merge model: last-writer-wins fields and observed-remove sets |
| `sync_convergence.rs` | Replicas converge under partial sync and redelivery |
| `sync_sqlite_equivalence.rs` | Applying operations to SQLite matches the merge model |
| `sync_oplog_rebuild.rs` | Every write command produces an operation log that rebuilds the same database |
| `sync_r2_determinism.rs` | Applying operations does not depend on their delivery order |
| `sync_p1_review.rs` | Operation-log details: group headers, clock digits, id order, and read-only commands |
| `sync_r3_review.rs` | Sequence counters and sprint numbers survive migration, restore, and renumbering |
| `sync_p2_ledger.rs` | `store init`, the genesis from an existing database, `sync verify`, and `sync rebuild` |
| `sync_p2_origin.rs` | Jira origins carried in operations |
| `sync_p3_git.rs` | Two machines syncing through a bare remote, lost push races, unreachable remotes, and the lock |
| `sync_p4_rekey.rs` | Issue keys and sprint numbers that collide offline are renumbered, and old keys still resolve |
| `sync_p5_stores.rs` | Which ledger a command uses, and the `store` commands |
| `sync_p6_snapshot.rs` | Snapshots of each ledger and their configuration |
| `sync_p6_tui.rs` | Choosing ledgers in the TUI and the view of every ledger |

### Terminal UI

| File | What it checks |
|---|---|
| `tui_list.rs` | The issue list: columns, the tree and its folding, filters, sorting, search, and progress |
| `tui_detail.rs` | The detail screen in English and Japanese |
| `tui_navigation.rs` | Moving between screens and within lists |
| `tui_layout.rs` | Display widths, tables with full-width text, and the header tabs |
| `tui_footer.rs` | The footer modes and their widths |
| `tui_command.rs` | The `:` command line: parsing, completion, history, and dialogs |
| `tui_create.rs` | The creation dialog: types, priorities, and parents |
| `tui_properties.rs` | Editing properties from the detail screen |
| `tui_actions.rs` | Writes from the TUI, their actor, and the snapshot |
| `tui_refresh.rs` | Reloading after changes and forced refresh |
| `tui_backlog.rs` | The backlog mode and adding issues to sprints |
| `tui_sprint.rs` | The sprint screen and sprint writes |
| `tui_wbs.rs` | The WBS screen, its scales, and date edits |
| `tui_calendar.rs` | The calendar screen and its lanes |
| `tui_settings.rs` | The settings screen and the editor setting |

### Helpers

| File | What it holds |
|---|---|
| `support.rs` | Shared helpers for running the CLI and the TUI in tests |
| `sync_test_env.rs` | Isolated data directories and git configuration for the sync tests |
