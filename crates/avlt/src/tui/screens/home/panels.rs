//! One function per Home panel. Each reads only the feeds (or the scan) and draws a
//! `Failed` feed as its message in [`DIM`] and a `Loading` one as `…`.

use std::time::Instant;

use avlt_core::edid::check::Severity;
use avlt_core::net::format::format_link_speed;
use avlt_core::sys::format::{disk_level, load_level};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Axis, Block, Chart, Dataset, GraphType, LegendPosition, Paragraph, Sparkline, Table,
};

use crate::tui::feeds::{EdidSummary, Feeds, PingTrack, Slot};
use crate::tui::screens::network::edit::wrap;
use crate::tui::screens::scan::{ScanState, empty_text, host_header, host_row, host_widths};
use crate::tui::screens::{b, dim_line, focused, kv, latency_span, rate_text, s, slot_line};
use crate::tui::theme::{AMBER, BG, BLUE, CYAN, DIM, FAINT, FG, GREEN, MAGENTA, RED, level_color};
use crate::tui::widgets::{bar, panel};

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

/// The ping track that targets `ip`, if any.
fn track_of(feeds: &Feeds, ip: std::net::Ipv4Addr) -> Option<&PingTrack> {
    feeds
        .pings
        .iter()
        .find(|t| t.ip == Some(ip) || t.host == ip.to_string())
}

/// A ping's latest value: `…` before the first round, a red `—` on timeout.
fn ping_value(t: &PingTrack) -> (String, Color) {
    if t.sent == 0 {
        ("…".into(), DIM)
    } else {
        latency_span(t.last_ms)
    }
}

/// In the narrow layout the RX/TX sparklines stand in for the Traffic panel.
pub fn network(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool) {
    let hint = "2 detail";
    let inner = frame(f, area, panel("NETWORK", CYAN, Some(hint)), focus);
    let Some(a) = feeds.adapter.ready() else {
        let line = slot_line(&feeds.adapter).unwrap_or_default();
        return f.render_widget(Paragraph::new(line), inner);
    };
    let (status, sc) = if a.up {
        ("Connected", GREEN)
    } else {
        ("Disconnected", RED)
    };
    let mut lines = vec![
        kv(
            "Adapter",
            NET_LABEL,
            vec![
                b(a.name.clone(), FG),
                s(format!("  {}", a.description), DIM),
            ],
        ),
        kv(
            "Status",
            NET_LABEL,
            vec![
                s("● ", sc),
                s(status, sc),
                s(
                    a.link_speed_bps
                        .map(|b| format!("  {}", format_link_speed(b)))
                        .unwrap_or_default(),
                    DIM,
                ),
            ],
        ),
    ];
    let ipv4 = match a.primary_ipv4() {
        Some(c) => vec![
            b(c.address.to_string(), CYAN),
            s(format!(" /{}", c.prefix), FG),
            s(if a.dhcp { "   DHCP" } else { "   static" }, DIM),
        ],
        None => vec![s("—", DIM)],
    };
    lines.push(kv("IPv4", NET_LABEL, ipv4));
    let gateway = match a.gateways.first() {
        Some(&gw) => {
            let mut v = vec![s(gw.to_string(), FG)];
            if let Some(t) = track_of(feeds, gw) {
                let (ms, c) = ping_value(t);
                v.push(s(format!("   {ms}"), c));
            }
            v
        }
        None => vec![s("—", DIM)],
    };
    lines.push(kv("Gateway", NET_LABEL, gateway));
    let dns: Vec<String> = a.dns.iter().map(ToString::to_string).collect();
    let dns = if dns.is_empty() {
        "—".to_string()
    } else {
        dns.join(" · ")
    };
    lines.push(kv("DNS", NET_LABEL, vec![s(dns, FG)]));
    lines.push(kv(
        "MAC",
        NET_LABEL,
        vec![s(a.mac.clone().unwrap_or_else(|| "—".into()), FG)],
    ));
    let public = match &feeds.public_ip {
        Slot::Ready(Some(ip)) => s(ip.clone(), FG),
        Slot::Ready(None) => s("none (offline)", DIM),
        Slot::Loading => s("…", DIM),
        Slot::Failed(e) => s(e.clone(), DIM),
    };
    lines.push(kv("Public IP", NET_LABEL, vec![public]));

    // RX and TX sparklines: two rows each below a blank line when they fit, else one
    // row each, dropping DNS, MAC, the public IP and the gateway (also in Latency) when
    // even that does not fit.
    let room = usize::from(inner.height);
    for drop in ["DNS", "MAC", "Public IP", "Gateway"] {
        if lines.len() + 2 <= room {
            break;
        }
        lines.retain(|l| {
            !l.spans
                .first()
                .is_some_and(|s| s.content.trim_end() == drop)
        });
    }
    let text_h = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let spark_h = if inner.height >= text_h + 5 {
        2
    } else if inner.height >= text_h + 2 {
        1
    } else {
        return f.render_widget(Paragraph::new(lines), inner);
    };
    let [txt, _, rx, tx] = Layout::vertical([
        Constraint::Length(text_h),
        Constraint::Fill(1),
        Constraint::Length(spark_h),
        Constraint::Length(spark_h),
    ])
    .areas(inner);
    f.render_widget(Paragraph::new(lines), txt);
    let rate = |v: Option<f64>| v.map_or_else(|| "—".to_string(), rate_text);
    for (r, label, value, hist, c) in [
        (
            rx,
            "▼ RX",
            rate(feeds.traffic.as_ref().map(|t| t.down_bps)),
            &feeds.rx_hist,
            GREEN,
        ),
        (
            tx,
            "▲ TX",
            rate(feeds.traffic.as_ref().map(|t| t.up_bps)),
            &feeds.tx_hist,
            MAGENTA,
        ),
    ] {
        let [l, g] = Layout::horizontal([Constraint::Length(16), Constraint::Fill(1)]).areas(r);
        let text = if spark_h == 2 {
            vec![Line::from(b(label, c)), Line::from(s(value, FG))]
        } else {
            vec![Line::from(vec![b(label, c), s(format!(" {value}"), FG)])]
        };
        f.render_widget(Paragraph::new(text), l);
        // The newest samples, right-aligned.
        let (data, at) = hist.spark(g);
        f.render_widget(
            Sparkline::default().data(&data).style(Style::new().fg(c)),
            at,
        );
    }
}

pub fn traffic(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool, marker: Marker) {
    let name = feeds.adapter.ready().map(|a| a.name.clone());
    let title = match &name {
        Some(n) => format!("TRAFFIC · {n}"),
        None => "TRAFFIC".to_string(),
    };
    let block = focused(panel(&title, CYAN, Some("last 2 min")), focus);
    if feeds.rx_hist.last().is_none() {
        let inner = block.inner(area).inner(Margin::new(1, 0));
        f.render_widget(block, area);
        let line = slot_line(&feeds.adapter).unwrap_or_else(|| dim_line("…"));
        return f.render_widget(Paragraph::new(line), inner);
    }
    let mbps = |p: Vec<(f64, f64)>| -> Vec<(f64, f64)> {
        p.into_iter().map(|(x, y)| (x, y / 1e6)).collect()
    };
    let rx = mbps(feeds.rx_hist.points());
    let tx = mbps(feeds.tx_hist.points());
    let top = (feeds.rx_hist.max().max(feeds.tx_hist.max()) / 1e6 * 1.2)
        .max(1.0)
        .ceil();
    let chart = Chart::new(vec![
        Dataset::default()
            .name("RX")
            .marker(marker)
            .graph_type(GraphType::Line)
            .style(Style::new().fg(GREEN))
            .data(&rx),
        Dataset::default()
            .name("TX")
            .marker(marker)
            .graph_type(GraphType::Line)
            .style(Style::new().fg(MAGENTA))
            .data(&tx),
    ])
    .block(block)
    .x_axis(
        Axis::default()
            .bounds([0.0, (crate::tui::feeds::TRAFFIC_HISTORY - 1) as f64])
            .style(Style::new().fg(FAINT)),
    )
    .y_axis(
        Axis::default()
            .bounds([0.0, top])
            .style(Style::new().fg(FAINT))
            .labels(vec![
                s("0", DIM),
                s(format!("{:.0}", top / 2.0), DIM),
                s(format!("{top:.0} Mb/s"), DIM),
            ]),
    )
    .legend_position(Some(LegendPosition::TopRight));
    f.render_widget(chart, area);
}

pub fn latency(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool) {
    let inner = frame(
        f,
        area,
        panel("LATENCY", CYAN, Some("continuous ping")),
        focus,
    );
    if feeds.pings.is_empty() {
        let line = slot_line(&feeds.adapter).unwrap_or_else(|| dim_line("…"));
        return f.render_widget(Paragraph::new(line), inner);
    }
    let gateway = feeds
        .adapter
        .ready()
        .and_then(|a| a.gateways.first().copied());
    // Two rows per target (the address below the name) when they fit, else one.
    let n = u16::try_from(feeds.pings.len()).unwrap_or(u16::MAX);
    let row_h = if inner.height >= n.saturating_mul(2) {
        2
    } else {
        1
    };
    let rows = Layout::vertical(vec![Constraint::Length(row_h); feeds.pings.len()]).split(inner);
    for (t, r) in feeds.pings.iter().zip(rows.iter()) {
        let (ms, c) = ping_value(t);
        let dot = if t.sent == 0 { DIM } else { c };
        let name = if gateway.is_some_and(|g| t.ip == Some(g) || t.host == g.to_string()) {
            "Gateway".to_string()
        } else {
            t.host.clone()
        };
        let ip =
            t.ip.map_or_else(|| "unresolved".to_string(), |ip| ip.to_string());
        let [l, g] = Layout::horizontal([Constraint::Length(22), Constraint::Fill(1)]).areas(*r);
        f.render_widget(
            Paragraph::new(vec![
                Line::from(vec![s("● ", dot), b(name, FG), s(format!("  {ms}"), c)]),
                Line::from(s(format!("  {ip}"), DIM)),
            ]),
            l,
        );
        let (data, at) = t.hist.spark(g);
        let max = t.hist.max().ceil().max(5.0) as u64;
        f.render_widget(
            Sparkline::default()
                .data(&data)
                .max(max)
                .style(Style::new().fg(dot)),
            at,
        );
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

pub fn system(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool) {
    let inner = frame(f, area, panel("SYSTEM", BLUE, Some("4 detail")), focus);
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

pub fn audio(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool) {
    let inner = frame(f, area, panel("AUDIO", MAGENTA, Some("5 detail")), focus);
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

pub fn video(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool) {
    let inner = frame(f, area, panel("VIDEO", AMBER, Some("6 detail")), focus);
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

/// `2 min ago`, `<1 min ago`.
fn ago(t: Instant) -> String {
    let m = t.elapsed().as_secs() / 60;
    if m == 0 {
        "<1 min ago".into()
    } else {
        format!("{m} min ago")
    }
}

pub fn scan(f: &mut Frame, area: Rect, state: &ScanState, focus: bool) {
    let title = match state.target_text() {
        Some(t) => format!("SCAN {t}"),
        None => "SCAN".to_string(),
    };
    let n = state.rows.len();
    let hint = if state.running {
        let (d, t) = state.progress;
        format!("{n} hosts · scanning {d}/{t} · 3 view all")
    } else if let Some(t) = state.finished {
        format!("{n} hosts · {} · 3 view all", ago(t))
    } else {
        "3 view all".to_string()
    };
    let inner = frame(f, area, panel(&title, GREEN, Some(&hint)), focus);
    if let Some(line) = empty_text(state) {
        return f.render_widget(Paragraph::new(line), inner);
    }
    let rows: Vec<_> = state.rows.iter().map(|r| host_row(r, false)).collect();
    f.render_widget(
        Table::new(rows, host_widths(false)).header(host_header(false)),
        inner,
    );
}

pub fn edid(f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool) {
    let inner = frame(f, area, panel("EDID", AMBER, Some("7 detail")), focus);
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
