//! One form per calculator, with the defaults of its core `XInput` and the examples the
//! GUI started from (subnet `192.168.1.0/24`, a 10×5 LED wall of the first preset, ...),
//! and the reading of a form into the core's input. One file per group: network,
//! video, audio, LED.
//!
//! A field that does not parse is marked with the form's message (`required`, `not a
//! number`, `must be at least 0`); a value the core refuses is marked on the field its
//! message names (see [`ErrRule`]), or shown on the result panel when no field is known.

mod audio;
mod led;
mod net;
mod video;

use avlt_core::Error;
use avlt_core::calc::screen::Content;

use super::{CalcKind, CalcView, FieldErrors};
use crate::tui::widgets::{Field, FieldKind, Form};

/// The calculator's form, with its default values.
pub fn form(kind: CalcKind) -> Form {
    Form::new(match kind {
        CalcKind::Subnet => net::subnet_fields(),
        CalcKind::Screen => video::screen_fields(),
        CalcKind::Ledwall => led::ledwall_fields(),
        CalcKind::Bitrate => video::bitrate_fields(),
        CalcKind::Avoip => net::avoip_fields(),
        CalcKind::Projector => video::projector_fields(),
        CalcKind::Pixelpitch => video::pixelpitch_fields(),
        CalcKind::Brightness => video::brightness_fields(),
        CalcKind::Viewangle => video::viewangle_fields(),
        CalcKind::Camera => video::camera_fields(),
        CalcKind::Audiobw => audio::audiobw_fields(),
        CalcKind::Speaker => audio::speaker_fields(),
        CalcKind::Cable => audio::cable_fields(),
        CalcKind::Dsp => audio::dsp_fields(),
    })
}

/// Runs the calculator on the form (the same core function as the CLI).
pub fn compute(kind: CalcKind, form: &Form) -> Result<CalcView, FieldErrors> {
    let r = &mut Reader::new(form);
    match kind {
        CalcKind::Subnet => net::subnet(r),
        CalcKind::Screen => video::screen(r),
        CalcKind::Ledwall => led::ledwall(r),
        CalcKind::Bitrate => video::bitrate(r),
        CalcKind::Avoip => net::avoip(r),
        CalcKind::Projector => video::projector(r),
        CalcKind::Pixelpitch => video::pixelpitch(r),
        CalcKind::Brightness => video::brightness(r),
        CalcKind::Viewangle => video::viewangle(r),
        CalcKind::Camera => video::camera(r),
        CalcKind::Audiobw => audio::audiobw(r),
        CalcKind::Speaker => audio::speaker(r),
        CalcKind::Cable => audio::cable(r),
        CalcKind::Dsp => audio::dsp(r),
    }
}

// ---- fields ----

/// `v` as typed in a field: `230`, `0.33`, `1.5`.
fn value_text(v: f64) -> String {
    format!("{v}")
}

/// A number field (at least 0) holding `v`.
pub(super) fn num(label: &'static str, unit: &'static str, v: f64) -> Field {
    Field::number(label, unit, Some(0.0)).with_value(&value_text(v))
}

pub(super) fn int(label: &'static str, unit: &'static str, v: u32, min: Option<u32>) -> Field {
    Field::int(label, unit, min).with_value(&v.to_string())
}

pub(super) fn text(label: &'static str, v: &str) -> Field {
    Field::text(label).with_value(v)
}

/// A text field with a hint after it (`empty = preset`).
pub(super) fn text_unit(label: &'static str, unit: &'static str, v: &str) -> Field {
    Field {
        unit,
        ..text(label, v)
    }
}

/// A choice with option `selected` selected.
pub(super) fn choice(label: &'static str, options: Vec<&'static str>, selected: usize) -> Field {
    let mut f = Field::choice(label, options);
    if let FieldKind::Choice { selected: s, .. } = &mut f.kind {
        *s = selected;
    }
    f
}

pub(super) fn content_index(c: Content) -> usize {
    match c {
        Content::Detailed => 0,
        Content::Basic => 1,
        Content::Passive => 2,
    }
}

// ---- reading ----

/// Reads a form's fields, collecting every field's error (so all show at once).
pub(super) struct Reader<'a> {
    form: &'a Form,
    errors: Vec<(usize, String)>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(form: &'a Form) -> Reader<'a> {
        Reader {
            form,
            errors: Vec::new(),
        }
    }

    pub(super) fn fail(&mut self, i: usize, msg: String) {
        if !self.errors.iter().any(|(j, _)| *j == i) {
            self.errors.push((i, msg));
        }
    }

    fn empty(&self, i: usize) -> bool {
        self.form.text(i).trim().is_empty()
    }

    /// A required number; 0 (and the field marked) when it does not parse.
    pub(super) fn num(&mut self, i: usize) -> f64 {
        self.form.number(i).unwrap_or_else(|e| {
            self.fail(i, e);
            0.0
        })
    }

    /// A number where 0 means "not given": empty reads as 0.
    pub(super) fn opt_num(&mut self, i: usize) -> f64 {
        if self.empty(i) { 0.0 } else { self.num(i) }
    }

    /// An optional number: empty is `None`.
    pub(super) fn maybe_num(&mut self, i: usize) -> Option<f64> {
        (!self.empty(i)).then(|| self.num(i))
    }

    /// A required whole number; 0 (and the field marked) when it does not parse.
    pub(super) fn int(&mut self, i: usize) -> u32 {
        self.form.int(i).unwrap_or_else(|e| {
            self.fail(i, e);
            0
        })
    }

    /// A whole number where 0 means "not given": empty reads as 0.
    pub(super) fn opt_int(&mut self, i: usize) -> u32 {
        self.int_or(i, 0)
    }

    /// A whole number where empty means `default`.
    pub(super) fn int_or(&mut self, i: usize, default: u32) -> u32 {
        if self.empty(i) { default } else { self.int(i) }
    }

    /// The text, trimmed.
    pub(super) fn text(&self, i: usize) -> String {
        self.form.text(i).trim().to_string()
    }

    /// The text, trimmed; empty is `None`.
    pub(super) fn opt_text(&self, i: usize) -> Option<String> {
        let t = self.text(i);
        (!t.is_empty()).then_some(t)
    }

    pub(super) fn choice(&self, i: usize) -> usize {
        self.form.choice(i)
    }

    pub(super) fn toggle(&self, i: usize) -> bool {
        self.form.toggle(i)
    }

    /// Numbers separated by commas, semicolons or blanks (`1.5, 2 0.5`).
    pub(super) fn list(&mut self, i: usize) -> Vec<f64> {
        let mut out = Vec::new();
        for part in self.form.text(i).split([',', ';', ' ']) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            match part.parse::<f64>() {
                Ok(v) if v.is_finite() => out.push(v),
                _ => {
                    self.fail(i, format!("'{part}' is not a number"));
                    return Vec::new();
                }
            }
        }
        out
    }

    /// `Err` with every field error collected.
    pub(super) fn finish(&mut self) -> Result<(), FieldErrors> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(FieldErrors {
                fields: std::mem::take(&mut self.errors),
                general: None,
            })
        }
    }
}

/// How a message of the core maps to the form: the start of the message, the field it
/// is about (`None`: the result panel) and a message to show instead (for the core's
/// `give --x ...` hints, written for the CLI). The first rule that matches wins; `""`
/// matches every message.
pub(super) type ErrRule = (&'static str, Option<usize>, Option<&'static str>);

/// The core's error as field errors, by `rules`. A message that names its field
/// (`distance must be ...`) is shown without the name, under the field.
pub(super) fn core_error(e: Error, rules: &[ErrRule]) -> FieldErrors {
    let msg = match e {
        Error::InvalidInput(m) => m,
        other => other.to_string(),
    };
    for &(start, field, instead) in rules {
        if !msg.starts_with(start) {
            continue;
        }
        let shown = match instead {
            Some(t) => t.to_string(),
            None => {
                let rest = msg[start.len()..].trim_start();
                if !start.is_empty() && rest.starts_with("must") {
                    rest.to_string()
                } else {
                    msg.clone()
                }
            }
        };
        return match field {
            Some(i) => FieldErrors {
                fields: vec![(i, shown)],
                general: None,
            },
            None => FieldErrors {
                fields: Vec::new(),
                general: Some(shown),
            },
        };
    }
    FieldErrors {
        fields: Vec::new(),
        general: Some(msg),
    }
}
