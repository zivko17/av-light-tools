//! IP config: `net setip` (DHCP, a profile of `avlt.toml` or an address), `net reset-nic`
//! (`R`) and `net flushdns` (`F`). These change the network of the PC the show runs on,
//! so:
//!
//! - the target is parsed (`parse_ip_target`) before anything else; an error marks its
//!   field and opens nothing;
//! - without administrator rights the only dialog offered is the relaunch, and nothing
//!   is looked up or applied;
//! - the adapter is the Adapter field's (exactly that name), else `avlt.toml`'s `iface`,
//!   else `setip_adapter`'s rule: the adapter named `Ethernet`, else the default route's
//!   only if it is wired. Wi-Fi is never picked without its name typed. It is looked up
//!   on the runner and the dialog names it;
//! - every change goes through a [`Confirm`] whose focus starts on Cancel, carrying the
//!   adapter and target it names; while a change or a restart runs no other can start,
//!   and it counts as busy (quitting asks);
//! - flushing the DNS cache asks nothing, as the CLI.
//!
//! What the pane calls on the system is in [`IpOps`], so tests run it on doubles.

use std::collections::BTreeMap;
use std::net::Ipv4Addr;

use avlt_core::Result;
use avlt_core::config::{Config, IpProfile};
use avlt_core::net::model::{Adapter, AdapterKind, IpChange};
use avlt_core::net::target::{IpTarget, parse_ip_target};
use avlt_core::sys::format::Level;
use avlt_platform::net as pnet;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::edit::{EditForm, EditKey, field_error, wrap};
use crate::jobs::{Runner, Status, Task};
use crate::tui::app::{Cx, Effect, Notice};
use crate::tui::feeds::Slot;
use crate::tui::screens::system::{finished, run};
use crate::tui::screens::{dim_line, s};
use crate::tui::theme::{AMBER, CYAN, DIM, FG, GREEN, RED};
use crate::tui::widgets::{Confirm, Field, panel, render_rows};

const TARGET: usize = 0;
const GATEWAY: usize = 1;
const ADAPTER: usize = 2;
/// Columns of text inside a [`Confirm`] (its width less the border and margins).
const DIALOG_TEXT_W: usize = 52;

/// What the pane calls on the system. [`IpOps::system`] in the app; tests swap in
/// doubles (and [`Default`] is inert in tests, so none can change the network).
#[derive(Clone, Copy)]
pub struct IpOps {
    pub load: fn() -> Result<Config>,
    pub setip_adapter: fn(Option<&str>) -> Result<Adapter>,
    pub find_adapter: fn(&str) -> Result<Adapter>,
    pub apply: fn(&str, &IpTarget) -> Result<()>,
    pub wait: fn(&str, bool) -> Option<Adapter>,
    pub restart: fn(&str) -> Result<()>,
    pub flush: fn() -> Result<()>,
}

impl IpOps {
    /// The real ones: `avlt.toml` next to the exe and `avlt_platform::net`.
    #[cfg_attr(test, allow(dead_code))]
    pub fn system() -> IpOps {
        IpOps {
            load: crate::cli::env::load_config,
            setip_adapter: pnet::setip_adapter,
            find_adapter: pnet::find_adapter,
            apply: pnet::apply_ip_target,
            wait: pnet::wait_for_change,
            restart: pnet::restart_adapter,
            flush: pnet::flush_dns,
        }
    }
}

impl Default for IpOps {
    #[cfg(not(test))]
    fn default() -> Self {
        IpOps::system()
    }

    /// Nothing reaches the system from a test that forgot its doubles.
    #[cfg(test)]
    fn default() -> Self {
        fn no<T>() -> Result<T> {
            Err(avlt_core::Error::Other("not in tests".into()))
        }
        IpOps {
            load: || Ok(Config::default()),
            setip_adapter: |_| no(),
            find_adapter: |_| no(),
            apply: |_, _| no(),
            wait: |_, _| None,
            restart: |_| no(),
            flush: no,
        }
    }
}

/// A change the user confirmed.
#[derive(Debug, Clone, PartialEq)]
pub enum IpAction {
    SetIp { adapter: String, target: IpTarget },
    Restart { adapter: String },
    RelaunchAdmin,
}

/// What the adapter lookup is for.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    Set(IpTarget),
    Restart,
}

/// The last change's outcome, shown under the form.
#[derive(Debug, Clone)]
enum Outcome {
    Changed(IpChange),
    Restarted(String),
    Failed(String),
}

/// The part of `avlt.toml` the pane uses.
#[derive(Debug, Clone, Default)]
pub struct IpSettings {
    pub profiles: BTreeMap<String, IpProfile>,
    pub iface: Option<String>,
}

pub struct IpConfigPane {
    pub form: EditForm,
    pub ops: IpOps,
    pub confirm: Option<Confirm<IpAction>>,
    config: Slot<IpSettings>,
    config_task: Task<Config>,
    /// `r` asked to read `avlt.toml` again.
    config_stale: bool,
    lookup: Task<Adapter>,
    pending: Option<Pending>,
    change: Task<IpChange>,
    restart: Task<String>,
    flush: Task<()>,
    /// What the running change does, for the status line.
    running: String,
    outcome: Option<Outcome>,
}

impl Default for IpConfigPane {
    fn default() -> Self {
        IpConfigPane {
            form: EditForm::new(vec![
                Field::text("Target").with_value("dhcp"),
                Field::text("Gateway"),
                Field::text("Adapter"),
            ]),
            ops: IpOps::default(),
            confirm: None,
            config: Slot::Loading,
            config_task: Task::default(),
            config_stale: false,
            lookup: Task::default(),
            pending: None,
            change: Task::default(),
            restart: Task::default(),
            flush: Task::default(),
            running: String::new(),
            outcome: None,
        }
    }
}

/// A notice in `level`.
fn notice(text: impl Into<String>, level: Level) -> Notice {
    Notice {
        text: text.into(),
        level: Some(level),
    }
}

/// `text` as dialog lines in `color`.
fn wrapped(text: &str, color: ratatui::style::Color) -> Vec<Line<'static>> {
    wrap(text, DIALOG_TEXT_W)
        .into_iter()
        .map(|l| Line::styled(l, Style::new().fg(color)))
        .collect()
}

/// `before`, then the adapter name quoted and followed by `after` (`?`), as dialog
/// lines in [`FG`]. The quoted name is one segment, exactly as it will be applied
/// (spaces kept); too long for the dialog, it loses its middle, never its end.
fn named_lines(before: &str, name: &str, after: &str) -> Vec<Line<'static>> {
    let mut lines = wrap(before, DIALOG_TEXT_W);
    let quotes = 2 + after.chars().count();
    let seg = format!(
        "'{}'{after}",
        ellipsize_middle(name, DIALOG_TEXT_W.saturating_sub(quotes))
    );
    let seg_w = seg.chars().count();
    match lines.last_mut() {
        Some(last) if last.chars().count() + 1 + seg_w <= DIALOG_TEXT_W => {
            last.push(' ');
            last.push_str(&seg);
        }
        _ => lines.push(seg),
    }
    lines
        .into_iter()
        .map(|l| Line::styled(l, Style::new().fg(FG)))
        .collect()
}

/// `text` in at most `width` chars: the start and the end with `…` between them.
fn ellipsize_middle(text: &str, width: usize) -> String {
    let n = text.chars().count();
    if n <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let keep = width - 1;
    let head = keep.div_ceil(2);
    let tail = keep - head;
    let start: String = text.chars().take(head).collect();
    let end: String = text.chars().skip(n - tail).collect();
    format!("{start}…{end}")
}

/// The dialog that offers to start avlt again as administrator; `what` needs it.
fn relaunch_dialog(what: &str) -> Confirm<IpAction> {
    let mut lines = wrapped(&format!("{what} needs administrator rights."), FG);
    lines.extend(wrapped(
        "avlt starts again as administrator; this one closes.",
        DIM,
    ));
    Confirm::new(
        "Relaunch as administrator?",
        lines,
        "Relaunch",
        IpAction::RelaunchAdmin,
    )
}

/// `Ethernet · now 192.168.1.42/24 · DHCP` for the dialogs.
fn adapter_line(a: &Adapter) -> String {
    let kind = match a.kind {
        AdapterKind::Ethernet => "Ethernet",
        AdapterKind::Wifi => "Wi-Fi",
        AdapterKind::Loopback => "Loopback",
        AdapterKind::Other => "Other",
    };
    let ip = a.primary_ipv4().map_or_else(
        || "no IPv4".to_string(),
        |c| format!("{}/{}", c.address, c.prefix),
    );
    let mode = if a.dhcp { "DHCP" } else { "static" };
    let state = if a.up { "" } else { " · down" };
    format!("{kind} · now {ip} · {mode}{state}")
}

impl IpConfigPane {
    /// The form is edited or a dialog is open: they take every key.
    pub fn text_focus(&self) -> bool {
        self.confirm.is_some() || self.form.text_focus()
    }

    /// The adapter is being looked up (a dialog follows).
    pub fn looking_up(&self) -> bool {
        self.lookup.is_running()
    }

    /// An IP change or an adapter restart runs: no other may start.
    fn changing(&self) -> bool {
        self.change.is_running() || self.restart.is_running()
    }

    /// Something that changes the system runs.
    pub fn busy(&self) -> bool {
        self.changing() || self.flush.is_running()
    }

    /// The pane is left: the field stops taking keys, an open dialog is cancelled and a
    /// lookup dropped (its dialog would open elsewhere). A running change goes on.
    pub fn cancel_pending(&mut self) {
        self.form.stop();
        self.confirm = None;
        self.lookup.cancel();
        self.pending = None;
    }

    /// `r`: `avlt.toml` is read again at the next tick on the pane.
    pub fn refresh(&mut self) {
        self.config_stale = true;
    }

    /// The `avlt.toml` read (the runner's), or its error.
    pub fn set_config(&mut self, r: std::result::Result<Config, String>) {
        self.config = Slot::from_result(r.map(|c| IpSettings {
            profiles: c.ip_profiles,
            iface: c.iface,
        }));
    }

    /// Reads `avlt.toml` on the runner the first time the pane shows, and after `r`.
    pub fn ensure_config(&mut self, runner: &Runner) {
        let due = matches!(self.config, Slot::Loading) || self.config_stale;
        if !due || self.config_task.is_running() {
            return;
        }
        self.config_stale = false;
        let load = self.ops.load;
        self.config_task.start(run(runner, move |_| load()));
    }

    /// What the jobs posted: a notice for a finished change, and `true` when the
    /// network changed (the adapters are read again).
    pub fn poll(&mut self) -> (Option<Notice>, bool) {
        if let Some(r) = finished(&mut self.config_task) {
            self.set_config(r);
        }
        let mut out = None;
        let mut changed = false;
        if let Some(r) = finished(&mut self.lookup) {
            match (r, self.pending.take()) {
                (Ok(a), Some(p)) => self.ask(p, &a),
                (Err(e), Some(_)) => {
                    let e = field_error(&e).replace("with --iface", "in the Adapter field");
                    self.form.form.set_error(ADAPTER, Some(e));
                }
                (_, None) => {}
            }
        }
        if let Some(r) = finished(&mut self.change) {
            changed = true;
            out = Some(match r {
                Ok(c) => {
                    let n = notice(format!("{} set on '{}'", c.applied, c.adapter), Level::Good);
                    self.outcome = Some(Outcome::Changed(c));
                    n
                }
                Err(e) => {
                    self.outcome = Some(Outcome::Failed(format!("IP not changed: {e}")));
                    notice(format!("IP not changed: {e}"), Level::Bad)
                }
            });
        }
        if let Some(r) = finished(&mut self.restart) {
            changed = true;
            out = Some(match r {
                Ok(name) => {
                    let n = notice(format!("Adapter '{name}' restarted"), Level::Good);
                    self.outcome = Some(Outcome::Restarted(name));
                    n
                }
                Err(e) => {
                    self.outcome = Some(Outcome::Failed(e.clone()));
                    notice(e, Level::Bad)
                }
            });
        }
        if let Some(r) = finished(&mut self.flush) {
            out = Some(match r {
                Ok(()) => notice("DNS cache cleared", Level::Good),
                Err(e) => notice(format!("DNS cache not cleared: {e}"), Level::Bad),
            });
        }
        (out, changed)
    }

    /// Opens the dialog for `p` on the adapter just looked up.
    fn ask(&mut self, p: Pending, a: &Adapter) {
        let name = a.name.clone();
        let mut lines = Vec::new();
        let (title, label, action) = match p {
            Pending::Set(target) => {
                lines.extend(named_lines(&format!("Set {target} on"), &name, "?"));
                (
                    "Change the IP configuration?",
                    "Apply",
                    IpAction::SetIp {
                        adapter: name,
                        target,
                    },
                )
            }
            Pending::Restart => {
                lines.extend(named_lines("Restart adapter", &name, "?"));
                lines.extend(wrapped("Its connections drop for a few seconds.", FG));
                (
                    "Restart adapter?",
                    "Restart",
                    IpAction::Restart { adapter: name },
                )
            }
        };
        lines.extend(wrapped(&adapter_line(a), DIM));
        if a.kind == AdapterKind::Wifi {
            lines.extend(wrapped("This is a Wi-Fi adapter.", AMBER));
        }
        self.confirm = Some(Confirm::new(title, lines, label, action));
    }

    /// A key; `true` when the pane used it. `selected` is the adapter list's selection
    /// (`a` puts its name in the Adapter field).
    pub fn handle(&mut self, key: KeyEvent, selected: Option<&str>, cx: &mut Cx) -> bool {
        if let Some(dialog) = &mut self.confirm {
            if let Some(answer) = dialog.handle(key) {
                self.answer(answer, cx);
            }
            return true;
        }
        if self.cycle_key(key) {
            return true;
        }
        match self.form.handle(key) {
            EditKey::Submit => {
                self.request_set(cx);
                true
            }
            EditKey::Used => true,
            EditKey::Ignored => match key.code {
                KeyCode::Char('R') => {
                    self.request_restart(cx);
                    true
                }
                KeyCode::Char('F') => {
                    self.start_flush(cx);
                    true
                }
                KeyCode::Char('a') => match selected {
                    Some(name) => {
                        self.form.form.fields[ADAPTER] = Field::text("Adapter").with_value(name);
                        true
                    }
                    None => false,
                },
                _ => false,
            },
        }
    }

    /// A click answers an open dialog or edits the form.
    pub fn on_mouse(&mut self, m: MouseEvent, cx: &mut Cx) {
        if let Some(dialog) = &mut self.confirm {
            if let Some(answer) = dialog.on_mouse(m) {
                self.answer(answer, cx);
            }
            return;
        }
        self.form.on_mouse(m);
    }

    fn answer(&mut self, answer: Option<IpAction>, cx: &mut Cx) {
        self.confirm = None;
        if let Some(action) = answer {
            self.run_action(action, cx);
        }
    }

    /// The target choices: `dhcp` and the profiles.
    fn choices(&self) -> Vec<String> {
        let mut out = vec!["dhcp".to_string()];
        if let Some(c) = self.config.ready() {
            out.extend(c.profiles.keys().cloned());
        }
        out
    }

    /// `←`/`→` in the Target field go through the choices while it holds one of them
    /// (or nothing); with an address typed they move the cursor.
    fn cycle_key(&mut self, key: KeyEvent) -> bool {
        let forward = match key.code {
            KeyCode::Left => false,
            KeyCode::Right => true,
            _ => return false,
        };
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if !plain || !self.form.text_focus() || self.form.form.focus != TARGET {
            return false;
        }
        let choices = self.choices();
        let cur = self.form.form.text(TARGET).trim().to_string();
        let at = if cur.is_empty() {
            // Blank: Right gives the first choice, Left the last.
            Some(if forward { choices.len() - 1 } else { 0 })
        } else {
            choices.iter().position(|c| c.eq_ignore_ascii_case(&cur))
        };
        let Some(at) = at else {
            return false;
        };
        let n = choices.len();
        let next = if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        };
        self.form.form.fields[TARGET] = Field::text("Target").with_value(&choices[next]);
        true
    }

    /// The settings, or why there are none yet (as a notice).
    fn settings(&self, cx: &mut Cx) -> Option<IpSettings> {
        match &self.config {
            Slot::Ready(c) => Some(c.clone()),
            Slot::Loading => {
                cx.notice = Some(notice(
                    "Reading avlt.toml: try again in a moment",
                    Level::Warn,
                ));
                None
            }
            Slot::Failed(e) => {
                cx.notice = Some(notice(
                    format!("avlt.toml could not be read: {e}"),
                    Level::Bad,
                ));
                None
            }
        }
    }

    /// Nothing else may start: a change runs or a dialog is on its way.
    fn blocked(&self, cx: &mut Cx) -> bool {
        if self.changing() {
            cx.notice = Some(notice(
                "A network change is running: wait for it to finish",
                Level::Warn,
            ));
            return true;
        }
        self.looking_up()
    }

    /// `Enter`: parse, then the relaunch dialog or the adapter lookup.
    fn request_set(&mut self, cx: &mut Cx) {
        if self.blocked(cx) {
            return;
        }
        let Some(cfg) = self.settings(cx) else {
            return;
        };
        for i in [TARGET, GATEWAY, ADAPTER] {
            self.form.form.set_error(i, None);
        }
        let gateway = self.form.form.text(GATEWAY).trim().to_string();
        if !gateway.is_empty() && gateway.parse::<Ipv4Addr>().is_err() {
            self.form
                .form
                .set_error(GATEWAY, Some(format!("'{gateway}' is not an IPv4 address")));
            return self.form.edit_field(GATEWAY);
        }
        let gateway = Some(gateway.as_str()).filter(|g| !g.is_empty());
        let target = match parse_ip_target(self.form.form.text(TARGET), gateway, &cfg.profiles) {
            Ok(t) => t,
            Err(e) => {
                self.form
                    .form
                    .set_error(TARGET, Some(field_error(&e.to_string())));
                return self.form.edit_field(TARGET);
            }
        };
        if !cx.admin {
            self.confirm = Some(relaunch_dialog("Changing the IP configuration"));
            return;
        }
        self.start_lookup(Pending::Set(target), &cfg, cx.runner);
    }

    /// `R`: the relaunch dialog, or the adapter lookup.
    pub fn request_restart(&mut self, cx: &mut Cx) {
        if self.blocked(cx) {
            return;
        }
        if !cx.admin {
            self.confirm = Some(relaunch_dialog("Restarting an adapter"));
            return;
        }
        let Some(cfg) = self.settings(cx) else {
            return;
        };
        self.form.form.set_error(ADAPTER, None);
        self.start_lookup(Pending::Restart, &cfg, cx.runner);
    }

    /// Looks the adapter up on the runner; the dialog opens when it is found.
    fn start_lookup(&mut self, p: Pending, cfg: &IpSettings, runner: &Runner) {
        let typed = Some(self.form.form.text(ADAPTER).trim().to_string()).filter(|t| !t.is_empty());
        let iface = cfg.iface.clone();
        let ops = self.ops;
        self.pending = Some(p);
        self.lookup.start(run(runner, move |_| match typed {
            Some(name) => (ops.find_adapter)(&name),
            None => (ops.setip_adapter)(iface.as_deref()),
        }));
    }

    /// `F`: flushes at once (no dialog, as `net flushdns`).
    fn start_flush(&mut self, cx: &mut Cx) {
        if self.flush.is_running() {
            return;
        }
        if self.changing() {
            cx.notice = Some(Notice {
                text: "A network change is running: flush DNS after it".into(),
                level: None,
            });
            return;
        }
        let flush = self.ops.flush;
        self.flush.start(run(cx.runner, move |_| flush()));
    }

    /// Carries out a confirmed action, unless a change already runs.
    fn run_action(&mut self, action: IpAction, cx: &mut Cx) {
        if action == IpAction::RelaunchAdmin {
            return cx.effects.push(Effect::RelaunchAdmin);
        }
        if self.blocked(cx) {
            return;
        }
        let ops = self.ops;
        match action {
            IpAction::SetIp { adapter, target } => {
                self.running = format!("Applying {target} on '{adapter}'…");
                self.change.start(run(cx.runner, move |_| {
                    (ops.apply)(&adapter, &target)?;
                    // As the CLI: up to 8 s for a DHCP lease, 800 ms after a static
                    // change. The change is done: a failed re-read only leaves no
                    // addresses in the result.
                    let after = (ops.wait)(&adapter, target == IpTarget::Dhcp);
                    Ok(IpChange::new(&adapter, target, after.as_ref()))
                }));
            }
            IpAction::Restart { adapter } => {
                self.running = format!(
                    "Restarting adapter '{adapter}'… its connections drop for a few seconds"
                );
                self.restart.start(run(cx.runner, move |_| {
                    (ops.restart)(&adapter)?;
                    Ok(adapter)
                }));
            }
            IpAction::RelaunchAdmin => {}
        }
    }

    /// What the Target field would set, for the line under the form.
    fn preview(&self) -> Option<Line<'static>> {
        let cfg = self.config.ready()?;
        let text = self.form.form.text(TARGET).trim();
        let gw = self.form.form.text(GATEWAY).trim();
        let target =
            parse_ip_target(text, Some(gw).filter(|g| !g.is_empty()), &cfg.profiles).ok()?;
        let what = if cfg.profiles.contains_key(text) {
            format!("  (profile {text})")
        } else {
            String::new()
        };
        Some(Line::from(vec![
            s("→ ", DIM),
            s(target.to_string(), CYAN),
            s(what, DIM),
        ]))
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let blk = panel("IP CONFIG", CYAN, Some("changes this PC's network"));
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        let [form, preview, _, hints, _, status] = Layout::vertical([
            Constraint::Length(self.form.height()),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(5),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        self.form.render(f, form);
        let preview_line = match &self.config {
            Slot::Loading => Some(dim_line("Reading avlt.toml…")),
            Slot::Failed(e) => Some(Line::from(s(format!("avlt.toml: {e}"), RED))),
            Slot::Ready(_) => self.preview(),
        };
        if let Some(l) = preview_line {
            f.render_widget(Paragraph::new(l), preview);
        }
        let profiles = self
            .config
            .ready()
            .map(|c| c.profiles.keys().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        let hint_lines = vec![
            dim_line("e edit · Enter apply · R restart adapter · F flush DNS"),
            dim_line("a: the adapter selected on the left goes in the Adapter field"),
            dim_line(format!(
                "Target: dhcp, a profile ({profiles}; ←→ in the field) or 192.168.1.25/24"
            )),
            dim_line("Blank adapter: avlt.toml iface, 'Ethernet' or a wired default route"),
            dim_line("Wi-Fi is never picked: type its name to change it."),
        ];
        f.render_widget(Paragraph::new(hint_lines), hints);
        self.render_status(f, status);
    }

    fn render_status(&self, f: &mut Frame, area: Rect) {
        let line = |l: Line<'static>| Paragraph::new(l);
        if self.lookup.is_running() {
            return f.render_widget(line(dim_line("Looking up the adapter…")), area);
        }
        if self.changing() {
            return f.render_widget(line(Line::from(s(self.running.clone(), AMBER))), area);
        }
        if self.flush.is_running() {
            return f.render_widget(line(dim_line("Flushing the DNS cache…")), area);
        }
        match &self.outcome {
            None => {}
            Some(Outcome::Failed(e)) => f.render_widget(line(Line::from(s(e.clone(), RED))), area),
            Some(Outcome::Restarted(name)) => f.render_widget(
                line(Line::from(s(format!("Adapter '{name}' restarted"), GREEN))),
                area,
            ),
            Some(Outcome::Changed(c)) => render_change(f, area, c),
        }
        if matches!(self.flush.status, Status::Failed(_)) && self.outcome.is_none() {
            f.render_widget(line(Line::from(s("DNS cache not cleared", RED))), area);
        }
    }
}

/// The change and the adapter as read again afterwards.
fn render_change(f: &mut Frame, area: Rect, c: &IpChange) {
    let [head, rows] = Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(area);
    f.render_widget(
        Paragraph::new(Line::from(vec![
            s("OK  ", GREEN),
            s(format!("{} on '{}'", c.applied, c.adapter), FG),
        ])),
        head,
    );
    if c.ipv4.is_empty() {
        let l = Line::from(s("No IP yet, wait and press r", AMBER));
        return f.render_widget(Paragraph::new(l), rows);
    }
    let mut list: Vec<(String, String, Option<Level>)> = c
        .ipv4
        .iter()
        .map(|a| {
            (
                "IP".to_string(),
                format!("{}/{}", a.address, a.prefix),
                None,
            )
        })
        .collect();
    let gws: Vec<String> = c.gateways.iter().map(ToString::to_string).collect();
    list.push((
        "Gateway".into(),
        if gws.is_empty() {
            "(none)".into()
        } else {
            gws.join(", ")
        },
        None,
    ));
    list.push((
        "Mode".into(),
        if c.dhcp { "DHCP" } else { "static" }.into(),
        None,
    ));
    render_rows(f, rows, &[], &list);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ellipsize_keeps_both_ends() {
        assert_eq!(ellipsize_middle("Ethernet  2", 20), "Ethernet  2");
        assert_eq!(ellipsize_middle("abcdefghij", 5), "ab…ij");
        assert_eq!(ellipsize_middle("abcdefghij", 6), "abc…ij");
        assert_eq!(ellipsize_middle("abc", 0), "");
    }

    #[test]
    fn long_name_is_one_segment_cut_in_the_middle() {
        let name = format!("Start {} End", "x".repeat(80));
        let lines: Vec<String> = named_lines("Restart adapter", &name, "?")
            .iter()
            .map(ToString::to_string)
            .collect();
        let seg = lines.iter().find(|l| l.starts_with("'Start")).unwrap();
        assert!(seg.ends_with(" End'?") && seg.contains('…'), "{seg}");
        assert_eq!(seg.chars().count(), DIALOG_TEXT_W);
    }
}
