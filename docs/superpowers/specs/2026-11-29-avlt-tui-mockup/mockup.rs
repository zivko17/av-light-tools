//! Throwaway mockup: renders avlt TUI screens with fake data to HTML for screenshots.
use ratatui::{
    Frame, Terminal,
    backend::TestBackend,
    buffer::Buffer,
    layout::{Constraint, Layout, Margin, Rect},
    style::{Color, Modifier, Style, Stylize},
    symbols,
    text::{Line, Span},
    widgets::*,
};

const W: u16 = 170;
const H: u16 = 48;

const BG: Color = Color::Rgb(10, 13, 19);
const BORDER: Color = Color::Rgb(44, 54, 68);
const FG: Color = Color::Rgb(208, 216, 226);
const DIM: Color = Color::Rgb(108, 120, 136);
const FAINT: Color = Color::Rgb(52, 62, 76);
const CYAN: Color = Color::Rgb(86, 214, 232);
const GREEN: Color = Color::Rgb(118, 222, 128);
const AMBER: Color = Color::Rgb(242, 192, 82);
const RED: Color = Color::Rgb(246, 102, 102);
const MAGENTA: Color = Color::Rgb(200, 132, 244);
const BLUE: Color = Color::Rgb(104, 156, 252);
const SEL: Color = Color::Rgb(20, 48, 60);

fn s(t: impl Into<String>, c: Color) -> Span<'static> {
    Span::styled(t.into(), Style::new().fg(c))
}
fn b(t: impl Into<String>, c: Color) -> Span<'static> {
    Span::styled(t.into(), Style::new().fg(c).bold())
}
fn kv(k: &str, v: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![s(format!("{k:<11}"), DIM)];
    spans.extend(v);
    Line::from(spans)
}

fn panel(title: &str, color: Color) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(BORDER))
        .title(Line::from(vec![s(" ", BORDER), b(title.to_string(), color), s(" ", BORDER)]))
}
fn panel_hint(title: &str, color: Color, hint: &str) -> Block<'static> {
    panel(title, color).title_bottom(Line::from(vec![s(format!(" {hint} "), DIM)]).right_aligned())
}

/// Horizontal bar made of thin segments, netwatch-style.
fn bar(ratio: f64, width: usize, color: Color) -> Vec<Span<'static>> {
    let n = ((ratio.clamp(0.0, 1.0)) * width as f64).round() as usize;
    vec![s("━".repeat(n), color), s("━".repeat(width - n), FAINT)]
}
fn load_color(r: f64) -> Color {
    if r > 0.85 { RED } else if r > 0.65 { AMBER } else { GREEN }
}
/// VU meter: green, then amber, then red segments.
fn vu(level: f64, width: usize) -> Vec<Span<'static>> {
    let n = (level * width as f64).round() as usize;
    (0..width)
        .map(|i| {
            let c = if i >= n {
                FAINT
            } else if i as f64 > width as f64 * 0.85 {
                RED
            } else if i as f64 > width as f64 * 0.65 {
                AMBER
            } else {
                GREEN
            };
            s("▮", c)
        })
        .collect()
}

fn wave(n: usize, seed: f64, base: f64, amp: f64) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let x = i as f64;
            (base + amp * ((x * 0.21 + seed).sin() * 0.6 + (x * 0.057 + seed * 2.0).sin() * 0.4
                + ((x * 1.7 + seed).sin() * 0.25)))
                .max(0.0)
        })
        .collect()
}

fn smooth(n: usize, seed: f64, base: f64, amp: f64) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let x = i as f64;
            (base + amp * ((x * 0.09 + seed).sin() * 0.65 + (x * 0.031 + seed * 2.0).sin() * 0.35)
                + (x * 0.7 + seed).sin() * amp * 0.08)
                .max(0.0)
        })
        .collect()
}

fn header(f: &mut Frame, area: Rect, active: usize) {
    let tabs = ["Inicio", "Red", "Escaneo", "Sistema", "Audio", "Vídeo", "EDID", "Calc"];
    let mut spans = vec![
        Span::styled(" ◆ avlt ", Style::new().fg(BG).bg(CYAN).bold()),
        s("  ", FG),
    ];
    for (i, t) in tabs.iter().enumerate() {
        if i == active {
            spans.push(Span::styled(format!(" {} {t} ", i + 1), Style::new().fg(CYAN).bg(SEL).bold()));
        } else {
            spans.push(s(format!(" {}", i + 1), CYAN));
            spans.push(s(format!(" {t} "), DIM));
        }
        spans.push(s(" ", FG));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
    let right = Line::from(vec![
        s("FOH-RIG-01", FG),
        s("  ·  ", FAINT),
        s("● ", GREEN),
        s("Administrador", FG),
        s("  ·  ", FAINT),
        s("21:47:13 ", DIM),
    ])
    .right_aligned();
    f.render_widget(Paragraph::new(right), area);
}

fn footer(f: &mut Frame, area: Rect, keys: &[(&str, &str)]) {
    let mut spans = vec![s(" ", FG)];
    for (k, d) in keys {
        spans.push(Span::styled(format!(" {k} "), Style::new().fg(BG).bg(DIM).bold()));
        spans.push(s(format!(" {d}   "), DIM));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
    f.render_widget(
        Paragraph::new(Line::from(vec![s("Ctrl+P ", CYAN), s("comandos  ", DIM)]).right_aligned()),
        area,
    );
}

fn frame_layout(f: &mut Frame, active: usize, keys: &[(&str, &str)]) -> Rect {
    f.render_widget(Block::new().style(Style::new().bg(BG).fg(FG)), f.area());
    let [h, _, body, ft] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(f.area());
    header(f, h, active);
    footer(f, ft, keys);
    body
}

// ---------------------------------------------------------------- Inicio

fn home(f: &mut Frame) {
    let body = frame_layout(
        f,
        0,
        &[("1-8", "pestaña"), ("Tab", "panel"), ("⏎", "abrir"), ("s", "escanear"), ("r", "refrescar"), ("q", "salir")],
    );
    let [r1, r2, r3] =
        Layout::vertical([Constraint::Length(14), Constraint::Length(14), Constraint::Fill(1)]).areas(body);

    // Row 1: Red | Tráfico | Latencia
    let [red, traf, lat] = Layout::horizontal([
        Constraint::Percentage(34),
        Constraint::Percentage(38),
        Constraint::Percentage(28),
    ])
    .areas(r1);

    let blk = panel_hint("RED", CYAN, "2 detalle");
    let inner = blk.inner(red);
    f.render_widget(blk, red);
    let [txt, _, sp1, sp2] = Layout::vertical([
        Constraint::Length(7),
        Constraint::Length(1),
        Constraint::Length(2),
        Constraint::Length(2),
    ])
    .areas(inner.inner(Margin::new(1, 0)));
    let lines = vec![
        kv("Adaptador", vec![b("Ethernet 2", FG), s("  Intel I225-V", DIM)]),
        kv("Estado", vec![s("● ", GREEN), s("Conectado", GREEN), s("  1 Gbps · full-duplex", DIM)]),
        kv("IPv4", vec![b("192.168.1.42", CYAN), s(" /24", FG), s("   estática", DIM)]),
        kv("Gateway", vec![s("192.168.1.1", FG), s("   0.6 ms", GREEN)]),
        kv("DNS", vec![s("1.1.1.1 · 8.8.8.8", FG)]),
        kv("MAC", vec![s("A4:BB:6D:12:9F:30", FG)]),
        kv("IP pública", vec![s("83.45.112.9", FG), s("   Madrid, ES", DIM)]),
    ];
    f.render_widget(Paragraph::new(lines), txt);
    let rx: Vec<u64> = wave(80, 1.0, 40.0, 25.0).iter().map(|v| *v as u64).collect();
    let tx: Vec<u64> = wave(80, 4.0, 9.0, 7.0).iter().map(|v| *v as u64).collect();
    for (area, label, val, data, c) in [
        (sp1, "▼ RX", "48.2 Mb/s", &rx, GREEN),
        (sp2, "▲ TX", " 9.7 Mb/s", &tx, MAGENTA),
    ] {
        let [l, g] = Layout::horizontal([Constraint::Length(16), Constraint::Fill(1)]).areas(area);
        f.render_widget(
            Paragraph::new(vec![Line::from(b(label, c)), Line::from(s(val, FG))]),
            l,
        );
        f.render_widget(Sparkline::default().data(data).style(Style::new().fg(c)), g);
    }

    // Tráfico chart
    let rxp: Vec<(f64, f64)> = smooth(120, 1.0, 40.0, 25.0).into_iter().enumerate().map(|(i, v)| (i as f64, v)).collect();
    let txp: Vec<(f64, f64)> = smooth(120, 4.0, 9.0, 7.0).into_iter().enumerate().map(|(i, v)| (i as f64, v)).collect();
    let chart = Chart::new(vec![
        Dataset::default().name("RX").marker(symbols::Marker::Braille).graph_type(GraphType::Line).style(Style::new().fg(GREEN)).data(&rxp),
        Dataset::default().name("TX").marker(symbols::Marker::Braille).graph_type(GraphType::Line).style(Style::new().fg(MAGENTA)).data(&txp),
    ])
    .block(panel_hint("TRÁFICO · Ethernet 2", CYAN, "últimos 2 min"))
    .x_axis(Axis::default().bounds([0.0, 119.0]).style(Style::new().fg(FAINT)))
    .y_axis(
        Axis::default()
            .bounds([0.0, 80.0])
            .style(Style::new().fg(FAINT))
            .labels(vec![s("0", DIM), s("40", DIM), s("80 Mb/s", DIM)]),
    )
    .legend_position(Some(LegendPosition::TopRight));
    f.render_widget(chart, traf);

    // Latencia
    let blk = panel_hint("LATENCIA", CYAN, "ping continuo");
    let inner = blk.inner(lat).inner(Margin::new(1, 0));
    f.render_widget(blk, lat);
    let targets = [
        ("Gateway", "192.168.1.1", "0.6", GREEN, 0.5),
        ("Resolume", "192.168.1.20", "0.4", GREEN, 2.0),
        ("Media srv", "192.168.1.21", "0.5", GREEN, 3.0),
        ("Dante", "192.168.1.60", "1.9", AMBER, 4.0),
        ("Internet", "1.1.1.1", "12", GREEN, 5.0),
    ];
    let rows = Layout::vertical(vec![Constraint::Length(2); targets.len()]).split(inner);
    for (i, (name, ip, ms, c, seed)) in targets.iter().enumerate() {
        let [l, g] = Layout::horizontal([Constraint::Length(22), Constraint::Fill(1)]).areas(rows[i]);
        f.render_widget(
            Paragraph::new(vec![
                Line::from(vec![s("● ", *c), b(*name, FG), s(format!("  {ms} ms"), *c)]),
                Line::from(s(format!("  {ip}"), DIM)),
            ]),
            l,
        );
        let d: Vec<u64> = wave(40, *seed, 3.0, 2.0).iter().map(|v| *v as u64 + 1).collect();
        f.render_widget(Sparkline::default().data(&d).max(12).style(Style::new().fg(*c)), g);
    }

    // Row 2: Sistema | Audio | Vídeo
    let [sys, aud, vid] = Layout::horizontal([
        Constraint::Percentage(34),
        Constraint::Percentage(33),
        Constraint::Percentage(33),
    ])
    .areas(r2);

    let blk = panel_hint("SISTEMA", BLUE, "4 detalle");
    let inner = blk.inner(sys).inner(Margin::new(1, 0));
    f.render_widget(blk, sys);
    let gw = 26;
    let mut l = vec![
        Line::from([vec![s("CPU   ", DIM)], bar(0.42, gw, load_color(0.42)), vec![b("  42%", FG), s("  i9-13900K", DIM)]].concat()),
        Line::from([vec![s("RAM   ", DIM)], bar(0.58, gw, load_color(0.58)), vec![b("  58%", FG), s("  18.4/32 GB", DIM)]].concat()),
        Line::from([vec![s("GPU   ", DIM)], bar(0.71, gw, load_color(0.71)), vec![b("  71%", FG), s("  RTX 4080", DIM)]].concat()),
        Line::from([vec![s("C:    ", DIM)], bar(0.88, gw, load_color(0.88)), vec![b("  88%", RED), s("  56 GB libres", DIM)]].concat()),
        Line::from(vec![s("Uptime 3d 04h · Energía: ", DIM), s("Alto rendimiento", GREEN)]),
        Line::from(""),
        Line::from(vec![s("PROCESO                   CPU    MEM", FAINT)]),
    ];
    for (p, c, m, col) in [
        ("Arena.exe", "23.1%", "2.1 GB", FG),
        ("NDI Studio Monitor", " 6.4%", "410 MB", FG),
        ("obs64.exe", " 5.2%", "780 MB", FG),
        ("MsMpEng.exe", " 4.9%", "260 MB", AMBER),
    ] {
        l.push(Line::from(vec![s(format!("{p:<24}"), col), s(format!("{c:>6}"), CYAN), s(format!("  {m:>7}"), DIM)]));
    }
    f.render_widget(Paragraph::new(l), inner);

    let blk = panel_hint("AUDIO", MAGENTA, "5 detalle");
    let inner = blk.inner(aud).inner(Margin::new(1, 0));
    f.render_widget(blk, aud);
    let vw = 30;
    let l = vec![
        Line::from(vec![s("SALIDA  ", DIM), s("● ", GREEN), b("Focusrite USB (2-3)", FG)]),
        Line::from(vec![s("        48 kHz · 24 bit · 2 ch · predeterminado", DIM)]),
        Line::from([vec![s("    L   ", DIM)], vu(0.72, vw), vec![s("  -9 dB", FG)]].concat()),
        Line::from([vec![s("    R   ", DIM)], vu(0.68, vw), vec![s(" -11 dB", FG)]].concat()),
        Line::from(""),
        Line::from(vec![s("ENTRADA ", DIM), s("● ", GREEN), b("Dante Virtual Soundcard", FG)]),
        Line::from(vec![s("        48 kHz · 64 ch", DIM)]),
        Line::from([vec![s("    1-2 ", DIM)], vu(0.46, vw), vec![s(" -22 dB", FG)]].concat()),
        Line::from(""),
        Line::from(vec![s("SERVICIOS  ", DIM), s("● ", GREEN), s("Audiosrv  ", FG), s("● ", GREEN), s("AudioEndpointBuilder", FG)]),
        Line::from(vec![s("           ", DIM), s("● ", RED), s("NVIDIA HDMI Audio: sin pantalla", AMBER)]),
    ];
    f.render_widget(Paragraph::new(l), inner);

    let blk = panel_hint("VÍDEO", AMBER, "6 detalle");
    let inner = blk.inner(vid).inner(Margin::new(1, 0));
    f.render_widget(blk, vid);
    let mut l = vec![Line::from(s("SALIDAS", DIM))];
    for (n, name, port, mode, c, tag) in [
        ("1", "DELL U2723QE", "DP", "3840×2160 @ 60", GREEN, "principal"),
        ("2", "Barco E2 Input", "HDMI", "1920×1080 @ 50", GREEN, ""),
        ("3", "NovaStar MCTRL4K", "HDMI", "3840×2160 @ 50", AMBER, "HDR off"),
    ] {
        l.push(Line::from(vec![
            s(format!(" {n} "), BG).bg(c),
            s(format!(" {name:<18}"), FG),
            s(format!("{port:<5}"), DIM),
            b(format!("{mode:<16}"), FG),
            s(tag, DIM),
        ]));
    }
    l.push(Line::from(""));
    l.push(Line::from(vec![s("NDI  ", DIM), b("4 fuentes", FG), s(" en la red", DIM)]));
    for (src, res, c) in [
        ("RESOLUME (Arena Output)", "1920×1080p50", GREEN),
        ("OBS-PC (Program)", "1920×1080p50", GREEN),
        ("CAM-PTZ1 (Stage L)", "1920×1080p50", GREEN),
        ("CAM-PTZ2 (Stage R)", "sin datos 4 s", AMBER),
    ] {
        l.push(Line::from(vec![s("  ● ", c), s(format!("{src:<26}"), FG), s(res, if c == AMBER { AMBER } else { DIM })]));
    }
    f.render_widget(Paragraph::new(l), inner);

    // Row 3: Escaneo | EDID
    let [scan, edid] =
        Layout::horizontal([Constraint::Percentage(62), Constraint::Percentage(38)]).areas(r3);
    let blk = panel_hint("ESCANEO 192.168.1.0/24", GREEN, "17 equipos · hace 2 min · 3 ver todo");
    let inner = blk.inner(scan).inner(Margin::new(1, 0));
    f.render_widget(blk, scan);
    let rows: Vec<Row> = hosts()
        .into_iter()
        .take(13)
        .map(|h| host_row(&h, false))
        .collect();
    f.render_widget(
        Table::new(rows, host_widths(false)).header(host_header(false)),
        inner,
    );

    let blk = panel_hint("EDID", AMBER, "7 detalle");
    let inner = blk.inner(edid).inner(Margin::new(1, 0));
    f.render_widget(blk, edid);
    let l = vec![
        Line::from(vec![b("DELL U2723QE", FG), s("  DEL 41A9 · 2023", DIM)]),
        Line::from(vec![s("  ✓ ", GREEN), s("checksum  ", FG), s("✓ ", GREEN), s("HDR10  ", FG), s("✓ ", GREEN), s("4K60 nativo", FG)]),
        Line::from(""),
        Line::from(vec![b("Barco E2 Input", FG), s("  BCO 0E21 · EDID emulado", DIM)]),
        Line::from(vec![s("  ✓ ", GREEN), s("checksum  ", FG), s("✓ ", GREEN), s("1080p50  ", FG), s("✗ ", DIM), s("audio", DIM)]),
        Line::from(""),
        Line::from(vec![b("NovaStar MCTRL4K", FG), s("  NVS 4000 · 2021", DIM)]),
        Line::from(vec![s("  ✓ ", GREEN), s("checksum  ", FG), s("⚠ ", AMBER), s("nativo 60 Hz, salida a 50 Hz", AMBER)]),
        Line::from(vec![s("  ⚠ ", AMBER), s("bloque CTA sin HDR estático", AMBER)]),
    ];
    f.render_widget(Paragraph::new(l), inner);
}

// ---------------------------------------------------------------- Escaneo

struct Host {
    ip: &'static str,
    name: &'static str,
    mac: &'static str,
    vendor: &'static str,
    ms: f64,
    svc: Vec<(&'static str, Color)>,
    kind: &'static str,
}

fn hosts() -> Vec<Host> {
    vec![
        Host { ip: "192.168.1.1", name: "router-foh", mac: "74:AC:B9:01:22:10", vendor: "Ubiquiti", ms: 0.6, svc: vec![("HTTPS", BLUE), ("SSH", DIM)], kind: "Red" },
        Host { ip: "192.168.1.2", name: "sw-stage", mac: "00:1E:B6:3C:80:02", vendor: "Netgear AV", ms: 0.8, svc: vec![("HTTP", BLUE)], kind: "Red" },
        Host { ip: "192.168.1.20", name: "RESOLUME", mac: "B4:2E:99:7A:10:20", vendor: "Gigabyte", ms: 0.4, svc: vec![("NDI", AMBER), ("OSC", MAGENTA), ("Web", BLUE)], kind: "Vídeo" },
        Host { ip: "192.168.1.21", name: "MEDIA-SRV", mac: "B4:2E:99:7A:10:21", vendor: "Gigabyte", ms: 0.5, svc: vec![("NDI", AMBER), ("SMB", DIM)], kind: "Vídeo" },
        Host { ip: "192.168.1.30", name: "e2-main", mac: "00:0E:D6:44:12:30", vendor: "Barco", ms: 0.7, svc: vec![("Web", BLUE), ("9999", DIM)], kind: "Vídeo" },
        Host { ip: "192.168.1.31", name: "pj-left", mac: "00:0B:9D:10:AA:31", vendor: "Panasonic", ms: 1.1, svc: vec![("PJLink", GREEN), ("Web", BLUE)], kind: "Proyector" },
        Host { ip: "192.168.1.32", name: "pj-right", mac: "00:0B:9D:10:AA:32", vendor: "Panasonic", ms: 1.0, svc: vec![("PJLink", GREEN), ("Web", BLUE)], kind: "Proyector" },
        Host { ip: "192.168.1.40", name: "nova-mctrl", mac: "00:1C:C2:90:01:40", vendor: "NovaStar", ms: 0.9, svc: vec![("5200", DIM)], kind: "LED" },
        Host { ip: "192.168.1.50", name: "gma3-console", mac: "00:0D:9E:12:34:50", vendor: "MA Lighting", ms: 0.5, svc: vec![("sACN", CYAN), ("Art-Net", CYAN)], kind: "Luces" },
        Host { ip: "192.168.1.51", name: "node-dmx-1", mac: "00:50:C2:6B:01:51", vendor: "ETC", ms: 1.4, svc: vec![("sACN", CYAN), ("Web", BLUE)], kind: "Luces" },
        Host { ip: "192.168.1.60", name: "cl5-foh", mac: "00:A0:DE:0F:00:60", vendor: "Yamaha", ms: 1.9, svc: vec![("Dante", MAGENTA)], kind: "Audio" },
        Host { ip: "192.168.1.61", name: "rio-stage", mac: "00:A0:DE:0F:00:61", vendor: "Yamaha", ms: 2.2, svc: vec![("Dante", MAGENTA)], kind: "Audio" },
        Host { ip: "192.168.1.62", name: "ulxd-rx", mac: "00:0E:DD:21:55:62", vendor: "Shure", ms: 1.6, svc: vec![("Web", BLUE), ("2202", DIM)], kind: "Audio" },
        Host { ip: "192.168.1.70", name: "ptz-stage-l", mac: "00:1B:E9:66:12:70", vendor: "Panasonic", ms: 1.2, svc: vec![("NDI", AMBER), ("Web", BLUE)], kind: "Cámara" },
        Host { ip: "192.168.1.71", name: "ptz-stage-r", mac: "00:1B:E9:66:12:71", vendor: "Panasonic", ms: 38.0, svc: vec![("NDI", AMBER), ("Web", BLUE)], kind: "Cámara" },
        Host { ip: "192.168.1.80", name: "atem-mini", mac: "7C:2E:0D:00:A1:80", vendor: "Blackmagic", ms: 0.8, svc: vec![("9910", DIM)], kind: "Vídeo" },
        Host { ip: "192.168.1.142", name: "iPhone-Andres", mac: "F2:1A:3C:99:00:42", vendor: "(aleatoria)", ms: 64.0, svc: vec![], kind: "Otro" },
    ]
}

fn host_widths(full: bool) -> Vec<Constraint> {
    if full {
        vec![
            Constraint::Length(2),
            Constraint::Length(15),
            Constraint::Length(15),
            Constraint::Length(19),
            Constraint::Length(13),
            Constraint::Length(10),
            Constraint::Length(17),
            Constraint::Fill(1),
        ]
    } else {
        vec![
            Constraint::Length(2),
            Constraint::Length(15),
            Constraint::Length(14),
            Constraint::Length(13),
            Constraint::Length(9),
            Constraint::Fill(1),
        ]
    }
}

fn host_header(full: bool) -> Row<'static> {
    let cols: Vec<&str> = if full {
        vec!["", "IP", "NOMBRE", "MAC", "FABRICANTE", "TIPO", "LATENCIA", "SERVICIOS"]
    } else {
        vec!["", "IP", "NOMBRE", "FABRICANTE", "LATENCIA", "SERVICIOS"]
    };
    Row::new(cols.into_iter().map(|c| Cell::from(s(c, FAINT)).bold()))
}

fn ms_color(ms: f64) -> Color {
    if ms > 30.0 { RED } else if ms > 1.5 { AMBER } else { GREEN }
}

fn host_row(h: &Host, full: bool) -> Row<'static> {
    let c = ms_color(h.ms);
    let mut svc = vec![];
    for (name, col) in &h.svc {
        svc.push(s(format!("{name}"), *col));
        svc.push(s(" · ", FAINT));
    }
    svc.pop();
    let ms = if h.ms >= 10.0 { format!("{:.0} ms", h.ms) } else { format!("{:.1} ms", h.ms) };
    let mut cells = vec![
        Cell::from(s("●", c)),
        Cell::from(b(h.ip, FG)),
        Cell::from(s(h.name, CYAN)),
    ];
    if full {
        cells.push(Cell::from(s(h.mac, DIM)));
    }
    cells.push(Cell::from(s(h.vendor, FG)));
    if full {
        cells.push(Cell::from(s(h.kind, DIM)));
        let r = (h.ms / 40.0).min(1.0);
        let mut spans = vec![s(format!("{ms:>7} "), c)];
        spans.extend(bar(r.max(0.05), 8, c));
        cells.push(Cell::from(Line::from(spans)));
    } else {
        cells.push(Cell::from(s(ms, c)));
    }
    cells.push(Cell::from(Line::from(svc)));
    Row::new(cells)
}

fn scan(f: &mut Frame, palette: bool) {
    let body = frame_layout(
        f,
        2,
        &[("↑↓", "mover"), ("⏎", "acciones"), ("/", "filtrar"), ("o", "ordenar"), ("s", "re-escanear"), ("w", "abrir web"), ("c", "copiar IP")],
    );
    let [top, main] = Layout::vertical([Constraint::Length(3), Constraint::Fill(1)]).areas(body);

    let blk = panel("ESCANEO", GREEN);
    let inner = blk.inner(top).inner(Margin::new(1, 0));
    f.render_widget(blk, top);
    let mut l = vec![
        s("Rango ", DIM),
        b("192.168.1.0/24", CYAN),
        s("   Interfaz ", DIM),
        s("Ethernet 2", FG),
        s("   ", FG),
    ];
    l.extend(bar(1.0, 24, GREEN));
    l.extend(vec![
        s("  254/254 · 1.8 s", DIM),
        s("    17 equipos  ", FG),
        s("● 14 ", GREEN),
        s("● 2 ", AMBER),
        s("● 1 ", RED),
        s("    Filtro ", DIM),
        Span::styled(" tipo:todos ", Style::new().fg(FG).bg(SEL)),
    ]);
    f.render_widget(Paragraph::new(Line::from(l)), inner);

    let [tbl, det] =
        Layout::horizontal([Constraint::Percentage(70), Constraint::Percentage(30)]).areas(main);
    let hs = hosts();
    let blk = panel_hint("EQUIPOS", GREEN, "ordenado por IP ▲");
    let inner = blk.inner(tbl).inner(Margin::new(1, 0));
    f.render_widget(blk, tbl);
    let rows: Vec<Row> = hs.iter().map(|h| host_row(h, true)).collect();
    let mut st = TableState::default().with_selected(Some(14));
    f.render_stateful_widget(
        Table::new(rows, host_widths(true))
            .header(host_header(true).bottom_margin(1))
            .row_highlight_style(Style::new().bg(SEL))
            .highlight_symbol(Span::styled("▌", Style::new().fg(CYAN))),
        inner,
        &mut st,
    );

    let h = &hs[14];
    let blk = panel("192.168.1.71", CYAN);
    let inner = blk.inner(det).inner(Margin::new(1, 0));
    f.render_widget(blk, det);
    let pts: Vec<(f64, f64)> = smooth(60, 7.0, 30.0, 14.0)
        .into_iter()
        .enumerate()
        .map(|(i, v)| (i as f64, v))
        .collect();
    let [info, ch, act] = Layout::vertical([
        Constraint::Length(11),
        Constraint::Length(9),
        Constraint::Fill(1),
    ])
    .areas(inner);
    let l = vec![
        kv("Nombre", vec![b(h.name, FG)]),
        kv("MAC", vec![s(h.mac, FG)]),
        kv("Fabricante", vec![s("Panasonic Connect", FG)]),
        kv("Tipo", vec![s("Cámara PTZ (AW-UE150)", FG)]),
        kv("Latencia", vec![b("38 ms", RED), s("  pérdida 4 %", AMBER)]),
        Line::from(""),
        Line::from(s("PUERTOS ABIERTOS", DIM)),
        Line::from(vec![s("  80   ", CYAN), s("HTTP   ", FG), s("panel web", DIM)]),
        Line::from(vec![s("  5960 ", CYAN), s("NDI    ", FG), s("CAM-PTZ2 (Stage R)", DIM)]),
        Line::from(vec![s("  52381", CYAN), s(" VISCA  ", FG), s("control PTZ", DIM)]),
    ];
    f.render_widget(Paragraph::new(l), info);
    f.render_widget(
        Chart::new(vec![
            Dataset::default()
                .marker(symbols::Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::new().fg(AMBER))
                .data(&pts),
        ])
        .block(
            Block::new()
                .title(Line::from(s("PING ÚLTIMOS 60 s", DIM)))
                .padding(Padding::top(0)),
        )
        .x_axis(Axis::default().bounds([0.0, 59.0]))
        .y_axis(
            Axis::default()
                .bounds([0.0, 60.0])
                .style(Style::new().fg(FAINT))
                .labels(vec![s("0", DIM), s("60ms", DIM)]),
        ),
        ch,
    );
    let mut l = vec![Line::from(s("ACCIONES", DIM))];
    for (k, d) in [
        ("p", "ping continuo"),
        ("w", "abrir panel web"),
        ("t", "escanear puertos"),
        ("c", "copiar IP / MAC"),
        ("n", "ver fuente NDI"),
    ] {
        l.push(Line::from(vec![
            Span::styled(format!(" {k} "), Style::new().fg(BG).bg(CYAN).bold()),
            s(format!(" {d}"), FG),
        ]));
    }
    f.render_widget(Paragraph::new(l), act);

    if palette {
        draw_palette(f);
    }
}

// ---------------------------------------------------------------- Sistema

fn system(f: &mut Frame) {
    let body = frame_layout(
        f,
        3,
        &[("↑↓", "mover"), ("k", "cerrar proceso"), ("o", "ordenar"), ("/", "filtrar"), ("i", "informe"), ("x", "limpieza")],
    );
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(body);
    let [cpu, mem, disk] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(12),
        Constraint::Length(9),
    ])
    .areas(left);

    let blk = panel_hint("CPU · Intel i9-13900K · 24 núcleos", BLUE, "42 % · 5.4 GHz");
    let inner = blk.inner(cpu).inner(Margin::new(1, 0));
    f.render_widget(blk, cpu);
    let [cores, hist] =
        Layout::vertical([Constraint::Length(8), Constraint::Fill(1)]).areas(inner);
    let loads = [
        0.81, 0.34, 0.62, 0.21, 0.92, 0.40, 0.55, 0.12, 0.33, 0.47, 0.71, 0.18, 0.29, 0.38, 0.51, 0.09,
    ];
    let cols = Layout::horizontal([Constraint::Fill(1), Constraint::Fill(1)]).split(cores);
    for half in 0..2 {
        let mut l = vec![];
        for i in 0..8 {
            let idx = half * 8 + i;
            let r = loads[idx];
            l.push(Line::from(
                [
                    vec![s(format!("{idx:>2} "), DIM)],
                    bar(r, 22, load_color(r)),
                    vec![s(format!(" {:>3.0}%", r * 100.0), FG)],
                ]
                .concat(),
            ));
        }
        f.render_widget(Paragraph::new(l), cols[half]);
    }
    let pts: Vec<(f64, f64)> = smooth(150, 2.0, 42.0, 18.0)
        .into_iter()
        .enumerate()
        .map(|(i, v)| (i as f64, v))
        .collect();
    f.render_widget(
        Chart::new(vec![
            Dataset::default()
                .marker(symbols::Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::new().fg(BLUE))
                .data(&pts),
        ])
        .x_axis(Axis::default().bounds([0.0, 149.0]))
        .y_axis(
            Axis::default()
                .bounds([0.0, 100.0])
                .style(Style::new().fg(FAINT))
                .labels(vec![s("0", DIM), s("100%", DIM)]),
        ),
        hist,
    );

    let blk = panel("MEMORIA Y GPU", BLUE);
    let inner = blk.inner(mem).inner(Margin::new(1, 1));
    f.render_widget(blk, mem);
    let gw = 40;
    let l = vec![
        Line::from([vec![s("RAM        ", DIM)], bar(0.58, gw, load_color(0.58)), vec![b("  18.4 / 32 GB", FG)]].concat()),
        Line::from([vec![s("Pagefile   ", DIM)], bar(0.12, gw, load_color(0.12)), vec![s("   1.2 / 9.5 GB", FG)]].concat()),
        Line::from(""),
        Line::from([vec![s("GPU        ", DIM)], bar(0.71, gw, load_color(0.71)), vec![b("  71 %", FG), s("  RTX 4080", DIM)]].concat()),
        Line::from([vec![s("VRAM       ", DIM)], bar(0.66, gw, load_color(0.66)), vec![s("  10.6 / 16 GB", FG)]].concat()),
        Line::from([vec![s("Temp GPU   ", DIM)], bar(0.68, gw, load_color(0.68)), vec![s("  68 °C", FG)]].concat()),
        Line::from(""),
        Line::from(vec![s("Uptime ", DIM), s("3d 04h 12m", FG), s("   Energía ", DIM), s("Alto rendimiento", GREEN), s("   Batería ", DIM), s("— sobremesa", DIM)]),
    ];
    f.render_widget(Paragraph::new(l), inner);

    let blk = panel_hint("DISCOS Y USB", BLUE, "x limpieza");
    let inner = blk.inner(disk).inner(Margin::new(1, 0));
    f.render_widget(blk, disk);
    let l = vec![
        Line::from([vec![s("C:  Sistema   ", DIM)], bar(0.88, 34, RED), vec![b("  56 GB libres", RED), s(" / 1 TB NVMe", DIM)]].concat()),
        Line::from([vec![s("D:  Media     ", DIM)], bar(0.41, 34, GREEN), vec![b("  2.3 TB libres", FG), s(" / 4 TB", DIM)]].concat()),
        Line::from([vec![s("E:  VENTOY    ", DIM)], bar(0.22, 34, GREEN), vec![s("  48 GB libres", FG), s(" / 64 GB USB", DIM)]].concat()),
        Line::from(""),
        Line::from(vec![s("USB  ", DIM), s("Focusrite Scarlett 2i2 · ", FG), s("Stream Deck XL · ", FG), s("ENTTEC DMX USB Pro · ", FG), s("SanDisk Ultra", FG)]),
    ];
    f.render_widget(Paragraph::new(l), inner);

    // Processes
    let blk = panel_hint("PROCESOS", BLUE, "312 procesos · ordenado por CPU ▼");
    let inner = blk.inner(right).inner(Margin::new(1, 0));
    f.render_widget(blk, right);
    let procs = [
        ("Arena.exe", 8412, 23.1, 2150, "Resolume Arena 7"),
        ("obs64.exe", 6120, 5.2, 780, "OBS Studio"),
        ("StudioMonitor.exe", 9344, 6.4, 410, "NDI Studio Monitor"),
        ("MsMpEng.exe", 4012, 4.9, 260, "Antimalware Service"),
        ("dwm.exe", 1220, 3.8, 190, "Desktop Window Manager"),
        ("chrome.exe", 10988, 2.9, 1240, "Google Chrome (14)"),
        ("DVS.exe", 3380, 2.1, 95, "Dante Virtual Soundcard"),
        ("Avenue.exe", 7720, 1.7, 640, "Resolume Avenue"),
        ("ma3onpc.exe", 5502, 1.5, 820, "grandMA3 onPC"),
        ("Teams.exe", 11004, 1.2, 560, "Microsoft Teams"),
        ("explorer.exe", 2210, 0.8, 210, "Explorer"),
        ("StreamDeck.exe", 6402, 0.6, 180, "Elgato Stream Deck"),
        ("svchost.exe", 1104, 0.5, 48, "Host de servicio"),
        ("OneDrive.exe", 8890, 0.4, 120, "OneDrive"),
        ("audiodg.exe", 3990, 0.4, 30, "Windows Audio Graph"),
        ("ffmpeg.exe", 12002, 0.3, 66, "avlt media normalize"),
        ("csrss.exe", 700, 0.1, 6, "Client Server Runtime"),
        ("ShareX.exe", 9081, 0.1, 85, "ShareX"),
        ("NVDisplay.Container", 2604, 0.1, 74, "NVIDIA Display"),
        ("Focusrite Control", 7311, 0.1, 140, "Focusrite Control"),
        ("RtkAudUService64", 4470, 0.0, 12, "Realtek Audio"),
        ("SearchHost.exe", 8123, 0.0, 95, "Windows Search"),
        ("lsass.exe", 880, 0.0, 22, "Local Security Authority"),
        ("spoolsv.exe", 2900, 0.0, 9, "Cola de impresión"),
        ("winlogon.exe", 760, 0.0, 7, "Inicio de sesión"),
        ("RuntimeBroker.exe", 5520, 0.0, 30, "Runtime Broker"),
        ("TextInputHost.exe", 6630, 0.0, 41, "Entrada de texto"),
        ("ctfmon.exe", 6020, 0.0, 15, "CTF Loader"),
        ("sihost.exe", 5300, 0.0, 26, "Shell Infrastructure"),
        ("fontdrvhost.exe", 900, 0.0, 4, "Font Driver Host"),
        ("conhost.exe", 9902, 0.0, 6, "Console Window Host"),
        ("WmiPrvSE.exe", 3120, 0.0, 18, "WMI Provider"),
    ];
    let rows: Vec<Row> = procs
        .iter()
        .map(|(n, pid, cpu, mem, d)| {
            let protected = matches!(*n, "svchost.exe" | "csrss.exe" | "dwm.exe" | "explorer.exe" | "audiodg.exe" | "lsass.exe" | "winlogon.exe" | "fontdrvhost.exe" | "sihost.exe");
            let r = cpu / 30.0;
            let mut cb = vec![s(format!("{cpu:>5.1}% "), FG)];
            cb.extend(bar(r, 10, load_color(r * 0.9)));
            Row::new(vec![
                Cell::from(if protected { s("◆", FAINT) } else { s(" ", FG) }),
                Cell::from(s(*n, if protected { DIM } else { FG })),
                Cell::from(s(format!("{pid}"), DIM)),
                Cell::from(Line::from(cb)),
                Cell::from(s(format!("{mem:>5} MB"), CYAN)),
                Cell::from(s(*d, DIM)),
            ])
        })
        .collect();
    let mut st = TableState::default().with_selected(Some(5));
    f.render_stateful_widget(
        Table::new(
            rows,
            [
                Constraint::Length(2),
                Constraint::Length(20),
                Constraint::Length(7),
                Constraint::Length(19),
                Constraint::Length(10),
                Constraint::Fill(1),
            ],
        )
        .header(
            Row::new(["", "PROCESO", "PID", "CPU", "MEMORIA", "DESCRIPCIÓN"].map(|c| Cell::from(b(c, FAINT))))
                .bottom_margin(1),
        )
        .row_highlight_style(Style::new().bg(SEL))
        .highlight_symbol(Span::styled("▌", Style::new().fg(CYAN))),
        inner,
        &mut st,
    );
    // confirm dialog
    let area = Rect::new(right.x + 18, right.y + 14, 58, 9);
    f.render_widget(Clear, area);
    let blk = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(AMBER))
        .style(Style::new().bg(Color::Rgb(22, 26, 34)))
        .title(Line::from(b(" ¿Cerrar proceso? ", AMBER)));
    let inner = blk.inner(area).inner(Margin::new(2, 1));
    f.render_widget(blk, area);
    f.render_widget(
        Paragraph::new(vec![
            Line::from(vec![s("chrome.exe ", FG), s("· 14 procesos · 1.2 GB", DIM)]),
            Line::from(s("Se perderán las pestañas sin guardar.", DIM)),
            Line::from(""),
            Line::from(vec![
                Span::styled("  Cerrar  ", Style::new().fg(BG).bg(AMBER).bold()),
                s("   ", FG),
                Span::styled("  Cancelar  ", Style::new().fg(FG).bg(BORDER)),
                s("      ⏎ / Esc", DIM),
            ]),
        ]),
        inner,
    );
}

// ---------------------------------------------------------------- EDID

fn edid(f: &mut Frame) {
    let body = frame_layout(
        f,
        6,
        &[("↑↓", "pantalla"), ("Tab", "sección"), ("d", "comparar"), ("e", "exportar .bin"), ("h", "hex"), ("c", "copiar informe")],
    );
    let [left, right] =
        Layout::horizontal([Constraint::Length(40), Constraint::Fill(1)]).areas(body);

    let blk = panel_hint("PANTALLAS", AMBER, "en vivo + registro");
    let inner = blk.inner(left).inner(Margin::new(1, 0));
    f.render_widget(blk, left);
    let mut l = vec![];
    for (i, (n, id, mode, st, c)) in [
        ("DELL U2723QE", "DP-1 · DEL 41A9", "3840×2160 @ 60", "✓ sin avisos", GREEN),
        ("Barco E2 Input", "HDMI-1 · BCO 0E21", "1920×1080 @ 50", "✓ sin avisos", GREEN),
        ("NovaStar MCTRL4K", "HDMI-2 · NVS 4000", "3840×2160 @ 50", "⚠ 2 avisos", AMBER),
        ("LG OLED65C2", "desconectada · LGD", "3840×2160 @ 120", "registro", DIM),
    ]
    .iter()
    .enumerate()
    {
        let sel = i == 2;
        let bg = if sel { SEL } else { BG };
        let mark = if sel { s("▌", CYAN) } else { s(" ", FG) };
        for line in [
            vec![mark.clone(), b(format!(" {n:<35}"), if *c == DIM { DIM } else { FG })],
            vec![mark.clone(), s(format!("   {id:<34}"), DIM)],
            vec![mark.clone(), s(format!("   {mode:<18}"), FG), s(format!("{st:<16}"), *c)],
        ] {
            l.push(Line::from(line).style(Style::new().bg(bg)));
        }
        l.push(Line::from(""));
    }
    f.render_widget(Paragraph::new(l), inner);

    let [top, mid, bot] = Layout::vertical([
        Constraint::Length(12),
        Constraint::Fill(1),
        Constraint::Length(12),
    ])
    .areas(right);
    let [idb, chk] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(top);

    let blk = panel("NovaStar MCTRL4K", AMBER);
    let inner = blk.inner(idb).inner(Margin::new(1, 0));
    f.render_widget(blk, idb);
    f.render_widget(
        Paragraph::new(vec![
            kv("Fabricante", vec![b("NVS", FG), s("  NovaStar Tech", DIM)]),
            kv("Producto", vec![s("0x4000", FG), s("  serie 20210933", DIM)]),
            kv("Fecha", vec![s("semana 38 · 2021", FG)]),
            kv("Versión", vec![s("EDID 1.4 + CTA-861.3", FG)]),
            kv("Tamaño", vec![s("256 bytes · 1 extensión", FG)]),
            kv("Entrada", vec![s("Digital · HDMI-a · 10 bit", FG)]),
            kv("Nativo", vec![b("3840×2160 @ 60 Hz", CYAN), s("  594 MHz", DIM)]),
            kv("Actual", vec![b("3840×2160 @ 50 Hz", AMBER), s("  ← Windows", DIM)]),
            kv("Tamaño img", vec![s("— (procesador LED)", DIM)]),
        ]),
        inner,
    );

    let blk = panel("COMPROBACIONES", AMBER);
    let inner = blk.inner(chk).inner(Margin::new(1, 0));
    f.render_widget(blk, chk);
    let ok = |t: &str| Line::from(vec![s("  ✓  ", GREEN), s(t.to_string(), FG)]);
    let warn = |t: &str, d: &str| {
        vec![
            Line::from(vec![s("  ⚠  ", AMBER), s(t.to_string(), AMBER)]),
            Line::from(s(format!("     {d}"), DIM)),
        ]
    };
    let mut l = vec![ok("Cabecera y checksum bloque 0"), ok("Checksum extensión CTA"), ok("Descriptor de rango válido"), ok("Modo nativo en DTD 1")];
    l.extend(warn("Salida a 50 Hz, nativo 60 Hz", "Ajusta la tarjeta o confirma que es intencionado"));
    l.extend(warn("Sin metadatos HDR estáticos", "El procesador no anunciará HDR10"));
    f.render_widget(Paragraph::new(l), inner);

    let blk = panel_hint("MODOS", AMBER, "24 modos · ⏎ copiar timing");
    let inner = blk.inner(mid).inner(Margin::new(1, 0));
    f.render_widget(blk, mid);
    let modes = [
        ("DTD 1", "3840×2160", "60.00", "594.00", "CVT-RB", "nativo", CYAN),
        ("VIC 97", "3840×2160", "60.00", "594.00", "CTA", "", FG),
        ("VIC 96", "3840×2160", "50.00", "594.00", "CTA", "← activo", AMBER),
        ("VIC 95", "3840×2160", "30.00", "297.00", "CTA", "", FG),
        ("VIC 16", "1920×1080", "60.00", "148.50", "CTA", "", FG),
        ("VIC 31", "1920×1080", "50.00", "148.50", "CTA", "", FG),
        ("DTD 2", "2560×1440", "60.00", "241.50", "CVT-RB", "", FG),
        ("STD", "1280×720", "60.00", " 74.25", "DMT", "", FG),
        ("VIC 4", "1280×720", "60.00", " 74.25", "CTA", "", FG),
        ("VIC 19", "1280×720", "50.00", " 74.25", "CTA", "", FG),
        ("VIC 5", "1920×1080i", "60.00", " 74.25", "CTA", "entrelazado", DIM),
        ("VIC 20", "1920×1080i", "50.00", " 74.25", "CTA", "entrelazado", DIM),
        ("EST", "1024×768", "60.00", " 65.00", "DMT", "", FG),
        ("EST", "800×600", "60.00", " 40.00", "DMT", "", FG),
        ("VIC 2", "720×480", "60.00", " 27.00", "CTA", "", FG),
        ("VIC 17", "720×576", "50.00", " 27.00", "CTA", "", FG),
    ];
    let rows: Vec<Row> = modes
        .iter()
        .map(|(src, res, hz, clk, t, note, c)| {
            Row::new(vec![
                Cell::from(s(*src, DIM)),
                Cell::from(b(*res, *c)),
                Cell::from(s(format!("{hz} Hz"), FG)),
                Cell::from(s(format!("{clk} MHz"), DIM)),
                Cell::from(s(*t, DIM)),
                Cell::from(s(*note, *c)),
            ])
        })
        .collect();
    f.render_widget(
        Table::new(
            rows,
            [
                Constraint::Length(9),
                Constraint::Length(12),
                Constraint::Length(11),
                Constraint::Length(13),
                Constraint::Length(9),
                Constraint::Fill(1),
            ],
        )
        .header(Row::new(["ORIGEN", "RESOLUCIÓN", "REFRESCO", "PIXEL CLOCK", "TIPO", ""].map(|c| Cell::from(b(c, FAINT))))),
        inner,
    );

    let blk = panel_hint("HEX", AMBER, "h ocultar");
    let inner = blk.inner(bot).inner(Margin::new(1, 0));
    f.render_widget(blk, bot);
    let hex = [
        ("0000", "00 FF FF FF FF FF FF 00  3A D3 00 40 21 09 33 01", "header · NVS 4000"),
        ("0010", "26 1F 01 04 A5 00 00 78  3A 4E D5 A4 54 49 98 25", "sem 38 2021 · v1.4"),
        ("0020", "10 4F 54 00 00 00 01 01  01 01 01 01 01 01 01 01", ""),
        ("0030", "01 01 01 01 01 01 08 E8  00 30 F2 70 5A 80 B0 58", "DTD 1 → 3840×2160"),
        ("0040", "8A 00 50 1D 74 00 00 1E  00 00 00 FD 00 18 4B 0F", "rango 24-75 Hz"),
        ("0050", "87 3C 00 0A 20 20 20 20  20 20 00 00 00 FC 00 4D", "nombre →"),
        ("0060", "43 54 52 4C 34 4B 0A 20  20 20 20 20 00 00 00 10", "\"MCTRL4K\""),
        ("0070", "00 00 00 00 00 00 00 00  00 00 00 00 00 00 01 9C", "1 ext · checksum 9C ✓"),
        ("0080", "02 03 3A F1 51 61 60 5F  5E 10 1F 04 13 05 14 20", "CTA-861 · VICs"),
    ];
    let l: Vec<Line> = hex
        .iter()
        .map(|(o, h, n)| Line::from(vec![s(format!("{o}  "), FAINT), s(format!("{h}   "), FG), s(*n, DIM)]))
        .collect();
    f.render_widget(Paragraph::new(l), inner);
}

// ---------------------------------------------------------------- Palette

fn draw_palette(f: &mut Frame) {
    // Dim everything below.
    let buf = f.buffer_mut();
    for c in buf.content.iter_mut() {
        if let Color::Rgb(r, g, bb) = c.fg {
            c.fg = Color::Rgb(r / 4, g / 4, bb / 4);
        } else {
            c.fg = FAINT;
        }
        if c.bg == SEL {
            c.bg = BG;
        }
    }
    let w = 84;
    let area = Rect::new((W - w) / 2, 8, w, 18);
    f.render_widget(Clear, area);
    let blk = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(CYAN))
        .style(Style::new().bg(Color::Rgb(18, 22, 30)))
        .title(Line::from(b(" COMANDOS ", CYAN)))
        .title_bottom(Line::from(s(" ↑↓ elegir · ⏎ ejecutar · Esc cerrar ", DIM)).right_aligned());
    let inner = blk.inner(area).inner(Margin::new(2, 1));
    f.render_widget(blk, area);
    let mut l = vec![
        Line::from(vec![b("› ", CYAN), b("led", FG), Span::styled(" ", Style::new().bg(CYAN))]),
        Line::from(s("─".repeat(78), BORDER)),
    ];
    let items = [
        ("Calc", "LED wall", "módulos, píxeles, peso y consumo", MAGENTA, "led"),
        ("Calc", "LED cabinets", "catálogo de cabinas y procesadores", MAGENTA, "led"),
        ("Calc", "Pixel pitch", "distancia de visión mínima", MAGENTA, ""),
        ("Calc", "Brillo (nits)", "nits ↔ lux para escenario y exterior", MAGENTA, ""),
        ("Vídeo", "NovaStar MCTRL4K", "EDID · 3840×2160 @ 50", AMBER, ""),
        ("Escaneo", "nova-mctrl  192.168.1.40", "NovaStar · abrir web", GREEN, ""),
    ];
    for (i, (grp, name, desc, c, hl)) in items.iter().enumerate() {
        let sel = i == 0;
        let bg = if sel { SEL } else { Color::Rgb(18, 22, 30) };
        let mut spans = vec![
            if sel { s("▌ ", CYAN) } else { s("  ", FG) },
            s(format!("{grp:<9}"), *c),
        ];
        if !hl.is_empty() {
            spans.push(b(name[..3].to_string(), CYAN));
            spans.push(b(format!("{:<22}", &name[3..]), FG));
        } else {
            spans.push(s(format!("{name:<25}"), FG));
        }
        spans.push(s(*desc, DIM));
        l.push(Line::from(spans).style(Style::new().bg(bg)));
        l.push(Line::from("").style(Style::new().bg(if false { bg } else { Color::Rgb(18, 22, 30) })));
    }
    l.push(Line::from(vec![s("Recientes  ", FAINT), s("net scan · edid info · sys top · calc subnet 10.0.0.0/22", DIM)]));
    f.render_widget(Paragraph::new(l), inner);
}

// ---------------------------------------------------------------- HTML export

fn hex(c: Color, def: Color) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        Color::Reset => hex(def, def),
        _ => hex(def, def),
    }
}

fn to_html(buf: &Buffer, title: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><style>
body{{margin:0;background:#1b1f27;padding:28px;font-family:Inter,sans-serif}}
.win{{display:inline-block;border-radius:10px;overflow:hidden;box-shadow:0 20px 60px rgba(0,0,0,.6);border:1px solid #2a313c}}
.bar{{background:#1f2430;color:#9aa4b2;font-size:13px;padding:8px 14px;display:flex;gap:10px;align-items:center}}
.tab{{background:#0a0d13;color:#d0d8e2;padding:4px 14px;border-radius:6px 6px 0 0}}
.term{{background:#0a0d13;padding:10px 12px;font-family:'JetBrains Mono','DejaVu Sans Mono',monospace;font-size:14px;line-height:19px}}
.r{{height:19px;white-space:pre;display:flex}}
.r span{{display:inline-block;width:8.4px;text-align:center;overflow:visible}}
</style></head><body><div class="win"><div class="bar"><span class="tab">⌨ {title}</span><span>+</span><span style="margin-left:auto">—  ☐  ✕</span></div><div class="term">"#
    ));
    for y in 0..buf.area.height {
        out.push_str("<div class=\"r\">");
        for x in 0..buf.area.width {
            let c = &buf[(x, y)];
            let mut sym = c.symbol().to_string();
            if sym.is_empty() {
                sym = " ".into();
            }
            let sym = sym.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
            let bold = if c.modifier.contains(Modifier::BOLD) { "font-weight:700;" } else { "" };
            out.push_str(&format!(
                "<span style=\"color:{};background:{};{bold}\">{sym}</span>",
                hex(c.fg, FG),
                hex(c.bg, BG)
            ));
        }
        out.push_str("</div>");
    }
    out.push_str("</div></div></body></html>");
    out
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let screens: Vec<(&str, Box<dyn Fn(&mut Frame)>)> = vec![
        ("1-inicio", Box::new(home)),
        ("2-escaneo", Box::new(|f| scan(f, false))),
        ("3-sistema", Box::new(system)),
        ("4-edid", Box::new(edid)),
        ("5-paleta", Box::new(|f| {
            home(f);
            draw_palette(f);
        })),
    ];
    for (name, draw) in screens {
        let mut t = Terminal::new(TestBackend::new(W, H)).unwrap();
        t.draw(|f| draw(f)).unwrap();
        let html = to_html(t.backend().buffer(), "avlt — Windows Terminal");
        std::fs::write(format!("{dir}/{name}.html"), html).unwrap();
    }
}
