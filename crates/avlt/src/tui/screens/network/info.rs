//! Info: what `avlt net info` prints for the selected adapter.

use avlt_core::net::format::{LinkClass, format_link_speed, link_class};
use avlt_core::net::model::{Adapter, AdapterKind};
use avlt_core::sys::format::Level;
use ratatui::Frame;
use ratatui::layout::{Margin, Rect};
use ratatui::widgets::Paragraph;

use crate::tui::feeds::{Feeds, Slot};
use crate::tui::screens::{dim_line, slot_line};
use crate::tui::theme::CYAN;
use crate::tui::widgets::{panel, render_rows};

/// `a, b` or `empty` when there are none.
fn join<T: ToString>(items: &[T], empty: &str) -> String {
    if items.is_empty() {
        return empty.to_string();
    }
    items
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The traffic light of a link speed: 1 Gbps and up good, 100 Mbps and up look.
fn link_level(bps: u64) -> Level {
    match link_class(bps) {
        LinkClass::Fast => Level::Good,
        LinkClass::Medium => Level::Warn,
        LinkClass::Slow => Level::Bad,
    }
}

/// The adapter's card: address and speed as the headline, then the rows. The public IP
/// is the feeds' (it leaves through the default route, whatever adapter is selected).
pub fn render(
    f: &mut Frame,
    area: Rect,
    adapters: &Slot<Vec<Adapter>>,
    adapter: Option<&Adapter>,
    default: bool,
    feeds: &Feeds,
) {
    let title = adapter.map_or_else(|| "INFO".to_string(), |a| format!("INFO · {}", a.name));
    let hint = default.then_some("default route");
    let blk = panel(&title, CYAN, hint);
    let inner = blk.inner(area).inner(Margin::new(1, 0));
    f.render_widget(blk, area);
    let Some(a) = adapter else {
        let line = slot_line(adapters).unwrap_or_else(|| dim_line("No adapter selected"));
        return f.render_widget(Paragraph::new(line), inner);
    };
    let ip = a.primary_ipv4().map_or_else(
        || "no IPv4".to_string(),
        |c| format!("{}/{}", c.address, c.prefix),
    );
    let speed = a
        .link_speed_bps
        .map_or_else(|| "unknown".to_string(), format_link_speed);
    let headline = vec![("IP".to_string(), ip), ("Link".to_string(), speed.clone())];

    let row = |k: &str, v: String, l: Option<Level>| (k.to_string(), v, l);
    let kind = match a.kind {
        AdapterKind::Ethernet => "Ethernet",
        AdapterKind::Wifi => "Wi-Fi",
        AdapterKind::Loopback => "Loopback",
        AdapterKind::Other => "Other",
    };
    let (status, status_level) = if a.up {
        ("Up", Level::Good)
    } else {
        ("Down", Level::Bad)
    };
    let public = match &feeds.public_ip {
        Slot::Ready(Some(ip)) if default => (ip.clone(), None),
        Slot::Ready(Some(ip)) => (format!("{ip} (through the default route)"), None),
        Slot::Ready(None) => ("(unavailable)".to_string(), Some(Level::Bad)),
        Slot::Loading => ("…".to_string(), None),
        Slot::Failed(e) => (e.clone(), Some(Level::Bad)),
    };
    let addresses: Vec<String> = a
        .ipv4
        .iter()
        .map(|c| format!("{}/{}", c.address, c.prefix))
        .collect();
    let rows = vec![
        row("Description", a.description.clone(), None),
        row("Status", format!("{status} · {kind}"), Some(status_level)),
        row("IPv4", join(&addresses, "(none)"), None),
        row("Gateway", join(&a.gateways, "(none)"), None),
        row("DNS", join(&a.dns, "(automatic)"), None),
        row(
            "Mode",
            if a.dhcp { "DHCP" } else { "Manual" }.to_string(),
            None,
        ),
        row(
            "MAC",
            a.mac.clone().unwrap_or_else(|| "—".to_string()),
            None,
        ),
        row("Link speed", speed, a.link_speed_bps.map(link_level)),
        row("Public IP", public.0, public.1),
        row(
            "Interface",
            format!("index {} · metric {}", a.index, a.metric),
            None,
        ),
    ];
    render_rows(f, inner, &headline, &rows);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_levels() {
        assert_eq!(link_level(2_500_000_000), Level::Good);
        assert_eq!(link_level(100_000_000), Level::Warn);
        assert_eq!(link_level(10_000_000), Level::Bad);
    }
}
