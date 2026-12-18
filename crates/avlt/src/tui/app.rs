//! The application: active tab, overlays (help, quit confirmation, command palette) and
//! event routing. The chrome around the screens is drawn by [`super::chrome`].
//!
//! No I/O here: [`App::handle`] turns an [`Event`] into state changes and [`Effect`]s that
//! the main loop carries out, so every key and click is tested without a terminal.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use avlt_core::config::{SaveError, SaveOutcome, TuiConfig};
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
use super::palette::{Action, Entry, Palette, Target};
use super::screen::Screen;
use super::screens::audio::AudioScreen;
use super::screens::edid::EdidScreen;
use super::screens::home::{HomePanel, HomeScreen};
use super::screens::network::{NetPane, NetworkScreen};
use super::screens::scan::{ScanScreen, ScanState, start_scan};
use super::screens::settings::{SettingsOutcome, SettingsScreen};
use super::screens::system::SystemScreen;
use super::screens::tools::ToolsScreen;
use super::screens::video::{VideoPane, VideoScreen};
use super::theme::{AMBER, BG, BLUE, CYAN, DIM, FG, GREEN, MAGENTA, MIN_SIZE, graph_marker};
use super::visibility;
use super::widgets::{Confirm, is_altgr};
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
}

/// Shows the palette's tab and CLI entries the settings allow, numbering tabs by position.
fn refresh_palette_base(palette: &mut Palette, cfg: &TuiConfig) {
    palette.filter_base(|e| {
        if !visibility::target_visible(cfg, &e.target) {
            return None;
        }
        let mut e = e.clone();
        if let Target::Tab(t) = e.target
            && let Some(n) = visibility::tab_number(cfg, t)
        {
            e.detail = format!("Go to tab {n}");
        }
        Some(e)
    });
}

/// Renumbers the `(tab N)` that ends an entry's detail to the key its tab has now.
fn renumber_tab_suffix(cfg: &TuiConfig, e: &mut Entry) {
    let Some(start) = e.detail.rfind(" (tab ") else {
        return;
    };
    if !e.detail.ends_with(')') {
        return;
    }
    let Some(n) = visibility::target_tab(&e.target).and_then(|t| visibility::tab_number(cfg, t))
    else {
        return;
    };
    e.detail.truncate(start);
    e.detail.push_str(&format!(" (tab {n})"));
}

/// Puts on `into` what changed from `old` to `new`. The target list goes over only when
/// `into` still has the list the change was made on.
fn merge_change(old: &TuiConfig, new: &TuiConfig, into: &mut TuiConfig) {
    use avlt_core::config::{HomePanels, TabSet, ToolSet};
    for k in HomePanels::KEYS {
        if let Some(v) = new.home.get(k).filter(|&v| old.home.get(k) != Some(v)) {
            into.home.set(k, v);
        }
    }
    for k in TabSet::KEYS {
        if let Some(v) = new.tabs.get(k).filter(|&v| old.tabs.get(k) != Some(v)) {
            into.tabs.set(k, v);
        }
    }
    for k in ToolSet::KEYS {
        if let Some(v) = new.tools.get(k).filter(|&v| old.tools.get(k) != Some(v)) {
            into.tools.set(k, v);
        }
    }
    if new.graphs != old.graphs {
        into.graphs = new.graphs;
    }
    if new.watch != old.watch && into.watch == old.watch {
        into.watch.clone_from(&new.watch);
    }
}

/// Something only the main loop can do (I/O, leaving the loop).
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
    /// The traffic-light color; `None` for a plain, dimmed message.
    pub level: Option<Level>,
}

impl Notice {
    /// How much it matters: `Bad` > `Warn` > `Good` > a plain message.
    pub fn severity(&self) -> u8 {
        match self.level {
            None => 0,
            Some(Level::Good) => 1,
            Some(Level::Warn) => 2,
            Some(Level::Bad) => 3,
        }
    }

    /// The more severe of two notices; on a tie, `later`.
    pub fn most_severe(earlier: Option<Notice>, later: Option<Notice>) -> Option<Notice> {
        match (earlier, later) {
            (Some(e), Some(l)) => Some(if e.severity() > l.severity() { e } else { l }),
            (e, l) => l.or(e),
        }
    }
}

/// What a screen gets when it handles an event: the runner to start jobs, whether the
/// process is elevated, and where to put effects and a notice.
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
    /// The `[tui]` settings in force.
    config: TuiConfig,
    /// `avlt.toml` could not be read: Settings must not overwrite it.
    config_broken: bool,
    /// Where `avlt.toml` lives (set by the main loop; `None` in tests).
    config_dir: Option<PathBuf>,
    tab: Tab,
    /// The `?` overlay is open.
    help: bool,
    /// The Settings overlay.
    settings: SettingsScreen,
    /// [`App::handle`] is running, and a notice was already posted in it: see
    /// [`App::post`].
    in_event: bool,
    posted: bool,
    /// "Quit avlt?" (or "Relaunch as administrator?"), asked when `q` (or a relaunch)
    /// comes while jobs run.
    confirm_quit: Option<Confirm<Effect>>,
    pub(crate) palette: Palette,
    /// How graphs are drawn (`[tui] graphs`, or by terminal).
    marker: Marker,
    /// The live data the screens read (always running; not counted by [`App::busy`]).
    feeds: Feeds,
    /// The session's scan, shown by the Scan tab.
    scan_state: ScanState,
    home: HomeScreen,
    network: NetworkScreen,
    scan: ScanScreen,
    system: SystemScreen,
    audio: AudioScreen,
    video: VideoScreen,
    edid: EdidScreen,
    tools: ToolsScreen,
    /// The last draw was below [`MIN_SIZE`]: only the size warning is visible.
    too_small: bool,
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
    pub fn new(runner: Runner, config: TuiConfig, admin: bool, config_broken: bool) -> App {
        let feeds = Feeds::start(&runner, &config);
        let mut app = App::with_feeds(runner, config, admin, feeds);
        app.config_broken = config_broken;
        app
    }

    /// The app over `feeds` as given (tests pass `Feeds::default()`, which reads nothing).
    pub(crate) fn with_feeds(runner: Runner, config: TuiConfig, admin: bool, feeds: Feeds) -> App {
        let wt_session = std::env::var_os("WT_SESSION").is_some();
        let mut scan_state = ScanState::default();
        // Before the first event: the first draw already knows the adapter is loading.
        scan_state.follow_adapter(&feeds.adapter);
        let mut palette = Palette::new();
        refresh_palette_base(&mut palette, &config);
        let mut feeds = feeds;
        // Defaults apply from the start: the tools shown, NDI as set.
        feeds.ndi_on = visibility::ndi_on(&config);
        let mut tools = ToolsScreen::default();
        tools.set_visible(visibility::visible_tools(&config));
        let mut video = VideoScreen::default();
        video.set_ndi(feeds.ndi_on);
        let mut home = HomeScreen::default();
        home.set_visible(visibility::visible_home(&config));
        home.set_tabs(visibility::visible_tabs(&config));
        App {
            runner,
            admin,
            config: config.clone(),
            config_broken: false,
            config_dir: None,
            tab: Tab::Home,
            help: false,
            settings: SettingsScreen::default(),
            in_event: false,
            posted: false,
            confirm_quit: None,
            palette,
            marker: graph_marker(config.graphs, wt_session),
            feeds,
            scan_state,
            home,
            network: NetworkScreen::default(),
            scan: ScanScreen::default(),
            system: SystemScreen::default(),
            audio: AudioScreen::default(),
            video,
            edid: EdidScreen::default(),
            tools,
            too_small: false,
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

    /// Where Settings saves `avlt.toml` (the main loop passes the executable's folder).
    pub fn set_config_dir(&mut self, dir: PathBuf) {
        self.config_dir = Some(dir);
    }

    /// The `[tui]` settings in force.
    #[allow(dead_code)]
    pub fn config(&self) -> &TuiConfig {
        &self.config
    }

    /// Puts new settings in force: the palette and header follow them, and the app goes
    /// Home when the current tab is now hidden.
    pub fn apply_config(&mut self, cfg: TuiConfig) {
        let wt_session = std::env::var_os("WT_SESSION").is_some();
        self.marker = graph_marker(cfg.graphs, wt_session);
        self.config = cfg;
        self.tools
            .set_visible(visibility::visible_tools(&self.config));
        let ndi = visibility::ndi_on(&self.config);
        self.feeds.set_ndi(ndi, &self.runner);
        self.feeds.set_watch(&self.config, &self.runner);
        self.video.set_ndi(ndi);
        self.home
            .set_visible(visibility::visible_home(&self.config));
        self.home.set_tabs(visibility::visible_tabs(&self.config));
        refresh_palette_base(&mut self.palette, &self.config);
        if !visibility::tab_visible(&self.config, self.tab) {
            self.set_tab(Tab::Home);
        }
    }

    /// The tab of key `1`–`8`: the digit counts the shown tabs.
    fn tab_for_digit(&self, c: char) -> Option<Tab> {
        let n = usize::try_from(c.to_digit(10)?).ok()?;
        visibility::visible_tabs(&self.config)
            .get(n.checked_sub(1)?)
            .copied()
    }

    /// Switches to `tab`; a hidden one is not entered (a notice says how to show it).
    pub fn set_tab(&mut self, tab: Tab) {
        if !visibility::tab_visible(&self.config, tab) {
            self.post(Notice {
                text: format!("{} tab is hidden — press , to show it", tab.title()),
                level: None,
            });
            return;
        }
        if self.tab == Tab::Network && tab != Tab::Network {
            self.network.leave();
        }
        if self.tab == Tab::Scan && tab != Tab::Scan {
            self.scan.leave(&mut self.scan_state);
        }
        if self.tab == Tab::System && tab != Tab::System {
            self.system.leave();
        }
        if self.tab == Tab::Audio && tab != Tab::Audio {
            self.audio.leave();
        }
        if self.tab == Tab::Video && tab != Tab::Video {
            self.video.leave();
        }
        if self.tab == Tab::Edid && tab != Tab::Edid {
            self.edid.leave();
        }
        self.tab = tab;
        self.help = false;
    }

    /// The screen of `tab`.
    fn screen_of(&self, tab: Tab) -> &dyn Screen {
        match tab {
            Tab::Home => &self.home,
            Tab::Network => &self.network,
            Tab::Scan => &self.scan,
            Tab::System => &self.system,
            Tab::Audio => &self.audio,
            Tab::Video => &self.video,
            Tab::Edid => &self.edid,
            Tab::Tools => &self.tools,
        }
    }

    /// The active screen.
    pub fn screen(&self) -> &dyn Screen {
        self.screen_of(self.tab)
    }

    /// The shared live data.
    #[allow(dead_code)]
    pub fn feeds(&self) -> &Feeds {
        &self.feeds
    }

    /// The `?` help is open.
    #[cfg(test)]
    pub(crate) fn help_open(&self) -> bool {
        self.help
    }

    /// The session's scan.
    #[cfg(test)]
    pub(crate) fn scan_state_mut(&mut self) -> &mut ScanState {
        &mut self.scan_state
    }

    /// The Network screen.
    #[cfg(test)]
    pub(crate) fn network(&self) -> &NetworkScreen {
        &self.network
    }

    #[cfg(test)]
    pub(crate) fn network_mut(&mut self) -> &mut NetworkScreen {
        &mut self.network
    }

    /// The System screen.
    #[cfg(test)]
    pub(crate) fn system_mut(&mut self) -> &mut SystemScreen {
        &mut self.system
    }

    /// The Audio screen.
    #[cfg(test)]
    pub(crate) fn audio(&self) -> &AudioScreen {
        &self.audio
    }

    #[cfg(test)]
    pub(crate) fn audio_mut(&mut self) -> &mut AudioScreen {
        &mut self.audio
    }

    /// The Video screen.
    #[cfg(test)]
    pub(crate) fn video(&self) -> &VideoScreen {
        &self.video
    }

    #[cfg(test)]
    pub(crate) fn video_mut(&mut self) -> &mut VideoScreen {
        &mut self.video
    }

    /// The Tools screen.
    #[cfg(test)]
    pub(crate) fn tools(&self) -> &ToolsScreen {
        &self.tools
    }

    #[cfg(test)]
    pub(crate) fn tools_mut(&mut self) -> &mut ToolsScreen {
        &mut self.tools
    }

    /// The Scan screen.
    #[cfg(test)]
    pub(crate) fn scan_screen(&self) -> (&ScanScreen, &ScanState) {
        (&self.scan, &self.scan_state)
    }

    /// What the palette lists besides tabs and CLI commands: the screens' entries and
    /// the scanned hosts.
    pub fn palette_entries(&self) -> Vec<Entry> {
        Tab::ALL
            .iter()
            .flat_map(|&t| self.screen_of(t).palette_entries())
            .chain(self.scan_state.palette_entries())
            .filter(|e| visibility::target_visible(&self.config, &e.target))
            .map(|mut e| {
                renumber_tab_suffix(&self.config, &mut e);
                e
            })
            .collect()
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
        self.scan_state.running || Tab::ALL.iter().any(|&t| self.screen_of(t).busy())
    }

    /// Shows `text` in the footer for [`NOTICE_TIME`].
    pub fn notify(&mut self, text: impl Into<String>, level: Level) {
        self.notice = Some((
            Notice {
                text: text.into(),
                level: Some(level),
            },
            Instant::now(),
        ));
    }

    /// Shows a screen's notice. Several in one event (two jobs ending together): the
    /// most severe stays, so a failure is never hidden behind a success.
    fn post(&mut self, n: Notice) {
        if self.in_event && self.posted {
            let cur = self.notice.take().map(|(c, _)| c);
            if let Some(keep) = Notice::most_severe(cur, Some(n)) {
                self.notice = Some((keep, Instant::now()));
            }
        } else {
            self.notice = Some((n, Instant::now()));
        }
        self.posted = self.in_event;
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
        self.palette.is_open() || self.settings.text_focus() || self.screen().text_focus()
    }

    /// Applies one event; returns what the main loop must do.
    pub fn handle(&mut self, ev: Event) -> Vec<Effect> {
        let mut fx = Vec::new();
        self.in_event = true;
        self.posted = false;
        // Every event (a `Wake` above all) brings the jobs' new results in.
        self.feeds.poll();
        self.scan_state.follow_adapter(&self.feeds.adapter);
        self.scan_state.poll();
        self.scan.poll(&mut self.scan_state);
        if let Some(n) = self.network.poll() {
            self.post(n);
        }
        self.network.follow(&self.feeds);
        if let Some(n) = self.system.poll() {
            self.post(n);
        }
        if let Some(n) = self.audio.poll() {
            self.post(n);
        }
        if let Some(n) = self.video.poll() {
            self.post(n);
        }
        if let Some(n) = self.edid.poll() {
            self.post(n);
        }
        if let Some(n) = self.tools.poll(&self.runner) {
            self.post(n);
        }
        self.edid.follow(&self.feeds);
        // A job that ends can open a screen dialog (an IP change's "Set …?"): never under
        // the help, where it would be drawn hidden and still take `y`.
        self.close_help_under_focus();
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k, &mut fx),
            Event::Mouse(m) => self.on_mouse(m, &mut fx),
            Event::Tick => {
                self.feeds.on_tick(Instant::now(), &self.runner);
                // The timer counts on every tab.
                if let Some(n) = self.tools.on_tick(Instant::now(), &self.runner) {
                    self.post(n);
                }
                if self.tab == Tab::Network {
                    self.network
                        .on_tick(Instant::now(), &self.feeds, &self.runner);
                }
                if self.tab == Tab::Scan {
                    self.scan
                        .on_tick(Instant::now(), &mut self.scan_state, &self.runner);
                }
                if self.tab == Tab::System {
                    self.system.on_tick(Instant::now(), &self.runner);
                }
                if self.tab == Tab::Video {
                    self.video.on_tick(&self.runner);
                }
                if self.tab == Tab::Edid {
                    self.edid.on_tick(&self.runner);
                }
                if self.current_notice().is_none() {
                    self.notice = None;
                }
            }
            // A resize only needs the redraw. The main loop ends on `InputError` before
            // it gets here.
            Event::Key(_) | Event::Resize(..) | Event::Wake | Event::InputError(_) => {}
        }
        self.close_help_under_focus();
        self.in_event = false;
        self.posted = false;
        fx
    }

    /// Closes the `?` help when the screen's dialog or text field has the focus: what
    /// takes the keys is always on top.
    fn close_help_under_focus(&mut self) {
        if self.help && self.screen().text_focus() {
            self.help = false;
        }
    }

    /// Keys go, in order, to: `Ctrl+C`/`Ctrl+P` (always), the palette, the quit dialog,
    /// the Settings overlay, a focused text field of the screen, the help, the global
    /// keys, the screen. While
    /// only the size warning is visible, nothing but `Ctrl+C` acts: no key reaches a
    /// hidden overlay or screen.
    ///
    /// `Ctrl+Alt` is AltGr on Windows: it types a char (`Ctrl+Alt+C` is not `Ctrl+C`). Out
    /// of a text field only its symbols act (`[`/`]`, `?`), never a letter or digit, so a
    /// real `Ctrl+Alt+letter` does not run a key.
    fn on_key(&mut self, k: KeyEvent, fx: &mut Vec<Effect>) {
        let altgr = is_altgr(k.modifiers);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL) && !altgr;
        let alt = k.modifiers.contains(KeyModifiers::ALT) && !altgr;
        match k.code {
            KeyCode::Char('c') if ctrl => return fx.push(Effect::Quit),
            _ if self.too_small => return,
            KeyCode::Char('p') if ctrl => return self.open_palette(),
            _ => {}
        }
        if self.palette.is_open() {
            if let Some(target) = self.palette.handle(k) {
                self.go_to(target, fx);
            }
            return;
        }
        if let Some(dialog) = &mut self.confirm_quit {
            let answer = dialog.handle(k);
            return self.close_quit_dialog(answer, fx);
        }
        if self.settings.is_open() {
            return self.settings_key(k);
        }
        // The palette took its keys above: this is a field of the screen.
        if self.text_focus() {
            return self.screen_key(k, fx);
        }
        let altgr_symbol = matches!(k.code, KeyCode::Char(c) if !c.is_alphanumeric());
        if ctrl || alt || (altgr && !altgr_symbol) {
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
            KeyCode::Char(c) if self.tab_for_digit(c).is_some() => {
                if let Some(tab) = self.tab_for_digit(c) {
                    self.set_tab(tab);
                }
            }
            KeyCode::Char(':') => self.open_palette(),
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char(',') => self.open_settings(),
            KeyCode::Char('q') => self.request_quit(fx),
            KeyCode::Char('r') => {
                self.feeds.refresh_all(&self.runner);
                self.network.refresh();
                self.system.refresh();
                self.video.refresh();
                self.edid.refresh();
            }
            _ => self.screen_key(k, fx),
        }
    }

    /// A key for the Settings overlay. Out of a text field only plain keys act (as in the
    /// help); a change is applied and saved.
    fn settings_key(&mut self, k: KeyEvent) {
        let altgr = is_altgr(k.modifiers);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL) && !altgr;
        let alt = k.modifiers.contains(KeyModifiers::ALT) && !altgr;
        if !self.settings.text_focus() && (ctrl || alt) {
            return;
        }
        let mut cfg = self.config.clone();
        if self.settings.handle(k, &mut cfg) == SettingsOutcome::Changed {
            self.settings_changed(cfg);
        }
    }

    /// Opens Settings, saying where a first save goes.
    fn open_settings(&mut self) {
        self.help = false;
        self.recheck_config();
        let note = if self.config_broken {
            Some("avlt.toml has an error: changes apply now but are not saved".to_string())
        } else {
            self.config_dir
                .as_ref()
                .filter(|d| !d.join("avlt.toml").exists())
                .map(|_| {
                    "The first change creates avlt.toml next to avlt.exe (portable mode)"
                        .to_string()
                })
        };
        self.settings.set_note(note);
        self.settings.open();
    }

    /// Re-reads a broken `avlt.toml`: once it loads, its `[tui]` comes into force and
    /// Settings may save again. Returns whether it is still broken.
    fn recheck_config(&mut self) -> bool {
        if !self.config_broken {
            return false;
        }
        let Some(dir) = &self.config_dir else {
            return true;
        };
        let Ok(loaded) = avlt_core::config::Config::load(dir) else {
            return true;
        };
        self.config_broken = false;
        self.settings.set_note(None);
        self.apply_config(loaded.tui);
        false
    }

    /// Puts the edited settings in force and writes them to `avlt.toml`, unless it is
    /// unreadable (then it is left alone) or unwritable (then the change stays for this
    /// session and a notice says so). `cfg` is the in-force settings with the change.
    fn settings_changed(&mut self, cfg: TuiConfig) {
        if self.config_broken {
            let old = self.config.clone();
            if self.recheck_config() {
                // Still broken: the change applies for this session only.
                self.apply_config(cfg);
                return self.post_config_broken();
            }
            // Fixed on disk: the change goes on top of the file's settings.
            let mut merged = self.config.clone();
            merge_change(&old, &cfg, &mut merged);
            return self.settings_changed(merged);
        }
        self.apply_config(cfg);
        let Some(dir) = &self.config_dir else {
            return;
        };
        match avlt_core::config::save_tui(dir, &self.config) {
            Ok(SaveOutcome::Created) => {
                self.settings.set_note(None);
                self.post(Notice {
                    text:
                        "Created avlt.toml next to avlt.exe (portable mode: output goes to _OUTPUT)"
                            .to_string(),
                    level: None,
                });
            }
            Ok(SaveOutcome::Updated) => {}
            Err(SaveError::Broken(_)) => self.post_config_broken(),
            Err(SaveError::Other(e)) => self.post(Notice {
                text: format!("Settings not saved: {e}"),
                level: Some(Level::Bad),
            }),
        }
    }

    /// The red "fix avlt.toml" notice (Settings did not save).
    fn post_config_broken(&mut self) {
        self.post(Notice {
            text: "avlt.toml has an error — fix it before changing settings".to_string(),
            level: Some(Level::Bad),
        });
    }

    /// A key for the active screen, with a [`Cx`].
    fn screen_key(&mut self, k: KeyEvent, fx: &mut Vec<Effect>) {
        let mut cx = Cx {
            runner: &self.runner,
            admin: self.admin,
            effects: Vec::new(),
            notice: None,
        };
        let mut goto = None;
        match self.tab {
            Tab::Home => goto = self.home.handle(k),
            Tab::Network => self.network.handle(k, &self.feeds, &mut cx),
            Tab::Scan => self.scan.handle(k, &mut self.scan_state, &mut cx),
            Tab::System => goto = self.system.handle(k, &self.feeds, &mut cx),
            Tab::Audio => self.audio.handle(k, &self.feeds, &mut cx),
            Tab::Video => self.video.handle(k, &self.feeds, &mut cx),
            Tab::Edid => self.edid.handle(k, &self.feeds, &mut cx),
            Tab::Tools => goto = self.tools.handle(k, &mut cx),
        }
        let Cx {
            effects, notice, ..
        } = cx;
        self.finish(effects, notice, fx);
        if let Some(tab) = goto {
            // System's `a` opens the audio services; Home's Audio panel the outputs.
            let from = self.tab;
            self.set_tab(tab);
            if self.tab != tab {
                // Hidden: the notice says so, and the hidden screen stays as it was.
                return;
            }
            if tab == Tab::Audio {
                self.audio.open(from == Tab::System);
            }
            // System's `m` opens the display mode; Home's Video panel the displays;
            // Tools' NDI entry NDI Launch.
            if tab == Tab::Video {
                self.video.open(if from == Tab::Tools {
                    VideoPane::NdiLaunch
                } else {
                    VideoPane::Displays
                });
                if from == Tab::System {
                    self.video.open_mode();
                }
            }
            // Home's Traffic and Latency panels open their pane.
            if tab == Tab::Network {
                self.network.open(match self.home.focus {
                    HomePanel::Traffic => NetPane::Traffic,
                    HomePanel::Latency => NetPane::Ping,
                    _ => NetPane::Info,
                });
            }
        }
    }

    /// Takes a screen's effects and shows its notice. A relaunch as administrator ends
    /// this process: while jobs run it asks first, as `q` does.
    fn finish(&mut self, effects: Vec<Effect>, notice: Option<Notice>, fx: &mut Vec<Effect>) {
        for effect in effects {
            if effect == Effect::RelaunchAdmin && self.busy() {
                self.ask_relaunch();
            } else {
                fx.push(effect);
            }
        }
        if let Some(n) = notice {
            self.post(n);
        }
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

    /// "Relaunch as administrator?" while jobs run: confirming relaunches (and quits).
    fn ask_relaunch(&mut self) {
        self.help = false;
        self.confirm_quit = Some(Confirm::new(
            "Relaunch as administrator?",
            vec![
                Line::styled("Jobs are still running.", Style::new().fg(FG)),
                Line::styled("Relaunch as administrator anyway?", Style::new().fg(FG)),
                Line::styled("Relaunching stops them.", Style::new().fg(DIM)),
            ],
            "Relaunch",
            Effect::RelaunchAdmin,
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
        let entries = self.palette_entries();
        self.palette.set_screen_entries(entries);
        self.help = false;
        self.palette.open();
    }

    /// Goes where a palette entry points. What changes the system only opens its screen
    /// or dialog here.
    pub(crate) fn go_to(&mut self, target: Target, fx: &mut Vec<Effect>) {
        if target != Target::Settings {
            self.settings.close();
        }
        match target {
            Target::Settings => self.open_settings(),
            Target::Tab(tab) => self.set_tab(tab),
            Target::Tool(tool) => {
                self.set_tab(Tab::Tools);
                self.tools.open(tool);
            }
            Target::Net(pane) => {
                self.set_tab(Tab::Network);
                self.network.open(pane);
            }
            Target::Video(pane) => {
                self.set_tab(Tab::Video);
                self.video.open(pane);
            }
            Target::Report(report) => {
                self.set_tab(Tab::System);
                self.system.open_report(report);
            }
            Target::Edid(view) => {
                self.set_tab(Tab::Edid);
                let mut cx = Cx {
                    runner: &self.runner,
                    admin: self.admin,
                    effects: Vec::new(),
                    notice: None,
                };
                self.edid.open(view, &self.feeds, &mut cx);
                let Cx {
                    effects, notice, ..
                } = cx;
                self.finish(effects, notice, fx);
            }
            Target::Host(ip) => {
                self.set_tab(Tab::Scan);
                self.scan.select_ip(ip, &mut self.scan_state);
            }
            Target::Display(index) => {
                self.set_tab(Tab::Edid);
                self.edid.leave();
                self.edid.select_display(index);
            }
            Target::Action(Action::Scan) => {
                self.set_tab(Tab::Scan);
                let mut cx = Cx {
                    runner: &self.runner,
                    admin: self.admin,
                    effects: Vec::new(),
                    notice: None,
                };
                start_scan(&mut self.scan_state, &mut cx);
                let Cx {
                    effects, notice, ..
                } = cx;
                self.finish(effects, notice, fx);
            }
            Target::Action(Action::Kill) => {
                self.set_tab(Tab::System);
                self.system.focus_table();
            }
            Target::Action(Action::Telemetry) => {
                self.set_tab(Tab::System);
                self.system.leave();
            }
            Target::Action(Action::FlushDns) => {
                // With Network hidden, `set_tab` explains and there is no pane to point at.
                if !visibility::tab_visible(&self.config, Tab::Network) {
                    return self.set_tab(Tab::Network);
                }
                self.set_tab(Tab::Network);
                self.network.open(NetPane::IpConfig);
                self.post(Notice {
                    text: "Press F to flush the DNS cache".into(),
                    level: None,
                });
            }
            Target::Action(Action::RestartAdapter) => {
                self.set_tab(Tab::Network);
                let mut cx = Cx {
                    runner: &self.runner,
                    admin: self.admin,
                    effects: Vec::new(),
                    notice: None,
                };
                self.network.request_restart(&mut cx);
                let Cx {
                    effects, notice, ..
                } = cx;
                self.finish(effects, notice, fx);
            }
            Target::Action(Action::AudioDevices) => {
                self.set_tab(Tab::Audio);
                self.audio.open(false);
            }
            Target::Action(Action::AudioServices) => {
                self.set_tab(Tab::Audio);
                self.audio.open(true);
            }
            Target::Action(Action::DisplayMode) => {
                self.set_tab(Tab::Video);
                self.video.open(VideoPane::Displays);
                self.video.open_mode();
            }
            Target::Action(Action::LaunchNdi(app)) => {
                self.set_tab(Tab::Video);
                self.video.open_launch(app);
            }
            Target::Action(Action::Cleanup) => {
                self.set_tab(Tab::System);
                self.system.focus_table();
                self.system.open_cleanup(&self.runner);
            }
            Target::Action(Action::Reports) => {
                self.set_tab(Tab::System);
                self.system.focus_table();
                self.system.open_reports();
            }
            Target::Action(Action::ExportEdid) => {
                self.set_tab(Tab::Edid);
                self.edid.leave();
                let mut cx = Cx {
                    runner: &self.runner,
                    admin: self.admin,
                    effects: Vec::new(),
                    notice: None,
                };
                self.edid.export_selected(&self.feeds, &mut cx);
                let Cx {
                    effects, notice, ..
                } = cx;
                self.finish(effects, notice, fx);
            }
        }
    }

    fn on_mouse(&mut self, m: MouseEvent, fx: &mut Vec<Effect>) {
        if self.too_small {
            return;
        }
        if self.palette.is_open() {
            if let Some(target) = self.palette.on_mouse(m) {
                self.go_to(target, fx);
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
                self.settings.close();
                return self.set_tab(tab);
            }
        }
        if self.settings.is_open() {
            let mut cfg = self.config.clone();
            if self.settings.on_mouse(m, &mut cfg) == SettingsOutcome::Changed {
                self.settings_changed(cfg);
            }
            return;
        }
        // The active screen.
        match self.tab {
            Tab::Home => self.home.on_mouse(m),
            Tab::Network => {
                let mut cx = Cx {
                    runner: &self.runner,
                    admin: self.admin,
                    effects: Vec::new(),
                    notice: None,
                };
                self.network.on_mouse(m, &self.feeds, &mut cx);
                let Cx {
                    effects, notice, ..
                } = cx;
                self.finish(effects, notice, fx);
            }
            Tab::Scan => self.scan.on_mouse(m, &mut self.scan_state),
            Tab::System => {
                let mut cx = Cx {
                    runner: &self.runner,
                    admin: self.admin,
                    effects: Vec::new(),
                    notice: None,
                };
                self.system.on_mouse(m, &self.feeds, &mut cx);
                let Cx {
                    effects, notice, ..
                } = cx;
                self.finish(effects, notice, fx);
            }
            Tab::Audio => {
                let mut cx = Cx {
                    runner: &self.runner,
                    admin: self.admin,
                    effects: Vec::new(),
                    notice: None,
                };
                self.audio.on_mouse(m, &self.feeds, &mut cx);
                let Cx {
                    effects, notice, ..
                } = cx;
                self.finish(effects, notice, fx);
            }
            Tab::Video => {
                let mut cx = Cx {
                    runner: &self.runner,
                    admin: self.admin,
                    effects: Vec::new(),
                    notice: None,
                };
                self.video.on_mouse(m, &self.feeds, &mut cx);
                let Cx {
                    effects, notice, ..
                } = cx;
                self.finish(effects, notice, fx);
            }
            Tab::Edid => self.edid.on_mouse(m, &self.feeds),
            Tab::Tools => {
                // A click on the NDI entry: Video → NDI Launch, as `Enter`.
                if self.tools.on_mouse(m) == Some(Tab::Video) {
                    self.set_tab(Tab::Video);
                    self.video.open(VideoPane::NdiLaunch);
                }
            }
        }
    }

    /// Draws the whole screen, overlays last: help, quit dialog, palette.
    pub fn render(&mut self, f: &mut Frame) {
        let area = f.area();
        f.render_widget(Block::new().style(Style::new().bg(BG).fg(FG)), area);
        self.tab_areas.clear();
        self.too_small = area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1;
        if self.too_small {
            return chrome::render_size_warning(f, area);
        }
        let [header, _, body, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
            Constraint::Length(1),
        ])
        .areas(area);
        self.tab_areas = chrome::render_header(
            f,
            header,
            &visibility::visible_tabs(&self.config),
            self.tab,
            &self.host,
            self.admin,
        );
        match self.tab {
            Tab::Home => {
                self.home.render(f, body, &self.feeds, self.marker);
            }
            Tab::Network => self.network.render(f, body, &self.feeds, self.marker),
            Tab::Scan => {
                self.scan
                    .render(f, body, &mut self.scan_state, &self.feeds, self.marker);
            }
            Tab::System => self.system.render(f, body, &self.feeds, self.marker),
            Tab::Audio => self.audio.render(f, body, &self.feeds),
            Tab::Video => self.video.render(f, body, &self.feeds),
            Tab::Edid => self.edid.render(f, body, &self.feeds),
            Tab::Tools => self.tools.render(f, body),
        }
        if self.settings.is_open() {
            self.settings
                .set_gateway(self.feeds.gateway().map(|g| g.to_string()));
            self.settings.render(f, body, &self.config);
        }
        let keys = self.screen().screen_keys();
        let tabs = visibility::visible_tabs(&self.config).len();
        let overlay: Option<&[(&str, &str)]> = if self.settings.is_open() {
            Some(&chrome::SETTINGS_FOOTER)
        } else if self.help {
            Some(&chrome::HELP_FOOTER)
        } else {
            None
        };
        chrome::render_footer(f, footer, self.current_notice(), keys, tabs, overlay);
        if self.help && !self.settings.is_open() {
            chrome::render_help(
                f,
                body,
                self.tab,
                tabs,
                self.screen().screen_keys(),
                self.marker,
            );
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
    use crate::tui::screens::tools::Tool;
    use crate::tui::test_util::draw;
    use avlt_core::config::TuiConfig;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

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

    /// AltGr is `Ctrl+Alt` on Windows: `Ctrl+Alt+C`/`Ctrl+Alt+P` are chars, not `Ctrl+C`
    /// quit or `Ctrl+P` palette; in the palette AltGr chars type.
    #[test]
    fn altgr_is_not_ctrl() {
        let altgr = |c| {
            Event::Key(KeyEvent::new(
                KeyCode::Char(c),
                KeyModifiers::CONTROL | KeyModifiers::ALT,
            ))
        };
        let mut a = app();
        assert!(a.handle(altgr('c')).is_empty(), "AltGr+c does not quit");
        assert!(a.handle(altgr('p')).is_empty());
        assert!(!a.palette.is_open(), "AltGr+p does not open the palette");
        // No letter or digit acts out of a field.
        assert!(a.handle(altgr('q')).is_empty());
        a.handle(altgr('3'));
        assert_eq!(a.tab(), Tab::Home);
        // A symbol does: `?` opens the help.
        a.handle(altgr('?'));
        assert!(a.help);
        a.handle(code(KeyCode::Esc));
        a.handle(ctrl_p());
        assert!(a.palette.is_open());
        for c in ['\\', '@', '€', 'c', 'p'] {
            assert!(a.handle(altgr(c)).is_empty());
        }
        assert_eq!(a.palette.query(), "\\@€cp");
        assert!(a.palette.is_open());
        // Ctrl or Alt alone do not type.
        a.handle(Event::Key(KeyEvent::new(
            KeyCode::Char('a'),
            KeyModifiers::ALT,
        )));
        a.handle(Event::Key(KeyEvent::new(
            KeyCode::Char('a'),
            KeyModifiers::CONTROL,
        )));
        assert_eq!(a.palette.query(), "\\@€cp");
    }

    // The one App test with real feeds; Linux answers Unsupported at once.
    #[cfg(not(windows))]
    #[test]
    fn live_feeds_fill_on_events_and_are_not_busy() {
        let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        let mut a = App::new(runner, TuiConfig::default(), false, false);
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
    fn tools_tab_renders() {
        let mut a = app_all_on();
        a.handle(key('8'));
        assert_eq!(a.tab(), Tab::Tools);
        let s = draw(&mut a, 170, 48);
        for want in [
            "TOOLS",
            "CALC",
            "MEDIA",
            "UTILITIES",
            "IPv4 subnet",
            "RESULT",
        ] {
            assert!(s.contains(want), "missing {want:?}\n{s}");
        }
        assert!(!s.contains("Coming soon"), "{s}");
    }

    #[test]
    #[ignore = "prints the screen: cargo test -p avlt show_screen -- --ignored --nocapture"]
    fn show_screen() {
        let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        let feeds = crate::tui::screens::sample::feeds();
        let mut a = App::with_feeds(runner, TuiConfig::default(), false, feeds);
        *a.scan_state_mut() = crate::tui::screens::sample::scan_state();
        println!("{}", draw(&mut a, 170, 48));
        a.handle(key('3'));
        a.go_to(
            Target::Host(std::net::Ipv4Addr::new(192, 168, 1, 71)),
            &mut Vec::new(),
        );
        println!("{}", draw(&mut a, 170, 48));
        println!("{}", draw(&mut a, 120, 30));
        a.handle(key('1'));
        println!("{}", draw(&mut a, 100, 30));
        println!("{}", draw(&mut a, 120, 40));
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
        a.handle(code(KeyCode::Esc));
        // System: the mockup's view, then the close dialog on chrome (row 5).
        a.system_mut().extras = crate::tui::screens::sample::system_extras();
        a.handle(key('4'));
        println!("{}", draw(&mut a, 170, 48));
        println!("{}", draw(&mut a, 100, 30));
        for _ in 0..5 {
            a.handle(code(KeyCode::Down));
        }
        draw(&mut a, 170, 48);
        a.handle(key('k'));
        println!("{}", draw(&mut a, 170, 48));
        a.handle(code(KeyCode::Esc));
        // Video: from System's `m` (the mode box open), then each pane wide and narrow.
        a.handle(key('m'));
        a.handle(code(KeyCode::Enter));
        println!("{}", draw(&mut a, 100, 30));
        a.handle(code(KeyCode::Esc));
        a.handle(code(KeyCode::Esc));
        a.video_mut().fill_sample();
        for pane in VideoPane::ALL {
            a.video_mut().open(pane);
            println!("{}", draw(&mut a, 170, 48));
            println!("{}", draw(&mut a, 100, 30));
        }
        a.handle(key('4'));
        // Audio: from System's `a` (services focused), wide and narrow, then the dialog.
        a.handle(key('a'));
        println!("{}", draw(&mut a, 170, 48));
        println!("{}", draw(&mut a, 100, 30));
        a.handle(code(KeyCode::Enter));
        println!("{}", draw(&mut a, 100, 30));
        a.handle(code(KeyCode::Esc));
        // EDID: the mockup's NovaStar, narrow, the compare box and the open field.
        a.go_to(Target::Display(3), &mut Vec::new());
        println!("{}", draw(&mut a, 170, 48));
        println!("{}", draw(&mut a, 120, 30));
        a.handle(key('d'));
        a.handle(code(KeyCode::Enter));
        println!("{}", draw(&mut a, 170, 48));
        a.handle(code(KeyCode::Esc));
        a.handle(key('o'));
        typed(&mut a, "C:\\EDID\\x.bin");
        println!("{}", draw(&mut a, 120, 30));
        a.handle(code(KeyCode::Esc));
        // Network: each built pane wide and narrow, then the targets field open.
        let sample_feeds = crate::tui::screens::sample::feeds();
        a.network_mut().fill_sample(&sample_feeds);
        a.handle(key('2'));
        for pane in NetPane::ALL {
            a.network_mut().open(pane);
            println!("{}", draw(&mut a, 170, 48));
            println!("{}", draw(&mut a, 100, 30));
        }
        a.network_mut().open(NetPane::Ping);
        a.handle(key('a'));
        println!("{}", draw(&mut a, 100, 30));
        a.handle(code(KeyCode::Esc));
        // IP config: the field edited, then the relaunch dialog (not elevated).
        a.network_mut().open(NetPane::IpConfig);
        a.handle(key('e'));
        a.handle(code(KeyCode::Right));
        println!("{}", draw(&mut a, 100, 30));
        a.handle(code(KeyCode::Enter));
        println!("{}", draw(&mut a, 170, 48));
        a.handle(code(KeyCode::Esc));
    }

    /// One `<span>` per cell, in a dark window frame (the mockup exporter's approach).
    fn buffer_html(buf: &ratatui::buffer::Buffer, title: &str) -> String {
        use ratatui::style::Modifier;
        let hex = |c: Color, def: Color| match if c == Color::Reset { def } else { c } {
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            _ => "#d0d8e2".to_string(),
        };
        let mut out = format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><style>\n\
body{{margin:0;background:#1b1f27;padding:28px;font-family:Inter,sans-serif}}\n\
.win{{display:inline-block;border-radius:10px;overflow:hidden;box-shadow:0 20px 60px rgba(0,0,0,.6);border:1px solid #2a313c}}\n\
.bar{{background:#1f2430;color:#9aa4b2;font-size:13px;padding:8px 14px;display:flex;gap:10px;align-items:center}}\n\
.tab{{background:#0a0d13;color:#d0d8e2;padding:4px 14px;border-radius:6px 6px 0 0}}\n\
.term{{background:#0a0d13;padding:10px 12px;font-family:'JetBrains Mono','DejaVu Sans Mono',monospace;font-size:14px;line-height:19px}}\n\
.r{{height:19px;white-space:pre;display:flex}}\n\
.r span{{display:inline-block;width:8.4px;text-align:center;overflow:visible}}\n\
</style></head><body><div class=\"win\"><div class=\"bar\"><span class=\"tab\">&gt;_ {title}</span><span style=\"margin-left:auto\">&#8212; &#9744; &#10005;</span></div><div class=\"term\">"
        );
        for y in 0..buf.area.height {
            out.push_str("<div class=\"r\">");
            for x in 0..buf.area.width {
                let c = &buf[(x, y)];
                let sym = if c.symbol().is_empty() {
                    " "
                } else {
                    c.symbol()
                };
                let sym = sym
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                let bold = if c.modifier.contains(Modifier::BOLD) {
                    "font-weight:700;"
                } else {
                    ""
                };
                out.push_str(&format!(
                    "<span style=\"color:{};background:{};{bold}\">{sym}</span>",
                    hex(c.fg, FG),
                    hex(c.bg, BG)
                ));
            }
            out.push_str("</div>");
        }
        out.push_str("</div></div></body></html>");
        out
    }

    /// Writes `home|network|scan|system|audio|video|edid|tools|settings.html` (170x48, sample data) into `$AVLT_SHOT_DIR`; a
    /// Playwright script turns them into `docs/tui/*.png`.
    #[test]
    #[ignore = "AVLT_SHOT_DIR=/some/dir cargo test -p avlt export_readme_screenshots -- --ignored"]
    fn export_readme_screenshots() {
        let dir = std::env::var("AVLT_SHOT_DIR").unwrap();
        let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        let feeds = crate::tui::screens::sample::feeds();
        let cfg = TuiConfig {
            graphs: Some(avlt_core::config::GraphStyle::Braille),
            ..crate::tui::test_util::all_on()
        };
        let mut a = App::with_feeds(runner, cfg, false, feeds);
        *a.scan_state_mut() = crate::tui::screens::sample::scan_state();
        a.system_mut().extras = crate::tui::screens::sample::system_extras();
        let shot = |a: &mut App, name: &str| {
            let mut term = Terminal::new(TestBackend::new(170, 48)).unwrap();
            term.draw(|f| a.render(f)).unwrap();
            let html = buffer_html(term.backend().buffer(), "avlt");
            std::fs::write(format!("{dir}/{name}.html"), html).unwrap();
        };
        a.network_mut()
            .fill_sample(&crate::tui::screens::sample::feeds());
        a.video_mut().fill_sample();
        shot(&mut a, "home");
        a.go_to(
            Target::Net(crate::tui::screens::network::NetPane::Ping),
            &mut Vec::new(),
        );
        shot(&mut a, "network");
        a.go_to(
            Target::Host(std::net::Ipv4Addr::new(192, 168, 1, 71)),
            &mut Vec::new(),
        );
        shot(&mut a, "scan");
        a.handle(key('4'));
        shot(&mut a, "system");
        a.handle(key('5'));
        shot(&mut a, "audio");
        a.go_to(
            Target::Video(crate::tui::screens::video::VideoPane::NdiCheck),
            &mut Vec::new(),
        );
        shot(&mut a, "video");
        a.go_to(Target::Display(3), &mut Vec::new());
        shot(&mut a, "edid");
        a.go_to(
            Target::Tool(crate::tui::screens::tools::Tool::Calc(
                crate::tui::screens::tools::calc::CalcKind::Ledwall,
            )),
            &mut Vec::new(),
        );
        shot(&mut a, "tools");
        // Leave the calculator form (a focused field would type the `,`), then open Settings.
        a.handle(code(KeyCode::Esc));
        a.handle(key(','));
        a.handle(code(KeyCode::Right));
        a.handle(code(KeyCode::Right));
        shot(&mut a, "settings");
    }

    #[test]
    fn edid_tab_renders_and_lists_keys() {
        let mut a = app();
        a.feeds = crate::tui::screens::sample::feeds();
        a.handle(key('7'));
        let s = draw(&mut a, 170, 48);
        for want in ["DISPLAYS", "CHECKS", "MODES", "HEX", "DELL U2723QE"] {
            assert!(s.contains(want), "missing {want}\n{s}");
        }
        let last = s.lines().last().unwrap();
        assert!(last.contains(" d ") && last.contains("compare"), "{last}");
        assert!(!s.contains("Coming soon"), "{s}");
        // `c` copies the selected display's report.
        let fx = a.handle(key('c'));
        assert!(
            matches!(fx.as_slice(), [Effect::Copy(t)] if t.contains("DELL U2723QE")),
            "{fx:?}"
        );
    }

    #[test]
    fn edid_open_field_takes_global_keys() {
        let mut a = app();
        a.handle(key('7'));
        a.handle(key('o'));
        assert!(a.text_focus());
        assert!(a.handle(key('q')).is_empty());
        a.handle(key('1'));
        assert_eq!(a.tab(), Tab::Edid);
        assert!(draw(&mut a, 170, 48).contains("q1"));
        a.handle(code(KeyCode::Esc));
        assert!(!a.text_focus());
        // Leaving the tab closes the field.
        a.handle(key('o'));
        a.handle(ctrl_p());
        typed(&mut a, "home");
        a.handle(code(KeyCode::Enter));
        assert_eq!(a.tab(), Tab::Home);
        a.handle(key('7'));
        assert!(!a.text_focus());
    }

    #[test]
    fn palette_display_selects_it_in_edid() {
        let mut a = app();
        a.feeds = crate::tui::screens::sample::feeds();
        // The palette takes its display entries from the feeds on every event.
        a.handle(Event::Wake);
        a.handle(ctrl_p());
        typed(&mut a, "novastar");
        assert_eq!(
            a.palette.selected().map(|e| e.target),
            Some(Target::Display(3))
        );
        a.handle(code(KeyCode::Enter));
        assert_eq!(a.tab(), Tab::Edid);
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("╭ NovaStar MCTRL4K "), "{s}");
        // The palette also offers "Export EDID" (not run here: it writes a file).
        assert!(
            a.palette_entries()
                .iter()
                .any(|e| e.target == Target::Action(Action::ExportEdid))
        );
    }

    #[test]
    fn system_tab_renders_and_lists_keys() {
        let mut a = app();
        a.handle(key('4'));
        assert_eq!(a.tab(), Tab::System);
        let s = draw(&mut a, 170, 48);
        for want in ["PROCESSES", "MEMORY & GPU", "DISKS & USB"] {
            assert!(s.contains(want), "missing {want}\n{s}");
        }
        let last = s.lines().last().unwrap();
        assert!(
            last.contains(" k ") && last.contains("close process"),
            "{last}"
        );
        assert!(!s.contains("Coming soon"), "{s}");
    }

    #[test]
    fn system_overlay_takes_the_keys() {
        let mut a = app();
        a.handle(key('4'));
        a.handle(key('i'));
        assert!(a.text_focus());
        assert!(draw(&mut a, 170, 48).contains("REPORTS"));
        // `1` and `q` stay in the overlay.
        assert!(a.handle(key('1')).is_empty());
        assert!(a.handle(key('q')).is_empty());
        assert_eq!(a.tab(), Tab::System);
        a.handle(code(KeyCode::Esc));
        assert!(!a.text_focus());
        a.handle(key('1'));
        assert_eq!(a.tab(), Tab::Home);
    }

    #[test]
    fn leaving_system_closes_its_boxes() {
        let mut a = app();
        let feeds = crate::tui::screens::sample::feeds();
        a.feeds = feeds;
        a.handle(key('4'));
        draw(&mut a, 170, 48);
        a.handle(code(KeyCode::Down));
        draw(&mut a, 170, 48);
        a.handle(key('k'));
        assert!(draw(&mut a, 170, 48).contains("Close process?"));
        // A click on a header tab leaves System: the dialog is cancelled.
        let s = draw(&mut a, 170, 48);
        let header = s.lines().next().unwrap();
        let at = header[..header.find("EDID").unwrap()].chars().count();
        a.handle(mouse(MouseEventKind::Down(MouseButton::Left), at, 0));
        assert_eq!(a.tab(), Tab::Edid);
        a.handle(key('4'));
        let s = draw(&mut a, 170, 48);
        assert!(!s.contains("Close process?"), "{s}");
        assert!(!a.text_focus());
        // A palette jump closes an overlay too.
        a.handle(key('i'));
        assert!(draw(&mut a, 170, 48).contains("REPORTS"));
        a.handle(ctrl_p());
        typed(&mut a, "home");
        a.handle(code(KeyCode::Enter));
        assert_eq!(a.tab(), Tab::Home);
        a.handle(key('4'));
        assert!(!draw(&mut a, 170, 48).contains("REPORTS"));
    }

    #[test]
    fn palette_system_actions() {
        let mut a = app();
        a.handle(ctrl_p());
        typed(&mut a, "system reports");
        assert_eq!(
            a.palette.selected().map(|e| e.target),
            Some(Target::Action(Action::Reports))
        );
        a.handle(code(KeyCode::Enter));
        assert_eq!(a.tab(), Tab::System);
        assert!(draw(&mut a, 170, 48).contains("REPORTS"));
        // "Close process": the table, with the overlay closed.
        a.handle(ctrl_p());
        typed(&mut a, "close process");
        assert_eq!(
            a.palette.selected().map(|e| e.target),
            Some(Target::Action(Action::Kill))
        );
        a.handle(code(KeyCode::Enter));
        assert_eq!(a.tab(), Tab::System);
        assert!(!a.text_focus());
        assert!(!draw(&mut a, 170, 48).contains("REPORTS"));
    }

    /// Runs the palette entry titled `title` (typed in full: it ranks first).
    fn run_entry(a: &mut App, title: &str) -> Vec<Effect> {
        a.handle(ctrl_p());
        typed(a, title);
        assert_eq!(
            a.palette.selected().map(|e| e.title.as_str()),
            Some(title),
            "{title}"
        );
        a.handle(code(KeyCode::Enter))
    }

    #[test]
    fn palette_actions_never_execute_destructive() {
        let mut a = app_all_on();
        // Flush DNS: Network on IP config, nothing started.
        assert!(run_entry(&mut a, "Flush DNS").is_empty());
        assert_eq!(a.tab(), Tab::Network);
        assert_eq!(a.network().pane(), NetPane::IpConfig);
        assert!(!a.busy(), "nothing runs");
        assert!(!a.text_focus(), "no dialog either");
        // Restart adapter: its dialog (not elevated: the relaunch one), nothing run.
        assert!(run_entry(&mut a, "Restart adapter").is_empty());
        assert_eq!(a.network().pane(), NetPane::IpConfig);
        assert!(a.network().dialog_open(), "the Confirm is open");
        assert!(!a.busy());
        a.handle(code(KeyCode::Esc));
        assert!(!a.network().dialog_open());
        assert!(!a.busy());
        // `net setip`: the form, nothing applied.
        assert!(run_entry(&mut a, "net setip").is_empty());
        assert_eq!(a.network().pane(), NetPane::IpConfig);
        assert!(!a.busy());
        // Audio services: the list focused, no restart dialog.
        assert!(run_entry(&mut a, "Audio services").is_empty());
        assert_eq!(a.tab(), Tab::Audio);
        assert_eq!(
            a.audio().focus(),
            crate::tui::screens::audio::AudioFocus::Services
        );
        assert!(!a.text_focus() && !a.busy());
        // Display mode: the mode box opens, no change runs.
        assert!(run_entry(&mut a, "Display mode").is_empty());
        assert_eq!(a.tab(), Tab::Video);
        assert!(a.video().mode.is_open());
        assert!(a.video().mode.confirm.is_none() && !a.busy());
        // Close process: the table, no dialog.
        assert!(run_entry(&mut a, "sys killp").is_empty());
        assert_eq!(a.tab(), Tab::System);
        assert!(!a.text_focus() && !a.busy());
        // An NDI app: Video → Launch with it selected, nothing launched.
        assert!(run_entry(&mut a, "Launch NDI Router").is_empty());
        assert_eq!(a.video().pane(), VideoPane::NdiLaunch);
        assert_eq!(
            a.video().launch_selected(),
            Some(avlt_platform::ndi::NdiApp::Router)
        );
        assert!(!a.video().launching() && !a.busy());
    }

    #[test]
    fn palette_new_actions_open_their_screen() {
        let mut a = app_all_on();
        for (title, tab) in [
            ("Ping", Tab::Network),
            ("Ports", Tab::Network),
            ("Speed test", Tab::Network),
            ("IP config", Tab::Network),
            ("NDI check", Tab::Video),
            ("LED wall", Tab::Tools),
            ("Weather", Tab::Tools),
            ("sys usb", Tab::System),
            ("sys tele", Tab::System),
            ("edid diff", Tab::Edid),
            ("ndi config", Tab::Video),
        ] {
            assert!(run_entry(&mut a, title).is_empty(), "{title}");
            assert_eq!(a.tab(), tab, "{title}");
            assert!(!a.busy(), "{title}");
        }
        assert!(run_entry(&mut a, "Ping").is_empty());
        assert_eq!(a.network().pane(), NetPane::Ping);
        assert!(run_entry(&mut a, "Speed test").is_empty());
        assert_eq!(a.network().pane(), NetPane::Speedtest);
        assert!(run_entry(&mut a, "NDI check").is_empty());
        assert_eq!(a.video().pane(), VideoPane::NdiCheck);
        // A report opens on it.
        assert!(run_entry(&mut a, "sys usb").is_empty());
        let s = draw(&mut a, 170, 48);
        assert!(
            s.contains("REPORTS") && s.contains("to read usb devices"),
            "{s}"
        );
    }

    #[test]
    fn palette_lists_every_tool_and_ndi_app() {
        let a = app_all_on();
        let entries: Vec<Entry> = a
            .palette
            .base
            .iter()
            .cloned()
            .chain(a.palette_entries())
            .collect();
        for tool in crate::tui::screens::tools::Tool::ALL {
            if tool == crate::tui::screens::tools::Tool::Ndi {
                continue;
            }
            assert!(
                entries
                    .iter()
                    .any(|e| e.target == Target::Tool(tool) && e.title == tool.title()),
                "{tool:?}"
            );
        }
        for app in avlt_platform::ndi::NdiApp::ALL {
            assert!(
                entries
                    .iter()
                    .any(|e| e.target == Target::Action(Action::LaunchNdi(app))),
                "{app:?}"
            );
        }
        for title in [
            "Ping",
            "Ports",
            "Speed test",
            "IP config",
            "Flush DNS",
            "Restart adapter",
            "Audio services",
            "Display mode",
            "NDI check",
        ] {
            assert!(entries.iter().any(|e| e.title == title), "{title}");
        }
    }

    #[test]
    fn no_placeholder_text() {
        let mut a = app();
        for tab in Tab::ALL {
            a.set_tab(tab);
            for (w, h) in [(170, 48), (100, 30)] {
                let s = draw(&mut a, w, h);
                assert!(!s.contains("Coming soon"), "{tab:?}\n{s}");
            }
        }
    }

    #[test]
    fn help_and_footer_list_every_pane_keys() {
        let mut a = app();
        let check = |a: &mut App, what: &str| {
            let keys = a.screen().screen_keys();
            assert!(!keys.is_empty(), "{what}");
            let s = draw(a, 170, 48);
            let footer = s.lines().last().unwrap_or_default().to_string();
            let (k, d) = keys[0];
            assert!(
                footer.contains(&format!(" {k} ")) && footer.contains(d),
                "{what}: {footer}"
            );
            // A focused form takes `?` as text: the help is not reachable there.
            if a.text_focus() {
                return;
            }
            a.handle(key('?'));
            let s = draw(a, 170, 48);
            for (k, d) in keys {
                assert!(s.contains(&format!("{k:<12}{d}")), "{what}: {k} {d}\n{s}");
            }
            a.handle(code(KeyCode::Esc));
        };
        a.set_tab(Tab::Network);
        for pane in NetPane::ALL {
            a.network_mut().open(pane);
            check(&mut a, &format!("{pane:?}"));
        }
        a.set_tab(Tab::Video);
        for pane in VideoPane::ALL {
            a.video_mut().open(pane);
            check(&mut a, &format!("{pane:?}"));
        }
        a.set_tab(Tab::Audio);
        for services in [false, true] {
            a.audio_mut().open(services);
            check(&mut a, &format!("audio {services}"));
        }
        for tool in crate::tui::screens::tools::Tool::ALL {
            a.go_to(Target::Tool(tool), &mut Vec::new());
            check(&mut a, &format!("{tool:?}"));
        }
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
        draw(&mut a, 170, 48);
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

    fn n(text: &str, level: Option<Level>) -> Notice {
        Notice {
            text: text.into(),
            level,
        }
    }

    #[test]
    fn most_severe_notice() {
        let pick = |a, b| Notice::most_severe(a, b).map(|n: Notice| n.text);
        let bad = || Some(n("bad", Some(Level::Bad)));
        let warn = || Some(n("warn", Some(Level::Warn)));
        let good = || Some(n("good", Some(Level::Good)));
        let plain = || Some(n("plain", None));
        assert_eq!(pick(bad(), good()).as_deref(), Some("bad"));
        assert_eq!(pick(good(), bad()).as_deref(), Some("bad"));
        assert_eq!(pick(warn(), good()).as_deref(), Some("warn"));
        assert_eq!(pick(plain(), good()).as_deref(), Some("good"));
        assert_eq!(pick(good(), plain()).as_deref(), Some("good"));
        assert_eq!(pick(None, plain()).as_deref(), Some("plain"));
        assert_eq!(pick(warn(), None).as_deref(), Some("warn"));
        assert_eq!(pick(None, None), None);
        // A tie: the later one.
        let later = Some(n("later", Some(Level::Good)));
        assert_eq!(pick(good(), later).as_deref(), Some("later"));
    }

    /// Notices posted in one event: the most severe stays. The next event starts afresh.
    #[test]
    fn one_event_keeps_the_most_severe_notice() {
        let mut a = app();
        a.in_event = true;
        a.post(n("Cannot restart the service: denied", Some(Level::Bad)));
        a.post(n("NDI Studio Monitor started", Some(Level::Good)));
        a.post(n("3 matches", None));
        a.post(n("Mode set; restart needed", Some(Level::Warn)));
        assert_eq!(
            a.current_notice().map(|n| n.text.as_str()),
            Some("Cannot restart the service: denied")
        );
        a.in_event = false;
        // A later event replaces it, even with a milder one.
        a.handle(Event::Wake);
        a.in_event = true;
        a.posted = false;
        a.post(n("Copied", Some(Level::Good)));
        assert_eq!(a.current_notice().map(|n| n.text.as_str()), Some("Copied"));
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("Copied"), "{s}");
    }

    /// Two jobs end before the same event: a failed service restart (Audio) and a mode
    /// change that worked (Video, polled after it). The failure stays on screen.
    #[test]
    fn failure_wins_over_a_later_success() {
        use crate::tui::screens::display_mode::ModeOps;
        use crate::tui::screens::sample;
        use crate::tui::screens::services::ServicesOps;
        use crate::tui::test_util::draw_with;
        use avlt_core::sys::model::ModeChange;

        let mut a = app();
        let feeds = sample::feeds();
        let r = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        let mut cx = Cx {
            runner: &r,
            admin: true,
            effects: Vec::new(),
            notice: None,
        };
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        let y = KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE);

        let svc = &mut a.audio_mut().services;
        use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
        static RESTARTED: AtomicBool = AtomicBool::new(false);
        static CHANGED: AtomicBool = AtomicBool::new(false);
        svc.ops = ServicesOps {
            restart: |_| {
                RESTARTED.store(true, SeqCst);
                Err(avlt_core::Error::Other("access denied".into()))
            },
        };
        svc.reset();
        svc.handle(enter, &feeds, &mut cx);
        draw_with(170, 48, |f| {
            svc.render(f, f.area(), &feeds, true);
            svc.render_dialog(f, f.area());
        });
        svc.handle(y, &feeds, &mut cx);
        assert!(svc.busy());

        let mode = &mut a.video_mut().mode;
        mode.ops = ModeOps {
            set_mode: |device, mode, _| {
                CHANGED.store(true, SeqCst);
                Ok(ModeChange {
                    device_name: device.into(),
                    mode,
                    test_only: false,
                    restart_required: false,
                })
            },
        };
        mode.open(None);
        for _ in 0..3 {
            mode.handle(enter, &feeds, &mut cx);
        }
        draw_with(170, 48, |f| mode.render(f, f.area(), &feeds));
        mode.handle(y, &feeds, &mut cx);
        assert!(mode.busy());

        let end = Instant::now() + Duration::from_secs(5);
        while !(RESTARTED.load(SeqCst) && CHANGED.load(SeqCst)) {
            assert!(Instant::now() < end, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Both results are in once the doubles return; one event polls them.
        std::thread::sleep(Duration::from_millis(100));
        a.handle(Event::Wake);
        assert!(!a.audio().services.busy() && !a.video().mode.busy());
        let shown = a.current_notice().cloned().unwrap();
        assert_eq!(shown.level, Some(Level::Bad), "{shown:?}");
        assert!(shown.text.contains("access denied"), "{shown:?}");
    }

    /// A screen's "Relaunch as administrator" goes straight out when idle; while jobs run
    /// it asks first, and only confirming relaunches.
    #[test]
    fn relaunch_asks_when_busy() {
        let mut a = app();
        let mut fx = Vec::new();
        a.finish(vec![Effect::RelaunchAdmin], None, &mut fx);
        assert_eq!(fx, vec![Effect::RelaunchAdmin]);

        a.test_busy = true;
        let mut fx = Vec::new();
        a.finish(vec![Effect::RelaunchAdmin], None, &mut fx);
        assert!(fx.is_empty(), "asks first");
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("Relaunch as administrator anyway?"), "{s}");
        assert!(s.contains("Jobs are still running."), "{s}");
        // Cancel by default; Esc cancels.
        assert!(a.handle(code(KeyCode::Enter)).is_empty());
        assert!(!draw(&mut a, 170, 48).contains("anyway?"));
        a.finish(vec![Effect::RelaunchAdmin], None, &mut Vec::new());
        draw(&mut a, 170, 48);
        assert!(a.handle(code(KeyCode::Esc)).is_empty());
        a.finish(vec![Effect::RelaunchAdmin], None, &mut Vec::new());
        draw(&mut a, 170, 48);
        assert_eq!(a.handle(key('y')), vec![Effect::RelaunchAdmin]);
        assert!(!draw(&mut a, 170, 48).contains("anyway?"));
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
        let s = draw(&mut a, 190, 48);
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
        let a = app();
        assert_eq!(a.tab_for_digit('1'), Some(Tab::Home));
        assert_eq!(a.tab_for_digit('8'), Some(Tab::Tools));
        assert_eq!(a.tab_for_digit('0'), None);
        assert_eq!(a.tab_for_digit('9'), None);
        assert_eq!(a.tab_for_digit('a'), None);
        assert_eq!(Tab::Edid.title(), "EDID");
    }

    fn all_on_cfg() -> TuiConfig {
        crate::tui::test_util::all_on()
    }

    fn app_all_on() -> App {
        let mut a = app();
        a.apply_config(all_on_cfg());
        a
    }

    fn audio_hidden() -> TuiConfig {
        let mut cfg = TuiConfig::default();
        cfg.tabs.audio = false;
        cfg
    }

    #[test]
    fn digits_follow_visible_tabs() {
        let mut a = app();
        a.apply_config(audio_hidden());
        a.handle(key('5'));
        assert_eq!(a.tab(), Tab::Video);
        a.handle(key('8'));
        assert_eq!(a.tab(), Tab::Video);
        a.handle(key('7'));
        assert_eq!(a.tab(), Tab::Tools);
    }

    #[test]
    fn hiding_current_tab_goes_home() {
        let mut a = app();
        a.set_tab(Tab::Audio);
        a.apply_config(audio_hidden());
        assert_eq!(a.tab(), Tab::Home);
    }

    #[test]
    fn hidden_tab_is_not_entered_and_explains() {
        let mut a = app();
        a.apply_config(audio_hidden());
        a.set_tab(Tab::Audio);
        assert_eq!(a.tab(), Tab::Home);
        let n = a.current_notice().unwrap();
        assert_eq!(n.text, "Audio tab is hidden — press , to show it");
        assert_eq!(n.level, None);
    }

    #[test]
    fn header_lists_only_visible_tabs() {
        let mut a = app();
        a.apply_config(audio_hidden());
        let s = draw(&mut a, 160, 48);
        let header = s.lines().next().unwrap();
        assert!(header.contains("5 Video"), "{header}");
        assert!(!header.contains("Audio"), "{header}");
    }

    #[test]
    fn click_on_renumbered_tab() {
        let mut a = app();
        a.apply_config(audio_hidden());
        let s = draw(&mut a, 160, 48);
        let header = s.lines().next().unwrap();
        let at = header[..header.find("Video").unwrap()].chars().count();
        a.handle(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: u16::try_from(at).unwrap(),
            row: 0,
            modifiers: KeyModifiers::NONE,
        }));
        assert_eq!(a.tab(), Tab::Video);
    }

    fn all_entries(a: &App) -> Vec<Entry> {
        a.palette
            .base
            .iter()
            .cloned()
            .chain(a.palette_entries())
            .collect()
    }

    #[test]
    fn palette_drops_hidden_targets() {
        let mut a = app();
        let entries = all_entries(&a);
        assert!(
            entries
                .iter()
                .all(|e| !matches!(e.target, Target::Tool(Tool::Calc(_))) && e.group != "ndi")
        );
        assert!(
            entries
                .iter()
                .any(|e| e.target == Target::Tool(Tool::Timer))
        );
        let before = entries;
        let mut cfg = TuiConfig::default();
        cfg.tabs.network = false;
        a.apply_config(cfg);
        let entries = all_entries(&a);
        assert!(
            entries
                .iter()
                .all(|e| visibility::target_tab(&e.target) != Some(Tab::Network))
        );
        // Flush DNS now targets the Network tab, so it goes with it.
        assert!(!entries.iter().any(|e| e.title == "net flushdns"));
        // Only the hidden tab's entries went: everything else is still offered.
        let removed = before.len() - entries.len();
        let network = before
            .iter()
            .filter(|e| visibility::target_tab(&e.target) == Some(Tab::Network))
            .count();
        assert!(network > 0);
        assert_eq!(removed, network);
        assert!(entries.iter().any(|e| e.target == Target::Tab(Tab::Video)));
        // Tab entries are numbered by position.
        let video = entries
            .iter()
            .find(|e| e.target == Target::Tab(Tab::Video))
            .unwrap();
        assert_eq!(video.detail, "Go to tab 5");
        // Details that name a tab name its key now: System is 3, Tools 7.
        let suffix = |tab: Tab| {
            entries
                .iter()
                .filter(|e| visibility::target_tab(&e.target) == Some(tab))
                .filter(|e| e.detail.contains("(tab "))
                .map(|e| e.detail.clone())
                .collect::<Vec<_>>()
        };
        let (sys, tools) = (suffix(Tab::System), suffix(Tab::Tools));
        assert!(!sys.is_empty() && !tools.is_empty());
        assert!(sys.iter().all(|d| d.ends_with(" (tab 3)")), "{sys:?}");
        assert!(tools.iter().all(|d| d.ends_with(" (tab 7)")), "{tools:?}");
        assert!(
            entries
                .iter()
                .all(|e| e.detail.matches("(tab ").count() <= 1)
        );
    }

    #[test]
    fn target_tab_matches_go_to() {
        let mut a = app_all_on();
        for e in all_entries(&a) {
            a.set_tab(Tab::Home);
            let t = visibility::target_tab(&e.target);
            a.go_to(e.target, &mut Vec::new());
            // `None`: the target acts in place and stays on the tab it was run from.
            assert_eq!(a.tab(), t.unwrap_or(Tab::Home), "{}", e.title);
        }
    }

    fn without_tools(mut cfg: TuiConfig) -> TuiConfig {
        for k in avlt_core::config::ToolSet::KEYS {
            cfg.tools.set(k, false);
        }
        cfg
    }

    #[test]
    fn tools_default_list_has_no_calculators_or_ndi() {
        let mut a = app();
        a.handle(key('8'));
        let s = draw(&mut a, 170, 48);
        for gone in ["CALC", "IPv4 subnet", "NDI"] {
            assert!(!s.contains(gone), "{gone}\n{s}");
        }
        for want in ["Media jobs", "Timer", "Backup", "Search", "Weather"] {
            assert!(s.contains(want), "missing {want:?}\n{s}");
        }
    }

    #[test]
    fn all_tools_hidden_shows_hint() {
        let mut a = app();
        a.apply_config(without_tools(TuiConfig::default()));
        a.handle(key('8'));
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("No tools enabled — press , to choose"), "{s}");
        // Keys do nothing (and do not panic).
        for k in [KeyCode::Down, KeyCode::End, KeyCode::Enter, KeyCode::Home] {
            a.handle(code(k));
        }
        draw(&mut a, 170, 48);
    }

    #[test]
    fn hiding_current_tool_selects_first_visible() {
        let mut a = app();
        a.go_to(Target::Tool(Tool::Timer), &mut Vec::new());
        assert_eq!(a.tools.tool(), Tool::Timer);
        let mut cfg = TuiConfig::default();
        cfg.tools.timer = false;
        a.apply_config(cfg);
        assert_eq!(a.tools.tool(), Tool::Media);
        // A tool that stays keeps the selection.
        a.go_to(Target::Tool(Tool::Search), &mut Vec::new());
        let mut cfg = TuiConfig::default();
        cfg.tools.timer = false;
        cfg.tools.media = false;
        a.apply_config(cfg);
        assert_eq!(a.tools.tool(), Tool::Search);
    }

    #[test]
    fn ndi_off_hides_video_ndi_block_and_home_line() {
        let feeds = crate::tui::screens::sample::feeds();
        let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        let mut a = App::with_feeds(runner, TuiConfig::default(), false, feeds);
        a.set_tab(Tab::Video);
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("DISPLAYS"), "{s}");
        assert!(!s.contains("Access Manager") && !s.contains("NDI"), "{s}");
        a.handle(code(KeyCode::Tab));
        assert_eq!(a.video.pane(), VideoPane::Displays);
        a.go_to(Target::Video(VideoPane::NdiAccess), &mut Vec::new());
        assert_eq!(a.video.pane(), VideoPane::Displays);
        a.set_tab(Tab::Home);
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("VIDEO") && !s.contains("NDI"), "{s}");
    }

    #[test]
    fn ndi_on_restores_it() {
        let feeds = crate::tui::screens::sample::feeds();
        let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        let mut a = App::with_feeds(runner, TuiConfig::default(), false, feeds);
        let mut cfg = TuiConfig::default();
        cfg.tools.ndi = true;
        a.apply_config(cfg);
        a.set_tab(Tab::Video);
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("NDI"), "{s}");
        a.set_tab(Tab::Home);
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("NDI"), "{s}");
    }

    #[test]
    fn ndi_feed_follows_the_switch() {
        let mut a = app();
        assert!(!a.feeds.ndi_on);
        a.apply_config(all_on_cfg());
        assert!(a.feeds.ndi_on);
        a.apply_config(TuiConfig::default());
        assert!(!a.feeds.ndi_on);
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

    fn mouse(kind: MouseEventKind, x: usize, y: usize) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column: u16::try_from(x).unwrap(),
            row: u16::try_from(y).unwrap(),
            modifiers: KeyModifiers::NONE,
        })
    }

    fn sample_scan_app() -> App {
        let mut a = app();
        *a.scan_state_mut() = crate::tui::screens::sample::scan_state();
        a
    }

    fn selected(a: &App) -> Option<std::net::Ipv4Addr> {
        let (scr, state) = a.scan_screen();
        scr.selected_ip(state)
    }

    fn ip(last: u8) -> std::net::Ipv4Addr {
        std::net::Ipv4Addr::new(192, 168, 1, last)
    }

    #[test]
    fn scan_mouse_select_and_wheel() {
        let mut a = sample_scan_app();
        a.handle(key('3'));
        let s = draw(&mut a, 170, 48);
        // The third data row: 192.168.1.20.
        let (y, line) = s
            .lines()
            .enumerate()
            .find(|(_, l)| l.contains("192.168.1.20 "))
            .unwrap_or_else(|| panic!("{s}"));
        let x = line[..line.find("192.168.1.20").unwrap()].chars().count();
        a.handle(mouse(MouseEventKind::Down(MouseButton::Left), x, y));
        assert_eq!(selected(&a), Some(ip(20)));
        a.handle(mouse(MouseEventKind::ScrollDown, x, y));
        assert_eq!(selected(&a), Some(ip(31)), "+3 rows");
        for _ in 0..10 {
            a.handle(mouse(MouseEventKind::ScrollDown, x, y));
        }
        assert_eq!(selected(&a), Some(ip(142)), "stops at the end");
        a.handle(mouse(MouseEventKind::ScrollUp, x, y));
        assert_eq!(selected(&a), Some(ip(70)), "-3 rows");
        // A click on the header selects nothing new.
        let hy = s.lines().position(|l| l.contains("VENDOR")).unwrap();
        a.handle(mouse(MouseEventKind::Down(MouseButton::Left), x, hy));
        assert_eq!(selected(&a), Some(ip(70)));
    }

    #[test]
    fn palette_lists_hosts() {
        let mut a = app();
        let st = a.scan_state_mut();
        for last in [1, 71] {
            st.apply(avlt_platform::net::ScanEvent::Alive {
                ip: ip(last),
                latency_ms: 1,
            });
        }
        let entries = a.palette_entries();
        for last in [1, 71] {
            assert!(
                entries.iter().any(|e| e.target == Target::Host(ip(last))
                    && e.title.contains(&ip(last).to_string())),
                "{entries:#?}"
            );
        }
    }

    #[test]
    fn palette_host_opens_scan_with_it_selected() {
        let mut a = sample_scan_app();
        a.handle(ctrl_p());
        typed(&mut a, "ptz-stage-r");
        a.handle(code(KeyCode::Enter));
        assert_eq!(a.tab(), Tab::Scan);
        assert_eq!(selected(&a), Some(ip(71)));
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("╭ 192.168.1.71 "), "{s}");
    }

    #[test]
    fn palette_scan_action() {
        let mut a = app();
        a.handle(ctrl_p());
        typed(&mut a, "scan subnet");
        assert_eq!(
            a.palette.selected().map(|e| e.target),
            Some(Target::Action(Action::Scan))
        );
        a.handle(code(KeyCode::Enter));
        assert_eq!(a.tab(), Tab::Scan);
        // The adapter is still loading in tests: a plain notice instead of a scan.
        let s = draw(&mut a, 170, 48);
        let footer = s.lines().last().unwrap();
        assert!(footer.contains("Reading network adapter…"), "{s}");
        assert!(!s.contains("No network adapter with IPv4"), "{s}");
    }

    #[test]
    fn running_scan_is_busy() {
        let mut a = app();
        let st = a.scan_state_mut();
        *st = crate::tui::screens::scan::ScanState::fixed(Some((ip(0), 24)), Vec::new());
        st.running = true;
        assert!(a.busy());
        assert!(a.handle(key('q')).is_empty(), "asks first");
    }

    #[test]
    fn small_terminal_hides_and_freezes_overlays() {
        let mut a = app();
        a.handle(ctrl_p());
        draw(&mut a, 99, 30);
        // The palette is not visible: keys and clicks do nothing.
        assert!(a.handle(key('q')).is_empty());
        a.handle(code(KeyCode::Esc));
        a.handle(mouse(MouseEventKind::Down(MouseButton::Left), 0, 0));
        assert!(a.palette.is_open());
        assert_eq!(a.palette.query(), "");
        // Ctrl+C still quits.
        let ctrl_c = Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(a.handle(ctrl_c), vec![Effect::Quit]);
        // Back to a usable size: the palette is there and takes keys again.
        assert!(draw(&mut a, 170, 48).contains("COMMANDS"));
        a.handle(code(KeyCode::Esc));
        assert!(!a.palette.is_open());
        // Same for the quit dialog and the screens.
        a.test_busy = true;
        a.handle(key('q'));
        draw(&mut a, 60, 20);
        assert!(a.handle(key('y')).is_empty(), "hidden dialog not answered");
        draw(&mut a, 170, 48);
        assert_eq!(a.handle(key('y')), vec![Effect::Quit]);
    }

    #[test]
    fn footer_lists_tab_keys_and_fits() {
        let mut a = app();
        a.handle(key('2'));
        let s = draw(&mut a, 170, 48);
        let last = s.lines().last().unwrap();
        assert!(last.contains(" 1-8 ") && last.contains("tab"), "{last}");
        a.handle(key('3'));
        let s = draw(&mut a, 100, 30);
        let last = s.lines().last().unwrap();
        assert!(last.contains(" 1-8 "), "{last}");
        assert!(last.contains(" q ") && last.contains("quit"), "{last}");
        assert!(last.contains("Ctrl+P commands"), "{last}");
        let s = draw(&mut a, 190, 48);
        let last = s.lines().last().unwrap();
        for (k, d) in a.screen().screen_keys() {
            assert!(
                last.contains(&format!(" {k} ")) && last.contains(d),
                "{last}"
            );
        }
    }

    #[test]
    fn tab_keys_count_the_visible_tabs() {
        let mut cfg = TuiConfig::default();
        cfg.tabs.audio = false;
        cfg.tabs.edid = false;
        let runner = Runner::new(Arc::new(NoWake), "avlt-tui-test").unwrap();
        let mut a = App::with_feeds(runner, cfg, false, Feeds::default());
        let s = draw(&mut a, 170, 48);
        let last = s.lines().last().unwrap();
        assert!(last.contains(" 1-6 ") && !last.contains("1-8"), "{last}");
        assert!(last.contains(" , ") && last.contains("settings"), "{last}");
        a.handle(key('?'));
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("1-6") && !s.contains("1-8"));
        assert!(s.contains("Settings"));
    }

    #[test]
    fn every_tab_has_keys() {
        let mut a = app();
        for tab in Tab::ALL {
            a.set_tab(tab);
            assert!(!a.screen().screen_keys().is_empty(), "{tab:?}");
        }
        a.handle(key('?'));
        let s = draw(&mut a, 170, 48);
        assert!(s.contains("1-8"), "the help still lists the tab keys");
    }

    #[test]
    fn scan_filter_visible_when_narrow() {
        for w in [100, 120, 139, 170] {
            let mut a = sample_scan_app();
            a.handle(key('3'));
            a.handle(key('/'));
            typed(&mut a, "pana");
            let s = draw(&mut a, w, 30);
            let top = s.lines().nth(3).unwrap();
            assert!(top.contains("Filter") && top.contains("pana"), "{w}: {top}");
            assert!(top.contains("192.168.1.0/24"), "{w}: {top}");
            // Still shown once the field is closed.
            a.handle(code(KeyCode::Enter));
            let s = draw(&mut a, w, 30);
            assert!(s.lines().nth(3).unwrap().contains(" pana "), "{w}\n{s}");
        }
    }

    // Starts a real (Linux: always timing out) ping of the selected host.
    #[cfg(not(windows))]
    #[test]
    fn scan_ping_follows_ticks_and_tab() {
        let mut a = sample_scan_app();
        a.go_to(Target::Host(ip(71)), &mut Vec::new());
        a.handle(Event::Tick);
        assert!(
            !a.scan_screen().0.pinging(),
            "waits for the selection to settle"
        );
        std::thread::sleep(crate::tui::screens::scan::PING_SETTLE);
        a.handle(Event::Tick);
        assert!(a.scan_screen().0.pinging());
        a.handle(key('1'));
        assert!(!a.scan_screen().0.pinging(), "leaving Scan stops it");
        a.handle(Event::Tick);
        assert!(!a.scan_screen().0.pinging(), "Home does not start it");
    }

    /// An app that saves settings under a fresh temporary directory.
    fn settings_app() -> (App, tempfile::TempDir) {
        let mut a = app();
        let dir = tempfile::tempdir().unwrap();
        a.set_config_dir(dir.path().to_path_buf());
        (a, dir)
    }

    fn notice_text(a: &App) -> String {
        a.current_notice()
            .map(|n| n.text.clone())
            .unwrap_or_default()
    }

    #[test]
    fn comma_opens_settings_not_in_text_fields() {
        let mut a = app();
        a.handle(key(','));
        assert!(a.settings.is_open());
        a.handle(code(KeyCode::Esc));
        assert!(!a.settings.is_open());
        // A focused text field types it.
        a.handle(key('3'));
        a.handle(key('/'));
        assert!(a.text_focus());
        a.handle(key(','));
        assert!(!a.settings.is_open());
        assert!(draw(&mut a, 170, 48).contains(','), "typed into the field");
    }

    #[test]
    fn settings_take_keys_like_the_help() {
        let mut a = app();
        a.handle(key(','));
        // `q` does not quit and digits do not switch tabs while it is open.
        assert!(a.handle(key('q')).is_empty());
        a.handle(key('3'));
        assert_eq!(a.tab(), Tab::Home);
        assert!(a.settings.is_open());
        let ctrl_c = Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert_eq!(a.handle(ctrl_c), vec![Effect::Quit]);
    }

    #[test]
    fn toggle_tab_applies_live() {
        let (mut a, _dir) = settings_app();
        a.handle(key(','));
        a.handle(code(KeyCode::Tab)); // Tabs
        for _ in 0..4 {
            a.handle(code(KeyCode::Down)); // Home, Network, Scan, System, Audio
        }
        assert!(draw(&mut a, 170, 48).contains(" Audio "));
        a.handle(key(' '));
        assert!(!a.config().tabs.audio);
        let s = draw(&mut a, 170, 48);
        assert!(!s.lines().next().unwrap().contains("Audio"), "{s}");
        assert!(s.contains("[ ] Audio"));
    }

    #[test]
    fn calc_group_row_toggles_all_calculators() {
        let (mut a, _dir) = settings_app();
        a.handle(key(','));
        a.handle(code(KeyCode::Tab));
        a.handle(code(KeyCode::Tab)); // Tools
        assert!(draw(&mut a, 170, 48).contains("Calc (0/14)"));
        a.handle(key(' '));
        for k in avlt_core::config::ToolSet::KEYS {
            let calc = !matches!(
                *k,
                "media" | "ndi" | "backup" | "search" | "weather" | "timer"
            );
            if calc {
                assert_eq!(a.config().tools.get(k), Some(true), "{k}");
            }
        }
        assert!(draw(&mut a, 170, 48).contains("Calc (14/14)"));
    }

    #[test]
    fn appearance_cycles_graph_style() {
        let (mut a, _dir) = settings_app();
        a.handle(key(','));
        for _ in 0..4 {
            a.handle(code(KeyCode::Tab));
        }
        use avlt_core::config::GraphStyle;
        let seen: Vec<_> = (0..3)
            .map(|_| {
                a.handle(key(' '));
                a.config().graphs
            })
            .collect();
        assert_eq!(
            seen,
            vec![Some(GraphStyle::Braille), Some(GraphStyle::Block), None]
        );
    }

    #[test]
    fn settings_save_to_config_dir() {
        let (mut a, dir) = settings_app();
        a.handle(key(','));
        assert!(draw(&mut a, 170, 48).contains("creates avlt.toml"));
        a.handle(key(' ')); // Network panel off
        let saved = avlt_core::config::Config::load(dir.path()).unwrap();
        assert!(!saved.tui.home.network);
        assert_eq!(
            notice_text(&a),
            "Created avlt.toml next to avlt.exe (portable mode: output goes to _OUTPUT)"
        );
        // Later saves update the file and say nothing.
        a.notice = None;
        a.handle(code(KeyCode::Down));
        a.handle(key(' '));
        assert_eq!(notice_text(&a), "");
        assert!(!draw(&mut a, 170, 48).contains("creates avlt.toml"));
    }

    #[test]
    fn settings_not_saved_reports_the_error() {
        let (mut a, dir) = settings_app();
        a.set_config_dir(dir.path().join("missing").join("deeper"));
        a.handle(key(','));
        a.handle(key(' '));
        assert!(!a.config().home.network, "applies for this session");
        assert!(notice_text(&a).starts_with("Settings not saved: "));
        assert_eq!(a.current_notice().unwrap().level, Some(Level::Bad));
    }

    const BROKEN: &str = "avlt.toml has an error — fix it before changing settings";

    #[test]
    fn settings_do_not_save_when_config_broken() {
        let (mut a, dir) = settings_app();
        let path = dir.path().join("avlt.toml");
        std::fs::write(&path, "iface = \n").unwrap();
        a.config_broken = true;
        a.handle(key(','));
        a.handle(key(' '));
        assert!(!a.config().home.network, "applied live");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "iface = \n");
        assert_eq!(notice_text(&a), BROKEN);
        assert_eq!(a.current_notice().unwrap().level, Some(Level::Bad));
    }

    #[test]
    fn settings_refuse_a_file_broken_mid_session() {
        for text in ["iface = \n", "iface = 5\n", "[tui.tabs]\naudoi = false\n"] {
            let (mut a, dir) = settings_app();
            let path = dir.path().join("avlt.toml");
            std::fs::write(&path, text).unwrap();
            a.handle(key(','));
            a.handle(key(' '));
            assert_eq!(notice_text(&a), BROKEN, "{text}");
            assert_eq!(a.current_notice().unwrap().level, Some(Level::Bad));
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
            // Not latched: once fixed, the next change saves.
            std::fs::write(&path, "# fixed\n").unwrap();
            a.notice = None;
            a.handle(key(' '));
            assert_eq!(notice_text(&a), "", "{text}");
            let saved = std::fs::read_to_string(&path).unwrap();
            assert!(saved.contains("# fixed"), "{saved}");
            assert!(
                avlt_core::config::Config::load(dir.path())
                    .unwrap()
                    .tui
                    .home
                    .network
            );
        }
    }

    #[test]
    fn settings_save_again_once_a_broken_file_is_fixed() {
        let (mut a, dir) = settings_app();
        let path = dir.path().join("avlt.toml");
        std::fs::write(&path, "iface = \n").unwrap();
        a.config_broken = true;
        a.handle(key(','));
        a.handle(key(' ')); // Network panel off: refused, applied live
        assert_eq!(notice_text(&a), BROKEN);
        // The user fixes the file; their own [tui] settings are in it.
        let fixed = "# mine\n[tui]\nwatch = [\"10.9.9.9\"]\n\n[tui.tabs]\naudio = false # quiet\n";
        std::fs::write(&path, fixed).unwrap();
        a.notice = None;
        a.handle(code(KeyCode::Down));
        a.handle(key(' ')); // Latency panel off
        assert_eq!(notice_text(&a), "");
        assert!(!a.config_broken);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("# mine") && saved.contains("audio = false # quiet"),
            "{saved}"
        );
        let cfg = avlt_core::config::Config::load(dir.path()).unwrap().tui;
        assert_eq!(cfg.watch, Some(vec!["10.9.9.9".to_string()]));
        assert!(!cfg.tabs.audio);
        assert!(!cfg.home.latency, "the change is saved");
        assert!(cfg.home.network, "the file's value, not the refused change");
        assert_eq!(a.config(), &cfg);
    }

    #[test]
    fn opening_settings_rechecks_a_broken_file() {
        let (mut a, dir) = settings_app();
        std::fs::write(dir.path().join("avlt.toml"), "[tui.tabs]\naudio = false\n").unwrap();
        a.config_broken = true;
        a.handle(key(','));
        assert!(!a.config_broken);
        assert!(!a.config().tabs.audio);
        assert!(!draw(&mut a, 170, 48).contains("has an error"));
    }

    #[test]
    fn hidden_tab_goto_leaves_its_screen_alone() {
        let mut a = app();
        let mut cfg = TuiConfig::default();
        cfg.tabs.video = false;
        a.apply_config(cfg.clone());
        a.set_tab(Tab::System);
        a.handle(key('m'));
        assert_eq!(a.tab(), Tab::System);
        assert!(!a.video().mode.is_open());
        cfg.tabs.video = true;
        a.apply_config(cfg);
        a.set_tab(Tab::Video);
        assert!(!a.video().mode.is_open());
    }

    #[test]
    fn palette_has_settings() {
        let mut a = app();
        let entries = a.palette_entries();
        a.palette.set_screen_entries(entries);
        a.handle(ctrl_p());
        typed(&mut a, "Settings");
        a.handle(code(KeyCode::Enter));
        assert!(a.settings.is_open());
        // Always visible, even with most things hidden.
        let mut cfg = TuiConfig::default();
        cfg.tabs.tools = false;
        assert!(crate::tui::visibility::target_visible(
            &cfg,
            &Target::Settings
        ));
        // Opening another target closes it.
        a.go_to(Target::Tab(Tab::Audio), &mut Vec::new());
        assert!(!a.settings.is_open());
    }

    #[test]
    fn click_toggles_row_and_selects_section() {
        let (mut a, _dir) = settings_app();
        a.handle(key(','));
        draw(&mut a, 170, 48);
        let click = |x, y| {
            Event::Mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: x,
                row: y,
                modifiers: KeyModifiers::NONE,
            })
        };
        let (sec, _) = a.settings.section_at(1).unwrap();
        a.handle(click(sec.x + 2, sec.y));
        assert!(a.config().tabs.audio);
        let (row, _) = a.settings.row_at(4).unwrap(); // Audio
        a.handle(click(row.x + 4, row.y));
        assert!(!a.config().tabs.audio);
        assert!(a.settings.is_open());
    }

    #[test]
    fn settings_render_snapshot() {
        let mut a = app();
        a.handle(key(','));
        let s = draw(&mut a, 160, 48);
        assert!(s.contains("SETTINGS") && s.contains("Home panels"), "{s}");
        assert!(s.contains("[x] Network"), "{s}");
        assert!(s.lines().last().unwrap().contains("close"));
    }
}
