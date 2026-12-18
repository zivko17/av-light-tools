//! A form of labelled fields (text, numbers, choices, toggles) for the tool screens.

use ratatui::Frame;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::input::{InputOutcome, TextInput, types_text};
use crate::tui::theme::{CYAN, DIM, FG, GREEN, RAISED, RED, SEL};

/// Width of a field's value box (less when the area is narrower).
pub const VALUE_W: u16 = 24;
/// The focus marker before the labels (`▸ `).
const MARKER_W: u16 = 2;
/// Space between the label column and the values.
const LABEL_GAP: u16 = 2;
/// Options a choice moves with `PgUp`/`PgDn`.
const CHOICE_PAGE: usize = 10;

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
    /// The first line shown (fields and their error lines), so the focused field stays
    /// visible in a short area.
    scroll: usize,
}

impl Form {
    /// The first field focused.
    pub fn new(fields: Vec<Field>) -> Form {
        Form {
            fields,
            focus: 0,
            rows: Vec::new(),
            scroll: 0,
        }
    }

    /// A form takes every key while it has the screen's focus, so the app's global keys
    /// (`1`–`8`, `q`, `?`, `r`) type into it instead. The form cannot know whether the
    /// screen focused it: screens report `text_focus()` as `form_focused &&
    /// form.text_focus()`, and offer keys to a focused form before their [`super::SubTabs`]
    /// (`←`/`→`/`[`/`]` belong to the field then). `true` whenever there is a field.
    pub fn text_focus(&self) -> bool {
        !self.fields.is_empty()
    }

    /// Applies one key:
    /// - `Tab`/`Shift+Tab` move the focus, wrapping; `↑`/`↓` move it, stopping at the ends;
    /// - `Enter` submits, from any field; `Esc` is left to the screen;
    /// - text, number and int fields edit (see [`TextInput::handle`]);
    /// - `←`/`→` change a choice, wrapping; `PgUp`/`PgDn` move it [`CHOICE_PAGE`]
    ///   options, stopping at the ends; a letter or digit jumps to the next option that
    ///   starts with it (any case, wrapping);
    /// - `Space` flips a toggle.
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
            FieldKind::Choice { options, selected }
                if types_text(key.modifiers) && !options.is_empty() =>
            {
                let len = options.len();
                let cur = (*selected).min(len - 1);
                let to = match key.code {
                    KeyCode::Left if plain => (cur + len - 1) % len,
                    KeyCode::Right if plain => (cur + 1) % len,
                    KeyCode::PageUp if plain => cur.saturating_sub(CHOICE_PAGE),
                    KeyCode::PageDown if plain => (cur + CHOICE_PAGE).min(len - 1),
                    // The next option starting with it, wrapping (an AltGr char too).
                    KeyCode::Char(c) if c.is_alphanumeric() => {
                        let starts = |o: &str| {
                            o.chars()
                                .next()
                                .is_some_and(|f| f.to_lowercase().eq(c.to_lowercase()))
                        };
                        match (1..=len)
                            .map(|d| (cur + d) % len)
                            .find(|&i| starts(options[i]))
                        {
                            Some(i) => i,
                            None => return FormOutcome::Ignored,
                        }
                    }
                    _ => return FormOutcome::Ignored,
                };
                if to == cur {
                    return FormOutcome::Ignored;
                }
                *selected = to;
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
    /// A decimal comma is accepted (`2,5` is 2.5); more than one `,`/`.` (thousands
    /// separators) is `Err("not a number")`. Blanks around the value are ignored.
    pub fn number(&self, i: usize) -> Result<f64, String> {
        match self.fields.get(i).map(|f| &f.kind) {
            Some(FieldKind::Number { input, min }) => {
                let seps = input
                    .value()
                    .chars()
                    .filter(|c| matches!(c, ',' | '.'))
                    .count();
                if seps > 1 {
                    // `1,000.5`, `1.000,5`, `1,2,3`: thousands separators are not read.
                    return Err("not a number".to_string());
                }
                let v = parse_number(input.value())?;
                match min {
                    Some(m) if v < *m => Err(format!("must be at least {m}")),
                    _ => Ok(v),
                }
            }
            _ => Err(format!("field {i} is not a number field")),
        }
    }

    /// Field `i` as a whole number, digits only (blanks around them ignored):
    /// - `Err("required")` when empty;
    /// - `Err("not a whole number")` for a decimal, a `,`/`.` (so `1,000` is never read as
    ///   1) or an exponent (`1e3`), and for a negative without a `min`;
    /// - `Err("must be at least {min}")` below `min`, negatives (`-0` too) included;
    /// - `Err("too large")` over `u32::MAX`;
    /// - `Err("not a number")` for anything else.
    pub fn int(&self, i: usize) -> Result<u32, String> {
        match self.fields.get(i).map(|f| &f.kind) {
            Some(FieldKind::Int { input, min }) => {
                let v = parse_int(input.value(), *min)?;
                match min {
                    Some(m) if v < *m => Err(format!("must be at least {m}")),
                    _ => Ok(v),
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

    /// The selected option of choice field `i`, at most the last option; 0 for an empty
    /// choice, other kinds or a bad index.
    pub fn choice(&self, i: usize) -> usize {
        match self.fields.get(i).map(|f| &f.kind) {
            Some(FieldKind::Choice { options, selected }) => {
                (*selected).min(options.len().saturating_sub(1))
            }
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

    /// The field drawn at column `x`, row `y` (at the last draw).
    pub fn field_at(&self, x: u16, y: u16) -> Option<usize> {
        let at = Position::new(x, y);
        self.rows.iter().position(|r| r.contains(at))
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
    ///
    /// When the fields do not fit, the form scrolls so the focused field (and its error)
    /// is visible, with `↑ more` / `↓ more` at the right of the first / last row.
    pub fn render_focused(&mut self, f: &mut Frame, area: Rect, focused: bool) {
        self.rows.clear();
        // The first line of each field, and the total.
        let mut starts = Vec::with_capacity(self.fields.len());
        let mut total = 0;
        for field in &self.fields {
            starts.push(total);
            total += 1 + usize::from(field.error.is_some());
        }
        let height = usize::from(area.height);
        if let Some(&start) = starts.get(self.focus) {
            let end = starts.get(self.focus + 1).copied().unwrap_or(total);
            if start < self.scroll {
                self.scroll = start;
            } else if end > self.scroll + height {
                self.scroll = (end - height).min(start);
            }
        }
        self.scroll = self.scroll.min(total.saturating_sub(height));
        let shown = self.scroll..self.scroll + height;
        // Screen row of form line `line`, when visible.
        let row_of = |line: usize| {
            shown.contains(&line).then(|| {
                area.y
                    .saturating_add(u16::try_from(line - shown.start).unwrap_or(0))
            })
        };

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
        for (i, (field, &line)) in self.fields.iter().zip(&starts).enumerate() {
            let Some(y) = row_of(line) else {
                self.rows.push(Rect::default());
                continue;
            };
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
            if let (Some(err), Some(y)) = (&field.error, row_of(line + 1)) {
                let at = Rect::new(value_x, y, area.right().saturating_sub(value_x), 1)
                    .intersection(area);
                f.render_widget(
                    Paragraph::new(Span::styled(err.clone(), Style::new().fg(DIM))),
                    at,
                );
            }
        }
        if area.width == 0 || area.height == 0 {
            return;
        }
        let hint = |text: &'static str, y: u16| {
            let line = Line::from(Span::styled(text, Style::new().fg(DIM))).right_aligned();
            (Paragraph::new(line), Rect::new(area.x, y, area.width, 1))
        };
        if self.scroll > 0 {
            let (p, at) = hint("↑ more", area.y);
            f.render_widget(p, at);
        }
        if shown.end < total {
            let (p, at) = hint("↓ more", area.bottom() - 1);
            f.render_widget(p, at);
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
            // `‹ ` and ` ›` take 4 columns: a name that fits the box only without them
            // is shown bare, a longer one ends in `…`.
            let len = name.chars().count();
            let text = if len + 4 <= w {
                format!("‹ {name} ›")
            } else if len <= w {
                name.to_string()
            } else {
                let mut cut: String = name.chars().take(w.saturating_sub(1)).collect();
                cut.push('…');
                cut
            };
            vec![boxed(text, FG)]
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

/// `s` as a whole number; see [`Form::int`]. A negative gives the `min` error.
fn parse_int(s: &str, min: Option<u32>) -> Result<u32, String> {
    let s = s.trim();
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if s.is_empty() {
        Err("required".to_string())
    } else if digits(s) {
        s.parse::<u32>().map_err(|_| "too large".to_string())
    } else if s.strip_prefix('-').is_some_and(digits) {
        Err(match min {
            Some(m) => format!("must be at least {m}"),
            None => "not a whole number".to_string(),
        })
    } else if s.contains([',', '.']) || s.parse::<f64>().is_ok_and(f64::is_finite) {
        // `1,000`, `2.5`, `1e3`.
        Err("not a whole number".to_string())
    } else {
        Err("not a number".to_string())
    }
}
