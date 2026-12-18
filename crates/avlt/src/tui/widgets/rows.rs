//! Results as key/value rows under a headline (ping summary, audio checks, ...).

use avlt_core::sys::format::Level;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::tui::theme::{CYAN, DIM, FG, level_color};

/// Space between the key and the value of a row.
const ROW_GAP: usize = 2;
/// Space between the items of the headline: twice the rows'.
const HEADLINE_GAP: usize = 2 * ROW_GAP;

/// Draws [`rows_lines`] from the top of `area`; what does not fit is cut.
pub fn render_rows(
    f: &mut Frame,
    area: Rect,
    headline: &[(String, String)],
    rows: &[(String, String, Option<Level>)],
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let lines = rows_lines(headline, rows, area.width);
    f.render_widget(Paragraph::new(lines), area);
}

/// The lines of a result, for an area `width` columns wide:
/// - the `headline` (if any): each key in [`DIM`] and its value in bold [`CYAN`], items
///   twice as far apart as a row's key and value, on one line while they fit in `width`
///   (an item that would not fit starts a new line), then a blank line;
/// - the `rows`: the keys in [`DIM`], padded to the longest, and each value in its
///   level's color ([`FG`] without one). A row with an empty key and value is a blank
///   line (a separator).
pub fn rows_lines(
    headline: &[(String, String)],
    rows: &[(String, String, Option<Level>)],
    width: u16,
) -> Vec<Line<'static>> {
    let width = usize::from(width);
    let mut lines = Vec::with_capacity(rows.len() + 2);
    if !headline.is_empty() {
        let mut spans: Vec<Span<'static>> = Vec::with_capacity(headline.len() * 3);
        let mut used = 0;
        for (key, value) in headline {
            let item_w = key.chars().count() + 1 + value.chars().count();
            if used > 0 && used + HEADLINE_GAP + item_w > width {
                lines.push(Line::from(std::mem::take(&mut spans)));
                used = 0;
            }
            if used > 0 {
                spans.push(Span::raw(" ".repeat(HEADLINE_GAP)));
                used += HEADLINE_GAP;
            }
            spans.push(Span::styled(format!("{key} "), Style::new().fg(DIM)));
            spans.push(Span::styled(value.clone(), Style::new().fg(CYAN).bold()));
            used += item_w;
        }
        lines.push(Line::from(spans));
        lines.push(Line::default());
    }
    let key_w = rows
        .iter()
        .map(|(k, _, _)| k.chars().count())
        .max()
        .unwrap_or(0);
    for (key, value, level) in rows {
        if key.is_empty() && value.is_empty() {
            lines.push(Line::default());
            continue;
        }
        let color = level.map_or(FG, level_color);
        lines.push(Line::from(vec![
            Span::styled(
                format!("{key:<w$}", w = key_w + ROW_GAP),
                Style::new().fg(DIM),
            ),
            Span::styled(value.clone(), Style::new().fg(color)),
        ]));
    }
    lines
}
