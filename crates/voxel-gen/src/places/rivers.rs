//! Rivers and lakes. The land is cut in squares; each has a low point, and
//! water runs from it to the lowest of the four around it, if that is lower.
//! So rivers never cross or run uphill, and need no more than the squares
//! nearby to be known. Where water gathers and cannot go on, it stands in a
//! lake.

use std::sync::Arc;

use super::route::{route, smooth_line};
use super::{Cell, P2, Places, Rect, Rng, TILE, dist, grow, lerp, overlap, rect_of, smooth, to_segment};
use crate::noise::noise2;

/// How many squares up a river is followed to tell how large it is.
const UPSTREAM: u32 = 6;
/// Metres between the points of a river.
const EVERY: f32 = 6.0;
/// The water lies this far under the land it runs through.
const UNDER: f32 = 0.6;
/// The land beside the water stands at least this far over it.
pub(super) const BANK: f32 = 0.35;

/// The low point of a square.
#[derive(Clone, Copy, Debug)]
pub(super) struct Node {
    at: P2,
    h: f32,
}

/// A river from one low point to the next.
#[derive(Clone, Debug)]
pub struct Reach {
    pub points: Vec<P2>,
    /// Water surface at each point: never rises.
    pub level: Vec<f32>,
    /// Half the width at each point.
    pub half: Vec<f32>,
    pub depth: f32,
    /// How many squares drain into it.
    pub size: u32,
    pub(super) area: Rect,
}

#[derive(Clone, Copy, Debug)]
pub struct Lake {
    pub at: P2,
    pub radius: f32,
    pub level: f32,
    pub depth: f32,
}

/// The rivers and lakes that shape one square of land.
#[derive(Clone, Debug, Default)]
pub(super) struct Waters {
    pub reaches: Vec<Arc<Reach>>,
    /// Segments in reach: river, and the point it starts at.
    pub segments: Vec<(u16, u32)>,
    pub lakes: Vec<Arc<Lake>>,
}

/// Water around a point.
#[derive(Clone, Copy, Debug)]
pub(super) struct Wet {
    /// Distance to the water's edge; below 0 in the water.
    pub off: f32,
    pub level: f32,
    /// Height of the bed (in the water).
    pub bed: f32,
    /// Height the bank wants to be.
    pub bank: f32,
}

impl Places {
    fn node(&self, c: Cell) -> Node {
        self.nodes.get(c, || {
            let s = self.spec.rivers.as_ref().map_or(1.0, |r| r.spacing_m);
            let mut best = Node { at: [0.0; 2], h: f32::MAX };
            // Low spots of the middle of the square, so that neighbouring
            // rivers keep apart.
            for j in 0..7 {
                for i in 0..7 {
                    let p = [(c[0] as f32 + 0.2 + i as f32 * 0.1) * s, (c[1] as f32 + 0.2 + j as f32 * 0.1) * s];
                    // Flat land drains too: a slight tilt decides.
                    let tilt = noise2(p[0] / (s * 5.0), p[1] / (s * 5.0), self.seed ^ 0x7117) - 1.0;
                    let wander = noise2(p[0] / (s * 0.4), p[1] / (s * 0.4), self.seed ^ 0x3a3a) - 1.0;
                    let h = self.rough(p) + tilt + wander * 0.25;
                    if h < best.h {
                        best = Node { at: p, h };
                    }
                }
            }
            best
        })
    }

    fn under_sea(&self, h: f32) -> bool {
        self.sea.is_some_and(|s| h - UNDER <= s)
    }

    /// Where the water of a square goes.
    fn down(&self, c: Cell) -> Option<Cell> {
        let own = self.node(c).h;
        if self.under_sea(own) {
            return None;
        }
        let mut best = (own, None);
        for (dx, dz) in [(1, 0), (0, 1), (-1, 0), (0, -1)] {
            let n = [c[0] + dx, c[1] + dz];
            let h = self.node(n).h;
            if h < best.0 {
                best = (h, Some(n));
            }
        }
        best.1
    }

    /// Squares that drain into `c`, itself too, up to `steps` away.
    fn drains(&self, c: Cell, steps: u32) -> u32 {
        let around = [(1, 0), (0, 1), (-1, 0), (0, -1)].map(|(dx, dz)| [c[0] + dx, c[1] + dz]);
        1 + if steps == 0 {
            0
        } else {
            around
                .into_iter()
                .filter(|n| self.down(*n) == Some(c))
                .map(|n| self.drains(n, steps - 1))
                .sum()
        }
    }

    fn size(&self, c: Cell) -> u32 {
        self.flows.get(c, || self.drains(c, UPSTREAM))
    }

    /// 0 for the smallest river to 1 for a large one.
    fn grown(&self, size: u32) -> f32 {
        let least = self.spec.rivers.as_ref().map_or(1, |r| r.gather);
        (size.saturating_sub(least) as f32 / 9.0).min(1.0)
    }

    /// The river out of a square.
    fn reach(&self, c: Cell) -> Option<Arc<Reach>> {
        let rule = self.spec.rivers.as_ref()?;
        self.reaches.get(c, || {
            let size = self.size(c);
            if size < rule.gather {
                return None;
            }
            let to = self.down(c)?;
            let (a, b) = (self.node(c), self.node(to));
            let s = rule.spacing_m;
            let area = grow(rect_of([a.at, b.at]), s * 0.15);
            let low = b.h;
            let bend = rule.winding * 4.0;
            let price = |p: P2| {
                let h = self.rough(p);
                let turn = 0.5 + 0.5 * noise2(p[0] / (s * 0.12), p[1] / (s * 0.12), self.seed ^ 0xbe4d);
                (h, 1.0 + (h - low).max(0.0) * 0.25 + bend * turn.clamp(0.0, 1.0))
            };
            let step = (s / 50.0).clamp(6.0, 24.0);
            let way = smooth_line(&route(a.at, b.at, area, step, price, |_| 1.0), EVERY);
            // Bends, none at the ends, where other rivers join.
            let swing = rule.winding * s * 0.13;
            let bent: Vec<P2> = (0..way.len())
                .map(|i| {
                    let (p, q) = (way[i.saturating_sub(1)], way[(i + 1).min(way.len() - 1)]);
                    let d = super::sub(q, p);
                    let len = super::dot(d, d).sqrt().max(0.01);
                    let from_end = i.min(way.len() - 1 - i) as f32 * EVERY;
                    let bend = noise2(
                        i as f32 * EVERY / (s * 0.17),
                        c[0] as f32 * 7.3 + c[1] as f32 * 3.1 + 0.5,
                        self.seed ^ 0xbe9d,
                    );
                    let off = bend * 2.0 * swing * smooth(from_end / (s * 0.15));
                    [way[i][0] - d[1] / len * off, way[i][1] + d[0] / len * off]
                })
                .collect();
            let points = smooth_line(&bent, EVERY);
            let n = points.len();
            let (from, end) = (self.water_level(a.h), self.water_level(b.h));
            // Follow the land down, never up, and arrive level.
            let mut level = Vec::with_capacity(n);
            let mut l = from;
            for (i, p) in points.iter().enumerate() {
                l = l.min(self.rough(*p) - UNDER).max(end);
                if (n - i) as f32 * EVERY < 30.0 {
                    l = end;
                }
                level.push(if i == 0 { from } else { l });
            }
            for _ in 0..3 {
                let old = level.clone();
                for i in 1..n - 1 {
                    level[i] = (old[i - 1] + old[i] + old[i + 1]) / 3.0;
                }
            }
            let w = |size| lerp(rule.width_m[0], rule.width_m[1], self.grown(size)) * 0.5;
            let (w0, w1) = (w(size), w(self.size(to)).max(w(size)));
            // A spring starts narrow.
            let spring = [(1, 0), (0, 1), (-1, 0), (0, -1)].iter().all(|(dx, dz)| {
                let up = [c[0] + dx, c[1] + dz];
                self.down(up) != Some(c) || self.size(up) < rule.gather
            });
            let half: Vec<f32> = (0..n)
                .map(|i| {
                    let w = lerp(w0, w1, i as f32 / (n - 1) as f32);
                    let far = i as f32 * EVERY / 80.0;
                    if spring && far < 1.0 { w.min(lerp(0.8, w, far)) } else { w }
                })
                .collect();
            let depth = rule.depth_m * lerp(0.5, 1.0, self.grown(size));
            let area = grow(rect_of(points.iter().copied()), w1 + rule.valley_m);
            Some(Arc::new(Reach {
                points,
                level,
                half,
                depth,
                size,
                area,
            }))
        })
    }

    fn water_level(&self, h: f32) -> f32 {
        let l = h - UNDER;
        self.sea.map_or(l, |s| l.max(s))
    }

    /// The lake where the water of a square stands.
    fn lake(&self, c: Cell) -> Option<Arc<Lake>> {
        let rule = self.spec.rivers.as_ref()?;
        self.lakes.get(c, || {
            let size = self.size(c);
            let node = self.node(c);
            if size < rule.gather || self.under_sea(node.h) || self.down(c).is_some() {
                return None;
            }
            let big = self.grown(size);
            let r = lerp(rule.lake_radius_m[0], rule.lake_radius_m[1], big);
            Some(Arc::new(Lake {
                at: node.at,
                radius: r.max(rule.width_m[1] * 0.5),
                level: self.water_level(node.h),
                depth: rule.depth_m * 1.5,
            }))
        })
    }

    /// Rivers and lakes that may shape land in a box of the map.
    pub fn waters_in(&self, r: Rect) -> (Vec<Arc<Reach>>, Vec<Arc<Lake>>) {
        let (mut rivers, mut lakes) = (Vec::new(), Vec::new());
        let Some(rule) = &self.spec.rivers else {
            return (rivers, lakes);
        };
        let s = rule.spacing_m;
        let cell = |v: f32| (v / s).floor() as i32;
        for cz in cell(r.0[1]) - 1..=cell(r.1[1]) + 1 {
            for cx in cell(r.0[0]) - 1..=cell(r.1[0]) + 1 {
                if let Some(x) = self.reach([cx, cz]).filter(|x| overlap(x.area, r)) {
                    rivers.push(x);
                }
                if let Some(l) = self.lake([cx, cz]).filter(|l| overlap(self.lake_area(l), r)) {
                    lakes.push(l);
                }
            }
        }
        (rivers, lakes)
    }

    pub(super) fn lake_area(&self, l: &Lake) -> Rect {
        let valley = self.spec.rivers.as_ref().map_or(0.0, |r| r.valley_m);
        grow((l.at, l.at), l.radius * 1.35 + valley)
    }

    pub(super) fn waters(&self, r: Rect) -> Waters {
        let (reaches, lakes) = self.waters_in(r);
        let valley = self.spec.rivers.as_ref().map_or(0.0, |r| r.valley_m);
        let mut segments = Vec::new();
        for (k, x) in reaches.iter().enumerate() {
            for i in 0..x.points.len() - 1 {
                let near = grow(rect_of([x.points[i], x.points[i + 1]]), x.half[i + 1] + valley);
                if overlap(near, r) {
                    segments.push((k as u16, i as u32));
                }
            }
        }
        Waters { reaches, segments, lakes }
    }

    /// The water at and around a point; None where no river or lake shapes
    /// the land. `segments` and `lakes` are places in the lists of `w`.
    pub(super) fn wet_of(
        &self,
        w: &Waters,
        segments: impl Iterator<Item = usize>,
        lakes: impl Iterator<Item = usize>,
        p: P2,
    ) -> Option<Wet> {
        let rule = self.spec.rivers.as_ref()?;
        // The nearest part of each river, and the lakes.
        const MOST: usize = 12;
        let mut found = [(u16::MAX, 0f32, 0f32, 0f32); MOST];
        let mut n = 0;
        for s in segments {
            let (k, i) = w.segments[s];
            let (x, i) = (&w.reaches[k as usize], i as usize);
            let (d, t) = to_segment(p, x.points[i], x.points[i + 1]);
            let half = lerp(x.half[i], x.half[i + 1], t);
            let off = d - half;
            if off > rule.valley_m {
                continue;
            }
            let level = lerp(x.level[i], x.level[i + 1], t);
            let q = (d / half).min(1.0);
            let deep = (x.depth * (1.0 - q * q)).max(0.15);
            match found[..n].iter_mut().find(|f| f.0 == k) {
                Some(f) if off < f.1 => *f = (k, off, level, deep),
                Some(_) => {}
                None if n < MOST => {
                    found[n] = (k, off, level, deep);
                    n += 1;
                }
                None => {}
            }
        }
        for i in lakes {
            let l = &w.lakes[i];
            let edge = l.radius * (1.0 + 0.35 * noise2(p[0] / l.radius / 0.7, p[1] / l.radius / 0.7, self.seed ^ 0x1a4e));
            let d = dist(p, l.at);
            let off = d - edge;
            if off <= rule.valley_m && n < MOST {
                let q = (d / edge).min(1.0);
                found[n] = (u16::MAX - 1, off, l.level, (l.depth * (1.0 - q * q * q)).max(0.15));
                n += 1;
            }
        }
        let found = &found[..n];
        let off = found.iter().map(|f| f.1).fold(f32::MAX, f32::min);
        if off > rule.valley_m {
            return None;
        }
        let settle = |l: f32| if self.whole { l.floor() } else { l };
        if off <= 0.0 {
            // Where two meet, the lower water.
            let inside = found.iter().filter(|f| f.1 <= 0.0);
            let level = settle(inside.clone().map(|f| f.2).fold(f32::MAX, f32::min));
            let deep = inside.map(|f| f.3).fold(0.0, f32::max);
            let deep = if self.whole { deep.ceil().max(1.0) } else { deep };
            return Some(Wet {
                off,
                level,
                bed: level - deep,
                bank: level + BANK,
            });
        }
        let (mut sum, mut all) = (0.0, 0.0);
        for f in found {
            let g = 1.0 / ((f.1.max(0.0) + 0.3) * (f.1.max(0.0) + 0.3));
            sum += g * settle(f.2);
            all += g;
        }
        let level = sum / all;
        Some(Wet {
            off,
            level,
            bed: level,
            bank: if self.whole { (level + 0.5).ceil() } else { level + BANK },
        })
    }

    /// Ground after rivers: the height, and the water there.
    pub(super) fn drained(&self, wet: Option<Wet>, h: f32) -> f32 {
        let (Some(w), Some(rule)) = (wet, &self.spec.rivers) else {
            return h;
        };
        if w.off <= 0.0 {
            return w.bed;
        }
        let near = smooth(1.0 - w.off / rule.valley_m);
        let bent = lerp(h, w.bank, near);
        // Right at the edge nothing may let the water out.
        if w.off < 2.0 { bent.max(w.bank) } else { bent }
    }

    pub(super) fn wet(&self, p: P2) -> Option<Wet> {
        self.spec.rivers.as_ref()?;
        let c = p.map(|v| (v / TILE).floor() as i32);
        let w = self.tiles.get(c, || {
            let lo = c.map(|v| v as f32 * TILE);
            Arc::new(self.waters((lo, lo.map(|v| v + TILE))))
        });
        if w.segments.is_empty() && w.lakes.is_empty() {
            return None;
        }
        self.wet_of(&w, 0..w.segments.len(), 0..w.lakes.len(), p)
    }

    /// The nearest river or lake edge to a point: where, how far, and the
    /// height of the water.
    pub fn water_near(&self, p: P2, within: f32) -> Option<(P2, f32, f32)> {
        let (rivers, lakes) = self.waters_in(grow((p, p), within));
        let mut best: Option<(P2, f32, f32)> = None;
        let mut offer = |at: P2, off: f32, level: f32| {
            if off <= within && best.is_none_or(|b| off < b.1) {
                best = Some((at, off, level));
            }
        };
        for x in &rivers {
            for i in 0..x.points.len() - 1 {
                let (d, t) = to_segment(p, x.points[i], x.points[i + 1]);
                let c = super::along(x.points[i], super::sub(x.points[i + 1], x.points[i]), t);
                offer(
                    c,
                    (d - lerp(x.half[i], x.half[i + 1], t)).max(0.0),
                    lerp(x.level[i], x.level[i + 1], t),
                );
            }
        }
        for l in &lakes {
            offer(l.at, (dist(p, l.at) - l.radius).max(0.0), l.level);
        }
        best
    }

    /// A spot beside a river near `p` for something of `radius`: the spot,
    /// and the middle of the river there.
    pub(super) fn beside(&self, p: P2, radius: f32, rng: &mut Rng) -> Option<(P2, P2)> {
        let rule = self.spec.rivers.as_ref()?;
        let (rivers, _) = self.waters_in(grow((p, p), rule.spacing_m));
        let mut best: Option<(f32, &Arc<Reach>, usize)> = None;
        for x in &rivers {
            for i in 2..x.points.len().saturating_sub(2) {
                let d = dist(p, x.points[i]);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, x, i));
                }
            }
        }
        let (_, x, i) = best?;
        let t = super::sub(x.points[i + 2], x.points[i - 2]);
        let len = super::dot(t, t).sqrt().max(0.01);
        let side = if rng.unit() < 0.5 { 1.0 } else { -1.0 };
        let out = [-t[1] / len * side, t[0] / len * side];
        Some((super::along(x.points[i], out, x.half[i] + radius * 0.8), x.points[i]))
    }
}
