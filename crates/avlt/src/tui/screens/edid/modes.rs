//! The MODES table: every mode an EDID declares (detailed timings, CTA VICs, standard
//! and established timings), the native one and the one Windows runs marked.

use avlt_core::edid::timing::vic_name;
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

/// Pixel clocks (MHz) of the common CTA-861 VICs; others show `—`.
const VIC_CLOCKS: &[(u8, f64)] = &[
    (1, 25.175),
    (2, 27.0),
    (3, 27.0),
    (4, 74.25),
    (5, 74.25),
    (6, 27.0),
    (7, 27.0),
    (16, 148.5),
    (17, 27.0),
    (18, 27.0),
    (19, 74.25),
    (20, 74.25),
    (21, 27.0),
    (22, 27.0),
    (31, 148.5),
    (32, 74.25),
    (33, 74.25),
    (34, 74.25),
    (60, 59.4),
    (61, 74.25),
    (62, 74.25),
    (63, 297.0),
    (64, 297.0),
    (93, 297.0),
    (94, 297.0),
    (95, 297.0),
    (96, 594.0),
    (97, 594.0),
    (98, 297.0),
    (99, 297.0),
    (100, 297.0),
    (101, 594.0),
    (102, 594.0),
    (103, 297.0),
    (104, 297.0),
    (105, 297.0),
    (106, 594.0),
    (107, 594.0),
];

/// Pixel clocks (MHz) of the VESA DMT modes established and standard timings name.
const DMT_CLOCKS: &[(u32, u32, u32, f64)] = &[
    (640, 480, 60, 25.175),
    (640, 480, 72, 31.5),
    (640, 480, 75, 31.5),
    (720, 400, 70, 28.322),
    (800, 600, 56, 36.0),
    (800, 600, 60, 40.0),
    (800, 600, 72, 50.0),
    (800, 600, 75, 49.5),
    (1024, 768, 60, 65.0),
    (1024, 768, 70, 75.0),
    (1024, 768, 75, 78.75),
    (1280, 720, 60, 74.25),
    (1280, 800, 60, 83.5),
    (1280, 1024, 60, 108.0),
    (1280, 1024, 75, 135.0),
    (1366, 768, 60, 85.5),
    (1440, 900, 60, 106.5),
    (1600, 900, 60, 108.0),
    (1600, 1200, 60, 162.0),
    (1680, 1050, 60, 146.25),
    (1920, 1080, 60, 148.5),
    (1920, 1200, 60, 154.0),
];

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

    /// `3840x2160p60`, `1920x1080i50 16:9`, `1024x768@87i`, `1920x1080@60 (16:9)`.
    fn parse(text: &str) -> Option<Mode> {
        let first = text.split_whitespace().next()?;
        let (w, rest) = first.split_once('x')?;
        let split = rest.find(|c: char| !c.is_ascii_digit())?;
        let (h, rest) = rest.split_at(split);
        let (interlaced, hz) = match rest.strip_prefix('@') {
            Some(r) => match r.strip_suffix('i') {
                Some(hz) => (true, hz),
                None => (false, r),
            },
            None => (rest.starts_with('i'), rest.get(1..)?),
        };
        Some(Mode {
            w: w.parse().ok()?,
            h: h.parse().ok()?,
            hz: hz.parse().ok()?,
            interlaced,
            clock: None,
        })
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

    fn same(&self, o: &Mode) -> bool {
        (self.w, self.h, self.interlaced) == (o.w, o.h, o.interlaced)
            && (self.hz - o.hz).abs() < 0.05
    }
}

/// `CTA` when a detailed timing is a CTA format, `CVT-RB` / `CVT-RB2` by its blanking,
/// else `detailed`.
fn dtd_kind(t: &DetailedTiming, m: &Mode) -> &'static str {
    let cta = VIC_CLOCKS.iter().any(|&(vic, clock)| {
        vic_name(vic)
            .and_then(Mode::parse)
            .is_some_and(|v| v.same(m) && (clock - t.pixel_clock_mhz).abs() < 0.01)
    });
    if cta {
        "CTA"
    } else if t.h_blank == 160 {
        "CVT-RB"
    } else if t.h_blank == 80 {
        "CVT-RB2"
    } else {
        "detailed"
    }
}

fn dmt_clock(m: &Mode) -> Option<f64> {
    DMT_CLOCKS
        .iter()
        .find(|&&(w, h, hz, _)| (w, h) == (m.w, m.h) && f64::from(hz) == m.hz && !m.interlaced)
        .map(|&(.., c)| c)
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
            rows.push((m, format!("DTD {}", i + 1), dtd_kind(t, &m).into()));
        }
    }
    let mut dtd_n = rows.len();
    for c in &edid.cta {
        for t in &c.timings {
            dtd_n += 1;
            let m = Mode::of_dtd(t);
            rows.push((m, format!("DTD {dtd_n}"), dtd_kind(t, &m).into()));
        }
    }
    for c in &edid.cta {
        let svds = c.video.iter().map(|v| (v, "CTA"));
        for (svd, kind) in svds.chain(c.video420.iter().map(|v| (v, "CTA 4:2:0"))) {
            let clock = VIC_CLOCKS
                .iter()
                .find(|(v, _)| *v == svd.vic)
                .map(|&(_, c)| c);
            let m = svd
                .name
                .as_deref()
                .and_then(Mode::parse)
                .map(|m| Mode { clock, ..m });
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
                .filter_map(|t| Mode::parse(t))
                .map(|m| {
                    let m = Mode {
                        clock: dmt_clock(&m),
                        ..m
                    };
                    (m, source.to_string(), "DMT".to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vic_est_and_std_names() {
        let m = Mode::parse("3840x2160p60").unwrap();
        assert_eq!((m.w, m.h, m.hz, m.interlaced), (3840, 2160, 60.0, false));
        let m = Mode::parse("1920x1080i50 16:9").unwrap();
        assert_eq!((m.w, m.h, m.hz, m.interlaced), (1920, 1080, 50.0, true));
        let m = Mode::parse("1024x768@87i").unwrap();
        assert_eq!((m.w, m.h, m.hz, m.interlaced), (1024, 768, 87.0, true));
        let m = Mode::parse("1280x720@60 (16:9)").unwrap();
        assert_eq!((m.w, m.h, m.hz, m.interlaced), (1280, 720, 60.0, false));
        assert_eq!(Mode::parse("VIC 200"), None);
    }
}
