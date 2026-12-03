//! Labels the byte ranges of an EDID for the annotated hex view.

use super::timing::parse_dtd;
use super::{BLOCK, BaseBlock, Edid};

/// A labelled byte range of the raw EDID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub offset: usize,
    pub len: usize,
    pub label: String,
}

/// Labels the raw bytes of `edid`. Spans are sorted by offset, never overlap and never
/// exceed `edid.raw.len()`. A blob shorter than 128 bytes gets generic labels for the fixed fields that fit.
pub fn annotate(edid: &Edid) -> Vec<Span> {
    let raw = &edid.raw;
    let mut spans = Vec::new();
    let mut push = |offset: usize, len: usize, label: String| {
        if offset + len <= raw.len() {
            spans.push(Span { offset, len, label });
        }
    };
    let mark = |block: usize| {
        let valid = edid.checksums.iter().find(|c| c.block == block);
        if valid.is_some_and(|c| c.valid) {
            "✓"
        } else {
            "✗"
        }
    };

    let base = edid.base.as_ref();
    push(0, 8, "header".into());
    push(
        8,
        4,
        match base {
            Some(b) => format!(
                "manufacturer {} product {:04X}",
                b.manufacturer, b.product_code
            ),
            None => "manufacturer".into(),
        },
    );
    push(12, 4, "serial".into());
    push(
        16,
        2,
        match base {
            Some(b) => format!("week {} {}", b.week, b.year),
            None => "week/year".into(),
        },
    );
    push(
        18,
        2,
        match base {
            Some(b) => format!("EDID {}", b.version),
            None => "EDID version".into(),
        },
    );
    push(20, 5, "input".into());
    push(25, 10, "chromaticity".into());
    push(35, 3, "established timings".into());
    push(38, 16, "standard timings".into());

    for (slot, off) in (54..=108).step_by(18).enumerate() {
        let Some(d) = raw
            .get(off..off + 18)
            .and_then(|s| <&[u8; 18]>::try_from(s).ok())
        else {
            continue;
        };
        let label = if d[..3] == [0, 0, 0] {
            match (d[3], base) {
                (0xFD, Some(BaseBlock { range: Some(r), .. })) => {
                    format!("range {}-{} Hz", r.v_min, r.v_max)
                }
                (
                    0xFC,
                    Some(BaseBlock {
                        monitor_name: Some(n),
                        ..
                    }),
                ) => format!("name \"{n}\""),
                (
                    0xFF,
                    Some(BaseBlock {
                        serial_text: Some(n),
                        ..
                    }),
                ) => format!("serial \"{n}\""),
                _ => "descriptor".into(),
            }
        } else if base.is_some()
            && let Some(t) = parse_dtd(d)
        {
            let hz = (t.refresh * 100.0).round() / 100.0;
            format!("DTD {} {}×{} @ {hz}", slot + 1, t.h_active, t.v_active)
        } else {
            "descriptor".into()
        };
        push(off, 18, label);
    }
    if let Some(base) = base {
        push(126, 1, format!("extensions {}", base.ext_count));
        push(127, 1, format!("checksum {}", mark(0)));
    }

    for ext in &edid.extensions {
        let start = ext.index * BLOCK;
        push(start, BLOCK - 1, format!("{} extension", ext.kind));
        push(
            start + BLOCK - 1,
            1,
            format!("checksum {}", mark(ext.index)),
        );
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edid::decode;
    use crate::edid::testdata::{synthetic_base, synthetic_with_cta};

    fn at(spans: &[Span], offset: usize) -> Option<&Span> {
        spans.iter().find(|s| s.offset == offset)
    }

    #[test]
    fn annotate_base_block_labels() {
        let spans = annotate(&decode(&synthetic_base()));
        let h = at(&spans, 0).unwrap();
        assert_eq!((h.label.as_str(), h.len), ("header", 8));
        assert_eq!(
            at(&spans, 8).unwrap().label,
            "manufacturer DEL product A0B1"
        );
        assert_eq!(at(&spans, 16).unwrap().label, "week 10 2020");
        assert_eq!(at(&spans, 18).unwrap().label, "EDID 1.4");
        assert_eq!(at(&spans, 72).unwrap().label, "range 56-76 Hz");
        assert_eq!(at(&spans, 90).unwrap().label, "name \"DELL TEST\"");
        assert_eq!(at(&spans, 108).unwrap().label, "serial \"ABC123\"");
        assert_eq!(at(&spans, 126).unwrap().label, "extensions 0");
        assert!(at(&spans, 127).unwrap().label.starts_with("checksum"));
        assert_eq!(at(&spans, 127).unwrap().label, "checksum ✓");
    }

    #[test]
    fn annotate_first_dtd_has_resolution() {
        let spans = annotate(&decode(&synthetic_base()));
        let s = at(&spans, 54).unwrap();
        assert_eq!(s.len, 18);
        assert_eq!(s.label, "DTD 1 1920×1080 @ 60");
    }

    #[test]
    fn annotate_truncated_is_safe() {
        let raw = synthetic_base();
        let spans = annotate(&decode(&raw[..100]));
        let h = at(&spans, 0).unwrap();
        assert_eq!((h.label.as_str(), h.len), ("header", 8));
        assert!(at(&spans, 54).is_some());
        assert!(at(&spans, 72).is_some_and(|s| s.label == "descriptor"));
        assert!(at(&spans, 90).is_none());
        assert!(spans.iter().all(|s| s.offset + s.len <= 100));
    }

    #[test]
    fn annotate_partial_trailing_bytes() {
        let mut raw = synthetic_base().to_vec();
        raw.extend_from_slice(&[0xAA, 0xBB]);
        let spans = annotate(&decode(&raw));
        assert!(spans.iter().all(|s| s.offset + s.len <= 130));
        assert_eq!(at(&spans, 0).unwrap().label, "header");
        assert_eq!(at(&spans, 127).unwrap().label, "checksum ✓");
        assert!(at(&spans, 54).is_some());
    }

    #[test]
    fn annotate_corrupt_descriptor_does_not_shift_dtd_labels() {
        let mut raw = synthetic_base();
        let dtd = crate::edid::testdata::DTD_1080P60;
        raw[54..72].copy_from_slice(&[0, 0, 7, 0x10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        raw[72..90].copy_from_slice(&dtd);
        crate::edid::testdata::fix_checksum(&mut raw);
        let spans = annotate(&decode(&raw));
        assert_eq!(at(&spans, 54).unwrap().label, "descriptor");
        assert_eq!(at(&spans, 72).unwrap().label, "DTD 2 1920×1080 @ 60");
    }

    #[test]
    fn annotate_empty() {
        assert!(annotate(&decode(&[])).is_empty());
    }

    #[test]
    fn annotate_spans_do_not_overlap() {
        let raw = synthetic_with_cta();
        let spans = annotate(&decode(&raw));
        assert!(spans.iter().any(|s| s.offset == 128 && s.len == 127));
        assert_eq!(spans.last().unwrap().offset, 255);
        assert!(spans.iter().all(|s| s.offset + s.len <= raw.len()));
        for w in spans.windows(2) {
            assert!(w[1].offset >= w[0].offset + w[0].len);
        }
    }
}
