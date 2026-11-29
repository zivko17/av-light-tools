//! The mockup's data as feeds and a finished scan, for tests and the screen printer.

use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use avlt_core::edid::check::check;
use avlt_core::net::model::{Adapter, AdapterKind, Ipv4Cidr, ScanHost, SpeedSample};
use avlt_core::sys::model::{
    AudioDevice, AudioFlow, AudioReport, Display, DisplayMode, ProcessInfo, ServiceStatus,
    Telemetry, TopSample,
};
use avlt_platform::edid_source::ResolvedEdid;
use avlt_platform::ndi::{NdiProcess, NdiService, NdiServices};
use avlt_platform::net::ScanEvent;

use super::scan::ScanState;
use crate::tui::feeds::{EdidSummary, Feeds, PingTrack, Slot};

fn ip(a: u8, b: u8, c: u8, d: u8) -> Ipv4Addr {
    Ipv4Addr::new(a, b, c, d)
}

/// A smooth-ish wave for the graphs.
fn wave(n: usize, seed: f64, base: f64, amp: f64) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let x = i as f64;
            (base + amp * ((x * 0.09 + seed).sin() * 0.65 + (x * 0.031 + seed * 2.0).sin() * 0.35))
                .max(0.0)
        })
        .collect()
}

pub fn adapter() -> Adapter {
    Adapter {
        name: "Ethernet 2".into(),
        description: "Intel I225-V".into(),
        index: 7,
        kind: AdapterKind::Ethernet,
        up: true,
        mac: Some("A4-BB-6D-12-9F-30".into()),
        ipv4: vec![Ipv4Cidr {
            address: ip(192, 168, 1, 42),
            prefix: 24,
        }],
        gateways: vec![ip(192, 168, 1, 1)],
        dns: vec![IpAddr::V4(ip(1, 1, 1, 1)), IpAddr::V4(ip(8, 8, 8, 8))],
        dhcp: false,
        link_speed_bps: Some(1_000_000_000),
        metric: 25,
    }
}

fn track(host: &str, addr: Ipv4Addr, seed: f64, base: f64) -> PingTrack {
    let mut t = PingTrack::new(host.into());
    t.ip = Some(addr);
    for v in wave(40, seed, base, base / 3.0) {
        t.record(Some(v.round().max(base.floor())));
    }
    t.record(Some(base));
    t
}

/// A 128-byte EDID 1.4 base block: `mfg` PnP ID, product, year and monitor name.
fn edid_bytes(mfg: &str, product: u16, year: u16, name: &str) -> Vec<u8> {
    let mut b = [0u8; 128];
    b[0..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
    let l: Vec<u16> = mfg.bytes().map(|c| u16::from(c - b'A' + 1)).collect();
    let id = (l[0] << 10) | (l[1] << 5) | l[2];
    b[8..10].copy_from_slice(&id.to_be_bytes());
    b[10..12].copy_from_slice(&product.to_le_bytes());
    b[16] = 10;
    b[17] = u8::try_from(year - 1990).unwrap();
    b[18] = 1;
    b[19] = 4;
    b[20] = 0xA5;
    b[21] = 60;
    b[22] = 34;
    b[23] = 120;
    b[24] = 0x0A;
    // 1920x1080@60 preferred timing.
    b[54..72].copy_from_slice(&[
        0x02, 0x3A, 0x80, 0x18, 0x71, 0x38, 0x2D, 0x40, 0x58, 0x2C, 0x45, 0x00, 0x0F, 0x28, 0x21,
        0x00, 0x00, 0x1E,
    ]);
    b[72..90].copy_from_slice(&[
        0, 0, 0, 0xFD, 0, 48, 76, 30, 140, 60, 0x01, 0x0A, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20,
    ]);
    b[90..95].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
    let mut text = [0x20u8; 13];
    for (i, c) in name.bytes().take(12).enumerate() {
        text[i] = c;
    }
    text[name.len().min(12)] = b'\n';
    b[95..108].copy_from_slice(&text);
    b[108..113].copy_from_slice(&[0, 0, 0, 0x10, 0]);
    let sum = b[..127].iter().fold(0u8, |s, &x| s.wrapping_add(x));
    b[127] = 0u8.wrapping_sub(sum);
    b.to_vec()
}

fn edid(index: usize, name: &str, mfg: &str, product: u16, year: u16) -> EdidSummary {
    let edid = avlt_core::edid::decode(&edid_bytes(mfg, product, year, name));
    let findings = check(&edid);
    EdidSummary {
        index,
        name: name.into(),
        active: true,
        resolved: ResolvedEdid {
            name: format!("display {index}"),
            display: Some(index),
            edid,
        },
        findings,
    }
}

/// Every feed `Ready` with the mockup's values.
pub fn feeds() -> Feeds {
    let mut f = Feeds::default();
    f.adapter = Slot::Ready(adapter());
    f.public_ip = Slot::Ready(Some("83.45.112.9".into()));
    let rx = wave(120, 1.0, 5.0e6, 3.0e6);
    let tx = wave(120, 4.0, 1.1e6, 0.8e6);
    for (r, t) in rx.iter().zip(&tx) {
        f.rx_hist.push(*r);
        f.tx_hist.push(*t);
    }
    f.traffic = Some(SpeedSample {
        elapsed_s: 120.0,
        adapter: "Ethernet 2".into(),
        down_bps: 6.025e6,
        up_bps: 1.2125e6,
        total_down_bytes: 0,
        total_up_bytes: 0,
    });
    f.pings = vec![
        track("192.168.1.1", ip(192, 168, 1, 1), 0.5, 1.0),
        track("192.168.1.20", ip(192, 168, 1, 20), 2.0, 1.0),
        track("192.168.1.60", ip(192, 168, 1, 60), 4.0, 2.0),
        track("1.1.1.1", ip(1, 1, 1, 1), 5.0, 12.0),
    ];
    let gb = 1u64 << 30;
    f.telemetry = Slot::Ready(Telemetry {
        time: "21:47:13".into(),
        cpu_pct: 42.0,
        cpu_per_core: Vec::new(),
        ram_used_bytes: gb * 184 / 10,
        ram_total_bytes: gb * 32,
        ram_pct: 58.0,
        gpu_pct: Some(71.0),
        disk_used_bytes: gb * 410,
        disk_total_bytes: gb * 466,
        disk_pct: 88.0,
        net_adapter: Some("Ethernet 2".into()),
        net_down_bytes_per_s: 0.0,
        net_up_bytes_per_s: 0.0,
    });
    for v in wave(150, 3.0, 40.0, 15.0) {
        f.cpu_hist.push(v);
    }
    let proc = |name: &str, cpu: f64, mb: u64, critical: bool| ProcessInfo {
        name: name.into(),
        pid: 1000,
        memory_bytes: mb * 1_000_000,
        cpu_pct: cpu,
        critical,
    };
    f.top = Slot::Ready(TopSample {
        time: "21:47:13".into(),
        interval_s: 2.0,
        total_memory_bytes: gb * 32,
        processes: vec![
            proc("Arena", 23.1, 2100, false),
            proc("NDI Studio Monitor", 6.4, 410, false),
            proc("obs64", 5.2, 780, false),
            proc("MsMpEng", 4.9, 260, true),
            proc("explorer", 0.4, 120, false),
        ],
    });
    let dev = |name: &str, flow, default| AudioDevice {
        name: name.into(),
        flow,
        default,
        id: String::new(),
    };
    f.audio = Slot::Ready(AudioReport {
        playback: vec![
            dev("Focusrite USB (2-3)", AudioFlow::Playback, true),
            dev("NVIDIA HDMI Audio", AudioFlow::Playback, false),
        ],
        recording: vec![dev("Dante Virtual Soundcard", AudioFlow::Recording, true)],
        default_volume_pct: Some(72.0),
        default_muted: Some(false),
    });
    let svc = |name: &str, status: &str| ServiceStatus {
        name: name.into(),
        status: status.into(),
        description: String::new(),
    };
    f.audio_services = Slot::Ready(vec![
        svc("Audiosrv", "Running"),
        svc("AudioEndpointBuilder", "Running"),
    ]);
    let mode = |w, h, hz| DisplayMode {
        width: w,
        height: h,
        refresh_hz: hz,
    };
    let display = |index, name: &str, primary, m| Display {
        index,
        device_name: format!(r"\\.\DISPLAY{index}"),
        name: name.into(),
        primary,
        current: Some(m),
        modes: Vec::new(),
    };
    f.displays = Slot::Ready(vec![
        display(1, "DELL U2723QE", true, mode(3840, 2160, 60)),
        display(2, "Barco E2 Input", false, mode(1920, 1080, 50)),
        display(3, "NovaStar MCTRL4K", false, mode(3840, 2160, 50)),
    ]);
    f.ndi = Slot::Ready(NdiServices {
        services: vec![NdiService {
            display_name: "NDI Access Manager".into(),
            status: "Running".into(),
            running: true,
        }],
        processes: vec![NdiProcess {
            name: "NDI Studio Monitor".into(),
            pid: 4242,
            memory_mb: 410.0,
        }],
    });
    f.edid = Slot::Ready(vec![
        edid(1, "DELL U2723QE", "DEL", 0x41A9, 2023),
        edid(2, "Barco E2 Input", "BCO", 0x0E21, 2019),
        edid(3, "NovaStar MCTRL4K", "NVS", 0x4000, 2021),
    ]);
    f
}

/// Every feed failed with `msg`.
pub fn failed_feeds(msg: &str) -> Feeds {
    let mut f = Feeds::default();
    let m = || msg.to_string();
    f.adapter = Slot::Failed(m());
    f.public_ip = Slot::Failed(m());
    f.telemetry = Slot::Failed(m());
    f.top = Slot::Failed(m());
    f.audio = Slot::Failed(m());
    f.audio_services = Slot::Failed(m());
    f.displays = Slot::Failed(m());
    f.ndi = Slot::Failed(m());
    f.edid = Slot::Failed(m());
    f
}

/// The mockup's hosts: (last octet, name, MAC, vendor, ms, open ports).
type Host = (
    u8,
    &'static str,
    &'static str,
    &'static str,
    u64,
    &'static [u16],
);

pub const HOSTS: [Host; 17] = [
    (
        1,
        "router-foh",
        "74:AC:B9:01:22:10",
        "Ubiquiti",
        1,
        &[22, 443],
    ),
    (2, "sw-stage", "00:1E:B6:3C:80:02", "Netgear AV", 1, &[80]),
    (
        20,
        "RESOLUME",
        "B4:2E:99:7A:10:20",
        "Gigabyte",
        0,
        &[80, 445],
    ),
    (21, "MEDIA-SRV", "B4:2E:99:7A:10:21", "Gigabyte", 0, &[445]),
    (30, "e2-main", "00:0E:D6:44:12:30", "Barco", 1, &[80]),
    (31, "pj-left", "00:0B:9D:10:AA:31", "Panasonic", 1, &[80]),
    (32, "pj-right", "00:0B:9D:10:AA:32", "Panasonic", 1, &[80]),
    (40, "nova-mctrl", "00:1C:C2:90:01:40", "NovaStar", 1, &[]),
    (
        50,
        "gma3-console",
        "00:0D:9E:12:34:50",
        "MA Lighting",
        0,
        &[],
    ),
    (51, "node-dmx-1", "00:50:C2:6B:01:51", "ETC", 1, &[80]),
    (60, "cl5-foh", "00:A0:DE:0F:00:60", "Yamaha", 2, &[]),
    (61, "rio-stage", "00:A0:DE:0F:00:61", "Yamaha", 2, &[]),
    (62, "ulxd-rx", "00:0E:DD:21:55:62", "Shure", 2, &[80]),
    (
        70,
        "ptz-stage-l",
        "00:1B:E9:66:12:70",
        "Panasonic",
        1,
        &[80],
    ),
    (
        71,
        "ptz-stage-r",
        "00:1B:E9:66:12:71",
        "Panasonic",
        38,
        &[80, 8080],
    ),
    (80, "atem-mini", "7C:2E:0D:00:A1:80", "Blackmagic", 1, &[]),
    (
        142,
        "iPhone-Andres",
        "F2:1A:3C:99:00:42",
        "(random)",
        64,
        &[],
    ),
];

/// The mockup's scan of 192.168.1.0/24, finished, with every host resolved.
pub fn scan_state() -> ScanState {
    let mut s = ScanState::fixed(Some((ip(192, 168, 1, 0), 24)), Vec::new());
    for (last, name, mac, vendor, ms, ports) in HOSTS {
        let addr = ip(192, 168, 1, last);
        s.apply(ScanEvent::Alive {
            ip: addr,
            latency_ms: ms,
        });
        s.apply(ScanEvent::Resolved(ScanHost {
            ip: addr,
            mac: Some(mac.into()),
            vendor: Some(vendor.into()),
            hostname: Some(name.into()),
            latency_ms: ms,
            this_pc: false,
        }));
        if let Some(row) = s.row_mut(addr)
            && !ports.is_empty()
        {
            row.ports = Some(ports.to_vec());
        }
    }
    s.apply(ScanEvent::Progress {
        done: 254,
        total: 254,
    });
    let now = Instant::now();
    s.started = Some(now - Duration::from_millis(1800));
    s.finished = Some(now);
    s
}
