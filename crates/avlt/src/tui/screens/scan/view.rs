//! Drawing of the Scan screen, and the host rows Home reuses.

use std::time::Instant;

use avlt_core::net::format::latency_level;
use avlt_core::net::ports::service_name;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Block, Cell, Chart, Dataset, GraphType, Paragraph, Row, Table};

use super::{HostRow, ScanScreen, ScanState};
use crate::tui::feeds::Feeds;
use crate::tui::screens::{b, dim_line, key_badge, kv, latency_span, s};
use crate::tui::theme::{
    AMBER, BLUE, CYAN, DIM, FAINT, FG, FULL_COLS, GREEN, RED, SEL, level_color,
};
use crate::tui::widgets::{bar, panel};

/// Label width of the detail panel.
const LABEL_W: usize = 11;
/// Height of the detail panel under the table (narrow layout).
const NARROW_DETAIL_H: u16 = 11;

/// A latency as the table shows it: `<1 ms`, `1.9 ms`, `38 ms`.
pub fn ms_text(ms: f64) -> String {
    if ms < 1.0 {
        "<1 ms".to_string()
    } else if ms < 10.0 && ms.fract() != 0.0 {
        format!("{ms:.1} ms")
    } else {
        format!("{ms:.0} ms")
    }
}

/// The port's service name, or its number.
fn port_name(port: u16) -> String {
    service_name(port).map_or_else(|| port.to_string(), str::to_string)
}

fn port_color(port: u16) -> Color {
    match port {
        80 | 443 | 8000 | 8080 | 8443 => BLUE,
        53 | 123 | 161 | 5353 => CYAN,
        _ => DIM,
    }
}

/// The open ports as text (for the filter).
pub(super) fn services_text(row: &HostRow) -> String {
    row.ports
        .iter()
        .flatten()
        .map(|&p| port_name(p))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The open ports, ` · ` between them; empty until scanned.
fn services_spans(row: &HostRow) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for &p in row.ports.iter().flatten() {
        if !spans.is_empty() {
            spans.push(s(" · ", FAINT));
        }
        spans.push(s(port_name(p), port_color(p)));
    }
    spans
}

/// Column widths: `full` adds MAC and the latency bar (Scan); compact is Home's.
pub fn host_widths(full: bool) -> Vec<Constraint> {
    if full {
        vec![
            Constraint::Length(1),
            Constraint::Length(15),
            Constraint::Length(17),
            Constraint::Length(17),
            Constraint::Length(16),
            Constraint::Length(17),
            Constraint::Fill(1),
        ]
    } else {
        vec![
            Constraint::Length(1),
            Constraint::Length(15),
            Constraint::Length(15),
            Constraint::Length(14),
            Constraint::Length(9),
            Constraint::Fill(1),
        ]
    }
}

pub fn host_header(full: bool) -> Row<'static> {
    let cols: &[&str] = if full {
        &["", "IP", "NAME", "MAC", "VENDOR", "LATENCY", "SERVICES"]
    } else {
        &["", "IP", "NAME", "VENDOR", "LATENCY", "SERVICES"]
    };
    Row::new(cols.iter().map(|c| Cell::from(b(*c, FAINT))))
}

/// One host: status dot, IP, name, (MAC), vendor, latency (with a bar), services.
pub fn host_row(row: &HostRow, full: bool) -> Row<'static> {
    let h = &row.host;
    let ms = row.latency();
    let (ms_str, color) = latency_span(ms);
    let name = match (&h.hostname, row.resolved) {
        (Some(n), _) => s(n.clone(), CYAN),
        (None, false) => s("…", DIM),
        (None, true) if h.this_pc => s("(this PC)", DIM),
        (None, true) => s("—", FAINT),
    };
    let mut cells = vec![
        Cell::from(s("●", color)),
        Cell::from(b(h.ip.to_string(), FG)),
        Cell::from(name),
    ];
    if full {
        cells.push(Cell::from(s(h.mac.clone().unwrap_or_default(), DIM)));
    }
    cells.push(Cell::from(s(h.vendor.clone().unwrap_or_default(), FG)));
    if full {
        let ratio = ms.map_or(1.0, |m| (m / 40.0).clamp(0.05, 1.0));
        let mut spans = vec![s(format!("{ms_str:>7} "), color)];
        spans.extend(bar(ratio, 8, color));
        cells.push(Cell::from(Line::from(spans)));
    } else {
        cells.push(Cell::from(s(ms_str, color)));
    }
    cells.push(Cell::from(Line::from(services_spans(row))));
    Row::new(cells)
}

/// What the table shows instead of rows (before a scan, while it starts, after errors).
pub fn empty_text(state: &ScanState) -> Option<Line<'static>> {
    if !state.rows.is_empty() {
        return None;
    }
    let Some(target) = state.target_text() else {
        let color = if state.adapter_loading { DIM } else { AMBER };
        return Some(Line::from(s(state.no_target_text(), color)));
    };
    Some(if state.running {
        dim_line(format!("Scanning {target}…"))
    } else if let Some(e) = &state.error {
        dim_line(e.clone())
    } else if state.finished.is_some() {
        dim_line("No hosts answered")
    } else {
        Line::from(vec![
            s("Press ", DIM),
            b("s", CYAN),
            s(format!(" to scan {target}"), DIM),
        ])
    })
}

/// Seconds the scan took (or has taken so far).
pub fn scan_secs(state: &ScanState) -> Option<f64> {
    let start = state.started?;
    let end = state.finished.unwrap_or_else(Instant::now);
    Some(end.saturating_duration_since(start).as_secs_f64())
}

/// Hosts by latency level: good, look, problem.
pub fn level_counts(state: &ScanState) -> [usize; 3] {
    let mut n = [0; 3];
    for r in &state.rows {
        match r.latency() {
            Some(ms) => match latency_level(ms) {
                avlt_core::sys::format::Level::Good => n[0] += 1,
                avlt_core::sys::format::Level::Warn => n[1] += 1,
                avlt_core::sys::format::Level::Bad => n[2] += 1,
            },
            None => n[2] += 1,
        }
    }
    n
}

impl ScanScreen {
    /// Draws the top bar, the table and the selected host's detail (right of the table
    /// from [`FULL_COLS`], below it when narrower).
    pub fn render(
        &mut self,
        f: &mut Frame,
        area: Rect,
        state: &mut ScanState,
        feeds: &Feeds,
        marker: Marker,
    ) {
        let visible = self.sync(state);
        let state: &ScanState = state;
        let [top, main] =
            Layout::vertical([Constraint::Length(3), Constraint::Fill(1)]).areas(area);
        self.render_top(f, top, state, feeds);
        let (tbl, det) = if area.width >= FULL_COLS {
            let [t, d] =
                Layout::horizontal([Constraint::Percentage(70), Constraint::Percentage(30)])
                    .areas(main);
            (t, d)
        } else {
            let [t, d] =
                Layout::vertical([Constraint::Fill(1), Constraint::Length(NARROW_DETAIL_H)])
                    .areas(main);
            (t, d)
        };
        self.render_table(f, tbl, state, &visible);
        let wide = area.width >= FULL_COLS;
        self.render_detail(f, det, state, marker, wide);
    }

    fn render_top(&self, f: &mut Frame, area: Rect, state: &ScanState, feeds: &Feeds) {
        let blk = panel("SCAN", GREEN, None);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        let mut spans = vec![s("Range ", DIM)];
        let range_x = inner.x + 6;
        const FIELD_W: u16 = 18;
        if self.editing_range {
            spans.push(s(" ".repeat(usize::from(FIELD_W)), FG));
        } else {
            let t = state.target_text().unwrap_or_else(|| "—".into());
            spans.push(b(format!("{t:<18}"), CYAN));
        }
        let iface = feeds
            .adapter
            .ready()
            .map_or_else(|| "—".to_string(), |a| a.name.clone());
        let (done, total) = state.progress;
        let ratio = if total == 0 {
            0.0
        } else {
            done as f64 / total as f64
        };
        let bar_color = if state.error.is_some() { RED } else { GREEN };
        let secs = scan_secs(state).map_or(String::new(), |t| format!(" · {t:.1} s"));
        let [g, w, r] = level_counts(state);
        let show_filter = self.filtering || !self.filter.value().is_empty();
        // Room the filter needs (label and field), kept when the line is short.
        let filter_w = if show_filter {
            11 + u16::try_from(self.filter.value().chars().count() + 2).unwrap_or(u16::MAX)
        } else {
            0
        };
        // The middle of the line, fullest first: seconds, the counts, the interface
        // and the bar's width give way so the range and the filter always show.
        let middle = |secs_on: bool, counts: bool, iface_on: bool, bar_w: u16| {
            let mut m = Vec::new();
            if iface_on {
                m.extend([s("  Interface ", DIM), s(iface.clone(), FG)]);
            }
            m.push(s("   ", FG));
            if bar_w > 0 {
                m.extend(bar(ratio, bar_w, bar_color));
                m.push(s("  ", FG));
            }
            let secs = if secs_on { secs.as_str() } else { "" };
            m.push(s(format!("{done}/{total}{secs}"), DIM));
            m.push(s(format!("    {} hosts  ", state.rows.len()), FG));
            if counts {
                m.extend([
                    s(format!("● {g} "), GREEN),
                    s(format!("● {w} "), AMBER),
                    s(format!("● {r} "), RED),
                ]);
            }
            m
        };
        let left = crate::tui::chrome::line_width(&spans);
        let room = inner.width.saturating_sub(left + filter_w);
        let configs = [
            (true, true, true, 24),
            (false, true, true, 24),
            (false, false, true, 24),
            (false, false, true, 12),
            (false, false, false, 12),
            (false, false, false, 0),
        ];
        let mid = configs
            .iter()
            .map(|&(a, b, c, d)| middle(a, b, c, d))
            .find(|m| crate::tui::chrome::line_width(m) <= room)
            .unwrap_or_default();
        spans.extend(mid);
        let filter_x;
        if show_filter {
            spans.push(s("    Filter ", DIM));
            filter_x = inner.x + crate::tui::chrome::line_width(&spans);
            if self.filtering {
                spans.push(Span::styled(
                    " ".repeat(self.filter.value().chars().count() + 2),
                    Style::new().bg(SEL),
                ));
            } else {
                spans.push(Span::styled(
                    format!(" {} ", self.filter.value()),
                    Style::new().fg(FG).bg(SEL),
                ));
            }
        } else {
            filter_x = 0;
        }
        f.render_widget(Paragraph::new(Line::from(spans)), inner);
        if self.editing_range {
            let field = Rect::new(range_x, inner.y, FIELD_W, 1).intersection(inner);
            self.range.render(f, field, true);
            if self.range_error.is_some() {
                f.buffer_mut().set_style(field, Style::new().fg(RED));
            }
        }
        if self.filtering {
            let w = u16::try_from(self.filter.value().chars().count() + 1).unwrap_or(u16::MAX);
            let field = Rect::new(filter_x + 1, inner.y, w, 1).intersection(inner);
            f.buffer_mut().set_style(field, Style::new().bg(SEL));
            self.filter.render(f, field, true);
        }
    }

    fn render_table(&mut self, f: &mut Frame, area: Rect, state: &ScanState, visible: &[usize]) {
        let hint = format!("sorted by {} ▲", self.sort.label());
        let blk = panel("HOSTS", GREEN, Some(&hint));
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.table_body = Rect::default();
        if let Some(line) = empty_text(state) {
            let at = Rect::new(inner.x, inner.y.saturating_add(1), inner.width, 1);
            f.render_widget(Paragraph::new(line), at.intersection(inner));
            return;
        }
        if visible.is_empty() {
            let at = Rect::new(inner.x, inner.y.saturating_add(1), inner.width, 1);
            f.render_widget(
                Paragraph::new(dim_line("No hosts match the filter")),
                at.intersection(inner),
            );
            return;
        }
        // Header and a blank line.
        let header_h = 2;
        let body = Rect::new(
            inner.x,
            inner.y.saturating_add(header_h),
            inner.width,
            inner.height.saturating_sub(header_h),
        );
        self.table_body = body;
        self.list.scroll_into_view(usize::from(body.height));
        let rows: Vec<Row> = visible
            .iter()
            .filter_map(|&i| state.rows.get(i))
            .map(|r| host_row(r, true))
            .collect();
        let mut ts = self.list.table_state();
        f.render_stateful_widget(
            Table::new(rows, host_widths(true))
                .header(host_header(true).bottom_margin(1))
                .row_highlight_style(Style::new().bg(SEL))
                .highlight_symbol(Span::styled("▌", Style::new().fg(CYAN))),
            inner,
            &mut ts,
        );
    }

    fn render_detail(
        &self,
        f: &mut Frame,
        area: Rect,
        state: &ScanState,
        marker: Marker,
        wide: bool,
    ) {
        let row = self.selected.and_then(|ip| state.row(ip));
        let Some(row) = row else {
            let blk = panel("HOST", CYAN, None);
            let inner = blk.inner(area).inner(Margin::new(1, 0));
            f.render_widget(blk, area);
            f.render_widget(Paragraph::new(dim_line("No host selected")), inner);
            return;
        };
        let blk = panel(&row.host.ip.to_string(), CYAN, None);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        let info = self.info_lines(row);
        let actions = self.action_lines();
        if wide {
            let info_h = u16::try_from(info.len()).unwrap_or(u16::MAX);
            let [i, c, a] = Layout::vertical([
                Constraint::Length(info_h),
                Constraint::Fill(1),
                Constraint::Length(7),
            ])
            .areas(inner);
            f.render_widget(Paragraph::new(info), i);
            render_ping(f, c, row, marker, self.paused());
            f.render_widget(Paragraph::new(actions), a);
        } else {
            let [i, c, a] = Layout::horizontal([
                Constraint::Percentage(40),
                Constraint::Percentage(38),
                Constraint::Percentage(22),
            ])
            .spacing(2)
            .areas(inner);
            f.render_widget(Paragraph::new(info), i);
            render_ping(f, c, row, marker, self.paused());
            f.render_widget(Paragraph::new(actions), a);
        }
    }

    fn info_lines(&self, row: &HostRow) -> Vec<Line<'static>> {
        let h = &row.host;
        let text = |o: &Option<String>| match (o, row.resolved) {
            (Some(v), _) => s(v.clone(), FG),
            (None, false) => s("…", DIM),
            (None, true) => s("—", FAINT),
        };
        let name = match &h.hostname {
            Some(n) => b(n.clone(), FG),
            None => text(&None),
        };
        let (ms, color) = latency_span(row.latency());
        let mut latency = vec![b(ms, color)];
        if let Some(p) = &row.ping
            && row.ping_live
            && p.sent > 0
        {
            let loss = p.lost as f64 * 100.0 / p.sent as f64;
            let c = if p.lost > 0 { AMBER } else { DIM };
            latency.push(s(format!("  loss {loss:.0} %"), c));
        }
        let mut lines = vec![
            kv("Name", LABEL_W, vec![name]),
            kv("MAC", LABEL_W, vec![text(&h.mac)]),
            kv("Vendor", LABEL_W, vec![text(&h.vendor)]),
            kv("Latency", LABEL_W, latency),
            Line::default(),
            Line::from(s("OPEN PORTS", DIM)),
        ];
        match (&row.ports, self.scanning_ports()) {
            (_, true) => lines.push(dim_line("  scanning…")),
            (None, false) => lines.push(Line::from(vec![
                s("  press ", DIM),
                s("t", CYAN),
                s(" to scan", DIM),
            ])),
            (Some(p), false) if p.is_empty() => lines.push(dim_line("  none open")),
            (Some(p), false) => {
                for &port in p {
                    lines.push(Line::from(vec![
                        s(format!("  {port:<6}"), CYAN),
                        s(port_name(port), FG),
                    ]));
                }
            }
        }
        lines.push(Line::default());
        lines
    }

    fn action_lines(&self) -> Vec<Line<'static>> {
        let ping = if self.pinging() {
            "pause ping"
        } else {
            "resume ping"
        };
        let mut lines = vec![Line::from(s("ACTIONS", DIM))];
        for (k, d) in [
            ("p", ping),
            ("w", "open web page"),
            ("t", "scan ports"),
            ("c", "copy IP / MAC"),
        ] {
            lines.push(Line::from(vec![key_badge(k, CYAN), s(format!(" {d}"), FG)]));
        }
        lines
    }
}

/// The last 60 s of the host's ping, marked "paused" when it is not running.
fn render_ping(f: &mut Frame, area: Rect, row: &HostRow, marker: Marker, paused: bool) {
    if area.height == 0 {
        return;
    }
    let mut title = vec![s("PING LAST 60 s", DIM)];
    if !row.ping_live && row.ping.is_some() {
        title.push(s("  paused", AMBER));
    }
    let title = Line::from(title);
    let Some(track) = row.ping.as_ref().filter(|t| t.sent > 0) else {
        let hint = if paused {
            Line::from(vec![
                s("paused · press ", DIM),
                s("p", CYAN),
                s(" to resume", DIM),
            ])
        } else if row.ping_live {
            dim_line("waiting for the first reply…")
        } else {
            dim_line("starting…")
        };
        return f.render_widget(Paragraph::new(vec![title, hint]), area);
    };
    let pts = track.hist.points();
    let top = (track.hist.max() * 1.2).max(1.0).ceil();
    let color = track
        .last_ms
        .map_or(RED, |ms| level_color(latency_level(ms)));
    let chart = Chart::new(vec![
        Dataset::default()
            .marker(marker)
            .graph_type(GraphType::Line)
            .style(Style::new().fg(color))
            .data(&pts),
    ])
    .block(Block::new().title(title))
    .x_axis(Axis::default().bounds([0.0, (crate::tui::feeds::PING_HISTORY - 1) as f64]))
    .y_axis(
        Axis::default()
            .bounds([0.0, top])
            .style(Style::new().fg(FAINT))
            .labels(vec![s("0", DIM), s(format!("{top:.0}ms"), DIM)]),
    );
    f.render_widget(chart, area);
}
