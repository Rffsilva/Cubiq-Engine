//! Import a triangle mesh (glTF, GLB or OBJ) as a prefab: the mesh is
//! scaled, voxelized with its colours and textures, each colour becomes the
//! nearest built-in material, and the result is saved like any prefab.

use std::collections::HashMap;

use glam::IVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MAX_MODEL_EDGE, MAX_MODEL_VOXELS, VoxelModel};
use voxel_mesh::{Mesh, UpAxis, VoxelizeOptions};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::materials;
use crate::models::nearest_material;
use crate::prefabs::{ColourMapping, ImportReport, check_description, import_palette};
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
    #[serde(default)]
    pub up: MeshUp,
    /// Fill the inside of closed shapes (default true). Turn off for
    /// shells such as open buildings, or meshes that are not closed.
    #[serde(default = "yes")]
    pub solid: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub overwrite: bool,
}

fn yes() -> bool {
    true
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
        let n = (longest_m / VOXEL).round();
        let dims = grid_dims(ext, n.clamp(1.0, u32::MAX as f64) as u32);
        let total: u64 = dims.iter().product();
        if n > MAX_MODEL_EDGE as f64 || total > MAX_MODEL_VOXELS as u64 {
            let fit = MAX_MODEL_EDGE as f64 * VOXEL;
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "at {longest_m:.2} m the model would be about {} x {} x {} voxels; a prefab can be at most {MAX_MODEL_EDGE} per side and {MAX_MODEL_VOXELS} voxels",
                    dims[0], dims[1], dims[2]
                ),
            )
            .with_field(if req.size_m.is_some() { "size_m" } else { "path" })
            .with_hint(format!("pass a smaller size_m (at most {fit} m for a flat model, less for a bulky one)")));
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

        let palette = import_palette();
        let mut map: HashMap<[u8; 3], (u16, u64)> = HashMap::new();
        let voxels: Vec<u16> = grid
            .colors
            .iter()
            .map(|c| {
                if c[3] == 0 {
                    return 0;
                }
                let key = [c[0], c[1], c[2]];
                let e = map.entry(key).or_insert_with(|| (nearest_material(&palette, key), 0));
                e.1 += 1;
                e.0
            })
            .collect();
        let size = IVec3::new(grid.size[0] as i32, grid.size[1] as i32, grid.size[2] as i32);
        let model = VoxelModel::new(size, voxels)
            .ok_or_else(|| ApiError::new(ErrorCode::LimitExceeded, "the voxelized model is too large").with_field("size_m"))?;

        let mut used: Vec<([u8; 3], (u16, u64))> = map.into_iter().collect();
        used.sort_by(|a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(&b.0)));
        let mut notes = mesh.notes.clone();
        notes.push(
            "colours were matched to the nearest built-in material; project materials will keep exact colours in a later version".into(),
        );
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
                material: materials::name_of(*m).unwrap_or("unknown").into(),
            })
            .collect();
        let file_name = file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let prefab = self.save_prefab(
            &req.name,
            model,
            &req.description,
            format!("voxelized from {file_name} at {longest_m:.2} m"),
            req.overwrite,
        )?;
        Ok(ImportReport { prefab, colours, notes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dims_follow_the_longest_side() {
        assert_eq!(grid_dims(glam::Vec3::new(2.0, 1.0, 0.5), 32), [32, 16, 8]);
        assert_eq!(grid_dims(glam::Vec3::new(1.0, 0.0, 1.0), 10), [10, 1, 10]);
    }
}
