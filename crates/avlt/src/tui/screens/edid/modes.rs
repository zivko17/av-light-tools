//! The MODES table: every mode an EDID declares (detailed timings, CTA VICs, standard
//! and established timings), the native one and the one Windows runs marked.

use avlt_core::edid::clocks::{
    NamedMode, cta_vic_of, dmt_clock_mhz, parse_mode_name, vic_clock_mhz,
};
use avlt_core::edid::{DetailedTiming, Edid};
use avlt_core::sys::model::DisplayMode;

/// What a mode row is marked with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeNote {
    /// The native (preferred) detailed timing.
    Native,
    /// The mode Windows runs the display at.
    Active,
    None,
}

/// One row of the MODES table, as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeRow {
    /// `DTD 1`, `VIC 97`, `STD`, `EST`.
    pub source: String,
    /// `3840×2160`, `1920×1080i`, or `—` for an unlisted VIC.
    pub res: String,
    /// `60.00 Hz`.
    pub hz: String,
    /// `594.00 MHz`, or `—` when not known.
    pub clock: String,
    /// `CTA`, `DMT`, `CVT-RB`, `detailed`.
    pub kind: String,
    pub note: ModeNote,
}

/// A mode before it becomes text: what the native and active marks compare.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Mode {
    w: u32,
    h: u32,
    hz: f64,
    interlaced: bool,
    clock: Option<f64>,
}

impl Mode {
    fn of_dtd(t: &DetailedTiming) -> Mode {
        Mode {
            w: t.h_active,
            h: t.v_active,
            hz: t.refresh,
            interlaced: t.interlaced,
            clock: Some(t.pixel_clock_mhz),
        }
    }

    /// A mode as the EDID names it (VIC name, standard or established timing).
    fn of_name(n: NamedMode, clock: Option<f64>) -> Mode {
        Mode {
            w: n.width,
            h: n.height,
            hz: f64::from(n.hz),
            interlaced: n.interlaced,
            clock,
        }
    }

    fn res(&self) -> String {
        let i = if self.interlaced { "i" } else { "" };
        format!("{}×{}{i}", self.w, self.h)
    }

    /// Same resolution and, rounded, the same refresh (Windows reports whole Hz).
    fn runs_as(&self, m: DisplayMode) -> bool {
        !self.interlaced
            && (self.w, self.h) == (m.width, m.height)
            && self.hz.round() == f64::from(m.refresh_hz)
    }
}

/// `CTA` when a detailed timing is a CTA format, `CVT-RB` / `CVT-RB2` by its blanking,
/// else `detailed`.
fn dtd_kind(t: &DetailedTiming) -> &'static str {
    if cta_vic_of(t).is_some() {
        "CTA"
    } else if t.h_blank == 160 {
        "CVT-RB"
    } else if t.h_blank == 80 {
        "CVT-RB2"
    } else {
        "detailed"
    }
}

/// Every mode `edid` declares: the native timing first, then the rest by size and
/// refresh (larger first; the same mode from two sources stays in source order:
/// detailed, CTA, standard, established). `Native` marks the native timing; `Active`
/// the first other row Windows' `current` mode matches (none when `current` is `None`).
pub fn mode_rows(edid: &Edid, current: Option<DisplayMode>) -> Vec<ModeRow> {
    let mut rows: Vec<(Mode, String, String)> = Vec::new();
    let mut native = None;
    if let Some(base) = &edid.base {
        for (i, t) in base.timings.iter().enumerate() {
            let m = Mode::of_dtd(t);
            if native.is_none() && base.native.as_ref() == Some(t) {
                native = Some(rows.len());
            }
            rows.push((m, format!("DTD {}", i + 1), dtd_kind(t).into()));
        }
    }
    let mut dtd_n = rows.len();
    for c in &edid.cta {
        for t in &c.timings {
            dtd_n += 1;
            let m = Mode::of_dtd(t);
            rows.push((m, format!("DTD {dtd_n}"), dtd_kind(t).into()));
        }
    }
    for c in &edid.cta {
        let svds = c.video.iter().map(|v| (v, "CTA"));
        for (svd, kind) in svds.chain(c.video420.iter().map(|v| (v, "CTA 4:2:0"))) {
            let clock = vic_clock_mhz(svd.vic);
            let m = svd
                .name
                .as_deref()
                .and_then(parse_mode_name)
                .map(|n| Mode::of_name(n, clock));
            let m = m.unwrap_or(Mode {
                w: 0,
                h: 0,
                hz: 0.0,
                interlaced: false,
                clock: None,
            });
            rows.push((m, format!("VIC {}", svd.vic), kind.into()));
        }
    }
    if let Some(base) = &edid.base {
        let named = |list: &[String], source: &str| -> Vec<(Mode, String, String)> {
            list.iter()
                .filter_map(|t| parse_mode_name(t))
                .map(|n| {
                    let clock = if n.interlaced {
                        None
                    } else {
                        dmt_clock_mhz(n.width, n.height, n.hz)
                    };
                    (
                        Mode::of_name(n, clock),
                        source.to_string(),
                        "DMT".to_string(),
                    )
                })
                .collect()
        };
        rows.extend(named(&base.standard, "STD"));
        rows.extend(named(&base.established, "EST"));
    }

    // Native first, the rest by size then refresh (stable: source order on ties).
    let first = native.map(|i| rows.remove(i));
    rows.sort_by(|(a, ..), (b, ..)| {
        let px = |m: &Mode| u64::from(m.w) * u64::from(m.h);
        px(b)
            .cmp(&px(a))
            .then(a.interlaced.cmp(&b.interlaced))
            .then(b.hz.total_cmp(&a.hz))
    });
    let has_native = first.is_some();
    let all = first.into_iter().chain(rows);

    let mut active_done = false;
    all.enumerate()
        .map(|(i, (m, source, kind))| {
            let note = if has_native && i == 0 {
                ModeNote::Native
            } else if !active_done && m.w > 0 && current.is_some_and(|c| m.runs_as(c)) {
                active_done = true;
                ModeNote::Active
            } else {
                ModeNote::None
            };
            let known = m.w > 0;
            ModeRow {
                source,
                res: if known { m.res() } else { "—".into() },
                hz: if known {
                    format!("{:.2} Hz", m.hz)
                } else {
                    "—".into()
                },
                clock: m
                    .clock
                    .map_or_else(|| "—".into(), |c| format!("{c:.2} MHz")),
                kind,
                note,
            }
        })
        .collect()
}

/// `3840×2160 @ 60 Hz` of a detailed timing (refresh to two decimals when not whole).
pub fn timing_text(t: &DetailedTiming) -> String {
    let i = if t.interlaced { "i" } else { "" };
    let hz = if (t.refresh - t.refresh.round()).abs() < 0.005 {
        format!("{:.0}", t.refresh)
    } else {
        format!("{:.2}", t.refresh)
    };
    format!("{}×{}{i} @ {hz} Hz", t.h_active, t.v_active)
}

/// Whether Windows' mode is the native timing.
pub fn is_native(t: &DetailedTiming, m: DisplayMode) -> bool {
    Mode::of_dtd(t).runs_as(m)
}
