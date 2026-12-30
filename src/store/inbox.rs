//! Claiming and importing tracked files from a ledger's `inbox/` directory.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::Path;

use crate::error::{AppError, AppResult};
use crate::git::Repo;
use crate::import::record::{CommandDefaults, IgnoredInboxFile, ImportInboxReport, ImportProblem, InboxFileReport, ParsedFile, Position};
use crate::import::{Format, select_format};

use super::Store;
use super::git_sync::{self, SyncLock};

const MAX_BLOB_BYTES: u64 = 10 * 1024 * 1024;
const MAX_PUSH_ATTEMPTS: usize = 3;
/// Test-only: models a second machine that already fetched, then lost the claim race.
const TEST_SKIP_FETCH: &str = "RS_TICKETS_TEST_INBOX_SKIP_FETCH";

#[derive(Clone, Debug)]
struct Entry {
    mode: String,
    oid: String,
    path: String,
}

#[derive(Clone)]
struct Prepared {
    entry: Entry,
    format: Format,
    bytes: Vec<u8>,
    parsed: ParsedFile,
    planned: Vec<crate::import::record::ImportedIssue>,
}

impl Store {
    pub fn import_inbox(&mut self, defaults: &CommandDefaults, dry_run: bool, actor: &str) -> AppResult<ImportInboxReport> {
        let Some(root) = self.ledger_root().map(Path::to_owned) else {
            return Err(crate::commands::not_a_ledger("import inbox"));
        };
        let ledger = super::ledger::read_ledger(&root)?;
        if !crate::git::available() || !Repo::new(&root).is_repository() {
            return Err(AppError::Invalid(format!(
                "ledger {} is not a git repository: import inbox is unavailable",
                crate::output::sanitize_terminal(&ledger.name)
            )));
        }
        if git_sync::remote_of(&root).is_none() {
            return Err(AppError::Invalid(format!(
                "ledger {} has no origin remote: import inbox requires a remote",
                crate::output::sanitize_terminal(&ledger.name)
            )));
        }
        let Some(lock) = SyncLock::acquire(&root)? else {
            return Err(AppError::Invalid(format!(
                "ledger {} is busy: another sync or inbox import holds its lock",
                crate::output::sanitize_terminal(&ledger.name)
            )));
        };
        self.import_inbox_locked(&root, &ledger.name, &lock, defaults, dry_run, actor)
    }

    /// Imports the tracked inbox while the caller holds the ledger's sync lock. The TUI's
    /// import-and-sync process uses this so that importing and the following push cannot race each
    /// other as separate processes.
    pub(crate) fn import_inbox_locked(
        &mut self,
        root: &Path,
        store_name: &str,
        _lock: &SyncLock,
        defaults: &CommandDefaults,
        dry_run: bool,
        actor: &str,
    ) -> AppResult<ImportInboxReport> {
        let skip_fetch = std::env::var_os(TEST_SKIP_FETCH).is_some_and(|value| !value.is_empty() && value != "0");
        let repo = git_sync::prepare_inbox_locked(self, root, skip_fetch)?;
        let (entries, ignored) = list_candidates(&repo)?;
        let mut files = Vec::with_capacity(entries.len());
        let mut dry_run_offsets = BTreeMap::new();
        for entry in entries {
            let offsets = dry_run.then_some(&mut dry_run_offsets);
            match prepare(self, &repo, entry, defaults, offsets) {
                Ok(prepared) if dry_run => files.push(InboxFileReport {
                    path: prepared.entry.path,
                    format: prepared.format.name(),
                    status: "imported".to_owned(),
                    created: prepared.planned,
                    problems: Vec::new(),
                    archive: None,
                }),
                Ok(prepared) => files.push(claim_and_import(self, root, &repo, prepared, defaults, actor)?),
                Err(report) => files.push(*report),
            }
        }
        Ok(ImportInboxReport {
            schema: "rs-tickets.import-inbox/v1",
            store: store_name.to_owned(),
            dry_run,
            files,
            ignored,
        })
    }
}

fn list_candidates(repo: &Repo) -> AppResult<(Vec<Entry>, Vec<IgnoredInboxFile>)> {
    if !repo.succeeds(&["rev-parse", "--verify", "HEAD"])? {
        return Ok((Vec::new(), Vec::new()));
    }
    let output = repo.check_output(&["ls-tree", "-z", "HEAD", "--", "inbox/"])?;
    let mut entries = Vec::<(Vec<u8>, Entry)>::new();
    let mut ignored = Vec::<(Vec<u8>, IgnoredInboxFile)>::new();
    for record in output.stdout.split(|byte| *byte == 0).filter(|record| !record.is_empty()) {
        let Some(tab) = record.iter().position(|byte| *byte == b'\t') else {
            return Err(AppError::Internal("git ls-tree returned an entry without a path".to_owned()));
        };
        let metadata = String::from_utf8_lossy(&record[..tab]);
        let mut fields = metadata.split_whitespace();
        let mode = fields.next().unwrap_or_default().to_owned();
        let object_type = fields.next().unwrap_or_default();
        let oid = fields.next().unwrap_or_default().to_owned();
        let path_bytes = record[tab + 1..].to_vec();
        let path = String::from_utf8_lossy(&path_bytes).into_owned();
        if !path.starts_with("inbox/") || oid.is_empty() {
            continue;
        }
        let name = &path["inbox/".len()..];
        let reason = if std::str::from_utf8(&path_bytes).is_err() {
            Some("non-UTF-8 path")
        } else if object_type == "tree" || mode == "040000" || name.contains('/') {
            Some("subdirectory")
        } else if name.starts_with('.') {
            Some("dotfile")
        } else if name.starts_with('_') {
            Some("underscore")
        } else if mode == "120000" {
            Some("symlink")
        } else if mode == "160000" {
            Some("gitlink")
        } else if !matches!(mode.as_str(), "100644" | "100755") {
            Some("unsupported mode")
        } else if select_format(Path::new(&path), None).is_err() {
            Some("unsupported extension")
        } else {
            None
        };
        if let Some(reason) = reason {
            ignored.push((
                path_bytes,
                IgnoredInboxFile {
                    path,
                    reason: reason.to_owned(),
                },
            ));
        } else {
            entries.push((path_bytes, Entry { mode, oid, path }));
        }
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    ignored.sort_by(|left, right| left.0.cmp(&right.0));
    Ok((
        entries.into_iter().map(|(_, entry)| entry).collect(),
        ignored.into_iter().map(|(_, entry)| entry).collect(),
    ))
}

fn prepare(
    store: &mut Store,
    repo: &Repo,
    entry: Entry,
    defaults: &CommandDefaults,
    dry_run_offsets: Option<&mut BTreeMap<String, i64>>,
) -> Result<Prepared, Box<InboxFileReport>> {
    let format = select_format(Path::new(&entry.path), None).expect("candidate extensions were checked");
    if !matches!(entry.mode.as_str(), "100644" | "100755") {
        return Err(Box::new(invalid(
            &entry.path,
            format,
            format!("tracked file changed to unsafe git mode {}", entry.mode),
        )));
    }
    let size = match repo.check(&["cat-file", "-s", &entry.oid]) {
        Ok(size) => match size.trim().parse::<u64>() {
            Ok(size) => size,
            Err(_) => return Err(Box::new(invalid(&entry.path, format, "git cat-file returned an invalid blob size"))),
        },
        Err(error) => return Err(Box::new(invalid(&entry.path, format, error.to_string()))),
    };
    if size > MAX_BLOB_BYTES {
        return Err(Box::new(invalid(
            &entry.path,
            format,
            format!("too large: {size} bytes exceeds the 10 MiB limit"),
        )));
    }
    let bytes = match repo.check_output(&["cat-file", "blob", &entry.oid]) {
        Ok(output) => output.stdout,
        Err(error) => return Err(Box::new(invalid(&entry.path, format, error.to_string()))),
    };
    let parsed = match crate::import::read_bytes(&bytes, format) {
        Ok(parsed) => parsed,
        Err(error) => return Err(Box::new(invalid(&entry.path, format, error.to_string()))),
    };
    let result = match dry_run_offsets {
        Some(offsets) => store.import_file_dry_run_with_offsets(&parsed, defaults, entry.path.clone(), format.name(), offsets),
        None => store.import_file(&parsed, defaults, entry.path.clone(), format.name(), true, "inbox validation"),
    };
    let planned = match result {
        Ok(report) => report.created,
        Err(AppError::ImportProblems(problems)) => {
            return Err(Box::new(InboxFileReport {
                path: entry.path,
                format: format.name(),
                status: "invalid".to_owned(),
                created: Vec::new(),
                problems,
                archive: None,
            }));
        }
        Err(error) => return Err(Box::new(invalid(&entry.path, format, error.to_string()))),
    };
    Ok(Prepared {
        entry,
        format,
        bytes,
        parsed,
        planned,
    })
}

fn claim_and_import(
    store: &mut Store,
    root: &Path,
    repo: &Repo,
    mut prepared: Prepared,
    defaults: &CommandDefaults,
    actor: &str,
) -> AppResult<InboxFileReport> {
    for attempt in 1..=MAX_PUSH_ATTEMPTS {
        let archive_path = match archive_blob(root, &prepared.entry.path, &prepared.bytes) {
            Ok(path) => path,
            Err(error) => return Ok(invalid(&prepared.entry.path, prepared.format, error.to_string())),
        };
        let archive = Some(archive_path);
        let claim = match claim_path(repo, &prepared.entry.path) {
            Ok(claim) => claim,
            Err(error) => {
                return Ok(git_failure_report(&prepared.entry.path, prepared.format, archive, error.to_string()));
            }
        };
        match repo.run(&["push", "-q", "origin", "HEAD:refs/heads/main"])? {
            Ok(_) => {
                return Ok(
                    match store.import_file(
                        &prepared.parsed,
                        defaults,
                        prepared.entry.path.clone(),
                        prepared.format.name(),
                        false,
                        actor,
                    ) {
                        Ok(report) => InboxFileReport {
                            path: prepared.entry.path,
                            format: prepared.format.name(),
                            status: "imported".to_owned(),
                            created: report.created,
                            problems: Vec::new(),
                            archive,
                        },
                        Err(error) => InboxFileReport {
                            path: prepared.entry.path,
                            format: prepared.format.name(),
                            status: "failed_after_claim".to_owned(),
                            created: Vec::new(),
                            problems: problems_from_error(error),
                            archive,
                        },
                    },
                );
            }
            Err(failure) => {
                undo_claim(repo, &claim)?;
                if !git_sync::lost_race(&failure) {
                    return Ok(git_failure_report(&prepared.entry.path, prepared.format, archive, failure.message()));
                }
                git_sync::fetch_merge_catch_up(store, repo)?;
                let Some(entry) = find_entry(repo, &prepared.entry.path)? else {
                    return Ok(InboxFileReport {
                        path: prepared.entry.path,
                        format: prepared.format.name(),
                        status: "claimed_elsewhere".to_owned(),
                        created: Vec::new(),
                        problems: Vec::new(),
                        archive,
                    });
                };
                if attempt == MAX_PUSH_ATTEMPTS {
                    return Ok(git_failure_report(
                        &prepared.entry.path,
                        prepared.format,
                        archive,
                        format!("push was rejected {MAX_PUSH_ATTEMPTS} times: {}", failure.message()),
                    ));
                }
                prepared = match prepare(store, repo, entry, defaults, None) {
                    Ok(prepared) => prepared,
                    Err(report) => return Ok(*report),
                };
            }
        }
    }
    unreachable!("the bounded claim loop always returns")
}

fn claim_path(repo: &Repo, path: &str) -> AppResult<String> {
    repo.check(&["rm", "-q", "--", path])?;
    let message = format!("import inbox: {}", path.strip_prefix("inbox/").unwrap_or(path));
    if let Err(error) = repo.check(&["commit", "-q", "--no-verify", "-m", &message, "--", path]) {
        let _ = repo.check(&["reset", "-q", "HEAD", "--", path]);
        let _ = repo.check(&["checkout", "-q", "--", path]);
        return Err(error);
    }
    Ok(repo.check(&["rev-parse", "HEAD"])?.trim().to_owned())
}

fn undo_claim(repo: &Repo, claim: &str) -> AppResult<()> {
    let head = repo.check(&["rev-parse", "HEAD"])?;
    if head.trim() == claim {
        let parent = repo.commit_id(&format!("{claim}^"))?;
        repo.check_ledger_tree(&parent)?;
        repo.check(&["reset", "-q", "--keep", &parent])?;
    } else {
        repo.check(&["revert", "--no-edit", claim])?;
    }
    Ok(())
}

fn find_entry(repo: &Repo, path: &str) -> AppResult<Option<Entry>> {
    if !repo.succeeds(&["rev-parse", "--verify", "HEAD"])? {
        return Ok(None);
    }
    let output = repo.check_output(&["ls-tree", "-z", "HEAD", "--", path])?;
    let Some(record) = output.stdout.split(|byte| *byte == 0).find(|record| !record.is_empty()) else {
        return Ok(None);
    };
    let Some(tab) = record.iter().position(|byte| *byte == b'\t') else {
        return Err(AppError::Internal("git ls-tree returned an entry without a path".to_owned()));
    };
    let metadata = String::from_utf8_lossy(&record[..tab]);
    let mut fields = metadata.split_whitespace();
    let mode = fields.next().unwrap_or_default().to_owned();
    let _object_type = fields.next();
    let oid = fields.next().unwrap_or_default().to_owned();
    let found = String::from_utf8_lossy(&record[tab + 1..]).into_owned();
    Ok((found == path && !oid.is_empty()).then_some(Entry { mode, oid, path: found }))
}

fn archive_blob(root: &Path, source: &str, bytes: &[u8]) -> AppResult<String> {
    let name = source.strip_prefix("inbox/").unwrap_or(source);
    let stamp = crate::clock::now()?.strftime("%Y%m%dT%H%M%SZ");
    let relative = format!("local/inbox-archive/{stamp}-{name}");
    let path = root.join(&relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(mut file) => {
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && fs::read(&path)? == bytes => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(AppError::Invalid(format!(
                "archive {} already exists with different contents",
                path.display()
            )));
        }
        Err(error) => return Err(error.into()),
    }
    Ok(relative)
}

fn invalid(path: &str, format: Format, message: impl Into<String>) -> InboxFileReport {
    InboxFileReport {
        path: path.to_owned(),
        format: format.name(),
        status: "invalid".to_owned(),
        created: Vec::new(),
        problems: vec![ImportProblem {
            position: Position::Named("input".to_owned()),
            field: String::new(),
            message: message.into(),
        }],
        archive: None,
    }
}

fn git_failure_report(path: &str, format: Format, archive: Option<String>, message: impl Into<String>) -> InboxFileReport {
    InboxFileReport {
        path: path.to_owned(),
        format: format.name(),
        status: "push_failed".to_owned(),
        created: Vec::new(),
        problems: vec![ImportProblem {
            position: Position::Named("push".to_owned()),
            field: String::new(),
            message: message.into(),
        }],
        archive,
    }
}

fn problems_from_error(error: AppError) -> Vec<ImportProblem> {
    match error {
        AppError::ImportProblems(problems) => problems,
        error => vec![ImportProblem {
            position: Position::Named("create".to_owned()),
            field: String::new(),
            message: error.to_string(),
        }],
    }
}
