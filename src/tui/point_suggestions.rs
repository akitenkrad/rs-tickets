//! The worker and review state for the point suggestion dialog.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread;

use crate::config::TuiKeyMap;
use crate::error::AppResult;
use crate::i18n::{self, Lang};
use crate::store::points::suggest::{Cancellation, Plan, Report, Status};

use super::app::Key;

pub(super) struct Job {
    pub database: PathBuf,
    pub message: String,
    pub receiver: mpsc::Receiver<AppResult<Report>>,
    cancellation: Arc<Cancellation>,
}

impl Job {
    pub fn start(database: PathBuf, plan: Plan, lang: Lang) -> Self {
        let cancellation = Arc::new(Cancellation::default());
        let message = i18n::tui_point_suggest_running(lang, plan.count());
        let (sender, receiver) = mpsc::channel();
        let worker_database = database.clone();
        let worker_cancellation = Arc::clone(&cancellation);
        thread::spawn(move || {
            let result = plan.run(&worker_database, &worker_cancellation, lang, false);
            let _ = sender.send(result);
        });
        Self {
            database,
            message,
            receiver,
            cancellation,
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

pub(crate) struct Dialog {
    pub database: PathBuf,
    pub report: Report,
    pub marked: Vec<bool>,
    pub selected: usize,
    pub detail_offset: usize,
    pub detail_limit: Cell<usize>,
    pub editor: Option<Editor>,
}

pub(crate) struct Editor {
    pub value: String,
    pub invalid: bool,
    pristine: bool,
}

pub(super) enum Action {
    Keep,
    Close,
    Apply,
}

impl Dialog {
    pub fn new(database: PathBuf, report: Report) -> Self {
        let marked = report
            .suggestions
            .iter()
            .map(|row| row.current.is_none() && row.points.is_some())
            .collect();
        Self {
            database,
            report,
            marked,
            selected: 0,
            detail_offset: 0,
            detail_limit: Cell::new(0),
            editor: None,
        }
    }

    pub fn selected_rows(&self) -> Vec<usize> {
        self.marked
            .iter()
            .enumerate()
            .filter_map(|(index, &marked)| marked.then_some(index))
            .collect()
    }

    pub(super) fn key(&mut self, key: Key, keymap: TuiKeyMap) -> Action {
        if let Some(editor) = &mut self.editor {
            match key {
                Key::Esc => self.editor = None,
                Key::Enter => {
                    if let Ok(points) = editor.value.trim().parse::<f64>()
                        && points.is_finite()
                        && points >= 0.0
                    {
                        let row = &mut self.report.suggestions[self.selected];
                        row.points = Some(points);
                        row.status = Status::Suggested;
                        self.marked[self.selected] = true;
                        self.editor = None;
                    } else {
                        editor.invalid = true;
                    }
                }
                Key::Backspace => {
                    editor.value.pop();
                    editor.pristine = false;
                    editor.invalid = false;
                }
                Key::Char(character) => {
                    if editor.pristine {
                        editor.value.clear();
                        editor.pristine = false;
                    }
                    editor.value.push(character);
                    editor.invalid = false;
                }
                _ => {}
            }
            return Action::Keep;
        }
        match key {
            Key::Esc => return Action::Close,
            Key::Enter => return Action::Apply,
            Key::Char(' ') => {
                if self.report.suggestions.get(self.selected).is_some_and(|row| row.points.is_some()) {
                    self.marked[self.selected] = !self.marked[self.selected];
                }
            }
            Key::Char('a') => {
                let mark = self
                    .report
                    .suggestions
                    .iter()
                    .zip(&self.marked)
                    .any(|(row, &marked)| row.points.is_some() && !marked);
                for (row, marked) in self.report.suggestions.iter().zip(&mut self.marked) {
                    *marked = mark && row.points.is_some();
                }
            }
            Key::Char('e') => {
                if let Some(row) = self.report.suggestions.get(self.selected) {
                    self.editor = Some(Editor {
                        value: row.points.map_or_else(String::new, |points| points.to_string()),
                        pristine: true,
                        invalid: false,
                    });
                }
            }
            Key::Ctrl('u') => self.detail_offset = self.detail_offset.min(self.detail_limit.get()).saturating_sub(4),
            Key::Ctrl('d') => self.detail_offset = (self.detail_offset + 4).min(self.detail_limit.get()),
            key if key == Key::Up || key == Key::Char(keymap.up) => {
                self.selected = self.selected.saturating_sub(1);
                self.detail_offset = 0;
            }
            key if key == Key::Down || key == Key::Char(keymap.down) => {
                self.selected = (self.selected + 1).min(self.marked.len().saturating_sub(1));
                self.detail_offset = 0;
            }
            _ => {}
        }
        Action::Keep
    }
}
