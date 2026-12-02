//! `$EDITOR` integration with a replaceable terminal-mode switch.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use ratatui::crossterm::cursor::{Hide, Show};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode};

use crate::error::{AppError, AppResult};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub trait Editor {
    /// Returns changed text, or `None` when the editor left the content unchanged.
    fn edit(&mut self, initial: &str) -> AppResult<Option<String>>;
}

pub trait TerminalMode {
    fn suspend(&mut self) -> io::Result<()>;
    fn resume(&mut self) -> io::Result<()>;
}

pub struct CrosstermTerminalMode;

impl TerminalMode for CrosstermTerminalMode {
    fn suspend(&mut self) -> io::Result<()> {
        disable_raw_mode()?;
        execute!(io::stdout(), Show, LeaveAlternateScreen)
    }

    fn resume(&mut self) -> io::Result<()> {
        execute!(io::stdout(), EnterAlternateScreen, Hide)?;
        enable_raw_mode()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoopTerminalMode;

impl TerminalMode for NoopTerminalMode {
    fn suspend(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn resume(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct ProcessEditor<M> {
    command: String,
    terminal: M,
}

impl<M: TerminalMode> ProcessEditor<M> {
    pub fn from_environment(terminal: M) -> Self {
        Self {
            command: std::env::var("EDITOR").unwrap_or_else(|_| "vi".to_owned()),
            terminal,
        }
    }

    pub fn with_command(command: String, terminal: M) -> Self {
        Self { command, terminal }
    }
}

impl<M: TerminalMode> Editor for ProcessEditor<M> {
    fn edit(&mut self, initial: &str) -> AppResult<Option<String>> {
        let path = temporary_path();
        let temporary = TemporaryFile(path.clone());
        fs::write(&path, initial)?;
        let result = with_normal_terminal(&mut self.terminal, || run_command(&self.command, &path));
        result?;
        let changed = fs::read_to_string(&path)?;
        drop(temporary);
        Ok((changed != initial).then_some(changed))
    }
}

/// Test editor that always behaves as if the file was saved unchanged.
pub struct NoopEditor;

impl Editor for NoopEditor {
    fn edit(&mut self, _initial: &str) -> AppResult<Option<String>> {
        Ok(None)
    }
}

fn with_normal_terminal<T>(terminal: &mut dyn TerminalMode, body: impl FnOnce() -> AppResult<T>) -> AppResult<T> {
    terminal.suspend()?;
    let result = body();
    let resumed = terminal.resume();
    match (result, resumed) {
        (Err(error), _) => Err(error),
        (Ok(_), Err(error)) => Err(AppError::Io(error)),
        (Ok(value), Ok(())) => Ok(value),
    }
}

fn run_command(command: &str, path: &Path) -> AppResult<()> {
    let mut words = command.split_whitespace();
    let program = words.next().filter(|word| !word.is_empty()).unwrap_or("vi");
    let status = Command::new(program).args(words).arg(path).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(AppError::Internal(format!("editor exited with {status}")))
    }
}

fn temporary_path() -> PathBuf {
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("rs-tickets-editor-{}-{sequence}.md", std::process::id()))
}

struct TemporaryFile(PathBuf);

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
