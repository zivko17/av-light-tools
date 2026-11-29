//! The identity card's fields and the text report `c` copies (the CLI's `edid info`
//! text from avlt-core, plus the checks with their hints).

use avlt_core::edid::Edid;
use avlt_core::edid::check::{Finding, Severity};
use avlt_core::edid::text::{self, InfoLine};
use avlt_core::sys::model::DisplayMode;

use super::modes::timing_text;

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

/// The plain-text report `c` copies: the text of `avlt edid info`, then the findings as
/// `avlt edid check` prints them, each with its hint underneath, then the mode Windows
/// runs the display at (when known).
pub fn report_text(
    name: &str,
    e: &Edid,
    findings: &[Finding],
    current: Option<DisplayMode>,
) -> String {
    let mut lines = vec![text::title(name)];
    lines.extend(text::info_lines(e));
    lines.push(String::new());
    lines.push("--- Checks ---".to_string());
    for f in findings {
        lines.push(text::check_line(f).plain());
        if let Some(h) = f.hint {
            lines.push(format!("            {h}"));
        }
    }
    if let Some(m) = current {
        lines.push(String::new());
        lines.push("--- Windows ---".to_string());
        let mode = InfoLine::Field {
            label: "Current mode:".into(),
            value: format!("{}x{} @ {} Hz", m.width, m.height, m.refresh_hz),
        };
        lines.push(mode.plain());
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}
