//! Events of the main loop and the threads that produce them.
//!
//! Everything the loop reacts to arrives on one channel: terminal input (a reader thread),
//! a [`Event::Tick`] every [`TICK`] (clock, notices) and [`Event::Wake`] when a background
//! job posts a message.

use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use ratatui::crossterm::event::{self as ct, KeyEvent, KeyEventKind, MouseEvent, MouseEventKind};

use crate::jobs::Wake;

/// How often [`Event::Tick`] is sent.
pub const TICK: Duration = Duration::from_millis(250);

/// One thing that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Key(KeyEvent),
    Mouse(MouseEvent),
    Resize(u16, u16),
    Tick,
    Wake,
    /// Reading the terminal failed: the loop ends with this error.
    InputError(String),
}

/// Wakes the main loop when a job posts a message.
pub struct ChannelWake(pub Sender<Event>);

impl Wake for ChannelWake {
    fn wake(&self) {
        // The loop is gone when this fails: nothing to wake.
        let _ = self.0.send(Event::Wake);
    }
}

/// Converts a terminal event; `None` for what the app ignores: key releases (Windows
/// reports them), pointer motion and drags (the mouse capture reports every move, and
/// each event would cost an update and a redraw), focus and paste.
pub fn from_terminal(ev: ct::Event) -> Option<Event> {
    match ev {
        ct::Event::Key(k) if k.kind != KeyEventKind::Release => Some(Event::Key(k)),
        ct::Event::Mouse(m) => match m.kind {
            MouseEventKind::Moved | MouseEventKind::Drag(_) => None,
            _ => Some(Event::Mouse(m)),
        },
        ct::Event::Resize(w, h) => Some(Event::Resize(w, h)),
        _ => None,
    }
}

/// Starts the thread that reads the terminal (see [`pump_input`]).
pub fn spawn_input(tx: Sender<Event>) -> std::io::Result<()> {
    thread::Builder::new()
        .name("avlt-tui-input".into())
        .spawn(move || pump_input(ct::read, &tx))
        .map(|_| ())
}

/// Forwards terminal events until the loop is gone. A read error is sent as
/// [`Event::InputError`] (the loop then ends and reports it) and stops the reader: without
/// input the user could not quit. At exit it may stay blocked in `read`; the process ends
/// anyway.
pub fn pump_input(mut read: impl FnMut() -> std::io::Result<ct::Event>, tx: &Sender<Event>) {
    loop {
        match read() {
            Ok(ev) => {
                if let Some(ev) = from_terminal(ev)
                    && tx.send(ev).is_err()
                {
                    return;
                }
            }
            Err(e) => {
                let _ = tx.send(Event::InputError(e.to_string()));
                return;
            }
        }
    }
}

/// Starts the thread that sends [`Event::Tick`]; it ends with the loop.
pub fn spawn_ticker(tx: Sender<Event>) -> std::io::Result<()> {
    thread::Builder::new()
        .name("avlt-tui-tick".into())
        .spawn(move || {
            loop {
                thread::sleep(TICK);
                if tx.send(Event::Tick).is_err() {
                    break;
                }
            }
        })
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyCode, KeyEventState, KeyModifiers, MouseButton};

    #[test]
    fn key_releases_are_dropped() {
        let mut k = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        assert_eq!(from_terminal(ct::Event::Key(k)), Some(Event::Key(k)));
        k.kind = KeyEventKind::Release;
        k.state = KeyEventState::NONE;
        assert_eq!(from_terminal(ct::Event::Key(k)), None);
    }

    #[test]
    fn pointer_motion_is_dropped() {
        let at = |kind| MouseEvent {
            kind,
            column: 10,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        for kind in [
            MouseEventKind::Moved,
            MouseEventKind::Drag(MouseButton::Left),
            MouseEventKind::Drag(MouseButton::Right),
        ] {
            assert_eq!(from_terminal(ct::Event::Mouse(at(kind))), None, "{kind:?}");
        }
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
            MouseEventKind::ScrollDown,
            MouseEventKind::ScrollUp,
        ] {
            let m = at(kind);
            assert_eq!(from_terminal(ct::Event::Mouse(m)), Some(Event::Mouse(m)));
        }
    }

    #[test]
    fn read_error_is_forwarded() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut calls = 0;
        pump_input(
            || {
                calls += 1;
                if calls == 1 {
                    Ok(ct::Event::Resize(120, 40))
                } else {
                    Err(std::io::Error::other("console gone"))
                }
            },
            &tx,
        );
        assert_eq!(rx.try_recv(), Ok(Event::Resize(120, 40)));
        assert_eq!(rx.try_recv(), Ok(Event::InputError("console gone".into())));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn channel_wake_sends_wake() {
        let (tx, rx) = std::sync::mpsc::channel();
        ChannelWake(tx).wake();
        assert_eq!(rx.try_recv(), Ok(Event::Wake));
    }
}
