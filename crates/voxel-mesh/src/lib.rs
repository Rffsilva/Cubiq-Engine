//! Triangle meshes in, coloured voxels out.
//!
//! Loads glTF 2.0 (`.gltf` with its files, or `.glb`) and Wavefront OBJ
//! (with its `.mtl`), then voxelizes: every triangle is sampled densely
//! enough that no voxel it passes through is missed, each voxel takes the
//! colour of the surface there (vertex colours, material colour, and for
//! glTF the base colour texture), and optionally the inside is filled.
//!
//! The output is a dense grid of sRGB colours; turning colours into engine
//! materials is the caller's job.

use std::path::Path;

use glam::{Mat4, Vec2, Vec3, Vec4};

/// An RGBA8 image (sRGB), rows top to bottom.
#[derive(Clone, Debug)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Texture {
    /// Nearest texel, wrapping (glTF's default sampler wraps).
    pub fn sample(&self, uv: Vec2) -> [u8; 4] {
        let x = ((uv.x - uv.x.floor()) * self.width as f32) as u32 % self.width.max(1);
        let y = ((uv.y - uv.y.floor()) * self.height as f32) as u32 % self.height.max(1);
        let i = ((y * self.width + x) * 4) as usize;
        [self.rgba[i], self.rgba[i + 1], self.rgba[i + 2], self.rgba[i + 3]]
    }
}

/// One triangle with what it needs to be coloured.
#[derive(Clone, Copy, Debug)]
pub struct Triangle {
    pub p: [Vec3; 3],
    /// Linear-ish multipliers in 0..1, per vertex (vertex colour times
    /// material colour), sRGB.
    pub color: [Vec4; 3],
    pub uv: Option<[Vec2; 3]>,
    pub texture: Option<usize>,
    /// Which named piece of the file it is from ([`Mesh::parts`]).
    pub part: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub triangles: Vec<Triangle>,
    pub textures: Vec<Texture>,
    /// Names of the file's pieces (nodes or objects).
    pub parts: Vec<String>,
    pub notes: Vec<String>,
}

impl Mesh {
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut it = self.triangles.iter().flat_map(|t| t.p);
        let first = it.next()?;
        Some(it.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
    }

    /// Load by file extension: .gltf, .glb or .obj.
    pub fn load(path: &Path) -> Result<Mesh, String> {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        match ext.as_str() {
            "gltf" | "glb" => load_gltf(path),
            "obj" => load_obj(path),
            other => Err(format!("unsupported file type '.{other}': use .gltf, .glb or .obj")),
        }
    }
}

fn to_rgba8(img: &gltf::image::Data) -> Option<Texture> {
    use gltf::image::Format::*;
    let n = (img.width * img.height) as usize;
    let mut rgba = Vec::with_capacity(n * 4);
    match img.format {
        R8G8B8A8 => rgba.extend_from_slice(&img.pixels),
        R8G8B8 => {
            for p in img.pixels.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[p[0], p[1], p[2], 255]);
            }
        }
        R8 => {
            for &v in &img.pixels {
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        R8G8 => {
            for p in img.pixels.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[p[0], p[0], p[0], p[1]]);
            }
        }
        _ => return None,
    }
    (rgba.len() == n * 4).then_some(Texture {
        width: img.width,
        height: img.height,
        rgba,
    })
}

/// How clear a material is that Clay wrote as glass.
fn clay_glass(extras: &gltf::json::Extras) -> Option<f32> {
    let v: serde_json::Value = serde_json::from_str(extras.as_ref()?.get()).ok()?;
    Some(v["clear"].as_f64()? as f32)
}

fn linear_to_srgb(c: f32) -> f32 {
    // Material factors in glTF are linear; textures and our output are
    // sRGB. A gamma of 2.2 is close enough for picking materials.
    c.clamp(0.0, 1.0).powf(1.0 / 2.2)
}

pub fn load_gltf(path: &Path) -> Result<Mesh, String> {
    let (doc, buffers, images) = gltf::import(path).map_err(|e| format!("cannot read glTF: {e}"))?;
    let mut mesh = Mesh::default();
    let mut tex_index = vec![None; images.len()];
    for (i, img) in images.iter().enumerate() {
        match to_rgba8(img) {
            Some(t) => {
                tex_index[i] = Some(mesh.textures.len());
                mesh.textures.push(t);
            }
            None => mesh.notes.push(format!("image {i} has an unsupported format and was ignored")),
        }
    }
    let scene = doc.default_scene().or_else(|| doc.scenes().next()).ok_or("the file has no scene")?;
    let mut stack: Vec<(gltf::Node, Mat4)> = scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
    let mut placed: Vec<(gltf::Node, Mat4)> = Vec::new();
    while let Some((node, parent)) = stack.pop() {
        let m = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        for c in node.children() {
            stack.push((c, m));
        }
        placed.push((node, m));
    }
    let world: std::collections::HashMap<usize, Mat4> = placed.iter().map(|(n, m)| (n.index(), *m)).collect();
    for (node, m) in &placed {
        let m = *m;
        let Some(gmesh) = node.mesh() else { continue };
        let part = mesh.parts.len() as u32;
        mesh.parts
            .push(node.name().or(gmesh.name()).map_or_else(|| format!("part{part}"), str::to_string));
        // Skinned meshes stand where their bones put them, not their node.
        let bones: Option<Vec<Mat4>> = node.skin().map(|s| {
            let r = s.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let inverse: Vec<Mat4> = r
                .read_inverse_bind_matrices()
                .map(|i| i.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                .unwrap_or_default();
            s.joints()
                .enumerate()
                .map(|(i, j)| world.get(&j.index()).copied().unwrap_or(Mat4::IDENTITY) * inverse.get(i).copied().unwrap_or(Mat4::IDENTITY))
                .collect()
        });
        for prim in gmesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                mesh.notes
                    .push("non-triangle primitives (lines, points, strips) were skipped".into());
                continue;
            }
            let r = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(pos) = r.read_positions() else { continue };
            let weights = bones.as_ref().and_then(|b| {
                let j: Vec<[u16; 4]> = r.read_joints(0)?.into_u16().collect();
                let w: Vec<[f32; 4]> = r.read_weights(0)?.into_f32().collect();
                Some((b, j, w))
            });
            let pos: Vec<Vec3> = pos
                .enumerate()
                .map(|(i, p)| {
                    let p = Vec3::from_array(p);
                    if let Some((b, j, w)) = &weights
                        && let (Some(j), Some(w)) = (j.get(i), w.get(i))
                        && w.iter().sum::<f32>() > 0.0
                    {
                        let sum: f32 = w.iter().sum();
                        return (0..4)
                            .filter_map(|k| Some(b.get(j[k] as usize)?.transform_point3(p) * (w[k] / sum)))
                            .sum();
                    }
                    m.transform_point3(p)
                })
                .collect();
            let cols: Option<Vec<Vec4>> = r.read_colors(0).map(|c| {
                c.into_rgba_f32()
                    .map(|c| Vec4::new(linear_to_srgb(c[0]), linear_to_srgb(c[1]), linear_to_srgb(c[2]), c[3]))
                    .collect()
            });
            let mat = prim.material();
            let pbr = mat.pbr_metallic_roughness();
            let f = pbr.base_color_factor();
            let mut factor = Vec4::new(linear_to_srgb(f[0]), linear_to_srgb(f[1]), linear_to_srgb(f[2]), f[3]);
            let mut tex = pbr.base_color_texture();
            // Glass that Clay wrote: its picture tells dot by dot how solid it
            // is, with reflections; here one number and the plain picture do.
            if let Some(clear) = clay_glass(mat.extras()) {
                factor.w = 1.0 - clear;
                tex = mat.emissive_texture().or(tex);
            }
            // The file may move, turn and scale the picture on the surface.
            let moved = tex.as_ref().and_then(|t| t.texture_transform());
            let uv_set = moved
                .as_ref()
                .and_then(|m| m.tex_coord())
                .or(tex.as_ref().map(|t| t.tex_coord()))
                .unwrap_or(0);
            let place = |uv: [f32; 2]| {
                let uv = Vec2::from_array(uv);
                moved.as_ref().map_or(uv, |m| {
                    let (s, c) = m.rotation().sin_cos();
                    let v = uv * Vec2::from_array(m.scale());
                    Vec2::new(c * v.x + s * v.y, c * v.y - s * v.x) + Vec2::from_array(m.offset())
                })
            };
            let texture = tex
                .as_ref()
                .and_then(|t| tex_index.get(t.texture().source().index()).copied().flatten());
            let uvs: Option<Vec<Vec2>> = r.read_tex_coords(uv_set).map(|u| u.into_f32().map(place).collect());
            let idx: Vec<u32> = match r.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..pos.len() as u32).collect(),
            };
            for t in idx.as_chunks::<3>().0 {
                let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
                if a >= pos.len() || b >= pos.len() || c >= pos.len() {
                    continue;
                }
                let col = |i: usize| cols.as_ref().and_then(|v| v.get(i)).copied().unwrap_or(Vec4::ONE) * factor;
                mesh.triangles.push(Triangle {
                    p: [pos[a], pos[b], pos[c]],
                    color: [col(a), col(b), col(c)],
                    uv: uvs.as_ref().and_then(|u| Some([*u.get(a)?, *u.get(b)?, *u.get(c)?])),
                    texture: if uvs.is_some() { texture } else { None },
                    part,
                });
            }
        }
    }
    if mesh.triangles.is_empty() {
        return Err("the file has no triangles".into());
    }
    Ok(mesh)
}

pub fn load_obj(path: &Path) -> Result<Mesh, String> {
    let opts = tobj::LoadOptions {
        triangulate: true,
        single_index: true,
        ..Default::default()
    };
    let (models, mats) = tobj::load_obj(path, &opts).map_err(|e| format!("cannot read OBJ: {e}"))?;
    let mut mesh = Mesh::default();
    let mats = match mats {
        Ok(m) => m,
        Err(e) => {
            mesh.notes.push(format!("no materials ({e}); the model is grey"));
            Vec::new()
        }
    };
    if mats.iter().any(|m| m.diffuse_texture.is_some()) {
        mesh.notes
            .push("OBJ textures are not read; each part takes its material colour (use glTF for textures)".into());
    }
    for m in &models {
        let part = mesh.parts.len() as u32;
        mesh.parts.push(m.name.clone());
        let me = &m.mesh;
        let kd = me
            .material_id
            .and_then(|i| mats.get(i))
            .and_then(|m| m.diffuse)
            .map(|d| Vec4::new(d[0], d[1], d[2], 1.0))
            .unwrap_or(Vec4::new(0.7, 0.7, 0.7, 1.0));
        let p = |i: u32| {
            let i = i as usize * 3;
            Vec3::new(me.positions[i], me.positions[i + 1], me.positions[i + 2])
        };
        let vc = |i: u32| {
            let i = i as usize * 3;
            if me.vertex_color.len() > i + 2 {
                Vec4::new(me.vertex_color[i], me.vertex_color[i + 1], me.vertex_color[i + 2], 1.0)
            } else {
                Vec4::ONE
            }
        };
        for t in me.indices.as_chunks::<3>().0 {
            mesh.triangles.push(Triangle {
                p: [p(t[0]), p(t[1]), p(t[2])],
                color: [vc(t[0]) * kd, vc(t[1]) * kd, vc(t[2]) * kd],
                uv: None,
                texture: None,
                part,
            });
        }
    }
    if mesh.triangles.is_empty() {
        return Err("the file has no triangles".into());
    }
    Ok(mesh)
}

/// Which way is up in the source file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpAxis {
    /// glTF, most game tools.
    #[default]
    Y,
    /// Blender exports without conversion, CAD, MagicaVoxel.
    Z,
}

#[derive(Clone, Copy, Debug)]
pub struct VoxelizeOptions {
    /// Longest side of the result in voxels (the mesh is scaled to it).
    pub longest_side_voxels: u32,
    pub up: UpAxis,
    /// Fill the inside of closed shapes, not only their skin.
    pub solid: bool,
}

/// Dense grid of colours: alpha 0 is empty.
pub struct VoxelGrid {
    pub size: [u32; 3],
    /// x fastest, then y, then z.
    pub colors: Vec<[u8; 4]>,
}

impl VoxelGrid {
    fn idx(&self, x: u32, y: u32, z: u32) -> usize {
        (x + self.size[0] * (y + self.size[1] * z)) as usize
    }

    pub fn get(&self, x: u32, y: u32, z: u32) -> [u8; 4] {
        self.colors[self.idx(x, y, z)]
    }

    pub fn solid_count(&self) -> usize {
        self.colors.iter().filter(|c| c[3] != 0).count()
    }
}

fn surface_color(mesh: &Mesh, t: &Triangle, b: Vec3) -> [u8; 4] {
    let mut c = t.color[0] * b.x + t.color[1] * b.y + t.color[2] * b.z;
    if let (Some(uv), Some(ti)) = (t.uv, t.texture)
        && let Some(tex) = mesh.textures.get(ti)
    {
        let u = uv[0] * b.x + uv[1] * b.y + uv[2] * b.z;
        let s = tex.sample(u);
        c *= Vec4::new(s[0] as f32, s[1] as f32, s[2] as f32, s[3] as f32) / 255.0;
    }
    [
        (c.x.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.y.clamp(0.0, 1.0) * 255.0).round() as u8,
        (c.z.clamp(0.0, 1.0) * 255.0).round() as u8,
        255,
    ]
}

/// Voxelize a mesh, scaled so its longest side is `longest_side_voxels`.
/// The model sits with its lowest point at y = 0, centred on its box.
pub fn voxelize(mesh: &Mesh, opts: &VoxelizeOptions) -> Result<VoxelGrid, String> {
    let up = |p: Vec3| match opts.up {
        UpAxis::Y => p,
        // z-up to y-up, keeping handedness.
        UpAxis::Z => Vec3::new(p.x, p.z, -p.y),
    };
    let tris: Vec<[Vec3; 3]> = mesh.triangles.iter().map(|t| t.p.map(up)).collect();
    let mut it = tris.iter().flatten();
    let first = *it.next().ok_or("no triangles")?;
    let (lo, hi) = it.fold((first, first), |(a, b), &p| (a.min(p), b.max(p)));
    let ext = hi - lo;
    let longest = ext.max_element();
    if !(longest.is_finite() && longest > 0.0) {
        return Err("the mesh is flat or has invalid coordinates".into());
    }
    let n = opts.longest_side_voxels.clamp(1, 1024) as f32;
    let scale = n / longest;
    let size = (ext * scale).ceil().as_uvec3().max(glam::UVec3::ONE).min(glam::UVec3::splat(1024));
    let total = size.x as u64 * size.y as u64 * size.z as u64;
    if total > 1 << 24 {
        return Err(format!("{} x {} x {} voxels is over the 16M voxel limit", size.x, size.y, size.z));
    }
    let mut grid = VoxelGrid {
        size: size.to_array(),
        colors: vec![[0; 4]; total as usize],
    };
    let maxv = size.as_vec3() - Vec3::splat(1e-3);
    for (t, src) in tris.iter().zip(&mesh.triangles) {
        let q = t.map(|p| (p - lo) * scale);
        let longest_edge = (q[0] - q[1]).length().max((q[1] - q[2]).length()).max((q[2] - q[0]).length());
        // Two samples per voxel along the longest edge cover every voxel
        // the triangle touches.
        let steps = ((longest_edge * 2.0).ceil() as u32).clamp(1, 4096);
        for i in 0..=steps {
            for j in 0..=steps - i {
                let b = Vec3::new(i as f32, j as f32, (steps - i - j) as f32) / steps as f32;
                let p = (q[0] * b.x + q[1] * b.y + q[2] * b.z).clamp(Vec3::ZERO, maxv);
                let k = grid.idx(p.x as u32, p.y as u32, p.z as u32);
                if grid.colors[k][3] == 0 {
                    let c = surface_color(mesh, src, b);
                    if c[3] != 0 {
                        grid.colors[k] = c;
                    }
                }
            }
        }
    }
    if opts.solid {
        fill_inside(&mut grid);
    }
    Ok(grid)
}

/// Mark everything not reachable from outside as solid, coloured like the
/// last surface voxel before it along +x.
fn fill_inside(g: &mut VoxelGrid) {
    let [sx, sy, sz] = g.size;
    let mut outside = vec![false; g.colors.len()];
    let mut stack = Vec::new();
    for z in 0..sz {
        for y in 0..sy {
            for x in 0..sx {
                let border = x == 0 || y == 0 || z == 0 || x == sx - 1 || y == sy - 1 || z == sz - 1;
                let i = g.idx(x, y, z);
                if border && g.colors[i][3] == 0 && !outside[i] {
                    outside[i] = true;
                    stack.push((x, y, z));
                }
            }
        }
    }
    while let Some((x, y, z)) = stack.pop() {
        let n = [
            (x.wrapping_sub(1), y, z),
            (x + 1, y, z),
            (x, y.wrapping_sub(1), z),
            (x, y + 1, z),
            (x, y, z.wrapping_sub(1)),
            (x, y, z + 1),
        ];
        for (a, b, c) in n {
            if a >= sx || b >= sy || c >= sz {
                continue;
            }
            let i = g.idx(a, b, c);
            if !outside[i] && g.colors[i][3] == 0 {
                outside[i] = true;
                stack.push((a, b, c));
            }
        }
    }
    for z in 0..sz {
        for y in 0..sy {
            let mut last = [128, 128, 128, 255];
            for x in 0..sx {
                let i = g.idx(x, y, z);
                if g.colors[i][3] != 0 {
                    last = g.colors[i];
                } else if !outside[i] {
                    g.colors[i] = last;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit cube as 12 triangles, red on top, blue elsewhere.
    fn cube() -> Mesh {
        let v = |x: f32, y: f32, z: f32| Vec3::new(x, y, z);
        let quads = [
            ([v(0., 1., 0.), v(1., 1., 0.), v(1., 1., 1.), v(0., 1., 1.)], true),
            ([v(0., 0., 0.), v(1., 0., 0.), v(1., 0., 1.), v(0., 0., 1.)], false),
            ([v(0., 0., 0.), v(0., 1., 0.), v(0., 1., 1.), v(0., 0., 1.)], false),
            ([v(1., 0., 0.), v(1., 1., 0.), v(1., 1., 1.), v(1., 0., 1.)], false),
            ([v(0., 0., 0.), v(1., 0., 0.), v(1., 1., 0.), v(0., 1., 0.)], false),
            ([v(0., 0., 1.), v(1., 0., 1.), v(1., 1., 1.), v(0., 1., 1.)], false),
        ];
        let mut m = Mesh::default();
        for (q, top) in quads {
            let c = if top {
                Vec4::new(1., 0., 0., 1.)
            } else {
                Vec4::new(0., 0., 1., 1.)
            };
            for t in [[q[0], q[1], q[2]], [q[0], q[2], q[3]]] {
                m.triangles.push(Triangle {
                    p: t,
                    color: [c; 3],
                    uv: None,
                    texture: None,
                    part: 0,
                });
            }
        }
        m
    }

    #[test]
    fn hollow_and_solid_cube() {
        let m = cube();
        let o = VoxelizeOptions {
            longest_side_voxels: 16,
            up: UpAxis::Y,
            solid: false,
        };
        let g = voxelize(&m, &o).unwrap();
        assert_eq!(g.size, [16, 16, 16]);
        // Skin only: 16^3 - 14^3.
        assert_eq!(g.solid_count(), 16 * 16 * 16 - 14 * 14 * 14);
        assert_eq!(g.get(8, 15, 8), [255, 0, 0, 255]);
        assert_eq!(g.get(8, 0, 8), [0, 0, 255, 255]);
        assert_eq!(g.get(8, 8, 8)[3], 0);
        let g = voxelize(&m, &VoxelizeOptions { solid: true, ..o }).unwrap();
        assert_eq!(g.solid_count(), 16 * 16 * 16);
    }

    #[test]
    fn z_up_turns_upright() {
        let mut m = Mesh::default();
        // A thin tall triangle along +z.
        m.triangles.push(Triangle {
            p: [Vec3::ZERO, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 4.0)],
            color: [Vec4::ONE; 3],
            uv: None,
            texture: None,
            part: 0,
        });
        let g = voxelize(
            &m,
            &VoxelizeOptions {
                longest_side_voxels: 8,
                up: UpAxis::Z,
                solid: false,
            },
        )
        .unwrap();
        assert_eq!(g.size[1], 8, "z became height");
    }

    #[test]
    fn loads_obj_with_material() {
        let d = std::env::temp_dir().join(format!("voxel-mesh-test-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("t.mtl"), "newmtl green\nKd 0.1 0.8 0.2\n").unwrap();
        std::fs::write(
            d.join("t.obj"),
            "mtllib t.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nusemtl green\nf 1 2 3 4\n",
        )
        .unwrap();
        let m = Mesh::load(&d.join("t.obj")).unwrap();
        assert_eq!(m.triangles.len(), 2);
        assert!((m.triangles[0].color[0].y - 0.8).abs() < 1e-6);
        let _ = std::fs::remove_dir_all(&d);
    }
}
