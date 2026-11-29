//! Test helpers: render the app into an in-memory terminal.

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::app::App;

/// Draws `app` at `w`×`h` and returns the screen as text, one line per row.
pub fn draw(app: &mut App, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| app.render(f)).unwrap();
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
