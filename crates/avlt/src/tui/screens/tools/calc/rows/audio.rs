//! Audio: bandwidth, ceiling speakers, cable loss and DSP.

use avlt_core::calc::{
    audiobw::{AudioBwInput, AudioBwResult},
    cable::{CableInput, CableRating, CableResult, CableType},
    dsp::DspResult,
    speaker::{SpeakerInput, SpeakerResult},
};
use avlt_core::sys::format::Level;

use super::View;
use crate::cli::calc::n;
use crate::tui::screens::tools::calc::CalcView;

pub fn audiobw(r: &AudioBwResult, a: &AudioBwInput) -> CalcView {
    let mut v = View::default();
    v.head("Data rate", format!("{} Mbps", n(r.mbps, 1)));
    v.row(
        "Format",
        format!(
            "{} ch x {} Hz x {}-bit",
            a.channels, a.sample_rate, a.bit_depth
        ),
    );
    v.row("Payload data rate", format!("{} Mbps", n(r.mbps, 1)));
    if let Some(w) = r.wavelength_m {
        v.head("Wavelength", format!("{} m", n(w, 3)));
        v.row(
            &format!("Wavelength @ {} Hz", a.freq),
            format!("{} m   (343 m/s)", n(w, 3)),
        );
    }
    v.note("Dante/AES67 add packet + protocol overhead on top.");
    v.done()
}

pub fn speaker(r: &SpeakerResult, a: &SpeakerInput) -> CalcView {
    let mut v = View::default();
    if let Some(c) = &r.coverage {
        v.head("Spacing", format!("{} m", n(c.spacing_overlap_m, 2)));
        if let Some(room) = &c.room {
            v.head("Speakers", room.total.to_string());
        }
        v.row(
            "Coverage diameter @ ear",
            format!("{} m", n(c.diameter_m, 2)),
        );
        v.row("Spacing (edge)", format!("{} m", n(c.spacing_edge_m, 2)));
        v.row(
            "Spacing (0.707)",
            format!("{} m   (even coverage)", n(c.spacing_overlap_m, 2)),
        );
        if let Some(room) = &c.room {
            v.row(
                "Room",
                format!(
                    "{}x{} m -> {} x {} = {} speakers",
                    a.room_width, a.room_length, room.cols, room.rows, room.total
                ),
            );
        }
    }
    if let Some(amp) = &r.amp {
        v.head("Amp", format!("{} W", n(amp.required_w, 0)));
        v.row(
            "Amp",
            format!(
                "{} x {} W = {} W, +{} dB headroom -> {} W",
                amp.speakers,
                amp.watts_each,
                amp.total_w,
                amp.headroom_db,
                n(amp.required_w, 0)
            ),
        );
    }
    v.done()
}

pub fn cable(r: &CableResult, a: &CableInput) -> CalcView {
    let mut v = View::default();
    match r.kind {
        CableType::Speaker => {
            let (rating, level) = match r.rating {
                Some(CableRating::Good) => ("good", Level::Good),
                Some(CableRating::Marginal) => ("marginal", Level::Warn),
                Some(CableRating::Poor) => ("poor - go thicker", Level::Bad),
                None => ("", Level::Good),
            };
            let loss = n(r.loss_db.unwrap_or(0.0), 2);
            v.head("Loss", format!("{loss} dB"));
            v.head("Rating", rating);
            v.row(
                "Run",
                format!("AWG {}, {} m, {} ohm load", a.awg, a.length_m, a.impedance),
            );
            v.row(
                "Cable resistance",
                format!("{} ohm (round trip)", n(r.resistance_ohm.unwrap_or(0.0), 3)),
            );
            v.level(
                "Power loss",
                format!(
                    "{loss} dB  ({}%)  {rating}",
                    n(r.loss_percent.unwrap_or(0.0), 1)
                ),
                level,
            );
            v.note("Aim for <= 0.5 dB; go thicker for long runs.");
        }
        CableType::Coax => {
            if let Some(db) = r.attenuation_db {
                v.head("Attenuation", format!("{} dB", n(db, 1)));
                v.row(
                    &format!("Attenuation over {} m", a.length_m),
                    format!("{} dB", n(db, 1)),
                );
            }
            if let Some(len) = r.max_length_m {
                v.head("Max length", format!("{} m", n(len, 0)));
                v.row(
                    &format!("Max length for {} dB", a.max_db),
                    format!("{} m", n(len, 0)),
                );
            }
            v.note("SDI receivers tolerate ~20 dB; use your cable's dB/100m at the SDI clock.");
        }
    }
    v.done()
}

pub fn dsp(r: &DspResult) -> CalcView {
    let mut v = View::default();
    if let Some(l) = &r.level {
        v.head("Level", format!("{} Vrms", n(l.vrms, 4)));
        v.row(
            "Level",
            format!(
                "{} dBu = {} Vrms = {} dBV",
                l.dbu,
                n(l.vrms, 4),
                n(l.dbv, 2)
            ),
        );
    }
    if let Some(l) = &r.latency {
        let chain: Vec<String> = l.chain_ms.iter().map(f64::to_string).collect();
        v.head("Latency", format!("{} ms", n(l.total_ms, 2)));
        v.row(
            "Latency chain",
            format!("{} = {} ms total", chain.join(" + "), n(l.total_ms, 2)),
        );
    }
    if let Some(m) = &r.matrix {
        v.head("Crosspoints", n(m.crosspoints as f64, 0));
        v.row(
            "Matrix",
            format!(
                "{} in x {} out = {} crosspoints",
                m.inputs,
                m.outputs,
                n(m.crosspoints as f64, 0)
            ),
        );
    }
    v.note("Simplified helper; not a full DSP design tool.");
    v.done()
}
