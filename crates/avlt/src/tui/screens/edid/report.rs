//! The identity card's fields, shared by the card and the text report `c` copies.

use avlt_core::edid::check::{Finding, Severity};
use avlt_core::edid::{Edid, caps};
use avlt_core::sys::model::DisplayMode;

use super::modes::{ModeNote, mode_rows, timing_text};

/// `—`: a field the EDID does not carry (or a truncated EDID).
pub const NONE: &str = "—";

/// The identity of an EDID as label/value text pairs (all `—` without a base block).
pub fn identity(e: &Edid) -> Vec<(&'static str, String)> {
    let Some(b) = &e.base else {
        return [
            "Manufacturer",
            "Product",
            "Date",
            "Version",
            "Size",
            "Input",
            "Native",
            "Image size",
        ]
        .into_iter()
        .map(|k| (k, NONE.to_string()))
        .collect();
    };
    let mut mfg = b.manufacturer.clone();
    if let Some(v) = &b.vendor_name {
        mfg.push_str(&format!("  {v}"));
    }
    let date = if (1..=54).contains(&b.week) {
        format!("week {} · {}", b.week, b.year)
    } else {
        b.year.to_string()
    };
    let mut version = format!("EDID {}", b.version);
    if let Some(c) = e.first_cta() {
        version.push_str(&format!(" + CTA rev {}", c.revision));
    }
    let ext = e.extensions.len();
    let size = format!(
        "{} bytes · {ext} extension{}",
        e.raw.len(),
        if ext == 1 { "" } else { "s" }
    );
    let mut input = vec![if b.is_digital { "Digital" } else { "Analog" }.to_string()];
    input.extend(b.interface.clone());
    input.extend(b.bit_depth.clone());
    let native = b.native.as_ref().map_or_else(
        || NONE.to_string(),
        |t| format!("{}  {:.0} MHz", timing_text(t), t.pixel_clock_mhz),
    );
    let image = if b.width_cm == 0 || b.height_cm == 0 {
        format!("{NONE} (not reported)")
    } else {
        let diag = b
            .diagonal_in
            .map(|d| format!(" · {d:.1}\""))
            .unwrap_or_default();
        format!("{} × {} cm{diag}", b.width_cm, b.height_cm)
    };
    vec![
        ("Manufacturer", mfg),
        (
            "Product",
            format!("0x{:04X}  serial {}", b.product_code, b.serial_number),
        ),
        ("Date", date),
        ("Version", version),
        ("Size", size),
        ("Input", input.join(" · ")),
        ("Native", native),
        ("Image size", image),
    ]
}

/// `✓`, `⚠` or `✗`.
pub fn mark(s: Severity) -> &'static str {
    match s {
        Severity::Ok => "✓",
        Severity::Warn => "⚠",
        Severity::Error => "✗",
    }
}

/// The plain-text report `c` copies: name, identity, problems, checks, capabilities and
/// modes.
pub fn report_text(
    name: &str,
    e: &Edid,
    findings: &[Finding],
    current: Option<DisplayMode>,
) -> String {
    let mut out = format!("EDID - {name}\n");
    if let Some(n) = e.base.as_ref().and_then(|b| b.monitor_name.as_ref()) {
        out.push_str(&format!("{:<14}{n}\n", "Model name"));
    }
    for (k, v) in identity(e) {
        out.push_str(&format!("{k:<14}{v}\n"));
    }
    if let Some(m) = current {
        out.push_str(&format!(
            "{:<14}{}×{} @ {} Hz (Windows)\n",
            "Current", m.width, m.height, m.refresh_hz
        ));
    }
    if e.base.is_some() {
        out.push_str(&format!("{:<14}{}\n", "Caps", caps(e).join(", ")));
    }
    out.push_str("\nChecks\n");
    let hint_of = |msg: &str| {
        findings
            .iter()
            .find(|f| f.message == msg)
            .and_then(|f| f.hint)
    };
    let mut push = |m: &str, text: &str, hint: Option<&str>| {
        out.push_str(&format!("  {m} {text}\n"));
        if let Some(h) = hint {
            out.push_str(&format!("    {h}\n"));
        }
    };
    for p in &e.problems {
        push("✗", p, hint_of(p));
    }
    for f in findings.iter().filter(|f| !e.problems.contains(&f.message)) {
        push(mark(f.severity), &f.message, f.hint);
    }
    let rows = mode_rows(e, current);
    if !rows.is_empty() {
        out.push_str("\nModes\n");
        for r in rows {
            let note = match r.note {
                ModeNote::Native => "native",
                ModeNote::Active => "active",
                ModeNote::None => "",
            };
            let line = format!(
                "  {:<8} {:<11} {:<10} {:<11} {:<10} {note}",
                r.source, r.res, r.hz, r.clock, r.kind
            );
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
    out
}
