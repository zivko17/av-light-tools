//! Terminal user interface: `avlt` with no arguments, or `avlt tui`.
//!
//! No business logic here, only screen state and drawing (that lives in `avlt-core` and
//! `avlt-platform`). Platform calls run on the [`Runner`]; the UI thread never waits on them.

pub mod app;
mod chrome;
pub mod event;
pub mod feeds;
pub mod palette;
pub mod screen;
pub mod screens;
pub mod theme;
pub mod visibility;
pub mod widgets;

#[cfg(test)]
mod test_util;

use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::ThreadId;

use avlt_core::Result;
use avlt_core::config::TuiConfig;
use avlt_core::sys::format::Level;
use ratatui::crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use ratatui::crossterm::terminal::LeaveAlternateScreen;
use ratatui::crossterm::{cursor, execute};

use self::app::{App, Effect};
use self::event::{ChannelWake, Event};
use crate::jobs::Runner;

/// Runs the TUI until the user quits. The terminal is restored on every way out:
/// normal exit and errors ([`TerminalGuard`]) and panics (the panic hook; release builds
/// abort, so `Drop` would not run).
pub fn run() -> Result<()> {
    // Read before the terminal changes, so a broken avlt.toml is reported, not fatal.
    let (config, config_error) = match crate::cli::env::load_config() {
        Ok(c) => (c.tui, None),
        Err(e) => (TuiConfig::default(), Some(e.to_string())),
    };
    let admin = avlt_platform::admin::is_admin();
    let (tx, rx) = mpsc::channel();
    let runner = Runner::new(Arc::new(ChannelWake(tx.clone())), "avlt-tui-worker")?;
    let mut app = App::new(runner, config, admin, config_error.is_some());
    app.set_config_dir(crate::cli::env::exe_dir());
    if let Some(e) = config_error {
        app.notify(format!("avlt.toml ignored: {e}"), Level::Bad);
    }

    // Before anything changes, so a failure half-way still restores.
    let guard = TerminalGuard;
    let mut terminal = ratatui::try_init()?;
    execute!(io::stdout(), EnableMouseCapture)?;
    wrap_panic_hook();
    event::spawn_input(tx.clone())?;
    event::spawn_ticker(tx)?;

    terminal.draw(|f| app.render(f))?;
    'main: while let Ok(first) = rx.recv() {
        // Apply everything that is already waiting, then draw once.
        for ev in std::iter::once(first).chain(rx.try_iter()) {
            if let Event::InputError(e) = ev {
                // No more input: the user could not quit. Restore and report.
                return Err(io::Error::other(format!("cannot read the terminal: {e}")).into());
            }
            for effect in app.handle(ev) {
                if apply(&mut app, effect) {
                    break 'main;
                }
            }
        }
        terminal.draw(|f| app.render(f))?;
    }
    // Restore first: stopping the jobs may take a moment.
    drop(guard);
    app.stop();
    drop(app);
    Ok(())
}

/// Carries out an effect; `true` to leave the loop.
fn apply(app: &mut App, effect: Effect) -> bool {
    match effect {
        Effect::Quit => return true,
        Effect::Copy(text) => match avlt_platform::clipboard::set_text(&text) {
            Ok(()) => app.notify(format!("Copied {text}"), Level::Good),
            Err(e) => app.notify(format!("Cannot copy: {e}"), Level::Bad),
        },
        Effect::OpenUrl(url) => {
            if let Err(e) = avlt_platform::sys::open_path(Path::new(&url)) {
                app.notify(format!("Cannot open {url}: {e}"), Level::Bad);
            }
        }
        Effect::RelaunchAdmin => match avlt_platform::admin::relaunch_elevated(&["tui"]) {
            Ok(()) => return true,
            Err(e) => app.notify(format!("Cannot relaunch as administrator: {e}"), Level::Bad),
        },
    }
    false
}

/// Undoes what [`ratatui::try_init`] and the mouse capture did, on drop.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_to(&mut io::stdout());
        ratatui::restore();
    }
}

/// Puts ratatui's panic hook (raw mode off, main screen back) behind one that also stops
/// the mouse capture and shows the cursor. Call it on the TUI thread.
fn wrap_panic_hook() {
    let ratatui_hook = std::panic::take_hook();
    let ui_thread = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        if restores_on_panic(
            ui_thread,
            std::thread::current().id(),
            cfg!(panic = "abort"),
        ) {
            restore_to(&mut io::stdout());
            ratatui_hook(info);
        }
    }));
}

/// Whether a panic on thread `current` restores the terminal (and prints). A panic on
/// the TUI thread ends the TUI. Elsewhere (a runner job) it unwinds into Tokio, which
/// ends that job as failed while the TUI keeps drawing, so the terminal is left alone and
/// nothing is printed over the screen; with `panic = "abort"` (release) any panic ends the
/// process, so it always restores.
fn restores_on_panic(ui_thread: ThreadId, current: ThreadId, aborts: bool) -> bool {
    aborts || current == ui_thread
}

/// Stops the mouse capture, leaves the alternate screen and shows the cursor (raw mode is a
/// terminal setting, see [`ratatui::restore`]). Best effort: each step runs on its own and
/// its error is ignored, so one that fails (on Windows the mouse step goes through the
/// console API and fails when the capture never started) does not skip the others.
pub(crate) fn restore_to(w: &mut impl Write) {
    let _ = execute!(w, DisableMouseCapture);
    let _ = execute!(w, LeaveAlternateScreen);
    let _ = execute!(w, cursor::Show);
}

#[cfg(test)]
mod tests {
    use super::*;

    // Not on Windows: there it would overwrite the real clipboard of the machine.
    #[cfg(not(windows))]
    #[test]
    fn copy_failure_is_a_notice() {
        let runner = Runner::new(Arc::new(crate::jobs::NoWake), "avlt-tui-test").unwrap();
        let mut app = App::with_feeds(runner, TuiConfig::default(), false, Default::default());
        let quit = apply(&mut app, Effect::Copy("192.168.1.71".into()));
        assert!(!quit);
        let s = test_util::draw(&mut app, 170, 48);
        // No clipboard off Windows: the error shows.
        assert!(s.contains("Cannot copy"), "{s}");
        assert!(apply(&mut app, Effect::Quit));
    }

    #[test]
    fn worker_panics_leave_the_terminal() {
        let ui = std::thread::current().id();
        let worker = std::thread::spawn(|| std::thread::current().id())
            .join()
            .unwrap();
        assert!(restores_on_panic(ui, ui, false));
        assert!(!restores_on_panic(ui, worker, false));
        assert!(
            restores_on_panic(ui, worker, true),
            "abort ends the process"
        );
    }

    /// Mouse off, main screen, cursor shown, in that order. On Windows the mouse step goes
    /// through the console API (nothing is written and it fails without a capture to stop),
    /// so there it only has to return.
    #[test]
    fn restore_sequence() {
        let mut out = Vec::new();
        restore_to(&mut out);
        if cfg!(windows) {
            return;
        }
        let s = String::from_utf8(out).unwrap();
        let at = |seq: &str| s.find(seq).unwrap_or_else(|| panic!("{seq:?} in {s:?}"));
        let (mouse, screen, cursor) = (at("\x1b[?1000l"), at("\x1b[?1049l"), at("\x1b[?25h"));
        assert!(mouse < screen && screen < cursor, "{s:?}");
    }

    /// A step that fails does not skip the ones after it.
    #[test]
    fn restore_keeps_going_after_an_error() {
        /// Fails the first write, takes the rest.
        struct FailsOnce(bool, Vec<u8>);
        impl Write for FailsOnce {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if !self.0 {
                    self.0 = true;
                    return Err(io::Error::other("broken"));
                }
                self.1.extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut w = FailsOnce(false, Vec::new());
        restore_to(&mut w);
        if cfg!(windows) {
            return;
        }
        let s = String::from_utf8(w.1).unwrap();
        assert!(s.contains("\x1b[?25h"), "{s:?}");
    }
}
