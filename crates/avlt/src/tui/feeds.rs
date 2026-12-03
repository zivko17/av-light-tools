//! The live data every screen reads: adapter, public IP, traffic, pings, telemetry, top
//! processes, audio, audio services, displays, NDI services and EDID summaries.
//!
//! Every platform call runs on the [`Runner`]; the UI thread only drains messages in
//! [`Feeds::poll`] and starts jobs in [`Feeds::on_tick`] / [`Feeds::refresh_all`]. The
//! updates themselves are pure functions (`apply_*`), tested without a runner.
//!
//! Cadences: traffic, pings and telemetry every second and top every 2 s (live jobs that
//! run whatever tab is visible); audio, audio services, displays and NDI every
//! [`PERIODIC`], each relaunched only once its previous run finished; public IP and EDID
//! at start and on [`Feeds::refresh_all`]. Pings and traffic start once the adapter is
//! known (the default ping targets need its gateway).

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use avlt_core::config::TuiConfig;
use avlt_core::edid::check::{Finding, check};
use avlt_core::net::model::{Adapter, PingRound, SpeedSample};
use avlt_core::sys::model::{AudioReport, Display, ServiceStatus, Telemetry, TopSample};
use avlt_core::{Error, Result};
use avlt_platform::edid_source::{self, DisplayDevice, ResolvedEdid};
use avlt_platform::ndi::{self, NdiServices};
use avlt_platform::net::{self as pnet, TrafficMeter};
use avlt_platform::sys::{self as psys, TelemetrySampler, TopSampler};

use super::visibility::ndi_on;
use super::widgets::History;
use crate::jobs::{Job, LiveMsg, Msg, Runner, Sender};

/// What a feed shows when the platform has no such function (Linux, old Windows).
pub const UNSUPPORTED: &str = "Not supported on this system";

/// How often audio, audio services, displays and NDI are read again.
pub const PERIODIC: Duration = Duration::from_secs(5);

/// Samples kept by the traffic graphs (five minutes, one per second).
pub const TRAFFIC_HISTORY: usize = 300;
/// Pings kept by each ping graph (five minutes, one per second).
pub const PING_HISTORY: usize = 300;
/// CPU samples kept by the CPU graph.
pub const CPU_HISTORY: usize = 150;

/// Processes per top sample: all of them (the System screen sorts and filters).
const TOP_COUNT: usize = usize::MAX;
const PUBLIC_IP_TIMEOUT: Duration = Duration::from_secs(3);
/// How often a sampling loop checks its cancel flag while it waits.
const CANCEL_CHECK: Duration = Duration::from_millis(100);

/// One feed's value.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Slot<T> {
    /// Not read yet.
    #[default]
    Loading,
    Ready(T),
    /// The error text ([`UNSUPPORTED`] when the platform has no such function).
    Failed(String),
}

impl<T> Slot<T> {
    pub fn from_result(r: std::result::Result<T, String>) -> Slot<T> {
        match r {
            Ok(v) => Slot::Ready(v),
            Err(e) => Slot::Failed(e),
        }
    }

    pub fn ready(&self) -> Option<&T> {
        match self {
            Slot::Ready(v) => Some(v),
            _ => None,
        }
    }

    // The screens of Tasks 10-12 draw it.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn failed(&self) -> Option<&str> {
        match self {
            Slot::Failed(e) => Some(e),
            _ => None,
        }
    }
}

/// The text a feed shows for `e`.
pub fn error_text(e: &Error) -> String {
    match e {
        Error::Unsupported => UNSUPPORTED.to_string(),
        e => e.to_string(),
    }
}

/// One latency target.
#[derive(Debug, Clone)]
pub struct PingTrack {
    /// As configured (`[tui] watch`) or the gateway's address.
    pub host: String,
    /// `None` until resolved, or if the name does not resolve.
    pub ip: Option<Ipv4Addr>,
    /// The last round's reply; `None` for a timeout (or before the first round).
    pub last_ms: Option<f64>,
    /// Every ping, oldest first: a reply is its latency in ms, a timeout is `NaN`.
    pub hist: History,
    pub lost: u64,
    pub sent: u64,
}

impl PingTrack {
    pub fn new(host: String) -> PingTrack {
        PingTrack {
            host,
            ip: None,
            last_ms: None,
            hist: History::new(PING_HISTORY),
            lost: 0,
            sent: 0,
        }
    }

    /// Counts one ping: a reply sets `last_ms` and feeds the history; a timeout clears
    /// `last_ms`, counts as lost and pushes `NaN` (a gap in graphs).
    pub fn record(&mut self, reply_ms: Option<f64>) {
        self.sent += 1;
        match reply_ms {
            Some(ms) => {
                self.last_ms = Some(ms);
                self.hist.push(ms);
            }
            None => {
                self.last_ms = None;
                self.lost += 1;
                self.hist.push(f64::NAN);
            }
        }
    }
}

/// A connected display's EDID, decoded and checked.
// The Home and EDID screens (Tasks 10, 12) read the fields.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct EdidSummary {
    /// Display number, as `avlt edid list` numbers them.
    pub index: usize,
    /// Friendly name (WMI, else the EDID monitor name, else the hardware ID).
    pub name: String,
    pub active: bool,
    pub resolved: ResolvedEdid,
    pub findings: Vec<Finding>,
}

/// The latency targets: the gateway (if any) first, then `[tui] watch`, or 1.1.1.1 when
/// `watch` is unset (an empty list means the gateway only). Entries are trimmed and each host appears once.
pub fn watch_targets(cfg: &TuiConfig, gateway: Option<Ipv4Addr>) -> Vec<String> {
    let extra = cfg.watch_list();
    let mut targets: Vec<String> = Vec::new();
    for host in gateway.map(|g| g.to_string()).into_iter().chain(extra) {
        if !host.is_empty() && !targets.contains(&host) {
            targets.push(host);
        }
    }
    targets
}

/// Sets each track's address from the resolved targets (matched by host).
pub fn apply_ping_targets(tracks: &mut [PingTrack], targets: &[(String, Option<Ipv4Addr>)]) {
    for t in tracks.iter_mut() {
        if let Some((_, ip)) = targets.iter().find(|(h, _)| *h == t.host) {
            t.ip = *ip;
        }
    }
}

/// Counts one round in each track (matched by host): a reply sets `last_ms` and feeds the
/// sparkline; a timeout clears `last_ms` and counts as lost.
pub fn apply_ping_round(tracks: &mut [PingTrack], round: &PingRound) {
    for h in &round.hosts {
        let Some(t) = tracks.iter_mut().find(|t| t.host == h.host) else {
            continue;
        };
        t.ip = h.ip;
        t.record(h.latency_ms.map(|ms| ms as f64));
    }
}

/// Stores a traffic sample and feeds the RX (down) and TX (up) graphs; an error clears
/// the current rate (the graphs keep their history) until the next good sample.
pub fn apply_traffic(
    traffic: &mut Option<SpeedSample>,
    rx_hist: &mut History,
    tx_hist: &mut History,
    r: std::result::Result<SpeedSample, String>,
) {
    *traffic = r.ok().inspect(|s| {
        rx_hist.push(s.down_bps);
        tx_hist.push(s.up_bps);
    });
}

/// Stores a telemetry sample (and feeds the CPU graph) or its error; the next good
/// sample makes the slot `Ready` again.
pub fn apply_telemetry(
    slot: &mut Slot<Telemetry>,
    cpu_hist: &mut History,
    r: std::result::Result<Telemetry, String>,
) {
    if let Ok(t) = &r {
        cpu_hist.push(t.cpu_pct);
    }
    *slot = Slot::from_result(r);
}

/// The displays that reported an EDID, decoded and checked.
pub fn edid_summaries(devices: Vec<DisplayDevice>) -> Vec<EdidSummary> {
    devices
        .into_iter()
        .filter(|d| !d.edid.is_empty())
        .filter_map(|d| {
            let (index, name, active) = (d.index, d.name.clone(), d.active);
            let resolved = edid_source::from_device(d).ok()?;
            let findings = check(&resolved.edid);
            Some(EdidSummary {
                index,
                name,
                active,
                resolved,
                findings,
            })
        })
        .collect()
}

/// What the ping job posts: the resolved targets once, then one round per second.
pub(crate) enum PingMsg {
    Targets(Vec<(String, Option<Ipv4Addr>)>),
    Round(PingRound),
}

/// The running jobs (dropping one cancels it).
#[derive(Default)]
struct Jobs {
    adapter: Option<Job<Msg<Adapter>>>,
    public_ip: Option<Job<Msg<Option<String>>>>,
    edid: Option<Job<Msg<Vec<EdidSummary>>>>,
    audio: Option<Job<Msg<AudioReport>>>,
    audio_services: Option<Job<Msg<Vec<ServiceStatus>>>>,
    displays: Option<Job<Msg<Vec<Display>>>>,
    ndi: Option<Job<Msg<NdiServices>>>,
    traffic: Option<Job<LiveMsg<SpeedSample>>>,
    pings: Option<Job<PingMsg>>,
    telemetry: Option<Job<LiveMsg<Telemetry>>>,
    top: Option<Job<LiveMsg<TopSample>>>,
}

/// The shared live data. Screens read the fields; only the app drives it.
pub struct Feeds {
    pub adapter: Slot<Adapter>,
    pub public_ip: Slot<Option<String>>,
    pub traffic: Option<SpeedSample>,
    pub rx_hist: History,
    pub tx_hist: History,
    pub pings: Vec<PingTrack>,
    pub telemetry: Slot<Telemetry>,
    pub cpu_hist: History,
    pub top: Slot<TopSample>,
    pub audio: Slot<AudioReport>,
    pub audio_services: Slot<Vec<ServiceStatus>>,
    pub displays: Slot<Vec<Display>>,
    pub ndi: Slot<NdiServices>,
    /// `[tui.tools] ndi`: off, the NDI job is not started and `ndi` stays `Loading`; readers
    /// check this before showing NDI.
    pub ndi_on: bool,
    pub edid: Slot<Vec<EdidSummary>>,
    cfg: TuiConfig,
    jobs: Jobs,
    /// The adapter job finished: start (or retarget) pings and traffic on the next tick.
    net_pending: bool,
    /// The adapter the traffic job measures.
    traffic_adapter: Option<String>,
    /// The gateway of the last adapter read that succeeded.
    last_gateway: Option<Ipv4Addr>,
    next_periodic: Option<Instant>,
    /// Started and not stopped: [`Feeds::on_tick`] starts jobs only then.
    running: bool,
}

impl Default for Feeds {
    /// Everything `Loading`, nothing running and nothing started by ticks (screens' tests
    /// fill the fields by hand).
    fn default() -> Self {
        Feeds {
            adapter: Slot::Loading,
            public_ip: Slot::Loading,
            traffic: None,
            rx_hist: History::new(TRAFFIC_HISTORY),
            tx_hist: History::new(TRAFFIC_HISTORY),
            pings: Vec::new(),
            telemetry: Slot::Loading,
            cpu_hist: History::new(CPU_HISTORY),
            top: Slot::Loading,
            audio: Slot::Loading,
            audio_services: Slot::Loading,
            displays: Slot::Loading,
            ndi: Slot::Loading,
            ndi_on: false,
            edid: Slot::Loading,
            cfg: TuiConfig::default(),
            jobs: Jobs::default(),
            net_pending: false,
            traffic_adapter: None,
            last_gateway: None,
            next_periodic: None,
            running: false,
        }
    }
}

impl Feeds {
    /// Starts every feed. Pings and traffic follow once the adapter is known.
    pub fn start(runner: &Runner, cfg: &TuiConfig) -> Feeds {
        let mut f = Feeds {
            cfg: cfg.clone(),
            ndi_on: ndi_on(cfg),
            ..Feeds::default()
        };
        f.refresh_all(runner);
        f.next_periodic = Some(Instant::now() + PERIODIC);
        f
    }

    /// Applies every message the jobs posted since the last call. Never blocks.
    pub fn poll(&mut self) {
        let j = &mut self.jobs;
        if poll_once(&mut j.adapter, &mut self.adapter) {
            self.net_pending = true;
        }
        poll_once(&mut j.public_ip, &mut self.public_ip);
        poll_once(&mut j.edid, &mut self.edid);
        poll_once(&mut j.audio, &mut self.audio);
        poll_once(&mut j.audio_services, &mut self.audio_services);
        poll_once(&mut j.displays, &mut self.displays);
        poll_once(&mut j.ndi, &mut self.ndi);
        poll_live(&j.traffic, |r| {
            apply_traffic(&mut self.traffic, &mut self.rx_hist, &mut self.tx_hist, r);
        });
        poll_live(&j.telemetry, |r| {
            apply_telemetry(&mut self.telemetry, &mut self.cpu_hist, r);
        });
        poll_live(&j.top, |r| self.top = Slot::from_result(r));
        if let Some(job) = &j.pings {
            for m in job.drain() {
                match m {
                    PingMsg::Targets(t) => apply_ping_targets(&mut self.pings, &t),
                    PingMsg::Round(r) => apply_ping_round(&mut self.pings, &r),
                }
            }
        }
    }

    /// Starts what is due: pings and traffic after each adapter read, and the periodic
    /// reads (adapter included) every [`PERIODIC`]. Does nothing unless started.
    pub fn on_tick(&mut self, now: Instant, runner: &Runner) {
        if !self.running {
            return;
        }
        if std::mem::take(&mut self.net_pending) {
            self.start_net(runner);
        }
        if self.next_periodic.is_none_or(|t| now >= t) {
            self.start_periodic(runner);
            self.next_periodic = Some(now + PERIODIC);
        }
    }

    /// `r`: reads the public IP, EDID and the periodic feeds (adapter included) again, and
    /// starts the live feeds if they are not running. Values stay on screen until the new
    /// ones arrive; jobs still running are left alone.
    pub fn refresh_all(&mut self, runner: &Runner) {
        self.running = true;
        let j = &mut self.jobs;
        once(&mut j.public_ip, runner, || {
            Ok(pnet::public_ip(PUBLIC_IP_TIMEOUT))
        });
        once(&mut j.edid, runner, || {
            edid_source::list(false).map(edid_summaries)
        });
        if j.telemetry.is_none() {
            j.telemetry = Some(sample_every(
                runner,
                Duration::from_secs(1),
                TelemetrySampler::new,
                TelemetrySampler::sample,
            ));
        }
        if j.top.is_none() {
            j.top = Some(sample_every(
                runner,
                Duration::from_secs(2),
                TopSampler::new,
                |s| s.sample(TOP_COUNT),
            ));
        }
        self.start_periodic(runner);
    }

    /// Cancels every job; nothing starts again until [`Feeds::refresh_all`].
    pub fn stop(&mut self) {
        self.jobs = Jobs::default();
        self.running = false;
    }

    /// Adapter (a replugged cable or a new gateway shows up here), audio, audio
    /// services, displays and NDI, each unless its last read still runs.
    fn start_periodic(&mut self, runner: &Runner) {
        let j = &mut self.jobs;
        once(&mut j.adapter, runner, || {
            let iface = crate::cli::env::load_config().ok().and_then(|c| c.iface);
            pnet::default_adapter(iface.as_deref())
        });
        once(&mut j.audio, runner, psys::audio_devices);
        once(&mut j.audio_services, runner, psys::audio_services);
        once(&mut j.displays, runner, psys::displays);
        if self.ndi_on {
            once(&mut self.jobs.ndi, runner, ndi::services);
        }
    }

    /// Turns the NDI feed on (read at once when the feeds run) or off (its job is
    /// cancelled and nothing is read until it is on again).
    pub fn set_ndi(&mut self, on: bool, runner: &Runner) {
        if self.ndi_on == on {
            return;
        }
        self.ndi_on = on;
        if on {
            if self.running {
                once(&mut self.jobs.ndi, runner, ndi::services);
            }
        } else {
            self.jobs.ndi = None;
            self.ndi = Slot::Loading;
        }
    }

    /// The gateway the pings use (the last one known).
    pub fn gateway(&self) -> Option<Ipv4Addr> {
        self.last_gateway
    }

    /// Follows `[tui] watch` after a settings change: the pings restart only if the
    /// target list changed (hosts that stay keep their history). Before the first adapter
    /// read nothing runs yet and [`Feeds::start_net`] will use the new list.
    pub fn set_watch(&mut self, cfg: &TuiConfig, runner: &Runner) {
        self.cfg.watch = cfg.watch.clone();
        if self.running && self.jobs.pings.is_some() {
            self.retarget_pings(runner, self.last_gateway);
        }
    }

    /// Pings `watch_targets` for `gateway`: a changed list restarts the job (tracks of
    /// hosts still in it keep their history), an unchanged one only starts a missing job.
    fn retarget_pings(&mut self, runner: &Runner, gateway: Option<Ipv4Addr>) {
        let targets = watch_targets(&self.cfg, gateway);
        let same = self.pings.iter().map(|t| &t.host).eq(targets.iter());
        if !same || self.jobs.pings.is_none() {
            if !same {
                let mut old = std::mem::take(&mut self.pings);
                self.pings = targets
                    .iter()
                    .map(|h| match old.iter().position(|t| &t.host == h) {
                        Some(i) => old.swap_remove(i),
                        None => PingTrack::new(h.clone()),
                    })
                    .collect();
            }
            self.jobs.pings = Some(start_pings(runner, targets));
        }
    }

    /// After an adapter read: pings to the targets (restarted when they changed, e.g. a
    /// new gateway) and traffic on the adapter (restarted when its name changed).
    fn start_net(&mut self, runner: &Runner) {
        let gateway = net_gateway(&self.adapter, self.last_gateway);
        self.last_gateway = gateway;
        self.retarget_pings(runner, gateway);
        let adapter = self.adapter.ready();
        let Some(adapter) = adapter.cloned() else {
            return;
        };
        let changed = self.traffic_adapter.as_deref() != Some(adapter.name.as_str());
        if changed {
            self.traffic = None;
            self.rx_hist = History::new(TRAFFIC_HISTORY);
            self.tx_hist = History::new(TRAFFIC_HISTORY);
            self.traffic_adapter = Some(adapter.name.clone());
        }
        if changed || self.jobs.traffic.is_none() {
            self.jobs.traffic = Some(sample_every(
                runner,
                Duration::from_secs(1),
                move || TrafficMeter::new(adapter.clone()),
                TrafficMeter::sample,
            ));
        }
    }
}

/// The gateway pings target: the adapter's, or after a failed read the last one known,
/// so a transient error does not rebuild the pings (and wipe their history).
fn net_gateway(adapter: &Slot<Adapter>, last: Option<Ipv4Addr>) -> Option<Ipv4Addr> {
    match adapter {
        Slot::Ready(a) => a.gateways.first().copied(),
        Slot::Loading | Slot::Failed(_) => last,
    }
}

/// Starts `f` on the runner unless `job` still runs; errors carry [`error_text`].
fn once<T, F>(job: &mut Option<Job<Msg<T>>>, runner: &Runner, f: F)
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    if job.is_none() {
        *job = Some(runner.run(move |_| f().map_err(|e| Error::Other(error_text(&e)))));
    }
}

/// Moves a one-shot job's result into its slot; `true` when it finished.
fn poll_once<T>(job: &mut Option<Job<Msg<T>>>, slot: &mut Slot<T>) -> bool {
    let Some(j) = job else {
        return false;
    };
    let mut finished = false;
    for m in j.drain() {
        if let Msg::Finished(r) = m {
            *slot = Slot::from_result(r);
            finished = true;
        }
    }
    if finished {
        *job = None;
    }
    finished
}

/// Hands a live job's samples and errors to `apply`. Errors do not end the job (see
/// [`sample_every`]), so the next good sample recovers the feed.
fn poll_live<S>(
    job: &Option<Job<LiveMsg<S>>>,
    mut apply: impl FnMut(std::result::Result<S, String>),
) {
    for m in job.as_ref().map(Job::drain).unwrap_or_default() {
        match m {
            LiveMsg::Sample(s) => apply(Ok(s)),
            LiveMsg::Failed(e) => apply(Err(e)),
        }
    }
}

/// A blocking sampler on a fixed schedule: `open`, then `sample` every `every` (missed
/// ticks are skipped) until cancelled. An error is posted as [`LiveMsg::Failed`] and the
/// sampler is opened again at the next tick (a transient WMI/PDH hiccup, a pulled
/// cable), except [`Error::Unsupported`], which ends the job: retrying cannot help.
pub(crate) fn sample_every<S, P, O, F>(
    runner: &Runner,
    every: Duration,
    mut open: O,
    mut sample: F,
) -> Job<LiveMsg<S>>
where
    S: Send + 'static,
    O: FnMut() -> Result<P> + Send + 'static,
    F: FnMut(&mut P) -> Result<S> + Send + 'static,
{
    runner.spawn_blocking(move |tx: Sender<LiveMsg<S>>| {
        let mut sampler: Option<P> = None;
        let mut due = Instant::now();
        loop {
            let r = match sampler.as_mut() {
                Some(p) => sample(p).map(Some),
                // The first sample measures from the open: nothing to post yet.
                None => open().map(|p| {
                    sampler = Some(p);
                    None
                }),
            };
            match r {
                Ok(None) => {}
                Ok(Some(s)) => {
                    if !tx.send(LiveMsg::Sample(s)) {
                        return;
                    }
                }
                Err(e) => {
                    sampler = None;
                    let fatal = matches!(e, Error::Unsupported);
                    if !tx.send(LiveMsg::Failed(error_text(&e))) || fatal {
                        return;
                    }
                }
            }
            due = next_due(due, every, Instant::now());
            while Instant::now() < due {
                if tx.cancelled() {
                    return;
                }
                std::thread::sleep(CANCEL_CHECK.min(due.saturating_duration_since(Instant::now())));
            }
        }
    })
}

/// The next tick after `due` on a fixed `every` schedule, skipping the ticks `now`
/// already passed.
fn next_due(due: Instant, every: Duration, now: Instant) -> Instant {
    let mut next = due + every;
    while next <= now {
        next += every;
    }
    next
}

/// Resolves `hosts` (blocking DNS, off the async workers), then pings them all every
/// second.
pub(crate) fn start_pings(runner: &Runner, hosts: Vec<String>) -> Job<PingMsg> {
    runner.spawn(|tx| async move {
        let names = hosts.clone();
        let targets = tokio::task::spawn_blocking(move || pnet::ping_targets(&hosts))
            .await
            .unwrap_or_else(|_| names.into_iter().map(|h| (h, None)).collect());
        if !tx.send(PingMsg::Targets(targets.clone())) {
            return;
        }
        let start = Instant::now();
        let mut failures = vec![0u64; targets.len()];
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        // A round that outlasts the second (timeouts) delays the next instead of firing
        // the missed ones back to back.
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let round = pnet::ping_round(&targets, &mut failures, start).await;
            if !tx.send(PingMsg::Round(round)) {
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use avlt_core::config::TuiConfig;
    use avlt_core::net::model::{PingHost, PingRound};

    use super::*;
    use crate::jobs::{NoWake, Runner};

    #[test]
    fn watch_targets_default() {
        let cfg = TuiConfig::default();
        let gw = Some(Ipv4Addr::new(192, 168, 1, 1));
        assert_eq!(watch_targets(&cfg, gw), ["192.168.1.1", "1.1.1.1"]);
        assert_eq!(watch_targets(&cfg, None), ["1.1.1.1"]);
        let cfg = TuiConfig {
            watch: Some(vec!["a".into()]),
            ..TuiConfig::default()
        };
        assert_eq!(watch_targets(&cfg, gw), ["192.168.1.1", "a"]);
        assert_eq!(watch_targets(&cfg, None), ["a"]);
        // The gateway is not pinged twice when the config also lists it.
        let cfg = TuiConfig {
            watch: Some(vec!["192.168.1.1".into(), "a".into(), " a ".into()]),
            ..TuiConfig::default()
        };
        assert_eq!(watch_targets(&cfg, gw), ["192.168.1.1", "a"]);
        // An empty list means the gateway only (or nothing without one).
        let cfg = TuiConfig {
            watch: Some(vec![]),
            ..TuiConfig::default()
        };
        assert_eq!(watch_targets(&cfg, gw), ["192.168.1.1"]);
        assert!(watch_targets(&cfg, None).is_empty());
    }

    fn round(ms: Option<u64>) -> PingRound {
        PingRound {
            elapsed_s: 0.0,
            hosts: vec![PingHost {
                host: "1.1.1.1".into(),
                ip: Some(Ipv4Addr::new(1, 1, 1, 1)),
                online: ms.is_some(),
                latency_ms: ms,
                failures: 0,
            }],
        }
    }

    #[test]
    fn ping_track_counts_loss() {
        let mut tracks = vec![PingTrack::new("1.1.1.1".into())];
        for r in [round(Some(12)), round(None), round(None)] {
            apply_ping_round(&mut tracks, &r);
        }
        let t = &tracks[0];
        assert_eq!(t.sent, 3);
        assert_eq!(t.lost, 2);
        assert_eq!(t.last_ms, None);
        assert_eq!(t.ip, Some(Ipv4Addr::new(1, 1, 1, 1)));
        assert_eq!(t.hist.values().len(), 3);
        assert!(t.hist.last().unwrap().is_nan());
    }

    #[test]
    fn ping_timeout_pushes_nan() {
        let mut t = PingTrack::new("h".into());
        t.record(Some(5.0));
        t.record(None);
        assert!(t.hist.values().last().unwrap().is_nan());
        assert_eq!(t.lost, 1);
        assert_eq!(t.hist.max(), 5.0);
    }

    // Linux has none of these; Windows reads the real machine.
    #[cfg(not(windows))]
    #[test]
    fn feeds_unsupported_become_failed() {
        let runner = Runner::new(Arc::new(NoWake), "t").unwrap();
        let mut feeds = Feeds::start(&runner, &TuiConfig::default());
        fn failed(f: &Feeds) -> [Option<&str>; 3] {
            [f.telemetry.failed(), f.adapter.failed(), f.edid.failed()]
        }
        let end = Instant::now() + Duration::from_secs(2);
        while failed(&feeds).iter().any(Option::is_none) && Instant::now() < end {
            feeds.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        for f in failed(&feeds) {
            assert_eq!(f, Some(UNSUPPORTED));
        }
        feeds.stop();
    }

    fn speed(down: f64, up: f64) -> SpeedSample {
        SpeedSample {
            elapsed_s: 1.0,
            adapter: "Ethernet".into(),
            down_bps: down,
            up_bps: up,
            total_down_bytes: 0,
            total_up_bytes: 0,
        }
    }

    #[test]
    fn traffic_error_then_recovery() {
        let mut f = Feeds::default();
        let apply =
            |f: &mut Feeds, r| apply_traffic(&mut f.traffic, &mut f.rx_hist, &mut f.tx_hist, r);
        apply(&mut f, Ok(speed(10.0, 2.0)));
        apply(&mut f, Err("unplugged".to_string()));
        assert!(f.traffic.is_none(), "an error clears the rate");
        assert_eq!(f.rx_hist.points(), [(299.0, 10.0)], "and keeps the graph");
        apply(&mut f, Ok(speed(30.0, 4.0)));
        assert_eq!(f.rx_hist.points(), [(298.0, 10.0), (299.0, 30.0)]);
        assert_eq!(f.tx_hist.last(), Some(4.0));
        assert_eq!(f.traffic.map(|s| s.down_bps), Some(30.0));
    }

    #[test]
    fn telemetry_error_then_recovery() {
        let mut f = Feeds::default();
        let t = Telemetry {
            time: "12:00:00".into(),
            cpu_pct: 42.0,
            cpu_per_core: Vec::new(),
            ram_used_bytes: 1,
            ram_total_bytes: 2,
            ram_pct: 50.0,
            gpu_pct: None,
            disk_used_bytes: 1,
            disk_total_bytes: 2,
            disk_pct: 50.0,
            net_adapter: None,
            net_down_bytes_per_s: 0.0,
            net_up_bytes_per_s: 0.0,
        };
        apply_telemetry(&mut f.telemetry, &mut f.cpu_hist, Ok(t.clone()));
        assert_eq!(f.telemetry.ready().map(|t| t.cpu_pct), Some(42.0));
        apply_telemetry(&mut f.telemetry, &mut f.cpu_hist, Err("gone".into()));
        assert_eq!(f.telemetry.failed(), Some("gone"));
        assert_eq!(f.cpu_hist.last(), Some(42.0));
        // The next good sample recovers.
        let next = Telemetry { cpu_pct: 7.0, ..t };
        apply_telemetry(&mut f.telemetry, &mut f.cpu_hist, Ok(next));
        assert_eq!(f.telemetry.ready().map(|t| t.cpu_pct), Some(7.0));
        assert_eq!(f.cpu_hist.points(), [(148.0, 42.0), (149.0, 7.0)]);
    }

    #[test]
    fn ping_targets_set_addresses() {
        let mut tracks = vec![PingTrack::new("gw".into()), PingTrack::new("x".into())];
        apply_ping_targets(
            &mut tracks,
            &[
                ("x".into(), None),
                ("gw".into(), Some(Ipv4Addr::new(10, 0, 0, 1))),
            ],
        );
        assert_eq!(tracks[0].ip, Some(Ipv4Addr::new(10, 0, 0, 1)));
        assert_eq!(tracks[1].ip, None);
        assert_eq!(tracks[0].sent, 0);
    }

    #[test]
    fn unsupported_text() {
        assert_eq!(error_text(&Error::Unsupported), UNSUPPORTED);
        assert_eq!(error_text(&Error::Other("boom".into())), "boom");
        assert_eq!(Slot::<u8>::default(), Slot::Loading);
        assert_eq!(Slot::from_result(Ok::<u8, String>(1)).ready(), Some(&1));
    }

    #[test]
    fn edid_summaries_skip_displays_without_edid() {
        let dev = |index, edid: Vec<u8>| DisplayDevice {
            index,
            name: format!("Monitor {index}"),
            instance_id: String::new(),
            active: true,
            source: edid_source::EdidSource::Registry,
            edid,
        };
        let s = edid_summaries(vec![dev(1, Vec::new()), dev(2, vec![0u8; 128])]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].index, 2);
        assert_eq!(s[0].name, "Monitor 2");
        assert_eq!(s[0].resolved.display, Some(2));
        assert!(!s[0].findings.is_empty());
    }

    #[test]
    fn failed_adapter_read_keeps_the_last_gateway() {
        use avlt_core::net::model::AdapterKind;
        let gw = Ipv4Addr::new(192, 168, 1, 1);
        let adapter = |gateways: Vec<Ipv4Addr>| Adapter {
            name: "Ethernet".into(),
            description: String::new(),
            index: 1,
            kind: AdapterKind::Ethernet,
            up: true,
            mac: None,
            ipv4: Vec::new(),
            gateways,
            dns: Vec::new(),
            dhcp: true,
            link_speed_bps: None,
            metric: 1,
        };
        assert_eq!(net_gateway(&Slot::Ready(adapter(vec![gw])), None), Some(gw));
        assert_eq!(
            net_gateway(&Slot::Failed("hiccup".into()), Some(gw)),
            Some(gw)
        );
        // A successful read without a gateway does drop it.
        assert_eq!(
            net_gateway(&Slot::Ready(adapter(Vec::new())), Some(gw)),
            None
        );
    }

    #[test]
    fn next_due_keeps_a_fixed_schedule() {
        let t0 = Instant::now();
        let s = Duration::from_secs(1);
        assert_eq!(next_due(t0, s, t0 + Duration::from_millis(300)), t0 + s);
        // A slow sample skips the missed ticks instead of drifting.
        assert_eq!(
            next_due(t0, s, t0 + Duration::from_millis(2500)),
            t0 + 3 * s
        );
        assert_eq!(next_due(t0, s, t0 + s), t0 + 2 * s);
    }

    #[test]
    fn set_watch_keeps_unchanged_histories() {
        let runner = Runner::new(Arc::new(NoWake), "t").unwrap();
        let gw = Ipv4Addr::new(10, 0, 0, 1);
        let mut feeds = Feeds {
            running: true,
            last_gateway: Some(gw),
            cfg: TuiConfig {
                watch: Some(vec!["a".into()]),
                ..TuiConfig::default()
            },
            ..Feeds::default()
        };
        feeds.pings = vec![
            PingTrack::new("10.0.0.1".into()),
            PingTrack::new("a".into()),
        ];
        for t in &mut feeds.pings {
            t.record(Some(5.0));
            t.record(Some(6.0));
        }
        feeds.jobs.pings = Some(start_pings(&runner, Vec::new()));
        let more = TuiConfig {
            watch: Some(vec!["a".into(), "b".into()]),
            ..TuiConfig::default()
        };
        feeds.set_watch(&more, &runner);
        let hosts: Vec<_> = feeds.pings.iter().map(|t| t.host.as_str()).collect();
        assert_eq!(hosts, ["10.0.0.1", "a", "b"]);
        let lens: Vec<_> = feeds.pings.iter().map(|t| t.hist.values().len()).collect();
        assert_eq!(lens, [2, 2, 0]);
        // Removing a target drops only its track; the same list restarts nothing.
        let fewer = TuiConfig {
            watch: Some(vec!["b".into()]),
            ..TuiConfig::default()
        };
        feeds.set_watch(&fewer, &runner);
        let hosts: Vec<_> = feeds.pings.iter().map(|t| t.host.as_str()).collect();
        assert_eq!(hosts, ["10.0.0.1", "b"]);
        assert_eq!(feeds.pings[0].hist.values().len(), 2);
    }

    #[test]
    fn default_feeds_start_nothing() {
        let runner = Runner::new(Arc::new(NoWake), "t").unwrap();
        let mut feeds = Feeds::default();
        feeds.on_tick(Instant::now(), &runner);
        assert!(feeds.jobs.adapter.is_none() && feeds.jobs.audio.is_none());
    }

    // Linux: no adapter, so no gateway.
    #[cfg(not(windows))]
    #[test]
    fn pings_start_after_the_adapter_and_stop() {
        let runner = Runner::new(Arc::new(NoWake), "t").unwrap();
        let mut feeds = Feeds::start(&runner, &TuiConfig::default());
        let end = Instant::now() + Duration::from_secs(2);
        while feeds.adapter == Slot::Loading && Instant::now() < end {
            feeds.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(feeds.pings.is_empty(), "pings wait for the adapter");
        feeds.on_tick(Instant::now(), &runner);
        // No adapter on Linux: no gateway, only the fallback target.
        let hosts: Vec<_> = feeds.pings.iter().map(|t| t.host.as_str()).collect();
        assert_eq!(hosts, ["1.1.1.1"]);
        let end = Instant::now() + Duration::from_secs(3);
        while feeds.pings[0].sent == 0 && Instant::now() < end {
            feeds.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        let t = &feeds.pings[0];
        assert!(t.sent >= 1, "a round arrived");
        assert_eq!(t.ip, Some(Ipv4Addr::new(1, 1, 1, 1)));
        // The adapter is read again with the periodic feeds.
        let end = Instant::now() + Duration::from_secs(2);
        while feeds.jobs.adapter.is_some() && Instant::now() < end {
            feeds.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        feeds.on_tick(Instant::now() + PERIODIC, &runner);
        assert!(feeds.jobs.adapter.is_some(), "adapter re-read");
        feeds.stop();
        feeds.on_tick(Instant::now() + PERIODIC * 2, &runner);
        assert!(feeds.jobs.pings.is_none() && feeds.jobs.audio.is_none());
    }
}
