//! What every screen tells the app: its palette entries, its keys, whether one of its text
//! fields has the focus and whether it has work in progress.
//!
//! Screens also handle keys and draw, but with screen-specific arguments (the shared
//! feeds, a [`super::app::Cx`]), so that part is not in the trait.

use super::palette::Entry;

/// The app-facing side of a screen.
pub trait Screen {
    /// Entries the screen adds to the command palette (hosts, displays, actions).
    fn palette_entries(&self) -> Vec<Entry> {
        Vec::new()
    }

    /// The screen's keys and what they do, for the footer and the `?` help.
    fn screen_keys(&self) -> &'static [(&'static str, &'static str)];

    /// One of the screen's text fields, or a box or dialog it opened, has the focus:
    /// global keys (`1`–`8`, `q`, `?`) then go to it (`Ctrl+C` still quits).
    fn text_focus(&self) -> bool {
        false
    }

    /// The screen has jobs running that quitting would cut short.
    fn busy(&self) -> bool {
        false
    }
}

/// A tab whose screen is not built yet: no entries and no keys of its own.
pub struct Placeholder;

impl Screen for Placeholder {
    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }
}
