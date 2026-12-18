//! Tab 1: the live dashboard. Seven monitoring panels read the shared feeds; `Tab` moves
//! the focus over the shown ones, `Enter` opens the focused panel's tab.
//!
//! Layout: from [`FULL_COLS`] three rows (Network, Latency / System, Audio, Video /
//! Traffic, EDID); narrower, four (Network+Latency, System+Audio, Video+EDID, Traffic).
//! Panels switched off in `[tui.home]` drop out and the rest reflow to fill the space.

mod panels;

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::symbols::Marker;
use ratatui::widgets::Paragraph;

use crate::tui::app::Tab;
use crate::tui::feeds::Feeds;
use crate::tui::screen::Screen;
use crate::tui::theme::{DIM, FULL_COLS};

/// Height of a row when the area allows.
const ROW_H: u16 = 14;

/// Shown when no panel is.
pub const EMPTY: &str = "All panels are hidden — press , to choose";

/// The panels, in focus order.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HomePanel {
    #[default]
    Network,
    Latency,
    System,
    Audio,
    Video,
    Traffic,
    Edid,
}

impl HomePanel {
    pub const ALL: [HomePanel; 7] = [
        HomePanel::Network,
        HomePanel::Latency,
        HomePanel::System,
        HomePanel::Audio,
        HomePanel::Video,
        HomePanel::Traffic,
        HomePanel::Edid,
    ];

    /// The panel's key in `[tui.home]`.
    pub fn key(self) -> &'static str {
        match self {
            HomePanel::Network => "network",
            HomePanel::Latency => "latency",
            HomePanel::System => "system",
            HomePanel::Audio => "audio",
            HomePanel::Video => "video",
            HomePanel::Traffic => "traffic",
            HomePanel::Edid => "edid",
        }
    }

    /// The panel's name (Settings).
    pub fn title(self) -> &'static str {
        match self {
            HomePanel::Network => "Network",
            HomePanel::Latency => "Latency",
            HomePanel::System => "System",
            HomePanel::Audio => "Audio",
            HomePanel::Video => "Video",
            HomePanel::Traffic => "Traffic",
            HomePanel::Edid => "EDID",
        }
    }

    /// The tab with the panel's detail.
    pub fn tab(self) -> Tab {
        match self {
            HomePanel::Network | HomePanel::Traffic | HomePanel::Latency => Tab::Network,
            HomePanel::System => Tab::System,
            HomePanel::Audio => Tab::Audio,
            HomePanel::Video => Tab::Video,
            HomePanel::Edid => Tab::Edid,
        }
    }
}

/// The dashboard's state: which panel has the focus, which are shown, and where each
/// was drawn.
pub struct HomeScreen {
    pub focus: HomePanel,
    visible: Vec<HomePanel>,
    /// The shown tabs, in header order: a panel's hint gives its tab's key.
    tabs: Vec<Tab>,
    areas: Vec<(Rect, HomePanel)>,
}

impl Default for HomeScreen {
    fn default() -> Self {
        HomeScreen {
            focus: HomePanel::default(),
            visible: HomePanel::ALL.to_vec(),
            tabs: Tab::ALL.to_vec(),
            areas: Vec::new(),
        }
    }
}

impl Screen for HomeScreen {
    fn screen_keys(&self) -> &'static [(&'static str, &'static str)] {
        &[("Tab", "panel"), ("⏎", "open")]
    }
}

impl HomeScreen {
    /// Sets the shown panels (in focus order); a hidden focus moves to the first shown.
    pub fn set_visible(&mut self, panels: Vec<HomePanel>) {
        self.visible = panels;
        if !self.visible.contains(&self.focus) {
            self.focus = self.visible.first().copied().unwrap_or_default();
        }
    }

    /// Sets the shown tabs (in header order), which number the panels' hints.
    pub fn set_tabs(&mut self, tabs: Vec<Tab>) {
        self.tabs = tabs;
    }

    /// The key of `p`'s tab (`1`-based); `None` when that tab is hidden.
    fn tab_number(&self, p: HomePanel) -> Option<usize> {
        self.tabs.iter().position(|&t| t == p.tab()).map(|i| i + 1)
    }

    /// Moves the focus by `step` over the shown panels.
    fn move_focus(&mut self, step: isize) {
        let n = isize::try_from(self.visible.len()).unwrap_or(1);
        if n == 0 {
            return;
        }
        let at = self
            .visible
            .iter()
            .position(|&p| p == self.focus)
            .unwrap_or(0);
        let at = isize::try_from(at).unwrap_or(0);
        let next = usize::try_from((at + step).rem_euclid(n)).unwrap_or(0);
        self.focus = self.visible.get(next).copied().unwrap_or_default();
    }

    /// Applies a key; returns the tab to open (`Enter`).
    pub fn handle(&mut self, key: KeyEvent) -> Option<Tab> {
        match key.code {
            KeyCode::Tab => self.move_focus(1),
            KeyCode::BackTab => self.move_focus(-1),
            KeyCode::Enter if !self.visible.is_empty() => return Some(self.focus.tab()),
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

    pub fn render(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds, marker: Marker) {
        self.areas = layout(area, &self.visible, feeds.pings.len());
        if self.areas.is_empty() {
            f.render_widget(
                Paragraph::new(EMPTY).style(ratatui::style::Style::new().fg(DIM)),
                area,
            );
            return;
        }
        for &(r, p) in &self.areas {
            let focus = p == self.focus;
            let tab = self.tab_number(p);
            match p {
                HomePanel::Network => panels::network(f, r, feeds, focus, marker, tab),
                HomePanel::Traffic => panels::traffic(f, r, feeds, focus, marker),
                HomePanel::Latency => panels::latency(f, r, feeds, focus, marker),
                HomePanel::System => panels::system(f, r, feeds, focus, tab),
                HomePanel::Audio => panels::audio(f, r, feeds, focus, tab),
                HomePanel::Video => panels::video(f, r, feeds, focus, tab),
                HomePanel::Edid => panels::edid(f, r, feeds, focus, tab),
            }
        }
    }
}

/// Lines a panel needs to show its key figures (borders included). Latency needs two
/// per target (name and ms, then min · avg · max), or one when `tight`.
fn need(p: HomePanel, targets: u16, tight: bool) -> u16 {
    match p {
        HomePanel::Network => 7,
        HomePanel::Latency if tight => 2 + targets.max(1),
        HomePanel::Latency => 2 + 2 * targets.max(1),
        HomePanel::Traffic => 5,
        HomePanel::System | HomePanel::Audio | HomePanel::Video | HomePanel::Edid => 6,
    }
}

/// Row heights summing to `total`: each row gets its need, then the spare lines go to
/// the shortest rows (all but the last stop at [`ROW_H`]). `None` when the needs do not
/// fit.
fn share(total: u16, needs: &[u16]) -> Option<Vec<u16>> {
    let mut left = total.checked_sub(needs.iter().sum())?;
    let mut h = needs.to_vec();
    let last = h.len().checked_sub(1)?;
    while left > 0 {
        let grow = (0..h.len())
            .filter(|&i| i == last || h[i] < ROW_H)
            .min_by_key(|&i| h[i])?;
        h[grow] += 1;
        left -= 1;
    }
    Some(h)
}

/// Where each shown panel goes in `area`: hidden panels drop out, a row's panels split
/// it evenly (Traffic and EDID 62/38 when both are shown), empty rows vanish, and the
/// last row fills to the bottom. When short, rows get what their panels need first
/// (`targets` sizes Latency), then the rest is shared.
fn layout(area: Rect, visible: &[HomePanel], targets: usize) -> Vec<(Rect, HomePanel)> {
    use HomePanel as P;
    let plan: &[&[HomePanel]] = if area.width >= FULL_COLS {
        &[
            &[P::Network, P::Latency],
            &[P::System, P::Audio, P::Video],
            &[P::Traffic, P::Edid],
        ]
    } else {
        &[
            &[P::Network, P::Latency],
            &[P::System, P::Audio],
            &[P::Video, P::Edid],
            &[P::Traffic],
        ]
    };
    let rows: Vec<Vec<HomePanel>> = plan
        .iter()
        .map(|row| {
            row.iter()
                .copied()
                .filter(|p| visible.contains(p))
                .collect::<Vec<_>>()
        })
        .filter(|row| !row.is_empty())
        .collect();
    let Ok(n) = u16::try_from(rows.len()) else {
        return Vec::new();
    };
    if n == 0 {
        return Vec::new();
    }
    let targets = u16::try_from(targets).unwrap_or(u16::MAX).min(20);
    let needs = |tight: bool| -> Vec<u16> {
        rows.iter()
            .map(|r| {
                r.iter()
                    .map(|&p| need(p, targets, tight))
                    .max()
                    .unwrap_or(0)
            })
            .collect()
    };
    let heights = share(area.height, &needs(false)).or_else(|| share(area.height, &needs(true)));
    let constraints: Vec<Constraint> = match heights {
        Some(hs) => hs.into_iter().map(Constraint::Length).collect(),
        None => {
            let h = ROW_H.min(area.height / n);
            (0..rows.len())
                .map(|i| {
                    if i + 1 == rows.len() {
                        Constraint::Fill(1)
                    } else {
                        Constraint::Length(h)
                    }
                })
                .collect()
        }
    };
    let bands = Layout::vertical(constraints).split(area);
    let mut out = Vec::new();
    for (row, band) in rows.iter().zip(bands.iter()) {
        let widths: Vec<Constraint> = if row.as_slice() == [P::Traffic, P::Edid] {
            vec![Constraint::Percentage(62), Constraint::Percentage(38)]
        } else {
            let k = u32::try_from(row.len()).unwrap_or(1);
            row.iter().map(|_| Constraint::Ratio(1, k)).collect()
        };
        let cells = Layout::horizontal(widths).split(*band);
        out.extend(cells.iter().copied().zip(row.iter().copied()));
    }
    out
}

#[cfg(test)]
mod tests;
