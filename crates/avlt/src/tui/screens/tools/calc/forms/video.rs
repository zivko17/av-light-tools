//! Video: screen size, bitrate, projector, pixel pitch, brightness, viewing angle and
//! camera.

use avlt_core::calc::{
    bitrate::{self, BitrateInput},
    brightness::{self, BrightnessContent, BrightnessInput},
    camera::{self, CameraInput},
    pixelpitch::{self, PixelPitchInput},
    projector::{self, ProjectorInput},
    screen::{self, Content, ScreenInput},
    viewangle::{self, ViewAngleInput},
};

use super::{Reader, choice, content_index, core_error, int, num, text};
use crate::tui::screens::tools::calc::{CalcView, FieldErrors, rows};
use crate::tui::widgets::Field;

pub(super) fn screen_fields() -> Vec<Field> {
    let d = ScreenInput::default();
    vec![
        num("Farthest viewer", "", 6.0),
        num("Diagonal (reverse)", "", d.diagonal),
        choice(
            "Content",
            vec!["detailed (4:1)", "basic (6:1)", "passive (8:1)"],
            content_index(d.content),
        ),
        text("Aspect (w:h)", &d.aspect),
        text("Unit (m / ft)", &d.unit),
    ]
}

pub(super) fn screen(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = ScreenInput {
        distance: r.opt_num(0),
        diagonal: r.opt_num(1),
        content: [Content::Detailed, Content::Basic, Content::Passive]
            .get(r.choice(2))
            .copied()
            .unwrap_or(Content::Basic),
        aspect: r.text(3),
        unit: r.text(4),
    };
    r.finish()?;
    screen::screen(&input)
        .map(|v| rows::screen(&v))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("invalid aspect", Some(3), None),
                    ("distance", Some(0), None),
                    ("diagonal", Some(1), None),
                    (
                        "give",
                        Some(0),
                        Some("enter a viewer distance or a diagonal"),
                    ),
                ],
            )
        })
}

pub(super) fn bitrate_fields() -> Vec<Field> {
    let d = BitrateInput::default();
    vec![
        int("Width", "px", 1920, Some(1)),
        int("Height", "px", 1080, Some(1)),
        num("FPS", "", d.fps),
        int("Bit depth", "bit", d.bit_depth, Some(1)),
        int("Channels", "", d.channels, Some(1)),
        num("Hours", "h", d.hours),
    ]
}

pub(super) fn bitrate(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = BitrateInput {
        width: r.int(0),
        height: r.int(1),
        fps: r.num(2),
        bit_depth: r.int(3),
        channels: r.int(4),
        hours: r.num(5),
    };
    r.finish()?;
    bitrate::bitrate(&input)
        .map(|v| rows::bitrate(&v, &input))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("width and height", Some(0), None),
                    ("bit depth and channels", Some(3), None),
                    ("fps", Some(2), None),
                    ("hours", Some(5), None),
                ],
            )
        })
}

pub(super) fn projector_fields() -> Vec<Field> {
    let d = ProjectorInput::default();
    vec![
        num("Image width", "m", 3.0),
        num("Diagonal", "m", d.diagonal),
        text("Aspect (w:h)", &d.aspect),
        num("Throw ratio", "", 1.5),
        num("Distance", "m", d.distance),
        num("Screen gain", "", d.gain),
        num("Target", "fL", d.target_fl),
    ]
}

pub(super) fn projector(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = ProjectorInput {
        width: r.opt_num(0),
        diagonal: r.opt_num(1),
        aspect: r.text(2),
        throw_ratio: r.opt_num(3),
        distance: r.opt_num(4),
        gain: r.num(5),
        target_fl: r.num(6),
    };
    r.finish()?;
    projector::projector(&input)
        .map(|v| rows::projector(&v, &input))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("invalid aspect", Some(2), None),
                    ("width", Some(0), None),
                    ("diagonal", Some(1), None),
                    ("throw-ratio", Some(3), None),
                    ("distance", Some(4), None),
                    ("gain", Some(5), None),
                    ("target-fl", Some(6), None),
                    ("give", Some(0), Some("enter an image width or a diagonal")),
                ],
            )
        })
}

pub(super) fn pixelpitch_fields() -> Vec<Field> {
    let d = PixelPitchInput::default();
    vec![
        num("Pitch", "mm", 2.6),
        num("Viewing distance", "m", d.distance),
        num("Wall width", "m", d.width_m),
        num("Wall height", "m", d.height_m),
    ]
}

pub(super) fn pixelpitch(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = PixelPitchInput {
        pitch: r.opt_num(0),
        distance: r.opt_num(1),
        width_m: r.opt_num(2),
        height_m: r.opt_num(3),
    };
    r.finish()?;
    pixelpitch::pixelpitch(&input)
        .map(|v| rows::pixelpitch(&v))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("pitch", Some(0), None),
                    ("distance", Some(1), None),
                    ("width-m", Some(2), None),
                    ("height-m", Some(3), None),
                    ("give", Some(0), Some("enter a pitch or a viewing distance")),
                ],
            )
        })
}

pub(super) fn brightness_fields() -> Vec<Field> {
    let d = BrightnessInput::default();
    vec![
        num("Ambient", "lux", 300.0),
        num("Reflectance", "0-1", d.reflectance),
        choice(
            "Content",
            vec!["basic (7:1)", "detailed (15:1)"],
            usize::from(d.content == BrightnessContent::Detailed),
        ),
    ]
}

pub(super) fn brightness(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = BrightnessInput {
        ambient_lux: r.num(0),
        reflectance: r.num(1),
        content: if r.choice(2) == 1 {
            BrightnessContent::Detailed
        } else {
            BrightnessContent::Basic
        },
    };
    r.finish()?;
    brightness::brightness(&input)
        .map(|v| rows::brightness(&v, &input))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("ambient lux", Some(0), None),
                    ("reflectance", Some(1), None),
                ],
            )
        })
}

pub(super) fn viewangle_fields() -> Vec<Field> {
    let d = ViewAngleInput::default();
    vec![
        num("Viewer distance", "m", 5.0),
        num("Max angle", "deg", d.max_angle),
        num("Screen width", "m", d.screen_width),
    ]
}

pub(super) fn viewangle(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = ViewAngleInput {
        distance: r.num(0),
        max_angle: r.num(1),
        screen_width: r.opt_num(2),
    };
    r.finish()?;
    viewangle::viewangle(&input)
        .map(|v| rows::viewangle(&v, &input))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("distance", Some(0), None),
                    ("max-angle", Some(1), None),
                    ("screen-width", Some(2), None),
                ],
            )
        })
}

pub(super) fn camera_fields() -> Vec<Field> {
    let d = CameraInput::default();
    vec![
        num("Focal length", "mm", 4.0),
        num("Sensor width", "mm", d.sensor_width),
        int("H resolution", "px", d.h_resolution, Some(1)),
        num("Distance", "m", d.distance),
    ]
}

pub(super) fn camera(r: &mut Reader) -> Result<CalcView, FieldErrors> {
    let input = CameraInput {
        focal_length: r.num(0),
        sensor_width: r.num(1),
        h_resolution: r.int(2),
        distance: r.opt_num(3),
    };
    r.finish()?;
    camera::camera(&input)
        .map(|v| rows::camera(&v, &input))
        .map_err(|e| {
            core_error(
                e,
                &[
                    ("focal length", Some(0), None),
                    ("sensor-width", Some(1), None),
                    ("h-resolution", Some(2), None),
                    ("distance", Some(3), None),
                ],
            )
        })
}
