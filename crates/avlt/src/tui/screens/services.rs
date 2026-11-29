//! The audio services and their restart: the SERVICES pane of the Audio tab (System's
//! `a` opens it).
//!
//! Safety: the selection is kept by service name (the list is read again every few
//! seconds) and `Enter` looks the service up by that name; the restart goes through a
//! [`Confirm`] whose focus starts on Cancel and that confirms only once drawn. Without
//! administrator rights the dialog offers "Relaunch as administrator" instead. Restarting
//! a Dante service warns that Dante audio drops while it restarts.

use avlt_core::sys::format::Level;
use avlt_core::sys::is_dante_service;
use avlt_core::sys::model::ServiceStatus;
use avlt_platform::sys as psys;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table};

use super::system::{finished, run};
use super::{b, dim_line, focused, s, slot_line};
use crate::jobs::Task;
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::feeds::{Feeds, Slot};
use crate::tui::theme::{AMBER, CYAN, DIM, FG, GREEN, MAGENTA, SEL};
use crate::tui::widgets::{Confirm, ListState, panel};

/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;

/// What the restart dialog leads to once confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceAction {
    /// Restart the service of this name.
    Restart(String),
    /// Start avlt again as administrator (restarting needs it).
    RelaunchAdmin,
}

/// What the pane calls on the system. [`ServicesOps::system`] in the app; [`Default`] is
/// inert in tests, so no test (on an administrator CI runner above all) restarts a service.
#[derive(Clone, Copy)]
pub struct ServicesOps {
    pub restart: fn(&str) -> avlt_core::Result<ServiceStatus>,
}

impl ServicesOps {
    /// The real one: `avlt_platform::sys::restart_service`.
    #[cfg_attr(test, allow(dead_code))]
    pub fn system() -> ServicesOps {
        ServicesOps {
            restart: psys::restart_service,
        }
    }
}

impl Default for ServicesOps {
    #[cfg(not(test))]
    fn default() -> Self {
        ServicesOps::system()
    }

    /// Nothing reaches the system from a test that forgot its doubles.
    #[cfg(test)]
    fn default() -> Self {
        ServicesOps {
            restart: |_| Err(avlt_core::Error::Other("not in tests".into())),
        }
    }
}

/// The services list, its dialog and the restart job.
#[derive(Default)]
pub struct ServicesPane {
    pub(crate) ops: ServicesOps,
    list: ListState,
    /// The selected service, by name (the list is read again every few seconds).
    sel: Option<String>,
    /// Where the pane and its rows were drawn, for the mouse, and how many rows.
    area: Rect,
    body: Rect,
    len: usize,
    pub(crate) confirm: Option<Confirm<ServiceAction>>,
    restart: Task<ServiceStatus>,
}

/// The services of the feed (none while loading or after an error).
fn services(feeds: &Feeds) -> &[ServiceStatus] {
    feeds.audio_services.ready().map_or(&[][..], Vec::as_slice)
}

/// A notice in `level`.
fn notice(text: impl Into<String>, level: Level) -> Notice {
    Notice {
        text: text.into(),
        level: Some(level),
    }
}

impl ServicesPane {
    /// The restart dialog is open: it takes every key.
    pub fn text_focus(&self) -> bool {
        self.confirm.is_some()
    }

    /// A restart runs.
    pub fn busy(&self) -> bool {
        self.restart.is_running()
    }

    /// The selected service's name.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn selected_name(&self) -> Option<&str> {
        self.sel.as_deref()
    }

    /// What the open dialog would do.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn pending(&self) -> Option<&ServiceAction> {
        self.confirm.as_ref().map(|c| &c.action)
    }

    /// The list from its top, no dialog (System's `a`).
    pub fn reset(&mut self) {
        self.list = ListState::default();
        self.list.select(Some(0));
        self.sel = None;
        self.confirm = None;
    }

    /// Leaving the tab: the dialog closes (as Cancel).
    pub fn leave(&mut self) {
        self.confirm = None;
    }

    /// The notice of a restart that just finished.
    pub fn poll(&mut self) -> Option<Notice> {
        finished(&mut self.restart).map(|r| match r {
            Ok(s) => notice(format!("{} restarted: {}", s.name, s.status), Level::Good),
            Err(e) => notice(format!("Cannot restart the service: {e}"), Level::Bad),
        })
    }

    /// Keeps the list on the selected service (by name) while the list is read again; a
    /// service that went away leaves the row where it was.
    fn sync(&mut self, list: &[ServiceStatus]) {
        let pos = self
            .sel
            .as_ref()
            .and_then(|n| list.iter().position(|s| &s.name == n));
        match pos {
            Some(p) => self.list.select(Some(p)),
            None => self.list.clamp(list.len()),
        }
        self.pick_row(list);
    }

    /// The service of the selected row becomes the selection.
    fn pick_row(&mut self, list: &[ServiceStatus]) {
        self.sel = self
            .list
            .selected()
            .and_then(|i| list.get(i))
            .map(|s| s.name.clone());
    }

    /// A key: the dialog's when open, else `↑↓` `PgUp/PgDn` `Home/End` and `Enter`
    /// (restart). `true` when the pane used it.
    pub fn handle(&mut self, key: KeyEvent, feeds: &Feeds, cx: &mut Cx) -> bool {
        if let Some(dialog) = &mut self.confirm {
            if let Some(answer) = dialog.handle(key) {
                self.confirm = None;
                if let Some(action) = answer {
                    self.run_action(action, cx);
                }
            }
            return true;
        }
        let list = services(feeds);
        self.sync(list);
        match key.code {
            KeyCode::Enter => {
                // By name: the list is read again every few seconds.
                let svc = self
                    .sel
                    .as_ref()
                    .and_then(|n| list.iter().find(|s| &s.name == n));
                if let Some(svc) = svc {
                    self.ask_restart(svc, cx);
                }
                true
            }
            code => {
                let used = move_list(&mut self.list, code, list.len());
                self.pick_row(list);
                used
            }
        }
    }

    /// Enter on a service: "Restart …?" (named as Windows shows it, and with what stops)
    /// as administrator, else the offer to relaunch.
    fn ask_restart(&mut self, svc: &ServiceStatus, cx: &mut Cx) {
        if self.restart.is_running() {
            cx.notice = Some(notice("A service restart is running", Level::Warn));
            return;
        }
        let name = svc.name.clone();
        let shown = if svc.description.trim().is_empty() {
            name.clone()
        } else {
            svc.description.clone()
        };
        let fg = |t: &str| Line::styled(t.to_string(), Style::new().fg(FG));
        let dim = |t: String| Line::styled(t, Style::new().fg(DIM));
        self.confirm = Some(if cx.admin {
            let mut lines = vec![dim(format!("Service {name}"))];
            if is_dante_service(&name) {
                lines.push(fg("Dante network audio drops while it restarts,"));
                lines.push(fg("and Dante Virtual Soundcard may lose clocking."));
            } else {
                lines.push(fg("Audio stops for a moment."));
            }
            Confirm::new(
                format!("Restart {shown}?"),
                lines,
                "Restart",
                ServiceAction::Restart(name),
            )
        } else {
            Confirm::new(
                "Administrator required",
                vec![
                    Line::styled(
                        format!("Restarting {shown} needs administrator rights."),
                        Style::new().fg(FG),
                    ),
                    Line::styled(
                        "avlt starts again as administrator; this one closes.",
                        Style::new().fg(DIM),
                    ),
                ],
                "Relaunch as administrator",
                ServiceAction::RelaunchAdmin,
            )
        });
    }

    /// Carries out a confirmed action.
    fn run_action(&mut self, action: ServiceAction, cx: &mut Cx) {
        match action {
            ServiceAction::Restart(name) => {
                if self.restart.is_running() {
                    return;
                }
                let restart = self.ops.restart;
                self.restart.start(run(cx.runner, move |_| restart(&name)));
            }
            ServiceAction::RelaunchAdmin => cx.effects.push(Effect::RelaunchAdmin),
        }
    }

    /// A click answers the dialog when open; else a click on a row selects it and the
    /// wheel moves the selection (the new row's service is the one Enter restarts).
    /// `true` when the event was over the pane (or the dialog took it).
    pub fn on_mouse(&mut self, m: MouseEvent, feeds: &Feeds, cx: &mut Cx) -> bool {
        if let Some(dialog) = &mut self.confirm {
            if let Some(answer) = dialog.on_mouse(m) {
                self.confirm = None;
                if let Some(action) = answer {
                    self.run_action(action, cx);
                }
            }
            return true;
        }
        let at = Position::new(m.column, m.row);
        if !self.area.contains(at) {
            return false;
        }
        let len = self.len;
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if self.body.contains(at)
                    && let Some(row) = self.list.row_at(self.body, m.row, len)
                {
                    self.list.select(Some(row));
                }
            }
            MouseEventKind::ScrollDown => self.list.move_by(WHEEL_ROWS, len),
            MouseEventKind::ScrollUp => self.list.move_by(-WHEEL_ROWS, len),
            _ => return true,
        }
        self.pick_row(services(feeds));
        true
    }

    /// Draws the SERVICES panel in `area`, its border in cyan when `focus`.
    pub fn render(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool) {
        let blk = focused(panel("SERVICES", MAGENTA, Some("⏎ restart")), focus);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.area = area;
        self.body = Rect::default();
        self.len = 0;
        let Slot::Ready(list) = &feeds.audio_services else {
            let line = slot_line(&feeds.audio_services).unwrap_or_default();
            return f.render_widget(Paragraph::new(line), inner);
        };
        if list.is_empty() {
            return f.render_widget(Paragraph::new(dim_line("No audio services found")), inner);
        }
        self.sync(list);
        let rows: Vec<Row> = list
            .iter()
            .map(|svc| {
                let c = if svc.status == "Running" {
                    GREEN
                } else {
                    AMBER
                };
                Row::new(vec![
                    Cell::from(s("●", c)),
                    Cell::from(b(svc.name.clone(), FG)),
                    Cell::from(s(svc.status.clone(), c)),
                    Cell::from(s(svc.description.clone(), DIM)),
                ])
            })
            .collect();
        let widths = [
            Constraint::Length(2),
            Constraint::Length(24),
            Constraint::Length(10),
            Constraint::Fill(1),
        ];
        self.list.clamp(list.len());
        self.list.scroll_into_view(usize::from(inner.height));
        self.body = inner;
        self.len = list.len();
        let mut ts = self.list.table_state();
        let sel = if focus {
            Style::new().bg(SEL)
        } else {
            Style::new()
        };
        f.render_stateful_widget(
            Table::new(rows, widths)
                .row_highlight_style(sel)
                .highlight_symbol(mark(focus))
                .highlight_spacing(HighlightSpacing::Always),
            inner,
            &mut ts,
        );
    }

    /// Draws the open dialog centered in `area` (the tab's body).
    pub fn render_dialog(&mut self, f: &mut Frame, area: Rect) {
        if let Some(dialog) = &mut self.confirm {
            dialog.render(f, area);
        }
    }
}

/// The selected row's marker: `▌` in the focused list, a blank elsewhere (the row stays
/// selected, the columns do not move).
pub(crate) fn mark(focus: bool) -> Span<'static> {
    if focus {
        Span::styled("▌", Style::new().fg(CYAN))
    } else {
        Span::raw(" ")
    }
}

/// `↑↓`, Page Up/Down, Home/End in the list; `false` for any other key.
fn move_list(list: &mut ListState, code: KeyCode, len: usize) -> bool {
    match code {
        KeyCode::Up => list.select_prev(len),
        KeyCode::Down => list.select_next(len),
        KeyCode::PageUp => list.select_page(len, 5, false),
        KeyCode::PageDown => list.select_page(len, 5, true),
        KeyCode::Home => list.select_home(len),
        KeyCode::End => list.select_end(len),
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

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

    /// Sends `keys` to the pane; returns the effects and the last notice.
    fn press_as(
        pane: &mut ServicesPane,
        feeds: &Feeds,
        runner: &Runner,
        admin: bool,
        keys: &[KeyEvent],
    ) -> (Vec<Effect>, Option<Notice>) {
        let mut cx = Cx {
            runner,
            admin,
            effects: Vec::new(),
            notice: None,
        };
        for &k in keys {
            pane.handle(k, feeds, &mut cx);
        }
        (cx.effects, cx.notice)
    }

    fn press(
        pane: &mut ServicesPane,
        feeds: &Feeds,
        runner: &Runner,
        keys: &[KeyEvent],
    ) -> (Vec<Effect>, Option<Notice>) {
        press_as(pane, feeds, runner, false, keys)
    }

    /// Draws the pane over the whole area, its dialog on top.
    fn draw(pane: &mut ServicesPane, feeds: &Feeds, w: u16, h: u16) -> String {
        draw_with(w, h, |f| {
            pane.render(f, f.area(), feeds, true);
            pane.render_dialog(f, f.area());
        })
    }

    /// A fresh pane (as System's `a` leaves it) over the sample feeds.
    fn sample_pane() -> (ServicesPane, Feeds) {
        let mut pane = ServicesPane::default();
        pane.reset();
        (pane, sample::feeds())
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

    #[test]
    fn restart_service_needs_admin() {
        let r = runner();
        let (mut pane, feeds) = sample_pane();
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(s.contains("SERVICES") && s.contains("Audiosrv"), "{s}");
        press(&mut pane, &feeds, &r, &[key(KeyCode::Enter)]);
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(s.contains("Relaunch as administrator"), "{s}");
        let (fx, _) = press(&mut pane, &feeds, &r, &[ch('y')]);
        assert_eq!(fx, vec![Effect::RelaunchAdmin]);
        assert!(!pane.busy());
        // As administrator: "Restart …?", Cancel by default.
        let (mut pane, feeds) = sample_pane();
        press_as(
            &mut pane,
            &feeds,
            &r,
            true,
            &[key(KeyCode::Down), key(KeyCode::Enter)],
        );
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(s.contains("Restart Audio Endpoint Builder?"), "{s}");
        assert!(s.contains("Service AudioEndpointBuilder"), "{s}");
        assert!(s.contains("Audio stops for a moment."), "{s}");
        let (fx, _) = press_as(&mut pane, &feeds, &r, true, &[key(KeyCode::Enter)]);
        assert!(fx.is_empty());
        assert!(!pane.busy());
    }

    static RESTARTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// The default ops never restart a service in tests; a confirmed restart goes
    /// through the pane's ops (a double here), on the runner.
    #[test]
    fn restart_runs_through_ops() {
        let err = (ServicesOps::default().restart)("Audiosrv").unwrap_err();
        assert!(err.to_string().contains("not in tests"), "{err}");
        let r = runner();
        let (mut pane, feeds) = sample_pane();
        pane.ops = ServicesOps {
            restart: |name| {
                RESTARTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Err(avlt_core::Error::Other(format!("double {name}")))
            },
        };
        press_as(&mut pane, &feeds, &r, true, &[key(KeyCode::Enter)]);
        draw(&mut pane, &feeds, 170, 48);
        press_as(&mut pane, &feeds, &r, true, &[ch('y')]);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let n = loop {
            if let Some(n) = pane.poll() {
                break n;
            }
            assert!(std::time::Instant::now() < end, "timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(
            n.text.contains("Cannot restart the service: double"),
            "{n:?}"
        );
        assert_eq!(RESTARTS.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn restart_dialog_names_the_service_and_warns_for_dante() {
        let r = runner();
        let (mut pane, mut feeds) = sample_pane();
        press_as(&mut pane, &feeds, &r, true, &[key(KeyCode::End)]);
        draw(&mut pane, &feeds, 170, 48);
        press_as(&mut pane, &feeds, &r, true, &[key(KeyCode::Enter)]);
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(s.contains("Restart Dante Virtual Soundcard?"), "{s}");
        assert!(s.contains("Dante network audio drops"), "{s}");
        assert!(
            s.contains("Dante Virtual Soundcard may lose clocking"),
            "{s}"
        );
        assert!(!s.contains("Audio stops for a moment."), "{s}");
        press_as(&mut pane, &feeds, &r, true, &[key(KeyCode::Esc)]);

        // The list is read again with another order: Enter still means the service that
        // was selected, found by name.
        press_as(
            &mut pane,
            &feeds,
            &r,
            true,
            &[key(KeyCode::Home), key(KeyCode::Down)],
        );
        if let Slot::Ready(list) = &mut feeds.audio_services {
            list.reverse();
        }
        press_as(&mut pane, &feeds, &r, true, &[key(KeyCode::Enter)]);
        assert_eq!(
            pane.pending(),
            Some(&ServiceAction::Restart("AudioEndpointBuilder".into()))
        );
    }

    #[test]
    fn confirm_needs_a_frame() {
        let r = runner();
        let (mut pane, feeds) = sample_pane();
        // Enter and `y` in the same batch: the dialog was never drawn, nothing happens.
        let (fx, _) = press(&mut pane, &feeds, &r, &[key(KeyCode::Enter), ch('y')]);
        assert!(fx.is_empty());
        assert!(pane.pending().is_some());
        draw(&mut pane, &feeds, 100, 30);
        let (fx, _) = press(&mut pane, &feeds, &r, &[ch('y')]);
        assert_eq!(fx, vec![Effect::RelaunchAdmin]);
    }

    #[test]
    fn services_click_and_wheel_pick_the_service() {
        let r = runner();
        let mut cx = Cx {
            runner: &r,
            admin: true,
            effects: Vec::new(),
            notice: None,
        };
        let click = MouseEventKind::Down(MouseButton::Left);
        // A click on DanteVSC, a frame, Enter: the dialog names DanteVSC.
        let (mut pane, feeds) = sample_pane();
        let s = draw(&mut pane, &feeds, 170, 48);
        pane.on_mouse(mouse_at(click, at_text(&s, "DanteVSC")), &feeds, &mut cx);
        draw(&mut pane, &feeds, 170, 48);
        press_as(&mut pane, &feeds, &r, true, &[key(KeyCode::Enter)]);
        let s = draw(&mut pane, &feeds, 170, 48);
        assert!(s.contains("Restart Dante Virtual Soundcard?"), "{s}");
        // The wheel moves it too (from the first row down to the last).
        let (mut pane, feeds) = sample_pane();
        let s = draw(&mut pane, &feeds, 170, 48);
        let on = at_text(&s, "Audiosrv");
        pane.on_mouse(mouse_at(MouseEventKind::ScrollDown, on), &feeds, &mut cx);
        draw(&mut pane, &feeds, 170, 48);
        press_as(&mut pane, &feeds, &r, true, &[key(KeyCode::Enter)]);
        assert_eq!(
            pane.pending(),
            Some(&ServiceAction::Restart("DanteVSC".into()))
        );
        assert!(cx.effects.is_empty() && !pane.busy());
    }

    #[test]
    fn renders_loading_failed_and_empty() {
        let mut pane = ServicesPane::default();
        let mut feeds = Feeds::default();
        assert!(draw(&mut pane, &feeds, 100, 30).contains('…'));
        feeds.audio_services = Slot::Failed("boom".into());
        assert!(draw(&mut pane, &feeds, 100, 30).contains("boom"));
        feeds.audio_services = Slot::Ready(Vec::new());
        assert!(draw(&mut pane, &feeds, 100, 30).contains("No audio services found"));
        // Nothing to restart.
        let r = runner();
        press(&mut pane, &feeds, &r, &[key(KeyCode::Enter)]);
        assert!(pane.pending().is_none());
    }
}
