//! The box `x` (cleanup) opens over the System tab, and `i`'s reports box frame. The
//! cleanup goes through a [`Confirm`] whose focus starts on Cancel. (The audio services
//! live in the Audio tab and the display mode in the Video tab: `a` and `m` go there.)

use std::time::Instant;

use avlt_core::sys::format::freed_text;
use avlt_core::sys::model::CleanStatus;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use super::{SysAction, SystemScreen, WHEEL_ROWS};
use crate::jobs::Status;
use crate::tui::app::Cx;
use crate::tui::screens::{b, dim_line, s};
use crate::tui::theme::{AMBER, BLUE, CYAN, DIM, FAINT, FG, GREEN, RAISED, RED};
use crate::tui::widgets::Confirm;

/// The box open over the System tab.
#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    Reports,
    Cleanup,
}

impl SystemScreen {
    /// A key while an overlay is open (no dialog over it).
    pub(super) fn overlay_key(&mut self, key: KeyEvent, cx: &mut Cx) {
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

    /// A click on a report selects it; the wheel moves the selection. The report shown
    /// starts at its top. (The cleanup box has no list.)
    pub(super) fn overlay_mouse(&mut self, m: MouseEvent) {
        let list = match self.overlay {
            Some(Overlay::Reports) => &mut self.reports.list,
            Some(Overlay::Cleanup) | None => return,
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
        if clicked || list.selected() != before {
            self.reports.scroll = 0;
        }
    }

    /// Draws the open overlay over `area` (the tab's body).
    pub(super) fn render_overlay(&mut self, f: &mut Frame, area: Rect) {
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
}

/// Clears and frames a `w`×`h` box (smaller when `area` is) centered in `area`; returns
/// its inside.
pub(crate) fn overlay_box(
    f: &mut Frame,
    area: Rect,
    title: &str,
    hint: &str,
    w: u16,
    h: u16,
) -> Rect {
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
