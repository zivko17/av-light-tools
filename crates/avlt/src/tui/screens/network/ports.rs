//! Ports: `net portcheck` and `net portscan`. A host and a port (80 by default);
//! `Enter` checks that port (a 1 s TCP connect), `s` probes [`COMMON_PORTS`].

use std::net::Ipv4Addr;

use avlt_core::net::model::PortStatus;
use avlt_core::net::ports::COMMON_PORTS;
use avlt_platform::net as pnet;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::edit::{EditForm, EditKey, field_error};
use crate::jobs::{Msg, Runner, Status, Task};
use crate::tui::feeds::error_text;
use crate::tui::screens::system::finished;
use crate::tui::screens::{b, dim_line, s};
use crate::tui::theme::{AMBER, CYAN, DIM, FG, GREEN, RED};
use crate::tui::widgets::{Field, panel};

const HOST: usize = 0;
const PORT: usize = 1;

/// The pane's form and its two jobs.
pub struct PortsPane {
    pub form: EditForm,
    /// The checked address, port and whether it answered.
    pub check: Task<(Ipv4Addr, u16, bool)>,
    /// The scanned address and its ports.
    pub scan: Task<(Ipv4Addr, Vec<PortStatus>)>,
}

impl Default for PortsPane {
    fn default() -> Self {
        PortsPane {
            form: EditForm::new(vec![
                Field::text("Host"),
                Field::int("Port", "", Some(1)).with_value("80"),
            ]),
            check: Task::default(),
            scan: Task::default(),
        }
    }
}

/// Resolves `host` on the blocking pool (a name may take a while), as the feeds show
/// errors.
async fn resolve(host: String) -> Result<Ipv4Addr, String> {
    tokio::task::spawn_blocking(move || pnet::resolve_ipv4(&host))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| error_text(&e))
}

impl PortsPane {
    pub fn text_focus(&self) -> bool {
        self.form.text_focus()
    }

    /// A check or a scan runs.
    pub fn running(&self) -> bool {
        self.check.is_running() || self.scan.is_running()
    }

    pub fn poll(&mut self) {
        // Their results show in the pane.
        let _ = finished(&mut self.check);
        let _ = finished(&mut self.scan);
    }

    /// The host, or its field marked.
    fn host(&mut self) -> Option<String> {
        let host = self.form.form.text(HOST).trim().to_string();
        if host.is_empty() {
            self.form.form.set_error(HOST, Some("required".into()));
            self.form.edit_field(HOST);
            return None;
        }
        Some(host)
    }

    /// The port, 1 to 65535, or its field marked.
    fn port(&mut self) -> Option<u16> {
        let port = self
            .form
            .form
            .int(PORT)
            .and_then(|p| u16::try_from(p).map_err(|_| "must be at most 65535".to_string()));
        match port {
            Ok(p) => Some(p),
            Err(e) => {
                self.form.form.set_error(PORT, Some(field_error(&e)));
                self.form.edit_field(PORT);
                None
            }
        }
    }

    /// A key; `true` when the pane used it.
    pub fn handle(&mut self, key: KeyEvent, runner: &Runner) -> bool {
        match self.form.handle(key) {
            EditKey::Submit => {
                self.start_check(runner);
                true
            }
            EditKey::Used => true,
            EditKey::Ignored => match key.code {
                KeyCode::Char('s') => {
                    self.start_scan(runner);
                    true
                }
                KeyCode::Esc if self.running() => {
                    self.check.cancel();
                    self.scan.cancel();
                    true
                }
                _ => false,
            },
        }
    }

    pub fn on_mouse(&mut self, m: MouseEvent) {
        self.form.on_mouse(m);
    }

    fn start_check(&mut self, runner: &Runner) {
        // Both fields checked, so both errors show at once.
        let (host, port) = (self.host(), self.port());
        let (Some(host), Some(port)) = (host, port) else {
            return;
        };
        if self.check.is_running() {
            return;
        }
        self.check.start(runner.spawn(move |tx| async move {
            let r = async {
                let ip = resolve(host).await?;
                Ok((ip, port, pnet::tcp_open(ip, port, pnet::TCP_TIMEOUT).await))
            }
            .await;
            tx.send(Msg::Finished(r));
        }));
    }

    fn start_scan(&mut self, runner: &Runner) {
        let Some(host) = self.host() else {
            return;
        };
        if self.scan.is_running() {
            return;
        }
        self.scan.start(runner.spawn(move |tx| async move {
            let r = async {
                let ip = resolve(host).await?;
                Ok((
                    ip,
                    pnet::port_scan(ip, COMMON_PORTS, pnet::TCP_TIMEOUT).await,
                ))
            }
            .await;
            tx.send(Msg::Finished(r));
        }));
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let blk = panel("PORTS", CYAN, Some("1 s TCP connect"));
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        let [form, hint, _, check, _, scan] = Layout::vertical([
            Constraint::Length(self.form.height()),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        self.form.render(f, form);
        f.render_widget(
            Paragraph::new(dim_line(
                "e edit · Enter check the port · s scan the common ports",
            )),
            hint,
        );
        f.render_widget(Paragraph::new(check_line(&self.check.status)), check);
        f.render_widget(Paragraph::new(scan_lines(&self.scan.status)), scan);
    }
}

/// The port check's result line.
fn check_line(status: &Status<(Ipv4Addr, u16, bool)>) -> Line<'static> {
    match status {
        Status::Idle => Line::default(),
        Status::Running { .. } => dim_line("Checking…"),
        Status::Done((ip, port, true)) => Line::from(vec![
            b("OPEN", GREEN),
            s(format!("  {ip}:{port} responds"), FG),
        ]),
        Status::Done((ip, port, false)) => Line::from(vec![
            b("CLOSED", AMBER),
            s(format!("  no response from {ip}:{port}"), FG),
        ]),
        Status::Failed(e) => Line::from(s(e.clone(), RED)),
    }
}

/// The scan's title and table.
fn scan_lines(status: &Status<(Ipv4Addr, Vec<PortStatus>)>) -> Vec<Line<'static>> {
    match status {
        Status::Idle => Vec::new(),
        Status::Running { .. } => vec![dim_line(format!(
            "Scanning {} common ports…",
            COMMON_PORTS.len()
        ))],
        Status::Failed(e) => vec![Line::from(s(e.clone(), RED))],
        Status::Done((ip, ports)) => {
            let open = ports.iter().filter(|p| p.open).count();
            let mut lines = vec![
                Line::from(vec![
                    b(format!("Common ports on {ip}"), FG),
                    s(format!("  {open} open"), DIM),
                ]),
                Line::from(s(
                    format!("{:<8}{:<14}{}", "PORT", "SERVICE", "STATUS"),
                    DIM,
                )),
            ];
            for p in ports {
                let (state, color) = if p.open {
                    ("OPEN", GREEN)
                } else {
                    ("closed", DIM)
                };
                lines.push(Line::from(vec![
                    s(format!("{:<8}{:<14}", p.port, p.service), FG),
                    s(state, color),
                ]));
            }
            lines
        }
    }
}
