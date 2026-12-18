//! The Settings overlay (`,`): which Home panels, tabs and tools exist, and how graphs are
//! drawn. It edits a [`TuiConfig`] and reports `Changed`; the app applies and saves it.
//!
//! Every section is a list of [`Row`]s built from the config each time, so a row never goes
//! stale; a row is a toggle, a cycle or (Latency targets) read-only for now.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use avlt_core::config::{GraphStyle, TuiConfig};

use super::home::HomePanel;
use super::tools::{Tool, ToolGroup};
use super::{b, dim_line, s};
use crate::tui::app::Tab;
use crate::tui::theme::{BG, CYAN, DIM, FAINT, FG, SEL};
use crate::tui::visibility::{panel_visible, tab_key, tab_visible, tool_key, tool_visible};
use crate::tui::widgets::panel;
use crate::tui::widgets::{InputOutcome, TextInput};

/// The sections, in the order of the left column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    HomePanels,
    Tabs,
    Tools,
    Latency,
    Appearance,
}

impl Section {
    pub const ALL: [Section; 5] = [
        Section::HomePanels,
        Section::Tabs,
        Section::Tools,
        Section::Latency,
        Section::Appearance,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::HomePanels => "Home panels",
            Section::Tabs => "Tabs",
            Section::Tools => "Tools",
            Section::Latency => "Latency targets",
            Section::Appearance => "Appearance",
        }
    }
}

/// What a key or click did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsOutcome {
    None,
    /// The config was edited: apply and save it.
    Changed,
    /// The screen closed.
    Close,
}

/// What a row stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Panel(HomePanel),
    Tab(Tab),
    /// A group row: toggles every tool of the group.
    Group(ToolGroup),
    Tool(Tool),
    Graphs,
    /// The gateway (always first, not removable).
    Gateway,
    /// A `watch` entry.
    Watch,
}

/// One line of a section.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    item: Item,
    text: String,
    /// `None` for rows without a checkbox.
    check: Option<Check>,
    indent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    On,
    Off,
    /// A group with some tools on.
    Some,
    /// Shown ticked, cannot change (Home tab).
    Fixed,
}

impl Row {
    fn toggle(item: Item, text: impl Into<String>, on: bool) -> Row {
        Row {
            item,
            text: text.into(),
            check: Some(if on { Check::On } else { Check::Off }),
            indent: false,
        }
    }

    fn plain(item: Item, text: impl Into<String>) -> Row {
        Row {
            item,
            text: text.into(),
            check: None,
            indent: false,
        }
    }

    /// The row as plain text (what the screen shows, for tests and clicks).
    #[cfg(test)]
    fn label(&self) -> String {
        let mark = match self.check {
            Some(Check::On | Check::Fixed) => "[x] ",
            Some(Check::Off) => "[ ] ",
            Some(Check::Some) => "[-] ",
            None => "",
        };
        format!("{}{mark}{}", if self.indent { "  " } else { "" }, self.text)
    }
}

const GRAPH_CHOICES: [(&str, Option<GraphStyle>); 3] = [
    ("Auto", None),
    ("Lines (braille)", Some(GraphStyle::Braille)),
    ("Blocks", Some(GraphStyle::Block)),
];

/// A latency target being typed: a new one (`at` is `None`) or a replacement of the
/// `watch` entry `at`.
#[derive(Debug, Default)]
struct TargetEdit {
    input: TextInput,
    at: Option<usize>,
}

/// The Settings overlay state.
#[derive(Debug, Default)]
pub struct SettingsScreen {
    open: bool,
    section: usize,
    /// The selected row of each section.
    sel: [usize; 5],
    /// First row drawn of the current section.
    scroll: usize,
    /// One line under the rows (where the settings go, or why they do not).
    note: Option<String>,
    /// The gateway the pings use, as shown in the first Latency row (`None`: no gateway).
    gateway: Option<String>,
    /// The open target field (Latency section).
    edit: Option<TargetEdit>,
    section_areas: Vec<(Rect, usize)>,
    row_areas: Vec<(Rect, usize)>,
}

impl SettingsScreen {
    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The target field of Latency targets is open: it takes every key.
    pub fn text_focus(&self) -> bool {
        self.edit.is_some()
    }

    /// The gateway shown in the first Latency row.
    pub fn set_gateway(&mut self, gateway: Option<String>) {
        self.gateway = gateway;
    }

    /// The line shown under the rows (`None` clears it).
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    fn current(&self) -> Section {
        Section::ALL[self.section]
    }

    fn rows(&self, cfg: &TuiConfig) -> Vec<Row> {
        rows(self.current(), cfg, self.gateway.as_deref())
    }

    fn in_latency(&self) -> bool {
        self.current() == Section::Latency
    }

    /// The `watch` entry the selected Latency row stands for.
    fn selected_watch(&self, cfg: &TuiConfig) -> Option<usize> {
        let rows = self.rows(cfg);
        let i = self.sel[self.section];
        (rows.get(i)?.item == Item::Watch).then(|| i - 1)
    }

    fn open_edit(&mut self, cfg: &TuiConfig, at: Option<usize>) {
        let mut input = TextInput::default();
        if let Some(h) = at.and_then(|i| cfg.watch_list().get(i).cloned()) {
            input.set_value(&h);
        }
        self.edit = Some(TargetEdit { input, at });
    }

    fn delete_target(&mut self, cfg: &mut TuiConfig) -> SettingsOutcome {
        let Some(i) = self.selected_watch(cfg) else {
            return SettingsOutcome::None;
        };
        let mut list = cfg.watch_list();
        list.remove(i);
        cfg.watch = Some(list);
        SettingsOutcome::Changed
    }

    /// A key for the open target field: Enter keeps a non-empty text, Esc drops it.
    fn edit_key(&mut self, k: KeyEvent, cfg: &mut TuiConfig) -> SettingsOutcome {
        let Some(edit) = &mut self.edit else {
            return SettingsOutcome::None;
        };
        match edit.input.handle(k) {
            InputOutcome::Cancel => {
                self.edit = None;
                SettingsOutcome::None
            }
            InputOutcome::Submit => {
                let text = edit.input.value().trim().to_string();
                let at = edit.at;
                self.edit = None;
                if text.is_empty() {
                    return SettingsOutcome::None;
                }
                let mut list = cfg.watch_list();
                match at.filter(|&i| i < list.len()) {
                    Some(i) => list[i] = text,
                    None => {
                        list.push(text);
                        // The gateway row is first.
                        self.sel[self.section] = list.len();
                    }
                }
                cfg.watch = Some(list);
                SettingsOutcome::Changed
            }
            _ => SettingsOutcome::None,
        }
    }

    fn move_row(&mut self, cfg: &TuiConfig, delta: isize) {
        let n = self.rows(cfg).len();
        let cur = self.sel[self.section];
        self.sel[self.section] = cur.saturating_add_signed(delta).min(n.saturating_sub(1));
    }

    fn move_section(&mut self, delta: isize) {
        let n = Section::ALL.len();
        let i = isize::try_from(self.section).unwrap_or(0) + delta;
        self.section = usize::try_from(i.rem_euclid(isize::try_from(n).unwrap_or(1))).unwrap_or(0);
        self.scroll = 0;
    }

    /// Toggles (or cycles) the selected row.
    fn activate(&mut self, cfg: &mut TuiConfig) -> SettingsOutcome {
        let rows = self.rows(cfg);
        let Some(row) = rows.get(self.sel[self.section]) else {
            return SettingsOutcome::None;
        };
        if apply(row.item, cfg) {
            SettingsOutcome::Changed
        } else {
            SettingsOutcome::None
        }
    }

    pub fn handle(&mut self, k: KeyEvent, cfg: &mut TuiConfig) -> SettingsOutcome {
        if self.edit.is_some() {
            return self.edit_key(k, cfg);
        }
        match k.code {
            KeyCode::Esc => {
                self.open = false;
                return SettingsOutcome::Close;
            }
            KeyCode::Up => self.move_row(cfg, -1),
            KeyCode::Down => self.move_row(cfg, 1),
            KeyCode::Tab | KeyCode::Right => self.move_section(1),
            KeyCode::BackTab | KeyCode::Left => self.move_section(-1),
            KeyCode::Char('a') if self.in_latency() => self.open_edit(cfg, None),
            KeyCode::Enter if self.in_latency() => {
                if let Some(i) = self.selected_watch(cfg) {
                    self.open_edit(cfg, Some(i));
                }
            }
            KeyCode::Char('d') | KeyCode::Delete if self.in_latency() => {
                return self.delete_target(cfg);
            }
            KeyCode::Char(' ') | KeyCode::Enter => return self.activate(cfg),
            _ => {}
        }
        SettingsOutcome::None
    }

    pub fn on_mouse(&mut self, m: MouseEvent, cfg: &mut TuiConfig) -> SettingsOutcome {
        if self.edit.is_some() {
            return SettingsOutcome::None;
        }
        let at = Position::new(m.column, m.row);
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(&(_, i)) = self.section_areas.iter().find(|(r, _)| r.contains(at)) {
                    if i != self.section {
                        self.section = i;
                        self.scroll = 0;
                    }
                } else if let Some(&(_, i)) = self.row_areas.iter().find(|(r, _)| r.contains(at)) {
                    self.sel[self.section] = i;
                    return self.activate(cfg);
                }
            }
            MouseEventKind::ScrollUp => self.move_row(cfg, -1),
            MouseEventKind::ScrollDown => self.move_row(cfg, 1),
            _ => {}
        }
        SettingsOutcome::None
    }

    /// Where section `i` was drawn (tests click it).
    #[cfg(test)]
    pub fn section_at(&self, i: usize) -> Option<(Rect, usize)> {
        self.section_areas.iter().copied().find(|&(_, n)| n == i)
    }

    /// Where row `i` of the current section was drawn.
    #[cfg(test)]
    pub fn row_at(&self, i: usize) -> Option<(Rect, usize)> {
        self.row_areas.iter().copied().find(|&(_, n)| n == i)
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect, cfg: &TuiConfig) {
        self.section_areas.clear();
        self.row_areas.clear();
        f.render_widget(Clear, area);
        let block = panel(
            "SETTINGS",
            CYAN,
            Some(if self.in_latency() {
                "a add · Enter edit · d delete · Tab section · ↑↓ move · Esc close"
            } else {
                "Space toggle · Tab section · ↑↓ move · Esc close · saved to avlt.toml"
            }),
        )
        .style(Style::new().bg(BG).fg(FG));
        let inner = block.inner(area).inner(Margin::new(1, 0));
        f.render_widget(block, area);
        let [left, right] =
            Layout::horizontal([Constraint::Length(20), Constraint::Fill(1)]).areas(inner);

        // Sections.
        for (i, sec) in Section::ALL.iter().enumerate() {
            let r = Rect::new(
                left.x,
                left.y + u16::try_from(i).unwrap_or(0),
                left.width,
                1,
            );
            let cur = i == self.section;
            let line = Line::from(vec![
                s(if cur { "▸ " } else { "  " }, CYAN),
                if cur {
                    b(sec.title(), CYAN)
                } else {
                    s(sec.title(), FG)
                },
            ]);
            f.render_widget(Paragraph::new(line), r);
            self.section_areas.push((r, i));
        }

        // Rows: a title line, the rows (scrolled to the selection), the note.
        let [head, list, foot] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(right);
        f.render_widget(
            Paragraph::new(vec![
                Line::from(b(self.current().title(), CYAN)),
                Line::default(),
            ]),
            head,
        );
        let rows = self.rows(cfg);
        let sel = self.sel[self.section].min(rows.len().saturating_sub(1));
        self.sel[self.section] = sel;
        let h = usize::from(list.height).max(1);
        if sel < self.scroll {
            self.scroll = sel;
        } else if sel >= self.scroll + h {
            self.scroll = sel + 1 - h;
        }
        for (n, (i, row)) in rows
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(h)
            .enumerate()
        {
            let r = Rect::new(
                list.x,
                list.y + u16::try_from(n).unwrap_or(0),
                list.width,
                1,
            );
            f.render_widget(Paragraph::new(row_line(row, cfg, i == sel)), r);
            self.row_areas.push((r, i));
        }
        if let Some(edit) = &self.edit {
            let label = if edit.at.is_some() {
                "Edit target: "
            } else {
                "Add target: "
            };
            let w = u16::try_from(label.chars().count()).unwrap_or(0);
            let [lab, field] =
                Layout::horizontal([Constraint::Length(w), Constraint::Fill(1)]).areas(foot);
            f.render_widget(Paragraph::new(s(label, CYAN)), lab);
            edit.input.render(f, field, true);
        } else if let Some(note) = &self.note {
            f.render_widget(Paragraph::new(dim_line(note.clone())), foot);
        }
    }
}

fn row_line(row: &Row, cfg: &TuiConfig, selected: bool) -> Line<'static> {
    let mut spans = vec![s(if selected { "▸" } else { " " }, CYAN)];
    if row.indent {
        spans.push(Span::raw("   "));
    } else {
        spans.push(Span::raw(" "));
    }
    let fixed = row.check == Some(Check::Fixed);
    match row.check {
        Some(Check::On) => spans.push(s("[x] ", CYAN)),
        Some(Check::Fixed) => spans.push(s("[x] ", FAINT)),
        Some(Check::Off) => spans.push(s("[ ] ", DIM)),
        Some(Check::Some) => spans.push(s("[-] ", CYAN)),
        None => {}
    }
    if row.item == Item::Graphs {
        spans.push(s("Graphs: ", DIM));
        for (n, (name, style)) in GRAPH_CHOICES.iter().enumerate() {
            if n > 0 {
                spans.push(s(" | ", FAINT));
            }
            spans.push(if *style == cfg.graphs {
                b(*name, CYAN)
            } else {
                s(*name, DIM)
            });
        }
    } else {
        let color = if fixed || row.item == Item::Gateway {
            DIM
        } else {
            FG
        };
        spans.push(s(row.text.clone(), color));
    }
    let line = Line::from(spans);
    if selected {
        line.style(Style::new().bg(SEL))
    } else {
        line
    }
}

fn rows(section: Section, cfg: &TuiConfig, gateway: Option<&str>) -> Vec<Row> {
    match section {
        Section::HomePanels => HomePanel::ALL
            .iter()
            .map(|&p| Row::toggle(Item::Panel(p), p.title(), panel_visible(cfg, p)))
            .collect(),
        Section::Tabs => Tab::ALL
            .iter()
            .map(|&t| match tab_key(t) {
                None => Row {
                    item: Item::Tab(t),
                    text: format!("{} (always shown)", t.title()),
                    check: Some(Check::Fixed),
                    indent: false,
                },
                Some(_) => Row::toggle(Item::Tab(t), t.title(), tab_visible(cfg, t)),
            })
            .collect(),
        Section::Tools => tool_rows(cfg),
        Section::Latency => {
            let mut v = vec![Row::plain(
                Item::Gateway,
                format!("Gateway ({})", gateway.unwrap_or("none")),
            )];
            v.extend(
                cfg.watch_list()
                    .into_iter()
                    .map(|h| Row::plain(Item::Watch, h)),
            );
            v
        }
        Section::Appearance => vec![Row::plain(
            Item::Graphs,
            "Graphs: Auto | Lines (braille) | Blocks",
        )],
    }
}

/// The tools of `group`, in list order.
fn group_members(group: ToolGroup) -> Vec<Tool> {
    Tool::ALL
        .iter()
        .copied()
        .filter(|t| t.group() == group)
        .collect()
}

fn tool_rows(cfg: &TuiConfig) -> Vec<Row> {
    let mut v = Vec::new();
    for group in [
        ToolGroup::Calc,
        ToolGroup::Media,
        ToolGroup::Ndi,
        ToolGroup::Utilities,
    ] {
        let members = group_members(group);
        let on = members.iter().filter(|&&t| tool_visible(cfg, t)).count();
        let check = if on == members.len() {
            Check::On
        } else if on == 0 {
            Check::Off
        } else {
            Check::Some
        };
        let text = match group {
            ToolGroup::Calc | ToolGroup::Utilities => {
                format!("{} ({on}/{})", group.title(), members.len())
            }
            ToolGroup::Media => group.title().to_string(),
            ToolGroup::Ndi => "NDI — also Video tab and Home".to_string(),
        };
        v.push(Row {
            item: Item::Group(group),
            text,
            check: Some(check),
            indent: false,
        });
        if matches!(group, ToolGroup::Calc | ToolGroup::Utilities) {
            for t in members {
                v.push(Row {
                    indent: true,
                    ..Row::toggle(Item::Tool(t), t.title(), tool_visible(cfg, t))
                });
            }
        }
    }
    v
}

/// Applies `item`'s toggle or cycle to `cfg`; false when nothing changed.
fn apply(item: Item, cfg: &mut TuiConfig) -> bool {
    match item {
        Item::Panel(p) => {
            let on = panel_visible(cfg, p);
            cfg.home.set(p.key(), !on)
        }
        Item::Tab(t) => match tab_key(t) {
            Some(k) => {
                let on = tab_visible(cfg, t);
                cfg.tabs.set(k, !on)
            }
            None => false,
        },
        Item::Tool(t) => {
            let on = tool_visible(cfg, t);
            cfg.tools.set(tool_key(t), !on)
        }
        Item::Group(g) => {
            let members = group_members(g);
            // All on turns the group off; anything else turns it all on.
            let all_on = members.iter().all(|&t| tool_visible(cfg, t));
            for t in members {
                cfg.tools.set(tool_key(t), !all_on);
            }
            true
        }
        Item::Graphs => {
            let i = GRAPH_CHOICES
                .iter()
                .position(|(_, g)| *g == cfg.graphs)
                .unwrap_or(0);
            cfg.graphs = GRAPH_CHOICES[(i + 1) % GRAPH_CHOICES.len()].1;
            true
        }
        Item::Gateway | Item::Watch => false,
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::KeyModifiers;

    use super::*;
    use crate::tui::test_util::draw_with;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn rows_follow_the_config() {
        let cfg = TuiConfig::default();
        let tabs = rows(Section::Tabs, &cfg, None);
        assert_eq!(tabs[0].label(), "[x] Home (always shown)");
        assert_eq!(tabs.len(), 8);
        let tools = rows(Section::Tools, &cfg, None);
        assert_eq!(tools[0].label(), "[ ] Calc (0/14)");
        assert!(
            tools
                .iter()
                .any(|r| r.label() == "[ ] NDI — also Video tab and Home")
        );
        assert!(tools.iter().any(|r| r.label() == "[x] Utilities (4/4)"));
        assert_eq!(tools.len(), 22);
    }

    #[test]
    fn home_row_cannot_change_and_sections_wrap() {
        let mut sc = SettingsScreen::default();
        sc.open();
        let mut cfg = TuiConfig::default();
        sc.handle(key(KeyCode::Tab), &mut cfg);
        assert_eq!(sc.current(), Section::Tabs);
        assert_eq!(
            sc.handle(key(KeyCode::Char(' ')), &mut cfg),
            SettingsOutcome::None
        );
        assert_eq!(cfg, TuiConfig::default());
        sc.handle(key(KeyCode::Left), &mut cfg);
        sc.handle(key(KeyCode::Left), &mut cfg);
        assert_eq!(sc.current(), Section::Appearance);
    }

    #[test]
    fn partial_group_turns_fully_on_then_off() {
        let mut cfg = TuiConfig::default();
        cfg.tools.set("subnet", true);
        assert_eq!(
            rows(Section::Tools, &cfg, None)[0].label(),
            "[-] Calc (1/14)"
        );
        assert!(apply(Item::Group(ToolGroup::Calc), &mut cfg));
        assert_eq!(
            rows(Section::Tools, &cfg, None)[0].label(),
            "[x] Calc (14/14)"
        );
        assert!(apply(Item::Group(ToolGroup::Calc), &mut cfg));
        assert_eq!(
            rows(Section::Tools, &cfg, None)[0].label(),
            "[ ] Calc (0/14)"
        );
    }

    #[test]
    fn latency_lists_gateway_and_watch() {
        let cfg = TuiConfig {
            watch: Some(vec!["10.0.0.1".into(), "host".into()]),
            ..TuiConfig::default()
        };
        let r = rows(Section::Latency, &cfg, Some("10.0.0.254"));
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].text, "Gateway (10.0.0.254)");
        assert_eq!(rows(Section::Latency, &cfg, None)[0].text, "Gateway (none)");
        assert_eq!(r[1].text, "10.0.0.1");
    }

    fn latency_screen() -> SettingsScreen {
        let mut sc = SettingsScreen::default();
        sc.open();
        sc.section = 3;
        sc
    }

    fn type_text(sc: &mut SettingsScreen, cfg: &mut TuiConfig, text: &str) {
        for c in text.chars() {
            sc.handle(key(KeyCode::Char(c)), cfg);
        }
    }

    #[test]
    fn add_edit_delete_targets() {
        let mut sc = latency_screen();
        let mut cfg = TuiConfig::default();
        // Add.
        assert_eq!(
            sc.handle(key(KeyCode::Char('a')), &mut cfg),
            SettingsOutcome::None
        );
        assert!(sc.text_focus());
        type_text(&mut sc, &mut cfg, " 10.0.0.5 ");
        assert_eq!(
            sc.handle(key(KeyCode::Enter), &mut cfg),
            SettingsOutcome::Changed
        );
        assert!(!sc.text_focus());
        assert_eq!(cfg.watch, Some(vec!["1.1.1.1".into(), "10.0.0.5".into()]));
        // The new row is selected; Enter edits it.
        assert_eq!(sc.sel[3], 2);
        sc.handle(key(KeyCode::Enter), &mut cfg);
        assert!(sc.text_focus());
        for _ in 0..8 {
            sc.handle(key(KeyCode::Backspace), &mut cfg);
        }
        type_text(&mut sc, &mut cfg, "nas");
        assert_eq!(
            sc.handle(key(KeyCode::Enter), &mut cfg),
            SettingsOutcome::Changed
        );
        assert_eq!(cfg.watch, Some(vec!["1.1.1.1".into(), "nas".into()]));
        // Esc and an empty text change nothing.
        sc.handle(key(KeyCode::Char('a')), &mut cfg);
        type_text(&mut sc, &mut cfg, "zzz");
        assert_eq!(
            sc.handle(key(KeyCode::Esc), &mut cfg),
            SettingsOutcome::None
        );
        assert!(sc.is_open() && !sc.text_focus());
        sc.handle(key(KeyCode::Char('a')), &mut cfg);
        assert_eq!(
            sc.handle(key(KeyCode::Enter), &mut cfg),
            SettingsOutcome::None
        );
        assert_eq!(cfg.watch, Some(vec!["1.1.1.1".into(), "nas".into()]));
        // Delete both; the gateway row cannot go.
        sc.sel[3] = 0;
        assert_eq!(
            sc.handle(key(KeyCode::Char('d')), &mut cfg),
            SettingsOutcome::None
        );
        sc.sel[3] = 2;
        assert_eq!(
            sc.handle(key(KeyCode::Char('d')), &mut cfg),
            SettingsOutcome::Changed
        );
        sc.sel[3] = 1;
        assert_eq!(
            sc.handle(key(KeyCode::Char('d')), &mut cfg),
            SettingsOutcome::Changed
        );
        assert_eq!(cfg.watch, Some(vec![]));
    }

    #[test]
    fn typing_digits_in_target_input_stays_in_settings() {
        let mut sc = latency_screen();
        let mut cfg = TuiConfig::default();
        sc.handle(key(KeyCode::Char('a')), &mut cfg);
        type_text(&mut sc, &mut cfg, "192.168.1.20,q");
        assert!(sc.is_open() && sc.current() == Section::Latency);
        assert_eq!(sc.edit.as_ref().unwrap().input.value(), "192.168.1.20,q");
        assert_eq!(cfg, TuiConfig::default());
        let s = draw_with(100, 14, |f| sc.render(f, f.area(), &cfg));
        assert!(s.contains("Add target: 192.168.1.20,q"), "{s}");
        assert!(s.contains("a add · Enter edit · d delete"), "{s}");
    }

    #[test]
    fn scrolls_to_keep_the_selection_visible() {
        let mut sc = SettingsScreen::default();
        sc.open();
        let cfg = TuiConfig::default();
        sc.section = 2;
        sc.sel[sc.section] = 21;
        let s = draw_with(100, 14, |f| sc.render(f, f.area(), &cfg));
        assert!(s.contains("Timer"), "{s}");
        assert!(!s.contains("Subnet"), "{s}");
    }
}
