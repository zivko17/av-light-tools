//! Tab 6: the DISPLAYS table (port, current mode, primary, position and work area) over
//! the NDI block, whose sub-tabs are Check, Services, Access Manager and Launch. `Tab`
//! moves the focus between the two; `m` opens the display-mode change ([`ModePane`],
//! System's `m` lands here with it open).
//!
//! Jobs, all on the runner: the screen positions (`monitors()`) when the tab first
//! shows, after `r` and after a mode change; the NDI check on `Enter`; the Access
//! Manager config when its pane first shows and after `r`; an app launch on `Enter`
//! (its result is a notice). The displays and NDI services come from the shared feeds.
//! Live NDI sources are phase 3.

mod displays;
mod ndi;

use avlt_core::sys::model::MonitorsReport;
use avlt_platform::sys as psys;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Rect};

#[cfg(test)]
use ndi::{Launch, launch_notice, launch_outcome};

use super::display_mode::ModePane;
use super::system::{finished, run};
use crate::jobs::{Runner, Task};
use crate::tui::app::{Cx, Notice};
use crate::tui::feeds::{Feeds, Slot};
use crate::tui::palette::{Action, Entry, Target};
use crate::tui::screen::Screen;

/// Where the tab opens (Home, System's `m`, the palette, Tools).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoPane {
    Displays,
    NdiCheck,
    NdiServices,
    NdiAccess,
    NdiLaunch,
}

impl VideoPane {
    #[cfg_attr(not(test), allow(dead_code))]
    pub const ALL: [VideoPane; 5] = [
        VideoPane::Displays,
        VideoPane::NdiCheck,
        VideoPane::NdiServices,
        VideoPane::NdiAccess,
        VideoPane::NdiLaunch,
    ];
}

/// The Video tab's state.
pub struct VideoScreen {
    /// The NDI block is shown (`[tui.tools] ndi`); off, the displays fill the tab.
    ndi_on: bool,
    /// The NDI block has the focus (else the displays table); never while it is off.
    ndi_focus: bool,
    displays: displays::DisplaysPane,
    ndi: ndi::NdiPane,
    monitors: Slot<MonitorsReport>,
    monitors_task: Task<MonitorsReport>,
    /// The positions are read at the next tick.
    monitors_due: bool,
    pub(crate) mode: ModePane,
}

impl Default for VideoScreen {
    fn default() -> Self {
        VideoScreen {
            ndi_on: true,
            ndi_focus: false,
            displays: displays::DisplaysPane::default(),
            ndi: ndi::NdiPane::default(),
            monitors: Slot::Loading,
            monitors_task: Task::default(),
            monitors_due: true,
            mode: ModePane::default(),
        }
    }
}

const DISPLAY_KEYS: &[(&str, &str)] = &[("m", "display mode"), ("Tab", "focus"), ("↑↓", "move")];
const DISPLAY_ONLY_KEYS: &[(&str, &str)] = &[("m", "display mode"), ("↑↓", "move")];
const CHECK_KEYS: &[(&str, &str)] = &[
    ("Enter", "run check"),
    ("←→", "NDI pane"),
    ("Tab", "focus"),
    ("m", "display mode"),
];
const NDI_KEYS: &[(&str, &str)] = &[("←→", "NDI pane"), ("Tab", "focus"), ("m", "display mode")];
const LAUNCH_KEYS: &[(&str, &str)] = &[
    ("Enter", "launch"),
    ("↑↓", "move"),
    ("←→", "NDI pane"),
    ("Tab", "focus"),
    ("m", "display mode"),
];
const MODE_KEYS: &[(&str, &str)] = &[("↑↓", "move"), ("Enter", "next"), ("Esc", "back")];
const DIALOG_KEYS: &[(&str, &str)] = &[("←→", "button"), ("Enter", "choose"), ("Esc", "cancel")];

impl Screen for VideoScreen {
    /// The display mode and, with NDI on, the NDI check and one entry per NDI app.
    fn palette_entries(&self) -> Vec<Entry> {
        let mut out = vec![Entry {
            group: "video",
            title: "Display mode".into(),
            detail: "Change a display's resolution and refresh; asks first (tab 6)".into(),
            target: Target::Action(Action::DisplayMode),
        }];
        if !self.ndi_on {
            return out;
        }
        out.push(Entry {
            group: "ndi",
            title: "NDI check".into(),
            detail: "Diagnose the network for NDI (tab 6)".into(),
            target: Target::Video(VideoPane::NdiCheck),
        });
        out.extend(avlt_platform::ndi::NdiApp::ALL.into_iter().map(|app| {
            let desc = app.description();
            let name = desc.split(" (").next().unwrap_or(desc);
            Entry {
                group: "ndi",
                title: format!("Launch {name}"),
                detail: "NDI Tools app, selected in NDI Launch: Enter starts it (tab 6)".into(),
                target: Target::Action(Action::LaunchNdi(app)),
            }
        }));
        out
    }

    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        if self.mode.confirm.is_some() {
            return DIALOG_KEYS;
        }
        if self.mode.is_open() {
            return MODE_KEYS;
        }
        match self.pane() {
            VideoPane::Displays if !self.ndi_on => DISPLAY_ONLY_KEYS,
            VideoPane::Displays => DISPLAY_KEYS,
            VideoPane::NdiCheck => CHECK_KEYS,
            VideoPane::NdiLaunch => LAUNCH_KEYS,
            VideoPane::NdiServices | VideoPane::NdiAccess => NDI_KEYS,
        }
    }

    /// The mode box and its dialog take every key.
    fn text_focus(&self) -> bool {
        self.mode.text_focus()
    }

    /// A display-mode change runs.
    fn busy(&self) -> bool {
        self.mode.busy()
    }
}

impl VideoScreen {
    /// Shows or hides the NDI block. Off, the displays take the tab and the focus.
    pub fn set_ndi(&mut self, on: bool) {
        self.ndi_on = on;
        if !on {
            self.ndi_focus = false;
        }
    }

    /// What has the focus: the displays, or the NDI sub-tab shown.
    pub fn pane(&self) -> VideoPane {
        if self.ndi_focus {
            self.ndi.pane()
        } else {
            VideoPane::Displays
        }
    }

    /// Opens the tab on `pane` (the NDI ones select their sub-tab). An open mode box or
    /// dialog closes.
    pub fn open(&mut self, pane: VideoPane) {
        self.mode.leave();
        self.ndi_focus = self.ndi_on && pane != VideoPane::Displays;
        if self.ndi_focus {
            self.ndi.select(pane);
        }
    }

    /// Palette "Launch …": NDI Launch with `app` selected (`Enter` starts it).
    pub fn open_launch(&mut self, app: avlt_platform::ndi::NdiApp) {
        self.open(VideoPane::NdiLaunch);
        if self.ndi_on {
            self.ndi.select_app(app);
        }
    }

    /// The display-mode box, on the selected display (System's `m`, `m` here).
    pub fn open_mode(&mut self) {
        self.mode.open(self.displays.selected_row());
    }

    /// Leaving the tab: the mode box and its dialog close (as Cancel).
    pub fn leave(&mut self) {
        self.mode.leave();
    }

    /// `r`: the positions and the Access Manager config are read again.
    pub fn refresh(&mut self) {
        self.monitors_due = true;
        if self.ndi_on {
            self.ndi.refresh();
        }
    }

    /// The positions (tests and the screen printer).
    #[cfg(test)]
    pub(crate) fn set_monitors(&mut self, monitors: Slot<MonitorsReport>) {
        self.monitors = monitors;
        self.monitors_due = false;
    }

    /// The Access Manager config (tests).
    #[cfg(test)]
    pub(crate) fn set_config(
        &mut self,
        r: std::result::Result<avlt_platform::ndi::NdiConfig, String>,
    ) {
        self.ndi.set_config(r);
    }

    /// The sample positions, a finished check and the Access Manager config.
    #[cfg(test)]
    pub(crate) fn fill_sample(&mut self) {
        use crate::tui::screens::sample;
        self.set_monitors(Slot::Ready(sample::monitors()));
        self.ndi
            .fill_sample(sample::ndi_check(), sample::ndi_config());
    }

    /// The app the Launch list has selected.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn launch_selected(&self) -> Option<avlt_platform::ndi::NdiApp> {
        self.ndi.launch_selected()
    }

    /// An app launch runs.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn launching(&self) -> bool {
        self.ndi.launching()
    }

    /// While the tab is visible: reads the positions when due, and the Access Manager
    /// config when its pane shows.
    pub fn on_tick(&mut self, runner: &Runner) {
        if self.monitors_due && !self.monitors_task.is_running() {
            self.monitors_due = false;
            self.monitors_task.start(run(runner, |_| psys::monitors()));
        }
        if self.ndi_on {
            self.ndi.ensure(runner);
        }
    }

    /// Applies what the jobs posted; the notice of a mode change or a launch that just
    /// finished. After a mode change the positions are read again.
    pub fn poll(&mut self) -> Option<Notice> {
        if let Some(r) = finished(&mut self.monitors_task) {
            self.monitors = Slot::from_result(r);
        }
        let mode = self.mode.poll();
        if mode.is_some() {
            self.monitors_due = true;
        }
        let ndi = self.ndi.poll();
        // Both at once: the more severe (a failed mode change over an NDI success).
        Notice::most_severe(ndi, mode)
    }

    pub fn handle(&mut self, key: KeyEvent, feeds: &Feeds, cx: &mut Cx) {
        if self.mode.text_focus() {
            return self.mode.handle(key, feeds, cx);
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab if self.ndi_on => {
                return self.ndi_focus = !self.ndi_focus;
            }
            KeyCode::Char('m') => return self.open_mode(),
            _ => {}
        }
        if self.ndi_focus {
            self.ndi.handle(key, feeds, cx);
        } else {
            self.displays.key(key.code, feeds);
        }
    }

    /// A click focuses the displays or the NDI block under it (picking a sub-tab, a
    /// display or an app); the wheel moves the selection there. With the mode box open,
    /// the mouse only works in it.
    pub fn on_mouse(&mut self, m: MouseEvent, feeds: &Feeds, cx: &mut Cx) {
        if self.mode.text_focus() {
            return self.mode.on_mouse(m, cx);
        }
        let click = m.kind == MouseEventKind::Down(MouseButton::Left);
        let hit = if self.displays.on_mouse(m, feeds) {
            Some(false)
        } else if self.ndi_on && self.ndi.on_mouse(m) {
            Some(true)
        } else {
            None
        };
        if click && let Some(ndi) = hit {
            self.ndi_focus = ndi;
        }
    }

    /// Draws the displays over the NDI block, and the mode box on top.
    pub fn render(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds) {
        if !self.ndi_on {
            self.displays.render(f, area, feeds, &self.monitors, true);
            self.mode.render(f, area, feeds);
            return;
        }
        let rows = feeds.displays.ready().map_or(1, Vec::len).clamp(1, 8);
        // The rows, the header and the border; NDI keeps at least 8 rows.
        let want = u16::try_from(rows).unwrap_or(8) + 3;
        let disp_h = want
            .min(area.height.saturating_sub(8))
            .max(4.min(area.height));
        let [top, bottom] =
            Layout::vertical([Constraint::Length(disp_h), Constraint::Fill(1)]).areas(area);
        self.displays
            .render(f, top, feeds, &self.monitors, !self.ndi_focus);
        self.ndi.render(f, bottom, feeds, self.ndi_focus);
        self.mode.render(f, area, feeds);
    }
}

#[cfg(test)]
mod tests;
