//! Network: subnet and AV-over-IP.

use avlt_core::calc::{
    avoip::{self, AvoipInput},
    subnet,
};

use super::{Reader, core_error, int, num, text};
use crate::tui::screens::tools::calc::{CalcView, FieldErrors, rows};
use crate::tui::widgets::Field;

pub(super) fn subnet_fields() -> Vec<Field> {
    vec![
        text("CIDR", "192.168.1.0/24"),
        int("Devices", "", 0, None),
        int("Start host", "", 1, None),
    ]
}

pub(super) fn subnet(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    // A blank start host is the first host, as in the CLI (an explicit 0 is kept).
    let (cidr, devices, start) = (r.text(0), r.opt_int(1), r.int_or(2, 1));
    r.finish()?;
    let res = subnet::subnet(&cidr, devices, start);
    res.map(|v| rows::subnet(&v))
        .map_err(|e| core_error(e, &[("devices", Some(1), None), ("", Some(0), None)]))
}

pub(super) fn avoip_fields() -> Vec<Field> {
    let d = AvoipInput::default();
    vec![
        int("Width", "px", 1920, Some(1)),
        int("Height", "px", 1080, Some(1)),
        num("FPS", "", d.fps),
        int("Bit depth", "bit", d.bit_depth, Some(1)),
    ]
}

pub(super) fn avoip(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = AvoipInput {
        width: r.int(0),
        height: r.int(1),
        fps: r.num(2),
        bit_depth: r.int(3),
    };
    r.finish()?;
    avoip::avoip(&input).map(|v| rows::avoip(&v)).map_err(|e| {
        core_error(
            e,
            &[
                ("width and height", Some(0), None),
                ("bit depth", Some(3), None),
                ("fps", Some(2), None),
            ],
        )
    })
}
