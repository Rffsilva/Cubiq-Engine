//! Stiff things as smooth shapes: swords, hats, armour, furniture. A Clay
//! model's own faces instead of its voxels.

use glam::{Vec2, Vec3};
use voxel_clay::{Fine, Model};
use voxel_core::smooth::{SmoothLook, SmoothMesh, SmoothPart, Surface};

use super::paint::linear;
use super::shape::Corner;

/// `m` as one stiff mesh on joint 0.
pub fn solid(m: &Model, cells: f32) -> SmoothMesh {
    let mesh = voxel_clay::mesh(
        m,
        Fine {
            cells,
            ..Default::default()
        },
    );
    let normals = mesh.normals();
    // One look for each roughness, metal and glow.
    let mut looks: Vec<((u8, bool, u8), Vec<Corner>)> = Vec::new();
    for (f, n) in mesh.faces.iter().zip(&normals) {
        let p = mesh.paint[f[0] as usize];
        let key = ((p.rough * 16.0) as u8, p.metal > 0.5, (p.glow * 8.0).round().clamp(0.0, 64.0) as u8);
        let i = looks.iter().position(|l| l.0 == key).unwrap_or_else(|| {
            looks.push((key, Vec::new()));
            looks.len() - 1
        });
        for k in 0..3 {
            let c = mesh.paint[f[k] as usize]
                .rgb
                .clamp(Vec3::ZERO, Vec3::ONE)
                .to_array()
                .map(|v| (v * 255.0) as u8);
            looks[i].1.push(Corner {
                at: mesh.at[f[k] as usize],
                normal: n[k],
                tangent: n[k].any_orthonormal_vector().extend(1.0),
                uv: Vec2::ZERO,
                joint: [0; 4],
                weight: [1.0, 0.0, 0.0, 0.0],
                tint: linear(c),
                open: 1.0,
            });
        }
    }
    let mut out = SmoothMesh::default();
    for ((rough, metal, glow), corners) in looks {
        let from = out.vertices.len() as u32;
        out.vertices.extend(corners.iter().map(Corner::packed));
        let faces: Vec<[u32; 3]> = (0..corners.len() as u32 / 3).map(|i| [0, 1, 2].map(|k| from + i * 3 + k)).collect();
        out.parts.push(SmoothPart {
            look: SmoothLook {
                surface: Surface::Plain,
                colour: [1.0; 3],
                rough: (rough as f32 + 0.5) / 16.0,
                metal: metal as u8 as f32,
                glow: glow as f32 / 8.0,
                two_sided: true,
                ..Default::default()
            },
            levels: [faces.clone(), faces.clone(), faces.clone(), faces],
        });
    }
    out
}
