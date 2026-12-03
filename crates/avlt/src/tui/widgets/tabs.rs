//! Tabs inside a screen (Ping / Trace / Ports, ...), drawn like the app's header.

use ratatui::Frame;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::input::types_text;
use crate::tui::theme::{DIM, SEL};

/// A row of tab titles and the selected one.
#[derive(Debug, Clone)]
pub struct SubTabs {
    pub titles: &'static [&'static str],
    /// Index into `titles`.
    pub selected: usize,
    /// Where each title was drawn, for clicks.
    areas: Vec<Rect>,
}

impl SubTabs {
    /// The first tab selected.
    pub fn new(titles: &'static [&'static str]) -> SubTabs {
        SubTabs {
            titles,
            selected: 0,
            areas: Vec::new(),
        }
    }

    /// `←`/`[` select the previous tab and `→`/`]` the next, wrapping at the ends; `true`
    /// when the selection changed. Keys with `Ctrl` or `Alt` are not for the tabs, except
    /// `[`/`]` typed with AltGr (Windows reports it as `Ctrl+Alt`; Spanish layouts need it).
    ///
    /// Screens with a focused [`super::Form`] offer it the key first and call this only
    /// when the form returns `Ignored` (`←`/`→` change a choice or move a text cursor).
    pub fn handle(&mut self, key: KeyEvent) -> bool {
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let allowed = match key.code {
            KeyCode::Char(_) => types_text(key.modifiers),
            _ => plain,
        };
        if !allowed {
            return false;
        }
        let n = self.titles.len();
        if n == 0 {
            return false;
        }
        let cur = self.selected.min(n - 1);
        let next = match key.code {
            KeyCode::Left | KeyCode::Char('[') => (cur + n - 1) % n,
            KeyCode::Right | KeyCode::Char(']') => (cur + 1) % n,
            _ => return false,
        };
        self.select(next)
    }

    /// A left click on a title selects it; `true` when the selection changed.
    pub fn on_mouse(&mut self, m: MouseEvent) -> bool {
        if m.kind != MouseEventKind::Down(MouseButton::Left) {
            return false;
        }
        let at = Position::new(m.column, m.row);
        match self.areas.iter().position(|r| r.contains(at)) {
            Some(i) => self.select(i),
            None => false,
        }
    }

    fn select(&mut self, i: usize) -> bool {
        let changed = i != self.selected;
        self.selected = i;
        changed
    }

    /// Draws the titles on the first row of `area`: the selected one bold in `color` on
    /// [`SEL`], the others in [`DIM`].
    pub fn render(&mut self, f: &mut Frame, area: Rect, color: Color) {
        self.areas.clear();
        if area.width == 0 || area.height == 0 {
            return;
        }
        let row = Rect { height: 1, ..area };
        let mut spans = Vec::new();
        let mut x = area.x;
        for (i, title) in self.titles.iter().enumerate() {
            let span = if i == self.selected {
                Span::styled(format!(" {title} "), Style::new().fg(color).bg(SEL).bold())
            } else {
                Span::styled(format!(" {title} "), Style::new().fg(DIM))
            };
            let w = u16::try_from(span.width()).unwrap_or(u16::MAX);
            self.areas
                .push(Rect::new(x, area.y, w, 1).intersection(row));
            x = x.saturating_add(w).saturating_add(1);
            spans.push(span);
            spans.push(Span::raw(" "));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), row);
    }
}
