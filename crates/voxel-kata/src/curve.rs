//! Curves through keys: smooth ones for turns (on the sphere of
//! rotations, so nothing flips or locks) and for positions, and the fitter
//! that finds the fewest keys that follow a recording.

use glam::{DQuat, DVec3};

use crate::body::{exp, log};

/// How the movement arrives at a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ease {
    /// Passes through without stopping.
    #[default]
    Flow,
    /// Slows down and settles here.
    Stop,
    /// Starts slowly, accelerates and stops dead: strikes.
    Snap,
    /// Leaves fast and eases in: reactions, recoils.
    Out,
    /// Even speed.
    Linear,
    /// Goes past and comes back.
    Overshoot,
    /// Jumps here when the time comes.
    Cut,
}

pub const EASES: &[(&str, Ease)] = &[
    ("flow", Ease::Flow),
    ("stop", Ease::Stop),
    ("snap", Ease::Snap),
    ("out", Ease::Out),
    ("linear", Ease::Linear),
    ("overshoot", Ease::Overshoot),
    ("cut", Ease::Cut),
];

impl Ease {
    pub fn parse(s: &str) -> Option<Self> {
        EASES.iter().find(|e| e.0 == s).map(|e| e.1)
    }
    pub fn name(self) -> &'static str {
        EASES.iter().find(|e| e.1 == self).map_or("flow", |e| e.0)
    }
    fn warp(self, u: f64) -> f64 {
        match self {
            Ease::Flow | Ease::Stop | Ease::Linear => u,
            Ease::Snap => {
                // Three quarters of the way in the last 40%, then a dead stop.
                let v = u * u * u;
                v * (1.0 + 0.6 * (1.0 - u))
            }
            Ease::Out => 1.0 - (1.0 - u).powi(3),
            Ease::Overshoot => {
                let c = 1.70158;
                let w = u - 1.0;
                1.0 + (c + 1.0) * w * w * w + c * w * w
            }
            Ease::Cut => {
                if u >= 1.0 {
                    1.0
                } else {
                    0.0
                }
            }
        }
    }
}

/// A value a curve can go through: turns and positions.
pub trait Point: Copy {
    /// The step from `self` to `b`.
    fn to(self, b: Self) -> DVec3;
    /// `self` moved by a step.
    fn step(self, d: DVec3) -> Self;
}

impl Point for DVec3 {
    fn to(self, b: Self) -> DVec3 {
        b - self
    }
    fn step(self, d: DVec3) -> Self {
        self + d
    }
}

impl Point for DQuat {
    fn to(self, b: Self) -> DVec3 {
        log(self.inverse() * b)
    }
    fn step(self, d: DVec3) -> Self {
        (self * exp(d)).normalize()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key<P> {
    pub t: f64,
    pub v: P,
    pub ease: Ease,
}

/// Keys in time order; `wrap` = the length of a loop.
#[derive(Clone, Debug, PartialEq)]
pub struct Track<P> {
    pub keys: Vec<Key<P>>,
    pub wrap: Option<f64>,
}

impl<P: Point> Track<P> {
    pub fn new(keys: Vec<Key<P>>, wrap: Option<f64>) -> Self {
        Self { keys, wrap }
    }

    /// Key `i`, going round the loop for indexes outside.
    fn key(&self, i: isize) -> Option<Key<P>> {
        let n = self.keys.len() as isize;
        if (0..n).contains(&i) {
            return Some(self.keys[i as usize]);
        }
        let w = self.wrap?;
        let round = i.div_euclid(n);
        let mut k = self.keys[i.rem_euclid(n) as usize];
        k.t += w * round as f64;
        Some(k)
    }

    /// Speed through key `i` (per second).
    fn slope(&self, i: isize) -> DVec3 {
        let Some(k) = self.key(i) else { return DVec3::ZERO };
        let next = self.key(i + 1);
        let still = |e: Ease| !matches!(e, Ease::Flow);
        if still(k.ease) || next.is_some_and(|n| !matches!(n.ease, Ease::Flow | Ease::Stop)) {
            return DVec3::ZERO;
        }
        let prev = self.key(i - 1);
        let v = |a: Key<P>, b: Key<P>| {
            let h = b.t - a.t;
            if h < 1e-6 { DVec3::ZERO } else { a.v.to(b.v) / h }
        };
        match (prev, next) {
            (Some(a), Some(b)) => {
                let (h0, h1) = (k.t - a.t, b.t - k.t);
                if h0 + h1 < 1e-6 {
                    return DVec3::ZERO;
                }
                let (into, out) = (v(a, k), v(k, b));
                // The same value twice is a hold: arrive and leave at rest,
                // or the curve would swing past it in between.
                if into.length() < 1e-9 || out.length() < 1e-9 {
                    return DVec3::ZERO;
                }
                let v = (into * h1 + out * h0) / (h0 + h1);
                // A speed taken over a short step says little about a much
                // longer one beside it: left as it is, a hair between two
                // keys would throw the curve far out in the long one.
                let (short, long) = if h0 < h1 { (into * h0, out * h1) } else { (out * h1, into * h0) };
                let (few, many) = (h0.min(h1), h0.max(h1));
                let most = 3.0 * long.length() + 3.0 * short.length() * (3.0 * few / many).min(1.0);
                let far = v.length() * many;
                if far > most { v * (most / far) } else { v }
            }
            (Some(a), None) => v(a, k),
            (None, Some(b)) => v(k, b),
            _ => DVec3::ZERO,
        }
    }

    fn segment(&self, i: isize, t: f64) -> P {
        let a = self.key(i).unwrap_or(self.keys[0]);
        let Some(b) = self.key(i + 1) else { return a.v };
        let h = b.t - a.t;
        if h < 1e-6 {
            return b.v;
        }
        let u = ((t - a.t) / h).clamp(0.0, 1.0);
        if !matches!(b.ease, Ease::Flow | Ease::Stop) {
            let mut w = b.ease.warp(u);
            // The fast part of a short snap would fall between two pictures:
            // the shorter, the more even, so that the swing is seen.
            if matches!(b.ease, Ease::Snap | Ease::Out) {
                w += (u - w) * ((0.14 - h) / 0.08).clamp(0.0, 1.0);
            }
            return a.v.step(a.v.to(b.v) * w);
        }
        hermite(a.v, b.v, self.slope(i) * h, self.slope(i + 1) * h, u)
    }

    pub fn at(&self, t: f64) -> Option<P> {
        let n = self.keys.len();
        if n == 0 {
            return None;
        }
        let t = match self.wrap {
            Some(w) => {
                let mut t = t.rem_euclid(w);
                if t < self.keys[0].t {
                    t += w;
                }
                t
            }
            None => t,
        };
        let i = self.keys.partition_point(|k| k.t <= t) as isize - 1;
        if i < 0 {
            return Some(self.keys[0].v);
        }
        Some(self.segment(i, t))
    }
}

/// A cubic through `a` and `b` with the given end speeds (per segment),
/// built from three small steps so it works on turns as on positions.
pub fn hermite<P: Point>(a: P, b: P, va: DVec3, vb: DVec3, u: f64) -> P {
    let (d0, d2) = (va / 3.0, vb / 3.0);
    let p1 = a.step(d0);
    let p2 = b.step(-d2);
    let d1 = p1.to(p2);
    let w = 1.0 - u;
    let b1 = 1.0 - w * w * w;
    let b2 = u * u * (3.0 - 2.0 * u);
    let b3 = u * u * u;
    a.step(d0 * b1).step(d1 * b2).step(d2 * b3)
}

/// The fewest smooth keys (at frame times) that keep within `tol` of
/// every sample; steps longer than `max_step` between keys are split.
pub fn fit<P: Point>(samples: &[P], fps: f64, tol: f64, max_step: f64, quant: impl Fn(P) -> P) -> Vec<Key<P>> {
    let n = samples.len();
    if n == 0 {
        return Vec::new();
    }
    let key = |i: usize| Key {
        t: i as f64 / fps,
        v: quant(samples[i]),
        ease: Ease::Flow,
    };
    let still = samples.iter().all(|s| samples[0].to(*s).length() <= tol * 0.5);
    if n == 1 || still {
        return vec![key(n / 2)]
            .into_iter()
            .map(|mut k| {
                k.t = 0.0;
                k
            })
            .collect();
    }
    let mut at = vec![0usize, n - 1];
    let mut tr = Track::new(vec![key(0), key(n - 1)], None);
    // Worst sample per segment (error, frame); None: needs measuring.
    let mut worst: Vec<Option<(f64, usize)>> = vec![None];
    loop {
        let mut split: Vec<(usize, usize)> = Vec::new();
        for s in 0..worst.len() {
            let w = *worst[s].get_or_insert_with(|| {
                let (a, b) = (at[s], at[s + 1]);
                let mut best = (0.0, (a + b) / 2);
                let (ka, kb) = (tr.keys[s], tr.keys[s + 1]);
                let h = kb.t - ka.t;
                let (va, vb) = (tr.slope(s as isize) * h, tr.slope(s as isize + 1) * h);
                for f in a + 1..b {
                    let u = (f as f64 / fps - ka.t) / h;
                    let e = hermite(ka.v, kb.v, va, vb, u).to(samples[f]).length();
                    if e > best.0 {
                        best = (e, f);
                    }
                }
                if b > a + 1 && ka.v.to(kb.v).length() > max_step {
                    best.0 = f64::MAX;
                }
                best
            });
            if w.0 > tol && at[s + 1] > at[s] + 1 {
                split.push((s, w.1));
            }
        }
        if split.is_empty() {
            break;
        }
        // Only the worst half this round: a new key often mends its
        // neighbours too.
        let mut order = split.clone();
        order.sort_by(|a, b| worst[b.0].unwrap().0.total_cmp(&worst[a.0].unwrap().0));
        order.truncate(split.len().div_ceil(2));
        order.sort_by_key(|s| std::cmp::Reverse(s.0));
        for (s, f) in order {
            at.insert(s + 1, f);
            tr.keys.insert(s + 1, key(f));
            worst.insert(s + 1, None);
            for w in worst.iter_mut().take((s + 3).min(at.len() - 1)).skip(s.saturating_sub(1)) {
                *w = None;
            }
        }
    }
    // Then trade: settle the keys between the samples, which lowers the
    // error, and drop the keys that are no longer needed.
    for _ in 0..2 {
        settle(samples, fps, &at, &mut tr, &quant);
        let before = tr.keys.len();
        prune(samples, fps, tol, max_step, &mut at, &mut tr);
        if tr.keys.len() == before {
            break;
        }
    }
    settle(samples, fps, &at, &mut tr, &quant);
    tr.keys
}

/// Move each key by what the samples around it are off, where that brings
/// the curve closer.
fn settle<P: Point>(samples: &[P], fps: f64, at: &[usize], tr: &mut Track<P>, quant: &impl Fn(P) -> P) {
    let last = at.len() - 1;
    let error = |tr: &Track<P>, a: usize, b: usize| -> f64 {
        (a..b)
            .map(|s| {
                (at[s]..at[s + 1])
                    .map(|f| tr.segment(s as isize, f as f64 / fps).to(samples[f]).length_squared())
                    .sum::<f64>()
            })
            .sum()
    };
    {
        for k in 0..=last {
            let (a, b) = (k.saturating_sub(1), (k + 1).min(last));
            let (mut sum, mut w) = (DVec3::ZERO, 0.0);
            for s in a..b {
                for f in at[s]..at[s + 1] {
                    let near = if s < k {
                        (f - at[a]) as f64 / (at[k] - at[a]) as f64
                    } else {
                        1.0 - (f - at[k]) as f64 / (at[b] - at[k]) as f64
                    };
                    sum += tr.segment(s as isize, f as f64 / fps).to(samples[f]) * near;
                    w += near * near;
                }
            }
            if w <= 0.0 {
                continue;
            }
            let (wa, wb) = (k.saturating_sub(2), (k + 2).min(last));
            let was = tr.keys[k].v;
            let before = error(tr, wa, wb);
            for part in [1.0, 0.4] {
                tr.keys[k].v = quant(was.step(sum / w * part));
                if error(tr, wa, wb) < before {
                    break;
                }
                tr.keys[k].v = was;
            }
        }
    }
}

/// Drop keys that turned out not to be needed.
fn prune<P: Point>(samples: &[P], fps: f64, tol: f64, max_step: f64, at: &mut Vec<usize>, tr: &mut Track<P>) {
    let mut k = 1;
    while k + 1 < tr.keys.len() {
        let (key, frame) = (tr.keys.remove(k), at.remove(k));
        let from = k.saturating_sub(2);
        let to = (k + 1).min(at.len() - 1);
        let ok = tr.keys[k - 1].v.to(tr.keys[k].v).length() <= max_step
            && (from..to).all(|s| (at[s]..at[s + 1]).all(|f| tr.segment(s as isize, f as f64 / fps).to(samples[f]).length() <= tol));
        if !ok {
            tr.keys.insert(k, key);
            at.insert(k, frame);
            k += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_goes_through_its_keys_and_fits_stay_within_tolerance() {
        let f = |t: f64| exp(DVec3::new((t * 3.0).sin(), t * 2.0, (t * 5.0).cos() * 0.5));
        let s: Vec<DQuat> = (0..240).map(|i| f(i as f64 / 60.0)).collect();
        let tol = 1f64.to_radians();
        let keys = fit(&s, 60.0, tol, 2.0, |q| q);
        assert!(keys.len() < 60, "{}", keys.len());
        let tr = Track::new(keys.clone(), None);
        for k in &keys {
            assert!(tr.at(k.t).unwrap().to(k.v).length() < 1e-9);
        }
        for (i, q) in s.iter().enumerate() {
            assert!(tr.at(i as f64 / 60.0).unwrap().to(*q).length() < tol * 1.2, "{i}");
        }
    }

    #[test]
    fn loops_join() {
        let k = |t: f64, x: f64| Key {
            t,
            v: DVec3::X * x,
            ease: Ease::Flow,
        };
        let tr = Track::new(vec![k(0.0, 0.0), k(0.25, 1.0), k(0.75, -1.0)], Some(1.0));
        let (a, b) = (tr.at(0.999).unwrap(), tr.at(1.001).unwrap());
        assert!(a.distance(b) < 0.03);
    }
}
