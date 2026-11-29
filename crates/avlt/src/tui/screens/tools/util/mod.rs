//! Tools → Utilities: what `avlt util` does, as forms with their results.
//!
//! - [`backup`]: a file or folder copied into a new dated folder (never overwriting).
//! - [`search`]: files and folders by name; `Enter` opens one, `c` copies its path.
//! - [`weather`]: the wttr.in report, asked for without colors.
//! - [`timer`]: a countdown on the app's tick, three beeps at zero.
//!
//! Every platform and file system call runs on the runner, through [`UtilOps`], so tests
//! swap in doubles (and [`Default`] is inert in tests: nothing copies, searches, opens,
//! fetches or beeps from a test that forgot its doubles).

pub mod backup;
pub mod search;
pub mod timer;
pub mod weather;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use avlt_core::Result;
use avlt_core::sys::format::Level;
use avlt_core::sys::model::{BackupReport, SearchHit};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Color;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use self::backup::BackupPane;
use self::search::SearchPane;
use self::timer::TimerPane;
use self::weather::WeatherPane;
use super::{Tool, ToolsFocus};
use crate::jobs::{Job, Msg, Runner};
use crate::tui::app::{Cx, Notice};
use crate::tui::screens::network::edit::wrap;
use crate::tui::screens::{focused, s};
use crate::tui::theme::DIM;
use crate::tui::widgets::{Form, VALUE_W, panel};

/// What the utilities call on the system. [`UtilOps::system`] in the app.
#[derive(Clone, Copy)]
pub struct UtilOps {
    /// Source, destination folder, time stamp.
    pub backup: fn(&Path, &Path, &str) -> Result<BackupReport>,
    /// Folder, pattern, the cancel flag (a walk of a whole drive stops when it is set).
    pub search: fn(&Path, &str, &AtomicBool) -> Result<Vec<SearchHit>>,
    /// The folder searched when none is typed.
    pub user_dir: fn() -> Result<PathBuf>,
    pub open_path: fn(&Path) -> Result<()>,
    /// Shows a file selected in Explorer (for programs: never run from Search).
    pub reveal_path: fn(&Path) -> Result<()>,
    /// The city of `avlt.toml` (read on the runner).
    pub weather_city: fn() -> Result<String>,
    /// The report at a wttr.in URL.
    pub fetch_weather: fn(&str) -> Result<String>,
    /// Frequency (Hz), duration (ms).
    pub beep: fn(u32, u32) -> Result<()>,
}

impl UtilOps {
    /// The real ones.
    #[cfg_attr(test, allow(dead_code))]
    pub fn system() -> UtilOps {
        use avlt_core::sys::fsops;
        use avlt_platform::sys as psys;
        UtilOps {
            backup: fsops::backup,
            search: fsops::search_cancellable,
            user_dir,
            open_path: psys::open_path,
            reveal_path: psys::reveal_path,
            weather_city: || crate::cli::env::load_config().map(|c| c.weather_city().to_string()),
            fetch_weather: psys::fetch_weather,
            beep: psys::beep,
        }
    }
}

/// The user's folder: `%USERPROFILE%`, else `$HOME`.
#[cfg_attr(test, allow(dead_code))]
fn user_dir() -> Result<PathBuf> {
    ["USERPROFILE", "HOME"]
        .iter()
        .filter_map(std::env::var_os)
        .find(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| avlt_core::Error::InvalidInput("no user folder found; type a folder".into()))
}

impl Default for UtilOps {
    #[cfg(not(test))]
    fn default() -> Self {
        UtilOps::system()
    }

    #[cfg(test)]
    fn default() -> Self {
        fn no<T>() -> Result<T> {
            Err(avlt_core::Error::Other("not in tests".into()))
        }
        UtilOps {
            backup: |_, _, _| no(),
            search: |_, _, _| no(),
            user_dir: no,
            open_path: |_| no(),
            reveal_path: |_| no(),
            weather_city: no,
            fetch_weather: |_| no(),
            beep: |_, _| no(),
        }
    }
}

/// A one-shot job on the runner, polled with [`Job::drain_ended`] so one that dies
/// without posting its result still ends.
pub struct OneShot<T> {
    job: Option<Job<Msg<T>>>,
}

impl<T> Default for OneShot<T> {
    fn default() -> Self {
        OneShot { job: None }
    }
}

impl<T> OneShot<T> {
    /// Starts `job`. One still running is cancelled first (see [`OneShot::cancel`]) and
    /// its result never arrives.
    pub fn start(&mut self, job: Job<Msg<T>>) {
        self.cancel();
        self.job = Some(job);
    }

    /// Cancels the running job, if any: its cancel flag is set (blocking work stops only
    /// where it checks the flag; the rest runs to its end on the runner) and its result
    /// is dropped. `true` when one was running.
    pub fn cancel(&mut self) -> bool {
        match self.job.take() {
            Some(job) => {
                job.cancel();
                true
            }
            None => false,
        }
    }

    /// The result, once, when the job has ended.
    pub fn poll(&mut self) -> Option<std::result::Result<T, String>> {
        let (msgs, ended) = self.job.as_ref()?.drain_ended();
        let result = msgs.into_iter().find_map(|m| match m {
            Msg::Finished(r) => Some(r),
            Msg::Progress { .. } => None,
        });
        let result = match (result, ended) {
            (Some(r), _) => r,
            (None, true) => Err("the job stopped unexpectedly".to_string()),
            (None, false) => return None,
        };
        self.job = None;
        Some(result)
    }
}

/// A notice in `level`.
pub fn notice(text: impl Into<String>, level: Option<Level>) -> Notice {
    Notice {
        text: text.into(),
        level,
    }
}

/// A typed path as a path, without the blanks and the double quotes around it (Windows
/// Terminal quotes a dropped file); `None` when nothing is left.
pub fn typed_path(text: &str) -> Option<PathBuf> {
    let t = text.trim().trim_matches('"').trim();
    (!t.is_empty()).then(|| PathBuf::from(t))
}

/// `bytes` as `512 B`, `1.5 KB`, `12.3 MB`, `1.20 GB`.
pub fn size_text(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB {
        format!("{bytes} B")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else {
        format!("{:.2} GB", b / (KB * KB * KB))
    }
}

/// `text` wrapped to `width`, each line in `color`, after `indent` spaces.
pub fn wrapped(text: &str, width: u16, indent: usize, color: Color) -> Vec<Line<'static>> {
    let w = usize::from(width).saturating_sub(indent).max(8);
    text.lines()
        .flat_map(|l| {
            let parts = wrap(l, w);
            if parts.is_empty() {
                vec![String::new()]
            } else {
                parts
            }
        })
        .map(|l| Line::from(s(format!("{}{l}", " ".repeat(indent)), color)))
        .collect()
}

/// The narrowest form panel beside the result.
const FORM_MIN_W: u16 = 46;

/// The form panel and the result: side by side, or (`stacked`) the form over the result.
pub fn split(area: Rect, form: &Form, notes: &[&str], stacked: bool) -> (Rect, Rect) {
    if stacked {
        let want = form_height(form, notes, area.width.saturating_sub(4)).saturating_add(2);
        let max = area.height / 2;
        let [a, b] =
            Layout::vertical([Constraint::Length(want.min(max)), Constraint::Fill(1)]).areas(area);
        (a, b)
    } else {
        let label = form
            .fields
            .iter()
            .map(|f| f.label.chars().count())
            .max()
            .unwrap_or(0);
        let need = u16::try_from(4 + 2 + label + 2).unwrap_or(u16::MAX) + VALUE_W;
        let w = need.max(FORM_MIN_W).min(area.width.saturating_mul(3) / 5);
        let [a, b] = Layout::horizontal([Constraint::Length(w), Constraint::Fill(1)]).areas(area);
        (a, b)
    }
}

/// Rows the fields (and their errors), a blank and the notes take at `width`.
fn form_height(form: &Form, notes: &[&str], width: u16) -> u16 {
    let fields: usize = form
        .fields
        .iter()
        .map(|f| 1 + usize::from(f.error.is_some()))
        .sum();
    let notes: usize = notes
        .iter()
        .map(|n| wrap(n, usize::from(width).max(8)).len())
        .sum();
    u16::try_from(fields + 1 + notes).unwrap_or(u16::MAX)
}

/// The hint of a form panel: `focused` (`Enter copy · Esc list`) while it has the
/// focus, else `Enter edit`.
pub fn form_hint(focus: bool, focused: &'static str) -> &'static str {
    if focus { focused } else { "Enter edit" }
}

/// Draws `form` in a panel titled `title` with `hint`, its notes under the fields.
pub fn render_form(
    f: &mut Frame,
    area: Rect,
    form: &mut Form,
    (title, color, hint): (&str, Color, &str),
    notes: &[&str],
    focus: bool,
) {
    let blk = focused(panel(title, color, Some(hint)), focus);
    let inner = blk.inner(area).inner(Margin::new(1, 0));
    f.render_widget(blk, area);
    let rows: u16 = form
        .fields
        .iter()
        .map(|fl| 1 + u16::from(fl.error.is_some()))
        .sum();
    let [body, notes_area] =
        Layout::vertical([Constraint::Length(rows), Constraint::Fill(1)]).areas(inner);
    form.render_focused(f, body, focus);
    let mut lines = vec![Line::default()];
    for n in notes {
        lines.extend(wrapped(n, notes_area.width, 0, DIM));
    }
    f.render_widget(Paragraph::new(lines), notes_area);
}

/// A click on a form drawn in `area`: focuses the field; `true` for a left click.
pub fn form_click(form: &mut Form, area: Rect, m: MouseEvent) -> bool {
    if !area.contains(Position::new(m.column, m.row)) {
        return false;
    }
    form.on_mouse(m);
    m.kind == MouseEventKind::Down(MouseButton::Left)
}

/// The four utilities, each keeping its values while another tool is shown.
#[derive(Default)]
pub struct Utils {
    pub ops: UtilOps,
    pub backup: BackupPane,
    pub search: SearchPane,
    pub weather: WeatherPane,
    pub timer: TimerPane,
}

impl Utils {
    /// `tool`'s form takes every key (it has a field to type into).
    pub fn text_focus(&self, tool: Tool) -> bool {
        match tool {
            Tool::Backup => self.backup.form.text_focus(),
            Tool::Search => self.search.form.text_focus(),
            Tool::Weather => self.weather.form.text_focus(),
            Tool::Timer => self.timer.editable() && self.timer.form.text_focus(),
            _ => false,
        }
    }

    /// A backup copies, or the timer runs (or is paused): quitting would cut it short.
    pub fn busy(&self) -> bool {
        self.backup.busy() || self.timer.busy()
    }

    /// Brings the jobs' results in; the notice of the last one that ended.
    pub fn poll(&mut self) -> Option<Notice> {
        let mut out = None;
        for n in [
            self.backup.poll(),
            self.search.poll(),
            self.weather.poll(),
            self.timer.poll(),
        ]
        .into_iter()
        .flatten()
        {
            out = Some(n);
        }
        out
    }

    /// The app's tick: the timer counts down (whatever tab is shown).
    pub fn on_tick(&mut self, now: Instant, runner: &Runner) -> Option<Notice> {
        let ops = self.ops;
        self.timer.on_tick(now, runner, &ops)
    }

    /// A key for `tool` while its pane has the focus (`focus` is not the list).
    pub fn handle(&mut self, tool: Tool, key: KeyEvent, focus: &mut ToolsFocus, cx: &mut Cx) {
        let ops = self.ops;
        match tool {
            Tool::Backup => self.backup.handle(key, focus, &ops, cx),
            Tool::Search => self.search.handle(key, focus, &ops, cx),
            Tool::Weather => self.weather.handle(key, focus, &ops, cx),
            Tool::Timer => self.timer.handle(key, focus, cx),
            _ => *focus = ToolsFocus::List,
        }
    }

    /// A click or the wheel on `tool`'s pane; what it focuses.
    pub fn on_mouse(&mut self, tool: Tool, m: MouseEvent) -> Option<ToolsFocus> {
        match tool {
            Tool::Backup => self.backup.on_mouse(m),
            Tool::Search => self.search.on_mouse(m),
            Tool::Weather => self.weather.on_mouse(m),
            Tool::Timer => self.timer.on_mouse(m),
            _ => None,
        }
    }

    /// Draws `tool`'s pane.
    pub fn render(
        &mut self,
        tool: Tool,
        f: &mut Frame,
        area: Rect,
        focus: ToolsFocus,
        stacked: bool,
    ) {
        match tool {
            Tool::Backup => self
                .backup
                .render(f, area, focus == ToolsFocus::Form, stacked),
            Tool::Search => self.search.render(f, area, focus, stacked),
            Tool::Weather => self
                .weather
                .render(f, area, focus == ToolsFocus::Form, stacked),
            Tool::Timer => self
                .timer
                .render(f, area, focus == ToolsFocus::Form, stacked),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
