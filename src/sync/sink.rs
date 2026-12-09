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
    let bytes = std::fs::read(path)?;
    let complete = bytes.iter().rposition(|byte| *byte == b'\n').map_or(0, |index| index + 1);
    let mut groups = Vec::new();
    let mut current: Vec<Op> = Vec::new();
    let mut expected = 0_usize;
    let mut offset = 0_usize;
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
        }
    }
    Ok(groups)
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
        .unwrap_or_else(|_| chrono::Utc::now())
        .format("%Y%m%dT%H%M%S%3fZ")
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

fn sync_directory(directory: &Path) -> AppResult<()> {
    File::open(directory)?.sync_all()?;
    Ok(())
}
