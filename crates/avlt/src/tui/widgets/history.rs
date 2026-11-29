//! A graph's history: the last `cap` samples in a ring buffer.

use std::collections::VecDeque;

use ratatui::layout::Rect;

/// The last `cap` samples, oldest first.
#[derive(Debug, Clone)]
pub struct History {
    cap: usize,
    values: VecDeque<f64>,
}

impl History {
    pub fn new(cap: usize) -> History {
        History {
            cap,
            values: VecDeque::with_capacity(cap),
        }
    }

    /// Adds a sample, dropping the oldest once full.
    pub fn push(&mut self, v: f64) {
        if self.cap == 0 {
            return;
        }
        if self.values.len() == self.cap {
            self.values.pop_front();
        }
        self.values.push_back(v);
    }

    /// The newest sample.
    pub fn last(&self) -> Option<f64> {
        self.values.back().copied()
    }

    /// The largest sample (0 when empty), for a graph's bounds.
    pub fn max(&self) -> f64 {
        self.values.iter().copied().fold(0.0, f64::max)
    }

    /// `(x, value)` pairs for a `Chart` dataset with x bounds `0..=cap-1`: the newest
    /// sample is always at x = cap-1, so a graph that is not full yet grows from the
    /// right edge.
    pub fn points(&self) -> Vec<(f64, f64)> {
        let start = self.cap - self.values.len();
        self.values
            .iter()
            .enumerate()
            .map(|(i, &v)| ((start + i) as f64, v))
            .collect()
    }

    /// The newest samples that fit in `area` as a `Sparkline`'s data, and the part of
    /// `area` they fill: its right edge, so the newest sample is always at the right.
    pub fn spark(&self, area: Rect) -> (Vec<u64>, Rect) {
        let mut data = self.as_u64();
        let n = data.len().min(usize::from(area.width));
        data.drain(..data.len() - n);
        let w = u16::try_from(n).unwrap_or(area.width);
        let at = Rect {
            x: area.right() - w,
            width: w,
            ..area
        };
        (data, at)
    }

    /// Rounded, non-negative values for a `Sparkline`.
    pub fn as_u64(&self) -> Vec<u64> {
        // Clamped to >= 0 and rounded; `as` saturates at u64::MAX.
        self.values
            .iter()
            .map(|&v| {
                if v.is_nan() {
                    0
                } else {
                    v.max(0.0).round() as u64
                }
            })
            .collect()
    }
}
