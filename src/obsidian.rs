//! Obsidian description links, vault reverse lookup, and opener integration.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Serialize;

use crate::config::ObsidianConfig;
use crate::error::{AppError, AppResult};
use crate::markdown::notes::{extract_openable_note_links, percent_encode};
use crate::store::{LedgerNames, Store};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteSource {
    Description,
    Frontmatter,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct IssueNote {
    pub label: String,
    pub path: String,
    pub uri: Option<String>,
    pub source: NoteSource,
}

#[derive(Debug, Serialize)]
pub struct IssueNotes {
    pub key: String,
    pub notes: Vec<IssueNote>,
}

pub fn notes_for_issue(store: &Store, config: &ObsidianConfig, key: &str) -> AppResult<Vec<IssueNote>> {
    let key = store.resolve_issue_key(key)?;
    Ok(all_notes(store, config)?.remove(&key).unwrap_or_default())
}

pub fn description_notes_for_issue(store: &Store, config: &ObsidianConfig, key: &str) -> AppResult<(String, Vec<IssueNote>)> {
    let key = store.resolve_issue_key(key)?;
    let detail = store.issue(&key, false, false)?;
    Ok((key, description_notes(&detail.description, config)))
}

pub fn all_notes(store: &Store, config: &ObsidianConfig) -> AppResult<HashMap<String, Vec<IssueNote>>> {
    let mut result = HashMap::new();
    for (key, description) in store.issue_descriptions()? {
        result.insert(key, description_notes(&description, config));
    }

    let Some(vault) = config.vault_path.as_deref().map(expand_tilde) else {
        return Ok(result);
    };
    if !vault.is_dir() {
        return Ok(result);
    }
    let vault_name = config
        .vault_name
        .clone()
        .filter(|name| !name.is_empty())
        .or_else(|| vault.file_name().map(|name| name.to_string_lossy().into_owned()));
    let mut paths = Vec::new();
    walk_markdown(&vault, &config.exclude, &mut paths)?;
    paths.sort();
    let issue_keys = store.issue_key_alias_map()?;
    for path in paths {
        let relative = path.strip_prefix(&vault).unwrap_or(&path);
        let without_extension = relative.with_extension("");
        let note_path = slash_path(&without_extension);
        let uri = vault_name.as_deref().map(|name| {
            format!(
                "obsidian://open?vault={}&file={}",
                percent_encode(name, false),
                percent_encode(&note_path, true)
            )
        });
        let matched_keys = frontmatter_issue_keys(&path, &config.frontmatter_keys)?
            .into_iter()
            .filter_map(|candidate| own_key(store.names(), &candidate))
            .filter_map(|candidate| issue_keys.get(&candidate).cloned())
            .collect::<BTreeSet<_>>();
        for issue_key in matched_keys {
            let notes = result.entry(issue_key).or_default();
            if notes
                .iter()
                .any(|note| normalized_note_path(&note.path) == normalized_note_path(&note_path))
            {
                continue;
            }
            notes.push(IssueNote {
                label: note_label(&note_path),
                path: note_path.clone(),
                uri: uri.clone(),
                source: NoteSource::Frontmatter,
            });
        }
    }
    Ok(result)
}

/// The key of this store that a frontmatter value names (05 §9.5): `work:TASK-12` names TASK-12 of
/// ledger work; a key without a ledger name (`TASK-12`) is an issue of the default ledger, or of the
/// single file when there is no default. `None` when the value names another store's issue.
pub fn own_key(names: &LedgerNames, value: &str) -> Option<String> {
    match value.split_once(':') {
        Some((ledger, key)) => (names.store.as_deref() == Some(ledger) && !key.is_empty()).then(|| key.to_owned()),
        None => names.takes_bare_keys().then(|| value.to_owned()),
    }
}

fn description_notes(description: &str, config: &ObsidianConfig) -> Vec<IssueNote> {
    extract_openable_note_links(description, config.vault_name.as_deref())
        .into_iter()
        .map(|link| IssueNote {
            label: note_label(&link.label),
            path: link.label,
            uri: link.uri,
            source: NoteSource::Description,
        })
        .collect()
}

pub fn issue_notes(store: &Store, config: &ObsidianConfig, key: &str) -> AppResult<IssueNotes> {
    let key = store.resolve_issue_key(key)?;
    let notes = notes_for_issue(store, config, &key)?;
    Ok(IssueNotes { key, notes })
}

/// Accepts only `obsidian://` URIs with no whitespace, control characters or quotes, so the
/// value handed to the opener can neither smuggle extra arguments nor start with an option.
pub fn validate_uri(uri: &str) -> AppResult<()> {
    let safe = uri.starts_with("obsidian://")
        && !uri
            .chars()
            .any(|character| character.is_whitespace() || character.is_control() || "\"'`".contains(character));
    if safe {
        Ok(())
    } else {
        Err(AppError::Invalid(format!(
            "refusing to open a note URI that is not a plain obsidian:// URI: {uri:?}"
        )))
    }
}

pub fn open_uri(uri: &str, configured_opener: Option<&str>) -> AppResult<()> {
    validate_uri(uri)?;
    let environment = std::env::var("RS_TICKETS_OPENER").ok();
    let configured = environment.as_deref().or(configured_opener).filter(|value| !value.trim().is_empty());
    let (program, arguments): (&str, Vec<&str>) = if let Some(command) = configured {
        let mut words = command.split_whitespace();
        let program = words.next().ok_or_else(|| AppError::Invalid("empty Obsidian opener".to_owned()))?;
        (program, words.collect())
    } else if cfg!(target_os = "macos") {
        ("open", Vec::new())
    } else if cfg!(target_os = "windows") {
        // No shell: `cmd /C start` would treat `&` in the URI as a command separator.
        ("explorer", Vec::new())
    } else {
        ("xdg-open", Vec::new())
    };
    Command::new(program)
        .args(arguments)
        .arg(uri)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

pub fn expand_tilde(value: &str) -> PathBuf {
    if value == "~" || value.starts_with("~/") || value.starts_with("~\\") {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        if let Some(home) = home {
            return PathBuf::from(home).join(value.trim_start_matches('~').trim_start_matches(['/', '\\']));
        }
    }
    PathBuf::from(value)
}

fn walk_markdown(directory: &Path, exclude: &[String], output: &mut Vec<PathBuf>) -> AppResult<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            let name = entry.file_name();
            let hidden = name.to_string_lossy().starts_with('.');
            if !hidden && !exclude.iter().any(|excluded| name == std::ffi::OsStr::new(excluded)) {
                walk_markdown(&path, exclude, output)?;
            }
        } else if metadata.is_file() && path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("md")) {
            output.push(path);
        }
    }
    Ok(())
}

fn frontmatter_issue_keys(path: &Path, keys: &[String]) -> AppResult<Vec<String>> {
    let mut lines = BufReader::new(File::open(path)?).lines().take(200);
    if lines.next().transpose()?.as_deref() != Some("---") {
        return Ok(Vec::new());
    }
    let mut active = false;
    let mut candidates = Vec::new();
    for line in lines {
        let line = line?;
        if line.trim() == "---" {
            break;
        }
        let trimmed = line.trim();
        let values = if line.starts_with(char::is_whitespace) {
            if active { trimmed.strip_prefix('-').map(str::trim) } else { None }
        } else if let Some((name, value)) = trimmed.split_once(':') {
            active = keys.iter().any(|key| key == name.trim());
            active.then_some(value.trim()).filter(|value| !value.is_empty())
        } else {
            active = false;
            None
        };
        if let Some(values) = values {
            candidates.extend(yaml_values(values).into_iter().map(ToOwned::to_owned));
        }
    }
    Ok(candidates)
}

fn yaml_values(value: &str) -> Vec<&str> {
    value
        .trim_matches(['[', ']'])
        .split(',')
        .map(|item| item.trim().trim_matches(['\'', '\"']))
        .filter(|item| !item.is_empty())
        .collect()
}

fn slash_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn normalized_note_path(path: &str) -> String {
    path.trim_end_matches(".md").replace('\\', "/")
}

fn note_label(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).trim_end_matches(".md").to_owned()
}
