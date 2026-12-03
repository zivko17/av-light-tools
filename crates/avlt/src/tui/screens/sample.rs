//! The mockup's data as feeds and a finished scan, for tests and the screen printer.

use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use avlt_core::edid::check::check;
use avlt_core::net::model::{Adapter, AdapterKind, Ipv4Cidr, ScanHost, SpeedSample};
use avlt_core::sys::model::{
    AudioDevice, AudioFlow, AudioFormat, AudioReport, Connector, CpuInfo, Display, DisplayMode,
    GpuInfo, OsInfo, ProcessInfo, RamInfo, ServiceStatus, SystemInfo, Telemetry, TopSample,
    UsbDevice, Volume,
};
use avlt_core::sys::process::is_protected_process;
use avlt_platform::edid_source::ResolvedEdid;
use avlt_platform::ndi::{NdiProcess, NdiService, NdiServices};
use avlt_platform::net::ScanEvent;

use super::scan::ScanState;
use super::system::Extras;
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

/// Sets byte 127 of `block` so it sums to 0.
fn fix_checksum(block: &mut [u8]) {
    let sum = block[..127].iter().fold(0u8, |s, &x| s.wrapping_add(x));
    block[127] = 0u8.wrapping_sub(sum);
}

/// The mockup's NovaStar MCTRL4K: a 256-byte EDID 1.4 (HDMI, no physical size) with
/// 3840×2160@60 native, a range descriptor, the name, standard and established timings,
/// and a CTA-861 rev 3 block with VICs, audio, an HDMI VSDB and a 2560×1440 DTD.
pub fn edid_256() -> Vec<u8> {
    let mut b = [0u8; 128];
    b[0..8].copy_from_slice(&[0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00]);
    b[8..10].copy_from_slice(&[0x3A, 0xD3]); // NVS
    b[10..12].copy_from_slice(&0x4000u16.to_le_bytes());
    b[12..16].copy_from_slice(&20_210_933u32.to_le_bytes());
    b[16] = 38;
    b[17] = 31; // 2021
    b[18] = 1;
    b[19] = 4;
    b[20] = 0xB2; // digital, 10 bpc, HDMI-a
    b[23] = 120;
    b[24] = 0x0A;
    b[25..35].copy_from_slice(&[0xEE, 0x91, 0xA3, 0x54, 0x4C, 0x99, 0x26, 0x0F, 0x50, 0x54]);
    b[35] = 0x21; // 640x480@60, 800x600@60
    b[36] = 0x08; // 1024x768@60
    b[38] = 0x81; // 1280x720@60 (16:9)
    b[39] = 0xC0;
    for i in (40..54).step_by(2) {
        b[i] = 0x01;
        b[i + 1] = 0x01;
    }
    // 3840x2160@60, 594 MHz.
    b[54..72].copy_from_slice(&[
        0x08, 0xE8, 0x00, 0x30, 0xF2, 0x70, 0x5A, 0x80, 0xB0, 0x58, 0x8A, 0x00, 0x50, 0x1D, 0x74,
        0x00, 0x00, 0x1E,
    ]);
    // Range 24-75 Hz, 15-135 kHz, 600 MHz.
    b[72..90].copy_from_slice(&[
        0, 0, 0, 0xFD, 0, 24, 75, 15, 135, 60, 0x00, 0x0A, 0x20, 0x20, 0x20, 0x20, 0x20, 0x20,
    ]);
    b[90..95].copy_from_slice(&[0, 0, 0, 0xFC, 0]);
    b[95..108].copy_from_slice(b"MCTRL4K\n     ");
    b[108..113].copy_from_slice(&[0, 0, 0, 0x10, 0]);
    b[126] = 1;
    fix_checksum(&mut b);

    let mut c = [0u8; 128];
    c[0] = 0x02;
    c[1] = 3;
    c[3] = 0xF1;
    let blocks: &[&[u8]] = &[
        &[0x4B, 97, 96, 95, 16, 31, 4, 19, 5, 20, 2, 17], // video
        &[0x23, 0x09, 0x07, 0x07],                        // LPCM 2 ch
        &[0x67, 0x03, 0x0C, 0x00, 0x10, 0x00, 0xB8, 0x3C], // HDMI VSDB
    ];
    let mut i = 4;
    for blk in blocks {
        c[i..i + blk.len()].copy_from_slice(blk);
        i += blk.len();
    }
    c[2] = u8::try_from(i).unwrap();
    // 2560x1440@60 CVT-RB, 241.5 MHz.
    c[i..i + 18].copy_from_slice(&[
        0x56, 0x5E, 0x00, 0xA0, 0xA0, 0xA0, 0x29, 0x50, 0x30, 0x20, 0x35, 0x00, 0x55, 0x50, 0x21,
        0x00, 0x00, 0x1A,
    ]);
    fix_checksum(&mut c);
    let mut out = b.to_vec();
    out.extend_from_slice(&c);
    out
}

/// An EDID summary of display `index` decoded from `raw`.
pub fn edid_summary(index: usize, name: &str, raw: &[u8]) -> EdidSummary {
    let edid = avlt_core::edid::decode(raw);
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

fn edid(index: usize, name: &str, mfg: &str, product: u16, year: u16) -> EdidSummary {
    edid_summary(index, name, &edid_bytes(mfg, product, year, name))
}

/// Every feed `Ready` with the mockup's values.
pub fn feeds() -> Feeds {
    let mut f = Feeds::default();
    f.adapter = Slot::Ready(adapter());
    f.public_ip = Slot::Ready(Some("83.45.112.9".into()));
    let rx = wave(120, 1.0, 40.0e6, 24.0e6);
    let tx = wave(120, 4.0, 8.8e6, 6.4e6);
    for (r, t) in rx.iter().zip(&tx) {
        f.rx_hist.push(*r);
        f.tx_hist.push(*t);
    }
    f.traffic = Some(SpeedSample {
        elapsed_s: 120.0,
        adapter: "Ethernet 2".into(),
        down_bps: 48.2e6,
        up_bps: 9.7e6,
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
        cpu_per_core: CORES.to_vec(),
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
    f.top = Slot::Ready(TopSample {
        time: "21:47:13".into(),
        interval_s: 2.0,
        total_memory_bytes: gb * 32,
        processes: processes(),
    });
    let dev =
        |name: &str, flow, default, format: Option<(u32, u16, u16)>, vol, muted| AudioDevice {
            name: name.into(),
            flow,
            default,
            id: String::new(),
            format: format.map(|(sample_rate_hz, bits, channels)| AudioFormat {
                sample_rate_hz,
                bits,
                channels,
            }),
            volume_pct: vol,
            muted,
        };
    f.audio = Slot::Ready(AudioReport {
        playback: vec![
            dev(
                "Focusrite USB (2-3)",
                AudioFlow::Playback,
                true,
                Some((48_000, 24, 2)),
                Some(72.0),
                Some(false),
            ),
            dev(
                "NVIDIA HDMI Audio",
                AudioFlow::Playback,
                false,
                Some((44_100, 16, 2)),
                Some(100.0),
                Some(true),
            ),
        ],
        recording: vec![dev(
            "Dante Virtual Soundcard",
            AudioFlow::Recording,
            true,
            Some((48_000, 24, 64)),
            None,
            None,
        )],
        default_volume_pct: Some(72.0),
        default_muted: Some(false),
    });
    let svc = |name: &str, status: &str, description: &str| ServiceStatus {
        name: name.into(),
        status: status.into(),
        description: description.into(),
    };
    f.audio_services = Slot::Ready(vec![
        svc("Audiosrv", "Running", "Windows Audio"),
        svc("AudioEndpointBuilder", "Running", "Audio Endpoint Builder"),
        svc("DanteVSC", "Running", "Dante Virtual Soundcard"),
    ]);
    let mode = |w, h, hz| DisplayMode {
        width: w,
        height: h,
        refresh_hz: hz,
    };
    let display = |index, name: &str, primary, m, connector| Display {
        index,
        device_name: format!(r"\\.\DISPLAY{index}"),
        name: name.into(),
        primary,
        current: Some(m),
        modes: modes(),
        connector,
    };
    f.displays = Slot::Ready(vec![
        display(
            1,
            "DELL U2723QE",
            true,
            mode(3840, 2160, 60),
            Some(Connector::DisplayPort),
        ),
        display(
            2,
            "Barco E2 Input",
            false,
            mode(1920, 1080, 50),
            Some(Connector::Hdmi),
        ),
        display(3, "NovaStar MCTRL4K", false, mode(3840, 2160, 50), None),
    ]);
    f.ndi_on = true;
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
        edid_summary(3, "NovaStar MCTRL4K", &edid_256()),
    ]);
    f
}

/// Per-core load of the mockup (16 logical processors).
pub const CORES: [f64; 16] = [
    81.0, 34.0, 62.0, 21.0, 92.0, 40.0, 55.0, 12.0, 33.0, 47.0, 71.0, 18.0, 29.0, 38.0, 51.0, 9.0,
];

/// The mockup's process table: (name, PID, CPU %, MB). Names as the platform reports
/// them (without `.exe`); `critical` is set as the platform sets it.
pub const PROCESSES: [(&str, u32, f64, u64); 32] = [
    ("Arena", 8412, 23.1, 2150),
    ("obs64", 6120, 5.2, 780),
    ("StudioMonitor", 9344, 6.4, 410),
    ("MsMpEng", 4012, 4.9, 260),
    ("dwm", 1220, 3.8, 190),
    ("chrome", 10988, 2.9, 1240),
    ("DVS", 3380, 2.1, 95),
    ("Avenue", 7720, 1.7, 640),
    ("ma3onpc", 5502, 1.5, 820),
    ("Teams", 11004, 1.2, 560),
    ("explorer", 2210, 0.8, 210),
    ("StreamDeck", 6402, 0.6, 180),
    ("svchost", 1104, 0.5, 48),
    ("OneDrive", 8890, 0.4, 120),
    ("audiodg", 3990, 0.4, 30),
    ("ffmpeg", 12002, 0.3, 66),
    ("csrss", 700, 0.1, 6),
    ("ShareX", 9081, 0.1, 85),
    ("NVDisplay.Container", 2604, 0.1, 74),
    ("Focusrite Control", 7311, 0.1, 140),
    ("RtkAudUService64", 4470, 0.0, 12),
    ("SearchHost", 8123, 0.0, 95),
    ("lsass", 880, 0.0, 22),
    ("spoolsv", 2900, 0.0, 9),
    ("winlogon", 760, 0.0, 7),
    ("RuntimeBroker", 5520, 0.0, 30),
    ("TextInputHost", 6630, 0.0, 41),
    ("ctfmon", 6020, 0.0, 15),
    ("sihost", 5300, 0.0, 26),
    ("fontdrvhost", 900, 0.0, 4),
    ("conhost", 9902, 0.0, 6),
    ("WmiPrvSE", 3120, 0.0, 18),
];

/// [`PROCESSES`] as `ProcessInfo`.
pub fn processes() -> Vec<ProcessInfo> {
    PROCESSES
        .iter()
        .map(|&(name, pid, cpu_pct, mb)| ProcessInfo {
            name: name.into(),
            pid,
            memory_bytes: mb * 1_000_000,
            cpu_pct,
            critical: is_protected_process(pid, name),
        })
        .collect()
}

/// The modes a display offers in the samples.
fn modes() -> Vec<DisplayMode> {
    let mode = |width, height, refresh_hz| DisplayMode {
        width,
        height,
        refresh_hz,
    };
    vec![
        mode(3840, 2160, 60),
        mode(3840, 2160, 50),
        mode(3840, 2160, 30),
        mode(2560, 1440, 60),
        mode(1920, 1080, 60),
        mode(1920, 1080, 50),
    ]
}

/// What the System screen reads besides the feeds: the mockup's machine, volumes, USB
/// devices and no battery.
pub fn system_extras() -> Extras {
    let gb = 1u64 << 30;
    let volume = |drive: &str, label: &str, total: u64, free: u64| Volume {
        drive: drive.into(),
        label: label.into(),
        total_bytes: total,
        free_bytes: free,
        used_pct: (total - free) as f64 * 100.0 / total as f64,
    };
    let volumes = vec![
        volume("C:", "System", gb * 953, gb * 56),
        volume("D:", "Media", gb * 3726, gb * 2355),
        volume("E:", "VENTOY", gb * 58, gb * 48),
    ];
    let usb = |class: &str, name: &str| UsbDevice {
        class: class.into(),
        name: name.into(),
        instance_id: String::new(),
    };
    Extras {
        info: Slot::Ready(SystemInfo {
            hostname: "FOH-RIG-01".into(),
            manufacturer: "ASUS".into(),
            model: "ProArt Z790".into(),
            serial_number: "N/A".into(),
            bios_version: "1602".into(),
            os: OsInfo {
                caption: "Microsoft Windows 11 Pro".into(),
                version: "10.0.22631".into(),
                build: "22631".into(),
                architecture: "64-bit".into(),
                install_date: Some("2024-02-11 10:02".into()),
                uptime_s: 3 * 86_400 + 4 * 3600 + 12 * 60,
            },
            cpu: CpuInfo {
                name: "13th Gen Intel(R) Core(TM) i9-13900K".into(),
                cores: 24,
                logical_processors: 32,
                base_mhz: 3000,
            },
            ram: RamInfo {
                total_bytes: gb * 32,
                modules: Vec::new(),
            },
            gpus: vec![GpuInfo {
                name: "NVIDIA GeForce RTX 4080".into(),
                vram_bytes: Some(gb * 16),
                driver_version: "32.0.15.6094".into(),
                driver_date: Some("2024-08-14".into()),
            }],
            volumes: volumes.clone(),
        }),
        info_at: None,
        volumes: Slot::Ready(volumes),
        usb: Slot::Ready(vec![
            usb("USB", "USB Root Hub (USB 3.0)"),
            usb("MEDIA", "Focusrite Scarlett 2i2"),
            usb("HIDClass", "Stream Deck XL"),
            usb("Ports", "ENTTEC DMX USB Pro"),
            usb("DiskDrive", "SanDisk Ultra"),
        ]),
        battery: Slot::Ready(None),
    }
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
    f.ndi_on = true;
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

/// The Network tab's adapters: the default (`Ethernet 2`), a Dante NIC and Wi-Fi.
pub fn network_adapters() -> Vec<Adapter> {
    let dante = Adapter {
        name: "Dante Primary".into(),
        description: "Intel I210 Gigabit".into(),
        index: 12,
        mac: Some("00-1D-C1-0A-44-17".into()),
        ipv4: vec![Ipv4Cidr {
            address: ip(169, 254, 44, 23),
            prefix: 16,
        }],
        gateways: Vec::new(),
        dns: Vec::new(),
        dhcp: true,
        metric: 35,
        ..adapter()
    };
    let wifi = Adapter {
        name: "Wi-Fi".into(),
        description: "Intel Wi-Fi 6E AX211".into(),
        index: 18,
        kind: AdapterKind::Wifi,
        mac: Some("3C-21-9C-5E-01-B2".into()),
        ipv4: vec![Ipv4Cidr {
            address: ip(10, 0, 0, 57),
            prefix: 24,
        }],
        gateways: vec![ip(10, 0, 0, 1)],
        dns: vec![IpAddr::V4(ip(10, 0, 0, 1))],
        dhcp: true,
        link_speed_bps: Some(286_000_000),
        metric: 50,
        ..adapter()
    };
    vec![adapter(), dante, wifi]
}

/// Established TCP connections of a show PC.
pub fn connections() -> Vec<avlt_core::net::model::Connection> {
    let local = IpAddr::V4(ip(192, 168, 1, 42));
    let c = |process: &str, pid, local_port, remote: [u8; 4], remote_port| {
        avlt_core::net::model::Connection {
            process: process.into(),
            pid,
            local_addr: local,
            local_port,
            remote_addr: IpAddr::from(remote),
            remote_port,
        }
    };
    vec![
        c("chrome", 10988, 51234, [142, 250, 184, 14], 443),
        c("Dante Controller", 3120, 4440, [192, 168, 1, 60], 4440),
        c("Companion", 5512, 52011, [192, 168, 1, 71], 9999),
        c("QLab", 6604, 53100, [192, 168, 1, 20], 53000),
        c("svchost", 1180, 49702, [20, 42, 73, 29], 443),
        c("Teams", 8820, 50110, [52, 113, 194, 132], 443),
        c("NDI Studio Monitor", 4242, 5961, [192, 168, 1, 80], 5960),
    ]
}

/// Where Windows puts the sample's screens: DISPLAY1 at the origin, DISPLAY2 to its right
/// (DISPLAY3 is not listed: its position shows as `—`).
pub fn monitors() -> avlt_core::sys::model::MonitorsReport {
    use avlt_core::sys::model::{MonitorsReport, Screen};
    let screen = |index: u32, primary, (width, height), (x, y), work_height| Screen {
        index,
        device_name: format!(r"\\.\DISPLAY{index}"),
        primary,
        width,
        height,
        x,
        y,
        work_width: width,
        work_height,
        refresh_hz: Some(60),
    };
    MonitorsReport {
        screens: vec![
            screen(1, true, (3840, 2160), (0, 0), 2112),
            screen(2, false, (1920, 1080), (3840, 0), 1080),
        ],
        physical: Vec::new(),
    }
}

/// An NDI check with a good wired link, a marginal Wi-Fi one and a note.
pub fn ndi_check() -> avlt_platform::ndi::NdiCheck {
    use avlt_platform::ndi::{LinkGrade, NdiAdapter, NdiCheck, NdiFirewall, NdiInstall, NdiPort};
    let adapter = |name: &str, mbps, grade| NdiAdapter {
        name: name.into(),
        link_mbps: Some(mbps),
        mac: Some("00-1D-C1-0A-22-7F".into()),
        grade,
    };
    NdiCheck {
        install: NdiInstall {
            base: r"C:\Program Files\NDI\NDI 6 Tools".into(),
            installed: true,
            version: Some(6),
        },
        adapters: vec![
            adapter("Ethernet", 1000, LinkGrade::Good),
            adapter("Wi-Fi", 300, LinkGrade::Marginal),
        ],
        dns_client: Some("Running".into()),
        mdns_listening: Some(true),
        firewall: Some(NdiFirewall { allow: 4, block: 0 }),
        ports: Some(vec![NdiPort {
            port: 5961,
            process: "Application.Network.StudioMonitor.x64".into(),
        }]),
        multicast_routes: Some(2),
        notes: vec!["firewall query was slow".into()],
    }
}

/// An Access Manager config with groups and a manual source.
pub fn ndi_config() -> avlt_platform::ndi::NdiConfig {
    avlt_platform::ndi::NdiConfig {
        path: r"C:\Users\foh\AppData\Roaming\NDI\ndi-config.v1.json".into(),
        found: true,
        groups_send: vec!["Stage".into()],
        groups_recv: Vec::new(),
        discovery: Vec::new(),
        ips: vec!["192.168.1.20".into()],
        raw: None,
    }
}

/// The `sys disks` report of the sample machine: its volumes and two physical disks.
pub fn disks_report() -> avlt_core::sys::model::DisksReport {
    use avlt_core::sys::model::{DisksReport, PhysicalDisk};
    let gb = 1u64 << 30;
    let disk = |model: &str, media: &str, size: u64, health: &str, temp| PhysicalDisk {
        model: model.into(),
        media_type: media.into(),
        size_bytes: size,
        health: health.into(),
        temperature_c: temp,
    };
    DisksReport {
        physical: vec![
            disk(
                "Samsung SSD 990 PRO 1TB",
                "SSD",
                gb * 953,
                "Healthy",
                Some(41),
            ),
            disk("WDC WD40EFRX-68N32N0", "HDD", gb * 3726, "Warning", None),
        ],
        volumes: system_extras().volumes.ready().cloned().unwrap_or_default(),
    }
}

/// The sample's screens plus what WMI says about the monitors behind them.
pub fn monitors_report() -> avlt_core::sys::model::MonitorsReport {
    use avlt_core::sys::model::PhysicalMonitor;
    let mut r = monitors();
    r.physical = vec![
        PhysicalMonitor {
            manufacturer: "DEL".into(),
            model: "DELL U2723QE".into(),
            serial: "7XK1PG3".into(),
            best_mode: Some(DisplayMode {
                width: 3840,
                height: 2160,
                refresh_hz: 60,
            }),
        },
        PhysicalMonitor {
            manufacturer: "SAM".into(),
            model: "LS27A600U".into(),
            serial: "H4ZR900123".into(),
            best_mode: None,
        },
    ];
    r
}

/// A laptop battery half charged, a little worn.
pub fn battery() -> avlt_core::sys::model::BatteryInfo {
    avlt_core::sys::model::BatteryInfo {
        charge_pct: 46,
        status_code: 1,
        status: "Discharging".into(),
        runtime_min: Some(134),
        designed_capacity_mwh: Some(57_000),
        full_charged_capacity_mwh: Some(47_310),
        health_pct: Some(83.0),
    }
}

/// Startup entries from the registry and the Startup folder.
pub fn startup_entries() -> Vec<avlt_core::sys::model::StartupEntry> {
    use avlt_core::sys::model::StartupEntry;
    let e = |source: &str, name: &str, command: &str| StartupEntry {
        source: source.into(),
        name: name.into(),
        command: command.into(),
    };
    vec![
        e(
            "HKLM Run",
            "Focusrite Notifier",
            r#""C:\Program Files\Focusrite\Focusrite Notifier\Focusrite Notifier.exe" --minimized --tray"#,
        ),
        e(
            "HKCU Run",
            "Stream Deck",
            r#""C:\Program Files\Elgato\StreamDeck\StreamDeck.exe" --runinbk"#,
        ),
        e(
            "Startup folder",
            "NDI Access Manager",
            r"C:\Program Files\NDI\NDI 6 Tools\Access Manager\Application.Network.AccessManager.exe",
        ),
    ]
}
