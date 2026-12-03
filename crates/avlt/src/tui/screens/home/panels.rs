//! One function per Home panel. Each reads only the feeds and draws a
//! `Failed` feed as its message in [`DIM`] and a `Loading` one as `…`.

use avlt_core::edid::check::Severity;
use avlt_core::net::format::{format_link_speed, latency_level};
use avlt_core::sys::format::{disk_level, load_level};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};

use crate::tui::feeds::{EdidSummary, Feeds, PingTrack, Slot};
use crate::tui::screens::network::edit::wrap;
use crate::tui::screens::{b, dim_line, focused, kv, latency_span, rate_text, s, slot_line};
use crate::tui::theme::{AMBER, BG, BLUE, CYAN, DIM, FAINT, FG, GREEN, MAGENTA, RED, level_color};
use crate::tui::widgets::{LineGraph, Series, SeriesColor, bar, latency_top, nice_ceil, panel};

/// Label width of the Network panel.
const NET_LABEL: usize = 11;

/// Draws `block` (focus-colored) and returns its inside, one column in from the sides.
fn frame(f: &mut Frame, area: Rect, block: Block<'static>, focus: bool) -> Rect {
    let block = focused(block, focus);
    let inner = block.inner(area).inner(Margin::new(1, 0));
    f.render_widget(block, area);
    inner
}

/// A size: `2.1 GB`, `410 MB`.
fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else {
        format!("{:.0} MB", b / 1e6)
    }
}

/// A ping's latest value: `…` before the first round, a red `—` on timeout.
fn ping_value(t: &PingTrack) -> (String, Color) {
    if t.sent == 0 {
        ("…".into(), DIM)
    } else {
        latency_span(t.last_ms)
    }
}

/// A rate as whole numbers: `kb/s` below 1 Mb/s, else `Mb/s` (`43 Mb/s`).
pub fn rate_short(bps: f64) -> String {
    if bps >= 1e6 {
        format!("{:.0} Mb/s", bps / 1e6)
    } else {
        format!("{:.0} kb/s", bps / 1e3)
    }
}

/// An axis label: like [`rate_short`], with one decimal where a half step is not whole
/// (`2.5 Mb/s`).
fn axis_label(bps: f64) -> String {
    if bps >= 1e6 && (bps / 1e6).fract() != 0.0 {
        format!("{:.1} Mb/s", bps / 1e6)
    } else {
        rate_short(bps)
    }
}

/// The text column of the Network panel.
const NET_TEXT_W: u16 = 34;
/// The text column of a Latency target.
const LAT_TEXT_W: u16 = 32;
/// Narrower than this a graph is left out.
const MIN_GRAPH_W: u16 = 16;

/// The hint under a panel whose tab has key `tab` (`4 detail`); none when the tab is
/// hidden.
fn detail(tab: Option<usize>) -> Option<String> {
    tab.map(|n| format!("{n} detail"))
}

/// `label` right-aligned on the first row of `area`, over whatever is drawn there.
fn corner_label(f: &mut Frame, area: Rect, label: String) {
    let w = u16::try_from(label.chars().count() + 1).unwrap_or(u16::MAX);
    if area.width <= w || area.height == 0 {
        return;
    }
    let at = Rect::new(area.right() - w, area.y, w, 1);
    f.render_widget(
        Paragraph::new(s(format!(" {label}"), DIM)).alignment(Alignment::Right),
        at,
    );
}

pub fn network(
    f: &mut Frame,
    area: Rect,
    feeds: &Feeds,
    focus: bool,
    marker: Marker,
    tab: Option<usize>,
) {
    let inner = frame(
        f,
        area,
        panel("NETWORK", CYAN, detail(tab).as_deref()),
        focus,
    );
    let Some(a) = feeds.adapter.ready() else {
        let line = slot_line(&feeds.adapter).unwrap_or_default();
        return f.render_widget(Paragraph::new(line), inner);
    };
    let (status, sc) = if a.up {
        ("Connected", GREEN)
    } else {
        ("Disconnected", RED)
    };
    let name: String = a
        .name
        .chars()
        .take(usize::from(NET_TEXT_W) - NET_LABEL)
        .collect();
    let ipv4 = match a.primary_ipv4() {
        Some(c) => vec![
            b(c.address.to_string(), CYAN),
            s(format!(" /{}", c.prefix), FG),
            s(if a.dhcp { " DHCP" } else { " static" }, DIM),
        ],
        None => vec![s("—", DIM)],
    };
    let rx_peak = feeds.rx_hist.max();
    let tx_peak = feeds.tx_hist.max();
    let rate = |v: Option<f64>| v.map_or_else(|| "—".to_string(), rate_text);
    let now = |d: Option<f64>| format!("{:<10}", rate(d));
    let rate_line = |label: &'static str, c: Color, d: Option<f64>, peak: f64| {
        Line::from(vec![
            b(label, c),
            b(format!(" {}", now(d)), FG),
            s(format!(" peak {}", rate_short(peak)), DIM),
        ])
    };
    let mut lines = vec![
        kv("Adapter", NET_LABEL, vec![b(name, FG)]),
        kv(
            "Status",
            NET_LABEL,
            vec![
                s("● ", sc),
                s(status, sc),
                s(
                    a.link_speed_bps
                        .map(|b| format!(" {}", format_link_speed(b)))
                        .unwrap_or_default(),
                    DIM,
                ),
            ],
        ),
        kv("IPv4", NET_LABEL, ipv4),
        Line::default(),
        rate_line(
            "▼ RX",
            GREEN,
            feeds.traffic.as_ref().map(|t| t.down_bps),
            rx_peak,
        ),
        rate_line(
            "▲ TX",
            MAGENTA,
            feeds.traffic.as_ref().map(|t| t.up_bps),
            tx_peak,
        ),
    ];
    // Short: the spacer goes, then RX/TX move above IPv4.
    if inner.height < 6 {
        lines.remove(3);
    }
    if inner.height < 5 {
        lines.swap(2, 3);
        lines.swap(3, 4);
    }
    let [txt, graph] = Layout::horizontal([
        Constraint::Length(NET_TEXT_W.min(inner.width)),
        Constraint::Fill(1),
    ])
    .areas(inner);
    f.render_widget(Paragraph::new(lines), txt);
    if graph.width < MIN_GRAPH_W {
        return;
    }
    let graph = graph.inner(Margin::new(1, 0));
    let top = nice_ceil(rx_peak.max(tx_peak)).max(1e4);
    let (rx, tx) = (feeds.rx_hist.values(), feeds.tx_hist.values());
    f.render_widget(
        LineGraph {
            series: vec![
                Series {
                    values: &rx,
                    color: SeriesColor::Fixed(GREEN),
                },
                Series {
                    values: &tx,
                    color: SeriesColor::Fixed(MAGENTA),
                },
            ],
            top,
            marker,
            grid: true,
        },
        graph,
    );
    corner_label(f, graph, rate_short(top));
}

pub fn traffic(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool, marker: Marker) {
    let name = feeds.adapter.ready().map(|a| a.name.clone());
    let title = match &name {
        Some(n) => format!("TRAFFIC · {n}"),
        None => "TRAFFIC".to_string(),
    };
    let inner = frame(f, area, panel(&title, CYAN, Some("last 5 min")), focus);
    if feeds.rx_hist.last().is_none() {
        let line = slot_line(&feeds.adapter).unwrap_or_else(|| dim_line("…"));
        return f.render_widget(Paragraph::new(line), inner);
    }
    let [legend, body] =
        Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);
    let [gutter, graph] =
        Layout::horizontal([Constraint::Length(9), Constraint::Fill(1)]).areas(body);
    let rate = |v: Option<f64>| v.map_or_else(|| "—".to_string(), rate_text);
    let down = feeds.traffic.as_ref().map(|t| t.down_bps);
    let up = feeds.traffic.as_ref().map(|t| t.up_bps);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            b("▼ RX ", GREEN),
            s(rate(down), FG),
            s("   ", FG),
            b("▲ TX ", MAGENTA),
            s(rate(up), FG),
        ]))
        .alignment(Alignment::Right),
        legend,
    );
    let top = nice_ceil(feeds.rx_hist.max().max(feeds.tx_hist.max())).max(1e4);
    let (rx, tx) = (feeds.rx_hist.values(), feeds.tx_hist.values());
    f.render_widget(
        LineGraph {
            series: vec![
                Series {
                    values: &rx,
                    color: SeriesColor::Fixed(GREEN),
                },
                Series {
                    values: &tx,
                    color: SeriesColor::Fixed(MAGENTA),
                },
            ],
            top,
            marker,
            grid: true,
        },
        graph,
    );
    if body.height == 0 {
        return;
    }
    let mut label = |y: u16, text: String| {
        f.render_widget(
            Paragraph::new(s(text, DIM)),
            Rect::new(gutter.x, gutter.y + y, gutter.width, 1),
        );
    };
    label(0, axis_label(top));
    if body.height > 2 {
        label(body.height / 2, axis_label(top / 2.0));
    }
    label(body.height - 1, "0".to_string());
}

/// `0.8`, `11`: one decimal below 10 ms.
fn ms_short(ms: f64) -> String {
    if ms < 10.0 {
        format!("{ms:.1}")
    } else {
        format!("{ms:.0}")
    }
}

pub fn latency(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool, marker: Marker) {
    let inner = frame(
        f,
        area,
        panel("LATENCY", CYAN, Some("last 5 min · continuous ping")),
        focus,
    );
    if feeds.pings.is_empty() {
        let line = slot_line(&feeds.adapter)
            .unwrap_or_else(|| dim_line("No targets — press , to add one"));
        return f.render_widget(Paragraph::new(line), inner);
    }
    let gateway = feeds
        .adapter
        .ready()
        .and_then(|a| a.gateways.first().copied());
    // Up to four lines per target and a spacer; fewer when the panel is short.
    let n = u16::try_from(feeds.pings.len()).unwrap_or(u16::MAX);
    let row_h = (inner.height / n.max(1)).clamp(1, 5);
    let rows = Layout::vertical(vec![Constraint::Length(row_h); feeds.pings.len()]).split(inner);
    for (t, r) in feeds.pings.iter().zip(rows.iter()) {
        if r.height == 0 {
            continue;
        }
        let (ms, c) = ping_value(t);
        let dot = if t.sent == 0 { DIM } else { c };
        let name = if gateway.is_some_and(|g| t.ip == Some(g) || t.host == g.to_string()) {
            "Gateway".to_string()
        } else {
            t.host.clone()
        };
        let ip =
            t.ip.map_or_else(|| "unresolved".to_string(), |ip| ip.to_string());
        let stats = t.hist.stats();
        let loss = stats.map_or(0.0, |st| st.loss_pct);
        let loss_c = if loss > 0.0 { RED } else { DIM };
        let loss_spans = vec![s("loss ", DIM), s(format!("{loss:.1} %"), loss_c)];
        let stat_spans = match stats {
            Some(st) => vec![
                s("min ", DIM),
                s(ms_short(st.min), FG),
                s("  avg ", DIM),
                s(ms_short(st.avg), FG),
                s("  max ", DIM),
                s(ms_short(st.max), level_color(latency_level(st.max))),
            ],
            None => vec![s("min —  avg —  max —", DIM)],
        };
        let mut head = vec![s("● ", dot), b(name.clone(), FG), s(format!("  {ms}"), c)];
        let mut addr = vec![s(format!("  {ip}"), DIM)];
        // Spans that fit in `w` columns after `line`.
        let fits = |line: &[Span], more: &[Span], w: u16| {
            Line::from(line.to_vec()).width() + Line::from(more.to_vec()).width() <= usize::from(w)
        };
        let mut gap_loss = vec![s("  ", DIM)];
        gap_loss.extend(loss_spans.clone());
        if row_h == 1 {
            // One line, no graph: name (cut to fit), ms, min avg max, loss if room.
            let mut rest = vec![s(format!("  {ms}  "), c)];
            match stats {
                Some(st) => rest.extend([
                    s("min ", DIM),
                    s(ms_short(st.min), FG),
                    s(" avg ", DIM),
                    s(ms_short(st.avg), FG),
                    s(" max ", DIM),
                    s(ms_short(st.max), level_color(latency_level(st.max))),
                ]),
                None => rest.push(s("min — avg — max —", DIM)),
            }
            let room = usize::from(r.width)
                .saturating_sub(Line::from(rest.clone()).width() + 2)
                .max(6);
            let mut line = vec![
                s("● ", dot),
                b(name.chars().take(room).collect::<String>(), FG),
            ];
            line.extend(rest);
            if fits(&line, &gap_loss, r.width) {
                line.extend(gap_loss);
            }
            f.render_widget(Paragraph::new(Line::from(line)), *r);
            continue;
        }
        let text = match row_h {
            2 => {
                if fits(&head, &gap_loss, LAT_TEXT_W.min(r.width)) {
                    head.extend(gap_loss);
                }
                let mut l2 = vec![s("  ", DIM)];
                l2.extend(stat_spans);
                vec![Line::from(std::mem::take(&mut head)), Line::from(l2)]
            }
            3 => {
                addr.push(s("  ", DIM));
                addr.extend(loss_spans);
                let mut l3 = vec![s("  ", DIM)];
                l3.extend(stat_spans);
                vec![
                    Line::from(std::mem::take(&mut head)),
                    Line::from(addr),
                    Line::from(l3),
                ]
            }
            _ => {
                let mut l3 = vec![s("  ", DIM)];
                l3.extend(stat_spans);
                let mut l4 = vec![s("  ", DIM)];
                l4.extend(loss_spans);
                vec![
                    Line::from(std::mem::take(&mut head)),
                    Line::from(addr),
                    Line::from(l3),
                    Line::from(l4),
                ]
            }
        };
        let [l, g] = Layout::horizontal([
            Constraint::Length(LAT_TEXT_W.min(r.width)),
            Constraint::Fill(1),
        ])
        .areas(*r);
        f.render_widget(Paragraph::new(text), l);
        if g.width < MIN_GRAPH_W {
            continue;
        }
        let g = g.inner(Margin::new(1, 0));
        let g = Rect {
            height: if row_h >= 4 { g.height - 1 } else { g.height },
            ..g
        };
        let top = stats.map_or(2.0, |st| latency_top(&st));
        let values = t.hist.values();
        f.render_widget(
            LineGraph {
                series: vec![Series {
                    values: &values,
                    color: SeriesColor::ByLatency,
                }],
                top,
                marker,
                grid: false,
            },
            g,
        );
        corner_label(f, g, format!("{top:.0} ms"));
    }
}

/// `CPU   ━━━━━━━━  42%  detail`.
fn meter(label: &str, pct: Option<f64>, color: Color, width: u16, detail: String) -> Line<'static> {
    let mut spans = vec![s(format!("{label:<6}"), DIM)];
    spans.extend(bar(pct.unwrap_or(0.0) / 100.0, width, color));
    let value = pct.map_or_else(|| "   —".to_string(), |p| format!("{p:>3.0}%"));
    spans.push(b(format!("  {value}"), if color == RED { RED } else { FG }));
    spans.push(s(format!("  {detail}"), DIM));
    Line::from(spans)
}

pub fn system(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool, tab: Option<usize>) {
    let inner = frame(
        f,
        area,
        panel("SYSTEM", BLUE, detail(tab).as_deref()),
        focus,
    );
    let Some(t) = feeds.telemetry.ready() else {
        let line = slot_line(&feeds.telemetry).unwrap_or_default();
        return f.render_widget(Paragraph::new(line), inner);
    };
    // Label, value and detail around the bar.
    let w = inner.width.saturating_sub(6 + 7 + 14).clamp(4, 26);
    let gib = |b: u64| b as f64 / (1u64 << 30) as f64;
    let ram = format!(
        "{:.1}/{:.0} GB",
        gib(t.ram_used_bytes),
        gib(t.ram_total_bytes)
    );
    let free = gib(t.disk_total_bytes.saturating_sub(t.disk_used_bytes));
    let mut lines = vec![
        meter(
            "CPU",
            Some(t.cpu_pct),
            level_color(load_level(t.cpu_pct)),
            w,
            String::new(),
        ),
        meter(
            "RAM",
            Some(t.ram_pct),
            level_color(load_level(t.ram_pct)),
            w,
            ram,
        ),
        meter(
            "GPU",
            t.gpu_pct,
            t.gpu_pct.map_or(FAINT, |g| level_color(load_level(g))),
            w,
            String::new(),
        ),
        meter(
            "C:",
            Some(t.disk_pct),
            level_color(disk_level(t.disk_pct)),
            w,
            format!("{free:.0} GB free"),
        ),
        Line::default(),
    ];
    match &feeds.top {
        Slot::Ready(top) => {
            lines.push(Line::from(s(
                format!("{:<24}{:>6}  {:>7}", "PROCESS", "CPU", "MEM"),
                FAINT,
            )));
            for p in top.processes.iter().take(4) {
                let name: String = p.name.chars().take(23).collect();
                lines.push(Line::from(vec![
                    s(format!("{name:<24}"), if p.critical { AMBER } else { FG }),
                    s(format!("{:>5.1}%", p.cpu_pct), CYAN),
                    s(format!("  {:>7}", size_text(p.memory_bytes)), DIM),
                ]));
            }
        }
        other => lines.extend(slot_line(other)),
    }
    f.render_widget(Paragraph::new(lines), inner);
}

pub fn audio(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool, tab: Option<usize>) {
    let inner = frame(
        f,
        area,
        panel("AUDIO", MAGENTA, detail(tab).as_deref()),
        focus,
    );
    let mut lines = Vec::new();
    match &feeds.audio {
        Slot::Ready(a) => {
            let out = a.playback.iter().find(|d| d.default);
            match out {
                Some(d) => lines.push(Line::from(vec![
                    s("OUTPUT  ", DIM),
                    s("● ", GREEN),
                    b(d.name.clone(), FG),
                ])),
                None => lines.push(Line::from(vec![s("OUTPUT  ", DIM), s("none", DIM)])),
            }
            if out.is_some() {
                let w = inner.width.saturating_sub(8 + 8).clamp(4, 30);
                let mut v = vec![s("  Vol   ", DIM)];
                let pct = a.default_volume_pct.unwrap_or(0.0);
                let muted = a.default_muted == Some(true);
                v.extend(bar(pct / 100.0, w, if muted { FAINT } else { GREEN }));
                if muted {
                    v.push(b("  muted", AMBER));
                } else if a.default_volume_pct.is_some() {
                    v.push(s(format!("  {pct:.0} %"), FG));
                }
                lines.push(Line::from(v));
            }
            lines.push(Line::default());
            match a.recording.iter().find(|d| d.default) {
                Some(d) => lines.push(Line::from(vec![
                    s("INPUT   ", DIM),
                    s("● ", GREEN),
                    b(d.name.clone(), FG),
                ])),
                None => lines.push(Line::from(vec![s("INPUT   ", DIM), s("none", DIM)])),
            }
        }
        other => lines.extend(slot_line(other)),
    }
    lines.push(Line::default());
    match &feeds.audio_services {
        Slot::Ready(services) => {
            let width = usize::from(inner.width);
            let mut line = vec![s("SERVICES  ", DIM)];
            let mut used = 10;
            for svc in services {
                let c = if svc.status == "Running" { GREEN } else { RED };
                let w = svc.name.chars().count() + 4;
                if used + w > width && line.len() > 1 {
                    lines.push(Line::from(std::mem::take(&mut line)));
                    line = vec![s(" ".repeat(10), DIM)];
                    used = 10;
                }
                line.push(s("● ", c));
                line.push(s(format!("{}  ", svc.name), FG));
                used += w;
            }
            lines.push(Line::from(line));
        }
        other => {
            let mut l = vec![s("SERVICES  ", DIM)];
            l.extend(slot_line(other).map(|l| l.spans).unwrap_or_default());
            lines.push(Line::from(l));
        }
    }
    f.render_widget(Paragraph::new(lines), inner);
}

pub fn video(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool, tab: Option<usize>) {
    let inner = frame(
        f,
        area,
        panel("VIDEO", AMBER, detail(tab).as_deref()),
        focus,
    );
    let mut lines = vec![Line::from(s("OUTPUTS", DIM))];
    match &feeds.displays {
        Slot::Ready(ds) if ds.is_empty() => lines.push(dim_line("No displays")),
        Slot::Ready(ds) => {
            for d in ds {
                let c = if d.current.is_some() { GREEN } else { AMBER };
                let mode = d.current.map_or_else(
                    || "—".to_string(),
                    |m| format!("{}×{} @ {}", m.width, m.height, m.refresh_hz),
                );
                let name: String = d.name.chars().take(18).collect();
                lines.push(Line::from(vec![
                    Span::styled(format!(" {} ", d.index), Style::new().fg(BG).bg(c)),
                    s(format!(" {name:<19}"), FG),
                    b(format!("{mode:<16}"), FG),
                    s(if d.primary { "primary" } else { "" }, DIM),
                ]));
            }
        }
        other => lines.extend(slot_line(other)),
    }
    if !feeds.ndi_on {
        f.render_widget(Paragraph::new(lines), inner);
        return;
    }
    lines.push(Line::default());
    match &feeds.ndi {
        Slot::Ready(n) => {
            lines.push(Line::from(vec![
                s("NDI  ", DIM),
                b(format!("{} services", n.services.len()), FG),
                s(format!(" · {} processes", n.processes.len()), DIM),
            ]));
            for svc in &n.services {
                let c = if svc.running { GREEN } else { RED };
                lines.push(Line::from(vec![
                    s("  ● ", c),
                    s(format!("{:<26}", svc.display_name), FG),
                    s(svc.status.clone(), DIM),
                ]));
            }
            for p in &n.processes {
                lines.push(Line::from(vec![
                    s("  ● ", GREEN),
                    s(format!("{:<26}", p.name), FG),
                    s(format!("pid {}", p.pid), DIM),
                ]));
            }
        }
        other => {
            let mut l = vec![s("NDI  ", DIM)];
            l.extend(slot_line(other).map(|l| l.spans).unwrap_or_default());
            lines.push(Line::from(l));
        }
    }
    f.render_widget(Paragraph::new(lines), inner);
}

pub fn edid(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool, tab: Option<usize>) {
    let inner = frame(f, area, panel("EDID", AMBER, detail(tab).as_deref()), focus);
    let summaries = match &feeds.edid {
        Slot::Ready(v) => v,
        other => {
            let line = slot_line(other).unwrap_or_default();
            return f.render_widget(Paragraph::new(line), inner);
        }
    };
    if summaries.is_empty() {
        return f.render_widget(Paragraph::new(dim_line("No EDID read")), inner);
    }
    f.render_widget(
        Paragraph::new(edid_lines(summaries, inner.width, inner.height)),
        inner,
    );
}

/// Columns before a finding's text: `  ⚠ `.
const FINDING_INDENT: usize = 4;

/// The EDID panel's lines in `width`×`height`: per display its name and identity, then
/// its findings, each wrapped at spaces under its mark (never cut mid-word). A finding
/// that does not fit whole is left out, with everything after it (a display's name is
/// only shown with its first finding), and a last `+N more` line counts those findings.
fn edid_lines(summaries: &[EdidSummary], width: u16, height: u16) -> Vec<Line<'static>> {
    let height = usize::from(height);
    let text_w = usize::from(width).saturating_sub(FINDING_INDENT).max(1);
    let total: usize = summaries.iter().map(|e| e.findings.len()).sum();
    let mut shown = 0;
    let mut lines: Vec<Line<'static>> = Vec::new();
    'displays: for e in summaries {
        // The name only goes with its first finding (and `+N more` when more follow
        // it); the blank line before it is dropped when the panel is short.
        let first = e
            .findings
            .first()
            .map_or(0, |f| wrap(&f.message, text_w).len().max(1));
        let more_after = usize::from(shown + usize::from(first > 0) < total);
        let need = lines.len() + 1 + first + more_after;
        if need > height {
            break;
        }
        if !lines.is_empty() && need < height {
            lines.push(Line::default());
        }
        let id = e.resolved.edid.base.as_ref().map(|base| {
            format!(
                "  {} {:04X} · {}",
                base.manufacturer, base.product_code, base.year
            )
        });
        lines.push(Line::from(vec![
            b(e.name.clone(), if e.active { FG } else { DIM }),
            s(id.unwrap_or_default(), DIM),
        ]));
        for finding in &e.findings {
            let (mark, c) = match finding.severity {
                Severity::Ok => ("✓", GREEN),
                Severity::Warn => ("⚠", AMBER),
                Severity::Error => ("✗", RED),
            };
            let text = if finding.severity == Severity::Ok {
                FG
            } else {
                c
            };
            let mut parts = wrap(&finding.message, text_w);
            if parts.is_empty() {
                parts.push(String::new());
            }
            // Room for this finding, and for `+N more` when others follow it.
            let more_after = usize::from(shown + 1 < total);
            if lines.len() + parts.len() + more_after > height {
                break 'displays;
            }
            for (i, part) in parts.into_iter().enumerate() {
                let lead = if i == 0 {
                    s(format!("  {mark} "), c)
                } else {
                    Span::raw(" ".repeat(FINDING_INDENT))
                };
                lines.push(Line::from(vec![lead, s(part, text)]));
            }
            shown += 1;
        }
    }
    if shown < total {
        lines.push(dim_line(format!("+{} more", total - shown)));
    }
    lines
}
