//! Colors, styles, the traffic-light levels and the graph marker.
//!
//! The palette is the one of the approved mockup; every screen takes its colors from here.

use avlt_core::config::GraphStyle;
use avlt_core::sys::format::Level;
use ratatui::style::Color;
use ratatui::symbols::Marker;

/// Background.
pub const BG: Color = Color::Rgb(0x0A, 0x0D, 0x13);
/// Panel borders.
pub const BORDER: Color = Color::Rgb(0x2C, 0x36, 0x44);
/// Text.
pub const FG: Color = Color::Rgb(0xD0, 0xD8, 0xE2);
/// Secondary text, hints, labels.
pub const DIM: Color = Color::Rgb(0x6C, 0x78, 0x88);
/// Barely visible: empty bar segments, separators.
pub const FAINT: Color = Color::Rgb(0x34, 0x40, 0x4C);
/// Accent and network.
pub const CYAN: Color = Color::Rgb(0x56, 0xD6, 0xE8);
/// Good.
pub const GREEN: Color = Color::Rgb(0x76, 0xDE, 0x80);
/// Look at this.
pub const AMBER: Color = Color::Rgb(0xF2, 0xC0, 0x52);
/// Problem.
pub const RED: Color = Color::Rgb(0xF6, 0x66, 0x66);
/// Dim red: lost pings in a graph.
pub const RED_DIM: Color = Color::Rgb(0x4C, 0x26, 0x2A);
/// Audio and TX.
pub const MAGENTA: Color = Color::Rgb(0xC8, 0x84, 0xF4);
/// System.
pub const BLUE: Color = Color::Rgb(0x68, 0x9C, 0xFC);
/// Background of the boxes drawn over a screen (palette, dialogs).
pub const RAISED: Color = Color::Rgb(0x12, 0x16, 0x1E);
/// Selection background.
pub const SEL: Color = Color::Rgb(0x14, 0x30, 0x3C);

/// Smallest usable terminal (columns, rows); below it a warning replaces the layout.
pub const MIN_SIZE: (u16, u16) = (100, 30);
/// From this width on, screens use the full layout of the mockup.
pub const FULL_COLS: u16 = 140;

/// The color of a traffic-light level: green good, amber look, red problem.
pub fn level_color(level: Level) -> Color {
    match level {
        Level::Good => GREEN,
        Level::Warn => AMBER,
        Level::Bad => RED,
    }
}

/// How graphs are drawn: the `[tui] graphs` setting wins; otherwise braille in Windows
/// Terminal (`wt_session`) and half blocks elsewhere (conhost fonts have no braille).
pub fn graph_marker(style: Option<GraphStyle>, wt_session: bool) -> Marker {
    match style {
        Some(GraphStyle::Block) => Marker::HalfBlock,
        Some(GraphStyle::Braille) => Marker::Braille,
        None if wt_session => Marker::Braille,
        None => Marker::HalfBlock,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use avlt_core::config::GraphStyle;
    use ratatui::symbols::Marker;

    #[test]
    fn graph_marker_rules() {
        assert_eq!(
            graph_marker(Some(GraphStyle::Block), true),
            Marker::HalfBlock
        );
        assert_eq!(
            graph_marker(Some(GraphStyle::Braille), false),
            Marker::Braille
        );
        assert_eq!(graph_marker(None, true), Marker::Braille);
        assert_eq!(graph_marker(None, false), Marker::HalfBlock);
    }
}
