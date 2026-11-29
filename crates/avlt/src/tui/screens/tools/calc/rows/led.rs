//! The LED wall: size, power, NovaStar signal and weight, and its signal and power maps.

use avlt_core::calc::ledwall::{
    Distribution, LedWallResult, NOVA_RECV_CARDS, NOVA_SENDERS, PowerBasis, led_group_map,
};
use avlt_core::sys::format::Level;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

use super::View;
use crate::cli::calc::n;
use crate::tui::screens::tools::calc::CalcView;
use crate::tui::screens::{dim_line, s};
use crate::tui::theme::{AMBER, BG, BLUE, CYAN, DIM, FG, GREEN, MAGENTA, RED};

/// The largest wall drawn cell by cell (as the CLI); larger ones list each group's count.
const MAP_MAX: (u32, u32) = (20, 18);

pub fn ledwall(r: &LedWallResult) -> CalcView {
    let mut v = View::default();
    let res = &r.resolution;
    v.head("Resolution", format!("{} x {} px", res.width, res.height));
    if let Some(p) = &r.physical {
        v.head(
            "Size",
            format!("{} x {} m", n(p.width_m, 2), n(p.height_m, 2)),
        );
    }
    if let Some(p) = &r.power {
        let basis = match p.basis {
            PowerBasis::Avg => "avg",
            PowerBasis::Max => "peak",
        };
        v.head("Power", format!("{} kW {basis}", n(p.basis_kw, 2)));
    }

    let mut wall = format!("{} x {} = {} cabinets", r.cols, r.rows, r.total_cabinets);
    match (&r.model, &r.cabinet) {
        (Some(model), _) => {
            wall = format!("{wall}  |  {} {model}", r.brand.as_deref().unwrap_or(""));
        }
        (None, Some(key)) => wall = format!("{wall}  |  {key}"),
        _ => {}
    }
    v.row("Wall", wall);
    v.row(
        "Real resolution",
        format!(
            "{} x {} px   ({} MP)",
            res.width,
            res.height,
            n(res.megapixels, 2)
        ),
    );
    v.row("Aspect ratio", &res.aspect);

    if let Some(p) = &r.physical {
        v.gap();
        v.row(
            "Size",
            format!(
                "{} x {} m   ({} m^2)",
                n(p.width_m, 2),
                n(p.height_m, 2),
                n(p.area_m2, 2)
            ),
        );
        v.row("Pixel pitch", format!("{} mm", n(p.pitch_mm, 3)));
        v.row(
            "Min view dist",
            format!("{} m   (retina, ~pitch x 3.4)", n(p.min_view_dist_m, 2)),
        );
        if let Some(nits) = p.nits {
            let env = p
                .env
                .as_deref()
                .map(|e| format!("  ({e})"))
                .unwrap_or_default();
            v.row("Brightness", format!("{} nits{env}", n(nits, 0)));
        }
    }

    if let Some(p) = &r.power {
        let basis = match p.basis {
            PowerBasis::Avg => "avg",
            PowerBasis::Max => "max",
        };
        v.gap();
        if let (Some(peak), Some(avg)) = (p.density_peak_wm2, p.density_avg_wm2) {
            v.row(
                "Density",
                format!(
                    "{} W/m^2 peak / {} W/m^2 avg   ({} W/cab peak)",
                    n(peak, 0),
                    n(avg, 0),
                    n(p.max_watt_per_cab, 0)
                ),
            );
        }
        v.row(
            "Peak draw",
            format!(
                "{} kW   ({} A @ {} V, all-white)",
                n(p.peak_kw, 2),
                n(p.peak_a, 1),
                n(p.voltage, 0)
            ),
        );
        v.row(
            "Avg draw",
            format!(
                "{} kW   (~{:.0}% of peak, real content)",
                n(p.avg_kw, 2),
                p.avg_factor * 100.0
            ),
        );
        v.row(
            "Sizing basis",
            format!("{basis} draw = {} kW", n(p.basis_kw, 2)),
        );
        v.row(
            "Circuits",
            format!(
                "{} x {} A   (up to {} cabinets/breaker, {} kW usable)",
                p.circuits,
                n(p.breaker_a, 0),
                p.cabinets_per_breaker,
                n(p.usable_kw_per_breaker, 2)
            ),
        );
        let cap_note = if p.powercon_capped {
            " (powerCON cap)"
        } else {
            ""
        };
        v.row(
            "Power cables",
            format!(
                "{}   (max {} cabinets/daisy-chain{cap_note})",
                p.cables, p.chain_cap
            ),
        );
        let sup = &p.supply;
        if sup.fits_one {
            let ph = sup
                .a_per_phase
                .map(|a| format!("  ({} A/phase)", n(a, 1)))
                .unwrap_or_default();
            v.row(
                "Supply / distro",
                format!("{}   (~{} kW usable){ph}", sup.name, n(sup.usable_kw, 1)),
            );
        } else {
            v.level(
                "Supply / distro",
                format!(
                    "{} x {}   ({basis} load {} kW exceeds one feed)",
                    sup.count,
                    sup.name,
                    n(p.basis_kw, 1)
                ),
                Level::Warn,
            );
        }
    }

    v.gap();
    ledwall_signal(&mut v, r);

    if let Some(w) = &r.weight {
        v.gap();
        v.row("Weight", format!("{} kg", n(w.total_kg, 0)));
        v.row(
            "Per hanging col",
            format!(
                "{} kg   ({} cabinets high)",
                n(w.per_column_kg, 0),
                w.cabinets_high
            ),
        );
    }

    let dist = match r.distribution {
        Distribution::Vertical => "vertical",
        Distribution::Horizontal => "horizontal",
    };
    let sig = &r.signal;
    let mut note = format!("cell colour = data port (P#); {dist} serpentine wiring");
    if sig.redundant {
        note.push_str("; x2 cables for backup loop");
    }
    v.0.maps.push(GroupMap::new(
        format!("Signal map (NovaStar ports, {dist})"),
        'P',
        (r.cols, r.rows),
        sig.cabinets_per_port,
        sig.ports,
        r.distribution,
        note,
    ));
    if let Some(p) = &r.power {
        v.0.maps.push(GroupMap::new(
            format!("Power map (daisy-chains, {dist})"),
            'C',
            (r.cols, r.rows),
            u32::try_from(p.chain_cap).unwrap_or(u32::MAX),
            p.cables,
            r.distribution,
            format!(
                "cell colour = power cable / daisy-chain (C#), max {} cabinets",
                p.chain_cap
            ),
        ));
    }
    v.note("Brand presets = datasheet values; generic = typical medians. Verify your exact panel/revision.");
    v.done()
}

/// The NovaStar rows: ports, cables, receiving cards and the sender.
fn ledwall_signal(v: &mut View, r: &LedWallResult) {
    let sig = &r.signal;
    v.row(
        "Data ports",
        format!(
            "{}   ({} px/port @ 8-bit/60Hz, ~{} cab/port)",
            sig.ports,
            n(sig.px_per_port, 0),
            sig.cabinets_per_port
        ),
    );
    if sig.redundant {
        v.row(
            "Cat cables",
            format!(
                "{}   (redundant: {} main + {} backup)",
                sig.cat_cables, sig.ports, sig.ports
            ),
        );
    } else {
        v.row(
            "Cat cables",
            format!(
                "{}   (single path; x2 = {} for redundancy)",
                sig.cat_cables, sig.cat_cables_redundant
            ),
        );
    }
    match (&sig.recv_card, &sig.unknown_recv_card) {
        (Some(c), _) => {
            let tag = if c.coex { " [COEX-capable]" } else { "" };
            v.row(
                "Receiving cards",
                format!(
                    "{} x {}{tag}   ({}/cabinet)",
                    sig.recv_cards, c.name, sig.recv_per_cab
                ),
            );
            if c.over_cap {
                v.level(
                    "Warning",
                    format!(
                        "cabinet {} px > {} cap ~{} px - needs >1 card/cabinet",
                        n(c.cabinet_px, 0),
                        c.name,
                        n(f64::from(c.px_cap), 0)
                    ),
                    Level::Warn,
                );
            }
        }
        (None, unknown) => {
            v.row(
                "Receiving cards",
                format!("{}   ({}/cabinet)", sig.recv_cards, sig.recv_per_cab),
            );
            if let Some(name) = unknown {
                let known: Vec<&str> = NOVA_RECV_CARDS.iter().map(|c| c.name).collect();
                v.level(
                    "",
                    format!("unknown card '{name}'; known: {}", known.join(", ")),
                    Level::Warn,
                );
            }
        }
    }

    let s = &sig.sender;
    let need = if s.redundant {
        format!(" (redundant: 2x = {} ports)", s.need_ports)
    } else {
        String::new()
    };
    if let Some(sel) = &s.selected {
        if sel.ok {
            v.level(
                "Sender",
                format!(
                    "{} OK   ({} ports / {} MP; need {} ports / {} MP){need}",
                    sel.name,
                    sel.ports,
                    sel.max_mp,
                    s.need_ports,
                    n(s.need_mp, 2)
                ),
                Level::Good,
            );
        } else {
            v.level(
                "Sender",
                format!(
                    "{} short ({}) - ~{} units{need}",
                    sel.name,
                    sel.shortfall.as_deref().unwrap_or(""),
                    sel.units.unwrap_or(0)
                ),
                Level::Bad,
            );
        }
    } else if let Some(name) = &s.unknown {
        let known: Vec<&str> = NOVA_SENDERS.iter().map(|c| c.name).collect();
        v.level(
            "Sender",
            format!("unknown '{name}'; known: {}", known.join(", ")),
            Level::Warn,
        );
    } else {
        v.row(
            "Sender needs",
            format!("{} ports / {} MP{need}", s.need_ports, n(s.need_mp, 2)),
        );
        if let Some(sug) = &s.suggestions {
            match &sug.mctrl {
                Some(k) => v.row(
                    "MCTRL series",
                    format!("{}  ({} ports, {} MP)", k.name, k.ports, k.max_mp),
                ),
                None => v.row(
                    "MCTRL series",
                    "exceeds series (max MCTRL4K: 16 ports / 8.8 MP)",
                ),
            }
            match (&sug.vx, &sug.h) {
                (Some(k), _) => v.row(
                    "VX series",
                    format!("{}  ({} ports, {} MP)", k.name, k.ports, k.max_mp),
                ),
                (None, Some(h)) => v.row(
                    "VX -> H series",
                    format!("over VX2000 Pro (13 MP) - use {} ({} MP)", h.name, h.max_mp),
                ),
                (None, None) => v.row(
                    "VX -> H series",
                    "over a single H15 - multiple H-series units",
                ),
            }
            if let Some(k) = &sug.coex {
                let card = sig.recv_card.as_ref().map_or("", |c| c.name.as_str());
                v.row(
                    "COEX series",
                    format!(
                        "{}  ({} ports, {} MP)  [{card} is COEX-capable]",
                        k.name, k.ports, k.max_mp
                    ),
                );
            } else if !sig.recv_card.as_ref().is_some_and(|c| c.coex) {
                v.row(
                    "COEX series",
                    "possible with A10s Pro / Armor receiving cards",
                );
            }
        }
    }
    if let (Some(sel), Some(card)) = (&s.selected, &s.coex_incompatible_card) {
        v.level(
            "Warning",
            format!(
                "{} (COEX) needs A10s Pro / Armor cards; '{card}' is not compatible",
                sel.name
            ),
            Level::Warn,
        );
    } else if s.coex_needs_armor {
        v.row("", "(COEX/MX requires A10s Pro / Armor receiving cards)");
    }
}

/// A signal or power map: the wall's cabinets by group (data port `P#` or daisy-chain
/// `C#`), drawn as the CLI draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupMap {
    pub title: String,
    pub prefix: char,
    /// Group id per cabinet, row by row; empty when the wall is too large to draw.
    pub cells: Vec<Vec<u16>>,
    /// `(group, cabinets)` for a wall too large to draw.
    pub counts: Vec<(u64, u64)>,
    pub note: String,
}

/// Group colors, as the CLI's (cyan, green, yellow, magenta, blue, red, blue, gray).
const MAP_COLORS: [Color; 8] = [CYAN, GREEN, AMBER, MAGENTA, BLUE, RED, BLUE, DIM];

impl GroupMap {
    fn new(
        title: String,
        prefix: char,
        (cols, rows): (u32, u32),
        cap: u32,
        groups: u64,
        distribution: Distribution,
        note: String,
    ) -> GroupMap {
        let (cells, counts) = if cols <= MAP_MAX.0 && rows <= MAP_MAX.1 {
            (led_group_map(cols, rows, cap, distribution), Vec::new())
        } else {
            // Full chunks, then the rest.
            let total = u64::from(cols) * u64::from(rows);
            let cap = u64::from(cap.max(1));
            let counts = (1..=groups)
                .map(|g| (g, cap.min(total.saturating_sub((g - 1) * cap))))
                .collect();
            (Vec::new(), counts)
        };
        GroupMap {
            title,
            prefix,
            cells,
            counts,
            note,
        }
    }

    fn color(id: u64) -> Color {
        let i = usize::try_from(id.saturating_sub(1)).unwrap_or(0) % MAP_COLORS.len();
        MAP_COLORS[i]
    }

    /// The map as the CLI prints it without color (for the copy).
    pub fn text_lines(&self) -> Vec<String> {
        self.lines()
            .into_iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    /// The map: the title, a frame of cells (each in its group's color), the note.
    pub fn lines(&self) -> Vec<Line<'static>> {
        let mut out = vec![Line::from(Span::styled(
            self.title.clone(),
            Style::new().fg(FG).bold(),
        ))];
        if let Some(first) = self.cells.first() {
            let seg = "─".repeat(4);
            let cols = first.len();
            let edge = |l: &str, mid: &str, r: &str| {
                Line::from(s(
                    format!(
                        "{l}{}{seg}{r}",
                        format!("{seg}{mid}").repeat(cols.saturating_sub(1))
                    ),
                    DIM,
                ))
            };
            out.push(edge("┌", "┬", "┐"));
            for row in &self.cells {
                let mut spans = vec![s("│", DIM)];
                for &id in row {
                    spans.push(Span::styled(
                        format!(" {}{id:>2}", self.prefix),
                        Style::new().fg(BG).bg(GroupMap::color(u64::from(id))),
                    ));
                    spans.push(s("│", DIM));
                }
                out.push(Line::from(spans));
            }
            out.push(edge("└", "┴", "┘"));
        } else {
            for &(g, count) in &self.counts {
                out.push(Line::from(vec![
                    Span::styled(
                        format!(" {}{g:>2} ", self.prefix),
                        Style::new().fg(BG).bg(GroupMap::color(g)),
                    ),
                    s(format!("  {count} cabinets"), DIM),
                ]));
            }
        }
        if !self.note.is_empty() {
            out.push(dim_line(self.note.clone()));
        }
        out
    }
}
