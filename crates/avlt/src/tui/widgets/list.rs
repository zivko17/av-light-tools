//! Selection and scrolling of a list or table.

use ratatui::layout::Rect;
use ratatui::widgets::TableState;

/// Which row is selected and which row is shown first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListState {
    selected: Option<usize>,
    offset: usize,
}

impl ListState {
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn select(&mut self, i: Option<usize>) {
        self.selected = i;
    }

    /// The first visible row.
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// Keeps the selection inside `0..len`: `None` for an empty list, the first row when
    /// nothing was selected, the last row when the list shrank.
    pub fn clamp(&mut self, len: usize) {
        self.selected = match (len, self.selected) {
            (0, _) => None,
            (_, None) => Some(0),
            (_, Some(i)) => Some(i.min(len - 1)),
        };
        self.offset = self.offset.min(len.saturating_sub(1));
    }

    /// Moves the selection by `delta` rows, stopping at the ends. With nothing selected,
    /// moving down selects the first row and moving up the last.
    pub fn move_by(&mut self, delta: isize, len: usize) {
        if len == 0 {
            self.selected = None;
            return;
        }
        self.selected = Some(match self.selected {
            None if delta < 0 => len - 1,
            None => 0,
            Some(cur) => cur.saturating_add_signed(delta).min(len - 1),
        });
    }

    pub fn select_next(&mut self, len: usize) {
        self.move_by(1, len);
    }

    pub fn select_prev(&mut self, len: usize) {
        self.move_by(-1, len);
    }

    /// Page Down (`down`) or Page Up by `rows` rows.
    pub fn select_page(&mut self, len: usize, rows: usize, down: bool) {
        let rows = isize::try_from(rows.max(1)).unwrap_or(isize::MAX);
        self.move_by(if down { rows } else { -rows }, len);
    }

    pub fn select_home(&mut self, len: usize) {
        self.selected = (len > 0).then_some(0);
    }

    pub fn select_end(&mut self, len: usize) {
        self.selected = len.checked_sub(1);
    }

    /// Scrolls so the selection is visible in `rows` rows; call before drawing.
    pub fn scroll_into_view(&mut self, rows: usize) {
        let Some(sel) = self.selected else {
            return;
        };
        let rows = rows.max(1);
        if sel < self.offset {
            self.offset = sel;
        } else if sel >= self.offset + rows {
            self.offset = sel + 1 - rows;
        }
    }

    /// The list row under screen row `y`, given the list's body `area` (the rows below
    /// any header), counting the scroll offset; `None` outside the area or the rows.
    pub fn row_at(&self, area: Rect, y: u16, len: usize) -> Option<usize> {
        if y < area.y || y >= area.y.saturating_add(area.height) {
            return None;
        }
        let row = self.offset + usize::from(y - area.y);
        (row < len).then_some(row)
    }

    /// A ratatui `TableState` with this selection and offset.
    pub fn table_state(&self) -> TableState {
        TableState::new()
            .with_offset(self.offset)
            .with_selected(self.selected)
    }
}
