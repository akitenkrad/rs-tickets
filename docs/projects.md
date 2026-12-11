**English** | [日本語](projects.ja.md)

# Projects, keys, issue types, and priorities

## Configure priorities

Each project has its own ordered priority list. Position 0 is the highest priority. New projects start with `Highest`, `High`, `Medium`, `Low`, and `Lowest`, but the names and order are not otherwise fixed.

```sh
rs-tickets priority list TODO
rs-tickets priority add TODO "Must do" --position 0
rs-tickets priority move TODO "Must do" 1
rs-tickets priority remove TODO Medium
rs-tickets priority remove TODO Low --clear --yes
```

Names are matched case-insensitively and stored with the spelling configured for the project. Removing a priority in use is refused unless `--clear` is given. With `--clear --yes`, the priority is also cleared from every issue, including archived issues, and recurring template in one operation. Without `--yes`, the command reports the affected issue and template counts and changes nothing. An empty priority list is allowed.

## Rename a project

Preview a project-key rename by omitting `--yes`. The command reports the affected issue, sprint, comment, label, link, and event counts and does not modify the database.

```sh
rs-tickets --db ./tickets.db project rename DEMO TODO
rs-tickets --db ./tickets.db project rename DEMO TODO --name "Todo" --yes
```

The confirmed command renames `DEMO-n` to `TODO-n` without changing the numeric sequence. `--json` returns `rs-tickets.project-renamed/v1` with `old`, `new`, `name`, and the affected counts.

The former project key and every former issue key remain aliases. Project and issue arguments accept those aliases, including project filters, parents, transitions, comments, links, and sprint membership. Query values in `project`, `key`, and `parent` clauses also resolve aliases. Output always uses the current key. Description text, comment bodies, historical event values, and Jira source data are left unchanged.

`import jira --project` rejects a former project key before contacting Jira, because importing it would duplicate the renamed project.

## Add and rename issue types

```sh
rs-tickets project type add TODO THEME --hierarchy 1
rs-tickets project type add TODO TASK --hierarchy 0 --position 10
rs-tickets project type rename TODO Task TASK
```

Hierarchy must be `-1`, `0`, or `1`. If `--position` is omitted, the new type is placed after the existing types. Renaming updates issues and required-field settings and preserves the former name as an alias, so commands such as `create --type Task` continue to work. An issue may change to another type at the same hierarchy, for example from `EPIC` to `THEME`.

When `n` creates a child in the TUI, the initial type is selected by hierarchy: hierarchy `0` under a hierarchy `1` issue, and hierarchy `-1` under a hierarchy `0` issue. If that hierarchy has several types, the smallest configured position wins.
