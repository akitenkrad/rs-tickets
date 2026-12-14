//! Operation-log sinks used by command writers and tests.
//!
//! The log is JSON Lines. Every command group starts with an operation that carries a `cmd`
//! header whose `n` is the number of operations in the group; a group is complete only when all
//! `n` lines are present. A crash can leave a fragment without a trailing `\n` or a group with
//! fewer than `n` lines at the end of the file. Writers cut such a tail off (keeping the bytes in
//! `<log>.torn-<time>`) before they append; readers ignore it.

use std::fs::{File, OpenOptions};
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::error::{AppError, AppResult};

use super::Op;

pub trait OpSink: Send {
    /// Appends one complete command group with a single write and makes it durable.
    fn append_group(&mut self, operations: &[Op]) -> AppResult<()>;

    /// Returns the last complete group of the log (ignoring a torn tail), or an empty vector when
    /// the log is empty or does not exist. Never creates or modifies the log.
    fn last_group(&mut self) -> AppResult<Vec<Op>> {
        Ok(Vec::new())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoopSink;

impl OpSink for NoopSink {
    fn append_group(&mut self, _operations: &[Op]) -> AppResult<()> {
        Ok(())
    }
}

/// Operation log in a file. The file is opened for every group and never kept open, so it is not
/// created by commands that only read, and long-running processes such as the TUI follow renames.
#[derive(Debug)]
pub struct FileSink {
    path: PathBuf,
}

impl FileSink {
    pub fn open(path: &Path) -> AppResult<Self> {
        Ok(Self { path: path.to_owned() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl OpSink for FileSink {
    fn append_group(&mut self, operations: &[Op]) -> AppResult<()> {
        if operations.is_empty() {
            return Ok(());
        }
        validate_group(operations)?;
        let parent = self.path.parent().filter(|parent| !parent.as_os_str().is_empty());
        if let Some(parent) = parent {
            std::fs::create_dir_all(parent)?;
        }
        let existed = self.path.exists();
        let mut file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&self.path)?;
        if !existed {
            file.sync_all()?;
            sync_directory(parent.unwrap_or_else(|| Path::new(".")))?;
        }
        repair_tail(&mut file, &self.path)?;
        let mut bytes = Vec::new();
        for operation in operations {
            bytes.extend_from_slice(operation.to_json_line().as_bytes());
        }
        file.seek(SeekFrom::End(0))?;
        file.write_all(&bytes)?;
        file.flush()?;
        file.sync_data()?;
        Ok(())
    }

    fn last_group(&mut self) -> AppResult<Vec<Op>> {
        let mut file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let len = file.metadata()?.len();
        Ok(scan_tail(&mut file, &self.path, len)?.1)
    }
}

/// Reads every complete group of an operation log, in log order. A torn tail (a fragment without
/// `\n` or a last group with fewer than `n` operations) is ignored, not repaired.
pub fn read_log(path: &Path) -> AppResult<Vec<Vec<Op>>> {
    Ok(read_log_from(path, 0)?.0)
}

/// Reads the complete groups of an operation log that start at or after byte `start`, which must
/// be the end of a complete group (or 0). Returns them with the byte offset just after the last
/// complete group, where the next read can start. A torn tail is ignored, not repaired.
pub fn read_log_from(path: &Path, start: u64) -> AppResult<(Vec<Vec<Op>>, u64)> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if start >= len {
        return Ok((Vec::new(), start.min(len)));
    }
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let complete = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |index| index + 1);
    let mut groups = Vec::new();
    let mut current: Vec<Op> = Vec::new();
    let mut expected = 0_usize;
    let mut offset = start as usize;
    let mut end = start;
    for line in bytes[..complete].split_inclusive(|byte| *byte == b'\n') {
        let operation = parse_line(path, offset as u64, line)?;
        offset += line.len();
        match &operation.cmd {
            Some(header) => {
                if !current.is_empty() {
                    return Err(invalid_log(path, offset as u64, "a command group ended before all of its operations"));
                }
                if header.n == 0 {
                    return Err(invalid_log(path, offset as u64, "a command header declares zero operations"));
                }
                expected = header.n;
            }
            None if current.is_empty() => {
                return Err(invalid_log(
                    path,
                    offset as u64,
                    "an operation is outside any command group (missing cmd header)",
                ));
            }
            None => {}
        }
        current.push(operation);
        if current.len() == expected {
            groups.push(std::mem::take(&mut current));
            end = offset as u64;
        }
    }
    Ok((groups, end))
}

/// The replica of the first complete line of an operation log (the writer of its first group), or
/// `None` when the log does not exist or has no complete line yet.
pub fn first_replica(path: &Path) -> AppResult<Option<super::ReplicaId>> {
    use std::io::BufRead as _;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut line = Vec::new();
    std::io::BufReader::new(file).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Ok(None);
    }
    Ok(Some(parse_line(path, 0, &line)?.replica))
}

/// Operation log of a ledger (05 §3.1): every replica appends only to its own directory
/// `ops/<replica>/`, one file per month (`YYYY-MM.jsonl`, the UTC month of the write, from
/// [`crate::clock::now`]). Only the latest file of the replica's own directory is ever repaired.
#[derive(Debug)]
pub struct LedgerSink {
    ops: PathBuf,
    written: Arc<Mutex<Vec<LedgerWrite>>>,
}

/// A group a [`LedgerSink`] appended: the files it touched (the log file, and `replica.toml` when
/// it was created for this write) and the command summary, for the local git commit (05 §3.2).
#[derive(Clone, Debug)]
pub struct LedgerWrite {
    pub replica: super::ReplicaId,
    pub files: Vec<PathBuf>,
    pub summary: String,
}

/// The file in a replica directory that tells other machines who the replica is (display only).
pub const REPLICA_INFO_FILE: &str = "replica.toml";

impl LedgerSink {
    /// `ops` is the ledger's `ops/` directory.
    pub fn new(ops: &Path) -> Self {
        Self {
            ops: ops.to_owned(),
            written: Arc::default(),
        }
    }

    /// The groups this sink has appended and nobody has taken yet.
    pub fn written(&self) -> Arc<Mutex<Vec<LedgerWrite>>> {
        Arc::clone(&self.written)
    }

    /// The file a write by `replica` goes to now.
    pub fn current_file(&self, replica: super::ReplicaId) -> AppResult<PathBuf> {
        let month = crate::clock::now()?.strftime("%Y-%m").to_string();
        Ok(self.ops.join(replica.to_string()).join(format!("{month}.jsonl")))
    }
}

impl OpSink for LedgerSink {
    fn append_group(&mut self, operations: &[Op]) -> AppResult<()> {
        let Some(first) = operations.first() else { return Ok(()) };
        let target = self.current_file(first.replica)?;
        // A new month starts a new file: repair the tail of the previous latest file first, so
        // that a torn group there is moved aside before the directory moves on.
        if !target.exists()
            && let Some(latest) = latest_file(target.parent().unwrap_or(&self.ops))?
            && latest != target
            && latest.exists()
        {
            let mut file = OpenOptions::new().read(true).write(true).open(&latest)?;
            repair_tail(&mut file, &latest)?;
        }
        let directory = target.parent().unwrap_or(&self.ops).to_owned();
        let mut files = Vec::new();
        if write_replica_info(&directory, first.replica)? {
            files.push(directory.join(REPLICA_INFO_FILE));
        }
        FileSink::open(&target)?.append_group(operations)?;
        files.push(target);
        let summary = first.cmd.as_ref().map(|header| header.summary.clone()).unwrap_or_default();
        if let Ok(mut written) = self.written.lock() {
            written.push(LedgerWrite {
                replica: first.replica,
                files,
                summary,
            });
        }
        Ok(())
    }
}

/// Writes `<directory>/replica.toml` (`replica_id`, `host`, `created_at`) unless it exists.
/// Returns whether it was written. The host name is shown by `sync status`; it is never used to
/// tell replicas apart.
pub fn write_replica_info(directory: &Path, replica: super::ReplicaId) -> AppResult<bool> {
    let path = directory.join(REPLICA_INFO_FILE);
    if path.exists() {
        return Ok(false);
    }
    std::fs::create_dir_all(directory)?;
    let mut document = toml_edit::DocumentMut::new();
    document.insert("replica_id", toml_edit::value(replica.to_string()));
    document.insert("host", toml_edit::value(host_name()));
    document.insert("created_at", toml_edit::value(crate::clock::format_timestamp(crate::clock::now()?)));
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    file.write_all(document.to_string().as_bytes())?;
    file.sync_all()?;
    Ok(true)
}

/// The machine's host name: `COMPUTERNAME` (Windows) or `HOSTNAME` when set, else the output of
/// `hostname`, else `unknown`.
pub fn host_name() -> String {
    for variable in ["COMPUTERNAME", "HOSTNAME"] {
        if let Some(value) = std::env::var_os(variable).map(|value| value.to_string_lossy().trim().to_owned())
            && !value.is_empty()
        {
            return value;
        }
    }
    std::process::Command::new("hostname")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unknown".to_owned())
}

/// The `.jsonl` files of one replica directory, by name (the genesis first, then the months).
pub fn log_files(directory: &Path) -> AppResult<Vec<PathBuf>> {
    let mut files = match std::fs::read_dir(directory) {
        Ok(entries) => entries
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|path| path.is_file() && path.extension().is_some_and(|extension| extension == "jsonl"))
            .collect::<Vec<_>>(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    files.sort();
    Ok(files)
}

fn latest_file(directory: &Path) -> AppResult<Option<PathBuf>> {
    Ok(log_files(directory)?.pop())
}

fn validate_group(operations: &[Op]) -> AppResult<()> {
    let header = operations[0]
        .cmd
        .as_ref()
        .ok_or_else(|| AppError::Internal("the first operation of a group has no command header".to_owned()))?;
    if header.n != operations.len() || operations[1..].iter().any(|operation| operation.cmd.is_some()) {
        return Err(AppError::Internal(format!(
            "command header declares {} operations but the group has {}",
            header.n,
            operations.len()
        )));
    }
    Ok(())
}

/// Cuts an unterminated fragment and an incomplete last group off the end of the log, moves the
/// cut bytes to `<log>.torn-<time>`.
fn repair_tail(file: &mut File, path: &Path) -> AppResult<()> {
    let len = file.metadata()?.len();
    let (keep, _) = scan_tail(file, path, len)?;
    if keep < len {
        let mut torn = vec![0; usize::try_from(len - keep).map_err(|_| AppError::Internal("torn tail is too large".to_owned()))?];
        file.seek(SeekFrom::Start(keep))?;
        file.read_exact(&mut torn)?;
        save_torn(path, &torn)?;
        file.set_len(keep)?;
        file.sync_all()?;
    }
    Ok(())
}

fn scan_tail(file: &mut File, path: &Path, len: u64) -> AppResult<(u64, Vec<Op>)> {
    if len == 0 {
        return Ok((0, Vec::new()));
    }
    let mut window = 64 * 1024_u64;
    loop {
        let start = len.saturating_sub(window);
        let mut buffer = vec![0; usize::try_from(len - start).map_err(|_| AppError::Internal("operation log window is too large".to_owned()))?];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut buffer)?;
        let Some(last_newline) = buffer.iter().rposition(|byte| *byte == b'\n') else {
            if start == 0 {
                // The whole file is one unterminated fragment.
                return Ok((0, Vec::new()));
            }
            window = window.saturating_mul(2);
            continue;
        };
        let complete_end = last_newline + 1;
        // The first line of a window that does not start at the beginning of the file may be partial.
        let first = if start == 0 {
            0
        } else {
            buffer.iter().position(|byte| *byte == b'\n').map_or(complete_end, |index| index + 1)
        };
        let mut lines = Vec::new();
        let mut line_start = first;
        while line_start < complete_end {
            let line_end = buffer[line_start..complete_end]
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(complete_end, |index| line_start + index + 1);
            lines.push((line_start, line_end));
            line_start = line_end;
        }
        let mut keep = start + complete_end as u64;
        let mut group: Vec<Op> = Vec::new();
        let mut seen_incomplete = false;
        let mut found = None;
        for &(line_start, line_end) in lines.iter().rev() {
            let operation = parse_line(path, start + line_start as u64, &buffer[line_start..line_end])?;
            let header = operation.cmd.clone();
            group.push(operation);
            let Some(header) = header else { continue };
            if group.len() == header.n {
                group.reverse();
                found = Some(std::mem::take(&mut group));
                break;
            }
            if group.len() > header.n || seen_incomplete {
                return Err(invalid_log(
                    path,
                    start + line_start as u64,
                    "a command group has more operations than its header declares",
                ));
            }
            // The last group is incomplete: cut it off and look for the group before it.
            seen_incomplete = true;
            keep = start + line_start as u64;
            group.clear();
        }
        if let Some(found) = found {
            return Ok((keep, found));
        }
        if start == 0 {
            if group.is_empty() {
                return Ok((keep, Vec::new()));
            }
            return Err(invalid_log(path, 0, "an operation is outside any command group (missing cmd header)"));
        }
        window = window.saturating_mul(2);
    }
}

fn parse_line(path: &Path, offset: u64, line: &[u8]) -> AppResult<Op> {
    let text = std::str::from_utf8(line).map_err(|error| invalid_log(path, offset, &error.to_string()))?;
    Op::from_json_line(text).map_err(|error| invalid_log(path, offset, &error.to_string()))
}

fn invalid_log(path: &Path, offset: u64, reason: &str) -> AppError {
    AppError::Invalid(format!("operation log {} is unreadable at byte {offset}: {reason}", path.display()))
}

fn save_torn(path: &Path, bytes: &[u8]) -> AppResult<()> {
    let stamp = crate::clock::now()
        .unwrap_or_else(|_| jiff::Timestamp::now())
        .strftime("%Y%m%dT%H%M%S%3fZ")
        .to_string();
    let mut attempt = 0_u32;
    loop {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".torn-{stamp}"));
        if attempt > 0 {
            name.push(format!("-{attempt}"));
        }
        let target = PathBuf::from(name);
        match OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                file.sync_all()?;
                sync_directory(
                    path.parent()
                        .filter(|parent| !parent.as_os_str().is_empty())
                        .unwrap_or_else(|| Path::new(".")),
                )?;
                return Ok(());
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => attempt += 1,
            Err(error) => return Err(error.into()),
        }
    }
}

/// Makes a rename or create in `directory` durable. Only on Unix: Windows cannot open a directory
/// with `File::open` for `sync_all`, and there the file's own `sync_all` has to do.
fn sync_directory(directory: &Path) -> AppResult<()> {
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = directory;
    Ok(())
}
