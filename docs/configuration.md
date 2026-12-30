**English** | [日本語](configuration.ja.md)

# Configuration

`rs-tickets` keeps its data in one SQLite file, or in [ledgers](sync.md) that sync through git. Optional settings live in `config.toml` files: next to a single file, and split between the data directory and the ledger for a ledger.

## Database location

Without ledgers, the database is chosen in this order:

1. `--db PATH`.
2. The `RS_TICKETS_DB` environment variable.
3. `$HOME/.local/share/rs-tickets/tickets.db` on Linux and macOS, or `%APPDATA%\rs-tickets\tickets.db` on Windows.

Once ledgers exist, `--store`, keys such as `work:TASK-12`, `RS_TICKETS_STORE`, `.rs-tickets.toml`, and the default in `stores.toml` take part in the choice as well. The full order is in [Which ledger a command uses](sync.md#which-ledger-a-command-uses); `rs-tickets store which` shows the result in the current directory.

The file and its parent directory are created on first use. The default data directory is `$HOME/.local/share/rs-tickets/` on Linux and macOS and `%APPDATA%\rs-tickets\` on Windows. It contains:

```text
rs-tickets/
├── tickets.db        # the single-file database (SQLite, WAL mode)
├── config.toml       # optional settings
├── stores.toml       # registered ledgers and the default (when ledgers exist)
├── stores/           # one directory per ledger, see docs/sync.md
└── backups/          # `backup` output and pre-migration copies
```

When the program opens a database with an older schema, it first writes a copy to `backups/pre-migrate-v<N>-<time>.db` in the database's directory and then migrates it.

## config.toml

For a single file, the configuration file is `config.toml` in the same directory as the database. With `--db ./work/tickets.db`, it is `./work/config.toml`. A ledger splits its configuration into two files; see [Configuration of a ledger](#configuration-of-a-ledger). A missing file means every setting has its default. An invalid file, or a value of the wrong type, makes every command that reads it fail with an `invalid` error that names the key. Unknown string values for the two `create.default_*` keys are the exception: the TUI reports the bad value and falls back to the next configuration layer, or the built-in default. The booleans under `[sync]`, `transition.set_start_date`, and `points.sum_children` treat values of other types as unset.

All keys are optional:

```toml
[tui]
default_jql = "project = DEMO AND statusCategory != Done ORDER BY due ASC"
editor = "code -w"
footer = "compact"
layout = "dvorak"

[tui.keys]
up = "t"
down = "h"
left = "d"
right = "n"
transition = "s"

[create]
default_start = "today"
default_due = "+7d"

[create.templates]
TASK = """
## Background
"""

[transition]
set_start_date = true

[snapshot]
path = "/home/me/dashboard/rs-tickets.snapshot.json"

[backup]
mirrors = ["/Volumes/backup/rs-tickets"]

[render]
font = "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc"
```

| Key | Type | Used by | Default |
|---|---|---|---|
| `tui.default_jql` | string | Initial query of `tui` when `--jql` is not given | The first project's unfinished issues |
| `tui.editor` | string | Editor for descriptions and comments in the TUI | See [Editor](#editor) |
| `tui.footer` | `full`, `compact`, or `hidden` | TUI key-guide level | `compact` |
| `tui.layout` | `qwerty` or `dvorak` | Preset for the TUI's letter movement keys | `qwerty` |
| `tui.keys.up` / `.down` / `.left` / `.right` / `.transition` | one printable character each | Overrides for individual movement keys and the status-transition shortcut | The selected layout's movement keys and `s` |
| `create.default_start` | `today`, `+Nd`, or `none` | Initial Start in the TUI create dialog | `today` |
| `create.default_due` | `+Nd` or `none` | Initial Due in the TUI create dialog, relative to Start, or to today when Start is empty | `+7d` |
| `create.templates.<TYPE>` | Markdown string | Initial TUI description for that issue type | No template |
| `transition.set_start_date` | boolean | Whether moving an issue to an in-progress status sets its start date to today | `false` |
| `snapshot.path` | string | `snapshot` without `--out`, and the automatic snapshot after each write | No automatic snapshot |
| `backup.mirrors` | array of strings | Extra copies made by `backup` | No mirrors |
| `render.font` | string | Text in `render` PNG files | First usable platform candidate listed below |

Relative paths in `snapshot.path`, `backup.mirrors`, and `render.font` are resolved against the current working directory of the command, not the directory of `config.toml`. Use absolute paths.

The file is read on every command; there is nothing to reload. The program writes settings only from the TUI's settings screen, the `F` key (`tui.footer`), and [`rs-tickets config`](#rs-tickets-config). These writes keep comments, formatting, and unknown sections.

## Configuration of a ledger

In a [ledger](sync.md), settings that belong to the ledger on this machine and settings that do not depend on the ledger are kept apart:

| File | Shared through git | Holds |
|---|:---:|---|
| `<data directory>/config.toml` | no | `[tui]`, shared `[create]`, `[transition]`, `points.sum_children` and `[points.suggest]`, `[render]`, `[obsidian]` |
| `<ledger>/local/config.toml` | no | `[snapshot]`, `[backup]`, `[sync]`, `[points]`, and optional `[create]` and `[transition]` overrides for this ledger. See [Point suggestions](#point-suggestions) for the shared-only keys |
| `<data directory>/stores.toml` | no | the registered ledgers and the default (see [Managing ledgers](sync.md#managing-ledgers)) |
| `<ledger>/ledger.toml` | yes | the ledger's id, name, and format version; written by `store init` |

For a ledger, `[snapshot]` and `[backup]` in the data directory's `config.toml` are not read, and `[tui]`, `[render]`, and `[obsidian]` in the ledger's `local/config.toml` are not read. `[create]` resolves separately for each date key and each template type: ledger-local, then shared, then the built-in default. Local `none` explicitly disables a date default, and a local empty template explicitly masks its shared template. An invalid local date value is reported by the TUI and falls back only for that item. `[transition]` resolves in the same order. For a single file, one `config.toml` beside it holds every section and behaves as before; `[sync]` has no meaning there.

`[sync]` keys:

| Key | Type | Used by | Default |
|---|---|---|---|
| `sync.auto` | boolean | Whether writes, creates, and the TUI start a background sync | `true` |
| `sync.tui_fetch_minutes` | integer | Minutes between the TUI's background syncs; `0` turns them off | `5` |
| `sync.tui_import_inbox` | boolean | Whether opening or switching ledgers in the TUI imports the inbox before syncing | `false` |
| `sync.create_fetch_timeout_ms` | integer | Upper bound in milliseconds of the fetch before creating an issue or sprint | `3000` |

They are described in [Synchronization](sync.md#settings).

## rs-tickets config

`rs-tickets config` reads and changes settings of the configuration file that the current ledger or single file uses, without opening the database:

```text
rs-tickets config get <KEY>
rs-tickets config set <KEY> <VALUE>
rs-tickets config unset <KEY>
rs-tickets config set --ledger <LAYERED-KEY> <VALUE>
```

| Key | Value | Where it is written |
|---|---|---|
| `snapshot.path` | a non-empty path | the ledger's `local/config.toml`, or the `config.toml` beside a single file |
| `sync.auto` | `true` or `false` | the ledger's `local/config.toml` (ledgers only) |
| `sync.tui_fetch_minutes` | a whole number, 0 or more | the ledger's `local/config.toml` (ledgers only) |
| `sync.tui_import_inbox` | `true` or `false` | the ledger's `local/config.toml` (ledgers only) |
| `sync.create_fetch_timeout_ms` | a whole number, 0 or more | the ledger's `local/config.toml` (ledgers only) |
| `tui.footer` | `full`, `compact`, or `hidden` | the data directory's `config.toml`, or the `config.toml` beside a single file |
| `tui.layout` | `qwerty` or `dvorak` | the data directory's `config.toml`, or the `config.toml` beside a single file |
| `create.default_start` | `today`, `+Nd`, or `none` | shared by default; the ledger's `local/config.toml` with `--ledger` |
| `create.default_due` | `+Nd` or `none` | shared by default; the ledger's `local/config.toml` with `--ledger` |
| `create.templates.<TYPE>` | Markdown text, including an empty string | shared by default; the ledger's `local/config.toml` with `--ledger` |
| `transition.set_start_date` | `true` or `false` | shared by default, or the ledger's `local/config.toml` with `--ledger` |
| `points.sum_children` | `true` or `false` | shared by default, or the ledger's `local/config.toml` with `--ledger` |
| `points.suggest.external` | Boolean (default `true`) | shared by default, or ledger with `--ledger` |
| `points.suggest.model` | model name, with no leading `-` | shared by default, or ledger with `--ledger` |
| `points.suggest.command` | TOML array of program and arguments | shared only |
| `points.suggest.guide_file`, `points.suggest.guide_heading` | Markdown path and heading prefix | shared only |
| `points.suggest.timeout_seconds` | non-negative integer | shared by default, or ledger with `--ledger` |

Every command prints the key, its value, and the file, for example `snapshot.path = /home/me/snap.json  (/home/me/.local/share/rs-tickets/stores/personal/local/config.toml)`. For `create.*` and `transition.*`, `get` without `--ledger` returns the effective configured value and the file that supplied it; when neither layer contains the key, it remains `(not set)` (`null` in JSON, `rs-tickets.config/v1`) even though a built-in default applies. `set` and `unset` without `--ledger` change the shared layer. `--ledger` is valid for `create.*`, `transition.*`, `points.sum_children`, and `points.suggest.external`, `model`, and `timeout_seconds` on a ledger. These target its `local/config.toml`. Use `config unset --ledger` to remove legacy values for the shared-only keys. Thus `config unset --ledger create.default_due` reveals the shared value, while `config set --ledger create.templates.TASK ""` deliberately masks a shared template. Other keys, such as `tui.editor`, `tui.keys.*`, or `backup.mirrors`, are edited in the file itself; individual `tui.keys.*` overrides are not supported by this command. A `sync.*` key on a single file is an error. The ledger is chosen as for any other command, so `rs-tickets --store work config set sync.auto false` changes the ledger `work`.

### tui

`default_jql` is the query the TUI starts with. The order is: `tui --jql`, then `default_jql`, then `project = <first project> AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC`. See [Query language](query.md).

`footer` stores the key-guide level. In `full`, each screen-specific group and the shared keys get their own row. Below 20 terminal rows, the screen-specific groups share one row. A missing or unknown value uses `compact`; the TUI reports an unknown value in its status line. Pressing `F`, changing Key guide on the Settings screen, or `config set tui.footer VALUE` writes the shared configuration immediately.

`layout` selects the letter-key preset. `qwerty` uses `k` / `j` / `h` / `l` for up / down / left / right. `dvorak` uses the letters on the same physical keys: `t` / `h` / `d` / `n`. The transition shortcut is `s` in both presets. Arrow keys remain available with either layout. Switch with `rs-tickets config set tui.layout dvorak` and reopen the TUI. The keys whose meaning changes are listed in [Keyboard layouts](tui.md#keyboard-layouts).

Each value under `[tui.keys]` overrides one preset key. It must be exactly one printable character other than space, `:`, `1` through `6`, `?`, or `q`, and the five resolved keys must be distinct. An invalid layout falls back to `qwerty`, and an invalid individual override falls back to that key from the selected preset. If the resolved keys contain a duplicate, all `[tui.keys]` overrides are ignored and the selected preset is used. Each case is reported in the TUI status line instead of preventing the TUI from opening. Letter keys are not interpreted as movement while text is being entered, such as in search, the command line, creation fields, or a parent-picker filter.

### create

`default_start` is relative to the local date on which the create dialog opens. `today` and `+0d` mean that date; `+Nd` means N calendar days later, where N is a whole number of 0 or more; `none` leaves Start empty. `default_due` accepts `+Nd` or `none` and is relative to Start; when Start is empty, it is relative to the date on which the dialog opens. Its `+7d` default is exactly seven days after that date. While Due is untouched, entering a Start recalculates it from Start.

In a ledger, `default_start`, `default_due`, and every template type resolve independently from the ledger's `local/config.toml`, the shared data-directory `config.toml`, and finally the built-in default. Missing keys inherit; `none` and an empty local template are explicit values that stop inheritance. Saving another setting does not copy effective values between layers, and unchanged template strings retain their TOML representation.

Each key under `[create.templates]` is an issue type and its value is the initial Markdown description. Type matching is case-insensitive, and quoted TOML keys can contain spaces or Japanese text. While the description is unedited, changing Type replaces it with that type's template. These defaults and templates apply only to `:create` / `:new` in the TUI. The CLI `create`, `import`, and `recur` commands do not use them and continue to report omitted required fields.

### transition

With `set_start_date = true`, moving an issue from a status of category `new` or `done` to one of category `indeterminate` (in progress) sets its start date to the local date of the move:

- An issue without a start date gets today's date.
- A start date planned in advance is replaced by today's date when the issue leaves a `new` status and has never been in an `indeterminate` status.
- Otherwise the start date stays: moves between `indeterminate` statuses, reopening a `done` issue that has a start date, and resuming an issue that was moved back to `new`.

If today is after the due date, the issue still moves, but its start date stays as it was and a warning is shown: on standard error by the CLI, in the status line by the TUI. A due date of today is not in the past.

Whether an issue has been in progress is read from the status history in the local database, using the categories the project's statuses have now. A status that has been removed from the project is not counted, and neither is history recorded before the move to a ledger on machines that do not have it (see [Synchronization](sync.md)).

The setting applies to `rs-tickets transition` and to every status change in the TUI. It is read when the move is written; synchronization carries the resulting date, so the setting of another machine does not matter. The value resolves from the ledger's `local/config.toml`, then the shared `config.toml`, then `false`. To turn it on for every ledger but `work`:

```sh
rs-tickets config set transition.set_start_date true
rs-tickets --store work config set --ledger transition.set_start_date false
```

### points

Put rules in the ledger's `local/config.toml`, or in the `config.toml` beside a single-file database.

```toml
[points]
sum_children = true

[[points.rules]]
parent = "PROJ-12"
type = "SUBTASK"
summary = "Weekly"
points = 8
```

Supply at least one of `parent`, `type`, and `summary`. The first rule that meets every supplied condition wins. `parent` matches a direct parent's key or an old key that resolves to it. `type` accepts a type name or alias, and `summary` is a literal substring. Both are case-insensitive. `points` must be a finite non-negative number. Invalid rules are skipped and `rs-tickets points rules` shows why. Rules are read exclusively from the ledger-local file.

Rules fill empty Point values before checking required fields. They apply to CLI and TUI creation, duplication of unestimated issues, file and inbox imports, and recurring occurrences whose definition leaves Point empty. Jira imports, genesis, archive restore, and operation-log replay use the values from their input.

`points.sum_children` is a boolean that resolves from the ledger, the shared file, and then the default `false`. Read the effective value with `config get points.sum_children`. Use `config set --ledger points.sum_children true` to enable it in one ledger.

When enabled, creating or reparenting a child or editing its Point can update a hierarchy-0 parent. The total counts all unarchived direct children, including completed ones. A parent's Point is updated when it is empty or equals the previous total, within floating-point tolerance. A different parent value is preserved, and a total with no estimated children leaves the parent alone. Hierarchy-1 issues such as EPIC and THEME are outside this calculation. Archive and restore leave totals alone. Each parent update shares the child's operation group and appears in the parent's history and version.

### Point suggestions

`model`, `scale`, `timeout_seconds`, and `external` resolve from the ledger, then the shared file, then the built-in default. The model name cannot start with `-`. Set `command`, `guide_file`, and `guide_heading` in the data directory's shared `config.toml`. A value for any of those three keys in a ledger's `local/config.toml` stops point suggestions with an error. Move the intended values to the shared file and remove the old entries with `config unset --ledger`.

**Issue titles and descriptions, parent and sibling titles, and child titles are sent through the configured external command (Claude Code by default), which can send them to an external service.** This happens only when explicitly running `points suggest` or `:points suggest` and only for issues that need an external estimate. The prompt includes the guide and open siblings' example points as context. Comments are excluded. Use CLI `--no-estimate` to use child totals and local rules alone.

To disable external sending for a ledger, use `rs-tickets --store work config set --ledger points.suggest.external false`. The CLI and TUI still use child totals and rules and show remaining issues as `undecided`. The estimator does not start, and the CLI skips the sending notice. A non-Boolean effective value or an unreadable configuration file also disables sending.

```toml
[points.suggest]
external = true
model = "sonnet"
guide_file = "~/estimation.md"
guide_heading = "Point estimates"
scale = [1, 2, 3, 5, 8, 13]
timeout_seconds = 180
# command = ["/path/to/estimator", "--json"]
```

- `command` is an optional program and argument array. The program starts directly, in an empty temporary directory, and receives the prompt on stdin and returns JSON on stdout. If you set it, its arguments are used as supplied and `model` is ignored. Otherwise, the built-in command uses `claude -p --model sonnet` with tools, session persistence, MCP discovery, and setting sources disabled, and requests schema-constrained JSON.
- `guide_file` is Markdown. A leading `~` expands to the user's home directory. Without a file, the built-in guide uses relative estimates and treats 8 as about six hours. `guide_heading` optionally selects the first heading that starts with the given text, through the next heading of the same or higher level. Headings inside code blocks are ignored. Unreadable guides and missing headings produce errors.
- `scale` lists allowed finite, non-negative estimates. A response outside the scale is undecided. `timeout_seconds` caps each call. Batches contain at most 15 issues, with up to three calls in parallel.

Use `config get/set/unset` for the keys in the [table above](#rs-tickets-config). The defaults for external sending, model, and timeout appear in `config get`. Unset guide fields appear as `null` in JSON. Edit `scale` in TOML.

### Editor

The TUI opens an external editor for `e` (description) and `c` (comment). The command is chosen in this order, skipping empty values:

1. `[tui] editor` in `config.toml`.
2. The `VISUAL` environment variable.
3. The `EDITOR` environment variable.
4. `vi`.

The command is split on whitespace into a program and its arguments, and the path of a temporary Markdown file is appended, so `code -w` runs `code -w /tmp/rs-tickets-editor-….md`. Quotes are not interpreted. The editor must exit with status 0; when it returns, an unchanged file means "no change" and nothing is written. The temporary file is created with mode 0600 and removed afterwards.

The settings screen of the TUI (`6`) edits `[tui] editor`. It refuses a program that is neither an existing path nor found on `PATH`; an empty value removes the key.

### snapshot

`path` is where the dashboard snapshot (`rs-tickets.snapshot/v1`, see the [JSON output contract](json.md)) is written. When it is set, every successful command that changes the database, and every write from the TUI, rewrites the snapshot. Read-only commands such as `log` do not. In a ledger, `path` is read from the ledger's `local/config.toml`, so every ledger writes its own snapshot, a machine without `path` writes none, and a sync that imported or renumbered anything rewrites it too. The file is written to a temporary file in the same directory and renamed into place. The directory must exist. A failure is reported as a warning and does not roll back the change.

### backup

`mirrors` lists directories that receive a copy of each backup. For each mirror:

- If the mirror's parent directory does not exist (for example, an unmounted volume), it is skipped and reported in `skipped_mirrors`; the command still succeeds.
- Otherwise the directory is created if needed, the day's database file and JSON Lines directory are copied as plain files under temporary names and renamed, and the same retention is applied there.

Retention, applied to the backup directory and to each mirror, keeps:

- the 14 most recent backup dates, and
- the earliest backup date of each of the 12 most recent months.

Only files named `tickets-YYYYMMDD.db` and directories named `jsonl-YYYYMMDD` are considered; anything else in the directory is left alone. A second backup on the same day replaces that day's files.

The backup directory itself is set with `backup --dir`. Without it, a ledger uses its own `local/backups/`, and a single file uses `backups/` under the platform data directory, even when `--db` points elsewhere. In a ledger, `mirrors` is read from the ledger's `local/config.toml`. The file names do not include the ledger's name, so give each ledger mirror directories of its own:

```toml
# ~/.local/share/rs-tickets/stores/personal/local/config.toml
[backup]
mirrors = ["/Volumes/backup/rs-tickets-backups/personal"]
```

### render

`font` is a TrueType or OpenType file (`.ttf`, `.otf`, `.ttc`; face index 0 is used). When it is set, that exact path is used. If the configured file cannot be read or parsed, `render` fails with an error that names the path; it does not fall back.

Without `font`, `render` uses the first file that exists and parses in this platform-specific order:

- macOS: `/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc`, `/System/Library/Fonts/Hiragino Sans GB.ttc`, `/Library/Fonts/Arial Unicode.ttf`, `/System/Library/Fonts/Supplemental/Arial Unicode.ttf`.
- Linux: `/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc`, `/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc`, `/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc`, `/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc`, `/usr/share/fonts/opentype/ipafont-gothic/ipagp.ttf`, `/usr/share/fonts/truetype/fonts-japanese-gothic.ttf`, `/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf`. The last entry is a fallback and does not cover Japanese.
- Windows: `%WINDIR%\Fonts\YuGothM.ttc`, `%WINDIR%\Fonts\meiryo.ttc`, `%WINDIR%\Fonts\msgothic.ttc`, `%WINDIR%\Fonts\arial.ttf`. If `WINDIR` is unset, `C:\Windows` is used.

If no candidate is usable, `render` fails, lists every path it tried, and asks you to set `[render] font` in `config.toml`. Missing glyphs in an otherwise valid font retain the renderer's existing fallback behavior.

## Running `recur` daily

`recur run` is designed for a once-per-day scheduler. It is idempotent, so rerunning it is safe. Ensure the scheduler can find both `rs-tickets` and the intended database; use an absolute `--db` path when it does not use the default data directory.

Cron, every day at 06:00:

```cron
0 6 * * * rs-tickets --db /path/to/tickets.db recur run
```

launchd `ProgramArguments` for a daily calendar interval:

```xml
<key>ProgramArguments</key><array><string>/usr/local/bin/rs-tickets</string><string>--db</string><string>/path/to/tickets.db</string><string>recur</string><string>run</string></array>
<key>StartCalendarInterval</key><dict><key>Hour</key><integer>6</integer><key>Minute</key><integer>0</integer></dict>
```

Windows Task Scheduler, every day at 06:00:

```bat
schtasks /Create /SC DAILY /ST 06:00 /TN "rs-tickets recur" /TR "rs-tickets --db C:\path\to\tickets.db recur run"
```

## Environment variables

| Variable | Meaning |
|---|---|
| `RS_TICKETS_DB` | Path of a single-file database when neither `--db`, `--store`, nor a key with a ledger name is given. |
| `RS_TICKETS_STORE` | Name of the ledger to use when the command line names none and `RS_TICKETS_DB` is unset. See [Which ledger a command uses](sync.md#which-ledger-a-command-uses). |
| `RS_TICKETS_NO_AUTO_SYNC` | When set to anything but empty or `0`, writes, creates, and the TUI start no background sync, as with `[sync] auto = false`. |
| `HOME` | Base of the default database path and default backup directory on Linux and macOS. |
| `APPDATA` | Base of the default database path and default backup directory on Windows. |
| `WINDIR` | Base of the Windows font candidates; defaults to `C:\Windows`. |
| `VISUAL`, `EDITOR` | Editor fallbacks for the TUI (see [Editor](#editor)). |
| `PATH` | Used to check the editor entered on the TUI settings screen. |
| `RS_TICKETS_JIRA_EMAIL`, `RS_TICKETS_JIRA_TOKEN` | Jira credentials for `import`. See [Jira import](import.md#jira-import). |
| `RS_TICKETS_NOW` | An RFC 3339 time that replaces the current time. Intended for tests and reproducible examples. |

There is no environment variable for the language; pass `--lang ja` for Japanese output.

## Obsidian

```toml
[obsidian]
vault_name = "MyVault"
vault_path = "~/notes/MyVault"
frontmatter_keys = ["tickets"]
exclude = [".obsidian", ".trash", "node_modules"]
opener = ""
```

`vault_name` builds wikilink URIs. `vault_path` enables recursive frontmatter lookup and expands `~`. The shown `frontmatter_keys` and `exclude` values are the defaults. Directories whose names start with `.` are always skipped, independently of `exclude`. An empty `opener` uses the platform default: `open` on macOS, `xdg-open` on Linux and `explorer` on Windows. The opener is started directly, never through a shell, and only plain `obsidian://` URIs without whitespace, control characters or quotes are passed to it. `RS_TICKETS_OPENER` overrides it and receives the URI as one argument. Without this section, existing `obsidian://` description links can still open; wikilinks are displayed without an openable URI.

With ledgers, a frontmatter value such as `TASK-12` names an issue of the default ledger (a single file also reads such values), and `work:TASK-12` names an issue of the ledger `work`. Each ledger shows only the notes that name its own issues.
