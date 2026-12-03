//! Read-only text that scrolls (a trace, a report, command output).

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

/// Lines moved by one wheel step.
const WHEEL_STEP: usize = 3;

/// The lines and the first one shown. Lines are not wrapped: one line, one row.
#[derive(Debug, Clone, Default)]
pub struct ScrollText {
    pub lines: Vec<Line<'static>>,
    /// The first visible line.
    pub offset: usize,
    /// Where the text was last drawn: its height sets the page and the last offset, and
    /// the wheel only acts over it.
    area: Rect,
}

impl ScrollText {
    pub fn new(lines: Vec<Line<'static>>) -> ScrollText {
        ScrollText {
            lines,
            offset: 0,
            area: Rect::default(),
        }
    }

    /// Replaces the text, keeping the offset where it still can be.
    pub fn set_lines(&mut self, lines: Vec<Line<'static>>) {
        self.lines = lines;
        self.offset = self.offset.min(self.max_offset());
    }

    /// Rows shown at once (from the last frame; 0 before the first).
    fn rows(&self) -> usize {
        usize::from(self.area.height)
    }

    /// The offset that shows the last line on the last row.
    fn max_offset(&self) -> usize {
        self.lines.len().saturating_sub(self.rows().max(1))
    }

    fn scroll_to(&mut self, offset: usize) -> bool {
        let offset = offset.min(self.max_offset());
        let changed = offset != self.offset;
        self.offset = offset;
        changed
    }

    /// `↑↓` one line, `PgUp`/`PgDn` one page, `Home`/`End` the ends; `true` when the
    /// offset changed.
    pub fn handle(&mut self, key: KeyEvent) -> bool {
        let page = self.rows().saturating_sub(1).max(1);
        let to = match key.code {
            KeyCode::Up => self.offset.saturating_sub(1),
            KeyCode::Down => self.offset.saturating_add(1),
            KeyCode::PageUp => self.offset.saturating_sub(page),
            KeyCode::PageDown => self.offset.saturating_add(page),
            KeyCode::Home => 0,
            KeyCode::End => usize::MAX,
            _ => return false,
        };
        self.scroll_to(to)
    }

    /// The wheel over the text scrolls it; `true` when the offset changed.
    pub fn on_mouse(&mut self, m: MouseEvent) -> bool {
        if !self.area.contains(Position::new(m.column, m.row)) {
            return false;
        }
        match m.kind {
            MouseEventKind::ScrollUp => self.scroll_to(self.offset.saturating_sub(WHEEL_STEP)),
            MouseEventKind::ScrollDown => self.scroll_to(self.offset.saturating_add(WHEEL_STEP)),
            _ => false,
        }
    }

    /// Draws the visible lines in `area`.
    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        self.area = area;
        self.offset = self.offset.min(self.max_offset());
        if area.width == 0 || area.height == 0 {
            return;
        }
        let shown: Vec<Line<'static>> = self
            .lines
            .iter()
            .skip(self.offset)
            .take(self.rows())
            .cloned()
            .collect();
        f.render_widget(Paragraph::new(shown), area);
    }
}
