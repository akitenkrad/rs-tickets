**English** | [日本語](configuration.ja.md)

# Configuration

`rs-tickets` keeps all data in one SQLite file. Optional settings live in a `config.toml` next to that file.

## Database location

The database is chosen in this order:

1. `--db PATH`.
2. The `RS_TICKETS_DB` environment variable.
3. `$HOME/.local/share/rs-tickets/tickets.db` on Linux and macOS, or `%APPDATA%\rs-tickets\tickets.db` on Windows.

The file and its parent directory are created on first use. The default data directory is `$HOME/.local/share/rs-tickets/` on Linux and macOS and `%APPDATA%\rs-tickets\` on Windows. It contains:

```text
rs-tickets/
├── tickets.db        # the database (SQLite, WAL mode)
├── config.toml       # optional settings
└── backups/          # `backup` output and pre-migration copies
```

When the program opens a database with an older schema, it first writes a copy to `backups/pre-migrate-v<N>-<time>.db` in the database's directory and then migrates it.

## config.toml

The configuration file is always `config.toml` in the same directory as the selected database. With `--db ./work/tickets.db`, it is `./work/config.toml`. A missing file means every setting has its default. An invalid file, or a value of the wrong type, makes every command that reads it fail with an `invalid` error that names the key.

All keys are optional:

```toml
[tui]
default_jql = "project = DEMO AND statusCategory != Done ORDER BY due ASC"
editor = "code -w"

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
| `snapshot.path` | string | `snapshot` without `--out`, and the automatic snapshot after each write | No automatic snapshot |
| `backup.mirrors` | array of strings | Extra copies made by `backup` | No mirrors |
| `render.font` | string | Text in `render` PNG files | First usable platform candidate listed below |

Relative paths in `snapshot.path`, `backup.mirrors`, and `render.font` are resolved against the current working directory of the command, not the directory of `config.toml`. Use absolute paths.

The file is read on every command; there is nothing to reload. The only setting the program writes itself is `tui.editor`, from the TUI's settings screen. That write keeps comments, formatting, and unknown sections.

### tui

`default_jql` is the query the TUI starts with. The order is: `tui --jql`, then `default_jql`, then `project = <first project> AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC`. See [Query language](query.md).

### Editor

The TUI opens an external editor for `e` (description) and `c` (comment). The command is chosen in this order, skipping empty values:

1. `[tui] editor` in `config.toml`.
2. The `VISUAL` environment variable.
3. The `EDITOR` environment variable.
4. `vi`.

The command is split on whitespace into a program and its arguments, and the path of a temporary Markdown file is appended, so `code -w` runs `code -w /tmp/rs-tickets-editor-….md`. Quotes are not interpreted. The editor must exit with status 0; when it returns, an unchanged file means "no change" and nothing is written. The temporary file is created with mode 0600 and removed afterwards.

The settings screen of the TUI (`4`) edits `[tui] editor`. It refuses a program that is neither an existing path nor found on `PATH`; an empty value removes the key.

### snapshot

`path` is where the dashboard snapshot (`rs-tickets.snapshot/v1`, see the [JSON output contract](json.md)) is written. When it is set, every successful command that changes the database, and every write from the TUI, rewrites the snapshot. The file is written to a temporary file in the same directory and renamed into place. The directory must exist. A failure is reported as a warning and does not undo the change.

### backup

`mirrors` lists directories that receive a copy of each backup. For each mirror:

- If the mirror's parent directory does not exist (for example, an unmounted volume), it is skipped and reported in `skipped_mirrors`; the command still succeeds.
- Otherwise the directory is created if needed, the day's database file and JSON Lines directory are copied as plain files under temporary names and renamed, and the same retention is applied there.

Retention, applied to the backup directory and to each mirror, keeps:

- the 14 most recent backup dates, and
- the earliest backup date of each of the 12 most recent months.

Only files named `tickets-YYYYMMDD.db` and directories named `jsonl-YYYYMMDD` are considered; anything else in the directory is left alone. A second backup on the same day replaces that day's files.

The backup directory itself is set with `backup --dir`; without it, the directory is `backups/` under the platform data directory, even when `--db` points elsewhere.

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
| `RS_TICKETS_DB` | Database path when `--db` is not given. |
| `HOME` | Base of the default database path and default backup directory on Linux and macOS. |
| `APPDATA` | Base of the default database path and default backup directory on Windows. |
| `WINDIR` | Base of the Windows font candidates; defaults to `C:\Windows`. |
| `VISUAL`, `EDITOR` | Editor fallbacks for the TUI (see [Editor](#editor)). |
| `PATH` | Used to check the editor entered on the TUI settings screen. |
| `RS_TICKETS_JIRA_EMAIL`, `RS_TICKETS_JIRA_TOKEN` | Jira credentials for `import`. See [Jira import, export, and backup](import.md). |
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
