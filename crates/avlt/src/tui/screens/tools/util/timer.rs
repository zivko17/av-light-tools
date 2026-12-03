//! Tools → Timer (Timer.ps1 / `avlt util timer`): a countdown in large digits, colored
//! by `countdown_level`, counted on the app's tick (so it goes on while another tab is
//! shown). `Space` pauses, `x` stops; at zero it beeps three times (on the runner) and
//! the count blinks in red.
//!
//! While it runs (or is paused, or has just ended) the form is locked: the keys are the
//! timer's, and the app's global keys work. A running or paused timer counts as busy, so
//! quitting asks first.

use std::time::{Duration, Instant};

use avlt_core::Error;
use avlt_core::sys::duration::{format_countdown, parse_duration};
use avlt_core::sys::format::{Level, countdown_level};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{OneShot, UtilOps, form_click, form_hint, notice, render_form, split};
use crate::jobs::Runner;
use crate::tui::app::{Cx, Notice};
use crate::tui::screens::system::run;
use crate::tui::screens::tools::ToolsFocus;
use crate::tui::screens::{b, dim_line, s};
use crate::tui::theme::{AMBER, CYAN, DIM, FAINT, MAGENTA, RED, level_color};
use crate::tui::widgets::{Field, Form, FormOutcome, panel};

/// The duration field.
pub const DURATION: usize = 0;
/// The label field.
pub const LABEL: usize = 1;

const NOTES: &[&str] = &[
    "Duration: 5m, 30s, 1h30m, 90s; a bare number is minutes.",
    "Space pauses, x stops. Three beeps at zero. It keeps counting on other tabs.",
];

/// How long the count stays lit, then dark, while it blinks at zero.
const BLINK: Duration = Duration::from_millis(500);

/// Where the timer stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerState {
    Idle,
    /// `remaining` as of the tick at `last`.
    Running {
        remaining: Duration,
        last: Instant,
    },
    Paused {
        remaining: Duration,
    },
    /// Reached zero at `at`.
    Done {
        at: Instant,
    },
}

pub struct TimerPane {
    pub form: Form,
    pub state: TimerState,
    /// The duration started.
    total: Duration,
    /// The label started.
    label: String,
    /// The count is lit (it blinks once done).
    lit: bool,
    beeps: OneShot<()>,
    form_area: Rect,
}

impl Default for TimerPane {
    fn default() -> Self {
        TimerPane {
            form: Form::new(vec![
                Field::text("Duration").with_value("5m"),
                Field::text("Label").with_value("Timer"),
            ]),
            state: TimerState::Idle,
            total: Duration::ZERO,
            label: String::new(),
            lit: true,
            beeps: OneShot::default(),
            form_area: Rect::default(),
        }
    }
}

impl TimerPane {
    /// The form can be edited (the timer is not running, paused or just done).
    pub fn editable(&self) -> bool {
        self.state == TimerState::Idle
    }

    /// Running or paused: quitting would lose it.
    pub fn busy(&self) -> bool {
        matches!(
            self.state,
            TimerState::Running { .. } | TimerState::Paused { .. }
        )
    }

    /// The count is lit (once done it blinks).
    pub fn lit(&self) -> bool {
        self.lit
    }

    /// Reached zero.
    pub fn finished(&self) -> bool {
        matches!(self.state, TimerState::Done { .. })
    }

    /// What is left (as of the last tick); before a start, the duration typed (zero
    /// when it does not parse).
    pub fn remaining(&self) -> Duration {
        match self.state {
            TimerState::Idle => parse_duration(self.form.text(DURATION)).unwrap_or_default(),
            TimerState::Running { remaining, .. } | TimerState::Paused { remaining } => remaining,
            TimerState::Done { .. } => Duration::ZERO,
        }
    }

    /// The count as Timer.ps1 shows it: `MM:SS`, or `HH:MM:SS` from one hour.
    pub fn countdown_text(&self) -> String {
        format_countdown(self.remaining())
    }

    /// Starts from the form at `now`; `false` (the field marked) when the duration
    /// does not parse.
    pub fn start(&mut self, now: Instant) -> bool {
        self.form.set_error(DURATION, None);
        match parse_duration(self.form.text(DURATION)) {
            Ok(d) => {
                self.total = d;
                let label = self.form.text(LABEL).trim();
                self.label = if label.is_empty() { "Timer" } else { label }.to_string();
                self.state = TimerState::Running {
                    remaining: d,
                    last: now,
                };
                self.lit = true;
                true
            }
            Err(e) => {
                let msg = match e {
                    Error::InvalidInput(m) => m,
                    e => e.to_string(),
                };
                self.form.set_error(DURATION, Some(msg));
                self.form.focus = DURATION;
                false
            }
        }
    }

    /// `Space`: pauses a running timer, resumes a paused one (at `now`).
    pub fn toggle_pause(&mut self, now: Instant) -> Option<Notice> {
        match self.state {
            TimerState::Running { remaining, last } => {
                let remaining = remaining.saturating_sub(now.saturating_duration_since(last));
                self.state = TimerState::Paused { remaining };
                Some(notice(format!("{}: paused", self.label), None))
            }
            TimerState::Paused { remaining } => {
                self.state = TimerState::Running {
                    remaining,
                    last: now,
                };
                Some(notice(format!("{}: resumed", self.label), None))
            }
            _ => None,
        }
    }

    /// `x`: stops the timer (or clears the one that ended).
    pub fn stop(&mut self) -> Option<Notice> {
        let was = self.state;
        self.state = TimerState::Idle;
        self.lit = true;
        match was {
            TimerState::Running { .. } | TimerState::Paused { .. } => {
                Some(notice(format!("{}: stopped", self.label), None))
            }
            _ => None,
        }
    }

    /// The tick at `now`: counts down; at zero the beeps start on the runner.
    pub fn on_tick(&mut self, now: Instant, runner: &Runner, ops: &UtilOps) -> Option<Notice> {
        match self.state {
            TimerState::Running { remaining, last } => {
                let remaining = remaining.saturating_sub(now.saturating_duration_since(last));
                if !remaining.is_zero() {
                    self.state = TimerState::Running {
                        remaining,
                        last: now,
                    };
                    return None;
                }
                self.state = TimerState::Done { at: now };
                self.lit = true;
                let beep = ops.beep;
                self.beeps.start(run(runner, move |_| {
                    for i in 0..3 {
                        // No speaker or audio device (CI, RDP): the timer still ends.
                        let _ = beep(1000, 300);
                        if i < 2 {
                            std::thread::sleep(Duration::from_millis(200));
                        }
                    }
                    Ok(())
                }));
                Some(notice(format!("{}: DONE!", self.label), Some(Level::Bad)))
            }
            TimerState::Done { at } => {
                let phase = now.saturating_duration_since(at).as_millis() / BLINK.as_millis();
                self.lit = phase.is_multiple_of(2);
                None
            }
            TimerState::Idle | TimerState::Paused { .. } => None,
        }
    }

    /// The beeps' job ends quietly.
    pub fn poll(&mut self) -> Option<Notice> {
        self.beeps.poll();
        None
    }

    /// `Space` and `x` while the timer is not idle, whatever has the focus; `true`
    /// when used.
    pub fn control_key(&mut self, key: KeyEvent, cx: &mut Cx) -> bool {
        if self.editable() {
            return false;
        }
        match key.code {
            KeyCode::Char(' ') => {
                if let Some(n) = self.toggle_pause(Instant::now()) {
                    cx.notice = Some(n);
                }
            }
            KeyCode::Char('x') => cx.notice = self.stop(),
            _ => return false,
        }
        true
    }

    /// A key while the pane has the focus: the form while idle (`Enter` starts);
    /// otherwise `Enter` restarts a timer that ended.
    pub fn handle(&mut self, key: KeyEvent, focus: &mut ToolsFocus, cx: &mut Cx) {
        if !self.editable() {
            match key.code {
                KeyCode::Esc => *focus = ToolsFocus::List,
                KeyCode::Enter if self.finished() => {
                    self.start(Instant::now());
                }
                _ => {}
            }
            return;
        }
        match self.form.handle(key) {
            FormOutcome::Submit => {
                if self.start(Instant::now()) {
                    cx.notice = Some(notice(
                        format!("{} started: {}", self.label, self.countdown_text()),
                        None,
                    ));
                }
            }
            FormOutcome::Changed => {}
            FormOutcome::Ignored => {
                if key.code == KeyCode::Esc {
                    *focus = ToolsFocus::List;
                }
            }
        }
    }

    pub fn on_mouse(&mut self, m: MouseEvent) -> Option<ToolsFocus> {
        form_click(&mut self.form, self.form_area, m).then_some(ToolsFocus::Form)
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect, focus: bool, stacked: bool) {
        let (form_area, count_area) = split(area, &self.form, NOTES, stacked);
        self.form_area = form_area;
        let editable = self.editable();
        let hint = if editable {
            form_hint(focus, "Enter start · Esc list")
        } else if self.finished() {
            "x clear to edit"
        } else {
            "x stop to edit"
        };
        render_form(
            f,
            form_area,
            &mut self.form,
            ("TIMER", MAGENTA, hint),
            NOTES,
            focus && editable,
        );
        let title = if self.editable() {
            "COUNTDOWN".to_string()
        } else {
            format!("COUNTDOWN · {}", self.label)
        };
        let hint = match self.state {
            TimerState::Idle => "Enter start",
            TimerState::Running { .. } => "Space pause · x stop",
            TimerState::Paused { .. } => "Space resume · x stop",
            TimerState::Done { .. } => "Enter restart · x clear",
        };
        let blk = panel(&title, MAGENTA, Some(hint));
        let inner = blk.inner(count_area).inner(Margin::new(1, 0));
        f.render_widget(blk, count_area);
        self.render_count(f, inner);
    }

    /// The color of the count: by level while it runs, red once done (dark while the
    /// blink is off), dimmed before a start.
    fn count_color(&self) -> Color {
        match self.state {
            TimerState::Idle => DIM,
            TimerState::Paused { .. } => AMBER,
            TimerState::Running { remaining, .. } => {
                level_color(countdown_level(remaining.as_secs_f64()))
            }
            TimerState::Done { .. } if self.lit() => RED,
            TimerState::Done { .. } => FAINT,
        }
    }

    fn render_count(&self, f: &mut Frame, area: Rect) {
        let text = self.countdown_text();
        let color = self.count_color();
        let big = big_lines(&text, usize::from(area.width), color);
        let status = self.status_line();
        let body = u16::try_from(big.len()).unwrap_or(0) + 2;
        let top = area.height.saturating_sub(body) / 2;
        let [_, digits, _, line] = Layout::vertical([
            Constraint::Length(top),
            Constraint::Length(u16::try_from(big.len()).unwrap_or(0)),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(area);
        f.render_widget(
            Paragraph::new(big).alignment(ratatui::layout::Alignment::Center),
            digits,
        );
        f.render_widget(
            Paragraph::new(status).alignment(ratatui::layout::Alignment::Center),
            line,
        );
    }

    fn status_line(&self) -> Line<'static> {
        match self.state {
            TimerState::Idle => dim_line("Enter in the form starts the timer."),
            TimerState::Running { remaining, .. } => {
                let ends = chrono::Local::now()
                    + chrono::Duration::from_std(remaining).unwrap_or(chrono::Duration::zero());
                Line::from(vec![
                    s("Running", CYAN),
                    s(
                        format!(
                            " · {} of {} · ends at {}",
                            self.countdown_text(),
                            format_countdown(self.total),
                            ends.format("%H:%M:%S")
                        ),
                        DIM,
                    ),
                ])
            }
            TimerState::Paused { .. } => {
                Line::from(vec![b("Paused", AMBER), s(" · Space resumes", DIM)])
            }
            TimerState::Done { .. } => Line::from(vec![
                b(format!("{} : DONE!", self.label), RED),
                s(" · Enter restarts · x clears", DIM),
            ]),
        }
    }
}

/// The 3×5 glyphs of the count (`#` lit).
fn glyph(c: char) -> [&'static str; 5] {
    match c {
        '0' => ["###", "# #", "# #", "# #", "###"],
        '1' => [" # ", "## ", " # ", " # ", "###"],
        '2' => ["###", "  #", "###", "#  ", "###"],
        '3' => ["###", "  #", "###", "  #", "###"],
        '4' => ["# #", "# #", "###", "  #", "  #"],
        '5' => ["###", "#  ", "###", "  #", "###"],
        '6' => ["###", "#  ", "###", "# #", "###"],
        '7' => ["###", "  #", "  #", "  #", "  #"],
        '8' => ["###", "# #", "###", "# #", "###"],
        '9' => ["###", "# #", "###", "  #", "###"],
        ':' => [" ", "#", " ", "#", " "],
        _ => ["   ", "   ", "   ", "   ", "   "],
    }
}

/// `text` in large digits that fit `width`: each lit cell two blocks wide, else one;
/// the plain text when even that does not fit.
pub fn big_lines(text: &str, width: usize, color: Color) -> Vec<Line<'static>> {
    let cells: usize = text.chars().map(|c| glyph(c)[0].chars().count()).sum();
    let gaps = text.chars().count().saturating_sub(1);
    let scale = if cells * 2 + gaps * 2 <= width {
        2
    } else if cells + gaps <= width {
        1
    } else {
        return vec![Line::from(b(text.to_string(), color))];
    };
    let style = Style::new().fg(color);
    (0..5)
        .map(|row| {
            let mut out = String::new();
            for (i, c) in text.chars().enumerate() {
                if i > 0 {
                    out.push_str(&" ".repeat(scale));
                }
                for cell in glyph(c)[row].chars() {
                    let px = if cell == '#' { "█" } else { " " };
                    out.push_str(&px.repeat(scale));
                }
            }
            Line::from(Span::styled(out, style))
        })
        .collect()
}
