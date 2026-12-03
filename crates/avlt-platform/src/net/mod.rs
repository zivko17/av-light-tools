//! Network access (adapters, ICMP, neighbours, TCP, traffic, IP config).
//!
//! The async functions need a Tokio runtime with blocking threads (`spawn_blocking`).

pub mod adapters;
pub mod http;
pub mod icmp;
pub mod monitor;
pub mod neighbors;
pub mod setip;
#[cfg(windows)]
mod sockaddr;
pub mod tcp;
pub mod traffic;

use std::collections::HashMap;
use std::net::{Ipv4Addr, ToSocketAddrs};
use std::time::Duration;

use avlt_core::net::model::{ScanHost, ScanResult, VendorSource, WhoIsOn};
use avlt_core::net::{hosts_in, oui_vendor};

use crate::{Error, Result};

pub use adapters::{active_adapters, adapters, default_adapter, find_adapter, setip_adapter};
pub use http::{public_ip, vendor_online};
pub use icmp::{ping, sweep, sweep_each};
pub use monitor::{TrafficMeter, latency_ms, ping_round, ping_targets};
pub use neighbors::{hostname, neighbors};
pub use setip::{
    apply_ip_target, flush_dns, restart_adapter, set_dhcp, set_static, wait_for_change,
};
pub use tcp::{port_scan, tcp_open};
pub use traffic::{connections, traffic};

/// Ping timeout of `net scan` and `net whoison`.
pub const PING_TIMEOUT: Duration = Duration::from_millis(1000);
/// Pings in flight during `net scan`.
pub const SCAN_CONCURRENCY: usize = 64;
/// Reverse DNS timeout per host (NetMaint ScanPage).
pub const HOSTNAME_TIMEOUT: Duration = Duration::from_millis(700);
/// TCP connect timeout of `net portcheck` / `net portscan`.
pub const TCP_TIMEOUT: Duration = Duration::from_millis(1000);

/// winget package of the Ookla Speedtest CLI.
pub const SPEEDTEST_WINGET: &str = "Ookla.Speedtest.CLI";

/// Runs the Ookla Speedtest CLI (about 30 s) and returns its JSON result. Killed as
/// soon as `cancel` is set.
pub fn speedtest(cancel: &std::sync::atomic::AtomicBool) -> Result<serde_json::Value> {
    let exe = crate::process::find_tool("speedtest", SPEEDTEST_WINGET)?;
    let (code, text) = crate::process::output_cancellable(
        &exe,
        &["--accept-license", "--accept-gdpr", "--format=json"],
        cancel,
    )?;
    if code != 0 {
        return Err(Error::Other(format!(
            "speedtest failed with exit code {code}: {}",
            text.trim()
        )));
    }
    avlt_core::net::format::parse_speedtest(&text)
}

/// IPv4 address of `host`: a literal, or the first IPv4 its name resolves to.
pub fn resolve_ipv4(host: &str) -> Result<Ipv4Addr> {
    let host = host.trim();
    if let Ok(ip) = host.parse() {
        return Ok(ip);
    }
    let unresolved = || Error::InvalidInput(format!("cannot resolve '{host}' to an IPv4 address"));
    if host.is_empty() {
        return Err(unresolved());
    }
    (host, 0)
        .to_socket_addrs()
        .map_err(|_| unresolved())?
        .find_map(|a| match a.ip() {
            std::net::IpAddr::V4(v4) => Some(v4),
            std::net::IpAddr::V6(_) => None,
        })
        .ok_or_else(unresolved)
}

/// Progress of a streaming scan, for live UIs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanEvent {
    /// `done` of `total` pings have finished.
    Progress { done: usize, total: usize },
    /// A host answered the ping.
    Alive { ip: Ipv4Addr, latency_ms: u64 },
    /// A host's name lookup finished: the same entry that ends up in the result.
    Resolved(ScanHost),
}

fn millis(rtt: Duration) -> u64 {
    u64::try_from(rtt.as_millis()).unwrap_or(u64::MAX)
}

/// Ping sweep of `network/prefix` (64 in flight, 1000 ms timeout), then one read of the
/// neighbour table for MACs, the OUI table for vendors and reverse DNS for names.
pub async fn scan(
    network: Ipv4Addr,
    prefix: u8,
    mut progress: impl FnMut(usize, usize),
) -> Result<ScanResult> {
    scan_stream(network, prefix, |event| {
        if let ScanEvent::Progress { done, total } = event {
            progress(done, total);
        }
    })
    .await
}

/// [`scan`] that reports every step as it happens: a `Progress` per finished ping, an
/// `Alive` per answer, then a `Resolved` per host as its reverse DNS lookup ends.
/// Exactly one `Resolved` is sent per alive host, including on DNS timeout or failure
/// (then without a name), and the result holds one entry per alive host in address order.
pub async fn scan_stream(
    network: Ipv4Addr,
    prefix: u8,
    mut on_event: impl FnMut(ScanEvent),
) -> Result<ScanResult> {
    if !cfg!(windows) {
        return Err(Error::Unsupported);
    }
    let targets: Vec<Ipv4Addr> = hosts_in(network, prefix).collect();
    let alive = sweep_each(
        &targets,
        PING_TIMEOUT,
        SCAN_CONCURRENCY,
        |done, total, hit| {
            on_event(ScanEvent::Progress { done, total });
            if let Some((ip, rtt)) = hit {
                on_event(ScanEvent::Alive {
                    ip,
                    latency_ms: millis(rtt),
                });
            }
        },
    )
    .await;
    let table = neighbors().unwrap_or_default();
    let own: HashMap<Ipv4Addr, Option<String>> = adapters()
        .unwrap_or_default()
        .into_iter()
        .flat_map(|a| {
            let mac = a.mac.clone();
            a.ipv4.into_iter().map(move |c| (c.address, mac.clone()))
        })
        .collect();

    let rtts: HashMap<Ipv4Addr, Duration> = alive.iter().copied().collect();
    let make_host = |ip: Ipv4Addr, name: Option<String>| {
        let mac = table
            .get(&ip)
            .cloned()
            .or_else(|| own.get(&ip).cloned().flatten());
        ScanHost {
            ip,
            vendor: mac.as_deref().and_then(oui_vendor).map(str::to_string),
            mac,
            hostname: name,
            latency_ms: rtts.get(&ip).copied().map_or(0, millis),
            this_pc: own.contains_key(&ip),
        }
    };
    let mut names = tokio::task::JoinSet::new();
    for &(ip, _) in &alive {
        names.spawn(async move { (ip, hostname(ip, HOSTNAME_TIMEOUT).await) });
    }
    let mut resolved: HashMap<Ipv4Addr, ScanHost> = HashMap::new();
    while let Some(joined) = names.join_next().await {
        // A failed lookup task is skipped here; its host is added without a name below.
        if let Ok((ip, name)) = joined {
            let host = make_host(ip, name);
            on_event(ScanEvent::Resolved(host.clone()));
            resolved.insert(ip, host);
        }
    }

    let mut hosts = Vec::with_capacity(alive.len());
    for &(ip, _) in &alive {
        let host = match resolved.remove(&ip) {
            Some(host) => host,
            None => {
                let host = make_host(ip, None);
                on_event(ScanEvent::Resolved(host.clone()));
                host
            }
        };
        hosts.push(host);
    }
    Ok(ScanResult {
        network: format!("{network}/{prefix}"),
        scanned: targets.len(),
        hosts,
    })
}

/// MAC and vendor of `ip` (NetTools.ps1 `whoison`): ping once to fill the neighbour
/// table, read it, then the embedded OUI table, then api.macvendors.com if `online`.
pub async fn whoison(ip: Ipv4Addr, online: bool) -> Result<WhoIsOn> {
    if !cfg!(windows) {
        return Err(Error::Unsupported);
    }
    let _ = ping(ip, PING_TIMEOUT).await;
    let mac = match neighbors()?.remove(&ip) {
        Some(mac) => Some(mac),
        // The neighbour table never lists this PC's own addresses.
        None => adapters()?
            .into_iter()
            .find(|a| a.ipv4.iter().any(|c| c.address == ip))
            .and_then(|a| a.mac),
    };
    let (vendor, vendor_source) = match mac.as_deref() {
        None => (None, None),
        Some(m) => match oui_vendor(m) {
            Some(v) => (Some(v.to_string()), Some(VendorSource::Oui)),
            None if online => {
                let m = m.to_string();
                let found =
                    tokio::task::spawn_blocking(move || vendor_online(&m, Duration::from_secs(4)))
                        .await
                        .ok()
                        .flatten();
                let source = found.as_ref().map(|_| VendorSource::Api);
                (found, source)
            }
            None => (None, None),
        },
    };
    Ok(WhoIsOn {
        ip,
        mac,
        vendor,
        vendor_source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_literal_and_localhost() {
        assert_eq!(
            resolve_ipv4(" 10.0.0.1 ").unwrap(),
            Ipv4Addr::new(10, 0, 0, 1)
        );
        assert_eq!(resolve_ipv4("localhost").unwrap(), Ipv4Addr::LOCALHOST);
    }

    #[test]
    fn resolve_garbage_is_invalid_input() {
        for bad in ["", "999.1.1.1", "no such host.invalid"] {
            let err = resolve_ipv4(bad).unwrap_err();
            assert!(matches!(err, Error::InvalidInput(_)), "{bad}: {err:?}");
        }
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn scan_stream_is_unsupported_off_windows() {
        let mut events = 0;
        let r = scan_stream(Ipv4Addr::new(192, 168, 1, 0), 24, |_| events += 1).await;
        assert!(matches!(r, Err(Error::Unsupported)));
        assert_eq!(events, 0);
    }

    #[cfg(not(windows))]
    #[tokio::test]
    async fn scan_and_whoison_are_unsupported_off_windows() {
        let r = scan(Ipv4Addr::new(192, 168, 1, 0), 24, |_, _| {}).await;
        assert!(matches!(r, Err(Error::Unsupported)));
        let w = whoison(Ipv4Addr::new(192, 168, 1, 1), false).await;
        assert!(matches!(w, Err(Error::Unsupported)));
    }
}
