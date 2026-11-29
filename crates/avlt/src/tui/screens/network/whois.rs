//! Who is on: `net whoison`. The MAC of a host on the local subnet (from the neighbour
//! table after one ping) and its vendor: the embedded OUI table, then macvendors.com
//! unless "Offline" is on.

use avlt_core::net::model::{VendorSource, WhoIsOn};
use avlt_core::sys::format::Level;
use avlt_platform::net as pnet;
use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseEvent};
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::edit::{EditForm, EditKey};
use crate::jobs::{Msg, Runner, Status, Task};
use crate::tui::feeds::error_text;
use crate::tui::screens::system::finished;
use crate::tui::screens::{dim_line, s};
use crate::tui::theme::{AMBER, CYAN, RED};
use crate::tui::widgets::{Field, panel, render_rows};

const HOST: usize = 0;
const OFFLINE: usize = 1;

/// What a host without a neighbour entry shows.
pub const NO_ARP: &str = "No ARP response (host offline or outside the local subnet)";

pub struct WhoisPane {
    pub form: EditForm,
    pub task: Task<WhoIsOn>,
}

impl Default for WhoisPane {
    fn default() -> Self {
        WhoisPane {
            form: EditForm::new(vec![
                Field::text("Host"),
                Field::toggle("Offline (embedded OUI only)", false),
            ]),
            task: Task::default(),
        }
    }
}

impl WhoisPane {
    pub fn text_focus(&self) -> bool {
        self.form.text_focus()
    }

    pub fn poll(&mut self) {
        // The result shows in the pane.
        let _ = finished(&mut self.task);
    }

    /// A key; `true` when the pane used it.
    pub fn handle(&mut self, key: KeyEvent, runner: &Runner) -> bool {
        match self.form.handle(key) {
            EditKey::Submit => {
                self.start(runner);
                true
            }
            EditKey::Used => true,
            EditKey::Ignored if key.code == KeyCode::Esc && self.task.is_running() => {
                self.task.cancel();
                true
            }
            EditKey::Ignored => false,
        }
    }

    pub fn on_mouse(&mut self, m: MouseEvent) {
        self.form.on_mouse(m);
    }

    fn start(&mut self, runner: &Runner) {
        let host = self.form.form.text(HOST).trim().to_string();
        if host.is_empty() {
            self.form.form.set_error(HOST, Some("required".into()));
            self.form.edit_field(HOST);
            return;
        }
        if self.task.is_running() {
            return;
        }
        let online = !self.form.form.toggle(OFFLINE);
        self.task.start(runner.spawn(move |tx| async move {
            let r = async {
                let ip = tokio::task::spawn_blocking(move || pnet::resolve_ipv4(&host))
                    .await
                    .map_err(|e| avlt_core::Error::Other(e.to_string()))??;
                pnet::whoison(ip, online).await
            }
            .await;
            tx.send(Msg::Finished(r.map_err(|e| error_text(&e))));
        }));
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect) {
        let blk = panel("WHO IS ON", CYAN, Some("local subnet"));
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        let [form, hint, _, result] = Layout::vertical([
            Constraint::Length(self.form.height()),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(inner);
        self.form.render(f, form);
        f.render_widget(
            Paragraph::new(dim_line(
                "e edit · Space in the form flips Offline · Enter identify",
            )),
            hint,
        );
        match &self.task.status {
            Status::Idle => {}
            Status::Running { .. } => {
                f.render_widget(Paragraph::new(dim_line("Asking the host…")), result);
            }
            Status::Failed(e) => {
                f.render_widget(Paragraph::new(Line::from(s(e.clone(), RED))), result);
            }
            Status::Done(w) => render_result(f, result, w),
        }
    }
}

/// IP, MAC, vendor and where the vendor came from; without a MAC, [`NO_ARP`].
fn render_result(f: &mut Frame, area: Rect, w: &WhoIsOn) {
    let [top, rows] = Layout::vertical([Constraint::Length(2), Constraint::Fill(1)]).areas(area);
    if w.mac.is_none() {
        f.render_widget(Paragraph::new(Line::from(s(NO_ARP, AMBER))), top);
    }
    let mut list = vec![("IP".to_string(), w.ip.to_string(), None)];
    if let Some(mac) = &w.mac {
        list.push(("MAC".into(), mac.clone(), None));
        let (vendor, level) = match &w.vendor {
            Some(v) => (v.clone(), Some(Level::Good)),
            None => ("(unknown)".to_string(), None),
        };
        list.push(("Vendor".into(), vendor, level));
        let source = match w.vendor_source {
            Some(VendorSource::Oui) => "embedded OUI table",
            Some(VendorSource::Api) => "macvendors.com",
            None => "—",
        };
        list.push(("Source".into(), source.into(), None));
    }
    let at = if w.mac.is_none() { rows } else { area };
    render_rows(f, at, &[], &list);
}
