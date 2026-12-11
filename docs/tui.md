**English** | [日本語](tui.ja.md)

# Terminal UI

Start the interactive browser like any other command. It uses the same database selection as other commands (`--db`, `--store`, `RS_TICKETS_DB`, `RS_TICKETS_STORE`, `.rs-tickets.toml`, the default ledger, or the default path; see [Which ledger a command uses](sync.md#which-ledger-a-command-uses)):

```sh
rs-tickets tui
rs-tickets --db ./tickets.db --lang ja tui --jql 'project = DEMO'
rs-tickets tui --graphics off
```

`--graphics` accepts `auto` (default), `kitty`, `sixel`, `iterm2`, and `off`. WBS Gantt bars, sprint burndown charts, and epic progress are drawn as terminal images when the terminal reports an image protocol and its cell size. Headings and issue text always stay text. With `off`, or when no protocol is available, text versions are drawn instead (`▕█▏`, `◆`, `•`, `·`, and `█▓░`).

The TUI has six screens, numbered in the order of the work (1 Issues, 2 Sprint, 3 Planning, 4 WBS, 5 Calendar, 6 Settings), and an issue detail view that opens from the first five.

## Initial query

The Issues screen shows the result of a query, chosen in this order:

1. `tui --jql QUERY`.
2. `[tui] default_jql` in the `config.toml` next to the database (see [Configuration](configuration.md#tui)).
3. `project = <first project> AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC`.

```toml
[tui]
default_jql = "project = DEMO AND statusCategory != Done ORDER BY due ASC"
```

The query language is described in [Query language](query.md).

## Global keys

**Keys changed from earlier versions:** Calendar is now `5`, and Settings has moved from `5` to `6`. The other screens were previously renumbered (`3` Planning and `4` WBS; before that, `3` WBS, `4` Settings, and `5` Planning); the WBS period moves with `[` / `]` instead of `←` / `→`, which now fold and open like `h` / `l`; notes open with `O` on the detail view too (`o` no longer does); and the list saves a view with `V` instead of `S`.

The TUI only uses keys every keyboard has: letters, arrows, `Enter`, `Esc`, `Tab`, `Shift+Tab`, `Backspace`, and `Ctrl`+letter. No function, `PageUp`/`PageDown`, or `Home`/`End` keys are needed.

These work on every screen, the detail view included, when no dialog is open.

| Key | Action |
|---|---|
| `1` `2` `3` `4` `5` `6` | Show Issues, Sprint, Planning, WBS, Calendar, or Settings |
| `Tab` / `Shift+Tab` | Next / previous screen (Issues → Sprint → Planning → WBS → Calendar → Settings → Issues) |
| `L` | Choose a ledger, or the view of every ledger (see [Ledgers](#ledgers)) |
| `A` | Show the issues of every ledger, or return to the current ledger |
| `r` | Reload now |
| `?` | Show the keys of the current screen; `Esc` or `q` closes it |
| `F` | Cycle the key guide through full, one line, and hidden |
| `q` | Quit; on the detail view, go back |

Leaving the detail view with a number or `Tab` does not come back to it. In every dialog, `Esc` cancels.

**Tab row.** The top line always shows the six screens, with the current one in bold and underlined (Issues while the details are open). At its right are the issue count and, in a [ledger](#ledgers), the ledger shown (`All ledgers` in the view of every ledger); a single file shows no name. On a narrow terminal the `Tab switch` hint goes first, then the count, then the program name and some of the room between the tabs; the ledger name stays as long as anything on the right does.

**Footer.** The key guide has three levels, cycled with `F` and saved as `[tui] footer`. The default, `compact`, uses one line for the main keys of the current screen followed by `Tab screen`, `? help`, and `F guide`. It drops trailing screen keys and adds `…` when space is short, keeping at least one, then uses keys without words on narrower terminals. `full` uses the grouped two-line screen guide and separate shared-key line from earlier versions, which adds `F` after `?` when it fits (on a narrow terminal `F` gives way before the words do); on a terminal under 20 lines, its screen keys take one line. `hidden` leaves only the status line, with a dim `? F` reminder at the right. The full `?` help is unchanged at every level.

**Errors.** When a key fails, or the periodic refresh does, the error is shown in the status line and the TUI stays open. The next key clears it.

**Help (`?`).** Shows only the current screen: every full key group, then the movement keys, then the shared keys, including `F toggle guide`.

### Movement

The same keys move on every screen and in every dialog that lists choices.

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j` | One row (on the detail view, one line) |
| `g` / `G` | First / last row (top / end of the details; also in choice dialogs) |
| `Ctrl+d` / `Ctrl+u` | Half a page down / up (half the rows shown) |
| `Enter` | Show the details of the selected issue |
| `Esc` | Go back from the details; on Issues, leave a search, or else clear the filter; on Planning, clear the filter; otherwise nothing |
| `←` `→`, `h` `l` | The arrows always mean the same as `h` / `l`: on Issues and WBS fold / open (or select the parent); on Planning switch tables; on Calendar move one day |

## Issues screen

The list shows the query result as a tree: epics, then their tasks, then subtasks. Issues without an epic are grouped last.

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j`, `g` `G`, `Ctrl+d` `Ctrl+u` | Move the selection (see [Movement](#movement)) |
| `→`, `l` | Open the selected branch |
| `←`, `h` | Fold the selected branch, or select its parent |
| `Space` | Fold or open the selected branch |
| `Enter` | Open a folded branch; on an open branch or a leaf, show the details |
| `Esc` | Leave a search (back to the list before it); without one, clear the filter |
| `z` / `Z` | Fold all / open all |
| `/` | Enter a query or search text |
| `f` | Filter the list |
| `o` | Choose the sort order |
| `v` | Open saved views |
| `V` | Save the current list state as a view (previously `S`) |
| `x` | Show or hide completed issues |
| `b` | Toggle the backlog view |
| `s` | Change the status |
| `d` | Edit start and due dates |
| `n` | Create an issue |
| `m` | Move the issue to a sprint or the backlog |
| `O` | Open the selected issue's notes (see [Obsidian notes](#obsidian-notes)) |

**Search (`/`).** Type a query and press `Enter`. Text that does not parse as a query becomes a case-insensitive summary search (`summary ~ "text"`). If the query cannot run, the list stays as it was and the error is shown. `Esc` returns to the list before the search.

**Completed issues (`x`).** Removes or restores the `statusCategory != Done` clause of the current query.

**Backlog (`b`).** Replaces the query with `project = <project> AND sprint is EMPTY AND statusCategory != Done ORDER BY due ASC, priority DESC, created DESC`, using the project of the selected issue. Pressing `b` again restores the previous query.

**Filter (`f`).** Narrows the list without changing the query. The fields are:

- **Type**: offers only the project's hierarchy-1 types (for example `Epic`, or also `THEME` if you added it). Selecting one keeps the top-level issues of that type and everything under them. Issues under another top-level type, and issues without a top-level ancestor, are excluded.
- **Status**, **Priority** (including "None"), and **Labels**: keep issues with any of the selected values. Priority candidates come from the current projects; the all-ledgers view uses their stable union.
- **Due**: All, Overdue (and not done), Within 7 days, or No due date.
- **Text**: a substring of the key or the summary.

| Key in the filter dialog | Action |
|---|---|
| `Tab`, `→` / `Shift+Tab`, `←` | Next / previous field |
| `↑` `↓`, `k` `j` | Move between choices; past the first or last choice, move to the previous or next field |
| `Space` | Toggle the choice |
| `c` | Clear all fields |
| `Enter` | Apply |
| `Esc` | Cancel |

In the Labels field, typing narrows the candidates; `↓` moves from the typed text to the candidates and `↑` on the first candidate moves back. In the Text field, typed characters, including `c` and space, are added to the text. In both fields `j` and `k` are typed as letters; use `↑` `↓` to move.

Filters are kept separately from the query, so changing the query or toggling the backlog or completed issues does not clear them. When a filter is applied, branches are opened so that the matching issues are visible.

**Sort (`o`).** Choose Due, Start, Priority, Status, Type, Updated, Created, Key, or Summary, or "Reset to default". `↑` `↓` select, `Tab` or `r` reverses the direction, and `Enter` applies; choosing the active field again reverses it. Priority order uses each issue's position in its project's list. Sorting applies separately among siblings at every level of the tree, with due date, priority, and creation time as tie-breakers. "Reset to default" returns to the `ORDER BY` of the query, or to key order when there is none.

**Saved views (`v`, `V`).** `V` prompts for a name and saves the query, filter, sort key and direction, completed toggle, and backlog toggle in the database for the current project. If an active view exists, its name is prefilled; an existing name requires `y` before it is overwritten. `v` lists the project's views with short summaries. Select with `↑` `↓` (`g` / `G` for the first / last) and apply with `Enter`; `r` prompts for a new name, and `d` asks for `y`/`n` confirmation before deletion. `Esc` closes any view dialog.

The header shows `View: <name>` beside the Query/Filter/Sort lines while the recalled or newly saved state is unchanged. It shows `View: <name>*` after changing the query, filter, sort, completed toggle, or backlog toggle. Saved filter values are names. A type renamed through `project type rename` resolves through its alias; a missing type or status is dropped and reported in the status line.

**Status (`s`).** Lists the statuses the workflow allows. `↑` `↓` select and `Enter` applies. When you choose a status of category `done` for an issue that has unfinished descendants, a confirmation dialog shows how many there are and up to three of their keys. Press `y` to move the issue and every unfinished descendant to that status in one transaction, or `n` or `Esc` to change nothing.

**Dates (`d`).** Edit the start and due dates as `YYYY-MM-DD`. `Tab` switches between them, `Backspace` deletes a character, an empty field clears the date, and `Enter` saves. An invalid date, or a start date after the due date, is rejected.

**Create (`n`).** The dialog has Summary, Type, Priority, Parent, Start, and Due fields. `Tab` moves between them. Type is a choice in the project's configured order; `←` / `→` cycle it and `Space` chooses the next value. The default is the type named `TASK` (case-insensitive), otherwise the first hierarchy-0 type, otherwise the first configured type. Priority uses the same keys and offers None followed by the project's configured priorities.

If the selected issue is a valid parent for the default type—one hierarchy level above it in the same project—its key is prefilled. The type is never changed to `SUBTASK` merely because a task is selected. In the Parent field, typing searches all unarchived, unfinished valid parents in the project, even when the Issues list is filtered. Matches in the key come before matches in the summary, newest keys first. Up to eight candidates are shown; `↑` / `↓` move the highlight and `Enter` picks the highlighted key without creating the issue. An empty parent is allowed where the hierarchy permits it, and a complete key can still be typed by hand. Changing Type reloads the candidates.

`Enter` from any other field (or from Parent when there is no highlighted candidate) validates the form before writing: summary, configured type and priority, parent existence/project/hierarchy, date syntax and order, and the selected type's required fields. Problems are shown inside the dialog, all entered values remain, and focus moves to the first field with a problem. A valid form opens a confirmation view with the ledger/project and every value, including the parent summary. `y` or `Enter` writes exactly once; `n` or `Esc` returns to the form. `Esc` from the form cancels. A write rejected after confirmation also returns to the form with its message and the entered values intact.

**Sprint (`m`).** Available for hierarchy-0 issues. Choose an active or future sprint of the project, or "Move to backlog" when the issue is already in a sprint. Epics cannot be put into sprints; for a subtask, move its parent.

## Detail view

`Enter` on the Issues, Sprint, Planning, WBS, or Calendar screen opens the details of an issue: fields, links, the Markdown description, comments, and history.

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j` | Scroll one line |
| `g` / `G` | Scroll to the top / end |
| `Ctrl+d` / `Ctrl+u` | Scroll half a page down / up |
| `←`, `h`, `Esc`, `q` | Return to the screen the view was opened from |
| `1`–`6`, `Tab`, `Shift+Tab` | Go to another screen |
| `e` | Edit the description in the editor |
| `c` | Write a comment in the editor |
| `p` | Open the properties window |
| `s` | Change the status (with the same completion confirmation as on the Issues screen) |
| `d` | Edit start and due dates |
| `m` | Move the issue to a sprint or the backlog |
| `O` | Open the issue's notes (previously `o`; `o` now does nothing here) |
| `r` | Reload |
| `?` | Key help |

**Editor (`e`, `c`).** The TUI leaves the alternate screen, runs the editor on a temporary Markdown file, and restores the screen afterwards. Unchanged content, or an empty comment, is not written. How the editor command is chosen is described in [Configuration](configuration.md#editor).

**Properties (`p`).** A window with six fields:

| Field | How it is edited |
|---|---|
| Summary | Text; must not be empty |
| Type | Choice among the project's types; only a type at the same hierarchy level is accepted |
| Priority | Choice among the issue project's configured priorities, or None |
| Points | A number of zero or more; empty clears it |
| Labels | Space-separated labels |
| Parent | Picker of candidate parents (not available for epics) |

`↑` `↓` (or `k` `j`) select a field and `Enter` opens its editor. In a text field, type and press `Enter` to save; in a choice, use `↑` `↓` and `Enter`. The parent picker filters the candidates by key or summary as you type, `Tab` switches between unfinished candidates only and candidates including completed ones, `Enter` saves, and `Esc` returns to the field list. "No parent" is offered where the hierarchy allows it. `Esc` on the field list closes the window. Each save is a separate write with optimistic locking; if the issue was changed elsewhere, the window closes and the issue is reloaded.

Priority names are displayed as configured in the issue list, details, WBS, sprint, planning, calendar, and properties window. Columns use Unicode display width and truncate long names when the terminal is narrow.

## Sprint screen

The Sprint screen shows one sprint of the project of the selected issue: its name, period, goal, remaining days, a burndown chart, and its hierarchy-0 issues. `[` and `]` step through the active and future sprints. Closed sprints are reached through `/`.

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j`, `g` `G`, `Ctrl+d` `Ctrl+u` | Move the selection in the issue table |
| `[` / `]` | Previous / next active or future sprint |
| `/` | Search all sprints of the project, including closed ones |
| `Enter` | Show the selected issue's details |
| `s` | Change the selected issue's status |
| `m` | Move the selected issue to the backlog or to an active or future sprint |
| `x` | Show or hide completed issues of this sprint |
| `o` | Cycle the sort: key, summary, due date, status |
| `N` | Create a sprint |
| `E` | Edit the sprint |
| `S` | Start the sprint |
| `C` | Complete the sprint |
| `D` | Delete the sprint |
| `O` | Open the selected issue's notes |
| `3`, `P` | Plan the sprint on the Planning screen |

Issues in a pinned status always come first.

- **Search (`/`).** Type part of a name or a date, select with `↑` `↓`, and press `Enter` to show that sprint. A sprint opened this way is marked "Viewed from search".
- **Create (`N`).** Fields: Name, Start, End, and Goal; `Tab` moves between them. They are prefilled with `Sprint-<ISO week of today>`, today, and six days after today (a seven-day sprint). `Enter` creates a future sprint and shows it.
- **Edit (`E`).** The same fields for the shown sprint. Only future and active sprints can be edited. If a value is rejected, the dialog stays open and shows the error.
- **Start (`S`).** Makes the shown future sprint active. A project can have only one active sprint.
- **Complete (`C`).** Choose where the unfinished issues go:
  - a new sprint, created in the same transaction: named `Sprint-<ISO week of its start>`, starting the day after the completed sprint ends (today if it has no end) and lasting seven days;
  - the backlog;
  - any other future sprint of the project.

  Finished issues stay recorded in the closed sprint.
- **Delete (`D`).** Asks for confirmation and shows how many issues will return to the backlog; `y` deletes, `n` or `Esc` cancels. Only future and active sprints can be deleted.

## WBS screen

The WBS screen shows issues as a numbered work breakdown (1, 1.1, 1.1.1) next to a Gantt chart.

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j`, `g` `G`, `Ctrl+d` `Ctrl+u` | Move the selection |
| `Space` | Fold or open the selected branch |
| `→`, `l` | Open the selected branch |
| `←`, `h` | Fold the selected branch, or select its parent |
| `z` / `Z` | Fold all / open all |
| `[` / `]` | Move the calendar window seven days back / forward (previously `←` / `→`) |
| `+` / `-` | Zoom in / out through 14, 30, 60, 90, 180 (initial), and 365 days, centered on today |
| `a` | Show the full dated range with seven days of margin |
| `t` | Center on today |
| `v` | Switch the source between the issue query and the sprint selected on the Sprint screen |
| `x` | With the sprint source, show or hide completed issues |
| `s` | Change the selected issue's status |
| `d` | Edit the selected issue's dates |
| `Enter` | Show the selected issue's details |

With the issue-query source, the WBS uses the query of the Issues screen without its filter and sort settings. With the sprint source, it shows the issues of the selected sprint and aligns the calendar window with the sprint's dates.

## Calendar screen

The Calendar screen is read-only. By default it shows every unfinished issue in the displayed ledger, across all projects. An issue is omitted only when both its start and due dates are missing; the heading reports the omitted count as `N undated issues`. When one date is missing, the issue occupies the other date only. If the start is after the due date, it occupies the due date only.

The default month view starts weeks on Monday and includes the complete Monday-to-Sunday weeks that contain the month. A Monday-to-Sunday heading appears above the grid. Each week has a date row followed by as many issue lanes as the remaining terminal height permits. A band covers the days from start through due; `‹` and `›` show continuation from or into another week. Before assigning the first free lane, bands are ordered deterministically by full duration (shortest first), due date, start date, and natural key order (project name and numeric issue number). A hidden band adds to the `+N` count on every date it overlaps. Today is emphasized, the selected date is reversed, days outside the month are dimmed, overdue unfinished bands are red, completed bands are dimmed, and other band colors follow status categories used on the Issues screen.

Press `m` for the week view. It keeps the selected date and shows its Monday-to-Sunday week, with one issue per row in the same deterministic order. In the view of every ledger, the ledger name precedes the project and numeric issue number in the natural-key tie-breaker. The selected row stays visible when the list scrolls.

| Key | Month view | Week view |
|---|---|---|
| `←` / `→`, `h` / `l` | Previous / next day; crossing a month changes the displayed month | Previous / next day; crossing a week changes the displayed week |
| `↑` / `↓`, `k` / `j` | Previous / next week | Previous / next issue row |
| `g` / `G` | First / last day of the month | First / last issue row |
| `Ctrl+u` / `Ctrl+d` | Move by half a page of weeks | Move by half a page of issue rows |
| `[` / `]` | Previous / next month | Previous / next week |
| `t` | Return to today | Return to today |
| `m` | Switch to week view | Switch to month view |
| `v` | Choose a saved view | Choose a saved view |
| `Esc` | Remove the selected view | Remove the selected view |
| `Enter` | Open the only issue on the selected date, or choose one when several overlap | Open the selected row's issue |

Saved views are listed from every project in the ledger. With several projects, choices are labeled `PROJECT: name`. Applying one uses the same query construction as the Issues screen, including its completed, backlog, filter, and sort settings. `Esc` restores the default unfinished-all-projects view. The heading shows the month or week range, `Month` or `Week`, the view name (or `All incomplete`), and the undated count.

Calendar also works in the view of every ledger. Keys are displayed as `ledger:KEY`; saved views are unavailable there and the status line reports the same unavailable message as other unsupported operations.

## Settings screen

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j`, `g` `G` | Select a setting |
| `Enter`, `e` | Change the selected setting |

The key-guide setting chooses Full, 1 line, or Hidden and saves `[tui] footer` immediately. The editor command is stored as `[tui] editor`: type it and press `Enter`. A program that is neither an existing path nor on `PATH` is refused; an empty value removes the setting, so that `VISUAL`, `EDITOR`, or `vi` is used. See [Configuration](configuration.md#tui).

## PNG export

Charts can also be written without opening the TUI:

```sh
rs-tickets render wbs --out wbs.png --jql 'project = DEMO' --all --width 1200
rs-tickets render burndown 1 --out burndown.png --width 960
```

`render wbs` also accepts a paired `--from YYYY-MM-DD --to YYYY-MM-DD`. The renderer reads `[render] font` from the configuration next to the database, or uses the first usable platform candidate when it is unset. An unusable configured path, or the absence of every default candidate, is an error. Output is written to a temporary file in the same directory and renamed into place. See also [`render`](cli.md#render) and [Configuration](configuration.md#render).

```toml
[render]
font = "/path/to/font.ttc"
```

## Ledgers

When [ledgers](sync.md) are registered, the TUI opens the ledger chosen as for any other command and can switch between them. With a single file, `L` and `A` only report that there are no ledgers.

**Switching (`L`).** A list of the registered ledgers, the default marked `(default)` and the shown one `*`, followed by "All ledgers". `↑` `↓` select and `Enter` opens. The ledger opens with its own `[tui] default_jql` or default query, and the filters, sort, and view of the previous ledger are reset.

**Every ledger (`A`).** The Issues screen lists the unfinished issues of every ledger as a tree, and Calendar shows them as bands, with keys such as `work:TASK-12`. In this view:

- `x` shows or hides completed issues, and `Z` opens every branch.
- `Enter`, `s`, `d`, `m`, and `O` act on the selected issue in its own ledger, so changes are written there.
- Query, filter, sort, saved views, backlog, creating issues, and `u` are not available; the status line says so. Press `A` again to leave the view.
- Moving to the Sprint, Planning, WBS, or Settings screen leaves the view, since those screens show one ledger. Calendar remains available.

**Sync.** Writes from the TUI are committed and start a background sync, as on the command line, and creating an issue or sprint fetches first. The TUI also starts a background sync of the ledgers it shows when it opens and then every `[sync] tui_fetch_minutes` (5 minutes by default; `0` turns the periodic sync off). When a sync imports something, the revision check below reloads the screen. See [Synchronization](sync.md#synchronization).

**Tab row and status line.** In a ledger, the right end of the tab row names the ledger shown (`All ledgers` in the view of every ledger). The right end of the status line shows the ledger's name (or "all ledgers"), the number of commits not yet pushed (`unpushed N`) when the ledger has a remote, and `sync failing` while the last sync failed. It is refreshed every 30 seconds.

## Marks and refresh

`!` marks an overdue issue, `*` an issue due today, and `▶` beside a status a pinned status. These marks remain meaningful without color. Branch rows use `▶` and `▼`; leaf rows use `·`.

Every two seconds, the TUI checks only the monotonic event/operation revision in the database (of every ledger shown, in the view of every ledger). It reloads after that revision changes, for example after a CLI command in another terminal, and keeps the selected issue and the open branches. `r` reloads immediately.

All writes use the same operations as the CLI, record the actor `tui`, and pass the displayed issue version. If the issue changed elsewhere in the meantime, the TUI reports it and reloads the issue instead of writing. A successful write also writes the configured snapshot; a snapshot failure appears as a warning and does not roll back the change. In a ledger, a write is then committed and a background sync is started.

## Sprint planning

Open Planning with `3` (previously `5`), or press `P` on the Sprint screen. Tab order is Issues → Sprint → Planning → WBS → Calendar → Settings. The left table contains incomplete, unarchived level-zero Backlog issues which are not in an active or future sprint. The right table contains every issue in the selected active or future sprint, including dimmed completed issues.

Use `[`/`]` to select a sprint, `h`/`l` or the arrow keys to change tables, `j`/`k`, `g`/`G`, and `Ctrl+d`/`Ctrl+u` to move, and Space to mark multiple rows. `>` moves marked Backlog issues into the sprint and `<` returns marked incomplete sprint issues to the Backlog. Each batch is one operation. `p` edits points, `o` cycles Backlog ordering, `/` filters by key or summary (`Esc` clears the filter), `N` creates a sprint, and Enter opens details. The summary shows planned and completed points, the average velocity of the latest three closed sprints, load, and unestimated count. Up to six closed-sprint velocity rows are shown when space permits.

## Obsidian notes

The detail screen shows linked notes when present. Press `O` there, or on Issues, Sprint, or Planning, to open the notes of the issue (on the detail view this was `o` in earlier versions). A chooser is shown when several notes are available; use `j`/`k` (`g`/`G` for the first or last), a number, and Enter, or Esc to cancel. When `vault_path` is configured, the TUI builds the reverse-lookup index in the background at startup. Description links remain available while it is building, and the detail screen updates when it finishes. Refresh with `r` to rebuild the index in the background.
