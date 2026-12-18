//! Drawing of the EDID tab: the list on the left; the identity card, the checks, the
//! modes and the hex on the right (CHECKS beside the card from [`FULL_COLS`], below it
//! when narrower); the `o` field and the compare boxes on top.

use avlt_core::edid::Edid;
use avlt_core::edid::check::Severity;
use avlt_core::sys::format::Level;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Clear, Paragraph, Row, Table, Wrap};

use super::hex::hex_lines;
use super::modes::{ModeNote, is_native, mode_rows};
use super::report::{NONE, identity, mark};
use super::{EdidScreen, ITEM_H, Item, Kind, Section, findings_summary};
use crate::tui::feeds::{Feeds, Slot};
use crate::tui::screens::{b, dim_line, focused, kv, s, slot_line};
use crate::tui::theme::{
    AMBER, CYAN, DIM, FAINT, FG, FULL_COLS, GREEN, RAISED, RED, SEL, level_color,
};
use crate::tui::widgets::panel;

/// Label width of the identity card.
const LABEL_W: usize = 13;
/// Width of the list (full layout, narrow layout).
const LIST_W: (u16, u16) = (40, 30);
/// Height of the card and the checks row (full layout).
const TOP_H: u16 = 12;
/// Height of the hex panel (full layout).
const HEX_H: u16 = 12;

/// `3840×2160 @ 60` for the list.
fn short_mode(w: u32, h: u32, hz: u32) -> String {
    format!("{w}×{h} @ {hz}")
}

impl EdidScreen {
    /// Draws the tab, then the open field or box over it.
    pub fn render(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds) {
        let items = self.items(feeds);
        self.sync(&items);
        let full = area.width >= FULL_COLS;
        let list_w = if full { LIST_W.0 } else { LIST_W.1 };
        let [left, right] =
            Layout::horizontal([Constraint::Length(list_w), Constraint::Fill(1)]).areas(area);
        self.render_list(f, left, feeds, &items);
        let sel = self.list.selected().and_then(|i| items.get(i));
        self.modes_body = Rect::default();
        self.hex_body = Rect::default();
        match sel {
            Some(item) => self.render_detail(f, right, item, full),
            None => {
                let blk = panel("EDID", AMBER, None);
                let inner = blk.inner(right).inner(Margin::new(1, 0));
                f.render_widget(blk, right);
                f.render_widget(
                    Paragraph::new(dim_line("No EDID selected · o opens a .bin file")),
                    inner,
                );
            }
        }
        if let Some(input) = &self.path {
            render_path_box(f, area, input);
        }
        if let Some(pick) = &self.pick {
            render_pick(f, area, pick);
        }
        if let Some(view) = &mut self.diff {
            view.render(f, area);
        }
    }

    fn render_list(&mut self, f: &mut Frame, area: Rect, feeds: &Feeds, items: &[Item]) {
        let hint = match self.remembered {
            Slot::Ready(_) => "live + registry",
            _ => "live",
        };
        let blk = focused(
            panel("DISPLAYS", AMBER, Some(hint)),
            self.section == Section::List,
        );
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.list_body = inner;
        if items.is_empty() {
            let line = slot_line(&feeds.edid).unwrap_or_else(|| dim_line("No EDID read"));
            let lines = vec![line, dim_line(""), dim_line("o opens a .bin file")];
            return f.render_widget(Paragraph::new(lines), inner);
        }
        let per_page = usize::from((inner.height / ITEM_H).max(1));
        self.list.scroll_into_view(per_page);
        // The selection mark takes the first column.
        let width = usize::from(inner.width.saturating_sub(1));
        let mut lines = Vec::new();
        for (i, item) in items
            .iter()
            .enumerate()
            .skip(self.list.offset())
            .take(per_page)
        {
            let sel = self.list.selected() == Some(i);
            let bg = if sel { SEL } else { Color::Reset };
            let mark = if sel { s("▌", CYAN) } else { s(" ", FG) };
            let e = &item.summary.resolved.edid;
            let id = e
                .base
                .as_ref()
                .map(|b| format!("{} {:04X}", b.manufacturer, b.product_code))
                .unwrap_or_else(|| NONE.to_string());
            let sub = match item.kind {
                Kind::Live => format!("display {} · {id}", item.summary.index),
                Kind::Remembered => format!("not connected · {id}"),
                Kind::File => format!("{id} · {} bytes", e.raw.len()),
            };
            let mode = match item.current {
                Some(m) => short_mode(m.width, m.height, m.refresh_hz),
                None => e.base.as_ref().and_then(|b| b.native.as_ref()).map_or_else(
                    || NONE.to_string(),
                    |t| short_mode(t.h_active, t.v_active, t.refresh.round() as u32),
                ),
            };
            // Narrow: `⚠ 2` instead of `⚠ 2 warnings`.
            let compact = width < 34;
            let (status, color) = match item.kind {
                Kind::Remembered => ("remembered".to_string(), DIM),
                _ => {
                    let (t, l) = findings_summary(&item.summary);
                    let t = match (compact, l) {
                        (true, Level::Good) => "✓".to_string(),
                        (true, _) => t.split(' ').take(2).collect::<Vec<_>>().join(" "),
                        (false, _) => t,
                    };
                    (t, level_color(l))
                }
            };
            let name_c = if item.kind == Kind::Remembered {
                DIM
            } else {
                FG
            };
            let pad = |t: String, w: usize| format!("{t:<w$}");
            for spans in [
                vec![
                    mark.clone(),
                    b(pad(format!(" {}", item.summary.name), width), name_c),
                ],
                vec![mark.clone(), s(pad(format!("   {sub}"), width), DIM)],
                vec![
                    mark.clone(),
                    s(
                        format!("   {mode:<mode_w$}", mode_w = if compact { 16 } else { 18 }),
                        FG,
                    ),
                    s(pad(status, width.saturating_sub(22)), color),
                ],
            ] {
                lines.push(Line::from(spans).style(Style::new().bg(bg)));
            }
            lines.push(Line::default());
        }
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn render_detail(&mut self, f: &mut Frame, area: Rect, item: &Item, full: bool) {
        let e = &item.summary.resolved.edid;
        let card = card_lines(item);
        // Narrow: CHECKS gets at most this many rows, one per line (no wrapping).
        let narrow_rows = 4;
        let hex_h = if !self.show_hex {
            0
        } else if full || area.height >= 36 {
            HEX_H
        } else {
            6
        };
        let (card_area, checks_area, modes_area, hex_area) = if full {
            let [top, mid, bot] = Layout::vertical([
                Constraint::Length(TOP_H),
                Constraint::Fill(1),
                Constraint::Length(hex_h),
            ])
            .areas(area);
            let [id, chk] =
                Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)])
                    .areas(top);
            (id, chk, mid, bot)
        } else {
            let card_h = u16::try_from(card.len()).unwrap_or(u16::MAX) + 2;
            let n = check_lines(item, Some(narrow_rows)).len();
            let checks_h = u16::try_from(n.min(narrow_rows)).unwrap_or(4) + 2;
            let [id, chk, mid, bot] = Layout::vertical([
                Constraint::Length(card_h),
                Constraint::Length(checks_h),
                Constraint::Min(4),
                Constraint::Length(hex_h),
            ])
            .areas(area);
            (id, chk, mid, bot)
        };

        let blk = panel(&item.summary.name, AMBER, None);
        let inner = blk.inner(card_area).inner(Margin::new(1, 0));
        f.render_widget(blk, card_area);
        f.render_widget(Paragraph::new(card), inner);

        let blk = panel("CHECKS", AMBER, None);
        let inner = blk.inner(checks_area).inner(Margin::new(1, 0));
        f.render_widget(blk, checks_area);
        if full {
            let lines = check_lines(item, None);
            f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
        } else {
            let lines = check_lines(item, Some(narrow_rows));
            f.render_widget(Paragraph::new(lines), inner);
        }

        self.render_modes(f, modes_area, item);
        if self.show_hex {
            self.render_hex(f, hex_area, e);
        }
    }

    fn render_modes(&mut self, f: &mut Frame, area: Rect, item: &Item) {
        let rows = mode_rows(&item.summary.resolved.edid, item.current);
        let hint = format!("{} modes", rows.len());
        let blk = focused(
            panel("MODES", AMBER, Some(&hint)),
            self.section == Section::Modes,
        );
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        let body = Rect::new(
            inner.x,
            inner.y.saturating_add(1),
            inner.width,
            inner.height.saturating_sub(1),
        );
        self.modes_body = body;
        let page = usize::from(body.height);
        self.modes_scroll = self.modes_scroll.min(rows.len().saturating_sub(page));
        if rows.is_empty() {
            return f.render_widget(Paragraph::new(dim_line("No modes")), inner);
        }
        let table: Vec<Row> = rows
            .iter()
            .skip(self.modes_scroll)
            .map(|r| {
                let interlaced = r.res.ends_with('i');
                let (res_c, note, note_c) = match r.note {
                    ModeNote::Native => (CYAN, "native", CYAN),
                    ModeNote::Active => (AMBER, "← active", AMBER),
                    ModeNote::None if interlaced => (DIM, "interlaced", DIM),
                    ModeNote::None => (FG, "", FG),
                };
                Row::new(vec![
                    Cell::from(s(r.source.clone(), DIM)),
                    Cell::from(b(r.res.clone(), res_c)),
                    Cell::from(s(format!("{:>9}", r.hz), FG)),
                    Cell::from(s(format!("{:>10}", r.clock), DIM)),
                    Cell::from(s(r.kind.clone(), DIM)),
                    Cell::from(s(note, note_c)),
                ])
            })
            .collect();
        let header = Row::new(
            [
                "SOURCE",
                "RESOLUTION",
                "  REFRESH",
                "PIXEL CLOCK",
                "TYPE",
                "",
            ]
            .map(|c| Cell::from(b(c, FAINT))),
        );
        f.render_widget(
            Table::new(
                table,
                [
                    Constraint::Length(9),
                    Constraint::Length(12),
                    Constraint::Length(11),
                    Constraint::Length(13),
                    Constraint::Length(10),
                    Constraint::Fill(1),
                ],
            )
            .header(header),
            inner,
        );
    }

    fn render_hex(&mut self, f: &mut Frame, area: Rect, e: &Edid) {
        let blk = focused(
            panel("HEX", AMBER, Some("h hide")),
            self.section == Section::Hex,
        );
        let inner = blk.inner(area).inner(Margin::new(1, 0));
        f.render_widget(blk, area);
        self.hex_body = inner;
        let lines = hex_lines(e);
        let page = usize::from(inner.height);
        self.hex_scroll = self.hex_scroll.min(lines.len().saturating_sub(page));
        let text: Vec<Line> = lines
            .iter()
            .skip(self.hex_scroll)
            .take(page)
            .map(|l| {
                Line::from(vec![
                    s(format!("{:04X}  ", l.offset), FAINT),
                    s(l.hex_text(), FG),
                    s(format!("   {}", l.labels.join(" · ")), DIM),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(text), inner);
    }
}

/// The identity card: label/value pairs, the native timing in cyan and the mode Windows
/// runs (amber when it is not the native one).
fn card_lines(item: &Item) -> Vec<Line<'static>> {
    let e = &item.summary.resolved.edid;
    let native = e.base.as_ref().and_then(|b| b.native.as_ref());
    let mut lines = Vec::new();
    for (k, v) in identity(e) {
        let (head, tail) = match v.split_once("  ") {
            Some((h, t)) => (h.to_string(), format!("  {t}")),
            None => (v.clone(), String::new()),
        };
        let head = match k {
            "Native" if native.is_some() => b(head, CYAN),
            "Manufacturer" => b(head, FG),
            _ if v == NONE || v.starts_with(NONE) => s(v.clone(), DIM),
            _ => s(head, FG),
        };
        let tail = if v.starts_with(NONE) {
            s("", DIM)
        } else {
            s(tail, DIM)
        };
        lines.push(kv(k, LABEL_W, vec![head, tail]));
        if k == "Native"
            && let Some(m) = item.current
        {
            let text = format!("{}×{} @ {} Hz", m.width, m.height, m.refresh_hz);
            let at_native = native.is_some_and(|t| is_native(t, m));
            let c = if at_native { CYAN } else { AMBER };
            lines.push(kv(
                "Current",
                LABEL_W,
                vec![b(text, c), s("  ← Windows", DIM)],
            ));
        }
    }
    lines
}

/// CHECKS: the decode problems in red, then each finding (problems already listed are
/// not repeated), each with its hint dimmed on the line below. With `rows`, the hints
/// that do not fit are left out, last first, so every finding stays visible.
fn check_lines(item: &Item, rows: Option<usize>) -> Vec<Line<'static>> {
    let e = &item.summary.resolved.edid;
    let findings = &item.summary.findings;
    let hint_of = |msg: &str| {
        findings
            .iter()
            .find(|f| f.message == msg)
            .and_then(|f| f.hint)
    };
    let mut entries: Vec<(Line<'static>, Option<&'static str>)> = e
        .problems
        .iter()
        .map(|p| {
            (
                Line::from(vec![s("✗  ", RED), s(p.clone(), RED)]),
                hint_of(p),
            )
        })
        .collect();
    for finding in findings.iter().filter(|f| !e.problems.contains(&f.message)) {
        let c = match finding.severity {
            Severity::Ok => GREEN,
            Severity::Warn => AMBER,
            Severity::Error => RED,
        };
        let text = if finding.severity == Severity::Ok {
            FG
        } else {
            c
        };
        entries.push((
            Line::from(vec![
                s(format!("{}  ", mark(finding.severity)), c),
                s(finding.message.clone(), text),
            ]),
            finding.hint,
        ));
    }
    if entries.is_empty() {
        entries.push((
            Line::from(vec![
                s("✓  ", level_color(Level::Good)),
                s("No problems found", FG),
            ]),
            None,
        ));
    }
    // Hints that fit after every finding has its row.
    let hints = entries.iter().filter(|(_, h)| h.is_some()).count();
    let room = rows.map_or(hints, |r| r.saturating_sub(entries.len()).min(hints));
    let mut shown = 0;
    let mut lines = Vec::new();
    for (line, hint) in entries {
        lines.push(line);
        if let Some(h) = hint
            && shown < room
        {
            shown += 1;
            lines.push(Line::from(s(format!("   {h}"), DIM)));
        }
    }
    lines
}

/// A box centered in `area`, `w`×`h` at most.
fn raised_box(f: &mut Frame, area: Rect, w: u16, h: u16, title: &str, hint: &str) -> Rect {
    let area = area.centered(
        Constraint::Length(w.min(area.width)),
        Constraint::Length(h.min(area.height)),
    );
    f.render_widget(Clear, area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(AMBER))
        .style(Style::new().bg(RAISED).fg(FG))
        .title(Line::from(vec![
            Span::raw(" "),
            b(title, AMBER),
            Span::raw(" "),
        ]))
        .title_bottom(Line::from(s(format!(" {hint} "), DIM)).right_aligned());
    let inner = block.inner(area).inner(Margin::new(1, 0));
    f.render_widget(block, area);
    inner
}

/// The `o` field: the path, typed, pasted or dropped.
fn render_path_box(f: &mut Frame, area: Rect, input: &crate::tui::widgets::TextInput) {
    let inner = raised_box(
        f,
        area,
        80,
        5,
        "Open EDID file",
        "paste or drop a .bin · ⏎ open · Esc cancel",
    );
    if inner.height == 0 {
        return;
    }
    let [label, field] =
        Layout::horizontal([Constraint::Length(6), Constraint::Fill(1)]).areas(Rect::new(
            inner.x,
            inner
                .y
                .saturating_add(1)
                .min(inner.bottom().saturating_sub(1)),
            inner.width,
            1,
        ));
    f.render_widget(Paragraph::new(s("Path", DIM)), label);
    f.buffer_mut().set_style(field, Style::new().bg(SEL));
    input.render(f, field, true);
}

/// `d`'s list: the entries the selected one can be compared with.
fn render_pick(f: &mut Frame, area: Rect, pick: &super::Pick) {
    let h = u16::try_from(pick.others.len())
        .unwrap_or(u16::MAX)
        .saturating_add(4);
    let inner = raised_box(
        f,
        area,
        64,
        h,
        &format!("Compare {} with", pick.from_name),
        "↑↓ choose · ⏎ compare · Esc cancel",
    );
    let lines: Vec<Line> = pick
        .others
        .iter()
        .enumerate()
        .map(|(i, (_, name))| {
            let sel = pick.list.selected() == Some(i);
            let spans = vec![
                if sel { s("▌ ", CYAN) } else { s("  ", FG) },
                s(name.clone(), FG),
            ];
            let line = Line::from(spans);
            if sel {
                line.style(Style::new().bg(SEL))
            } else {
                line
            }
        })
        .collect();
    let body = inner.inner(Margin::new(0, 1));
    f.render_widget(Paragraph::new(lines), body);
}
