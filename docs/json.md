**English** | [日本語](json.ja.md)

# JSON output contract

This document is the normative contract for `--json` output. **The first table is read by `tests/all/json_contract.rs`.** Keep its header and three-column Markdown format unchanged. Keys are comma-separated and written in serialization order; a trailing `?` means that the key is conditional. A test verifies that required keys are present and that no undocumented key is emitted.

Every command writes exactly one compact JSON object followed by a newline to standard output. Errors are written to standard error. Timestamps are UTC RFC 3339 strings with millisecond precision; dates use `YYYY-MM-DD`. Object keys and array ordering are stable for the same database and `RS_TICKETS_NOW`.

| Schema | Top-level keys in serialization order | Produced by |
|---|---|---|
| `rs-tickets.issue/v1` | `schema`, `key`, `project`, `seq`, `type`, `hierarchy`, `parent`, `summary`, `description`, `note_links`, `status`, `category`, `pinned`, `priority`, `start`, `due`, `story_points`, `labels`, `links`, `sprint`, `closed_sprints`, `created`, `updated`, `resolved`, `archived`, `version`, `comments?`, `history?` | `create`, `show`, `edit`, `transition`, `comment`, `link`, `unlink` |
| `rs-tickets.list/v1` | `schema`, `query`, `total`, `issues` | `list` |
| `rs-tickets.tree/v1` | `schema`, `query`, `groups` | `list --tree` |
| `rs-tickets.stats/v1` | `schema`, `by_category`, `pinned_open`, `due_open` | `stats` |
| `rs-tickets.pick/v1` | `schema`, `issues` | `pick` |
| `rs-tickets.transitions/v1` | `schema`, `key`, `current`, `available` | `transitions` |
| `rs-tickets.project/v1` | `schema`, `key`, `name`, `next_seq`, `issue_types`, `statuses`, `transitions`, `required_fields` | project configuration commands |
| `rs-tickets.project-renamed/v1` | `schema`, `old`, `new`, `name`, `issues`, `sprints`, `comments`, `labels`, `links`, `events` | `project rename --yes` |
| `rs-tickets.sprint/v1` | `schema`, `id`, `project`, `name`, `state`, `start`, `end`, `goal`, `created`, `completed`, `days_left`, `issues?` | sprint create/show/edit/start/complete/add |
| `rs-tickets.sprints/v1` | `schema`, `sprints` | `sprint list` |
| `rs-tickets.burndown/v1` | `schema`, `sprint`, `days` | `sprint burndown` |
| `rs-tickets.snapshot/v1` | `schema`, `generated_at`, `revision`, `today`, `projects`, `issues`, `sprints`, `links`, `views`, `store`, `default_store` | `snapshot` and automatic snapshot writes |
| `rs-tickets.view/v1` | `schema`, `project`, `name`, `definition`, `resulting_jql`, `created`, `updated`, `warnings` | `view save`, `view show`, `view rename` |
| `rs-tickets.views/v1` | `schema`, `views` | `view list` |
| `rs-tickets.view-deleted/v1` | `schema`, `project`, `name`, `definition`, `deleted` | `view delete` |
| `rs-tickets.import-report/v1` | `schema`, `issue_types?`, `categories?`, `sprints?`, `comments?`, `links?`, `lossy_adf?`, `unmapped_priorities?`, `unmapped_link_types?`, `missing_parents?`, `browse_links?`, `local_conflicts?`, `deleted?`, `unchanged?`, `phase?`, `project?` | `import jira` |
| `rs-tickets.import-verify/v1` | `schema`, `project`, `jira_total`, `database_total`, `jira_done`, `database_done`, `matches` | `import verify` |
| `rs-tickets.export/v1` | `schema`, `schema_version`, `tables` | `export`, `restore` |
| `rs-tickets.doctor/v1` | `schema`, `db`, `schema_version`, `integrity`, `foreign_key_violations` | `doctor` |
| `rs-tickets.error/v1` | `schema`, `code`, `message`, `details` | any failed command except reportable import differences |
| `rs-tickets.projects/v1` | `schema`, `projects` | `project list` |
| `rs-tickets.backup/v1` | `schema`, `directory`, `database`, `export`, `skipped_mirrors` | `backup` |
| `rs-tickets.sprint-membership/v1` | `schema`, `removed` | `sprint remove` |
| `rs-tickets.recur-rule/v1` | `schema`, `id`, `project`, `name`, `summary_template`, `type`, `parent`, `priority`, `labels`, `description_template`, `story_points`, `frequency`, `interval`, `weekday`, `month_day`, `duration_days`, `first_date`, `until_date`, `horizon_days`, `paused`, `created`, `updated` | `recur add`, `recur edit`, `recur pause`, `recur resume` |
| `rs-tickets.recur-rules/v1` | `schema`, `rules` | `recur list` |
| `rs-tickets.recur-show/v1` | `schema`, `rule`, `next` | `recur show` |
| `rs-tickets.recur-removed/v1` | `schema`, `project`, `name`, `removed` | `recur remove` |
| `rs-tickets.recur-run/v1` | `schema`, `today`, `dry_run`, `created` | `recur run` |
| `rs-tickets.operations/v1` | `schema`, `operations` | `undo --list` |
| `rs-tickets.undo/v1` | `schema`, `operation`, `affected_issues`, `affected_sprints`, `undone` | `undo` |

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
| `transitions` | object[] | no | `{from,to,name}`; `from` and `name` may be null |
| `required_fields` | object[] | no | `{type,field}` |

Example: `{"schema":"rs-tickets.project/v1","key":"DEMO","name":"Demo","next_seq":1,"issue_types":[],"statuses":[],"transitions":[],"required_fields":[]}`.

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

### `rs-tickets.snapshot/v1`

| Key | Type | Nullable | Notes or example |
|---|---|:---:|---|
| `schema` | string | no | `rs-tickets.snapshot/v1` |
| `generated_at` | string | no | UTC generation timestamp |
| `revision` | integer | no | maximum event id, or `0` |
| `today` | string | no | local calendar date |
| `projects` | object[] | no | `{key,name,aliases,issue_types,statuses,required_fields}`, key order; aliases are sorted |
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
| `export/v1` | `schema_version: integer`, `tables: object<string,integer>` | no | deterministic table row counts; current exports use version 5, and restore accepts versions 1 through 5 |
| `doctor/v1` | `db: string`, `schema_version: integer`, `integrity: string`, `foreign_key_violations: integer` | no | database health; a current database reports schema version 5 |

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
| `recur-rule/v1` | recurrence rule fields listed in the contract table | `parent`, `priority`, `story_points`, `weekday`, `month_day`, `until_date` | add/edit/pause/resume result |
| `recur-rules/v1` | `rules:{project,name,schedule,next,paused}[]` | item `next` | project/name order |
| `recur-show/v1` | `rule: RecurRule`, `next:{date,seq,summary,start,due}[]` | rule nullable fields | five-occurrence preview |
| `recur-removed/v1` | `project:string`, `name:string`, `removed:boolean` | no | `removed` is false without `--yes` |
| `recur-run/v1` | `today:string`, `dry_run:boolean`, `created:{key,project,rule,occurrence_date,seq,summary,start,due,parent}[]` | item `parent` | occurrence-date order within project/rule order |
| `operations/v1` | `operations: Operation[]` | no | each operation has `id`, `at`, `actor`, `kind`, `summary`, `undone`, and `undoable` |
| `undo/v1` | `operation: Operation`, `affected_issues: integer`, `affected_sprints: integer`, `undone: boolean` | no | `undone` is false for a preview and true after `--yes` |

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
