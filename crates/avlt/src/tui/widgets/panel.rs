//! The bordered panel every screen is made of.

use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType};

use crate::tui::theme::{BORDER, DIM};

/// A rounded panel: bold title in `color` at the top left, optional `hint` in [`DIM`] at
/// the bottom right (e.g. `2 detail`, `last 2 min`).
pub fn panel(title: &str, color: Color, hint: Option<&str>) -> Block<'static> {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(BORDER))
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(title.to_string(), Style::new().fg(color).bold()),
            Span::raw(" "),
        ]));
    match hint {
        Some(h) => block.title_bottom(
            Line::from(Span::styled(format!(" {h} "), Style::new().fg(DIM))).right_aligned(),
        ),
        None => block,
    }
}
