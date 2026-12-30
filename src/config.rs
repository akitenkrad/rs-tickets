//! Editable configuration loaded beside the selected database.
//!
//! For a ledger (05 §9.6) the configuration is split: `local/config.toml` of the ledger holds what
//! belongs to the ledger on this machine (`[snapshot]`, `[backup]`, `[create]`, `[transition]`, and
//! `[sync]`, which `store::git_sync` reads), and the data directory's `config.toml` holds shared
//! `[create]` and `[transition]` values and the other settings (`[tui]`, `[render]`, `[obsidian]`). A single file keeps everything beside it.

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::path::{Path, PathBuf};

use toml_edit::{Array, DocumentMut, Item, Table, Value, value};

use crate::error::{AppError, AppResult};

#[derive(Clone, Debug, Default)]
pub struct Config {
    pub backup: BackupConfig,
    pub snapshot: SnapshotConfig,
    pub create: CreateConfig,
    pub tui: TuiConfig,
    pub render: RenderConfig,
    pub obsidian: ObsidianConfig,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreateDateDefault {
    None,
    Today,
    OffsetDays(i64),
}

impl CreateDateDefault {
    pub fn parse_start(value: &str) -> Result<Self, String> {
        Self::parse(value, true)
    }

    pub fn parse_due(value: &str) -> Result<Self, String> {
        Self::parse(value, false)
    }

    fn parse(value: &str, allow_today: bool) -> Result<Self, String> {
        match value {
            "none" => return Ok(Self::None),
            "today" if allow_today => return Ok(Self::Today),
            _ => {}
        }
        let Some(days) = value.strip_prefix('+').and_then(|value| value.strip_suffix('d')) else {
            return Err(if allow_today {
                "must be today, +Nd (N is 0 or more), or none".to_owned()
            } else {
                "must be +Nd (N is 0 or more) or none".to_owned()
            });
        };
        if days.is_empty() || !days.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("N must be a whole number of 0 or more".to_owned());
        }
        days.parse::<i64>()
            .map(Self::OffsetDays)
            .map_err(|_| "N must be a whole number of 0 or more within the supported range".to_owned())
    }

    pub fn as_str(self) -> String {
        match self {
            Self::None => "none".to_owned(),
            Self::Today => "today".to_owned(),
            Self::OffsetDays(days) => format!("+{days}d"),
        }
    }

    pub fn resolve(self, base: jiff::civil::Date) -> Result<Option<jiff::civil::Date>, jiff::Error> {
        match self {
            Self::None => Ok(None),
            Self::Today => Ok(Some(base)),
            Self::OffsetDays(days) => crate::time::checked_add_days(base, days).map(Some),
        }
    }

    pub const fn offset_days(self) -> Option<i64> {
        match self {
            Self::OffsetDays(days) => Some(days),
            Self::Today => Some(0),
            Self::None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreateValueSource {
    Ledger,
    Shared,
    Default,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreateConfigTarget {
    Shared,
    Ledger,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct CreateLayerSnapshot {
    default_start: Option<CreateDateDefault>,
    default_due: Option<CreateDateDefault>,
    templates: BTreeMap<String, String>,
    invalid_default_start: Option<String>,
    invalid_default_due: Option<String>,
}

/// Values stored in one physical `config.toml`.
#[derive(Clone, Debug, Default)]
pub struct CreateLayerConfig {
    /// `None` means the key is absent and the effective value is `today`.
    pub default_start: Option<CreateDateDefault>,
    /// `None` means the key is absent and the effective value is `+7d`.
    pub default_due: Option<CreateDateDefault>,
    pub templates: BTreeMap<String, String>,
    pub invalid_default_start: Option<String>,
    pub invalid_default_due: Option<String>,
    original: CreateLayerSnapshot,
}

impl CreateLayerConfig {
    fn loaded(
        default_start: Option<CreateDateDefault>,
        default_due: Option<CreateDateDefault>,
        templates: BTreeMap<String, String>,
        invalid_default_start: Option<String>,
        invalid_default_due: Option<String>,
    ) -> Self {
        let original = CreateLayerSnapshot {
            default_start,
            default_due,
            templates: templates.clone(),
            invalid_default_start: invalid_default_start.clone(),
            invalid_default_due: invalid_default_due.clone(),
        };
        Self {
            default_start,
            default_due,
            templates,
            invalid_default_start,
            invalid_default_due,
            original,
        }
    }

    pub fn template(&self, issue_type: &str) -> Option<&str> {
        template_entry(&self.templates, issue_type).map(|(_, template)| template.as_str())
    }

    pub fn set_template(&mut self, issue_type: &str, template: Option<String>) {
        let existing = self.templates.keys().find(|name| name.eq_ignore_ascii_case(issue_type)).cloned();
        self.templates
            .retain(|name, _| !name.eq_ignore_ascii_case(issue_type) || existing.as_deref() == Some(name.as_str()));
        match (existing, template) {
            (Some(name), Some(template)) => {
                self.templates.insert(name, template);
            }
            (None, Some(template)) => {
                self.templates.insert(issue_type.to_owned(), template);
            }
            (Some(name), None) => {
                self.templates.remove(&name);
            }
            (None, None) => {}
        }
    }

    pub fn has_any_value(&self) -> bool {
        self.default_start.is_some()
            || self.default_due.is_some()
            || !self.templates.is_empty()
            || self.invalid_default_start.is_some()
            || self.invalid_default_due.is_some()
    }
}

/// The two raw configuration layers. Effective values are obtained through the resolving methods,
/// so saving cannot accidentally copy a value from one file into the other.
#[derive(Clone, Debug, Default)]
pub struct CreateConfig {
    pub shared: CreateLayerConfig,
    pub ledger: Option<CreateLayerConfig>,
}

impl Deref for CreateConfig {
    type Target = CreateLayerConfig;

    fn deref(&self) -> &Self::Target {
        &self.shared
    }
}

impl DerefMut for CreateConfig {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.shared
    }
}

impl CreateConfig {
    pub fn effective_start(&self) -> CreateDateDefault {
        self.resolved_start().0
    }

    pub fn effective_due(&self) -> CreateDateDefault {
        self.resolved_due().0
    }

    pub fn template(&self, issue_type: &str) -> Option<&str> {
        self.resolved_template(issue_type).0.filter(|template| !template.is_empty())
    }

    pub fn set_template(&mut self, issue_type: &str, template: Option<String>) {
        self.shared.set_template(issue_type, template);
    }

    pub fn layer(&self, target: CreateConfigTarget) -> Option<&CreateLayerConfig> {
        match target {
            CreateConfigTarget::Shared => Some(&self.shared),
            CreateConfigTarget::Ledger => self.ledger.as_ref(),
        }
    }

    pub fn layer_mut(&mut self, target: CreateConfigTarget) -> Option<&mut CreateLayerConfig> {
        match target {
            CreateConfigTarget::Shared => Some(&mut self.shared),
            CreateConfigTarget::Ledger => self.ledger.as_mut(),
        }
    }

    pub fn start_source(&self) -> CreateValueSource {
        self.resolved_start().1
    }

    pub fn due_source(&self) -> CreateValueSource {
        self.resolved_due().1
    }

    pub fn template_source(&self, issue_type: &str) -> CreateValueSource {
        self.resolved_template(issue_type).1
    }

    pub fn invalid_ledger_default_start(&self) -> Option<&str> {
        self.ledger.as_ref()?.invalid_default_start.as_deref()
    }

    pub fn invalid_ledger_default_due(&self) -> Option<&str> {
        self.ledger.as_ref()?.invalid_default_due.as_deref()
    }

    fn resolved_start(&self) -> (CreateDateDefault, CreateValueSource) {
        if let Some(value) = self.ledger.as_ref().and_then(|layer| layer.default_start) {
            return (value, CreateValueSource::Ledger);
        }
        self.shared
            .default_start
            .map_or((CreateDateDefault::Today, CreateValueSource::Default), |value| {
                (value, CreateValueSource::Shared)
            })
    }

    fn resolved_due(&self) -> (CreateDateDefault, CreateValueSource) {
        if let Some(value) = self.ledger.as_ref().and_then(|layer| layer.default_due) {
            return (value, CreateValueSource::Ledger);
        }
        self.shared
            .default_due
            .map_or((CreateDateDefault::OffsetDays(7), CreateValueSource::Default), |value| {
                (value, CreateValueSource::Shared)
            })
    }

    fn resolved_template<'a>(&'a self, issue_type: &str) -> (Option<&'a str>, CreateValueSource) {
        if let Some(value) = self.ledger.as_ref().and_then(|layer| layer.template(issue_type)) {
            return (Some(value), CreateValueSource::Ledger);
        }
        self.shared
            .template(issue_type)
            .map_or((None, CreateValueSource::Default), |value| (Some(value), CreateValueSource::Shared))
    }
}

fn template_entry<'a>(templates: &'a BTreeMap<String, String>, issue_type: &str) -> Option<(&'a str, &'a String)> {
    templates
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(issue_type))
        .map(|(name, template)| (name.as_str(), template))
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
    /// `[backup]`, `[snapshot]`, and the ledger layer of `[create]`.
    ledger: bool,
    /// `[tui]`, the shared layer of `[create]`, `[render]` and `[obsidian]`.
    shared: bool,
}

const ALL: Sections = Sections { ledger: true, shared: true };

/// The files of the configuration of `database` and the sections each holds, the ledger's own first.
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

/// The file that holds `[tui]`, `[create]`, `[render]` and `[obsidian]` for `database`: beside a single file,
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
            config.create.shared = loaded.create.shared;
            config.tui = loaded.tui;
            config.render = loaded.render;
            config.obsidian = loaded.obsidian;
        } else if sections.ledger {
            config.create.ledger = Some(loaded.create.shared);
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
    let create_table = table(&document, "create", &path)?;
    let (default_start, invalid_default_start) = create_date_default(create_table, "default_start", &path, true)?;
    let (default_due, invalid_default_due) = create_date_default(create_table, "default_due", &path, false)?;
    let template_table = match create_table.and_then(|table| table.get("templates")) {
        None => None,
        Some(item) => Some(
            item.as_table()
                .ok_or_else(|| AppError::Invalid(format!("invalid {}: create.templates must be a table", path.display())))?,
        ),
    };
    let templates = template_table
        .map(|table| {
            table
                .iter()
                .map(|(name, item)| {
                    let template = item
                        .as_value()
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                        .ok_or_else(|| AppError::Invalid(format!("invalid {}: create.templates.{name} must be a string", path.display())))?;
                    Ok((name.to_owned(), template))
                })
                .collect::<AppResult<BTreeMap<_, _>>>()
        })
        .transpose()?
        .unwrap_or_default();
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
        create: CreateConfig {
            shared: CreateLayerConfig::loaded(default_start, default_due, templates, invalid_default_start, invalid_default_due),
            ledger: None,
        },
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

/// `[transition] set_start_date`: whether moving an issue to an in-progress status sets its start
/// date, and the layer that says so (ledger, then shared, then the default `false`).
///
/// Like the `[sync]` booleans, a value that is absent, unreadable, or not a boolean counts as not
/// set in its file. Only this key is read, so a problem elsewhere in the file cannot stop a transition.
pub fn transition_set_start_date(database: &Path) -> (bool, CreateValueSource) {
    layered_bool(database, "transition", "set_start_date")
}

/// Whether local issue writes maintain the story points of parents.
pub fn points_sum_children(database: &Path) -> (bool, CreateValueSource) {
    layered_bool(database, "points", "sum_children")
}

fn layered_bool(database: &Path, section: &str, key: &str) -> (bool, CreateValueSource) {
    for (path, sections) in files(database).unwrap_or_default() {
        let configured = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| text.parse::<DocumentMut>().ok())
            .and_then(|document| document.get(section).and_then(|table| table.get(key)).and_then(Item::as_bool));
        if let Some(configured) = configured {
            let source = if sections.shared {
                CreateValueSource::Shared
            } else {
                CreateValueSource::Ledger
            };
            return (configured, source);
        }
    }
    (false, CreateValueSource::Default)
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
    let create = if sections.shared {
        Some(&config.create.shared)
    } else if sections.ledger {
        config.create.ledger.as_ref()
    } else {
        None
    };
    if let Some(create) = create {
        save_create_layer(&mut document, create, &path)?;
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

fn create_date_default(table: Option<&Table>, key: &str, path: &Path, start: bool) -> AppResult<(Option<CreateDateDefault>, Option<String>)> {
    let Some(item) = table.and_then(|table| table.get(key)) else {
        return Ok((None, None));
    };
    let text = item
        .as_value()
        .and_then(Value::as_str)
        .ok_or_else(|| AppError::Invalid(format!("invalid {}: create.{key} must be a string", path.display())))?;
    let parsed = if start {
        CreateDateDefault::parse_start(text)
    } else {
        CreateDateDefault::parse_due(text)
    };
    Ok(match parsed {
        Ok(value) => (Some(value), None),
        Err(_) => (None, Some(text.to_owned())),
    })
}

fn save_create_layer(document: &mut DocumentMut, create: &CreateLayerConfig, path: &Path) -> AppResult<()> {
    save_create_date_default(
        document,
        "default_start",
        create.default_start,
        create.invalid_default_start.as_deref(),
        create.original.default_start,
        create.original.invalid_default_start.as_deref(),
        path,
    )?;
    save_create_date_default(
        document,
        "default_due",
        create.default_due,
        create.invalid_default_due.as_deref(),
        create.original.default_due,
        create.original.invalid_default_due.as_deref(),
        path,
    )?;
    save_create_templates(document, &create.templates, &create.original.templates, path)
}

fn save_create_date_default(
    document: &mut DocumentMut,
    key: &str,
    configured: Option<CreateDateDefault>,
    invalid: Option<&str>,
    original: Option<CreateDateDefault>,
    original_invalid: Option<&str>,
    path: &Path,
) -> AppResult<()> {
    if configured == original && invalid == original_invalid {
        return Ok(());
    }
    match configured {
        Some(configured) => replace_preserving_decor(table_key_mut(document, "create", key, path)?, value(configured.as_str())),
        None if invalid.is_none() => {
            if let Some(table) = document.get_mut("create").and_then(Item::as_table_mut) {
                table.remove(key);
            }
        }
        None => {}
    }
    Ok(())
}

fn save_create_templates(
    document: &mut DocumentMut,
    templates: &BTreeMap<String, String>,
    original: &BTreeMap<String, String>,
    path: &Path,
) -> AppResult<()> {
    for name in original.keys().filter(|name| !templates.contains_key(*name)) {
        if let Some(table) = document
            .get_mut("create")
            .and_then(Item::as_table_mut)
            .and_then(|table| table.get_mut("templates"))
            .and_then(Item::as_table_mut)
        {
            table.remove(name);
        }
    }
    for (name, template) in templates {
        if original.get(name) == Some(template) {
            continue;
        }
        replace_preserving_decor(nested_table_key_mut(document, "create", "templates", name, path)?, value(template));
    }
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

pub(crate) const POINT_SUGGEST_MODEL: &str = "sonnet";
pub(crate) const POINT_SUGGEST_TIMEOUT: u32 = 180;

pub(crate) struct PointSuggestSettings {
    pub command: Option<Vec<String>>,
    pub model: String,
    pub guide_file: Option<String>,
    pub guide_heading: Option<String>,
    pub scale: Vec<f64>,
    pub timeout_seconds: u32,
}

pub(crate) fn point_suggest_shared_only(key: &str) -> bool {
    ["command", "guide_file", "guide_heading"]
        .iter()
        .any(|name| name.eq_ignore_ascii_case(key))
}

pub(crate) fn point_suggest_command(item: &Item) -> Option<Vec<String>> {
    item.as_array()
        .and_then(|array| array.iter().map(|value| value.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>())
        .filter(|command| command.first().is_some_and(|name| !name.is_empty()))
}

pub(crate) struct PointSuggestDocument {
    path: PathBuf,
    shared: bool,
    document: DocumentMut,
}

/// Read only the files that can configure point suggestions, from highest to lowest precedence.
pub(crate) fn point_suggest_documents(database: &Path) -> AppResult<Vec<PointSuggestDocument>> {
    files(database)?
        .into_iter()
        .map(|(path, sections)| {
            let document = match std::fs::read_to_string(&path) {
                Ok(text) => parse(&path, &text)?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => DocumentMut::new(),
                Err(error) => return Err(AppError::Invalid(format!("{}: {error}", path.display()))),
            };
            Ok(PointSuggestDocument {
                path,
                shared: sections.shared,
                document,
            })
        })
        .collect()
}

pub(crate) fn point_suggest_item<'a>(
    documents: &'a [PointSuggestDocument],
    key: &str,
    lang: crate::i18n::Lang,
) -> AppResult<Option<(&'a Path, &'a Item)>> {
    for PointSuggestDocument { path, shared, document } in documents {
        let Some(points) = document.get("points") else { continue };
        let points = points
            .as_table_like()
            .ok_or_else(|| AppError::Invalid(crate::i18n::point_suggest_config(lang, path, "points")))?;
        let Some(suggest) = points.get("suggest") else { continue };
        let suggest = suggest
            .as_table_like()
            .ok_or_else(|| AppError::Invalid(crate::i18n::point_suggest_config(lang, path, "points.suggest")))?;
        if let Some((_, item)) = suggest.iter().find(|(name, _)| name.eq_ignore_ascii_case(key)) {
            if !shared && point_suggest_shared_only(key) {
                return Err(AppError::Invalid(crate::i18n::point_suggest_shared_setting(lang, key)));
            }
            return Ok(Some((path, item)));
        }
    }
    Ok(None)
}

fn external_allowed(documents: &[PointSuggestDocument], lang: crate::i18n::Lang) -> AppResult<bool> {
    for local in documents.iter().filter(|document| !document.shared) {
        if let Some(suggest) = local
            .document
            .get("points")
            .and_then(Item::as_table_like)
            .and_then(|points| points.get("suggest"))
            .and_then(Item::as_table_like)
            && let Some((key, _)) = suggest.iter().find(|(key, _)| point_suggest_shared_only(key))
        {
            return Err(AppError::Invalid(crate::i18n::point_suggest_shared_setting(lang, key)));
        }
    }
    if point_suggest_item(documents, "model", lang)
        .is_ok_and(|model| model.and_then(|(_, item)| item.as_str()).is_some_and(|model| model.starts_with('-')))
    {
        return Err(AppError::Invalid(crate::i18n::point_suggest_model_option(lang).to_owned()));
    }
    Ok(match point_suggest_item(documents, "external", lang) {
        Ok(None) => true,
        Ok(Some((_, item))) => item.as_bool() == Some(true),
        Err(_) => false,
    })
}

pub(crate) fn point_suggest_external(database: &Path, lang: crate::i18n::Lang) -> AppResult<bool> {
    match point_suggest_documents(database) {
        Ok(documents) => external_allowed(&documents, lang),
        Err(_) => Ok(false),
    }
}

impl PointSuggestSettings {
    pub(crate) fn load(database: &Path, lang: crate::i18n::Lang) -> AppResult<Option<Self>> {
        let Ok(documents) = point_suggest_documents(database) else {
            return Ok(None);
        };
        if !external_allowed(&documents, lang)? {
            return Ok(None);
        }
        let get = |key| point_suggest_item(&documents, key, lang);
        let invalid = |path: &Path, key| AppError::Invalid(crate::i18n::point_suggest_config(lang, path, key));
        let text = |key| {
            get(key)?
                .map(|(path, item)| {
                    item.as_str()
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                        .ok_or_else(|| invalid(path, key))
                })
                .transpose()
        };
        let command = get("command")?
            .map(|(path, item)| point_suggest_command(item).ok_or_else(|| invalid(path, "command")))
            .transpose()?;
        let model = if command.is_some() {
            POINT_SUGGEST_MODEL.to_owned()
        } else {
            text("model")?.unwrap_or_else(|| POINT_SUGGEST_MODEL.to_owned())
        };
        let scale = get("scale")?
            .map(|(path, item)| {
                item.as_array()
                    .filter(|array| !array.is_empty())
                    .and_then(|array| {
                        array
                            .iter()
                            .map(|value| {
                                value
                                    .as_float()
                                    .or_else(|| value.as_integer().map(|value| value as f64))
                                    .filter(|value| value.is_finite() && *value >= 0.0)
                            })
                            .collect::<Option<Vec<_>>>()
                    })
                    .ok_or_else(|| invalid(path, "scale"))
            })
            .transpose()?
            .unwrap_or_else(|| vec![1.0, 2.0, 3.0, 5.0, 8.0, 13.0]);
        let timeout_seconds = get("timeout_seconds")?
            .map(|(path, item)| {
                item.as_integer()
                    .and_then(|number| u32::try_from(number).ok())
                    .ok_or_else(|| invalid(path, "timeout_seconds"))
            })
            .transpose()?
            .unwrap_or(POINT_SUGGEST_TIMEOUT);
        Ok(Some(Self {
            command,
            model,
            scale,
            timeout_seconds,
            guide_file: text("guide_file")?,
            guide_heading: text("guide_heading")?,
        }))
    }
}
