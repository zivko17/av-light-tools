//! Reusable pieces of the screens, one per file.
// Most of these serve the screens of Tasks 9-12; drop this allow once they use them.
#![allow(dead_code, unused_imports)]

mod bar;
mod dialog;
mod history;
mod input;
mod list;
mod panel;

pub use bar::bar;
pub use dialog::Confirm;
pub use history::History;
pub use input::{InputOutcome, TextInput};
pub use list::ListState;
pub use panel::panel;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::theme::{FAINT, GREEN};
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::layout::Rect;

    #[test]
    fn bar_clamps() {
        for (ratio, want) in [(-0.5, 0), (0.0, 0), (0.5, 5), (1.7, 10)] {
            let spans = bar(ratio, 10, GREEN);
            let colored: usize = spans
                .iter()
                .filter(|s| s.style.fg != Some(FAINT))
                .map(|s| s.content.chars().filter(|&c| c == '━').count())
                .sum();
            let total: usize = spans.iter().map(|s| s.content.chars().count()).sum();
            assert_eq!(colored, want, "ratio {ratio}");
            assert_eq!(total, 10, "ratio {ratio}");
        }
    }

    #[test]
    fn history_caps() {
        let mut h = History::new(3);
        for v in [1.0, 2.0, 3.0, 4.0] {
            h.push(v);
        }
        assert_eq!(h.points(), vec![(0.0, 2.0), (1.0, 3.0), (2.0, 4.0)]);
        assert_eq!(h.as_u64(), vec![2, 3, 4]);
    }

    #[test]
    fn history_newest_at_the_right() {
        let mut h = History::new(60);
        assert!(h.points().is_empty());
        h.push(1.0);
        assert_eq!(h.points(), vec![(59.0, 1.0)]);
        h.push(2.0);
        assert_eq!(h.points(), vec![(58.0, 1.0), (59.0, 2.0)]);
        // Sparklines: the right edge of the area, at most its width.
        let area = Rect::new(10, 3, 8, 2);
        assert_eq!(h.spark(area), (vec![1, 2], Rect::new(16, 3, 2, 2)));
        for v in 3..=20 {
            h.push(f64::from(v));
        }
        let (data, at) = h.spark(area);
        assert_eq!(data, (13..=20).collect::<Vec<u64>>());
        assert_eq!(at, area);
        assert_eq!(History::new(5).spark(area).1.width, 0);
    }

    #[test]
    fn list_clamp() {
        let mut l = ListState::default();
        l.clamp(0);
        assert_eq!(l.selected(), None);
        l.select(Some(9));
        l.clamp(3);
        assert_eq!(l.selected(), Some(2));
    }

    #[test]
    fn list_moves_and_clicks() {
        let mut l = ListState::default();
        l.select_end(10);
        assert_eq!(l.selected(), Some(9));
        l.select_next(10);
        assert_eq!(l.selected(), Some(9));
        l.select_page(10, 4, false);
        assert_eq!(l.selected(), Some(5));
        l.select_home(10);
        l.select_prev(10);
        assert_eq!(l.selected(), Some(0));
        l.select_end(10);
        l.scroll_into_view(4);
        assert_eq!(l.offset(), 6);
        let body = ratatui::layout::Rect::new(0, 5, 20, 4);
        assert_eq!(l.row_at(body, 5, 10), Some(6));
        assert_eq!(l.row_at(body, 8, 10), Some(9));
        assert_eq!(l.row_at(body, 4, 10), None);
        assert_eq!(l.row_at(body, 9, 10), None);
    }

    #[test]
    fn list_move_without_selection() {
        let mut l = ListState::default();
        l.select_next(5);
        assert_eq!(
            l.selected(),
            Some(0),
            "forward from nothing selects the first row"
        );
        let mut l = ListState::default();
        l.select_prev(5);
        assert_eq!(
            l.selected(),
            Some(4),
            "backward from nothing selects the last row"
        );
        let mut l = ListState::default();
        l.select_page(5, 3, true);
        assert_eq!(l.selected(), Some(0));
        l.select_next(0);
        assert_eq!(l.selected(), None);
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn input_edits() {
        let mut i = TextInput::default();
        assert_eq!(i.handle(key(KeyCode::Char('a'))), InputOutcome::Changed);
        i.handle(key(KeyCode::Char('b')));
        i.handle(key(KeyCode::Backspace));
        i.handle(key(KeyCode::Char('c')));
        assert_eq!(i.value(), "ac");
        assert_eq!(i.cursor(), 2);
        assert_eq!(i.handle(key(KeyCode::Enter)), InputOutcome::Submit);
        assert_eq!(i.handle(key(KeyCode::Esc)), InputOutcome::Cancel);
    }
}
