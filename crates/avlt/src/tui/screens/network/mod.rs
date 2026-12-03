//! Tab 2: the active adapters on the left (the default-route one marked ●) and, in
//! sub-tabs, what `avlt net` does: Info, Traffic, Ping, Ports, Who is on, Connections,
//! Speed test and IP config.
//!
//! Jobs, all on the runner:
//! - the adapter list (`active_adapters`) when the tab shows, every [`ADAPTERS_EVERY`]
//!   while it is visible and after `r`; the selection follows the adapter's name;
//! - Traffic reuses the shared feed for the default adapter and runs a meter of its own
//!   for any other, only while the pane shows that adapter;
//! - Ping rounds run once per second while the Ping pane is visible and not paused;
//! - Connections are read when the pane first shows and after `r`;
//! - Ports, Who is on and Speed test run on `Enter` (`s`: the port scan); a speed test
//!   keeps running on other panes and tabs and counts as busy;
//! - IP config reads `avlt.toml` when it first shows and after `r`; its changes (set IP,
//!   restart the adapter) are confirmed first and count as busy. See [`ipconfig`] for
//!   the safety rules.
//!
//! The panes with a form (Ports, Who is on, IP config) take keys only while it is edited
//! (`e`, see [`edit`]); then, and while IP config's dialog is open, they take every key,
//! before the sub-tabs.
//!
//! Adding a pane: a module with its state as a field here, and an arm in
//! [`NetworkScreen::pane_key`], [`NetworkScreen::pane_text_focus`],
//! [`NetworkScreen::render_pane`] and [`Screen::screen_keys`]; jobs start in
//! [`NetworkScreen::on_tick`], are drained in [`NetworkScreen::poll`] and stop in
//! [`NetworkScreen::stop_hidden`].

mod connections;
pub(crate) mod edit;
mod info;
mod ipconfig;
mod ping;
mod ports;
mod speedtest;
mod traffic;
mod whois;

use std::time::{Duration, Instant};

use avlt_core::net::format::format_link_speed;
use avlt_core::net::model::{Adapter, AdapterKind};
use avlt_platform::net as pnet;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::symbols::Marker;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::system::{finished, run};
use super::{b, dim_line, focused, s, slot_line};
use crate::jobs::{Runner, Task};
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::feeds::{Feeds, Slot};
use crate::tui::palette::{Action, Entry, Target};
use crate::tui::screen::Screen;
use crate::tui::theme::{CYAN, DIM, FG, FULL_COLS, RED, SEL};
use crate::tui::widgets::{ListState, SubTabs, panel};

/// How often the adapter list is read again while the tab is visible.
const ADAPTERS_EVERY: Duration = Duration::from_secs(5);
/// Rows one adapter takes in the list (three lines and a gap).
const ITEM_H: u16 = 4;
/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;

/// The sub-tabs, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetPane {
    Info,
    Traffic,
    Ping,
    Ports,
    WhoIsOn,
    Connections,
    Speedtest,
    IpConfig,
}

impl NetPane {
    pub const ALL: [NetPane; 8] = [
        NetPane::Info,
        NetPane::Traffic,
        NetPane::Ping,
        NetPane::Ports,
        NetPane::WhoIsOn,
        NetPane::Connections,
        NetPane::Speedtest,
        NetPane::IpConfig,
    ];

    /// The sub-tab titles, in [`NetPane::ALL`] order.
    const TITLES: [&'static str; 8] = [
        "Info",
        "Traffic",
        "Ping",
        "Ports",
        "Who is on",
        "Connections",
        "Speed test",
        "IP config",
    ];

    fn index(self) -> usize {
        NetPane::ALL.iter().position(|&p| p == self).unwrap_or(0)
    }

    fn from_index(i: usize) -> NetPane {
        NetPane::ALL.get(i).copied().unwrap_or(NetPane::Info)
    }

    /// The pane works on the selected adapter, so `↑↓` move in the adapter list.
    fn uses_adapter(self) -> bool {
        matches!(self, NetPane::Info | NetPane::Traffic | NetPane::IpConfig)
    }
}

/// The Network tab's state and jobs.
pub struct NetworkScreen {
    sub: SubTabs,
    adapters: Slot<Vec<Adapter>>,
    adapters_task: Task<Vec<Adapter>>,
    /// When the list is read again; `None`: at the next tick.
    adapters_due: Option<Instant>,
    list: ListState,
    /// The selected adapter, by name (the list is read again every few seconds).
    selected: Option<String>,
    /// The feeds' default adapter (marked ●, selected first).
    default_name: Option<String>,
    /// Where the adapter list was drawn, for the mouse.
    list_body: Rect,
    traffic: traffic::TrafficPane,
    ping: ping::PingPane,
    conns: connections::ConnPane,
    ports: ports::PortsPane,
    whois: whois::WhoisPane,
    speed: speedtest::SpeedPane,
    ipconf: ipconfig::IpConfigPane,
}

impl Default for NetworkScreen {
    fn default() -> Self {
        NetworkScreen {
            sub: SubTabs::new(&NetPane::TITLES),
            adapters: Slot::Loading,
            adapters_task: Task::default(),
            adapters_due: None,
            list: ListState::default(),
            selected: None,
            default_name: None,
            list_body: Rect::default(),
            traffic: traffic::TrafficPane::default(),
            ping: ping::PingPane::default(),
            conns: connections::ConnPane::default(),
            ports: ports::PortsPane::default(),
            whois: whois::WhoisPane::default(),
            speed: speedtest::SpeedPane::default(),
            ipconf: ipconfig::IpConfigPane::default(),
        }
    }
}

const INFO_KEYS: &[(&str, &str)] = &[("←→", "pane"), ("↑↓", "adapter"), ("c", "copy IP")];
const TRAFFIC_KEYS: &[(&str, &str)] = &[("←→", "pane"), ("↑↓", "adapter")];
const PING_KEYS: &[(&str, &str)] = &[
    ("←→", "pane"),
    ("↑↓", "move"),
    ("a", "targets"),
    ("d", "remove"),
    ("Space", "pause"),
];
const CONN_KEYS: &[(&str, &str)] = &[
    ("←→", "pane"),
    ("↑↓", "move"),
    ("o", "sort"),
    ("/", "filter"),
];
const PORTS_KEYS: &[(&str, &str)] = &[
    ("←→", "pane"),
    ("e", "edit"),
    ("Enter", "check port"),
    ("s", "scan common ports"),
];
const WHOIS_KEYS: &[(&str, &str)] = &[("←→", "pane"), ("e", "edit"), ("Enter", "identify")];
const SPEED_KEYS: &[(&str, &str)] = &[("←→", "pane"), ("Enter", "run"), ("Esc", "stop")];
/// The keys that change the network first: the footer cuts what does not fit.
const IP_KEYS: &[(&str, &str)] = &[
    ("Enter", "apply"),
    ("e", "edit"),
    ("R", "restart adapter"),
    ("F", "flush DNS"),
    ("a", "use adapter"),
    ("←→", "pane"),
    ("↑↓", "adapter"),
];
/// While a form is edited.
const EDIT_KEYS: &[(&str, &str)] = &[("Tab", "next field"), ("Enter", "run"), ("Esc", "done")];
/// While IP config's target field is edited.
const TARGET_KEYS: &[(&str, &str)] = &[
    ("←→", "dhcp / profiles"),
    ("Tab", "next field"),
    ("Enter", "apply"),
    ("Esc", "done"),
];
const DIALOG_KEYS: &[(&str, &str)] = &[("←→", "button"), ("Enter", "choose"), ("Esc", "cancel")];

impl Screen for NetworkScreen {
    fn palette_entries(&self) -> Vec<Entry> {
        let entry = |title: &str, detail: &str, target| Entry {
            group: "net",
            title: title.into(),
            detail: detail.into(),
            target,
        };
        vec![
            entry(
                "Ping",
                "Ping several hosts at once, live (tab 2)",
                Target::Net(NetPane::Ping),
            ),
            entry(
                "Ports",
                "Check a TCP port or scan a host's common ports (tab 2)",
                Target::Net(NetPane::Ports),
            ),
            entry(
                "Speed test",
                "Internet speed test, Ookla Speedtest CLI (tab 2)",
                Target::Net(NetPane::Speedtest),
            ),
            entry(
                "IP config",
                "Static IP, a profile or DHCP; asks first (tab 2)",
                Target::Net(NetPane::IpConfig),
            ),
            entry(
                "Flush DNS",
                "IP config, where F flushes the DNS cache (tab 2)",
                Target::Action(Action::FlushDns),
            ),
            entry(
                "Restart adapter",
                "Restart a network adapter; asks first (tab 2)",
                Target::Action(Action::RestartAdapter),
            ),
        ]
    }

    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        match self.pane() {
            NetPane::Info => INFO_KEYS,
            NetPane::Traffic => TRAFFIC_KEYS,
            NetPane::Ping => PING_KEYS,
            NetPane::Connections => CONN_KEYS,
            NetPane::Ports if self.ports.text_focus() => EDIT_KEYS,
            NetPane::Ports => PORTS_KEYS,
            NetPane::WhoIsOn if self.whois.text_focus() => EDIT_KEYS,
            NetPane::WhoIsOn => WHOIS_KEYS,
            NetPane::Speedtest => SPEED_KEYS,
            NetPane::IpConfig if self.ipconf.confirm.is_some() => DIALOG_KEYS,
            NetPane::IpConfig if self.ipconf.form.text_focus() => {
                if self.ipconf.form.form.focus == 0 {
                    TARGET_KEYS
                } else {
                    EDIT_KEYS
                }
            }
            NetPane::IpConfig => IP_KEYS,
        }
    }

    fn text_focus(&self) -> bool {
        self.pane_text_focus()
    }

    /// A speed test, an IP change, an adapter restart or a DNS flush runs.
    fn busy(&self) -> bool {
        self.speed.running() || self.ipconf.busy()
    }
}

impl NetworkScreen {
    /// The visible sub-tab.
    pub fn pane(&self) -> NetPane {
        NetPane::from_index(self.sub.selected)
    }

    /// Shows `pane` (the palette, Home's panels). Jobs of the pane left behind stop.
    pub fn open(&mut self, pane: NetPane) {
        self.sub.selected = pane.index();
        self.pane_changed();
    }

    /// Palette "Restart adapter": IP config, then what `R` does there (the relaunch
    /// dialog when not elevated, else the adapter lookup and its Confirm). Nothing
    /// restarts before the dialog is confirmed.
    pub fn request_restart(&mut self, cx: &mut Cx) {
        self.open(NetPane::IpConfig);
        self.ipconf.request_restart(cx);
    }

    /// A dialog of IP config is open.
    #[cfg(test)]
    pub fn dialog_open(&self) -> bool {
        self.ipconf.confirm.is_some()
    }

    /// After a pane change (key, click, [`NetworkScreen::open`]): fields stop taking
    /// keys (an unapplied targets edit is dropped) and the hidden pane's jobs stop.
    fn pane_changed(&mut self) {
        self.close_fields();
        self.stop_hidden();
    }

    /// Every field stops taking keys; IP config's dialog and adapter lookup are dropped.
    fn close_fields(&mut self) {
        self.ping.cancel_edit();
        self.conns.filtering = false;
        self.ports.form.stop();
        self.whois.form.stop();
        self.ipconf.cancel_pending();
    }

    /// The selected adapter's name.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn selected_name(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    fn adapter_list(&self) -> &[Adapter] {
        listed(&self.adapters)
    }

    /// The selected adapter, when the list has it.
    fn selected_adapter(&self) -> Option<&Adapter> {
        let name = self.selected.as_deref()?;
        self.adapter_list().iter().find(|a| a.name == name)
    }

    fn is_default(&self, name: &str) -> bool {
        self.default_name.as_deref() == Some(name)
    }

    /// A text field of the visible pane has the focus.
    fn pane_text_focus(&self) -> bool {
        match self.pane() {
            NetPane::Ping => self.ping.text_focus(),
            NetPane::Connections => self.conns.filtering,
            NetPane::Ports => self.ports.text_focus(),
            NetPane::WhoIsOn => self.whois.text_focus(),
            NetPane::IpConfig => self.ipconf.text_focus(),
            NetPane::Info | NetPane::Traffic | NetPane::Speedtest => false,
        }
    }

    /// Notes the feeds' default adapter (on every event), for the ● and the first
    /// selection.
    pub fn follow(&mut self, feeds: &Feeds) {
        let name = feeds.adapter.ready().map(|a| a.name.clone());
        if name.is_some() && name != self.default_name {
            self.default_name = name;
            self.sync();
        }
    }

    /// A new adapter list (or its error); the selection stays on the same name.
    pub fn set_adapters(&mut self, adapters: Slot<Vec<Adapter>>) {
        self.adapters = adapters;
        self.sync();
    }

    /// Keeps the selection on the same adapter name; when it is gone, on the same row.
    /// Nothing selected yet: the default adapter, else the first. With no list (still
    /// loading, or failed) the name is kept for when it comes back.
    fn sync(&mut self) {
        let list = listed(&self.adapters);
        if list.is_empty() {
            return;
        }
        let want = self.selected.as_deref().or(self.default_name.as_deref());
        let pos = want.and_then(|n| list.iter().position(|a| a.name == n));
        match pos {
            Some(p) => self.list.select(Some(p)),
            None => self.list.clamp(list.len()),
        }
        self.selected = self.list.selected().map(|i| list[i].name.clone());
    }

    /// Leaving the tab: the pane's jobs stop and its fields stop taking keys (an open
    /// dialog is cancelled). A running speed test or network change goes on.
    pub fn leave(&mut self) {
        self.traffic.stop();
        self.ping.stop();
        self.close_fields();
    }

    /// `r`: the adapters (and the connections, and `avlt.toml`) are read again at the
    /// next tick.
    pub fn refresh(&mut self) {
        self.adapters_due = None;
        self.conns.stale = true;
        self.ipconf.refresh();
    }

    /// Stops what the visible pane and adapter do not need: the own traffic meter
    /// (another pane, another adapter, or the default one) and the pings (another pane).
    fn stop_hidden(&mut self) {
        let pane = self.pane();
        let keep = pane == NetPane::Traffic
            && self
                .traffic
                .running_for()
                .is_some_and(|n| self.selected.as_deref() == Some(n) && !self.is_default(n));
        if !keep {
            self.traffic.stop();
        }
        if pane != NetPane::Ping {
            self.ping.stop();
        }
    }

    /// While the tab is visible: reads the adapters when due and starts the visible
    /// pane's job.
    pub fn on_tick(&mut self, now: Instant, feeds: &Feeds, runner: &Runner) {
        self.follow(feeds);
        // A meter never outlives its selection (the list may have changed under it).
        self.stop_hidden();
        if !self.adapters_task.is_running() && self.adapters_due.is_none_or(|t| now >= t) {
            self.adapters_due = Some(now + ADAPTERS_EVERY);
            self.adapters_task
                .start(run(runner, |_| pnet::active_adapters()));
        }
        match self.pane() {
            NetPane::Traffic => {
                let own = self
                    .selected_adapter()
                    .filter(|a| !self.is_default(&a.name))
                    .cloned();
                if let Some(a) = own
                    && self.traffic.running_for() != Some(a.name.as_str())
                {
                    self.traffic.start(a, runner);
                }
            }
            NetPane::Ping => self.ping.ensure(runner),
            NetPane::Connections => self.conns.ensure(runner),
            NetPane::IpConfig => self.ipconf.ensure_config(runner),
            // They run on a key.
            NetPane::Info | NetPane::Ports | NetPane::WhoIsOn | NetPane::Speedtest => {}
        }
    }

    /// Applies what the jobs posted; the notice of a job that just finished (a speed
    /// test, a network change, a DNS flush). After a change the adapters are read again.
    pub fn poll(&mut self) -> Option<Notice> {
        if let Some(r) = finished(&mut self.adapters_task) {
            self.set_adapters(Slot::from_result(r));
        }
        self.traffic.poll();
        self.ping.poll();
        self.conns.poll();
        self.ports.poll();
        self.whois.poll();
        let speed = self.speed.poll();
        let (ip, changed) = self.ipconf.poll();
        if changed {
            self.adapters_due = None;
        }
        ip.or(speed)
    }

    pub fn handle(&mut self, key: KeyEvent, feeds: &Feeds, cx: &mut Cx) {
        // A field of the pane takes every key, `←`/`→` included.
        if self.pane_text_focus() {
            self.pane_key(key, feeds, cx);
            return self.stop_hidden();
        }
        if self.sub.handle(key) {
            return self.pane_changed();
        }
        if !self.pane_key(key, feeds, cx) && self.pane().uses_adapter() {
            self.adapter_key(key);
        }
        self.stop_hidden();
    }

    /// A key for the visible pane; `true` when it used it.
    fn pane_key(&mut self, key: KeyEvent, _feeds: &Feeds, cx: &mut Cx) -> bool {
        let selected = self.selected.clone();
        match self.pane() {
            NetPane::Info => match key.code {
                KeyCode::Char('c') => {
                    let ip = self
                        .selected_adapter()
                        .and_then(Adapter::primary_ipv4)
                        .map(|c| c.address.to_string());
                    if let Some(ip) = ip {
                        cx.effects.push(Effect::Copy(ip));
                    }
                    true
                }
                _ => false,
            },
            NetPane::Ping => self.ping.handle(key),
            NetPane::Connections => self.conns.handle(key),
            NetPane::Ports => self.ports.handle(key, cx.runner),
            NetPane::WhoIsOn => self.whois.handle(key, cx.runner),
            NetPane::Speedtest => self.speed.handle(key, cx.runner),
            NetPane::IpConfig => self.ipconf.handle(key, selected.as_deref(), cx),
            NetPane::Traffic => false,
        }
    }

    /// `↑↓` `PgUp/PgDn` `Home/End` in the adapter list.
    fn adapter_key(&mut self, key: KeyEvent) {
        let len = self.adapter_list().len();
        if len == 0 {
            return;
        }
        let page = usize::from(self.list_body.height / ITEM_H).max(1);
        match key.code {
            KeyCode::Up => self.list.select_prev(len),
            KeyCode::Down => self.list.select_next(len),
            KeyCode::PageUp => self.list.select_page(len, page, false),
            KeyCode::PageDown => self.list.select_page(len, page, true),
            KeyCode::Home => self.list.select_home(len),
            KeyCode::End => self.list.select_end(len),
            _ => return,
        }
        self.select_row();
    }

    /// The adapter of the selected row becomes the selection.
    fn select_row(&mut self) {
        let name = self
            .list
            .selected()
            .and_then(|i| self.adapter_list().get(i))
            .map(|a| a.name.clone());
        if name.is_some() {
            self.selected = name;
        }
    }

    /// Clicks pick a sub-tab or an adapter, or edit a form; the wheel scrolls the list
    /// under it. With IP config's dialog open, clicks only answer it.
    pub fn on_mouse(&mut self, m: MouseEvent, _feeds: &Feeds, cx: &mut Cx) {
        if self.pane() == NetPane::IpConfig && self.ipconf.confirm.is_some() {
            return self.ipconf.on_mouse(m, cx);
        }
        if self.sub.on_mouse(m) {
            return self.pane_changed();
        }
        let at = Position::new(m.column, m.row);
        if self.list_body.contains(at) {
            let len = self.adapter_list().len();
            match m.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    let row = self.list.offset() + usize::from((m.row - self.list_body.y) / ITEM_H);
                    if row < len {
                        self.list.select(Some(row));
                    }
                }
                MouseEventKind::ScrollDown => self.list.move_by(WHEEL_ROWS, len),
                MouseEventKind::ScrollUp => self.list.move_by(-WHEEL_ROWS, len),
                _ => return,
            }
            self.select_row();
            return self.stop_hidden();
        }
        match self.pane() {
            NetPane::Ping => self.ping.on_mouse(m),
            NetPane::Connections => self.conns.on_mouse(m),
            NetPane::Ports => self.ports.on_mouse(m),
            NetPane::WhoIsOn => self.whois.on_mouse(m),
            NetPane::IpConfig => self.ipconf.on_mouse(m, cx),
            NetPane::Info | NetPane::Traffic | NetPane::Speedtest => {}
        }
    }

    /// Draws the sub-tabs across the top, the adapters on the left and the pane.
    pub fn render(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds, marker: Marker) {
        self.sync();
        let [tabs, main] =
            Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(area);
        self.sub.render(f, tabs, CYAN);
        let left_w = if area.width >= FULL_COLS { 32 } else { 26 };
        let [left, right] =
            Layout::horizontal([Constraint::Length(left_w), Constraint::Fill(1)]).areas(main);
        self.render_adapters(f, left);
        self.render_pane(f, right, feeds, marker);
        if self.pane() == NetPane::IpConfig
            && let Some(dialog) = &mut self.ipconf.confirm
        {
            dialog.render(f, area);
        }
    }

    fn render_adapters(&mut self, f: &mut Frame, area: Rect) {
        let blk = focused(
            panel("ADAPTERS", CYAN, Some("● default")),
            self.pane().uses_adapter(),
        );
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.list_body = inner;
        let list = listed(&self.adapters);
        if list.is_empty() {
            let line = slot_line(&self.adapters)
                .unwrap_or_else(|| dim_line("No active adapter with an IPv4 address"));
            return f.render_widget(Paragraph::new(line), inner);
        }
        let per_page = usize::from((inner.height / ITEM_H).max(1));
        self.list.scroll_into_view(per_page);
        let width = usize::from(inner.width.saturating_sub(3));
        let mut lines = Vec::new();
        for (i, a) in list
            .iter()
            .enumerate()
            .skip(self.list.offset())
            .take(per_page)
        {
            let sel = self.list.selected() == Some(i);
            let bg = if sel { SEL } else { Color::Reset };
            let mark = if sel { s("▌", CYAN) } else { s(" ", FG) };
            let dot = if self.is_default(&a.name) {
                s("● ", CYAN)
            } else {
                s("  ", FG)
            };
            let ip = a.primary_ipv4().map_or_else(
                || "no IPv4".to_string(),
                |c| format!("{}/{}", c.address, c.prefix),
            );
            let kind = match a.kind {
                AdapterKind::Ethernet => "Ethernet",
                AdapterKind::Wifi => "Wi-Fi",
                AdapterKind::Loopback => "Loopback",
                AdapterKind::Other => "Other",
            };
            let mut detail = vec![s(format!("  {kind}"), DIM)];
            match (a.up, a.link_speed_bps) {
                (false, _) => detail.push(s(" · down", RED)),
                (true, Some(bps)) => detail.push(s(format!(" · {}", format_link_speed(bps)), DIM)),
                (true, None) => {}
            }
            let style = Style::new().bg(bg);
            lines.push(
                Line::from(vec![mark.clone(), dot, b(clip(&a.name, width), FG)]).style(style),
            );
            lines.push(Line::from(vec![mark.clone(), s(format!("  {ip}"), FG)]).style(style));
            let mut third = vec![mark];
            third.extend(detail);
            lines.push(Line::from(third).style(style));
            lines.push(Line::default());
        }
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn render_pane(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds, marker: Marker) {
        match self.pane() {
            NetPane::Info => {
                let a = self.selected_adapter();
                let default = a.is_some_and(|a| self.is_default(&a.name));
                info::render(f, area, &self.adapters, a, default, feeds);
            }
            NetPane::Traffic => {
                let a = self.selected_adapter();
                let src = match a {
                    Some(a) if self.is_default(&a.name) => traffic::Source::feeds(feeds),
                    Some(a) => self.traffic.source(&a.name),
                    None => traffic::Source::none(),
                };
                let name = a.map(|a| a.name.as_str());
                traffic::render(f, area, &self.adapters, name, &src, marker);
            }
            NetPane::Ping => self.ping.render(f, area),
            NetPane::Connections => self.conns.render(f, area),
            NetPane::Ports => self.ports.render(f, area),
            NetPane::WhoIsOn => self.whois.render(f, area),
            NetPane::Speedtest => self.speed.render(f, area),
            NetPane::IpConfig => self.ipconf.render(f, area),
        }
    }
}

/// The adapters of the list (none while loading or after an error).
fn listed(adapters: &Slot<Vec<Adapter>>) -> &[Adapter] {
    adapters.ready().map_or(&[], Vec::as_slice)
}

/// `text` cut to `width` chars, with `…` when it was longer.
fn clip(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

#[cfg(test)]
impl NetworkScreen {
    /// The sample adapters, ping rows with a history and the connections.
    pub(crate) fn fill_sample(&mut self, feeds: &Feeds) {
        self.follow(feeds);
        self.set_adapters(Slot::Ready(crate::tui::screens::sample::network_adapters()));
        self.ping.fill_sample();
        self.conns.data = Slot::Ready(crate::tui::screens::sample::connections());
        self.conns.stale = false;
        self.fill_tool_samples();
    }

    /// Results in Ports, Who is on and Speed test; the default profiles in IP config.
    fn fill_tool_samples(&mut self) {
        use crate::jobs::Status;
        use avlt_core::net::model::{PortStatus, VendorSource, WhoIsOn};
        use avlt_core::net::ports::COMMON_PORTS;
        let ip = std::net::Ipv4Addr::new(192, 168, 1, 71);
        self.ports.form.form.fields[0] =
            crate::tui::widgets::Field::text("Host").with_value("192.168.1.71");
        self.ports.check.status = Status::Done((ip, 80, true));
        let open = [80, 443, 8080];
        self.ports.scan.status = Status::Done((
            ip,
            COMMON_PORTS
                .iter()
                .map(|&(port, service)| PortStatus {
                    port,
                    service: service.into(),
                    open: open.contains(&port),
                })
                .collect(),
        ));
        self.whois.form.form.fields[0] =
            crate::tui::widgets::Field::text("Host").with_value("192.168.1.71");
        self.whois.task.status = Status::Done(WhoIsOn {
            ip,
            mac: Some("00-1D-C1-0A-22-7F".into()),
            vendor: Some("Audinate Pty Limited".into()),
            vendor_source: Some(VendorSource::Oui),
        });
        self.speed.task.status = Status::Done(speedtest::SpeedOutcome::Done(serde_json::json!({
            "ping": { "latency": 8.4, "jitter": 0.9 },
            "download": { "bandwidth": 61_250_000 },
            "upload": { "bandwidth": 12_400_000 },
            "packetLoss": 0.0,
            "isp": "Movistar",
            "server": { "name": "Vodafone ES", "location": "Madrid" },
        })));
        self.ipconf
            .set_config(Ok(avlt_core::config::Config::default()));
    }
}

#[cfg(test)]
mod tests;
