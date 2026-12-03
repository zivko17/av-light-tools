//! A line graph drawn with braille dots or half blocks, newest sample at the right edge.
//! Lost samples (`NaN`) show as a dim-red `╎` column over the full height.

use avlt_core::net::format::latency_level;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::symbols::Marker;
use ratatui::widgets::Widget;

use crate::tui::theme::{FAINT, RED_DIM, level_color};

/// The smallest of 1, 2, 5 × 10ⁿ that is at least `v` (1 for `v <= 0`).
pub fn nice_ceil(v: f64) -> f64 {
    if v.is_nan() || v <= 1.0 {
        return 1.0;
    }
    let mut m = 1.0;
    loop {
        for k in [1.0, 2.0, 5.0] {
            if k * m >= v {
                return k * m;
            }
        }
        m *= 10.0;
    }
}

/// The top of a latency graph: the 95th percentile with headroom, at least 2 ms.
pub fn latency_top(s: &crate::tui::widgets::Stats) -> f64 {
    nice_ceil(s.p95 * 1.6).max(2.0)
}

/// How a series is coloured.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SeriesColor {
    Fixed(Color),
    /// By the latency traffic light of the largest value in each cell.
    ByLatency,
}

#[derive(Debug, Clone, Copy)]
pub struct Series<'a> {
    /// Oldest first; `NaN` is a lost sample.
    pub values: &'a [f64],
    pub color: SeriesColor,
}

#[derive(Debug, Clone)]
pub struct LineGraph<'a> {
    pub series: Vec<Series<'a>>,
    /// The value at the top edge; larger values are clamped to it.
    pub top: f64,
    pub marker: Marker,
    /// Faint `┈` rules on the top and middle rows where nothing is drawn.
    pub grid: bool,
}

/// One column per dot column: the largest of its bucket, `NaN` if any sample in it is lost.
fn fit(values: &[f64], n: usize) -> Vec<f64> {
    if values.len() <= n || n == 0 {
        return values.to_vec();
    }
    (0..n)
        .map(|i| {
            let a = i * values.len() / n;
            let b = ((i + 1) * values.len() / n).max(a + 1);
            let w = &values[a..b];
            if w.iter().any(|x| x.is_nan()) {
                f64::NAN
            } else {
                w.iter().copied().fold(f64::MIN, f64::max)
            }
        })
        .collect()
}

const BRAILLE_BITS: [[u16; 4]; 2] = [[0x01, 0x02, 0x04, 0x40], [0x08, 0x10, 0x20, 0x80]];
const HALVES: [&str; 4] = [" ", "▀", "▄", "█"];

impl Widget for LineGraph<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let braille = self.marker == Marker::Braille;
        let (per_x, per_y) = if braille { (2usize, 4usize) } else { (1, 2) };
        let (w, h) = (usize::from(area.width), usize::from(area.height));
        let (cols, rows) = (w * per_x, h * per_y);
        let top = if self.top > 0.0 { self.top } else { 1.0 };
        let mut bits = vec![0u16; w * h];
        let mut colors: Vec<Option<Color>> = vec![None; w * h];
        let mut lost = vec![false; w * h];

        for s in &self.series {
            // The largest value this series puts in each cell decides its colour.
            let mut peak = vec![f64::NEG_INFINITY; w * h];
            let vals = fit(s.values, cols);
            let take = vals.len().min(cols);
            let vals = &vals[vals.len() - take..];
            let off = cols - take;
            // Dot height from the bottom, 1-based; 0 = nothing drawn.
            let level = |v: f64| -> usize {
                let l = ((v.clamp(0.0, top) / top) * rows as f64).round() as usize;
                if v > 0.0 { l.clamp(1, rows) } else { 0 }
            };
            for (i, &v) in vals.iter().enumerate() {
                let dx = off + i;
                let cx = dx / per_x;
                if v.is_nan() {
                    for cy in 0..h {
                        lost[cy * w + cx] = true;
                    }
                    continue;
                }
                let lv = level(v);
                if lv == 0 {
                    continue;
                }
                let prev = if i > 0 && !vals[i - 1].is_nan() {
                    level(vals[i - 1])
                } else {
                    lv
                };
                let (lo, hi) = if prev == 0 {
                    (lv, lv)
                } else {
                    (prev.min(lv), prev.max(lv))
                };
                for hh in lo..=hi {
                    let from_top = rows - hh;
                    let (cy, sy) = (from_top / per_y, from_top % per_y);
                    bits[cy * w + cx] |= if braille {
                        BRAILLE_BITS[dx % 2][sy]
                    } else {
                        1 << sy
                    };
                    let k = cy * w + cx;
                    peak[k] = peak[k].max(v);
                    colors[k] = Some(match s.color {
                        SeriesColor::Fixed(c) => c,
                        SeriesColor::ByLatency => level_color(latency_level(peak[k])),
                    });
                }
            }
        }

        for cy in 0..h {
            for cx in 0..w {
                let k = cy * w + cx;
                let cell = &mut buf[(area.x + cx as u16, area.y + cy as u16)];
                if lost[k] {
                    cell.set_symbol("╎").set_fg(RED_DIM);
                } else if bits[k] != 0 {
                    let sym = if braille {
                        char::from_u32(0x2800 + u32::from(bits[k]))
                            .unwrap_or(' ')
                            .to_string()
                    } else {
                        HALVES[usize::from(bits[k] & 3)].to_string()
                    };
                    cell.set_symbol(&sym);
                    if let Some(c) = colors[k] {
                        cell.set_fg(c);
                    }
                } else if self.grid && (cy == 0 || cy == h / 2) {
                    cell.set_symbol("┈").set_fg(FAINT);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::widgets::History;

    fn draw(g: LineGraph, w: u16, h: u16) -> Buffer {
        let area = Rect::new(0, 0, w, h);
        let mut buf = Buffer::empty(area);
        g.render(area, &mut buf);
        buf
    }
    fn row(buf: &Buffer, y: u16) -> Vec<String> {
        (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol().to_string())
            .collect()
    }
    fn graph(values: &[f64], top: f64, marker: Marker, grid: bool) -> LineGraph<'_> {
        LineGraph {
            series: vec![Series {
                values,
                color: SeriesColor::Fixed(Color::White),
            }],
            top,
            marker,
            grid,
        }
    }

    #[test]
    fn nice_ceil_steps() {
        assert_eq!(nice_ceil(0.0), 1.0);
        assert_eq!(nice_ceil(3.0), 5.0);
        assert_eq!(nice_ceil(43e6), 50e6);
        assert_eq!(nice_ceil(10.0), 10.0);
    }

    #[test]
    fn history_ignores_nan_in_max() {
        let mut h = History::new(10);
        for v in [1.0, f64::NAN, 3.0] {
            h.push(v);
        }
        assert_eq!(h.max(), 3.0);
        let s = h.stats().unwrap();
        assert_eq!((s.min, s.avg, s.max), (1.0, 2.0, 3.0));
        assert!((s.loss_pct - 100.0 / 3.0).abs() < 1e-9);
        assert_eq!(h.values().len(), 3);
        assert!(h.values()[1].is_nan());
        assert_eq!(
            h.points(),
            [(7.0, 1.0), (9.0, 3.0)],
            "lost samples leave a gap"
        );
        let mut all_nan = History::new(3);
        all_nan.push(f64::NAN);
        assert!(all_nan.stats().is_none());
        assert!(History::new(3).stats().is_none());
    }

    #[test]
    fn latency_top_from_p95() {
        let mut h = History::new(20);
        for v in (20..=30).map(f64::from).chain([84.0]) {
            h.push(v);
        }
        assert_eq!(latency_top(&h.stats().unwrap()), 50.0);
        let mut low = History::new(5);
        low.push(0.2);
        assert_eq!(latency_top(&low.stats().unwrap()), 2.0, "minimum 2 ms");
    }

    #[test]
    fn line_graph_braille_newest_at_right() {
        let v = [0.0, 10.0];
        let b = draw(graph(&v, 10.0, Marker::Braille, false), 10, 4);
        let right = (0..4)
            .map(|y| b[(9, y)].symbol().to_string())
            .collect::<Vec<_>>();
        assert!(right.iter().any(|s| s != " "), "{right:?}");
        for y in 0..4 {
            assert_eq!(b[(0, y)].symbol(), " ");
        }
        assert_ne!(
            b[(9, 0)].symbol(),
            " ",
            "a full-scale value reaches the top"
        );
    }

    #[test]
    fn line_graph_bucket_keeps_spikes() {
        let mut v = vec![1.0; 600];
        v[300] = 100.0;
        let b = draw(graph(&v, 100.0, Marker::Braille, false), 10, 4);
        assert!(
            row(&b, 0).iter().any(|s| s != " "),
            "the spike survives bucketing"
        );
    }

    #[test]
    fn line_graph_lost_column() {
        let v = [5.0, 5.0, f64::NAN];
        let b = draw(graph(&v, 10.0, Marker::Braille, false), 10, 4);
        for y in 0..4 {
            assert_eq!(b[(9, y)].symbol(), "╎");
            assert_eq!(b[(9, y)].fg, RED_DIM);
        }
    }

    #[test]
    fn line_graph_block_marker_uses_half_blocks() {
        let v = [1.0, 5.0, f64::NAN, 10.0, 2.0];
        let b = draw(graph(&v, 10.0, Marker::Block, true), 8, 3);
        for y in 0..3 {
            for s in row(&b, y) {
                assert!(" ▀▄█┈╎".contains(&s), "unexpected {s:?}");
            }
        }
        assert!((0..3).any(|y| row(&b, y).iter().any(|s| s == "█" || s == "▄" || s == "▀")));
    }

    #[test]
    fn line_graph_line_is_continuous_and_grid_fills_gaps() {
        // A jump from 0+ to the top joins vertically in one column pair.
        let v = [1.0, 10.0];
        let b = draw(graph(&v, 10.0, Marker::Braille, true), 4, 4);
        assert!(
            (0..4).all(|y| b[(3, y)].symbol() != " "),
            "line spans the full height"
        );
        assert_eq!(b[(0, 0)].symbol(), "┈", "grid on the top row");
        assert_eq!(b[(0, 2)].symbol(), "┈", "grid on the middle row");
        assert_eq!(b[(0, 1)].symbol(), " ");
    }

    #[test]
    fn by_latency_colours_cells() {
        // Two cells of two samples: a spike then a low one, and a low one then a medium one.
        let v = [40.0, 1.0, 1.0, 20.0];
        let g = LineGraph {
            series: vec![Series {
                values: &v,
                color: SeriesColor::ByLatency,
            }],
            top: 50.0,
            marker: Marker::Braille,
            grid: false,
        };
        let b = draw(g, 2, 4);
        let fg = |x: u16| {
            (0..4)
                .map(|y| &b[(x, y)])
                .find(|c| c.symbol() != " ")
                .unwrap()
                .fg
        };
        assert_eq!(
            fg(0),
            crate::tui::theme::RED,
            "the spike decides, though a low sample follows"
        );
        assert_eq!(fg(1), crate::tui::theme::AMBER);
    }
}
