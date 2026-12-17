//! Percentiles and rolling frame statistics.

use serde::Serialize;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Percentiles {
    pub count: usize,
    pub mean: f64,
    pub median: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

impl Percentiles {
    pub fn of(values: &[f64]) -> Self {
        if values.is_empty() {
            return Self::default();
        }
        let mut v = values.to_vec();
        v.sort_by(|a, b| a.total_cmp(b));
        let pick = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
        Self {
            count: v.len(),
            mean: v.iter().sum::<f64>() / v.len() as f64,
            median: pick(0.5),
            p95: pick(0.95),
            p99: pick(0.99),
            max: *v.last().unwrap(),
        }
    }
}

/// Last N samples, for the HUD.
pub struct Rolling {
    cap: usize,
    v: VecDeque<f64>,
}

impl Rolling {
    pub fn new(cap: usize) -> Self {
        Self {
            cap,
            v: VecDeque::with_capacity(cap),
        }
    }
    pub fn push(&mut self, x: f64) {
        if self.v.len() == self.cap {
            self.v.pop_front();
        }
        self.v.push_back(x);
    }
    pub fn stats(&self) -> Percentiles {
        Percentiles::of(&self.v.iter().copied().collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_basic() {
        let v: Vec<f64> = (1..=100).map(|x| x as f64).collect();
        let p = Percentiles::of(&v);
        assert_eq!(p.max, 100.0);
        assert_eq!(p.p95, 95.0);
        assert!((p.mean - 50.5).abs() < 1e-9);
    }

    #[test]
    fn rolling_drops_old() {
        let mut r = Rolling::new(3);
        for x in [1.0, 2.0, 3.0, 4.0] {
            r.push(x);
        }
        assert_eq!(r.stats().count, 3);
        assert_eq!(r.stats().max, 4.0);
    }
}
