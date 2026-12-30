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

The TUI only uses keys every keyboard has: letters, arrows, `Enter`, `Esc`, `Tab`, `Shift+Tab`, `Backspace`, and `Ctrl`+letter. No function, `PageUp`/`PageDown`, or `Home`/`End` keys are needed.

These work on every screen, the detail view included, when no dialog is open.

| Key | Action |
|---|---|
| `1` `2` `3` `4` `5` `6` | Show Issues, Sprint, Planning, WBS, Calendar, or Settings |
| `Tab` / `Shift+Tab` | Next / previous screen (Issues → Sprint → Planning → WBS → Calendar → Settings → Issues) |
| `r` | Reload now |
| `?` | Show the keys of the current screen; `Esc` or `q` closes it |
| `:` | Open the command line |
| `q` | Quit; on the detail view, go back |

Leaving the detail view with a number or `Tab` does not come back to it. In every dialog, `Esc` cancels.

**Tab row.** The top line always shows the six screens, with the current one in bold and underlined (Issues while the details are open). At its right are the issue count and, in a [ledger](#ledgers), the ledger shown (`All ledgers` in the view of every ledger); a single file shows no name. On a narrow terminal the `Tab switch` hint goes first, then the count, then the program name and some of the room between the tabs; the ledger name stays as long as anything on the right does.

**Footer.** The key guide contains keys only. The default, `compact`, uses one line for the main keys of the current screen and the shared keys. `full` shows one left-aligned row per group and a final row for shared keys. If a row runs out of width, an ellipsis marks the omitted key pairs. Below 20 terminal rows, the screen-specific keys share one row. `hidden` leaves only the status line, with a dim `? :` reminder. Change the level with `:set footer` or on the Settings screen; it is saved as `[tui] footer`. Commands are listed only in help. Movement and status entries show the keys resolved from `[tui] layout` and `[tui.keys]`, not fixed QWERTY letters.

**Errors.** When a key fails, or the periodic refresh does, the error is shown in the status line and the TUI stays open. The next key clears it.

**Help.** `?` opens Keys and `:help` opens Commands. Switch pages with `Tab` / `Shift+Tab`, `←` / `→`, or your configured left and right keys. Commands are grouped by purpose and limited to the current screen. When the text overflows, scroll one row with `↑` / `↓` or your configured up and down keys, half a page with `Ctrl+d` / `Ctrl+u`, and to the top or bottom with `g` / `G`. The bottom line shows your scroll position. `:help <command>` opens help for one command. Close help with `Esc` or `q`.

### Movement

The tables in this guide show the QWERTY defaults. `[tui] layout = "dvorak"` changes up / down / left / right from `k` / `j` / `h` / `l` to `t` / `h` / `d` / `n`; `[tui.keys]` can override any one of them. Arrow keys always work. See [Keyboard layouts](#keyboard-layouts) for what changes, and [Configuration](configuration.md#tui) for the settings.

Resolved movement keys are used on every screen and in every dialog that uses that direction. If a configured movement letter collides with another action in that context, movement takes priority; a letter for a direction that the context does not use keeps its existing action. While a text field is active—search, the command line, creation fields, parent filtering, and similar inputs—letters are inserted and are not interpreted as movement.

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j` | One row (on the detail view, one line) |
| `g` / `G` | First / last row (top / end of the details; also in choice dialogs) |
| `Ctrl+d` / `Ctrl+u` | Half a page down / up (half the rows shown) |
| `Enter` | Show the details of the selected issue |
| `Esc` | Go back from the details; on Issues, leave a search, or else clear the filter; on Planning, cancel filter entry or clear the confirmed filter; otherwise nothing |
| `←` `→`, `h` `l` | The arrows always mean the same as `h` / `l`: on Issues and WBS fold / open (or select the parent); on Planning switch tables; on Calendar move one day |

### Keyboard layouts

Choose the preset with `rs-tickets config set tui.layout dvorak` (or `qwerty`), or write `layout` under `[tui]` in `config.toml`; reopen the TUI to apply it. The Dvorak preset puts movement on the keys where QWERTY has `h` `j` `k` `l`.

| Action | `qwerty` (default) | `dvorak` | Override |
|---|---|---|---|
| Up | `k` | `t` | `[tui.keys] up` |
| Down | `j` | `h` | `[tui.keys] down` |
| Left (fold, previous table, previous day, back from details) | `h` | `d` | `[tui.keys] left` |
| Right (open, next table, next day) | `l` | `n` | `[tui.keys] right` |
| Open the status chooser | `s` | `s` | `[tui.keys] transition` |

With `dvorak`, these letters change meaning:

| Where | Key | With `dvorak` |
|---|---|---|
| Issues, Detail, Planning, WBS, Calendar | `h` | Moves down. Fold, back, and the previous table or day are on `d` (Detail also returns with `Esc` or `q`) |
| WBS, Calendar | `t` | Moves up. Use `T` to go to today; `T` works with every layout |
| Saved views dialog | `d` | Still deletes the view: the dialog only moves up and down |
| Confirmation dialogs | `n` | Still answers no: the dialogs do not move left or right |

Arrow keys, `g` / `G`, and `Ctrl+d` / `Ctrl+u` are the same with every layout. The footer and help always show the keys in effect.

### Status shortcut

The transition key (`s` by default, configurable as `[tui.keys] transition`) opens the same status chooser as `:transition` on Issues, Detail, Sprint, Planning, WBS, and Calendar. It targets the selected issue; on Detail it targets the issue being displayed. With no issue selected, it reports the same unavailable message as `:transition`. In the every-ledger view it operates on the selected issue in that issue's ledger, just like the command.

## Command mode

Press `:` to open the command line at the bottom. `Enter` executes, `Esc` cancels, and `Backspace` closes it when the line is empty. `↑` and `↓` walk command history for this TUI session. `Tab` completes command names, aliases, statuses, issue types, priorities, ledger names, sprint numbers, and issue keys. Candidates are shown above the line and narrow as you type. Quote values containing spaces, for example `:transition "In Progress"`.

Without an argument, a command opens the existing dialog. With an argument, it applies immediately. An issue command targets the selected row; on Planning, marked rows take precedence and the command applies to all of them. Results, invalid commands with a nearby suggestion, and commands unavailable on the current screen appear in the status line.

### Issue

| Command | Alias | Action |
|---|---|---|
| `:create [type] [summary]` | `:new` | Open issue creation, optionally prefilling type and summary |
| `:duplicate [summary]` | `:dup` | Open issue duplication, optionally prefilling a replacement summary |
| `:edit` / `:comment` | — | Edit the description or add a comment |
| `:open` | — | Open a linked note |
| `:goto <issue-key>` | `:g` | Open an issue's details |

### Fields

| Command | Alias | Action |
|---|---|---|
| `:transition <status>` | `:st` | Change status |
| `:priority <name\|none>` | `:pri` | Change or clear priority |
| `:due <date\|none>` / `:start <date\|none>` / `:dates` | — | Change or open date fields |
| `:prop` / `:points <number\|none>` | — | Open properties or change planning points |
| `:points suggest [all]` | — | Review point suggestions for the selection or the current project |

### Sprint

| Command | Alias | Action |
|---|---|---|
| `:sprint add [number]` / `:sprint move` / `:backlog` | — | Move issues between a sprint and the backlog |
| `:sprint new` / `:sprint edit` / `:sprint start` / `:sprint complete` / `:sprint delete` | — | Operate on the selected sprint or group |
| `:sprint link` / `:sprint unlink` | — | Add another ledger to a sprint group or dissolve the group |

### View

| Command | Alias | Action |
|---|---|---|
| `:filter` / `:sort` / `:view [name]` / `:view save [name]` | — | Change or save display conditions |

### Ledger

| Command | Alias | Action |
|---|---|---|
| `:store <name>` / `:store all` | — | Switch ledger or toggle the every-ledger view |
| `:inbox` | — | Import the inbox of every ledger shown and sync in the background |

### General

| Command | Alias | Action |
|---|---|---|
| `:set <item> <value>` / `:set footer` | — | Change a Settings item or open the footer settings |
| `:reload` | — | Reload data |
| `:help [command]` | `:h` | Open help |
| `:q` | `:quit` | Quit |

### Review point suggestions

In Issues, Detail, Sprint, Planning, and WBS, run `:points suggest` for the selected issue. In Planning, marks take precedence over the selection. Run `:points suggest all` for unfinished, unarchived issues without points at hierarchy 0 or below in the current project. In the all-ledger view, `:points suggest` prepares a separate review for each ledger with selected or marked issues. Run the command again to open the next review. Each ledger's `points.suggest.external` setting controls whether its issues can be sent to an external estimator. `:points suggest all` uses the focused ledger.

A ledger with `points.suggest.external = false` uses child totals and rules. Remaining issues appear as undecided, and the external command stays off.

Estimation runs in the background and the status line shows its progress. If an input field or another window is open when the result arrives, close it and run `:points suggest` again to review the result. A result belongs to the ledger where it started. Switch back to that ledger to open it if you switched away.

The review window marks only proposals for issues without an existing Point. Move with the configured movement keys or `↑` and `↓`. Press `Space` to toggle a mark, `a` to mark or clear all proposals, and `e` to edit a value or add one to an undecided row. Enter saves the edit and marks the row. Esc cancels the edit. In the list, Enter writes the marked rows and Esc closes the review. Use `Ctrl+u` and `Ctrl+d` to scroll if the selected title and reason exceed the available height. The status line reports writes and skips, including skips for issues changed since estimation. See [estimator configuration](configuration.md#point-suggestions) for what is sent to the external command.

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
| `x` | Show or hide completed issues |
| `b` | Toggle the backlog view |
| `O` | Open the selected issue's notes (see [Obsidian notes](#obsidian-notes)) |
| `s` (configurable) | Open the status chooser for the selected issue |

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

In the Labels field, typing narrows the candidates; `↓` moves from the typed text to the candidates and `↑` on the first candidate moves back. In the Text field, typed characters, including `c` and space, are added to the text. In both fields the configured movement letters are typed as letters; use `↑` `↓` to move.

Filters are kept separately from the query, so changing the query or toggling the backlog or completed issues does not clear them. When a filter is applied, branches are opened so that the matching issues are visible.

**Sort (`o`).** Choose Due, Start, Priority, Status, Type, Updated, Created, Key, or Summary, or "Reset to default". `↑` `↓` select, `Tab` or `r` reverses the direction, and `Enter` applies; choosing the active field again reverses it. Priority order uses each issue's position in its project's list. Sorting applies separately among siblings at every level of the tree, with due date, priority, and creation time as tie-breakers. "Reset to default" returns to the `ORDER BY` of the query, or to key order when there is none.

**Saved views (`v`, `:view`, `:view save`).** `:view save` prompts for a name and saves the query, filter, sort key and direction, completed toggle, and backlog toggle in the database for the current project. Supplying a name saves immediately. If an active view exists, its name is prefilled; an existing name requires `y` before it is overwritten. `v` or `:view` lists the project's views with short summaries; `:view <name>` applies one immediately. Select with `↑` `↓` (`g` / `G` for the first / last) and apply with `Enter`; `r` prompts for a new name, and `d` asks for `y`/`n` confirmation before deletion. `Esc` closes any view dialog.

The header shows `View: <name>` beside the Query/Filter/Sort lines while the recalled or newly saved state is unchanged. It shows `View: <name>*` after changing the query, filter, sort, completed toggle, or backlog toggle. Saved filter values are names. A type renamed through `project type rename` resolves through its alias; a missing type or status is dropped and reported in the status line.

**Status (`s`, `:transition`).** The configurable transition key, or the command without an argument, lists the statuses the workflow allows. `↑` `↓` select and `Enter` applies. When you choose a status of category `done` for an issue that has unfinished descendants, a confirmation dialog shows how many there are and up to three of their keys. Press `y` to move the issue and every unfinished descendant to that status in one transaction, or `n` or `Esc` to change nothing. With [`transition.set_start_date`](configuration.md#transition) on, moving to an in-progress status also sets the start date; issues whose due date has passed are named in the status line instead.

**Dates (`:dates`, `:due`, `:start`).** The dialog edits the start and due dates as `YYYY-MM-DD`. `Tab` switches between them, `Backspace` deletes a character, an empty field clears the date, and `Enter` saves. An invalid date, or a start date after the due date, is rejected. `:due` and `:start` with a date, or `none`, apply directly.

**Create (`:create`).** The dialog has Summary, Type, Priority, Parent, Start, Due, Points, and Description fields. Optional type and summary arguments prefill those fields. `Tab` and `Shift+Tab` move forward and backward. Type is a choice in the project's configured order; `←` / `→` cycle it and `Space` chooses the next value. The default is the type named `TASK` (case-insensitive), otherwise the first hierarchy-0 type, otherwise the first configured type. Priority uses the same keys and offers None followed by the project's configured priorities.

Start and Due begin with the destination ledger's effective create defaults: local today and seven days after Start unless changed. When the default Start is `none`, Due counts from today. The dialog reads today when it opens, so a TUI left running across midnight uses the new date. Each date or template resolves independently from this ledger, the shared configuration, and the built-in default. The first character typed into an untouched default date replaces the whole value; `Backspace` removes one character and starts normal editing. While Due is untouched, each valid edit to Start recalculates it from Start. Editing Due once stops that tracking. The Description row shows a line-count summary rather than the body; `e` or `Space` opens the external editor. It begins with the selected type's configured template. Changing Type replaces an unedited template, but preserves an edited body. Editor failure leaves the dialog and every value open. `:help create` shows these rules inside the TUI. The TUI uses these date and description defaults in its creation dialog.

An empty Points field shows a dim preview such as “8 by rule” when a [ledger-local rule](configuration.md#points) applies. A rule value satisfies a required Points field. An entered value takes precedence. Automatic updates to parent points appear in the status line, with a count when several parents were updated.

If the selected issue is a valid parent for the default type—one hierarchy level above it in the same project—its key is prefilled. The type is never changed to `SUBTASK` merely because a task is selected. In the Parent field, typing searches all unarchived, unfinished valid parents in the project, even when the Issues list is filtered. Matches in the key come before matches in the summary, newest keys first. Up to eight candidates are shown; `↑` / `↓` move the highlight and `Enter` picks the highlighted key without creating the issue. An empty parent is allowed where the hierarchy permits it, and a complete key can still be typed by hand. Changing Type reloads the candidates.

`Enter` from any field (or from Parent when there is no highlighted candidate) validates the form before writing: summary, configured type and priority, parent existence/project/hierarchy, date syntax and order, and the selected type's required fields. A required description is missing only when its body is blank or whitespace. Problems are shown inside the dialog, all entered values remain, and focus moves to the first field with a problem. A valid form opens a confirmation view with the ledger/project and every value, including the parent summary and description summary. `y` or `Enter` writes exactly once; `n` or `Esc` returns to the form. `Esc` from the form cancels. A write rejected after confirmation also returns to the form with its message and the entered values intact.

**Duplicate (`:duplicate [summary]` or `:dup`).** In Issues, Detail, Sprint, Planning, or WBS, open the creation dialog for the selected or displayed issue. In Planning, clear extra marks if more than one issue is marked. The dialog shows the source key and prefills type, summary, priority, parent, points, and description. An optional summary replaces the original. Changing the type preserves the description. Start and Due use the destination ledger's create defaults. The confirmation also shows the copied labels. A point rule can fill the field when the source issue was unestimated. Confirm to create the issue in the source ledger and project, including in the all-ledger view. TUI duplication does not add a clones link.

**Sprint (`:sprint add`, `:sprint move`).** Available for hierarchy-0 issues. Choose an active or future sprint of the project, or "Move to backlog" when the issue is already in a sprint. A number supplied to `:sprint add` applies immediately. Epics cannot be put into sprints; for a subtask, move its parent.

## Detail view

`Enter` on an issue row in Issues, Sprint, Planning, WBS, or Calendar opens its details: fields, links, the Markdown description, comments, and history.

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j` | Scroll one line |
| `g` / `G` | Scroll to the top / end |
| `Ctrl+d` / `Ctrl+u` | Scroll half a page down / up |
| `←`, `h`, `Esc`, `q` | Return to the screen the view was opened from |
| `1`–`6`, `Tab`, `Shift+Tab` | Go to another screen |
| `O` | Open the issue's notes (previously `o`; `o` now does nothing here) |
| `s` (configurable) | Open the status chooser for the displayed issue |
| `r` | Reload |
| `?` | Key help |

**Editor (`:edit`, `:comment`).** The TUI leaves the alternate screen, runs the editor on a temporary Markdown file, and restores the screen afterwards. Unchanged content, or an empty comment, is not written. How the editor command is chosen is described in [Configuration](configuration.md#editor).

**Properties (`:prop`).** A window with six fields:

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
| `x` | Show or hide completed issues of this sprint |
| `o` | Cycle the sort: key, summary, due date, status |
| `O` | Open the selected issue's notes |
| `s` (configurable) | Open the status chooser for the selected issue |
| `3` | Plan the sprint on the Planning screen |

Issues in a pinned status always come first.

- **Search (`/`).** Type part of a name or a date, select with `↑` `↓`, and press `Enter` to show that sprint. A sprint opened this way is marked "Viewed from search".
- **Create (`:sprint new`).** Fields: Name, Start, End, and Goal; `Tab` / `Shift+Tab` move forward / backward. Start defaults to today or the day after the latest end date among the project’s active and future sprints, whichever is later. End is six days after Start, and Name is `Sprint-<ISO week of the start>`. `Enter` creates a future sprint and shows it.
- **Edit (`:sprint edit`).** The same fields for the shown sprint. Only future and active sprints can be edited. If a value is rejected, the dialog stays open and shows the error.
- **Start (`:sprint start`).** Makes the shown future sprint active. A project can have only one active sprint.
- **Complete (`:sprint complete`).** Choose where the unfinished issues go:
  - a new sprint, created in the same transaction: named `Sprint-<ISO week of its start>`, lasting seven days from the day after the completed sprint ends. It starts today if the completed sprint has no end date or the next seven-day period would already have ended;
  - the backlog;
  - any other future sprint of the project.

  Finished issues stay recorded in the closed sprint.
- **Delete (`:sprint delete`).** Asks for confirmation and shows how many issues will return to the backlog; `y` deletes, `n` or `Esc` cancels. Only future and active sprints can be deleted.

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
| `T` (also `t` when it is not assigned to another configured action) | Center on today |
| `v` | Switch the source between the issue query and the sprint selected on the Sprint screen |
| `x` | With the sprint source, show or hide completed issues |
| `s` (configurable) | Open the status chooser for the selected issue |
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
| `T` (also `t` when it is not assigned to another configured action) | Return to today | Return to today |
| `m` | Switch to week view | Switch to month view |
| `v` | Choose a saved view | Choose a saved view |
| `s` (configurable) | Open the status chooser for the selected issue | Open the status chooser for the selected issue |
| `Esc` | Remove the selected view | Remove the selected view |
| `Enter` | Open the only issue on the selected date, or choose one when several overlap | Open the selected row's issue |

Saved views are listed from every project in the ledger. With several projects, choices are labeled `PROJECT: name`. Applying one uses the same query construction as the Issues screen, including its completed, backlog, filter, and sort settings. `Esc` restores the default unfinished-all-projects view. The heading shows the month or week range, `Month` or `Week`, the view name (or `All incomplete`), and the undated count.

Calendar also works in the view of every ledger. Keys are displayed as `ledger:KEY`; saved views are unavailable there and the status line reports the same unavailable message as other unsupported operations.

## Settings screen

| Key | Action |
|---|---|
| `↑` `↓`, `k` `j`, `g` `G` | Select a setting |
| `Enter`, `e` | Change the selected setting |

The key-guide setting chooses Full, 1 line, or Hidden and saves `[tui] footer` immediately. The editor command is stored as `[tui] editor`: type it and press `Enter`. A program that is neither an existing path nor on `PATH` is refused; an empty value removes the setting, so that `VISUAL`, `EDITOR`, or `vi` is used.

For a ledger, a Save create settings to row appears before the create settings. `Enter` switches between Shared and This ledger; it initially chooses This ledger when that ledger has any local `[create]` value. Every create row shows its effective value and source. Editing writes only the selected destination, and an empty save removes that key so the lower layer is visible again. If a shared edit is still hidden by a ledger value, the status line says so. A single-file database has no destination row.

Default start and Default due are one-line inputs whose hints show the accepted forms. Invalid text stays open and is not saved. One Description template row appears for every issue type in the current project. `Enter` or `e` opens the external editor, and a whitespace-only body removes the selected layer's template. To mask a shared template only in one ledger, use `config set --ledger create.templates.<TYPE> ""`. A short explanation for the selected row appears above the configuration-file path; `?` summarizes precedence, empty values, `none`, and template masking. On a low terminal, the selected row takes priority over the explanation. The list scrolls to keep that row visible. See [Configuration](configuration.md#create).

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

When [ledgers](sync.md) are registered, the TUI opens the ledger chosen as for any other command and can switch between them. With a single file, `:store` and `:store all` report that there are no ledgers.

**Switching (`:store`).** Without an argument, shows the registered ledgers, the default marked `(default)` and the shown one `*`, followed by "All ledgers". `↑` `↓` select and `Enter` opens. `:store <name>` switches immediately. The ledger opens with its own `[tui] default_jql` or default query, and the filters, sort, and view of the previous ledger are reset.

**Every ledger (`A` or `:store all`).** The Issues screen lists the unfinished issues of every ledger as a tree, and Calendar shows them as bands, with keys such as `work:TASK-12`. In this view:

- `x` shows or hides completed issues, and `Z` opens every branch.
- `Enter`, issue commands, `O`, and the transition shortcut act on the selected issue in its own ledger, so changes are written there.
- On the Issues screen, the query, list filter, sort and saved views require a single ledger. Press `A` or run `:store all` again to return to the current ledger.
- Sprint, Planning, and Calendar keep the all-ledger view. WBS and Settings return to the current ledger. `:create` in the all-ledger Issues view targets the ledger of the selected row and uses that ledger's create settings.
- An unavailable ledger is omitted. The status line names the ledger and reports the reason.

### Weekly planning across ledgers

1. Open Planning with `3`, then press `A`. Use `:sprint new` to enter shared dates and a name, and enter a separate goal for each ledger. `Tab` and `Shift+Tab` move between fields. All registered ledgers are selected initially. Use `Space` on a ledger field to change the selection. Selecting one ledger creates an individual sprint.
2. Mark Backlog issues with `Space` and move them with `m`. Each issue goes to the selected group's side in its own ledger. Use `:sprint link` to add a missing side. When there is an unlinked, unfinished sprint with the same dates, choose it. Otherwise choose to create a sprint with the same name and dates. Confirm the link. If the source is active, a second confirmation offers to start the added side. Linking also works from a single ledger.
3. Use `:sprint start` to start the group. Switch to Sprint with `2` to see total and per-ledger progress or to change issue status. `[` and `]` step through groups and individual sprints. Individual sprint names have a ledger prefix. Sprint search (`/`) also finds closed groups and sprints.
4. Use `:sprint complete` to carry open work to the next group, to Backlog, or to an existing unfinished group with the necessary sides. The choices show the name and dates of the next group and any existing groups. The next group's dates are shared across ledgers. If the source group or the proposed dates change before you confirm the next group, choose again. A retry shows the dates recorded for the next group. From a single-ledger view, starting, editing, completing, or deleting a linked sprint asks whether to act on the entire group or only the current ledger.

Successful sprint operations report results by ledger in the status line. If any ledger fails, the result dialog shows each ledger's result and wraps the full reasons. Use the arrow keys to scroll when needed. Press `Enter` to retry, or reopen the same command to resume a partial operation. If sprint creation stops before writing, press `Esc` to return to the form with your entries and goals intact. When moving issues, the result dialog opens if a failure reason would be cut off in the status line. Only marks for ledgers that could not move are kept. Correct the reported problem or add a missing side and press `m` again.

To delete, select the ledgers with `Space` before confirming. The dialog starts with no ledgers selected and shows each side's issue count. Use `:sprint unlink` to dissolve the group while keeping its sprints.

**Sync.** Writes from the TUI are committed and start a background sync, as on the command line, and creating an issue or sprint fetches first. The TUI also starts a background sync of the ledgers it shows when it opens and then every `[sync] tui_fetch_minutes` (5 minutes by default; `0` turns the periodic sync off). When `[sync] tui_import_inbox = true`, the sync at start-up and after switching ledgers imports the inbox first; periodic syncs do not. `:inbox` explicitly starts an inbox import and background sync for every ledger shown, regardless of `sync.tui_import_inbox`; in the every-ledger view it starts one for each ledger. When a sync imports something, the revision check below reloads the screen. See [Synchronization](sync.md#synchronization).

**Tab row and status line.** In a ledger, the right end of the tab row names the ledger shown (`All ledgers` in the view of every ledger). The right end of the status line shows the ledger's name (or "all ledgers"), the number of commits not yet pushed (`unpushed N`) when the ledger has a remote, and `sync failing` while the last sync failed. A failed automatic inbox import is shown as `inbox import failing`. It is refreshed every 30 seconds.

## Marks and refresh

`!` marks an overdue issue, `*` an issue due today, and `▶` beside a status a pinned status. These marks remain meaningful without color. Branch rows use `▶` and `▼`; leaf rows use `·`.

Every two seconds, the TUI checks only the monotonic event/operation revision in the database (of every ledger shown, in the view of every ledger). It reloads after that revision changes, for example after a CLI command in another terminal, and keeps the selected issue and the open branches. `r` reloads immediately.

All writes use the same operations as the CLI, record the actor `tui`, and pass the displayed issue version. If the issue changed elsewhere in the meantime, the TUI reports it and reloads the issue instead of writing. A successful write also writes the configured snapshot; a snapshot failure appears as a warning and does not roll back the change. In a ledger, a write is then committed and a background sync is started.

## Sprint planning

Open Planning with `3`. The left table contains incomplete, unarchived level-zero Backlog issues outside active and future sprints. The right table shows the selected sprint, with completed issues dimmed. The focused table uses 75% of the width. The other table shows only Key and Summary. In the focused table, Type and Priority appear when their values vary across the table’s unfiltered rows. Due dates in the current year show as `MM-DD`, other years as `YYYY-MM-DD`, and unset dates as `-`. Overdue dates and group overdue counts are red.

| Key | Action |
|---|---|
| `←` `→` or the configured left/right keys | Focus Backlog or Sprint |
| `↑` `↓`, configured up/down keys, `g` / `G`, `Ctrl+d` / `Ctrl+u` | Move through visible rows, including group headings |
| `[` / `]` | Select the previous / next sprint |
| `Enter` / `Space` | On a heading, fold or open the group. On an issue, open details / toggle the mark |
| `m` | Move issues from the focused table to the other table |
| `p` | Switch between grouping by parent and a flat Backlog |
| `z` / `Z` | Fold / open all Backlog groups |
| `o` | Cycle Priority → Due → Points → Key |
| `/` / `Esc` | Start editing the filter / cancel editing or clear a confirmed filter |
| `V` | Toggle the velocity graph when there is room |
| `s` (configurable) / `O` | Open the issue’s status chooser / notes |

Backlog starts sorted by Due, with undated issues last. Unestimated issues sort last under Points. Groups follow the order of their first issue, with the no-parent group last. If all Backlog issues have no parent, the table is flat. Groups with an overdue issue or one due today or within the next seven days open automatically. They stay open after you move the issue to a sprint. Changes to folds survive refreshes and tab switches.

Typing after `/` filters Backlog immediately and shows the match count and total. `Enter` confirms the filter. `Esc` while editing restores the previous filter, and `Esc` after confirmation clears it. Separate terms with whitespace, including full-width spaces. All terms must match and case is ignored. Quotes keep spaces inside one term, including when the closing quote is still being typed. Plain terms match part of the issue key, summary, label, parent key, or parent summary. Use these conditions for specific fields.

| Condition | Matches |
|---|---|
| `due:overdue` / `due:none` | An overdue issue / an issue with no due date |
| `due:Nd` / `due:Nw` | Due on or before today plus N days / weeks, including overdue issues |
| `store:alpha` | Exact ledger name, case-insensitive. Also matches the displayed ledger in single-ledger mode |
| `type:`, `status:`, `priority:`, `label:` | Part of the field value. `priority:none` matches issues with no priority |
| `parent:268`, `parent:"Design review"`, `parent:none` | Exact parent number, part of the parent key or summary, or no parent |

Empty or invalid conditions are reported in the input line and ignored. An unrecognized prefix is part of a plain term. Matching groups open while filtered, and clearing the filter restores their previous folds.

Marks count even when a group is folded or a filter hides the issue. The table title shows the total marked, and folded headings show the marks they contain. Press `m` to move the marked issues in the focused table, or its selected issue when there are no marks there. Backlog issues go into the selected sprint. Sprint issues go back to Backlog, with completed issues skipped. `:sprint add` and `:backlog` do the same. A group heading without marks provides no issue target. If you assign `m` to a movement or status key, that setting takes precedence.

Each batch is one operation, and the status line shows what moved and what was skipped. Focus stays on the source table, with the cursor at the same row number or at the last row if the table is shorter. The other table selects a moved issue when visible, so you can switch tables and press `m` again to move it back. A confirmed Backlog filter stays in effect. Use `:sprint new` to create a sprint and `:points` to edit points.

The summary shows planned and completed points, the average velocity of the latest three closed sprints, load, and the unestimated count. The graph starts hidden. When enabled, it shows up to six closed sprints if the terminal is tall enough. In the all-ledger view, Backlog groups without a parent are separated by ledger. The summary shows each side's status, points and unestimated count, and shows differing names or periods per side. Total velocity and load require velocity for every side. The `V` panel shows average velocity by ledger.

## Obsidian notes

The detail screen shows linked notes when present. Press `O` there, or on Issues, Sprint, or Planning, to open the notes of the issue (on the detail view this was `o` in earlier versions). A chooser is shown when several notes are available; use the configured up/down keys (`k`/`j` by default), `g`/`G` for the first or last, a number, and Enter, or Esc to cancel. When `vault_path` is configured, the TUI builds the reverse-lookup index in the background at startup. Description links remain available while it is building, and the detail screen updates when it finishes. Refresh with `r` to rebuild the index in the background.
