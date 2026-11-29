//! The application: active tab, header, footer, size warning, help and placeholders.
//!
//! No I/O here: [`App::handle`] turns an [`Event`] into state changes and [`Effect`]s that
//! the main loop carries out, so every key and click is tested without a terminal.

use std::time::{Duration, Instant};

use avlt_core::config::TuiConfig;
use avlt_core::sys::format::Level;
use ratatui::Frame;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Style};
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

use super::event::Event;
use super::theme::{
    AMBER, BG, BLUE, CYAN, DIM, FAINT, FG, GREEN, MAGENTA, MIN_SIZE, SEL, graph_marker, level_color,
};
use super::widgets::panel;
#[cfg(test)]
use super::widgets::{InputOutcome, TextInput};
use crate::jobs::Runner;

/// How long a [`Notice`] replaces the footer keys.
pub const NOTICE_TIME: Duration = Duration::from_secs(4);

/// The eight screens, in header order (keys `1`–`8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Network,
    Scan,
    System,
    Audio,
    Video,
    Edid,
    Tools,
}

impl Tab {
    pub const ALL: [Tab; 8] = [
        Tab::Home,
        Tab::Network,
        Tab::Scan,
        Tab::System,
        Tab::Audio,
        Tab::Video,
        Tab::Edid,
        Tab::Tools,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Network => "Network",
            Tab::Scan => "Scan",
            Tab::System => "System",
            Tab::Audio => "Audio",
            Tab::Video => "Video",
            Tab::Edid => "EDID",
            Tab::Tools => "Tools",
        }
    }

    /// The tab of key `1`–`8`.
    pub fn from_digit(c: char) -> Option<Tab> {
        let n = usize::try_from(c.to_digit(10)?).ok()?;
        Tab::ALL.get(n.checked_sub(1)?).copied()
    }

    /// The tab's number in the header.
    fn number(self) -> usize {
        Tab::ALL.iter().position(|&t| t == self).unwrap_or(0) + 1
    }

    /// The color of the tab's area (panel titles).
    fn color(self) -> Color {
        match self {
            Tab::Home | Tab::Network | Tab::Tools => CYAN,
            Tab::Scan => GREEN,
            Tab::System => BLUE,
            Tab::Audio => MAGENTA,
            Tab::Video | Tab::Edid => AMBER,
        }
    }

    /// The CLI commands that cover the tab until its screen exists.
    fn cli_hint(self) -> &'static [&'static str] {
        match self {
            Tab::Home => &["avlt --help"],
            Tab::Network => &["avlt net --help"],
            Tab::Scan => &["avlt net scan"],
            Tab::System => &["avlt sys --help"],
            Tab::Audio => &["avlt sys audio"],
            Tab::Video => &["avlt sys monitors", "avlt ndi --help"],
            Tab::Edid => &["avlt edid --help"],
            Tab::Tools => &["avlt calc --help", "avlt media --help", "avlt util --help"],
        }
    }
}

/// Something only the main loop can do (I/O, leaving the loop).
// Copy, OpenUrl and RelaunchAdmin come from the screens and dialogs of Tasks 8-12.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Quit,
    Copy(String),
    OpenUrl(String),
    RelaunchAdmin,
}

/// A temporary message shown in place of the footer keys for [`NOTICE_TIME`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub level: Level,
}

/// What a screen gets when it handles an event: the runner to start jobs, whether the
/// process is elevated, and where to put effects and a notice.
// The screens of Tasks 9-12 read `runner` and `admin`.
#[allow(dead_code)]
pub struct Cx<'a> {
    pub runner: &'a Runner,
    pub admin: bool,
    pub effects: Vec<Effect>,
    pub notice: Option<Notice>,
}

/// The whole TUI state.
pub struct App {
    runner: Runner,
    admin: bool,
    tab: Tab,
    help: bool,
    /// How graphs are drawn (`[tui] graphs`, or by terminal).
    marker: Marker,
    /// Latency targets for Home (`[tui] watch`).
    // Read by Home in Task 10.
    #[allow(dead_code)]
    watch: Vec<String>,
    notice: Option<(Notice, Instant)>,
    /// Where each tab name was drawn in the header, for clicks.
    tab_areas: Vec<(Rect, Tab)>,
    host: String,
    /// A text field with the focus, standing in for the palette and screen fields of
    /// Tasks 8-12.
    #[cfg(test)]
    test_input: Option<TextInput>,
}

impl App {
    pub fn new(runner: Runner, config: TuiConfig, admin: bool) -> App {
        let wt_session = std::env::var_os("WT_SESSION").is_some();
        App {
            runner,
            admin,
            tab: Tab::Home,
            help: false,
            marker: graph_marker(config.graphs, wt_session),
            watch: config.watch,
            notice: None,
            tab_areas: Vec::new(),
            host: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "-".to_string()),
            #[cfg(test)]
            test_input: None,
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn tab(&self) -> Tab {
        self.tab
    }

    pub fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.help = false;
    }

    /// Shows `text` in the footer for [`NOTICE_TIME`].
    pub fn notify(&mut self, text: impl Into<String>, level: Level) {
        self.notice = Some((
            Notice {
                text: text.into(),
                level,
            },
            Instant::now(),
        ));
    }

    fn current_notice(&self) -> Option<&Notice> {
        self.notice
            .as_ref()
            .filter(|(_, at)| at.elapsed() < NOTICE_TIME)
            .map(|(n, _)| n)
    }

    /// A text field has the focus: then only `Esc`, `Enter` and `Ctrl+…` act globally
    /// (`Esc`/`Enter` close or submit the field); every other key types.
    pub fn text_focus(&self) -> bool {
        // The palette (Task 8) and the screens' fields (Tasks 10-12) report their focus here.
        #[cfg(test)]
        if self.test_input.is_some() {
            return true;
        }
        false
    }

    /// Gives the focus to a test text field.
    #[cfg(test)]
    pub fn focus_test_input(&mut self) {
        self.test_input = Some(TextInput::default());
    }

    /// Applies one event; returns what the main loop must do.
    pub fn handle(&mut self, ev: Event) -> Vec<Effect> {
        let mut fx = Vec::new();
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k, &mut fx),
            Event::Mouse(m) => self.on_mouse(m, &mut fx),
            Event::Tick => {
                if self.current_notice().is_none() {
                    self.notice = None;
                }
            }
            // Screens poll their jobs here (Task 9); a resize only needs the redraw.
            // The main loop ends on `InputError` before it gets here.
            Event::Key(_) | Event::Resize(..) | Event::Wake | Event::InputError(_) => {}
        }
        fx
    }

    fn on_key(&mut self, k: KeyEvent, fx: &mut Vec<Effect>) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Char('c') if ctrl => return fx.push(Effect::Quit),
            KeyCode::Char('p') if ctrl => return self.open_palette(),
            _ => {}
        }
        if self.text_focus() {
            return self.text_key(k);
        }
        if ctrl || alt {
            return;
        }
        if self.help {
            match k.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?') => self.help = false,
                KeyCode::Char('q') => fx.push(Effect::Quit),
                _ => {}
            }
            return;
        }
        match k.code {
            KeyCode::Char(c) if Tab::from_digit(c).is_some() => {
                if let Some(tab) = Tab::from_digit(c) {
                    self.set_tab(tab);
                }
            }
            KeyCode::Char(':') => self.open_palette(),
            KeyCode::Char('?') => self.help = true,
            // Task 8 asks first when jobs are running.
            KeyCode::Char('q') => fx.push(Effect::Quit),
            // The active screen gets every other key (Tasks 9-12).
            _ => {}
        }
    }

    /// `Ctrl+P` / `:`: the command palette of Task 8 opens here.
    fn open_palette(&mut self) {}

    /// A key for the field with the focus.
    fn text_key(&mut self, k: KeyEvent) {
        #[cfg(test)]
        if let Some(input) = &mut self.test_input
            && matches!(input.handle(k), InputOutcome::Submit | InputOutcome::Cancel)
        {
            self.test_input = None;
        }
        #[cfg(not(test))]
        let _ = k;
    }

    fn on_mouse(&mut self, m: MouseEvent, fx: &mut Vec<Effect>) {
        if m.kind == MouseEventKind::Down(MouseButton::Left) {
            let at = Position::new(m.column, m.row);
            if let Some(&(_, tab)) = self.tab_areas.iter().find(|(r, _)| r.contains(at)) {
                return self.set_tab(tab);
            }
        }
        let mut cx = Cx {
            runner: &self.runner,
            admin: self.admin,
            effects: Vec::new(),
            notice: None,
        };
        // The active screen gets the event here: `screen.on_mouse(m, &mut cx)` (Tasks 10-12).
        // The placeholders have nothing to click.
        let _ = (&m, &mut cx);
        let Cx {
            effects, notice, ..
        } = cx;
        fx.extend(effects);
        if let Some(n) = notice {
            self.notify(n.text, n.level);
        }
    }

    /// Draws the whole screen.
    pub fn render(&mut self, f: &mut Frame) {
        let area = f.area();
        f.render_widget(Block::new().style(Style::new().bg(BG).fg(FG)), area);
        self.tab_areas.clear();
        if area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1 {
            return render_size_warning(f, area);
        }
        let [header, _, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(area);
        self.render_header(f, header);
        render_placeholder(f, body, self.tab);
        if self.help {
            self.render_help(f, body);
        }
        self.render_footer(f, footer);
    }

    fn render_header(&mut self, f: &mut Frame, area: Rect) {
        let mut spans = vec![
            Span::styled(" ◆ avlt ", Style::new().fg(BG).bg(CYAN).bold()),
            Span::raw("  "),
        ];
        let mut x = area.x + line_width(&spans);
        for tab in Tab::ALL {
            let n = tab.number();
            let start = spans.len();
            if tab == self.tab {
                spans.push(Span::styled(
                    format!(" {n} {} ", tab.title()),
                    Style::new().fg(CYAN).bg(SEL).bold(),
                ));
            } else {
                spans.push(Span::styled(format!(" {n}"), Style::new().fg(CYAN)));
                spans.push(Span::styled(
                    format!(" {} ", tab.title()),
                    Style::new().fg(DIM),
                ));
            }
            let w = line_width(&spans[start..]);
            self.tab_areas.push((Rect::new(x, area.y, w, 1), tab));
            spans.push(Span::raw(" "));
            x += w + 1;
        }
        let left = line_width(&spans);
        f.render_widget(Paragraph::new(Line::from(spans)), area);

        // Right side: drop the host name, then everything, when the tabs leave no room.
        let room = area.width.saturating_sub(left + 1);
        let sep = || Span::styled("  ·  ", Style::new().fg(FAINT));
        let clock = Span::styled(
            format!("{} ", chrono::Local::now().format("%H:%M:%S")),
            Style::new().fg(DIM),
        );
        let (dot, who) = if self.admin {
            (GREEN, "Administrator")
        } else {
            (DIM, "Standard user")
        };
        let user = [
            Span::styled("● ", Style::new().fg(dot)),
            Span::styled(who, Style::new().fg(FG)),
        ];
        let full = [
            vec![Span::styled(self.host.clone(), Style::new().fg(FG)), sep()],
            user.to_vec(),
            vec![sep(), clock.clone()],
        ]
        .concat();
        let short = [user.to_vec(), vec![sep(), clock.clone()]].concat();
        let right = [full, short, vec![clock]]
            .into_iter()
            .find(|s| line_width(s) <= room);
        if let Some(right) = right {
            f.render_widget(Paragraph::new(Line::from(right).right_aligned()), area);
        }
    }

    fn render_footer(&self, f: &mut Frame, area: Rect) {
        if let Some(n) = self.current_notice() {
            let line = Line::from(vec![
                Span::raw(" "),
                Span::styled(n.text.clone(), Style::new().fg(level_color(n.level)).bold()),
            ]);
            return f.render_widget(Paragraph::new(line), area);
        }
        let keys: &[(&str, &str)] = if self.help {
            &[("Esc", "close"), ("q", "quit")]
        } else {
            // The active screen's keys join these (Task 8: `screen_keys()`).
            &[("1-8", "tab"), ("?", "help"), ("q", "quit")]
        };
        let mut spans = vec![Span::raw(" ")];
        for (k, d) in keys {
            spans.push(Span::styled(
                format!(" {k} "),
                Style::new().fg(BG).bg(DIM).bold(),
            ));
            spans.push(Span::styled(format!(" {d}   "), Style::new().fg(DIM)));
        }
        f.render_widget(Paragraph::new(Line::from(spans)), area);
        let right = Line::from(vec![
            Span::styled("Ctrl+P ", Style::new().fg(CYAN)),
            Span::styled("commands ", Style::new().fg(DIM)),
        ]);
        f.render_widget(Paragraph::new(right.right_aligned()), area);
    }

    /// The `?` overlay with the global keys (Task 8 adds the active screen's keys).
    fn render_help(&self, f: &mut Frame, body: Rect) {
        let keys = [
            ("1-8", "Switch tab (or click its name)"),
            ("Ctrl+P  :", "Command palette"),
            ("?", "This help"),
            ("q", "Quit"),
            ("Ctrl+C", "Quit, even while typing"),
        ];
        let mut lines: Vec<Line> = keys
            .iter()
            .map(|(k, d)| {
                Line::from(vec![
                    Span::styled(format!("{k:<12}"), Style::new().fg(CYAN).bold()),
                    Span::styled(*d, Style::new().fg(FG)),
                ])
            })
            .collect();
        let graphs = if self.marker == Marker::Braille {
            "braille"
        } else {
            "half blocks"
        };
        lines.push(Line::default());
        lines.push(Line::from(vec![
            Span::styled("Graphs: ", Style::new().fg(DIM)),
            Span::styled(graphs, Style::new().fg(FG)),
            Span::styled("  ([tui] graphs in avlt.toml)", Style::new().fg(DIM)),
        ]));
        let h = u16::try_from(lines.len())
            .unwrap_or(u16::MAX)
            .saturating_add(2);
        let area = body.centered(Constraint::Length(60), Constraint::Length(h));
        f.render_widget(Clear, area);
        let block = panel("KEYS", CYAN, Some("Esc close")).style(Style::new().bg(BG).fg(FG));
        let inner = block.inner(area).inner(ratatui::layout::Margin::new(1, 0));
        f.render_widget(block, area);
        f.render_widget(Paragraph::new(lines), inner);
    }
}

/// Display width of some spans.
fn line_width(spans: &[Span]) -> u16 {
    u16::try_from(spans.iter().map(Span::width).sum::<usize>()).unwrap_or(u16::MAX)
}

/// The centered warning shown instead of the layout below [`MIN_SIZE`].
fn render_size_warning(f: &mut Frame, area: Rect) {
    let lines = vec![
        Line::from(Span::styled(
            format!("Enlarge the window ({}×{} min)", MIN_SIZE.0, MIN_SIZE.1),
            Style::new().fg(AMBER).bold(),
        )),
        Line::from(Span::styled(
            format!("Now {}×{}", area.width, area.height),
            Style::new().fg(DIM),
        )),
    ];
    let inner = area.centered_vertically(Constraint::Length(2));
    f.render_widget(Paragraph::new(lines).centered(), inner);
}

/// The panel of a tab whose screen is not built yet: where to go meanwhile.
fn render_placeholder(f: &mut Frame, body: Rect, tab: Tab) {
    let mut lines = vec![
        Line::from(Span::styled(
            "Coming soon in the terminal UI.",
            Style::new().fg(FG).bold(),
        )),
        Line::from(vec![
            Span::styled("Use ", Style::new().fg(DIM)),
            Span::styled("avlt gui", Style::new().fg(CYAN)),
            Span::styled(" for now.", Style::new().fg(DIM)),
        ]),
        Line::default(),
        Line::from(Span::styled("From the command line:", Style::new().fg(DIM))),
    ];
    lines.push(Line::from(Span::styled(
        tab.cli_hint().join(" / "),
        Style::new().fg(CYAN),
    )));
    let h = u16::try_from(lines.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let area = body.centered(Constraint::Length(64), Constraint::Length(h));
    let block = panel(&tab.title().to_uppercase(), tab.color(), None);
    let inner = block.inner(area);
    f.render_widget(block, area);
    f.render_widget(Paragraph::new(lines).centered(), inner);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::jobs::{NoWake, Runner};
    use crate::tui::event::Event;
    use crate::tui::test_util::draw;
    use avlt_core::config::TuiConfig;

    fn app() -> App {
        let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        App::new(runner, TuiConfig::default(), false)
    }

    fn key(c: char) -> Event {
        Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
    }

    #[test]
    fn digits_switch_tabs() {
        let mut a = app();
        a.handle(key('3'));
        assert_eq!(a.tab(), Tab::Scan);
    }

    #[test]
    fn digits_ignored_with_text_focus() {
        let mut a = app();
        a.focus_test_input();
        assert!(a.text_focus());
        a.handle(key('3'));
        assert_eq!(a.tab(), Tab::Home);
    }

    #[test]
    fn q_quits() {
        let mut a = app();
        assert_eq!(a.handle(key('q')), vec![Effect::Quit]);
    }

    #[test]
    fn ctrl_c_always_quits() {
        let ctrl_c = || Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        let mut a = app();
        assert_eq!(a.handle(ctrl_c()), vec![Effect::Quit]);
        a.focus_test_input();
        assert_eq!(a.handle(ctrl_c()), vec![Effect::Quit]);
    }

    #[test]
    fn header_and_footer_render() {
        let mut a = app();
        let s = draw(&mut a, 170, 48);
        for want in ["◆ avlt", "1 Home", "8 Tools", "Ctrl+P"] {
            assert!(s.contains(want), "missing {want:?} in\n{s}");
        }
    }

    #[test]
    fn small_terminal_warning() {
        let mut a = app();
        a.handle(key('6'));
        let s = draw(&mut a, 99, 30);
        assert!(s.contains("Enlarge the window (100×30 min)"), "{s}");
        assert!(!s.contains("1 Home"), "{s}");
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("1 Home"), "{s}");
        assert_eq!(a.tab(), Tab::Video);
    }

    #[test]
    fn placeholder_shows_cli_hint() {
        let mut a = app();
        a.handle(key('2'));
        assert_eq!(a.tab(), Tab::Network);
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("avlt net --help"), "{s}");
        assert!(s.contains("Coming soon in the terminal UI."), "{s}");
    }

    #[test]
    #[ignore = "prints the screen: cargo test -p avlt show_screen -- --ignored --nocapture"]
    fn show_screen() {
        let mut a = app();
        println!("{}", draw(&mut a, 170, 48));
        a.handle(key('?'));
        println!("{}", draw(&mut a, 100, 30));
    }

    #[test]
    fn click_on_tab_name_switches() {
        let mut a = app();
        let s = draw(&mut a, 170, 48);
        let header = s.lines().next().unwrap();
        let at = header[..header.find("EDID").unwrap()].chars().count();
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: u16::try_from(at).unwrap(),
            row: 0,
            modifiers: KeyModifiers::NONE,
        };
        assert!(a.handle(Event::Mouse(click)).is_empty());
        assert_eq!(a.tab(), Tab::Edid);
    }

    #[test]
    fn notice_replaces_footer_keys() {
        let mut a = app();
        a.notify("Copied 192.168.1.71", Level::Good);
        let s = draw(&mut a, 170, 48);
        let last = s.lines().last().unwrap();
        assert!(last.contains("Copied 192.168.1.71"), "{last}");
        assert!(!last.contains("quit"), "{last}");
    }

    #[test]
    fn help_toggles() {
        let mut a = app();
        a.handle(key('?'));
        assert!(draw(&mut a, 170, 48).contains("Command palette"));
        a.handle(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(!draw(&mut a, 170, 48).contains("Command palette"));
    }

    #[test]
    fn tab_digits() {
        assert_eq!(Tab::from_digit('1'), Some(Tab::Home));
        assert_eq!(Tab::from_digit('8'), Some(Tab::Tools));
        assert_eq!(Tab::from_digit('0'), None);
        assert_eq!(Tab::from_digit('9'), None);
        assert_eq!(Tab::from_digit('a'), None);
        assert_eq!(Tab::Edid.title(), "EDID");
    }

    #[test]
    fn renders_at_all_sizes() {
        let mut a = app();
        for tab in Tab::ALL {
            a.set_tab(tab);
            for (w, h) in [(100, 30), (140, 40), (170, 48), (200, 60)] {
                draw(&mut a, w, h);
            }
        }
        a.handle(key('?'));
        for (w, h) in [(100, 30), (140, 40), (170, 48), (200, 60)] {
            draw(&mut a, w, h);
        }
    }
}
