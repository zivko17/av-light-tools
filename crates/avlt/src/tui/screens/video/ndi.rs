//! The NDI block of the Video tab, in sub-tabs:
//! - Check: `ndi check` on `Enter` (read-only), each result marked ✓/⚠/✗;
//! - Services: the NDI services and processes of `Feeds::ndi`;
//! - Access Manager: `ndi config`, read when the pane first shows and after `r`;
//! - Launch: the NDI Tools apps; `Enter` starts the selected one on the runner and its
//!   result is a notice (a missing install names where to get NDI Tools).

use std::path::PathBuf;

use avlt_core::net::format::format_link_speed;
use avlt_core::sys::format::Level;
use avlt_core::{Error, Result};
use avlt_platform::ndi::{self, LinkGrade, NdiApp, NdiCheck, NdiConfig};
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table, Wrap};

use super::VideoPane;
use crate::jobs::{Runner, Status, Task};
use crate::tui::app::{Cx, Notice};
use crate::tui::feeds::{Feeds, Slot};
use crate::tui::screens::services::mark as sel_mark;
use crate::tui::screens::system::{finished, run};
use crate::tui::screens::{b, dim_line, focused, s, slot_line};
use crate::tui::theme::{AMBER, CYAN, DIM, FAINT, FG, GREEN, RED, SEL};
use crate::tui::widgets::{ListState, SubTabs, panel};

/// The sub-tab titles, in [`PANES`] order.
const TITLES: [&str; 4] = ["Check", "Services", "Access Manager", "Launch"];
const PANES: [VideoPane; 4] = [
    VideoPane::NdiCheck,
    VideoPane::NdiServices,
    VideoPane::NdiAccess,
    VideoPane::NdiLaunch,
];
/// Width of the labels in the Check and Access Manager panes.
const KEY_W: usize = 16;
/// Rows the mouse wheel moves.
const WHEEL_ROWS: isize = 3;

/// What a launch came to: the app started, or NDI Tools is not installed (the hint).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Launch {
    Started(PathBuf),
    Missing(String),
}

/// What `ndi::launch` returned, as the pane shows it: a missing install is a result of
/// its own (where to get NDI Tools), any other error stays an error.
pub fn launch_outcome(r: Result<PathBuf>) -> Result<Launch> {
    match r {
        Ok(p) => Ok(Launch::Started(p)),
        Err(Error::MissingTool { hint, .. }) => Ok(Launch::Missing(hint)),
        Err(e) => Err(e),
    }
}

/// `Studio Monitor` (the description without its parenthesis).
fn app_title(app: NdiApp) -> &'static str {
    let d = app.description();
    d.split(" (").next().unwrap_or(d)
}

/// The notice a finished launch of `app` shows.
pub fn launch_notice(app: NdiApp, r: std::result::Result<Launch, String>) -> Notice {
    let title = app_title(app);
    let (text, level) = match r {
        Ok(Launch::Started(_)) => (format!("Launched {title}"), Level::Good),
        Ok(Launch::Missing(hint)) => (format!("{title} not found. Install {hint}"), Level::Warn),
        Err(e) => (format!("Cannot launch {title}: {e}"), Level::Bad),
    };
    Notice {
        text,
        level: Some(level),
    }
}

/// `✓` / `⚠` / `✗` in the level's color.
fn check_mark(level: Level) -> Span<'static> {
    match level {
        Level::Good => s("✓ ", GREEN),
        Level::Warn => s("⚠ ", AMBER),
        Level::Bad => s("✗ ", RED),
    }
}

/// A marked row: the mark, the label (dim, padded) and the value.
fn marked(level: Level, key: &str, value: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![check_mark(level), s(format!("{key:<KEY_W$}"), DIM)];
    spans.extend(value);
    Line::from(spans)
}

/// An unmarked row (same columns as [`marked`]).
fn plain(key: &str, value: Vec<Span<'static>>) -> Line<'static> {
    let mut spans = vec![s("  ", FG), s(format!("{key:<KEY_W$}"), DIM)];
    spans.extend(value);
    Line::from(spans)
}

/// `a, b` or `empty` when there are none.
fn join(items: &[String], empty: &str) -> String {
    if items.is_empty() {
        empty.to_string()
    } else {
        items.join(", ")
    }
}

/// The NDI sub-tabs, the check, the config and the launch.
pub struct NdiPane {
    sub: SubTabs,
    check: Task<NdiCheck>,
    config: Task<NdiConfig>,
    /// The config is read when its pane next shows.
    config_due: bool,
    apps: ListState,
    /// Where the app rows were drawn, for clicks.
    apps_body: Rect,
    /// The whole block.
    area: Rect,
    launch: Task<Launch>,
    /// The app the running launch starts.
    launch_app: Option<NdiApp>,
}

impl Default for NdiPane {
    fn default() -> Self {
        NdiPane {
            sub: SubTabs::new(&TITLES),
            check: Task::default(),
            config: Task::default(),
            config_due: true,
            apps: ListState::default(),
            apps_body: Rect::default(),
            area: Rect::default(),
            launch: Task::default(),
            launch_app: None,
        }
    }
}

impl NdiPane {
    /// The sub-tab shown.
    pub fn pane(&self) -> VideoPane {
        PANES
            .get(self.sub.selected)
            .copied()
            .unwrap_or(VideoPane::NdiCheck)
    }

    /// Shows the sub-tab of `pane` (an NDI one).
    pub fn select(&mut self, pane: VideoPane) {
        if let Some(i) = PANES.iter().position(|&p| p == pane) {
            self.sub.selected = i;
        }
    }

    /// `r`: the config is read again.
    pub fn refresh(&mut self) {
        self.config_due = true;
    }

    #[cfg(test)]
    pub fn set_config(&mut self, r: std::result::Result<NdiConfig, String>) {
        self.config.status = match r {
            Ok(c) => Status::Done(c),
            Err(e) => Status::Failed(e),
        };
        self.config_due = false;
    }

    #[cfg(test)]
    pub fn fill_sample(&mut self, check: NdiCheck, config: NdiConfig) {
        self.check.status = Status::Done(check);
        self.set_config(Ok(config));
    }

    /// Selects `app` in the Launch list.
    pub fn select_app(&mut self, app: NdiApp) {
        if let Some(i) = NdiApp::ALL.iter().position(|&a| a == app) {
            self.apps.select(Some(i));
        }
    }

    /// The selected app of the Launch list.
    pub fn launch_selected(&self) -> Option<NdiApp> {
        NdiApp::ALL.get(self.apps.selected().unwrap_or(0)).copied()
    }

    pub fn launching(&self) -> bool {
        self.launch.is_running()
    }

    /// Reads the config when the Access Manager pane shows and it is due.
    pub fn ensure(&mut self, runner: &Runner) {
        if self.pane() == VideoPane::NdiAccess && self.config_due && !self.config.is_running() {
            self.config_due = false;
            self.config.start(run(runner, |_| ndi::config()));
        }
    }

    /// The notice of a launch that just finished (the check and the config show in
    /// their panes).
    pub fn poll(&mut self) -> Option<Notice> {
        self.check.poll();
        self.config.poll();
        let r = finished(&mut self.launch)?;
        let app = self.launch_app.take()?;
        Some(launch_notice(app, r))
    }

    /// A key while the block has the focus: `←→` the sub-tab, then the pane's keys.
    pub fn handle(&mut self, key: KeyEvent, _feeds: &Feeds, cx: &mut Cx) {
        if self.sub.handle(key) {
            return;
        }
        match (self.pane(), key.code) {
            (VideoPane::NdiCheck, KeyCode::Enter) => {
                if !self.check.is_running() {
                    self.check.start(run(cx.runner, |_| ndi::check()));
                }
            }
            (VideoPane::NdiLaunch, KeyCode::Enter) => self.start_launch(cx),
            (VideoPane::NdiLaunch, code) => {
                let len = NdiApp::ALL.len();
                self.apps.clamp(len);
                match code {
                    KeyCode::Up => self.apps.select_prev(len),
                    KeyCode::Down => self.apps.select_next(len),
                    KeyCode::Home | KeyCode::PageUp => self.apps.select_home(len),
                    KeyCode::End | KeyCode::PageDown => self.apps.select_end(len),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Starts the selected app on the runner; the key returns at once.
    fn start_launch(&mut self, cx: &mut Cx) {
        if self.launch.is_running() {
            cx.notice = Some(Notice {
                text: "An NDI app is still starting".into(),
                level: Some(Level::Warn),
            });
            return;
        }
        let Some(app) = self.launch_selected() else {
            return;
        };
        self.launch_app = Some(app);
        self.launch
            .start(run(cx.runner, move |_| launch_outcome(ndi::launch(app))));
    }

    /// A click on a sub-tab shows it and one on an app selects it; the wheel moves the
    /// app selection. `true` when the event was over the block.
    pub fn on_mouse(&mut self, m: MouseEvent) -> bool {
        let at = Position::new(m.column, m.row);
        if !self.area.contains(at) {
            return false;
        }
        if self.sub.on_mouse(m) || self.pane() != VideoPane::NdiLaunch {
            return true;
        }
        let len = NdiApp::ALL.len();
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if self.apps_body.contains(at)
                    && let Some(row) = self.apps.row_at(self.apps_body, m.row, len)
                {
                    self.apps.select(Some(row));
                }
            }
            MouseEventKind::ScrollDown => self.apps.move_by(WHEEL_ROWS, len),
            MouseEventKind::ScrollUp => self.apps.move_by(-WHEEL_ROWS, len),
            _ => {}
        }
        true
    }

    /// Draws the NDI panel: the sub-tabs, then the pane.
    pub fn render(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds, focus: bool) {
        let hint = match self.pane() {
            VideoPane::NdiCheck => "⏎ run check",
            VideoPane::NdiLaunch => "⏎ launch",
            VideoPane::NdiAccess => "r read again",
            _ => "←→ pane",
        };
        let blk = focused(panel("NDI", AMBER, Some(hint)), focus);
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.area = area;
        self.apps_body = Rect::default();
        let [tabs, body] =
            Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(inner);
        self.sub.render(f, tabs, AMBER);
        let lines = match self.pane() {
            VideoPane::NdiLaunch => return self.render_launch(f, body, focus),
            VideoPane::NdiServices => services_lines(&feeds.ndi),
            VideoPane::NdiAccess => config_lines(&self.config.status),
            _ => check_lines(&self.check.status),
        };
        f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), body);
    }

    fn render_launch(&mut self, f: &mut Frame, area: Rect, focus: bool) {
        let [list, status] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(area);
        let len = NdiApp::ALL.len();
        self.apps.clamp(len);
        self.apps.scroll_into_view(usize::from(list.height));
        self.apps_body = list;
        let rows: Vec<Row> = NdiApp::ALL
            .iter()
            .map(|a| {
                Row::new(vec![
                    Cell::from(b(a.description(), FG)),
                    Cell::from(s(format!("avlt ndi launch {}", a.name()), DIM)),
                ])
            })
            .collect();
        let sel = if focus {
            Style::new().bg(SEL)
        } else {
            Style::new()
        };
        let mut ts = self.apps.table_state();
        f.render_stateful_widget(
            Table::new(rows, [Constraint::Length(42), Constraint::Fill(1)])
                .row_highlight_style(sel)
                .highlight_symbol(sel_mark(focus))
                .highlight_spacing(HighlightSpacing::Always),
            list,
            &mut ts,
        );
        let line = match self.launch_app.filter(|_| self.launching()) {
            Some(app) => Line::from(s(format!("Starting {}…", app_title(app)), AMBER)),
            None => dim_line("Opens the app from the NDI Tools folder; it runs on its own."),
        };
        f.render_widget(Paragraph::new(line), status);
    }
}

/// Check: what `ndi check` found, each line marked.
fn check_lines(status: &Status<NdiCheck>) -> Vec<Line<'static>> {
    let c = match status {
        Status::Idle => {
            return vec![
                Line::from(vec![
                    s("Press ", DIM),
                    s("Enter", CYAN),
                    s(" to check the network for NDI:", DIM),
                ]),
                dim_line("link speed, mDNS, firewall rules, NDI ports and multicast."),
            ];
        }
        Status::Running { .. } => return vec![Line::from(b("Checking…", AMBER))],
        Status::Failed(e) => return vec![Line::from(s(format!("Check failed: {e}"), RED))],
        Status::Done(c) => c,
    };
    let mut lines = Vec::new();
    let inst = &c.install;
    lines.push(if inst.installed {
        let version = inst
            .version
            .map_or_else(String::new, |v| format!(" (NDI {v})"));
        marked(
            Level::Good,
            "NDI Tools",
            vec![s(format!("{}{version}", inst.base.display()), FG)],
        )
    } else {
        marked(
            Level::Bad,
            "NDI Tools",
            vec![s(
                format!("not found (looked for {})", inst.base.display()),
                FG,
            )],
        )
    });
    lines.push(Line::default());
    lines.push(Line::from(s("ADAPTERS", FAINT)));
    if c.adapters.is_empty() {
        lines.push(marked(Level::Bad, "", vec![s("no active adapter", FG)]));
    }
    for a in &c.adapters {
        let speed = a.link_mbps.map_or_else(
            || "unknown".to_string(),
            |m| format_link_speed(m.saturating_mul(1_000_000)),
        );
        let (level, grade) = match a.grade {
            LinkGrade::Good => (Level::Good, s("good for NDI", GREEN)),
            LinkGrade::Marginal => (Level::Warn, s("marginal", AMBER)),
            LinkGrade::Poor => (Level::Bad, s("not enough for NDI (need 1 Gbps+)", RED)),
        };
        lines.push(marked(
            level,
            &a.name,
            vec![
                b(format!("{speed:<10}"), FG),
                s(format!("{:<20}", a.mac.as_deref().unwrap_or("")), DIM),
                grade,
            ],
        ));
    }
    lines.push(Line::default());
    lines.push(match c.dns_client.as_deref() {
        Some("Running") => marked(Level::Good, "DNS Client", vec![s("Running", FG)]),
        Some(other) => marked(Level::Warn, "DNS Client", vec![s(other.to_string(), FG)]),
        None => marked(Level::Bad, "DNS Client", vec![s("not found", FG)]),
    });
    lines.push(match c.mdns_listening {
        Some(true) => marked(Level::Good, "mDNS", vec![s("UDP 5353 listening", FG)]),
        Some(false) => marked(
            Level::Warn,
            "mDNS",
            vec![s("nothing listens on UDP 5353: discovery may not work", FG)],
        ),
        None => marked(Level::Warn, "mDNS", vec![s("UDP 5353 unknown", DIM)]),
    });
    lines.push(match c.firewall {
        Some(fw) if fw.block > 0 => marked(
            Level::Warn,
            "Firewall",
            vec![s(
                format!(
                    "{} allow / {} block: check Windows Firewall",
                    fw.allow, fw.block
                ),
                FG,
            )],
        ),
        Some(fw) if fw.allow > 0 => marked(
            Level::Good,
            "Firewall",
            vec![s(format!("{} allow / 0 block", fw.allow), FG)],
        ),
        Some(_) => marked(
            Level::Warn,
            "Firewall",
            vec![s("no NDI rules (NDI may be blocked)", FG)],
        ),
        None => marked(Level::Warn, "Firewall", vec![s("unknown", DIM)]),
    });
    let range = format!(
        "{}-{}",
        ndi::NDI_PORT_RANGE.start(),
        ndi::NDI_PORT_RANGE.end()
    );
    match &c.ports {
        Some(p) if !p.is_empty() => {
            lines.push(marked(
                Level::Good,
                "NDI ports",
                vec![s(format!("{} listening ({range})", p.len()), FG)],
            ));
            for port in p {
                lines.push(plain(
                    "",
                    vec![
                        b(format!("{:>5}", port.port), CYAN),
                        s(format!("  ← {}", port.process), DIM),
                    ],
                ));
            }
        }
        Some(_) => lines.push(marked(
            Level::Warn,
            "NDI ports",
            vec![s(
                format!("none listening in {range} (no NDI app sending)"),
                FG,
            )],
        )),
        None => lines.push(marked(Level::Warn, "NDI ports", vec![s("unknown", DIM)])),
    }
    lines.push(match c.multicast_routes {
        Some(0) => marked(
            Level::Bad,
            "Multicast",
            vec![s("no route to 224.0.0.0/4: multicast is disabled", FG)],
        ),
        Some(n) => marked(Level::Good, "Multicast", vec![s(format!("{n} routes"), FG)]),
        None => marked(Level::Warn, "Multicast", vec![s("unknown", DIM)]),
    });
    if !c.notes.is_empty() {
        lines.push(Line::default());
        for note in &c.notes {
            lines.push(Line::from(vec![
                check_mark(Level::Warn),
                s(note.clone(), FG),
            ]));
        }
    }
    lines
}

/// Services: the feed's NDI services and processes.
fn services_lines(slot: &Slot<ndi::NdiServices>) -> Vec<Line<'static>> {
    let Slot::Ready(n) = slot else {
        return slot_line(slot).into_iter().collect();
    };
    let mut lines = vec![Line::from(s("SERVICES", FAINT))];
    if n.services.is_empty() {
        lines.push(dim_line("No NDI services registered."));
    }
    for svc in &n.services {
        let c = if svc.running { GREEN } else { RED };
        lines.push(Line::from(vec![
            s("● ", c),
            b(format!("{:<40}", svc.display_name), FG),
            s(svc.status.clone(), c),
        ]));
    }
    lines.push(Line::default());
    lines.push(Line::from(s("PROCESSES", FAINT)));
    if n.processes.is_empty() {
        lines.push(dim_line("No NDI processes running."));
    }
    for p in &n.processes {
        lines.push(Line::from(vec![
            s("● ", GREEN),
            b(format!("{:<40}", p.name), FG),
            s(format!("PID {:<8}", p.pid), DIM),
            s(format!("{:.0} MB", p.memory_mb), FG),
        ]));
    }
    lines
}

/// Access Manager: the config file and what it sets.
fn config_lines(status: &Status<NdiConfig>) -> Vec<Line<'static>> {
    let c = match status {
        Status::Idle | Status::Running { .. } => return vec![dim_line("…")],
        Status::Failed(e) => return vec![dim_line(e.clone())],
        Status::Done(c) => c,
    };
    if !c.found {
        return vec![
            marked(
                Level::Warn,
                "File",
                vec![s(format!("No config file at {}", c.path.display()), FG)],
            ),
            Line::default(),
            dim_line("Open Access Manager once to generate it (Launch → Access Manager)."),
        ];
    }
    let row = |k: &str, items: &[String], empty: &str| {
        let v = if items.is_empty() {
            s(empty.to_string(), DIM)
        } else {
            s(join(items, empty), FG)
        };
        plain(k, vec![v])
    };
    vec![
        marked(
            Level::Good,
            "File",
            vec![s(c.path.display().to_string(), FG)],
        ),
        Line::default(),
        row("Send groups", &c.groups_send, "public (default)"),
        row("Receive groups", &c.groups_recv, "public (default)"),
        row("Discovery", &c.discovery, "none (mDNS)"),
        row("Manual IPs", &c.ips, "none"),
    ]
}
