//! Tab 3: the subnet scan, with live rows, a filter, sorting, the selected host's detail
//! and its actions (continuous ping, port scan, open the web page, copy).

mod state;
mod view;

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use avlt_core::net::COMMON_PORTS;
use avlt_core::net::target::parse_scan_target;
use avlt_core::sys::format::Level;
use avlt_platform::net as pnet;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

pub use state::{HostRow, ScanState};
pub use view::{empty_text, host_header, host_row, host_widths, ms_text};

use crate::jobs::{Job, Runner};
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::palette::{Action, Entry, Target};
use crate::tui::screen::Screen;
use crate::tui::widgets::{InputOutcome, ListState, TextInput};

#[cfg(test)]
pub(crate) use state::tests as state_tests;

/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;
/// How often the selected host is pinged.
const PING_EVERY: Duration = Duration::from_secs(1);
/// How long a selection must stay before its ping starts (no burst while scrolling).
pub const PING_SETTLE: Duration = Duration::from_millis(500);

/// Table order (`o` rotates).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Ip,
    Name,
    Vendor,
    Latency,
}

impl SortKey {
    fn next(self) -> SortKey {
        match self {
            SortKey::Ip => SortKey::Name,
            SortKey::Name => SortKey::Vendor,
            SortKey::Vendor => SortKey::Latency,
            SortKey::Latency => SortKey::Ip,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SortKey::Ip => "IP",
            SortKey::Name => "name",
            SortKey::Vendor => "vendor",
            SortKey::Latency => "latency",
        }
    }
}

/// A job about one host, tied to the scan it came from.
struct HostJob<M> {
    ip: Ipv4Addr,
    generation: u64,
    job: Job<M>,
}

/// Starts a scan, or says why it cannot (shared by Home and Scan).
pub fn start_scan(state: &mut ScanState, cx: &mut Cx) {
    if state.target.is_none() {
        // Still reading the adapter: a plain message, not a warning.
        let level = (!state.adapter_loading).then_some(Level::Warn);
        cx.notice = Some(Notice {
            text: state.no_target_text().into(),
            level,
        });
        return;
    }
    state.start(cx.runner);
}

/// The Scan screen's own state; the scan itself is the app's [`ScanState`].
#[derive(Default)]
pub struct ScanScreen {
    filter: TextInput,
    filtering: bool,
    range: TextInput,
    editing_range: bool,
    /// Why the typed range is not valid.
    range_error: Option<String>,
    sort: SortKey,
    list: ListState,
    /// The selected host, kept while rows arrive or the order changes.
    selected: Option<Ipv4Addr>,
    ping: Option<HostJob<Option<f64>>>,
    /// `p` paused the selected host's ping (until `p` again or another host).
    paused: bool,
    /// When the selected host was selected: its ping starts [`PING_SETTLE`] later.
    selected_at: Option<Instant>,
    ports: Option<HostJob<Vec<u16>>>,
    /// Where the table rows were drawn (below the header), for clicks.
    table_body: Rect,
}

impl Screen for ScanScreen {
    fn palette_entries(&self) -> Vec<Entry> {
        vec![Entry {
            group: "scan",
            title: "Scan subnet".into(),
            detail: "Ping sweep of the adapter's /24 (tab 3)".into(),
            target: Target::Action(Action::Scan),
        }]
    }

    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        &[
            ("↑↓", "move"),
            ("/", "filter"),
            ("o", "sort"),
            ("s", "scan"),
            ("R", "range"),
            ("p", "pause ping"),
            ("t", "ports"),
            ("w", "web"),
            ("c/C", "copy IP/MAC"),
        ]
    }

    fn text_focus(&self) -> bool {
        self.filtering || self.editing_range
    }

    fn busy(&self) -> bool {
        self.ports.is_some()
    }
}

/// Whether `row` contains `needle` (lowercase) in any column.
fn matches(row: &HostRow, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = &row.host;
    let latency = row.latency().map(ms_text).unwrap_or_default();
    let ports = view::services_text(row);
    [
        h.ip.to_string(),
        h.hostname.clone().unwrap_or_default(),
        h.mac.clone().unwrap_or_default(),
        h.vendor.clone().unwrap_or_default(),
        latency,
        ports,
    ]
    .iter()
    .any(|c| c.to_lowercase().contains(needle))
}

impl ScanScreen {
    /// Row indices after the filter and the sort.
    pub fn visible(&self, state: &ScanState) -> Vec<usize> {
        let needle = self.filter.value().trim().to_lowercase();
        let mut idx: Vec<usize> = (0..state.rows.len())
            .filter(|&i| matches(&state.rows[i], &needle))
            .collect();
        let text = |o: &Option<String>| o.as_deref().unwrap_or("").to_lowercase();
        // Stable: ties stay in address order; empty names and timeouts go last.
        match self.sort {
            SortKey::Ip => {}
            SortKey::Name => idx.sort_by_key(|&i| {
                let n = text(&state.rows[i].host.hostname);
                (n.is_empty(), n)
            }),
            SortKey::Vendor => idx.sort_by_key(|&i| {
                let v = text(&state.rows[i].host.vendor);
                (v.is_empty(), v)
            }),
            SortKey::Latency => idx.sort_by(|&a, &b| {
                let key = |i: usize| state.rows[i].latency().unwrap_or(f64::INFINITY);
                key(a).total_cmp(&key(b))
            }),
        }
        idx
    }

    /// The selected host's address.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn selected_ip(&self, state: &ScanState) -> Option<Ipv4Addr> {
        let visible = self.visible(state);
        let i = *visible.get(self.list.selected()?)?;
        state.rows.get(i).map(|r| r.host.ip)
    }

    /// Keeps the selection on the same host while rows come and go (else clamps it),
    /// and stops the per-host jobs when the selected host changes.
    fn sync(&mut self, state: &mut ScanState) -> Vec<usize> {
        let visible = self.visible(state);
        let pos = self
            .selected
            .and_then(|ip| visible.iter().position(|&i| state.rows[i].host.ip == ip));
        match pos {
            Some(p) => self.list.select(Some(p)),
            None => self.list.clamp(visible.len()),
        }
        self.after_move(state, &visible);
        visible
    }

    /// Records the host now selected; a new one stops the old one's ping and port scan,
    /// and its own ping starts after [`PING_SETTLE`] (see [`ScanScreen::on_tick`]).
    fn after_move(&mut self, state: &mut ScanState, visible: &[usize]) {
        let now = self
            .list
            .selected()
            .and_then(|p| visible.get(p))
            .and_then(|&i| state.rows.get(i))
            .map(|r| r.host.ip);
        if now != self.selected {
            self.stop_ping(state);
            self.ports = None;
            self.paused = false;
            self.selected_at = now.map(|_| Instant::now());
        }
        self.selected = now;
    }

    /// Stops the ping; its row falls back to the scan's latency, the graph stays.
    fn stop_ping(&mut self, state: &mut ScanState) {
        if let Some(j) = self.ping.take()
            && let Some(row) = state.row_mut(j.ip)
        {
            row.ping_live = false;
        }
    }

    /// Starts the selected host's ping once the selection has settled, unless paused.
    pub fn on_tick(&mut self, now: Instant, state: &mut ScanState, runner: &Runner) {
        let settled = self
            .selected_at
            .is_some_and(|t| now.saturating_duration_since(t) >= PING_SETTLE);
        if self.ping.is_none() && !self.paused && settled {
            self.start_ping(state, runner);
        }
    }

    /// Leaving the tab: the ping stops, and starts again (after settling) on return.
    pub fn leave(&mut self, state: &mut ScanState) {
        self.stop_ping(state);
        if self.selected.is_some() {
            self.selected_at = Some(Instant::now());
        }
    }

    /// Selects `ip` (from the palette), clearing a filter that hides it.
    pub fn select_ip(&mut self, ip: Ipv4Addr, state: &mut ScanState) {
        if state.row(ip).is_none() {
            return;
        }
        let mut visible = self.visible(state);
        if !visible.iter().any(|&i| state.rows[i].host.ip == ip) {
            self.filter.clear();
            visible = self.visible(state);
        }
        let pos = visible.iter().position(|&i| state.rows[i].host.ip == ip);
        self.list.select(pos);
        self.after_move(state, &visible);
    }

    /// Applies what the per-host jobs posted; drops them when a new scan started.
    pub fn poll(&mut self, state: &mut ScanState) {
        let generation = state.generation;
        let stale = |g: u64| g != generation;
        if self.ping.as_ref().is_some_and(|j| stale(j.generation)) {
            self.stop_ping(state);
        }
        if self.ports.as_ref().is_some_and(|j| stale(j.generation)) {
            self.ports = None;
        }
        if let Some(j) = &self.ping {
            let replies = j.job.drain();
            if let Some(track) = state.row_mut(j.ip).and_then(|r| r.ping.as_mut()) {
                for r in replies {
                    track.record(r);
                }
            }
        }
        if let Some(j) = &self.ports
            && let Some(open) = j.job.drain().pop()
        {
            if let Some(row) = state.row_mut(j.ip) {
                row.ports = Some(open);
            }
            self.ports = None;
        }
    }

    /// The user paused the selected host's ping.
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// The selected host's ping runs.
    pub fn pinging(&self) -> bool {
        self.ping.is_some()
    }

    /// The selected host's port scan runs.
    pub fn scanning_ports(&self) -> bool {
        self.ports.is_some()
    }

    pub fn handle(&mut self, key: KeyEvent, state: &mut ScanState, cx: &mut Cx) {
        let visible = self.sync(state);
        if self.editing_range {
            return self.range_key(key, state, cx);
        }
        if self.filtering {
            match self.filter.handle(key) {
                InputOutcome::Submit => self.filtering = false,
                InputOutcome::Cancel => {
                    self.filter.clear();
                    self.filtering = false;
                }
                InputOutcome::Changed | InputOutcome::Ignored => {}
            }
            self.sync(state);
            return;
        }
        let len = visible.len();
        let page = usize::from(self.table_body.height).max(1);
        match key.code {
            // A new scan drops the per-host jobs through `generation` (see `poll`); no
            // scan (no target) leaves them running.
            KeyCode::Char('s') => start_scan(state, cx),
            KeyCode::Char('R') => {
                self.editing_range = true;
                self.range_error = None;
                self.range
                    .set_value(&state.target_text().unwrap_or_default());
            }
            KeyCode::Char('/') => self.filtering = true,
            KeyCode::Char('o') => self.sort = self.sort.next(),
            KeyCode::Esc if !self.filter.value().is_empty() => self.filter.clear(),
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End => {
                match key.code {
                    KeyCode::Up => self.list.select_prev(len),
                    KeyCode::Down => self.list.select_next(len),
                    KeyCode::PageUp => self.list.select_page(len, page, false),
                    KeyCode::PageDown => self.list.select_page(len, page, true),
                    KeyCode::Home => self.list.select_home(len),
                    _ => self.list.select_end(len),
                }
                // The selection moved to another host: record it (sync would go back).
                return self.after_move(state, &visible);
            }
            KeyCode::Char('p') => self.toggle_ping(state, cx.runner),
            KeyCode::Char('t') => self.scan_ports(state, cx.runner),
            KeyCode::Char('w') => {
                if let Some(ip) = self.selected {
                    cx.effects.push(Effect::OpenUrl(format!("http://{ip}")));
                }
            }
            KeyCode::Char('c') => {
                if let Some(ip) = self.selected {
                    cx.effects.push(Effect::Copy(ip.to_string()));
                }
            }
            KeyCode::Char('C') => {
                let row = self.selected.and_then(|ip| state.row(ip));
                match row.map(|r| (r.host.ip, r.host.mac.clone())) {
                    Some((_, Some(mac))) => cx.effects.push(Effect::Copy(mac)),
                    Some((ip, None)) => {
                        cx.notice = Some(Notice {
                            text: format!("No MAC known for {ip}"),
                            level: Some(Level::Warn),
                        });
                    }
                    None => {}
                }
            }
            _ => {}
        }
        self.sync(state);
    }

    /// `R`: the range field. Enter applies a valid range; the error shows in red.
    fn range_key(&mut self, key: KeyEvent, state: &mut ScanState, cx: &mut Cx) {
        match self.range.handle(key) {
            InputOutcome::Submit => match parse_scan_target(self.range.value()) {
                Ok(t) => {
                    state.set_target(t);
                    self.editing_range = false;
                    self.range_error = None;
                }
                Err(e) => {
                    self.range_error = Some(e.to_string());
                    cx.notice = Some(Notice {
                        text: e.to_string(),
                        level: Some(Level::Bad),
                    });
                }
            },
            InputOutcome::Cancel => {
                self.editing_range = false;
                self.range_error = None;
            }
            InputOutcome::Changed => {
                self.range_error = parse_scan_target(self.range.value())
                    .err()
                    .map(|e| e.to_string());
            }
            InputOutcome::Ignored => {}
        }
    }

    /// `p`: pauses or resumes the selected host's ping.
    fn toggle_ping(&mut self, state: &mut ScanState, runner: &Runner) {
        if self.ping.is_some() {
            self.stop_ping(state);
            self.paused = true;
        } else {
            self.paused = false;
            self.start_ping(state, runner);
        }
    }

    /// Pings the selected host every second, continuing its graph if it has one.
    fn start_ping(&mut self, state: &mut ScanState, runner: &Runner) {
        let Some(ip) = self.selected else {
            return;
        };
        let Some(row) = state.row_mut(ip) else {
            return;
        };
        row.ping
            .get_or_insert_with(|| crate::tui::feeds::PingTrack::new(ip.to_string()));
        row.ping_live = true;
        let job = runner.spawn(move |tx| async move {
            let mut tick = tokio::time::interval(PING_EVERY);
            // A slow ping (timeout) delays the next instead of a burst of catch-up pings.
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tick.tick().await;
                let rtt = pnet::ping(ip, pnet::PING_TIMEOUT).await;
                if !tx.send(rtt.map(|d| d.as_secs_f64() * 1000.0)) {
                    break;
                }
            }
        });
        self.ping = Some(HostJob {
            ip,
            generation: state.generation,
            job,
        });
    }

    /// `t`: probes the common ports of the selected host.
    fn scan_ports(&mut self, state: &ScanState, runner: &Runner) {
        let Some(ip) = self.selected else {
            return;
        };
        let job = runner.spawn(move |tx| async move {
            let ports = pnet::port_scan(ip, COMMON_PORTS, pnet::TCP_TIMEOUT).await;
            tx.send(
                ports
                    .into_iter()
                    .filter(|p| p.open)
                    .map(|p| p.port)
                    .collect(),
            );
        });
        self.ports = Some(HostJob {
            ip,
            generation: state.generation,
            job,
        });
    }

    /// A click selects the row under it; the wheel moves the selection by three rows.
    pub fn on_mouse(&mut self, m: MouseEvent, state: &mut ScanState) {
        let visible = self.sync(state);
        let len = visible.len();
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(row) = self.list.row_at(self.table_body, m.row, len)
                    && m.column >= self.table_body.x
                    && m.column < self.table_body.right()
                {
                    self.list.select(Some(row));
                }
            }
            MouseEventKind::ScrollDown => self.list.move_by(WHEEL_ROWS, len),
            MouseEventKind::ScrollUp => self.list.move_by(-WHEEL_ROWS, len),
            _ => {}
        }
        self.after_move(state, &visible);
    }
}

#[cfg(test)]
mod tests;
