//! Drawing of the Audio tab: OUTPUTS and INPUTS tables over the SERVICES pane.

use avlt_core::sys::model::{AudioDevice, AudioFlow, AudioReport};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Cell, HighlightSpacing, Paragraph, Row, Table};

use super::{AudioFocus, AudioScreen, DeviceList, devices, format_text};
use crate::tui::feeds::{Feeds, Slot};
use crate::tui::screens::services::mark;
use crate::tui::screens::{b, dim_line, focused, s, slot_line};
use crate::tui::theme::{AMBER, DIM, FAINT, FG, FULL_COLS, GREEN, MAGENTA, SEL};
use crate::tui::widgets::{bar, panel};

/// The width of the format column (`44.1 kHz · 24 bit · 2 ch` and a gap).
const FORMAT_W: u16 = 26;

/// A device's volume and mute; the report's default-device values stand in for the
/// default playback device when it reports none of its own.
fn volume(d: &AudioDevice, report: &AudioReport) -> (Option<f64>, Option<bool>) {
    let fallback = d.default && d.flow == AudioFlow::Playback;
    let pct = d.volume_pct.or(if fallback {
        report.default_volume_pct
    } else {
        None
    });
    let muted = d
        .muted
        .or(if fallback { report.default_muted } else { None });
    (pct, muted)
}

/// The volume cell: a `w`-wide bar and `72 %`; `muted` in amber over a faint bar; `—`
/// when the device reports no volume.
fn volume_line(pct: Option<f64>, muted: Option<bool>, w: u16) -> Line<'static> {
    let muted = muted == Some(true);
    let mut spans = match pct {
        Some(p) => bar(p / 100.0, w, if muted { FAINT } else { GREEN }),
        None if muted => Vec::new(),
        None => return Line::from(s("—", DIM)),
    };
    if muted {
        if !spans.is_empty() {
            spans.push(s("  ", FG));
        }
        spans.push(b("muted", AMBER));
    } else if let Some(p) = pct {
        spans.push(s(format!("  {p:.0} %"), FG));
    }
    Line::from(spans)
}

impl AudioScreen {
    /// Draws the two tables over the services pane, and the restart dialog on top.
    pub fn render(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds) {
        let (outs, ins) = devices(feeds);
        self.outputs.sync(outs);
        self.inputs.sync(ins);
        let svc_rows = feeds.audio_services.ready().map_or(1, Vec::len).clamp(1, 8);
        let svc_h = u16::try_from(svc_rows).unwrap_or(8) + 2;
        // Each table at least as tall as its rows (header and border included), the
        // rest shared; shrunk in proportion when they do not fit.
        let avail = area.height.saturating_sub(svc_h);
        let want = |n: usize| {
            u16::try_from(n.max(1))
                .unwrap_or(u16::MAX)
                .saturating_add(3)
        };
        let (wo, wi) = (want(outs.len()), want(ins.len()));
        let (ho, hi) = match avail.checked_sub(wo.saturating_add(wi)) {
            Some(extra) => (wo + extra / 2, wi + extra - extra / 2),
            None => {
                let share = u32::from(avail) * u32::from(wo) / (u32::from(wo) + u32::from(wi));
                let ho = u16::try_from(share).unwrap_or(avail).max(4).min(avail);
                (ho, avail - ho)
            }
        };
        let [out, inp, svc] = Layout::vertical([
            Constraint::Length(ho),
            Constraint::Length(hi),
            Constraint::Length(svc_h),
        ])
        .areas(area);
        let wide = area.width >= FULL_COLS;
        let focus = self.focus;
        render_table(
            f,
            out,
            "OUTPUTS",
            "No output devices",
            feeds,
            outs,
            &mut self.outputs,
            focus == AudioFocus::Outputs,
            wide,
        );
        render_table(
            f,
            inp,
            "INPUTS",
            "No input devices",
            feeds,
            ins,
            &mut self.inputs,
            focus == AudioFocus::Inputs,
            wide,
        );
        self.services
            .render(f, svc, feeds, focus == AudioFocus::Services);
        self.services.render_dialog(f, area);
    }
}

/// One device table in its panel: `●` default, name, format, volume.
#[allow(clippy::too_many_arguments)]
fn render_table(
    f: &mut Frame,
    area: Rect,
    title: &str,
    empty: &str,
    feeds: &Feeds,
    devs: &[AudioDevice],
    state: &mut DeviceList,
    focus: bool,
    wide: bool,
) {
    let blk = focused(panel(title, MAGENTA, Some("● default")), focus);
    let inner = blk.inner(area).inner(Margin::new(1, 0));
    f.render_widget(blk, area);
    state.area = area;
    state.body = Rect::default();
    let report = match &feeds.audio {
        Slot::Ready(r) => r,
        other => {
            let line = slot_line(other).unwrap_or_default();
            return f.render_widget(Paragraph::new(line), inner);
        }
    };
    if devs.is_empty() {
        return f.render_widget(Paragraph::new(dim_line(empty)), inner);
    }
    let bar_w: u16 = if wide { 20 } else { 10 };
    let rows: Vec<Row> = devs
        .iter()
        .map(|d| {
            let dot = if d.default {
                s("●", GREEN)
            } else {
                s(" ", FG)
            };
            let (pct, muted) = volume(d, report);
            let fmt = format_text(d.format.as_ref());
            let fmt_c = if d.format.is_some() { FG } else { DIM };
            Row::new(vec![
                Cell::from(dot),
                Cell::from(b(d.name.clone(), FG)),
                Cell::from(s(fmt, fmt_c)),
                Cell::from(volume_line(pct, muted, bar_w)),
            ])
        })
        .collect();
    let widths = [
        Constraint::Length(2),
        Constraint::Fill(1),
        Constraint::Length(FORMAT_W),
        Constraint::Length(bar_w + 8),
    ];
    let header = Row::new(vec![
        Cell::from(""),
        Cell::from("Name"),
        Cell::from("Format"),
        Cell::from("Volume"),
    ])
    .style(Style::new().fg(DIM));
    let [_, body] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(inner);
    state.list.clamp(devs.len());
    state.list.scroll_into_view(usize::from(body.height));
    state.body = body;
    let mut ts = state.list.table_state();
    let sel = if focus {
        Style::new().bg(SEL)
    } else {
        Style::new()
    };
    f.render_stateful_widget(
        Table::new(rows, widths)
            .header(header)
            .row_highlight_style(sel)
            .highlight_symbol(mark(focus))
            .highlight_spacing(HighlightSpacing::Always),
        inner,
        &mut ts,
    );
}
