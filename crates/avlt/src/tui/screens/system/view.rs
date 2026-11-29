//! Drawing of the System tab: CPU (per core and the graph), memory and GPU, disks and
//! USB on the left; the process table on the right; the overlay and the dialog on top.

use std::time::Instant;

use avlt_core::sys::format::{
    Level, charge_level, disk_level, gib, load_level, mib, process_memory_level, uptime_text,
};
use avlt_core::sys::model::{ProcessInfo, Telemetry};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Axis, Cell, Chart, Dataset, GraphType, Paragraph, Row, Table};

use super::procs::is_protected;
use super::{Extras, SystemScreen};
use crate::tui::feeds::{CPU_HISTORY, Feeds, Slot};
use crate::tui::screens::{b, dim_line, s, slot_line};
use crate::tui::theme::{AMBER, BLUE, CYAN, DIM, FAINT, FG, RED, SEL, level_color};
use crate::tui::widgets::{bar, panel};

/// Rows the CPU graph keeps at least (else the cores take them all).
const MIN_CHART: u16 = 4;
/// Narrowest column of per-core bars (`23 ━━━━━━ 100%`).
const MIN_CORE_W: u16 = 16;
/// Widest the process name column gets.
const NAME_MAX: u16 = 28;
/// A process at this CPU share fills its bar (most use a few percent of the machine).
const CPU_BAR_FULL: f64 = 25.0;

/// A size: `1.2 GB`, `410 MB`, `3.6 TB`.
pub fn size_text(bytes: u64) -> String {
    let g = gib(bytes);
    if g >= 1000.0 {
        format!("{:.1} TB", g / 1024.0)
    } else if g >= 1.0 {
        format!("{g:.1} GB")
    } else {
        format!("{:.0} MB", mib(bytes))
    }
}

/// A disk size, short: `56 GB`, `2.3 TB`, `4 TB`, `9.5 GB`.
pub(super) fn disk_text(bytes: u64) -> String {
    let g = gib(bytes);
    let short = |v: f64, unit: &str| {
        if v >= 10.0 || (v - v.round()).abs() < 0.05 {
            format!("{v:.0} {unit}")
        } else {
            format!("{v:.1} {unit}")
        }
    };
    if g >= 1000.0 {
        short(g / 1024.0, "TB")
    } else {
        short(g, "GB")
    }
}

/// The color of a load in percent; a missing reading (NaN) never goes through
/// `load_level`.
fn load_color(pct: f64) -> Color {
    if pct.is_finite() {
        level_color(load_level(pct))
    } else {
        FAINT
    }
}

/// `42%`, or `—` for a missing reading.
fn pct_text(pct: f64) -> String {
    if pct.is_finite() {
        format!("{pct:>3.0}%")
    } else {
        "  —".to_string()
    }
}

/// `13th Gen Intel(R) Core(TM) i9-13900K` → `Intel Core i9-13900K`.
fn cpu_name(raw: &str) -> String {
    let clean = raw
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "");
    let words: Vec<&str> = clean.split_whitespace().collect();
    let ordinal = |w: &str| {
        w.len() > 2
            && w[..w.len() - 2].chars().all(|c| c.is_ascii_digit())
            && ["st", "nd", "rd", "th"].iter().any(|o| w.ends_with(o))
    };
    let skip = if words.len() > 2 && ordinal(words[0]) && words[1] == "Gen" {
        2
    } else {
        0
    };
    words[skip..].join(" ")
}

impl SystemScreen {
    /// Draws the tab: panels, table, then the overlay and the dialog over them.
    pub fn render(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds, marker: Marker) {
        let visible = self.sync(feeds);
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)])
                .areas(area);
        let tall = area.height >= 40;
        let mem_h = if tall { 8 } else { 6 };
        let vols = self.extras.volumes.ready().map_or(1, Vec::len).clamp(1, 6);
        let disk_h = u16::try_from(vols).unwrap_or(6) + 4;
        let [cpu, mem, disk] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(mem_h),
            Constraint::Length(disk_h),
        ])
        .areas(left);
        render_cpu(f, cpu, feeds, &self.extras, marker);
        render_memory(f, mem, feeds, &self.extras, tall);
        render_disks(f, disk, &self.extras);
        self.render_table(f, right, feeds, &visible);
        self.render_overlay(f, area);
        if let Some(dialog) = &mut self.confirm {
            dialog.render(f, area);
        }
    }

    fn render_table(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds, visible: &[usize]) {
        let procs = super::procs(feeds);
        let hint = match feeds.top {
            Slot::Ready(_) => format!(
                "{} processes · sorted by {}",
                procs.len(),
                self.sort.label()
            ),
            _ => String::new(),
        };
        let blk = panel(
            "PROCESSES",
            BLUE,
            (!hint.is_empty()).then_some(hint.as_str()),
        );
        let mut inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.table_body = Rect::default();
        self.drawn = None;
        if let Some(line) = slot_line(&feeds.top) {
            return f.render_widget(Paragraph::new(line), inner);
        }
        // The filter, on the first line while it is open or set.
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
        if visible.is_empty() {
            let msg = if procs.is_empty() {
                "No processes"
            } else {
                "No processes match the filter"
            };
            return f.render_widget(Paragraph::new(dim_line(msg)), inner);
        }
        let header_h = 2;
        let body = Rect::new(
            inner.x,
            inner.y.saturating_add(header_h),
            inner.width,
            inner.height.saturating_sub(header_h),
        );
        self.table_body = body;
        self.list.scroll_into_view(usize::from(body.height));
        // The highlighted process: what `k` may close.
        self.drawn = (body.height > 0).then_some(self.selected).flatten();
        let total = feeds.top.ready().map_or(0, |t| t.total_memory_bytes);
        let bar_w = if inner.width >= 70 { 10 } else { 5 };
        let rows: Vec<Row> = visible
            .iter()
            .filter_map(|&i| procs.get(i))
            .map(|p| proc_row(p, total, bar_w))
            .collect();
        // Name as wide as the room allows up to NAME_MAX; the slack goes to the right, so
        // PID, CPU and memory stay next to the name (the mockup's DESCRIPTION column does
        // not exist in the model).
        let fixed = 2 + 7 + (8 + bar_w) + 9 + 1 + 5;
        let name_w = inner.width.saturating_sub(fixed).clamp(8, NAME_MAX);
        let widths = [
            Constraint::Length(2),
            Constraint::Length(name_w),
            Constraint::Length(7),
            Constraint::Length(8 + bar_w),
            Constraint::Length(9),
            Constraint::Fill(1),
        ];
        let header =
            Row::new(["", "NAME", "PID", "CPU", "MEMORY", ""].map(|c| Cell::from(b(c, FAINT))))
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

/// One process: `◆` and dimmed when protected, PID, CPU with a bar, memory.
fn proc_row(p: &ProcessInfo, total_memory: u64, bar_w: u16) -> Row<'static> {
    let protected = is_protected(p);
    let mut cpu = vec![s(format!("{:>5} ", cpu_cell(p.cpu_pct)), FG)];
    let ratio = if p.cpu_pct.is_finite() {
        p.cpu_pct / CPU_BAR_FULL
    } else {
        0.0
    };
    cpu.extend(bar(ratio, bar_w, load_color(p.cpu_pct)));
    let mem_color = if total_memory == 0 {
        CYAN
    } else {
        match process_memory_level(p.memory_bytes as f64 * 100.0 / total_memory as f64) {
            Level::Good => CYAN,
            Level::Warn => AMBER,
            Level::Bad => RED,
        }
    };
    Row::new(vec![
        Cell::from(if protected {
            s("◆", FAINT)
        } else {
            s(" ", FG)
        }),
        Cell::from(s(p.name.clone(), if protected { DIM } else { FG })),
        Cell::from(s(p.pid.to_string(), DIM)),
        Cell::from(Line::from(cpu)),
        Cell::from(s(format!("{:>6.0} MB", mib(p.memory_bytes)), mem_color)),
    ])
}

/// `23.1%`, or `—`.
fn cpu_cell(pct: f64) -> String {
    if pct.is_finite() {
        format!("{pct:.1}%")
    } else {
        "—".into()
    }
}

/// The panel title: the CPU's name and core count once known.
fn cpu_title(extras: &Extras, t: Option<&Telemetry>) -> String {
    match (&extras.info, t) {
        (Slot::Ready(i), _) => format!("CPU · {} · {} cores", cpu_name(&i.cpu.name), i.cpu.cores),
        (_, Some(t)) if !t.cpu_per_core.is_empty() => {
            format!("CPU · {} logical processors", t.cpu_per_core.len())
        }
        _ => "CPU".into(),
    }
}

fn render_cpu(f: &mut Frame, area: Rect, feeds: &Feeds, extras: &Extras, marker: Marker) {
    let t = feeds.telemetry.ready();
    let hint = t.map(|t| pct_text(t.cpu_pct).trim().replace('%', " %"));
    let blk = panel(&cpu_title(extras, t), BLUE, hint.as_deref());
    let inner = blk.inner(area).inner(Margin::new(1, 0));
    f.render_widget(blk, area);
    let Some(t) = t else {
        let line = slot_line(&feeds.telemetry).unwrap_or_default();
        return f.render_widget(Paragraph::new(line), inner);
    };
    let cores = &t.cpu_per_core;
    let grid_h = if cores.is_empty() {
        let line = meter_line("Total", t.cpu_pct, inner.width.saturating_sub(13).min(40));
        f.render_widget(Paragraph::new(line), inner);
        1
    } else {
        render_cores(f, inner, cores)
    };
    let chart = Rect::new(
        inner.x,
        inner.y.saturating_add(grid_h + 1),
        inner.width,
        inner.height.saturating_sub(grid_h + 1),
    );
    render_cpu_chart(f, chart, feeds, marker);
}

/// `label ━━━━━━ 42%`.
fn meter_line(label: &str, pct: f64, width: u16) -> Line<'static> {
    let mut spans = vec![s(format!("{label:<6}"), DIM)];
    spans.extend(bar(pct / 100.0, width, load_color(pct)));
    spans.push(b(format!(" {}", pct_text(pct)), FG));
    Line::from(spans)
}

/// The cores in columns of bars (two, more when the rows would leave the graph no
/// room); returns the rows used.
fn render_cores(f: &mut Frame, area: Rect, cores: &[f64]) -> u16 {
    if area.height == 0 || area.width == 0 {
        return 0;
    }
    let n = cores.len();
    let max_rows = usize::from(area.height.saturating_sub(MIN_CHART + 1).max(1));
    let mut cols = 2usize;
    while n.div_ceil(cols) > max_rows
        && area.width / u16::try_from(cols + 1).unwrap_or(u16::MAX) >= MIN_CORE_W
    {
        cols += 1;
    }
    let rows = n.div_ceil(cols).min(usize::from(area.height));
    let rows_h = u16::try_from(rows).unwrap_or(u16::MAX);
    let areas = Layout::horizontal(vec![Constraint::Fill(1); cols])
        .spacing(2)
        .split(Rect::new(area.x, area.y, area.width, rows_h));
    for (c, col) in areas.iter().enumerate() {
        let bar_w = col.width.saturating_sub(3 + 5);
        let lines: Vec<Line> = (0..rows)
            .map(|r| c * rows + r)
            .filter_map(|i| cores.get(i).map(|&pct| (i, pct)))
            .map(|(i, pct)| {
                let mut spans = vec![s(format!("{i:>2} "), DIM)];
                spans.extend(bar(pct / 100.0, bar_w, load_color(pct)));
                spans.push(s(format!(" {}", pct_text(pct)), FG));
                Line::from(spans)
            })
            .collect();
        f.render_widget(Paragraph::new(lines), *col);
    }
    rows_h
}

/// Total CPU over the last [`CPU_HISTORY`] seconds; missing readings are left out.
fn render_cpu_chart(f: &mut Frame, area: Rect, feeds: &Feeds, marker: Marker) {
    if area.height < 3 {
        return;
    }
    let pts: Vec<(f64, f64)> = feeds
        .cpu_hist
        .points()
        .into_iter()
        .filter(|(_, y)| y.is_finite())
        .collect();
    if pts.is_empty() {
        return;
    }
    let chart = Chart::new(vec![
        Dataset::default()
            .marker(marker)
            .graph_type(GraphType::Line)
            .style(Style::new().fg(BLUE))
            .data(&pts),
    ])
    .x_axis(Axis::default().bounds([0.0, (CPU_HISTORY - 1) as f64]))
    .y_axis(
        Axis::default()
            .bounds([0.0, 100.0])
            .style(Style::new().fg(FAINT))
            .labels(vec![s("0", DIM), s("100%", DIM)]),
    );
    f.render_widget(chart, area);
}

fn render_memory(f: &mut Frame, area: Rect, feeds: &Feeds, extras: &Extras, tall: bool) {
    let blk = panel("MEMORY & GPU", BLUE, None);
    let margin = if tall {
        Margin::new(1, 1)
    } else {
        Margin::new(1, 0)
    };
    let inner = blk.inner(area).inner(margin);
    f.render_widget(blk, area);
    let Some(t) = feeds.telemetry.ready() else {
        let line = slot_line(&feeds.telemetry).unwrap_or_default();
        return f.render_widget(Paragraph::new(line), inner);
    };
    let w = inner.width.saturating_sub(8 + 22).clamp(4, 40);
    let mut ram = vec![s("RAM     ", DIM)];
    ram.extend(bar(t.ram_pct / 100.0, w, load_color(t.ram_pct)));
    ram.push(b(
        format!(
            "  {:.1} / {:.0} GB",
            gib(t.ram_used_bytes),
            gib(t.ram_total_bytes)
        ),
        FG,
    ));
    let gpu_name = extras
        .info
        .ready()
        .and_then(|i| i.gpus.first())
        .map(|g| g.name.replace("NVIDIA GeForce ", "").replace("NVIDIA ", ""));
    let mut gpu = vec![s("GPU     ", DIM)];
    match t.gpu_pct {
        Some(g) => {
            gpu.extend(bar(g / 100.0, w, load_color(g)));
            gpu.push(b(
                format!("  {}", pct_text(g).trim().replace('%', " %")),
                FG,
            ));
        }
        None => {
            gpu.extend(bar(0.0, w, FAINT));
            gpu.push(s("  not reported", DIM));
        }
    }
    if let Some(n) = gpu_name {
        gpu.push(s(format!("  {n}"), DIM));
    }
    let mut lines = vec![Line::from(ram), Line::from(gpu), Line::default()];
    let mut last = Vec::new();
    match (&extras.info, extras.info_at) {
        (Slot::Ready(i), at) => {
            let since = at.map_or(0, |a| Instant::now().saturating_duration_since(a).as_secs());
            last.extend([s("Uptime ", DIM), s(uptime_text(i.os.uptime_s + since), FG)]);
        }
        (Slot::Failed(e), _) => last.push(s(e.clone(), DIM)),
        (Slot::Loading, _) => last.push(s("…", DIM)),
    }
    match &extras.battery {
        Slot::Ready(Some(bat)) => last.extend([
            s("   Battery ", DIM),
            s(
                format!("{} % {}", bat.charge_pct, bat.status),
                level_color(charge_level(f64::from(bat.charge_pct))),
            ),
        ]),
        Slot::Ready(None) => last.extend([s("   Battery ", DIM), s("— desktop", DIM)]),
        Slot::Loading | Slot::Failed(_) => {}
    }
    lines.push(Line::from(last));
    f.render_widget(Paragraph::new(lines), inner);
}

fn render_disks(f: &mut Frame, area: Rect, extras: &Extras) {
    let blk = panel("DISKS & USB", BLUE, Some("x cleanup"));
    let inner = blk.inner(area).inner(Margin::new(1, 0));
    f.render_widget(blk, area);
    let mut lines = Vec::new();
    match &extras.volumes {
        Slot::Ready(vols) if vols.is_empty() => lines.push(dim_line("No fixed volumes")),
        Slot::Ready(vols) => {
            let w = inner.width.saturating_sub(15 + 26).clamp(4, 34);
            for v in vols {
                let level = v.used_pct.is_finite().then(|| disk_level(v.used_pct));
                let c = level.map_or(FAINT, level_color);
                let mut spans = vec![s(
                    format!("{:<4}{:<11}", v.drive, volume_label(&v.label)),
                    DIM,
                )];
                spans.extend(bar(v.used_pct / 100.0, w, c));
                let free = format!("  {} free", disk_text(v.free_bytes));
                spans.push(if level == Some(Level::Bad) {
                    b(free, RED)
                } else {
                    b(free, FG)
                });
                spans.push(s(format!(" / {}", disk_text(v.total_bytes)), DIM));
                lines.push(Line::from(spans));
            }
        }
        other => lines.extend(slot_line(other)),
    }
    lines.push(Line::default());
    let mut usb = vec![s("USB  ", DIM)];
    match &extras.usb {
        Slot::Ready(list) => {
            // Hubs, controllers and composite parents (class USB) are plumbing.
            let mut names: Vec<&str> = list
                .iter()
                .filter(|d| !d.class.eq_ignore_ascii_case("USB") && !d.name.trim().is_empty())
                .map(|d| d.name.as_str())
                .collect();
            names.dedup();
            if names.is_empty() {
                usb.push(s("no devices", DIM));
            } else {
                usb.push(s(names.join(" · "), FG));
            }
        }
        Slot::Loading => usb.push(s("…", DIM)),
        Slot::Failed(e) => usb.push(s(e.clone(), DIM)),
    }
    lines.push(Line::from(usb));
    f.render_widget(Paragraph::new(lines), inner);
}

/// A volume label cut to its column.
pub(super) fn volume_label(label: &str) -> String {
    label.chars().take(10).collect()
}
