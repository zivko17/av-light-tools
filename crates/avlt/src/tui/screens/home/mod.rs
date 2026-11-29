//! Tab 1: the live dashboard. Eight panels read the shared feeds and the session's scan;
//! `Tab` moves the focus, `Enter` opens the focused panel's tab, `s` scans.
//!
//! Layout: from [`FULL_COLS`] the mockup's three rows (Network, Traffic, Latency /
//! System, Audio, Video / Scan, EDID); narrower, two columns (Network+Latency,
//! System+Audio, Video+EDID) with Scan across, and Traffic folded into Network's
//! sparklines.

mod panels;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::symbols::Marker;

use super::scan::{ScanState, start_scan};
use crate::tui::app::{Cx, Tab};
use crate::tui::feeds::Feeds;
use crate::tui::screen::Screen;
use crate::tui::theme::FULL_COLS;

/// Height of the first two rows in the full layout.
const ROW_H: u16 = 14;

/// The panels, in focus order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HomePanel {
    #[default]
    Network,
    Traffic,
    Latency,
    System,
    Audio,
    Video,
    Scan,
    Edid,
}

impl HomePanel {
    const ALL: [HomePanel; 8] = [
        HomePanel::Network,
        HomePanel::Traffic,
        HomePanel::Latency,
        HomePanel::System,
        HomePanel::Audio,
        HomePanel::Video,
        HomePanel::Scan,
        HomePanel::Edid,
    ];

    /// The tab with the panel's detail.
    pub fn tab(self) -> Tab {
        match self {
            HomePanel::Network | HomePanel::Traffic | HomePanel::Latency => Tab::Network,
            HomePanel::System => Tab::System,
            HomePanel::Audio => Tab::Audio,
            HomePanel::Video => Tab::Video,
            HomePanel::Scan => Tab::Scan,
            HomePanel::Edid => Tab::Edid,
        }
    }
}

/// The dashboard's state: which panel has the focus, and where each was drawn.
#[derive(Default)]
pub struct HomeScreen {
    pub focus: HomePanel,
    areas: Vec<(Rect, HomePanel)>,
    /// The last draw used the narrow layout (no Traffic panel).
    narrow: bool,
}

impl Screen for HomeScreen {
    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("Tab", "panel"), ("⏎", "open"), ("s", "scan")]
    }
}

impl HomeScreen {
    /// Moves the focus by `step` panels, skipping Traffic when it is not drawn.
    fn move_focus(&mut self, step: isize) {
        let shown: Vec<HomePanel> = HomePanel::ALL
            .into_iter()
            .filter(|&p| !(self.narrow && p == HomePanel::Traffic))
            .collect();
        let n = isize::try_from(shown.len()).unwrap_or(1);
        let at = shown.iter().position(|&p| p == self.focus).unwrap_or(0);
        let at = isize::try_from(at).unwrap_or(0);
        let next = usize::try_from((at + step).rem_euclid(n)).unwrap_or(0);
        self.focus = shown.get(next).copied().unwrap_or_default();
    }

    /// Applies a key; returns the tab to open (`Enter`).
    pub fn handle(&mut self, key: KeyEvent, state: &mut ScanState, cx: &mut Cx) -> Option<Tab> {
        match key.code {
            KeyCode::Tab => self.move_focus(1),
            KeyCode::BackTab => self.move_focus(-1),
            KeyCode::Enter => return Some(self.focus.tab()),
            KeyCode::Char('s') => start_scan(state, cx),
            _ => {}
        }
        None
    }

    /// A click focuses the panel under it.
    pub fn on_mouse(&mut self, m: MouseEvent) {
        if m.kind != MouseEventKind::Down(MouseButton::Left) {
            return;
        }
        let at = Position::new(m.column, m.row);
        if let Some(&(_, p)) = self.areas.iter().find(|(r, _)| r.contains(at)) {
            self.focus = p;
        }
    }

    pub fn render(
        &mut self,
        f: &mut Frame,
        area: Rect,
        state: &ScanState,
        feeds: &Feeds,
        marker: Marker,
    ) {
        self.areas = layout(area);
        self.narrow = area.width < FULL_COLS;
        for &(r, p) in &self.areas {
            let focus = p == self.focus;
            match p {
                HomePanel::Network => panels::network(f, r, feeds, focus),
                HomePanel::Traffic => panels::traffic(f, r, feeds, focus, marker),
                HomePanel::Latency => panels::latency(f, r, feeds, focus),
                HomePanel::System => panels::system(f, r, feeds, focus),
                HomePanel::Audio => panels::audio(f, r, feeds, focus),
                HomePanel::Video => panels::video(f, r, feeds, focus),
                HomePanel::Scan => panels::scan(f, r, state, focus),
                HomePanel::Edid => panels::edid(f, r, feeds, focus),
            }
        }
    }
}

/// Where each panel goes in `area`.
fn layout(area: Rect) -> Vec<(Rect, HomePanel)> {
    use HomePanel as P;
    if area.width >= FULL_COLS {
        // Two rows of 14 when the height allows, the rest for Scan and EDID.
        let h = ROW_H.min(area.height.saturating_sub(6) / 2);
        let [r1, r2, r3] = Layout::vertical([
            Constraint::Length(h),
            Constraint::Length(h),
            Constraint::Fill(1),
        ])
        .areas(area);
        let [net, traf, lat] = Layout::horizontal([
            Constraint::Percentage(34),
            Constraint::Percentage(38),
            Constraint::Percentage(28),
        ])
        .areas(r1);
        let [sys, aud, vid] = Layout::horizontal([
            Constraint::Percentage(34),
            Constraint::Percentage(33),
            Constraint::Percentage(33),
        ])
        .areas(r2);
        let [scan, edid] =
            Layout::horizontal([Constraint::Percentage(62), Constraint::Percentage(38)]).areas(r3);
        vec![
            (net, P::Network),
            (traf, P::Traffic),
            (lat, P::Latency),
            (sys, P::System),
            (aud, P::Audio),
            (vid, P::Video),
            (scan, P::Scan),
            (edid, P::Edid),
        ]
    } else {
        let h = ROW_H.min(area.height.saturating_sub(6) / 3);
        let [r1, r2, r3, r4] = Layout::vertical([
            Constraint::Length(h),
            Constraint::Length(h),
            Constraint::Length(h),
            Constraint::Fill(1),
        ])
        .areas(area);
        let halves = |r: Rect| {
            let [a, b] =
                Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
                    .areas(r);
            (a, b)
        };
        let (net, lat) = halves(r1);
        let (sys, aud) = halves(r2);
        let (vid, edid) = halves(r3);
        vec![
            (net, P::Network),
            (lat, P::Latency),
            (sys, P::System),
            (aud, P::Audio),
            (vid, P::Video),
            (edid, P::Edid),
            (r4, P::Scan),
        ]
    }
}

#[cfg(test)]
mod tests;
