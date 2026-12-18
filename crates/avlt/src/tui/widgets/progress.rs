//! A one-line progress indicator: bar, `done/total` and a note.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::bar;
use crate::tui::theme::{CYAN, DIM, FG, GREEN};

/// Width the bar keeps even when the note is long (the note is cut instead).
const MIN_BAR: u16 = 10;

/// `━━━━━━━━──  3/10  note`, `width` columns in all: the bar takes what the count and the
/// note leave (at least [`MIN_BAR`] when `width` allows; a note that does not fit is cut
/// when drawn). The bar is [`CYAN`] while running and [`GREEN`] once `done >= total > 0`;
/// with `total == 0` it is empty.
pub fn progress_line(done: usize, total: usize, note: &str, width: u16) -> Line<'static> {
    let ratio = if total == 0 {
        0.0
    } else {
        done as f64 / total as f64
    };
    let color = if total > 0 && done >= total {
        GREEN
    } else {
        CYAN
    };
    let count = Span::styled(format!("  {done}/{total}"), Style::new().fg(FG));
    let note = (!note.is_empty()).then(|| Span::styled(format!("  {note}"), Style::new().fg(DIM)));
    let text_w = count.width() + note.as_ref().map_or(0, Span::width);
    let text_w = u16::try_from(text_w).unwrap_or(u16::MAX);
    let bar_w = width.saturating_sub(text_w).max(MIN_BAR.min(width));
    let mut spans = bar(ratio, bar_w, color);
    spans.push(count);
    spans.extend(note);
    Line::from(spans)
}
