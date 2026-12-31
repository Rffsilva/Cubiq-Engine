//! Navigation: where a character can stand, paths between places, and
//! characters that walk them.
//!
//! The ground is seen as a grid of [`NavParams::cell`]-sized squares. A
//! square is *standable* at a height when the voxel under the middle of it
//! is solid and a character-sized box fits on top. A* searches from square
//! to square (eight directions): up a step without jumping, up a ledge by
//! jumping, down any drop up to [`NavParams::max_drop`], and across gaps
//! by a running jump ([`NavParams::leap_speed`]). Nothing is built
//! in advance, so paths always follow the world as it is now, edits
//! included; the price is that a search costs time in proportion to the
//! area it explores ([`NavParams::max_nodes`] caps it).

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::collide::{Aabb, SKIN, VoxelWorld, overlaps_solid};
use crate::controller::{CharacterParams, CharacterState, Input};
use crate::entity::EntityId;

/// How a path search sees a character.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct NavParams {
    /// Grid square, metres. Smaller finds narrower gaps but costs more.
    pub cell: f64,
    /// Half the width of the box that must fit, metres (a little under the
    /// character's own, so corridors as wide as the character count).
    pub half_width: f64,
    /// Height that must be free above the feet, metres.
    pub height: f64,
    /// Highest ledge walked up without jumping, metres.
    pub step_up: f64,
    /// Highest ledge reached by jumping, metres (0: never jump).
    pub jump_up: f64,
    /// Deepest drop walked off, metres.
    pub max_drop: f64,
    /// Most squares a search may look at before giving up.
    pub max_nodes: usize,
    /// Speed over the ground in a running jump across a gap, m/s (0:
    /// never jump gaps). Gaps a little shorter than this speed carries a
    /// character while it is in the air are jumped.
    pub leap_speed: f64,
    /// Upward speed at take-off, m/s (as the character's).
    pub jump_speed: f64,
    /// Gravity, m/s^2 (as the character's).
    pub gravity: f64,
    /// No floor lower than this height counts (metres): below it the game
    /// kills or resets characters (a kill zone under a course).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lowest: Option<f64>,
}

impl Default for NavParams {
    fn default() -> Self {
        Self::for_character(&CharacterParams::default())
    }
}

impl NavParams {
    /// These settings (grid, drops, node limit, kill zone) for a body of
    /// another size and moves: its width, height, step, jump and run.
    pub fn with_body(&self, c: &CharacterParams) -> Self {
        let b = Self::for_character(c);
        Self {
            half_width: b.half_width,
            height: b.height,
            step_up: b.step_up,
            // A game (or call) that turned jumping off keeps it off.
            jump_up: if self.jump_up > 0.0 { b.jump_up } else { 0.0 },
            leap_speed: if self.leap_speed > 0.0 { b.leap_speed } else { 0.0 },
            jump_speed: b.jump_speed,
            gravity: b.gravity,
            ..*self
        }
    }

    /// Settings that match a character's size and moves.
    pub fn for_character(c: &CharacterParams) -> Self {
        // Highest jump: v^2 / 2g, less a margin.
        let jump = c.jump_speed * c.jump_speed / (2.0 * c.gravity) - 0.1;
        Self {
            cell: 0.5,
            half_width: (c.half_width - 0.02).max(0.05),
            height: c.height,
            step_up: c.step_up,
            jump_up: jump.max(0.0),
            max_drop: 3.0,
            max_nodes: 6000,
            leap_speed: c.run_speed * 0.8,
            jump_speed: c.jump_speed,
            gravity: c.gravity,
            lowest: None,
        }
    }

    /// Longest jump across a gap, from the middle of the square jumped
    /// from to the middle of the square landed on, when the landing is
    /// `rise` metres higher (negative: lower). None if it is too high.
    pub fn leap_reach(&self, rise: f64) -> Option<f64> {
        if self.leap_speed <= 0.0 || self.gravity <= 0.0 || rise > self.jump_up {
            return None;
        }
        // Time in the air until the feet come down to the landing:
        // jump_speed * t - g t^2 / 2 = rise.
        let (v, g) = (self.jump_speed, self.gravity);
        let disc = v * v - 2.0 * g * rise;
        if disc < 0.0 {
            return None;
        }
        let t = (v + disc.sqrt()) / g;
        // Less a margin for where the jump really starts (up to half a
        // metre before or after the middle of the square).
        Some((self.leap_speed * t - 0.6).max(0.0))
    }
}

/// One corner of a path.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Waypoint {
    /// Where the feet go, metres.
    pub pos: [f64; 3],
    /// Reaching it from the previous point needs a jump.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub jump: bool,
    /// Reaching it means a running jump across a gap from the previous
    /// point (which is at the edge): run, and jump when there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub leap: bool,
}

/// The answer of a path search.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NavPath {
    /// From the start (first) to the goal or the nearest reachable place
    /// to it (last).
    pub points: Vec<Waypoint>,
    /// Metres along the points.
    pub length: f64,
    /// True if it reaches the goal; false if it ends as close as the
    /// search could get.
    pub complete: bool,
    /// Squares looked at (cost of the search).
    pub explored: usize,
}

/// Why no path came back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NavError {
    /// Nowhere to stand near the start.
    NoStart,
    /// Nowhere to stand near the goal.
    NoGoal,
}

impl std::fmt::Display for NavError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NavError::NoStart => write!(f, "there is nowhere to stand near the start"),
            NavError::NoGoal => write!(f, "there is nowhere to stand near the goal"),
        }
    }
}

/// Bumps up to this high under a character are stepped over, so they do
/// not stop it standing (metres; at most half the step height).
pub const KNEE: f64 = 0.25;

/// A search that came this near the goal (metres), in sight of it, stops
/// after looking at [`SETTLE_NODES`] more squares without coming nearer;
/// out of sight of it, after ten times as many.
pub const SETTLE_NEAR: f64 = 1.0;
/// See [`SETTLE_NEAR`].
pub const SETTLE_NODES: usize = 400;

/// How far sideways of a goal a character may stop when it does not fit at
/// the goal itself, metres.
pub const BESIDE: f64 = 1.5;

/// Deepest water walkers wade through, metres.
pub const WADE: f64 = 0.7;

/// True if a character of these settings fits standing with its feet at
/// `feet`: the box from knee height to the top of the head is free.
pub fn fits(w: &mut dyn VoxelWorld, p: &NavParams, feet: DVec3) -> bool {
    // Not where the water is deeper than wading: walkers keep out of
    // ponds and rivers (their bed is a floor only where it is shallow).
    let vs = w.voxel_size();
    if w.liquid(((feet + DVec3::new(0.0, WADE, 0.0)) / vs).floor().as_ivec3()) {
        return false;
    }
    let knee = KNEE.min(p.step_up * 0.5);
    let b = Aabb::standing(feet + DVec3::new(0.0, knee + SKIN, 0.0), p.half_width, p.height - knee - 2.0 * SKIN);
    !overlaps_solid(w, &b)
}

/// Floors (voxel rows the feet could rest on) under a box of half width
/// `hw` centred on `x, z`, between rows `lo` and `hi`, nearest to `near`
/// first. Columns at the middle, edges and corners of the box are looked
/// at, so a box can stand at the edge of a ledge.
fn floors(w: &mut dyn VoxelWorld, x: f64, z: f64, hw: f64, lo: i32, hi: i32, near: i32) -> Vec<i32> {
    let vs = w.voxel_size();
    let mut out = Vec::new();
    let e = hw - 1e-6;
    for (ox, oz) in [
        (0.0, 0.0),
        (-e, 0.0),
        (e, 0.0),
        (0.0, -e),
        (0.0, e),
        (-e, -e),
        (e, -e),
        (-e, e),
        (e, e),
    ] {
        let vx = ((x + ox) / vs).floor() as i32;
        let vz = ((z + oz) / vs).floor() as i32;
        // Rows with nothing in them, eight at a time.
        let mut hi = hi;
        while hi - 8 > lo && !w.any_solid(IVec3::new(vx, hi - 8, vz), IVec3::new(vx + 1, hi + 1, vz + 1)) {
            hi -= 8;
        }
        let mut above = w.solid(IVec3::new(vx, hi, vz));
        let mut y = hi;
        while y > lo {
            let below = w.solid(IVec3::new(vx, y - 1, vz));
            if below && !above && !out.contains(&y) {
                out.push(y);
            }
            above = below;
            y -= 1;
        }
    }
    out.sort_by_key(|f| ((f - near).abs(), -f));
    out
}

/// Where a character could stand near `p`: within `up` metres above and
/// `down` below, the nearest floor that fits. Returns the feet position.
pub fn floor_near(w: &mut dyn VoxelWorld, p: &NavParams, at: DVec3, up: f64, down: f64) -> Option<DVec3> {
    let vs = w.voxel_size();
    let y0 = (at.y / vs).round() as i32;
    let hi = ((at.y + up) / vs).ceil() as i32;
    let lo = ((at.y - down) / vs).floor() as i32;
    for f in floors(w, at.x, at.z, p.half_width, lo, hi, y0) {
        let feet = DVec3::new(at.x, f as f64 * vs, at.z);
        if fits(w, p, feet) {
            return Some(feet);
        }
    }
    None
}

/// [`floor_near`], or else the nearest floor within [`BESIDE`] sideways:
/// things stand against walls, on narrow plinths and beside furniture,
/// where a character has to stop next to them. Spots with a clear line to
/// `at` go first, so a thing by a wall is not reached from behind it.
pub fn floor_beside(w: &mut dyn VoxelWorld, p: &NavParams, at: DVec3, up: f64, down: f64) -> Option<DVec3> {
    if let Some(f) = floor_near(w, p, at, up, down) {
        return Some(f);
    }
    let step = p.cell.max(0.1);
    let n = (BESIDE / step).floor() as i32;
    let mut spots: Vec<(i32, i32)> = (-n..=n).flat_map(|x| (-n..=n).map(move |z| (x, z))).collect();
    spots.retain(|(x, z)| x * x + z * z <= n * n && (*x, *z) != (0, 0));
    spots.sort_by_key(|(x, z)| (x * x + z * z, *x, *z));
    let mut hidden = None;
    for (x, z) in spots {
        // The middle of a search cell, where a path can end.
        let mid = |v: f64| ((v / step).floor() + 0.5) * step;
        let q = DVec3::new(mid(at.x + x as f64 * step), at.y, mid(at.z + z as f64 * step));
        let Some(f) = floor_near(w, p, q, up, down) else { continue };
        let eye = DVec3::new(0.0, 1.0, 0.0);
        if line_of_sight(w, f + eye, at + eye) {
            return Some(f);
        }
        hidden = hidden.or(Some(f));
    }
    hidden
}

/// True if the middle of a character standing at `feet` is over ground
/// (within a step below its feet, so slopes and stairs count), not over a
/// drop with only the edge of its box on the rim of a ledge, where it
/// slides off easily.
pub fn over_ground(w: &mut dyn VoxelWorld, p: &NavParams, feet: DVec3) -> bool {
    let vs = w.voxel_size();
    let row = (feet.y / vs).round() as i32 - 1;
    let depth = (p.step_up / vs).ceil() as i32;
    let (x, z) = ((feet.x / vs).floor() as i32, (feet.z / vs).floor() as i32);
    (0..=depth).any(|d| w.solid(IVec3::new(x, row - d, z)))
}

/// True if nothing one cannot see through lies on the straight line from
/// `a` to `b`: solid voxels hide, glass and water do not.
pub fn line_of_sight(w: &mut dyn VoxelWorld, a: DVec3, b: DVec3) -> bool {
    open_line(w, a, b, true)
}

/// True if nothing solid at all, glass included, lies on the straight line
/// from `a` to `b` (blasts, blows).
pub fn line_is_open(w: &mut dyn VoxelWorld, a: DVec3, b: DVec3) -> bool {
    open_line(w, a, b, false)
}

fn open_line(w: &mut dyn VoxelWorld, a: DVec3, b: DVec3, eyes: bool) -> bool {
    let blocks = |w: &mut dyn VoxelWorld, v: IVec3| w.solid(v) && !(eyes && w.see_through(v));
    let vs = w.voxel_size();
    let d = b - a;
    let len = d.length();
    if len < 1e-9 {
        return !blocks(w, (a / vs).floor().as_ivec3());
    }
    // Amanatides-Woo voxel walk.
    let dir = d / len;
    let mut v = (a / vs).floor().as_ivec3();
    let end = (b / vs).floor().as_ivec3();
    let step = IVec3::new(sign(dir.x), sign(dir.y), sign(dir.z));
    let next = |c: i32, s: i32| if s > 0 { (c + 1) as f64 * vs } else { c as f64 * vs };
    let t_of = |o: f64, dd: f64, b: f64| if dd.abs() < 1e-12 { f64::INFINITY } else { (b - o) / dd };
    let mut t_max = DVec3::new(
        t_of(a.x, dir.x, next(v.x, step.x)),
        t_of(a.y, dir.y, next(v.y, step.y)),
        t_of(a.z, dir.z, next(v.z, step.z)),
    );
    let delta = DVec3::new(
        if dir.x == 0.0 { f64::INFINITY } else { vs / dir.x.abs() },
        if dir.y == 0.0 { f64::INFINITY } else { vs / dir.y.abs() },
        if dir.z == 0.0 { f64::INFINITY } else { vs / dir.z.abs() },
    );
    let limit = 4 * ((len / vs) as usize + 3);
    for _ in 0..limit {
        if blocks(w, v) {
            return false;
        }
        if v == end {
            return true;
        }
        let axis = if t_max.x < t_max.y {
            if t_max.x < t_max.z { 0 } else { 2 }
        } else if t_max.y < t_max.z {
            1
        } else {
            2
        };
        if t_max[axis] > len {
            return true;
        }
        v[axis] += step[axis];
        t_max[axis] += delta[axis];
    }
    true
}

fn sign(x: f64) -> i32 {
    if x > 0.0 {
        1
    } else if x < 0.0 {
        -1
    } else {
        0
    }
}

/// How much more than the straight-line estimate A* trusts it (1 is
/// exact shortest paths; more is faster with slightly longer paths).
pub const HEURISTIC_WEIGHT: f64 = 1.3;

/// A square of the grid at a floor row.
type Key = (i32, i32, i32);

/// A quick hash for grid squares: a search asks its maps dozens of times
/// per square, and nobody outside picks the keys.
#[derive(Clone, Copy, Default)]
struct SquareHasher(u64);

impl std::hash::Hasher for SquareHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_i32(*b as i32);
        }
    }
    fn write_i32(&mut self, v: i32) {
        self.0 = (self.0.rotate_left(5) ^ v as u32 as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type SquareMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<SquareHasher>>;

#[derive(Clone, Copy, Debug)]
struct Open {
    f: f64,
    g: f64,
    node: usize,
}

impl PartialEq for Open {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        // Smallest f first; ties: largest g (deeper), then oldest node.
        o.f.total_cmp(&self.f).then(self.g.total_cmp(&o.g)).then(o.node.cmp(&self.node))
    }
}

/// The search over squares.
struct Grid<'w> {
    w: &'w mut dyn VoxelWorld,
    p: NavParams,
    vs: f64,
    /// Floor reached in a square coming from a floor row: (ix, iz, from).
    reach: SquareMap<Key, Option<i32>>,
    /// Floors found in a square's columns: rows looked at (lo, hi) and
    /// the floors among them.
    cols: SquareMap<(i32, i32), (i32, i32, Vec<i32>)>,
    /// Whether a character fits on a square at a floor row.
    fit: SquareMap<Key, bool>,
    /// Whether the middle of a square at a floor row is over nothing.
    edge: SquareMap<Key, bool>,
}

impl Grid<'_> {
    fn centre(&self, ix: i32, iz: i32) -> (f64, f64) {
        ((ix as f64 + 0.5) * self.p.cell, (iz as f64 + 0.5) * self.p.cell)
    }

    fn rows(&self, m: f64) -> i32 {
        (m / self.vs).floor() as i32
    }

    /// The floor of square (ix, iz) that a character on row `from` can
    /// get to, if any.
    fn floor(&mut self, ix: i32, iz: i32, from: i32) -> Option<i32> {
        if let Some(r) = self.reach.get(&(ix, iz, from)) {
            return *r;
        }
        let (x, z) = self.centre(ix, iz);
        let up = self.rows(self.p.step_up.max(self.p.jump_up));
        let down = self.rows(self.p.max_drop);
        let (lo, hi) = (from - down - 1, from + up + 1);
        let covered = self.cols.get(&(ix, iz)).is_some_and(|c| c.0 <= lo && c.1 >= hi);
        if !covered {
            // Whole bricks (8 rows): on a slope the next square asks for
            // the same column a few rows higher or lower, and would have
            // to look at all of it again.
            let (lo2, hi2) = match self.cols.get(&(ix, iz)) {
                Some(c) => (c.0.min(lo), c.1.max(hi)),
                None => (lo, hi),
            };
            let (lo2, hi2) = (lo2 & !7, hi2 | 7);
            let f = floors(self.w, x, z, self.p.half_width, lo2, hi2, from);
            self.cols.insert((ix, iz), (lo2, hi2, f));
        }
        let min = self.p.lowest.map_or(i32::MIN, |m| (m / self.vs).ceil() as i32);
        let mut cands: Vec<i32> = self.cols[&(ix, iz)]
            .2
            .iter()
            .copied()
            .filter(|f| *f > lo && *f < hi && *f >= min)
            .collect();
        cands.sort_by_key(|f| ((f - from).abs(), -f));
        let mut found = None;
        for f in cands {
            let ok = match self.fit.get(&(ix, iz, f)) {
                Some(&ok) => ok,
                None => {
                    let ok = fits(self.w, &self.p, DVec3::new(x, f as f64 * self.vs, z));
                    self.fit.insert((ix, iz, f), ok);
                    ok
                }
            };
            if ok && self.falls_free(x, z, from, f) {
                found = Some(f);
                break;
            }
        }
        self.reach.insert((ix, iz, from), found);
        found
    }

    /// Whether a character that walks off row `from` falls to floor `to`
    /// at (x, z) with nothing between: a lower floor under a slab, or on
    /// the far side of a wall's foot, cannot be reached that way.
    fn falls_free(&mut self, x: f64, z: f64, from: i32, to: i32) -> bool {
        let drop = (from - to) as f64 * self.vs;
        if drop <= self.p.step_up + 1e-9 {
            return true;
        }
        let knee = KNEE.min(self.p.step_up * 0.5);
        let feet = DVec3::new(x, to as f64 * self.vs + knee + SKIN, z);
        let b = Aabb::standing(feet, self.p.half_width, drop + self.p.height - knee - 2.0 * SKIN);
        !overlaps_solid(self.w, &b)
    }

    /// Whether a character fits on square (ix, iz) with its feet at row
    /// `f` (cached).
    fn fits_at(&mut self, ix: i32, iz: i32, f: i32) -> bool {
        if let Some(&ok) = self.fit.get(&(ix, iz, f)) {
            return ok;
        }
        let (x, z) = self.centre(ix, iz);
        let ok = fits(self.w, &self.p, DVec3::new(x, f as f64 * self.vs, z));
        self.fit.insert((ix, iz, f), ok);
        ok
    }

    /// A running jump from square `k` in direction (dx, dz) across a gap:
    /// the square landed on, if there is a gap there and a floor in reach
    /// beyond it with room to fly over the gap.
    fn leap(&mut self, k: Key, dx: i32, dz: i32) -> Option<Key> {
        let reach = self.p.leap_reach(-self.p.max_drop)?;
        let step = self.p.cell * if dx != 0 && dz != 0 { std::f64::consts::SQRT_2 } else { 1.0 };
        let most = (reach / step).floor() as i32;
        if most < 2 {
            return None;
        }
        // A gap: the next square has no floor near this one's height, or
        // only its rim (a character there stands on the edge of its box).
        let next = (k.0 + dx, k.1 + dz);
        if let Some(f) = self.floor(next.0, next.1, k.2)
            && (f - k.2) as f64 * self.vs >= -self.p.step_up
            && !self.on_edge((next.0, next.1, f))
        {
            return None;
        }
        for n in 2..=most {
            let (ix, iz) = (k.0 + dx * n, k.1 + dz * n);
            let Some(f) = self.floor(ix, iz, k.2) else {
                continue;
            };
            let rise = (f - k.2) as f64 * self.vs;
            if rise < -self.p.step_up {
                // Still down in the gap.
                continue;
            }
            let ok = self.p.leap_reach(rise).is_some_and(|r| n as f64 * step <= r + 1e-9);
            if !ok {
                return None;
            }
            // Land with the middle of the character over ground, not on
            // the very edge.
            if self.on_edge((ix, iz, f)) {
                continue;
            }
            // Room to fly: the character fits over every square of the
            // gap at the higher of the two heights.
            let top = f.max(k.2);
            for i in 1..n {
                if !self.fits_at(k.0 + dx * i, k.1 + dz * i, top) {
                    return None;
                }
            }
            return Some((ix, iz, f));
        }
        None
    }

    /// Walking off a ledge whose rim lies in the next square (nobody can
    /// stand there): the square beyond it that the character falls to.
    fn over_the_rim(&mut self, k: Key, dx: i32, dz: i32) -> Option<Key> {
        let rim = (k.0 + dx, k.1 + dz);
        let f = self.floor(rim.0, rim.1, k.2)?;
        if (f - k.2).abs() > 1 || !self.on_edge((rim.0, rim.1, f)) || !self.fits_at(rim.0, rim.1, k.2) {
            return None;
        }
        let to = (rim.0 + dx, rim.1 + dz);
        let f = self.floor(to.0, to.1, k.2)?;
        let falls = (k.2 - f) as f64 * self.vs > self.p.step_up;
        (falls && !self.on_edge((to.0, to.1, f))).then_some((to.0, to.1, f))
    }

    /// True if the middle of square `k` is not over solid ground: the
    /// character stands there on the edge of its box only, and slides off
    /// easily.
    fn on_edge(&mut self, k: Key) -> bool {
        if let Some(&edge) = self.edge.get(&k) {
            return edge;
        }
        let feet = self.feet(k);
        let edge = !over_ground(self.w, &self.p, feet);
        self.edge.insert(k, edge);
        edge
    }

    /// True if there is ground under the middle half of a character
    /// halfway between squares `a` and `b`, at a height between theirs
    /// (or a step under the lower).
    fn ground_between(&mut self, a: Key, b: Key) -> bool {
        let m = (self.feet(a) + self.feet(b)) * 0.5;
        let lo = a.2.min(b.2) - self.rows(self.p.step_up) - 1;
        let hi = a.2.max(b.2) + 1;
        !floors(self.w, m.x, m.z, self.p.half_width * 0.5, lo, hi, a.2).is_empty()
    }

    fn feet(&self, k: Key) -> DVec3 {
        let (x, z) = self.centre(k.0, k.1);
        DVec3::new(x, k.2 as f64 * self.vs, z)
    }

    fn needs_jump(&self, from: i32, to: i32) -> bool {
        (to - from) as f64 * self.vs > self.p.step_up + 1e-9
    }

    /// True if a character can walk (no jump) straight from `a` to `b`,
    /// checked every half a square.
    fn straight(&mut self, a: DVec3, b: DVec3) -> bool {
        let d = DVec3::new(b.x - a.x, 0.0, b.z - a.z);
        let len = d.length();
        let n = (len / (self.p.cell * 0.75)).ceil().max(1.0) as usize;
        let mut y = a.y;
        for i in 1..=n {
            let t = i as f64 / n as f64;
            let at = DVec3::new(a.x + d.x * t, y, a.z + d.z * t);
            let Some(f) = floor_near(self.w, &self.p, at, self.p.step_up, self.p.step_up) else {
                return false;
            };
            // The middle of the character must be over ground all the way:
            // a line that grazes corners or runs along a rim with only the
            // edge of the box over ground walks it off into a gap.
            if !over_ground(self.w, &self.p, f) {
                return false;
            }
            y = f.y;
        }
        (y - b.y).abs() <= self.p.step_up
    }
}

/// A box of the world that searches treat apart (`game.nav_area`): a
/// road that costs less to walk, a building site nobody walks through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavArea {
    pub min: DVec3,
    pub max: DVec3,
    /// What a metre walked in it costs, against 1 outside (0.5: walking
    /// twice as far on it is as good).
    pub cost: f64,
    /// Nobody walks in it.
    pub closed: bool,
}

impl NavArea {
    fn holds(&self, p: DVec3) -> bool {
        p.cmpge(self.min).all() && p.cmple(self.max).all()
    }
}

/// What a metre costs at feet position `p`; None: closed. Where areas
/// overlap the cheapest counts, and closed wins.
fn cost_at(areas: &[NavArea], p: DVec3) -> Option<f64> {
    let mut cost: Option<f64> = None;
    for a in areas.iter().filter(|a| a.holds(p)) {
        if a.closed {
            return None;
        }
        cost = Some(cost.map_or(a.cost, |c| c.min(a.cost)));
    }
    Some(cost.unwrap_or(1.0))
}

/// Find a path for a character from `from` to `to` (both feet positions,
/// roughly: each is moved to the nearest floor within a few metres).
pub fn find_path(w: &mut dyn VoxelWorld, p: &NavParams, from: DVec3, to: DVec3) -> Result<NavPath, NavError> {
    find_path_in(w, p, &[], from, to)
}

/// [`find_path`] with areas that cost more or less, or are closed.
pub fn find_path_in(w: &mut dyn VoxelWorld, p: &NavParams, areas: &[NavArea], from: DVec3, to: DVec3) -> Result<NavPath, NavError> {
    let mut s = Search::new(w, p, from, to)?.with_areas(areas);
    loop {
        if let Some(path) = s.run(w, usize::MAX) {
            return Ok(path);
        }
    }
}

const DIRS: [(i32, i32); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)];

/// A path search that can stop after some squares and go on later (on
/// the next tick), so long searches never freeze a game. The world may
/// change in between; the path is checked as it is walked.
#[derive(Clone)]
pub struct Search {
    p: NavParams,
    vs: f64,
    start: DVec3,
    goal: DVec3,
    gk: Key,
    keys: Vec<Key>,
    parent: Vec<usize>,
    cost: Vec<f64>,
    closed: Vec<bool>,
    /// The way into each node was a jump across a gap.
    leapt: Vec<bool>,
    index: SquareMap<Key, usize>,
    open: BinaryHeap<Open>,
    /// The node nearest the goal so far, how far off it is, and how many
    /// squares had been looked at when it was found.
    best: (f64, usize),
    best_at: usize,
    reached: Option<usize>,
    explored: usize,
    reach: SquareMap<Key, Option<i32>>,
    cols: SquareMap<(i32, i32), (i32, i32, Vec<i32>)>,
    fit: SquareMap<Key, bool>,
    edge: SquareMap<Key, bool>,
    /// Areas that cost more or less, or are closed.
    areas: Vec<NavArea>,
    /// The heuristic's scale: the cheapest metre there is.
    cheapest: f64,
}

impl Search {
    /// Search with areas that cost more or less, or are closed. A closed
    /// area the start stands in does not hold the character in.
    pub fn with_areas(mut self, areas: &[NavArea]) -> Self {
        let start = self.start;
        self.areas = areas.iter().filter(|a| !(a.closed && a.holds(start))).copied().collect();
        self.cheapest = self.areas.iter().filter(|a| !a.closed).map(|a| a.cost).fold(1.0, f64::min);
        let sk = self.keys[0];
        let h0 = self.h(sk);
        self.open.clear();
        self.open.push(Open { f: h0, g: 0.0, node: 0 });
        self
    }

    /// Start a search: find floors near both ends (cheap).
    pub fn new(w: &mut dyn VoxelWorld, p: &NavParams, from: DVec3, to: DVec3) -> Result<Self, NavError> {
        let vs = w.voxel_size();
        let start = floor_beside(w, p, from, 1.0, 4.0).ok_or(NavError::NoStart)?;
        let goal = floor_beside(w, p, to, 2.0, 6.0).ok_or(NavError::NoGoal)?;
        let cell = |x: f64| (x / p.cell).floor() as i32;
        let sk: Key = (cell(start.x), cell(start.z), (start.y / vs).round() as i32);
        let gk: Key = (cell(goal.x), cell(goal.z), (goal.y / vs).round() as i32);
        let mut s = Self {
            p: *p,
            vs,
            start,
            goal,
            gk,
            keys: vec![sk],
            parent: vec![usize::MAX],
            cost: vec![0.0],
            closed: vec![false],
            leapt: vec![false],
            index: SquareMap::from_iter([(sk, 0)]),
            open: BinaryHeap::new(),
            best: (0.0, 0),
            best_at: 0,
            reached: None,
            explored: 0,
            reach: SquareMap::default(),
            cols: SquareMap::default(),
            fit: SquareMap::default(),
            edge: SquareMap::default(),
            areas: Vec::new(),
            cheapest: 1.0,
        };
        let h0 = s.h(sk);
        s.open.push(Open { f: h0, g: 0.0, node: 0 });
        s.best = (s.off(sk), 0);
        Ok(s)
    }

    /// Squares looked at so far.
    pub fn explored(&self) -> usize {
        self.explored
    }

    /// Where the search ends up going (the goal's floor).
    pub fn goal(&self) -> DVec3 {
        self.goal
    }

    // Octile distance over the grid (exact for its eight directions on
    // flat ground), weighted a little: a slightly longer path found much
    // faster. Smoothing straightens it afterwards.
    fn h(&self, k: Key) -> f64 {
        let (x, z) = ((k.0 as f64 + 0.5) * self.p.cell, (k.1 as f64 + 0.5) * self.p.cell);
        let (a, b) = ((x - self.goal.x).abs(), (z - self.goal.z).abs());
        HEURISTIC_WEIGHT * self.cheapest * (a.max(b) + (std::f64::consts::SQRT_2 - 1.0) * a.min(b))
    }

    /// How far a square is from the goal, up and down counted too.
    fn off(&self, k: Key) -> f64 {
        self.h(k) / self.cheapest + (k.2 - self.gk.2).abs() as f64 * self.vs
    }

    /// Look at up to `budget` more squares. The path when the search is
    /// over (reached the goal, ran out of squares, or hit `max_nodes`);
    /// None: call again (on a later tick) to go on.
    pub fn run(&mut self, w: &mut dyn VoxelWorld, budget: usize) -> Option<NavPath> {
        let mut g = Grid {
            w,
            p: self.p,
            vs: self.vs,
            reach: std::mem::take(&mut self.reach),
            cols: std::mem::take(&mut self.cols),
            fit: std::mem::take(&mut self.fit),
            edge: std::mem::take(&mut self.edge),
        };
        let done = self.expand(&mut g, budget);
        let out = done.then(|| self.finish(&mut g));
        self.reach = std::mem::take(&mut g.reach);
        self.cols = std::mem::take(&mut g.cols);
        self.fit = std::mem::take(&mut g.fit);
        self.edge = std::mem::take(&mut g.edge);
        out
    }

    /// True when the search is over.
    fn expand(&mut self, g: &mut Grid, budget: usize) -> bool {
        let (p, vs, gk) = (self.p, self.vs, self.gk);
        let mut spent = 0usize;
        loop {
            if spent >= budget {
                return false;
            }
            let Some(o) = self.open.pop() else { return true };
            if self.closed[o.node] || o.g > self.cost[o.node] {
                continue;
            }
            self.closed[o.node] = true;
            self.explored += 1;
            spent += 1;
            let k = self.keys[o.node];
            let off = self.off(k);
            if off < self.best.0 {
                self.best = (off, o.node);
                self.best_at = self.explored;
            }
            if (k.0, k.1) == (gk.0, gk.1) && ((k.2 - gk.2) as f64 * vs).abs() <= p.step_up + 1e-9 {
                self.reached = Some(o.node);
                return true;
            }
            if self.explored >= p.max_nodes {
                return true;
            }
            // Next to the goal with nothing between, and nothing nearer
            // found for a while (furniture stands on the last bit): that is
            // as near as it gets, and no reason to search the whole world.
            // Something in between may be a wall with a door further on: that
            // is worth ten times the looking.
            let since = self.explored - self.best_at;
            if self.best.0 <= SETTLE_NEAR * HEURISTIC_WEIGHT && since.is_multiple_of(SETTLE_NODES) && since > 0 {
                let eye = DVec3::new(0.0, 1.0, 0.0);
                let at = g.feet(self.keys[self.best.1]);
                if since >= 10 * SETTLE_NODES || line_of_sight(g.w, at + eye, self.goal + eye) {
                    return true;
                }
            }
            let here = g.feet(k);
            let mut moves: Vec<(Key, bool)> = Vec::with_capacity(16);
            for (dx, dz) in DIRS {
                if let Some(f) = g.floor(k.0 + dx, k.1 + dz, k.2) {
                    let mut ok = true;
                    if dx != 0 && dz != 0 {
                        // No cutting corners: both side squares must be open too.
                        let a = g.floor(k.0 + dx, k.1, k.2);
                        let b = g.floor(k.0, k.1 + dz, k.2);
                        let near = |x: Option<i32>| x.is_some_and(|x| ((x - k.2) as f64 * vs).abs() <= p.step_up.max(p.jump_up));
                        ok = near(a) && near(b) && !g.needs_jump(k.2, f);
                    }
                    // Never walk onto a square with only the edge of the box
                    // over ground (corners of platforms, the rim of a cliff):
                    // the character slides off. Going straight up a step or a
                    // ledge passes over its rim, and the goal's own square may
                    // be one.
                    let nk = (k.0 + dx, k.1 + dz, f);
                    let up_straight = f > k.2 && (dx == 0 || dz == 0);
                    let rims = g.on_edge(nk) || g.on_edge(k);
                    // Between two rims there may be a gap: walk only if there is
                    // ground under the middle of the way.
                    let ok = ok && (!rims || g.ground_between(k, nk));
                    // Going up lifts the head before the feet are across.
                    let ok = ok && (f <= k.2 || g.fits_at(k.0, k.1, f));
                    if ok && ((nk.0, nk.1) == (gk.0, gk.1) || up_straight || !g.on_edge(nk)) {
                        moves.push((nk, false));
                    }
                }
                if let Some(nk) = g.leap(k, dx, dz) {
                    moves.push((nk, true));
                }
                if (dx == 0 || dz == 0)
                    && let Some(nk) = g.over_the_rim(k, dx, dz)
                {
                    moves.push((nk, false));
                }
            }
            for (nk, leap) in moves {
                let jump = leap || g.needs_jump(k.2, nk.2);
                let price = if self.areas.is_empty() {
                    1.0
                } else {
                    match cost_at(&self.areas, g.feet(nk)) {
                        Some(c) => c,
                        None => continue,
                    }
                };
                let step = (g.feet(nk) - here).length() * price
                    + if leap {
                        3.0
                    } else if jump {
                        2.0
                    } else {
                        0.0
                    };
                let ng = o.g + step;
                let i = match self.index.get(&nk) {
                    Some(&i) => {
                        if self.closed[i] || ng >= self.cost[i] {
                            continue;
                        }
                        self.cost[i] = ng;
                        self.parent[i] = o.node;
                        self.leapt[i] = leap;
                        i
                    }
                    None => {
                        let i = self.keys.len();
                        self.keys.push(nk);
                        self.parent.push(o.node);
                        self.cost.push(ng);
                        self.closed.push(false);
                        self.leapt.push(leap);
                        self.index.insert(nk, i);
                        i
                    }
                };
                let f = ng + self.h(nk);
                self.open.push(Open { f, g: ng, node: i });
            }
        }
    }

    fn finish(&self, g: &mut Grid) -> NavPath {
        let complete = self.reached.is_some();
        let end = self.reached.unwrap_or(self.best.1);
        let mut chain = Vec::new();
        let mut i = end;
        while i != usize::MAX {
            chain.push((self.keys[i], self.leapt[i]));
            i = self.parent[i];
        }
        chain.reverse();
        // Squares to points: the real start and goal at the ends.
        let mut pts: Vec<Waypoint> = Vec::with_capacity(chain.len() + 1);
        for (n, (k, leap)) in chain.iter().enumerate() {
            let jump = n > 0 && (*leap || g.needs_jump(chain[n - 1].0.2, k.2));
            pts.push(Waypoint {
                pos: g.feet(*k).to_array(),
                jump,
                leap: *leap,
            });
        }
        pts[0].pos = self.start.to_array();
        if complete {
            let last = pts.len() - 1;
            if last == 0 || !pts[last].jump {
                pts[last].pos = self.goal.to_array();
            } else {
                pts.push(Waypoint {
                    pos: self.goal.to_array(),
                    jump: false,
                    leap: false,
                });
            }
        }
        let points = smooth(g, pts, &self.areas);
        let length = points
            .windows(2)
            .map(|w| (DVec3::from_array(w[1].pos) - DVec3::from_array(w[0].pos)).length())
            .sum();
        NavPath {
            points,
            length,
            complete,
            explored: self.explored,
        }
    }
}

/// Whether a straight walk from `a` to `b` keeps out of closed areas and
/// off ground dearer than `cap` a metre (a road is not left for a short
/// cut over the grass).
fn keeps_to(areas: &[NavArea], a: DVec3, b: DVec3, cap: f64) -> bool {
    let n = ((b - a).length() / 0.25).ceil().max(1.0) as usize;
    (0..=n).all(|i| cost_at(areas, a.lerp(b, i as f64 / n as f64)).is_some_and(|c| c <= cap + 1e-9))
}

/// Drop corners that a straight walk can skip.
fn smooth(g: &mut Grid, pts: Vec<Waypoint>, areas: &[NavArea]) -> Vec<Waypoint> {
    if pts.len() <= 2 {
        return pts;
    }
    let mut out = vec![pts[0]];
    let mut i = 0;
    while i < pts.len() - 1 {
        // The furthest point (up to 16 on) reachable in a straight walk,
        // trying the furthest first; no skipping over a jump.
        let mut j = i + 1;
        let far = (i + 16).min(pts.len() - 1);
        let far = (i + 2..=far).find(|&k| pts[k].jump).map_or(far, |k| k - 1);
        for k in (i + 2..=far).rev() {
            let (a, b) = (DVec3::from_array(pts[i].pos), DVec3::from_array(pts[k].pos));
            let cap = || {
                pts[i..=k]
                    .iter()
                    .map(|p| cost_at(areas, DVec3::from_array(p.pos)).unwrap_or(1.0))
                    .fold(0.0, f64::max)
            };
            if (areas.is_empty() || keeps_to(areas, a, b, cap())) && g.straight(a, b) {
                j = k;
                break;
            }
        }
        out.push(pts[j]);
        i = j;
    }
    out
}

/// What a walking character is doing.
#[derive(Clone, Debug, PartialEq)]
pub struct Walk {
    pub path: Vec<Waypoint>,
    /// Index of the point it heads for.
    pub next: usize,
    pub run: bool,
    /// Where it was asked to go (paths are found again from here when it
    /// gets stuck or the goal moves).
    pub goal: DVec3,
    /// Follow this entity, stopping this close to it.
    pub follow: Option<(EntityId, f64)>,
    /// Arrived (for followers: close enough for now).
    pub arrived: bool,
    /// Position at the last progress check, and failed checks in a row.
    check_pos: DVec3,
    check_tick: u64,
    stuck: u32,
    /// Followers: no new path search before this tick, and whether the
    /// last one found no way (see [`RETRY_NODES`]).
    pub search_after: u64,
    pub no_way: bool,
    /// How fast time runs for the walker (slow motion): it needs less
    /// progress between checks not to count as stuck.
    pub slow: f64,
}

/// How a walk ended, or changed, during a tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkNews {
    Arrived,
    Stuck,
}

/// Ticks between progress checks and repaths of followers.
pub const CHECK_TICKS: u64 = 15;
/// Progress checks without moving before a walk gives up.
pub const GIVE_UP_CHECKS: u32 = 6;
/// Squares a follower's search may look at while there is no way to its
/// target (the first search looks further). One that cannot get there asks
/// again and again: this and the wait after a search (a tick for every 50
/// squares) keep a crowd of them from slowing the game down.
pub const RETRY_NODES: usize = 1000;

impl Walk {
    pub fn new(path: NavPath, goal: DVec3, run: bool, now: u64, pos: DVec3) -> Self {
        Self {
            next: 1.min(path.points.len().saturating_sub(1)),
            search_after: now + path.explored as u64 / 50,
            no_way: !path.complete,
            arrived: path.points.len() <= 1,
            path: path.points,
            run,
            goal,
            follow: None,
            check_pos: pos,
            check_tick: now,
            stuck: 0,
            slow: 1.0,
        }
    }

    /// The control input that moves the character along the path this
    /// tick, and any news.
    pub fn steer(&mut self, c: &CharacterState, p: &CharacterParams, now: u64, yaw: f64) -> (Input, Option<WalkNews>) {
        let pos = c.pos();
        let idle = Input::new(0, [0.0, 0.0], yaw, 0.0, false, false);
        if self.arrived {
            return (idle, None);
        }
        // Advance past points already reached.
        loop {
            let t = DVec3::from_array(self.path[self.next].pos);
            let last = self.next + 1 == self.path.len();
            let flat = DVec3::new(t.x - pos.x, 0.0, t.z - pos.z).length();
            let close = if last { 0.3 } else { 0.4 };
            if flat < close && (t.y - pos.y).abs() < p.height * 0.5 {
                if last {
                    self.arrived = true;
                    return (idle, Some(WalkNews::Arrived));
                }
                self.next += 1;
                continue;
            }
            break;
        }
        let target = DVec3::from_array(self.path[self.next].pos);
        let d = DVec3::new(target.x - pos.x, 0.0, target.z - pos.z);
        let flat = d.length();
        let dir = if flat > 1e-6 { d / flat } else { DVec3::ZERO };
        // Slow down for the last metre so it doesn't overshoot.
        let last = self.next + 1 == self.path.len();
        let scale = if last { (flat / 1.0).clamp(0.35, 1.0) } else { 1.0 };
        let wp = self.path[self.next];
        // A gap: the walker is at its edge once it heads for the far side.
        let mut jump = c.on_ground && wp.jump && (wp.leap || (flat < 1.2 && target.y > pos.y + p.step_up * 0.5));
        let leaping = wp.leap || self.path.get(self.next + 1).is_some_and(|w| w.leap);
        let mut news = None;
        if now >= self.check_tick + CHECK_TICKS {
            let moved = (pos - self.check_pos).length();
            self.check_pos = pos;
            self.check_tick = now;
            if moved < 0.15 * self.slow.min(1.0) {
                self.stuck += 1;
                jump |= c.on_ground;
                if self.stuck >= GIVE_UP_CHECKS {
                    self.arrived = true;
                    news = Some(WalkNews::Stuck);
                }
            } else {
                self.stuck = 0;
            }
        }
        let yaw = if flat > 1e-6 { dir.z.atan2(dir.x).to_degrees() } else { yaw };
        (
            Input::new(0, [dir.x * scale, dir.z * scale], yaw, 0.0, jump, self.run || leaping),
            news,
        )
    }

    /// Checks in a row without progress.
    pub fn stuck_checks(&self) -> u32 {
        self.stuck
    }
}

/// A map of where characters can stand, for pictures and agents.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WalkMap {
    /// Corner of the first square (x, z), metres.
    pub min: [f64; 2],
    pub cell: f64,
    pub width: usize,
    pub depth: usize,
    /// Row by row (z, then x): feet height where a character can stand,
    /// or None.
    pub floor: Vec<Option<f64>>,
}

/// Where a character can stand over an area, nearest to height `y` in each
/// square (within `range` metres up or down). At most 512 x 512 squares.
pub fn walk_map(w: &mut dyn VoxelWorld, p: &NavParams, min: [f64; 2], max: [f64; 2], y: f64, range: f64) -> WalkMap {
    walk_map_with(w, p, min, max, &mut |_, _| Some(y), range)
}

/// [`walk_map`] with a height to look around per square (for example the
/// ground's), given the square's centre; None leaves the square empty.
pub fn walk_map_with(
    w: &mut dyn VoxelWorld,
    p: &NavParams,
    min: [f64; 2],
    max: [f64; 2],
    near: &mut dyn FnMut(f64, f64) -> Option<f64>,
    range: f64,
) -> WalkMap {
    let width = (((max[0] - min[0]) / p.cell).ceil().max(1.0) as usize).min(512);
    let depth = (((max[1] - min[1]) / p.cell).ceil().max(1.0) as usize).min(512);
    let mut floor = Vec::with_capacity(width * depth);
    for j in 0..depth {
        for i in 0..width {
            let x = min[0] + (i as f64 + 0.5) * p.cell;
            let z = min[1] + (j as f64 + 0.5) * p.cell;
            let f = near(x, z).and_then(|y| floor_near(w, p, DVec3::new(x, y, z), range, range));
            floor.push(f.map(|f| f.y));
        }
    }
    WalkMap {
        min,
        cell: p.cell,
        width,
        depth,
        floor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collide::TestWorld;

    fn flat() -> TestWorld {
        TestWorld {
            vs: 0.0625,
            ground_below: Some(0),
            ..Default::default()
        }
    }

    /// A wall along x = 2 m from z = -6 to z = 4 m, 2.5 m high.
    fn wall(w: &mut TestWorld) {
        for y in 0..40 {
            for z in -96..64 {
                for x in 32..36 {
                    w.solid.insert(IVec3::new(x, y, z));
                }
            }
        }
    }

    #[test]
    fn straight_line_on_open_ground() {
        let mut w = flat();
        let p = NavParams::default();
        let r = find_path(&mut w, &p, DVec3::new(0.0, 0.0, 0.0), DVec3::new(6.0, 0.0, 3.0)).unwrap();
        assert!(r.complete);
        assert_eq!(r.points.len(), 2, "{:?}", r.points);
        assert!((r.length - 45f64.sqrt()).abs() < 0.01);
    }

    #[test]
    fn goes_round_a_wall() {
        let mut w = flat();
        wall(&mut w);
        let p = NavParams::default();
        let r = find_path(&mut w, &p, DVec3::new(0.0, 0.0, 0.0), DVec3::new(4.0, 0.0, 0.0)).unwrap();
        assert!(r.complete);
        // Around the end at z = 4: at least 4 + 4 + 2 metres.
        assert!(r.length > 8.5, "{}", r.length);
        // Every leg is walkable: no point inside the wall.
        for pt in &r.points {
            assert!(fits(&mut w, &p, DVec3::from_array(pt.pos)), "{pt:?}");
        }
        // And without the jump it is the same (the wall is too high).
        assert!(!r.points.iter().any(|p| p.jump));
    }

    #[test]
    fn jumps_onto_a_ledge_and_walks_up_steps() {
        let mut w = flat();
        // A 0.75 m block from x = 2 to 6 m: needs a jump.
        for y in 0..12 {
            for z in -16..16 {
                for x in 32..96 {
                    w.solid.insert(IVec3::new(x, y, z));
                }
            }
        }
        let p = NavParams::default();
        let r = find_path(&mut w, &p, DVec3::ZERO, DVec3::new(4.0, 0.75, 0.0)).unwrap();
        assert!(r.complete, "{r:?}");
        assert!(r.points.iter().any(|p| p.jump), "{:?}", r.points);
        assert!((r.points.last().unwrap().pos[1] - 0.75).abs() < 1e-9);
        // With jumping off, it can't get there.
        let p2 = NavParams { jump_up: 0.0, ..p };
        let r2 = find_path(&mut w, &p2, DVec3::ZERO, DVec3::new(4.0, 0.75, 0.0)).unwrap();
        assert!(!r2.complete);
    }

    /// A 0.5 m thick slab with its top at `top` metres, x from `x0` to
    /// `x1` and z from -1.25 to 1.25 m (no ground anywhere else).
    fn slab(w: &mut TestWorld, x0: f64, x1: f64, top: f64) {
        let r = |m: f64| (m / 0.0625).round() as i32;
        for y in r(top - 0.5)..r(top) {
            for z in r(-1.25)..r(1.25) {
                for x in r(x0)..r(x1) {
                    w.solid.insert(IVec3::new(x, y, z));
                }
            }
        }
    }

    #[test]
    fn does_not_go_through_a_floor_or_a_low_ceiling() {
        // A room above a room, the slab 25 cm thick at 2.5 m, with a pillar
        // on it; the way down is a hole at the far end.
        let mut w = flat();
        let hole = |x: f64| (12.0..14.0).contains(&x);
        let vs = w.vs;
        let n = |m: f64| (m / vs).round() as i32;
        let (r, thick, up) = (n(16.0), (n(2.25), n(2.5)), n(4.5));
        for x in -n(4.0)..r {
            for z in -n(2.5)..n(2.5) {
                if !hole(x as f64 * vs) {
                    for y in thick.0..thick.1 {
                        w.solid.insert(IVec3::new(x, y, z));
                    }
                }
                let pillar = (n(2.0)..n(3.0)).contains(&x) && (-n(0.5)..n(0.5)).contains(&z);
                let side = z == -n(2.5) || z == n(2.5) - 1 || x == -n(4.0) || x == r - 1;
                if side || pillar {
                    for y in (if side { 0 } else { thick.1 })..up {
                        w.solid.insert(IVec3::new(x, y, z));
                    }
                }
            }
        }
        let p = NavParams::default();
        let path = find_path(&mut w, &p, DVec3::new(0.0, 2.5, 0.0), DVec3::new(4.0, 0.0, 0.0)).unwrap();
        assert!(path.complete, "{path:?}");
        assert!(path.points.iter().any(|q| q.pos[0] > 11.9), "down through the hole: {path:?}");
        // Without the hole there is no way.
        for x in n(12.0)..n(14.0) {
            for z in -n(2.5)..n(2.5) {
                w.solid.insert(IVec3::new(x, thick.0, z));
            }
        }
        let path = find_path(&mut w, &p, DVec3::new(0.0, 2.5, 0.0), DVec3::new(4.0, 0.0, 0.0)).unwrap();
        assert!(!path.complete, "{path:?}");

        // Stairs up, under a ceiling that leaves no room for the head at
        // the third step.
        for (ceiling, open) in [(3.6, true), (2.3, false)] {
            let mut w = flat();
            for x in 0..n2(&w, 12.0) {
                for z in -n2(&w, 1.0)..n2(&w, 1.0) {
                    let at = x as f64 * w.vs;
                    let top = if at < 2.0 {
                        0.0
                    } else {
                        (((at - 2.0) / 0.5).floor() + 1.0).min(6.0) * 0.25
                    };
                    for y in 0..n2(&w, top) {
                        w.solid.insert(IVec3::new(x, y, z));
                    }
                    if (2.6..5.0).contains(&at) {
                        w.solid.insert(IVec3::new(x, n2(&w, ceiling), z));
                    }
                }
            }
            for y in 0..n2(&w, 5.0) {
                for x in 0..n2(&w, 12.0) {
                    for z in [-n2(&w, 1.0) - 1, n2(&w, 1.0)] {
                        w.solid.insert(IVec3::new(x, y, z));
                    }
                }
            }
            let to = DVec3::new(8.0, 1.5, 0.0);
            let path = find_path(&mut w, &p, DVec3::new(0.7, 0.0, 0.0), to).unwrap();
            // Round the outside is no way up: 1.5 m is too high to jump.
            assert_eq!(path.complete, open, "ceiling {ceiling}: {path:?}");
        }
    }

    fn n2(w: &TestWorld, m: f64) -> i32 {
        (m / w.vs).round() as i32
    }

    #[test]
    fn stops_beside_a_goal_it_does_not_fit_at() {
        let mut w = TestWorld {
            vs: 0.0625,
            ..Default::default()
        };
        slab(&mut w, -4.0, 4.0, 0.0);
        // A crate stands where the goal is, higher than a character jumps.
        for x in 24..40 {
            for z in -8..8 {
                for y in 0..160 {
                    w.solid.insert(IVec3::new(x, y, z));
                }
            }
        }
        let p = NavParams::default();
        let goal = DVec3::new(1.6, 0.0, 0.0);
        assert_eq!(floor_near(&mut w, &p, goal, 2.0, 6.0), None);
        let r = find_path(&mut w, &p, DVec3::new(-3.0, 0.0, 0.0), goal).unwrap();
        let end = r.points.last().unwrap().pos;
        assert!(r.complete && (end[0] - goal.x).hypot(end[2] - goal.z) <= BESIDE + p.cell, "{end:?}");
    }

    #[test]
    fn stops_soon_when_the_last_bit_is_blocked() {
        let mut w = TestWorld {
            vs: 0.0625,
            ..Default::default()
        };
        slab(&mut w, -10.0, 10.0, 0.0);
        // A knee-high fence, too high to step over, around the goal, and no
        // jumping: the goal itself cannot be reached, 0.75 m from it can.
        for x in -8..=8i32 {
            for z in -8..=8i32 {
                if x.abs() == 8 || z.abs() == 8 {
                    for y in 0..14 {
                        w.solid.insert(IVec3::new(x + 48, y, z));
                    }
                }
            }
        }
        let p = NavParams {
            jump_up: 0.0,
            max_nodes: 50_000,
            ..Default::default()
        };
        let goal = DVec3::new(3.03, 0.0, 0.03);
        let r = find_path(&mut w, &p, DVec3::new(-3.0, 0.0, 0.0), goal).unwrap();
        let end = DVec3::from_array(r.points.last().unwrap().pos);
        assert!(!r.complete && (end - goal).length() < 1.3, "{end:?}");
        assert!(r.explored < 1_000, "{}", r.explored);
    }

    #[test]
    fn jumps_across_gaps_it_can_clear() {
        let mut w = TestWorld {
            vs: 0.0625,
            ..Default::default()
        };
        // Platform, a 1.5 m gap, a platform 0.5 m higher.
        slab(&mut w, -2.0, 1.0, 0.0);
        slab(&mut w, 2.5, 5.0, 0.5);
        let p = NavParams::default();
        let r = find_path(&mut w, &p, DVec3::new(-1.0, 0.0, 0.0), DVec3::new(4.0, 0.5, 0.0)).unwrap();
        assert!(r.complete, "{:?}", r.points);
        let leaps: Vec<_> = r.points.iter().enumerate().filter(|(_, p)| p.leap).collect();
        assert_eq!(leaps.len(), 1, "{:?}", r.points);
        let (i, landing) = leaps[0];
        assert!(
            landing.jump && landing.pos[0] >= 2.5 && (landing.pos[1] - 0.5).abs() < 1e-9,
            "{landing:?}"
        );
        // It takes off at the edge.
        assert!(r.points[i - 1].pos[0] > 0.5, "{:?}", r.points);
        // Without leaping there is no way.
        let off = NavParams { leap_speed: 0.0, ..p };
        assert!(
            !find_path(&mut w, &off, DVec3::new(-1.0, 0.0, 0.0), DVec3::new(4.0, 0.5, 0.0))
                .unwrap()
                .complete
        );

        // A 5 m gap is too far.
        let mut far = TestWorld {
            vs: 0.0625,
            ..Default::default()
        };
        slab(&mut far, -2.0, 1.0, 0.0);
        slab(&mut far, 6.0, 8.0, 0.0);
        let r = find_path(&mut far, &p, DVec3::new(-1.0, 0.0, 0.0), DVec3::new(7.0, 0.0, 0.0)).unwrap();
        assert!(!r.complete, "{:?}", r.points);
    }

    #[test]
    fn keeps_above_the_lowest_floor() {
        let mut w = TestWorld {
            vs: 0.0625,
            ground_below: Some(-48),
            ..Default::default()
        };
        // Two platforms 3 m over the ground with a 6 m gap: too far to
        // jump, but the ground below joins them.
        slab(&mut w, -2.0, 1.0, 0.0);
        slab(&mut w, 7.0, 10.0, 0.0);
        let p = NavParams::default();
        let (a, b) = (DVec3::new(-1.0, 0.0, 0.0), DVec3::new(8.0, 0.0, 0.0));
        let low = find_path(&mut w, &p, a, b).unwrap();
        assert!(low.points.iter().any(|w| w.pos[1] < -2.0), "{:?}", low.points);
        let kept = NavParams { lowest: Some(-1.5), ..p };
        assert!(!find_path(&mut w, &kept, a, b).unwrap().complete);
    }

    #[test]
    fn leap_reach_follows_the_jump() {
        let p = NavParams::default();
        let level = p.leap_reach(0.0).unwrap();
        let up = p.leap_reach(0.5).unwrap();
        assert!(level > 2.5 && up < level && up > 2.0, "{level} {up}");
        assert!(p.leap_reach(p.jump_up + 0.1).is_none());
    }

    #[test]
    fn unreachable_goal_gives_the_closest_place() {
        let mut w = flat();
        // A closed ring of wall around the goal.
        for y in 0..48 {
            for i in -48..=48 {
                for (x, z) in [(i, -48), (i, 48), (-48, i), (48, i)] {
                    w.solid.insert(IVec3::new(x + 160, y, z));
                }
            }
        }
        let p = NavParams {
            max_nodes: 3000,
            ..Default::default()
        };
        let r = find_path(&mut w, &p, DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0)).unwrap();
        assert!(!r.complete);
        let end = DVec3::from_array(r.points.last().unwrap().pos);
        assert!((end - DVec3::new(10.0, 0.0, 0.0)).length() < 8.0, "{end}");
    }

    #[test]
    fn sight_lines() {
        let mut w = flat();
        wall(&mut w);
        assert!(line_of_sight(&mut w, DVec3::new(0.0, 1.5, 0.0), DVec3::new(1.9, 1.5, 3.0)));
        assert!(!line_of_sight(&mut w, DVec3::new(0.0, 1.5, 0.0), DVec3::new(4.0, 1.5, 0.0)));
        assert!(line_of_sight(&mut w, DVec3::new(0.0, 1.5, 0.0), DVec3::new(4.0, 4.0, 0.0)));
        assert!(!line_of_sight(&mut w, DVec3::new(0.0, 1.5, 0.0), DVec3::new(0.0, -1.0, 0.0)));
    }

    #[test]
    fn walk_map_marks_the_wall() {
        let mut w = flat();
        wall(&mut w);
        let p = NavParams::default();
        let m = walk_map(&mut w, &p, [0.0, 0.0], [4.0, 2.0], 0.0, 1.0);
        assert_eq!((m.width, m.depth), (8, 4));
        let at = |i: usize, j: usize| m.floor[j * m.width + i];
        assert_eq!(at(0, 0), Some(0.0));
        assert_eq!(at(4, 0), None); // x 2.0-2.5: the wall
        assert_eq!(at(7, 3), Some(0.0));
    }
}
