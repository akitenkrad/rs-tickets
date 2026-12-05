//! `$EDITOR` integration with a replaceable terminal-mode switch.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use ratatui::crossterm::cursor::{Hide, Show};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode};

use crate::config;
use crate::error::{AppError, AppResult};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditorCommandSource {
    Config,
    Visual,
    Editor,
    Default,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorCommand {
    pub command: String,
    pub source: EditorCommandSource,
}

pub fn resolve_editor_command(configured: Option<&str>, visual: Option<&str>, editor: Option<&str>) -> EditorCommand {
    if let Some(command) = configured.filter(|value| !value.trim().is_empty()) {
        EditorCommand {
            command: command.to_owned(),
            source: EditorCommandSource::Config,
        }
    } else if let Some(command) = visual.filter(|value| !value.trim().is_empty()) {
        EditorCommand {
            command: command.to_owned(),
            source: EditorCommandSource::Visual,
        }
    } else if let Some(command) = editor.filter(|value| !value.trim().is_empty()) {
        EditorCommand {
            command: command.to_owned(),
            source: EditorCommandSource::Editor,
        }
    } else {
        EditorCommand {
            command: "vi".to_owned(),
            source: EditorCommandSource::Default,
        }
    }
}

pub fn command_exists(command: &str, path: Option<&OsStr>) -> bool {
    let Some(program) = command.split_whitespace().next().filter(|word| !word.is_empty()) else {
        return true;
    };
    let program_path = Path::new(program);
    if program_path.exists() {
        return true;
    }
    path.is_some_and(|path| std::env::split_paths(path).any(|directory| directory.join(program).exists()))
}

pub trait Editor {
    /// Returns changed text, or `None` when the editor left the content unchanged.
    fn edit(&mut self, initial: &str) -> AppResult<Option<String>>;

    fn set_database(&mut self, _database: &Path) {}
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
    command_override: Option<String>,
    visual: Option<String>,
    editor: Option<String>,
    database: Option<PathBuf>,
    terminal: M,
}

impl<M: TerminalMode> ProcessEditor<M> {
    pub fn from_environment(terminal: M) -> Self {
        Self {
            command_override: None,
            visual: std::env::var("VISUAL").ok(),
            editor: std::env::var("EDITOR").ok(),
            database: None,
            terminal,
        }
    }

    pub fn with_command(command: String, terminal: M) -> Self {
        Self {
            command_override: Some(command),
            visual: None,
            editor: None,
            database: None,
            terminal,
        }
    }

    fn current_command(&self) -> AppResult<String> {
        if let Some(command) = &self.command_override {
            return Ok(command.clone());
        }
        let configured = self
            .database
            .as_deref()
            .map(config::load)
            .transpose()?
            .and_then(|config| config.tui.editor);
        Ok(resolve_editor_command(configured.as_deref(), self.visual.as_deref(), self.editor.as_deref()).command)
    }
}

impl<M: TerminalMode> Editor for ProcessEditor<M> {
    fn edit(&mut self, initial: &str) -> AppResult<Option<String>> {
        // Created with an unpredictable name, O_EXCL and mode 0600, and removed when dropped.
        let mut file = tempfile::Builder::new().prefix("rs-tickets-editor-").suffix(".md").tempfile()?;
        file.write_all(initial.as_bytes())?;
        file.flush()?;
        let path = file.into_temp_path();
        let command = self.current_command()?;
        let result = with_normal_terminal(&mut self.terminal, || run_command(&command, &path));
        result?;
        let changed = fs::read_to_string(&path)?;
        path.close()?;
        Ok((changed != initial).then_some(changed))
    }

    fn set_database(&mut self, database: &Path) {
        self.database = Some(database.to_owned());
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
