**English** | [日本語](query.ja.md)

# Query language

`list --jql`, `stats --jql`, `render wbs --jql`, `tui --jql`, `[tui] default_jql`, and the TUI search box all accept the same query language. It is a subset of Jira's JQL. Values are always passed to SQLite as bound parameters, so a query cannot change the SQL statement.

```sh
rs-tickets list --jql 'project = DEMO AND statusCategory != Done ORDER BY due ASC, priority DESC'
```

An empty query matches every issue and sorts by key.

## Example data

The examples below were run against this data, with today being 2026-12-07:

| Key | Type | Parent | Status | Priority | Labels | Start | Due | Sprint |
|---|---|---|---|---|---|---|---|---|
| DEMO-1 | Epic | — | To Do | — | — | — | — | — |
| DEMO-2 | Task | DEMO-1 | In Progress | High | web | — | 2026-12-20 | Sprint-50 (active) |
| DEMO-3 | Subtask | DEMO-2 | To Do | — | — | — | — | (follows DEMO-2) |
| DEMO-4 | Task | DEMO-1 | Done | — | infra | 2026-12-01 | 2026-12-04 | Sprint-49 (closed) |
| DEMO-5 | Bug | — | To Do | Highest | web, urgent | — | — | Sprint-51 (future) |
| DEMO-6 | Task | — | To Do | Low | — | — | 2026-12-10 | Sprint-50 (active) |

DEMO-4 has the description "Use the staging bucket first." and the comment "Checked with the registrar." DEMO-6 was in Sprint-49 and was returned to the backlog when that sprint was completed, then added to Sprint-50.

## Structure

```text
query   := [ condition ] [ ORDER BY order { , order } ]
condition := term { OR term }
term      := factor { AND factor }
factor    := NOT factor | ( condition ) | clause
clause    := field operator value
           | field [NOT] IN ( value { , value } )
           | field [NOT] IN function()
           | field IS [NOT] EMPTY
order     := field [ ASC | DESC ]
```

- `AND` binds tighter than `OR`. Use parentheses to group.
- `NOT` negates the factor that follows it.
- Keywords (`AND`, `OR`, `NOT`, `IN`, `IS`, `EMPTY`, `NULL`, `ORDER BY`, `ASC`, `DESC`), field names, and function names are case-insensitive.

```text
type = Task AND (priority = High OR due < 2026-12-15)     → DEMO-2, DEMO-4, DEMO-6
type = Task AND priority = High OR type = Bug             → DEMO-2, DEMO-5
NOT statusCategory = Done                                 → DEMO-1, DEMO-2, DEMO-3, DEMO-5, DEMO-6
not type = Epic and priority is empty                     → DEMO-3, DEMO-4
```

## Values

- A bare word runs until whitespace or one of `( ) , = ! < > ~ ' "`. Words may contain non-ASCII characters, such as `タスク`.
- Text with spaces or those characters must be quoted with `"` or `'`. Inside quotes, `\\`, `\"`, and `\'` are the only escapes.
- `IN` takes a parenthesized, comma-separated list. The only exception is a single function: `sprint in openSprints()`.
- `IS EMPTY` and `IS NULL` are the same. `IS NOT EMPTY` is the negation.
- A value that names nothing, such as `priority = Urgent`, is not an error; it matches nothing.

```text
status = "In Progress"                 → DEMO-2
summary ~ "say \"hi\""                 → (no issues)
summary ~ 'FAQ'                        → DEMO-6
```

`status = In Progress` without quotes is a query error, because `Progress` is left over after the clause.

## Fields

| Field | Aliases | Operators | `IN` | `IS EMPTY` |
|---|---|---|:---:|:---:|
| `project` | | `=` `!=` | yes | no |
| `key` | `issuekey`, `id` | `=` `!=` `>` `>=` `<` `<=` | yes | no |
| `type` | `issuetype` | `=` `!=` | yes | no |
| `hierarchy` | `issuetype.hierarchyLevel` | `=` `!=` `>` `>=` `<` `<=` | no | no |
| `status` | | `=` `!=` | yes | no |
| `statusCategory` | `category` | `=` `!=` | yes | no |
| `priority` | | `=` `!=` | yes | yes |
| `labels` | `label` | `=` `!=` | yes | yes |
| `parent` | | `=` `!=` | yes | yes |
| `sprint` | | `=` `!=` | yes | yes |
| `due` | `duedate` | `=` `!=` `>` `>=` `<` `<=` | no | yes |
| `start` | `startdate` | `=` `!=` `>` `>=` `<` `<=` | no | yes |
| `created` | | `=` `!=` `>` `>=` `<` `<=` | no | no |
| `updated` | | `=` `!=` `>` `>=` `<` `<=` | no | no |
| `resolved` | `resolutiondate` | `=` `!=` `>` `>=` `<` `<=` | no | yes |
| `summary` | | `~` `!~` | no | no |
| `description` | | `~` `!~` | no | no |
| `comment` | | `~` `!~` | no | no |
| `text` | | `~` | no | no |

Using an operator a field does not support is a query error that lists the operators the field accepts.

### Empty values and `!=`

For `priority`, `parent`, `due`, `start`, and `resolved`, the comparison operators `=`, `!=`, `<`, and so on never match an issue where the field is empty. In particular `!=` does not include empty values:

```text
priority != High        → DEMO-5, DEMO-6          (DEMO-1, DEMO-3, DEMO-4 have no priority)
parent != DEMO-1        → DEMO-3
due != 2026-12-10       → DEMO-2, DEMO-4
```

Add `OR field is EMPTY` to include them. `labels` and `sprint` work on sets instead and are described below.

### project, key, parent

Matching is case-insensitive and also accepts former keys kept by `project rename`. `key` comparisons with `<`, `>`, and so on compare the number within one project.

```text
project = DEMO                 → all six issues
key in (DEMO-1, DEMO-4)        → DEMO-1, DEMO-4
key >= DEMO-3                  → DEMO-3, DEMO-4, DEMO-5, DEMO-6
parent = DEMO-1                → DEMO-2, DEMO-4
parent is EMPTY                → DEMO-1, DEMO-5, DEMO-6
```

### type and hierarchy

`type` matches an issue type name or any of its aliases, case-insensitively. `hierarchy` compares the level of the issue's type: `1` for epics, `0` for tasks and bugs, `-1` for subtasks.

```text
type = Bug                     → DEMO-5
issuetype in (Task, Bug)       → DEMO-2, DEMO-4, DEMO-5, DEMO-6
type = タスク                  → DEMO-2, DEMO-4, DEMO-6
hierarchy >= 0                 → DEMO-1, DEMO-2, DEMO-4, DEMO-5, DEMO-6
```

### status and statusCategory

`status` matches a status name case-insensitively. `statusCategory` matches the category of the status. Its values are normalized:

| Written | Category |
|---|---|
| `Done`, `done` | `done` |
| `"To Do"`, `todo`, `new` | `new` |
| `"In Progress"`, `indeterminate` | `indeterminate` |

```text
status in ("To Do", "In Progress")     → DEMO-1, DEMO-2, DEMO-3, DEMO-5, DEMO-6
statusCategory = Done                  → DEMO-4
statusCategory != Done                 → DEMO-1, DEMO-2, DEMO-3, DEMO-5, DEMO-6
category in (new, indeterminate)       → DEMO-1, DEMO-2, DEMO-3, DEMO-5, DEMO-6
```

### priority

Priority names come from each project's configured list and are matched case-insensitively. Bare non-ASCII names such as `必ずやる` work without quotes; quote names that contain spaces.

```text
priority = Highest                     → DEMO-5
priority in (High, Highest)            → DEMO-2, DEMO-5
priority is EMPTY                      → DEMO-1, DEMO-3, DEMO-4
```

`<` and `>` are not available for `priority`; use `IN`, or `ORDER BY priority`.

### labels

An issue has a set of labels. `labels = X` means "has label X", and `labels != X` means "does not have label X", which includes issues without labels. `IN` means "has at least one of", and `NOT IN` means "has none of". Matching is case-insensitive.

```text
labels = web                   → DEMO-2, DEMO-5
labels != web                  → DEMO-1, DEMO-3, DEMO-4, DEMO-6
labels in (infra, urgent)      → DEMO-4, DEMO-5
labels is EMPTY                → DEMO-1, DEMO-3, DEMO-6
```

### sprint

A sprint value is a sprint ID or a sprint name (case-insensitive). A subtask is matched through its parent's sprint membership.

- `sprint = X` matches issues that are currently recorded in sprint X, whatever its state. Finished issues stay recorded in a closed sprint; unfinished issues that were carried over or returned to the backlog when it was completed do not.
- `sprint in openSprints()` matches membership in a future or active sprint, `futureSprints()` in a future sprint, and `closedSprints()` in a closed sprint. Functions and literal values can be mixed in one list.
- `sprint is EMPTY` means "in no future or active sprint", that is, in the backlog. An issue that is only in closed sprints counts as empty.

```text
sprint = 2                     → DEMO-2, DEMO-3, DEMO-6
sprint = "Sprint-49"             → DEMO-4
sprint in openSprints()        → DEMO-2, DEMO-3, DEMO-5, DEMO-6
sprint in futureSprints()      → DEMO-5
sprint in closedSprints()      → DEMO-4
sprint in (2, futureSprints()) → DEMO-2, DEMO-3, DEMO-5, DEMO-6
sprint is EMPTY                → DEMO-1, DEMO-4
```

### Dates: due, start, created, updated, resolved

A date value is one of:

| Value | Meaning |
|---|---|
| `2026-12-10` | A calendar date in strict `YYYY-MM-DD` form. Quoting is optional. |
| `7d`, `-3d`, `2w`, `-1w`, `0d` | Today plus or minus a number of days (`d`) or weeks (`w`). |
| `now()` | The current moment for `created`, `updated`, and `resolved`; today for `due` and `start`. |
| `startOfDay()` | The start of today. |
| `endOfDay()` | The end of today. |

"Today" is the local calendar date of the machine.

`due` and `start` hold dates, so every form above reduces to a date and compares as a date.

`created`, `updated`, and `resolved` hold timestamps. With a date or relative date, `=` matches the whole local day and `!=` everything outside it; `<`, `<=`, `>`, and `>=` compare with the start of that day. So `created > 2026-12-07` also includes issues created during 2026-12-07; write `created >= 2026-12-08` for "after that day". `endOfDay()` is the last millisecond of today.

```text
due < 2026-12-15               → DEMO-4, DEMO-6
due < 0d                       → DEMO-4                 (overdue, whatever the status)
due <= 7d                      → DEMO-4, DEMO-6
due >= -1w                     → DEMO-2, DEMO-4, DEMO-6
due is EMPTY                   → DEMO-1, DEMO-3, DEMO-5
start = 2026-12-01             → DEMO-4
created = 2026-12-07           → all six issues
created >= startOfDay()        → all six issues
updated >= -1d                 → all six issues
resolved >= -1w                → DEMO-4
```

Combine with `statusCategory != Done` to find unfinished overdue issues.

### Text: summary, description, comment, text

`~` matches a case-insensitive substring and `!~` its absence. `text ~` searches the summary, the description, and every comment, and does not support `!~`. Case folding applies to ASCII letters.

```text
summary ~ landing              → DEMO-2
summary ~ "landing page"       → DEMO-2
summary !~ write               → DEMO-1, DEMO-3, DEMO-4, DEMO-5
description ~ staging          → DEMO-4
comment ~ registrar            → DEMO-4
text ~ registrar               → DEMO-4
```

## ORDER BY

```text
ORDER BY field [ASC|DESC] { , field [ASC|DESC] }
```

`ASC` is the default. After the listed fields, results are always ordered by project key and issue number.

| Field | Aliases | Notes |
|---|---|---|
| `key` | `issuekey`, `id` | Project key, then number. |
| `due` | `duedate` | Empty values last in both directions. |
| `start` | `startdate` | Empty values last in both directions. |
| `resolved` | `resolutiondate` | Empty values last in both directions. |
| `created`, `updated` | | Timestamps. |
| `priority` | | Uses the position in each issue's project list. `DESC` puts position 0 first; `ASC` reverses it. Empty values last in both directions. |
| `status` | | By category (`new`, `indeterminate`, `done`), then by the status position. |
| `summary` | | Case-insensitive. |
| `type` | `issuetype` | Case-insensitive type name. |

```text
ORDER BY priority DESC         → DEMO-5, DEMO-2, DEMO-6, DEMO-1, DEMO-3, DEMO-4
ORDER BY due                   → DEMO-4, DEMO-6, DEMO-2, DEMO-1, DEMO-3, DEMO-5
ORDER BY due DESC              → DEMO-2, DEMO-6, DEMO-4, DEMO-1, DEMO-3, DEMO-5
ORDER BY status DESC, key      → DEMO-4, DEMO-2, DEMO-1, DEMO-3, DEMO-5, DEMO-6
```

When a query spans projects or `--all-stores`, each issue uses the position in its own project's list. Equal positions are tied and the normal following sort fields, project key, and issue number decide their order.

The TUI's default query for the first project is:

```text
project = DEMO AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC
```

## Errors

A malformed query exits with status 1 and the code `query`. The message gives the character position (counted from 0, in Unicode characters), the text found, and what was expected. With `--json`, the same values are in `details`:

```console
$ rs-tickets list --jql 'status = In Progress'
query error at character 12: unexpected trailing input; found "Progress", expected end of input
$ rs-tickets --json list --jql 'labels ~ web'
{"code":"query","details":{"expected":"=, !=, IN, NOT IN, or IS EMPTY","found":"~","position":7},"message":"query error at character 7: operator is not valid for field; found \"~\", expected =, !=, IN, NOT IN, or IS EMPTY","schema":"rs-tickets.error/v1"}
```

Other examples of errors: an unknown field (`foo = bar`), an unparenthesized literal after `IN` (`project in DEMO`), an invalid date (`due < 2026-1-5`), a function in the wrong place (`key in openSprints()`), and `text !~ x`.
