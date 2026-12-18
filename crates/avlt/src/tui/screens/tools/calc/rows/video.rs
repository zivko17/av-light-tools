//! Video: screen size, bitrate, projector, pixel pitch, brightness, viewing angle and
//! camera.

use avlt_core::calc::{
    bitrate::{BitrateInput, BitrateResult},
    brightness::{BrightnessContent, BrightnessInput, BrightnessResult},
    camera::{CameraInput, CameraResult},
    pixelpitch::PixelPitchResult,
    projector::{ProjectorInput, ProjectorResult},
    screen::{Content, ScreenMode, ScreenResult},
    viewangle::{ViewAngleInput, ViewAngleResult},
};

use super::View;
use crate::cli::calc::n;
use crate::tui::screens::tools::calc::CalcView;

pub fn screen(r: &ScreenResult) -> CalcView {
    let mut v = View::default();
    let u = &r.unit;
    let name = match r.content {
        Content::Detailed => "detailed",
        Content::Basic => "basic",
        Content::Passive => "passive",
    };
    match r.mode {
        ScreenMode::Forward => {
            let inches = r.diagonal_in.unwrap_or(0.0);
            v.head(
                "Min diagonal",
                format!("{} {u} (~{} in)", n(r.diagonal, 2), n(inches, 0)),
            );
            v.head("Width", format!("{} {u}", n(r.width, 2)));
            v.row("Farthest viewer", format!("{} {u}", r.view_distance));
            v.row("Min image height", format!("{} {u}", n(r.height, 2)));
            v.row("Min image width", format!("{} {u}", n(r.width, 2)));
            v.row(
                "Min diagonal",
                format!("{} {u}  (~{} in)", n(r.diagonal, 2), n(inches, 0)),
            );
        }
        ScreenMode::Reverse => {
            v.head(
                "Max view distance",
                format!("{} {u}", n(r.view_distance, 2)),
            );
            v.head("Diagonal", format!("{} {u}", r.diagonal));
            v.row("Diagonal", format!("{} {u}", r.diagonal));
            v.row("Image height", format!("{} {u}", n(r.height, 2)));
            v.row("Image width", format!("{} {u}", n(r.width, 2)));
            v.row(
                "Max view distance",
                format!("{} {u}   (farthest viewer)", n(r.view_distance, 2)),
            );
        }
    }
    v.row("Guideline", format!("AVIXA {}:1, {name}", r.ratio));
    v.note("Guideline only - verify with full AVIXA DISCAS for critical designs.");
    v.done()
}

pub fn bitrate(r: &BitrateResult, a: &BitrateInput) -> CalcView {
    let mut v = View::default();
    v.head("Uncompressed", format!("{} Mbps", n(r.raw_mbps, 0)));
    v.head("NDI HB", format!("~{} Mbps", n(r.ndi_hb_mbps, 0)));
    v.row(
        "Format",
        format!(
            "{} x {} @ {}fps, {}-bit, {}ch",
            a.width, a.height, a.fps, a.bit_depth, a.channels
        ),
    );
    v.row(
        "Uncompressed",
        format!(
            "{} Mbps   ({} GB/hour)",
            n(r.raw_mbps, 0),
            n(r.raw_gb_per_hour, 1)
        ),
    );
    v.row(
        "NDI High BW",
        format!(
            "~{} Mbps   (~{} GB/hour)",
            n(r.ndi_hb_mbps, 0),
            n(r.ndi_hb_gb_per_hour, 1)
        ),
    );
    v.row(
        "NDI|HX",
        format!("~{} Mbps   (H.264/5)", n(r.ndi_hx_mbps, 0)),
    );
    if (r.hours - 1.0).abs() > f64::EPSILON {
        v.row(
            &format!("Uncompressed x {}h", r.hours),
            format!("{} GB", n(r.raw_gb_total, 1)),
        );
    }
    v.note("NDI figures are estimates; real bitrate varies with content.");
    v.done()
}

pub fn projector(r: &ProjectorResult, a: &ProjectorInput) -> CalcView {
    let mut v = View::default();
    if let Some(d) = r.throw_distance_m {
        v.head("Throw distance", format!("{} m", n(d, 2)));
    } else if let Some(t) = r.throw_ratio {
        v.head("Throw ratio", n(t, 2));
    }
    v.head("Brightness", format!("~{} lm", n(r.lumens, 0)));
    v.row(
        "Image",
        format!(
            "{} x {} m  ({} ft^2)",
            n(r.width_m, 2),
            n(r.height_m, 2),
            n(r.area_ft2, 1)
        ),
    );
    if let Some(d) = r.throw_distance_m {
        v.row(
            "Throw distance",
            format!("{} m   (ratio {})", n(d, 2), a.throw_ratio),
        );
    } else if let Some(t) = r.throw_ratio {
        v.row(
            "Throw ratio",
            format!("{}   (at {} m)", n(t, 2), a.distance),
        );
    }
    v.row(
        "Brightness",
        format!(
            "~{} ANSI lumens   (target {} fL, gain {})",
            n(r.lumens, 0),
            r.target_fl,
            r.gain
        ),
    );
    v.note("Brightness is a guideline; raise target fL for high ambient light.");
    v.done()
}

pub fn pixelpitch(r: &PixelPitchResult) -> CalcView {
    let mut v = View::default();
    if let (Some(d), Some(p)) = (r.distance_m, r.max_pitch_mm) {
        v.head("Max pitch", format!("{} mm", n(p, 2)));
        v.row("Viewing distance", format!("{d} m"));
        v.row(
            "Recommended max pitch",
            format!("{} mm   (retina, ~pitch x 3.44 m)", n(p, 2)),
        );
    }
    if let (Some(p), Some(d)) = (r.pitch_mm, r.min_distance_m) {
        v.head("Min distance", format!("{} m", n(d, 2)));
        v.row("Pixel pitch", format!("{p} mm"));
        v.row(
            "Optimal min dist",
            format!("{} m   (retina, 1px/arcmin)", n(d, 2)),
        );
    }
    if let Some(res) = &r.resolution {
        v.head("Resolution", format!("{} x {} px", res.width, res.height));
        v.row(
            "Resolution",
            format!(
                "{} x {} px  ({} MP)",
                res.width,
                res.height,
                n(res.megapixels, 1)
            ),
        );
    }
    v.done()
}

pub fn brightness(r: &BrightnessResult, a: &BrightnessInput) -> CalcView {
    let mut v = View::default();
    let name = match r.content {
        BrightnessContent::Basic => "basic",
        BrightnessContent::Detailed => "detailed",
    };
    v.head("Required", format!("~{} nits", n(r.required_nits, 0)));
    v.head("Contrast", format!("{}:1", r.contrast_ratio));
    v.row("Ambient", format!("{} lux", a.ambient_lux));
    v.row(
        "Reflected light",
        format!("{} nits", n(r.reflected_nits, 1)),
    );
    v.row(
        "Required display",
        format!(
            "~{} nits   (for {}:1 contrast, {name})",
            n(r.required_nits, 0),
            r.contrast_ratio
        ),
    );
    v.note("Estimate from ambient reflection; verify with AVIXA ambient-light method.");
    v.done()
}

pub fn viewangle(r: &ViewAngleResult, a: &ViewAngleInput) -> CalcView {
    let mut v = View::default();
    v.head("Usable width", format!("{} m", n(r.usable_width_m, 2)));
    if let Some(deg) = r.screen_edge_angle_deg {
        v.head("Edge angle", format!("{} deg", n(deg, 1)));
    }
    v.row("Viewer distance", format!("{} m", a.distance));
    v.row("Max off-axis", format!("+/-{} deg", a.max_angle));
    v.row(
        "Usable width",
        format!(
            "{} m   (+/-{} m from centre)",
            n(r.usable_width_m, 2),
            n(r.half_width_m, 2)
        ),
    );
    if let Some(deg) = r.screen_edge_angle_deg {
        v.row(
            "Screen-edge angle",
            format!("{} deg   (from a centre seat)", n(deg, 1)),
        );
    }
    v.note("AVIXA viewing-cone guideline; check the display's own spec angle.");
    v.done()
}

pub fn camera(r: &CameraResult, a: &CameraInput) -> CalcView {
    let mut v = View::default();
    v.head("HFOV", format!("{} deg", n(r.hfov_deg, 1)));
    v.row("Horizontal FOV", format!("{} deg", n(r.hfov_deg, 1)));
    if let (Some(w), Some(ppm)) = (r.fov_width_m, r.px_per_m) {
        v.head(
            &format!("@ {} m", a.distance),
            format!("{} px/m", n(ppm, 0)),
        );
        v.row(
            &format!("FOV width @ {}m", a.distance),
            format!("{} m  ->  {} px/m", n(w, 2), n(ppm, 0)),
        );
    }
    v.gap();
    for d in &r.dori {
        v.row(
            &format!("{} ({} px/m)", d.name, d.px_per_m),
            format!("up to {} m", n(d.max_distance_m, 1)),
        );
    }
    v.note("DORI: max distance at each pixel-density threshold.");
    v.done()
}
