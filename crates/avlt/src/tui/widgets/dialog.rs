//! A yes/no dialog for anything that changes the system.

use ratatui::Frame;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Constraint, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use crate::tui::theme::{AMBER, BG, BORDER, DIM, FG, RAISED};

/// Width of the dialog box (less when the area is narrower).
const WIDTH: u16 = 58;

/// A dialog that asks before doing `action`. The focus starts on **Cancel**: `Enter` there
/// cancels, so a stray `Enter` never changes anything.
#[derive(Debug, Clone)]
pub struct Confirm<A> {
    pub title: String,
    /// What will happen, above the buttons.
    pub lines: Vec<Line<'static>>,
    /// The confirm button's text (`Close`, `Quit`, ...).
    pub confirm_label: String,
    /// What the caller gets back when the user confirms.
    pub action: A,
    /// The focus is on the confirm button.
    on_confirm: bool,
    /// Where the confirm and cancel buttons were drawn, for clicks.
    buttons: (Rect, Rect),
    /// The buttons have been on screen: only then can the dialog be confirmed, so a key
    /// typed ahead in the same batch as the one that opened it never confirms.
    shown: bool,
}

impl<A: Clone> Confirm<A> {
    pub fn new(
        title: impl Into<String>,
        lines: Vec<Line<'static>>,
        confirm_label: impl Into<String>,
        action: A,
    ) -> Confirm<A> {
        Confirm {
            title: title.into(),
            lines,
            confirm_label: confirm_label.into(),
            action,
            on_confirm: false,
            buttons: (Rect::default(), Rect::default()),
            shown: false,
        }
    }

    /// Applies a key: `None` while the dialog stays open, `Some(Some(action))` when
    /// confirmed (`y`, or `Enter` on the confirm button), `Some(None)` when cancelled
    /// (`n`, `Esc`, or `Enter` on Cancel). `←`/`→`/`Tab` move between the two buttons.
    ///
    /// Confirming needs the dialog drawn with its buttons at least once, and no `Ctrl` or
    /// `Alt`: until then `y` and `Enter` on the confirm button do nothing.
    pub fn handle(&mut self, key: KeyEvent) -> Option<Option<A>> {
        let can_confirm = self.shown
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('y' | 'Y') if !can_confirm => None,
            KeyCode::Enter if self.on_confirm && !can_confirm => None,
            KeyCode::Char('y' | 'Y') => Some(Some(self.action.clone())),
            KeyCode::Char('n' | 'N') | KeyCode::Esc => Some(None),
            KeyCode::Enter => Some(self.on_confirm.then(|| self.action.clone())),
            KeyCode::Left | KeyCode::Right | KeyCode::Tab | KeyCode::BackTab => {
                self.on_confirm = !self.on_confirm;
                None
            }
            _ => None,
        }
    }

    /// A click on a button, as [`Confirm::handle`]; anything else keeps it open.
    pub fn on_mouse(&mut self, m: MouseEvent) -> Option<Option<A>> {
        if m.kind != MouseEventKind::Down(MouseButton::Left) {
            return None;
        }
        let at = Position::new(m.column, m.row);
        let (confirm, cancel) = self.buttons;
        if confirm.contains(at) {
            Some(Some(self.action.clone()))
        } else if cancel.contains(at) {
            Some(None)
        } else {
            None
        }
    }

    /// Draws the dialog centered in `area` (usually the whole screen), as small as the
    /// area requires.
    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        // Border, margin, lines, a blank line and the buttons.
        let h = u16::try_from(self.lines.len())
            .unwrap_or(u16::MAX)
            .saturating_add(6);
        let area = area.centered(
            Constraint::Length(WIDTH.min(area.width)),
            Constraint::Length(h.min(area.height)),
        );
        f.render_widget(Clear, area);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(AMBER))
            .style(Style::new().bg(RAISED).fg(FG))
            .title(Line::from(Span::styled(
                format!(" {} ", self.title),
                Style::new().fg(AMBER).bold(),
            )));
        let inner = block.inner(area).inner(Margin::new(2, 1));
        f.render_widget(block, area);

        let button = |label: &str, focused: bool| {
            let style = if focused {
                Style::new().fg(BG).bg(AMBER).bold()
            } else {
                Style::new().fg(FG).bg(BORDER)
            };
            Span::styled(format!("  {label}  "), style)
        };
        let confirm = button(&self.confirm_label, self.on_confirm);
        let cancel = button("Cancel", !self.on_confirm);
        let (cw, xw) = (span_width(&confirm), span_width(&cancel));
        let mut lines = self.lines.clone();
        lines.push(Line::default());
        lines.push(Line::from(vec![
            confirm,
            Span::raw("   "),
            cancel,
            Span::styled("      ⏎ / Esc", Style::new().fg(DIM)),
        ]));
        let rows = u16::try_from(lines.len()).unwrap_or(u16::MAX);
        f.render_widget(Paragraph::new(lines), inner);

        // The button row, when it fits in the box.
        self.buttons = (Rect::default(), Rect::default());
        if rows <= inner.height {
            let y = inner.y + rows - 1;
            let clip = |r: Rect| r.intersection(inner);
            self.buttons = (
                clip(Rect::new(inner.x, y, cw, 1)),
                clip(Rect::new(inner.x.saturating_add(cw + 3), y, xw, 1)),
            );
            self.shown = true;
        }
    }
}

fn span_width(s: &Span) -> u16 {
    u16::try_from(s.width()).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    /// The dialog as just opened: not drawn yet.
    fn fresh() -> Confirm<u32> {
        Confirm::new(
            "Close process?",
            vec![Line::from("chrome.exe · PID 10988 · 1.2 GB")],
            "Close",
            7,
        )
    }

    /// The dialog after one frame.
    fn dialog() -> Confirm<u32> {
        let mut c = fresh();
        draw(&mut c, 100, 30);
        c
    }

    /// Draws `c` at `w`×`h`; returns the screen text.
    fn draw(c: &mut Confirm<u32>, w: u16, h: u16) -> Vec<String> {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| c.render(f, f.area())).unwrap();
        let buf = term.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn confirm_defaults_to_cancel() {
        let mut c = dialog();
        assert_eq!(c.handle(key(KeyCode::Enter)), Some(None));
        let mut c = dialog();
        assert_eq!(c.handle(key(KeyCode::Right)), None);
        assert_eq!(c.handle(key(KeyCode::Enter)), Some(Some(7)));
        let mut c = dialog();
        assert_eq!(c.handle(key(KeyCode::Char('y'))), Some(Some(7)));
        // ← / → move between the two buttons.
        let mut c = dialog();
        c.handle(key(KeyCode::Right));
        c.handle(key(KeyCode::Left));
        assert_eq!(c.handle(key(KeyCode::Enter)), Some(None));
        for k in [KeyCode::Esc, KeyCode::Char('n')] {
            assert_eq!(dialog().handle(key(k)), Some(None));
        }
        assert_eq!(dialog().handle(key(KeyCode::Char('x'))), None);
    }

    #[test]
    fn confirm_needs_a_frame_and_no_modifiers() {
        // Typed ahead, before the dialog was ever drawn: no confirm, still open.
        let mut c = fresh();
        assert_eq!(c.handle(key(KeyCode::Char('y'))), None);
        c.handle(key(KeyCode::Right));
        assert_eq!(c.handle(key(KeyCode::Enter)), None);
        // Cancel works at once.
        assert_eq!(fresh().handle(key(KeyCode::Esc)), Some(None));
        // Too small for the buttons: still not shown.
        let mut c = fresh();
        draw(&mut c, 30, 4);
        assert_eq!(c.handle(key(KeyCode::Char('y'))), None);
        // Drawn: y confirms, but not with Ctrl or Alt.
        let mut c = dialog();
        for m in [KeyModifiers::CONTROL, KeyModifiers::ALT] {
            assert_eq!(c.handle(KeyEvent::new(KeyCode::Char('y'), m)), None);
        }
        c.handle(key(KeyCode::Right));
        assert_eq!(
            c.handle(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT)),
            None
        );
        assert_eq!(c.handle(key(KeyCode::Enter)), Some(Some(7)));
    }

    fn click(x: u16, y: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }
    }

    /// Where `label` was drawn.
    fn find(screen: &[String], label: &str) -> (u16, u16) {
        for (y, line) in screen.iter().enumerate() {
            if let Some(b) = line.find(label) {
                let x = line[..b].chars().count();
                return (u16::try_from(x).unwrap(), u16::try_from(y).unwrap());
            }
        }
        panic!("{label:?} not drawn: {screen:#?}");
    }

    #[test]
    fn confirm_click_buttons() {
        let mut c = dialog();
        let s = draw(&mut c, 100, 30);
        let (x, y) = find(&s, "Close  ");
        assert_eq!(c.on_mouse(click(x + 1, y)), Some(Some(7)));
        let (x, y) = find(&s, "Cancel");
        assert_eq!(c.on_mouse(click(x, y)), Some(None));
        // Elsewhere: still open.
        assert_eq!(c.on_mouse(click(0, 0)), None);
        assert!(s.iter().any(|l| l.contains("Close process?")), "{s:#?}");
    }

    #[test]
    fn confirm_renders_in_any_area() {
        for (w, h) in [(1, 1), (10, 3), (30, 6), (200, 60)] {
            draw(&mut dialog(), w, h);
        }
    }
}
