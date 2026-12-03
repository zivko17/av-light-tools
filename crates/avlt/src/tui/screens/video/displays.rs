//! DISPLAYS: one row per display output (`Feeds::displays`) with its port, current mode
//! and whether it is primary, and where Windows puts it (position and work area, from
//! `monitors()`, matched by device name).

use avlt_core::sys::model::{Display, MonitorsReport, Screen};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table};

use crate::tui::feeds::{Feeds, Slot};
use crate::tui::screens::display_mode::mode_text;
use crate::tui::screens::services::mark;
use crate::tui::screens::{b, dim_line, focused, s, slot_line};
use crate::tui::theme::{AMBER, BG, DIM, FAINT, FG, GREEN, SEL};
use crate::tui::widgets::{ListState, panel};

/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;

/// The displays of the feed (none while loading or after an error).
fn listed(feeds: &Feeds) -> &[Display] {
    feeds.displays.ready().map_or(&[][..], Vec::as_slice)
}

/// The table's selection, by device name (the list is read again every few seconds).
#[derive(Default)]
pub struct DisplaysPane {
    list: ListState,
    sel: Option<String>,
    /// The table's rows (below its header), for clicks.
    body: Rect,
    /// The whole panel.
    area: Rect,
}

impl DisplaysPane {
    /// The selected row.
    pub fn selected_row(&self) -> Option<usize> {
        self.list.selected()
    }

    /// Keeps the selection on the same display; when it is gone, on the same row.
    fn sync(&mut self, list: &[Display]) {
        if list.is_empty() {
            return;
        }
        let pos = self
            .sel
            .as_ref()
            .and_then(|n| list.iter().position(|d| &d.device_name == n));
        match pos {
            Some(p) => self.list.select(Some(p)),
            None => self.list.clamp(list.len()),
        }
        self.pick_row(list);
    }

    fn pick_row(&mut self, list: &[Display]) {
        if let Some(d) = self.list.selected().and_then(|i| list.get(i)) {
            self.sel = Some(d.device_name.clone());
        }
    }

    /// `↑↓` `PgUp/PgDn` `Home/End`.
    pub fn key(&mut self, code: KeyCode, feeds: &Feeds) {
        let list = listed(feeds);
        self.sync(list);
        let len = list.len();
        let page = usize::from(self.body.height).max(1);
        match code {
            KeyCode::Up => self.list.select_prev(len),
            KeyCode::Down => self.list.select_next(len),
            KeyCode::PageUp => self.list.select_page(len, page, false),
            KeyCode::PageDown => self.list.select_page(len, page, true),
            KeyCode::Home => self.list.select_home(len),
            KeyCode::End => self.list.select_end(len),
            _ => return,
        }
        self.pick_row(list);
    }

    /// A click on a row selects it, the wheel moves; `true` when over the panel.
    pub fn on_mouse(&mut self, m: MouseEvent, feeds: &Feeds) -> bool {
        let at = Position::new(m.column, m.row);
        if !self.area.contains(at) {
            return false;
        }
        let list = listed(feeds);
        let len = list.len();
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
            _ => {}
        }
        self.pick_row(list);
        true
    }

    /// Draws the DISPLAYS panel in `area`, its border in cyan when `focus`.
    pub fn render(
        &mut self,
        f: &mut Frame,
        area: Rect,
        feeds: &Feeds,
        monitors: &Slot<MonitorsReport>,
        focus: bool,
    ) {
        let blk = focused(panel("DISPLAYS", AMBER, Some("m display mode")), focus);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.area = area;
        self.body = Rect::default();
        let Slot::Ready(list) = &feeds.displays else {
            let line = slot_line(&feeds.displays).unwrap_or_default();
            return f.render_widget(Paragraph::new(line), inner);
        };
        if list.is_empty() {
            return f.render_widget(Paragraph::new(dim_line("No displays")), inner);
        }
        self.sync(list);
        let screen = |d: &Display| -> Option<&Screen> {
            monitors
                .ready()?
                .screens
                .iter()
                .find(|sc| sc.device_name == d.device_name)
        };
        // While the positions are read: `…`; when they failed or a display is not
        // listed: `—`.
        let unknown = if matches!(monitors, Slot::Loading) {
            "…"
        } else {
            "—"
        };
        let rows: Vec<Row> = list
            .iter()
            .map(|d| {
                let c = if d.current.is_some() { GREEN } else { AMBER };
                let port = d.connector.map_or("—", |c| c.label());
                let mode = d.current.map_or_else(|| "—".to_string(), mode_text);
                let sc = screen(d);
                let pos = sc.map_or_else(|| unknown.to_string(), |sc| format!("{},{}", sc.x, sc.y));
                let work = sc.map_or_else(
                    || unknown.to_string(),
                    |sc| format!("{}×{}", sc.work_width, sc.work_height),
                );
                Row::new(vec![
                    Cell::from(Span::styled(
                        format!(" {} ", d.index),
                        Style::new().fg(BG).bg(c).bold(),
                    )),
                    Cell::from(b(d.name.clone(), FG)),
                    Cell::from(s(port, FG)),
                    Cell::from(b(mode, FG)),
                    Cell::from(s(if d.primary { "primary" } else { "" }, DIM)),
                    Cell::from(s(pos, FG)),
                    Cell::from(s(work, DIM)),
                ])
            })
            .collect();
        let header = Row::new(
            ["#", "NAME", "PORT", "MODE", "", "POSITION", "WORK AREA"]
                .map(|h| Cell::from(Line::from(s(h, FAINT)))),
        );
        let widths = [
            Constraint::Length(4),
            Constraint::Fill(1),
            Constraint::Length(9),
            Constraint::Length(19),
            Constraint::Length(8),
            Constraint::Length(12),
            Constraint::Length(11),
        ];
        let len = list.len();
        let rows_h = inner.height.saturating_sub(1);
        self.list.clamp(len);
        self.list.scroll_into_view(usize::from(rows_h));
        self.body = Rect {
            y: inner.y.saturating_add(1),
            height: rows_h,
            ..inner
        };
        let mut ts = self.list.table_state();
        let sel = if focus {
            Style::new().bg(SEL)
        } else {
            Style::new()
        };
        f.render_stateful_widget(
            Table::new(rows, widths)
                .header(header)
                .row_highlight_style(sel)
                .highlight_symbol(mark(focus))
                .highlight_spacing(HighlightSpacing::Always),
            inner,
            &mut ts,
        );
    }
}
