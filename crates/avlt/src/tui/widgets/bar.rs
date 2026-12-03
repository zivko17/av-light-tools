//! Horizontal bar of thin segments (CPU, RAM, disks).

use ratatui::style::{Color, Style};
use ratatui::text::Span;

use crate::tui::theme::FAINT;

/// `width` segments: the `ratio` part (limited to 0–1) in `color`, the rest in [`FAINT`].
pub fn bar(ratio: f64, width: u16, color: Color) -> Vec<Span<'static>> {
    let ratio = if ratio.is_nan() {
        0.0
    } else {
        ratio.clamp(0.0, 1.0)
    };
    // In 0..=width after the clamp.
    let filled = (ratio * f64::from(width)).round() as usize;
    let width = usize::from(width);
    vec![
        Span::styled("━".repeat(filled), Style::new().fg(color)),
        Span::styled("━".repeat(width - filled), Style::new().fg(FAINT)),
    ]
}
