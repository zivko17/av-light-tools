//! What surrounds the screens: header (tabs, host, user, clock), footer (keys or a notice),
//! the `?` help and the size warning.

use ratatui::Frame;
use ratatui::layout::{Constraint, Margin, Rect};
use ratatui::style::Style;
use ratatui::symbols::Marker;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use super::app::{Notice, Tab};
use super::theme::{AMBER, BG, CYAN, DIM, FAINT, FG, GREEN, MIN_SIZE, SEL, level_color};
use super::widgets::panel;

/// Keys listed in the footer after the active screen's.
const FOOTER_KEYS: [(&str, &str); 3] = [(",", "settings"), ("?", "help"), ("q", "quit")];
/// The footer while the help is open.
pub const HELP_FOOTER: [(&str, &str); 2] = [("Esc", "close"), ("q", "quit")];
/// The footer while Settings is open.
pub const SETTINGS_FOOTER: [(&str, &str); 1] = [("Esc", "close")];
/// Width of the footer's right side (`Ctrl+P commands `).
const FOOTER_RIGHT: u16 = 16;

/// The tab keys for `n` shown tabs: `1-6`, or `1` when only Home is shown.
pub fn tab_keys(n: usize) -> String {
    if n <= 1 {
        "1".to_string()
    } else {
        format!("1-{n}")
    }
}

/// The keys that work everywhere, for the `?` help (`tabs` = how many tabs are shown).
fn global_keys(tabs: usize) -> [(String, &'static str); 7] {
    [
        (tab_keys(tabs), "Switch tab (or click its name)"),
        ("Ctrl+P  :".to_string(), "Command palette"),
        (",".to_string(), "Settings: choose panels, tabs and tools"),
        ("?".to_string(), "This help"),
        ("r".to_string(), "Refresh live data"),
        ("q".to_string(), "Quit (asks first while jobs run)"),
        ("Ctrl+C".to_string(), "Quit, even while typing"),
    ]
}

/// Display width of some spans.
pub fn line_width(spans: &[Span]) -> u16 {
    u16::try_from(spans.iter().map(Span::width).sum::<usize>()).unwrap_or(u16::MAX)
}

/// The header line; returns where each tab name was drawn, for clicks.
pub fn render_header(
    f: &mut Frame,
    area: Rect,
    tabs: &[Tab],
    active: Tab,
    host: &str,
    admin: bool,
) -> Vec<(Rect, Tab)> {
    let mut tab_areas = Vec::new();
    let mut spans = vec![
        Span::styled(" ◆ avlt ", Style::new().fg(BG).bg(CYAN).bold()),
        Span::raw("  "),
    ];
    let mut x = area.x + line_width(&spans);
    for (i, &tab) in tabs.iter().enumerate() {
        let n = i + 1;
        let start = spans.len();
        if tab == active {
            spans.push(Span::styled(
                format!(" {n} {} ", tab.title()),
                Style::new().fg(CYAN).bg(SEL).bold(),
            ));
        } else {
            spans.push(Span::styled(format!(" {n}"), Style::new().fg(CYAN)));
            spans.push(Span::styled(
                format!(" {} ", tab.title()),
                Style::new().fg(DIM),
            ));
        }
        let w = line_width(&spans[start..]);
        tab_areas.push((Rect::new(x, area.y, w, 1), tab));
        spans.push(Span::raw(" "));
        x += w + 1;
    }
    let left = line_width(&spans);
    f.render_widget(Paragraph::new(Line::from(spans)), area);

    // Right side: drop the host name, then everything, when the tabs leave no room.
    let room = area.width.saturating_sub(left + 1);
    let sep = || Span::styled("  ·  ", Style::new().fg(FAINT));
    let clock = Span::styled(
        format!("{} ", chrono::Local::now().format("%H:%M:%S")),
        Style::new().fg(DIM),
    );
    let (dot, who) = if admin {
        (GREEN, "Administrator")
    } else {
        (DIM, "Standard user")
    };
    let user = [
        Span::styled("● ", Style::new().fg(dot)),
        Span::styled(who, Style::new().fg(FG)),
    ];
    let full = [
        vec![Span::styled(host.to_string(), Style::new().fg(FG)), sep()],
        user.to_vec(),
        vec![sep(), clock.clone()],
    ]
    .concat();
    let short = [user.to_vec(), vec![sep(), clock.clone()]].concat();
    let right = [full, short, vec![clock]]
        .into_iter()
        .find(|s| line_width(s) <= room);
    if let Some(right) = right {
        f.render_widget(Paragraph::new(Line::from(right).right_aligned()), area);
    }
    tab_areas
}

/// The footer: the `notice` if any; otherwise the tab keys (`tabs` shown), the active screen's `keys`, then `?`
/// and `q` (or the help's keys while it is open), and `Ctrl+P commands` on the right. The
/// screen's last keys are left out when they do not fit (all of them are in the help).
pub fn render_footer(
    f: &mut Frame,
    area: Rect,
    notice: Option<&Notice>,
    keys: &[(&str, &str)],
    tabs: usize,
    overlay: Option<&[(&str, &str)]>,
) {
    if let Some(n) = notice {
        let line = Line::from(vec![
            Span::raw(" "),
            Span::styled(
                n.text.clone(),
                Style::new().fg(n.level.map_or(DIM, level_color)).bold(),
            ),
        ]);
        return f.render_widget(Paragraph::new(line), area);
    }
    let key_spans = |k: &str, d: &str| {
        [
            Span::styled(format!(" {k} "), Style::new().fg(BG).bg(DIM).bold()),
            Span::styled(format!(" {d}   "), Style::new().fg(DIM)),
        ]
    };
    let width = |list: &[&(&str, &str)]| {
        list.iter()
            .map(|(k, d)| line_width(&key_spans(k, d)))
            .sum::<u16>()
            + 1
    };
    let lead = [(tab_keys(tabs), "tab")];
    let lead: Vec<(&str, &str)> = lead.iter().map(|(k, d)| (k.as_str(), *d)).collect();
    let list: Vec<&(&str, &str)> = if let Some(o) = overlay {
        o.iter().collect()
    } else {
        let room = area.width.saturating_sub(FOOTER_RIGHT);
        let mut shown = keys.len();
        loop {
            let list: Vec<_> = lead
                .iter()
                .chain(&keys[..shown])
                .chain(&FOOTER_KEYS)
                .collect();
            if shown == 0 || width(&list) <= room {
                break list;
            }
            shown -= 1;
        }
    };
    let mut spans = vec![Span::raw(" ")];
    for (k, d) in list {
        spans.extend(key_spans(k, d));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
    let right = Line::from(vec![
        Span::styled("Ctrl+P ", Style::new().fg(CYAN)),
        Span::styled("commands ", Style::new().fg(DIM)),
    ]);
    f.render_widget(Paragraph::new(right.right_aligned()), area);
}

/// The `?` overlay: the global keys, then the active screen's (`screen_keys`), then the
/// graph style.
pub fn render_help(
    f: &mut Frame,
    body: Rect,
    tab: Tab,
    tabs: usize,
    screen_keys: &[(&str, &str)],
    marker: Marker,
) {
    let key_line = |k: &str, d: &str| {
        Line::from(vec![
            Span::styled(format!("{k:<12}"), Style::new().fg(CYAN).bold()),
            Span::styled(d.to_string(), Style::new().fg(FG)),
        ])
    };
    let mut lines: Vec<Line> = global_keys(tabs)
        .iter()
        .map(|(k, d)| key_line(k, d))
        .collect();
    if !screen_keys.is_empty() {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(
            tab.title().to_string(),
            Style::new().fg(tab.color()).bold(),
        )));
        lines.extend(screen_keys.iter().map(|(k, d)| key_line(k, d)));
    }
    let graphs = if marker == Marker::Braille {
        "braille"
    } else {
        "half blocks"
    };
    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::styled("Graphs: ", Style::new().fg(DIM)),
        Span::styled(graphs, Style::new().fg(FG)),
        Span::styled("  ([tui] graphs in avlt.toml)", Style::new().fg(DIM)),
    ]));
    let h = u16::try_from(lines.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let area = body.centered(Constraint::Length(60), Constraint::Length(h));
    f.render_widget(Clear, area);
    let block = panel("KEYS", CYAN, Some("Esc close")).style(Style::new().bg(BG).fg(FG));
    let inner = block.inner(area).inner(Margin::new(1, 0));
    f.render_widget(block, area);
    f.render_widget(Paragraph::new(lines), inner);
}

/// The centered warning shown instead of the layout below [`MIN_SIZE`].
pub fn render_size_warning(f: &mut Frame, area: Rect) {
    let lines = vec![
        Line::from(Span::styled(
            format!("Enlarge the window ({}×{} min)", MIN_SIZE.0, MIN_SIZE.1),
            Style::new().fg(AMBER).bold(),
        )),
        Line::from(Span::styled(
            format!("Now {}×{} · Ctrl+C quits", area.width, area.height),
            Style::new().fg(DIM),
        )),
    ];
    let inner = area.centered_vertically(Constraint::Length(2));
    f.render_widget(Paragraph::new(lines).centered(), inner);
}
