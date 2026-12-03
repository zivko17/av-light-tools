//! The HEX panel: the raw EDID in lines of 16 bytes, each with the labels of the byte
//! ranges ([`annotate`]) that start on it.

use avlt_core::edid::Edid;
use avlt_core::edid::annotate::{self, annotate};

/// Bytes per hex line.
pub const PER_LINE: usize = 16;

/// One line of the hex dump.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexLine {
    pub offset: usize,
    /// Up to [`PER_LINE`] bytes (fewer on the last line of a short blob).
    pub bytes: Vec<u8>,
    /// The labels of the spans that start on this line, in order.
    pub labels: Vec<String>,
}

impl HexLine {
    /// `00 FF FF FF FF FF FF 00  3A D3 …`: two groups of eight, padded to a full line.
    pub fn hex_text(&self) -> String {
        let mut out = String::with_capacity(PER_LINE * 3 + 1);
        for i in 0..PER_LINE {
            if i == PER_LINE / 2 {
                out.push(' ');
            }
            match self.bytes.get(i) {
                Some(b) => out.push_str(&format!("{b:02X}")),
                None => out.push_str("  "),
            }
            if i + 1 < PER_LINE {
                out.push(' ');
            }
        }
        out
    }
}

/// Every present byte of `edid.raw`, labelled with whatever spans `annotate` gives
/// (a truncated blob gets the generic labels of the fixed fields that fit).
pub fn hex_lines(edid: &Edid) -> Vec<HexLine> {
    let spans: Vec<annotate::Span> = annotate(edid);
    edid.raw
        .chunks(PER_LINE)
        .enumerate()
        .map(|(i, chunk)| {
            let offset = i * PER_LINE;
            HexLine {
                offset,
                bytes: chunk.to_vec(),
                labels: spans
                    .iter()
                    .filter(|s| (offset..offset + PER_LINE).contains(&s.offset))
                    .map(|s| s.label.clone())
                    .collect(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use avlt_core::edid::decode;

    #[test]
    fn lines_cover_every_byte_with_labels() {
        let raw = crate::tui::screens::sample::edid_256();
        let lines = hex_lines(&decode(&raw));
        assert_eq!(lines.len(), 16);
        assert_eq!(lines[0].labels[0], "header");
        assert!(lines[0].hex_text().starts_with("00 FF FF FF FF FF FF 00  "));
        let short = hex_lines(&decode(&raw[..100]));
        assert_eq!(short.iter().map(|l| l.bytes.len()).sum::<usize>(), 100);
        assert_eq!(short.last().map(|l| l.offset), Some(96));
        assert_eq!(short.last().map(|l| l.hex_text().len()), Some(48));
    }
}
