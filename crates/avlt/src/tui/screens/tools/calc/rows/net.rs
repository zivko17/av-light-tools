//! Network: subnet and AV-over-IP.

use avlt_core::calc::{avoip::AvoipResult, subnet::SubnetResult};
use avlt_core::sys::format::Level;

use super::View;
use crate::cli::calc::n;
use crate::tui::screens::tools::calc::CalcView;

/// Device rows shown at most (the CLI prints them all).
const MAX_DEVICE_ROWS: usize = 1000;

pub fn subnet(r: &SubnetResult) -> CalcView {
    let mut v = View::default();
    v.head("Range", format!("{} – {}", r.first_usable, r.last_usable));
    if r.prefix >= 31 {
        v.head("Addresses", n(r.total_addresses as f64, 0));
    } else {
        v.head("Hosts", n(r.hosts as f64, 0));
    }
    v.row("CIDR", &r.cidr);
    v.row("Netmask", &r.netmask);
    v.row("Wildcard", &r.wildcard);
    v.row("Network", &r.network);
    v.row("Broadcast", &r.broadcast);
    v.row("Usable", format!("{} - {}", r.first_usable, r.last_usable));
    if r.prefix >= 31 {
        v.row("Addresses", n(r.total_addresses as f64, 0));
    } else {
        v.row("Hosts", n(r.hosts as f64, 0));
    }
    if r.devices > 0 {
        v.gap();
        v.row(
            "Assignment",
            format!("{} devices from host {}", r.devices, r.start_host),
        );
        for (i, addr) in r.assignments.iter().take(MAX_DEVICE_ROWS).enumerate() {
            v.row(&format!("Device {}", i + 1), addr);
        }
        if r.assignments.len() > MAX_DEVICE_ROWS {
            v.row(
                "…",
                format!("{} more", r.assignments.len() - MAX_DEVICE_ROWS),
            );
        }
        if r.assignments_truncated {
            v.level(
                "Warning",
                format!("exceeds usable range at device {}", r.assignments.len() + 1),
                Level::Warn,
            );
        }
    }
    v.done()
}

pub fn avoip(r: &AvoipResult) -> CalcView {
    let mut v = View::default();
    v.head("Uncompressed", format!("{} Mbps", n(r.raw_mbps, 0)));
    v.head("JPEG-XS", format!("~{} Mbps", n(r.jpeg_xs_mbps, 0)));
    v.head("NDI HB", format!("~{} Mbps", n(r.ndi_hb_mbps, 0)));
    v.row("Uncompressed", format!("{} Mbps", n(r.raw_mbps, 0)));
    v.row(
        "SDVoE (10GbE)",
        format!(
            "visually lossless, ~{} Mbps class",
            n(r.sdvoe_class_mbps, 0)
        ),
    );
    v.row(
        "JPEG-XS",
        format!("~{} Mbps  (light compression)", n(r.jpeg_xs_mbps, 0)),
    );
    v.row("NDI High BW", format!("~{} Mbps", n(r.ndi_hb_mbps, 0)));
    v.row(
        "NDI|HX / H.26x",
        format!("~{} Mbps  (heavy compression)", n(r.ndi_hx_mbps, 0)),
    );
    v.note("Estimates; SDVoE is a fixed 10G class, others scale with pixels x fps.");
    v.done()
}
