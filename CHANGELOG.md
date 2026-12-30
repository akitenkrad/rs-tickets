# Changelog

All notable changes to this project are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- The TUI keeps the all-ledger view across Planning and Sprint. Browse and
  manage sprint groups, move marked issues within their own ledgers, and
  review each ledger's status, progress, and estimates. Planning supports
  `store:<name>` filters.

- Create, link, list, and unlink sprint groups across registered ledgers.
  Linked lifecycle commands validate every side and can resume interrupted
  creates with the same sprint UIDs and dates. Group membership stays in
  local `sprint-groups.toml`. Each ledger keeps its own goals and issues.
- `points.suggest.external` can disable external estimation for a ledger
  in the CLI and TUI. Invalid or unreadable configuration blocks sending.
- `sprint complete --carry-over new` creates the next sprint. The next
  seven-day period starts today if it would otherwise have already ended.
  TUI sprint creation also considers the current project's latest open
  sprint end when prefilling dates.

- Ledger-local point rules fill empty Points at creation, including file and
  inbox imports, duplicates, and recurring issues. The TUI create dialog
  previews the rule value and accepts an explicit Points entry.
- `points.sum_children` can maintain direct child totals on hierarchy-0
  parents while preserving manual values that differ from the previous total.
  Use `points rules` to manage rules and `points recalc` to preview or apply
  totals on demand.

- `points suggest` and the TUI's `:points suggest` review child totals, point
  rules, and estimates from a configurable external command. Approve selected
  proposals before writing them. The TUI runs estimation in the background.
- Duplicate issues with `rs-tickets duplicate` or the TUI's `:duplicate`
  (`:dup`) command. The CLI can add a clones link in the same operation.

- `[create]` configures TUI issue-creation Start and Due defaults and
  case-insensitive Markdown description templates per issue type. The same
  values can be edited from Settings or with `config get/set/unset`. Ledgers
  can override each date or template independently in `local/config.toml`;
  `config --ledger` targets that layer, while shared and built-in values remain
  available through per-item inheritance.
- The TUI create dialog edits descriptions through the external editor, keeps
  untouched Due dates relative to Start, and supports reverse field navigation
  with `Shift+Tab`; sprint creation supports the same reverse navigation. The
  Settings screen shows each create value's source, switches its save layer,
  and explains the precedence and editing rules in-screen and in help.
- `sync.tui_import_inbox` lets the TUI import a ledger's inbox automatically when opening or switching ledgers, in the same locked background process that pushes the imported issues.
- `:inbox` explicitly starts a background inbox import for every ledger shown in the TUI.
- Press `m` in Planning to move selected or marked issues into the current
  sprint or back to Backlog. Focus stays on the source table for repeated moves,
  and the status line reports the result.
- The TUI supports QWERTY and Dvorak movement-key presets, per-key overrides in
  `[tui.keys]`, and dynamically displays the resolved keys in its footer and
  help.
- A configurable transition shortcut (`s` by default) opens the status chooser
  on issue-selection screens and the detail view. `T` always returns WBS and
  Calendar to today, including when Dvorak assigns lowercase `t` to movement.
- `transition.set_start_date` (off by default) sets an issue's start date to
  the local date when it moves to an in-progress status, from the CLI or the
  TUI. A missing date is filled in, and a planned date is replaced the first
  time the issue starts; later moves keep it. When the due date has already
  passed, the start date stays as it was and a warning is shown. A ledger can
  override the shared value with `config set --ledger`.

### Changed

- Planning gives the focused table 75% of the width. Backlog starts ordered by
  due date and grouped by parent, with fold controls, a live search, and counts
  for matches and marks. Overdue dates and group counts are highlighted, and
  the optional velocity graph is toggled with `V`.

- Give each group in the full TUI key guide its own left-aligned row and match
  the space after the app name to the spacing between screen tabs.

- Split TUI help into scrollable Keys and Commands pages and group TUI and CLI
  commands by purpose.

- With `create.default_start = "none"`, the TUI create dialog fills Due from
  `create.default_due` counted from today instead of leaving it empty. Due
  still follows Start once a Start is entered.

### Fixed

- Re-running `sprint create --stores` without a start date creates another
  group after the previous creation finishes. Unlinking removes groups with
  fewer than two sides. Use `unlink --force` to discard a pending creation
  and `groups --all` to include finished groups.
- `sprint create --stores` で開始日を省略すると，前回の作成完了後は新しい組を
  作ります．解除後に側が 2 つ未満の組は削除します．作成予定は `unlink --force` で
  取り消せます．終了済みの組は `groups --all` で表示します．

### Security

- Sync and clone reject commits that track a top-level `local` entry in any
  letter case. `sync verify` warns if the current HEAD already tracks it.
  Point suggestion commands and guide settings come from shared configuration.
  Model names starting with `-` are rejected.
- 同期と clone は，大文字小文字を問わず最上位の `local` を追跡するコミットを
  拒否します．手元の HEAD がすでに追跡していれば，`sync verify` が警告します．
  見積もりの外部コマンドと基準ファイルの設定は共有設定から読み込みます．
  `-` で始まるモデル名は拒否します．

## [0.3.0] - 2026-12-14

### Added

- `import file` creates issues from a CSV, JSON, JSONL, TOML, or YAML file, or
  from standard input. All records are checked before anything is written, and
  every problem is reported with its position; a file is created in one write
  or not at all. Defaults for the project, parent, type, dates, priority,
  points, description, and labels come from the file's `defaults` or from
  `--project`, `--parent`, and the `--default-*` arguments. `--dry-run` shows
  the keys that would be given.
- `import inbox` imports the files committed in the `inbox/` directory of a
  ledger with a remote, and removes them. Only the machine whose removal is
  pushed first creates the issues, so two machines never import the same file
  twice. Files that fail the checks stay in the inbox.
- `import formats` describes the fields, defaults, and an example of each
  format, without opening a database.

### Changed

- The `toml` dependency moves to 1.x and becomes a runtime dependency; `csv`
  and `saphyr` are added.
- Dependencies are updated: rusqlite 0.44 (bundled SQLite 3.54), ureq 3,
  thiserror 2, toml_edit 0.25, ulid 3, base64 0.23, windows-sys 0.101,
  term-graphics 0.2, and ratatui-image 12, with compatible updates of the
  rest. Stored values and output do not change;
  operation ids keep their format. The `jira-import` feature keeps using
  rustls with the ring provider.
- Dates and times are handled with jiff instead of chrono, and fonts for PNG
  figures are read with skrifa instead of ttf-parser; both former crates are
  unmaintained (RUSTSEC-2026-0543, RUSTSEC-2026-0192). Accepted input, stored
  timestamps, local-time display, and rendered images are unchanged.

### Security

- Update serde_json to 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650,
  RUSTSEC-2026-0659) and the bundled SQLite through rusqlite 0.44
  (RUSTSEC-2026-0459). serde 1.0.229, which was yanked, is replaced by 1.0.230.
- Human-readable output escapes control characters (other than line breaks and
  tabs) in every command and in the TUI. Summaries, descriptions, comments,
  labels, sprint names, ledger names, and files placed in a shared inbox come
  from other machines through sync, and could otherwise rewrite the terminal.
  `--json` output, exported and rendered files, and stored values are
  unchanged.

## [0.2.0] - 2026-12-14

### Breaking changes

- The database schema moves from v2 to v7. An existing database is migrated
  on first open; a migrated database cannot be opened by 0.1.x.
- `rs-tickets undo` is removed, together with the TUI `u` key. Correct a
  mistaken write with a write that reverses it; `rs-tickets log` shows what
  was written.
- Priorities are no longer the five fixed names `Highest`..`Lowest`. Each
  project has its own ordered list. Projects that never change it keep the
  five legacy names.
- In the TUI, keys only move and show. Every action that writes
  (transition, edit, create, sprint and ledger actions, and so on) is now a
  command typed after `:`, named as in the CLI. The old write keys
  (`s d n m p e c N E S C D > < V L A F P`) are gone.

### Added

- Ledgers: a ticket store kept as a git working tree with an append-only
  operation log, so the same tickets can be used on several machines.
  `store init`, `store clone`, `sync`, `sync status`, `sync verify` and
  `sync rebuild`. A database can be turned into a ledger with
  `store init --from`.
- Several ledgers side by side, chosen by `--store`, a ledger-qualified key
  such as `work:TASK-12`, `RS_TICKETS_STORE`, a `.rs-tickets.toml` file or
  the default in `stores.toml`. The TUI lists ledgers and a snapshot is
  written per ledger.
- `rs-tickets log`, a read-only list of recent operations.
- Saved views: named filters and sorts per project (`rs-tickets view`,
  `list --view`, `v` and `S` in the TUI).
- Recurring issues with daily, weekly or monthly rules (`rs-tickets recur`).
- `rs-tickets priority list/add/move/remove` and `rs-tickets status remove`.
- `sprint velocity`.
- Prebuilt binaries for Linux, macOS and Windows, built by GitHub Actions
  and attached to each GitHub release.
- TUI: a sprint planning screen, a calendar screen (month or week), a
  vim-like command line with completion and history, a create dialog that
  checks required fields and asks for confirmation, a foldable key guide,
  and links to Obsidian notes of an issue.

### Changed

- TUI errors are shown in the status line instead of closing the TUI.
- Opening a database that stays locked past the busy timeout is retried
  with backoff for up to 60 seconds.
- Migrations run each step under the write lock, so two processes opening
  an old database at the same time no longer collide.

### Fixed

- On Windows, note URIs were opened through `cmd /C start`, which treated
  `&` and `|` in a description link as command separators. They are now
  opened without a shell, and anything that is not a plain `obsidian://`
  URI is refused.

## [0.1.1] - 2026-12-06

### Changed

- The README install steps point at crates.io.
- `--version` shows only the version when the commit hash is unknown.

## [0.1.0] - 2026-12-06

- First release.

[0.3.0]: https://github.com/akitenkrad/rs-tickets/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/akitenkrad/rs-tickets/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/akitenkrad/rs-tickets/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/akitenkrad/rs-tickets/releases/tag/v0.1.0
