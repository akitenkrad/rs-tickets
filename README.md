# rs-tickets

`rs-tickets` is a local-first issue tracker for the terminal. It stores issues and workflow data in a SQLite database owned by the user.

## Build

```sh
cargo install --locked --path .
```

See [Development](docs/development.md) for test commands and the source layout.

See the [JSON output contract](docs/json.md) for stable schemas, keys, types, and exit statuses.

See the [TUI guide](docs/tui.md) for interactive browsing and editing.

## License

This project is licensed under the [MIT License](LICENSE).
