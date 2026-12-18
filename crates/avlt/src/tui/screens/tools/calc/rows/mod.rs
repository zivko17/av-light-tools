//! Each calculator's result as a [`CalcView`], built by hand like the CLI prints it: the
//! same figures, units and rounding (`cli::calc::n`), with the 2–4 that matter most in
//! the headline. The LED wall adds its signal and power maps ([`GroupMap`]). One file
//! per group: network, video, audio, LED.

mod audio;
mod led;
mod net;
mod video;

use avlt_core::sys::format::Level;

pub use audio::{audiobw, cable, dsp, speaker};
pub use led::{GroupMap, ledwall};
pub use net::{avoip, subnet};
pub use video::{bitrate, brightness, camera, pixelpitch, projector, screen, viewangle};

use super::CalcView;

/// Builds a view row by row.
#[derive(Default)]
struct View(pub(super) CalcView);

impl View {
    pub(super) fn head(&mut self, k: &str, v: impl Into<String>) {
        self.0.headline.push((k.to_string(), v.into()));
    }

    pub(super) fn row(&mut self, k: &str, v: impl Into<String>) {
        self.0.rows.push((k.to_string(), v.into(), None));
    }

    pub(super) fn level(&mut self, k: &str, v: impl Into<String>, level: Level) {
        self.0.rows.push((k.to_string(), v.into(), Some(level)));
    }

    /// A blank line between groups of rows.
    pub(super) fn gap(&mut self) {
        if !self.0.rows.is_empty() {
            self.0.rows.push((String::new(), String::new(), None));
        }
    }

    pub(super) fn note(&mut self, t: &str) {
        self.0.notes.push(t.to_string());
    }

    pub(super) fn done(self) -> CalcView {
        self.0
    }
}
