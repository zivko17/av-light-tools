//! Tab 4: per-core CPU, the CPU graph, memory and GPU, disks and USB, and the process
//! table. `k` closes the selected process (never a protected one, always after a
//! confirmation); `i` opens the reports, `x` the cleanup, `a` the audio services and `m`
//! the display mode, each over the screen.
//!
//! Safety of `k`: the dialog carries the PID that was highlighted on screen when `k` was
//! pressed; on confirm the process must still be in the table under the same name and
//! not protected, and the job checks again that the PID still has that name right
//! before closing it. Anything else reports "already gone" and closes nothing.

mod overlays;
mod procs;
mod reports;
mod view;

use std::time::{Duration, Instant};

use avlt_core::sys::format::{Level, freed_text};
use avlt_core::sys::model::{
    BatteryInfo, CleanupAnalysis, CleanupReport, DisplayMode, ModeChange, ProcessInfo,
    ServiceStatus, SystemInfo, UsbDevice, Volume,
};
use avlt_core::{Error, Result};
use avlt_platform::sys as psys;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::Line;

pub use overlays::Overlay;
pub use procs::{KillRequest, ProcSort, kill_request};
#[cfg(test)]
use reports::{ReportLine, report_lines};

use crate::jobs::{Job, Msg, Runner, Status, Task};
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::feeds::{Feeds, Slot, error_text};
use crate::tui::palette::{Action, Entry, Target};
use crate::tui::screen::Screen;
use crate::tui::theme::{DIM, FG};
use crate::tui::widgets::{Confirm, InputOutcome, ListState, TextInput};

/// What `k` says on a protected process.
pub const PROTECTED: &str = "Protected system process";
/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;
/// How often volumes and USB devices are read again while the tab is visible.
const EXTRAS_EVERY: Duration = Duration::from_secs(10);

/// What the screen reads itself (the feeds do not carry it): the machine's info, the
/// fixed volumes, the USB devices and the battery.
pub struct Extras {
    pub info: Slot<SystemInfo>,
    /// When `info` arrived (its uptime counts from then).
    pub info_at: Option<Instant>,
    pub volumes: Slot<Vec<Volume>>,
    pub usb: Slot<Vec<UsbDevice>>,
    pub battery: Slot<Option<BatteryInfo>>,
}

impl Default for Extras {
    fn default() -> Self {
        Extras {
            info: Slot::Loading,
            info_at: None,
            volumes: Slot::Loading,
            usb: Slot::Loading,
            battery: Slot::Loading,
        }
    }
}

impl Extras {
    /// Every part failed with `msg` (tests).
    #[cfg(test)]
    pub fn failed(msg: &str) -> Extras {
        fn m<T>(msg: &str) -> Slot<T> {
            Slot::Failed(msg.to_string())
        }
        Extras {
            info: m(msg),
            info_at: None,
            volumes: m(msg),
            usb: m(msg),
            battery: m(msg),
        }
    }
}

/// What the extras job posts, one part at a time.
enum ExtraMsg {
    // Boxed: far larger than the other parts.
    Info(Box<std::result::Result<SystemInfo, String>>),
    Volumes(std::result::Result<Vec<Volume>, String>),
    Usb(std::result::Result<Vec<UsbDevice>, String>),
    Battery(std::result::Result<Option<BatteryInfo>, String>),
    Done,
}

/// A change to the system, run only after the user confirmed it.
#[derive(Debug, Clone, PartialEq)]
pub enum SysAction {
    /// Close this PID, if it still runs under this name.
    Kill {
        pid: u32,
        name: String,
    },
    Cleanup,
    RestartService(String),
    SetMode {
        device_name: String,
        /// `Display 1 · DELL U2723QE`, for the result.
        label: String,
        mode: DisplayMode,
    },
    /// Start avlt again as administrator (the action needs it).
    RelaunchAdmin,
}

/// The Process table's state, the overlays and the jobs of the System tab.
#[derive(Default)]
pub struct SystemScreen {
    pub extras: Extras,
    extras_job: Option<Job<ExtraMsg>>,
    /// When the extras are due again; `None`: at the next tick.
    extras_due: Option<Instant>,
    filter: TextInput,
    filtering: bool,
    sort: ProcSort,
    list: ListState,
    /// The selected process, kept while samples come and the order changes.
    selected: Option<u32>,
    /// The PID highlighted in the last frame: what the user saw selected.
    drawn: Option<u32>,
    /// Where the table rows were drawn (below the header), for clicks.
    table_body: Rect,
    overlay: Option<Overlay>,
    confirm: Option<Confirm<SysAction>>,
    /// The selection in the services and display-mode overlays.
    overlay_list: ListState,
    /// The selected audio service, by name (the list is read again every few seconds).
    service_sel: Option<String>,
    /// Where the overlay's list rows were drawn, for clicks, and how many there are.
    overlay_body: Rect,
    overlay_len: usize,
    kill: Task<()>,
    /// The process the running kill job closes.
    kill_target: Option<(u32, String)>,
    analysis: Task<CleanupAnalysis>,
    cleanup: Task<CleanupReport>,
    cleanup_started: Option<Instant>,
    restart: Task<ServiceStatus>,
    mode_change: Task<ModeChange>,
    mode_label: String,
    reports: reports::Reports,
}

impl Screen for SystemScreen {
    fn palette_entries(&self) -> Vec<Entry> {
        let entry = |title: &str, detail: &str, action| Entry {
            group: "sys",
            title: title.into(),
            detail: detail.into(),
            target: Target::Action(action),
        };
        vec![
            entry(
                "Close process",
                "Pick a process in the table and close it (tab 4)",
                Action::Kill,
            ),
            entry(
                "Clean up temp files",
                "Analyze, then delete temp files and caches (tab 4)",
                Action::Cleanup,
            ),
            entry(
                "System reports",
                "Info, USB, disks, monitors, battery, startup (tab 4)",
                Action::Reports,
            ),
        ]
    }

    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        &[
            ("↑↓", "move"),
            ("k", "close process"),
            ("o", "sort"),
            ("/", "filter"),
            ("i", "reports"),
            ("x", "cleanup"),
            ("a", "audio services"),
            ("m", "display mode"),
        ]
    }

    /// The filter field, and any dialog or overlay: they take every key.
    fn text_focus(&self) -> bool {
        self.filtering || self.overlay.is_some() || self.confirm.is_some()
    }

    /// A change to the system is running.
    fn busy(&self) -> bool {
        self.kill.is_running()
            || self.cleanup.is_running()
            || self.restart.is_running()
            || self.mode_change.is_running()
    }
}

/// The processes of the last top sample (none before the first, or when it failed).
fn procs(feeds: &Feeds) -> &[ProcessInfo] {
    feeds.top.ready().map_or(&[], |t| t.processes.as_slice())
}

/// A notice in `level` (`None`: dimmed).
fn notice(text: impl Into<String>, level: Option<Level>) -> Notice {
    Notice {
        text: text.into(),
        level,
    }
}

/// Runs `f` on the runner, its error as the feeds show it ([`error_text`]).
pub(crate) fn run<T, F>(runner: &Runner, f: F) -> Job<Msg<T>>
where
    T: Send + 'static,
    F: FnOnce(&crate::jobs::Sender<Msg<T>>) -> Result<T> + Send + 'static,
{
    runner.run(move |tx| f(tx).map_err(|e| Error::Other(error_text(&e))))
}

/// Polls `task`; the result once, when it just finished.
pub(crate) fn finished<T: Clone>(task: &mut Task<T>) -> Option<std::result::Result<T, String>> {
    if !task.is_running() {
        return None;
    }
    task.poll();
    match &task.status {
        Status::Done(v) => Some(Ok(v.clone())),
        Status::Failed(e) => Some(Err(e.clone())),
        _ => None,
    }
}

/// `chrome · PID 10988` for messages.
fn proc_text(pid: u32, name: &str) -> String {
    format!("{name} (PID {pid})")
}

/// The text a gone process gets.
fn gone_text(pid: u32, name: &str) -> String {
    format!("Process already gone: {}", proc_text(pid, name))
}

impl SystemScreen {
    /// Indices of the processes after the filter and the sort.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn visible(&self, feeds: &Feeds) -> Vec<usize> {
        procs::visible(procs(feeds), self.filter.value(), self.sort)
    }

    /// The selected process's PID.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn selected_pid(&self) -> Option<u32> {
        self.selected
    }

    /// The selected row in the table.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn selected_row(&self) -> Option<usize> {
        self.list.selected()
    }

    /// The PID the open "Close process?" dialog would close.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn pending_kill(&self) -> Option<u32> {
        match self.confirm.as_ref().map(|c| &c.action) {
            Some(SysAction::Kill { pid, .. }) => Some(*pid),
            _ => None,
        }
    }

    /// Keeps the selection on the same PID while samples come and go; when it is gone,
    /// on the same row (limited to the list), now showing another process. With no rows
    /// to show (no sample yet, a failed one, or nothing matching the filter) the PID and
    /// the row are kept, so the same process is selected again once it shows.
    fn sync(&mut self, feeds: &Feeds) -> Vec<usize> {
        let procs = procs(feeds);
        let visible = procs::visible(procs, self.filter.value(), self.sort);
        if visible.is_empty() {
            return visible;
        }
        let pos = self
            .selected
            .and_then(|pid| visible.iter().position(|&i| procs[i].pid == pid));
        match pos {
            Some(p) => self.list.select(Some(p)),
            None => self.list.clamp(visible.len()),
        }
        self.selected = self.pid_at_row(procs, &visible);
        visible
    }

    /// The PID of the selected row.
    fn pid_at_row(&self, procs: &[ProcessInfo], visible: &[usize]) -> Option<u32> {
        let i = *visible.get(self.list.selected()?)?;
        procs.get(i).map(|p| p.pid)
    }

    /// Leaving the tab: open boxes and dialogs close (as Cancel), the filter field stops
    /// taking keys, and `k` waits for the table to be drawn again.
    pub fn leave(&mut self) {
        self.overlay = None;
        self.confirm = None;
        self.filtering = false;
        self.drawn = None;
    }

    /// Palette "Close process": the table, with no overlay or field in the way.
    pub fn focus_table(&mut self) {
        self.overlay = None;
        self.confirm = None;
        self.filtering = false;
    }

    /// Applies what the jobs posted; returns the notice of a job that just finished.
    pub fn poll(&mut self) -> Option<Notice> {
        self.poll_extras();
        self.reports.poll();
        let mut out = None;
        // Shown in the cleanup overlay; a notice only when it was closed meanwhile.
        if let Some(Err(e)) = finished(&mut self.analysis)
            && self.overlay.is_none()
        {
            out = Some(notice(format!("Cleanup analysis: {e}"), Some(Level::Bad)));
        }
        if let Some(r) = finished(&mut self.kill) {
            let (pid, name) = self.kill_target.take().unwrap_or_default();
            out = Some(match r {
                Ok(()) => notice(
                    format!("Closed {}", proc_text(pid, &name)),
                    Some(Level::Good),
                ),
                Err(e) if e == GONE => notice(gone_text(pid, &name), None),
                Err(e) => notice(
                    format!("Cannot close {}: {e}", proc_text(pid, &name)),
                    Some(Level::Bad),
                ),
            });
        }
        if let Some(r) = finished(&mut self.cleanup) {
            out = Some(match r {
                Ok(rep) => notice(
                    format!("Cleanup done: {} freed", freed_text(rep.total_freed_bytes)),
                    Some(Level::Good),
                ),
                Err(e) => notice(format!("Cleanup failed: {e}"), Some(Level::Bad)),
            });
        }
        if let Some(r) = finished(&mut self.restart) {
            out = Some(match r {
                Ok(s) => notice(
                    format!("{} restarted: {}", s.name, s.status),
                    Some(Level::Good),
                ),
                Err(e) => notice(format!("Cannot restart the service: {e}"), Some(Level::Bad)),
            });
        }
        if let Some(r) = finished(&mut self.mode_change) {
            out = Some(match r {
                Ok(c) if c.restart_required => notice(
                    format!(
                        "{} set on {}; Windows needs a restart to apply it",
                        overlays::mode_text(c.mode),
                        self.mode_label
                    ),
                    Some(Level::Warn),
                ),
                Ok(c) => notice(
                    format!(
                        "{} now runs at {}",
                        self.mode_label,
                        overlays::mode_text(c.mode)
                    ),
                    Some(Level::Good),
                ),
                Err(e) => notice(format!("Mode not changed: {e}"), Some(Level::Bad)),
            });
        }
        out
    }

    fn poll_extras(&mut self) {
        let Some(job) = &self.extras_job else {
            return;
        };
        for m in job.drain() {
            let x = &mut self.extras;
            match m {
                ExtraMsg::Info(r) => {
                    x.info = Slot::from_result(*r);
                    x.info_at = Some(Instant::now());
                }
                ExtraMsg::Volumes(r) => x.volumes = Slot::from_result(r),
                ExtraMsg::Usb(r) => x.usb = Slot::from_result(r),
                ExtraMsg::Battery(r) => x.battery = Slot::from_result(r),
                ExtraMsg::Done => self.extras_job = None,
            }
        }
    }

    /// While the tab is visible: reads the volumes and USB devices every
    /// [`EXTRAS_EVERY`], and the machine's info and battery the first time (and after
    /// [`SystemScreen::refresh`]).
    pub fn on_tick(&mut self, now: Instant, runner: &Runner) {
        if self.extras_job.is_some() || self.extras_due.is_some_and(|t| now < t) {
            return;
        }
        self.extras_due = Some(now + EXTRAS_EVERY);
        let with_info = matches!(self.extras.info, Slot::Loading);
        self.extras_job = Some(runner.spawn_blocking(move |tx| {
            let text = |e: Error| error_text(&e);
            let sent = tx.send(ExtraMsg::Volumes(psys::fixed_volumes().map_err(text)))
                && tx.send(ExtraMsg::Usb(psys::usb_devices().map_err(text)))
                && (!with_info
                    || tx.send(ExtraMsg::Info(Box::new(psys::info().map_err(text))))
                        && tx.send(ExtraMsg::Battery(psys::battery().map_err(text))));
            if sent {
                tx.send(ExtraMsg::Done);
            }
        }));
    }

    /// `r`: everything is read again at the next tick (values stay until then).
    pub fn refresh(&mut self) {
        self.extras_due = None;
        if self.extras_job.is_none() {
            self.extras.info = Slot::Loading;
        }
    }

    pub fn handle(&mut self, key: KeyEvent, feeds: &Feeds, cx: &mut Cx) {
        if let Some(dialog) = &mut self.confirm {
            if let Some(answer) = dialog.handle(key) {
                self.confirm = None;
                if let Some(action) = answer {
                    self.run_action(action, feeds, cx);
                }
            }
            return;
        }
        if self.overlay.is_some() {
            return self.overlay_key(key, feeds, cx);
        }
        let visible = self.sync(feeds);
        if self.filtering {
            match self.filter.handle(key) {
                InputOutcome::Submit => self.filtering = false,
                InputOutcome::Cancel => {
                    self.filter.clear();
                    self.filtering = false;
                }
                InputOutcome::Changed | InputOutcome::Ignored => {}
            }
            self.sync(feeds);
            return;
        }
        let len = visible.len();
        let page = usize::from(self.table_body.height).max(1);
        match key.code {
            // Nothing to move over: keep the PID and the row for when rows come back.
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown
            | KeyCode::Home
            | KeyCode::End
                if len == 0 => {}
            KeyCode::Up => self.list.select_prev(len),
            KeyCode::Down => self.list.select_next(len),
            KeyCode::PageUp => self.list.select_page(len, page, false),
            KeyCode::PageDown => self.list.select_page(len, page, true),
            KeyCode::Home => self.list.select_home(len),
            KeyCode::End => self.list.select_end(len),
            KeyCode::Char('k') => return self.request_kill(feeds, cx),
            KeyCode::Char('o') => self.sort = self.sort.next(),
            KeyCode::Char('/') => self.filtering = true,
            KeyCode::Esc if !self.filter.value().is_empty() => self.filter.clear(),
            KeyCode::Char('i') => self.overlay = Some(Overlay::Reports),
            KeyCode::Char('x') => self.open_cleanup(cx.runner),
            KeyCode::Char('a') => self.open_overlay(Overlay::Services),
            KeyCode::Char('m') => self.open_overlay(Overlay::Mode(overlays::ModeStep::Display)),
            _ => {}
        }
        // A move picks the row's process; any other key keeps the PID.
        if len > 0 {
            self.selected = self.pid_at_row(procs(feeds), &visible);
        }
        self.sync(feeds);
    }

    /// `k`: asks before closing the process highlighted on screen; protected ones only
    /// get a notice.
    fn request_kill(&mut self, feeds: &Feeds, cx: &mut Cx) {
        let Some(pid) = self.selected else {
            return;
        };
        // Only the process highlighted in the last frame: not one the selection moved to
        // since (its process vanished), nor one never drawn (a first or recovered sample
        // that arrived together with the key, a table hidden by a filter).
        if self.drawn != Some(pid) {
            cx.notice = Some(notice(
                "The selection changed: check it and press k again",
                Some(Level::Warn),
            ));
            return;
        }
        let Some(p) = procs(feeds).iter().find(|p| p.pid == pid) else {
            return;
        };
        match kill_request(p) {
            KillRequest::Protected => {
                cx.notice = Some(notice(PROTECTED, Some(Level::Warn)));
            }
            KillRequest::Confirm { pid, .. } if pid == std::process::id() => {
                cx.notice = Some(notice(
                    "That is avlt itself: press q to quit",
                    Some(Level::Warn),
                ));
            }
            KillRequest::Confirm {
                pid,
                name,
                memory_bytes,
            } => {
                self.confirm = Some(Confirm::new(
                    "Close process?",
                    vec![
                        Line::from(vec![
                            crate::tui::screens::s(name.clone(), FG),
                            crate::tui::screens::s(
                                format!(" · PID {pid} · {}", view::size_text(memory_bytes)),
                                DIM,
                            ),
                        ]),
                        Line::styled("Unsaved work in it is lost.", Style::new().fg(DIM)),
                    ],
                    "Close",
                    SysAction::Kill { pid, name },
                ));
            }
        }
    }

    /// Opens `overlay` with its list at the top.
    fn open_overlay(&mut self, overlay: Overlay) {
        self.overlay = Some(overlay);
        self.overlay_list = ListState::default();
        self.overlay_list.select(Some(0));
        self.service_sel = None;
    }

    /// `x`: the cleanup overlay, analyzing what would be freed (unless a cleanup runs).
    pub fn open_cleanup(&mut self, runner: &Runner) {
        self.overlay = Some(Overlay::Cleanup);
        if self.cleanup.is_running() || self.analysis.is_running() {
            return;
        }
        self.cleanup = Task::default();
        self.analysis
            .start(run(runner, |_| psys::analyze_cleanup()));
    }

    /// Palette "System reports".
    pub fn open_reports(&mut self) {
        self.confirm = None;
        self.overlay = Some(Overlay::Reports);
    }

    /// Carries out a confirmed action.
    fn run_action(&mut self, action: SysAction, feeds: &Feeds, cx: &mut Cx) {
        match action {
            SysAction::Kill { pid, name } => self.start_kill(pid, name, feeds, cx),
            SysAction::Cleanup => {
                if self.cleanup.is_running() {
                    return;
                }
                self.cleanup_started = Some(Instant::now());
                self.cleanup.start(run(cx.runner, |tx| {
                    psys::cleanup_cancellable(tx.cancel_flag())
                }));
            }
            SysAction::RestartService(name) => {
                if self.restart.is_running() {
                    return;
                }
                self.overlay = None;
                self.restart
                    .start(run(cx.runner, move |_| psys::restart_service(&name)));
            }
            SysAction::SetMode {
                device_name,
                label,
                mode,
            } => {
                if self.mode_change.is_running() {
                    return;
                }
                self.overlay = None;
                self.mode_label = label;
                // `set_mode` asks the driver first (CDS_TEST) and changes nothing if it
                // refuses.
                self.mode_change.start(run(cx.runner, move |_| {
                    psys::set_mode(&device_name, mode, false)
                }));
            }
            SysAction::RelaunchAdmin => cx.effects.push(Effect::RelaunchAdmin),
        }
    }

    /// Closes `pid` if it is still the process the dialog named, and not protected.
    fn start_kill(&mut self, pid: u32, name: String, feeds: &Feeds, cx: &mut Cx) {
        if self.kill.is_running() {
            cx.notice = Some(notice("A process is still being closed", Some(Level::Warn)));
            return;
        }
        let now = procs(feeds).iter().find(|p| p.pid == pid);
        match now {
            Some(p) if p.name == name => {
                if kill_request(p) == KillRequest::Protected {
                    cx.notice = Some(notice(PROTECTED, Some(Level::Warn)));
                    return;
                }
            }
            // Exited, or the PID now belongs to another program.
            _ => {
                cx.notice = Some(notice(gone_text(pid, &name), None));
                return;
            }
        }
        self.kill_target = Some((pid, name.clone()));
        self.kill.start(run(cx.runner, move |_| {
            // The table is up to 2 s old: check the PID's name right before closing.
            let alive = psys::find_processes(&name, false)?;
            match alive.iter().find(|p| p.pid == pid) {
                Some(p) if kill_request(p) == KillRequest::Protected => {
                    Err(Error::Other(PROTECTED.into()))
                }
                Some(_) => psys::kill(pid),
                None => Err(Error::Other(GONE.into())),
            }
        }));
    }

    /// A click selects the table row under it (or answers the dialog, or picks an
    /// overlay row); the wheel moves the selection.
    pub fn on_mouse(&mut self, m: MouseEvent, feeds: &Feeds, cx: &mut Cx) {
        if let Some(dialog) = &mut self.confirm {
            if let Some(answer) = dialog.on_mouse(m) {
                self.confirm = None;
                if let Some(action) = answer {
                    self.run_action(action, feeds, cx);
                }
            }
            return;
        }
        if self.overlay.is_some() {
            return self.overlay_mouse(m, feeds);
        }
        let visible = self.sync(feeds);
        let len = visible.len();
        if len == 0 {
            return;
        }
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(row) = self.list.row_at(self.table_body, m.row, len)
                    && self.table_body.contains(Position::new(m.column, m.row))
                {
                    self.list.select(Some(row));
                }
            }
            MouseEventKind::ScrollDown => self.list.move_by(WHEEL_ROWS, len),
            MouseEventKind::ScrollUp => self.list.move_by(-WHEEL_ROWS, len),
            _ => return,
        }
        self.selected = self.pid_at_row(procs(feeds), &visible);
    }
}

/// The kill job's error when the PID no longer has the dialog's name.
const GONE: &str = "gone";

#[cfg(test)]
mod tests;
