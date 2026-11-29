//! Pixel clocks of the modes an EDID names without a clock (CTA VICs, established and
//! standard timings), and the parser for those mode names.

use super::DetailedTiming;
use super::timing::vic_name;

/// Pixel clocks (MHz) of the common CTA-861 VICs; others are unknown.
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

/// Pixel clock (MHz) of a CTA-861 VIC, when the table lists it.
pub fn vic_clock_mhz(vic: u8) -> Option<f64> {
    VIC_CLOCKS.iter().find(|(v, _)| *v == vic).map(|&(_, c)| c)
}

/// Pixel clock (MHz) of a progressive VESA DMT mode, when the table lists it.
pub fn dmt_clock_mhz(w: u32, h: u32, hz: u32) -> Option<f64> {
    DMT_CLOCKS
        .iter()
        .find(|&&(dw, dh, dhz, _)| (dw, dh, dhz) == (w, h, hz))
        .map(|&(.., c)| c)
}

/// A mode as an EDID names it: a VIC name, an established or a standard timing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NamedMode {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub interlaced: bool,
}

/// Parses `3840x2160p60`, `1920x1080i50 16:9`, `1024x768@87i` or `1920x1080@60 (16:9)`.
pub fn parse_mode_name(text: &str) -> Option<NamedMode> {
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
    Some(NamedMode {
        width: w.parse().ok()?,
        height: h.parse().ok()?,
        hz: hz.parse().ok()?,
        interlaced,
    })
}

/// The mode a listed VIC names.
pub fn vic_mode(vic: u8) -> Option<NamedMode> {
    vic_name(vic).and_then(parse_mode_name)
}

/// The first VIC (with a known clock) a detailed timing is: same size, scan, refresh
/// (within 0.05 Hz) and pixel clock (within 0.01 MHz).
pub fn cta_vic_of(t: &DetailedTiming) -> Option<u8> {
    VIC_CLOCKS.iter().find_map(|&(vic, clock)| {
        let m = vic_mode(vic)?;
        let same = (m.width, m.height, m.interlaced) == (t.h_active, t.v_active, t.interlaced)
            && (f64::from(m.hz) - t.refresh).abs() < 0.05
            && (clock - t.pixel_clock_mhz).abs() < 0.01;
        same.then_some(vic)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edid::testdata::DTD_1080P60;
    use crate::edid::timing::parse_dtd;

    fn mode(width: u32, height: u32, hz: u32, interlaced: bool) -> NamedMode {
        NamedMode {
            width,
            height,
            hz,
            interlaced,
        }
    }

    #[test]
    fn parses_vic_est_and_std_names() {
        assert_eq!(
            parse_mode_name("3840x2160p60"),
            Some(mode(3840, 2160, 60, false))
        );
        assert_eq!(
            parse_mode_name("1920x1080i50 16:9"),
            Some(mode(1920, 1080, 50, true))
        );
        assert_eq!(
            parse_mode_name("1024x768@87i"),
            Some(mode(1024, 768, 87, true))
        );
        assert_eq!(
            parse_mode_name("1280x720@60 (16:9)"),
            Some(mode(1280, 720, 60, false))
        );
        assert_eq!(parse_mode_name("VIC 200"), None);
        assert_eq!(parse_mode_name("1920x1080"), None);
    }

    #[test]
    fn every_clocked_vic_has_a_parsable_name() {
        for &(vic, _) in VIC_CLOCKS {
            assert!(vic_mode(vic).is_some(), "VIC {vic}");
        }
    }

    #[test]
    fn clock_lookups() {
        assert_eq!(vic_clock_mhz(97), Some(594.0));
        assert_eq!(vic_clock_mhz(16), Some(148.5));
        assert_eq!(vic_clock_mhz(200), None);
        assert_eq!(dmt_clock_mhz(1920, 1080, 60), Some(148.5));
        assert_eq!(dmt_clock_mhz(720, 400, 70), Some(28.322));
        assert_eq!(dmt_clock_mhz(1920, 1080, 50), None);
    }

    #[test]
    fn detailed_1080p60_is_vic_16() {
        let t = parse_dtd(&DTD_1080P60).unwrap();
        assert_eq!(cta_vic_of(&t), Some(16));
        let off = DetailedTiming {
            pixel_clock_mhz: 138.5,
            ..t
        };
        assert_eq!(cta_vic_of(&off), None);
    }
}
