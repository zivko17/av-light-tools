//! A form of labelled fields (text, numbers, choices, toggles) for the tool screens.

use ratatui::Frame;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::input::{InputOutcome, TextInput};
use crate::tui::theme::{CYAN, DIM, FG, GREEN, RAISED, RED, SEL};

/// Width of a field's value box (less when the area is narrower).
const VALUE_W: u16 = 24;
/// The focus marker before the labels (`▸ `).
const MARKER_W: u16 = 2;
/// Space between the label column and the values.
const LABEL_GAP: u16 = 2;

/// What a field holds and how it is edited.
#[derive(Debug, Clone, PartialEq)]
pub enum FieldKind {
    /// Free text.
    Text(TextInput),
    /// A number, `.` or `,` as decimal mark; see [`Form::number`].
    Number { input: TextInput, min: Option<f64> },
    /// A whole number; see [`Form::int`].
    Int { input: TextInput, min: Option<u32> },
    /// One of `options`, changed with `←`/`→`.
    Choice {
        options: Vec<&'static str>,
        selected: usize,
    },
    /// On or off, changed with `Space`.
    Toggle(bool),
}

/// One row of a [`Form`].
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub label: &'static str,
    /// Shown after the value (`ms`, `s`, `Hz`); may be empty.
    pub unit: &'static str,
    pub kind: FieldKind,
    /// Shown under the field, which turns red; editing the field clears it.
    pub error: Option<String>,
}

impl Field {
    fn new(label: &'static str, unit: &'static str, kind: FieldKind) -> Field {
        Field {
            label,
            unit,
            kind,
            error: None,
        }
    }

    /// An empty text field.
    pub fn text(label: &'static str) -> Field {
        Field::new(label, "", FieldKind::Text(TextInput::default()))
    }

    /// An empty number field, `min` the smallest valid value.
    pub fn number(label: &'static str, unit: &'static str, min: Option<f64>) -> Field {
        let input = TextInput::default();
        Field::new(label, unit, FieldKind::Number { input, min })
    }

    /// An empty whole-number field, `min` the smallest valid value.
    pub fn int(label: &'static str, unit: &'static str, min: Option<u32>) -> Field {
        let input = TextInput::default();
        Field::new(label, unit, FieldKind::Int { input, min })
    }

    /// A choice with the first option selected.
    pub fn choice(label: &'static str, options: Vec<&'static str>) -> Field {
        let kind = FieldKind::Choice {
            options,
            selected: 0,
        };
        Field::new(label, "", kind)
    }

    pub fn toggle(label: &'static str, on: bool) -> Field {
        Field::new(label, "", FieldKind::Toggle(on))
    }

    /// The field prefilled with `value` (its default); only text, number and int fields
    /// hold text, the others are returned unchanged.
    pub fn with_value(mut self, value: &str) -> Field {
        if let Some(input) = self.input_mut() {
            input.set_value(value);
        }
        self
    }

    fn input(&self) -> Option<&TextInput> {
        match &self.kind {
            FieldKind::Text(input)
            | FieldKind::Number { input, .. }
            | FieldKind::Int { input, .. } => Some(input),
            FieldKind::Choice { .. } | FieldKind::Toggle(_) => None,
        }
    }

    fn input_mut(&mut self) -> Option<&mut TextInput> {
        match &mut self.kind {
            FieldKind::Text(input)
            | FieldKind::Number { input, .. }
            | FieldKind::Int { input, .. } => Some(input),
            FieldKind::Choice { .. } | FieldKind::Toggle(_) => None,
        }
    }
}

/// What a key did to a [`Form`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormOutcome {
    /// A value or the focus changed.
    Changed,
    /// `Enter`, on any field: the screen validates and runs.
    Submit,
    /// Not a key for the form (`Esc`, `↑` on the first field, `↓` on the last, ...):
    /// the screen may use it.
    Ignored,
}

/// Labelled fields, one of them focused.
#[derive(Debug, Clone, Default)]
pub struct Form {
    pub fields: Vec<Field>,
    /// Index into `fields`.
    pub focus: usize,
    /// Where each field's row was drawn, for clicks (empty when it did not fit).
    rows: Vec<Rect>,
}

impl Form {
    /// The first field focused.
    pub fn new(fields: Vec<Field>) -> Form {
        Form {
            fields,
            focus: 0,
            rows: Vec::new(),
        }
    }

    /// A form takes every key while it has the screen's focus, so the app's global keys
    /// (`1`–`8`, `q`, `?`, `r`) type into it instead: screens report `text_focus()` as
    /// `form_focused && form.text_focus()`. `true` whenever there is a field.
    pub fn text_focus(&self) -> bool {
        !self.fields.is_empty()
    }

    /// Applies one key:
    /// - `Tab`/`Shift+Tab` move the focus, wrapping; `↑`/`↓` move it, stopping at the ends;
    /// - `Enter` submits, from any field; `Esc` is left to the screen;
    /// - text, number and int fields edit (see [`TextInput::handle`]);
    /// - `←`/`→` change a choice, wrapping; `Space` flips a toggle.
    ///
    /// A field whose value changes loses its error.
    pub fn handle(&mut self, key: KeyEvent) -> FormOutcome {
        let n = self.fields.len();
        if n == 0 {
            return FormOutcome::Ignored;
        }
        self.focus = self.focus.min(n - 1);
        let to = match key.code {
            KeyCode::Enter => return FormOutcome::Submit,
            KeyCode::Esc => return FormOutcome::Ignored,
            KeyCode::Tab => Some((self.focus + 1) % n),
            KeyCode::BackTab => Some((self.focus + n - 1) % n),
            KeyCode::Up => Some(self.focus.saturating_sub(1)),
            KeyCode::Down => Some((self.focus + 1).min(n - 1)),
            _ => None,
        };
        if let Some(to) = to {
            return self.focus_on(to);
        }
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let field = &mut self.fields[self.focus];
        let changed = match &mut field.kind {
            FieldKind::Text(input)
            | FieldKind::Number { input, .. }
            | FieldKind::Int { input, .. } => {
                let old = input.value().to_string();
                match input.handle(key) {
                    InputOutcome::Changed => {
                        // Not when only the cursor moved.
                        if input.value() != old {
                            field.error = None;
                        }
                        return FormOutcome::Changed;
                    }
                    InputOutcome::Submit => return FormOutcome::Submit,
                    InputOutcome::Cancel | InputOutcome::Ignored => false,
                }
            }
            FieldKind::Choice { options, selected } if plain && !options.is_empty() => {
                let len = options.len();
                let cur = (*selected).min(len - 1);
                match key.code {
                    KeyCode::Left => *selected = (cur + len - 1) % len,
                    KeyCode::Right => *selected = (cur + 1) % len,
                    _ => return FormOutcome::Ignored,
                }
                true
            }
            FieldKind::Toggle(on) if plain && key.code == KeyCode::Char(' ') => {
                *on = !*on;
                true
            }
            FieldKind::Choice { .. } | FieldKind::Toggle(_) => false,
        };
        if changed {
            field.error = None;
            FormOutcome::Changed
        } else {
            FormOutcome::Ignored
        }
    }

    fn focus_on(&mut self, i: usize) -> FormOutcome {
        if i == self.focus {
            return FormOutcome::Ignored;
        }
        self.focus = i;
        FormOutcome::Changed
    }

    /// Field `i` as a number: `Err("required")` when empty, `Err("not a number")` when it
    /// does not parse (or is not finite), `Err("must be at least {min}")` below `min`.
    /// A decimal comma is accepted (`2,5` is 2.5); blanks around the value are ignored.
    pub fn number(&self, i: usize) -> Result<f64, String> {
        match self.fields.get(i).map(|f| &f.kind) {
            Some(FieldKind::Number { input, min }) => {
                let v = parse_number(input.value())?;
                match min {
                    Some(m) if v < *m => Err(format!("must be at least {m}")),
                    _ => Ok(v),
                }
            }
            _ => Err(format!("field {i} is not a number field")),
        }
    }

    /// Field `i` as a whole number: the errors of [`Form::number`], plus
    /// `Err("not a whole number")` and `Err("too large")` (over `u32::MAX`). Without a
    /// `min`, negatives give `Err("must be at least 0")`.
    pub fn int(&self, i: usize) -> Result<u32, String> {
        match self.fields.get(i).map(|f| &f.kind) {
            Some(FieldKind::Int { input, min }) => {
                let v = parse_number(input.value())?;
                let min = min.unwrap_or(0);
                if v.fract() != 0.0 {
                    Err("not a whole number".to_string())
                } else if v < f64::from(min) {
                    Err(format!("must be at least {min}"))
                } else if v > f64::from(u32::MAX) {
                    Err("too large".to_string())
                } else {
                    // A whole number in min..=u32::MAX after the checks above.
                    Ok(v as u32)
                }
            }
            _ => Err(format!("field {i} is not an int field")),
        }
    }

    /// The text of field `i` as typed (also for number and int fields); `""` for other
    /// kinds or a bad index.
    pub fn text(&self, i: usize) -> &str {
        self.fields
            .get(i)
            .and_then(Field::input)
            .map_or("", TextInput::value)
    }

    /// The selected option of choice field `i`; 0 for other kinds or a bad index.
    pub fn choice(&self, i: usize) -> usize {
        match self.fields.get(i).map(|f| &f.kind) {
            Some(FieldKind::Choice { selected, .. }) => *selected,
            _ => 0,
        }
    }

    /// Toggle field `i`; `false` for other kinds or a bad index.
    pub fn toggle(&self, i: usize) -> bool {
        matches!(
            self.fields.get(i).map(|f| &f.kind),
            Some(FieldKind::Toggle(true))
        )
    }

    /// Sets or clears the error shown under field `i` (a bad index does nothing).
    pub fn set_error(&mut self, i: usize, error: Option<String>) {
        if let Some(f) = self.fields.get_mut(i) {
            f.error = error;
        }
    }

    /// A left click on a field's row focuses it; `true` when the focus changed.
    pub fn on_mouse(&mut self, m: MouseEvent) -> bool {
        if m.kind != MouseEventKind::Down(MouseButton::Left) {
            return false;
        }
        let at = Position::new(m.column, m.row);
        match self.rows.iter().position(|r| r.contains(at)) {
            Some(i) => self.focus_on(i) == FormOutcome::Changed,
            None => false,
        }
    }

    /// Draws the form with the focus shown; see [`Form::render_focused`].
    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        self.render_focused(f, area, true);
    }

    /// Draws one field per row from the top of `area`: label, value box, unit. A field
    /// with an error has its label in [`RED`] and the message on the row below, in
    /// [`DIM`]. With `focused` the focused field is marked and a text field shows the
    /// terminal cursor; without it (the screen's focus is elsewhere) nothing is marked.
    /// Fields that do not fit are left out.
    pub fn render_focused(&mut self, f: &mut Frame, area: Rect, focused: bool) {
        self.rows.clear();
        let label_w = self
            .fields
            .iter()
            .map(|fl| u16::try_from(fl.label.chars().count()).unwrap_or(u16::MAX))
            .max()
            .unwrap_or(0);
        let value_x = area
            .x
            .saturating_add(MARKER_W)
            .saturating_add(label_w)
            .saturating_add(LABEL_GAP);
        let value_w = VALUE_W.min(area.right().saturating_sub(value_x));
        let mut y = area.y;
        for (i, field) in self.fields.iter().enumerate() {
            if y >= area.bottom() {
                self.rows.push(Rect::default());
                continue;
            }
            let row = Rect::new(area.x, y, area.width, 1);
            self.rows.push(row);
            let here = focused && i == self.focus;
            let label_color = match (&field.error, here) {
                (Some(_), _) => RED,
                (None, true) => FG,
                (None, false) => DIM,
            };
            let mut spans = vec![
                Span::styled(if here { "▸ " } else { "  " }, Style::new().fg(CYAN)),
                Span::styled(
                    format!("{:<w$}", field.label, w = usize::from(label_w + LABEL_GAP)),
                    Style::new().fg(label_color),
                ),
            ];
            let box_bg = if here { SEL } else { RAISED };
            spans.extend(value_spans(&field.kind, value_w, box_bg));
            if !field.unit.is_empty() {
                spans.push(Span::styled(
                    format!(" {}", field.unit),
                    Style::new().fg(DIM),
                ));
            }
            f.render_widget(Paragraph::new(Line::from(spans)), row);
            if let Some(input) = field.input() {
                let at = Rect::new(value_x, y, value_w, 1).intersection(row);
                input.render(f, at, here);
            }
            y = y.saturating_add(1);
            if let Some(err) = &field.error
                && y < area.bottom()
            {
                let at = Rect::new(value_x, y, area.right().saturating_sub(value_x), 1)
                    .intersection(area);
                f.render_widget(
                    Paragraph::new(Span::styled(err.clone(), Style::new().fg(DIM))),
                    at,
                );
                y = y.saturating_add(1);
            }
        }
    }
}

/// The value box of a field, `width` columns on `bg`. Text kinds get a blank box (the
/// input is drawn over it).
fn value_spans(kind: &FieldKind, width: u16, bg: Color) -> Vec<Span<'static>> {
    let w = usize::from(width);
    let boxed = |text: String, fg: Color| {
        let text: String = text.chars().take(w).collect();
        Span::styled(format!("{text:<w$}"), Style::new().fg(fg).bg(bg))
    };
    match kind {
        FieldKind::Text(_) | FieldKind::Number { .. } | FieldKind::Int { .. } => {
            vec![boxed(String::new(), FG)]
        }
        FieldKind::Choice { options, selected } => {
            let name = options.get(*selected).copied().unwrap_or("");
            vec![boxed(format!("‹ {name} ›"), FG)]
        }
        FieldKind::Toggle(on) => {
            let (text, color) = if *on {
                ("[x] on", GREEN)
            } else {
                ("[ ] off", DIM)
            };
            vec![boxed(text.to_string(), color)]
        }
    }
}

/// `s` as a finite number, blanks trimmed, `,` read as `.`.
fn parse_number(s: &str) -> Result<f64, String> {
    let s = s.trim().replace(',', ".");
    if s.is_empty() {
        return Err("required".to_string());
    }
    match s.parse::<f64>() {
        Ok(v) if v.is_finite() => Ok(v),
        _ => Err("not a number".to_string()),
    }
}
