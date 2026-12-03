//! The LED wall.

use avlt_core::calc::{
    led_cabinets::led_cabinets,
    ledwall::{
        self, Distribution, LedWallInput, MAX_WALL_SIDE, NOVA_RECV_CARDS, NOVA_SENDERS, PowerBasis,
    },
};

use super::{Reader, choice, core_error, int, num, text_unit};
use crate::tui::screens::tools::calc::{CalcView, FieldErrors, rows};
use crate::tui::widgets::Field;

/// The first option of the optional choices (cabinet, receiving card, sender).
const NONE: &str = "(none)";

const L_COLS: usize = 0;
const L_ROWS: usize = 1;
const L_CABINET: usize = 2;
const L_RECV_CARD: usize = 14;
const L_SENDER: usize = 15;

pub(super) fn ledwall_fields() -> Vec<Field> {
    let d = LedWallInput::default();
    let mut cabinets = vec![NONE];
    cabinets.extend(led_cabinets().iter().map(|c| c.key.as_str()));
    let mut cards = vec![NONE];
    cards.extend(NOVA_RECV_CARDS.iter().map(|c| c.name));
    let mut senders = vec![NONE];
    senders.extend(NOVA_SENDERS.iter().map(|s| s.name));
    let first_preset = usize::from(cabinets.len() > 1);
    vec![
        int("Cabinets wide", "", 10, Some(1)),
        int("Cabinets high", "", 5, Some(1)),
        choice("Cabinet preset", cabinets, first_preset),
        int("Cabinet px W", "0 = preset", d.cab_px_w, None),
        int("Cabinet px H", "0 = preset", d.cab_px_h, None),
        num("Cabinet W (mm)", "0 = preset", d.cab_wmm),
        num("Cabinet H (mm)", "0 = preset", d.cab_hmm),
        text_unit(
            "Environment",
            "empty = preset",
            d.env.as_deref().unwrap_or(""),
        ),
        num("Peak / cabinet (W)", "0 = preset", d.max_watt),
        num("Peak density (W/m2)", "0 = preset", d.max_wm2),
        num("Average factor", "0-1", d.avg_factor),
        num("Weight (kg)", "0 = preset", d.weight_kg),
        num("Brightness (nits)", "0 = preset", d.nits),
        int("Recv cards / cabinet", "0 = preset", d.recv_per_cab, None),
        choice("Receiving card", cards, 0),
        choice("Sender", senders, 0),
        num("Voltage", "V", d.voltage),
        num("Breaker", "A", d.breaker_a),
        int("Max chain", "0 = no limit", d.max_chain, None),
        choice(
            "Power basis",
            vec!["average", "peak"],
            usize::from(d.power_basis == PowerBasis::Max),
        ),
        num("Px per port", "px", d.px_per_port),
        choice(
            "Distribution",
            vec!["vertical", "horizontal"],
            usize::from(d.distribution == Distribution::Horizontal),
        ),
        Field::toggle("Redundant", d.redundant),
    ]
}

pub(super) fn ledwall(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let pick = |i: usize, names: Vec<&'static str>| {
        let c = r.choice(i);
        (c > 0)
            .then(|| names.get(c - 1).map(|s| (*s).to_string()))
            .flatten()
    };
    let cabinet = pick(
        L_CABINET,
        led_cabinets().iter().map(|c| c.key.as_str()).collect(),
    );
    let recv_card = pick(
        L_RECV_CARD,
        NOVA_RECV_CARDS.iter().map(|c| c.name).collect(),
    );
    let sender = pick(L_SENDER, NOVA_SENDERS.iter().map(|s| s.name).collect());
    let input = LedWallInput {
        cols: r.int(L_COLS),
        rows: r.int(L_ROWS),
        cabinet,
        cab_px_w: r.opt_int(3),
        cab_px_h: r.opt_int(4),
        cab_wmm: r.opt_num(5),
        cab_hmm: r.opt_num(6),
        env: r.opt_text(7),
        max_watt: r.opt_num(8),
        max_wm2: r.opt_num(9),
        avg_factor: r.num(10),
        weight_kg: r.opt_num(11),
        nits: r.opt_num(12),
        recv_per_cab: r.opt_int(13),
        recv_card,
        sender,
        voltage: r.num(16),
        breaker_a: r.num(17),
        max_chain: r.opt_int(18),
        power_basis: if r.choice(19) == 1 {
            PowerBasis::Max
        } else {
            PowerBasis::Avg
        },
        px_per_port: r.num(20),
        distribution: if r.choice(21) == 1 {
            Distribution::Horizontal
        } else {
            Distribution::Vertical
        },
        redundant: r.toggle(22),
    };
    // The core checks both sides in one message: mark the side that is wrong.
    for (i, v) in [(L_COLS, input.cols), (L_ROWS, input.rows)] {
        if v > MAX_WALL_SIDE {
            r.fail(i, format!("must be at most {MAX_WALL_SIDE}"));
        }
    }
    r.finish()?;
    ledwall::ledwall(&input)
        .map(|v| rows::ledwall(&v))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("cols and rows", Some(L_COLS), None),
                    ("cab-wmm", Some(5), None),
                    ("cab-hmm", Some(6), None),
                    ("max-watt", Some(8), None),
                    ("max-wm2", Some(9), None),
                    ("weight-kg", Some(11), None),
                    ("nits", Some(12), None),
                    ("avg-factor", Some(10), None),
                    ("voltage", Some(16), None),
                    ("breaker-a", Some(17), None),
                    ("px-per-port", Some(20), None),
                    ("unknown cabinet", Some(L_CABINET), None),
                    (
                        "need per-cabinet resolution",
                        Some(L_CABINET),
                        Some("choose a preset, or enter the cabinet px W and H"),
                    ),
                ],
            )
        })
}
