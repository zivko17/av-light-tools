//! The command palette (`Ctrl+P` / `:`): fuzzy search over tabs, CLI commands and what the
//! screens offer (tools, panes, hosts, displays, actions). Every entry has a [`Target`];
//! the ones that change the system open their screen or dialog, never run directly.

use std::net::Ipv4Addr;

use clap::CommandFactory;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Margin, Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};

use avlt_platform::ndi::NdiApp;

use super::app::Tab;
use super::screens::edid::EdidView;
use super::screens::network::NetPane;
use super::screens::system::Report;
use super::screens::tools::Tool;
use super::screens::tools::calc::CalcKind;
use super::screens::video::VideoPane;
use super::theme::{AMBER, BG, BLUE, BORDER, CYAN, DIM, FAINT, FG, GREEN, MAGENTA, RAISED, SEL};
use super::widgets::{InputOutcome, ListState, TextInput};

/// Size of the palette box (less when the screen is smaller).
const SIZE: (u16, u16) = (84, 18);
/// How many executed entries "Recent" keeps.
const RECENT: usize = 5;
/// Width of the group and title columns.
const GROUP_W: usize = 9;
const TITLE_W: usize = 25;

/// Something a screen does from the palette. Nothing here changes system configuration
/// (an export writes a new file, a scan sends traffic): the actions that do open their
/// screen or dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Scan the subnet (opens tab 3).
    Scan,
    /// Close a process: opens tab 4 with the process table focused.
    Kill,
    /// The cleanup: opens tab 4 and analyzes what it would free.
    Cleanup,
    /// The system reports (info, USB, disks...) over tab 4.
    Reports,
    /// The live telemetry of tab 4, with nothing over it.
    Telemetry,
    /// Save the selected display's EDID as .bin (tab 7).
    ExportEdid,
    /// Network → IP config, where `F` flushes (nothing is flushed from the palette).
    FlushDns,
    /// Network → IP config with the adapter restart's dialog open.
    RestartAdapter,
    /// Tab 5 with the devices focused.
    AudioDevices,
    /// Tab 5 with the services focused (`Enter` asks before a restart).
    AudioServices,
    /// Tab 6 with the display-mode box open (a change asks first).
    DisplayMode,
    /// Video → NDI Launch with the app selected (`Enter` starts it).
    LaunchNdi(NdiApp),
}

/// Where an entry takes the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// The Settings screen (an overlay, not a tab).
    Settings,
    Tab(Tab),
    /// A tool of tab 8 (a calculator, Media, a utility): Tools with it shown.
    Tool(Tool),
    /// A pane of tab 2.
    Net(NetPane),
    /// A pane of tab 6.
    Video(VideoPane),
    /// A system report: tab 4 with the reports open on it.
    Report(Report),
    /// Tab 7 in a view.
    Edid(EdidView),
    /// A scanned host: Scan with it selected.
    Host(Ipv4Addr),
    /// A display by index: EDID with it selected.
    Display(usize),
    Action(Action),
}

/// One line of the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Short group name in the first column (`tab`, `calc`, `net`, `scan`...).
    pub group: &'static str,
    /// What the search matches.
    pub title: String,
    pub detail: String,
    pub target: Target,
}

/// Whether two entries are the same command for "Recent": by target, since a host's or
/// display's title and detail change as more is known about it; every other target can
/// be shared by several entries (a pane and its CLI commands, the `media` commands), so
/// those also compare titles.
fn same_entry(a: &Entry, b: &Entry) -> bool {
    a.target == b.target
        && (matches!(a.target, Target::Host(_) | Target::Display(_)) || a.title == b.title)
}

/// Scores how well `query` matches `text`, ignoring case; `None` unless every char of
/// `query` appears in `text` in order. Each matched char is worth 10, plus 15 when it
/// follows the previous match and 20 when it starts a word (start of text, or after a
/// space, `-` or `/`); every text char skipped before or between matches costs 1. The
/// best-scoring alignment wins. Also returns the matched char indices, for highlighting.
pub fn fuzzy_score(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let q: Vec<char> = query.chars().map(lower).collect();
    if q.is_empty() {
        return Some((0, Vec::new()));
    }
    let raw: Vec<char> = text.chars().collect();
    let t: Vec<char> = raw.iter().copied().map(lower).collect();
    let (n, m) = (q.len(), t.len());
    if n > m {
        return None;
    }
    let word_start = |j: usize| j == 0 || matches!(raw[j - 1], ' ' | '-' | '/');
    let gap = |skipped: usize| i32::try_from(skipped).unwrap_or(i32::MAX / 4);
    let bonus = |j: usize| 10 + if word_start(j) { 20 } else { 0 };

    // best[i][j]: the best score with q[..=i] matched and q[i] at t[j]; from[i][j]: where
    // q[i - 1] was then.
    let mut best = vec![vec![None::<i32>; m]; n];
    let mut from = vec![vec![0usize; m]; n];
    for j in 0..m {
        if t[j] == q[0] {
            best[0][j] = Some(bonus(j) - gap(j));
        }
    }
    for i in 1..n {
        for j in i..m {
            if t[j] != q[i] {
                continue;
            }
            let mut top: Option<(i32, usize)> = None;
            for (k, prev) in best[i - 1].iter().enumerate().take(j).skip(i - 1) {
                let Some(prev) = *prev else {
                    continue;
                };
                let contiguous = if k + 1 == j { 15 } else { 0 };
                let s = prev + bonus(j) + contiguous - gap(j - k - 1);
                if top.is_none_or(|(b, _)| s > b) {
                    top = Some((s, k));
                }
            }
            if let Some((s, k)) = top {
                best[i][j] = Some(s);
                from[i][j] = k;
            }
        }
    }
    let mut end: Option<(i32, usize)> = None;
    for (j, s) in best[n - 1].iter().enumerate() {
        if let Some(s) = *s
            && end.is_none_or(|(b, _)| s > b)
        {
            end = Some((s, j));
        }
    }
    let (score, mut j) = end?;
    let mut idx = vec![j; n];
    for i in (1..n).rev() {
        j = from[i][j];
        idx[i - 1] = j;
    }
    Some((score, idx))
}

/// Where `avlt <group> <sub>` goes: the pane, tool, report or action that does what the
/// command does; `tab` for a command this table does not know (a new one).
fn cli_target(group: &str, sub: &str, tab: Tab) -> Target {
    let net = Target::Net;
    let video = Target::Video;
    let action = Target::Action;
    match (group, sub) {
        ("calc", sub) => {
            CalcKind::from_cli_name(sub).map_or(Target::Tab(tab), |k| Target::Tool(Tool::Calc(k)))
        }
        ("media", _) => Target::Tool(Tool::Media),
        ("util", "backup") => Target::Tool(Tool::Backup),
        ("util", "search") => Target::Tool(Tool::Search),
        ("util", "weather") => Target::Tool(Tool::Weather),
        ("util", "timer") => Target::Tool(Tool::Timer),
        ("net", "info" | "myip") => net(NetPane::Info),
        ("net", "scan") => action(Action::Scan),
        ("net", "portcheck" | "portscan") => net(NetPane::Ports),
        ("net", "whoison") => net(NetPane::WhoIsOn),
        ("net", "pingmulti" | "latency") => net(NetPane::Ping),
        ("net", "speed") => net(NetPane::Traffic),
        ("net", "connections") => net(NetPane::Connections),
        ("net", "speedtest") => net(NetPane::Speedtest),
        ("net", "setip") => net(NetPane::IpConfig),
        ("net", "flushdns") => action(Action::FlushDns),
        ("net", "reset-nic") => action(Action::RestartAdapter),
        ("sys", "info") => Target::Report(Report::Info),
        ("sys", "usb") => Target::Report(Report::Usb),
        ("sys", "disks") => Target::Report(Report::Disks),
        ("sys", "battery") => Target::Report(Report::Battery),
        ("sys", "startup") => Target::Report(Report::Startup),
        ("sys", "tele") => action(Action::Telemetry),
        ("sys", "top" | "killp") => action(Action::Kill),
        ("sys", "cleanup") => action(Action::Cleanup),
        ("sys", "monitors") => video(VideoPane::Displays),
        ("sys", "monitors-arrange") => action(Action::DisplayMode),
        ("sys", "audio") => action(Action::AudioDevices),
        ("sys", "services-audio") => action(Action::AudioServices),
        ("edid", "list" | "info" | "check") => Target::Edid(EdidView::List),
        ("edid", "diff") => Target::Edid(EdidView::Compare),
        ("edid", "dump") => action(Action::ExportEdid),
        ("ndi", "launch") => video(VideoPane::NdiLaunch),
        ("ndi", "check") => video(VideoPane::NdiCheck),
        ("ndi", "services") => video(VideoPane::NdiServices),
        ("ndi", "config") => video(VideoPane::NdiAccess),
        _ => Target::Tab(tab),
    }
}

/// The tab that covers a CLI group, and the group's name as a static string.
fn cli_group(name: &str) -> Option<(&'static str, Tab)> {
    Some(match name {
        "calc" => ("calc", Tab::Tools),
        "media" => ("media", Tab::Tools),
        "util" => ("util", Tab::Tools),
        "net" => ("net", Tab::Network),
        "sys" => ("sys", Tab::System),
        "edid" => ("edid", Tab::Edid),
        "ndi" => ("ndi", Tab::Video),
        _ => return None,
    })
}

/// One entry per tab, then one per CLI subcommand with its clap `about`.
fn base_entries() -> Vec<Entry> {
    let mut entries: Vec<Entry> = Tab::ALL
        .iter()
        .map(|&tab| Entry {
            group: "tab",
            title: tab.title().to_string(),
            detail: format!("Go to tab {}", tab.number()),
            target: Target::Tab(tab),
        })
        .collect();
    entries.push(Entry {
        group: "app",
        title: "Settings".to_string(),
        detail: "Choose panels, tabs and tools (key ,)".to_string(),
        target: Target::Settings,
    });
    let cli = crate::cli::Cli::command();
    for group in cli.get_subcommands() {
        let Some((name, tab)) = cli_group(group.get_name()) else {
            continue;
        };
        for sub in group.get_subcommands() {
            if sub.is_hide_set() || sub.get_name() == "help" {
                continue;
            }
            entries.push(Entry {
                group: name,
                title: format!("{name} {}", sub.get_name()),
                detail: sub.get_about().map(ToString::to_string).unwrap_or_default(),
                target: cli_target(name, sub.get_name(), tab),
            });
        }
    }
    entries
}

/// The color of a group name.
fn group_color(group: &str) -> Color {
    match group {
        "calc" | "media" | "audio" => MAGENTA,
        "sys" => BLUE,
        "edid" | "ndi" | "video" => AMBER,
        "scan" => GREEN,
        _ => CYAN,
    }
}

/// A match: the entry (index into `Palette::items`) and the title chars to highlight.
#[derive(Debug, Clone)]
struct Hit {
    item: usize,
    highlight: Vec<usize>,
}

/// The palette: closed until [`Palette::open`]; while open it takes every key.
pub struct Palette {
    open: bool,
    input: TextInput,
    /// Tabs and CLI commands, built once.
    all_base: Vec<Entry>,
    /// `all_base` as the settings show it.
    pub(crate) base: Vec<Entry>,
    /// What the screens offered at the last open.
    screen: Vec<Entry>,
    /// `base` and `screen` together while open.
    items: Vec<Entry>,
    hits: Vec<Hit>,
    list: ListState,
    /// The last executed entries, newest first (memory only).
    recent: Vec<Entry>,
    /// Where the box and each visible hit were drawn, for clicks.
    area: Rect,
    rows: Vec<(Rect, usize)>,
}

impl Default for Palette {
    fn default() -> Palette {
        Palette::new()
    }
}

impl Palette {
    pub fn new() -> Palette {
        let all_base = base_entries();
        Palette {
            open: false,
            input: TextInput::default(),
            base: all_base.clone(),
            all_base,
            screen: Vec::new(),
            items: Vec::new(),
            hits: Vec::new(),
            list: ListState::default(),
            recent: Vec::new(),
            area: Rect::default(),
            rows: Vec::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn query(&self) -> &str {
        self.input.value()
    }

    /// Sets the screens' entries (hosts, displays, actions) for the next [`Palette::open`].
    pub fn set_screen_entries(&mut self, entries: Vec<Entry>) {
        self.screen = entries;
    }

    /// Keeps the base entries `show` maps to `Some` (it may also reword them), from the
    /// full set each time, for the next [`Palette::open`].
    pub fn filter_base(&mut self, show: impl Fn(&Entry) -> Option<Entry>) {
        self.base = self.all_base.iter().filter_map(show).collect();
    }

    /// Opens with an empty query.
    pub fn open(&mut self) {
        self.open = true;
        self.input.clear();
        self.items = self.base.iter().chain(&self.screen).cloned().collect();
        // Recent entries take their current title and detail.
        for r in &mut self.recent {
            if let Some(e) = self.items.iter().find(|e| same_entry(e, r)) {
                *r = e.clone();
            }
        }
        self.refilter();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.rows.clear();
    }

    /// The selected entry.
    pub fn selected(&self) -> Option<&Entry> {
        let hit = self.hits.get(self.list.selected()?)?;
        self.items.get(hit.item)
    }

    /// Recomputes the hits for the query: a title equal to the query (trimmed; in the
    /// same case, then in any case) first, then titles starting with it, then the rest by
    /// fuzzy score; ties in index order. An empty query lists the recent entries first, then the rest.
    fn refilter(&mut self) {
        let query = self.input.value();
        self.hits = if query.is_empty() {
            let recent = self
                .recent
                .iter()
                .filter_map(|r| self.items.iter().position(|e| same_entry(e, r)));
            let mut order: Vec<usize> = recent.collect();
            let rest: Vec<usize> = (0..self.items.len())
                .filter(|i| !order.contains(i))
                .collect();
            order.extend(rest);
            order
                .into_iter()
                .map(|item| Hit {
                    item,
                    highlight: Vec::new(),
                })
                .collect()
        } else {
            let exact = query.trim();
            let wanted = exact.to_lowercase();
            let mut scored: Vec<(u8, i32, Hit)> = self
                .items
                .iter()
                .enumerate()
                .filter_map(|(item, e)| {
                    // Exact title first (`NDI check` before `ndi check` when typed so),
                    // then titles starting with the query, then the rest by fuzzy score.
                    let title = e.title.to_lowercase();
                    let tier = if e.title == exact {
                        0
                    } else if title == wanted {
                        1
                    } else if !wanted.is_empty() && title.starts_with(&wanted) {
                        2
                    } else {
                        3
                    };
                    let fuzzy = fuzzy_score(query, &e.title)
                        .or_else(|| fuzzy_score(query.trim(), &e.title))
                        // A match in the detail only counts for half, with nothing to
                        // highlight in the title.
                        .or_else(|| fuzzy_score(query, &e.detail).map(|(s, _)| (s / 2, vec![])));
                    let (score, highlight) = match fuzzy {
                        Some(f) => f,
                        None if tier < 3 => (0, Vec::new()),
                        None => return None,
                    };
                    Some((tier, score, Hit { item, highlight }))
                })
                .collect();
            // Stable: ties keep index order (tabs first).
            scored.sort_by_key(|(tier, score, _)| (*tier, std::cmp::Reverse(*score)));
            scored.into_iter().map(|(_, _, hit)| hit).collect()
        };
        self.list = ListState::default();
        self.list.clamp(self.hits.len());
    }

    /// Runs the selected entry: remembers it in "Recent", closes and returns its target.
    fn run_selected(&mut self) -> Option<Target> {
        let entry = self.selected()?.clone();
        self.recent.retain(|e| !same_entry(e, &entry));
        self.recent.insert(0, entry.clone());
        self.recent.truncate(RECENT);
        self.close();
        Some(entry.target)
    }

    /// Applies a key; returns the target to go to when an entry runs (`Enter`).
    pub fn handle(&mut self, key: KeyEvent) -> Option<Target> {
        let len = self.hits.len();
        match key.code {
            KeyCode::Esc => self.close(),
            KeyCode::Enter => return self.run_selected(),
            KeyCode::Up => self.list.select_prev(len),
            KeyCode::Down => self.list.select_next(len),
            KeyCode::PageUp => self.list.select_page(len, self.page(), false),
            KeyCode::PageDown => self.list.select_page(len, self.page(), true),
            _ => {
                if self.input.handle(key) == InputOutcome::Changed {
                    self.refilter();
                }
            }
        }
        None
    }

    /// Rows visible at the last draw (at least one).
    fn page(&self) -> usize {
        self.rows.len().max(1)
    }

    /// A click: runs the entry under it; outside the box, closes. The wheel moves the
    /// selection.
    pub fn on_mouse(&mut self, m: MouseEvent) -> Option<Target> {
        let at = Position::new(m.column, m.row);
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(&(_, hit)) = self.rows.iter().find(|(r, _)| r.contains(at)) {
                    self.list.select(Some(hit));
                    return self.run_selected();
                }
                if !self.area.contains(at) {
                    self.close();
                }
            }
            MouseEventKind::ScrollUp => self.list.select_prev(self.hits.len()),
            MouseEventKind::ScrollDown => self.list.select_next(self.hits.len()),
            _ => {}
        }
        None
    }

    /// Dims what is below and draws the box over `area` (the whole screen).
    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        dim(f, area);
        let (w, h) = (SIZE.0.min(area.width), SIZE.1.min(area.height));
        let x = area.x + (area.width - w) / 2;
        let y = area.y + (area.height - h) / 3;
        let boxed = Rect::new(x, y, w, h);
        self.area = boxed;
        self.rows.clear();
        f.render_widget(Clear, boxed);
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(Style::new().fg(CYAN))
            .style(Style::new().bg(RAISED).fg(FG))
            .title(Line::from(Span::styled(
                " COMMANDS ",
                Style::new().fg(CYAN).bold(),
            )))
            .title_bottom(
                Line::from(Span::styled(
                    " ↑↓ choose · ⏎ run · Esc close ",
                    Style::new().fg(DIM),
                ))
                .right_aligned(),
            );
        let inner = block.inner(boxed).inner(Margin::new(2, 1));
        f.render_widget(block, boxed);
        if inner.width < 3 || inner.height == 0 {
            return;
        }

        // The query.
        let prompt = Rect::new(inner.x, inner.y, 2, 1);
        f.render_widget(
            Paragraph::new(Span::styled("› ", Style::new().fg(CYAN).bold())),
            prompt,
        );
        let field = Rect::new(inner.x + 2, inner.y, inner.width - 2, 1);
        self.input.render(f, field, true);
        let mut top = inner.y + 1;
        let mut bottom = inner.bottom();

        if top < bottom {
            f.render_widget(
                Paragraph::new(Span::styled(
                    "─".repeat(usize::from(inner.width)),
                    Style::new().fg(BORDER),
                )),
                Rect::new(inner.x, top, inner.width, 1),
            );
            top += 1;
        }

        // "Recent" on the last line, with an empty query.
        if self.input.value().is_empty() && !self.recent.is_empty() && top < bottom {
            bottom -= 1;
            let titles: Vec<&str> = self.recent.iter().map(|e| e.title.as_str()).collect();
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled("Recent  ", Style::new().fg(FAINT)),
                    Span::styled(titles.join(" · "), Style::new().fg(DIM)),
                ])),
                Rect::new(inner.x, bottom, inner.width, 1),
            );
        }

        let room = bottom.saturating_sub(top);
        if self.hits.is_empty() {
            if room > 0 {
                f.render_widget(
                    Paragraph::new(Span::styled("No matches", Style::new().fg(DIM))),
                    Rect::new(inner.x, top, inner.width, 1),
                );
            }
            return;
        }
        // A blank line between entries, as in the mockup, when there is room for it.
        let step: u16 = if room >= 4 { 2 } else { 1 };
        let visible = usize::from(room.div_ceil(step));
        if visible == 0 {
            return;
        }
        self.list.scroll_into_view(visible);
        let selected = self.list.selected();
        let shown = self
            .hits
            .iter()
            .enumerate()
            .skip(self.list.offset())
            .take(visible);
        for (row, (i, hit)) in (0u16..).zip(shown) {
            let Some(entry) = self.items.get(hit.item) else {
                continue;
            };
            let r = Rect::new(inner.x, top + row * step, inner.width, 1);
            let sel = selected == Some(i);
            if sel {
                f.render_widget(Block::new().style(Style::new().bg(SEL)), r);
            }
            f.render_widget(Paragraph::new(entry_line(entry, &hit.highlight, sel)), r);
            self.rows.push((r, i));
        }
    }
}

/// One entry: marker, group, title (matches highlighted), detail.
fn entry_line(e: &Entry, highlight: &[usize], selected: bool) -> Line<'static> {
    let mut spans = vec![
        if selected {
            Span::styled("▌ ", Style::new().fg(CYAN))
        } else {
            Span::raw("  ")
        },
        Span::styled(
            format!("{:<GROUP_W$}", e.group),
            Style::new().fg(group_color(e.group)),
        ),
    ];
    let title = Style::new().fg(FG);
    let hl = Style::new().fg(CYAN).bold();
    // Runs of highlighted and plain chars.
    let mut run = String::new();
    let mut run_hl = false;
    for (i, c) in e.title.chars().enumerate() {
        let is_hl = highlight.contains(&i);
        if is_hl != run_hl && !run.is_empty() {
            let style = if run_hl { hl } else { title };
            spans.push(Span::styled(std::mem::take(&mut run), style));
        }
        run_hl = is_hl;
        run.push(c);
    }
    if !run.is_empty() {
        spans.push(Span::styled(run, if run_hl { hl } else { title }));
    }
    let len = e.title.chars().count();
    spans.push(Span::raw(" ".repeat(TITLE_W.saturating_sub(len).max(1))));
    spans.push(Span::styled(e.detail.clone(), Style::new().fg(DIM)));
    Line::from(spans)
}

/// Dims everything already drawn in `area`: RGB colors to a quarter, others to [`FAINT`],
/// selection backgrounds to the plain background.
fn dim(f: &mut Frame, area: Rect) {
    let buf = f.buffer_mut();
    let area = area.intersection(buf.area);
    for y in area.top()..area.bottom() {
        for x in area.left()..area.right() {
            let cell = &mut buf[(x, y)];
            cell.fg = match cell.fg {
                Color::Rgb(r, g, b) => Color::Rgb(r / 4, g / 4, b / 4),
                _ => FAINT,
            };
            if cell.bg == SEL {
                cell.bg = BG;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::screens::edid::EdidView;
    use crate::tui::screens::network::NetPane;
    use crate::tui::screens::system::Report;
    use crate::tui::screens::video::VideoPane;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn typed(p: &mut Palette, s: &str) {
        for c in s.chars() {
            assert_eq!(p.handle(key(KeyCode::Char(c))), None);
        }
    }

    #[test]
    fn fuzzy_prefers_word_start() {
        let (word, _) = fuzzy_score("led", "calc ledwall").unwrap();
        let (inner, _) = fuzzy_score("led", "calc cabled").unwrap();
        assert!(word > inner, "{word} <= {inner}");
    }

    #[test]
    fn fuzzy_requires_order() {
        assert_eq!(fuzzy_score("lde", "led"), None);
    }

    #[test]
    fn fuzzy_indices() {
        assert_eq!(fuzzy_score("sub", "calc subnet").unwrap().1, vec![5, 6, 7]);
    }

    #[test]
    fn fuzzy_ignores_case_and_scores() {
        // S: 10 + 20 (word start); u, b: 10 + 15 each; skipped "calc " = -5.
        assert_eq!(fuzzy_score("SUB", "calc subnet"), Some((75, vec![5, 6, 7])));
        assert_eq!(fuzzy_score("", "x"), Some((0, vec![])));
        // A word start after `-` beats an earlier mid-word match.
        assert_eq!(fuzzy_score("a", "xa-a").unwrap().1, vec![3]);
    }

    #[test]
    fn palette_lists_cli_commands() {
        let mut p = Palette::new();
        p.open();
        typed(&mut p, "subnet");
        let e = p.selected().unwrap();
        assert_eq!(e.title, "calc subnet");
        assert_eq!(e.detail, "IPv4 subnet calculator (CIDR)");
        assert_eq!(e.group, "calc");
        assert_eq!(e.target, Target::Tool(Tool::Calc(CalcKind::Subnet)));
    }

    #[test]
    fn exact_title_ranks_first() {
        let first = |q: &str| {
            let mut p = Palette::new();
            p.open();
            typed(&mut p, q);
            p.selected().cloned().unwrap()
        };
        let e = first("edid");
        assert_eq!(
            (e.title.as_str(), e.target),
            ("EDID", Target::Tab(Tab::Edid))
        );
        assert_eq!(first("net scan").title, "net scan");
        assert_eq!(first(" Net Scan ").title, "net scan", "trimmed, any case");
        // Then titles starting with the query, before better fuzzy scores elsewhere.
        assert!(first("edid d").title.starts_with("edid d"));
        // Typed in the same case, an entry beats one equal in another case.
        let mut p = Palette::new();
        p.set_screen_entries(vec![Entry {
            group: "ndi",
            title: "NDI check".into(),
            detail: String::new(),
            target: Target::Video(VideoPane::NdiCheck),
        }]);
        for (q, want) in [("NDI check", "NDI check"), ("ndi check", "ndi check")] {
            p.open();
            typed(&mut p, q);
            assert_eq!(p.selected().map(|e| e.title.as_str()), Some(want));
        }
    }

    #[test]
    fn palette_covers_every_cli_command() {
        let p = Palette::new();
        let cli = crate::cli::Cli::command();
        let mut seen = 0;
        for group in cli.get_subcommands() {
            if matches!(group.get_name(), "gui" | "tui" | "help") {
                continue;
            }
            assert!(
                group.get_subcommands().any(|s| s.get_name() != "help"),
                "{} has no subcommands",
                group.get_name()
            );
            for sub in group.get_subcommands() {
                if sub.is_hide_set() || sub.get_name() == "help" {
                    continue;
                }
                let title = format!("{} {}", group.get_name(), sub.get_name());
                let e = p
                    .base
                    .iter()
                    .find(|e| e.title == title)
                    .unwrap_or_else(|| panic!("{title} is not in the palette"));
                assert!(
                    !matches!(e.target, Target::Tab(_)),
                    "{title} only opens a tab: {:?}",
                    e.target
                );
                seen += 1;
            }
        }
        assert!(seen > 50, "{seen}");
    }

    #[test]
    fn cli_commands_open_their_pane() {
        let p = Palette::new();
        let target = |title: &str| {
            p.base
                .iter()
                .find(|e| e.title == title)
                .map(|e| e.target)
                .unwrap_or_else(|| panic!("{title}"))
        };
        for (title, want) in [
            ("net info", Target::Net(NetPane::Info)),
            ("net myip", Target::Net(NetPane::Info)),
            ("net scan", Target::Action(Action::Scan)),
            ("net portcheck", Target::Net(NetPane::Ports)),
            ("net portscan", Target::Net(NetPane::Ports)),
            ("net whoison", Target::Net(NetPane::WhoIsOn)),
            ("net pingmulti", Target::Net(NetPane::Ping)),
            ("net latency", Target::Net(NetPane::Ping)),
            ("net speed", Target::Net(NetPane::Traffic)),
            ("net connections", Target::Net(NetPane::Connections)),
            ("net speedtest", Target::Net(NetPane::Speedtest)),
            ("net flushdns", Target::Action(Action::FlushDns)),
            ("net reset-nic", Target::Action(Action::RestartAdapter)),
            ("net setip", Target::Net(NetPane::IpConfig)),
            ("sys info", Target::Report(Report::Info)),
            ("sys usb", Target::Report(Report::Usb)),
            ("sys disks", Target::Report(Report::Disks)),
            ("sys battery", Target::Report(Report::Battery)),
            ("sys startup", Target::Report(Report::Startup)),
            ("sys tele", Target::Action(Action::Telemetry)),
            ("sys top", Target::Action(Action::Kill)),
            ("sys killp", Target::Action(Action::Kill)),
            ("sys monitors", Target::Video(VideoPane::Displays)),
            ("sys monitors-arrange", Target::Action(Action::DisplayMode)),
            ("sys audio", Target::Action(Action::AudioDevices)),
            ("sys services-audio", Target::Action(Action::AudioServices)),
            ("sys cleanup", Target::Action(Action::Cleanup)),
            ("edid list", Target::Edid(EdidView::List)),
            ("edid info", Target::Edid(EdidView::List)),
            ("edid check", Target::Edid(EdidView::List)),
            ("edid diff", Target::Edid(EdidView::Compare)),
            ("edid dump", Target::Action(Action::ExportEdid)),
            ("ndi launch", Target::Video(VideoPane::NdiLaunch)),
            ("ndi check", Target::Video(VideoPane::NdiCheck)),
            ("ndi services", Target::Video(VideoPane::NdiServices)),
            ("ndi config", Target::Video(VideoPane::NdiAccess)),
            ("media probe", Target::Tool(Tool::Media)),
            ("util timer", Target::Tool(Tool::Timer)),
        ] {
            assert_eq!(target(title), want, "{title}");
        }
    }

    #[test]
    fn cli_groups_map_to_tabs() {
        let p = Palette::new();
        let tab_of = |title: &str| p.base.iter().find(|e| e.title == title).map(|e| e.target);
        assert_eq!(tab_of("EDID"), Some(Target::Tab(Tab::Edid)));
        assert!(p.base.iter().all(|e| !e.title.starts_with("gui")));
        for tab in Tab::ALL {
            assert!(
                p.base
                    .iter()
                    .any(|e| e.target == Target::Tab(tab) && e.title == tab.title())
            );
        }
    }

    #[test]
    fn palette_keys() {
        let mut p = Palette::new();
        p.open();
        assert!(p.is_open());
        typed(&mut p, "zzzzqqq");
        assert!(p.selected().is_none());
        assert_eq!(p.handle(key(KeyCode::Enter)), None);
        assert!(p.is_open(), "Enter with no match keeps it open");
        assert_eq!(p.handle(key(KeyCode::Esc)), None);
        assert!(!p.is_open());
        p.open();
        assert_eq!(p.query(), "", "opens empty");
        p.handle(key(KeyCode::Down));
        assert_eq!(p.selected().map(|e| e.title.as_str()), Some("Network"));
        p.handle(key(KeyCode::Up));
        p.handle(key(KeyCode::Up));
        assert_eq!(p.selected().map(|e| e.title.as_str()), Some("Home"));
    }

    #[test]
    fn screen_entries_join_the_index() {
        let mut p = Palette::new();
        p.set_screen_entries(vec![Entry {
            group: "scan",
            title: "nova-mctrl  192.168.1.40".into(),
            detail: "NovaStar".into(),
            target: Target::Host(std::net::Ipv4Addr::new(192, 168, 1, 40)),
        }]);
        p.open();
        typed(&mut p, "nova");
        assert_eq!(
            p.handle(key(KeyCode::Enter)),
            Some(Target::Host(std::net::Ipv4Addr::new(192, 168, 1, 40)))
        );
    }

    fn host(last: u8, title: &str, detail: &str) -> Entry {
        Entry {
            group: "scan",
            title: title.into(),
            detail: detail.into(),
            target: Target::Host(std::net::Ipv4Addr::new(192, 168, 1, last)),
        }
    }

    #[test]
    fn recent_matches_by_target() {
        let mut p = Palette::new();
        p.set_screen_entries(vec![host(71, "192.168.1.71", "")]);
        p.open();
        typed(&mut p, "192.168.1.71");
        p.handle(key(KeyCode::Enter));
        // The host got a name and a vendor since: still the same recent entry.
        p.set_screen_entries(vec![host(71, "ptz-stage-r  192.168.1.71", "Panasonic")]);
        p.open();
        let first = p.selected().unwrap();
        assert_eq!(first.title, "ptz-stage-r  192.168.1.71");
        assert_eq!(p.recent.len(), 1);
        // Entries sharing a tab target stay distinct.
        for q in ["Network", "net scan", "net myip", "net info", "Network"] {
            p.open();
            typed(&mut p, q);
            p.handle(key(KeyCode::Enter));
        }
        let titles: Vec<&str> = p.recent.iter().map(|e| e.title.as_str()).collect();
        // `net info` and `net myip` share their target: both stay.
        assert_eq!(
            titles,
            [
                "Network",
                "net info",
                "net myip",
                "net scan",
                "ptz-stage-r  192.168.1.71"
            ]
        );
    }

    #[test]
    fn render_at_tiny_sizes() {
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;
        let mut p = Palette::new();
        p.open();
        typed(&mut p, "net");
        for (w, h) in [
            (1, 1),
            (2, 1),
            (3, 3),
            (5, 2),
            (8, 4),
            (20, 5),
            (40, 10),
            (99, 29),
        ] {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| p.render(f, f.area())).unwrap();
        }
    }
}
