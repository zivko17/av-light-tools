//! The 14 calculators of `avlt calc`: a live form per calculator ([`forms`]) and the
//! result built by hand from the core's result ([`rows`]), recalculated on every change.
//!
//! An input error (a field that does not parse, or the core refusing a value) marks
//! its field when it is known; the result panel then shows only the error, never the
//! last good result.

mod forms;
mod rows;

use avlt_core::sys::format::Level;
use ratatui::Frame;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};

pub use forms::{compute, form};
pub use rows::GroupMap;

use crate::tui::screens::{dim_line, focused, s};
use crate::tui::theme::{DIM, MAGENTA, RED};
use crate::tui::widgets::{Field, Form, FormOutcome, ScrollText, VALUE_W, panel, rows_lines};

/// The calculators, in the order of `avlt calc --help`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalcKind {
    Subnet,
    Screen,
    Ledwall,
    Bitrate,
    Avoip,
    Projector,
    Pixelpitch,
    Brightness,
    Viewangle,
    Camera,
    Audiobw,
    Speaker,
    Cable,
    Dsp,
}

impl CalcKind {
    pub const ALL: [CalcKind; 14] = [
        CalcKind::Subnet,
        CalcKind::Screen,
        CalcKind::Ledwall,
        CalcKind::Bitrate,
        CalcKind::Avoip,
        CalcKind::Projector,
        CalcKind::Pixelpitch,
        CalcKind::Brightness,
        CalcKind::Viewangle,
        CalcKind::Camera,
        CalcKind::Audiobw,
        CalcKind::Speaker,
        CalcKind::Cable,
        CalcKind::Dsp,
    ];

    /// The name in the side list and on the form.
    pub fn title(self) -> &'static str {
        match self {
            CalcKind::Subnet => "IPv4 subnet",
            CalcKind::Screen => "Screen size",
            CalcKind::Ledwall => "LED wall",
            CalcKind::Bitrate => "Video bitrate",
            CalcKind::Avoip => "AV-over-IP",
            CalcKind::Projector => "Projector",
            CalcKind::Pixelpitch => "Pixel pitch",
            CalcKind::Brightness => "Brightness",
            CalcKind::Viewangle => "Viewing angle",
            CalcKind::Camera => "Camera / DORI",
            CalcKind::Audiobw => "Audio bandwidth",
            CalcKind::Speaker => "Ceiling speakers",
            CalcKind::Cable => "Cable loss",
            CalcKind::Dsp => "DSP",
        }
    }

    /// The subcommand: `avlt calc <cli_name>`.
    pub fn cli_name(self) -> &'static str {
        match self {
            CalcKind::Subnet => "subnet",
            CalcKind::Screen => "screen",
            CalcKind::Ledwall => "ledwall",
            CalcKind::Bitrate => "bitrate",
            CalcKind::Avoip => "avoip",
            CalcKind::Projector => "projector",
            CalcKind::Pixelpitch => "pixelpitch",
            CalcKind::Brightness => "brightness",
            CalcKind::Viewangle => "viewangle",
            CalcKind::Camera => "camera",
            CalcKind::Audiobw => "audiobw",
            CalcKind::Speaker => "speaker",
            CalcKind::Cable => "cable",
            CalcKind::Dsp => "dsp",
        }
    }

    /// The calculator of `avlt calc <name>`.
    pub fn from_cli_name(name: &str) -> Option<CalcKind> {
        CalcKind::ALL.into_iter().find(|k| k.cli_name() == name)
    }

    /// The one-line description `avlt calc --help` shows.
    pub fn help(self) -> &'static str {
        match self {
            CalcKind::Subnet => "IPv4 subnet calculator (CIDR)",
            CalcKind::Screen => "Screen size from viewing distance (AVIXA 4/6/8:1), or the reverse",
            CalcKind::Ledwall => "LED wall size, resolution, power and NovaStar signal",
            CalcKind::Bitrate => "Uncompressed video bitrate, NDI estimate and storage",
            CalcKind::Avoip => "AV-over-IP bandwidth per codec",
            CalcKind::Projector => "Projector throw distance and brightness",
            CalcKind::Pixelpitch => "DvLED pixel pitch and viewing distance",
            CalcKind::Brightness => "Required display brightness versus ambient light",
            CalcKind::Viewangle => "Usable seating width from the off-axis viewing limit",
            CalcKind::Camera => "Camera field of view and DORI distances",
            CalcKind::Audiobw => "Digital audio data rate and wavelength",
            CalcKind::Speaker => "Ceiling speaker coverage and amplifier sizing",
            CalcKind::Cable => "Speaker wire loss and coax attenuation",
            CalcKind::Dsp => "dBu conversion, latency budget and matrix size",
        }
    }
}

/// A calculator's result, ready to draw: 2–4 key values in the headline, then the rows
/// (an empty key and value is a separator), the group maps (LED wall) and the dimmed
/// notes (the CLI's caveats).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CalcView {
    pub headline: Vec<(String, String)>,
    pub rows: Vec<(String, String, Option<Level>)>,
    pub maps: Vec<GroupMap>,
    pub notes: Vec<String>,
}

impl CalcView {
    /// The result as plain text (for `c`): the title, the headline, the rows, the maps
    /// and the notes.
    pub fn to_text(&self, title: &str) -> String {
        let mut out = vec![title.to_string()];
        if !self.headline.is_empty() {
            let items: Vec<String> = self
                .headline
                .iter()
                .map(|(k, v)| format!("{k}: {v}"))
                .collect();
            out.push(items.join("   "));
        }
        out.push(String::new());
        let key_w = self
            .rows
            .iter()
            .map(|(k, _, _)| k.chars().count())
            .max()
            .unwrap_or(0);
        for (k, v, _) in &self.rows {
            if k.is_empty() && v.is_empty() {
                out.push(String::new());
            } else {
                out.push(format!("{k:<w$}  {v}", w = key_w).trim_end().to_string());
            }
        }
        for m in &self.maps {
            out.push(String::new());
            out.extend(m.text_lines());
        }
        if !self.notes.is_empty() {
            out.push(String::new());
            out.extend(self.notes.iter().cloned());
        }
        out.join("\n")
    }
}

/// Why a calculator gave no result: errors on fields (index into the form, message) and
/// an error that belongs to no field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FieldErrors {
    pub fields: Vec<(usize, String)>,
    pub general: Option<String>,
}

/// One calculator: its form, its last result and the result's lines.
pub struct CalcPane {
    pub kind: CalcKind,
    pub form: Form,
    pub result: Result<CalcView, FieldErrors>,
    /// The result drawn (scrolls when it does not fit).
    text: ScrollText,
    /// The width the lines were built for (the headline wraps to it).
    width: u16,
}

impl CalcPane {
    /// The calculator with its default form, computed.
    pub fn new(kind: CalcKind) -> CalcPane {
        let mut pane = CalcPane {
            kind,
            form: form(kind),
            result: Err(FieldErrors::default()),
            text: ScrollText::default(),
            width: 0,
        };
        pane.recompute();
        pane
    }

    /// Runs the calculator on the form: the field errors are set again from scratch and
    /// the lines rebuilt.
    pub fn recompute(&mut self) {
        self.result = compute(self.kind, &self.form);
        for i in 0..self.form.fields.len() {
            self.form.set_error(i, None);
        }
        if let Err(e) = &self.result {
            for (i, msg) in &e.fields {
                self.form.set_error(*i, Some(msg.clone()));
            }
        }
        self.rebuild();
    }

    fn rebuild(&mut self) {
        let lines = match &self.result {
            Ok(view) => view_lines(view, self.width),
            Err(e) => error_lines(e, &self.form),
        };
        self.text.set_lines(lines);
    }

    /// The result as text, `None` while the input has an error.
    pub fn copy_text(&self) -> Option<String> {
        self.result
            .as_ref()
            .ok()
            .map(|v| v.to_text(self.kind.title()))
    }

    /// A key for the form; `Ignored` when the form had no use for it. A change
    /// recomputes; `Enter` moves to the next field (there is nothing to run).
    pub fn form_key(&mut self, key: KeyEvent) -> FormOutcome {
        match self.form.handle(key) {
            FormOutcome::Changed => {
                self.recompute();
                FormOutcome::Changed
            }
            FormOutcome::Submit => {
                let next = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
                self.form.handle(next);
                FormOutcome::Changed
            }
            FormOutcome::Ignored => FormOutcome::Ignored,
        }
    }

    /// `PgUp`/`PgDn` (and `Home`/`End` when the form is not focused) scroll the result.
    pub fn scroll_key(&mut self, key: KeyEvent) -> bool {
        self.text.handle(key)
    }

    /// A click on a field focuses it; `true` when the click was on a field (also the
    /// one already focused). The wheel over the result scrolls it.
    pub fn on_mouse(&mut self, m: MouseEvent) -> bool {
        self.text.on_mouse(m);
        let on_field = self.form.field_at(m.column, m.row).is_some();
        self.form.on_mouse(m);
        on_field && m.kind == MouseEventKind::Down(MouseButton::Left)
    }

    /// Draws the form panel and the result panel side by side, or the form over the
    /// result when `stacked`.
    pub fn render(&mut self, f: &mut Frame, area: Rect, form_focus: bool, stacked: bool) {
        let fields = u16::try_from(self.form.fields.len()).unwrap_or(u16::MAX);
        let errors = u16::try_from(
            self.form
                .fields
                .iter()
                .filter(|fl| fl.error.is_some())
                .count(),
        )
        .unwrap_or(0);
        let (form_area, result_area) = if stacked {
            // The help, the fields and their errors, the border.
            let want = fields.saturating_add(errors).saturating_add(HELP_H + 2);
            let max = area.height.saturating_mul(11) / 20;
            let [a, b] = Layout::vertical([Constraint::Length(want.min(max)), Constraint::Fill(1)])
                .areas(area);
            (a, b)
        } else {
            let w = self.form_width().min(area.width.saturating_mul(3) / 5);
            let [a, b] =
                Layout::horizontal([Constraint::Length(w), Constraint::Fill(1)]).areas(area);
            (a, b)
        };
        self.render_form(f, form_area, form_focus);
        self.render_result(f, result_area);
    }

    fn render_form(&mut self, f: &mut Frame, area: Rect, focus: bool) {
        let hint = if focus { "Esc list" } else { "Enter edit" };
        let blk = focused(panel(self.kind.title(), MAGENTA, Some(hint)), focus);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        let [help, body] =
            Layout::vertical([Constraint::Length(HELP_H), Constraint::Fill(1)]).areas(inner);
        f.render_widget(
            Paragraph::new(dim_line(self.kind.help())).wrap(Wrap { trim: true }),
            help,
        );
        self.form.render_focused(f, body, focus);
    }

    /// The width the form needs beside the result: the focus marker, the longest label,
    /// the value box, the longest unit, the margins and the border.
    fn form_width(&self) -> u16 {
        let widest = |w: fn(&Field) -> usize| self.form.fields.iter().map(w).max().unwrap_or(0);
        let label = widest(|fl| fl.label.chars().count());
        let unit = widest(|fl| fl.unit.chars().count());
        let unit = if unit > 0 { unit + 1 } else { 0 };
        let need = 4 + 2 + label + 2 + usize::from(VALUE_W) + unit;
        u16::try_from(need.max(FORM_MIN_W)).unwrap_or(u16::MAX)
    }

    fn render_result(&mut self, f: &mut Frame, area: Rect) {
        let inner_w = area.width.saturating_sub(4);
        if inner_w != self.width {
            self.width = inner_w;
            self.rebuild();
        }
        let more = self.text.lines.len() > usize::from(area.height.saturating_sub(2));
        let hint = match (&self.result, more) {
            (Err(_), _) => "fix the input",
            (Ok(_), true) => "c copy · PgUp/PgDn scroll",
            (Ok(_), false) => "c copy",
        };
        let blk = panel("RESULT", MAGENTA, Some(hint));
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.text.render(f, inner);
    }
}

/// The narrowest form panel beside the result.
const FORM_MIN_W: usize = 46;
/// Lines of the help above the form (it wraps).
const HELP_H: u16 = 2;

/// The lines of a result.
fn view_lines(view: &CalcView, width: u16) -> Vec<Line<'static>> {
    let mut lines = rows_lines(&view.headline, &view.rows, width);
    for m in &view.maps {
        lines.push(Line::default());
        lines.extend(m.lines());
    }
    if !view.notes.is_empty() {
        lines.push(Line::default());
        lines.extend(view.notes.iter().map(|n| dim_line(n.clone())));
    }
    lines
}

/// The lines of an error: each field's label and message, then the general error.
fn error_lines(e: &FieldErrors, form: &Form) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = e
        .fields
        .iter()
        .map(|(i, msg)| {
            let label = form.fields.get(*i).map_or("", |fl| fl.label);
            Line::from(vec![
                Span::styled(format!("{label}: "), Style::new().fg(RED).bold()),
                s(msg.clone(), RED),
            ])
        })
        .collect();
    if let Some(g) = &e.general {
        lines.push(Line::from(s(g.clone(), RED)));
    }
    if lines.is_empty() {
        lines.push(Line::from(s("No result", DIM)));
    }
    lines
}

#[cfg(test)]
mod tests;
