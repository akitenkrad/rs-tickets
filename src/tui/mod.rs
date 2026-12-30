//! Interactive terminal UI and its event loop.

use std::io::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use ratatui::backend::Backend as _;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use term_graphics::graphics::{GraphicsMode, GraphicsPreference};
use term_graphics::terminal;

use crate::error::{AppError, AppResult};
use crate::i18n::Lang;

use self::app::{App, Key};

pub mod app;
pub(crate) mod calendar;
pub mod command;
pub mod editor;
mod planning;
mod point_suggestions;
pub mod ui;

const EVENT_POLL: Duration = Duration::from_millis(100);

/// Runs the TUI on `database`, the database of `ledgers.current` when there are ledgers.
pub fn run(database: &Path, jql: Option<String>, graphics: GraphicsPreference, lang: Lang, ledgers: app::TuiLedgers) -> AppResult<()> {
    let mut app = App::open_with_ledgers(
        database,
        jql,
        graphics,
        lang,
        Box::new(editor::ProcessEditor::from_environment(editor::CrosstermTerminalMode)),
        app::EditorEnvironment::from_process(),
        ledgers,
        Box::new(app::ProcessSyncLauncher),
    )?;
    terminal::run(graphics, None, |terminal, detected| {
        app.set_graphics_detection(detected.result);
        run_loop(terminal, app)
    })
    .map_err(AppError::from)
}

fn run_loop(terminal: &mut ratatui::DefaultTerminal, mut app: App) -> std::io::Result<()> {
    while !app.should_quit() {
        if app.take_full_redraw() {
            purge_chart_images(&app)?;
            terminal.backend_mut().clear()?;
            terminal.swap_buffers();
            terminal.swap_buffers();
        }
        terminal.draw(|frame| ui::draw(frame, &app))?;
        if app.chart_images.borrow().needs_purge() {
            purge_chart_images(&app)?;
            // No terminal.clear(): it asks the terminal for the cursor position, and the
            // rebuilt images get fresh random ids, so the normal diff redraws every image cell.
            terminal.draw(|frame| ui::draw(frame, &app))?;
        }
        if event::poll(EVENT_POLL)? {
            match event::read()? {
                Event::Key(event) if event.kind == KeyEventKind::Press => {
                    if let Some(key) = map_key(event) {
                        app.handle_key_or_report(key);
                    }
                }
                _ => {}
            }
        }
        app.refresh_or_report(Instant::now());
    }
    Ok(())
}

fn purge_chart_images(app: &App) -> std::io::Result<()> {
    if app.graphics_detection.mode == GraphicsMode::Kitty {
        let mut stdout = std::io::stdout();
        stdout.write_all(terminal::KITTY_DELETE_ALL)?;
        stdout.flush()?;
    }
    app.chart_images.borrow_mut().purge();
    Ok(())
}

/// The key of a terminal key press. Ctrl+letter is `Key::Ctrl`, never the letter itself, and
/// Shift+Tab is `Key::BackTab`.
fn map_key(event: KeyEvent) -> Option<Key> {
    match event.code {
        KeyCode::Up => Some(Key::Up),
        KeyCode::Down => Some(Key::Down),
        KeyCode::Left => Some(Key::Left),
        KeyCode::Right => Some(Key::Right),
        KeyCode::Enter => Some(Key::Enter),
        KeyCode::Esc => Some(Key::Esc),
        KeyCode::BackTab => Some(Key::BackTab),
        KeyCode::Tab if event.modifiers.contains(KeyModifiers::SHIFT) => Some(Key::BackTab),
        KeyCode::Tab => Some(Key::Tab),
        KeyCode::Backspace | KeyCode::Delete => Some(Key::Backspace),
        KeyCode::Char(character) if event.modifiers.contains(KeyModifiers::CONTROL) => Some(Key::Ctrl(character.to_ascii_lowercase())),
        KeyCode::Char(character) => Some(Key::Char(character)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctrl_letters_and_shift_tab_keep_their_modifiers() {
        let key = |code, modifiers| map_key(KeyEvent::new(code, modifiers));
        assert_eq!(key(KeyCode::Char('d'), KeyModifiers::CONTROL), Some(Key::Ctrl('d')));
        assert_eq!(key(KeyCode::Char('U'), KeyModifiers::CONTROL | KeyModifiers::SHIFT), Some(Key::Ctrl('u')));
        assert_eq!(key(KeyCode::Char('d'), KeyModifiers::NONE), Some(Key::Char('d')));
        assert_eq!(key(KeyCode::Char('G'), KeyModifiers::SHIFT), Some(Key::Char('G')));
        assert_eq!(key(KeyCode::BackTab, KeyModifiers::SHIFT), Some(Key::BackTab));
        assert_eq!(key(KeyCode::Tab, KeyModifiers::NONE), Some(Key::Tab));
        assert_eq!(key(KeyCode::PageDown, KeyModifiers::NONE), None);
    }
}
