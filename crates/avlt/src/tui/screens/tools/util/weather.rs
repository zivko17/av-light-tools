//! Tools → Weather (Weather.ps1 / `avlt util weather`): the wttr.in report of a city
//! (the one in `avlt.toml` when none is typed), in English and metric. It is asked for
//! without colors, and any escape sequence left is removed before drawing.

use avlt_core::sys::format::Level;
use avlt_core::sys::weather::{WeatherFormat, weather_url};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::{Margin, Rect};
use ratatui::text::Line;

use super::{OneShot, UtilOps, form_click, form_hint, notice, render_form, split, wrapped};
use crate::tui::app::{Cx, Notice};
use crate::tui::screens::system::run;
use crate::tui::screens::tools::ToolsFocus;
use crate::tui::screens::{b, s};
use crate::tui::theme::{CYAN, DIM, FG, MAGENTA, RED};
use crate::tui::widgets::{Field, FieldKind, Form, FormOutcome, ScrollText, panel};

/// The city field.
pub const CITY: usize = 0;
/// The format field.
pub const FORMAT: usize = 1;

/// The Format choices, in order.
pub const FORMATS: [WeatherFormat; 3] = [
    WeatherFormat::Full,
    WeatherFormat::Short,
    WeatherFormat::Mini,
];

const NOTES: &[&str] = &[
    "City empty: weather_city in avlt.toml (Madrid when unset).",
    "Full: three days. Short: a data-rich report. Mini: one line. From wttr.in.",
];

/// `text` without terminal escape sequences or control characters:
/// - CSI: `ESC [` or the 8-bit `\u{9b}`, parameters and intermediates, up to the final
///   byte (`@` to `~`);
/// - strings up to ST (`ESC \\`, `\u{9c}`) or BEL: OSC (`ESC ]`), DCS (`ESC P`), SOS
///   (`ESC X`), PM (`ESC ^`) and APC (`ESC _`), and their 8-bit forms;
/// - charset designations (`ESC ( X`, `ESC ) X`, `ESC * X`, `ESC + X`);
/// - any other `ESC x` pair;
/// - every other C0 and C1 control (and DEL) but `\t` and `\n`.
pub fn strip_ansi(text: &str) -> String {
    /// What an escape introduces.
    enum Seq {
        Csi,
        Str,
        Charset,
        Pair,
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let seq = match c {
            '\x1b' => match chars.next() {
                Some('[') => Seq::Csi,
                Some(']' | 'P' | 'X' | '^' | '_') => Seq::Str,
                Some('(' | ')' | '*' | '+') => Seq::Charset,
                _ => Seq::Pair,
            },
            '\u{9b}' => Seq::Csi,
            '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => Seq::Str,
            '\t' | '\n' => {
                out.push(c);
                continue;
            }
            c if c.is_control() => continue,
            c => {
                out.push(c);
                continue;
            }
        };
        match seq {
            Seq::Csi => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Seq::Str => {
                while let Some(c) = chars.next() {
                    if c == '\x07' || c == '\u{9c}' {
                        break;
                    }
                    if c == '\x1b' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            Seq::Charset => {
                chars.next();
            }
            Seq::Pair => {}
        }
    }
    out
}

/// Where the report stands.
#[derive(Debug, Clone, PartialEq)]
pub enum WeatherState {
    Idle,
    Fetching,
    /// The city asked for and the report, without escape sequences.
    Done {
        city: String,
        report: String,
    },
    Failed(String),
}

pub struct WeatherPane {
    pub form: Form,
    pub state: WeatherState,
    job: OneShot<(String, String)>,
    result: ScrollText,
    form_area: Rect,
}

impl Default for WeatherPane {
    fn default() -> Self {
        let mut format = Field::choice("Format", vec!["Full", "Short", "Mini"]);
        if let FieldKind::Choice { selected, .. } = &mut format.kind {
            // Weather.ps1's default.
            *selected = 1;
        }
        WeatherPane {
            form: Form::new(vec![Field::text("City"), format]),
            state: WeatherState::Idle,
            job: OneShot::default(),
            result: ScrollText::default(),
            form_area: Rect::default(),
        }
    }
}

impl WeatherPane {
    pub fn handle(&mut self, key: KeyEvent, focus: &mut ToolsFocus, ops: &UtilOps, cx: &mut Cx) {
        match self.form.handle(key) {
            FormOutcome::Submit => self.submit(ops, cx),
            FormOutcome::Changed => {}
            FormOutcome::Ignored => match key.code {
                KeyCode::Esc => *focus = ToolsFocus::List,
                KeyCode::PageUp | KeyCode::PageDown => {
                    self.result.handle(key);
                }
                _ => {}
            },
        }
    }

    /// `Enter`: the city (or the configured one, read on the runner) is fetched.
    pub fn submit(&mut self, ops: &UtilOps, cx: &mut Cx) {
        let typed = self.form.text(CITY).trim().to_string();
        let format = FORMATS
            .get(self.form.choice(FORMAT))
            .copied()
            .unwrap_or(WeatherFormat::Short);
        let (config_city, fetch) = (ops.weather_city, ops.fetch_weather);
        self.job.start(run(cx.runner, move |_| {
            let city = if typed.is_empty() {
                config_city()?
            } else {
                typed
            };
            let report = fetch(&weather_url(&city, format, false))?;
            Ok((city, strip_ansi(&report)))
        }));
        self.state = WeatherState::Fetching;
        self.result.offset = 0;
    }

    pub fn poll(&mut self) -> Option<Notice> {
        match self.job.poll()? {
            Ok((city, report)) => {
                self.state = WeatherState::Done { city, report };
                None
            }
            Err(e) => {
                let n = notice(format!("Weather: {e}"), Some(Level::Bad));
                self.state = WeatherState::Failed(e);
                Some(n)
            }
        }
    }

    pub fn on_mouse(&mut self, m: MouseEvent) -> Option<ToolsFocus> {
        self.result.on_mouse(m);
        form_click(&mut self.form, self.form_area, m).then_some(ToolsFocus::Form)
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect, focus: bool, stacked: bool) {
        let (form_area, result_area) = split(area, &self.form, NOTES, stacked);
        self.form_area = form_area;
        render_form(
            f,
            form_area,
            &mut self.form,
            (
                "WEATHER",
                MAGENTA,
                form_hint(focus, "Enter fetch · Esc list"),
            ),
            NOTES,
            focus,
        );
        let title = match &self.state {
            WeatherState::Done { city, .. } => format!("REPORT · {city}"),
            _ => "REPORT".to_string(),
        };
        let blk = panel(&title, MAGENTA, Some("PgUp/PgDn scroll"));
        let inner = blk.inner(result_area).inner(Margin::new(1, 0));
        f.render_widget(blk, result_area);
        let w = inner.width;
        let lines = match &self.state {
            WeatherState::Idle => wrapped("Enter fetches the report.", w, 0, DIM),
            WeatherState::Fetching => vec![Line::from(b("Fetching…", CYAN))],
            WeatherState::Done { report, .. } => report
                .lines()
                .map(|l| Line::from(s(l.replace('\t', "    "), FG)))
                .collect(),
            WeatherState::Failed(e) => wrapped(e, w, 0, RED),
        };
        self.result.set_lines(lines);
        self.result.render(f, inner);
    }
}
