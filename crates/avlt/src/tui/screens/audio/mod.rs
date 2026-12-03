//! Tab 5: the output and input devices (default ●, engine format, volume) and, below,
//! the audio services with their restart ([`ServicesPane`]). `Tab` moves the focus
//! between the two tables and the services; `c` copies the selected device's name.
//!
//! Everything comes from the shared feeds (`Feeds::{audio, audio_services}`): the
//! screen runs no job of its own besides a confirmed service restart. Level meters are
//! not drawn (phase 3).

mod view;

use avlt_core::sys::model::{AudioDevice, AudioFormat, AudioReport};
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

use super::services::ServicesPane;
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::feeds::Feeds;
use crate::tui::palette::{Action, Entry, Target};
use crate::tui::screen::Screen;
use crate::tui::widgets::ListState;

/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;

/// What has the focus.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AudioFocus {
    #[default]
    Outputs,
    Inputs,
    Services,
}

impl AudioFocus {
    fn next(self) -> AudioFocus {
        match self {
            AudioFocus::Outputs => AudioFocus::Inputs,
            AudioFocus::Inputs => AudioFocus::Services,
            AudioFocus::Services => AudioFocus::Outputs,
        }
    }

    fn prev(self) -> AudioFocus {
        match self {
            AudioFocus::Outputs => AudioFocus::Services,
            AudioFocus::Inputs => AudioFocus::Outputs,
            AudioFocus::Services => AudioFocus::Inputs,
        }
    }
}

/// `48 kHz · 24 bit · 2 ch` (`44.1 kHz`: no `.0`); `—` without a format.
pub fn format_text(f: Option<&AudioFormat>) -> String {
    match f {
        // f64 prints the shortest form: 48, 44.1, 22.05.
        Some(f) => format!(
            "{} kHz · {} bit · {} ch",
            f64::from(f.sample_rate_hz) / 1000.0,
            f.bits,
            f.channels
        ),
        None => "—".to_string(),
    }
}

/// One device table: its selection (by name: the list is read again every few seconds)
/// and where its rows were drawn.
#[derive(Default)]
struct DeviceList {
    list: ListState,
    sel: Option<String>,
    /// The table's rows (below its header), for the mouse.
    body: Rect,
    /// The whole panel.
    area: Rect,
}

impl DeviceList {
    /// Keeps the selection on the same device name; when it is gone, on the same row.
    fn sync(&mut self, devs: &[AudioDevice]) {
        if devs.is_empty() {
            return;
        }
        let pos = self
            .sel
            .as_ref()
            .and_then(|n| devs.iter().position(|d| &d.name == n));
        match pos {
            Some(p) => self.list.select(Some(p)),
            None => self.list.clamp(devs.len()),
        }
        self.pick_row(devs);
    }

    fn pick_row(&mut self, devs: &[AudioDevice]) {
        if let Some(d) = self.list.selected().and_then(|i| devs.get(i)) {
            self.sel = Some(d.name.clone());
        }
    }

    /// The selected device, found by name.
    fn selected<'a>(&self, devs: &'a [AudioDevice]) -> Option<&'a AudioDevice> {
        let name = self.sel.as_deref()?;
        devs.iter().find(|d| d.name == name)
    }

    /// `↑↓` `PgUp/PgDn` `Home/End`; `false` for any other key.
    fn key(&mut self, code: KeyCode, devs: &[AudioDevice]) -> bool {
        let len = devs.len();
        let page = usize::from(self.body.height).max(1);
        match code {
            KeyCode::Up => self.list.select_prev(len),
            KeyCode::Down => self.list.select_next(len),
            KeyCode::PageUp => self.list.select_page(len, page, false),
            KeyCode::PageDown => self.list.select_page(len, page, true),
            KeyCode::Home => self.list.select_home(len),
            KeyCode::End => self.list.select_end(len),
            _ => return false,
        }
        self.pick_row(devs);
        true
    }

    /// A click on a row selects it, the wheel moves; `true` when over the panel.
    fn on_mouse(&mut self, m: MouseEvent, devs: &[AudioDevice]) -> bool {
        let at = Position::new(m.column, m.row);
        if !self.area.contains(at) {
            return false;
        }
        let len = devs.len();
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if self.body.contains(at)
                    && let Some(row) = self.list.row_at(self.body, m.row, len)
                {
                    self.list.select(Some(row));
                }
            }
            MouseEventKind::ScrollDown => self.list.move_by(WHEEL_ROWS, len),
            MouseEventKind::ScrollUp => self.list.move_by(-WHEEL_ROWS, len),
            _ => {}
        }
        self.pick_row(devs);
        true
    }
}

/// The Audio tab's state.
#[derive(Default)]
pub struct AudioScreen {
    focus: AudioFocus,
    outputs: DeviceList,
    inputs: DeviceList,
    pub(crate) services: ServicesPane,
}

const TABLE_KEYS: &[(&str, &str)] = &[("Tab", "focus"), ("↑↓", "move"), ("c", "copy name")];
const SERVICE_KEYS: &[(&str, &str)] = &[("Tab", "focus"), ("↑↓", "move"), ("Enter", "restart")];
const DIALOG_KEYS: &[(&str, &str)] = &[("←→", "button"), ("Enter", "choose"), ("Esc", "cancel")];

impl Screen for AudioScreen {
    fn palette_entries(&self) -> Vec<Entry> {
        vec![Entry {
            group: "audio",
            title: "Audio services".into(),
            detail: "Windows Audio, Dante...; a restart asks first (tab 5)".into(),
            target: Target::Action(Action::AudioServices),
        }]
    }

    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        if self.services.text_focus() {
            DIALOG_KEYS
        } else if self.focus == AudioFocus::Services {
            SERVICE_KEYS
        } else {
            TABLE_KEYS
        }
    }

    /// The restart dialog takes every key.
    fn text_focus(&self) -> bool {
        self.services.text_focus()
    }

    /// A service restart runs.
    fn busy(&self) -> bool {
        self.services.busy()
    }
}

/// The playback and recording devices (none while loading or after an error).
fn devices(feeds: &Feeds) -> (&[AudioDevice], &[AudioDevice]) {
    feeds.audio.ready().map_or((&[], &[]), |a: &AudioReport| {
        (a.playback.as_slice(), a.recording.as_slice())
    })
}

impl AudioScreen {
    /// What has the focus.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn focus(&self) -> AudioFocus {
        self.focus
    }

    /// Opens the tab on the outputs, or on the services from their top (System's `a`,
    /// the palette). An open dialog closes.
    pub fn open(&mut self, focus_services: bool) {
        self.services.leave();
        if focus_services {
            self.focus = AudioFocus::Services;
            self.services.reset();
        } else {
            self.focus = AudioFocus::Outputs;
        }
    }

    /// Leaving the tab: the restart dialog closes (as Cancel).
    pub fn leave(&mut self) {
        self.services.leave();
    }

    /// The notice of a service restart that just finished.
    pub fn poll(&mut self) -> Option<Notice> {
        self.services.poll()
    }

    pub fn handle(&mut self, key: KeyEvent, feeds: &Feeds, cx: &mut Cx) {
        if self.services.text_focus() {
            self.services.handle(key, feeds, cx);
            return;
        }
        match key.code {
            KeyCode::Tab => return self.focus = self.focus.next(),
            KeyCode::BackTab => return self.focus = self.focus.prev(),
            _ => {}
        }
        let (outs, ins) = devices(feeds);
        let (list, devs) = match self.focus {
            AudioFocus::Outputs => (&mut self.outputs, outs),
            AudioFocus::Inputs => (&mut self.inputs, ins),
            AudioFocus::Services => {
                self.services.handle(key, feeds, cx);
                return;
            }
        };
        list.sync(devs);
        if key.code == KeyCode::Char('c') {
            if let Some(d) = list.selected(devs) {
                cx.effects.push(Effect::Copy(d.name.clone()));
            }
            return;
        }
        list.key(key.code, devs);
    }

    /// A click focuses the table or the services under it and selects the row; the
    /// wheel moves the selection there. With the dialog open, clicks only answer it.
    pub fn on_mouse(&mut self, m: MouseEvent, feeds: &Feeds, cx: &mut Cx) {
        let click = m.kind == MouseEventKind::Down(MouseButton::Left);
        if self.services.text_focus() {
            self.services.on_mouse(m, feeds, cx);
            return;
        }
        let (outs, ins) = devices(feeds);
        let hit = if self.outputs.on_mouse(m, outs) {
            Some(AudioFocus::Outputs)
        } else if self.inputs.on_mouse(m, ins) {
            Some(AudioFocus::Inputs)
        } else if self.services.on_mouse(m, feeds, cx) {
            Some(AudioFocus::Services)
        } else {
            None
        };
        if click && let Some(focus) = hit {
            self.focus = focus;
        }
    }
}

#[cfg(test)]
mod tests;
