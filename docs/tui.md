# Terminal UI

Start the interactive issue browser with an explicit database just as you would for another command:

```sh
rs-tickets --db /path/to/tickets.db tui
rs-tickets --db /path/to/tickets.db --lang ja tui --jql 'project = MYTASK'
rs-tickets --db /path/to/tickets.db tui --graphics off
```

`--graphics` accepts `auto`, `kitty`, `sixel`, `iterm2`, and `off`. WBS Gantt bars, sprint burndown charts, and epic progress use terminal images when the terminal reports an image protocol and cell size. Headings and issue text stay as terminal text. `off`, an unavailable protocol, and `TestBackend` use the text versions (`▕█▏`, `◆`, `•`, `·`, and `█▓░`).

## Initial query

The query is selected in this order:

1. `tui --jql QUERY`.
2. `[tui] default_jql` in the `config.toml` beside the selected database.
3. The first project's open issues, ordered by due date, priority, and creation time.

```toml
[tui]
default_jql = "project = MYTASK AND statusCategory != Done ORDER BY due ASC"
```

Entering `/` accepts JQL. Text that is not JQL becomes a case-insensitive summary search. `x` removes or restores the `statusCategory != Done` clause.

Press `f` on the issue list to filter by top-level item, status, priority, label, due date, or a key/summary substring. The Type field offers only the project's hierarchy-1 types. Selecting one keeps top-level issues of that type and every issue below them; issues belonging to another top-level type and issues without a top-level ancestor are excluded. These filters are kept separately from the query, so changing the query or toggling Backlog and completed issues does not clear them. In the filter window, `Tab` or `←`/`→` changes fields, `↑`/`↓` changes choices, `Space` toggles a choice, `c` clears all choices, `Enter` applies, and `Esc` cancels. Typing in the label field narrows its candidates; typing in the text field edits the substring, including the letter `c`.

Press `o` to choose the primary ordering and `Tab` or `r` to reverse it. Selecting the active field again also reverses it. Due date, priority, and creation time remain tie-breakers, and sorting is applied independently among siblings at every tree level. “Reset to default” restores the `ORDER BY` from the query; without one, the normal key tie-break applies.

## Screens and keys

`1`, `2`, and `3` select the issue list, sprint, and WBS screens. `Tab` cycles through them.

| Key | List | Detail |
|---|---|---|
| `↑` `↓`, `k` `j` | Move | Scroll |
| `→`, `l`, `Enter` | Open a branch or show details | — |
| `←`, `h` | Fold or select the parent | Return to the list |
| `Esc` | Close a dialog | Return to the list |
| `s` | Select an available transition | Select an available transition |
| `d` | Edit start and due dates | Edit start and due dates |
| `e` | — | Edit the description in `$EDITOR` |
| `c` | — | Write a comment in `$EDITOR` |
| `n` | Create an issue, defaulting the parent from the selection | — |
| `/` | Enter JQL or summary text | — |
| `f` | Filter the list | — |
| `o` | Sort siblings in the list tree | — |
| `x` | Toggle completed issues | — |
| `z`, `Z` | Fold all or open all | — |
| `r` | Reload | Reload |
| `?` | Show key help | Show key help |
| `q` | Quit | Return to the list |

Dialogs use `Tab` to move between fields, `Enter` to apply, and `Esc` to cancel.
Selecting a done-category status for an issue with unfinished descendants opens a confirmation dialog showing their count and up to three keys. Cancelling leaves every issue unchanged; confirming atomically moves the selected issue and every unfinished descendant to that status.

For `n`, the initial child type comes from hierarchy rather than a type name: hierarchy `0` beneath hierarchy `1`, and hierarchy `-1` beneath hierarchy `0`. If several types share that hierarchy, the type with the smallest configured position is selected. Renaming `Task` or `Subtask` therefore does not change this behavior.

The sprint screen uses `[` and `]` to switch sprints, `N` to create one, `S` to start it, `C` to complete it and choose a carry-over target, `s` to change the selected issue's status, `m` to move the selected issue to another open sprint or the backlog, and `o` to cycle issue sorting. Pinned issues sort first.

The WBS screen uses `←` and `→` to move the calendar window by seven days, `+` and `-` to select the 30, 60, 90, 180, or 365-day scale, `a` for the full dated range with seven-day margins, and `t` to return to today. `s` changes the selected issue's status, `d` edits its dates, and `Enter` opens its details.

## PNG export

Charts can also be written without opening the TUI:

```sh
rs-tickets --db tickets.db render wbs --out wbs.png --jql 'project = MYTASK' --all --width 1200
rs-tickets --db tickets.db render burndown 42 --out burndown.png --width 960
```

`render wbs` also accepts a paired `--from YYYY-MM-DD --to YYYY-MM-DD`. The renderer reads `[render] font` from the database-adjacent configuration. Without it, macOS tries `/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc`, face 0. An unreadable font produces a warning and a successful PNG without text. Output is written to a same-directory temporary file and renamed into place.

```toml
[render]
font = "/path/to/font.ttc"
```

## Marks and refresh

`!` marks an overdue issue, `*` marks an issue due today, and `▶` beside a status marks a pinned status. These marks remain meaningful without color. Branch rows use `▶` and `▼`; leaf rows use `·`.

The TUI checks only the maximum event id every two seconds. It reloads the tree only after that id changes and preserves the selected issue and open branches. `r` forces a reload.

All writes use the same `Store` operations as the CLI, record actor `tui`, and pass the displayed issue version. A conflict reports that the issue changed elsewhere and reloads it. A successful write also attempts the configured snapshot; snapshot failures appear as a warning without undoing the database write.

`$EDITOR` defaults to `vi`. A value such as `code -w` is split on whitespace into the program and arguments. The TUI leaves raw mode and the alternate screen while the editor runs, then restores them. Unchanged editor content is not written, and the temporary file is removed.
