//! The model as voxels.

use std::collections::HashMap;

use glam::{IVec3, Vec3};

use crate::field::{Field, Paint};
use crate::mesh::Mesh;
use crate::model::Model;

/// Filled cells of a model (or of one part of it).
#[derive(Clone, Debug)]
pub struct Voxels {
    /// Edge of a cell in metres.
    pub cell: f32,
    /// Place of the corner of cell 0,0,0.
    pub origin: Vec3,
    pub size: IVec3,
    /// Colour and part of each filled cell.
    pub cells: Vec<(IVec3, Paint, u32)>,
}

/// Fills cells of `cell` metres. `paint` false leaves colours plain grey.
pub fn voxels(model: &Model, cell: f32, finish: bool) -> Voxels {
    voxels_in(model, cell, finish, &[])
}

/// Like [`voxels`], but only cells with their middle in one of the boxes
/// `within` (none: everywhere).
pub fn voxels_in(model: &Model, cell: f32, finish: bool, within: &[(Vec3, Vec3)]) -> Voxels {
    let f = Field::new(model);
    let lo = (f.lo / cell).floor().as_ivec3() - IVec3::ONE;
    let hi = (f.hi / cell).ceil().as_ivec3() + IVec3::ONE;
    let size = hi - lo;
    let slices: Vec<i32> = (0..size.y).collect();
    let rows = crate::mesh::spread(slices, |y| {
        let mut out = Vec::new();
        let yy = (lo.y + y) as f32 * cell + cell * 0.5;
        let here: Vec<&crate::field::Group> = f.groups.iter().filter(|g| g.lo.y <= yy + cell && g.hi.y >= yy - cell).collect();
        if here.is_empty() {
            return out;
        }
        for z in 0..size.z {
            let zz = (lo.z + z) as f32 * cell + cell * 0.5;
            // The stretches of this row to fill.
            let row: Vec<(f32, f32)> = within
                .iter()
                .filter(|b| b.0.y <= yy && yy <= b.1.y && b.0.z <= zz && zz <= b.1.z)
                .map(|b| (b.0.x, b.1.x))
                .collect();
            if row.is_empty() && !within.is_empty() {
                continue;
            }
            let mut x = 0;
            let mut last = None;
            while x < size.x {
                let p = Vec3::new((lo.x + x) as f32 * cell + cell * 0.5, yy, zz);
                if !within.is_empty() && !row.iter().any(|r| r.0 <= p.x && p.x <= r.1) {
                    x += 1;
                    continue;
                }
                let mut best = (1e9f32, None);
                for g in &here {
                    let away = (g.lo - p).max(p - g.hi).max(Vec3::ZERO).length();
                    if away < best.0 {
                        // Thin things may slip between the middles of cells.
                        let hit = f.at(g, p);
                        let d = hit.d - if g.thin < cell * 1.2 { cell * 0.35 } else { 0.0 };
                        if d < best.0 {
                            best = (d, Some((*g, hit)));
                        }
                    }
                }
                if let (d, Some((g, hit))) = best
                    && d < 0.0
                {
                    // Deep inside nobody sees the colour: the last one does.
                    let (c, item) = match last {
                        Some(c) if d < -1.5 * cell => (c, hit.item),
                        _ => {
                            let (c, item) = f.block(g, p, cell);
                            let e = cell * 0.5;
                            let slope = |v: Vec3| f.at(g, p + v * e).d - hit.d;
                            let n = || Vec3::new(slope(Vec3::X), slope(Vec3::Y), slope(Vec3::Z)).normalize_or(Vec3::Y);
                            (if finish { f.finish(c, p, n()) } else { c }, item)
                        }
                    };
                    last = Some(c);
                    out.push((IVec3::new(x, y, z), c, model.items[item].part as u32));
                    x += 1;
                } else {
                    x += ((best.0 / cell * 0.6) as i32).max(1);
                }
            }
        }
        out
    });
    let cells: Vec<_> = rows.into_iter().flatten().collect();
    Voxels {
        cell,
        origin: lo.as_vec3() * cell,
        size,
        cells,
    }
}

/// The model as visible cubes.
pub fn cubes(model: &Model, cell: f32, finish: bool) -> Mesh {
    let v = voxels(model, cell, finish);
    let full: HashMap<IVec3, usize> = v.cells.iter().enumerate().map(|(i, c)| (c.0, i)).collect();
    let mut m = Mesh::default();
    for (at, paint, part) in &v.cells {
        for k in 0..6 {
            let (ax, s) = (k / 2, if k % 2 == 0 { 1 } else { -1 });
            let mut n = IVec3::ZERO;
            n[ax] = s;
            if full.contains_key(&(*at + n)) {
                continue;
            }
            let (mut u, mut w) = (Vec3::ZERO, Vec3::ZERO);
            u[(ax + 1) % 3] = 0.5;
            w[(ax + 2) % 3] = 0.5 * s as f32;
            let mid = at.as_vec3() + Vec3::splat(0.5) + n.as_vec3() * 0.5;
            let i = m.at.len() as u32;
            for q in [-u - w, u - w, u + w, -u + w] {
                m.at.push(v.origin + (mid + q) * cell);
                m.paint.push(*paint);
            }
            m.faces.push([i, i + 1, i + 2]);
            m.faces.push([i, i + 2, i + 3]);
            m.part.extend([*part; 2]);
            m.crease.extend([1.0; 2]);
        }
    }
    m
}
