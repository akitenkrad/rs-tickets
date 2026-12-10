**English** | [日本語](import.ja.md)

# Jira import, export, and backup

Jira network access is optional and disabled in the default build. Install with the `jira-import` feature to enable fetch and verify:

```sh
cargo install rs-tickets --features jira-import
```

The `import` command is present without the feature. `--phase convert` continues to convert previously fetched rows without network access; fetch, `--phase all`, and `import verify` instead print the installation command above.

## Jira credentials

`rs-tickets` never accepts a Jira API token as a command-line argument. Set both `RS_TICKETS_JIRA_EMAIL` and `RS_TICKETS_JIRA_TOKEN` for a temporary session, or create a macOS generic-password item named `rs-tickets-jira`. Its `acct` attribute is the Jira email address and its password is the API token. Prefer Keychain Access when creating the item so the token does not enter shell history.

## Fetch and convert separately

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
