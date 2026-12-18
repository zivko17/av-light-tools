//! Ping: `net pingmulti` as a table, one row per target, one round per second while
//! the pane is visible. `a` edits the targets, `d` removes the selected one and `Space`
//! pauses; the statistics of a target are kept while it stays in the list.

use std::net::Ipv4Addr;

use avlt_core::net::format::LatencyStats;
use avlt_core::net::model::PingRound;
use avlt_core::net::target::split_hosts;
use avlt_core::sys::format::Level;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Sparkline};

use crate::jobs::{Job, Runner};
use crate::tui::feeds::{PING_HISTORY, PingMsg, start_pings};
use crate::tui::screens::{b, dim_line, latency_span, s};
use crate::tui::theme::{CYAN, DIM, FAINT, FG, RED, SEL, level_color};
use crate::tui::widgets::{Field, Form, FormOutcome, History, ListState, panel};

/// The targets the pane starts with.
pub const DEFAULT_HOSTS: &str = "8.8.8.8, 1.1.1.1";
/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;
/// Width of the fixed columns: mark, IP, last, min/avg/max, jitter, loss.
const FIXED_W: u16 = 1 + 16 + 9 + 18 + 8 + 7;
/// The host column's width range.
const HOST_W: (u16, u16) = (12, 26);
/// Narrower than this, the sparkline column is dropped.
const MIN_SPARK: u16 = 8;

/// The traffic light of a packet loss: none good, under 5 % look, more a problem.
pub fn loss_level(pct: f64) -> Level {
    if pct <= 0.0 {
        Level::Good
    } else if pct < 5.0 {
        Level::Warn
    } else {
        Level::Bad
    }
}

/// One target's results.
#[derive(Debug, Clone)]
pub struct PingRow {
    /// As typed.
    pub host: String,
    pub ip: Option<Ipv4Addr>,
    /// The name was looked up (a `None` ip is then an error).
    pub resolved: bool,
    /// The last round: `Some(None)` a timeout, `None` before the first.
    pub last: Option<Option<u64>>,
    pub stats: LatencyStats,
    /// Replies only, for the sparkline.
    pub hist: History,
}

impl PingRow {
    pub fn new(host: String) -> PingRow {
        PingRow {
            host,
            ip: None,
            resolved: false,
            last: None,
            stats: LatencyStats::default(),
            hist: History::new(PING_HISTORY),
        }
    }

    /// The name did not resolve: the row shows `ERROR` and counts nothing.
    pub fn unresolved(&self) -> bool {
        self.resolved && self.ip.is_none()
    }
}

/// Sets each row's address from the resolved targets (matched by host).
pub fn apply_targets(rows: &mut [PingRow], targets: &[(String, Option<Ipv4Addr>)]) {
    for r in rows.iter_mut() {
        if let Some((_, ip)) = targets.iter().find(|(h, _)| *h == r.host) {
            r.ip = *ip;
            r.resolved = true;
        }
    }
}

/// Counts one round in each row (matched by host); a host without an address only
/// marks its row unresolved.
pub fn apply_round(rows: &mut [PingRow], round: &PingRound) {
    for h in &round.hosts {
        let Some(r) = rows.iter_mut().find(|r| r.host == h.host) else {
            continue;
        };
        r.ip = h.ip;
        r.resolved = true;
        if h.ip.is_none() {
            continue;
        }
        r.stats.add(h.latency_ms);
        r.last = Some(h.latency_ms);
        if let Some(ms) = h.latency_ms {
            r.hist.push(ms as f64);
        }
    }
}

/// The hosts of the field: commas or spaces between them, blanks and repeats dropped.
fn parse_hosts(text: &str) -> Vec<String> {
    let words: Vec<String> = text.split_whitespace().map(String::from).collect();
    split_hosts(&words)
}

/// The pane's state and its job.
pub struct PingPane {
    /// The targets field (one text field).
    form: Form,
    /// `a` opened the field: it takes every key.
    editing: bool,
    /// The field's text before `a`, put back by `Esc`.
    saved: String,
    pub rows: Vec<PingRow>,
    pub job: Option<Job<PingMsg>>,
    pub paused: bool,
    list: ListState,
    /// Where the rows were drawn, for clicks.
    body: Rect,
}

impl Default for PingPane {
    fn default() -> Self {
        let form = Form::new(vec![Field::text("Targets").with_value(DEFAULT_HOSTS)]);
        let rows = parse_hosts(DEFAULT_HOSTS)
            .into_iter()
            .map(PingRow::new)
            .collect();
        PingPane {
            form,
            editing: false,
            saved: String::new(),
            rows,
            job: None,
            paused: false,
            list: ListState::default(),
            body: Rect::default(),
        }
    }
}

impl PingPane {
    /// The targets field as typed.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn hosts_text(&self) -> &str {
        self.form.text(0)
    }

    /// The targets field is open (and so takes every key).
    pub fn text_focus(&self) -> bool {
        self.editing && self.form.text_focus()
    }

    /// Closes the field, putting back the targets it had.
    pub fn cancel_edit(&mut self) {
        if self.editing {
            let saved = std::mem::take(&mut self.saved);
            self.form.fields[0] = Field::text("Targets").with_value(&saved);
            self.editing = false;
        }
    }

    /// Stops the rounds (the statistics stay).
    pub fn stop(&mut self) {
        self.job = None;
    }

    /// Starts the rounds unless paused, running or without targets.
    pub fn ensure(&mut self, runner: &Runner) {
        if self.paused || self.job.is_some() || self.rows.is_empty() {
            return;
        }
        let hosts = self.rows.iter().map(|r| r.host.clone()).collect();
        self.job = Some(start_pings(runner, hosts));
    }

    pub fn poll(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        for m in job.drain() {
            match m {
                PingMsg::Targets(t) => apply_targets(&mut self.rows, &t),
                PingMsg::Round(r) => apply_round(&mut self.rows, &r),
            }
        }
    }

    /// New targets: rows of hosts still listed keep their statistics; the rounds start
    /// again (at the next tick) on the new list.
    fn set_hosts(&mut self, hosts: Vec<String>) {
        let mut old = std::mem::take(&mut self.rows);
        self.rows = hosts
            .into_iter()
            .map(|h| match old.iter().position(|r| r.host == h) {
                Some(i) => old.swap_remove(i),
                None => PingRow::new(h),
            })
            .collect();
        self.form.fields[0] = Field::text("Targets").with_value(
            &self
                .rows
                .iter()
                .map(|r| r.host.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        );
        self.job = None;
        self.list.clamp(self.rows.len());
    }

    /// A key; `true` when the pane used it.
    pub fn handle(&mut self, key: KeyEvent) -> bool {
        if self.editing {
            match self.form.handle(key) {
                FormOutcome::Submit => {
                    let hosts = parse_hosts(self.form.text(0));
                    if hosts.is_empty() {
                        self.form
                            .set_error(0, Some("at least one host or address".into()));
                    } else {
                        self.editing = false;
                        self.saved.clear();
                        self.set_hosts(hosts);
                    }
                }
                FormOutcome::Ignored if key.code == KeyCode::Esc => self.cancel_edit(),
                FormOutcome::Changed | FormOutcome::Ignored => {}
            }
            return true;
        }
        let len = self.rows.len();
        match key.code {
            KeyCode::Char('a') => {
                self.saved = self.form.text(0).to_string();
                self.editing = true;
            }
            KeyCode::Char('d') => {
                if let Some(i) = self.list.selected().filter(|&i| i < len) {
                    let hosts = self
                        .rows
                        .iter()
                        .enumerate()
                        .filter(|&(j, _)| j != i)
                        .map(|(_, r)| r.host.clone())
                        .collect();
                    self.set_hosts(hosts);
                }
            }
            KeyCode::Char(' ') => {
                self.paused = !self.paused;
                if self.paused {
                    self.job = None;
                }
            }
            KeyCode::Up => self.list.select_prev(len),
            KeyCode::Down => self.list.select_next(len),
            KeyCode::Home => self.list.select_home(len),
            KeyCode::End => self.list.select_end(len),
            _ => return false,
        }
        true
    }

    /// A click selects the row under it; the wheel moves the selection.
    pub fn on_mouse(&mut self, m: MouseEvent) {
        let len = self.rows.len();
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
        let hint = if self.paused {
            "paused · Space resumes"
        } else {
            "1 round/s"
        };
        let blk = panel("PING", CYAN, Some(hint));
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.body = Rect::default();
        let [field, _, head, table] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Fill(1),
        ])
        .areas(inner);
        // The field's error goes on the blank row below it.
        let field_area = Rect {
            height: field.height + 1,
            ..field
        }
        .intersection(inner);
        if self.editing {
            self.form.render_focused(f, field_area, true);
        } else {
            // The whole list (the form's value box is narrower), and how to change it.
            let line = Line::from(vec![
                s("  Targets   ", DIM),
                s(self.form.text(0).to_string(), FG),
                s("   a edit", FAINT),
            ]);
            f.render_widget(Paragraph::new(line), field);
        }
        if self.rows.is_empty() {
            return f.render_widget(
                Paragraph::new(dim_line("No targets: press a to add some")),
                head,
            );
        }
        let host_w = inner
            .width
            .saturating_sub(FIXED_W + MIN_SPARK)
            .clamp(HOST_W.0, HOST_W.1);
        let spark_w = inner.width.saturating_sub(FIXED_W + host_w);
        let spark_w = if spark_w < MIN_SPARK { 0 } else { spark_w };
        let widths = [
            Constraint::Length(1),
            Constraint::Length(host_w),
            Constraint::Length(16),
            Constraint::Length(9),
            Constraint::Length(18),
            Constraint::Length(8),
            Constraint::Length(7),
            Constraint::Length(spark_w),
        ];
        let cols = |r: Rect| Layout::horizontal(widths).split(r);
        let header = [
            "",
            "HOST",
            "IP",
            "LAST",
            "MIN / AVG / MAX",
            "JITTER",
            "LOSS",
        ];
        let hc = cols(Rect { height: 1, ..head });
        for (t, c) in header.iter().zip(hc.iter()) {
            f.render_widget(Paragraph::new(b(*t, FAINT)), *c);
        }
        if spark_w > 0 {
            f.render_widget(Paragraph::new(b("LAST 60", FAINT)), hc[7]);
        }
        self.body = table;
        self.list.clamp(self.rows.len());
        self.list.scroll_into_view(usize::from(table.height));
        for (i, row) in self
            .rows
            .iter()
            .enumerate()
            .skip(self.list.offset())
            .take(usize::from(table.height))
        {
            let y = table.y + u16::try_from(i - self.list.offset()).unwrap_or(0);
            let line = Rect::new(table.x, y, table.width, 1);
            let sel = self.list.selected() == Some(i);
            if sel {
                f.buffer_mut().set_style(line, Style::new().bg(SEL));
            }
            let c = cols(line);
            let cells = row_cells(row, sel, usize::from(host_w));
            for (span, at) in cells.into_iter().zip(c.iter()) {
                f.render_widget(Paragraph::new(Line::from(span)), *at);
            }
            if spark_w > 0 {
                let (data, at) = row.hist.spark(c[7]);
                let color = row
                    .last
                    .map_or(DIM, |ms| latency_span(ms.map(|v| v as f64)).1);
                let max = row.hist.max().ceil().max(5.0) as u64;
                f.render_widget(
                    Sparkline::default()
                        .data(&data)
                        .max(max)
                        .style(Style::new().fg(color)),
                    at,
                );
            }
        }
    }
}

/// The text cells of a row: mark, host, IP, last, min/avg/max, jitter, loss.
fn row_cells(row: &PingRow, sel: bool, host_w: usize) -> Vec<Span<'static>> {
    let mark = if sel { s("▌", CYAN) } else { s(" ", FG) };
    let host: String = if row.host.chars().count() > host_w.saturating_sub(1) {
        let mut h: String = row.host.chars().take(host_w.saturating_sub(2)).collect();
        h.push('…');
        h
    } else {
        row.host.clone()
    };
    let none = || s("—", DIM);
    let ip = match (row.ip, row.resolved) {
        (Some(ip), _) => s(ip.to_string(), DIM),
        (None, true) => b("ERROR", RED),
        (None, false) => s("…", DIM),
    };
    if row.unresolved() || row.stats.sent == 0 {
        return vec![mark, s(host, FG), ip, none(), none(), none(), none()];
    }
    let (last, last_c) = latency_span(row.last.flatten().map(|v| v as f64));
    let st = &row.stats;
    let mma = match (st.min_ms, st.avg_ms(), st.max_ms) {
        (Some(min), Some(avg), Some(max)) => s(format!("{min} / {avg:.1} / {max}"), FG),
        _ => none(),
    };
    let jitter = st
        .jitter_ms()
        .map_or_else(none, |j| s(format!("{j:.1}"), FG));
    let loss = st.loss_pct();
    vec![
        mark,
        s(host, FG),
        ip,
        s(last, last_c),
        mma,
        jitter,
        s(format!("{loss:.0} %"), level_color(loss_level(loss))),
    ]
}

#[cfg(test)]
impl PingPane {
    /// The sample's targets with a minute of replies, a timeout and an unresolved name.
    pub(crate) fn fill_sample(&mut self) {
        use avlt_core::net::model::PingHost;
        let targets = [
            ("192.168.1.1", Some(Ipv4Addr::new(192, 168, 1, 1)), 1u64),
            ("8.8.8.8", Some(Ipv4Addr::new(8, 8, 8, 8)), 14),
            ("1.1.1.1", Some(Ipv4Addr::new(1, 1, 1, 1)), 11),
            ("console.local", None, 0),
        ];
        self.rows = targets
            .iter()
            .map(|(h, ..)| PingRow::new((*h).to_string()))
            .collect();
        for i in 0..60u64 {
            let hosts = targets
                .iter()
                .map(|&(h, ip, base)| {
                    let ms = (i % 13 != 5 || base < 5).then_some(base + (i * 7 + base) % 5);
                    PingHost {
                        host: h.into(),
                        ip,
                        online: ms.is_some(),
                        latency_ms: ms,
                        failures: 0,
                    }
                })
                .collect();
            apply_round(
                &mut self.rows,
                &PingRound {
                    elapsed_s: i as f64,
                    hosts,
                },
            );
        }
        let text = targets.map(|t| t.0).join(", ");
        self.form.fields[0] = Field::text("Targets").with_value(&text);
    }
}
