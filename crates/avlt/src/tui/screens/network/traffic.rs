//! Traffic: the RX/TX graph of the selected adapter, last two minutes.
//!
//! The default adapter's graph is the shared feed's (it runs whatever tab is visible);
//! any other adapter gets a [`TrafficMeter`] of its own while the pane shows it.

use std::time::Duration;

use avlt_core::net::format::format_bps;
use avlt_core::net::model::{Adapter, SpeedSample};
use avlt_platform::net::TrafficMeter;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Style;
use ratatui::symbols::Marker;
use ratatui::text::Line;
use ratatui::widgets::{Axis, Chart, Dataset, GraphType, Paragraph};

use crate::jobs::{Job, LiveMsg, Runner};
use crate::tui::feeds::{Feeds, Slot, TRAFFIC_HISTORY, apply_traffic, sample_every};
use crate::tui::screens::{b, dim_line, s, slot_line};
use crate::tui::theme::{CYAN, DIM, FAINT, FG, GREEN, MAGENTA};
use crate::tui::widgets::{History, panel};

/// A meter on an adapter other than the default.
struct OwnTraffic {
    name: String,
    /// Dropping it cancels the meter.
    job: Job<LiveMsg<SpeedSample>>,
    rx: History,
    tx: History,
    last: Option<SpeedSample>,
    error: Option<String>,
}

/// The pane's own meter, if one runs.
#[derive(Default)]
pub struct TrafficPane {
    own: Option<OwnTraffic>,
}

impl TrafficPane {
    /// The adapter the own meter measures.
    pub fn running_for(&self) -> Option<&str> {
        self.own.as_ref().map(|o| o.name.as_str())
    }

    /// Starts a meter on `adapter` (replacing any other), sampling every second.
    pub fn start(&mut self, adapter: Adapter, runner: &Runner) {
        let name = adapter.name.clone();
        let job = sample_every(
            runner,
            Duration::from_secs(1),
            move || TrafficMeter::new(adapter.clone()),
            TrafficMeter::sample,
        );
        self.own = Some(OwnTraffic {
            name,
            job,
            rx: History::new(TRAFFIC_HISTORY),
            tx: History::new(TRAFFIC_HISTORY),
            last: None,
            error: None,
        });
    }

    /// Cancels the own meter (its history goes with it).
    pub fn stop(&mut self) {
        self.own = None;
    }

    pub fn poll(&mut self) {
        let Some(o) = &mut self.own else {
            return;
        };
        for m in o.job.drain() {
            let r = match m {
                LiveMsg::Sample(s) => Ok(s),
                LiveMsg::Failed(e) => Err(e),
            };
            o.error = r.as_ref().err().cloned();
            apply_traffic(&mut o.last, &mut o.rx, &mut o.tx, r);
        }
    }

    /// What the pane draws for adapter `name` from the own meter.
    pub fn source(&self, name: &str) -> Source<'_> {
        match &self.own {
            Some(o) if o.name == name => Source {
                rx: Some(&o.rx),
                tx: Some(&o.tx),
                last: o.last.as_ref(),
                error: o.error.as_deref(),
            },
            _ => Source::none(),
        }
    }
}

/// The graph's data: histories in bit/s, the last sample and the last error.
pub struct Source<'a> {
    rx: Option<&'a History>,
    tx: Option<&'a History>,
    last: Option<&'a SpeedSample>,
    error: Option<&'a str>,
}

impl<'a> Source<'a> {
    /// The shared feed (the default adapter).
    pub fn feeds(feeds: &'a Feeds) -> Source<'a> {
        Source {
            rx: Some(&feeds.rx_hist),
            tx: Some(&feeds.tx_hist),
            last: feeds.traffic.as_ref(),
            error: None,
        }
    }

    /// Nothing measured yet.
    pub fn none() -> Source<'a> {
        Source {
            rx: None,
            tx: None,
            last: None,
            error: None,
        }
    }
}

/// A rate in bit/s as `48.20 Mbps`.
fn rate(bits_per_s: f64) -> String {
    format_bps(bits_per_s / 8.0).trim().to_string()
}

pub fn render(
    f: &mut Frame,
    area: Rect,
    adapters: &Slot<Vec<Adapter>>,
    name: Option<&str>,
    src: &Source<'_>,
    marker: Marker,
) {
    let title = name.map_or_else(|| "TRAFFIC".to_string(), |n| format!("TRAFFIC · {n}"));
    let blk = panel(&title, CYAN, Some("last 2 min"));
    let inner = blk.inner(area).inner(Margin::new(1, 0));
    f.render_widget(blk, area);
    let (Some(rx), Some(tx)) = (src.rx, src.tx) else {
        let line = slot_line(adapters).unwrap_or_else(|| match name {
            Some(_) => dim_line("Measuring…"),
            None => dim_line("No adapter selected"),
        });
        return f.render_widget(Paragraph::new(line), inner);
    };
    let [head, _, graph] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
    ])
    .areas(inner);
    let now = |v: Option<f64>| v.map_or_else(|| "—".to_string(), rate);
    let mut spans = vec![
        b("▼ RX ", GREEN),
        s(now(src.last.map(|t| t.down_bps)), FG),
        s("    ", FG),
        b("▲ TX ", MAGENTA),
        s(now(src.last.map(|t| t.up_bps)), FG),
        s(
            format!("    peak {} / {}", rate(rx.max()), rate(tx.max())),
            DIM,
        ),
    ];
    if let Some(e) = src.error {
        spans.push(s(format!("    {e}"), DIM));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), head);
    if rx.last().is_none() {
        let line = dim_line(src.error.unwrap_or("Measuring…"));
        return f.render_widget(Paragraph::new(line), graph);
    }
    let mbps = |h: &History| -> Vec<(f64, f64)> {
        h.points().into_iter().map(|(x, y)| (x, y / 1e6)).collect()
    };
    let (rx_p, tx_p) = (mbps(rx), mbps(tx));
    let top = (rx.max().max(tx.max()) / 1e6 * 1.2).max(1.0).ceil();
    let chart = Chart::new(vec![
        Dataset::default()
            .name("RX")
            .marker(marker)
            .graph_type(GraphType::Line)
            .style(Style::new().fg(GREEN))
            .data(&rx_p),
        Dataset::default()
            .name("TX")
            .marker(marker)
            .graph_type(GraphType::Line)
            .style(Style::new().fg(MAGENTA))
            .data(&tx_p),
    ])
    .x_axis(
        Axis::default()
            .bounds([0.0, (TRAFFIC_HISTORY - 1) as f64])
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
    .legend_position(None);
    f.render_widget(chart, graph);
}
