//! A graph's history: the last `cap` samples in a ring buffer.

use std::collections::VecDeque;

use ratatui::layout::Rect;

/// Summary of a window of samples (see [`History::stats`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    pub min: f64,
    pub avg: f64,
    pub max: f64,
    pub p95: f64,
    /// Share of lost (`NaN`) samples, 0-100.
    pub loss_pct: f64,
}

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

    /// The largest sample (0 when empty, lost `NaN` samples ignored), for a graph's bounds.
    pub fn max(&self) -> f64 {
        self.values.iter().copied().fold(0.0, f64::max)
    }

    /// The samples, oldest first; lost ones stay in as `NaN`.
    pub fn values(&self) -> Vec<f64> {
        self.values.iter().copied().collect()
    }

    /// Min, average, max, 95th percentile and loss over the window; `None` when there
    /// is no real sample.
    pub fn stats(&self) -> Option<Stats> {
        let mut real: Vec<f64> = self
            .values
            .iter()
            .copied()
            .filter(|v| !v.is_nan())
            .collect();
        if real.is_empty() {
            return None;
        }
        real.sort_by(f64::total_cmp);
        let n = real.len();
        let lost = self.values.len() - n;
        Some(Stats {
            min: real[0],
            avg: real.iter().sum::<f64>() / n as f64,
            max: real[n - 1],
            // Nearest rank below: a single outlier in a short window does not set it.
            p95: real[((n - 1) as f64 * 0.95) as usize],
            loss_pct: lost as f64 / self.values.len() as f64 * 100.0,
        })
    }

    /// `(x, value)` pairs for a `Chart` dataset with x bounds `0..=cap-1`: the newest
    /// sample is always at x = cap-1, so a graph that is not full yet grows from the
    /// right edge.
    pub fn points(&self) -> Vec<(f64, f64)> {
        let start = self.cap - self.values.len();
        self.values
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.is_nan())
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
