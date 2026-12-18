<p align="center"><img src="docs/assets/hero.svg" width="100%"></p>

**English** | [日本語](README.ja.md)

# rs-tickets

`rs-tickets` is a local-first issue tracker for the terminal. Projects, issues, sprints, and their full history live in a single SQLite file that you own; there is no server and no account. To use the same tickets on several machines, keep them in a ledger that syncs through a git repository you choose. You work with it through a scriptable command-line interface with stable JSON output, a JQL-like query language, and an interactive terminal UI with an issue tree, a sprint board, and a WBS Gantt chart.

## Features

- Epics, tasks, bugs, and subtasks in a three-level hierarchy, with configurable issue types, statuses, workflows, and required fields
- A JQL-like query language for listing, counting, and sorting issues
- Project-local named views shared by the TUI and CLI, including filters, sorting, completed, and backlog state
- A terminal UI with issue list, detail, sprint, WBS, and settings screens, including filters, sorting, and terminal-image charts, with QWERTY or Dvorak movement keys and a one-key status change
- Sprints with start, completion, carry-over, and burndown
- Two-table sprint planning with completed-point velocity
- Obsidian links and vault frontmatter reverse lookup
- Daily, weekly, and monthly recurring issue rules with horizon-based, idempotent generation
- Optimistic locking (`--if-version`) and a change history for every issue
- Read-only recent-operation history from the CLI (`log`)
- Stable JSON output (`--json`) and exit statuses for scripts
- Online backups with retention and mirrors, deterministic JSON Lines export and restore, and dashboard snapshots
- Optional ledgers that sync through git across macOS, Linux, and Windows, without merge conflicts and usable offline, with several independent ledgers side by side
- Issue import from CSV, JSON, JSONL, TOML, and YAML files, or from files left in a ledger's `inbox/`
- English and Japanese output (`--lang ja`) and optional Jira Cloud import through the `jira-import` feature

## Install

Requires a Rust toolchain.

```sh
cargo install rs-tickets --locked
```

From a clone of this repository, use `cargo install --locked --path .` instead.

Prebuilt binaries for Linux (x86_64, aarch64), macOS (Apple silicon, Intel), and Windows (x86_64) are attached to each [GitHub release](https://github.com/akitenkrad/rs-tickets/releases); they need no Rust toolchain.

To include Jira Cloud fetching and verification, enable the optional feature:

```sh
cargo install rs-tickets --locked --features jira-import
```

## Quick start

The database is created on first use at `$HOME/.local/share/rs-tickets/tickets.db` on Linux and macOS, or `%APPDATA%\rs-tickets\tickets.db` on Windows. Pass `--db PATH` to use another file. To sync between machines, see [Ledgers and git sync](docs/sync.md).

```sh
rs-tickets project create DEMO --name "Demo"
rs-tickets create --project DEMO --type Task --summary "Write the README" --due 2026-12-20
rs-tickets list --jql "project = DEMO AND statusCategory != Done"
rs-tickets transition DEMO-1 "In Progress"
rs-tickets tui
```

## Documentation

- [Command reference](docs/cli.md)
- [Query language](docs/query.md)
- [Terminal UI](docs/tui.md)
- [Configuration](docs/configuration.md)
- [Ledgers and git sync](docs/sync.md)
- [Projects, keys, and issue types](docs/projects.md)
- [Importing issues, export, and backup](docs/import.md)
- [JSON output contract](docs/json.md)
- [Development](docs/development.md)

## License

This project is licensed under the [MIT License](LICENSE).
