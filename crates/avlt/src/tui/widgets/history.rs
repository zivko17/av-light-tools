//! A graph's history: the last `cap` samples in a ring buffer.

use std::collections::VecDeque;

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

    /// `(index, value)` pairs for a `Chart` dataset, oldest at x = 0.
    pub fn points(&self) -> Vec<(f64, f64)> {
        self.values
            .iter()
            .enumerate()
            .map(|(i, &v)| (i as f64, v))
            .collect()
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
