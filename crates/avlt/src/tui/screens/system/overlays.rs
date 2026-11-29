//! The boxes `x` (cleanup), `a` (audio services) and `m` (display mode) open over the
//! System tab, and `i`'s reports box frame. Every change they lead to goes through a
//! [`Confirm`] whose focus starts on Cancel.

use std::time::Instant;

use avlt_core::sys::display::{pick_mode, refresh_rates, resolutions};
use avlt_core::sys::format::{Level, freed_text};
use avlt_core::sys::is_dante_service;
use avlt_core::sys::model::{CleanStatus, Display, DisplayMode, ServiceStatus};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Clear, Paragraph, Row, Table};

use super::{SysAction, SystemScreen, WHEEL_ROWS, notice};
use crate::jobs::Status;
use crate::tui::app::Cx;
use crate::tui::feeds::{Feeds, Slot};
use crate::tui::screens::{b, dim_line, s, slot_line};
use crate::tui::theme::{AMBER, BLUE, CYAN, DIM, FAINT, FG, GREEN, RAISED, RED, SEL};
use crate::tui::widgets::{Confirm, ListState};

/// The box open over the System tab.
#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    Reports,
    Cleanup,
    Services,
    Mode(ModeStep),
}

/// Where the display-mode choice stands (the `sys monitors-arrange` steps).
#[derive(Debug, Clone, PartialEq)]
pub enum ModeStep {
    Display,
    Resolution(Display),
    Rate(Display, (u32, u32)),
}

/// `3840×2160 @ 60 Hz`.
pub fn mode_text(m: DisplayMode) -> String {
    format!("{}×{} @ {} Hz", m.width, m.height, m.refresh_hz)
}

/// `Display 1 · DELL U2723QE`.
fn display_label(d: &Display) -> String {
    format!("Display {} · {}", d.index, d.name)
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

impl SystemScreen {
    /// A key while an overlay is open (no dialog over it).
    pub(super) fn overlay_key(&mut self, key: KeyEvent, feeds: &Feeds, cx: &mut Cx) {
        let Some(overlay) = self.overlay.clone() else {
            return;
        };
        match overlay {
            Overlay::Reports => {
                if self.reports.handle(key, cx.runner) {
                    self.overlay = None;
                }
            }
            Overlay::Cleanup => match key.code {
                KeyCode::Esc => self.overlay = None,
                KeyCode::Enter => self.ask_cleanup(),
                _ => {}
            },
            Overlay::Services => {
                let list = feeds.audio_services.ready().map_or(&[][..], Vec::as_slice);
                self.sync_service(list);
                match key.code {
                    KeyCode::Esc => self.overlay = None,
                    KeyCode::Enter => {
                        // By name: the list is read again every few seconds.
                        let svc = self
                            .service_sel
                            .as_ref()
                            .and_then(|n| list.iter().find(|s| &s.name == n));
                        if let Some(svc) = svc {
                            self.ask_restart(svc, cx);
                        }
                    }
                    code => {
                        move_list(&mut self.overlay_list, code, list.len());
                        self.service_sel = self
                            .overlay_list
                            .selected()
                            .and_then(|i| list.get(i))
                            .map(|s| s.name.clone());
                    }
                }
            }
            Overlay::Mode(step) => self.mode_key(key, step, feeds, cx),
        }
    }

    /// Enter in the cleanup box: asks, once the analysis says what would be freed.
    fn ask_cleanup(&mut self) {
        if self.cleanup.is_running() {
            return;
        }
        let Some(a) = self.analysis.done() else {
            return;
        };
        let total = a.targets.iter().map(|t| t.size_bytes).sum::<u64>() + a.recycle_bin.bytes;
        self.confirm = Some(Confirm::new(
            "Clean up?",
            vec![
                Line::styled("Deletes temp files and browser caches", Style::new().fg(FG)),
                Line::styled("and empties the Recycle Bin.", Style::new().fg(FG)),
                Line::styled(
                    format!("Up to {}. Files in use are skipped.", freed_text(total)),
                    Style::new().fg(DIM),
                ),
            ],
            "Clean up",
            SysAction::Cleanup,
        ));
    }

    /// Enter on a service: "Restart …?" as administrator, else the offer to relaunch.
    /// Keeps the services list on the selected service (by name) while the list is read
    /// again; a service that went away leaves the row where it was.
    fn sync_service(&mut self, list: &[ServiceStatus]) {
        let pos = self
            .service_sel
            .as_ref()
            .and_then(|n| list.iter().position(|s| &s.name == n));
        match pos {
            Some(p) => self.overlay_list.select(Some(p)),
            None => self.overlay_list.clamp(list.len()),
        }
        self.service_sel = self
            .overlay_list
            .selected()
            .and_then(|i| list.get(i))
            .map(|s| s.name.clone());
    }

    /// Enter on a service: "Restart …?" (named as Windows shows it, and with what stops)
    /// as administrator, else the offer to relaunch.
    fn ask_restart(&mut self, svc: &ServiceStatus, cx: &mut Cx) {
        if self.restart.is_running() {
            cx.notice = Some(notice("A service restart is running", Some(Level::Warn)));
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
                SysAction::RestartService(name),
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
                SysAction::RelaunchAdmin,
            )
        });
    }

    /// The display-mode steps: display, resolution, refresh rate, then the dialog.
    fn mode_key(&mut self, key: KeyEvent, step: ModeStep, feeds: &Feeds, cx: &mut Cx) {
        let len = mode_items(&step, feeds).len();
        let sel = self.overlay_list.selected();
        match (key.code, step) {
            (KeyCode::Esc, ModeStep::Display) => self.overlay = None,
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
                        Some(Level::Warn),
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
                    Err(e) => cx.notice = Some(notice(e.to_string(), Some(Level::Bad))),
                }
            }
            (code, _) => move_list(&mut self.overlay_list, code, len),
        }
    }

    /// Moves to `step` with row `at` (else the first) selected.
    fn set_step(&mut self, step: ModeStep, at: Option<usize>) {
        self.overlay = Some(Overlay::Mode(step));
        self.overlay_list = ListState::default();
        self.overlay_list.select(Some(at.unwrap_or(0)));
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
            SysAction::SetMode {
                device_name: d.device_name.clone(),
                label: display_label(d),
                mode,
            },
        ));
    }

    /// A click on an overlay row selects it; the wheel moves the selection. In the
    /// services box the new row's service becomes the one Enter restarts (the list is
    /// kept on it by name); in the reports box the report shown starts at its top.
    pub(super) fn overlay_mouse(&mut self, m: MouseEvent, feeds: &Feeds) {
        let list = match self.overlay {
            Some(Overlay::Reports) => &mut self.reports.list,
            Some(_) => &mut self.overlay_list,
            None => return,
        };
        let len = self.overlay_len;
        let before = list.selected();
        let mut clicked = false;
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if self.overlay_body.contains(Position::new(m.column, m.row))
                    && let Some(row) = list.row_at(self.overlay_body, m.row, len)
                {
                    list.select(Some(row));
                    clicked = true;
                }
            }
            MouseEventKind::ScrollDown => list.move_by(WHEEL_ROWS, len),
            MouseEventKind::ScrollUp => list.move_by(-WHEEL_ROWS, len),
            _ => return,
        }
        let moved = clicked || list.selected() != before;
        match self.overlay {
            Some(Overlay::Reports) if moved => self.reports.scroll = 0,
            Some(Overlay::Services) => {
                let services = feeds.audio_services.ready().map_or(&[][..], Vec::as_slice);
                self.service_sel = self
                    .overlay_list
                    .selected()
                    .and_then(|i| services.get(i))
                    .map(|s| s.name.clone());
            }
            _ => {}
        }
    }

    /// Draws the open overlay over `area` (the tab's body).
    pub(super) fn render_overlay(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds) {
        let Some(overlay) = self.overlay.clone() else {
            return;
        };
        let (title, hint, w, h) = match &overlay {
            Overlay::Reports => (
                "REPORTS",
                "↑↓ report · ⏎ run · PgUp/PgDn scroll · Esc close",
                120,
                40,
            ),
            Overlay::Cleanup => ("CLEANUP", "⏎ clean up · Esc close", 72, 20),
            Overlay::Services => ("AUDIO SERVICES", "↑↓ move · ⏎ restart · Esc close", 80, 14),
            Overlay::Mode(_) => ("DISPLAY MODE", "↑↓ move · ⏎ next · Esc back", 72, 16),
        };
        let inner = overlay_box(f, area, title, hint, w, h);
        self.overlay_body = Rect::default();
        self.overlay_len = 0;
        match overlay {
            Overlay::Reports => {
                let (body, len) = self.reports.render(f, inner);
                self.overlay_body = body;
                self.overlay_len = len;
            }
            Overlay::Cleanup => self.render_cleanup(f, inner),
            Overlay::Services => self.render_services(f, inner, feeds),
            Overlay::Mode(step) => self.render_mode(f, inner, &step, feeds),
        }
    }

    fn render_cleanup(&self, f: &mut Frame, inner: Rect) {
        let mut lines = vec![dim_line(
            "Temp folders, browser caches and the Recycle Bin.",
        )];
        lines.push(Line::default());
        match &self.cleanup.status {
            Status::Running { .. } => {
                let secs = self
                    .cleanup_started
                    .map_or(0, |t| Instant::now().saturating_duration_since(t).as_secs());
                lines.push(Line::from(b(format!("Cleaning… {secs} s"), AMBER)));
                lines.push(dim_line("Esc hides this box; the cleanup goes on."));
            }
            Status::Done(r) => {
                lines.push(Line::from(vec![
                    s("Total freed  ", DIM),
                    b(freed_text(r.total_freed_bytes), GREEN),
                ]));
                lines.push(Line::default());
                for i in &r.items {
                    let (status, c) = match i.status {
                        CleanStatus::Freed => ("freed", GREEN),
                        CleanStatus::Locked => ("in use / locked", AMBER),
                        CleanStatus::AlreadyClean => ("already clean", DIM),
                        CleanStatus::Unsafe => ("skipped (unsafe path)", RED),
                    };
                    lines.push(Line::from(vec![
                        s(format!("{:<24}", i.name), FG),
                        s(format!("{:>10}  ", freed_text(i.stats.freed_bytes)), CYAN),
                        s(status, c),
                    ]));
                }
                let bin = if r.recycle_bin_emptied {
                    ("emptied", GREEN)
                } else {
                    ("not emptied (empty or in use)", DIM)
                };
                lines.push(Line::from(vec![
                    s(format!("{:<24}", "Recycle Bin"), FG),
                    s(format!("{:>10}  ", freed_text(r.recycle_bin.bytes)), CYAN),
                    s(bin.0, bin.1),
                ]));
            }
            Status::Failed(e) => lines.push(Line::from(s(format!("Cleanup failed: {e}"), RED))),
            Status::Idle => match &self.analysis.status {
                Status::Idle | Status::Running { .. } => {
                    lines.push(dim_line("Analyzing what can be freed…"));
                }
                Status::Failed(e) => lines.push(dim_line(e.clone())),
                Status::Done(a) => {
                    lines.push(Line::from(s("WOULD BE FREED", FAINT)));
                    for t in &a.targets {
                        lines.push(Line::from(vec![
                            s(format!("{:<24}", t.name), FG),
                            s(format!("{:>10}", freed_text(t.size_bytes)), CYAN),
                            s(format!("  {} files", t.files), DIM),
                        ]));
                    }
                    lines.push(Line::from(vec![
                        s(format!("{:<24}", "Recycle Bin"), FG),
                        s(format!("{:>10}", freed_text(a.recycle_bin.bytes)), CYAN),
                        s(format!("  {} items", a.recycle_bin.items), DIM),
                    ]));
                    let total =
                        a.targets.iter().map(|t| t.size_bytes).sum::<u64>() + a.recycle_bin.bytes;
                    lines.push(Line::default());
                    lines.push(Line::from(b(format!("Up to {}", freed_text(total)), FG)));
                    lines.push(Line::default());
                    lines.push(Line::from(vec![
                        s("⏎", CYAN),
                        s(" clean up (asks first)", DIM),
                    ]));
                }
            },
        }
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn render_services(&mut self, f: &mut Frame, inner: Rect, feeds: &Feeds) {
        let Slot::Ready(list) = &feeds.audio_services else {
            let line = slot_line(&feeds.audio_services).unwrap_or_default();
            return f.render_widget(Paragraph::new(line), inner);
        };
        if list.is_empty() {
            return f.render_widget(Paragraph::new(dim_line("No audio services found")), inner);
        }
        self.sync_service(list);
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
        self.render_list(f, inner, rows, &widths, list.len());
    }

    fn render_mode(&mut self, f: &mut Frame, inner: Rect, step: &ModeStep, feeds: &Feeds) {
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
            ratatui::layout::Layout::vertical([Constraint::Length(2), Constraint::Fill(1)])
                .areas(inner);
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
        self.render_list(f, list, rows, &[Constraint::Fill(1)], len);
    }

    /// A selectable list in an overlay; records where its rows went, for clicks.
    fn render_list(
        &mut self,
        f: &mut Frame,
        area: Rect,
        rows: Vec<Row<'static>>,
        widths: &[Constraint],
        len: usize,
    ) {
        self.overlay_list.clamp(len);
        self.overlay_list.scroll_into_view(usize::from(area.height));
        self.overlay_body = area;
        self.overlay_len = len;
        let mut ts = self.overlay_list.table_state();
        f.render_stateful_widget(
            Table::new(rows, widths.to_vec())
                .row_highlight_style(Style::new().bg(SEL))
                .highlight_symbol(Span::styled("▌", Style::new().fg(CYAN))),
            area,
            &mut ts,
        );
    }
}

/// `↑↓`, Page Up/Down, Home/End in an overlay list.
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

/// Clears and frames a `w`×`h` box (smaller when `area` is) centered in `area`; returns
/// its inside.
fn overlay_box(f: &mut Frame, area: Rect, title: &str, hint: &str, w: u16, h: u16) -> Rect {
    let area = area.centered(
        Constraint::Length(w.min(area.width.saturating_sub(2))),
        Constraint::Length(h.min(area.height.saturating_sub(2))),
    );
    f.render_widget(Clear, area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(BLUE))
        .style(Style::new().bg(RAISED).fg(FG))
        .title(Line::from(Span::styled(
            format!(" {title} "),
            Style::new().fg(BLUE).bold(),
        )))
        .title_bottom(
            Line::from(Span::styled(format!(" {hint} "), Style::new().fg(DIM))).right_aligned(),
        );
    let inner = block.inner(area).inner(Margin::new(1, 0));
    f.render_widget(block, area);
    inner
}
