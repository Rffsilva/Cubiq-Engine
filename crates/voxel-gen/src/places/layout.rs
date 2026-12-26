//! What stands in a site: prefabs around its square, clear of the roads and
//! of each other, doors to the middle; paths to the doors; and its dungeon.

use std::sync::Arc;

use glam::{DVec3, IVec3};

use super::dungeon::Room;
use super::{Area, Faces, P2, Piece, Places, Rect, Rng, Side, Site, along, dir, dist, grow, overlap, sub, to_segment};
use crate::edits::{Edit, EditMode, Placement, Shape};

/// Metres a voxel.
const VS: f32 = 0.0625;
/// Voxels in a whole block.
const BLOCK: i32 = 16;
/// Spots tried for each piece.
const TRIES: u32 = 40;

/// A prefab a site placed.
#[derive(Clone, Debug)]
pub struct Placed {
    pub prefab: String,
    pub tag: String,
    /// Middle of its base.
    pub at: [f32; 3],
    /// Quarter turns, as `game.stamp` and stamps count them.
    pub turns: u8,
    /// A point on the ground just before its front.
    pub door: [f32; 3],
    /// Its box on the map.
    pub area: Rect,
    pub height: f32,
}

/// What a site is made of.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub pieces: Vec<Placed>,
    pub rooms: Vec<Room>,
    /// Before the way down to the rooms.
    pub way_in: Option<[f32; 3]>,
    /// Pieces the rules ask for that found no room: tag, how many.
    pub missing: Vec<(String, u32)>,
    /// Paths from doors to the square.
    pub(super) paths: Vec<(P2, P2)>,
    pub(super) edits: Vec<Edit>,
}

/// Quarter turns that bring a prefab's front to `want` (0: +x, 1: +z...).
fn turns(front: Side, want: u8) -> u8 {
    (want + 4 - front as u8) % 4
}

pub(super) const WAYS: [P2; 4] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]];

/// The nearest of the four ways a prefab can look.
fn way(d: P2) -> u8 {
    if d[0].abs() >= d[1].abs() {
        if d[0] >= 0.0 { 0 } else { 2 }
    } else if d[1] >= 0.0 {
        1
    } else {
        3
    }
}

impl Places {
    /// Put a prefab with its base's middle at `at` (as near as the grid
    /// allows), its front looking `want`.
    pub(super) fn put(&self, prefab: &str, tag: &str, front: Side, want: u8, at: [f32; 3], out: &mut Layout) {
        let (placed, edit) = self.stand(prefab, tag, front, want, at);
        out.pieces.push(placed);
        out.edits.push(edit);
    }

    pub(super) fn stand(&self, prefab: &str, tag: &str, front: Side, want: u8, at: [f32; 3]) -> (Placed, Edit) {
        let model = self.models.0[prefab].clone();
        let turns = turns(front, want);
        let place = |origin| Placement {
            origin,
            turns,
            mirror: false,
        };
        let size = place(IVec3::ZERO).placed_size(model.size());
        let grid = if self.whole { BLOCK } else { 1 };
        let snap = |v: f32| (v / VS / grid as f32 + 0.5).floor() as i32 * grid;
        let origin = IVec3::new(
            snap(at[0] - size.x as f32 * VS * 0.5),
            snap(at[1]),
            snap(at[2] - size.z as f32 * VS * 0.5),
        );
        let lo = origin.as_vec3() * VS;
        let hi = (origin + size).as_vec3() * VS;
        let area = ([lo.x, lo.z], [hi.x, hi.z]);
        let mid = [(lo.x + hi.x) * 0.5, (lo.z + hi.z) * 0.5];
        let f = WAYS[want as usize];
        let door = [
            mid[0] + f[0] * ((hi.x - lo.x) * 0.5 + 0.8),
            at[1],
            mid[1] + f[1] * ((hi.z - lo.z) * 0.5 + 0.8),
        ];
        let edit = Edit {
            shape: Shape::Model { model, at: place(origin) },
            mode: EditMode::Stamp { carve_air: false },
            material: 0,
        };
        let placed = Placed {
            prefab: prefab.into(),
            tag: if tag.is_empty() { prefab.into() } else { tag.into() },
            at: [mid[0], lo.y, mid[1]],
            turns,
            door,
            area,
            height: hi.y - lo.y,
        };
        (placed, edit)
    }

    /// Size of a prefab on the map when it looks `want`, metres.
    pub(super) fn footprint(&self, prefab: &str, front: Side, want: u8) -> P2 {
        let s = self.models.0[prefab].size();
        let (x, z) = if turns(front, want) % 2 == 1 { (s.z, s.x) } else { (s.x, s.z) };
        [x as f32 * VS, z as f32 * VS]
    }

    /// What stands in a site.
    pub fn layout(&self, site: &Site) -> Arc<Layout> {
        self.layouts.get(site.id, || Arc::new(self.lay_out(site)))
    }

    fn lay_out(&self, site: &Site) -> Layout {
        let rule = &self.spec.sites[site.id.rule as usize];
        let mut out = Layout::default();
        let mut rng = Rng::new(self.seed, &[0x1a70, site.id.rule as i32, site.id.cell[0], site.id.cell[1]]);
        // Ground that must stay free: roads outside the square, then paths.
        let wide = self.spec.roads.as_ref().map_or(0.0, |r| r.width_m * 0.5 + 0.6);
        let mut lanes: Vec<(P2, P2, f32)> = Vec::new();
        for road in self.roads_in(site.area()) {
            for w in road.points.windows(2) {
                if dist(w[0], site.at).min(dist(w[1], site.at)) < site.radius + 4.0 {
                    lanes.push((w[0], w[1], wide));
                }
            }
        }
        let mut taken: Vec<Rect> = Vec::new();
        if let Some(d) = &rule.dungeon {
            let way_in = self.dig(site, d, &mut rng, &mut out);
            taken.push(way_in);
        }
        let styled = site.style.map(|i| &rule.styles[i as usize].pieces);
        for (k, piece) in rule.pieces.iter().chain(styled.into_iter().flatten()).enumerate() {
            let mut rng = Rng::new(rng.next(), &[k as i32]);
            if rng.unit() >= piece.chance {
                continue;
            }
            let want = rng.count(piece.count);
            let mut short = 0;
            for n in 0..want {
                let prefab = &piece.prefabs[rng.below(piece.prefabs.len())];
                match self.find_spot(site, piece, prefab, &lanes, &taken, &out.pieces, &mut rng) {
                    Some((at, y, way)) => {
                        self.put(prefab, &piece.tag, piece.front, way, [at[0], y - piece.sink_m, at[1]], &mut out);
                        let p = out.pieces.last_mut().expect("just put");
                        p.door[1] = y;
                        taken.push(grow(p.area, piece.gap_m * 0.5));
                        // A path from the door to the square's edge.
                        let home = rule.path.is_some() && piece.area == Area::Ring;
                        if home && piece.faces != Faces::Out {
                            let from = [p.door[0], p.door[2]];
                            let back = sub(from, site.at);
                            let far = dist(from, site.at).max(0.01);
                            let to = along(site.at, back, (rule.square_m / far).min(1.0));
                            out.paths.push((from, to));
                            lanes.push((from, to, 0.8));
                        }
                    }
                    None if n < piece.count[0] => short += 1,
                    None => {}
                }
            }
            if short > 0 {
                let tag = if piece.tag.is_empty() { &piece.prefabs[0] } else { &piece.tag };
                out.missing.push((tag.clone(), short));
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn find_spot(
        &self,
        site: &Site,
        piece: &Piece,
        prefab: &str,
        lanes: &[(P2, P2, f32)],
        taken: &[Rect],
        placed: &[Placed],
        rng: &mut Rng,
    ) -> Option<(P2, f32, u8)> {
        let rule = &self.spec.sites[site.id.rule as usize];
        if piece.area == Area::Waterside {
            return self.at_water(site, piece, prefab, taken, rng);
        }
        let square = rule.square_m;
        let (near, far) = match piece.area {
            Area::Centre => (0.0, square.max(3.0)),
            Area::Square => (square * 0.35, square),
            Area::Ring => (square + 1.0, (site.radius * 0.8).max(square + 2.0)),
            Area::Edge => (site.radius * 0.7, site.radius),
            Area::Anywhere | Area::Waterside => (square, site.radius),
        };
        let inner = matches!(piece.area, Area::Centre | Area::Square);
        for k in 0..TRIES {
            let d = dir(rng.unit());
            // Rings fill from the inside: a village, not a scatter.
            let t = match piece.area {
                Area::Centre => k as f32 / TRIES as f32,
                Area::Ring => (k as f32 + rng.unit()) / TRIES as f32,
                _ => rng.unit(),
            };
            let mut at = along(site.at, d, near + (far - near) * t);
            let want = match piece.faces {
                Faces::Centre => way(sub(site.at, at)),
                Faces::Out => way(sub(at, site.at)),
                Faces::Any => rng.below(4) as u8,
            };
            let size = self.footprint(prefab, piece.front, want);
            if piece.area == Area::Ring {
                // Its front at that distance, not its middle.
                at = along(at, d, size[want as usize % 2] * 0.5);
            }
            let half = size.map(|v| v * 0.5);
            let area = ([at[0] - half[0], at[1] - half[1]], [at[0] + half[0], at[1] + half[1]]);
            let corner = [0, 1].map(|k| (at[k] - site.at[k]).abs() + half[k]);
            if super::dot(corner, corner).sqrt() > site.radius {
                continue;
            }
            let room = grow(area, piece.gap_m * 0.5);
            if taken.iter().any(|t| overlap(*t, room)) {
                continue;
            }
            // Never before a door that is there already.
            if placed.iter().any(|p| {
                let d = [p.door[0], p.door[2]];
                overlap(grow((d, d), 0.6), area)
            }) {
                continue;
            }
            let on_lane = lanes
                .iter()
                .any(|(a, b, wide)| crosses(*a, *b, grow(area, *wide), if inner { Some((site.at, square)) } else { None }));
            if on_lane {
                continue;
            }
            // Its own way out must be free as well.
            let f = WAYS[want as usize];
            let front = along(at, f, size[want as usize % 2] * 0.5 + 0.8);
            if taken.iter().any(|t| overlap(*t, (front, front))) {
                continue;
            }
            if rule.path.is_some() && !inner && piece.faces == Faces::Centre {
                let far = dist(front, site.at).max(0.01);
                let to = along(site.at, sub(front, site.at), (square / far).min(1.0));
                if placed.iter().any(|p| crosses(front, to, grow(p.area, 0.6), None)) {
                    continue;
                }
            }
            if self.wet(at).is_some_and(|w| w.off < half[0].max(half[1]) + 1.0) {
                continue;
            }
            return Some((at, site.level, want));
        }
        None
    }

    /// Out over the edge of the river the site stands at.
    fn at_water(&self, site: &Site, piece: &Piece, prefab: &str, taken: &[Rect], rng: &mut Rng) -> Option<(P2, f32, u8)> {
        let (river, level) = site.water?;
        let want = way(sub(river, site.at));
        let f = WAYS[want as usize];
        let aside = [-f[1], f[0]];
        let size = self.footprint(prefab, piece.front, want);
        let (deep, half) = (size[want as usize % 2], size.map(|v| v * 0.5));
        for k in 0..TRIES {
            let from = along(site.at, aside, (rng.unit() - 0.5) * site.radius * (0.4 + k as f32 / TRIES as f32));
            let reach = site.radius * 2.0;
            let edge = (0..(reach * 2.0) as i32).find_map(|i| {
                let p = along(from, f, i as f32 * 0.5);
                self.wet(p).filter(|w| w.off <= 0.0).map(|_| p)
            });
            let Some(edge) = edge else { continue };
            // A quarter of it on land.
            let at = along(edge, f, deep * 0.25);
            let area = ([at[0] - half[0], at[1] - half[1]], [at[0] + half[0], at[1] + half[1]]);
            if taken.iter().any(|t| overlap(*t, grow(area, piece.gap_m * 0.5))) {
                continue;
            }
            return Some((at, self.settle(level + 0.5), want));
        }
        None
    }
}

/// Whether the line from `a` to `b` runs through a box, looked at every
/// half metre. The part inside a circle does not count.
fn crosses(a: P2, b: P2, area: Rect, but: Option<(P2, f32)>) -> bool {
    let n = (dist(a, b) * 2.0).ceil().max(1.0) as i32;
    (0..=n).any(|i| {
        let p = along(a, sub(b, a), i as f32 / n as f32);
        let free = but.is_some_and(|(c, r)| dist(c, p) < r);
        !free && overlap((p, p), area)
    })
}

impl Layout {
    /// A free spot near the middle, for players to start on.
    pub(super) fn open_spot(&self, site: &Site) -> P2 {
        let free = |p: P2| !self.pieces.iter().any(|q| overlap(grow(q.area, 1.0), (p, p))) && self.rooms.is_empty();
        for r in 0..(site.radius as i32).max(1) {
            for k in 0..8 {
                let p = along(site.at, dir(k as f32 / 8.0 + 0.0625), r as f32 + 0.5);
                if free(p) {
                    return p;
                }
            }
        }
        along(site.at, [1.0, 0.0], site.radius)
    }

    /// Distance to the nearest path between a door and the square.
    pub(super) fn path_near(paths: &[(P2, P2)], p: P2) -> f32 {
        paths.iter().map(|(a, b)| to_segment(p, *a, *b).0).fold(f32::MAX, f32::min)
    }

    /// The edits that reach into a box of the world.
    pub(super) fn edits_in(&self, lo: DVec3, hi: DVec3) -> impl Iterator<Item = &Edit> {
        self.edits.iter().filter(move |e| {
            let (a, b) = e.shape.bounds();
            a.cmple(hi).all() && b.cmpge(lo).all()
        })
    }
}
