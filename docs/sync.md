**English** | [日本語](sync.ja.md)

# Ledgers and git sync

Out of the box, `rs-tickets` keeps everything in one SQLite file on one machine. A **ledger** lets the same tickets be read and written on several machines (macOS, Linux, Windows) by carrying them through a git repository, and lets you keep several independent sets of tickets, such as a personal one and a work one, side by side.

Nothing changes until you create a ledger. The single file keeps working as before, and `--db` and `RS_TICKETS_DB` always name a single file that does not sync.

## Contents

- [What a ledger is](#what-a-ledger-is)
- [Creating and getting ledgers](#creating-and-getting-ledgers)
- [Managing ledgers](#managing-ledgers)
- [Which ledger a command uses](#which-ledger-a-command-uses)
- [Keys with a ledger name](#keys-with-a-ledger-name)
- [Reading across ledgers](#reading-across-ledgers)
- [Synchronization](#synchronization)
- [Concurrent edits](#concurrent-edits)
- [Renumbered keys and sprints](#renumbered-keys-and-sprints)
- [git requirements](#git-requirements)
- [Moving an existing database into a ledger](#moving-an-existing-database-into-a-ledger)
- [Limitations](#limitations)

## What a ledger is

A ledger is a directory that is also a git working tree. Every write appends a line to an **operation log** that belongs to the machine that wrote it; the SQLite database is built from the logs of every machine and is only a local copy. Each machine writes its own log files. Use `rs-tickets sync` to fetch, validate, and merge another machine's writes.

Ledgers live under `stores/` in the data directory (`$HOME/.local/share/rs-tickets/` on Linux and macOS, `%APPDATA%\rs-tickets\` on Windows):

```text
rs-tickets/
├── stores.toml                 # registered ledgers and the default (this machine only)
├── config.toml                 # settings that do not depend on the ledger
├── tickets.db                  # the single file, used when no ledger is chosen
└── stores/
    └── personal/               # one ledger = one git working tree
        ├── ledger.toml         # ledger id, name, format version (committed)
        ├── .gitattributes      # "* -text": line endings are never converted
        ├── .gitignore          # "local/"
        ├── inbox/              # files waiting for `import inbox` (optional)
        ├── ops/
        │   └── <replica-id>/   # one directory per machine; only that machine writes here
        │       ├── replica.toml          # replica id, host name, creation time
        │       ├── 0000-genesis.jsonl    # the whole state at `store init --from`
        │       └── 2026-12.jsonl         # one append-only file per month
        └── local/              # this machine only (not committed)
            ├── tickets.db      # the database built from the logs
            ├── config.toml     # snapshot, backup mirrors, and sync settings of this ledger
            ├── sync.log, sync-state.json, sync.lock
            ├── inbox-archive/  # copies of the files `import inbox` removed
            └── backups/        # `backup` output, pre-migration and pre-rebuild copies
```

A machine gets its **replica id** when it first writes in the ledger (or when it creates the ledger). The host name in `replica.toml` is only for display.

## Creating and getting ledgers

```text
rs-tickets store init <NAME> [--from <DB>] [--remote <URL>]
rs-tickets store clone <NAME> <URL>
```

Ledger names match `[a-z][a-z0-9-]*`. A ledger is always created at `<data directory>/stores/<NAME>` and registered in `stores.toml`. Neither command makes the new ledger the default; use [`store default`](#managing-ledgers).

**`store init`** creates a ledger and makes the directory a git repository on the branch `main` with one first commit.

- Without `--from`, the ledger starts empty.
- With `--from <DB>`, the whole state of an existing database becomes the ledger's starting point, its **genesis** (`ops/<replica>/0000-genesis.jsonl`). The source file is only read: it is copied read-only, and the copy is migrated. A database rebuilt from the genesis alone must match the copy; if it does not, the command fails and leaves nothing behind. The output lists what turning the database into a ledger changed (sync bookkeeping such as field clocks).
- With `--remote <URL>`, the remote is added as `origin` and the first commit is pushed to `main`. Use an empty repository, for example a new private GitHub repository without a README. If the push fails, the ledger is still created, the failure is reported as a warning, and the next sync pushes again.
- Without git, the ledger is still created, with a warning, but it is not a git repository and does not sync. `--remote` requires git.

A ledger created without `--remote` can get one later with plain git; the next `rs-tickets sync` pushes to it:

```sh
git -C ~/.local/share/rs-tickets/stores/work remote add origin git@github.com:me/tickets-work.git
rs-tickets --store work sync
```

**`store clone`** clones an existing ledger from its remote into `<data directory>/stores/<NAME>`, builds `local/tickets.db` from all of its logs, and registers it. It requires git. Before checkout, it checks that the commit does not track the reserved `local` path. If anything fails, what was made is removed and the ledger is left unregistered.

## Managing ledgers

```text
rs-tickets store list
rs-tickets store default <NAME>
rs-tickets store remove <NAME>
rs-tickets store which
```

| Command | What it does |
|---|---|
| `store list` | Lists the registered ledgers with their directory, `(default)`, and remote. `*` marks the ledger the current directory would use, and the last line says how it was chosen. If that choice fails (for example a `.rs-tickets.toml` naming an unregistered ledger), the list is still shown with the reason. |
| `store default <NAME>` | Makes a registered ledger the default. |
| `store remove <NAME>` | Removes the ledger from `stores.toml` (and `default`, if it was the default). The directory is kept. |
| `store which` | Shows the ledger or file chosen in the current directory, and why, without opening it. |

`stores.toml` is local to the machine and is rewritten atomically:

```toml
default = "personal"

[stores.personal]
path = "/home/me/.local/share/rs-tickets/stores/personal"

[stores.work]
path = "/home/me/.local/share/rs-tickets/stores/work"
```

A `path` starting with `~/` is expanded against `HOME`.

## Which ledger a command uses

Each command opens one ledger or file. The first of these that names one decides:

| Order | Source | Opens |
|---:|---|---|
| 1 | `--db <PATH>` | that single file (does not sync) |
| 2 | `--store <NAME>` | that ledger |
| 3 | a key with a ledger name, such as `work:TASK-12` | that ledger |
| 4 | `RS_TICKETS_DB` | that single file (does not sync) |
| 5 | `RS_TICKETS_STORE` | that ledger |
| 6 | `store = "<NAME>"` in the nearest `.rs-tickets.toml`, searched from the current directory upwards | that ledger |
| 7 | `default` in `stores.toml` | that ledger |
| 8 | nothing of the above | the single file `<data directory>/tickets.db` |

What is on the command line (1–3) always wins over the environment (4–5). These combinations are errors (exit status 1): `--db` with `--store`, `--db` with a key that has a ledger name, and `--store` with a key naming another ledger. A name that is not in `stores.toml` stops the command with exit status 1 and a hint to run `rs-tickets store clone <NAME> <URL>`.

`.rs-tickets.toml` marks a directory tree, such as a work repository, as belonging to a ledger. It is a pointer, not a ledger, and it needs only one key:

```toml
store = "work"
```

A file that is not valid TOML, or whose `store` is missing or not a valid name, is an error naming the file.

## Keys with a ledger name

Any issue key argument may carry a ledger name: `work:TASK-12` is `TASK-12` in the ledger `work`, and the key also selects that ledger (stage 3 above). A key without a name is looked up in the ledger the command uses. Different ledgers may have projects with the same key.

```sh
rs-tickets show work:TASK-12
rs-tickets transition work:TASK-12 Done
```

One command cannot touch two ledgers: `rs-tickets link personal:TASK-1 relates work:TASK-2` is refused, since links and parents across ledgers are not supported.

In Obsidian frontmatter (see [Configuration](configuration.md#obsidian)), a bare key such as `TASK-12` names an issue of the default ledger, and `work:TASK-12` an issue of the ledger `work`.

## Reading across ledgers

`list`, `stats`, and `pick` accept `--all-stores`:

```sh
rs-tickets list --all-stores --jql "statusCategory != Done ORDER BY due"
rs-tickets stats --all-stores
rs-tickets pick deploy --all-stores
```

- Every registered ledger is read. The results are merged, then ordered and cut by `--limit`.
- Keys are printed with the ledger name (`work:TASK-12`). In JSON, keys stay bare and each issue gets a `store` field; `stats` reports each ledger and a total (`rs-tickets.stats-all-stores/v1`). See the [JSON output contract](json.md).
- A ledger that cannot be opened is skipped with a warning on standard error.
- With no ledger registered, the single file is read.
- `--all-stores` cannot be combined with `--db` or `--store`. Writing commands never act on several ledgers.

In the TUI, `A` shows every ledger and `L` switches ledgers; see [Terminal UI](tui.md#ledgers).

## Synchronization

### Automatically, after every write

In a ledger, every successful write command (and every write from the TUI):

1. appends the operations to this machine's log and applies them to the local database,
2. commits the log file to the local git repository, and
3. starts `rs-tickets sync` as a detached background process and returns at once.

Steps 2 and 3 never fail the write. If git is missing, the write is kept and committed by a later sync, and a warning is printed. When a sync fails, the failure is written to `local/sync.log` and `local/sync-state.json`, and every following command prints one warning line until a sync succeeds.

The background sync starts only when the ledger has a remote, `[sync] auto` is not `false`, and `RS_TICKETS_NO_AUTO_SYNC` is unset (or `0`).

Creating an issue or a sprint first tries a short fetch of the other machines' work (at most `[sync] create_fetch_timeout_ms`, 3 seconds by default), so that the new number follows theirs. If the fetch is slow, fails, or another sync is running, the create goes ahead without it.

### `sync`

```text
rs-tickets sync
rs-tickets sync status
rs-tickets sync verify
rs-tickets sync rebuild
```

`sync` runs in the foreground. It fetches and checks the incoming commit, commits any outstanding local writes, merges, applies the new operations of other machines, renumbers what this machine has to (see [below](#renumbered-keys-and-sprints)), and pushes. When another machine pushed first, it starts again from the fetch, up to three pushes. It prints how many operation groups it imported and how many commits it pushed. Without a remote it only commits.

The top-level `local` path is reserved for this machine. Sync rejects a remote commit that tracks `local` in any letter case, including a directory, file, symlink, or submodule. It stops before merging or pushing. Remove the entry from the remote branch tip before retrying. This check also applies to background sync, the merge before a create, and inbox import.

Only one sync runs per ledger at a time (an OS file lock on `local/sync.lock`). A sync that finds the lock taken asks the running one to go round once more and reports `busy`. If the sync imported or renumbered anything, the ledger's snapshot is written again.

| Command | What it does |
|---|---|
| `sync status` | Shows the remote, the commits not yet on the remote, the last success and failure, recent renumberings, and every known replica with its host and last clock value. |
| `sync verify` | Rebuilds a temporary database from the logs and compares it with the local one. Exits with status 1 when they differ and lists the differences. Warns on stderr if the ledger's current `HEAD` already tracks the reserved `local` path. |
| `sync rebuild` | Replaces the local database with one rebuilt from the logs, keeping the old one in `local/backups/pre-rebuild-<time>.db`. It carries over what exists only on this machine: Jira raw data, history from before the genesis, and the replica id. Use it when the database is damaged. |

All four need a ledger; with `--db` or `RS_TICKETS_DB` they fail.

### Settings

Sync settings live in the ledger's `local/config.toml` and can be changed with [`rs-tickets config`](configuration.md#rs-tickets-config):

```toml
[sync]
auto = true                    # false: writes do not start a background sync
tui_fetch_minutes = 5          # how often the TUI starts a background sync; 0 turns it off
tui_import_inbox = false       # import the inbox when the TUI opens or switches ledgers
create_fetch_timeout_ms = 3000 # how long a create waits for the fetch before it
```

| Key | Default | Meaning |
|---|---|---|
| `sync.auto` | `true` | `false` stops the background sync after writes, before creates, and from the TUI. `rs-tickets sync` still works. |
| `sync.tui_fetch_minutes` | `5` | Interval of the TUI's background sync while it is open. `0` turns the periodic sync off (the one at start-up still runs). |
| `sync.tui_import_inbox` | `false` | When `true`, the TUI's background sync at start-up and after switching ledgers imports the inbox first. Periodic syncs do not import it. |
| `sync.create_fetch_timeout_ms` | `3000` | Upper bound of the fetch before creating an issue or sprint. |

## Concurrent edits

Two machines may edit the same ledger offline. When their logs meet, every machine reaches the same state, whatever order the operations arrive in. Operations are ordered by a hybrid logical clock (wall-clock time, a counter, and the replica id).

- Each issue field (summary, description, status, priority, dates, points, parent, archived) keeps the value written last. Two machines editing different fields of one issue both keep their change.
- Labels, links, and sprint membership are sets: adding and removing on two machines at once keeps the addition.
- Comments written on different machines are all kept.
- Saved views and recurrence rules are replaced as a whole by the definition written last.
- Workflow rules are checked when an operation is made, not when it is merged. A merge can therefore leave an issue in a status the workflow would not allow; it is not rolled back.

`--if-version` compares with the version this machine knows when the command runs.

There is no undo; mistakes are corrected with ordinary writes, and the daily backups in `local/backups/` keep earlier states.

## Renumbered keys and sprints

Issue keys (`TASK-12`) and sprint numbers are sequential within a ledger. Two machines that create issues without syncing can hand out the same number. When their logs meet:

1. The issue whose claim to the number has the earliest clock value keeps it. Every machine agrees on this.
2. Until it is renumbered, the other issue is shown with a provisional key, `TASK-12~7Q2C` (the last four characters of its internal id), and can be addressed by it.
3. Only the machine that created the other issue renumbers it, to the next free number, after its next sync or before its next write command. The provisional key stays as an alias, so `rs-tickets show TASK-12~7Q2C` keeps working; `TASK-12` belongs to the issue that kept it.
4. Renumbering is reported on standard error (`TASK-12~7Q2C → TASK-15`), in `sync --json` (`rekeyed`), and in `sync status`. A renumbering made by a background sync is announced once by the next command.

Sprints follow the same rule. Until it is renumbered, the other sprint is shown as `12~7Q2C`; a sprint number on the command line names the sprint that kept the number, while the TUI can still open, plan, and complete the other one.

If an alias could mean more than one issue, the command lists the candidates and exits with status 1.

## git requirements

- The `git` command must be on `PATH`. rs-tickets runs it as a child process. On Windows, Git for Windows is enough.
- Authentication is whatever your git already uses: SSH keys, a credential helper, and so on. rs-tickets sets `GIT_TERMINAL_PROMPT=0`, so a missing credential makes the sync fail instead of waiting for input. Check that `git fetch` works in the ledger directory without a prompt.
- Commits are made as `rs-tickets <replica-id>@rs-tickets.invalid`, so your own name and e-mail address do not enter the ledger's history. Commit hooks are skipped; push hooks still run.
- The ledger uses the branch `main`. The remote should start empty and be private.

## Moving an existing database into a ledger

These steps move the single file into a ledger called `personal` and add a second machine.

1. **Back up the database.**

   ```sh
   rs-tickets backup --dir ~/rs-tickets-before-ledger
   ```

2. **Create an empty private repository** on GitHub (or any git server), without a README.

3. **Create the ledger from the database.** The source is only read.

   ```sh
   rs-tickets store init personal \
     --from ~/.local/share/rs-tickets/tickets.db \
     --remote git@github.com:me/tickets-personal.git
   ```

4. **Make it the default**, so that commands without `--store` use it:

   ```sh
   rs-tickets store default personal
   rs-tickets store which
   ```

5. **Move the ledger-specific settings.** For a ledger, `[snapshot]` and `[backup]` are read from the ledger's `local/config.toml`, not from the data directory's `config.toml` (see [Configuration](configuration.md#configuration-of-a-ledger)). Set the snapshot path again:

   ```sh
   rs-tickets config set snapshot.path ~/notes/Dashboard/_data/rs-tickets.snapshot.json
   ```

   `backup` without `--dir` now writes to the ledger's `local/backups/`. If you use `[backup] mirrors`, write it into `~/.local/share/rs-tickets/stores/personal/local/config.toml` by hand, pointing at a directory of this ledger alone, for example `mirrors = ["/Volumes/backup/rs-tickets-backups/personal"]`. Scheduled jobs that pass `--db` or set `RS_TICKETS_DB` keep using the old file; change them to `--store personal` or drop the option.

6. **On the second machine**, install the same version of rs-tickets, make sure `git fetch` from the repository works without a prompt, and run:

   ```sh
   rs-tickets store clone personal git@github.com:me/tickets-personal.git
   rs-tickets store default personal
   ```

   Set `snapshot.path` there too if that machine should write a snapshot. A machine without one writes none.

After the move, leave the old `tickets.db` alone: writes to it do not reach the ledger. It stays useful as a backup.

The Jira raw data (`import_raw`) and the issue history recorded before the move are not part of the genesis. They remain in the database of the machine that ran `store init` (and `sync rebuild` there keeps them). On other machines, the history of each issue starts at the move.

## Limitations

- **No physical issue deletion.** Deleting an issue archives it.
- **No links or parents across ledgers.** One command cannot name keys of two ledgers.
- **`import jira` and `restore` are refused in a ledger**, because they write outside the operation log. Run them on a single file with `--db`. `import file` and `import inbox` write through the log and work in a ledger; see [Importing issue files](import.md#importing-issue-files).
- **Backups are per ledger.** `backup` without `--dir` writes to the ledger's `local/backups/`. The file names (`tickets-YYYYMMDD.db`, `jsonl-YYYYMMDD/`) do not include the ledger's name, so point each ledger's `[backup] mirrors` (in its `local/config.toml`) at a directory of its own, such as `/Volumes/backup/rs-tickets-backups/personal`.
- **Newer formats stop the sync.** An operation this version does not know stops the sync with a request to update rs-tickets; it is never skipped. A `ledger.toml` with a newer format is refused.
