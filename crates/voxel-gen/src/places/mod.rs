//! Places in endless worlds: rivers and lakes, sites (villages, camps,
//! dungeons) and roads between them, worked out from the seed and the rules
//! of a [`PlacesSpec`] wherever someone looks.
//!
//! Nothing is stored in the world. Every part is a pure function of the
//! seed, the rules and the natural ground around it, and looks only a
//! bounded distance away, so any chunk can be made on its own and two
//! computers agree. What is worked out is remembered (see [`Cache`]).
//!
//! Each step may ask the ones before it, never the ones after:
//! 1. natural ground ([`Layered`] without places),
//! 2. rivers and lakes (rivers.rs),
//! 3. sites, kind by kind (sites.rs),
//! 4. roads (roads.rs),
//! 5. what stands in a site (layout.rs, dungeon.rs),
//! 6. all of it for one chunk (near.rs).
//!
//! Bit-exact on every machine: see `layered`.

mod dungeon;
mod layout;
mod near;
mod rivers;
mod roads;
mod route;
mod sites;
mod spec;

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::{Arc, Mutex};

use voxel_core::LevelIndex;
use voxel_core::hash::hash_u32;

use crate::edits::VoxelModel;
use crate::layered::Layered;
use crate::noise::rand01;

pub use dungeon::Room;
pub use layout::{Layout, Placed};
pub use near::{Near, Shaped, Slab};
pub use rivers::{Lake, Reach};
pub use roads::{Bridge, Road};
pub use sites::{Site, SiteId};
pub use spec::*;

pub(crate) type P2 = [f32; 2];
/// A box on the map: low corner, high corner.
pub type Rect = (P2, P2);

pub(crate) fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn along(a: P2, d: P2, t: f32) -> P2 {
    [a[0] + d[0] * t, a[1] + d[1] * t]
}

pub(crate) fn dot(a: P2, b: P2) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

pub(crate) fn dist(a: P2, b: P2) -> f32 {
    let d = sub(a, b);
    dot(d, d).sqrt()
}

pub(crate) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 0 at 0 and below, 1 at 1 and above, smooth between.
pub(crate) fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Unit vector for a turn of 0 to 1, without trigonometry.
pub(crate) fn dir(turn: f32) -> P2 {
    let t = (turn - turn.floor()) * 4.0;
    let f = (t - t.floor()) * 2.0 - 1.0;
    let v = match t as i32 {
        0 => [1.0, f],
        1 => [-f, 1.0],
        2 => [-1.0, -f],
        _ => [f, -1.0],
    };
    let n = dot(v, v).sqrt();
    [v[0] / n, v[1] / n]
}

/// Distance from `p` to the segment and how far along it (0 to 1).
pub(crate) fn to_segment(p: P2, a: P2, b: P2) -> (f32, f32) {
    let ab = sub(b, a);
    let len2 = dot(ab, ab);
    let t = if len2 > 0.0 {
        (dot(sub(p, a), ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (dist(p, along(a, ab, t)), t)
}

pub(crate) fn grow(r: Rect, by: f32) -> Rect {
    ([r.0[0] - by, r.0[1] - by], [r.1[0] + by, r.1[1] + by])
}

pub(crate) fn overlap(a: Rect, b: Rect) -> bool {
    a.0[0] <= b.1[0] && a.1[0] >= b.0[0] && a.0[1] <= b.1[1] && a.1[1] >= b.0[1]
}

pub(crate) fn rect_of(points: impl IntoIterator<Item = P2>) -> Rect {
    points.into_iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| {
        ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])])
    })
}

/// Numbers that look random and are the same every time.
#[derive(Clone)]
pub(crate) struct Rng(u32);

impl Rng {
    pub fn new(seed: u32, parts: &[i32]) -> Self {
        let mix = |h: u32, v: &i32| hash_u32(h.wrapping_mul(0x9e37_79b9) ^ *v as u32);
        Self(parts.iter().fold(hash_u32(seed ^ 0x51f1_5e1d), mix))
    }

    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9);
        hash_u32(self.0)
    }

    /// 0 to 1, never 1.
    pub fn unit(&mut self) -> f32 {
        rand01(self.next())
    }

    pub fn between(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }

    pub fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f32) as usize).min(n.saturating_sub(1))
    }

    pub fn count(&mut self, [lo, hi]: [u32; 2]) -> u32 {
        lo + self.below((hi.saturating_sub(lo) + 1) as usize) as u32
    }
}

/// Things worked out once and remembered. Forgets everything when full:
/// what is needed again is worked out again, and is the same.
pub(crate) struct Cache<K, V> {
    kept: Mutex<HashMap<K, V>>,
    most: usize,
}

impl<K: Hash + Eq + Clone, V: Clone> Cache<K, V> {
    fn new(most: usize) -> Self {
        Self {
            kept: Mutex::new(HashMap::new()),
            most,
        }
    }

    pub fn peek(&self, k: &K) -> Option<V> {
        self.kept.lock().unwrap().get(k).cloned()
    }

    pub fn get(&self, k: K, make: impl FnOnce() -> V) -> V {
        if let Some(v) = self.peek(&k) {
            return v;
        }
        // Made outside the lock: it may ask this cache for others.
        let v = make();
        let mut kept = self.kept.lock().unwrap();
        if kept.len() >= self.most {
            kept.clear();
        }
        kept.insert(k, v.clone());
        v
    }
}

/// The voxels of prefabs that a generator's rules name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Models(pub BTreeMap<String, Arc<VoxelModel>>);

/// Places already set up for a spec, by seed. Copies of the spec share
/// them, so a second source of the same world (loose pieces, breaking)
/// does not work the roads out again.
#[derive(Clone, Default)]
pub struct Shared(Arc<Mutex<BySeed>>);

type BySeed = Vec<(u32, Arc<Places>)>;

impl Shared {
    pub(crate) fn get(&self, seed: u32, make: impl FnOnce() -> Places) -> Arc<Places> {
        let mut made = self.0.lock().unwrap();
        if let Some((_, p)) = made.iter().find(|(s, _)| *s == seed) {
            return p.clone();
        }
        let p = Arc::new(make());
        if made.len() >= 4 {
            made.remove(0);
        }
        made.push((seed, p.clone()));
        p
    }
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Shared")
    }
}

/// What was worked out says nothing about the rules.
impl PartialEq for Shared {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Level whose detail plans use: features under 2 m do not matter to them.
const PLAN: LevelIndex = 4;
/// Side of the squares whose river parts are kept together, metres.
const TILE: f32 = 64.0;

type Cell = [i32; 2];

/// The places of one world.
pub struct Places {
    pub spec: PlacesSpec<u16>,
    models: Models,
    /// The ground as it would be without places.
    land: Layered,
    seed: u32,
    /// A world of whole 1 m blocks: heights are whole metres.
    pub(crate) whole: bool,
    /// Ground below this is under the sea.
    pub sea: Option<f32>,
    nodes: Cache<Cell, rivers::Node>,
    flows: Cache<Cell, u32>,
    reaches: Cache<Cell, Option<Arc<Reach>>>,
    lakes: Cache<Cell, Option<Arc<Lake>>>,
    tiles: Cache<Cell, Arc<rivers::Waters>>,
    sites: Cache<SiteId, Option<Arc<Site>>>,
    links: Cache<SiteId, Arc<Vec<Arc<Site>>>>,
    roads: Cache<(SiteId, SiteId), Arc<Road>>,
    layouts: Cache<SiteId, Arc<Layout>>,
    near: Cache<(LevelIndex, i32, i32), Arc<Near>>,
    nothing: Arc<Near>,
}

impl std::fmt::Debug for Places {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Places").field("seed", &self.seed).finish_non_exhaustive()
    }
}

impl Places {
    /// `land` is the natural ground. `spec` must have passed its check and
    /// `models` hold every prefab it names.
    pub(crate) fn new(spec: PlacesSpec<u16>, models: Models, land: Layered, seed: u32, whole: bool, sea: Option<f32>) -> Self {
        Self {
            spec,
            models,
            land,
            seed: seed ^ 0x91ac_e500,
            whole,
            sea,
            nodes: Cache::new(1 << 16),
            flows: Cache::new(1 << 16),
            reaches: Cache::new(1 << 14),
            lakes: Cache::new(1 << 14),
            tiles: Cache::new(1 << 15),
            sites: Cache::new(1 << 16),
            links: Cache::new(1 << 14),
            roads: Cache::new(1 << 13),
            layouts: Cache::new(1 << 12),
            near: Cache::new(1 << 14),
            nothing: Arc::new(Near::nothing()),
        }
    }

    /// The ground without places, up close and as plans see it.
    pub fn natural(&self, p: P2) -> f32 {
        self.land.height_at(p[0], p[1])
    }

    fn rough(&self, p: P2) -> f32 {
        self.land.ground(p[0], p[1], PLAN).0
    }

    /// A height as this world can show it.
    fn settle(&self, h: f32) -> f32 {
        let vs = if self.whole { 1.0 } else { 0.0625 };
        (h / vs + 0.5).floor() * vs
    }

    pub fn biome_at(&self, p: P2) -> &str {
        self.land.biome_at(p[0], p[1])
    }

    /// Where a new player starts: on the square of the first fixed site.
    pub(crate) fn start(&self) -> Option<[f32; 3]> {
        let (rule, at) = self.spec.sites.iter().enumerate().find_map(|(i, s)| Some((i, *s.at.first()?)))?;
        let cell = self.spec.sites[rule].cell(at);
        let site = self.site(SiteId { rule: rule as u8, cell })?;
        let open = self.layout(&site).open_spot(&site);
        Some([open[0], site.level, open[1]])
    }
}

#[cfg(test)]
mod tests;
