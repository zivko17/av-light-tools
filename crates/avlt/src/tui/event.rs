//! Events of the main loop and the threads that produce them.
//!
//! Everything the loop reacts to arrives on one channel: terminal input (a reader thread),
//! a [`Event::Tick`] every [`TICK`] (clock, notices) and [`Event::Wake`] when a background
//! job posts a message.

use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use ratatui::crossterm::event::{self as ct, KeyEvent, KeyEventKind, MouseEvent};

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
}

/// Wakes the main loop when a job posts a message.
pub struct ChannelWake(pub Sender<Event>);

impl Wake for ChannelWake {
    fn wake(&self) {
        // The loop is gone when this fails: nothing to wake.
        let _ = self.0.send(Event::Wake);
    }
}

/// Converts a terminal event; `None` for what the app ignores (key releases, which
/// Windows reports, focus and paste).
pub fn from_terminal(ev: ct::Event) -> Option<Event> {
    match ev {
        ct::Event::Key(k) if k.kind != KeyEventKind::Release => Some(Event::Key(k)),
        ct::Event::Mouse(m) => Some(Event::Mouse(m)),
        ct::Event::Resize(w, h) => Some(Event::Resize(w, h)),
        _ => None,
    }
}

/// Starts the thread that reads the terminal. It ends when reading fails or the loop
/// is gone (at exit it may stay blocked in `read`; the process ends anyway).
pub fn spawn_input(tx: Sender<Event>) -> std::io::Result<()> {
    thread::Builder::new()
        .name("avlt-tui-input".into())
        .spawn(move || {
            while let Ok(ev) = ct::read() {
                if let Some(ev) = from_terminal(ev)
                    && tx.send(ev).is_err()
                {
                    break;
                }
            }
        })
        .map(|_| ())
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
    use ratatui::crossterm::event::{KeyCode, KeyEventState, KeyModifiers};

    #[test]
    fn key_releases_are_dropped() {
        let mut k = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        assert_eq!(from_terminal(ct::Event::Key(k)), Some(Event::Key(k)));
        k.kind = KeyEventKind::Release;
        k.state = KeyEventState::NONE;
        assert_eq!(from_terminal(ct::Event::Key(k)), None);
    }

    #[test]
    fn channel_wake_sends_wake() {
        let (tx, rx) = std::sync::mpsc::channel();
        ChannelWake(tx).wake();
        assert_eq!(rx.try_recv(), Ok(Event::Wake));
    }
}
