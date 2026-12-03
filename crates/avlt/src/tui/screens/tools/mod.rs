//! Tab 8: the tools, in a side list grouped as Calc (the 14 calculators), Media, NDI
//! and Utilities, and the chosen tool beside it.
//!
//! A calculator is a form (left) and its result (right; below the form under
//! [`FULL_COLS`]), recalculated on every change ([`calc`]). Media is a form, a job queue
//! and the result ([`media`]). The utilities (Backup, Search, Weather, Timer) are a form
//! and its result ([`util`]). The NDI entry leads to Video → NDI Launch, where the NDI
//! tools live.
//!
//! Focus: the list, the tool's form, or Media's queue / Search's results. `Enter` (or
//! `→`) on the list edits the form; `Tab` focuses Media's queue or Search's results;
//! `Esc` goes back. While the form has the focus it takes every key but `Esc` (global
//! keys type into its fields), and `PgUp`/`PgDn` still scroll the result. A running
//! timer locks its form: `Space` and `x` are the timer's, from the list too.

pub mod calc;
pub mod media;
pub mod util;

use std::time::Instant;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use self::calc::{CalcKind, CalcPane};
use self::media::{MediaClick, MediaPane};
use self::util::Utils;
use super::{b, dim_line, focused, s};
use crate::jobs::Runner;
use crate::tui::app::{Cx, Effect, Notice, Tab};
use crate::tui::palette::{Entry, Target};
use crate::tui::screen::Screen;
use crate::tui::theme::{AMBER, CYAN, DIM, FG, FULL_COLS, MAGENTA, SEL};
use crate::tui::widgets::{FormOutcome, panel};

/// Everything the Tools tab offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Calc(CalcKind),
    Media,
    Ndi,
    Backup,
    Search,
    Weather,
    Timer,
}

/// The groups of the side list, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolGroup {
    Calc,
    Media,
    Ndi,
    Utilities,
}

impl ToolGroup {
    pub fn title(self) -> &'static str {
        match self {
            ToolGroup::Calc => "Calc",
            ToolGroup::Media => "Media",
            ToolGroup::Ndi => "NDI",
            ToolGroup::Utilities => "Utilities",
        }
    }
}

impl Tool {
    /// The side list, in order.
    pub const ALL: [Tool; 20] = [
        Tool::Calc(CalcKind::Subnet),
        Tool::Calc(CalcKind::Screen),
        Tool::Calc(CalcKind::Ledwall),
        Tool::Calc(CalcKind::Bitrate),
        Tool::Calc(CalcKind::Avoip),
        Tool::Calc(CalcKind::Projector),
        Tool::Calc(CalcKind::Pixelpitch),
        Tool::Calc(CalcKind::Brightness),
        Tool::Calc(CalcKind::Viewangle),
        Tool::Calc(CalcKind::Camera),
        Tool::Calc(CalcKind::Audiobw),
        Tool::Calc(CalcKind::Speaker),
        Tool::Calc(CalcKind::Cable),
        Tool::Calc(CalcKind::Dsp),
        Tool::Media,
        Tool::Ndi,
        Tool::Backup,
        Tool::Search,
        Tool::Weather,
        Tool::Timer,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tool::Calc(k) => k.title(),
            Tool::Media => "Media jobs",
            Tool::Ndi => "NDI tools",
            Tool::Backup => "Backup",
            Tool::Search => "Search",
            Tool::Weather => "Weather",
            Tool::Timer => "Timer",
        }
    }

    pub fn group(self) -> ToolGroup {
        match self {
            Tool::Calc(_) => ToolGroup::Calc,
            Tool::Media => ToolGroup::Media,
            Tool::Ndi => ToolGroup::Ndi,
            Tool::Backup | Tool::Search | Tool::Weather | Tool::Timer => ToolGroup::Utilities,
        }
    }
}

/// What has the focus.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ToolsFocus {
    #[default]
    List,
    /// The calculator's (or Media's) form.
    Form,
    /// Media's job queue.
    Queue,
    /// Search's results.
    Results,
}

impl Tool {
    /// A utility (a form and its result in [`util`]).
    pub fn is_util(self) -> bool {
        matches!(
            self,
            Tool::Backup | Tool::Search | Tool::Weather | Tool::Timer
        )
    }
}

/// The Tools tab's state: the side list and a calculator per kind (each keeps its
/// values while another one is shown).
pub struct ToolsScreen {
    /// The tools the settings show, in [`Tool::ALL`] order.
    visible: Vec<Tool>,
    /// Index into `visible`.
    sel: usize,
    focus: ToolsFocus,
    calcs: Vec<CalcPane>,
    media: MediaPane,
    utils: Utils,
    /// The first line of the side list shown.
    list_offset: usize,
    /// Where the side list was drawn, and the tool of each visible row.
    list_area: Rect,
    list_rows: Vec<(Rect, usize)>,
    /// Where the tool was drawn (for clicks on the form).
    body_area: Rect,
}

impl Default for ToolsScreen {
    fn default() -> Self {
        ToolsScreen {
            visible: Tool::ALL.to_vec(),
            sel: 0,
            focus: ToolsFocus::List,
            calcs: CalcKind::ALL.into_iter().map(CalcPane::new).collect(),
            media: MediaPane::default(),
            utils: Utils::default(),
            list_offset: 0,
            list_area: Rect::default(),
            list_rows: Vec::new(),
            body_area: Rect::default(),
        }
    }
}

const LIST_KEYS: &[(&str, &str)] = &[
    ("↑↓", "tool"),
    ("Enter", "edit"),
    ("c", "copy result"),
    ("PgUp/PgDn", "scroll"),
];
const FORM_KEYS: &[(&str, &str)] = &[
    ("Esc", "list"),
    ("Tab ↑↓", "field"),
    ("←→", "choice"),
    ("Space", "toggle"),
    ("PgUp/PgDn", "scroll"),
];
const NDI_KEYS: &[(&str, &str)] = &[("↑↓", "tool"), ("Enter", "open Video → NDI")];
const UTIL_LIST_KEYS: &[(&str, &str)] = &[("↑↓", "tool"), ("Enter", "edit")];
const UTIL_FORM_KEYS: &[(&str, &str)] = &[
    ("Enter", "run"),
    ("Esc", "list"),
    ("Tab ↑↓", "field"),
    ("PgUp/PgDn", "scroll"),
];
const SEARCH_LIST_KEYS: &[(&str, &str)] = &[("↑↓", "tool"), ("Enter", "edit"), ("Tab", "results")];
const SEARCH_RESULTS_KEYS: &[(&str, &str)] = &[
    ("↑↓", "result"),
    ("Enter", "open"),
    ("c", "copy path"),
    ("Tab", "form"),
    ("Esc", "list"),
];
const WEATHER_FORM_KEYS: &[(&str, &str)] = &[
    ("Enter", "fetch"),
    ("Esc", "list"),
    ("Tab ↑↓", "field"),
    ("←→", "format"),
    ("PgUp/PgDn", "scroll"),
];
const TIMER_FORM_KEYS: &[(&str, &str)] =
    &[("Enter", "start"), ("Esc", "list"), ("Tab ↑↓", "field")];
const TIMER_RUN_KEYS: &[(&str, &str)] = &[("Space", "pause"), ("x", "stop"), ("Esc", "list")];
const TIMER_DONE_KEYS: &[(&str, &str)] = &[("Enter", "restart"), ("x", "clear"), ("Esc", "list")];
const MEDIA_LIST_KEYS: &[(&str, &str)] = &[("↑↓", "tool"), ("Enter", "edit"), ("Tab", "queue")];
const MEDIA_FORM_KEYS: &[(&str, &str)] = &[
    ("Enter", "run"),
    ("Esc", "list"),
    ("Tab ↑↓", "field"),
    ("←→", "choice"),
    ("PgUp/PgDn", "scroll"),
];
const MEDIA_QUEUE_KEYS: &[(&str, &str)] = &[
    ("↑↓", "job"),
    ("x", "cancel"),
    ("c", "clear ended"),
    ("Enter", "form"),
    ("Esc", "list"),
    ("PgUp/PgDn", "scroll"),
];

impl Screen for ToolsScreen {
    /// Every tool but the NDI entry (the NDI apps have their own entries, from Video).
    /// Settings-hidden tools are dropped by the app's palette filter.
    fn palette_entries(&self) -> Vec<Entry> {
        Tool::ALL
            .into_iter()
            .filter(|&t| t != Tool::Ndi)
            .map(|tool| {
                let (group, detail) = match tool {
                    Tool::Calc(k) => (
                        "calc",
                        format!("Calculator · avlt calc {} (tab 8)", k.cli_name()),
                    ),
                    Tool::Media => (
                        "media",
                        "Convert, normalize, trim, extract, probe (tab 8)".into(),
                    ),
                    _ => ("util", "Utility (tab 8)".into()),
                };
                Entry {
                    group,
                    title: tool.title().into(),
                    detail,
                    target: Target::Tool(tool),
                }
            })
            .collect()
    }

    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        if self.visible.is_empty() {
            return &[];
        }
        match (self.focus, self.tool()) {
            (ToolsFocus::Form, Tool::Calc(_)) => FORM_KEYS,
            (_, Tool::Calc(_)) => LIST_KEYS,
            (ToolsFocus::Form, Tool::Media) => MEDIA_FORM_KEYS,
            (ToolsFocus::Queue, Tool::Media) => MEDIA_QUEUE_KEYS,
            (_, Tool::Media) => MEDIA_LIST_KEYS,
            (_, Tool::Ndi) => NDI_KEYS,
            (_, Tool::Timer) if !self.utils.timer.editable() => {
                if self.utils.timer.finished() {
                    TIMER_DONE_KEYS
                } else {
                    TIMER_RUN_KEYS
                }
            }
            (ToolsFocus::Form, Tool::Timer) => TIMER_FORM_KEYS,
            (ToolsFocus::Form, Tool::Weather) => WEATHER_FORM_KEYS,
            (ToolsFocus::Results, Tool::Search) => SEARCH_RESULTS_KEYS,
            (ToolsFocus::List, Tool::Search) => SEARCH_LIST_KEYS,
            (ToolsFocus::Form, _) => UTIL_FORM_KEYS,
            _ => UTIL_LIST_KEYS,
        }
    }

    /// The form takes every key while it has the focus.
    fn text_focus(&self) -> bool {
        self.focus == ToolsFocus::Form
            && !self.visible.is_empty()
            && match self.tool() {
                Tool::Media => self.media.form().text_focus(),
                t if t.is_util() => self.utils.text_focus(t),
                _ => self.calc().is_some_and(|c| c.form.text_focus()),
            }
    }

    /// Media jobs wait or run, a backup copies, or the timer runs (or is paused).
    fn busy(&self) -> bool {
        self.media.busy() || self.utils.busy()
    }
}

impl ToolsScreen {
    /// The tool selected in the list (with none shown, the first of [`Tool::ALL`]).
    pub fn tool(&self) -> Tool {
        self.visible.get(self.sel).copied().unwrap_or(Tool::ALL[0])
    }

    /// Shows only `tools` (the settings' subset of [`Tool::ALL`], in order). The selected
    /// tool stays when it is still shown; else the first shown is selected.
    pub fn set_visible(&mut self, tools: Vec<Tool>) {
        let current = self.visible.get(self.sel).copied();
        self.visible = tools;
        match current.and_then(|c| self.visible.iter().position(|&t| t == c)) {
            Some(i) => self.sel = i,
            None => {
                self.sel = 0;
                self.focus = ToolsFocus::List;
            }
        }
        self.list_offset = 0;
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn focus(&self) -> ToolsFocus {
        self.focus
    }

    /// The calculator shown, if the tool is one.
    pub fn calc(&self) -> Option<&CalcPane> {
        match self.tool() {
            Tool::Calc(k) => self.calcs.iter().find(|c| c.kind == k),
            _ => None,
        }
    }

    fn calc_mut(&mut self) -> Option<&mut CalcPane> {
        match self.tool() {
            Tool::Calc(k) => self.calcs.iter_mut().find(|c| c.kind == k),
            _ => None,
        }
    }

    /// The Media tool.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn media(&self) -> &MediaPane {
        &self.media
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn media_mut(&mut self) -> &mut MediaPane {
        &mut self.media
    }

    /// The utilities.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn utils(&self) -> &Utils {
        &self.utils
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn utils_mut(&mut self) -> &mut Utils {
        &mut self.utils
    }

    /// Brings Media's and the utilities' jobs in (and starts the next Media job); the
    /// notice of one that ended.
    pub fn poll(&mut self, runner: &Runner) -> Option<Notice> {
        let media = self.media.poll(runner);
        self.utils.poll().or(media)
    }

    /// The app's tick, whatever tab is shown: the timer counts down.
    pub fn on_tick(&mut self, now: Instant, runner: &Runner) -> Option<Notice> {
        self.utils.on_tick(now, runner)
    }

    /// The calculator of `kind` (tests).
    #[cfg(test)]
    pub(crate) fn calc_of(&mut self, kind: CalcKind) -> &mut CalcPane {
        let i = CalcKind::ALL.iter().position(|&k| k == kind).unwrap_or(0);
        &mut self.calcs[i]
    }

    /// Shows `tool` (the palette, other screens). Every tool but NDI opens with its
    /// form focused, ready to type; NDI with the list focused.
    pub fn open(&mut self, tool: Tool) {
        let Some(i) = self.visible.iter().position(|&t| t == tool) else {
            return;
        };
        self.sel = i;
        self.focus = match tool {
            Tool::Ndi => ToolsFocus::List,
            _ => ToolsFocus::Form,
        };
    }

    /// Moves the list's selection by `delta`, stopping at the ends.
    fn select_by(&mut self, delta: isize) {
        let last = self.visible.len().saturating_sub(1);
        self.sel = self.sel.saturating_add_signed(delta).min(last);
    }

    /// A key; the tab to go to (the NDI entry leads to Video → NDI Launch).
    pub fn handle(&mut self, key: KeyEvent, cx: &mut Cx) -> Option<Tab> {
        if self.visible.is_empty() {
            return None;
        }
        let tool = self.tool();
        if tool == Tool::Timer && self.utils.timer.control_key(key, cx) {
            return None;
        }
        if self.focus != ToolsFocus::List {
            if tool == Tool::Media {
                self.media_key(key, cx);
                return None;
            }
            if tool.is_util() {
                self.utils.handle(tool, key, &mut self.focus, cx);
                return None;
            }
        }
        if self.focus == ToolsFocus::Form {
            if let Some(c) = self.calc_mut() {
                if c.form_key(key) != FormOutcome::Ignored {
                    return None;
                }
                match key.code {
                    KeyCode::Esc => self.focus = ToolsFocus::List,
                    KeyCode::PageUp | KeyCode::PageDown => {
                        c.scroll_key(key);
                    }
                    _ => {}
                }
                return None;
            }
            self.focus = ToolsFocus::List;
        }
        let is_calc = self.calc().is_some();
        match key.code {
            KeyCode::Up => self.select_by(-1),
            KeyCode::Down => self.select_by(1),
            KeyCode::Home => self.sel = 0,
            KeyCode::End => self.sel = self.visible.len() - 1,
            KeyCode::Enter | KeyCode::Right | KeyCode::Tab if is_calc => {
                self.focus = ToolsFocus::Form;
            }
            KeyCode::Enter | KeyCode::Right if self.tool() == Tool::Media => {
                self.focus = ToolsFocus::Form;
            }
            KeyCode::Tab if self.tool() == Tool::Media => self.focus = ToolsFocus::Queue,
            KeyCode::Enter | KeyCode::Right if self.tool() == Tool::Ndi => return Some(Tab::Video),
            KeyCode::Enter | KeyCode::Right if self.tool().is_util() => {
                self.focus = ToolsFocus::Form;
            }
            KeyCode::Tab if self.tool() == Tool::Search => {
                self.focus = if self.utils.search.hits().is_empty() {
                    ToolsFocus::Form
                } else {
                    ToolsFocus::Results
                };
            }
            KeyCode::PageUp | KeyCode::PageDown => {
                if let Some(c) = self.calc_mut() {
                    c.scroll_key(key);
                }
            }
            KeyCode::Char('c') => self.copy(cx),
            _ => {}
        }
        None
    }

    /// A key for Media's form or queue.
    fn media_key(&mut self, key: KeyEvent, cx: &mut Cx) {
        if self.focus == ToolsFocus::Form {
            if self.media.form_key(key, cx) != FormOutcome::Ignored {
                return;
            }
            match key.code {
                KeyCode::Esc => self.focus = ToolsFocus::List,
                KeyCode::PageUp | KeyCode::PageDown => {
                    self.media.scroll_key(key);
                }
                _ => {}
            }
            return;
        }
        if self.media.queue_key(key, cx) {
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Left => self.focus = ToolsFocus::List,
            KeyCode::Enter | KeyCode::Tab | KeyCode::Char('e') => self.focus = ToolsFocus::Form,
            _ => {}
        }
    }

    /// `c`: the result as text; while the input has an error, a notice says so.
    fn copy(&self, cx: &mut Cx) {
        let Some(c) = self.calc() else {
            return;
        };
        match c.copy_text() {
            Some(text) => cx.effects.push(Effect::Copy(text)),
            None => {
                cx.notice = Some(Notice {
                    text: "Nothing to copy: fix the input first".to_string(),
                    level: None,
                });
            }
        }
    }

    /// A click on a list row selects it (and focuses the list); a click on the form
    /// focuses it and the field. The wheel moves the list, or scrolls the result. A
    /// click on the NDI entry (its row or its panel) asks for Video, as `Enter`.
    pub fn on_mouse(&mut self, m: MouseEvent) -> Option<Tab> {
        if self.visible.is_empty() {
            return None;
        }
        let at = Position::new(m.column, m.row);
        let click = m.kind == MouseEventKind::Down(MouseButton::Left);
        if self.list_area.contains(at) {
            match m.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    if let Some(&(_, i)) = self.list_rows.iter().find(|(r, _)| r.contains(at)) {
                        self.sel = i;
                        self.focus = ToolsFocus::List;
                        if self.tool() == Tool::Ndi {
                            return Some(Tab::Video);
                        }
                    }
                }
                MouseEventKind::ScrollDown => self.select_by(1),
                MouseEventKind::ScrollUp => self.select_by(-1),
                _ => {}
            }
            return None;
        }
        if !self.body_area.contains(at) {
            return None;
        }
        if self.tool() == Tool::Ndi {
            return click.then_some(Tab::Video);
        }
        if self.tool().is_util() {
            if let Some(focus) = self.utils.on_mouse(self.tool(), m) {
                self.focus = focus;
            }
            return None;
        }
        if self.tool() == Tool::Media {
            match self.media.on_mouse(m) {
                Some(MediaClick::Form) => self.focus = ToolsFocus::Form,
                Some(MediaClick::Queue) => self.focus = ToolsFocus::Queue,
                None => {}
            }
            return None;
        }
        if let Some(c) = self.calc_mut()
            && c.on_mouse(m)
            && click
        {
            self.focus = ToolsFocus::Form;
        }
        None
    }

    /// Draws the side list and the tool. From [`FULL_COLS`] the form and the result
    /// are side by side; below, the result goes under the form.
    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let wide = area.width >= FULL_COLS;
        let list_w = if wide { 24 } else { 22 };
        let [list, body] =
            Layout::horizontal([Constraint::Length(list_w), Constraint::Fill(1)]).areas(area);
        self.render_list(f, list);
        self.body_area = body;
        if self.visible.is_empty() {
            return render_empty(f, body);
        }
        let form_focus = self.focus == ToolsFocus::Form;
        let tool = self.tool();
        if tool == Tool::Media {
            let queue_focus = self.focus == ToolsFocus::Queue;
            return self.media.render(f, body, form_focus, queue_focus, !wide);
        }
        if tool.is_util() {
            return self.utils.render(tool, f, body, self.focus, !wide);
        }
        match self.calc_mut() {
            Some(c) => c.render(f, body, form_focus, !wide),
            None => render_ndi(f, body),
        }
    }

    fn render_list(&mut self, f: &mut Frame, area: Rect) {
        let blk = focused(panel("TOOLS", CYAN, None), self.focus == ToolsFocus::List);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.list_area = area;
        self.list_rows.clear();
        // One line per group title and per tool; `None` is a title.
        let mut lines: Vec<(Option<usize>, Line<'static>)> = Vec::new();
        let mut group = None;
        for (i, t) in self.visible.iter().enumerate() {
            if group != Some(t.group()) {
                group = Some(t.group());
                lines.push((
                    None,
                    Line::from(Span::styled(
                        t.group().title().to_uppercase(),
                        Style::new().fg(MAGENTA).bold(),
                    )),
                ));
            }
            let here = i == self.sel;
            let style = if here {
                Style::new().fg(FG).bg(SEL).bold()
            } else {
                Style::new().fg(DIM)
            };
            let marker = if here { "▸ " } else { "  " };
            let w = usize::from(inner.width.saturating_sub(2));
            lines.push((
                Some(i),
                Line::from(vec![
                    Span::styled(marker, Style::new().fg(CYAN)),
                    Span::styled(format!("{:<w$}", t.title()), style),
                ]),
            ));
        }
        let height = usize::from(inner.height);
        let sel_line = lines
            .iter()
            .position(|(i, _)| *i == Some(self.sel))
            .unwrap_or(0);
        // The group title of the first tool stays visible at the top.
        if sel_line < self.list_offset + 1 {
            self.list_offset = sel_line.saturating_sub(1);
        } else if height > 0 && sel_line >= self.list_offset + height {
            self.list_offset = sel_line + 1 - height;
        }
        self.list_offset = self
            .list_offset
            .min(lines.len().saturating_sub(height.max(1)));
        for (row, (tool, line)) in lines
            .into_iter()
            .skip(self.list_offset)
            .take(height)
            .enumerate()
        {
            let y = inner.y + u16::try_from(row).unwrap_or(0);
            let at = Rect::new(inner.x, y, inner.width, 1);
            if let Some(i) = tool {
                self.list_rows.push((at, i));
            }
            f.render_widget(Paragraph::new(line), at);
        }
    }
}

/// Every tool is switched off in the settings.
fn render_empty(f: &mut Frame, area: Rect) {
    let blk = panel("TOOLS", CYAN, None);
    let inner = blk.inner(area).inner(Margin::new(1, 0));
    f.render_widget(blk, area);
    f.render_widget(
        Paragraph::new(dim_line("No tools enabled — press , to choose")),
        inner,
    );
}

/// The NDI entry: the NDI tools are in the Video tab.
fn render_ndi(f: &mut Frame, area: Rect) {
    let blk = panel("NDI TOOLS", AMBER, Some("Enter open"));
    let inner = blk.inner(area).inner(Margin::new(1, 0));
    f.render_widget(blk, area);
    let lines = vec![
        Line::from(b("The NDI tools are in the Video tab.", FG)),
        Line::default(),
        dim_line("Check, Services, Access Manager and Launch, beside the displays."),
        Line::default(),
        Line::from(vec![s("Enter", CYAN), s(" opens Video → NDI Launch.", DIM)]),
    ];
    f.render_widget(Paragraph::new(lines), inner);
}
