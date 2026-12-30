**English** | [日本語](json.ja.md)

# JSON output contract

This document is the normative contract for `--json` output. **The first table is read by `tests/all/json_contract.rs`.** Keep its header and three-column Markdown format unchanged. Keys are comma-separated and written in serialization order; a trailing `?` means that the key is conditional. A test verifies that required keys are present and that no undocumented key is emitted.

Every command writes exactly one compact JSON object followed by a newline to standard output. Errors are written to standard error. Timestamps are UTC RFC 3339 strings with millisecond precision; dates use `YYYY-MM-DD`. Object keys and array ordering are stable for the same database and `RS_TICKETS_NOW`.

| Schema | Top-level keys in serialization order | Produced by |
|---|---|---|
| `rs-tickets.issue/v1` | `schema`, `key`, `project`, `seq`, `type`, `hierarchy`, `parent`, `summary`, `description`, `note_links`, `status`, `category`, `pinned`, `priority`, `start`, `due`, `story_points`, `labels`, `links`, `sprint`, `closed_sprints`, `created`, `updated`, `resolved`, `archived`, `version`, `comments?`, `history?` | `create`, `duplicate`, `show`, `edit`, `transition`, `comment`, `link`, `unlink` |
| `rs-tickets.list/v1` | `schema`, `query`, `total`, `issues` | `list` |
| `rs-tickets.tree/v1` | `schema`, `query`, `groups` | `list --tree` |
| `rs-tickets.stats/v1` | `schema`, `by_category`, `pinned_open`, `due_open` | `stats` |
| `rs-tickets.stats-all-stores/v1` | `schema`, `stores`, `total` | `stats --all-stores` |
| `rs-tickets.pick/v1` | `schema`, `issues` | `pick` |
| `rs-tickets.transitions/v1` | `schema`, `key`, `current`, `available` | `transitions` |
| `rs-tickets.project/v1` | `schema`, `key`, `name`, `next_seq`, `issue_types`, `statuses`, `priorities`, `transitions`, `required_fields` | project configuration commands |
| `rs-tickets.priorities/v1` | `schema`, `project`, `priorities` | `priority list` |
| `rs-tickets.project-renamed/v1` | `schema`, `old`, `new`, `name`, `issues`, `sprints`, `comments`, `labels`, `links`, `events` | `project rename --yes` |
| `rs-tickets.sprint/v1` | `schema`, `id`, `project`, `name`, `state`, `start`, `end`, `goal`, `created`, `completed`, `days_left`, `issues?` | sprint create/show/edit/start/complete/add |
| `rs-tickets.sprints/v1` | `schema`, `sprints` | `sprint list` |
| `rs-tickets.sprint-groups/v1` | `schema`, `groups`, `candidates` | `sprint groups` |
| `rs-tickets.sprint-group-result/v1` | `schema`, `results`, `mismatch` | `sprint create --stores`, `link`, `unlink`, `start/edit/complete/delete --linked` |
| `rs-tickets.burndown/v1` | `schema`, `sprint`, `days` | `sprint burndown` |
| `rs-tickets.snapshot/v1` | `schema`, `generated_at`, `revision`, `today`, `projects`, `issues`, `sprints`, `links`, `views`, `store`, `default_store` | `snapshot` and automatic snapshot writes |
| `rs-tickets.view/v1` | `schema`, `project`, `name`, `definition`, `resulting_jql`, `created`, `updated`, `warnings` | `view save`, `view show`, `view rename` |
| `rs-tickets.views/v1` | `schema`, `views` | `view list` |
| `rs-tickets.view-deleted/v1` | `schema`, `project`, `name`, `definition`, `deleted` | `view delete` |
| `rs-tickets.import-report/v1` | `schema`, `issue_types?`, `categories?`, `sprints?`, `comments?`, `links?`, `lossy_adf?`, `unmapped_priorities?`, `unmapped_link_types?`, `missing_parents?`, `browse_links?`, `local_conflicts?`, `deleted?`, `unchanged?`, `phase?`, `project?` | `import jira` |
| `rs-tickets.import-verify/v1` | `schema`, `project`, `jira_total`, `database_total`, `jira_done`, `database_done`, `matches` | `import verify` |
| `rs-tickets.import-file/v1` | `schema`, `source`, `format`, `dry_run`, `created` | `import file` |
| `rs-tickets.import-inbox/v1` | `schema`, `store`, `dry_run`, `files`, `ignored` | `import inbox` |
| `rs-tickets.import-formats/v1` | `schema`, `formats` (list) or `name`, `extensions`, `defaults`, `fields`, `default_keys`, `example` (one format) | `import formats` |
| `rs-tickets.export/v1` | `schema`, `schema_version`, `tables` | `export`, `restore` |
| `rs-tickets.doctor/v1` | `schema`, `db`, `schema_version`, `integrity`, `foreign_key_violations`, `quarantined_ops?`, `duplicates?` | `doctor` |
| `rs-tickets.error/v1` | `schema`, `code`, `message`, `details` | any failed command except reportable import differences and `import inbox` file failures |
| `rs-tickets.projects/v1` | `schema`, `projects` | `project list` |
| `rs-tickets.backup/v1` | `schema`, `directory`, `database`, `export`, `skipped_mirrors` | `backup` |
| `rs-tickets.sprint-membership/v1` | `schema`, `removed` | `sprint remove` |
| `rs-tickets.sprint-deleted/v1` | `schema`, `id`, `project`, `name`, `state`, `returned_to_backlog` | `sprint delete --yes` |
| `rs-tickets.recur-rule/v1` | `schema`, `id`, `project`, `name`, `summary_template`, `type`, `parent`, `priority`, `labels`, `description_template`, `story_points`, `frequency`, `interval`, `weekday`, `month_day`, `duration_days`, `first_date`, `until_date`, `horizon_days`, `paused`, `created`, `updated` | `recur add`, `recur edit`, `recur pause`, `recur resume` |
| `rs-tickets.recur-rules/v1` | `schema`, `rules` | `recur list` |
| `rs-tickets.recur-show/v1` | `schema`, `rule`, `next` | `recur show` |
| `rs-tickets.recur-removed/v1` | `schema`, `project`, `name`, `removed` | `recur remove` |
| `rs-tickets.recur-run/v1` | `schema`, `today`, `dry_run`, `created` | `recur run` |
| `rs-tickets.log/v1` | `schema`, `operations` | `log` |
| `rs-tickets.store-init/v1` | `schema`, `name`, `path`, `ledger_id`, `replica`, `from`, `genesis`, `comparison`, `source_changes`, `git`, `seconds` | `store init` |
| `rs-tickets.store-clone/v1` | `schema`, `name`, `path`, `url`, `ledger_id`, `groups`, `operations`, `seconds` | `store clone` |
| `rs-tickets.store-list/v1` | `schema`, `stores`, `current`, `error` | `store list` |
| `rs-tickets.store-which/v1` | `schema`, `store`, `database`, `source`, `file`, `variable` | `store which` |
| `rs-tickets.store-default/v1` | `schema`, `default`, `file` | `store default` |
| `rs-tickets.store-remove/v1` | `schema`, `name`, `path`, `was_default`, `directory_kept` | `store remove` |
| `rs-tickets.sync/v1` | `schema`, `ledger`, `status`, `remote`, `rounds`, `push_attempts`, `imported_groups`, `pushed_commits`, `committed_pending`, `rekeyed` | `sync` |
| `rs-tickets.sync-status/v1` | `schema`, `ledger`, `git`, `remote`, `unpushed`, `last_success`, `last_failure`, `failing`, `replicas`, `recent_rekeys` | `sync status` |
| `rs-tickets.sync-verify/v1` | `schema`, `ledger`, `groups`, `operations`, `same`, `comparison`, `seconds` | `sync verify` |
| `rs-tickets.sync-rebuild/v1` | `schema`, `ledger`, `groups`, `operations`, `backup`, `replica`, `carried`, `changes`, `seconds` | `sync rebuild` |
| `rs-tickets.config/v1` | `schema`, `file`, `key`, `value` | `config get`, `config set`, `config unset` |
| `rs-tickets.points-rules/v1` | `schema`, `rules` | `points rules`, `points rules add`, `points rules remove` |
| `rs-tickets.points-recalc/v1` | `schema`, `applied`, `changes` | `points recalc` |
| `rs-tickets.points-suggest/v1` | `schema`, `suggestions` | `points suggest` |

The table documents every JSON schema emitted by the CLI.

## Shared nested objects

| Object | Keys and types | Nullable fields |
|---|---|---|
| List issue | issue keys except `description` and optional expansions, plus `due_state: string`; `sprint` follows the parent for subtasks and is null only when there is no current future or active sprint; `closed_sprints` is always an integer array | `parent`, `priority`, `start`, `due`, `story_points`, `sprint`, `resolved`, `archived` |
| Link | `type: string`, `direction: string`, `verb: string`, `key: string` | none |
| Sprint reference | `id: integer`, `name: string`, `state: string` | none |
| Sprint | `schema: string`, `id: integer`, `project: string`, `name: string`, `state: string`, `start: string`, `end: string`, `goal: string`, `created: string`, `completed: string`, `days_left: integer` | `start`, `end`, `completed`, `days_left` |
| Project issue type | `name: string`, `hierarchy: integer`, `aliases: string[]` | none |
| Project status | `name: string`, `category: string`, `position: integer`, `pinned: boolean` | none |
| Project priority | `name: string`, `position: integer` | none |
| Required field | `type: string`, `field: string` | none |

## Schema details

### `rs-tickets.issue/v1`

| Key | Type | Nullable | Notes or example |
|---|---|:---:|---|
| `schema` | string | no | `rs-tickets.issue/v1` |
| `key`, `project`, `type`, `summary`, `status`, `category` | string | no | `DEMO-1`, `Task`, `To Do`, `new` |
| `seq`, `hierarchy`, `version` | integer | no | `1`, `0`, `1` |
| `parent`, `priority`, `start`, `due`, `resolved`, `archived` | string | yes | dates use `YYYY-MM-DD`; timestamps use RFC 3339 |
| `description` | string | no | Markdown; omitted only from list and snapshot issue shapes |
| `note_links` | string[] | no | at most five extracted Obsidian note paths |
| `pinned` | boolean | no | status pin state |
| `story_points` | number | yes | `3.5` |
| `labels`, `closed_sprints` | string[] / integer[] | no | both are sorted deterministically |
| `links` | link[] | no | sorted by type and issue key |
| `sprint` | sprint reference | yes | current future or active sprint |
| `created`, `updated` | string | no | UTC timestamps |
| `comments` | object[] | key optional | `{id,body,created,updated,source}`, oldest first |
| `history` | object[] | key optional | `{at,actor,kind,field,old,new}`, oldest first; the last three values may be null |

Example: `{"schema":"rs-tickets.issue/v1","key":"DEMO-1","project":"DEMO","seq":1,"type":"Task","hierarchy":0,"parent":null,"summary":"Example","description":"","note_links":[],"status":"To Do","category":"new","pinned":false,"priority":null,"start":null,"due":null,"story_points":null,"labels":[],"links":[],"sprint":null,"closed_sprints":[],"created":"2026-12-02T03:04:05.678Z","updated":"2026-12-02T03:04:05.678Z","resolved":null,"archived":null,"version":1}`

### Query result schemas

| Schema | Key | Type | Nullable | Notes or example |
|---|---|---|:---:|---|
| `list/v1` | `query` | string | no | original query |
| `list/v1` | `total` | integer | no | count before `--limit` |
| `list/v1` | `issues` | list issue[] | no | key order unless `ORDER BY` is given |
| `tree/v1` | `query` | string | no | original query |
| `tree/v1` | `groups` | object[] | no | `{epic,extra,tasks,stats}`; `epic` may be null |
| `stats/v1` | `by_category` | object | no | `{new,indeterminate,done}` integer counts |
| `stats/v1` | `pinned_open`, `due_open` | integer | no | independent counts |
| `pick/v1` | `issues` | object[] | no | `{key,summary,type,status,category,sprint,closed_sprints}`; sprint values follow the same rules as list issues |
| `transitions/v1` | `key`, `current` | string | no | issue key and current status |
| `transitions/v1` | `available` | object[] | no | `{status,category,name}`; `name` may be null |

Examples: `{"schema":"rs-tickets.list/v1","query":"","total":0,"issues":[]}`; `{"schema":"rs-tickets.stats/v1","by_category":{"new":0,"indeterminate":0,"done":0},"pinned_open":0,"due_open":0}`.

Tree task objects are `{issue,extra,subtasks,subtask_progress}`. `subtask_progress` is `{done,total,pct}`. Group statistics are `{total,done,open,overdue,today,soon,nearest_due,task_count,subtask_count,updated}`; `nearest_due` and `updated` may be null.

### `rs-tickets.project/v1`

| Key | Type | Nullable | Notes or example |
|---|---|:---:|---|
| `schema` | string | no | `rs-tickets.project/v1` |
| `key`, `name` | string | no | `DEMO`, `Demo` |
| `next_seq` | integer | no | next issue sequence |
| `issue_types` | object[] | no | `{name,hierarchy,aliases}` |
| `statuses` | object[] | no | `{name,category,position,pinned}` |
| `priorities` | object[] | no | `{name,position}`; position 0 is highest |
| `transitions` | object[] | no | `{from,to,name}`; `from` and `name` may be null |
| `required_fields` | object[] | no | `{type,field}` |

Example: `{"schema":"rs-tickets.project/v1","key":"DEMO","name":"Demo","next_seq":1,"issue_types":[],"statuses":[],"priorities":[],"transitions":[],"required_fields":[]}`.

`rs-tickets.project-renamed/v1` reports the former and current keys, the resulting project name, and the affected issue, sprint, comment, label, link, and event counts. Its keys are emitted in the order listed in the contract table.

### Sprint schemas

| Schema | Key | Type | Nullable | Notes or example |
|---|---|---|:---:|---|
| `sprint/v1` | sprint fields | see shared sprint object | as above | fields are flattened at the top level |
| `sprint/v1` | `issues` | issue[] | key optional | present only for `sprint show --issues`; subtasks are excluded |
| `sprints/v1` | `sprints` | sprint[] | no | active, future, then closed |
| `burndown/v1` | `sprint` | sprint | no | sprint metadata |
| `burndown/v1` | `days` | object[] | no | `{date,total,done,remaining,added,removed}` integers after `date` |

Example: `{"schema":"rs-tickets.sprints/v1","sprints":[]}`.

### Sprint groups

In `rs-tickets.sprint-groups/v1`, each item in `groups` has `sides`, `mismatch`, and `pending`. `mismatch` means available sides differ in name, dates, or state. `pending` means creation is still planned. Each item in `candidates` is an array of ungrouped open sides from multiple ledgers with identical start and end dates. A side has a `store` name, a `sprint` summary or `null`, and a localized `reason` or `null`. An unavailable side has a reason and a null sprint.

In `rs-tickets.sprint-group-result/v1`, `results` gives one entry per ledger. Each entry has `store`, `sprint` (or `null` when unavailable), `status` (`applied`, `already`, or `failed`), and `reason` (usually `null`). `next` gives the next sprint summary when completing into a new sprint. `issue_count` is present when a delete or its confirmation can count the affected issues. `mismatch` describes the returned sprint summaries. An optional top-level `reason` describes a failure finalizing the local group record after ledger writes. Preflight and partial write failures still report results on stdout and exit with status 1. Argument or registry errors go to stderr. Single-ledger `complete --carry-over new` returns the closed sprint in the existing `rs-tickets.sprint/v1` schema.

A sprint summary contains `id`, `project`, `name`, `start`, `end`, and `state`, plus `provisional_id` when the sprint has a number collision. Dates can be `null`.


### `rs-tickets.snapshot/v1`

| Key | Type | Nullable | Notes or example |
|---|---|:---:|---|
| `schema` | string | no | `rs-tickets.snapshot/v1` |
| `generated_at` | string | no | UTC generation timestamp |
| `revision` | integer | no | maximum event id, or `0` |
| `today` | string | no | local calendar date |
| `projects` | object[] | no | `{key,name,aliases,issue_types,statuses,priorities,required_fields}`, key order; aliases are sorted and priorities are ordered by position |
| `issues` | object[] | no | all issues, including archived issues, in project-key and numeric-sequence order |
| `sprints` | sprint[] | no | project then id order; no issue array |
| `links` | object[] | no | `{type,source,target}`, type/source/target order |
| `views` | object[] | no | `{project,name,jql}`, project/name order |
| `store` | string | yes | the ledger the snapshot was written from; `null` for a single file |
| `default_store` | string | yes | `default` of `stores.toml` when written; `null` when there is none (always `null` for a single file) |

Snapshot issues retain `schema: "rs-tickets.issue/v1"`, omit `description`, and add `aliases: string[]`, `due_state: string`, `note_links: string[]`, `has_description: boolean`, and `comment_count: integer`; they retain `sprint` and `closed_sprints`. Aliases are sorted. Snapshot sprints retain `schema: "rs-tickets.sprint/v1"`. `due_state` is one of `none`, `overdue`, `today`, `soon`, or `later`.

Example: `{"schema":"rs-tickets.snapshot/v1","generated_at":"2026-12-02T03:04:05.678Z","revision":0,"today":"2026-12-02","projects":[],"issues":[],"sprints":[],"links":[],"views":[],"store":null,"default_store":null}`.

### Saved-view schemas

A view definition is `{"version":1,"query":string|null,"filter":{"types":string[],"statuses":string[],"priorities":string[],"priority_none":boolean,"labels":string[],"due":"all"|"overdue"|"within_seven_days"|"none","text":string},"sort":{"key":string,"descending":boolean}|null,"show_done":boolean,"backlog":boolean}`. Filter values are names rather than database ids. `warnings` lists names that could not be resolved when the view was evaluated. A `views/v1` item is `{project,name,summary,updated}`. A confirmed deletion emits `view-deleted/v1` with `deleted: true`; the preview without `--yes` uses the standard error schema and changes nothing.

### Import, export, and health schemas

| Schema | Keys and types | Nullable | Notes or example |
|---|---|:---:|---|
| `import-report/v1` | map fields `issue_types`, `categories`, `sprints`; integer fields `comments`, `links`, `browse_links`, `unchanged`; array fields `lossy_adf`, `unmapped_priorities`, `unmapped_link_types`, `missing_parents`, `local_conflicts`, `deleted` | keys conditional | convert/all report |
| `import-report/v1` | `phase: string`, `project: string` | keys conditional | fetch-only report |
| `import-verify/v1` | `project: string`, `jira_total: integer`, `database_total: integer`, `jira_done: integer`, `database_done: integer`, `matches: boolean` | no | count comparison |
| `import-file/v1` | `source: string`, `format: string`, `dry_run: boolean`, `created: {key,summary,type,parent,ref,rule_points?}[]` | item `parent`, `ref` | `source` is the path or `-`; `created` is in creation order, and with `dry_run` lists the keys that would be given. An item includes numeric `rule_points` when a point rule supplied the value |
| `import-inbox/v1` | `store: string`, `dry_run: boolean`, `files: {path,format,status,created,problems,archive}[]`, `ignored: {path,reason}[]` | item `archive` | `status` is `imported`, `invalid`, `claimed_elsewhere`, `push_failed`, or `failed_after_claim`; `created` as in `import-file/v1`; `problems` as in `details.problems` below; `archive` is the copy in `local/inbox-archive/` |
| `import-formats/v1` | `formats: {name,extensions,defaults}[]` | no | without a format argument; `defaults` tells whether the format can hold file defaults |
| `import-formats/v1` | `name: string`, `extensions: string[]`, `defaults: boolean`, `fields: {name,type,required,description}[]`, `default_keys: string[]`, `example: string` | no | with a format argument |
| `export/v1` | `schema_version: integer`, `tables: object<string,integer>` | no | deterministic table row counts; current exports use version 6, and restore accepts versions 1 through 6 |
| `doctor/v1` | `db: string`, `schema_version: integer`, `integrity: string`, `foreign_key_violations: integer` | no | database health; a current database reports schema version 6 |

`doctor/v1` adds `quarantined_ops: integer` only when operations of the log were set aside after failing to apply, and `duplicates: {kind,project,value,count}[]` only when values that should be unique are shared (`kind` is `issue_seq`, `sprint_seq`, `active_sprint`, `view_name`, or `recur_name`).

`import file` reports problems in its input as `rs-tickets.error/v1` with code `invalid`; `details.problems` lists every problem as `{position,field,message}`, where `position` is a line number (CSV, JSONL), a record index from 0 (JSON, TOML, YAML), or the string `defaults`. `import inbox` exits with status 1 when a file is `invalid`, `push_failed`, or `failed_after_claim`; its report then goes to standard error and standard output is empty.

Example: `{"schema":"rs-tickets.import-verify/v1","project":"DEMO","jira_total":1,"database_total":1,"jira_done":0,"database_done":0,"matches":true}`.

### `rs-tickets.error/v1`

| Key | Type | Nullable | Notes or example |
|---|---|:---:|---|
| `schema` | string | no | `rs-tickets.error/v1` |
| `code` | string | no | stable code below |
| `message` | string | no | localized for `--lang` |
| `details` | object | no | command-specific structured details, possibly empty |

| Exit status | Codes |
|---:|---|
| 0 | success; automatic snapshot failure is only a warning |
| 1 | `invalid`, `not_found`, `missing_fields`, `hierarchy`, `workflow`, `query` |
| 2 | `conflict` |
| 3 | `internal` |

Errors are one JSON line on standard error and leave standard output empty. Import differences use their report schema on standard error with exit status 1.

### Additional schemas

| Schema | Keys and types | Nullable | Example |
|---|---|:---:|---|
| `projects/v1` | `projects: {key:string,name:string,next_seq:integer}[]` | no | `{"schema":"rs-tickets.projects/v1","projects":[]}` |
| `backup/v1` | `directory:string`, `database:string`, `export:string`, `skipped_mirrors:string[]` | no | backup artifact names |
| `sprint-membership/v1` | `removed:string[]` | no | `{"schema":"rs-tickets.sprint-membership/v1","removed":[]}` |
| `sprint-deleted/v1` | `id:integer`, `project:string`, `name:string`, `state:string`, `returned_to_backlog:string[]` | no | `state` is the state before deletion (`future` or `active`); `returned_to_backlog` lists the level-0 issue keys in key order |
| `recur-rule/v1` | recurrence rule fields listed in the contract table | `parent`, `priority`, `story_points`, `weekday`, `month_day`, `until_date` | add/edit/pause/resume result |
| `recur-rules/v1` | `rules:{project,name,schedule,next,paused}[]` | item `next` | project/name order |
| `recur-show/v1` | `rule: RecurRule`, `next:{date,seq,summary,start,due}[]` | rule nullable fields | five-occurrence preview |
| `recur-removed/v1` | `project:string`, `name:string`, `removed:boolean` | no | `removed` is false without `--yes` |
| `recur-run/v1` | `today:string`, `dry_run:boolean`, `created:{key,project,rule,occurrence_date,seq,summary,start,due,parent,rule_points?}[]` | item `parent` | occurrence-date order within project/rule order. An item includes numeric `rule_points` when a point rule supplied the value |
| `log/v1` | `operations: Operation[]` | no | newest first; each operation has `id`, `at`, `actor`, `kind`, and `summary` |

### Ledger and sync schemas

These schemas are produced by the [ledger and sync](sync.md) commands. Paths are absolute strings. `seconds` is the elapsed time of the command and is not stable between runs.

| Schema | Key | Type | Nullable | Notes or example |
|---|---|---|:---:|---|
| `store-which/v1` | `store` | string | yes | ledger name; `null` for a single file |
| `store-which/v1` | `database` | string | no | database that the command would open |
| `store-which/v1` | `source` | string | no | `db-flag`, `store-flag`, `key`, `db-env`, `store-env`, `project-file`, `default`, or `single-file` |
| `store-which/v1` | `file` | string | yes | `.rs-tickets.toml` or `stores.toml` that named the ledger |
| `store-which/v1` | `variable` | string | yes | `RS_TICKETS_DB` or `RS_TICKETS_STORE` when one of them decided |
| `store-list/v1` | `stores` | object[] | no | `{name,path,default,current,remote}` in name order; `remote` may be null |
| `store-list/v1` | `current` | store-which object | yes | how the current ledger was chosen; `null` when choosing failed |
| `store-list/v1` | `error` | string | yes | why choosing failed |
| `store-default/v1` | `default`, `file` | string | no | new default and the `stores.toml` path |
| `store-remove/v1` | `name`, `path` | string | no | removed registration and its directory |
| `store-remove/v1` | `was_default`, `directory_kept` | boolean | no | `directory_kept` is always `true` |
| `store-init/v1` | `name`, `path`, `ledger_id`, `replica` | string | no | new ledger and this machine's replica id |
| `store-init/v1` | `from` | string | yes | `--from` database |
| `store-init/v1` | `genesis` | object | no | `{file,groups,operations,bytes}` |
| `store-init/v1` | `comparison`, `source_changes` | comparison | no | the ledger's database against one rebuilt from the genesis (always `same: true`), and what turning the source into a ledger changed |
| `store-init/v1` | `git` | object | no | `{repository,remote,pushed,warning}`; `remote` and `warning` may be null |
| `store-clone/v1` | `name`, `path`, `url`, `ledger_id` | string | no | cloned ledger |
| `store-clone/v1`, `sync-verify/v1`, `sync-rebuild/v1` | `groups`, `operations` | integer | no | operation groups and operations read from the log |
| `sync/v1` | `ledger`, `status` | string | no | `status` is `ok`, or `busy` when another sync held the lock |
| `sync/v1` | `remote`, `committed_pending` | boolean | no | whether the ledger has a remote; whether leftover writes were committed first |
| `sync/v1` | `rounds`, `push_attempts`, `imported_groups`, `pushed_commits` | integer | no | `imported_groups` counts other replicas' groups applied |
| `sync/v1` | `rekeyed` | object[] | no | `{kind,old,new}`; `kind` is `issue` or `sprint`, for example `{"kind":"issue","old":"DEMO-2~D7E3","new":"DEMO-3"}` |
| `sync-status/v1` | `ledger` | string | no | ledger name |
| `sync-status/v1` | `git`, `failing` | boolean | no | whether git and the repository are usable; whether the last sync failed |
| `sync-status/v1` | `remote` | string | yes | `origin` URL |
| `sync-status/v1` | `unpushed` | integer | yes | commits not on the remote's `main`; `null` without a remote |
| `sync-status/v1` | `last_success`, `last_failure` | object | yes | `{at,message}` |
| `sync-status/v1` | `replicas` | object[] | no | `{replica,host,created_at,last_hlc,own}`; `host`, `created_at`, and `last_hlc` may be null |
| `sync-status/v1` | `recent_rekeys` | object[] | no | `{at,kind,old,new}`, newest last |
| `sync-verify/v1` | `same` | boolean | no | whether the databases agree; the exit status is 1 when they do not |
| `sync-verify/v1` | `comparison` | comparison | no | see below |
| `sync-rebuild/v1` | `backup`, `replica` | string | yes | copy of the replaced database; this machine's replica id |
| `sync-rebuild/v1` | `carried` | object | no | `{import_raw,events,operations}` row counts carried over from the old database |
| `sync-rebuild/v1` | `changes` | comparison | yes | the rebuilt database against the one it replaced |
| `config/v1` | `file` | string | no | configuration file that was read or written |
| `config/v1` | `key` | string | no | `snapshot.path`, `sync.auto`, `sync.tui_fetch_minutes`, `sync.tui_import_inbox`, `sync.create_fetch_timeout_ms`, `tui.footer`, `tui.layout`, `create.*`, `transition.set_start_date`, `points.sum_children`, or the scalar `points.suggest.*` keys |
| `config/v1` | `value` | string, boolean, or integer | yes | value after the command; `null` when the key is not set |
| `stats-all-stores/v1` | `stores` | object[] | no | `stats/v1` objects with an added `store` field, one per ledger |
| `stats-all-stores/v1` | `total` | `stats/v1` object | no | sum over the ledgers |

A comparison is `{same,canonical_same,differing_rows,differing_columns,differences}`: `same` and `canonical_same` are booleans, `differing_rows` is an integer, `differing_columns` is `{table,column,rows,left_only,right_only}[]` (column `*` stands for rows that exist on one side only), and `differences` lists at most 20 examples as `{table,row,column,left,right}`, where `left` and `right` may be null.

With `--all-stores`, `list/v1` and `pick/v1` keep their shape; each issue gets a trailing `store: string` field (`null` when no ledger is registered and the single file was read). Issue `key` values stay without the ledger name.

Examples: `{"schema":"rs-tickets.store-which/v1","store":"personal","database":"/home/me/.local/share/rs-tickets/stores/personal/local/tickets.db","source":"default","file":"/home/me/.local/share/rs-tickets/stores.toml","variable":null}`; `{"schema":"rs-tickets.config/v1","file":"/home/me/.local/share/rs-tickets/stores/personal/local/config.toml","key":"sync.auto","value":null}`.

### Point rules and recalculation

In `points-rules/v1`, `rules` contains `{number,parent,type,summary,points,reason}[]`. The one-based `number` is an integer. `parent`, `type`, `summary`, and `reason` are strings or `null`. `points` is a number or `null`. Invalid rules include an English `reason`. Both `add` and `remove` return the updated list.

In `points-recalc/v1`, `applied` is true when `--apply` was requested. `changes` contains `{key,old,total}[]`, with a string issue key, a number or `null` for `old`, and a number for `total`.

### Point suggestions

```json
{"schema":"rs-tickets.points-suggest/v1","suggestions":[{"key":"PROJ-12","summary":"Document the recovery procedure","current":null,"points":3.0,"source":"estimate","reason":"The procedure is known and needs a concise walkthrough.","status":"suggested"}]}
```

Each suggestion has a string `key`, `summary`, and `reason`. `current` and `points` are numbers or `null`. `source` is `children`, `rule`, or `estimate`. `status` is `suggested` for an available proposal, `undecided` when no value could be proposed, `failed` when estimation or a write failed, `applied` when written, or `skipped` when a write was skipped. JSON output never prompts. `--yes` applies proposals for issues with empty points. Per-issue failures are reported in this output and produce exit status 1. Command-level errors, such as a missing guide, use `rs-tickets.error/v1` on stderr.

## Sprint velocity

```json
{"sprints":[{"id":7,"name":"Sprint 7","start_date":"2026-01-01","end_date":"2026-01-07","completed_at":"2026-01-07T09:00:00Z","completed_points":13.0,"completed_issues":4}],"average_last_3":11.5}
```

`average_last_3` is `null` when no closed sprint exists.

## Obsidian notes

```json
{"key":"DEMO-12","notes":[{"label":"Architecture","path":"Design/Architecture","uri":"obsidian://open?vault=MyVault&file=Design/Architecture","source":"description"},{"label":"Review","path":"Reviews/Review","uri":null,"source":"frontmatter"}]}
```

`source` is `description` or `frontmatter`; `uri` is `null` when the note cannot be opened.
