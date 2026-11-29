//! `i`: the system reports (`sys info`, `usb`, `disks`, `monitors`, `battery`,
//! `startup`), each with a view of its own: label/value rows, tables and volume bars,
//! with the CLI's labels and units.

use avlt_core::Result;
use avlt_core::sys::format::{
    Level, battery_health_level, charge_level, disk_level, group_usb, health_level, uptime_text,
};
use avlt_core::sys::model::{
    BatteryInfo, DisksReport, MonitorsReport, StartupEntry, SystemInfo, UsbDevice, Volume,
};
use avlt_platform::sys as psys;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};

use super::run;
use super::view::{disk_text, volume_label};
use crate::jobs::{Runner, Status, Task};
use crate::tui::screens::{b, dim_line, s};
use crate::tui::theme::{BLUE, CYAN, DIM, FAINT, FG, GREEN, SEL, level_color};
use crate::tui::widgets::{ListState, bar, rows_lines};

/// Widest a table column gets before its cells are cut (the flexible one excepted).
const COL_MAX: usize = 40;
/// Narrowest a table column gets when the table must shrink.
const COL_MIN: usize = 4;
/// Space between table columns.
const COL_GAP: usize = 2;
/// Width of the report list on the left.
const LIST_W: u16 = 22;
/// Widest a volume's bar gets.
const VOL_BAR_MAX: u16 = 24;
/// Narrowest a volume's bar gets.
const VOL_BAR_MIN: u16 = 6;
/// Width of the battery's charge bar.
const CHARGE_BAR: u16 = 20;

/// One report of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report {
    Info,
    Usb,
    Disks,
    Monitors,
    Battery,
    Startup,
}

impl Report {
    pub const ALL: [Report; 6] = [
        Report::Info,
        Report::Usb,
        Report::Disks,
        Report::Monitors,
        Report::Battery,
        Report::Startup,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Report::Info => "System info",
            Report::Usb => "USB devices",
            Report::Disks => "Disks",
            Report::Monitors => "Monitors",
            Report::Battery => "Battery",
            Report::Startup => "Startup programs",
        }
    }

    /// Reads the report (blocking: WMI, registry).
    fn run(self) -> Result<ReportData> {
        Ok(match self {
            Report::Info => ReportData::Info(Box::new(psys::info()?)),
            Report::Usb => ReportData::Usb(psys::usb_devices()?),
            Report::Disks => ReportData::Disks(psys::disks()?),
            Report::Monitors => ReportData::Monitors(psys::monitors()?),
            Report::Battery => ReportData::Battery(psys::battery()?),
            Report::Startup => ReportData::Startup(psys::startup_entries()?),
        })
    }
}

/// What a report read.
#[derive(Debug, Clone, PartialEq)]
pub enum ReportData {
    Info(Box<SystemInfo>),
    Usb(Vec<UsbDevice>),
    Disks(DisksReport),
    Monitors(MonitorsReport),
    /// `None`: a desktop.
    Battery(Option<BatteryInfo>),
    Startup(Vec<StartupEntry>),
}

/// A report laid out for an area `width` columns wide.
pub fn report_lines(data: &ReportData, width: u16) -> Vec<Line<'static>> {
    match data {
        ReportData::Info(i) => info_lines(i, width),
        ReportData::Usb(d) => usb_lines(d, width),
        ReportData::Disks(d) => disks_lines(d, width),
        ReportData::Monitors(m) => monitors_lines(m, width),
        ReportData::Battery(b) => battery_lines(b.as_ref()),
        ReportData::Startup(e) => startup_lines(e, width),
    }
}

/// A plain row of [`rows_lines`].
fn row(key: &str, value: impl Into<String>) -> (String, String, Option<Level>) {
    (key.to_string(), value.into(), None)
}

/// A blank row: a separator between groups of rows.
fn gap() -> (String, String, Option<Level>) {
    (String::new(), String::new(), None)
}

/// A section title, after a blank line unless it opens the report.
fn heading(lines: &mut Vec<Line<'static>>, title: &str) {
    if lines.last().is_some_and(|l| l.width() > 0) {
        lines.push(Line::default());
    }
    lines.push(Line::from(b(title, BLUE)));
}

/// `t` cut to `w` chars (with `…`), padded to `w`.
fn fit(t: &str, w: usize) -> String {
    if t.chars().count() > w {
        let cut: String = t.chars().take(w.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        format!("{t:<w$}")
    }
}

/// A table: the `header` in [`FAINT`], then one line per row of colored cells. Columns
/// take their widest cell (at most [`COL_MAX`], except the `flex` one); when the table
/// is wider than `width`, the `flex` column gives way first, then the widest others.
fn table(
    header: &[&str],
    rows: &[Vec<(String, Color)>],
    width: u16,
    flex: usize,
) -> Vec<Line<'static>> {
    let n = header.len();
    let mut widths: Vec<usize> = (0..n)
        .map(|c| {
            let w = rows
                .iter()
                .filter_map(|r| r.get(c))
                .map(|(t, _)| t.chars().count())
                .chain(std::iter::once(header[c].chars().count()))
                .max()
                .unwrap_or(0);
            if c == flex { w } else { w.min(COL_MAX) }
        })
        .collect();
    let width = usize::from(width);
    let total = |w: &[usize]| w.iter().sum::<usize>() + COL_GAP * n.saturating_sub(1);
    let over = total(&widths).saturating_sub(width);
    if let Some(f) = widths.get_mut(flex) {
        *f = f.saturating_sub(over).max(COL_MIN.min(*f));
    }
    while total(&widths) > width {
        let Some((i, _)) = widths
            .iter()
            .enumerate()
            .filter(|&(_, &w)| w > COL_MIN)
            .max_by_key(|&(_, &w)| w)
        else {
            break;
        };
        widths[i] -= 1;
    }
    let line = |cells: Vec<(String, Color)>| {
        let mut spans = Vec::with_capacity(n * 2);
        for (c, ((t, color), &w)) in cells.into_iter().zip(&widths).enumerate() {
            if c > 0 {
                spans.push(Span::raw(" ".repeat(COL_GAP)));
            }
            // The last column is not padded: no trailing blanks.
            let text = if c + 1 == n {
                fit(&t, w).trim_end().to_string()
            } else {
                fit(&t, w)
            };
            spans.push(s(text, color));
        }
        Line::from(spans)
    };
    let mut lines = vec![line(
        header.iter().map(|h| (h.to_string(), FAINT)).collect(),
    )];
    lines.extend(rows.iter().cloned().map(line));
    lines
}

/// One line per volume: drive and label, the used share as a bar in its level's color,
/// the percent, then `Used`, `Free` and `Total` (Disks.ps1's columns).
fn volume_lines(volumes: &[Volume], width: u16) -> Vec<Line<'static>> {
    if volumes.is_empty() {
        return vec![dim_line("No fixed volumes")];
    }
    let label_w = volumes
        .iter()
        .map(|v| volume_label(&v.label).chars().count())
        .max()
        .unwrap_or(0);
    let sizes: Vec<[String; 3]> = volumes
        .iter()
        .map(|v| {
            [
                disk_text(v.total_bytes.saturating_sub(v.free_bytes)),
                disk_text(v.free_bytes),
                disk_text(v.total_bytes),
            ]
        })
        .collect();
    // Each size column as wide as its widest value, so the bars and sizes line up.
    let size_w: Vec<usize> = (0..3)
        .map(|c| {
            sizes
                .iter()
                .map(|z| z[c].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    const KEYS: [&str; 3] = ["Used", "Free", "Total"];
    let head_w = 4 + label_w + 2;
    let sizes_total: usize = KEYS
        .iter()
        .zip(&size_w)
        .map(|(k, w)| 2 + k.chars().count() + 1 + w)
        .sum();
    // `head`, the bar, ` 94%` (5) and the sizes.
    let fixed = head_w + 5 + sizes_total;
    let bar_w = u16::try_from(usize::from(width).saturating_sub(fixed))
        .unwrap_or(u16::MAX)
        .clamp(VOL_BAR_MIN, VOL_BAR_MAX);
    volumes
        .iter()
        .zip(sizes)
        .map(|(v, sizes)| {
            let level = v
                .used_pct
                .is_finite()
                .then(|| disk_level(v.used_pct.round()));
            let c = level.map_or(FAINT, level_color);
            let pct = if v.used_pct.is_finite() {
                format!("{:>4}%", v.used_pct.round())
            } else {
                "    —".to_string()
            };
            let head = format!(
                "{:<4}{:<w$}  ",
                v.drive,
                volume_label(&v.label),
                w = label_w
            );
            let mut spans = vec![s(head, FG)];
            spans.extend(bar(v.used_pct / 100.0, bar_w, c));
            spans.push(s(pct, c));
            for (i, ((k, t), w)) in KEYS.iter().zip(sizes).zip(&size_w).enumerate() {
                spans.push(s(format!("  {k} "), DIM));
                // The last value is not padded: no trailing blanks.
                let t = if i + 1 == KEYS.len() {
                    t
                } else {
                    format!("{t:<w$}")
                };
                spans.push(s(t, FG));
            }
            Line::from(spans)
        })
        .collect()
}

/// SysInfo.ps1's sections: identity, OS, CPU, RAM, GPUs, then the storage summary.
fn info_lines(i: &SystemInfo, width: u16) -> Vec<Line<'static>> {
    let headline = [
        ("Host".to_string(), i.hostname.clone()),
        ("Uptime".to_string(), uptime_text(i.os.uptime_s)),
    ];
    let machine = format!("{} {}", i.manufacturer, i.model);
    let mut rows = vec![
        row("Machine", machine.trim()),
        row("Serial number", i.serial_number.clone()),
        row("BIOS version", i.bios_version.clone()),
        gap(),
        row("OS", i.os.caption.clone()),
        row(
            "Version",
            format!("{}  (build {})", i.os.version, i.os.build),
        ),
        row("Architecture", i.os.architecture.clone()),
        row("Install date", i.os.install_date.as_deref().unwrap_or("—")),
        gap(),
        row("CPU", i.cpu.name.clone()),
        row(
            "Cores",
            format!(
                "{} physical / {} logical",
                i.cpu.cores, i.cpu.logical_processors
            ),
        ),
        row("Base speed", format!("{} MHz", i.cpu.base_mhz)),
        gap(),
        row("RAM", disk_text(i.ram.total_bytes)),
    ];
    for m in &i.ram.modules {
        let speed = m
            .speed_mhz
            .map_or_else(|| "?".to_string(), |s| s.to_string());
        rows.push(row(
            "Slot",
            format!(
                "{} @ {speed} MHz  ({})",
                disk_text(m.capacity_bytes),
                m.manufacturer
            ),
        ));
    }
    for g in &i.gpus {
        rows.push(gap());
        rows.push(row("GPU", g.name.clone()));
        rows.push(row(
            "VRAM",
            g.vram_bytes.map_or_else(|| "?".to_string(), disk_text),
        ));
        rows.push(row(
            "Driver",
            format!(
                "{}  ({})",
                g.driver_version,
                g.driver_date.as_deref().unwrap_or("—")
            ),
        ));
    }
    let mut lines = rows_lines(&headline, &rows, width);
    heading(&mut lines, "Storage");
    lines.extend(volume_lines(&i.volumes, width));
    lines
}

/// USB.ps1's devices: by class, then name. Every device listed is present and OK.
fn usb_lines(devices: &[UsbDevice], width: u16) -> Vec<Line<'static>> {
    if devices.is_empty() {
        return vec![dim_line("No USB devices detected.")];
    }
    let rows: Vec<Vec<(String, Color)>> = group_usb(devices)
        .into_iter()
        .flat_map(|(class, names)| {
            names
                .into_iter()
                .map(move |n| vec![(n, FG), (class.clone(), DIM), ("OK".to_string(), GREEN)])
        })
        .collect();
    let mut lines = table(&["NAME", "CLASS", "STATUS"], &rows, width, 0);
    lines.push(Line::default());
    lines.push(dim_line(format!("{} USB devices", devices.len())));
    lines
}

/// Disks.ps1: the physical disks (health in its color), then the volumes.
fn disks_lines(r: &DisksReport, width: u16) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(b("Physical disks", BLUE))];
    if r.physical.is_empty() {
        lines.push(dim_line("Could not enumerate physical disks."));
    } else {
        let rows: Vec<Vec<(String, Color)>> = r
            .physical
            .iter()
            .map(|d| {
                let health = health_level(&d.health).map_or(DIM, level_color);
                vec![
                    (d.model.clone(), FG),
                    (d.media_type.clone(), DIM),
                    (disk_text(d.size_bytes), FG),
                    (d.health.clone(), health),
                    (
                        d.temperature_c
                            .map_or_else(|| "—".to_string(), |t| format!("{t} C")),
                        DIM,
                    ),
                ]
            })
            .collect();
        lines.extend(table(
            &["MODEL", "TYPE", "SIZE", "HEALTH", "TEMP"],
            &rows,
            width,
            0,
        ));
    }
    heading(&mut lines, "Volumes");
    lines.extend(volume_lines(&r.volumes, width));
    lines
}

/// Monitors.ps1: each desktop screen, then the monitors' identity and best mode.
fn monitors_lines(r: &MonitorsReport, width: u16) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if r.screens.is_empty() {
        lines.push(dim_line("No screens reported."));
    }
    for sc in &r.screens {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        let mut title = vec![b(format!("Monitor {}", sc.index), BLUE)];
        if sc.primary {
            title.push(s("  primary", CYAN));
        }
        lines.push(Line::from(title));
        let hz = sc
            .refresh_hz
            .map(|h| format!(" @ {h} Hz"))
            .unwrap_or_default();
        let rows = [
            row("Device", sc.device_name.clone()),
            row("Resolution", format!("{} x {}{hz}", sc.width, sc.height)),
            row("Position", format!("X={}  Y={}", sc.x, sc.y)),
            row(
                "Work area",
                format!("{} x {}", sc.work_width, sc.work_height),
            ),
        ];
        lines.extend(rows_lines(&[], &rows, width));
    }
    heading(&mut lines, "Physical monitors");
    if r.physical.is_empty() {
        lines.push(dim_line("No monitor identity reported."));
    } else {
        let rows: Vec<Vec<(String, Color)>> = r
            .physical
            .iter()
            .map(|m| {
                let best = m.best_mode.map_or_else(
                    || "—".to_string(),
                    |b| format!("{} x {} @ {} Hz", b.width, b.height, b.refresh_hz),
                );
                vec![
                    (m.manufacturer.clone(), DIM),
                    (m.model.clone(), FG),
                    (m.serial.clone(), FG),
                    (best, FG),
                ]
            })
            .collect();
        lines.extend(table(
            &["MANUFACTURER", "MODEL", "SERIAL", "BEST MODE"],
            &rows,
            width,
            1,
        ));
    }
    lines
}

/// Battery.ps1: charge (bar and percent in its level), status, time left and health.
fn battery_lines(b: Option<&BatteryInfo>) -> Vec<Line<'static>> {
    let Some(b) = b else {
        return vec![dim_line("No battery (desktop PC)")];
    };
    let pct = f64::from(b.charge_pct);
    let mut rows = vec![
        (
            "Charge".to_string(),
            format!("{}%", b.charge_pct),
            Some(charge_level(pct)),
        ),
        row("Status", b.status.clone()),
        row(
            "Time",
            b.runtime_min.map_or_else(
                || "(calculating or plugged in)".to_string(),
                |m| format!("{}h {}m remaining", m / 60, m % 60),
            ),
        ),
    ];
    if let Some(h) = b.health_pct {
        let capacity = match (b.designed_capacity_mwh, b.full_charged_capacity_mwh) {
            (Some(d), Some(f)) => format!("  (designed: {d} mWh / current: {f} mWh)"),
            _ => String::new(),
        };
        rows.push((
            "Health".to_string(),
            format!("{h}%{capacity}"),
            Some(battery_health_level(h)),
        ));
    }
    let mut lines = rows_lines(&[], &rows, u16::MAX);
    // The charge bar goes between the label and the percent.
    if let Some(first) = lines.first_mut() {
        let c = level_color(charge_level(pct));
        let mut spans = bar(pct / 100.0, CHARGE_BAR, c);
        spans.push(Span::raw(" "));
        let at = 1.min(first.spans.len());
        first.spans.splice(at..at, spans);
    }
    lines.push(Line::default());
    lines.push(dim_line("Full report: powercfg /batteryreport"));
    lines
}

/// Startup.ps1's entries: name, command (cut to the width) and where it is registered.
fn startup_lines(entries: &[StartupEntry], width: u16) -> Vec<Line<'static>> {
    if entries.is_empty() {
        return vec![dim_line("No startup programs found.")];
    }
    let rows: Vec<Vec<(String, Color)>> = entries
        .iter()
        .map(|e| {
            vec![
                (e.name.clone(), FG),
                (e.command.clone(), DIM),
                (e.source.clone(), CYAN),
            ]
        })
        .collect();
    let mut lines = table(&["NAME", "COMMAND", "SOURCE"], &rows, width, 1);
    lines.push(Line::default());
    lines.push(dim_line(format!("{} startup entries", entries.len())));
    lines
}

/// The reports overlay's state: the selected report, each report's last run, and the
/// scroll of the one shown.
pub struct Reports {
    pub list: ListState,
    results: Vec<Task<ReportData>>,
    pub scroll: usize,
}

impl Default for Reports {
    fn default() -> Self {
        let mut list = ListState::default();
        list.select(Some(0));
        Reports {
            list,
            results: Report::ALL.iter().map(|_| Task::default()).collect(),
            scroll: 0,
        }
    }
}

impl Reports {
    fn selected(&self) -> usize {
        self.list.selected().unwrap_or(0).min(Report::ALL.len() - 1)
    }

    /// Shows `report` (from the top).
    pub fn select(&mut self, report: Report) {
        if let Some(i) = Report::ALL.iter().position(|&r| r == report) {
            self.list.select(Some(i));
            self.scroll = 0;
        }
    }

    /// Shows `data` as report `i`'s last run (the screen printer).
    #[cfg(test)]
    pub fn set_done(&mut self, i: usize, data: ReportData) {
        if let Some(t) = self.results.get_mut(i) {
            t.status = Status::Done(data);
        }
    }

    pub fn poll(&mut self) {
        for t in &mut self.results {
            t.poll();
        }
    }

    /// Applies a key; `true` to close the overlay (`Esc`).
    pub fn handle(&mut self, key: KeyEvent, runner: &Runner) -> bool {
        let len = Report::ALL.len();
        match key.code {
            KeyCode::Esc => return true,
            KeyCode::Up => self.list.select_prev(len),
            KeyCode::Down => self.list.select_next(len),
            KeyCode::Home => self.list.select_home(len),
            KeyCode::End => self.list.select_end(len),
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_add(10);
                return false;
            }
            KeyCode::PageUp => {
                self.scroll = self.scroll.saturating_sub(10);
                return false;
            }
            KeyCode::Enter => {
                let i = self.selected();
                if let Some(t) = self.results.get_mut(i)
                    && !t.is_running()
                {
                    let report = Report::ALL[i];
                    t.start(run(runner, move |_| report.run()));
                }
            }
            _ => return false,
        }
        self.scroll = 0;
        false
    }

    /// Draws the list and the selected report in `inner`; returns where the list rows
    /// went and how many, for clicks.
    pub fn render(&mut self, f: &mut Frame, inner: Rect) -> (Rect, usize) {
        let [list, _, body] = Layout::horizontal([
            Constraint::Length(LIST_W),
            Constraint::Length(2),
            Constraint::Fill(1),
        ])
        .areas(inner);
        let rows: Vec<Row> = Report::ALL
            .iter()
            .zip(&self.results)
            .map(|(r, t)| {
                let mark = match t.status {
                    Status::Idle => s(" ", DIM),
                    Status::Running { .. } => s("…", DIM),
                    Status::Done(_) => s("●", CYAN),
                    Status::Failed(_) => s("●", DIM),
                };
                Row::new(vec![Cell::from(mark), Cell::from(s(r.title(), FG))])
            })
            .collect();
        let mut ts = self.list.table_state();
        f.render_stateful_widget(
            Table::new(rows, [Constraint::Length(2), Constraint::Fill(1)])
                .row_highlight_style(Style::new().bg(SEL))
                .highlight_symbol(Span::styled("▌", Style::new().fg(CYAN))),
            list,
            &mut ts,
        );

        let report = Report::ALL[self.selected()];
        let lines = match &self.results[self.selected()].status {
            Status::Idle => vec![Line::from(vec![
                s("Press ", DIM),
                s("⏎", CYAN),
                s(format!(" to read {}", report.title().to_lowercase()), DIM),
            ])],
            Status::Running { .. } => vec![dim_line(format!(
                "Reading {}…",
                report.title().to_lowercase()
            ))],
            Status::Failed(e) => vec![dim_line(e.clone())],
            Status::Done(r) => report_lines(r, body.width),
        };
        // Keep at least one screen of text.
        let max = lines.len().saturating_sub(usize::from(body.height));
        self.scroll = self.scroll.min(max);
        let scroll = u16::try_from(self.scroll).unwrap_or(u16::MAX);
        f.render_widget(Paragraph::new(lines).scroll((scroll, 0)), body);
        (list, Report::ALL.len())
    }
}
