//! `config get / set / unset`: ledger-local settings in `<ledger>/local/config.toml`, shared
//! settings in the data directory, or settings beside a single database (05 §9.6).

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::cli::ConfigCommand;
use crate::config;
use crate::error::{AppError, AppResult};
use crate::i18n::Lang;
use crate::output;
use crate::store::ledger;

/// The kind of value a setting takes.
#[derive(Clone, Copy)]
enum Kind {
    Text,
    Bool,
    Count,
    Footer,
    Layout,
}

/// The settings `config` reads and writes: (section, key, kind, only in a ledger, shared file).
const SETTINGS: [(&str, &str, Kind, bool, bool); 7] = [
    ("snapshot", "path", Kind::Text, false, false),
    ("sync", "auto", Kind::Bool, true, false),
    ("sync", "tui_fetch_minutes", Kind::Count, true, false),
    ("sync", "tui_import_inbox", Kind::Bool, true, false),
    ("sync", "create_fetch_timeout_ms", Kind::Count, true, false),
    ("tui", "footer", Kind::Footer, false, true),
    ("tui", "layout", Kind::Layout, false, true),
];

#[derive(Serialize)]
struct ConfigValue {
    schema: &'static str,
    file: PathBuf,
    key: String,
    value: Value,
}

/// Runs `config` for the configuration of `database` without opening it.
pub fn config(database: &Path, command: &ConfigCommand, json: bool, lang: Lang) -> AppResult<String> {
    let (key, change) = match command {
        ConfigCommand::Get { key } => (key, None),
        ConfigCommand::Set { key, value } => (key, Some(Some(value.as_str()))),
        ConfigCommand::Unset { key } => (key, Some(None)),
    };
    let (section, name, kind, shared) = setting(database, key)?;
    let file = if shared {
        config::shared_path(database)?
    } else {
        config::path(database)
    };
    let mut document = read(&file)?;
    if let Some(change) = change {
        match change {
            Some(text) => {
                let item = parse(kind, key, text)?;
                if !document.contains_key(section) {
                    document.insert(section, toml_edit::Item::Table(toml_edit::Table::new()));
                }
                let table = document[section]
                    .as_table_mut()
                    .ok_or_else(|| AppError::Invalid(format!("invalid {}: {section} must be a table", file.display())))?;
                insert_preserving_decor(table, name, item);
            }
            None => {
                if let Some(table) = document.get_mut(section).and_then(toml_edit::Item::as_table_mut) {
                    table.remove(name);
                }
            }
        }
        if let Some(parent) = file.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&file, document.to_string())?;
    }
    let value = document
        .get(section)
        .and_then(|table| table.get(name))
        .and_then(toml_edit::Item::as_value)
        .map_or(Value::Null, |value| match value {
            toml_edit::Value::String(text) => Value::from(text.value().as_str()),
            toml_edit::Value::Boolean(flag) => Value::from(*flag.value()),
            toml_edit::Value::Integer(number) => Value::from(*number.value()),
            other => Value::from(other.to_string().trim()),
        });
    if json {
        return output::json_line(&ConfigValue {
            schema: "rs-tickets.config/v1",
            file,
            key: key.clone(),
            value,
        });
    }
    let shown = match &value {
        Value::Null => match lang {
            Lang::En => "(not set)".to_owned(),
            Lang::Ja => "（未設定）".to_owned(),
        },
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    Ok(format!("{key} = {shown}  ({})", file.display()))
}

fn setting(database: &Path, key: &str) -> AppResult<(&'static str, &'static str, Kind, bool)> {
    let known = SETTINGS
        .iter()
        .find(|(section, name, _, _, _)| format!("{section}.{name}") == key)
        .ok_or_else(|| {
            let names = SETTINGS
                .iter()
                .map(|(section, name, _, _, _)| format!("{section}.{name}"))
                .collect::<Vec<_>>()
                .join(", ");
            AppError::Invalid(format!("unknown setting {key}: use one of {names}"))
        })?;
    let (section, name, kind, ledger_only, shared) = *known;
    if ledger_only && ledger::root_of_database(database).is_none() {
        return Err(AppError::Invalid(format!(
            "{key} is a setting of a ledger; {} is a single file that does not sync",
            database.display()
        )));
    }
    Ok((section, name, kind, shared))
}

fn read(file: &Path) -> AppResult<toml_edit::DocumentMut> {
    match std::fs::read_to_string(file) {
        Ok(text) => text
            .parse()
            .map_err(|error| AppError::Invalid(format!("invalid {}: {error}", file.display()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(toml_edit::DocumentMut::new()),
        Err(error) => Err(error.into()),
    }
}

fn parse(kind: Kind, key: &str, text: &str) -> AppResult<toml_edit::Item> {
    match kind {
        Kind::Text if text.is_empty() => Err(AppError::Invalid(format!("{key} must not be empty; use `config unset {key}`"))),
        Kind::Text => Ok(toml_edit::value(text)),
        Kind::Bool => match text {
            "true" => Ok(toml_edit::value(true)),
            "false" => Ok(toml_edit::value(false)),
            _ => Err(AppError::Invalid(format!("{key} must be true or false"))),
        },
        Kind::Count => text
            .parse::<u32>()
            .map(|number| toml_edit::value(i64::from(number)))
            .map_err(|_| AppError::Invalid(format!("{key} must be a whole number of 0 or more"))),
        Kind::Footer => match text {
            "full" | "compact" | "hidden" => Ok(toml_edit::value(text)),
            _ => Err(AppError::Invalid(format!("{key} must be full, compact, or hidden"))),
        },
        Kind::Layout => match text {
            "qwerty" | "dvorak" => Ok(toml_edit::value(text)),
            _ => Err(AppError::Invalid(format!("{key} must be qwerty or dvorak"))),
        },
    }
}

fn insert_preserving_decor(table: &mut toml_edit::Table, name: &str, mut replacement: toml_edit::Item) {
    if let (Some(current), Some(next)) = (table.get(name).and_then(toml_edit::Item::as_value), replacement.as_value_mut()) {
        next.decor_mut().clone_from(current.decor());
    }
    table.insert(name, replacement);
}
