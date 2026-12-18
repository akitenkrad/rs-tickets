//! Editable configuration loaded beside the selected database.
//!
//! For a ledger (05 §9.6) the configuration is split: `local/config.toml` of the ledger holds what
//! belongs to the ledger on this machine (`[snapshot]`, `[backup]`, and `[sync]`, which
//! `store::git_sync` reads), and the data directory's `config.toml` holds what does not depend on
//! the ledger (`[tui]`, `[render]`, `[obsidian]`). A single file keeps everything beside it.

use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, Item, Table, Value, value};

use crate::error::{AppError, AppResult};

#[derive(Clone, Debug, Default)]
pub struct Config {
    pub backup: BackupConfig,
    pub snapshot: SnapshotConfig,
    pub tui: TuiConfig,
    pub render: RenderConfig,
    pub obsidian: ObsidianConfig,
}

#[derive(Clone, Debug, Default)]
pub struct BackupConfig {
    pub mirrors: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SnapshotConfig {
    pub path: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FooterMode {
    Full,
    #[default]
    Compact,
    Hidden,
}

impl FooterMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Compact => "compact",
            Self::Hidden => "hidden",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "full" => Some(Self::Full),
            "compact" => Some(Self::Compact),
            "hidden" => Some(Self::Hidden),
            _ => None,
        }
    }

    pub const fn next(self) -> Self {
        match self {
            Self::Full => Self::Compact,
            Self::Compact => Self::Hidden,
            Self::Hidden => Self::Full,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TuiConfig {
    pub default_jql: Option<String>,
    pub editor: Option<String>,
    pub footer: FooterMode,
    pub invalid_footer: Option<String>,
    pub layout: TuiLayout,
    pub keys: TuiKeyOverrides,
    pub invalid_layout: Option<String>,
    pub invalid_keys: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TuiLayout {
    #[default]
    Qwerty,
    Dvorak,
}

impl TuiLayout {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Qwerty => "qwerty",
            Self::Dvorak => "dvorak",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "qwerty" => Some(Self::Qwerty),
            "dvorak" => Some(Self::Dvorak),
            _ => None,
        }
    }

    pub const fn keymap(self) -> TuiKeyMap {
        match self {
            Self::Qwerty => TuiKeyMap {
                up: 'k',
                down: 'j',
                left: 'h',
                right: 'l',
                transition: 's',
            },
            Self::Dvorak => TuiKeyMap {
                up: 't',
                down: 'h',
                left: 'd',
                right: 'n',
                transition: 's',
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TuiKeyOverrides {
    pub up: Option<char>,
    pub down: Option<char>,
    pub left: Option<char>,
    pub right: Option<char>,
    pub transition: Option<char>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TuiKeyMap {
    pub up: char,
    pub down: char,
    pub left: char,
    pub right: char,
    pub transition: char,
}

impl TuiConfig {
    pub fn keymap(&self) -> TuiKeyMap {
        let preset = self.layout.keymap();
        TuiKeyMap {
            up: self.keys.up.unwrap_or(preset.up),
            down: self.keys.down.unwrap_or(preset.down),
            left: self.keys.left.unwrap_or(preset.left),
            right: self.keys.right.unwrap_or(preset.right),
            transition: self.keys.transition.unwrap_or(preset.transition),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RenderConfig {
    pub font: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ObsidianConfig {
    pub vault_name: Option<String>,
    pub vault_path: Option<String>,
    pub frontmatter_keys: Vec<String>,
    pub exclude: Vec<String>,
    pub opener: Option<String>,
}

impl Default for ObsidianConfig {
    fn default() -> Self {
        Self {
            vault_name: None,
            vault_path: None,
            frontmatter_keys: vec!["tickets".to_owned()],
            exclude: vec![".obsidian".to_owned(), ".trash".to_owned(), "node_modules".to_owned()],
            opener: None,
        }
    }
}

/// Which sections a file of the configuration holds.
#[derive(Clone, Copy)]
struct Sections {
    /// `[backup]` and `[snapshot]`.
    ledger: bool,
    /// `[tui]`, `[render]` and `[obsidian]`.
    shared: bool,
}

const ALL: Sections = Sections { ledger: true, shared: true };

/// The files of the configuration of `database` and the sections each holds.
fn files(database: &Path) -> AppResult<Vec<(PathBuf, Sections)>> {
    let local = path(database);
    match crate::store::ledger::root_of_database(database) {
        None => Ok(vec![(local, ALL)]),
        Some(root) => Ok(vec![
            (local, Sections { ledger: true, shared: false }),
            (
                crate::store::ledger::data_dir_of(&root)?.join("config.toml"),
                Sections { ledger: false, shared: true },
            ),
        ]),
    }
}

/// The file that holds `[tui]`, `[render]` and `[obsidian]` for `database`: beside a single file,
/// the data directory's `config.toml` for a ledger.
pub fn shared_path(database: &Path) -> AppResult<PathBuf> {
    Ok(files(database)?
        .into_iter()
        .find(|(_, sections)| sections.shared)
        .map(|(path, _)| path)
        .unwrap_or_else(|| path(database)))
}

pub fn load(database: &Path) -> AppResult<Config> {
    let mut config = Config::default();
    for (path, sections) in files(database)? {
        let loaded = load_file(&path)?;
        if sections.ledger {
            config.backup = loaded.backup;
            config.snapshot = loaded.snapshot;
        }
        if sections.shared {
            config.tui = loaded.tui;
            config.render = loaded.render;
            config.obsidian = loaded.obsidian;
        }
    }
    Ok(config)
}

fn load_file(path: &Path) -> AppResult<Config> {
    let path = path.to_owned();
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
    let (footer, invalid_footer) = match tui.and_then(|table| table.get("footer")) {
        None => (FooterMode::Compact, None),
        Some(item) => {
            let text = item
                .as_value()
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: tui.footer must be a string", path.display())))?;
            match FooterMode::parse(text) {
                Some(footer) => (footer, None),
                None => (FooterMode::Compact, Some(text.to_owned())),
            }
        }
    };
    let (layout, invalid_layout) = match tui.and_then(|table| table.get("layout")) {
        None => (TuiLayout::Qwerty, None),
        Some(item) => {
            let text = item
                .as_value()
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: tui.layout must be a string", path.display())))?;
            match TuiLayout::parse(text) {
                Some(layout) => (layout, None),
                None => (TuiLayout::Qwerty, Some(text.to_owned())),
            }
        }
    };
    let key_table = match tui.and_then(|table| table.get("keys")) {
        None => None,
        Some(item) => Some(
            item.as_table()
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: tui.keys must be a table", path.display())))?,
        ),
    };
    let mut invalid_keys = Vec::new();
    let mut keys = TuiKeyOverrides {
        up: tui_key_override(key_table, "up", &path, &mut invalid_keys)?,
        down: tui_key_override(key_table, "down", &path, &mut invalid_keys)?,
        left: tui_key_override(key_table, "left", &path, &mut invalid_keys)?,
        right: tui_key_override(key_table, "right", &path, &mut invalid_keys)?,
        transition: tui_key_override(key_table, "transition", &path, &mut invalid_keys)?,
    };
    let resolved = TuiConfig {
        layout,
        keys,
        ..TuiConfig::default()
    }
    .keymap();
    let resolved_keys = [resolved.up, resolved.down, resolved.left, resolved.right, resolved.transition];
    if resolved_keys.iter().enumerate().any(|(index, key)| resolved_keys[..index].contains(key)) {
        invalid_keys.push("duplicate tui.keys bindings".to_owned());
        keys = TuiKeyOverrides::default();
    }
    let invalid_keys = (!invalid_keys.is_empty()).then(|| invalid_keys.join(", "));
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
    let obsidian = table(&document, "obsidian", &path)?;
    let defaults = ObsidianConfig::default();
    let vault_name = optional_string(obsidian, "vault_name", &path)?;
    let vault_path = optional_string(obsidian, "vault_path", &path)?;
    let frontmatter_keys = string_array(obsidian, "frontmatter_keys", &path)?.unwrap_or(defaults.frontmatter_keys);
    let exclude = string_array(obsidian, "exclude", &path)?.unwrap_or(defaults.exclude);
    let opener = optional_string(obsidian, "opener", &path)?;
    Ok(Config {
        backup: BackupConfig { mirrors },
        snapshot: SnapshotConfig { path: snapshot_path },
        tui: TuiConfig {
            default_jql,
            editor,
            footer,
            invalid_footer,
            layout,
            keys,
            invalid_layout,
            invalid_keys,
        },
        render: RenderConfig { font },
        obsidian: ObsidianConfig {
            vault_name,
            vault_path,
            frontmatter_keys,
            exclude,
            opener,
        },
    })
}

pub fn save(database: &Path, config: &Config) -> AppResult<()> {
    for (path, sections) in files(database)? {
        save_file(&path, config, sections)?;
    }
    Ok(())
}

fn save_file(path: &Path, config: &Config, sections: Sections) -> AppResult<()> {
    let path = path.to_owned();
    let mut document = if path.exists() {
        let text = std::fs::read_to_string(&path)?;
        parse(&path, &text)?
    } else {
        DocumentMut::new()
    };

    if sections.ledger {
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
    }
    if !sections.shared {
        if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, document.to_string())?;
        return Ok(());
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
    replace_preserving_decor(table_key_mut(&mut document, "tui", "layout", &path)?, value(config.tui.layout.as_str()));
    save_tui_key(&mut document, "up", config.tui.keys.up, &path)?;
    save_tui_key(&mut document, "down", config.tui.keys.down, &path)?;
    save_tui_key(&mut document, "left", config.tui.keys.left, &path)?;
    save_tui_key(&mut document, "right", config.tui.keys.right, &path)?;
    save_tui_key(&mut document, "transition", config.tui.keys.transition, &path)?;
    replace_preserving_decor(table_key_mut(&mut document, "tui", "footer", &path)?, value(config.tui.footer.as_str()));
    match &config.render.font {
        Some(font) => replace_preserving_decor(table_key_mut(&mut document, "render", "font", &path)?, value(font)),
        None => {
            if let Some(table) = document.get_mut("render").and_then(Item::as_table_mut) {
                table.remove("font");
            }
        }
    }
    save_optional_string(&mut document, "obsidian", "vault_name", config.obsidian.vault_name.as_deref(), &path)?;
    save_optional_string(&mut document, "obsidian", "vault_path", config.obsidian.vault_path.as_deref(), &path)?;
    save_string_array(&mut document, "obsidian", "frontmatter_keys", &config.obsidian.frontmatter_keys, &path)?;
    save_string_array(&mut document, "obsidian", "exclude", &config.obsidian.exclude, &path)?;
    save_optional_string(&mut document, "obsidian", "opener", config.obsidian.opener.as_deref(), &path)?;
    if !sections.ledger
        && let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, document.to_string())?;
    Ok(())
}

fn optional_string(table: Option<&Table>, key: &str, path: &Path) -> AppResult<Option<String>> {
    table
        .and_then(|table| table.get(key))
        .map(|item| {
            item.as_value()
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: obsidian.{key} must be a string", path.display())))
        })
        .transpose()
}

fn tui_key_override(table: Option<&Table>, key: &str, path: &Path, invalid: &mut Vec<String>) -> AppResult<Option<char>> {
    let Some(item) = table.and_then(|table| table.get(key)) else {
        return Ok(None);
    };
    let text = item
        .as_value()
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::Invalid(format!("invalid {}: tui.keys.{key} must be a string", path.display())))?;
    let mut characters = text.chars();
    let character = characters.next();
    let valid = character.is_some_and(is_valid_tui_key) && characters.next().is_none();
    if valid {
        Ok(character)
    } else {
        invalid.push(format!("tui.keys.{key} = {text:?}"));
        Ok(None)
    }
}

fn is_valid_tui_key(character: char) -> bool {
    unicode_width::UnicodeWidthChar::width(character).is_some_and(|width| width > 0)
        && !character.is_whitespace()
        && !matches!(character, ':' | '1'..='6' | '?' | 'q')
}

fn save_tui_key(document: &mut DocumentMut, key: &str, character: Option<char>, path: &Path) -> AppResult<()> {
    match character {
        Some(character) => replace_preserving_decor(nested_table_key_mut(document, "tui", "keys", key, path)?, value(character.to_string())),
        None => {
            if let Some(table) = document
                .get_mut("tui")
                .and_then(Item::as_table_mut)
                .and_then(|table| table.get_mut("keys"))
                .and_then(Item::as_table_mut)
            {
                table.remove(key);
            }
        }
    }
    Ok(())
}

fn string_array(table: Option<&Table>, key: &str, path: &Path) -> AppResult<Option<Vec<String>>> {
    table
        .and_then(|table| table.get(key))
        .map(|item| {
            let array = item
                .as_value()
                .and_then(Value::as_array)
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: obsidian.{key} must be an array", path.display())))?;
            array
                .iter()
                .map(|value| {
                    value
                        .as_str()
                        .map(ToOwned::to_owned)
                        .ok_or_else(|| AppError::Invalid(format!("invalid {}: obsidian.{key} must contain strings", path.display())))
                })
                .collect::<AppResult<Vec<_>>>()
        })
        .transpose()
}

fn save_optional_string(document: &mut DocumentMut, table: &str, key: &str, value: Option<&str>, path: &Path) -> AppResult<()> {
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        replace_preserving_decor(table_key_mut(document, table, key, path)?, toml_edit::value(value));
    } else if let Some(table) = document.get_mut(table).and_then(Item::as_table_mut) {
        table.remove(key);
    }
    Ok(())
}

fn save_string_array(document: &mut DocumentMut, table: &str, key: &str, values: &[String], path: &Path) -> AppResult<()> {
    let mut array = Array::new();
    for value in values {
        array.push(value.as_str());
    }
    replace_preserving_decor(table_key_mut(document, table, key, path)?, toml_edit::value(array));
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

fn nested_table_key_mut<'a>(document: &'a mut DocumentMut, table_name: &str, nested_name: &str, key: &str, path: &Path) -> AppResult<&'a mut Item> {
    if !document.contains_key(table_name) {
        document.insert(table_name, Item::Table(Table::new()));
    }
    let table = document
        .get_mut(table_name)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| AppError::Invalid(format!("invalid {}: {table_name} must be a table", path.display())))?;
    if !table.contains_key(nested_name) {
        table.insert(nested_name, Item::Table(Table::new()));
    }
    let nested = table
        .get_mut(nested_name)
        .and_then(Item::as_table_mut)
        .ok_or_else(|| AppError::Invalid(format!("invalid {}: {table_name}.{nested_name} must be a table", path.display())))?;
    Ok(&mut nested[key])
}
