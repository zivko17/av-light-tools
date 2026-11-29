//! Speed test: the Ookla Speedtest CLI (`net speedtest`), about 30 s. `Enter` starts
//! it, `Esc` stops it (the program is killed). It keeps running on other panes and tabs,
//! and counts as busy, so quitting asks first.

use std::time::Instant;

use avlt_core::sys::format::Level;
use avlt_core::{Error, Result};
use avlt_platform::net as pnet;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use serde_json::Value;

use crate::jobs::{Runner, Status, Task};
use crate::tui::app::Notice;
use crate::tui::screens::system::{finished, run};
use crate::tui::screens::{dim_line, s};
use crate::tui::theme::{AMBER, CYAN, FG, RED};
use crate::tui::widgets::{bar, panel, render_rows};

/// How long a test takes, roughly (for the bar).
const ABOUT_S: f64 = 30.0;

/// A finished run: the CLI's JSON, or the CLI is not installed (with the install hint).
#[derive(Debug, Clone, PartialEq)]
pub enum SpeedOutcome {
    Done(Value),
    Missing(String),
}

/// What `pnet::speedtest` returned, as the pane shows it: a missing CLI is a result of
/// its own (the install command), any other error stays an error.
pub fn outcome(r: Result<Value>) -> Result<SpeedOutcome> {
    match r {
        Ok(v) => Ok(SpeedOutcome::Done(v)),
        Err(Error::MissingTool { hint, .. }) => Ok(SpeedOutcome::Missing(hint)),
        Err(e) => Err(e),
    }
}

/// `bandwidth` (bytes/s) of `key` in Mbit/s.
fn mbps(v: &Value, key: &str) -> Option<f64> {
    v[key]["bandwidth"].as_f64().map(|b| b * 8.0 / 1e6)
}

/// The headline (download, upload) and the rows (ping, server, ISP, ...) of a result.
#[allow(clippy::type_complexity)]
pub fn result_view(v: &Value) -> (Vec<(String, String)>, Vec<(String, String, Option<Level>)>) {
    let mut headline = Vec::new();
    for (name, key) in [("Download", "download"), ("Upload", "upload")] {
        if let Some(m) = mbps(v, key) {
            headline.push((name.to_string(), format!("{m:.1} Mbps")));
        }
    }
    let text = |x: &Value| x.as_str().map(str::to_string);
    let mut rows = Vec::new();
    if let Some(ms) = v["ping"]["latency"].as_f64() {
        rows.push(("Ping".to_string(), format!("{ms:.1} ms"), None));
    }
    if let Some(ms) = v["ping"]["jitter"].as_f64() {
        rows.push(("Jitter".to_string(), format!("{ms:.1} ms"), None));
    }
    if let Some(p) = v["packetLoss"].as_f64() {
        let level = if p > 0.0 { Level::Warn } else { Level::Good };
        rows.push(("Packet loss".to_string(), format!("{p:.1} %"), Some(level)));
    }
    let server = match (text(&v["server"]["name"]), text(&v["server"]["location"])) {
        (Some(n), Some(l)) => Some(format!("{n} · {l}")),
        (n, l) => n.or(l),
    };
    if let Some(sv) = server {
        rows.push(("Server".to_string(), sv, None));
    }
    if let Some(isp) = text(&v["isp"]) {
        rows.push(("ISP".to_string(), isp, None));
    }
    if let Some(url) = text(&v["result"]["url"]) {
        rows.push(("Result".to_string(), url, None));
    }
    (headline, rows)
}

#[derive(Default)]
pub struct SpeedPane {
    pub task: Task<SpeedOutcome>,
    started: Option<Instant>,
}

impl SpeedPane {
    pub fn running(&self) -> bool {
        self.task.is_running()
    }

    /// The notice of a run that just finished (it may be on another tab by then).
    pub fn poll(&mut self) -> Option<Notice> {
        let r = finished(&mut self.task)?;
        let (text, level) = match r {
            Ok(SpeedOutcome::Done(v)) => {
                let (headline, _) = result_view(&v);
                let parts: Vec<String> = headline.iter().map(|(k, v)| format!("{k} {v}")).collect();
                (format!("Speed test: {}", parts.join(" · ")), Level::Good)
            }
            Ok(SpeedOutcome::Missing(hint)) => {
                (format!("Speedtest CLI not found: {hint}"), Level::Warn)
            }
            Err(e) => (format!("Speed test failed: {e}"), Level::Bad),
        };
        Some(Notice {
            text,
            level: Some(level),
        })
    }

    /// A key; `true` when the pane used it.
    pub fn handle(&mut self, key: KeyEvent, runner: &Runner) -> bool {
        match key.code {
            KeyCode::Enter => {
                if !self.task.is_running() {
                    self.started = Some(Instant::now());
                    self.task
                        .start(run(runner, |tx| outcome(pnet::speedtest(tx.cancel_flag()))));
                }
                true
            }
            KeyCode::Esc if self.task.is_running() => {
                self.task.cancel();
                true
            }
            _ => false,
        }
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let blk = panel("SPEED TEST", CYAN, Some("Ookla Speedtest CLI"));
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        let [hint, _, body] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        let what = if self.task.is_running() {
            "Esc stop"
        } else {
            "Enter run the test (about 30 s, uses the internet connection)"
        };
        f.render_widget(Paragraph::new(dim_line(what)), hint);
        match &self.task.status {
            Status::Idle => {}
            Status::Running { .. } => {
                let secs = self.started.map_or(0.0, |t| t.elapsed().as_secs_f64());
                let ratio = (secs / ABOUT_S).min(0.97);
                let mut spans = bar(ratio, body.width.min(40), CYAN);
                spans.push(s(format!("  Running… (about 30 s)  {secs:.0} s"), FG));
                f.render_widget(Paragraph::new(Line::from(spans)), body);
            }
            Status::Failed(e) => {
                f.render_widget(Paragraph::new(Line::from(s(e.clone(), RED))), body);
            }
            Status::Done(SpeedOutcome::Missing(hint)) => {
                let lines = vec![
                    Line::from(s("The Ookla Speedtest CLI is not installed.", AMBER)),
                    Line::default(),
                    Line::from(vec![s("Install it with:  ", FG), s(hint.clone(), CYAN)]),
                ];
                f.render_widget(Paragraph::new(lines), body);
            }
            Status::Done(SpeedOutcome::Done(v)) => {
                let (headline, rows) = result_view(v);
                render_rows(f, body, &headline, &rows);
            }
        }
    }
}
