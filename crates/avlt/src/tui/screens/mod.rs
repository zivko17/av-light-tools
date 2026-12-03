//! The screens of the tabs that are built, and the drawing helpers they share.

pub mod audio;
pub mod display_mode;
pub mod edid;
pub mod home;
pub mod network;
pub mod scan;
pub mod services;
pub mod settings;
pub mod system;
pub mod tools;
pub mod video;

#[cfg(test)]
pub(crate) mod sample;

use avlt_core::net::format::latency_level;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Block;

use super::feeds::Slot;
use super::theme::{BG, CYAN, DIM, RED, level_color};

/// `t` in `c`.
pub fn s(t: impl Into<String>, c: Color) -> Span<'static> {
    Span::styled(t.into(), Style::new().fg(c))
}

/// `t` in `c`, bold.
pub fn b(t: impl Into<String>, c: Color) -> Span<'static> {
    Span::styled(t.into(), Style::new().fg(c).bold())
}

/// A label (dim, padded to `width`) and its value.
pub fn kv(k: &str, width: usize, v: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![s(format!("{k:<width$}"), DIM)];
    spans.extend(v);
    Line::from(spans)
}

/// The line a feed shows while it has no value: `…` while loading, the error in
/// [`DIM`] when it failed; `None` once ready.
pub fn slot_line<T>(slot: &Slot<T>) -> Option<Line<'static>> {
    match slot {
        Slot::Loading => Some(Line::from(s("…", DIM))),
        Slot::Failed(e) => Some(Line::from(s(e.clone(), DIM))),
        Slot::Ready(_) => None,
    }
}

/// A key as a small badge (` p `) in the screen's color.
pub fn key_badge(k: &str, bg: Color) -> Span<'static> {
    Span::styled(format!(" {k} "), Style::new().fg(BG).bg(bg).bold())
}

/// A latency and its color: the level of a reply; a missing reply (timeout) is a red
/// `—` and never goes through `latency_level` (NaN would read as good).
pub fn latency_span(ms: Option<f64>) -> (String, Color) {
    match ms {
        Some(ms) if ms.is_finite() => (scan::ms_text(ms), level_color(latency_level(ms))),
        _ => ("—".to_string(), RED),
    }
}

/// The panel border in [`CYAN`] when it has the focus.
pub fn focused(block: Block<'static>, focus: bool) -> Block<'static> {
    if focus {
        block.border_style(Style::new().fg(CYAN))
    } else {
        block
    }
}

/// A rate in bit/s (as [`avlt_core::net::model::SpeedSample`] carries it): `48.2 Mb/s`,
/// `320 kb/s`. Home and Network both print traffic with it.
pub fn rate_text(bits_per_s: f64) -> String {
    let bits = bits_per_s;
    if bits >= 1e9 {
        format!("{:.2} Gb/s", bits / 1e9)
    } else if bits >= 1e6 {
        format!("{:.1} Mb/s", bits / 1e6)
    } else if bits >= 1e3 {
        format!("{:.0} kb/s", bits / 1e3)
    } else {
        format!("{bits:.0} b/s")
    }
}

/// `text` dimmed, for empty states.
pub fn dim_line(text: impl Into<String>) -> Line<'static> {
    Line::from(s(text, DIM))
}
