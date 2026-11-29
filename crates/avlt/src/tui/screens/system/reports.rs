//! `i`: the system reports (`sys info`, `usb`, `disks`, `monitors`, `battery`,
//! `startup`) in one generic view: any report's JSON as headings, label/value pairs and
//! tables. Phase 2 replaces it with a view per report.

use avlt_core::sys::format::uptime_text;
use avlt_core::{Error, Result};
use avlt_platform::sys as psys;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table};
use serde_json::Value;

use super::run;
use super::view::size_text;
use crate::jobs::{Runner, Status, Task};
use crate::tui::screens::{b, dim_line, kv, s};
use crate::tui::theme::{BLUE, CYAN, DIM, FAINT, FG, SEL};
use crate::tui::widgets::ListState;

/// Widest a table column gets before its cells are cut.
const COL_MAX: usize = 40;
/// Width of the labels of label/value lines.
const LABEL_W: usize = 22;
/// Width of the report list on the left.
const LIST_W: u16 = 22;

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

    /// Reads the report (blocking: WMI, registry) and lays it out.
    fn run(self) -> Result<Vec<ReportLine>> {
        let json = |r: std::result::Result<Value, serde_json::Error>| {
            r.map_err(|e| Error::Other(e.to_string()))
        };
        let v = match self {
            Report::Info => json(serde_json::to_value(psys::info()?))?,
            Report::Usb => json(serde_json::to_value(psys::usb_devices()?))?,
            Report::Disks => json(serde_json::to_value(psys::disks()?))?,
            Report::Monitors => json(serde_json::to_value(psys::monitors()?))?,
            Report::Battery => match psys::battery()? {
                Some(b) => json(serde_json::to_value(b))?,
                None => return Ok(vec![ReportLine::Note("No battery (desktop)".into())]),
            },
            Report::Startup => json(serde_json::to_value(psys::startup_entries()?))?,
        };
        Ok(report_lines(&v))
    }
}

/// One line (or block) of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportLine {
    /// A section (a nested object or list).
    Heading(String),
    /// A label and its value.
    Pair(String, String),
    /// A list of objects: one column per key of the first.
    Table {
        header: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// A remark in place of values.
    Note(String),
}

/// Unit suffixes of the models' field names; the value text carries the unit instead.
const UNITS: [&str; 8] = ["_bytes", "_pct", "_mhz", "_mwh", "_min", "_hz", "_c", "_s"];

/// `serial_number` → `Serial number`, `os` → `OS`, `total_bytes` → `Total`.
fn label(key: &str) -> String {
    let key = UNITS
        .iter()
        .find_map(|u| key.strip_suffix(u).filter(|k| !k.is_empty()))
        .unwrap_or(key);
    let words: Vec<String> = key
        .split('_')
        .filter(|w| !w.is_empty())
        .enumerate()
        .map(|(i, w)| match w {
            "os" => "OS".into(),
            "cpu" => "CPU".into(),
            "ram" => "RAM".into(),
            "gpu" => "GPU".into(),
            "gpus" => "GPUs".into(),
            "vram" => "VRAM".into(),
            "bios" => "BIOS".into(),
            "usb" => "USB".into(),
            "id" => "ID".into(),
            "pnp" => "PnP".into(),
            w if i == 0 => {
                let mut c = w.chars();
                c.next()
                    .map(|f| f.to_uppercase().chain(c).collect())
                    .unwrap_or_default()
            }
            w => w.to_string(),
        })
        .collect();
    words.join(" ")
}

/// A scalar (or a list of scalars) as text, with the unit its key names.
fn value_text(key: &str, v: &Value) -> String {
    match v {
        Value::Null => "—".into(),
        Value::Bool(true) => "yes".into(),
        Value::Bool(false) => "no".into(),
        Value::String(t) => t.clone(),
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(f64::NAN);
            match n.as_u64() {
                Some(u) if key.ends_with("_bytes") => size_text(u),
                Some(u) if key == "uptime_s" => uptime_text(u),
                _ if key.ends_with("_pct") && f.is_finite() => format!("{f:.0} %"),
                _ if key.ends_with("_mhz") => format!("{n} MHz"),
                _ if key.ends_with("_mwh") => format!("{n} mWh"),
                _ if key.ends_with("_min") => format!("{n} min"),
                _ if key.ends_with("_hz") => format!("{n} Hz"),
                _ if key.ends_with("_c") => format!("{n} °C"),
                _ => n.to_string(),
            }
        }
        Value::Array(items) if items.iter().all(is_scalar) => items
            .iter()
            .map(|x| value_text(key, x))
            .collect::<Vec<_>>()
            .join(", "),
        // A nested value in a table cell: its fields on one line.
        Value::Array(_) | Value::Object(_) => match v {
            Value::Object(m) => m
                .iter()
                .map(|(k, x)| format!("{} {}", label(k), value_text(k, x)))
                .collect::<Vec<_>>()
                .join(", "),
            _ => format!("{} items", v.as_array().map_or(0, Vec::len)),
        },
    }
}

fn is_scalar(v: &Value) -> bool {
    !matches!(v, Value::Array(_) | Value::Object(_))
}

/// A value shown on one line: a scalar or a list of scalars.
fn is_flat(v: &Value) -> bool {
    match v {
        Value::Array(items) => !items.is_empty() && items.iter().all(is_scalar),
        v => is_scalar(v),
    }
}

/// Lays out a report's JSON: an object's flat fields as pairs (in order), then its nested
/// objects and lists under headings; a list of objects as a table.
pub fn report_lines(v: &Value) -> Vec<ReportLine> {
    let mut out = Vec::new();
    push(None, v, &mut out);
    if out.is_empty() {
        out.push(ReportLine::Note("Nothing to report".into()));
    }
    out
}

fn push(key: Option<&str>, v: &Value, out: &mut Vec<ReportLine>) {
    match v {
        Value::Object(map) => {
            if let Some(k) = key {
                out.push(ReportLine::Heading(label(k)));
            }
            for (k, x) in map.iter().filter(|(_, x)| is_flat(x)) {
                out.push(ReportLine::Pair(label(k), value_text(k, x)));
            }
            for (k, x) in map.iter().filter(|(_, x)| !is_flat(x)) {
                push(Some(k), x, out);
            }
        }
        Value::Array(items) => {
            if let Some(k) = key {
                out.push(ReportLine::Heading(label(k)));
            }
            if items.is_empty() {
                out.push(ReportLine::Note("None".into()));
            } else if let Some(Value::Object(first)) = items.first()
                && items.iter().all(Value::is_object)
            {
                let keys: Vec<&String> = first.keys().collect();
                out.push(ReportLine::Table {
                    header: keys.iter().map(|k| label(k).to_uppercase()).collect(),
                    rows: items
                        .iter()
                        .map(|item| {
                            keys.iter()
                                .map(|k| {
                                    item.get(k.as_str())
                                        .map_or_else(String::new, |x| value_text(k, x))
                                })
                                .collect()
                        })
                        .collect(),
                });
            } else {
                for item in items {
                    push(None, item, out);
                }
            }
        }
        Value::Null if key.is_none() => {}
        v => out.push(ReportLine::Pair(
            key.map(label).unwrap_or_default(),
            value_text(key.unwrap_or(""), v),
        )),
    }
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

/// The report as lines for a `Paragraph`.
fn to_lines(report: &[ReportLine]) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for item in report {
        match item {
            ReportLine::Heading(h) => {
                if !lines.is_empty() {
                    lines.push(Line::default());
                }
                lines.push(Line::from(b(h.clone(), BLUE)));
            }
            ReportLine::Pair(k, v) => {
                lines.push(kv(&fit(k, LABEL_W - 1), LABEL_W, vec![s(v.clone(), FG)]))
            }
            ReportLine::Note(t) => lines.push(dim_line(t.clone())),
            ReportLine::Table { header, rows } => {
                let widths: Vec<usize> = (0..header.len())
                    .map(|c| {
                        rows.iter()
                            .filter_map(|r| r.get(c))
                            .chain(std::iter::once(&header[c]))
                            .map(|t| t.chars().count())
                            .max()
                            .unwrap_or(0)
                            .min(COL_MAX)
                    })
                    .collect();
                let row = |cells: &[String], c| {
                    let text: Vec<String> =
                        cells.iter().zip(&widths).map(|(t, &w)| fit(t, w)).collect();
                    Line::from(s(text.join("  "), c))
                };
                lines.push(row(header, FAINT));
                for r in rows {
                    lines.push(row(r, FG));
                }
            }
        }
    }
    lines
}

/// The reports overlay's state: the selected report, each report's last run, and the
/// scroll of the one shown.
pub struct Reports {
    pub list: ListState,
    results: Vec<Task<Vec<ReportLine>>>,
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
            Status::Done(r) => to_lines(r),
        };
        // Keep at least one screen of text.
        let max = lines.len().saturating_sub(usize::from(body.height));
        self.scroll = self.scroll.min(max);
        let scroll = u16::try_from(self.scroll).unwrap_or(u16::MAX);
        f.render_widget(Paragraph::new(lines).scroll((scroll, 0)), body);
        (list, Report::ALL.len())
    }
}
