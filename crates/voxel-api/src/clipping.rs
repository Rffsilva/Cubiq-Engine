//! Parts that go into other models, and how far apart named ones are, in a
//! running game: the scene-wide form of Kata's `through_body`. Bodies are
//! taken as their rig's voxel parts (the smooth skin is made from the same
//! text and sits on them), things as their prefab, all posed as everyone
//! sees them (clip, reach, look, feet: [`super::act`]).

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DQuat, DVec3, IVec3};
use schemars::JsonSchema;
use serde::Serialize;
use voxel_gen::VoxelModel;
use voxel_sim::Sim;

use super::act::{Cast, SimCast, act};
use crate::session::Session;

/// A model made ready to test against: what is inside it (closed shells
/// filled), how deep each inside voxel lies, and its outer voxels.
pub struct Shape {
    size: IVec3,
    /// Voxels to the outside (0: outside).
    depth: Vec<u16>,
    /// Inside voxels with the outside next to them, and which way that is
    /// (their outer corner or face is where they end).
    surface: Vec<(IVec3, IVec3)>,
}

impl Shape {
    pub fn new(m: &VoxelModel) -> Self {
        let size = m.size();
        let n = (size.x * size.y * size.z).max(0) as usize;
        let index = |v: IVec3| (v.x + size.x * (v.y + size.y * v.z)) as usize;
        let inside_box = |v: IVec3| v.cmpge(IVec3::ZERO).all() && v.cmplt(size).all();
        let solid = |v: IVec3| m.get(v).is_some_and(|c| c != 0);
        const SIDES: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];
        // The outside: empty voxels that the box's sides reach.
        let mut outside = vec![false; n];
        let mut todo = Vec::new();
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    let v = IVec3::new(x, y, z);
                    let edge = x == 0 || y == 0 || z == 0 || x == size.x - 1 || y == size.y - 1 || z == size.z - 1;
                    if edge && !solid(v) {
                        outside[index(v)] = true;
                        todo.push(v);
                    }
                }
            }
        }
        while let Some(v) = todo.pop() {
            for s in SIDES {
                let w = v + s;
                if inside_box(w) && !outside[index(w)] && !solid(w) {
                    outside[index(w)] = true;
                    todo.push(w);
                }
            }
        }
        // How deep: steps from the outside (or the box's sides).
        let mut depth = vec![0u16; n];
        let mut ring = Vec::new();
        for z in 0..size.z {
            for y in 0..size.y {
                for x in 0..size.x {
                    let v = IVec3::new(x, y, z);
                    if outside[index(v)] {
                        continue;
                    }
                    if SIDES.iter().any(|s| !inside_box(v + *s) || outside[index(v + *s)]) {
                        depth[index(v)] = 1;
                        ring.push(v);
                    }
                }
            }
        }
        let surface = ring
            .iter()
            .map(|v| {
                let out: IVec3 = SIDES.iter().filter(|s| !inside_box(*v + **s) || outside[index(*v + **s)]).sum();
                (*v, out.clamp(IVec3::NEG_ONE, IVec3::ONE))
            })
            .collect();
        let mut d = 1u16;
        while !ring.is_empty() {
            d = d.saturating_add(1);
            let mut next = Vec::new();
            for v in ring {
                for s in SIDES {
                    let w = v + s;
                    if inside_box(w) && !outside[index(w)] && depth[index(w)] == 0 {
                        depth[index(w)] = d;
                        next.push(w);
                    }
                }
            }
            ring = next;
        }
        Shape { size, depth, surface }
    }

    fn depth_at(&self, v: IVec3) -> u16 {
        if v.cmpge(IVec3::ZERO).all() && v.cmplt(self.size).all() {
            self.depth[(v.x + self.size.x * (v.y + self.size.y * v.z)) as usize]
        } else {
            0
        }
    }
}

/// Models made ready once for a whole check.
#[derive(Default)]
pub struct Shapes(HashMap<String, Option<(Arc<Shape>, f64)>>);

impl Shapes {
    fn get(&mut self, s: &Session, name: &str) -> Option<(Arc<Shape>, f64)> {
        self.0
            .entry(name.to_string())
            .or_insert_with(|| {
                let (_, m, vs) = s.prefab_object(name).ok()?;
                Some((Arc::new(Shape::new(&m)), vs))
            })
            .clone()
    }
}

/// One model where it stands now.
pub struct Solid {
    pub entity: u32,
    /// "man.hand_r", "bowl", "#12" for one without a name.
    pub label: String,
    shape: Arc<Shape>,
    centre: DVec3,
    turn: DQuat,
    /// Metres a voxel.
    cell: f64,
    radius: f64,
}

impl Solid {
    fn world(&self, v: DVec3) -> DVec3 {
        let half = self.shape.size.as_dvec3() * 0.5;
        self.centre + self.turn * ((v - half) * self.cell)
    }

    /// Metres a point lies inside it (0: outside): to the nearest way out
    /// straight along one of its sides, to the very face of the voxel
    /// there, so a coarse model still measures to the millimetre.
    fn inside(&self, p: DVec3) -> f64 {
        let half = self.shape.size.as_dvec3() * 0.5;
        let q = self.turn.inverse() * (p - self.centre) / self.cell + half;
        let v = q.floor().as_ivec3();
        if self.shape.depth_at(v) == 0 {
            return 0.0;
        }
        let mut near = f64::MAX;
        for axis in 0..3 {
            for sign in [1, -1] {
                let mut w = v;
                let mut k = 0;
                while self.shape.depth_at(w) != 0 && k < 4096 {
                    w[axis] += sign;
                    k += 1;
                }
                // The face between the last inside voxel and the first out.
                let face = if sign > 0 { w[axis] as f64 } else { (w[axis] + 1) as f64 };
                near = near.min((face - q[axis]).abs());
            }
        }
        near * self.cell
    }

    /// Points on its outside, at most `most` of them, spread over it.
    fn points(&self, most: usize) -> impl Iterator<Item = DVec3> + '_ {
        let every = self.shape.surface.len().div_ceil(most.max(1)).max(1);
        // A hair inside its outer face, so that touching is not counted.
        self.shape
            .surface
            .iter()
            .step_by(every)
            .map(|(v, out)| self.world(v.as_dvec3() + 0.5 + out.as_dvec3() * 0.49))
    }
}

/// Every entity's models as they stand at game time `t`: each part of a
/// rig on its own, the prefab of a thing. Hidden entities are left out.
pub fn solids(s: &Session, sim: &Sim, t: f64, shapes: &mut Shapes) -> Vec<Solid> {
    let cast = SimCast::new(s, sim, t);
    let mut out = Vec::new();
    for (id, e) in &sim.entities {
        if e.hidden() {
            continue;
        }
        let Some(mut a) = cast.actor(id.0) else { continue };
        act(&cast, &mut a, t, |_| {});
        let name = if e.name.is_empty() { format!("#{}", id.0) } else { e.name.clone() };
        let mut placed: Vec<(String, String, DVec3, DQuat)> = Vec::new();
        match &a.figure {
            Some((rig, local)) => {
                for (p, at) in rig.parts.iter().zip(rig.pose(local)) {
                    placed.push((format!("{name}.{}", p.name), p.model.clone(), a.world(at.centre), a.turn() * at.rot));
                }
            }
            None => {
                let Some(model) = e.model.as_deref() else { continue };
                let Some((shape, vs)) = shapes.get(s, model) else { continue };
                let up = if a.rot.is_some() { 0.0 } else { shape.size.y as f64 * vs * 0.5 };
                placed.push((name, model.to_string(), a.world(DVec3::Y * up), a.turn()));
            }
        }
        for (label, model, centre, turn) in placed {
            if let Some((shape, vs)) = shapes.get(s, &model) {
                let cell = vs * a.scale;
                let radius = shape.size.as_dvec3().length() * 0.5 * cell;
                out.push(Solid {
                    entity: id.0,
                    label,
                    shape,
                    centre,
                    turn,
                    cell,
                    radius,
                });
            }
        }
    }
    out
}

/// A part in another model at one moment.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Into {
    /// The part that goes in ("man.hand_r").
    pub part: String,
    /// What it goes into ("bowl", "table.top").
    pub into: String,
    /// Metres it is in, at its deepest.
    pub depth: f64,
    /// Where, metres.
    pub at: [f64; 3],
}

/// Which models of different entities go into each other more than
/// `least` metres. `keep` says which solids to look at (both of a pair
/// must pass).
pub fn intos(all: &[Solid], least: f64, keep: impl Fn(&Solid) -> bool) -> Vec<Into> {
    const POINTS: usize = 6000;
    let mut out = Vec::new();
    for (i, a) in all.iter().enumerate() {
        if !keep(a) {
            continue;
        }
        for b in &all[i + 1..] {
            if a.entity == b.entity || !keep(b) || a.centre.distance(b.centre) > a.radius + b.radius {
                continue;
            }
            // The deepest point of one in the other is on its outside.
            let deepest = |x: &Solid, y: &Solid| {
                x.points(POINTS)
                    .map(|p| (y.inside(p), p))
                    .max_by(|m, n| m.0.total_cmp(&n.0))
                    .unwrap_or((0.0, x.centre))
            };
            let (ab, bc) = (deepest(a, b), deepest(b, a));
            // The smaller one is the one that goes in.
            let (part, into, (depth, at)) = if a.radius <= b.radius {
                (a, b, ab.max_by(bc))
            } else {
                (b, a, bc.max_by(ab))
            };
            if depth > least {
                out.push(Into {
                    part: part.label.clone(),
                    into: into.label.clone(),
                    depth: (depth * 1000.0).round() / 1000.0,
                    at: (at * 1000.0).round().to_array().map(|v| v / 1000.0),
                });
            }
        }
    }
    out.sort_by(|x, y| y.depth.total_cmp(&x.depth));
    out
}

trait Deeper {
    fn max_by(self, o: Self) -> Self;
}

impl Deeper for (f64, DVec3) {
    fn max_by(self, o: Self) -> Self {
        if o.0 > self.0 { o } else { self }
    }
}

/// Metres between the nearest outer points of models labelled `a` and `b`
/// (an entity's name stands for all its parts); in each other: minus how
/// deep. None: there is no such model.
pub fn gap(all: &[Solid], a: &str, b: &str) -> Option<f64> {
    let pick = |l: &str| -> Vec<&Solid> { all.iter().filter(|s| labelled(s, l)).collect() };
    let (xs, ys) = (pick(a), pick(b));
    if xs.is_empty() || ys.is_empty() {
        return None;
    }
    let mut near = f64::MAX;
    let mut deep = 0.0f64;
    for x in &xs {
        for y in &ys {
            if std::ptr::eq(*x, *y) {
                continue;
            }
            for p in x.points(3000) {
                deep = deep.max(y.inside(p));
            }
            for q in y.points(3000) {
                deep = deep.max(x.inside(q));
            }
            if x.centre.distance(y.centre) - x.radius - y.radius > near {
                continue;
            }
            let ps: Vec<DVec3> = x.points(1500).collect();
            for q in y.points(1500) {
                for p in &ps {
                    near = near.min(p.distance(q));
                }
            }
        }
    }
    if deep > 0.0 {
        return Some(-(deep * 1000.0).round() / 1000.0);
    }
    Some((near.max(0.0) * 1000.0).round() / 1000.0)
}

/// Whether a label names this model: the whole label, the entity's name
/// (all its parts), or "#id".
pub fn labelled(s: &Solid, l: &str) -> bool {
    s.label == l || s.label.split('.').next() == Some(l) || l.strip_prefix('#').and_then(|n| n.parse().ok()) == Some(s.entity)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(size: IVec3, hollow: bool) -> Arc<Shape> {
        let n = (size.x * size.y * size.z) as usize;
        let mut v = vec![1u16; n];
        if hollow {
            // A closed box with walls one voxel thick.
            for z in 1..size.z - 1 {
                for y in 1..size.y - 1 {
                    for x in 1..size.x - 1 {
                        v[(x + size.x * (y + size.y * z)) as usize] = 0;
                    }
                }
            }
        }
        Arc::new(Shape::new(&VoxelModel::new(size, v).unwrap()))
    }

    fn solid(shape: Arc<Shape>, entity: u32, label: &str, centre: DVec3, cell: f64) -> Solid {
        let radius = shape.size.as_dvec3().length() * 0.5 * cell;
        Solid {
            entity,
            label: label.into(),
            shape,
            centre,
            turn: DQuat::IDENTITY,
            cell,
            radius,
        }
    }

    #[test]
    fn depth_is_measured_to_the_millimetre_and_closed_shells_are_full() {
        // A box of 0.4 m in coarse 10 cm voxels, its middle at the origin.
        let b = solid(block(IVec3::splat(4), true), 1, "box", DVec3::ZERO, 0.1);
        assert!((b.inside(DVec3::new(0.0, 0.17, 0.0)) - 0.03).abs() < 1e-9);
        assert!((b.inside(DVec3::ZERO) - 0.2).abs() < 1e-9, "the hollow inside counts");
        assert_eq!(b.inside(DVec3::new(0.0, 0.21, 0.0)), 0.0);
        // A finger of 2 cm voxels poking 5 cm into its top.
        let f = solid(
            block(IVec3::new(1, 10, 1), false),
            2,
            "man.finger",
            DVec3::new(0.05, 0.25, 0.05),
            0.02,
        );
        let found = intos(&[b, f], 0.01, |_| true);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].part.as_str(), found[0].into.as_str()), ("man.finger", "box"));
        assert!((found[0].depth - 0.05).abs() < 0.011, "{found:?}");
    }

    #[test]
    fn named_pairs_give_their_gap() {
        let a = solid(block(IVec3::splat(2), false), 1, "man.hand_r", DVec3::ZERO, 0.05);
        let b = solid(block(IVec3::splat(2), false), 2, "bowl", DVec3::new(0.3, 0.0, 0.0), 0.05);
        let all = [a, b];
        let g = gap(&all, "man.hand_r", "bowl").unwrap();
        assert!((g - 0.2).abs() < 0.003, "{g}");
        assert_eq!(gap(&all, "man", "bowl"), Some(g), "a name stands for all its parts");
        assert!(gap(&all, "man", "cup").is_none());
        assert!(intos(&all, 0.0, |_| true).is_empty());
    }
}
