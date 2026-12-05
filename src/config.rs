//! Editable configuration loaded beside the selected database.

use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, Item, Table, Value, value};

use crate::error::{AppError, AppResult};

#[derive(Debug, Default)]
pub struct Config {
    pub backup: BackupConfig,
    pub snapshot: SnapshotConfig,
    pub tui: TuiConfig,
    pub render: RenderConfig,
}

#[derive(Debug, Default)]
pub struct BackupConfig {
    pub mirrors: Vec<String>,
}

#[derive(Debug, Default)]
pub struct SnapshotConfig {
    pub path: Option<String>,
}

#[derive(Debug, Default)]
pub struct TuiConfig {
    pub default_jql: Option<String>,
    pub editor: Option<String>,
}

#[derive(Debug, Default)]
pub struct RenderConfig {
    pub font: Option<String>,
}

pub fn load(database: &Path) -> AppResult<Config> {
    let path = path(database);
    if !path.exists() {
        return Ok(Config::default());
    }
    let text = std::fs::read_to_string(&path)?;
    let document = parse(&path, &text)?;
    let backup = table(&document, "backup", &path)?;
    let mirrors = match backup.and_then(|table| table.get("mirrors")) {
        None => Ok(Vec::new()),
        Some(item) => {
            let array = item
                .as_value()
                .and_then(Value::as_array)
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: backup.mirrors must be an array", path.display())))?;
            array
                .iter()
                .map(|item| {
                    item.as_str()
                        .map(ToOwned::to_owned)
                        .ok_or_else(|| AppError::Invalid(format!("invalid {}: backup.mirrors must contain strings", path.display())))
                })
                .collect::<AppResult<Vec<_>>>()
        }
    }?;
    let snapshot = table(&document, "snapshot", &path)?;
    let snapshot_path = match snapshot.and_then(|table| table.get("path")) {
        None => None,
        Some(item) => Some(
            item.as_value()
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: snapshot.path must be a string", path.display())))?,
        ),
    };
    let tui = table(&document, "tui", &path)?;
    let default_jql = match tui.and_then(|table| table.get("default_jql")) {
        None => None,
        Some(item) => Some(
            item.as_value()
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: tui.default_jql must be a string", path.display())))?,
        ),
    };
    let editor = match tui.and_then(|table| table.get("editor")) {
        None => None,
        Some(item) => Some(
            item.as_value()
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: tui.editor must be a string", path.display())))?,
        ),
    };
    let render = table(&document, "render", &path)?;
    let font = match render.and_then(|table| table.get("font")) {
        None => None,
        Some(item) => Some(
            item.as_value()
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: render.font must be a string", path.display())))?,
        ),
    };
    Ok(Config {
        backup: BackupConfig { mirrors },
        snapshot: SnapshotConfig { path: snapshot_path },
        tui: TuiConfig { default_jql, editor },
        render: RenderConfig { font },
    })
}

pub fn save(database: &Path, config: &Config) -> AppResult<()> {
    let path = path(database);
    let mut document = if path.exists() {
        let text = std::fs::read_to_string(&path)?;
        parse(&path, &text)?
    } else {
        DocumentMut::new()
    };

    let mut mirrors = Array::new();
    for mirror in &config.backup.mirrors {
        mirrors.push(mirror.as_str());
    }
    replace_preserving_decor(table_key_mut(&mut document, "backup", "mirrors", &path)?, value(mirrors));
    match &config.snapshot.path {
        Some(snapshot_path) => replace_preserving_decor(table_key_mut(&mut document, "snapshot", "path", &path)?, value(snapshot_path)),
        None => {
            if let Some(table) = document.get_mut("snapshot").and_then(Item::as_table_mut) {
                table.remove("path");
            }
        }
    }
    match &config.tui.default_jql {
        Some(default_jql) => replace_preserving_decor(table_key_mut(&mut document, "tui", "default_jql", &path)?, value(default_jql)),
        None => {
            if let Some(table) = document.get_mut("tui").and_then(Item::as_table_mut) {
                table.remove("default_jql");
            }
        }
    }
    match &config.tui.editor {
        Some(editor) => replace_preserving_decor(table_key_mut(&mut document, "tui", "editor", &path)?, value(editor)),
        None => {
            if let Some(table) = document.get_mut("tui").and_then(Item::as_table_mut) {
                table.remove("editor");
            }
        }
    }
    match &config.render.font {
        Some(font) => replace_preserving_decor(table_key_mut(&mut document, "render", "font", &path)?, value(font)),
        None => {
            if let Some(table) = document.get_mut("render").and_then(Item::as_table_mut) {
                table.remove("font");
            }
        }
    }
    std::fs::write(path, document.to_string())?;
    Ok(())
}

pub fn path(database: &Path) -> PathBuf {
    database.parent().unwrap_or_else(|| Path::new(".")).join("config.toml")
}

fn parse(path: &Path, text: &str) -> AppResult<DocumentMut> {
    text.parse()
        .map_err(|error| AppError::Invalid(format!("invalid {}: {error}", path.display())))
}

fn table<'a>(document: &'a DocumentMut, name: &str, path: &Path) -> AppResult<Option<&'a toml_edit::Table>> {
    match document.get(name) {
        None => Ok(None),
        Some(item) => item
            .as_table()
            .map(Some)
            .ok_or_else(|| AppError::Invalid(format!("invalid {}: {name} must be a table", path.display()))),
    }
}

fn replace_preserving_decor(item: &mut Item, mut replacement: Item) {
    if let (Some(current), Some(next)) = (item.as_value(), replacement.as_value_mut()) {
        next.decor_mut().clone_from(current.decor());
    }
    *item = replacement;
}

fn table_key_mut<'a>(document: &'a mut DocumentMut, table_name: &str, key: &str, path: &Path) -> AppResult<&'a mut Item> {
    if !document.contains_key(table_name) {
        document.insert(table_name, Item::Table(Table::new()));
    }
    let table = document
        .get_mut(table_name)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| AppError::Invalid(format!("invalid {}: {table_name} must be a table", path.display())))?;
    Ok(&mut table[key])
}
