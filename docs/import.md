**English** | [日本語](import.ja.md)

# Importing issues, export, and backup

## Contents

- [Importing issue files](#importing-issue-files)
  - [Records](#records)
  - [Defaults](#defaults)
  - [Formats](#formats)
  - [Checking before writing](#checking-before-writing)
  - [The inbox of a ledger](#the-inbox-of-a-ledger)
- [Jira import](#jira-import)
- [Deterministic export and restore](#deterministic-export-and-restore)
- [Backup and mirrors](#backup-and-mirrors)

## Importing issue files

`import file` creates issues from a CSV, JSON, JSONL, TOML, or YAML file:

```sh
rs-tickets import file issues.csv --project DEMO --default-start 2026-12-15 --default-due 2026-12-31
rs-tickets import file issues.yaml --dry-run
generate-issues | rs-tickets import file - --format jsonl
```

The format comes from the extension (`.csv`, `.json`, `.jsonl`, `.toml`, `.yaml`, `.yml`). `--format` overrides it and is required when the path is `-` (standard input).

Every import creates new issues. Importing the same file twice creates the issues twice; nothing matches records with issues that already exist. Status and sprint cannot be given in a file: issues start in their project's initial status, and you change them afterwards with `transition` and `sprint add`.

`import file` works in a [ledger](sync.md) and in a single database file. In a ledger, the issues are written to the operation log as one group and synchronized like any other write.

`import formats` prints the fields, the defaults, and a complete example for each format. It does not open a database:

```sh
rs-tickets import formats          # the list of formats
rs-tickets import formats toml     # one format in detail
rs-tickets --json import formats csv
```

### Records

Each record becomes one issue.

| Field | Required | Meaning |
|---|---|---|
| `summary` | yes | Issue summary |
| `type` | no | Issue type. Aliases are accepted |
| `project` | no | Project key |
| `parent` | no | Key of an **existing** issue to use as the parent |
| `ref` | no | Name for this record, used only within the file |
| `parent_ref` | no | `ref` of another record in the same file to use as the parent |
| `priority` | no | A priority from the project's list |
| `start`, `due` | no | Dates in `YYYY-MM-DD` form |
| `points` | no | Numeric estimate |
| `labels` | no | List of labels |
| `description` | no | Markdown description |

- `parent` and `parent_ref` cannot both be given: `parent` names an issue already in the database, `parent_ref` names a record in the same file. Parents in the file are created before their children, in file order.
- An unknown field is an error, so that a misspelt column does not disappear silently.
- The type is decided in this order: the record's `type`; `SUBTASK` when the `parent_ref` parent is a `TASK` or `BUG`; the file's default type; `--default-type`; otherwise `TASK`.
- Fields that a project requires (for example `due` and `start` for `TASK`) must be present after the defaults below are applied.

### Defaults

A value missing from a record is taken from the file's `defaults`, and then from the command's arguments:

| Default | Key in `defaults` | Argument |
|---|---|---|
| Project | `project` | `--project` |
| Parent | `parent` | `--parent` (used when a record has neither `parent` nor `parent_ref`) |
| Type | `type` | `--default-type` |
| Due date | `due` | `--default-due` |
| Start date | `start` | `--default-start` |
| Priority | `priority` | `--default-priority` |
| Story points | `points` | `--default-points` |
| Description | `description` | `--default-description` |
| Labels | `labels` | `--default-label`, repeated (used only when a record has no `labels`; lists are not merged) |

- The order is **record, then file `defaults`, then arguments**. A file can therefore override the arguments, which matters for the inbox, where the same arguments apply to every file.
- Defaults fill optional fields too. Without a default, an optional field stays empty and a required one is an error.
- A record whose start date falls after its due date once defaults are applied is an error.
- A record with no project anywhere is an error, and so is an unknown key in `defaults`.
- Only JSON, TOML, and YAML files can hold `defaults`. For CSV and JSONL, use the arguments and the values on each row.

### Formats

**CSV.** The first row is the header and names the columns; the other rows are records. Separate several labels in one cell with `;`. A description with line breaks uses ordinary CSV quoting. A UTF-8 byte-order mark is accepted.

```csv
summary,type,project,ref,parent_ref,start,due,labels
Article series,EPIC,DEMO,series,,2026-12-15,2026-12-31,planning
Draft the first article,TASK,DEMO,,series,2026-12-15,2026-12-20,paper;draft
```

**JSON.** Either an array of records, or an object with `defaults` and `issues`.

```json
{
  "defaults": {"project": "DEMO", "start": "2026-12-15", "due": "2026-12-31"},
  "issues": [
    {"summary": "Article series", "type": "EPIC", "ref": "series"},
    {"summary": "Draft the first article", "parent_ref": "series", "due": "2026-12-20", "labels": ["paper", "draft"]}
  ]
}
```

**JSONL.** One record per line. Empty lines are skipped.

```json
{"summary": "Draft the first article", "project": "DEMO", "start": "2026-12-15", "due": "2026-12-20"}
{"summary": "Review the first article", "project": "DEMO", "start": "2026-12-15", "due": "2026-12-22"}
```

**TOML.** An optional `[defaults]` table and one `[[issue]]` table per record. Dates may be TOML dates or quoted strings; a date with a time is an error.

```toml
[defaults]
project = "DEMO"
start = 2026-12-15

[[issue]]
summary = "Article series"
type = "EPIC"
ref = "series"
due = 2026-12-31

[[issue]]
summary = "Draft the first article"
parent_ref = "series"
due = 2026-12-20
labels = ["paper", "draft"]
```

**YAML.** Either a list of records, or a mapping with `defaults` and `issues`. A file must hold a single document (no `---` separating several).

```yaml
defaults:
  project: DEMO
  start: 2026-12-15
issues:
  - summary: Article series
    type: EPIC
    ref: series
    due: 2026-12-31
  - summary: Draft the first article
    parent_ref: series
    due: 2026-12-20
    labels: [paper, draft]
```

### Checking before writing

All records are checked before anything is written. If any record has a problem, no issue is created, and every problem is reported with its position (the line for CSV and JSONL, the record's number for JSON, TOML, and YAML (`issue #1`; an index from 0 in JSON output), or `defaults`) and its field. The exit status is 1; with `--json` the report is an `rs-tickets.error/v1` on standard error with the problems in `details.problems`.

The checks cover the shape of each value, the type, the priority, the required fields, the parent and the allowed hierarchy, duplicate `ref` names, and `parent_ref` names that are undefined or form a cycle.

`--dry-run` runs the same checks and prints the keys the issues would receive, without writing anything. A file that passes is created in a single write with those keys, unless another write takes a number first.

### The inbox of a ledger

`import inbox` imports the files placed in the `inbox/` directory of a ledger's repository. You can add a file there from another machine, or from the GitHub web interface on a phone, and import it later:

```sh
rs-tickets import inbox --dry-run
rs-tickets --store work import inbox --default-start 2026-12-15
```

- It uses the ledger chosen in the usual way ([Which ledger a command uses](sync.md#which-ledger-a-command-uses)), so `--store` selects another ledger. It needs a ledger with a remote; it is refused for a single database file and for a ledger without a remote.
- It takes the same default arguments as `import file`. To give one file its own project or dates, write them in the file's `defaults` or records; file and directory names are not read.
- It brings the ledger up to date first, then reads the files committed in `inbox/` (the files in `HEAD`; files you created or staged but did not commit are not read). Subdirectories, names starting with `.` or `_` (such as `.gitkeep` or `_README.md`), symbolic links, and unknown extensions are skipped and listed as ignored, with the reason. Files over 10 MiB are not read.
- Files are processed one at a time in name order, each independently.

For each file that passes the checks, rs-tickets copies it to `local/inbox-archive/`, commits its removal from `inbox/`, pushes that commit, and only then creates the issues. A file that fails the checks stays in `inbox/`; fix it and run the command again.

Because every import creates new issues, two machines must not both import the same file. The removal settles it: only the machine whose removal reaches the remote first creates the issues. The other machine finds the file gone, withdraws its own removal, and reports the file as `claimed_elsewhere`.

Each file ends with one of these statuses:

| Status | Meaning |
|---|---|
| `imported` | Removed from the inbox and imported (with `--dry-run`: would be imported) |
| `invalid` | Failed the checks; the file is still in the inbox |
| `claimed_elsewhere` | Another machine imported it first |
| `push_failed` | The removal could not be pushed; it was withdrawn and the file is still in the inbox |
| `failed_after_claim` | The removal was pushed but the issues could not be created; import the copy in `local/inbox-archive/` with `import file` |

If any file is `invalid`, `push_failed`, or `failed_after_claim`, the exit status is 1. A file that failed after it was removed is not put back in the inbox, since another machine could then import it too.

## Jira import

Jira network access is optional and disabled in the default build. Install with the `jira-import` feature to enable fetch and verify:

```sh
cargo install rs-tickets --features jira-import
```

The `import` command is present without the feature. `--phase convert` continues to convert previously fetched rows without network access; fetch, `--phase all`, and `import verify` instead print the installation command above.

### Jira credentials

`rs-tickets` never accepts a Jira API token as a command-line argument. Set both `RS_TICKETS_JIRA_EMAIL` and `RS_TICKETS_JIRA_TOKEN` for a temporary session, or create a macOS generic-password item named `rs-tickets-jira`. Its `acct` attribute is the Jira email address and its password is the API token. Prefer Keychain Access when creating the item so the token does not enter shell history.

### Fetch and convert separately

Fetch stores only Jira JSON in `import_raw`; convert reads only those rows and does not access the network.

```sh
rs-tickets --db ./tickets.db --json import jira \
  --site example.atlassian.net --project DEMO --phase fetch

rs-tickets --db ./tickets.db --json import jira \
  --site example.atlassian.net --project DEMO --phase convert
```

Use `--phase all` to run both phases. `--since <RFC3339>` limits a fetch. `--dry-run` rolls back converted rows after producing the report. Field detection can be overridden with `--start-field`, `--sprint-field`, and `--points-field`.

Conversion exits with status 1 and lists `local_conflicts` if an issue has local events after its last import. It never removes issues that are missing from a full Jira fetch; the report lists them under `deleted`.

Verify counts against Jira after a complete import:

```sh
rs-tickets --db ./tickets.db --json import verify \
  --site example.atlassian.net --project DEMO
```

## Deterministic export and restore

```sh
rs-tickets --db ./tickets.db --json export --format jsonl --out ./export
rs-tickets --db ./restored.db --json restore ./export
```

Restore requires a database with no user data. Every table has one JSON Lines file, including `project_aliases.jsonl`, `issue_key_aliases.jsonl`, `operations.jsonl`, `views.jsonl`, `recur_rules.jsonl`, and `recur_occurrences.jsonl`, and `manifest.json` records schema version 6 and row counts. Exports from schema versions 1 through 5 can still be restored into the current database; data for tables introduced later starts empty.

## Backup and mirrors

```sh
rs-tickets --db ./tickets.db --json backup --dir ./backups
```

Without `--dir`, backups of a single file go to `backups/` under the platform data directory (`$HOME/.local/share/rs-tickets/` on Linux and macOS, `%APPDATA%\rs-tickets\` on Windows), and backups of a [ledger](sync.md) go to the ledger's `local/backups/`. Each run writes `tickets-YYYYMMDD.db` through SQLite's online backup API and `jsonl-YYYYMMDD/`. The command retains the most recent 14 daily generations and the first retained generation of each of the most recent 12 months.

Optional mirrors are read from `config.toml` beside the selected database:

```toml
[backup]
mirrors = ["/Volumes/backup/rs-tickets"]
```

If a mirror's parent is absent, the local backup succeeds and the JSON report lists the mirror in `skipped_mirrors`.
