//! Connections: the established TCP connections and their processes (`net
//! connections`), sortable with `o` and filtered with `/`; `r` reads them again.

use std::net::SocketAddr;

use avlt_core::net::model::Connection;
use avlt_platform::net as pnet;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};

use crate::jobs::{Runner, Task};
use crate::tui::feeds::Slot;
use crate::tui::screens::system::{finished, run};
use crate::tui::screens::{b, dim_line, s, slot_line};
use crate::tui::theme::{CYAN, DIM, FAINT, FG, SEL};
use crate::tui::widgets::{InputOutcome, ListState, TextInput, panel};

/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;
/// Widest the process column gets.
const PROCESS_MAX: u16 = 30;

/// The table's order, changed with `o`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnSort {
    #[default]
    Process,
    Pid,
    Local,
    Remote,
}

impl ConnSort {
    pub fn next(self) -> ConnSort {
        match self {
            ConnSort::Process => ConnSort::Pid,
            ConnSort::Pid => ConnSort::Local,
            ConnSort::Local => ConnSort::Remote,
            ConnSort::Remote => ConnSort::Process,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ConnSort::Process => "process",
            ConnSort::Pid => "PID",
            ConnSort::Local => "local address",
            ConnSort::Remote => "remote address",
        }
    }
}

fn local(c: &Connection) -> SocketAddr {
    SocketAddr::new(c.local_addr, c.local_port)
}

fn remote(c: &Connection) -> SocketAddr {
    SocketAddr::new(c.remote_addr, c.remote_port)
}

/// The pane's state and its job.
pub struct ConnPane {
    pub data: Slot<Vec<Connection>>,
    task: Task<Vec<Connection>>,
    /// Read the list at the next tick the pane is visible (first show, `r`).
    pub stale: bool,
    sort: ConnSort,
    filter: TextInput,
    pub filtering: bool,
    list: ListState,
    /// Where the rows were drawn (below the header), for clicks.
    body: Rect,
}

impl Default for ConnPane {
    fn default() -> Self {
        ConnPane {
            data: Slot::Loading,
            task: Task::default(),
            stale: true,
            sort: ConnSort::default(),
            filter: TextInput::default(),
            filtering: false,
            list: ListState::default(),
            body: Rect::default(),
        }
    }
}

impl ConnPane {
    /// Reads the connections when stale (and not already reading).
    pub fn ensure(&mut self, runner: &Runner) {
        if self.stale && !self.task.is_running() {
            self.stale = false;
            self.task.start(run(runner, |_| pnet::connections()));
        }
    }

    pub fn poll(&mut self) {
        if let Some(r) = finished(&mut self.task) {
            self.data = Slot::from_result(r);
        }
    }

    /// Indices of the connections after the filter (any column, case-insensitive) and the
    /// sort.
    pub fn visible(&self) -> Vec<usize> {
        let list = self.data.ready().map_or(&[][..], Vec::as_slice);
        let q = self.filter.value().trim().to_lowercase();
        let mut idx: Vec<usize> = (0..list.len())
            .filter(|&i| {
                let c = &list[i];
                q.is_empty()
                    || c.process.to_lowercase().contains(&q)
                    || c.pid.to_string().contains(&q)
                    || local(c).to_string().contains(&q)
                    || remote(c).to_string().contains(&q)
            })
            .collect();
        idx.sort_by(|&a, &b| {
            let (x, y) = (&list[a], &list[b]);
            match self.sort {
                ConnSort::Process => x
                    .process
                    .to_lowercase()
                    .cmp(&y.process.to_lowercase())
                    .then(x.pid.cmp(&y.pid)),
                ConnSort::Pid => x.pid.cmp(&y.pid),
                ConnSort::Local => local(x).cmp(&local(y)),
                ConnSort::Remote => remote(x).cmp(&remote(y)),
            }
            .then(local(x).cmp(&local(y)))
        });
        idx
    }

    /// A key; `true` when the pane used it.
    pub fn handle(&mut self, key: KeyEvent) -> bool {
        if self.filtering {
            match self.filter.handle(key) {
                InputOutcome::Submit => self.filtering = false,
                InputOutcome::Cancel => {
                    self.filter.clear();
                    self.filtering = false;
                }
                InputOutcome::Changed | InputOutcome::Ignored => {}
            }
            self.list.clamp(self.visible().len());
            return true;
        }
        let len = self.visible().len();
        let page = usize::from(self.body.height).max(1);
        match key.code {
            KeyCode::Char('o') => self.sort = self.sort.next(),
            KeyCode::Char('/') => self.filtering = true,
            KeyCode::Esc if !self.filter.value().is_empty() => self.filter.clear(),
            KeyCode::Up => self.list.select_prev(len),
            KeyCode::Down => self.list.select_next(len),
            KeyCode::PageUp => self.list.select_page(len, page, false),
            KeyCode::PageDown => self.list.select_page(len, page, true),
            KeyCode::Home => self.list.select_home(len),
            KeyCode::End => self.list.select_end(len),
            _ => return false,
        }
        true
    }

    /// A click selects the row under it; the wheel moves the selection.
    pub fn on_mouse(&mut self, m: MouseEvent) {
        let len = self.visible().len();
        if !self.body.contains(Position::new(m.column, m.row)) {
            return;
        }
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(row) = self.list.row_at(self.body, m.row, len) {
                    self.list.select(Some(row));
                }
            }
            MouseEventKind::ScrollDown => self.list.move_by(WHEEL_ROWS, len),
            MouseEventKind::ScrollUp => self.list.move_by(-WHEEL_ROWS, len),
            _ => {}
        }
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let hint = match (&self.data, self.task.is_running()) {
            (_, true) => "reading…".to_string(),
            (Slot::Ready(l), false) => format!(
                "{} established · sorted by {} · r refresh",
                l.len(),
                self.sort.label()
            ),
            _ => String::new(),
        };
        let blk = panel(
            "CONNECTIONS",
            CYAN,
            (!hint.is_empty()).then_some(hint.as_str()),
        );
        let mut inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.body = Rect::default();
        let Some(list) = self.data.ready() else {
            let line = slot_line(&self.data).unwrap_or_else(|| dim_line("…"));
            return f.render_widget(Paragraph::new(line), inner);
        };
        if self.filtering || !self.filter.value().is_empty() {
            let [line, rest] =
                Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(inner);
            inner = rest;
            let w = u16::try_from(self.filter.value().chars().count() + 2).unwrap_or(u16::MAX);
            let field = Rect::new(line.x + 7, line.y, w, 1).intersection(line);
            f.render_widget(Paragraph::new(Line::from(s("Filter", DIM))), line);
            f.buffer_mut().set_style(field, Style::new().bg(SEL));
            let text = Rect::new(
                field.x.saturating_add(1),
                field.y,
                field.width.saturating_sub(1),
                1,
            )
            .intersection(line);
            self.filter.render(f, text, self.filtering);
        }
        let visible = self.visible();
        if visible.is_empty() {
            let msg = if list.is_empty() {
                "No established connections"
            } else {
                "No connections match the filter"
            };
            return f.render_widget(Paragraph::new(dim_line(msg)), inner);
        }
        let header_h = 2;
        self.body = Rect::new(
            inner.x,
            inner.y.saturating_add(header_h),
            inner.width,
            inner.height.saturating_sub(header_h),
        );
        self.list.clamp(visible.len());
        self.list.scroll_into_view(usize::from(self.body.height));
        let rows: Vec<Row> = visible
            .iter()
            .filter_map(|&i| list.get(i))
            .map(|c| {
                Row::new(vec![
                    Cell::from(s(c.process.clone(), FG)),
                    Cell::from(s(c.pid.to_string(), DIM)),
                    Cell::from(s(local(c).to_string(), DIM)),
                    Cell::from(s(remote(c).to_string(), FG)),
                ])
            })
            .collect();
        let addr_w = if inner.width >= 90 { 26 } else { 22 };
        // The process as wide as the room allows up to PROCESS_MAX; the slack goes right.
        let proc_w = inner
            .width
            .saturating_sub(1 + 8 + 2 * addr_w + 4)
            .clamp(10, PROCESS_MAX);
        let widths = [
            Constraint::Length(proc_w),
            Constraint::Length(8),
            Constraint::Length(addr_w),
            Constraint::Length(addr_w),
            Constraint::Fill(1),
        ];
        let header =
            Row::new(["PROCESS", "PID", "LOCAL", "REMOTE"].map(|c| Cell::from(b(c, FAINT))))
                .bottom_margin(1);
        let mut ts = self.list.table_state();
        f.render_stateful_widget(
            Table::new(rows, widths)
                .header(header)
                .row_highlight_style(Style::new().bg(SEL))
                .highlight_symbol(Span::styled("▌", Style::new().fg(CYAN))),
            inner,
            &mut ts,
        );
    }
}
