//! The text report of `avlt edid info`, shared by the CLI and the TUI's copied report.
//!
//! [`info_report`] keeps each line's kind so the CLI can colour titles, fields and
//! highlights; [`info_lines`] is the same report as plain text.

use super::Edid;
use super::check::{Finding, Severity};
use super::timing::vic_label;

/// One line of the `edid info` report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InfoLine {
    /// Section heading (`--- Identity ---`).
    Title(String),
    /// `label value`, the label padded to [`FIELD_WIDTH`].
    Field { label: String, value: String },
    /// A highlighted line (the preferred timing, HDMI 2.x rate, HDR EOTFs).
    Ok(String),
    /// Any other line, printed as is.
    Plain(String),
}

/// Width the label of an [`InfoLine::Field`] is padded to.
pub const FIELD_WIDTH: usize = 18;

impl InfoLine {
    /// The line as uncoloured text.
    pub fn plain(&self) -> String {
        match self {
            InfoLine::Title(s) | InfoLine::Ok(s) | InfoLine::Plain(s) => s.clone(),
            InfoLine::Field { label, value } => format!("  {label:<FIELD_WIDTH$} {value}"),
        }
    }
}

/// `=== EDID - NAME ===`, the heading printed before the report of the EDID `name`.
pub fn title(name: &str) -> String {
    format!("=== EDID - {} ===", name.to_uppercase())
}

/// The lines `avlt edid info` prints after its [`title`], without colours.
pub fn info_lines(edid: &Edid) -> Vec<String> {
    info_report(edid).iter().map(InfoLine::plain).collect()
}

/// A finding as `avlt edid check` prints it: `    [ERROR] ...`, `    [WARN ] ...`, or the
/// message highlighted for `Ok`.
pub fn check_line(f: &Finding) -> InfoLine {
    match f.severity {
        Severity::Ok => InfoLine::Ok(format!("    {}", f.message)),
        Severity::Error => InfoLine::Plain(format!("    [ERROR] {}", f.message)),
        Severity::Warn => InfoLine::Plain(format!("    [WARN ] {}", f.message)),
    }
}

fn yes_no(v: bool) -> &'static str {
    if v { "yes" } else { "no" }
}

/// Collects the report's lines.
struct Report(Vec<InfoLine>);

impl Report {
    fn title(&mut self, s: impl Into<String>) {
        self.0.push(InfoLine::Title(s.into()));
    }

    fn field(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.0.push(InfoLine::Field {
            label: label.into(),
            value: value.into(),
        });
    }

    fn ok(&mut self, s: impl Into<String>) {
        self.0.push(InfoLine::Ok(s.into()));
    }

    fn line(&mut self, s: impl Into<String>) {
        self.0.push(InfoLine::Plain(s.into()));
    }
}

/// The lines `avlt edid info` prints after its [`title`], with their kinds.
pub fn info_report(e: &Edid) -> Vec<InfoLine> {
    let mut out = Report(Vec::new());
    base_section(e, &mut out);
    extension_sections(e, &mut out);
    integrity_section(e, &mut out);
    out.0
}

fn base_section(e: &Edid, out: &mut Report) {
    let Some(b) = &e.base else {
        return;
    };
    out.title("--- Identity ---");
    let mut mfg = b.manufacturer.clone();
    if let Some(v) = &b.vendor_name {
        mfg.push_str(&format!("  ({v})"));
    }
    out.field("Manufacturer:", mfg);
    if let Some(n) = &b.monitor_name {
        out.field("Model name:", n);
    }
    out.field(
        "Product code:",
        format!("0x{:04X}  ({})", b.product_code, b.product_code),
    );
    out.field("Serial number:", b.serial_number.to_string());
    if let Some(s) = &b.serial_text {
        out.field("Serial (text):", s);
    }
    for t in &b.text_fields {
        out.field("Text:", t);
    }
    let date = if (1..=54).contains(&b.week) {
        format!("week {} / {}", b.week, b.year)
    } else {
        b.year.to_string()
    };
    out.field("Manufactured:", date);
    out.field("EDID version:", &b.version);
    out.field(
        "Blocks:",
        format!(
            "{}  (base + {} extension)",
            e.block_count,
            e.block_count.saturating_sub(1)
        ),
    );
    out.line("");

    out.title("--- Display parameters ---");
    out.field("Input:", &b.input_desc);
    if b.width_cm > 0 {
        let diag = b.diagonal_in.map(|d| d.to_string()).unwrap_or_default();
        out.field(
            "Screen size:",
            format!("{} x {} cm   ({diag}\")", b.width_cm, b.height_cm),
        );
    } else {
        out.field("Screen size:", "not reported");
    }
    if let Some(g) = b.gamma {
        out.field("Gamma:", g.to_string());
    }
    out.field("Colour formats:", &b.colour_type);
    if !b.features.is_empty() {
        out.field("Features:", b.features.join(", "));
    }
    out.line("");

    if let Some(t) = &b.native {
        out.title("--- Preferred timing (base block) ---");
        out.ok(format!(
            "    {}      pixel clock {} MHz",
            t.summary, t.pixel_clock_mhz
        ));
        out.line(format!(
            "    H: {:>5} active {:>4} blank   front {:>4}  sync {:>4}  ({})",
            t.h_active, t.h_blank, t.h_front_porch, t.h_sync_width, t.h_polarity
        ));
        out.line(format!(
            "    V: {:>5} active {:>4} blank   front {:>4}  sync {:>4}  ({})",
            t.v_active, t.v_blank, t.v_front_porch, t.v_sync_width, t.v_polarity
        ));
        if t.width_mm > 0 {
            out.line(format!(
                "    Image size: {} x {} mm",
                t.width_mm, t.height_mm
            ));
        }
        out.line("");
        if b.timings.len() > 1 {
            out.title("--- Other detailed timings (base block) ---");
            for t in &b.timings[1..] {
                out.line(format!("    {:<28} {} MHz", t.summary, t.pixel_clock_mhz));
            }
            out.line("");
        }
    }

    if let Some(r) = &b.range {
        out.title("--- Range limits ---");
        out.line(format!(
            "    V: {}-{} Hz    H: {}-{} kHz    Max pixel clock: {} MHz",
            r.v_min, r.v_max, r.h_min, r.h_max, r.max_clock_mhz
        ));
        out.line("");
    }

    if !b.established.is_empty() || !b.standard.is_empty() {
        out.title("--- Established / standard timings ---");
        if !b.established.is_empty() {
            out.line(format!("    {}", b.established.join(", ")));
        }
        if !b.standard.is_empty() {
            out.line(format!("    {}", b.standard.join(", ")));
        }
        out.line("");
    }
}

fn extension_sections(e: &Edid, out: &mut Report) {
    for ext in &e.extensions {
        let Some(c) = e.cta.iter().find(|c| c.index == ext.index) else {
            out.title(format!(
                "--- Extension {}: {} (tag 0x{:02X}) ---",
                ext.index, ext.kind, ext.tag
            ));
            out.line("    Not decoded by this tool.");
            out.line("");
            continue;
        };
        out.title(format!(
            "--- CTA-861 extension (block {}, rev {}) ---",
            c.index, c.revision
        ));
        out.field("Basic audio:", yes_no(c.basic_audio));
        out.field(
            "YCbCr:",
            format!(
                "4:4:4 {}   4:2:2 {}",
                yes_no(c.ycbcr444),
                yes_no(c.ycbcr422)
            ),
        );
        out.field("Underscan IT:", yes_no(c.underscan_it));
        if c.quant_rgb || c.quant_ycc {
            out.field(
                "Quant. range:",
                format!(
                    "RGB selectable: {}   YCC selectable: {}",
                    yes_no(c.quant_rgb),
                    yes_no(c.quant_ycc)
                ),
            );
        }
        if !c.video.is_empty() {
            out.line("    Video (SVDs, * = native):");
            let cells: Vec<String> = c
                .video
                .iter()
                .map(|v| {
                    let name = v.name.clone().unwrap_or_else(|| format!("VIC {}", v.vic));
                    format!("{}{:<3} {name}", if v.native { '*' } else { ' ' }, v.vic)
                })
                .collect();
            for chunk in cells.chunks(3) {
                let row: String = chunk.iter().map(|c| format!("{c:<26}")).collect();
                out.line(format!("      {}", row.trim_end()));
            }
        }
        if !c.video420.is_empty() {
            out.line("    YCbCr 4:2:0 only:");
            let l: Vec<String> = c.video420.iter().map(|v| vic_label(v.vic)).collect();
            out.line(format!("      {}", l.join(",  ")));
        }
        if !c.audio.is_empty() {
            out.line("    Audio (SADs):");
            for a in &c.audio {
                out.line(format!("      {}", a.summary));
            }
        }
        if !c.speakers.is_empty() {
            out.field("Speakers:", c.speakers.join(", "));
        }
        if let Some(h) = &c.hdmi {
            out.line("    HDMI vendor block (00-0C-03):");
            if let Some(p) = &h.physical_address {
                out.line(format!("      Source physical address: {p}"));
            }
            if let Some(m) = h.max_tmds_mhz {
                out.line(format!("      Max TMDS clock:          {m} MHz"));
            }
            if !h.deep_colour.is_empty() {
                out.line(format!(
                    "      Deep colour:             {}",
                    h.deep_colour.join(", ")
                ));
            }
        }
        if let Some(hf) = &c.hdmi_forum {
            out.line("    HDMI Forum block (C4-5D-D8, HDMI 2.x):");
            if let Some(m) = hf.max_tmds_char_rate_mhz {
                out.ok(format!("      Max TMDS character rate: {m} MHz"));
            }
            out.line(format!(
                "      SCDC:                    {}",
                yes_no(hf.scdc)
            ));
            if let Some(f) = hf.max_frl_rate.filter(|&f| f > 0) {
                out.line(format!("      Max FRL rate:            {f}"));
            }
        }
        if !c.hdr_eotf.is_empty() {
            out.line("    HDR static metadata:");
            out.ok(format!("      EOTF: {}", c.hdr_eotf.join(", ")));
            if let Some(max) = c.hdr_max_lum {
                let mut lum = format!("      Luminance: max {max} cd/m2");
                if let Some(avg) = c.hdr_avg_lum {
                    lum.push_str(&format!("   frame-avg {avg}"));
                }
                if let Some(min) = c.hdr_min_lum.filter(|&m| m != 0.0) {
                    lum.push_str(&format!("   min {min}"));
                }
                out.line(lum);
            }
        }
        if !c.colorimetry.is_empty() {
            out.field("Colorimetry:", c.colorimetry.join(", "));
        }
        if !c.timings.is_empty() {
            out.line("    Detailed timings in this block:");
            for t in &c.timings {
                out.line(format!("      {:<28} {} MHz", t.summary, t.pixel_clock_mhz));
            }
        }
        for u in &c.unknown_blocks {
            out.line(format!("    (not decoded) {u}"));
        }
        out.line("");
    }
}

fn integrity_section(e: &Edid, out: &mut Report) {
    out.title("--- Integrity ---");
    if let Some(b) = &e.base {
        out.field("Header:", if b.header_valid { "OK" } else { "INVALID" });
    }
    for chk in &e.checksums {
        let label = if chk.block == 0 {
            "Base checksum:".to_string()
        } else {
            format!("Ext {} checksum:", chk.block)
        };
        out.field(label, if chk.valid { "OK" } else { "BAD" });
    }
    for p in &e.problems {
        out.field("Problem:", p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edid::decode;
    use crate::edid::testdata::{synthetic_base, synthetic_with_cta};

    #[test]
    fn field_lines_pad_the_label() {
        let l = InfoLine::Field {
            label: "Gamma:".into(),
            value: "2.2".into(),
        };
        assert_eq!(l.plain(), format!("  {:<18} 2.2", "Gamma:"));
    }

    #[test]
    fn check_lines_match_edid_check() {
        let f = |severity, message: &str| Finding {
            severity,
            message: message.into(),
            hint: None,
        };
        assert_eq!(
            check_line(&f(Severity::Error, "bad")).plain(),
            "    [ERROR] bad"
        );
        assert_eq!(
            check_line(&f(Severity::Warn, "meh")).plain(),
            "    [WARN ] meh"
        );
        assert_eq!(
            check_line(&f(Severity::Ok, "fine")),
            InfoLine::Ok("    fine".into())
        );
    }

    #[test]
    fn title_upper_cases_the_name() {
        assert_eq!(title("tv.bin"), "=== EDID - TV.BIN ===");
    }

    #[test]
    fn base_report_sections() {
        let lines = info_lines(&decode(&synthetic_base()));
        assert_eq!(lines[0], "--- Identity ---");
        assert!(lines.contains(&"  Manufacturer:      DEL  (Dell)".to_string()));
        assert!(lines.contains(&"    1920x1080p @ 60 Hz      pixel clock 148.5 MHz".to_string()));
        assert_eq!(
            lines.last().map(String::as_str),
            Some("  Base checksum:     OK")
        );
        assert!(!lines.iter().any(|l| l.contains("CTA-861")));
    }

    #[test]
    fn cta_report_marks_highlights() {
        let report = info_report(&decode(&synthetic_with_cta()));
        assert!(report.contains(&InfoLine::Title(
            "--- CTA-861 extension (block 1, rev 3) ---".into()
        )));
        assert!(report.contains(&InfoLine::Ok(
            "      Max TMDS character rate: 600 MHz".into()
        )));
    }

    #[test]
    fn truncated_report_lists_the_problem() {
        let lines = info_lines(&decode(&synthetic_base()[..100]));
        assert_eq!(lines[0], "--- Integrity ---");
        assert!(lines[1].starts_with("  Problem:"), "{lines:?}");
    }
}
