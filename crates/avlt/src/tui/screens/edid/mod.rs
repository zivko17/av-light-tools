//! Tab 7: the EDID of every display (live, and those Windows remembers) and of opened
//! `.bin` files: identity card, checks, modes (native and active marked) and the
//! annotated hex. `e` exports the selected EDID (never overwriting), `o` opens a file,
//! `d` compares two entries and `c` copies the text report. Read-only: nothing here
//! writes an EDID to a display.

mod diff;
mod hex;
mod modes;
mod report;
mod view;

use std::path::{Path, PathBuf};

use avlt_core::edid::BLOCK;
use avlt_core::edid::check::{Severity, check};
use avlt_core::sys::format::Level;
use avlt_core::sys::model::DisplayMode;
use avlt_core::{Error, Result};
use avlt_platform::edid_source::{self, DumpOut};
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};

// The table's rows as data (the view and the report use them through `modes`).
#[allow(unused_imports)]
pub use modes::{ModeNote, ModeRow, mode_rows};

use crate::jobs::{Runner, Task};
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::feeds::{EdidSummary, Feeds, Slot, edid_summaries};
use crate::tui::palette::{Action, Entry, Target};
use crate::tui::screen::Screen;
use crate::tui::screens::system::{finished, run};
use crate::tui::widgets::{InputOutcome, ListState, TextInput};
use diff::DiffView;

/// Where the palette opens the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdidView {
    /// The display list focused (`edid list`, `info`, `check`).
    List,
    /// The compare box, from the selected entry (`edid diff`).
    Compare,
}

/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;
/// Rows one display takes in the list (three lines and a gap).
const ITEM_H: u16 = 4;
/// Larger files are not EDIDs (255 extensions of 128 bytes at most).
const MAX_FILE: u64 = 256 * BLOCK as u64;

/// What identifies an entry of the list while the feeds come and go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// A display, by the number `avlt edid list --remembered` gives it.
    Display(usize),
    /// An opened file, by the order it was opened in.
    File(u32),
}

/// Where an entry comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Live,
    Remembered,
    File,
}

/// One entry of the list.
#[derive(Debug, Clone)]
struct Item {
    key: Key,
    kind: Kind,
    summary: EdidSummary,
    /// The mode Windows runs a live display at, when it can be matched (see [`current`]).
    current: Option<DisplayMode>,
}

/// An opened `.bin` file.
struct FileItem {
    id: u32,
    path: PathBuf,
    summary: EdidSummary,
}

/// The panel `↑↓` and the wheel act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Section {
    #[default]
    List,
    Modes,
    Hex,
}

/// `d`: the entries the selected one can be compared with.
struct Pick {
    from: Key,
    from_name: String,
    others: Vec<(Key, String)>,
    list: ListState,
}

/// The EDID tab's state and jobs.
pub struct EdidScreen {
    list: ListState,
    /// The selected entry, kept while the feeds change the list.
    selected: Option<Key>,
    section: Section,
    show_hex: bool,
    modes_scroll: usize,
    hex_scroll: usize,
    /// Where the list, the mode rows and the hex lines were drawn, for the mouse.
    list_body: Rect,
    modes_body: Rect,
    hex_body: Rect,
    /// The `o` field while it is open.
    path: Option<TextInput>,
    pick: Option<Pick>,
    diff: Option<DiffView>,
    files: Vec<FileItem>,
    next_file: u32,
    /// Displays Windows remembers but are not attached (read once, again after `r`).
    remembered: Slot<Vec<EdidSummary>>,
    remembered_due: bool,
    remembered_job: Task<Vec<EdidSummary>>,
    export: Task<PathBuf>,
    open: Task<(PathBuf, EdidSummary)>,
    /// The displays the palette lists (updated from the feeds on every event).
    known: Vec<Entry>,
}

impl Default for EdidScreen {
    fn default() -> Self {
        EdidScreen {
            list: ListState::default(),
            selected: None,
            section: Section::List,
            show_hex: true,
            modes_scroll: 0,
            hex_scroll: 0,
            list_body: Rect::default(),
            modes_body: Rect::default(),
            hex_body: Rect::default(),
            path: None,
            pick: None,
            diff: None,
            files: Vec::new(),
            next_file: 1,
            remembered: Slot::Loading,
            remembered_due: true,
            remembered_job: Task::default(),
            export: Task::default(),
            open: Task::default(),
            known: Vec::new(),
        }
    }
}

impl Screen for EdidScreen {
    fn palette_entries(&self) -> Vec<Entry> {
        let mut out = self.known.clone();
        out.push(Entry {
            group: "edid",
            title: "Export EDID".into(),
            detail: "Save the selected display's EDID as .bin (tab 7)".into(),
            target: Target::Action(Action::ExportEdid),
        });
        out
    }

    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        &[
            ("↑↓", "display"),
            ("Tab", "section"),
            ("d", "compare"),
            ("e", "export .bin"),
            ("o", "open .bin"),
            ("h", "hex"),
            ("c", "copy report"),
        ]
    }

    /// The path field and the compare boxes take every key.
    fn text_focus(&self) -> bool {
        self.path.is_some() || self.pick.is_some() || self.diff.is_some()
    }

    /// An export writes a file.
    fn busy(&self) -> bool {
        self.export.is_running()
    }
}

/// A notice in `level`.
fn notice(text: impl Into<String>, level: Level) -> Notice {
    Notice {
        text: text.into(),
        level: Some(level),
    }
}

/// The mode Windows runs display `e` at: the display of `feeds.displays` with the same
/// number and the same name. Anything else (numbers or names that differ) is not a
/// match: then no mode is marked active.
fn current(feeds: &Feeds, e: &EdidSummary) -> Option<DisplayMode> {
    let list = feeds.displays.ready()?;
    let d = list
        .iter()
        .find(|d| usize::try_from(d.index).is_ok_and(|i| i == e.index))?;
    d.name
        .trim()
        .eq_ignore_ascii_case(e.name.trim())
        .then_some(d.current)
        .flatten()
}

/// The path typed or dropped into `o`: surrounding whitespace and quotes removed
/// (Windows Terminal pastes a dropped file as `"C:\…\x.bin"`).
pub fn clean_path(raw: &str) -> &str {
    raw.trim().trim_matches(['"', '\'']).trim()
}

/// Reads a `.bin` file (on the runner); anything up to [`MAX_FILE`] bytes but empty
/// opens, broken or not.
fn open_file(path: &Path) -> Result<EdidSummary> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_FILE) {
        return Err(Error::Other(format!(
            "Not an EDID: {} is larger than {MAX_FILE} bytes",
            path.display()
        )));
    }
    let resolved = edid_source::resolve_file(path).map_err(|e| match e {
        Error::InvalidInput(m) => Error::Other(m),
        e => e,
    })?;
    // A broken header still opens: CHECKS and the hex show what is wrong with it.
    if resolved.edid.raw.is_empty() {
        return Err(Error::Other(format!("Empty file: {}", resolved.name)));
    }
    let findings = check(&resolved.edid);
    Ok(EdidSummary {
        index: 0,
        name: format!("file: {}", resolved.name),
        active: false,
        resolved,
        findings,
    })
}

/// `✓ no warnings`, `⚠ 2 warnings`, `✗ 1 error` and its level.
fn findings_summary(e: &EdidSummary) -> (String, Level) {
    let count = |s| e.findings.iter().filter(|f| f.severity == s).count();
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    match (count(Severity::Error), count(Severity::Warn)) {
        (0, 0) => ("✓ no warnings".into(), Level::Good),
        (0, w) => (format!("⚠ {}", plural(w, "warning")), Level::Warn),
        (e, _) => (format!("✗ {}", plural(e, "error")), Level::Bad),
    }
}

impl EdidScreen {
    /// The list: live displays, the remembered ones, then the opened files.
    fn items(&self, feeds: &Feeds) -> Vec<Item> {
        let live = feeds.edid.ready().map_or(&[][..], Vec::as_slice);
        let mut out: Vec<Item> = live
            .iter()
            .map(|e| Item {
                key: Key::Display(e.index),
                kind: if e.active {
                    Kind::Live
                } else {
                    Kind::Remembered
                },
                summary: e.clone(),
                current: current(feeds, e),
            })
            .collect();
        if let Some(rem) = self.remembered.ready() {
            for e in rem {
                if out.iter().any(|i| i.key == Key::Display(e.index)) {
                    continue;
                }
                out.push(Item {
                    key: Key::Display(e.index),
                    kind: Kind::Remembered,
                    summary: e.clone(),
                    current: None,
                });
            }
        }
        out.extend(self.files.iter().map(|f| Item {
            key: Key::File(f.id),
            kind: Kind::File,
            summary: f.summary.clone(),
            current: None,
        }));
        out
    }

    /// Keeps the selection on the same entry while the list changes; when it is gone, on
    /// the same row. With no entries the key is kept for when they come back.
    fn sync(&mut self, items: &[Item]) {
        if items.is_empty() {
            return;
        }
        let pos = self
            .selected
            .and_then(|k| items.iter().position(|i| i.key == k));
        match pos {
            Some(p) => self.list.select(Some(p)),
            None => self.list.clamp(items.len()),
        }
        let key = self
            .list
            .selected()
            .and_then(|i| items.get(i))
            .map(|i| i.key);
        if key != self.selected {
            self.modes_scroll = 0;
            self.hex_scroll = 0;
        }
        self.selected = key;
    }

    /// The selected entry.
    fn selected_item(&mut self, feeds: &Feeds) -> Option<Item> {
        let items = self.items(feeds);
        self.sync(&items);
        let i = self.list.selected()?;
        items.into_iter().nth(i)
    }

    /// The selected entry's key.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn selected_key(&self) -> Option<Key> {
        self.selected
    }

    /// The text of the open `o` field.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn path_input(&self) -> Option<&str> {
        self.path.as_ref().map(TextInput::value)
    }

    /// The remembered displays are being read.
    #[cfg_attr(any(not(test), windows), allow(dead_code))]
    pub fn reading_remembered(&self) -> bool {
        self.remembered_job.is_running()
    }

    /// Palette: display `index` selected (once it is in the list).
    pub fn select_display(&mut self, index: usize) {
        self.selected = Some(Key::Display(index));
        self.list.select(None);
        self.section = Section::List;
    }

    /// Palette: the tab in `view`. Open boxes close first.
    pub fn open(&mut self, view: EdidView, feeds: &Feeds, cx: &mut Cx) {
        self.leave();
        self.section = Section::List;
        if view == EdidView::Compare {
            let items = self.items(feeds);
            self.sync(&items);
            self.open_pick(&items, cx);
        }
    }

    /// Takes the displays the palette lists from the feeds and the remembered list.
    pub fn follow(&mut self, feeds: &Feeds) {
        self.known = self
            .items(feeds)
            .into_iter()
            .filter_map(|i| {
                let Key::Display(index) = i.key else {
                    return None;
                };
                let detail = match (i.kind, i.current) {
                    (Kind::Remembered, _) => "EDID · not connected".to_string(),
                    (_, Some(m)) => format!(
                        "EDID · display {index} · {}×{} @ {}",
                        m.width, m.height, m.refresh_hz
                    ),
                    _ => format!("EDID · display {index}"),
                };
                Some(Entry {
                    group: "edid",
                    title: i.summary.name.clone(),
                    detail,
                    target: Target::Display(index),
                })
            })
            .collect();
    }

    /// Leaving the tab: the field and the boxes close.
    pub fn leave(&mut self) {
        self.path = None;
        self.pick = None;
        self.diff = None;
    }

    /// While the tab is visible: reads the remembered displays, once (again after `r`).
    pub fn on_tick(&mut self, runner: &Runner) {
        if !self.remembered_due || self.remembered_job.is_running() {
            return;
        }
        self.remembered_due = false;
        self.remembered_job.start(run(runner, |_| {
            let devices = edid_source::entries(true)?
                .into_iter()
                .map(|e| e.device)
                .filter(|d| !d.active)
                .collect();
            Ok(edid_summaries(devices))
        }));
    }

    /// `r`: the remembered displays are read again at the next tick.
    pub fn refresh(&mut self) {
        self.remembered_due = true;
    }

    /// Applies what the jobs posted; returns the notice of a job that just finished.
    pub fn poll(&mut self) -> Option<Notice> {
        if let Some(r) = finished(&mut self.remembered_job) {
            self.remembered = Slot::from_result(r);
        }
        let mut out = None;
        if let Some(r) = finished(&mut self.export) {
            out = Some(match r {
                Ok(p) => notice(format!("Saved {}", p.display()), Level::Good),
                Err(e) => notice(format!("Export failed: {e}"), Level::Bad),
            });
        }
        if let Some(r) = finished(&mut self.open) {
            out = Some(match r {
                Ok((path, summary)) => {
                    let text = format!("Opened {}", summary.resolved.name);
                    self.add_file(path, summary);
                    notice(text, Level::Good)
                }
                Err(e) => notice(e, Level::Bad),
            });
        }
        out
    }

    /// Adds an opened file and selects it; the same path again replaces its entry.
    fn add_file(&mut self, path: PathBuf, summary: EdidSummary) {
        let id = match self.files.iter_mut().find(|f| f.path == path) {
            Some(f) => {
                f.summary = summary;
                f.id
            }
            None => {
                let id = self.next_file;
                self.next_file += 1;
                self.files.push(FileItem { id, path, summary });
                id
            }
        };
        self.selected = Some(Key::File(id));
        self.list.select(None);
        self.section = Section::List;
    }

    pub fn handle(&mut self, key: KeyEvent, feeds: &Feeds, cx: &mut Cx) {
        if self.path.is_some() {
            return self.path_key(key, cx);
        }
        if let Some(view) = &mut self.diff {
            if view.handle(key) {
                self.diff = None;
            }
            return;
        }
        if self.pick.is_some() {
            return self.pick_key(key, feeds, cx);
        }
        let items = self.items(feeds);
        self.sync(&items);
        let len = items.len();
        match key.code {
            KeyCode::Tab => self.section = self.next_section(true),
            KeyCode::BackTab => self.section = self.next_section(false),
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown => {
                let page = match self.section {
                    Section::List => usize::from(self.list_body.height / ITEM_H),
                    Section::Modes => usize::from(self.modes_body.height),
                    Section::Hex => usize::from(self.hex_body.height),
                };
                let page = isize::try_from(page.max(1)).unwrap_or(1);
                let delta = match key.code {
                    KeyCode::Up => -1,
                    KeyCode::Down => 1,
                    KeyCode::PageUp => -page,
                    _ => page,
                };
                self.move_in_section(delta, len);
            }
            KeyCode::Home if self.section == Section::List => self.list.select_home(len),
            KeyCode::End if self.section == Section::List => self.list.select_end(len),
            KeyCode::Char('h') => {
                self.show_hex = !self.show_hex;
                if !self.show_hex && self.section == Section::Hex {
                    self.section = Section::List;
                }
            }
            KeyCode::Char('o') => self.path = Some(TextInput::default()),
            KeyCode::Char('e') => return self.export_selected(feeds, cx),
            KeyCode::Char('d') => return self.open_pick(&items, cx),
            KeyCode::Char('c') => {
                if let Some(i) = self.list.selected().and_then(|i| items.get(i)) {
                    let text = report::report_text(
                        &i.summary.name,
                        &i.summary.resolved.edid,
                        &i.summary.findings,
                        i.current,
                    );
                    cx.effects.push(Effect::Copy(text));
                }
            }
            _ => {}
        }
        if self.section == Section::List && len > 0 {
            self.selected = self
                .list
                .selected()
                .and_then(|i| items.get(i))
                .map(|i| i.key);
            self.sync(&items);
        }
    }

    /// The next (or previous) section; the hex only while it is shown.
    fn next_section(&self, forward: bool) -> Section {
        let order: &[Section] = if self.show_hex {
            &[Section::List, Section::Modes, Section::Hex]
        } else {
            &[Section::List, Section::Modes]
        };
        let n = order.len();
        let at = order.iter().position(|&s| s == self.section).unwrap_or(0);
        order[if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        }]
    }

    /// `↑↓` / wheel: moves the selection or scrolls the modes or the hex (the drawing
    /// keeps the scroll within the rows).
    fn move_in_section(&mut self, delta: isize, len: usize) {
        match self.section {
            Section::List if len > 0 => self.list.move_by(delta, len),
            Section::List => {}
            Section::Modes => self.modes_scroll = self.modes_scroll.saturating_add_signed(delta),
            Section::Hex => self.hex_scroll = self.hex_scroll.saturating_add_signed(delta),
        }
    }

    /// A key in the `o` field.
    fn path_key(&mut self, key: KeyEvent, cx: &mut Cx) {
        let Some(input) = &mut self.path else {
            return;
        };
        match input.handle(key) {
            InputOutcome::Cancel => self.path = None,
            InputOutcome::Submit => {
                let path = PathBuf::from(clean_path(input.value()));
                self.path = None;
                if path.as_os_str().is_empty() {
                    return;
                }
                if self.open.is_running() {
                    cx.notice = Some(notice("A file is still being read", Level::Warn));
                    return;
                }
                self.open
                    .start(run(cx.runner, move |_| open_file(&path).map(|s| (path, s))));
            }
            InputOutcome::Changed | InputOutcome::Ignored => {}
        }
    }

    /// `e` (and the palette's "Export EDID"): writes the selected EDID as `.bin` into
    /// `edid dump`'s folder, never overwriting.
    pub fn export_selected(&mut self, feeds: &Feeds, cx: &mut Cx) {
        if self.export.is_running() {
            cx.notice = Some(notice("An export is still running", Level::Warn));
            return;
        }
        let Some(item) = self.selected_item(feeds) else {
            cx.notice = Some(notice("No EDID to export", Level::Warn));
            return;
        };
        let target = item.summary.resolved;
        self.export.start(run(cx.runner, move |_| {
            let dir = crate::cli::edid::dump_dir()?;
            std::fs::create_dir_all(&dir)?;
            let (written, _) = edid_source::dump_all(std::slice::from_ref(&target), &dir);
            match written.into_iter().next() {
                Some(DumpOut { path: Some(p), .. }) => Ok(p),
                Some(DumpOut { error: Some(e), .. }) => Err(Error::Other(e)),
                _ => Err(Error::Other("nothing was written".into())),
            }
        }));
    }

    /// `d`: the list of entries to compare the selected one with.
    fn open_pick(&mut self, items: &[Item], cx: &mut Cx) {
        let Some(sel) = self.list.selected().and_then(|i| items.get(i)) else {
            cx.notice = Some(notice("No EDID to compare", Level::Warn));
            return;
        };
        let others: Vec<(Key, String)> = items
            .iter()
            .filter(|i| i.key != sel.key)
            .map(|i| (i.key, i.summary.name.clone()))
            .collect();
        if others.is_empty() {
            cx.notice = Some(notice(
                "Nothing to compare with: o opens a .bin file",
                Level::Warn,
            ));
            return;
        }
        let mut list = ListState::default();
        list.select(Some(0));
        self.pick = Some(Pick {
            from: sel.key,
            from_name: sel.summary.name.clone(),
            others,
            list,
        });
    }

    /// A key in the compare list: `Enter` opens the comparison.
    fn pick_key(&mut self, key: KeyEvent, feeds: &Feeds, cx: &mut Cx) {
        let Some(pick) = &mut self.pick else {
            return;
        };
        let len = pick.others.len();
        match key.code {
            KeyCode::Esc => self.pick = None,
            KeyCode::Up => pick.list.select_prev(len),
            KeyCode::Down => pick.list.select_next(len),
            KeyCode::Home => pick.list.select_home(len),
            KeyCode::End => pick.list.select_end(len),
            KeyCode::Enter => {
                let from = pick.from;
                let to = pick
                    .list
                    .selected()
                    .and_then(|i| pick.others.get(i))
                    .map(|o| o.0);
                self.pick = None;
                let items = self.items(feeds);
                let find = |k: Option<Key>| items.iter().find(|i| Some(i.key) == k);
                match (find(Some(from)), find(to)) {
                    (Some(a), Some(b)) => {
                        self.diff = Some(DiffView::new(
                            &a.summary.name,
                            &a.summary.resolved.edid,
                            &b.summary.name,
                            &b.summary.resolved.edid,
                        ));
                    }
                    _ => {
                        cx.notice = Some(notice("That display is gone", Level::Warn));
                    }
                }
            }
            _ => {}
        }
    }

    /// A click selects the display under it; the wheel moves the selection, or scrolls
    /// the modes, the hex or the comparison under the pointer.
    pub fn on_mouse(&mut self, m: MouseEvent, feeds: &Feeds) {
        let delta = match m.kind {
            MouseEventKind::ScrollDown => WHEEL_ROWS,
            MouseEventKind::ScrollUp => -WHEEL_ROWS,
            MouseEventKind::Down(MouseButton::Left) => 0,
            _ => return,
        };
        if let Some(view) = &mut self.diff {
            view.scroll_by(delta);
            return;
        }
        if self.path.is_some() || self.pick.is_some() {
            return;
        }
        let items = self.items(feeds);
        self.sync(&items);
        let at = Position::new(m.column, m.row);
        let section = if self.list_body.contains(at) {
            Section::List
        } else if self.modes_body.contains(at) {
            Section::Modes
        } else if self.hex_body.contains(at) {
            Section::Hex
        } else {
            return;
        };
        if delta == 0 {
            if section == Section::List {
                let row = usize::from((m.row - self.list_body.y) / ITEM_H);
                let i = self.list.offset() + row;
                if i < items.len() {
                    self.list.select(Some(i));
                }
            }
            self.section = section;
        } else {
            // The wheel scrolls three rows; the list moves one display at a time.
            let step = if section == Section::List {
                delta.signum()
            } else {
                delta
            };
            let keep = self.section;
            self.section = section;
            self.move_in_section(step, items.len());
            self.section = keep;
        }
        self.selected = self
            .list
            .selected()
            .and_then(|i| items.get(i))
            .map(|i| i.key);
        self.sync(&items);
    }
}

#[cfg(test)]
mod tests;
