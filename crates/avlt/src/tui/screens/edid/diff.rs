//! `d`: the comparison of two EDIDs, side by side in a scrollable box over the screen
//! (`edid diff`: the decoded fields, the VICs on one side only, the differing bytes).

use avlt_core::edid::{DiffKind, Edid, compare};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Clear, Paragraph, Row, Table};

use crate::tui::screens::{b, s};
use crate::tui::theme::{AMBER, DIM, FAINT, FG, RAISED};

/// One row of the comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffRow {
    pub field: String,
    pub a: String,
    pub b: String,
    pub same: bool,
    /// A section title row (`Modes on one side only`, `Bytes`).
    pub heading: bool,
}

/// The open comparison and its scroll position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffView {
    pub a: String,
    pub b: String,
    pub rows: Vec<DiffRow>,
    /// How many differences there are (fields, VICs and bytes).
    pub differences: usize,
    pub scroll: usize,
    /// Rows the box showed in the last frame (a page).
    page: usize,
}

impl DiffView {
    pub fn new(a_name: &str, a: &Edid, b_name: &str, b: &Edid) -> DiffView {
        let c = compare(a_name, a, b_name, b);
        let mut rows: Vec<DiffRow> = c
            .fields
            .iter()
            .map(|f| DiffRow {
                field: f.field.clone(),
                a: f.a.clone(),
                b: f.b.clone(),
                same: f.same,
                heading: false,
            })
            .collect();
        for (kind, title) in [
            (DiffKind::Vic, "Modes on one side only"),
            (DiffKind::Byte, "Bytes"),
        ] {
            let lines: Vec<_> = c.differences.iter().filter(|d| d.kind == kind).collect();
            if lines.is_empty() {
                continue;
            }
            rows.push(DiffRow {
                field: title.into(),
                a: String::new(),
                b: String::new(),
                same: true,
                heading: true,
            });
            rows.extend(lines.into_iter().map(|d| DiffRow {
                field: d.field.clone(),
                a: d.a.clone(),
                b: d.b.clone(),
                same: false,
                heading: false,
            }));
        }
        DiffView {
            a: c.a,
            b: c.b,
            rows,
            differences: c.differences.len(),
            scroll: 0,
            page: 1,
        }
    }

    /// Scrolls by `delta` rows, within the rows.
    pub fn scroll_by(&mut self, delta: isize) {
        let max = self.rows.len().saturating_sub(self.page);
        self.scroll = self.scroll.saturating_add_signed(delta).min(max);
    }

    /// A key: `true` when the box closes (`Esc`, `q`, `d`).
    pub fn handle(&mut self, key: KeyEvent) -> bool {
        let page = isize::try_from(self.page.max(1)).unwrap_or(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 'd') => return true,
            KeyCode::Up => self.scroll_by(-1),
            KeyCode::Down => self.scroll_by(1),
            KeyCode::PageUp => self.scroll_by(-page),
            KeyCode::PageDown => self.scroll_by(page),
            KeyCode::Home => self.scroll = 0,
            KeyCode::End => self.scroll_by(isize::MAX),
            _ => {}
        }
        false
    }

    /// Draws the box over most of `area`.
    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let area = area.inner(Margin::new(
            (area.width / 12).max(1),
            (area.height / 10).max(1),
        ));
        f.render_widget(Clear, area);
        let summary = if self.differences == 0 {
            "identical".to_string()
        } else {
            format!("{} differences", self.differences)
        };
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(AMBER))
            .style(Style::new().bg(RAISED).fg(FG))
            .title(Line::from(vec![
                Span::raw(" "),
                b("COMPARE", AMBER),
                s(format!(" · {summary} "), DIM),
            ]))
            .title_bottom(Line::from(s(" ↑↓ PgUp PgDn scroll · Esc close ", DIM)).right_aligned());
        let inner = block.inner(area).inner(Margin::new(1, 0));
        f.render_widget(block, area);
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let [head, body] =
            Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(inner);
        let field_w = inner.width.saturating_mul(28) / 100;
        let widths = [
            Constraint::Length(field_w),
            Constraint::Fill(1),
            Constraint::Fill(1),
        ];
        let header = Row::new(vec![
            Cell::from(b("FIELD", FAINT)),
            Cell::from(b(self.a.clone(), FG)),
            Cell::from(b(self.b.clone(), FG)),
        ]);
        f.render_widget(Table::new(vec![header], widths), head);
        self.page = usize::from(body.height).max(1);
        self.scroll_by(0);
        if self.rows.is_empty() {
            return f.render_widget(Paragraph::new(s("Nothing to compare", DIM)), body);
        }
        let rows: Vec<Row> = self
            .rows
            .iter()
            .skip(self.scroll)
            .take(self.page)
            .map(|r| {
                if r.heading {
                    return Row::new(vec![Cell::from(b(r.field.clone(), AMBER))]);
                }
                let (field, value) = if r.same { (DIM, FG) } else { (AMBER, AMBER) };
                let mark = if r.same {
                    s("  ", FG)
                } else {
                    s("≠ ", AMBER)
                };
                Row::new(vec![
                    Cell::from(Line::from(vec![mark, s(r.field.clone(), field)])),
                    Cell::from(s(r.a.clone(), value)),
                    Cell::from(s(r.b.clone(), value)),
                ])
            })
            .collect();
        f.render_widget(Table::new(rows, widths), body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use avlt_core::edid::decode;

    #[test]
    fn identical_and_different() {
        let raw = crate::tui::screens::sample::edid_256();
        let e = decode(&raw);
        let same = DiffView::new("a", &e, "b", &e);
        assert_eq!(same.differences, 0);
        assert!(same.rows.iter().all(|r| r.same));
        let short = decode(&raw[..128]);
        let d = DiffView::new("a", &e, "b", &short);
        assert!(d.differences > 0);
        assert!(d.rows.iter().any(|r| r.heading && r.field == "Bytes"));
        let mut d = d;
        d.page = 5;
        d.scroll_by(isize::MAX);
        assert_eq!(d.scroll, d.rows.len() - 5);
        d.scroll_by(-1000);
        assert_eq!(d.scroll, 0);
    }
}
