# Terminal UI

Start the interactive issue browser with an explicit database just as you would for another command:

```sh
rs-tickets --db /path/to/tickets.db tui
rs-tickets --db /path/to/tickets.db --lang ja tui --jql 'project = MYTASK'
rs-tickets --db /path/to/tickets.db tui --graphics off
```

`--graphics` accepts `auto`, `kitty`, `sixel`, `iterm2`, and `off`. P6 retains the preference while using text rendering; image rendering is reserved for P7.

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

## Keys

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
| `x` | Toggle completed issues | — |
| `z`, `Z` | Fold all or open all | — |
| `r` | Reload | Reload |
| `?` | Show key help | Show key help |
| `q` | Quit | Return to the list |

Dialogs use `Tab` to move between fields, `Enter` to apply, and `Esc` to cancel.

## Marks and refresh

`!` marks an overdue issue, `*` marks an issue due today, and `▶` beside a status marks a pinned status. These marks remain meaningful without color. Branch rows use `▶` and `▼`; leaf rows use `·`.

The TUI checks only the maximum event id every two seconds. It reloads the tree only after that id changes and preserves the selected issue and open branches. `r` forces a reload.

All writes use the same `Store` operations as the CLI, record actor `tui`, and pass the displayed issue version. A conflict reports that the issue changed elsewhere and reloads it. A successful write also attempts the configured snapshot; snapshot failures appear as a warning without undoing the database write.

`$EDITOR` defaults to `vi`. A value such as `code -w` is split on whitespace into the program and arguments. The TUI leaves raw mode and the alternate screen while the editor runs, then restores them. Unchanged editor content is not written, and the temporary file is removed.
