//! The application: active tab, overlays (help, quit confirmation, command palette) and
//! event routing. The chrome around the screens is drawn by [`super::chrome`].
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
use ratatui::text::Line;
use ratatui::widgets::Block;

use super::chrome;
use super::event::Event;
use super::feeds::Feeds;
use super::palette::{Palette, Target};
use super::screen::{Placeholder, Screen};
use super::theme::{AMBER, BG, BLUE, CYAN, DIM, FG, GREEN, MAGENTA, MIN_SIZE, graph_marker};
use super::widgets::Confirm;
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
    pub fn number(self) -> usize {
        Tab::ALL.iter().position(|&t| t == self).unwrap_or(0) + 1
    }

    /// The color of the tab's area (panel titles).
    pub fn color(self) -> Color {
        match self {
            Tab::Home | Tab::Network | Tab::Tools => CYAN,
            Tab::Scan => GREEN,
            Tab::System => BLUE,
            Tab::Audio => MAGENTA,
            Tab::Video | Tab::Edid => AMBER,
        }
    }

    /// The CLI commands that cover the tab until its screen exists.
    pub fn cli_hint(self) -> &'static [&'static str] {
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
// Copy, OpenUrl and RelaunchAdmin come from the screens and dialogs of Tasks 10-12.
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
    /// The `?` overlay is open.
    help: bool,
    /// "Quit avlt?", asked when `q` comes while jobs run.
    confirm_quit: Option<Confirm<Effect>>,
    pub(crate) palette: Palette,
    /// How graphs are drawn (`[tui] graphs`, or by terminal).
    marker: Marker,
    /// The live data the screens read (always running; not counted by [`App::busy`]).
    feeds: Feeds,
    notice: Option<(Notice, Instant)>,
    /// Where each tab name was drawn in the header, for clicks.
    tab_areas: Vec<(Rect, Tab)>,
    host: String,
    /// Pretends jobs are running, to test the quit confirmation before any screen runs
    /// jobs.
    #[cfg(test)]
    pub(crate) test_busy: bool,
}

impl App {
    /// The app with its live feeds started.
    pub fn new(runner: Runner, config: TuiConfig, admin: bool) -> App {
        let feeds = Feeds::start(&runner, &config);
        App::with_feeds(runner, config, admin, feeds)
    }

    /// The app over `feeds` as given (tests pass `Feeds::default()`, which reads nothing).
    pub(crate) fn with_feeds(runner: Runner, config: TuiConfig, admin: bool, feeds: Feeds) -> App {
        let wt_session = std::env::var_os("WT_SESSION").is_some();
        App {
            runner,
            admin,
            tab: Tab::Home,
            help: false,
            confirm_quit: None,
            palette: Palette::new(),
            marker: graph_marker(config.graphs, wt_session),
            feeds,
            notice: None,
            tab_areas: Vec::new(),
            host: std::env::var("COMPUTERNAME").unwrap_or_else(|_| "-".to_string()),
            #[cfg(test)]
            test_busy: false,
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

    /// The screen of `tab`. Every tab is a placeholder until Tasks 10-12 give it a
    /// screen (`Tab::Scan => &self.scan`, ...).
    fn screen_of(&self, tab: Tab) -> &dyn Screen {
        match tab {
            Tab::Home
            | Tab::Network
            | Tab::Scan
            | Tab::System
            | Tab::Audio
            | Tab::Video
            | Tab::Edid
            | Tab::Tools => &Placeholder,
        }
    }

    /// The active screen.
    pub fn screen(&self) -> &dyn Screen {
        self.screen_of(self.tab)
    }

    /// The shared live data.
    // The screens of Tasks 10-12 read it.
    #[allow(dead_code)]
    pub fn feeds(&self) -> &Feeds {
        &self.feeds
    }

    /// Stops the live feeds (at exit).
    pub fn stop(&mut self) {
        self.feeds.stop();
    }

    /// Some screen has jobs running that quitting would cut short. The always-on live
    /// feeds do not count.
    pub fn busy(&self) -> bool {
        #[cfg(test)]
        if self.test_busy {
            return true;
        }
        Tab::ALL.iter().any(|&t| self.screen_of(t).busy())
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

    /// A text field has the focus (the palette query, or a field of the active screen):
    /// then only `Esc`, `Enter` and `Ctrl+…` act globally (`Esc`/`Enter` close or submit
    /// the field); every other key types.
    pub fn text_focus(&self) -> bool {
        self.palette.is_open() || self.screen().text_focus()
    }

    /// Applies one event; returns what the main loop must do.
    pub fn handle(&mut self, ev: Event) -> Vec<Effect> {
        let mut fx = Vec::new();
        // Every event (a `Wake` above all) brings the feeds' new samples in.
        self.feeds.poll();
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k, &mut fx),
            Event::Mouse(m) => self.on_mouse(m, &mut fx),
            Event::Tick => {
                self.feeds.on_tick(Instant::now(), &self.runner);
                if self.current_notice().is_none() {
                    self.notice = None;
                }
            }
            // A resize only needs the redraw. The main loop ends on `InputError` before
            // it gets here.
            Event::Key(_) | Event::Resize(..) | Event::Wake | Event::InputError(_) => {}
        }
        fx
    }

    /// Keys go, in order, to: `Ctrl+C`/`Ctrl+P` (always), the palette, the quit dialog,
    /// the help, a focused text field of the screen, the global keys, the screen.
    fn on_key(&mut self, k: KeyEvent, fx: &mut Vec<Effect>) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Char('c') if ctrl => return fx.push(Effect::Quit),
            KeyCode::Char('p') if ctrl => return self.open_palette(),
            _ => {}
        }
        if self.palette.is_open() {
            if let Some(target) = self.palette.handle(k) {
                self.go_to(target);
            }
            return;
        }
        if let Some(dialog) = &mut self.confirm_quit {
            let answer = dialog.handle(k);
            return self.close_quit_dialog(answer, fx);
        }
        // The palette took its keys above: this is a field of the screen.
        if self.text_focus() {
            return self.screen_key(k, fx);
        }
        if ctrl || alt {
            return;
        }
        if self.help {
            match k.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('?') => self.help = false,
                KeyCode::Char('q') => self.request_quit(fx),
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
            KeyCode::Char('q') => self.request_quit(fx),
            KeyCode::Char('r') => self.feeds.refresh_all(&self.runner),
            _ => self.screen_key(k, fx),
        }
    }

    /// A key for the active screen. The placeholders take none; the screens of Tasks
    /// 10-12 get it here with a [`Cx`].
    fn screen_key(&mut self, k: KeyEvent, fx: &mut Vec<Effect>) {
        let _ = (k, fx);
    }

    /// `q`: quits, after asking when jobs are running.
    fn request_quit(&mut self, fx: &mut Vec<Effect>) {
        if !self.busy() {
            return fx.push(Effect::Quit);
        }
        self.help = false;
        self.confirm_quit = Some(Confirm::new(
            "Quit avlt?",
            vec![
                Line::styled("Jobs are still running.", Style::new().fg(FG)),
                Line::styled("Quitting stops them.", Style::new().fg(DIM)),
            ],
            "Quit",
            Effect::Quit,
        ));
    }

    /// Applies the quit dialog's answer: closed on either, the effect on confirm.
    fn close_quit_dialog(&mut self, answer: Option<Option<Effect>>, fx: &mut Vec<Effect>) {
        if let Some(confirmed) = answer {
            self.confirm_quit = None;
            fx.extend(confirmed);
        }
    }

    /// `Ctrl+P` / `:`: opens the palette with the screens' entries (a no-op when open).
    fn open_palette(&mut self) {
        if self.palette.is_open() {
            return;
        }
        let entries = Tab::ALL
            .iter()
            .flat_map(|&t| self.screen_of(t).palette_entries())
            .collect();
        self.palette.set_screen_entries(entries);
        self.help = false;
        self.palette.open();
    }

    /// Goes where a palette entry points.
    fn go_to(&mut self, target: Target) {
        match target {
            Target::Tab(tab) => self.set_tab(tab),
            // Scan and EDID select the host / display once they exist (Tasks 10, 12).
            Target::Host(_) => self.set_tab(Tab::Scan),
            Target::Display(_) => self.set_tab(Tab::Edid),
            Target::Action(action) => match action {},
        }
    }

    fn on_mouse(&mut self, m: MouseEvent, fx: &mut Vec<Effect>) {
        if self.palette.is_open() {
            if let Some(target) = self.palette.on_mouse(m) {
                self.go_to(target);
            }
            return;
        }
        if let Some(dialog) = &mut self.confirm_quit {
            let answer = dialog.on_mouse(m);
            return self.close_quit_dialog(answer, fx);
        }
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

    /// Draws the whole screen, overlays last: help, quit dialog, palette.
    pub fn render(&mut self, f: &mut Frame) {
        let area = f.area();
        f.render_widget(Block::new().style(Style::new().bg(BG).fg(FG)), area);
        self.tab_areas.clear();
        if area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1 {
            return chrome::render_size_warning(f, area);
        }
        let [header, _, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(area);
        self.tab_areas = chrome::render_header(f, header, self.tab, &self.host, self.admin);
        chrome::render_placeholder(f, body, self.tab);
        let keys = self.screen().screen_keys();
        chrome::render_footer(f, footer, self.current_notice(), keys, self.help);
        if self.help {
            chrome::render_help(f, body, self.tab, self.screen().screen_keys(), self.marker);
        }
        if let Some(dialog) = &mut self.confirm_quit {
            dialog.render(f, area);
        }
        if self.palette.is_open() {
            self.palette.render(f, area);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::jobs::{NoWake, Runner};
    use crate::tui::event::Event;
    use crate::tui::test_util::draw;
    use avlt_core::config::TuiConfig;

    /// An app whose feeds read nothing (no WMI, pings or HTTP in unit tests).
    fn app() -> App {
        let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        App::with_feeds(runner, TuiConfig::default(), false, Feeds::default())
    }

    fn key(c: char) -> Event {
        Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
    }

    fn code(code: KeyCode) -> Event {
        Event::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn ctrl_p() -> Event {
        Event::Key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL))
    }

    fn typed(a: &mut App, s: &str) {
        for c in s.chars() {
            assert!(a.handle(key(c)).is_empty(), "typing {c:?}");
        }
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
        a.handle(ctrl_p());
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
        a.handle(ctrl_p());
        assert_eq!(a.handle(ctrl_c()), vec![Effect::Quit]);
    }

    // The one App test with real feeds; Linux answers Unsupported at once.
    #[cfg(not(windows))]
    #[test]
    fn live_feeds_fill_on_events_and_are_not_busy() {
        let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        let mut a = App::new(runner, TuiConfig::default(), false);
        let end = Instant::now() + Duration::from_secs(2);
        while a.feeds().telemetry.failed().is_none() && Instant::now() < end {
            a.handle(Event::Tick);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            a.feeds().telemetry.failed(),
            Some(crate::tui::feeds::UNSUPPORTED)
        );
        assert!(a.handle(key('r')).is_empty());
        assert!(!a.busy(), "the live feeds do not count as busy");
        assert_eq!(a.handle(key('q')), vec![Effect::Quit]);
        a.stop();
        a.handle(Event::Tick);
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
        a.handle(code(KeyCode::Esc));
        a.test_busy = true;
        a.handle(key('q'));
        println!("{}", draw(&mut a, 170, 48));
        a.handle(code(KeyCode::Esc));
        a.handle(ctrl_p());
        typed(&mut a, "sub");
        println!("{}", draw(&mut a, 170, 48));
        a.handle(code(KeyCode::Esc));
        a.handle(ctrl_p());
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
    fn palette_typing_q_does_not_quit() {
        let mut a = app();
        a.handle(ctrl_p());
        assert!(a.handle(key('q')).is_empty());
        assert_eq!(a.palette.query(), "q");
        assert!(a.palette.is_open());
    }

    #[test]
    fn colon_opens_palette() {
        let mut a = app();
        a.handle(key(':'));
        assert!(a.palette.is_open());
        assert!(draw(&mut a, 170, 48).contains("COMMANDS"));
        a.handle(code(KeyCode::Esc));
        assert!(!a.palette.is_open());
        assert!(!a.text_focus());
    }

    #[test]
    fn palette_enter_navigates() {
        let mut a = app();
        a.handle(ctrl_p());
        typed(&mut a, "edid");
        assert!(a.handle(code(KeyCode::Enter)).is_empty());
        assert_eq!(a.tab(), Tab::Edid);
        assert!(!a.palette.is_open());
        assert!(!a.text_focus());
    }

    #[test]
    fn palette_recent() {
        let mut a = app();
        let mut ran = Vec::new();
        for q in ["edid", "net"] {
            a.handle(ctrl_p());
            typed(&mut a, q);
            ran.push(a.palette.selected().unwrap().title.clone());
            a.handle(code(KeyCode::Enter));
        }
        assert_eq!(a.tab(), Tab::Network);
        a.handle(ctrl_p());
        let s = draw(&mut a, 170, 48);
        let recent = s
            .lines()
            .find(|l| l.contains("Recent"))
            .unwrap_or_else(|| panic!("no Recent line in\n{s}"));
        let want = format!("Recent  {} · {}", ran[1], ran[0]);
        assert!(recent.contains(&want), "want {want:?} in {recent}");
        // The recent entries also lead the list.
        assert_eq!(a.palette.selected().unwrap().title, ran[1]);
    }

    #[test]
    fn palette_click_runs_entry() {
        let mut a = app();
        a.handle(ctrl_p());
        typed(&mut a, "tools");
        let s = draw(&mut a, 170, 48);
        let (y, line) = s
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains("▌"))
            .unwrap();
        let x = line[..line.find("Tools").unwrap()].chars().count();
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: u16::try_from(x).unwrap(),
            row: u16::try_from(y).unwrap(),
            modifiers: KeyModifiers::NONE,
        };
        a.handle(Event::Mouse(click));
        assert_eq!(a.tab(), Tab::Tools);
        assert!(!a.palette.is_open());
    }

    #[test]
    fn quit_asks_when_busy() {
        let mut a = app();
        a.test_busy = true;
        assert!(a.handle(key('q')).is_empty());
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("Quit avlt?"), "{s}");
        // Cancel by default.
        assert!(a.handle(code(KeyCode::Enter)).is_empty());
        assert!(!draw(&mut a, 170, 48).contains("Quit avlt?"));
        a.handle(key('q'));
        assert!(a.handle(key('3')).is_empty(), "the dialog takes the keys");
        assert_eq!(a.tab(), Tab::Home);
        assert_eq!(a.handle(key('y')), vec![Effect::Quit]);
        // From the help overlay too.
        let mut a = app();
        a.test_busy = true;
        a.handle(key('?'));
        assert!(a.handle(key('q')).is_empty());
        assert!(draw(&mut a, 170, 48).contains("Quit avlt?"));
    }

    #[test]
    fn dialogs_fit_small_terminal() {
        let mut a = app();
        a.test_busy = true;
        a.handle(key('q'));
        a.handle(ctrl_p());
        assert!(a.palette.is_open());
        let s = draw(&mut a, 100, 30);
        assert!(s.contains("COMMANDS"), "{s}");
        a.handle(code(KeyCode::Esc));
        let s = draw(&mut a, 100, 30);
        assert!(s.contains("Quit avlt?"), "{s}");
    }

    #[test]
    fn help_overlay() {
        let mut a = app();
        a.handle(key('?'));
        let s = draw(&mut a, 170, 48);
        assert!(
            s.lines()
                .any(|l| l.contains("Ctrl+P") && l.contains("Command palette")),
            "{s}"
        );
        let keys = a.screen().screen_keys();
        assert!(!keys.is_empty());
        for (k, d) in keys {
            assert!(
                s.contains(&format!("{k:<12}{d}")),
                "missing {k} {d} in\n{s}"
            );
        }
        let footer = s.lines().last().unwrap();
        assert!(
            footer.contains(" Esc ") && !footer.contains(" ? "),
            "{footer}"
        );
        a.handle(code(KeyCode::Esc));
        assert!(!draw(&mut a, 170, 48).contains("Command palette"));
    }

    #[test]
    fn footer_shows_screen_keys() {
        let mut a = app();
        let s = draw(&mut a, 170, 48);
        let last = s.lines().last().unwrap();
        for (k, d) in a.screen().screen_keys() {
            assert!(
                last.contains(&format!(" {k} ")) && last.contains(d),
                "{last}"
            );
        }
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
        a.handle(code(KeyCode::Esc));
        a.handle(ctrl_p());
        for (w, h) in [
            (40, 10),
            (99, 29),
            (100, 30),
            (140, 40),
            (170, 48),
            (200, 60),
        ] {
            draw(&mut a, w, h);
        }
    }
}
