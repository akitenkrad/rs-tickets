//! Several ledgers (05 §9): `store list` / `default` / `remove` / `which`, keys with a ledger name
//! (`work:TASK-12`), and `list` / `stats` / `pick --all-stores`.

use serde::Serialize;

use crate::cli::{Command, PointRulesCommand, PointsCommand, RecurCommand, SprintCommand};
use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::output;
use crate::store::query::{ListView, PickView, StatsView, merge_lists, merge_picks};
use crate::store::selection::{self, Selection};
use crate::store::{Store, git_sync, ledger, paths};

// --- keys with a ledger name ------------------------------------------------------------------

/// Strips the ledger names from the issue keys of `command` (`work:TASK-12` → `TASK-12`) and
/// returns the ledger they name. Keys of two ledgers in one command are refused: links and
/// parents across ledgers are not supported (05 §9.3, Q3). A key without a name is then looked up
/// in the named ledger.
pub fn take_ledger_names(command: &mut Command) -> AppResult<Option<String>> {
    let mut keys: Vec<&mut String> = Vec::new();
    match command {
        Command::Create(arguments) => keys.extend(arguments.parent.as_mut()),
        Command::Show { key, .. }
        | Command::Transitions { key }
        | Command::Transition { key, .. }
        | Command::Notes { key }
        | Command::Open { key, .. } => keys.push(key),
        Command::Duplicate(arguments) => {
            keys.push(&mut arguments.key);
            keys.extend(arguments.parent.as_mut());
        }
        Command::Edit(arguments) => {
            keys.push(&mut arguments.key);
            keys.extend(arguments.parent.as_mut());
        }
        Command::Comment(arguments) => keys.push(&mut arguments.key),
        Command::Link(arguments) | Command::Unlink(arguments) => {
            keys.push(&mut arguments.key);
            keys.push(&mut arguments.other);
        }
        Command::Sprint(arguments) => match &mut arguments.command {
            SprintCommand::Add { keys: issues, .. } | SprintCommand::Remove { keys: issues } => keys.extend(issues.iter_mut()),
            SprintCommand::Start { id, linked: false }
            | SprintCommand::Complete { id, linked: false, .. }
            | SprintCommand::Delete { id, linked: false, .. }
            | SprintCommand::Edit(crate::cli::SprintEditArgs { id, linked: false, .. }) => keys.push(id),
            _ => {}
        },
        Command::Points(arguments) => match &mut arguments.command {
            PointsCommand::Rules {
                command: Some(PointRulesCommand::Add { parent, .. }),
            } => keys.extend(parent.as_mut()),
            PointsCommand::Recalc { keys: parents, .. } => keys.extend(parents.iter_mut()),
            PointsCommand::Suggest(args) => keys.extend(args.keys.iter_mut()),
            _ => {}
        },
        Command::Recur(arguments) => match &mut arguments.command {
            RecurCommand::Add(arguments) => keys.extend(arguments.parent.as_mut()),
            RecurCommand::Edit(arguments) => keys.extend(arguments.parent.as_mut()),
            _ => {}
        },
        _ => {}
    }
    let mut found: Option<String> = None;
    for key in keys {
        let (name, rest) = selection::split_key(key)?;
        let Some(name) = name else {
            continue;
        };
        match &found {
            Some(other) if other != name => {
                return Err(AppError::Invalid(format!(
                    "keys of two ledgers ({other}, {name}) in one command: links and parents across ledgers are not supported"
                )));
            }
            _ => found = Some(name.to_owned()),
        }
        let rest = rest.to_owned();
        *key = rest;
    }
    Ok(found)
}

// --- store list / default / remove / which ----------------------------------------------------

#[derive(Serialize)]
struct StoreListEntry {
    name: String,
    path: String,
    default: bool,
    current: bool,
    remote: Option<String>,
}

#[derive(Serialize)]
struct StoreList {
    schema: &'static str,
    stores: Vec<StoreListEntry>,
    current: Option<Selection>,
    error: Option<String>,
}

/// `store list`: the registered ledgers, the current one marked, and how it was chosen. When the
/// current ledger cannot be chosen (a name that is not registered, a broken `.rs-tickets.toml`),
/// the list is still shown, with the reason.
pub fn store_list(current: AppResult<Selection>, json: bool, lang: Lang) -> AppResult<String> {
    let registry = ledger::read_registry()?;
    let (current, error) = match current {
        Ok(selection) => (Some(selection), None),
        Err(error) => (None, Some(error.to_string())),
    };
    let current_name = current.as_ref().and_then(|selection| selection.store.clone());
    let stores = registry
        .stores
        .iter()
        .map(|entry| StoreListEntry {
            name: entry.name.clone(),
            path: entry.path.display().to_string(),
            default: registry.default.as_deref() == Some(entry.name.as_str()),
            current: current_name.as_deref() == Some(entry.name.as_str()),
            remote: git_sync::remote_of(&entry.path),
        })
        .collect::<Vec<_>>();
    if json {
        return output::json_line(&StoreList {
            schema: "rs-tickets.store-list/v1",
            stores,
            current,
            error,
        });
    }
    let mut lines = Vec::new();
    if stores.is_empty() {
        lines.push(i18n::store_list_empty(lang).to_owned());
    }
    let width = stores.iter().map(|entry| entry.name.len()).max().unwrap_or(0);
    for entry in &stores {
        let mut line = format!("{} {:<width$}  {}", if entry.current { '*' } else { ' ' }, entry.name, entry.path);
        if entry.default {
            line.push_str(&format!("  ({})", i18n::store_default_word(lang)));
        }
        if let Some(remote) = &entry.remote {
            line.push_str(&format!("  {remote}"));
        }
        lines.push(line);
    }
    lines.push(i18n::store_list_current(
        lang,
        current.as_ref().ok_or(error.as_deref().unwrap_or_default()),
    ));
    Ok(lines.join("\n"))
}

#[derive(Serialize)]
struct DefaultChanged {
    schema: &'static str,
    default: String,
    file: String,
}

/// `store default <name>`.
pub fn store_default(name: &str, json: bool, lang: Lang) -> AppResult<String> {
    let registry = ledger::set_default(name)?;
    if json {
        output::json_line(&DefaultChanged {
            schema: "rs-tickets.store-default/v1",
            default: name.to_owned(),
            file: registry.file.display().to_string(),
        })
    } else {
        Ok(i18n::store_default_set(lang, name))
    }
}

#[derive(Serialize)]
struct Removed {
    schema: &'static str,
    name: String,
    path: String,
    was_default: bool,
    directory_kept: bool,
}

/// `store remove <name>`: only the registration goes.
pub fn store_remove(name: &str, json: bool, lang: Lang) -> AppResult<String> {
    let (path, was_default) = ledger::unregister(name)?;
    let path = path.display().to_string();
    if json {
        output::json_line(&Removed {
            schema: "rs-tickets.store-remove/v1",
            name: name.to_owned(),
            path,
            was_default,
            directory_kept: true,
        })
    } else {
        Ok(i18n::store_removed(lang, name, &path, was_default))
    }
}

/// `store which`. Nothing is opened or created.
pub fn store_which(selection: &Selection, json: bool, lang: Lang) -> AppResult<String> {
    if json {
        output::json_line(selection)
    } else {
        Ok(i18n::store_which(lang, selection))
    }
}

// --- --all-stores --------------------------------------------------------------------------------

/// Whether the command is a `list`, `stats` or `pick` with `--all-stores`.
pub fn wants_all_stores(command: &Command) -> bool {
    match command {
        Command::List(arguments) => arguments.all_stores,
        Command::Stats(arguments) => arguments.all_stores,
        Command::Pick(arguments) => arguments.all_stores,
        _ => false,
    }
}

/// An item of a ledger, with the ledger's name added to its JSON (`null` for the single file).
#[derive(Serialize)]
struct InStore<'a, T: Serialize> {
    #[serde(flatten)]
    item: &'a T,
    store: Option<&'a str>,
}

#[derive(Serialize)]
struct AllList<'a> {
    schema: &'static str,
    query: &'a str,
    total: i64,
    issues: Vec<InStore<'a, crate::store::query::ListIssue>>,
}

#[derive(Serialize)]
struct AllPick<'a> {
    schema: &'static str,
    issues: Vec<InStore<'a, crate::store::query::PickIssue>>,
}

#[derive(Serialize)]
struct AllStats<'a> {
    schema: &'static str,
    stores: Vec<InStore<'a, StatsView>>,
    total: StatsView,
}

/// Opens every registered ledger. One that cannot be opened is skipped with one warning line.
/// With no ledger registered, the single file (`RS_TICKETS_DB` or the data directory's).
fn open_all(lang: Lang) -> AppResult<Vec<(Option<String>, Store)>> {
    let registry = ledger::read_registry()?;
    if registry.stores.is_empty() {
        return Ok(vec![(None, Store::open(&paths::database_path(None)?)?)]);
    }
    let mut opened = Vec::new();
    for entry in registry.stores {
        // Store::open would create a database where the ledger is missing.
        let result = if entry.path.join(ledger::LEDGER_FILE).is_file() {
            Store::open(&ledger::database_of(&entry.path))
        } else {
            Err(AppError::NotFound(format!("ledger directory {}", entry.path.display())))
        };
        match result {
            Ok(store) => opened.push((Some(entry.name), store)),
            Err(error) => output::human_stderr(&i18n::all_stores_skipped(lang, &entry.name, &error.to_string())),
        }
    }
    Ok(opened)
}

fn qualified(store: Option<&str>, key: &str) -> String {
    store.map_or_else(|| key.to_owned(), |store| format!("{store}:{key}"))
}

/// `list` / `stats` / `pick --all-stores` (05 §9.4): every ledger is read and the answers merged;
/// order and limits apply after merging.
pub fn all_stores(command: &Command, json: bool, lang: Lang) -> AppResult<String> {
    let stores = open_all(lang)?;
    match command {
        Command::List(arguments) => {
            let mut total = 0;
            let mut lists = Vec::new();
            for (name, store) in &stores {
                let view = store.list_issues(&arguments.jql, None, arguments.include_archived)?;
                total += view.total;
                lists.push((name.clone(), view.issues));
            }
            let mut merged = merge_lists(&arguments.jql, lists)?;
            if let Some(limit) = arguments.limit {
                merged.truncate(limit);
            }
            if json {
                return output::json_line(&AllList {
                    schema: "rs-tickets.list/v1",
                    query: &arguments.jql,
                    total,
                    issues: merged
                        .iter()
                        .map(|(store, issue)| InStore {
                            item: issue,
                            store: store.as_deref(),
                        })
                        .collect(),
                });
            }
            let view = ListView {
                schema: "rs-tickets.list/v1",
                query: arguments.jql.clone(),
                total,
                issues: merged
                    .into_iter()
                    .map(|(store, mut issue)| {
                        issue.key = qualified(store.as_deref(), &issue.key);
                        issue
                    })
                    .collect(),
            };
            Ok(output::list(&view, lang))
        }
        Command::Stats(arguments) => {
            let mut per_store = Vec::new();
            for (name, store) in &stores {
                per_store.push((name.clone(), store.issue_stats(&arguments.jql)?));
            }
            let mut total = StatsView {
                schema: "rs-tickets.stats/v1",
                by_category: Default::default(),
                pinned_open: 0,
                due_open: 0,
            };
            for (_, stats) in &per_store {
                total.by_category.new += stats.by_category.new;
                total.by_category.indeterminate += stats.by_category.indeterminate;
                total.by_category.done += stats.by_category.done;
                total.pinned_open += stats.pinned_open;
                total.due_open += stats.due_open;
            }
            if json {
                return output::json_line(&AllStats {
                    schema: "rs-tickets.stats-all-stores/v1",
                    stores: per_store
                        .iter()
                        .map(|(store, stats)| InStore {
                            item: stats,
                            store: store.as_deref(),
                        })
                        .collect(),
                    total,
                });
            }
            let mut blocks = per_store
                .iter()
                .map(|(store, stats)| format!("[{}]\n{}", store.as_deref().unwrap_or("-"), output::stats(stats, lang)))
                .collect::<Vec<_>>();
            blocks.push(format!("[{}]\n{}", i18n::all_stores_total(lang), output::stats(&total, lang)));
            Ok(blocks.join("\n\n"))
        }
        Command::Pick(arguments) => {
            let mut lists = Vec::new();
            for (name, store) in &stores {
                lists.push((name.clone(), store.pick_issues(&arguments.text, arguments.limit)?.issues));
            }
            let mut merged = merge_picks(lists);
            merged.truncate(arguments.limit);
            if json {
                return output::json_line(&AllPick {
                    schema: "rs-tickets.pick/v1",
                    issues: merged
                        .iter()
                        .map(|(store, issue)| InStore {
                            item: issue,
                            store: store.as_deref(),
                        })
                        .collect(),
                });
            }
            let view = PickView {
                schema: "rs-tickets.pick/v1",
                issues: merged
                    .into_iter()
                    .map(|(store, mut issue)| {
                        issue.key = qualified(store.as_deref(), &issue.key);
                        issue
                    })
                    .collect(),
            };
            Ok(output::pick(&view, lang))
        }
        _ => Err(AppError::Internal("--all-stores is only for list, stats and pick".to_owned())),
    }
}
