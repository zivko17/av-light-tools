//! The display-mode change (the `sys monitors-arrange` steps): display, resolution,
//! refresh rate, then a [`Confirm`] whose focus starts on Cancel and that confirms only
//! once drawn. The Video tab opens it with `m` (System's `m` goes there).
//!
//! Safety: nothing changes until the dialog is confirmed; the change runs on the runner
//! with `set_mode(device, mode, false)`, which asks the driver first (`CDS_TEST`) and
//! changes nothing if it refuses.

use avlt_core::sys::display::{pick_mode, refresh_rates, resolutions};
use avlt_core::sys::format::Level;
use avlt_core::sys::model::{Display, DisplayMode, ModeChange};
use avlt_platform::sys as psys;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};

use super::system::{finished, overlay_box, run};
use super::{b, dim_line, s, slot_line};
use crate::jobs::Task;
use crate::tui::app::{Cx, Notice};
use crate::tui::feeds::Feeds;
use crate::tui::theme::{CYAN, DIM, FG, SEL};
use crate::tui::widgets::{Confirm, ListState};

/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;

/// Where the display-mode choice stands.
#[derive(Debug, Clone, PartialEq)]
pub enum ModeStep {
    Display,
    Resolution(Display),
    Rate(Display, (u32, u32)),
}

/// What the dialog leads to once confirmed: this mode on this display.
#[derive(Debug, Clone, PartialEq)]
pub struct ModeAction {
    pub device_name: String,
    /// `Display 1 · DELL U2723QE`, for the result.
    pub label: String,
    pub mode: DisplayMode,
}

/// `3840×2160 @ 60 Hz`.
pub fn mode_text(m: DisplayMode) -> String {
    format!("{}×{} @ {} Hz", m.width, m.height, m.refresh_hz)
}

/// `Display 1 · DELL U2723QE`.
fn display_label(d: &Display) -> String {
    format!("Display {} · {}", d.index, d.name)
}

/// A notice in `level`.
fn notice(text: impl Into<String>, level: Level) -> Notice {
    Notice {
        text: text.into(),
        level: Some(level),
    }
}

/// The rows of the current mode step, as text.
fn mode_items(step: &ModeStep, feeds: &Feeds) -> Vec<String> {
    match step {
        ModeStep::Display => feeds
            .displays
            .ready()
            .map(|list| {
                list.iter()
                    .map(|d| {
                        let cur = d.current.map_or_else(|| "—".to_string(), mode_text);
                        let primary = if d.primary { "  primary" } else { "" };
                        format!("{:<3}{:<24}{cur}{primary}", d.index, d.name)
                    })
                    .collect()
            })
            .unwrap_or_default(),
        ModeStep::Resolution(d) => resolutions(&d.modes)
            .iter()
            .map(|(w, h)| format!("{w}×{h}"))
            .collect(),
        ModeStep::Rate(d, (w, h)) => refresh_rates(&d.modes, *w, *h)
            .iter()
            .map(|r| format!("{r} Hz"))
            .collect(),
    }
}

/// What the pane calls on the system. [`ModeOps::system`] in the app; [`Default`] is
/// inert in tests, so no test changes a display mode.
#[derive(Clone, Copy)]
pub struct ModeOps {
    /// Device name, mode, test only (`CDS_TEST`).
    pub set_mode: fn(&str, DisplayMode, bool) -> avlt_core::Result<ModeChange>,
}

impl ModeOps {
    /// The real one: `avlt_platform::sys::set_mode`.
    #[cfg_attr(test, allow(dead_code))]
    pub fn system() -> ModeOps {
        ModeOps {
            set_mode: psys::set_mode,
        }
    }
}

impl Default for ModeOps {
    #[cfg(not(test))]
    fn default() -> Self {
        ModeOps::system()
    }

    /// Nothing reaches the system from a test that forgot its doubles.
    #[cfg(test)]
    fn default() -> Self {
        ModeOps {
            set_mode: |_, _, _| Err(avlt_core::Error::Other("not in tests".into())),
        }
    }
}

/// The mode box, its dialog and the change job.
#[derive(Default)]
pub struct ModePane {
    pub(crate) ops: ModeOps,
    step: Option<ModeStep>,
    list: ListState,
    /// Where the list rows were drawn, for clicks, and how many there are.
    body: Rect,
    len: usize,
    pub(crate) confirm: Option<Confirm<ModeAction>>,
    change: Task<ModeChange>,
    /// The display the running change is for.
    label: String,
}

impl ModePane {
    /// The box is open.
    pub fn is_open(&self) -> bool {
        self.step.is_some()
    }

    /// The box or its dialog is open: they take every key.
    pub fn text_focus(&self) -> bool {
        self.step.is_some() || self.confirm.is_some()
    }

    /// A mode change runs.
    pub fn busy(&self) -> bool {
        self.change.is_running()
    }

    /// The step shown.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn step(&self) -> Option<&ModeStep> {
        self.step.as_ref()
    }

    /// What the open dialog would do.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn pending(&self) -> Option<&ModeAction> {
        self.confirm.as_ref().map(|c| &c.action)
    }

    /// Opens the box on its first step, display row `at` (else the first) selected.
    pub fn open(&mut self, at: Option<usize>) {
        self.confirm = None;
        self.set_step(ModeStep::Display, at);
    }

    /// Leaving the tab: the box and the dialog close (as Cancel). A change goes on.
    pub fn leave(&mut self) {
        self.step = None;
        self.confirm = None;
    }

    /// The notice of a mode change that just finished.
    pub fn poll(&mut self) -> Option<Notice> {
        finished(&mut self.change).map(|r| match r {
            Ok(c) if c.restart_required => notice(
                format!(
                    "{} set on {}; Windows needs a restart to apply it",
                    mode_text(c.mode),
                    self.label
                ),
                Level::Warn,
            ),
            Ok(c) => notice(
                format!("{} now runs at {}", self.label, mode_text(c.mode)),
                Level::Good,
            ),
            Err(e) => notice(format!("Mode not changed: {e}"), Level::Bad),
        })
    }

    /// A key while the box or its dialog is open.
    pub fn handle(&mut self, key: KeyEvent, feeds: &Feeds, cx: &mut Cx) {
        if let Some(dialog) = &mut self.confirm {
            if let Some(answer) = dialog.handle(key) {
                self.confirm = None;
                if let Some(action) = answer {
                    self.run_action(action, cx);
                }
            }
            return;
        }
        if let Some(step) = self.step.clone() {
            self.mode_key(key, step, feeds, cx);
        }
    }

    /// The steps: display, resolution, refresh rate, then the dialog.
    fn mode_key(&mut self, key: KeyEvent, step: ModeStep, feeds: &Feeds, cx: &mut Cx) {
        let len = mode_items(&step, feeds).len();
        let sel = self.list.selected();
        match (key.code, step) {
            (KeyCode::Esc, ModeStep::Display) => self.step = None,
            (KeyCode::Esc, ModeStep::Resolution(d)) => {
                let list = feeds.displays.ready().map(Vec::as_slice).unwrap_or(&[]);
                let at = list.iter().position(|x| x.device_name == d.device_name);
                self.set_step(ModeStep::Display, at);
            }
            (KeyCode::Esc, ModeStep::Rate(d, res)) => {
                let at = resolutions(&d.modes).iter().position(|&r| r == res);
                self.set_step(ModeStep::Resolution(d), at);
            }
            (KeyCode::Enter, ModeStep::Display) => {
                let list = feeds.displays.ready().map(Vec::as_slice).unwrap_or(&[]);
                let Some(d) = sel.and_then(|i| list.get(i)) else {
                    return;
                };
                if d.modes.is_empty() {
                    cx.notice = Some(notice(
                        format!("{} reports no modes", display_label(d)),
                        Level::Warn,
                    ));
                    return;
                }
                let current = d.current.map(|m| (m.width, m.height));
                let at = resolutions(&d.modes)
                    .iter()
                    .position(|&r| Some(r) == current);
                self.set_step(ModeStep::Resolution(d.clone()), at);
            }
            (KeyCode::Enter, ModeStep::Resolution(d)) => {
                let res = resolutions(&d.modes);
                let Some(&(w, h)) = sel.and_then(|i| res.get(i)) else {
                    return;
                };
                let current = d
                    .current
                    .filter(|m| (m.width, m.height) == (w, h))
                    .map(|m| m.refresh_hz);
                let at = refresh_rates(&d.modes, w, h)
                    .iter()
                    .position(|&r| Some(r) == current);
                self.set_step(ModeStep::Rate(d, (w, h)), at);
            }
            (KeyCode::Enter, ModeStep::Rate(d, (w, h))) => {
                let rates = refresh_rates(&d.modes, w, h);
                let Some(&hz) = sel.and_then(|i| rates.get(i)) else {
                    return;
                };
                match pick_mode(&d.modes, w, h, Some(hz)) {
                    Ok(mode) => self.ask_mode(&d, mode),
                    Err(e) => cx.notice = Some(notice(e.to_string(), Level::Bad)),
                }
            }
            (code, _) => move_list(&mut self.list, code, len),
        }
    }

    /// Moves to `step` with row `at` (else the first) selected.
    fn set_step(&mut self, step: ModeStep, at: Option<usize>) {
        self.step = Some(step);
        self.list = ListState::default();
        self.list.select(Some(at.unwrap_or(0)));
    }

    fn ask_mode(&mut self, d: &Display, mode: DisplayMode) {
        let from = d.current.map_or_else(|| "—".to_string(), mode_text);
        self.confirm = Some(Confirm::new(
            "Change display mode?",
            vec![
                Line::styled(display_label(d), Style::new().fg(FG)),
                Line::from(vec![s(from, DIM), s(" → ", DIM), b(mode_text(mode), FG)]),
                Line::styled(
                    "The driver checks the mode first; a mode it",
                    Style::new().fg(DIM),
                ),
                Line::styled("rejects changes nothing.", Style::new().fg(DIM)),
            ],
            "Apply",
            ModeAction {
                device_name: d.device_name.clone(),
                label: display_label(d),
                mode,
            },
        ));
    }

    /// Carries out the confirmed change.
    fn run_action(&mut self, action: ModeAction, cx: &mut Cx) {
        if self.change.is_running() {
            return;
        }
        let ModeAction {
            device_name,
            label,
            mode,
        } = action;
        self.step = None;
        self.label = label;
        // `set_mode` asks the driver first (CDS_TEST) and changes nothing if it refuses.
        let set_mode = self.ops.set_mode;
        self.change
            .start(run(cx.runner, move |_| set_mode(&device_name, mode, false)));
    }

    /// A click answers the dialog when open; else a click on a row selects it and the
    /// wheel moves the selection.
    pub fn on_mouse(&mut self, m: MouseEvent, cx: &mut Cx) {
        if let Some(dialog) = &mut self.confirm {
            if let Some(answer) = dialog.on_mouse(m) {
                self.confirm = None;
                if let Some(action) = answer {
                    self.run_action(action, cx);
                }
            }
            return;
        }
        if self.step.is_none() {
            return;
        }
        let len = self.len;
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if self.body.contains(Position::new(m.column, m.row))
                    && let Some(row) = self.list.row_at(self.body, m.row, len)
                {
                    self.list.select(Some(row));
                }
            }
            MouseEventKind::ScrollDown => self.list.move_by(WHEEL_ROWS, len),
            MouseEventKind::ScrollUp => self.list.move_by(-WHEEL_ROWS, len),
            _ => {}
        }
    }

    /// Draws the open box centered in `area` (the tab's body), and the dialog on top.
    pub fn render(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds) {
        self.body = Rect::default();
        self.len = 0;
        if let Some(step) = self.step.clone() {
            let inner = overlay_box(
                f,
                area,
                "DISPLAY MODE",
                "↑↓ move · ⏎ next · Esc back",
                72,
                16,
            );
            self.render_step(f, inner, &step, feeds);
        }
        if let Some(dialog) = &mut self.confirm {
            dialog.render(f, area);
        }
    }

    fn render_step(&mut self, f: &mut Frame, inner: Rect, step: &ModeStep, feeds: &Feeds) {
        let heading = match step {
            ModeStep::Display => {
                if let Some(line) = slot_line(&feeds.displays) {
                    return f.render_widget(Paragraph::new(line), inner);
                }
                "Display".to_string()
            }
            ModeStep::Resolution(d) => format!("Resolution · {}", display_label(d)),
            ModeStep::Rate(d, (w, h)) => format!("Refresh rate · {w}×{h} · {}", display_label(d)),
        };
        let [head, list] =
            Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(inner);
        f.render_widget(Paragraph::new(Line::from(s(heading, DIM))), head);
        let items = mode_items(step, feeds);
        if items.is_empty() {
            return f.render_widget(Paragraph::new(dim_line("No displays")), list);
        }
        let len = items.len();
        let rows: Vec<Row> = items
            .into_iter()
            .map(|t| Row::new(vec![Cell::from(s(t, FG))]))
            .collect();
        self.list.clamp(len);
        self.list.scroll_into_view(usize::from(list.height));
        self.body = list;
        self.len = len;
        let mut ts = self.list.table_state();
        f.render_stateful_widget(
            Table::new(rows, [Constraint::Fill(1)])
                .row_highlight_style(Style::new().bg(SEL))
                .highlight_symbol(Span::styled("▌", Style::new().fg(CYAN))),
            list,
            &mut ts,
        );
    }
}

/// `↑↓`, Page Up/Down, Home/End in the list.
fn move_list(list: &mut ListState, code: KeyCode, len: usize) {
    match code {
        KeyCode::Up => list.select_prev(len),
        KeyCode::Down => list.select_next(len),
        KeyCode::PageUp => list.select_page(len, 5, false),
        KeyCode::PageDown => list.select_page(len, 5, true),
        KeyCode::Home => list.select_home(len),
        KeyCode::End => list.select_end(len),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ratatui::crossterm::event::KeyModifiers;

    use super::*;
    use crate::jobs::{NoWake, Runner};
    use crate::tui::screens::sample;
    use crate::tui::test_util::draw_with;

    fn runner() -> Runner {
        Runner::new(Arc::new(NoWake), "t").unwrap()
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ch(c: char) -> KeyEvent {
        key(KeyCode::Char(c))
    }

    /// Sends `keys` to the pane; returns the last notice.
    fn press(pane: &mut ModePane, feeds: &Feeds, runner: &Runner, keys: &[KeyEvent]) {
        let mut cx = Cx {
            runner,
            admin: false,
            effects: Vec::new(),
            notice: None,
        };
        for &k in keys {
            pane.handle(k, feeds, &mut cx);
        }
        assert!(cx.effects.is_empty());
    }

    fn draw(pane: &mut ModePane, feeds: &Feeds, w: u16, h: u16) -> String {
        draw_with(w, h, |f| pane.render(f, f.area(), feeds))
    }

    /// Where `text` is drawn: (column, row).
    fn at_text(s: &str, text: &str) -> (u16, u16) {
        let (y, line) = s
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains(text))
            .unwrap_or_else(|| panic!("no {text:?} in\n{s}"));
        let x = line[..line.find(text).unwrap()].chars().count();
        (u16::try_from(x).unwrap(), u16::try_from(y).unwrap())
    }

    fn mouse_at(kind: MouseEventKind, (column, row): (u16, u16)) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    /// The pane as `m` opens it, over the sample feeds.
    fn sample_pane() -> (ModePane, Feeds) {
        let mut pane = ModePane::default();
        pane.open(None);
        (pane, sample::feeds())
    }

    #[test]
    fn display_mode_steps() {
        let r = runner();
        let (mut pane, feeds) = sample_pane();
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(
            s.contains("DISPLAY MODE") && s.contains("Barco E2 Input"),
            "{s}"
        );
        // Display 1, then 2560×1440, then its only rate.
        press(&mut pane, &feeds, &r, &[key(KeyCode::Enter)]);
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(s.contains("1920×1080"), "{s}");
        press(
            &mut pane,
            &feeds,
            &r,
            &[key(KeyCode::Down), key(KeyCode::Enter)],
        );
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(s.contains("60 Hz"), "{s}");
        // Esc goes back a step, Enter forward again.
        press(
            &mut pane,
            &feeds,
            &r,
            &[key(KeyCode::Esc), key(KeyCode::Enter)],
        );
        press(&mut pane, &feeds, &r, &[key(KeyCode::Enter)]);
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(s.contains("Change display mode?"), "{s}");
        assert!(s.contains("2560×1440 @ 60 Hz"), "{s}");
        assert_eq!(
            pane.pending(),
            Some(&ModeAction {
                device_name: r"\\.\DISPLAY1".into(),
                label: "Display 1 · DELL U2723QE".into(),
                mode: DisplayMode {
                    width: 2560,
                    height: 1440,
                    refresh_hz: 60,
                },
            })
        );
        press(&mut pane, &feeds, &r, &[key(KeyCode::Esc)]);
        assert!(pane.confirm.is_none());
        assert!(!pane.busy());
        // Esc back to the first step, then Esc closes the box.
        press(
            &mut pane,
            &feeds,
            &r,
            &[key(KeyCode::Esc), key(KeyCode::Esc)],
        );
        assert_eq!(pane.step(), Some(&ModeStep::Display));
        press(&mut pane, &feeds, &r, &[key(KeyCode::Esc)]);
        assert!(!pane.text_focus());
    }

    #[test]
    fn mode_click_sticks() {
        let r = runner();
        let mut cx = Cx {
            runner: &r,
            admin: false,
            effects: Vec::new(),
            notice: None,
        };
        let click = MouseEventKind::Down(MouseButton::Left);
        // A click on Display 2, a frame, Enter: its resolutions.
        let (mut pane, feeds) = sample_pane();
        let s = draw(&mut pane, &feeds, 170, 48);
        pane.on_mouse(mouse_at(click, at_text(&s, "Barco E2 Input")), &mut cx);
        draw(&mut pane, &feeds, 170, 48);
        press(&mut pane, &feeds, &r, &[key(KeyCode::Enter)]);
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(s.contains("Resolution · Display 2"), "{s}");
    }

    #[test]
    fn mode_confirm_starts_on_cancel_and_needs_a_frame() {
        let r = runner();
        let (mut pane, feeds) = sample_pane();
        // Enter through the steps and `y` in one batch: the dialog was never drawn.
        let mut keys = vec![key(KeyCode::Enter); 3];
        keys.push(ch('y'));
        press(&mut pane, &feeds, &r, &keys);
        assert!(pane.pending().is_some());
        assert!(!pane.busy());
        // Drawn, Enter is Cancel: nothing runs.
        draw(&mut pane, &feeds, 100, 30);
        press(&mut pane, &feeds, &r, &[key(KeyCode::Enter)]);
        assert!(pane.pending().is_none());
        assert!(!pane.busy());
        // The box stays at the rate step.
        assert!(matches!(pane.step(), Some(ModeStep::Rate(..))));
    }

    static CHANGES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// The default ops never change a mode in tests; a confirmed change goes through the
    /// pane's ops (a double here), for real (not `CDS_TEST` only), on the runner.
    #[test]
    fn mode_change_runs_through_ops() {
        let mode = DisplayMode {
            width: 1920,
            height: 1080,
            refresh_hz: 60,
        };
        let err = (ModeOps::default().set_mode)("\\\\.\\DISPLAY1", mode, true).unwrap_err();
        assert!(err.to_string().contains("not in tests"), "{err}");
        let r = runner();
        let (mut pane, feeds) = sample_pane();
        pane.ops = ModeOps {
            set_mode: |_, _, test_only| {
                assert!(!test_only);
                CHANGES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Err(avlt_core::Error::Other("double".into()))
            },
        };
        press(&mut pane, &feeds, &r, &[key(KeyCode::Enter); 3]);
        draw(&mut pane, &feeds, 170, 48);
        press(&mut pane, &feeds, &r, &[ch('y')]);
        assert!(pane.busy());
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let n = loop {
            if let Some(n) = pane.poll() {
                break n;
            }
            assert!(std::time::Instant::now() < end, "timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(n.text.contains("Mode not changed: double"), "{n:?}");
        assert_eq!(CHANGES.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn mode_renders_loading_failed_and_open_at() {
        let mut pane = ModePane::default();
        let mut feeds = Feeds::default();
        // Closed: nothing drawn.
        assert!(!draw(&mut pane, &feeds, 100, 30).contains("DISPLAY MODE"));
        pane.open(Some(2));
        assert!(draw(&mut pane, &feeds, 100, 30).contains('…'));
        feeds.displays = crate::tui::feeds::Slot::Failed("boom".into());
        assert!(draw(&mut pane, &feeds, 100, 30).contains("boom"));
        // Enter on nothing does nothing.
        press(&mut pane, &feeds, &runner(), &[key(KeyCode::Enter)]);
        assert_eq!(pane.step(), Some(&ModeStep::Display));
        // Opened at row 2: NovaStar.
        let feeds = sample::feeds();
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(
            s.lines()
                .any(|l| l.contains("▌") && l.contains("NovaStar MCTRL4K")),
            "{s}"
        );
        pane.leave();
        assert!(!pane.text_focus());
    }
}
