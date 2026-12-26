//! All places that matter to one chunk, sorted so that a column of voxels
//! only looks at what is next to it, and what they make of the column.

use std::sync::Arc;

use glam::{DVec3, IVec3};
use voxel_core::coords::{CHUNK_VOXELS, chunk_size, voxel_size};
use voxel_core::materials::id;
use voxel_core::{ChunkCoord, LevelIndex};

use super::rivers::{Waters, Wet};
use super::roads::ABUTMENT;
use super::{Layout, P2, Places, Rect, Road, Site, dist, grow, lerp, overlap, rect_of, smooth, to_segment};
use crate::noise::noise2;
use crate::{EditList, VoxelBox};

/// Bins along a side.
const BINS: usize = 16;
/// Widest rim of a road's bank.
const RIM: f32 = 12.0;

/// A layer of something over the ground of one column: a bridge's deck.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slab {
    pub lo: f32,
    pub hi: f32,
    pub material: u16,
}

/// One column of land with its places.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shaped {
    /// Height of the ground (the bed, under water).
    pub h: f32,
    /// Material of its top, 0 for the biome's.
    pub top: u16,
    /// Water up to here, `f32::MIN` for none.
    pub water: f32,
    pub liquid: u16,
    pub slabs: [Slab; 3],
    /// Nothing grows here.
    pub clear: bool,
}

impl Shaped {
    fn plain(h: f32) -> Self {
        Self {
            h,
            top: 0,
            water: f32::MIN,
            liquid: 0,
            slabs: [Slab::default(); 3],
            clear: false,
        }
    }

    /// The highest thing in the column.
    pub fn high(&self) -> f32 {
        self.slabs
            .iter()
            .filter(|s| s.material != 0)
            .fold(self.h.max(self.water), |m, s| m.max(s.hi))
    }
}

/// A site's ground.
#[derive(Debug)]
struct Pad {
    site: Arc<Site>,
    layout: Arc<Layout>,
}

/// What reaches into one bin.
#[derive(Clone, Debug, Default)]
struct Bin {
    rivers: Vec<u32>,
    lakes: Vec<u32>,
    pads: Vec<u32>,
    /// Road and point.
    roads: Vec<(u32, u32)>,
}

impl Bin {
    fn is_empty(&self) -> bool {
        self.rivers.is_empty() && self.lakes.is_empty() && self.pads.is_empty() && self.roads.is_empty()
    }
}

/// The places around one chunk's column of land.
#[derive(Default)]
pub struct Near {
    /// Nothing here: the land is as it was.
    pub empty: bool,
    corner: P2,
    bin: f32,
    bins: Vec<Bin>,
    waters: Waters,
    pads: Vec<Pad>,
    roads: Vec<Arc<Road>>,
    /// Lowest and highest ground the places here want.
    pub low: f32,
    pub high: f32,
    /// Buildings and dungeons.
    pub edits: EditList,
}

impl std::fmt::Debug for Near {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Near").field("pads", &self.pads).finish_non_exhaustive()
    }
}

impl Near {
    pub(super) fn nothing() -> Self {
        Self {
            empty: true,
            ..Default::default()
        }
    }

    /// The bins a box of the map reaches into.
    fn reach(&mut self, r: Rect, mut add: impl FnMut(&mut Bin)) {
        let at = |v: f32, k: usize| (v - self.corner[k]) / self.bin;
        let last = BINS as f32 - 1.0;
        if at(r.1[0], 0) < 0.0 || at(r.1[1], 1) < 0.0 || at(r.0[0], 0) > last + 1.0 || at(r.0[1], 1) > last + 1.0 {
            return;
        }
        let clip = |v: f32| v.floor().clamp(0.0, last) as usize;
        for z in clip(at(r.0[1], 1))..=clip(at(r.1[1], 1)) {
            for x in clip(at(r.0[0], 0))..=clip(at(r.1[0], 0)) {
                add(&mut self.bins[z * BINS + x]);
            }
        }
    }

    fn bin_at(&self, p: P2) -> &Bin {
        let at = |k: usize| ((p[k] - self.corner[k]) / self.bin).clamp(0.0, BINS as f32 - 1.0) as usize;
        &self.bins[at(1) * BINS + at(0)]
    }
}

impl Places {
    fn near_key(level: LevelIndex, c: ChunkCoord) -> (LevelIndex, i32, i32) {
        (level, c.0[0], c.0[2])
    }

    /// The places around a chunk, if they were worked out already.
    pub(crate) fn peek(&self, level: LevelIndex, c: ChunkCoord) -> Option<Arc<Near>> {
        self.near.peek(&Self::near_key(level, c))
    }

    /// The places around a box of voxels without holding up the caller:
    /// None for a whole chunk nobody looked at yet.
    pub(crate) fn around(&self, level: LevelIndex, b: VoxelBox) -> Option<Arc<Near>> {
        let c = ChunkCoord(b.min.div_euclid(IVec3::splat(CHUNK_VOXELS)).to_array());
        if b.size >= CHUNK_VOXELS {
            return self.peek(level, c);
        }
        Some(self.near(level, c))
    }

    /// The places around a chunk. May take tens of milliseconds the first
    /// time in a stretch of land (roads look for their way).
    pub(crate) fn near(&self, level: LevelIndex, c: ChunkCoord) -> Arc<Near> {
        self.near.get(Self::near_key(level, c), || {
            let size = chunk_size(level) as f32;
            let lo = [c.0[0] as f32 * size, c.0[2] as f32 * size];
            let n = self.gather(level, lo, size);
            if n.empty { self.nothing.clone() } else { Arc::new(n) }
        })
    }

    fn gather(&self, level: LevelIndex, corner: P2, size: f32) -> Near {
        let vs = voxel_size(level) as f32;
        // One column more than the chunk has, for slopes.
        let area = grow((corner, corner.map(|v| v + size)), vs * 2.0);
        let mut n = Near {
            empty: true,
            corner,
            bin: size / BINS as f32,
            bins: vec![Bin::default(); BINS * BINS],
            low: f32::MAX,
            high: f32::MIN,
            ..Default::default()
        };
        // Things thinner than a voxel do not show.
        let valley = self.spec.rivers.as_ref().map_or(0.0, |r| r.valley_m);
        if self.spec.rivers.as_ref().is_some_and(|r| r.width_m[1] > vs) {
            n.waters = self.waters(area);
        }
        let w = std::mem::take(&mut n.waters);
        for (k, (r, i)) in w.segments.iter().enumerate() {
            let (x, i) = (&w.reaches[*r as usize], *i as usize);
            let reach = grow(
                rect_of([x.points[i], x.points[i + 1]]),
                x.half[i + 1].max(x.half[i]) + valley + vs * 2.0,
            );
            n.reach(reach, |b| b.rivers.push(k as u32));
            n.low = n.low.min(x.level[i].min(x.level[i + 1]) - x.depth - 1.0);
            n.high = n.high.max(x.level[i].max(x.level[i + 1]) + 2.0);
        }
        for (k, l) in w.lakes.iter().enumerate() {
            n.reach(grow(self.lake_area(l), vs * 2.0), |b| b.lakes.push(k as u32));
            n.low = n.low.min(l.level - l.depth - 1.0);
            n.high = n.high.max(l.level + 2.0);
        }
        n.empty = w.segments.is_empty() && w.lakes.is_empty();
        n.waters = w;

        let widest = self
            .spec
            .sites
            .iter()
            .filter(|s| s.radius_m > vs)
            .map(|s| s.room())
            .fold(0.0, f32::max);
        if widest > 0.0 {
            // Dungeons reach out under the land around.
            let under = self.spec.sites.iter().filter_map(|s| s.dungeon.as_ref()).map(|d| d.reach());
            let under = if vs <= 0.25 { under.fold(0.0, f32::max) } else { 0.0 };
            for site in self.sites_in(grow(area, widest.max(under))) {
                let on = overlap(site.area(), area) && site.radius > vs;
                let deep = vs <= 0.25 && self.spec.sites[site.id.rule as usize].dungeon.is_some();
                if !on && !deep {
                    continue;
                }
                // Buildings far away are a few voxels: leave them out.
                let layout = if vs <= 2.0 { self.layout(&site) } else { Default::default() };
                let far = DVec3::splat(2.0 * vs as f64);
                let lo = DVec3::new(area.0[0] as f64, -1e9, area.0[1] as f64) - far;
                let hi = DVec3::new(area.1[0] as f64, 1e9, area.1[1] as f64) + far;
                let before = n.edits.len();
                n.edits.extend(layout.edits_in(lo, hi).cloned());
                n.empty &= n.edits.len() == before;
                if on {
                    let k = n.pads.len() as u32;
                    n.reach(grow(site.area(), vs * 2.0), |b| b.pads.push(k));
                    n.low = n.low.min(site.level - 1.0);
                    n.high = n.high.max(site.level + 1.0);
                    n.empty = false;
                    n.pads.push(Pad { site, layout });
                }
            }
        }

        if let Some(rule) = self.spec.roads.as_ref().filter(|r| r.width_m > vs) {
            for road in self.roads_in(area) {
                let k = n.roads.len() as u32;
                let mut used = false;
                for i in 0..road.points.len() - 1 {
                    let reach = grow(rect_of([road.points[i], road.points[i + 1]]), rule.width_m * 0.5 + RIM + vs * 2.0);
                    if !overlap(reach, area) {
                        continue;
                    }
                    used = true;
                    n.reach(reach, |b| b.roads.push((k, i as u32)));
                    n.low = n.low.min(road.level[i].min(road.level[i + 1]) - 1.0);
                    n.high = n.high.max(road.level[i].max(road.level[i + 1]) + 3.0);
                }
                if used {
                    n.roads.push(road);
                    n.empty = false;
                }
            }
        }
        n
    }

    /// One column, given its natural height.
    pub(crate) fn shape(&self, near: &Near, p: P2, natural: f32) -> Shaped {
        let mut out = Shaped::plain(natural);
        if near.empty {
            return out;
        }
        let bin = near.bin_at(p);
        if bin.is_empty() {
            return out;
        }
        let ragged = noise2(p[0] / 1.7, p[1] / 1.7, self.seed ^ 0x4a66);
        let mut wet: Option<Wet> = None;
        if !(bin.rivers.is_empty() && bin.lakes.is_empty()) {
            let (r, l) = (bin.rivers.iter().map(|i| *i as usize), bin.lakes.iter().map(|i| *i as usize));
            wet = self.wet_of(&near.waters, r, l, p);
            out.h = self.drained(wet, natural);
        }
        let off = wet.map_or(f32::MAX, |w| w.off);
        if let (Some(w), Some(rule)) = (wet, &self.spec.rivers) {
            if w.off <= 0.0 {
                out.water = w.level;
                out.liquid = rule.water.unwrap_or(id::WATER);
                out.top = rule.bed.unwrap_or(id::SAND);
                out.clear = true;
            } else {
                if w.off < rule.bank_width_m * (1.0 + 0.5 * ragged) {
                    out.top = rule.bank.unwrap_or(0);
                }
                out.clear = w.off < 1.5;
            }
        }
        // Level ground, but never into the water.
        let dry = smooth((off - 0.5) / 2.5);
        for k in &bin.pads {
            let Pad { site, layout } = &near.pads[*k as usize];
            let d = dist(p, site.at);
            let on = smooth(1.0 - (d - site.radius) / site.blend) * dry;
            if on <= 0.0 {
                continue;
            }
            out.h = lerp(out.h, site.level, on);
            let rule = &self.spec.sites[site.id.rule as usize];
            out.clear |= d < site.radius + 2.0;
            if d < site.radius + ragged {
                if let Some(m) = rule.ground {
                    out.top = m;
                }
                if let Some(m) = rule.path
                    && Layout::path_near(&layout.paths, p) < 0.6 + 0.2 * ragged
                {
                    out.top = m;
                }
            }
        }
        if let Some(rule) = &self.spec.roads
            && !bin.roads.is_empty()
        {
            self.pave(near, bin, rule, p, wet, ragged, &mut out);
        }
        for k in &bin.pads {
            let site = &near.pads[*k as usize].site;
            let rule = &self.spec.sites[site.id.rule as usize];
            if off > 0.5 && rule.square_m > 0.0 && dist(p, site.at) < rule.square_m + 0.3 * ragged {
                out.top = rule.square.unwrap_or(id::CONCRETE);
            }
        }
        out
    }

    /// The roads at a column: their banks and cuts, surface and bridges.
    #[allow(clippy::too_many_arguments)]
    fn pave(&self, near: &Near, bin: &Bin, rule: &super::Roads<u16>, p: P2, wet: Option<Wet>, ragged: f32, out: &mut Shaped) {
        let half = rule.width_m * 0.5;
        let off = wet.map_or(f32::MAX, |w| w.off);
        let on_water = off < ABUTMENT || self.sea.is_some_and(|s| out.h < s);
        // In a site the ground is level already, but for its river bank.
        let at_home = off >= 3.0
            && bin
                .pads
                .iter()
                .any(|k| dist(p, near.pads[*k as usize].site.at) < near.pads[*k as usize].site.radius);
        let (mut sum, mut all, mut most) = (0.0f32, 0.0f32, 0.0f32);
        let mut on: Option<(f32, f32, f32)> = None;
        // The nearest part of each road.
        let mut k = 0;
        while k < bin.roads.len() {
            let r = bin.roads[k].0;
            let road = &near.roads[r as usize];
            let mut best = (f32::MAX, 0.0, 0.0);
            while k < bin.roads.len() && bin.roads[k].0 == r {
                let i = bin.roads[k].1 as usize;
                let (d, t) = to_segment(p, road.points[i], road.points[i + 1]);
                if d < best.0 {
                    best = (d, lerp(road.level[i], road.level[i + 1], t), i as f32 + t);
                }
                k += 1;
            }
            let (d, h, i) = best;
            let h = if self.whole { (h + 0.5).floor() } else { h };
            let gap = road.length / (road.points.len() - 1) as f32;
            if d <= half && on.is_none_or(|o| d < o.0) {
                on = Some((d, h, i * gap));
            }
            let rim = (2.0 + 1.5 * (h - out.h).abs()).min(RIM);
            let w = smooth(1.0 - (d - half - 0.4) / rim);
            if w > 0.0 {
                let g = w / (d * d + 0.5);
                sum += g * h;
                all += g;
                most = most.max(w);
            }
            out.clear |= d < half + 2.5;
        }
        if all > 0.0 && !on_water && !at_home {
            out.h = lerp(out.h, sum / all, most);
        }
        let Some((d, deck, along)) = on else { return };
        if !on_water {
            if d < half - 0.2 + 0.4 * ragged {
                out.top = rule.material.unwrap_or(id::DIRT);
            }
            return;
        }
        // A bridge: its deck, rails at the sides, and piers.
        let wood = rule.bridge.unwrap_or(id::BARK);
        let thick = if self.whole { 1.0 } else { 0.25 };
        out.slabs[0] = Slab {
            lo: deck - thick,
            hi: deck,
            material: wood,
        };
        let every = |n: f32, wide: f32| (along / n - (along / n).floor()) * n < wide;
        if d > half - 0.5 && every(6.0, 0.5) {
            out.slabs[1] = Slab {
                lo: out.h - 0.5,
                hi: deck - thick,
                material: wood,
            };
        }
        if rule.rails && !self.whole && d > half - 0.15 {
            let post = every(2.0, 0.15);
            out.slabs[2] = Slab {
                lo: if post { deck } else { deck + 0.8 },
                hi: deck + 0.95,
                material: wood,
            };
        }
    }

    /// The land at a point, places and all.
    pub fn column(&self, p: P2, natural: f32) -> Shaped {
        // 64 m chunks with 25 cm voxels: everything shows at that size.
        const LEVEL: LevelIndex = 2;
        let c = p.map(|v| (v / 64.0).floor() as i32);
        let near = self.near(LEVEL, ChunkCoord([c[0], 0, c[1]]));
        self.shape(&near, p, natural)
    }
}
