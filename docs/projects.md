**English** | [日本語](projects.ja.md)

# Projects, keys, and issue types

## Rename a project

Preview a project-key rename by omitting `--yes`. The command reports the affected issue, sprint, comment, label, link, and event counts and does not modify the database.

```sh
rs-tickets --db ./tickets.db project rename DEMO TODO
rs-tickets --db ./tickets.db project rename DEMO TODO --name "Todo" --yes
```

The confirmed command renames `DEMO-n` to `TODO-n` without changing the numeric sequence. `--json` returns `rs-tickets.project-renamed/v1` with `old`, `new`, `name`, and the affected counts.

The former project key and every former issue key remain aliases. Project and issue arguments accept those aliases, including project filters, parents, transitions, comments, links, sprint membership, and archive operations. Query values in `project`, `key`, and `parent` clauses also resolve aliases. Output always uses the current key. Description text, comment bodies, historical event values, and Jira source data are left unchanged.

`import jira --project` rejects a former project key before contacting Jira, because importing it would duplicate the renamed project.

## Add and rename issue types

```sh
rs-tickets project type add TODO THEME --hierarchy 1
rs-tickets project type add TODO TASK --hierarchy 0 --position 10
rs-tickets project type rename TODO Task TASK
```

Hierarchy must be `-1`, `0`, or `1`. If `--position` is omitted, the new type is placed after the existing types. Renaming updates issues and required-field settings and preserves the former name as an alias, so commands such as `create --type Task` continue to work. An issue may change to another type at the same hierarchy, for example from `EPIC` to `THEME`.

When `n` creates a child in the TUI, the initial type is selected by hierarchy: hierarchy `0` under a hierarchy `1` issue, and hierarchy `-1` under a hierarchy `0` issue. If that hierarchy has several types, the smallest configured position wins.
