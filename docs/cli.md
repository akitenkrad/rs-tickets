**English** | [日本語](cli.ja.md)

# Command reference

This page describes every command listed by `rs-tickets --help`. Top-level help groups commands by purpose and lists `help` last. Output schemas for `--json` are defined in the [JSON output contract](json.md) and are not repeated here. Queries passed to `--jql` use the language described in [Query language](query.md).

The examples use a project with the key `DEMO`. They omit `--db` and `--store`, so they act on the default database or ledger; add `--db PATH` to work on another file, or `--store NAME` to work in another [ledger](sync.md).

## Contents

- [Global options](#global-options)
- [Exit statuses and errors](#exit-statuses-and-errors)
- [Concepts](#concepts)
- Projects: [`project`](#project), [`status`](#status), [`priority`](#priority), [`workflow`](#workflow)
- Issues: [`create`](#create), [`duplicate`](#duplicate), [`show`](#show), [`edit`](#edit), [`transitions`](#transitions), [`transition`](#transition), [`comment`](#comment), [`link` and `unlink`](#link-and-unlink), [`log`](#log)
- Queries: [`list`](#list), [`view`](#view), [`stats`](#stats), [`pick`](#pick)
- Recurring issues: [`recur`](#recur)
- Sprints: [`sprint`](#sprint)
- Data: [`export`](#export), [`restore`](#restore), [`backup`](#backup), [`import`](#import), [`snapshot`](#snapshot), [`doctor`](#doctor)
- Interactive and charts: [`tui`](#tui), [`render`](#render)
- Ledgers and sync: [`store`](#store), [`sync`](#sync), [`config`](#config)

## Global options

Global options may be written before or after the command name.

| Option | Meaning |
|---|---|
| `--db <DB>` | SQLite database path: a single file that does not sync. Overrides every other way of choosing the database. Without any of them, `$HOME/.local/share/rs-tickets/tickets.db` is used on Linux and macOS, or `%APPDATA%\rs-tickets\tickets.db` on Windows. The file and its parent directory are created if missing. Cannot be combined with `--store`. |
| `--store <STORE>` | Ledger to open, by its name in `stores.toml`. Overrides `RS_TICKETS_DB`, `RS_TICKETS_STORE`, `.rs-tickets.toml`, and the default ledger. See [Which ledger a command uses](sync.md#which-ledger-a-command-uses). |
| `--json` | Print one compact JSON object on standard output instead of human-readable text. Errors become JSON on standard error. |
| `--lang <LANG>` | Language of human-readable output and error messages: `en` (default) or `ja`. |
| `--actor <ACTOR>` | Name recorded in the history of write operations. Default `cli`. The TUI always records `tui`. |
| `-h`, `--help` | Print help for the command. |
| `-V`, `--version` | Print the version. |

The database path also decides where `config.toml` is read: for a single file, it is the file next to the database; for a ledger, it is split between the data directory and the ledger. See [Configuration](configuration.md). `rs-tickets store which` shows which ledger or file the current directory uses.

In a ledger, every successful write is also committed to the ledger's git repository and a background sync is started; see [Synchronization](sync.md#synchronization). While syncing keeps failing, every command prints one warning line on standard error.

After every successful command that changes the database, `rs-tickets` writes the configured dashboard snapshot, if `[snapshot] path` is set. A snapshot failure is printed as a warning on standard error and does not roll back the change or alter the exit status.

## Exit statuses and errors

| Status | Meaning | JSON `code` values |
|---:|---|---|
| 0 | Success | — |
| 1 | Invalid input, unknown key, missing required field, hierarchy violation, workflow rejection, or query error | `invalid`, `not_found`, `missing_fields`, `hierarchy`, `workflow`, `query` |
| 2 | Optimistic-lock conflict (`--if-version` did not match) | `conflict` |
| 3 | Internal, I/O, or database error | `internal` |

With `--json`, an error is written to standard error as an `rs-tickets.error/v1` object and standard output stays empty:

```console
$ rs-tickets --json create --project DEMO --type Task --summary "Write the FAQ"
{"code":"missing_fields","details":{"fields":["due_date","priority"]},"message":"missing required fields: due_date, priority","schema":"rs-tickets.error/v1"}
```

## Concepts

**Projects and keys.** A project key consists of uppercase ASCII letters and digits and starts with a letter (`DEMO`, `WEB2`). Issues are numbered per project: `DEMO-1`, `DEMO-2`, and so on. A number is never reused.

**Issue types and hierarchy.** Each issue type has a hierarchy level:

| Level | Default types | Parent rule |
|---:|---|---|
| `1` | `Epic` | Cannot have a parent. |
| `0` | `Task`, `Bug` | Optional parent of level 1 in the same project. |
| `-1` | `Subtask` | Requires a parent of level 0 in the same project. |

`project create` also registers the aliases `エピック`, `タスク`, `バグ`, `サブタスク`, and `Sub-task`. Type names and aliases are matched case-insensitively. Only level-0 issues can be put into sprints; a subtask follows its parent's sprint.

**Statuses and categories.** Every status belongs to one of three categories: `new`, `indeterminate`, or `done`. A new project has `To Do` (`new`), `In Progress` (`indeterminate`), and `Done` (`done`). New issues start in the first `new` status. Moving into a `done` status sets the resolution time; moving out of it clears the resolution time.

**Priorities.** Each project has an ordered list whose position 0 is highest. New projects start with `Highest`, `High`, `Medium`, `Low`, and `Lowest`. Names are matched case-insensitively and stored with the project's configured spelling. A project may have no priorities; issues can always have no priority.

**Dates.** Start, due, and sprint dates use `YYYY-MM-DD`. A start date may not be after the due date. "Today" is the local calendar date of the machine.

**Labels.** A label is a non-empty word without whitespace or commas.

**Versions and optimistic locking.** Each issue has a `version` that increases on every change. `edit` and `transition` accept `--if-version N`. If the issue's current version is not `N`, nothing is written and the command exits with status 2:

```console
$ rs-tickets edit DEMO-4 --priority Low --if-version 1
version conflict for DEMO-4: expected 1, found 2
$ echo $?
2
```

Read the current version from `show --json` (`version`) and retry with it.

**Required fields.** A project can require fields per issue type. The field names are `due_date`, `start_date`, `priority`, `story_points`, and `description`. A new project requires nothing. When a field is required, `create` refuses an issue without it, and `edit` refuses to clear it; `edit` does not reject an issue that was already missing the field before the edit. Missing fields are reported with the `missing_fields` code in the order listed above. The current settings appear as `required_fields` in `project show --json`, for example `[{"type":"Task","field":"due_date"}]`.

**Aliases after a rename.** `project rename` keeps the former project key and every former issue key as aliases. Commands that take a project or issue key accept them, and so do the `project`, `key`, and `parent` query fields. Output always shows the current key. See [Projects, keys, and issue types](projects.md).

**Keys with a ledger name.** Every issue key argument may be written as `work:TASK-12`: the key `TASK-12` in the ledger `work`, which also selects that ledger. One command cannot name keys of two ledgers. See [Keys with a ledger name](sync.md#keys-with-a-ledger-name).

**Provisional keys.** When two machines created issues with the same number, one of them is shown as `TASK-12~7Q2C` until it is renumbered; that key, and the old key after renumbering, can be used like any other. See [Renumbered keys and sprints](sync.md#renumbered-keys-and-sprints).

**Text arguments from files.** `--description-file` and `--body-file` read a file; the value `-` reads standard input.

## project

Manage projects and their configuration.

```text
rs-tickets project create <KEY> --name <NAME>
rs-tickets project show <KEY>
rs-tickets project list
rs-tickets project rename <OLD> <NEW> [--name <NAME>] [--yes]
rs-tickets project type add <PROJECT> <NAME> --hierarchy <-1|0|1> [--position <N>]
rs-tickets project type rename <PROJECT> <OLD> <NEW>
rs-tickets project require <KEY> --type <ISSUE_TYPE> --field <FIELD>...
rs-tickets project unrequire <KEY> --type <ISSUE_TYPE> --field <FIELD>...
```

- `create` installs the default issue types, aliases, statuses, and priorities described in [Concepts](#concepts). It fails if the key is already a project or a former project key.
- `show` prints issue types, statuses, priorities, transitions, and required fields. `list` prints every project with its next sequence number.
- `rename` without `--yes` only prints the number of affected issues, sprints, comments, labels, links, and events, exits with status 1, and changes nothing. With `--yes` it renames `DEMO-n` to `SITE-n` without changing the numbers and keeps the old keys as aliases. `--name` also changes the display name.
- `type add` adds an issue type. Without `--position` it is placed after the existing types. `type rename` keeps the former name as an alias, so `--type Task` keeps working after `Task` is renamed to `TASK`.
- `require` and `unrequire` change required fields. `--field` may be repeated or given several values.

```sh
rs-tickets project create DEMO --name "Demo project"
rs-tickets project require DEMO --type Task --field due_date --field priority
rs-tickets project unrequire DEMO --type Task --field priority
rs-tickets project type add DEMO THEME --hierarchy 1
rs-tickets project rename DEMO SITE
rs-tickets project rename DEMO SITE --name "Website" --yes
```

More detail, including how the TUI chooses a type for new child issues, is in [Projects, keys, and issue types](projects.md).

## status

Add and remove statuses and change their pinned flag.

```text
rs-tickets status add <KEY> <NAME> --category <new|indeterminate|done> [--pinned] [--position <N>]
rs-tickets status pin <KEY> <NAME>
rs-tickets status unpin <KEY> <NAME>
rs-tickets status remove <KEY> <NAME>
```

`<KEY>` is the project key. Without `--position`, the status is placed after the existing ones; `--position` sets the sort position directly and does not renumber other statuses. A pinned status is marked with `▶` in the TUI, sorts first on the sprint screen, and is counted by `stats` as `pinned_open`.

`remove` deletes a status. It is refused (exit status 1, code `invalid`) when the status does not exist, when any issue of the project is in it (archived issues included), when a workflow rule names it as `--from` or `--to`, or when it is the last status of category `new` or `done`. The other statuses keep their positions. Add the status again to correct a mistaken removal. A project created before the operation log (in a database migrated from before schema v6 and not made into a ledger) cannot remove statuses.

```sh
rs-tickets status add DEMO "In Review" --category indeterminate
rs-tickets status add DEMO Today --category indeterminate --pinned
rs-tickets status unpin DEMO Today
rs-tickets status remove DEMO "In Review"
```

## priority

List and edit a project's ordered priority names.

```text
rs-tickets priority list <KEY>
rs-tickets priority add <KEY> <NAME> [--position <N>]
rs-tickets priority move <KEY> <NAME> <POSITION>
rs-tickets priority remove <KEY> <NAME> [--clear --yes]
```

Position 0 is highest. `add` puts a new name at the lowest position unless `--position` is given; `move` renumbers the list around the requested position. `remove` is refused while any issue, including an archived issue, or recurring template uses the name and reports both counts. `--clear` clears those values and removes the name in one operation. Because that loses values on many records, it also requires `--yes`; without it the command reports the issue and recurring-template counts and changes nothing. Removing the last name is allowed. A project that predates the operation log cannot edit its priorities.

```sh
rs-tickets priority add DEMO "Must do" --position 0
rs-tickets priority move DEMO "Must do" 1
rs-tickets priority remove DEMO Medium --clear --yes
rs-tickets priority list DEMO --json
```

## workflow

Restrict which status changes are allowed.

```text
rs-tickets workflow allow <KEY> --to <STATUS> [--from <STATUS>] [--name <NAME>]
rs-tickets workflow clear <KEY>
```

While a project has no rules, any status can move to any other status. As soon as one rule exists, only listed moves are allowed. A rule without `--from` allows the move from every status. `--name` labels the transition in `transitions`. `clear` deletes every rule and returns to the unrestricted state.

```sh
rs-tickets workflow allow DEMO --to "In Progress"
rs-tickets workflow allow DEMO --from "In Progress" --to "In Review" --name "Request review"
rs-tickets workflow allow DEMO --from "In Review" --to Done
rs-tickets workflow clear DEMO
```

A rejected move exits with status 1 and code `workflow`:

```console
$ rs-tickets transition DEMO-5 Done
workflow rejected the operation: DEMO-5 cannot transition from To Do to Done
```

## log

List recent write operations, newest first by time. The default limit is 20. The genesis records written when a ledger was made from a database (one per issue, sprint and so on, repeating operations already listed) are left out unless `--include-genesis` is given. Each row contains the operation id, local time, actor, kind, and summary. This read-only command works with a single file, the selected ledger, or `--store NAME`.

```text
rs-tickets log [--limit <N>] [--include-genesis]
```

With `--json`, the result uses `rs-tickets.log/v1` and contains `operations` whose fields are `id`, `at`, `actor`, `kind`, and `summary`.

```sh
rs-tickets log
rs-tickets --store work log --limit 10
rs-tickets log --json
```

## create

Add an issue.

```text
rs-tickets create --project <PROJECT> --type <ISSUE_TYPE> --summary <SUMMARY>
                  [--parent <KEY>] [--priority <PRIORITY>] [--start <DATE>] [--due <DATE>]
                  [--points <N>] [--label <LABEL>]... [--description <TEXT> | --description-file <PATH>]
```

The type may be a name or an alias. The parent must satisfy the hierarchy rules in [Concepts](#concepts). The issue starts in the first status of category `new`. Required fields are checked before a number is allocated, so a rejected `create` does not consume a key.

```sh
rs-tickets create --project DEMO --type Epic --summary "Launch the website"
rs-tickets create --project DEMO --type Task --summary "Write the landing page" \
  --parent DEMO-1 --priority High --due 2026-12-20 --label web
rs-tickets create --project DEMO --type Subtask --summary "Draft the hero copy" --parent DEMO-2
```

## duplicate

```text
rs-tickets duplicate <KEY> [--summary <SUMMARY>] [--parent <KEY> | --no-parent]
                     [--start <DATE>] [--due <DATE>] [--link]
```

Create one issue in the source issue's project. The new issue copies the type, summary, parent, priority, story points, labels, and exact description. Use `--summary` to replace the summary, or `--parent` or `--no-parent` to change the parent. Keys can be aliases or include the ledger name, as in `work:DEMO-2`. Completed and archived issues can also be duplicated.

The new issue starts in the first status of category `new`. Comments, links, sprint assignments, children, history, and resolved and archived timestamps are not copied. A subtask's displayed sprint still follows its parent. Start and Due are populated only from `--start` and `--due`. Missing required fields produce the same `missing_fields` error as `create` and leave the next issue number available.

With `--link`, the new issue **clones** the source issue. Creation, labels, and the optional link are recorded together as one `duplicate` operation. With `--json`, the command returns the new issue as `rs-tickets.issue/v1`.

## show

Show one issue.

```text
rs-tickets show <KEY> [--comments] [--history]
```

`--comments` adds comments, oldest first. `--history` adds the change history with time, actor, kind, field, and old and new values.

```sh
rs-tickets show DEMO-4 --comments --history
rs-tickets --json show DEMO-4
```

## edit

Change issue fields. Only the options given are changed.

```text
rs-tickets edit <KEY> [--summary <TEXT>] [--type <ISSUE_TYPE>]
                [--parent <KEY> | --no-parent] [--priority <P> | --clear-priority]
                [--start <DATE> | --clear-start] [--due <DATE> | --clear-due]
                [--points <N> | --clear-points] [--add-label <L>]... [--remove-label <L>]...
                [--description <TEXT> | --description-file <PATH>] [--if-version <N>]
```

- `--type` may only change to another type of the same hierarchy level, for example from `Epic` to `THEME`.
- The resulting start and due dates are validated together.
- An edit that changes nothing prints `No changes` and does not increase the version.
- `--if-version` enables optimistic locking (exit status 2 on conflict).

```sh
rs-tickets edit DEMO-4 --summary "Set up hosting and DNS" --add-label infra --clear-points
rs-tickets edit DEMO-4 --priority Low --if-version 2
rs-tickets edit DEMO-4 --description-file note.md
```

## transitions

List the statuses an issue can move to, with their categories and transition names.

```text
rs-tickets transitions <KEY>
```

```console
$ rs-tickets transitions DEMO-2
DEMO-2  In Progress
Transitions:
Statuses | Category | Name
To Do    | new      | -
Done     | done     | -
```

## transition

Move an issue to another status.

```text
rs-tickets transition <KEY> <STATUS> [--if-version <N>] [--yes]
```

The workflow rules of the project apply. Moving to the current status prints `No changes`.

**Completing descendants.** When the issue moves from a non-`done` status into a status of category `done`, every unfinished descendant (children, grandchildren, and so on, whose status is not in category `done`) is moved to the same status in the same transaction. If any of those moves is rejected, nothing is changed. The completed keys are listed on standard error; standard output, including the `--json` object for the issue itself, is unchanged. `--if-version` applies to the named issue only.

```console
$ rs-tickets transition DEMO-1 Done --yes
completed 3 unfinished child issues of DEMO-1 (DEMO-2, DEMO-3, DEMO-4)
DEMO-1: To Do → Done
```

Reopening an issue does not reopen its descendants.

**Start date.** With [`transition.set_start_date`](configuration.md#transition) set to `true` (it is `false` by default), moving an issue to an in-progress status also sets its start date to today, in the same change. When today is after the due date, the start date is left alone; the issue still moves, the exit code is 0, and a warning is written to standard error.

## comment

Add a comment. One of `--body` and `--body-file` is required.

```text
rs-tickets comment <KEY> (--body <TEXT> | --body-file <PATH>)
```

```sh
rs-tickets comment DEMO-4 --body "DNS records are ready."
printf 'Checked with the registrar.\n' | rs-tickets comment DEMO-4 --body-file -
```

## link and unlink

Add or remove a link between two issues. Exactly one link type is required.

```text
rs-tickets link   (--relates | --blocks | --duplicates | --clones) <KEY> <OTHER>
rs-tickets unlink (--relates | --blocks | --duplicates | --clones) <KEY> <OTHER>
```

The link reads "`KEY` blocks `OTHER`"; `OTHER` shows the inward form ("is blocked by"). An issue cannot link to itself. Adding an existing link or removing a missing one changes nothing.

```sh
rs-tickets link DEMO-4 --blocks DEMO-2
rs-tickets unlink DEMO-4 --blocks DEMO-2
```

## list

List issues that match a query.

```text
rs-tickets list [--jql <QUERY>] [--view <NAME> [--project <PROJECT>]] [--tree] [--limit <N>] [--include-archived] [--all-stores]
```

- Without `--jql`, every issue is listed in key order.
- `--tree` groups the result by top-level issue: epic, then tasks, then subtasks. Parents that are needed to place a matching issue but do not match the query themselves are shown for context and not counted.
- `--limit` caps the number of issues; the JSON `total` still counts every match.
- Archived issues are excluded unless `--include-archived` is given. Issues become archived only through the Jira import.
- `--view NAME` applies a saved view. Without `--project`, the name must be unique across projects. When `--jql` is also present, its filter is combined with the view using `AND`; a saved sort remains authoritative.
- `--all-stores` lists the issues of every registered ledger, with keys prefixed by the ledger's name. The lists are merged before `--limit` applies; in JSON, each issue gets a `store` field. It cannot be combined with `--db` or `--store`. See [Reading across ledgers](sync.md#reading-across-ledgers).

```sh
rs-tickets list --jql "project = DEMO AND statusCategory != Done ORDER BY due"
rs-tickets list --tree --jql "sprint in openSprints()"
rs-tickets --json list --jql "type = Task" --limit 1
```

## view

Save and manage project-local issue-list states.

```text
rs-tickets view list --project <PROJECT>
rs-tickets view show --project <PROJECT> <NAME>
rs-tickets view save --project <PROJECT> <NAME> --jql <QUERY> [--sort <KEY[:asc|desc]>] [--show-done] [--backlog] [--yes]
rs-tickets view rename --project <PROJECT> <OLD> <NEW>
rs-tickets view delete --project <PROJECT> <NAME> [--yes]
```

`save` creates a version-1 definition whose filter is empty and whose query is `--jql`. Sort keys are `due`, `start`, `priority`, `status`, `issuetype`, `updated`, `created`, `key`, and `summary`; omitting the direction uses the TUI default for that key. Saving over an existing name requires `--yes`. `delete` without `--yes` prints the definition that would be deleted and changes nothing. Save, overwrite, rename, and delete each record `--actor`. If a saved type, status, or priority name no longer exists, it is omitted with a warning; former issue-type names resolve through type aliases, and priority names resolve case-insensitively to the project's configured spelling.

```sh
rs-tickets view save --project DEMO "Urgent backlog" --jql 'priority in (Highest, High)' --sort priority:desc --backlog
rs-tickets list --view "Urgent backlog" --project DEMO
```

## stats

Count issues that match a query.

```text
rs-tickets stats [--jql <QUERY>] [--all-stores]
```

Prints the number of matching issues per status category (`by_category`). Two further counts consider only unfinished issues below hierarchy level 1 (tasks, bugs, subtasks): `pinned_open` counts those in a pinned status, and `due_open` counts those that are overdue or due today. With `--all-stores`, the counts are printed per ledger and in total (`rs-tickets.stats-all-stores/v1` in JSON).

```sh
rs-tickets stats --jql "project = DEMO"
```

## pick

Find issues quickly by key prefix or summary text.

```text
rs-tickets pick <TEXT> [--limit <N>] [--all-stores]
```

Matches issues whose key (or a former key) starts with `TEXT`, or whose summary contains it, case-insensitively. Unfinished issues come first, then the most recently updated. The default limit is 20. Archived issues are excluded. `--all-stores` searches every registered ledger and prefixes keys with the ledger's name.

```sh
rs-tickets pick DEMO-
rs-tickets pick host --limit 5
```

## recur

Define schedules once and create the due issues with a daily job.

```text
rs-tickets recur add --project <PROJECT> <NAME> --summary <TEMPLATE> --type <TYPE>
  [--parent <KEY>] [--priority <P>] [--label <L>]...
  [--description <TEXT> | --description-file <PATH>] [--points <N>]
  --every <daily|weekly|monthly> [--interval <N>] [--weekday <mon..sun>]
  [--month-day <1..31>] [--duration <DAYS>] --from <DATE>
  [--until <DATE>] [--horizon <DAYS>]
rs-tickets recur list [--project <PROJECT>]
rs-tickets recur show --project <PROJECT> <NAME>
rs-tickets recur edit --project <PROJECT> <NAME> [the corresponding add options]
rs-tickets recur pause|resume --project <PROJECT> <NAME>
rs-tickets recur remove --project <PROJECT> <NAME> [--yes]
rs-tickets recur run [--today <DATE>] [--dry-run] [--project <PROJECT>] [--rule <NAME>]
```

Daily schedules count `--interval` days from `--from`. Weekly schedules use `--weekday` (default: the weekday of `--from`) and count interval weeks from that week. Monthly schedules require `--month-day`; days beyond the end of a month are clamped to its last day. The default duration is 1 day for daily rules, 7 days for weekly rules, and the number of days in the first month for monthly rules; the chosen value is stored in the rule. `--duration` overrides it. Due dates are inclusive: `due = start + duration - 1`.

`--horizon` defaults to 14 days. `run` creates every unrecorded occurrence through `today + horizon`, subject to `--from` and `--until`. An occurrence whose due date is before today is skipped without writing an occurrence row. It therefore remains skipped on later runs because it only becomes older. Created occurrence rows are permanent idempotency records: deleting or completing the issue does not make `run` recreate it. A run records all created issues and occurrence rows as one operation. `--dry-run` reports the same plan without changing the database.

Summary and description templates accept `{n}`, zero-padded sequence numbers such as `{n:02}`, `{week}`, `{year}`, `{date}`, `{start}`, `{due}`, and `{month}`. Week is the two-digit ISO week. For weekly rules, year is the ISO week-based year; otherwise it is the calendar year. Write `{{` or `}}` for a literal brace. Unknown or unbalanced placeholders are rejected by `add` and `edit`.

`list` shows the schedule, next occurrence, and pause state. `show` includes the next five dates with rendered summaries. `edit` changes only future generation and does not modify existing issues. `remove` keeps existing issues and changes nothing without `--yes`. Add, edit, pause, resume, remove, and a non-empty run are recorded in the operation log.

```sh
rs-tickets recur add --project DEMO weekly-study \
  --summary '[W{n:02}] Study {week}' --type Task --every weekly \
  --weekday mon --duration 7 --from 2026-12-07 --horizon 14
rs-tickets recur run --dry-run
rs-tickets recur run
```

## sprint

Manage sprints. Sprint IDs are numbers shared by all projects.

```text
rs-tickets sprint list --project <PROJECT> [--state <future|active|closed>]...
rs-tickets sprint show <ID> [--issues]
rs-tickets sprint create --project <PROJECT> [--name <NAME>] [--start <DATE>] [--end <DATE>] [--goal <TEXT>]
rs-tickets sprint edit <ID> [--name <NAME>] [--start <DATE> | --clear-start] [--end <DATE> | --clear-end] [--goal <TEXT>]
rs-tickets sprint start <ID>
rs-tickets sprint complete <ID> --carry-over <new|backlog|SPRINT_ID>
rs-tickets sprint delete <ID> [--yes]
rs-tickets sprint add <ID> <KEY>...
rs-tickets sprint remove <KEY>...
rs-tickets sprint burndown <ID>
```

A sprint is `future`, `active`, or `closed`. A project has at most one active sprint. Issues that are in no future or active sprint are in the backlog.

- **list** shows active sprints first, then future sprints by start date, then closed sprints, newest first. `--state` may be repeated.
- **show** prints the sprint; `--issues` adds its level-0 issues. `days_left` is reported for the active sprint only.
- **create** creates a `future` sprint. Defaults: the start is today, or the day after the latest end date of the project's future and active sprints if that is later; the end is six days after the start; the name is `Sprint-<ISO week of the start>`.
- **edit** changes a `future` or `active` sprint. Closed sprints cannot be edited.
- **start** makes a `future` sprint `active`. It fails while the project already has an active sprint. A sprint without a start date gets today.
- **complete** closes the `active` sprint. Issues that are not in category `done` leave it: `--carry-over backlog` returns them to the backlog, and `--carry-over <ID>` moves them to another `future` sprint of the same project. Finished issues stay recorded in the closed sprint (see `closed_sprints` in issue JSON). Everything happens in one transaction; an invalid target changes nothing. `--carry-over new` creates the next future sprint in the same transaction and moves unfinished issues into it. Its seven days begin the day after the previous end. If there is no end or those seven days would already have ended, it starts today. Its name uses the ISO week of its start.
- **delete** removes a `future` or `active` sprint and returns its issues to the backlog. A closed sprint is refused first, with or without `--yes`. Otherwise, without `--yes` it only reports how many issues would return and exits with status 1.
- **add** puts level-0 issues of the sprint's project into a `future` or `active` sprint, moving them out of another open sprint if needed. Epics and subtasks are rejected with the `hierarchy` code.
- **remove** returns level-0 issues from their open sprint to the backlog.
- **burndown** reconstructs, for each day of the sprint up to today, the total, done, and remaining counts and the issues added and removed. The sprint needs a start date.

```sh
rs-tickets sprint create --project DEMO
rs-tickets sprint create --project DEMO --name "Polish" --start 2026-12-14 --end 2026-12-20 --goal "Fix rough edges"
rs-tickets sprint add 1 DEMO-5 DEMO-6 DEMO-7
rs-tickets sprint start 1
rs-tickets sprint show 1 --issues
rs-tickets sprint complete 1 --carry-over 2
rs-tickets sprint remove DEMO-7
rs-tickets sprint delete 2 --yes
```

### Sprint groups across ledgers

Use `<store>:<id>` to identify a sprint in a group operation. Each ledger has its own numbers.

```text
rs-tickets sprint create --stores personal:TASK,work:WORK [--name NAME] [--start DATE] [--end DATE]
rs-tickets sprint link personal:3 work:8
rs-tickets sprint link personal:3 --create work:WORK
rs-tickets sprint unlink personal:3 [--force]
rs-tickets sprint groups [--all]
rs-tickets sprint start personal:3 --linked
rs-tickets sprint edit personal:3 --linked [--name NAME] [--start DATE | --clear-start] [--end DATE | --clear-end]
rs-tickets sprint complete personal:3 --linked --carry-over <new|backlog|ID>
rs-tickets sprint delete personal:3 --linked [--yes]
```

- `create --stores` creates a future sprint with the same name and dates in each ledger. Omit `:PROJECT` for a ledger with exactly one project. When you omit the start date, the command uses the latest default start among the selected projects. Use `--project` for single-ledger creation.
- `link` groups two existing sprints. A sprint in a different group is an error. Different dates appear in the output and stay as entered. `link --create` copies the source name and dates into a future sprint in the named ledger. `unlink` removes the specified side from the group and keeps its sprint. A group with fewer than two sides is removed.
- `groups` shows each side's number, name, dates, and state, with discrepancies. Use `--all` to include groups whose sides have all closed. An unregistered or unreadable ledger or a deleted sprint appears as unavailable. Ungrouped open sprints with the same start and end in different ledgers appear as candidates. Use `link` to group them.
- `--linked` applies the command to every side. Without it, the command writes only to the selected ledger and prints a notice on stderr if the sprint belongs to a group. Linked start skips active and closed sides. Linked completion advances sides that are still open.
- Set each goal separately with `sprint edit`. `--goal` is incompatible with `--stores` and `edit --linked`. Explicit multi-ledger commands can share the sprint name and dates. Each ledger's database, operation log, and commits contain its own data. Group membership and planned creates live in local `sprint-groups.toml` beside `stores.toml`.
- `complete --linked --carry-over new` calculates the next week once using the latest source end date, creates it in each ledger, and groups the new sprints. For an existing carry-over sprint, the destination group must have a side in every source ledger. A bare number refers to the ledger named in the source argument. A qualified `<store>:<id>` also works. Issues move within their own ledger. A side already closed keeps its previous issue movements.
- Without `--yes`, `delete --linked` reports the issue count for each ledger and exits with status 1.

All sides are checked before any sprint changes. If a write then fails, successful sides stay applied and the command reports the failing sides and exits with status 1. Retry the same command to apply the remaining sides. A pending creation reuses the recorded UIDs, name, and dates. After `create --stores` succeeds, it reuses the group only if the request included the same explicit `--start` and every sprint still exists. Retry the pending operation, or pass `--force` to `unlink` to discard the creation plan and drop sides whose sprints are missing or unavailable. Existing sprints are kept. See the [JSON guide](json.md#sprint-groups) for the result schemas.

## export

Write every table as JSON Lines, one file per table plus `manifest.json`.

```text
rs-tickets export --format jsonl --out <DIR>
```

The output is deterministic: the same database always produces the same bytes.

```sh
rs-tickets export --format jsonl --out export
```

## restore

Load an export into an empty database.

```text
rs-tickets restore <DIRECTORY>
```

The target database must contain no user data; otherwise the command fails with `restore requires an empty database`. `restore` is refused in a ledger, because it writes outside the operation log; restore into a single file with `--db`.

```sh
rs-tickets --db restored.db restore export
```

## backup

Write a dated online backup and a JSON Lines export, then apply retention.

```text
rs-tickets backup [--dir <DIR>]
```

Each run writes `tickets-YYYYMMDD.db` and `jsonl-YYYYMMDD/` into the directory, replacing the files of the same day. Without `--dir`, it uses the ledger's `local/backups/` in a ledger, and `backups/` under the platform data directory for a single file (wherever `--db` points). Retention keeps the 14 most recent dates and the earliest date of each of the 12 most recent months, and deletes only files with these names. Mirrors configured in `config.toml` receive a copy; see [Configuration](configuration.md#backup). In a ledger, mirrors are read from its `local/config.toml`; since the file names do not include the ledger's name, point each ledger's mirrors at a directory of its own.

```sh
rs-tickets --json backup --dir backups
```

## import

Create issues from files or from a ledger's inbox, fetch issues from Jira Cloud and convert them, or compare counts with Jira.

```text
rs-tickets import file <PATH|-> [--format <FORMAT>] [--project <KEY>] [--parent <KEY>] [--default-type <TYPE>]
                       [--default-due <DATE>] [--default-start <DATE>] [--default-priority <NAME>]
                       [--default-points <N>] [--default-description <TEXT>] [--default-label <LABEL>]... [--dry-run]
rs-tickets import inbox [same defaults as import file] [--dry-run]
rs-tickets import formats [<FORMAT>]
rs-tickets import jira --site <SITE> --project <PROJECT> [--phase <fetch|convert|all>] [--since <RFC3339>]
                       [--start-field <ID>] [--sprint-field <ID>] [--points-field <ID>] [--dry-run]
rs-tickets import verify --site <SITE> --project <PROJECT>
```

`import file` reads CSV, JSON, JSONL, TOML, or YAML, checks every record, and creates all the issues in one write or none of them. `import inbox` imports the files committed in the ledger's `inbox/` and removes them; it needs a ledger with a remote. `import formats` describes each format's fields and gives an example; it does not open a database. Both `import file` and `import inbox` work in a ledger. Records, defaults, formats, and the inbox are described in [Importing issue files](import.md#importing-issue-files).

For Jira, credentials, the fetch/convert phases, conflict handling, and verification are described in [Jira import](import.md#jira-import). Jira network support is disabled by default; enable it with `cargo install rs-tickets --features jira-import`. Without the feature, the command remains available and `--phase convert` still converts already-fetched data, while fetch, `--phase all`, and verify print the installation instruction. `import jira` is refused in a ledger (except `--phase convert --dry-run`); import into a single file with `--db`.

## snapshot

Write the dashboard snapshot (`rs-tickets.snapshot/v1`).

```text
rs-tickets snapshot [--out <PATH>]
```

Without `--out`, the path comes from `[snapshot] path` in `config.toml` (for a ledger, its `local/config.toml`); if neither is set, the command fails. A snapshot written from a ledger records the ledger's name in `store`. The file is written to a temporary file in the same directory and renamed into place. The directory must already exist.

```sh
rs-tickets snapshot --out snap.json
```

## doctor

Check the schema version, SQLite integrity, and foreign keys.

```text
rs-tickets doctor
```

```console
$ rs-tickets doctor
database: demo.db
schema version: 2
integrity: ok
foreign key violations: 0
```

Opening a database whose schema is older than the program migrates it, after writing a copy to `backups/pre-migrate-v<N>-<time>.db` next to the database. A database with a newer schema is refused. When present, `doctor` also reports operations of the log that failed when they were applied again and were set aside, and numbers or names that should be unique but are shared, such as two issues with one number while one waits to be renumbered.

## tui

Open the interactive browser.

```text
rs-tickets tui [--jql <QUERY>] [--graphics <auto|kitty|sixel|iterm2|off>]
```

See the [TUI guide](tui.md).

## render

Write a chart as a PNG file without opening the TUI.

```text
rs-tickets render wbs --out <PATH> [--jql <QUERY>] [--from <DATE> --to <DATE> | --all] [--width <PX>]
rs-tickets render burndown <SPRINT_ID> --out <PATH> [--width <PX>]
```

- `render wbs` draws a Gantt chart of the issues that match the query, numbered like the WBS screen. The window is `--from`/`--to` (both required together), the full dated range with seven days of margin for `--all`, or 90 days before and after today by default. Default width 1200.
- `render burndown` draws the burndown of one sprint. Default width 960.
- The text font comes from `[render] font`, or from the ordered platform candidates when it is unset (see [Configuration](configuration.md#render)). An unusable configured path is an error with no fallback. If no default candidate is usable, the error lists every path tried and asks for `[render] font`.
- These commands print a plain message even with `--json`.

```sh
rs-tickets render wbs --out charts/wbs.png --jql "project = DEMO" --all --width 1200
rs-tickets render burndown 1 --out charts/burndown.png
```

## store

Create, get, and manage ledgers.

```text
rs-tickets store init <NAME> [--from <DB>] [--remote <URL>]
rs-tickets store clone <NAME> <URL>
rs-tickets store list
rs-tickets store default <NAME>
rs-tickets store remove <NAME>
rs-tickets store which
```

| Subcommand | What it does |
|---|---|
| `init` | Creates a ledger at `<data directory>/stores/<NAME>` as a git repository and registers it. `--from` makes the whole state of an existing database (which is only read) the ledger's genesis; `--remote` adds `origin` and pushes the first commit. |
| `clone` | Clones a ledger from its remote, builds its database, and registers it. Requires git. |
| `list` | Lists the registered ledgers, marking with `*` the one the current directory uses and saying how it was chosen. |
| `default` | Makes a registered ledger the default. |
| `remove` | Removes a ledger from `stores.toml`. Its directory is kept. |
| `which` | Shows the ledger or file chosen in the current directory, and why, without opening it. |

Names match `[a-z][a-z0-9-]*`. `init` and `clone` do not change the default. Details and a migration walkthrough are in [Ledgers and git sync](sync.md).

```sh
rs-tickets store init personal --from ~/.local/share/rs-tickets/tickets.db --remote git@github.com:me/tickets.git
rs-tickets store default personal
rs-tickets store which
```

## sync

Synchronize the current ledger through git, or check or rebuild its database.

```text
rs-tickets sync
rs-tickets sync status
rs-tickets sync verify
rs-tickets sync rebuild
```

| Subcommand | What it does |
|---|---|
| (none) | Fetches and checks the incoming commit, commits leftover writes, merges, applies other machines' operations, renumbers what this machine has to, and pushes, retrying from the fetch up to three pushes. Reports `busy` when another sync of the ledger is running. Without a remote it only commits. |
| `status` | Shows the remote, unpushed commits, the last success and failure, recent renumberings, and the known replicas. |
| `verify` | Rebuilds a temporary database from the operation log and compares it with the local one. Exit status 1 when they differ. |
| `rebuild` | Replaces the local database with one rebuilt from the operation log, keeping the old one in `local/backups/`. |

These commands need a ledger: `--db` and `RS_TICKETS_DB` name a single file, which does not sync. See [Synchronization](sync.md#synchronization).

```sh
rs-tickets sync
rs-tickets --store work sync status
```

## points

Manage point rules, recalculate parent totals, and review point suggestions in the selected ledger.

```text
rs-tickets points rules
rs-tickets points rules add [--parent KEY] [--type TYPE] [--summary TEXT] --points N
rs-tickets points rules remove <NUMBER>
rs-tickets points recalc [KEY...] [--project PROJECT] [--apply]
rs-tickets points suggest [KEY...] [--project PROJECT] [--limit N] [--no-estimate] [--yes]
```

`rules` shows rules in matching order with their numbers, conditions, and values. Invalid rules include a reason. `add` requires at least one condition, validates the supplied parent key and type, and appends the rule. With a parent key, the type must exist in the parent's project. `remove` takes the one-based number from the list. Rules are saved in the ledger's `local/config.toml` or beside a single-file database in `config.toml`.

`recalc` shows the current value and the direct-child total for hierarchy-0 parents that differ. It selects unfinished, unarchived parents by default. Pass issue keys to select specific parents, including completed or archived ones, and use `--project` to restrict either selection. Only unarchived children contribute. Parents with no estimated children are omitted. Pass `--apply` to write the totals, including over manually entered values. This works with `points.sum_children` set to `false`.

`suggest` lists the current Point, proposed value, source, title, and reason. With no keys, it selects unfinished, unarchived issues at hierarchy 0 or below that have no Point. Explicit keys can include issues with existing points. Hierarchy 1 and above, including EPIC and THEME, are excluded and cause an error when requested explicitly. `--project` filters the selection, and `--limit` caps the number of issues considered.

Child totals take precedence over point rules. A hierarchy-0 parent whose children have no points gets an undecided result. Other issues go to the configured estimator in batches of up to 15. Use `--no-estimate` to limit suggestions to child totals and rules. The CLI announces the number of issues on stderr when launching the estimator. Set `points.suggest.external = false` to disable external estimation for the ledger in the CLI and TUI. Running external estimation sends issue titles, descriptions, and parent and sibling titles through the configured external command (Claude Code by default). This happens only on request.

With stdin and stdout both attached to terminals, enter row numbers such as `1,3-5`, `a` for all proposals, or Enter to leave the values as they are. Piped input, redirected output, and `--json` produce a read-only preview unless you pass `--yes`. The `--yes` flag applies proposed values only to issues that had no points. When an issue changes during review or estimation, the write is skipped and processing continues. Failed batches and writes give a nonzero exit status while preserving the other results.

Each subcommand supports `--json`. See [Point configuration](configuration.md#points) for when rules and totals apply automatically.

## config

Read or change a setting of the configuration file of the current ledger or single file.

```text
rs-tickets config get <KEY>
rs-tickets config set <KEY> <VALUE>
rs-tickets config unset <KEY>
rs-tickets --store work config set --ledger create.default_due none
```

The keys are `snapshot.path`, the documented `sync.*` keys, `tui.footer`, `tui.layout`, `create.default_start`, `create.default_due`, `create.templates.<TYPE>`, `transition.set_start_date`, `points.sum_children`, and `external`, `model`, `command`, `guide_file`, `guide_heading`, and `timeout_seconds` under `points.suggest`. Start accepts `today`, `+Nd`, or `none`; Due accepts `+Nd` or `none`; `transition.set_start_date`, `points.sum_children`, and `points.suggest.external` accept `true` or `false`. The `sync.*` keys exist only in a ledger. Layered create, transition, and point values resolve independently in the order this ledger → shared → built-in default. Without `--ledger`, their `set` and `unset` write the shared data-directory `config.toml`, while `get` reports the effective configured value and its source file. `--ledger` is valid for `create.*`, `transition.*`, `points.sum_children`, and `points.suggest.external`, `model`, and `timeout_seconds` on a ledger. Set `command`, `guide_file`, and `guide_heading` in the shared configuration. Use `config unset --ledger` to delete old ledger values for those keys. An empty local template masks its shared template. See [`rs-tickets config`](configuration.md#rs-tickets-config).

```sh
rs-tickets config set snapshot.path ~/dashboard/rs-tickets.snapshot.json
rs-tickets --store work config set sync.auto false
rs-tickets config get sync.tui_fetch_minutes
rs-tickets config set tui.footer compact
rs-tickets config set create.default_start today
rs-tickets config set transition.set_start_date true
rs-tickets config set create.templates.Task "## Background"
rs-tickets --store work config set --ledger create.templates.Task ""
```

## Sprint velocity

`rs-tickets sprint velocity --project DEMO --last 6` shows closed-sprint completed points and issue counts. Add global `--json` for machine output. `--last` defaults to 6; the average uses the latest three available closed sprints.

## Obsidian notes

`rs-tickets notes DEMO-12` lists linked notes. `rs-tickets open DEMO-12 [N]` opens the 1-based note number, defaulting to 1. Add `--print` to print its URI without launching an application.
