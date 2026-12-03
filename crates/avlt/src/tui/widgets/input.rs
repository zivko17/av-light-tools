//! A one-line text field (filters, palette query, calculator inputs).

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::Span;
use ratatui::widgets::Paragraph;

use crate::tui::theme::FG;

/// Windows reports AltGr as `Ctrl+Alt` (crossterm 0.29): with both held the key types the
/// char of the layout (`\\ @ # | [ ] { } ~ €` on a Spanish keyboard), it is not a shortcut.
pub fn is_altgr(modifiers: KeyModifiers) -> bool {
    modifiers.contains(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

/// A char key with these modifiers types text: none (or Shift), or AltGr. `Ctrl` alone and
/// `Alt` alone are shortcuts.
pub fn types_text(modifiers: KeyModifiers) -> bool {
    !modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) || is_altgr(modifiers)
}

/// What a key did to a [`TextInput`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputOutcome {
    /// The text or the cursor changed.
    Changed,
    /// Enter.
    Submit,
    /// Esc.
    Cancel,
    /// Not a key for the field.
    Ignored,
}

/// The text and the cursor (in chars).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInput {
    value: String,
    cursor: usize,
}

impl TextInput {
    pub fn value(&self) -> &str {
        &self.value
    }

    /// The cursor position, in chars from the start.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Replaces the text and puts the cursor at the end.
    pub fn set_value(&mut self, value: &str) {
        self.value = value.to_string();
        self.cursor = self.value.chars().count();
    }

    pub fn clear(&mut self) {
        self.set_value("");
    }

    fn byte_at(&self, char_idx: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_idx)
            .map_or(self.value.len(), |(b, _)| b)
    }

    /// Applies one key.
    pub fn handle(&mut self, key: KeyEvent) -> InputOutcome {
        let len = self.value.chars().count();
        match key.code {
            KeyCode::Enter => return InputOutcome::Submit,
            KeyCode::Esc => return InputOutcome::Cancel,
            KeyCode::Char(c) if types_text(key.modifiers) => {
                let at = self.byte_at(self.cursor);
                self.value.insert(at, c);
                self.cursor += 1;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                let at = self.byte_at(self.cursor);
                self.value.remove(at);
            }
            KeyCode::Delete if self.cursor < len => {
                let at = self.byte_at(self.cursor);
                self.value.remove(at);
            }
            KeyCode::Left if self.cursor > 0 => self.cursor -= 1,
            KeyCode::Right if self.cursor < len => self.cursor += 1,
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = len,
            _ => return InputOutcome::Ignored,
        }
        InputOutcome::Changed
    }

    /// Draws the text in `area` (one line), scrolled so the cursor is visible, and places
    /// the terminal cursor there when `focused`.
    pub fn render(&self, f: &mut Frame, area: Rect, focused: bool) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let width = usize::from(area.width);
        // Keep the cursor inside the field: skip leading chars once it would fall off.
        let skip = (self.cursor + 1).saturating_sub(width);
        let shown: String = self.value.chars().skip(skip).take(width).collect();
        f.render_widget(
            Paragraph::new(Span::styled(shown, Style::new().fg(FG))),
            area,
        );
        if focused {
            let x = u16::try_from(self.cursor - skip).unwrap_or(area.width - 1);
            f.set_cursor_position(Position::new(area.x + x, area.y));
        }
    }
}
