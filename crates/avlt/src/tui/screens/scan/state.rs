//! The subnet scan shared by Home and Scan: target, rows as hosts answer, progress.
//!
//! The scan runs on the [`Runner`]; its events come back over the job channel and are
//! applied by [`ScanState::poll`] / [`ScanState::apply`], so the UI never waits.

use std::net::Ipv4Addr;
use std::time::Instant;

use avlt_core::net::model::{Adapter, ScanHost};
use avlt_core::net::target::parse_scan_target;
use avlt_platform::net::{self as pnet, ScanEvent};

use crate::jobs::{Job, Runner};
use crate::tui::feeds::{PingTrack, Slot, error_text};
use crate::tui::palette::{Entry, Target};

/// What Scan and Home say while the adapter is being read.
pub const READING_ADAPTER: &str = "Reading network adapter…";
/// What they say when it has no IPv4 (or could not be read).
pub const NO_ADAPTER: &str = "No network adapter with IPv4";

/// One host that answered.
#[derive(Debug, Clone)]
pub struct HostRow {
    pub host: ScanHost,
    /// Open ports, once `t` scanned them.
    pub ports: Option<Vec<u16>>,
    /// The Scan screen's ping of this host while selected (kept when it stops).
    pub ping: Option<PingTrack>,
    /// The ping runs now; when not, the row shows the scan's latency again.
    pub ping_live: bool,
    /// The name lookup finished (name, MAC and vendor are final).
    pub resolved: bool,
}

impl HostRow {
    fn alive(ip: Ipv4Addr, latency_ms: u64) -> HostRow {
        HostRow {
            host: ScanHost {
                ip,
                mac: None,
                vendor: None,
                hostname: None,
                latency_ms,
                this_pc: false,
            },
            ports: None,
            ping: None,
            ping_live: false,
            resolved: false,
        }
    }

    /// The latency shown for the row: the live ping's last reply while it runs (`None`
    /// for a timeout), else the scan's.
    pub fn latency(&self) -> Option<f64> {
        match &self.ping {
            Some(p) if self.ping_live && p.sent > 0 => p.last_ms,
            _ => Some(self.host.latency_ms as f64),
        }
    }
}

/// What the scan job posts.
pub enum ScanMsg {
    Event(ScanEvent),
    /// The scan ended (`Err`: its error text).
    Done(Result<(), String>),
}

/// Where a scan's events come from: the platform, or a fixed list in tests.
#[derive(Debug, Clone, Default)]
pub enum Scanner {
    #[default]
    Platform,
    /// Posts these events, then finishes.
    #[cfg(test)]
    Fixed(Vec<ScanEvent>),
}

/// The scan of the session: what Home and Scan show.
#[derive(Default)]
pub struct ScanState {
    /// Network and prefix to sweep; `None` without an adapter with IPv4.
    pub target: Option<(Ipv4Addr, u8)>,
    /// Hosts that answered, in address order.
    pub rows: Vec<HostRow>,
    /// Pings done of total.
    pub progress: (usize, usize),
    pub running: bool,
    /// When the last scan ended.
    pub finished: Option<Instant>,
    /// When the last scan started.
    pub started: Option<Instant>,
    /// Why the last scan failed.
    pub error: Option<String>,
    /// Counts the scans started, so per-host jobs of an earlier scan can be dropped.
    pub generation: u64,
    /// The adapter is still being read: no target yet, but no verdict either.
    pub adapter_loading: bool,
    /// The user set the range (`R`): the adapter no longer changes it.
    user_target: bool,
    scanner: Scanner,
    job: Option<Job<ScanMsg>>,
}

impl ScanState {
    /// A state whose scans post `events` instead of touching the network.
    #[cfg(test)]
    pub fn fixed(target: Option<(Ipv4Addr, u8)>, events: Vec<ScanEvent>) -> ScanState {
        ScanState {
            target,
            scanner: Scanner::Fixed(events),
            ..ScanState::default()
        }
    }

    /// Follows the adapter: its primary IPv4's /24, unless the user set a range. A
    /// failed read means no adapter; while loading, the last target stays.
    pub fn follow_adapter(&mut self, adapter: &Slot<Adapter>) {
        self.adapter_loading = matches!(adapter, Slot::Loading);
        if self.user_target {
            return;
        }
        match adapter {
            Slot::Ready(a) => {
                self.target = a
                    .primary_ipv4()
                    .and_then(|c| parse_scan_target(&c.address.to_string()).ok());
            }
            Slot::Failed(_) => self.target = None,
            Slot::Loading => {}
        }
    }

    /// Sets the range the user typed (`R`).
    pub fn set_target(&mut self, target: (Ipv4Addr, u8)) {
        self.adapter_loading = false;
        self.target = Some(target);
        self.user_target = true;
    }

    /// Why there is no target: still reading the adapter, or none with IPv4.
    pub fn no_target_text(&self) -> &'static str {
        if self.adapter_loading {
            READING_ADAPTER
        } else {
            NO_ADAPTER
        }
    }

    /// The target as `192.168.1.0/24`.
    pub fn target_text(&self) -> Option<String> {
        self.target.map(|(n, p)| format!("{n}/{p}"))
    }

    /// Applies one event: `Alive` inserts a row in address order (once), `Resolved`
    /// completes it, `Progress` moves the counter.
    pub fn apply(&mut self, ev: ScanEvent) {
        match ev {
            ScanEvent::Progress { done, total } => self.progress = (done, total),
            ScanEvent::Alive { ip, latency_ms } => {
                if let Err(at) = self.rows.binary_search_by_key(&ip, |r| r.host.ip) {
                    self.rows.insert(at, HostRow::alive(ip, latency_ms));
                }
            }
            ScanEvent::Resolved(host) => {
                match self.rows.binary_search_by_key(&host.ip, |r| r.host.ip) {
                    Ok(at) => {
                        let row = &mut self.rows[at];
                        row.host = host;
                        row.resolved = true;
                    }
                    Err(at) => {
                        let mut row = HostRow::alive(host.ip, host.latency_ms);
                        row.host = host;
                        row.resolved = true;
                        self.rows.insert(at, row);
                    }
                }
            }
        }
    }

    /// Starts a scan of the target (nothing without one). A scan still running is
    /// cancelled and the rows cleared.
    pub fn start(&mut self, runner: &Runner) {
        let Some((network, prefix)) = self.target else {
            return;
        };
        self.job = None;
        self.rows.clear();
        let total = avlt_core::net::hosts_in(network, prefix).count();
        self.progress = (0, total);
        self.running = true;
        self.finished = None;
        self.started = Some(Instant::now());
        self.error = None;
        self.generation += 1;
        let scanner = self.scanner.clone();
        self.job = Some(runner.spawn(move |tx| async move {
            let r = match scanner {
                Scanner::Platform => pnet::scan_stream(network, prefix, |ev| {
                    tx.send(ScanMsg::Event(ev));
                })
                .await
                .map(|_| ())
                .map_err(|e| error_text(&e)),
                #[cfg(test)]
                Scanner::Fixed(events) => {
                    for ev in events {
                        tx.send(ScanMsg::Event(ev));
                    }
                    Ok(())
                }
            };
            tx.send(ScanMsg::Done(r));
        }));
    }

    /// Applies what the scan posted since the last call. Never blocks.
    pub fn poll(&mut self) {
        let msgs = self.job.as_ref().map(Job::drain).unwrap_or_default();
        for m in msgs {
            match m {
                ScanMsg::Event(ev) => self.apply(ev),
                ScanMsg::Done(r) => {
                    self.running = false;
                    self.finished = Some(Instant::now());
                    self.error = r.err();
                    self.job = None;
                }
            }
        }
    }

    /// The row of `ip`.
    pub fn row(&self, ip: Ipv4Addr) -> Option<&HostRow> {
        let at = self.rows.binary_search_by_key(&ip, |r| r.host.ip).ok()?;
        self.rows.get(at)
    }

    pub fn row_mut(&mut self, ip: Ipv4Addr) -> Option<&mut HostRow> {
        let at = self.rows.binary_search_by_key(&ip, |r| r.host.ip).ok()?;
        self.rows.get_mut(at)
    }

    /// One palette entry per host: Scan with it selected.
    pub fn palette_entries(&self) -> Vec<Entry> {
        self.rows
            .iter()
            .map(|r| {
                let ip = r.host.ip.to_string();
                let title = match &r.host.hostname {
                    Some(name) => format!("{name}  {ip}"),
                    None => ip,
                };
                let detail = [r.host.vendor.as_deref(), r.host.mac.as_deref()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                Entry {
                    group: "scan",
                    title,
                    detail,
                    target: Target::Host(r.host.ip),
                }
            })
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::jobs::NoWake;

    pub(crate) fn ip(last: u8) -> Ipv4Addr {
        Ipv4Addr::new(192, 168, 1, last)
    }

    pub(crate) fn alive(last: u8, ms: u64) -> ScanEvent {
        ScanEvent::Alive {
            ip: ip(last),
            latency_ms: ms,
        }
    }

    pub(crate) fn resolved(last: u8, name: &str, mac: &str, vendor: &str, ms: u64) -> ScanEvent {
        ScanEvent::Resolved(ScanHost {
            ip: ip(last),
            mac: Some(mac.into()),
            vendor: Some(vendor.into()),
            hostname: Some(name.into()),
            latency_ms: ms,
            this_pc: false,
        })
    }

    fn ips(s: &ScanState) -> Vec<Ipv4Addr> {
        s.rows.iter().map(|r| r.host.ip).collect()
    }

    #[test]
    fn scan_alive_inserts_sorted_without_dupes() {
        let mut s = ScanState::default();
        for ev in [alive(20, 1), alive(1, 1), alive(20, 1)] {
            s.apply(ev);
        }
        assert_eq!(ips(&s), [ip(1), ip(20)]);
    }

    #[test]
    fn scan_resolved_fills_fields() {
        let mut s = ScanState::default();
        s.apply(alive(1, 1));
        s.apply(alive(71, 38));
        s.apply(resolved(
            71,
            "ptz-stage-r",
            "00:1B:E9:66:12:71",
            "Panasonic",
            38,
        ));
        assert_eq!(s.rows.len(), 2);
        let r = s.row(ip(71)).unwrap();
        assert_eq!(r.host.mac.as_deref(), Some("00:1B:E9:66:12:71"));
        assert_eq!(r.host.vendor.as_deref(), Some("Panasonic"));
        assert_eq!(r.host.hostname.as_deref(), Some("ptz-stage-r"));
        assert!(r.resolved);
        assert!(!s.row(ip(1)).unwrap().resolved);
        s.apply(ScanEvent::Progress {
            done: 10,
            total: 254,
        });
        assert_eq!(s.progress, (10, 254));
    }

    pub(crate) fn wait(s: &mut ScanState) {
        let end = Instant::now() + Duration::from_secs(5);
        while s.running && Instant::now() < end {
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn scan_restart_clears_rows() {
        let runner = Runner::new(Arc::new(NoWake), "t").unwrap();
        let mut s = ScanState::fixed(Some((ip(0), 24)), vec![alive(5, 1)]);
        s.apply(alive(1, 1));
        s.apply(alive(2, 1));
        s.start(&runner);
        assert!(s.rows.is_empty(), "start clears the rows");
        assert!(s.running);
        assert_eq!(s.progress, (0, 254));
        assert_eq!(s.generation, 1);
        wait(&mut s);
        assert!(!s.running);
        assert_eq!(ips(&s), [ip(5)]);
        assert!(s.finished.is_some() && s.error.is_none());
        s.start(&runner);
        assert!(s.rows.is_empty());
        assert_eq!(s.generation, 2);
    }

    // Linux has no ICMP: the scan fails at once with the usual text.
    #[cfg(not(windows))]
    #[test]
    fn platform_scan_unsupported() {
        let runner = Runner::new(Arc::new(NoWake), "t").unwrap();
        let mut s = ScanState {
            target: Some((ip(0), 30)),
            ..ScanState::default()
        };
        s.start(&runner);
        wait(&mut s);
        assert_eq!(s.error.as_deref(), Some(crate::tui::feeds::UNSUPPORTED));
    }

    #[test]
    fn no_target_does_not_start() {
        let runner = Runner::new(Arc::new(NoWake), "t").unwrap();
        let mut s = ScanState::default();
        s.start(&runner);
        assert!(!s.running);
    }

    #[test]
    fn target_follows_adapter_until_set() {
        use avlt_core::net::model::{AdapterKind, Ipv4Cidr};
        let adapter = Adapter {
            name: "Ethernet 2".into(),
            description: String::new(),
            index: 1,
            kind: AdapterKind::Ethernet,
            up: true,
            mac: None,
            ipv4: vec![Ipv4Cidr {
                address: ip(42),
                prefix: 24,
            }],
            gateways: Vec::new(),
            dns: Vec::new(),
            dhcp: false,
            link_speed_bps: None,
            metric: 1,
        };
        let mut s = ScanState::default();
        s.follow_adapter(&Slot::Loading);
        assert_eq!(s.target, None);
        assert_eq!(s.no_target_text(), READING_ADAPTER);
        // Ready without IPv4: no target, and that is the verdict.
        let bare = Adapter {
            ipv4: Vec::new(),
            ..adapter.clone()
        };
        s.follow_adapter(&Slot::Ready(bare));
        assert_eq!(s.target, None);
        assert_eq!(s.no_target_text(), NO_ADAPTER);
        s.follow_adapter(&Slot::Ready(adapter.clone()));
        assert_eq!(s.target_text().as_deref(), Some("192.168.1.0/24"));
        s.follow_adapter(&Slot::Failed("x".into()));
        assert_eq!(s.target, None);
        assert_eq!(s.no_target_text(), NO_ADAPTER);
        s.set_target((Ipv4Addr::new(10, 0, 0, 0), 24));
        s.follow_adapter(&Slot::Ready(adapter));
        assert_eq!(s.target_text().as_deref(), Some("10.0.0.0/24"));
    }

    #[test]
    fn palette_lists_hosts() {
        let mut s = ScanState::default();
        s.apply(alive(1, 1));
        s.apply(alive(71, 38));
        s.apply(resolved(
            71,
            "ptz-stage-r",
            "00:1B:E9:66:12:71",
            "Panasonic",
            38,
        ));
        let e = s.palette_entries();
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].title, "192.168.1.1");
        assert_eq!(e[0].target, Target::Host(ip(1)));
        assert_eq!(e[1].title, "ptz-stage-r  192.168.1.71");
        assert_eq!(e[1].target, Target::Host(ip(71)));
    }
}
