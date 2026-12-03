//! Parsing of the WAVEFORMATEX blob Core Audio stores for an endpoint's engine format.

use super::model::AudioFormat;

const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

/// Reads sample rate, bit depth and channels from a little-endian WAVEFORMATEX (or
/// WAVEFORMATEXTENSIBLE) blob. For the extensible header `wBitsPerSample` is only the
/// container size, so `wValidBitsPerSample` wins when present and non-zero.
pub fn parse_wave_format(blob: &[u8]) -> Option<AudioFormat> {
    if blob.len() < 16 {
        return None;
    }
    let u16_at = |i: usize| u16::from_le_bytes([blob[i], blob[i + 1]]);
    let tag = u16_at(0);
    let channels = u16_at(2);
    let rate = u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]);
    let mut bits = u16_at(14);
    if tag == WAVE_FORMAT_EXTENSIBLE && blob.len() >= 20 {
        let valid = u16_at(18);
        if valid != 0 {
            bits = valid;
        }
    }
    (rate != 0 && channels != 0).then_some(AudioFormat {
        sample_rate_hz: rate,
        bits,
        channels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(tag: u16, ch: u16, rate: u32, bits: u16, len: usize, valid: u16) -> Vec<u8> {
        let mut b = vec![0u8; len];
        b[0..2].copy_from_slice(&tag.to_le_bytes());
        b[2..4].copy_from_slice(&ch.to_le_bytes());
        b[4..8].copy_from_slice(&rate.to_le_bytes());
        b[14..16].copy_from_slice(&bits.to_le_bytes());
        if len >= 20 {
            b[18..20].copy_from_slice(&valid.to_le_bytes());
        }
        b
    }

    fn fmt(rate: u32, bits: u16, ch: u16) -> Option<AudioFormat> {
        Some(AudioFormat {
            sample_rate_hz: rate,
            bits,
            channels: ch,
        })
    }

    #[test]
    fn pcm_16_and_18_bytes() {
        assert_eq!(
            parse_wave_format(&blob(1, 2, 44100, 16, 16, 0)),
            fmt(44100, 16, 2)
        );
        assert_eq!(
            parse_wave_format(&blob(1, 2, 48000, 16, 18, 0)),
            fmt(48000, 16, 2)
        );
    }

    #[test]
    fn extensible_uses_valid_bits() {
        let b = blob(0xFFFE, 2, 48000, 32, 40, 24);
        assert_eq!(parse_wave_format(&b), fmt(48000, 24, 2));
    }

    #[test]
    fn extensible_with_zero_valid_bits_uses_container() {
        let b = blob(0xFFFE, 8, 96000, 32, 40, 0);
        assert_eq!(parse_wave_format(&b), fmt(96000, 32, 8));
    }

    #[test]
    fn short_blob_and_zero_rate_are_none() {
        assert_eq!(parse_wave_format(&[0u8; 15]), None);
        assert_eq!(parse_wave_format(&blob(1, 2, 0, 16, 16, 0)), None);
        assert_eq!(parse_wave_format(&blob(1, 0, 48000, 16, 16, 0)), None);
    }
}
