# rs-tickets

`rs-tickets` is a local-first issue tracker for the terminal. It stores issues and workflow data in a SQLite database owned by the user.

## Build

```sh
cargo install --locked --path .
```

See [Development](docs/development.md) for test commands and the source layout.

See the [JSON output contract](docs/json.md) for stable schemas, keys, types, and exit statuses.

See the [TUI guide](docs/tui.md) for interactive browsing and editing.

## Project commands

```sh
rs-tickets project create DEMO --name "Demo"
rs-tickets project show DEMO
rs-tickets project rename DEMO TODO --yes
rs-tickets project type add TODO THEME --hierarchy 1
rs-tickets project type rename TODO Task TASK
```

`project rename` preserves the old project and issue keys as aliases. Without `--yes`, it only reports the affected row counts and does not change the database. See [Projects and issue types](docs/projects.md) for details.

## License

This project is licensed under the [MIT License](LICENSE).
