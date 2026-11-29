//! The form of a tool pane (Ports, Who is on, IP config) and whether it has the keys.
//!
//! The form is drawn all the time but only takes keys after `e` (or `Tab`, or a click
//! on it): until then the app's global keys and the sub-tabs work as on any pane, and
//! `Enter` runs the pane's action with the values shown. `Esc` gives the keys back and
//! keeps what was typed; `Enter` in the form runs the action and gives them back too.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use crate::tui::widgets::{Field, Form, FormOutcome};

/// What a key did to an [`EditForm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    /// `Enter`, in the form or not: the pane validates and runs.
    Submit,
    /// The form used it.
    Used,
    /// Not for the form (the form is not being edited).
    Ignored,
}

/// A [`Form`] that takes keys only while edited.
#[derive(Debug, Clone, Default)]
pub struct EditForm {
    pub form: Form,
    pub editing: bool,
    /// Where the form was drawn, for clicks.
    area: Rect,
}

impl EditForm {
    pub fn new(fields: Vec<Field>) -> EditForm {
        EditForm {
            form: Form::new(fields),
            editing: false,
            area: Rect::default(),
        }
    }

    /// The form is edited, so it takes every key.
    pub fn text_focus(&self) -> bool {
        self.editing && self.form.text_focus()
    }

    /// Back to the pane's keys (the values stay).
    pub fn stop(&mut self) {
        self.editing = false;
    }

    /// Edits field `i` (after a validation error on it).
    pub fn edit_field(&mut self, i: usize) {
        self.editing = true;
        self.form.focus = i.min(self.form.fields.len().saturating_sub(1));
    }

    /// Applies a key; see the module doc.
    pub fn handle(&mut self, key: KeyEvent) -> EditKey {
        if !self.editing {
            return match key.code {
                KeyCode::Char('e') | KeyCode::Tab => {
                    self.editing = true;
                    EditKey::Used
                }
                KeyCode::Enter => EditKey::Submit,
                _ => EditKey::Ignored,
            };
        }
        match self.form.handle(key) {
            FormOutcome::Submit => {
                self.editing = false;
                EditKey::Submit
            }
            FormOutcome::Ignored if key.code == KeyCode::Esc => {
                self.editing = false;
                EditKey::Used
            }
            FormOutcome::Changed | FormOutcome::Ignored => EditKey::Used,
        }
    }

    /// A left click on the form edits the field under it; `true` when it was on it.
    pub fn on_mouse(&mut self, m: MouseEvent) -> bool {
        let on_form = m.kind == MouseEventKind::Down(MouseButton::Left)
            && self.area.contains(Position::new(m.column, m.row));
        if on_form {
            self.form.on_mouse(m);
            self.editing = true;
        }
        on_form
    }

    /// Rows the form takes: one per field and one per error.
    pub fn height(&self) -> u16 {
        let rows: usize = self
            .form
            .fields
            .iter()
            .map(|f| 1 + usize::from(f.error.is_some()))
            .sum();
        u16::try_from(rows).unwrap_or(u16::MAX)
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        self.area = area;
        self.form.render_focused(f, area, self.editing);
    }
}

/// The first line of an error, without the `invalid input: ` its display starts with
/// (field errors are short; `net setip`'s usage text is not repeated under a field).
pub fn field_error(e: &str) -> String {
    let first = e.lines().next().unwrap_or("").trim();
    first
        .strip_prefix("invalid input: ")
        .unwrap_or(first)
        .to_string()
}

/// `text` cut into lines of at most `width` chars at spaces (a longer word gets a line
/// of its own), for dialog texts.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let fits = cur.is_empty() || cur.chars().count() + 1 + word.chars().count() <= width;
        if !fits {
            lines.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_at_spaces() {
        assert_eq!(wrap("a bb ccc", 4), ["a bb", "ccc"]);
        assert_eq!(wrap("abcdef g", 3), ["abcdef", "g"]);
        assert!(wrap("", 10).is_empty());
    }

    #[test]
    fn field_error_first_line() {
        assert_eq!(field_error("invalid input: bad\nusage: x"), "bad");
        assert_eq!(field_error("other"), "other");
    }
}
