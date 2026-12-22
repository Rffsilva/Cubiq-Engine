//! Import a triangle mesh (glTF, GLB or OBJ) as a prefab: the mesh is
//! scaled, voxelized with its colours and textures, each colour becomes the
//! nearest built-in material, and the result is saved like any prefab.

use std::collections::{HashMap, HashSet};

use glam::IVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MAX_MODEL_EDGE, MAX_MODEL_VOXELS, VoxelModel};
use voxel_mesh::{Mesh, UpAxis, VoxelizeOptions};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::{DETAILS, DETAILS_HELP, VOXEL};
use crate::models::nearest_material;
use crate::prefabs::{ColourMapping, ImportReport, check_description};
use crate::session::Session;

/// Which way is up in the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MeshUp {
    /// glTF and most game tools.
    #[default]
    Y,
    /// Blender exports without axis conversion, CAD tools.
    Z,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct MeshImport {
    /// Prefab name to save as.
    pub name: String,
    /// The .gltf, .glb or .obj file: relative to the project, or an
    /// absolute path inside the projects folder.
    pub path: String,
    /// Longest side of the result in metres. Leave out to keep the file's
    /// own size, read as metres (the glTF convention).
    #[serde(default)]
    pub size_m: Option<f64>,
    /// Model voxels to a world voxel: 1 (6.25 cm, the default), 2, 4
    /// (1.6 cm: characters, props), 8 (8 mm) or 16 (4 mm). Finer voxels
    /// show on entities, props and rig parts; stamped into the world the
    /// model has the world's voxels.
    #[serde(default = "one")]
    pub detail: u8,
    #[serde(default)]
    pub up: MeshUp,
    /// Fill the inside of closed shapes (default true). Turn off for
    /// shells such as open buildings, or meshes that are not closed.
    #[serde(default = "yes")]
    pub solid: bool,
    /// Give the model project materials of its own colours (default
    /// true). False snaps colours to the nearest built-in materials.
    #[serde(default = "yes")]
    pub exact_colours: bool,
    /// With exact colours: textures and shading make many colours, so
    /// they are reduced to at most this many materials (1 to 64, default 16).
    #[serde(default = "sixteen")]
    pub max_colours: u32,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub overwrite: bool,
}

fn yes() -> bool {
    true
}

fn one() -> u8 {
    1
}

fn sixteen() -> u32 {
    16
}

/// Median-cut style reduction: map every colour of the histogram to one of at most `k`
/// representative colours (count-weighted means). Deterministic.
pub fn reduce_colours(hist: &HashMap<[u8; 3], u64>, k: usize) -> HashMap<[u8; 3], [u8; 3]> {
    let mut all: Vec<([u8; 3], u64)> = hist.iter().map(|(c, n)| (*c, *n)).collect();
    all.sort_unstable();
    if all.len() <= k {
        return all.into_iter().map(|(c, _)| (c, c)).collect();
    }
    // The channel with the widest range in a box, and that range.
    let spread = |b: &[([u8; 3], u64)]| -> (usize, u8) {
        (0..3)
            .map(|ch| {
                let lo = b.iter().map(|c| c.0[ch]).min().unwrap_or(0);
                let hi = b.iter().map(|c| c.0[ch]).max().unwrap_or(0);
                (ch, hi - lo)
            })
            .max_by_key(|&(ch, r)| (r, std::cmp::Reverse(ch)))
            .unwrap_or((0, 0))
    };
    let mut boxes = vec![all];
    while boxes.len() < k {
        // Split the box with the widest, most used colour range.
        let Some((bi, _)) = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.len() > 1)
            .map(|(i, b)| (i, spread(b).1 as u64 * b.iter().map(|c| c.1).sum::<u64>()))
            .max_by_key(|&(i, score)| (score, std::cmp::Reverse(i)))
        else {
            break;
        };
        let mut b = boxes.swap_remove(bi);
        let (ch, _) = spread(&b);
        b.sort_unstable_by_key(|c| (c.0[ch], c.0));
        // Cut at the count-weighted mean of that channel: separate clusters
        // split apart, and a big cluster does not swallow small ones.
        let total: u64 = b.iter().map(|c| c.1).sum::<u64>().max(1);
        let mean = b.iter().map(|c| c.0[ch] as u64 * c.1).sum::<u64>() as f64 / total as f64;
        let cut = b.iter().filter(|c| c.0[ch] as f64 <= mean).count().clamp(1, b.len() - 1);
        let rest = b.split_off(cut);
        boxes.push(b);
        boxes.push(rest);
    }
    let mut out = HashMap::new();
    for b in boxes {
        let n: u64 = b.iter().map(|c| c.1).sum::<u64>().max(1);
        let mean = [0, 1, 2].map(|ch| ((b.iter().map(|c| c.0[ch] as u64 * c.1).sum::<u64>() + n / 2) / n) as u8);
        for (c, _) in b {
            out.insert(c, mean);
        }
    }
    out
}

/// Most colours listed in a report; the rest are counted in a note.
const MAX_REPORTED_COLOURS: usize = 48;

/// Voxels per side for a box of `ext` scaled so its longest side is `n`.
fn grid_dims(ext: glam::Vec3, n: u32) -> [u64; 3] {
    let longest = ext.max_element().max(f32::MIN_POSITIVE);
    let s = n as f32 / longest;
    [ext.x, ext.y, ext.z].map(|e| ((e * s).ceil() as u64).clamp(1, n as u64))
}

impl Session {
    pub fn prefab_import_mesh(&mut self, req: &MeshImport) -> ApiResult<ImportReport> {
        self.writable_check()?;
        voxel_project::validate_name("prefab", &req.name).map_err(|e| ApiError::from(e).with_field("name"))?;
        check_description(&req.description)?;
        let file = self.import_path(&req.path)?;
        let mesh = Mesh::load(&file).map_err(|e| ApiError::invalid("path", e))?;
        let (lo, hi) = mesh
            .bounds()
            .ok_or_else(|| ApiError::invalid("path", "the file has no triangles"))?;
        let mut ext = hi - lo;
        if req.up == MeshUp::Z {
            ext = glam::Vec3::new(ext.x, ext.z, ext.y);
        }
        let longest_m = match req.size_m {
            Some(s) if s.is_finite() && s >= VOXEL => s,
            Some(_) => {
                return Err(ApiError::invalid("size_m", format!("must be at least one voxel ({VOXEL} m)")));
            }
            None => ext.max_element() as f64,
        };
        if !DETAILS.contains(&req.detail) {
            return Err(ApiError::invalid("detail", DETAILS_HELP));
        }
        let voxel = VOXEL / req.detail as f64;
        let n = (longest_m / voxel).round();
        let dims = grid_dims(ext, n.clamp(1.0, u32::MAX as f64) as u32);
        let total: u64 = dims.iter().product();
        if n > MAX_MODEL_EDGE as f64 || total > MAX_MODEL_VOXELS as u64 {
            let fit = MAX_MODEL_EDGE as f64 * voxel;
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "at {longest_m:.2} m the model would be about {} x {} x {} voxels; a prefab can be at most {MAX_MODEL_EDGE} per side and {MAX_MODEL_VOXELS} voxels",
                    dims[0], dims[1], dims[2]
                ),
            )
            .with_field(if req.size_m.is_some() { "size_m" } else { "path" })
            .with_hint(format!("pass a smaller size_m (at most {fit} m for a flat model, less for a bulky one), or a lower detail")));
        }
        let opts = VoxelizeOptions {
            longest_side_voxels: n as u32,
            up: match req.up {
                MeshUp::Y => UpAxis::Y,
                MeshUp::Z => UpAxis::Z,
            },
            solid: req.solid,
        };
        let grid = voxel_mesh::voxelize(&mesh, &opts).map_err(|e| ApiError::invalid("path", e))?;
        if grid.solid_count() == 0 {
            return Err(ApiError::invalid("size_m", "the model came out empty").with_hint("try a larger size_m"));
        }

        if !(1..=64).contains(&req.max_colours) {
            return Err(ApiError::invalid("max_colours", "must be 1 to 64"));
        }
        let mut hist: HashMap<[u8; 3], u64> = HashMap::new();
        for c in grid.colors.iter().filter(|c| c[3] != 0) {
            *hist.entry([c[0], c[1], c[2]]).or_default() += 1;
        }
        // Exact colours: reduce first, so a textured model makes a handful
        // of materials, not thousands.
        let reduced = if req.exact_colours {
            reduce_colours(&hist, req.max_colours as usize)
        } else {
            hist.keys().map(|c| (*c, *c)).collect()
        };
        let reps: HashSet<[u8; 3]> = reduced.values().copied().collect();
        let rgb: Vec<u32> = reps
            .iter()
            .map(|c| (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32)
            .collect();
        let (palette, mut notes) = self.import_materials(&req.name, &req.path, rgb, req.exact_colours, &HashMap::new())?;
        if req.exact_colours && hist.len() > reps.len() {
            notes.push(format!(
                "{} colours were reduced to {} materials (max_colours)",
                hist.len(),
                reps.len()
            ));
        }
        let map: HashMap<[u8; 3], (u16, u64)> = hist
            .iter()
            .map(|(c, n)| (*c, (nearest_material(&palette, reduced[c]), *n)))
            .collect();
        let voxels: Vec<u16> = grid
            .colors
            .iter()
            .map(|c| if c[3] == 0 { 0 } else { map[&[c[0], c[1], c[2]]].0 })
            .collect();
        let size = IVec3::new(grid.size[0] as i32, grid.size[1] as i32, grid.size[2] as i32);
        let model = VoxelModel::new(size, voxels)
            .ok_or_else(|| ApiError::new(ErrorCode::LimitExceeded, "the voxelized model is too large").with_field("size_m"))?;

        let mut used: Vec<([u8; 3], (u16, u64))> = map.into_iter().collect();
        used.sort_by(|a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(&b.0)));
        notes.splice(0..0, mesh.notes.iter().cloned());
        if used.len() > MAX_REPORTED_COLOURS {
            notes.push(format!(
                "{} distinct colours; the {MAX_REPORTED_COLOURS} most used are listed",
                used.len()
            ));
        }
        if !req.solid {
            notes.push("only the surface was voxelized (solid: false)".into());
        }
        let colours = used
            .iter()
            .take(MAX_REPORTED_COLOURS)
            .map(|(c, (m, _))| ColourMapping {
                colour: format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
                material: self.materials().label(*m),
            })
            .collect();
        let file_name = file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let prefab = self.save_prefab_detail(
            &req.name,
            model,
            req.detail,
            &req.description,
            format!("voxelized from {file_name} at {longest_m:.2} m"),
            req.overwrite,
        )?;
        Ok(ImportReport {
            prefab,
            more: Vec::new(),
            colours,
            notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_reduce_by_median_cut() {
        let mut h = HashMap::new();
        for (c, n) in [
            ([250, 0, 0], 10),
            ([240, 10, 0], 30),
            ([0, 0, 250], 5),
            ([0, 10, 240], 5),
            ([0, 250, 0], 1),
        ] {
            h.insert(c, n);
        }
        let r = reduce_colours(&h, 3);
        assert_eq!(r.values().collect::<std::collections::HashSet<_>>().len(), 3);
        assert_eq!(r[&[250, 0, 0]], r[&[240, 10, 0]]);
        // Few colours stay exact.
        assert_eq!(reduce_colours(&h, 8)[&[0, 10, 240]], [0, 10, 240]);
    }

    #[test]
    fn dims_follow_the_longest_side() {
        assert_eq!(grid_dims(glam::Vec3::new(2.0, 1.0, 0.5), 32), [32, 16, 8]);
        assert_eq!(grid_dims(glam::Vec3::new(1.0, 0.0, 1.0), 10), [10, 1, 10]);
    }
}
