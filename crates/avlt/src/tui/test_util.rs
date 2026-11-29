//! Test helpers: render the app, or anything drawn on a frame, into an in-memory terminal.

use ratatui::backend::TestBackend;
use ratatui::{Frame, Terminal};

use super::app::App;

/// Draws `app` at `w`×`h` and returns the screen as text, one line per row.
pub fn draw(app: &mut App, w: u16, h: u16) -> String {
    draw_with(w, h, |f| app.render(f))
}

/// Runs `paint` on a `w`×`h` frame and returns the screen as text, one line per row.
pub fn draw_with(w: u16, h: u16, paint: impl FnOnce(&mut Frame)) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(paint).unwrap();
    let buf = term.backend().buffer();
    let mut out = String::new();
    for y in 0..h {
        for x in 0..w {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}
