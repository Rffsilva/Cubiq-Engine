//! Dungeons: rooms on a grid under a site, joined by straight corridors,
//! floor under floor, with a winding stair down from the surface and between
//! floors. Walls, floors and ceilings are laid first and hollowed out after,
//! so neither caves nor loose ground open into them.

use glam::DVec3;

use super::layout::WAYS;
use super::{Dungeon, Layout, P2, Places, Rect, Rng, RoomPiece, Site, Spot, Which, grow, overlap};
use crate::edits::{Edit, EditMode, Shape};
use voxel_core::materials::id;

/// Half the inside of a stair well: 5 m across.
const WELL: f32 = 2.5;
/// Height of corridors and doorways, at most.
const DOORWAY: f32 = 3.0;

/// A room of a dungeon.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    /// "stairs" (a stair well), "first", "last" (the one farthest from the
    /// way in) or "room".
    pub role: &'static str,
    /// 0 is the top floor.
    pub floor: u32,
    /// Inside corners; `lo[1]` is the floor one stands on.
    pub lo: [f32; 3],
    pub hi: [f32; 3],
    /// Rooms (places in the list) it is joined to.
    pub links: Vec<usize>,
    /// Rooms from the way in.
    pub steps: u32,
}

/// Collects a dungeon's boxes: first all that is laid, then all that is
/// hollowed out, then what stands inside.
#[derive(Default)]
struct Boxes {
    lay: Vec<Edit>,
    hollow: Vec<Edit>,
    inside: Vec<Edit>,
}

fn solid(lo: [f32; 3], hi: [f32; 3], material: u16) -> Edit {
    Edit {
        shape: Shape::Box {
            min: DVec3::from_array(lo.map(f64::from)),
            max: DVec3::from_array(hi.map(f64::from)),
        },
        mode: if material == 0 { EditMode::Carve } else { EditMode::Fill },
        material,
    }
}

impl<M> Dungeon<M> {
    /// Side of a square of the room grid, metres.
    fn side(&self) -> f32 {
        self.room_m[1].ceil().max(2.0 * WELL) + 4.0
    }

    /// Rooms keep within this many squares of the way in.
    fn spread(&self) -> i32 {
        (self.rooms[1] as f32).sqrt().ceil() as i32 + 2
    }

    /// Farthest any part lies from the middle of the site, metres.
    pub(super) fn reach(&self) -> f32 {
        (self.spread() + 3) as f32 * self.side()
    }
}

struct Plan<'a> {
    rule: &'a Dungeon<u16>,
    whole: bool,
    /// Thickness of walls, floors and ceilings.
    th: f32,
    /// Middle of the grid's square (0, 0).
    at: P2,
    /// Side of a square of the grid.
    side: f32,
    wall: u16,
    floor: u16,
    light: Option<u16>,
    half_corridor: f32,
}

/// A room before heights are known.
struct Cell {
    at: [i32; 2],
    half: P2,
    well: bool,
    links: Vec<usize>,
}

impl Plan<'_> {
    fn middle(&self, c: [i32; 2]) -> P2 {
        [self.at[0] + c[0] as f32 * self.side, self.at[1] + c[1] as f32 * self.side]
    }

    /// Half the size of a random room.
    fn half(&self, rng: &mut Rng) -> P2 {
        let [lo, hi] = self.rule.room_m;
        [0, 1].map(|_| {
            let v = rng.between(lo, hi + 0.99).floor().clamp(lo.ceil(), hi.max(lo.ceil()));
            // Whole blocks have a middle only when their number is odd.
            let v = if self.whole { ((v - 1.0) * 0.5).floor() * 2.0 + 1.0 } else { v };
            v.max(3.0) * 0.5
        })
    }

    /// Floor, walls and ceiling around an inside box, and the box itself.
    fn hall(&self, lo: [f32; 3], hi: [f32; 3], out: &mut Boxes) {
        let t = self.th;
        out.lay.push(solid(lo.map(|v| v - t), hi.map(|v| v + t), self.wall));
        out.hollow.push(solid(lo, hi, 0));
        out.inside.push(solid([lo[0], lo[1] - t, lo[2]], [hi[0], lo[1], hi[2]], self.floor));
    }

    fn lamp(&self, at: P2, ceiling: f32, half: f32, out: &mut Boxes) {
        if let Some(m) = self.light {
            let (h, deep) = if self.whole { (0.5, 1.0) } else { (half, 0.25) };
            let mid = if self.whole { at.map(|v| v.floor() + 0.5) } else { at };
            out.inside.push(solid(
                [mid[0] - h, ceiling, mid[1] - h],
                [mid[0] + h, ceiling + deep, mid[1] + h],
                m,
            ));
        }
    }

    /// Half the core the stairs wind around, and the width of the stairs.
    fn stairs(&self) -> (f32, f32) {
        if self.whole { (0.5, 2.0) } else { (1.0, 1.5) }
    }

    /// Sides of the well a stair of this height climbs along.
    fn sides(&self, height: f32) -> u8 {
        let each = if self.whole { 2.0 } else { 1.25 };
        (height / each).ceil().max(3.0) as u8
    }

    /// The stairs in a well from `low` (opening on side `bottom`) to
    /// `high`. Returns the side they arrive at.
    fn climb(&self, at: P2, low: f32, high: f32, bottom: u8, out: &mut Boxes) -> u8 {
        let (core, wide) = self.stairs();
        let sides = self.sides(high - low);
        let treads = if self.whole { 1 } else { 4 };
        // Steps on each side: its treads, and in blocks the corner too.
        let each = if self.whole { 2 } else { treads };
        let all = sides as i32 * each;
        let height = |i: i32| {
            let h = (high - low) * i as f32 / all as f32;
            let g = if self.whole { 1.0 } else { 0.0625 };
            low + (h / g + 0.5).floor() * g
        };
        // A box on one side of the well: along the way up, and outwards.
        let mut step = |side: u8, a: P2, top: f32, m: u16| {
            let (o, w) = (WAYS[side as usize % 4], WAYS[(side as usize + 1) % 4]);
            let corner = |a: f32, d: f32| [at[0] + w[0] * a + o[0] * d, at[1] + w[1] * a + o[1] * d];
            let (p, q) = (corner(a[0], core), corner(a[1], core + wide));
            let thick = if self.whole { 1.0 } else { 0.5 };
            out.inside.push(solid(
                [p[0].min(q[0]), (top - thick).max(low - self.th), p[1].min(q[1])],
                [p[0].max(q[0]), top, p[1].max(q[1])],
                m,
            ));
        };
        for s in 0..sides {
            let side = (bottom + 1 + s) % 4;
            let run = 2.0 * core / treads as f32;
            for t in 0..treads {
                let a = -core + t as f32 * run;
                step(side, [a, a + run], height(s as i32 * each + t + 1), self.floor);
            }
            step(side, [core, core + wide], height((s as i32 + 1) * each), self.floor);
        }
        let top = (bottom + 1 + sides) % 4;
        step(top, [-core, core], high, self.floor);
        // The end of the landing, before the drop.
        let (o, w) = (WAYS[top as usize], WAYS[(top as usize + 1) % 4]);
        let rail = if self.whole { 1.0 } else { 0.25 };
        let p = [0, 1].map(|k| at[k] + w[k] * core + o[k] * core);
        let q = [0, 1].map(|k| at[k] + w[k] * (core + rail) + o[k] * (core + wide));
        out.inside.push(solid(
            [p[0].min(q[0]), high - 0.5, p[1].min(q[1])],
            [p[0].max(q[0]), high + 1.0, p[1].max(q[1])],
            self.wall,
        ));
        out.inside.push(solid(
            [at[0] - core, low - self.th, at[1] - core],
            [at[0] + core, high + 1.0, at[1] + core],
            self.wall,
        ));
        top
    }

    /// The side of a well below whose stairs arrive at side `top`.
    fn bottom_for(&self, top: u8, height: f32) -> u8 {
        let turn = (self.sides(height) + 1) % 4;
        (top + 4 - turn) % 4
    }

    /// Grow a floor of `want` rooms from the well at its start, whose way
    /// out is `side`; with `on`, end in another well. Rooms, and the side
    /// at which one enters that well.
    fn grow_floor(&self, start: [i32; 2], side: u8, want: u32, on: bool, rng: &mut Rng) -> (Vec<Cell>, u8) {
        let step = |c: [i32; 2], s: u8| [c[0] + WAYS[s as usize][0] as i32, c[1] + WAYS[s as usize][1] as i32];
        let mut cells = vec![Cell {
            at: start,
            half: [WELL; 2],
            well: true,
            links: vec![1],
        }];
        cells.push(Cell {
            at: step(start, side),
            half: self.half(rng),
            well: false,
            links: vec![0],
        });
        let spread = self.rule.spread();
        while (cells.len() as u32) <= want {
            // Half the time on from the newest room: long ways, not a blob.
            let from = if rng.unit() < 0.5 {
                cells.len() - 1
            } else {
                1 + rng.below(cells.len() - 1)
            };
            let turn = rng.below(4) as u8;
            // Within the spread, or back towards it.
            let far = |c: [i32; 2]| c[0].abs().max(c[1].abs());
            let limit = far(cells[from].at).max(spread);
            let next = (0..4)
                .map(|k| step(cells[from].at, (turn + k) % 4))
                .find(|c| far(*c) <= limit && cells.iter().all(|o| o.at != *c));
            let Some(at) = next else { continue };
            let i = cells.len();
            cells[from].links.push(i);
            cells.push(Cell {
                at,
                half: self.half(rng),
                well: false,
                links: vec![from],
            });
        }
        // Other ways round.
        for i in 1..cells.len() {
            for s in 0..2 {
                let n = step(cells[i].at, s);
                let j = cells.iter().position(|c| c.at == n && !c.well);
                if let Some(j) = j.filter(|j| !cells[i].links.contains(j))
                    && rng.unit() < self.rule.loops
                {
                    cells[i].links.push(j);
                    cells[j].links.push(i);
                }
            }
        }
        let mut enter = 0;
        if on {
            // The way on down, from the farthest room with a free side.
            let far = steps(&cells);
            let mut order: Vec<usize> = (1..cells.len()).collect();
            order.sort_by_key(|i| (std::cmp::Reverse(far[*i]), *i));
            let free = order.iter().find_map(|i| {
                (0..4).find_map(|s| {
                    let c = step(cells[*i].at, s);
                    cells.iter().all(|o| o.at != c).then_some((*i, s, c))
                })
            });
            // The outermost room always has a free side.
            let (i, s, at) = free.expect("a finite floor has a rim");
            let j = cells.len();
            cells[i].links.push(j);
            cells.push(Cell {
                at,
                half: [WELL; 2],
                well: true,
                links: vec![i],
            });
            enter = (s + 2) % 4;
        }
        (cells, enter)
    }
}

/// Rooms between each room and the first.
fn steps(cells: &[Cell]) -> Vec<u32> {
    let mut far = vec![u32::MAX; cells.len()];
    far[0] = 0;
    let mut open = std::collections::VecDeque::from([0]);
    while let Some(i) = open.pop_front() {
        for &j in &cells[i].links {
            if far[j] == u32::MAX {
                far[j] = far[i] + 1;
                open.push_back(j);
            }
        }
    }
    far
}

impl Places {
    /// Dig a site's dungeon. Returns the ground its way in takes up.
    pub(super) fn dig(&self, site: &Site, rule: &Dungeon<u16>, rng: &mut Rng, layout: &mut Layout) -> Rect {
        let whole = self.whole;
        let off = if whole { 0.5 } else { 0.0 };
        let mut half_corridor = (rule.corridor_m * 2.0).floor() * 0.25;
        if whole {
            half_corridor = ((rule.corridor_m - 1.0) * 0.5).floor().max(0.0) + 0.5;
        }
        let plan = Plan {
            rule,
            whole,
            th: if whole { 1.0 } else { 0.5 },
            at: site.at.map(|v| v.floor() + off),
            side: rule.side(),
            wall: rule.wall.unwrap_or(id::ROCK),
            floor: rule.floor.unwrap_or(id::CONCRETE),
            light: (!rule.dark).then_some(rule.light.unwrap_or(id::WINDOW)),
            half_corridor,
        };
        let high = if whole { rule.height_m.ceil() } else { rule.height_m };
        let drop = high + 2.0 * plan.th + 1.0;

        // The plan of every floor, from above.
        let mut floors: Vec<Vec<Cell>> = Vec::new();
        let first = rng.below(4) as u8;
        let (mut start, mut side) = ([0, 0], first);
        for f in 0..rule.floors {
            let on = f + 1 < rule.floors;
            let (cells, enter) = plan.grow_floor(start, side, rng.count(rule.rooms), on, rng);
            if on {
                start = cells[cells.len() - 1].at;
                side = plan.bottom_for(enter, drop);
            }
            floors.push(cells);
        }

        // Deep enough under every bit of ground above.
        let mut low = site.level;
        for c in floors.iter().flatten() {
            let m = plan.middle(c.at);
            for d in [[0.0, 0.0], [0.5, 0.5], [-0.5, 0.5], [0.5, -0.5], [-0.5, -0.5]] {
                let p = [m[0] + d[0] * plan.side, m[1] + d[1] * plan.side];
                low = low.min(self.drained(self.wet(p), self.rough(p)));
            }
        }
        let top = (low - rule.cover_m - high - plan.th).floor();

        let mut out = Boxes::default();
        let mut seen = 0;
        let mut before = 0;
        for (f, cells) in floors.iter().enumerate() {
            let y = top - f as f32 * drop;
            let far = steps(cells);
            // A well between floors is a room of both; keep it once.
            let index = |i: usize| if f > 0 { seen + i - 1 } else { i };
            let above = seen.wrapping_sub(1);
            let farthest = (1..cells.len()).filter(|i| !cells[*i].well).max_by_key(|i| (far[*i], *i));
            for (i, c) in cells.iter().enumerate() {
                let m = plan.middle(c.at);
                let lo = [m[0] - c.half[0], y, m[1] - c.half[1]];
                let hi = [m[0] + c.half[0], y + high, m[1] + c.half[1]];
                let links = c
                    .links
                    .iter()
                    .map(|j| if *j == 0 && f > 0 { above } else { index(*j) })
                    .collect::<Vec<_>>();
                if i == 0 && f > 0 {
                    layout.rooms[above].links.extend(links);
                } else {
                    let last = f + 1 == floors.len() && Some(i) == farthest;
                    layout.rooms.push(Room {
                        role: match () {
                            _ if c.well => "stairs",
                            _ if last => "last",
                            _ if f == 0 && i == 1 => "first",
                            _ => "room",
                        },
                        floor: f as u32,
                        lo,
                        hi,
                        links,
                        steps: before + far[i],
                    });
                }
                // Wells are hollowed out from below.
                if !(c.well && i > 0) {
                    if i > 0 {
                        plan.hall(lo, hi, &mut out);
                        plan.lamp(m, hi[1], 0.5, &mut out);
                    }
                } else {
                    let t = plan.th;
                    out.lay.push(solid(lo.map(|v| v - t), hi.map(|v| v + t), plan.wall));
                    out.hollow.push(solid(lo, hi, 0));
                    plan.lamp(m, hi[1], 0.5, &mut out);
                }
                // Corridors, each once.
                for &j in c.links.iter().filter(|j| **j > i) {
                    plan.corridor(c, &cells[j], y, high, &mut out);
                }
            }
            // The stairs down to this floor.
            let well = plan.middle(cells[0].at);
            let up = if f == 0 { site.level } else { y + drop };
            let t = plan.th;
            let box_of = |r: f32, a: f32, b: f32| ([well[0] - r, a, well[1] - r], [well[0] + r, b, well[1] + r]);
            let (lo, hi) = box_of(WELL + t, y - t, up);
            out.lay.push(solid(lo, hi, plan.wall));
            let (lo, hi) = box_of(WELL, y, up);
            out.hollow.push(solid(lo, hi, 0));
            let (lo, hi) = box_of(WELL, y - t, y);
            out.inside.push(solid(lo, hi, plan.floor));
            let bottom = WAYS
                .iter()
                .position(|w| {
                    let d = cells[1].at[0] - cells[0].at[0];
                    let e = cells[1].at[1] - cells[0].at[1];
                    w[0] as i32 == d && w[1] as i32 == e
                })
                .unwrap_or(0) as u8;
            let arrive = plan.climb(well, y, up, bottom, &mut out);
            if f == 0 {
                self.porch(&plan, well, up, arrive, &mut out, layout);
            }
            before += far.iter().zip(cells).filter(|(_, c)| c.well).map(|(s, _)| *s).max().unwrap_or(0);
            seen += cells.len() - usize::from(f > 0);
        }
        layout.edits.extend(out.lay);
        layout.edits.extend(out.hollow);
        layout.edits.extend(out.inside);

        // What stands in the rooms.
        for (k, piece) in rule.pieces.iter().enumerate() {
            let mut rng = Rng::new(rng.next(), &[k as i32]);
            for i in 0..layout.rooms.len() {
                let r = layout.rooms[i].clone();
                let fits = match piece.rooms {
                    Which::All => r.role != "stairs",
                    Which::First => r.role == "first",
                    Which::Last => r.role == "last",
                    Which::Middle => r.role == "room",
                };
                if !fits || rng.unit() >= piece.chance {
                    continue;
                }
                for n in 0..rng.count(piece.count) {
                    let found = self.furnish(&plan, &r, piece, &mut rng, layout);
                    if !found && n < piece.count[0] {
                        let tag = if piece.tag.is_empty() { &piece.prefabs[0] } else { &piece.tag };
                        match layout.missing.iter_mut().find(|m| m.0 == *tag) {
                            Some(m) => m.1 += 1,
                            None => layout.missing.push((tag.clone(), 1)),
                        }
                    }
                }
            }
        }
        grow((well_middle(&plan), well_middle(&plan)), WELL + plan.th + 1.5)
    }

    /// A low wall around the way in, open where the stairs arrive, and a
    /// roof on posts.
    fn porch(&self, plan: &Plan, at: P2, ground: f32, open: u8, out: &mut Boxes, layout: &mut Layout) {
        let (t, r) = (plan.th, WELL + plan.th);
        let box_of = |r: f32, a: f32, b: f32| ([at[0] - r, a, at[1] - r], [at[0] + r, b, at[1] + r]);
        let (lo, hi) = box_of(r, ground, ground + 3.0);
        out.lay.push(solid(lo, hi, plan.wall));
        let (lo, hi) = box_of(r + 0.25 * f32::from(u8::from(!plan.whole)), ground + 3.0, ground + 3.0 + t);
        out.lay.push(solid(lo, hi, plan.wall));
        let (lo, hi) = box_of(WELL, ground, ground + 3.0);
        out.hollow.push(solid(lo, hi, 0));
        // Between the posts the wall is a metre high.
        let gap = r - 2.0 * t;
        for w in &WAYS[..2] {
            let wide = [0, 1].map(|k| if w[k] != 0.0 { r } else { gap });
            out.hollow.push(solid(
                [at[0] - wide[0], ground + 1.0, at[1] - wide[1]],
                [at[0] + wide[0], ground + 3.0, at[1] + wide[1]],
                0,
            ));
        }
        let (o, w) = (WAYS[open as usize], WAYS[(open as usize + 1) % 4]);
        let door = plan.stairs().0.max(plan.half_corridor.min(1.0));
        let p = [0, 1].map(|k| at[k] - w[k] * door + o[k] * WELL);
        let q = [0, 1].map(|k| at[k] + w[k] * door + o[k] * r);
        out.hollow.push(solid(
            [p[0].min(q[0]), ground, p[1].min(q[1])],
            [p[0].max(q[0]), ground + 3.0, p[1].max(q[1])],
            0,
        ));
        layout.way_in = Some([at[0] + o[0] * (r + 0.8), ground, at[1] + o[1] * (r + 0.8)]);
    }

    /// Put one piece into a room. False when there is no place for it.
    fn furnish(&self, plan: &Plan, r: &Room, piece: &RoomPiece, rng: &mut Rng, layout: &mut Layout) -> bool {
        let prefab = &piece.prefabs[rng.below(piece.prefabs.len())];
        let mid = [(r.lo[0] + r.hi[0]) * 0.5, (r.lo[2] + r.hi[2]) * 0.5];
        let half = [(r.hi[0] - r.lo[0]) * 0.5, (r.hi[2] - r.lo[2]) * 0.5];
        for _ in 0..24 {
            let s = rng.below(4);
            let want = ((s + 2) % 4) as u8;
            let size = self.footprint(prefab, piece.front, want).map(|v| v * 0.5);
            let (o, w) = (WAYS[s], WAYS[(s + 1) % 4]);
            // How far from the middle it can go, outwards and aside.
            let room = [0, 1].map(|k| half[k] - size[k]);
            if room[0] < 0.0 || room[1] < 0.0 {
                return false;
            }
            let out = room[0] * o[0].abs() + room[1] * o[1].abs();
            let aside = room[0] * w[0].abs() + room[1] * w[1].abs();
            let own = size[0] * w[0].abs() + size[1] * w[1].abs();
            let sign = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let (a, b) = match piece.spot {
                Spot::Centre => (0.0, 0.0),
                Spot::Corner => (out, aside * sign),
                Spot::Wall => {
                    // Beside the doorways, which are in the middle.
                    let clear = plan.half_corridor + own + 0.2;
                    if aside < clear {
                        continue;
                    }
                    (out, rng.between(clear, aside) * sign)
                }
            };
            let at = [mid[0] + o[0] * a + w[0] * b, mid[1] + o[1] * a + w[1] * b];
            let area = ([at[0] - size[0], at[1] - size[1]], [at[0] + size[0], at[1] + size[1]]);
            let near = |p: &super::Placed| (p.at[1] - r.lo[1]).abs() < 1.0 && overlap(grow(p.area, 0.1), area);
            if layout.pieces.iter().any(near) {
                continue;
            }
            self.put(prefab, &piece.tag, piece.front, want, [at[0], r.lo[1], at[1]], layout);
            return true;
        }
        false
    }
}

fn well_middle(plan: &Plan) -> P2 {
    plan.middle([0, 0])
}

impl Plan<'_> {
    fn corridor(&self, a: &Cell, b: &Cell, y: f32, high: f32, out: &mut Boxes) {
        let (p, q) = (self.middle(a.at), self.middle(b.at));
        let d = [0, 1].map(|k| (b.at[k] - a.at[k]) as f32);
        // From inside one room to inside the other, but never into a well's
        // stairs.
        let from = |c: &Cell, m: P2, sign: f32| {
            let k = usize::from(d[1] != 0.0);
            let off = if c.well { c.half[k] } else { c.half[k] - 0.5 };
            [0, 1].map(|i| m[i] + d[i] * sign * off)
        };
        let (s, e) = (from(a, p, 1.0), from(b, q, -1.0));
        let h = self.half_corridor;
        let wide = [0, 1].map(|k| if d[k] != 0.0 { 0.0 } else { h });
        let lo = [s[0].min(e[0]) - wide[0], y, s[1].min(e[1]) - wide[1]];
        let hi = [s[0].max(e[0]) + wide[0], y + high.min(DOORWAY), s[1].max(e[1]) + wide[1]];
        // Through the walls of wells, whose insides are hollow already.
        self.hall(lo, hi, out);
        let mid = [(lo[0] + hi[0]) * 0.5, (lo[2] + hi[2]) * 0.5];
        self.lamp(mid, hi[1], 0.25, out);
    }
}
