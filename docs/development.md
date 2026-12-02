# Development

## Build and test

The project is a single Rust package using edition 2024. Its dependencies are available from the local Cargo cache, so development checks can run without network access.

```sh
cargo build --locked
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

Integration tests always point the application at a temporary database. They never use the normal database under `$HOME`.

## Source layout

| Path | Responsibility |
|---|---|
| `src/main.rs` | Parse the CLI, dispatch commands, and map errors to exit codes |
| `src/cli.rs` | Define global options and subcommands |
| `src/i18n.rs` | Hold English and Japanese user-facing messages |
| `src/error.rs` | Define application errors, stable codes, and exit statuses |
| `src/clock.rs` | Provide application time and the deterministic test override |
| `src/doctor.rs` | Run database integrity checks and format their results |
| `src/store/` | Resolve the database path, configure SQLite, and migrate schemas |
| `tests/all/` | Exercise the CLI and store through one integration-test executable |
