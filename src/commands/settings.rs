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
    Model,
    Command,
    Bool,
    Count,
    Footer,
    Layout,
    CreateStart,
    CreateDue,
    Template,
}

/// The settings `config` reads and writes: (section, key, kind, only in a ledger, shared file).
const SUGGEST_SETTINGS: [(&str, Kind); 6] = [
    ("external", Kind::Bool),
    ("model", Kind::Model),
    ("command", Kind::Command),
    ("guide_file", Kind::Text),
    ("guide_heading", Kind::Text),
    ("timeout_seconds", Kind::Count),
];

const SETTINGS: [(&str, &str, Kind, bool, bool); 11] = [
    ("snapshot", "path", Kind::Text, false, false),
    ("sync", "auto", Kind::Bool, true, false),
    ("sync", "tui_fetch_minutes", Kind::Count, true, false),
    ("sync", "tui_import_inbox", Kind::Bool, true, false),
    ("sync", "create_fetch_timeout_ms", Kind::Count, true, false),
    ("tui", "footer", Kind::Footer, false, true),
    ("tui", "layout", Kind::Layout, false, true),
    ("create", "default_start", Kind::CreateStart, false, true),
    ("create", "default_due", Kind::CreateDue, false, true),
    ("transition", "set_start_date", Kind::Bool, false, true),
    ("points", "sum_children", Kind::Bool, false, true),
];

struct Setting<'a> {
    section: &'static str,
    nested: Option<&'static str>,
    name: &'a str,
    kind: Kind,
    shared: bool,
    /// Whether the ledger's file may override the shared one (`create.*`, `transition.*`, and `points.sum_children`).
    layered: bool,
}

#[derive(Serialize)]
struct ConfigValue {
    schema: &'static str,
    file: PathBuf,
    key: String,
    value: Value,
}

/// Runs `config` for the configuration of `database` without opening it.
pub fn config(database: &Path, command: &ConfigCommand, json: bool, lang: Lang) -> AppResult<String> {
    let (key, change, ledger_target) = match command {
        ConfigCommand::Get { key, ledger } => (key, None, *ledger),
        ConfigCommand::Set { key, value, ledger } => (key, Some(Some(value.as_str())), *ledger),
        ConfigCommand::Unset { key, ledger } => (key, Some(None), *ledger),
    };
    let setting = setting(database, key, ledger_target)?;
    if ledger_target && change != Some(None) && setting.nested == Some("suggest") && config::point_suggest_shared_only(setting.name) {
        return Err(AppError::Invalid(crate::i18n::point_suggest_shared_setting(lang, setting.name)));
    }
    let (file, force_null) = if change.is_none() && setting.layered && !ledger_target {
        effective_layered_file(database, &setting, lang)?
    } else if setting.shared {
        (config::shared_path(database)?, false)
    } else {
        (config::path(database), false)
    };
    let mut document = read(&file)?;
    if let Some(change) = change {
        match change {
            Some(text) => {
                let item = parse(setting.kind, key, text, lang)?;
                let table = setting_table_mut(&mut document, &setting, &file, true)?.expect("created setting table");
                let name = existing_name(table, setting.name).unwrap_or(setting.name).to_owned();
                insert_preserving_decor(table, &name, item);
            }
            None => {
                if let Some(table) = setting_table_mut(&mut document, &setting, &file, false)?
                    && let Some(name) = existing_name(table, setting.name).map(ToOwned::to_owned)
                {
                    table.remove(&name);
                }
            }
        }
        if let Some(parent) = file.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&file, document.to_string())?;
    }
    let value = (!force_null)
        .then(|| setting_table(&document, &setting, &file))
        .transpose()?
        .flatten()
        .and_then(|table| existing_name(table, setting.name).and_then(|name| table.get(name)))
        .and_then(toml_edit::Item::as_value)
        .map_or(Value::Null, |value| match value {
            toml_edit::Value::String(text) => Value::from(text.value().as_str()),
            toml_edit::Value::Boolean(flag) => Value::from(*flag.value()),
            toml_edit::Value::Integer(number) => Value::from(*number.value()),
            other => Value::from(other.to_string().trim()),
        });
    let value = if force_null && setting.section == "points" {
        match (setting.nested, setting.name) {
            (Some("suggest"), "external") => Value::Bool(true),
            (Some("suggest"), "model") => Value::from(config::POINT_SUGGEST_MODEL),
            (Some("suggest"), "timeout_seconds") => Value::from(config::POINT_SUGGEST_TIMEOUT),
            (None, "sum_children") => Value::Bool(false),
            _ => value,
        }
    } else {
        value
    };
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

fn setting<'a>(database: &Path, key: &'a str, ledger_target: bool) -> AppResult<Setting<'a>> {
    if ledger_target && ledger::root_of_database(database).is_none() {
        return Err(AppError::Invalid(format!(
            "--ledger can only be used with create.*, transition.*, points.sum_children, and points.suggest.* for a ledger database; {} is a single file",
            database.display()
        )));
    }
    if let Some(name) = key.strip_prefix("create.templates.") {
        if name.is_empty() {
            return Err(AppError::Invalid("create.templates.<TYPE> requires a type name".to_owned()));
        }
        return Ok(Setting {
            section: "create",
            nested: Some("templates"),
            name,
            kind: Kind::Template,
            shared: !ledger_target,
            layered: true,
        });
    }
    if let Some(name) = key.strip_prefix("points.suggest.")
        && let Some(&(_, kind)) = SUGGEST_SETTINGS.iter().find(|(field, _)| *field == name)
    {
        return Ok(Setting {
            section: "points",
            nested: Some("suggest"),
            name,
            kind,
            shared: !ledger_target,
            layered: true,
        });
    }
    let known = SETTINGS.iter().find(|(section, name, _, _, _)| format!("{section}.{name}") == key);
    let Some(&(section, name, kind, ledger_only, shared)) = known else {
        let names = SETTINGS
            .iter()
            .map(|(section, name, _, _, _)| format!("{section}.{name}"))
            .chain(std::iter::once("create.templates.<TYPE>".to_owned()))
            .chain(SUGGEST_SETTINGS.iter().map(|(name, _)| format!("points.suggest.{name}")))
            .collect::<Vec<_>>()
            .join(", ");
        return Err(AppError::Invalid(format!("unknown setting {key}: use one of {names}")));
    };
    if ledger_only && ledger::root_of_database(database).is_none() {
        return Err(AppError::Invalid(format!(
            "{key} is a setting of a ledger; {} is a single file that does not sync",
            database.display()
        )));
    }
    let layered = matches!(section, "create" | "transition" | "points");
    if ledger_target && (!layered || ledger::root_of_database(database).is_none()) {
        return Err(AppError::Invalid(format!(
            "--ledger can only be used with create.*, transition.*, points.sum_children, and points.suggest.* for a ledger database; {} is not an eligible target for {key}",
            database.display()
        )));
    }
    Ok(Setting {
        section,
        nested: None,
        name,
        kind,
        shared: if ledger_target { false } else { shared },
        layered,
    })
}

fn effective_layered_file(database: &Path, setting: &Setting<'_>, lang: Lang) -> AppResult<(PathBuf, bool)> {
    if setting.nested == Some("suggest") {
        let documents = config::point_suggest_documents(database)?;
        return match config::point_suggest_item(&documents, setting.name, lang)? {
            Some((path, _)) => Ok((path.to_owned(), false)),
            None => Ok((config::shared_path(database)?, true)),
        };
    }
    let source = match setting.kind {
        Kind::Bool if setting.section == "points" => config::points_sum_children(database).1,
        Kind::Bool => config::transition_set_start_date(database).1,
        Kind::CreateStart => config::load(database)?.create.start_source(),
        Kind::CreateDue => config::load(database)?.create.due_source(),
        Kind::Template => config::load(database)?.create.template_source(setting.name),
        _ => config::CreateValueSource::Default,
    };
    let file = match source {
        config::CreateValueSource::Ledger => config::path(database),
        config::CreateValueSource::Shared | config::CreateValueSource::Default => config::shared_path(database)?,
    };
    Ok((file, source == config::CreateValueSource::Default))
}

fn setting_table<'a>(document: &'a toml_edit::DocumentMut, setting: &Setting<'_>, file: &Path) -> AppResult<Option<&'a dyn toml_edit::TableLike>> {
    let Some(section) = document.get(setting.section) else {
        return Ok(None);
    };
    let section = section
        .as_table_like()
        .ok_or_else(|| AppError::Invalid(format!("invalid {}: {} must be a table", file.display(), setting.section)))?;
    match setting.nested {
        None => Ok(Some(section)),
        Some(nested) => section
            .get(nested)
            .map(|item| {
                item.as_table_like()
                    .ok_or_else(|| AppError::Invalid(format!("invalid {}: {}.{nested} must be a table", file.display(), setting.section)))
            })
            .transpose(),
    }
}

fn setting_table_mut<'a>(
    document: &'a mut toml_edit::DocumentMut,
    setting: &Setting<'_>,
    file: &Path,
    create: bool,
) -> AppResult<Option<&'a mut dyn toml_edit::TableLike>> {
    if !document.contains_key(setting.section) {
        if !create {
            return Ok(None);
        }
        document.insert(setting.section, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    let section = document
        .get_mut(setting.section)
        .and_then(toml_edit::Item::as_table_like_mut)
        .ok_or_else(|| AppError::Invalid(format!("invalid {}: {} must be a table", file.display(), setting.section)))?;
    let Some(nested) = setting.nested else {
        return Ok(Some(section));
    };
    if !section.contains_key(nested) {
        if !create {
            return Ok(None);
        }
        section.insert(nested, toml_edit::Item::Table(toml_edit::Table::new()));
    }
    section
        .get_mut(nested)
        .and_then(toml_edit::Item::as_table_like_mut)
        .map(Some)
        .ok_or_else(|| AppError::Invalid(format!("invalid {}: {}.{nested} must be a table", file.display(), setting.section)))
}

fn existing_name<'a>(table: &'a dyn toml_edit::TableLike, name: &str) -> Option<&'a str> {
    table.iter().map(|(name, _)| name).find(|candidate| candidate.eq_ignore_ascii_case(name))
}

pub(super) fn read(file: &Path) -> AppResult<toml_edit::DocumentMut> {
    match std::fs::read_to_string(file) {
        Ok(text) => text
            .parse()
            .map_err(|error| AppError::Invalid(format!("invalid {}: {error}", file.display()))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(toml_edit::DocumentMut::new()),
        Err(error) => Err(error.into()),
    }
}

fn parse(kind: Kind, key: &str, text: &str, lang: Lang) -> AppResult<toml_edit::Item> {
    match kind {
        Kind::Model if text.starts_with('-') => Err(AppError::Invalid(crate::i18n::point_suggest_model_option(lang).to_owned())),
        Kind::Text | Kind::Model if text.is_empty() => Err(AppError::Invalid(format!("{key} must not be empty; use `config unset {key}`"))),
        Kind::Text | Kind::Model => Ok(toml_edit::value(text)),
        Kind::Command => text
            .parse::<toml_edit::Value>()
            .ok()
            .map(toml_edit::Item::Value)
            .filter(|item| config::point_suggest_command(item).is_some())
            .ok_or_else(|| AppError::Invalid(crate::i18n::point_suggest_command_array(lang).to_owned())),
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
        Kind::CreateStart => config::CreateDateDefault::parse_start(text)
            .map(|value| toml_edit::value(value.as_str()))
            .map_err(|reason| AppError::Invalid(format!("{key} {reason}"))),
        Kind::CreateDue => config::CreateDateDefault::parse_due(text)
            .map(|value| toml_edit::value(value.as_str()))
            .map_err(|reason| AppError::Invalid(format!("{key} {reason}"))),
        Kind::Template => Ok(toml_edit::value(text)),
    }
}

fn insert_preserving_decor(table: &mut dyn toml_edit::TableLike, name: &str, mut replacement: toml_edit::Item) {
    if let (Some(current), Some(next)) = (table.get(name).and_then(toml_edit::Item::as_value), replacement.as_value_mut()) {
        next.decor_mut().clone_from(current.decor());
    }
    table.insert(name, replacement);
}
