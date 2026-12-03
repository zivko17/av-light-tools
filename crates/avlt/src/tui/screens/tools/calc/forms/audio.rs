//! Audio: bandwidth, ceiling speakers, cable loss and DSP.

use avlt_core::calc::{
    audiobw::{self, AudioBwInput},
    cable::{self, CableInput, CableType},
    dsp::{self, DspInput},
    speaker::{self, SpeakerInput},
};

use super::{Reader, choice, core_error, int, num};
use crate::tui::screens::tools::calc::{CalcView, FieldErrors, rows};
use crate::tui::widgets::Field;

pub(super) fn audiobw_fields() -> Vec<Field> {
    let d = AudioBwInput::default();
    vec![
        int("Channels", "", d.channels, Some(1)),
        int("Sample rate", "Hz", d.sample_rate, Some(1)),
        int("Bit depth", "bit", d.bit_depth, Some(1)),
        num("Frequency", "Hz", d.freq),
    ]
}

pub(super) fn audiobw(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = AudioBwInput {
        channels: r.int(0),
        sample_rate: r.int(1),
        bit_depth: r.int(2),
        freq: r.opt_num(3),
    };
    r.finish()?;
    audiobw::audiobw(&input)
        .map(|v| rows::audiobw(&v, &input))
        .map_err(|e| core_error(e, &[("channels", Some(0), None), ("freq", Some(3), None)]))
}

pub(super) fn speaker_fields() -> Vec<Field> {
    let d = SpeakerInput::default();
    vec![
        num("Ceiling height", "m", 3.0),
        num("Ear height", "m", d.ear_height),
        num("Coverage angle", "deg", d.coverage_angle),
        num("Room width", "m", 10.0),
        num("Room length", "m", 8.0),
        int("Speakers (amp)", "", d.speakers, None),
        num("Watts each", "W", d.watts_each),
        num("Headroom", "dB", d.headroom_db),
    ]
}

pub(super) fn speaker(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = SpeakerInput {
        ceiling_height: r.opt_num(0),
        ear_height: r.num(1),
        coverage_angle: r.num(2),
        room_width: r.opt_num(3),
        room_length: r.opt_num(4),
        speakers: r.opt_int(5),
        watts_each: r.opt_num(6),
        headroom_db: r.num(7),
    };
    r.finish()?;
    speaker::speaker(&input)
        .map(|v| rows::speaker(&v, &input))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("ceiling", Some(0), None),
                    ("ear-height", Some(1), None),
                    ("coverage-angle", Some(2), None),
                    ("room-width", Some(3), None),
                    ("room-length", Some(4), None),
                    ("watts-each", Some(6), None),
                    ("headroom-db", Some(7), None),
                    (
                        "give",
                        Some(0),
                        Some("enter a ceiling height, or speakers and watts each"),
                    ),
                ],
            )
        })
}

pub(super) fn cable_fields() -> Vec<Field> {
    let d = CableInput::default();
    vec![
        choice(
            "Type",
            vec!["speaker", "coax"],
            usize::from(d.kind == CableType::Coax),
        ),
        int("AWG", "", d.awg, None),
        num("Length", "m", 20.0),
        num("Impedance", "ohm", d.impedance),
        num("Attenuation", "dB/100 m", d.atten_per_100m),
        num("Budget", "dB", d.max_db),
    ]
}

pub(super) fn cable(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = CableInput {
        kind: if r.choice(0) == 1 {
            CableType::Coax
        } else {
            CableType::Speaker
        },
        awg: r.int(1),
        length_m: r.opt_num(2),
        impedance: r.num(3),
        atten_per_100m: r.opt_num(4),
        max_db: r.opt_num(5),
    };
    r.finish()?;
    cable::cable(&input)
        .map(|v| rows::cable(&v, &input))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("length-m", Some(2), None),
                    ("AWG", Some(1), None),
                    (
                        "give a --length-m and/or",
                        Some(2),
                        Some("enter a length and/or a dB budget"),
                    ),
                    ("give", Some(2), Some("enter a length")),
                    ("impedance", Some(3), None),
                    ("atten-per-100m", Some(4), None),
                    ("max-db", Some(5), None),
                ],
            )
        })
}

pub(super) fn dsp_fields() -> Vec<Field> {
    let d = DspInput::default();
    vec![
        Field::number("Level", "dBu", None).with_value("4"),
        Field::text("Latencies (a, b, c)"),
        int("Matrix inputs", "", d.inputs, None),
        int("Matrix outputs", "", d.outputs, None),
    ]
}

pub(super) fn dsp(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let dbu = r.maybe_num(0);
    let latencies_ms = r.list(1);
    let (inputs, outputs) = (r.opt_int(2), r.opt_int(3));
    r.finish()?;
    let input = DspInput {
        dbu,
        latencies_ms,
        inputs,
        outputs,
    };
    dsp::dsp(&input).map(|v| rows::dsp(&v)).map_err(|e| {
        core_error(
            e,
            &[
                ("dBu", Some(0), None),
                ("latencies", Some(1), None),
                (
                    "give",
                    None,
                    Some("enter a level, a latency chain, or both matrix sizes"),
                ),
            ],
        )
    })
}
