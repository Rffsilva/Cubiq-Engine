//! Voxels from the agent's own program: a NumPy `.npy` array of material
//! numbers becomes part of the world (or a prefab) in one call. This is
//! the way to build what formulas describe better than shapes do: a whole
//! island, a cave system, a castle generated wall by wall.

use std::io::Read;

use glam::IVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MODEL_KEEP, VoxelModel};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::models::{FineModel, Prepared};
use crate::ops::{StoredOp, Vec3m, finite3_pub};
use crate::prefabs::PrefabInfo;
use crate::session::{Cancel, EditResult, Session};

/// Most voxels in one file (512 x 512 x 512).
pub const MAX_ARRAY_VOXELS: usize = 1 << 27;
/// Longest side of an array, voxels.
pub const MAX_ARRAY_SIDE: usize = 4096;
/// World pieces are cut to this many voxels a side.
const TILE: i32 = 256;

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct VoxelsImport {
    /// The array: a NumPy file (`numpy.save`) inside the project, for
    /// example "assets/import/island.npy". Three dimensions [x, y, z], y
    /// up, type uint8 or uint16, up to 134 million voxels.
    pub path: String,
    /// What the numbers in the array mean: number 0 is the first name, 1
    /// the second, and so on. Material names, plus "keep" (leave the world
    /// as it is there) and "air" (empty it). Usually starts with "keep".
    pub materials: Vec<String>,
    /// Where the array's low corner ([0, 0, 0]) goes in the open world,
    /// metres; rounded to whole voxels (0.0625 m).
    #[serde(default)]
    pub at: Option<Vec3m>,
    /// Instead of the world: save as a prefab of this name.
    #[serde(default)]
    pub prefab: Option<String>,
    /// For a prefab: voxels per 6.25 cm, 1 (default), 2 or 4 (fine rig
    /// parts, held things and props).
    #[serde(default)]
    pub detail: Option<u8>,
    /// Replace an existing prefab of that name.
    #[serde(default)]
    pub overwrite: bool,
    /// Name of the edit in the world's history.
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct VoxelsReport {
    /// Size of the array in voxels.
    pub size: [i32; 3],
    /// Voxels placed per material name.
    pub placed: std::collections::BTreeMap<String, u64>,
    /// Voxels emptied ("air").
    pub emptied: u64,
    /// Pieces the world part was cut into (each one stored edit op).
    pub pieces: usize,
    pub edit: Option<EditResult>,
    pub prefab: Option<PrefabInfo>,
}

/// A `.npy` array of material numbers.
struct Array {
    size: [usize; 3],
    fortran: bool,
    data: Vec<u16>,
}

impl Array {
    fn at(&self, x: usize, y: usize, z: usize) -> u16 {
        let [sx, sy, sz] = self.size;
        self.data[if self.fortran { x + sx * (y + sy * z) } else { z + sz * (y + sy * x) }]
    }
}

fn read_npy(mut r: impl Read) -> Result<Array, String> {
    let bad = |e: std::io::Error| format!("the file ends too early ({e})");
    let mut head = [0u8; 8];
    r.read_exact(&mut head).map_err(bad)?;
    if &head[..6] != b"\x93NUMPY" {
        return Err("not a NumPy .npy file: save the array with numpy.save".into());
    }
    let len = if head[6] == 1 {
        let mut b = [0u8; 2];
        r.read_exact(&mut b).map_err(bad)?;
        u16::from_le_bytes(b) as usize
    } else {
        let mut b = [0u8; 4];
        r.read_exact(&mut b).map_err(bad)?;
        u32::from_le_bytes(b) as usize
    };
    if len > 1 << 16 {
        return Err("the file's header is damaged".into());
    }
    let mut h = vec![0u8; len];
    r.read_exact(&mut h).map_err(bad)?;
    let h = String::from_utf8_lossy(&h);
    let after = |key: &str| h.find(key).map(|i| h[i + key.len()..].trim_start_matches([':', ' ']));
    let kind = after("'descr'").unwrap_or("");
    let wide = if kind.starts_with("'|u1'") {
        false
    } else if kind.starts_with("'<u2'") {
        true
    } else {
        return Err("the numbers must be uint8 or uint16: array.astype(numpy.uint8)".into());
    };
    let fortran = after("'fortran_order'").is_some_and(|s| s.starts_with("True"));
    let shape = after("'shape'")
        .and_then(|s| s.strip_prefix('('))
        .and_then(|s| s.split(')').next())
        .unwrap_or("");
    let dims: Vec<usize> = shape
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap_or(0))
        .collect();
    let &[sx, sy, sz] = dims.as_slice() else {
        return Err(format!("the array must have three dimensions [x, y, z], this one is ({shape})"));
    };
    if dims.iter().any(|d| *d == 0 || *d > MAX_ARRAY_SIDE) || sx * sy * sz > MAX_ARRAY_VOXELS {
        return Err(format!(
            "the array is {sx} x {sy} x {sz}: each side is 1 to {MAX_ARRAY_SIDE} voxels and all together at most {MAX_ARRAY_VOXELS}; cut it into several files"
        ));
    }
    let n = sx * sy * sz;
    let mut raw = vec![0u8; if wide { n * 2 } else { n }];
    r.read_exact(&mut raw).map_err(bad)?;
    let data = if wide {
        raw.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect()
    } else {
        raw.into_iter().map(u16::from).collect()
    };
    Ok(Array {
        size: [sx, sy, sz],
        fortran,
        data,
    })
}

/// The box `lo..lo+size` of the array with its materials, cut down to the
/// voxels that change something; `empty` is what does not count.
fn cut(a: &Array, map: &[u16], lo: IVec3, size: IVec3, empty: u16) -> Option<(IVec3, VoxelModel)> {
    let get = |v: IVec3| map[a.at(v.x as usize, v.y as usize, v.z as usize) as usize];
    let (mut c0, mut c1) = (IVec3::MAX, IVec3::MIN);
    for z in lo.z..lo.z + size.z {
        for y in lo.y..lo.y + size.y {
            for x in lo.x..lo.x + size.x {
                let v = IVec3::new(x, y, z);
                if get(v) != empty {
                    c0 = c0.min(v);
                    c1 = c1.max(v);
                }
            }
        }
    }
    if c0.x > c1.x {
        return None;
    }
    let s = c1 - c0 + IVec3::ONE;
    let mut out = Vec::with_capacity((s.x * s.y * s.z) as usize);
    for z in c0.z..=c1.z {
        for y in c0.y..=c1.y {
            for x in c0.x..=c1.x {
                out.push(get(IVec3::new(x, y, z)));
            }
        }
    }
    Some((c0, VoxelModel::new(s, out)?))
}

impl Session {
    /// Put a NumPy array of material numbers into the open world, or save
    /// it as a prefab.
    pub fn voxels_import(&mut self, author: &str, a: &VoxelsImport, cancel: &Cancel) -> ApiResult<VoxelsReport> {
        self.writable_check()?;
        if a.at.is_some() == a.prefab.is_some() {
            return Err(ApiError::invalid("at", "give either `at` (into the open world) or `prefab` (save as a prefab)")
                .with_hint("for example \"at\": [0, -2, 0]"));
        }
        let as_prefab = a.prefab.is_some();
        let detail = a.detail.unwrap_or(1);
        if ![1, 2, 4].contains(&detail) || (detail != 1 && !as_prefab) {
            return Err(ApiError::invalid("detail", "detail is 1, 2 or 4, and only a prefab can have finer voxels than the world"));
        }
        if a.materials.is_empty() {
            return Err(ApiError::invalid("materials", "name what each number in the array means")
                .with_hint("for example [\"keep\", \"air\", \"rock\", \"grass\"]"));
        }
        let mut map = Vec::with_capacity(a.materials.len());
        for (i, n) in a.materials.iter().enumerate() {
            map.push(match n.trim() {
                "keep" if as_prefab => 0,
                "keep" => MODEL_KEEP,
                "air" => 0,
                n => self.materials().resolve(&format!("materials[{i}]"), &n.into())?,
            });
        }
        let root = self.project_root()?;
        let file = voxel_project::fsutil::resolve_inside(&root, &a.path).map_err(|e| ApiError::from(e).with_field("path"))?;
        let f = std::fs::File::open(&file).map_err(|e| ApiError::new(ErrorCode::NotFound, format!("{}: {e}", a.path)).with_field("path"))?;
        let arr = read_npy(std::io::BufReader::new(f)).map_err(|e| ApiError::invalid("path", e))?;
        let mut count = vec![0u64; map.len()];
        for &v in &arr.data {
            match count.get_mut(v as usize) {
                Some(c) => *c += 1,
                None => {
                    return Err(ApiError::invalid(
                        "materials",
                        format!("the array holds the number {v}, but only {} names were given (0 to {})", map.len(), map.len() - 1),
                    ));
                }
            }
        }
        cancel.check()?;
        let size = IVec3::from_array(arr.size.map(|d| d as i32));
        let mut rep = VoxelsReport {
            size: size.to_array(),
            placed: Default::default(),
            emptied: 0,
            pieces: 0,
            edit: None,
            prefab: None,
        };
        for (i, &n) in count.iter().enumerate().filter(|(_, n)| **n > 0) {
            match map[i] {
                MODEL_KEEP => {}
                0 => rep.emptied += if as_prefab { 0 } else { n },
                m => *rep.placed.entry(self.materials().label(m)).or_default() += n,
            }
        }
        if let Some(name) = &a.prefab {
            voxel_project::validate_name("prefab", name).map_err(|e| ApiError::from(e).with_field("prefab"))?;
            let (_, model) = cut(&arr, &map, IVec3::ZERO, size, 0)
                .ok_or_else(|| ApiError::invalid("path", "the array has nothing solid in it, or more than 16 million voxels"))?;
            let source = format!("built from the array {}", a.path);
            rep.pieces = 1;
            rep.prefab = Some(self.save_prefab_detail(name, model, detail, "", source, a.overwrite)?);
            return Ok(rep);
        }
        let at = finite3_pub("at", a.at.unwrap_or_default())?;
        let origin = (at / VOXEL).round().as_ivec3();
        let mut tiles = Vec::new();
        for z in (0..size.z).step_by(TILE as usize) {
            for y in (0..size.y).step_by(TILE as usize) {
                for x in (0..size.x).step_by(TILE as usize) {
                    let lo = IVec3::new(x, y, z);
                    tiles.push((lo, (size - lo).min(IVec3::splat(TILE))));
                }
            }
        }
        let made = crate::par::map(tiles.len(), |i| {
            let (lo, s) = tiles[i];
            cut(&arr, &map, lo, s, MODEL_KEEP).map(|(o, m)| (o, Prepared::new(m)))
        });
        cancel.check()?;
        let mut ops = Vec::new();
        for (o, model) in made.into_iter().flatten() {
            let (hash, _) = self.models.put_prepared(model)?;
            ops.push(StoredOp::Stamp {
                model: hash,
                origin: (origin + o).to_array(),
                turns: 0,
                mirror: false,
                carve_air: true,
            });
        }
        if ops.is_empty() {
            return Err(ApiError::invalid("path", "every voxel of the array says \"keep\": nothing to change"));
        }
        rep.pieces = ops.len();
        let n = ops.len();
        rep.edit = Some(self.commit_stored(author, a.label.as_deref().or(Some("voxels from an array")), ops, n)?);
        Ok(rep)
    }

    /// Save a model as a prefab, with its fine voxels kept when `detail`
    /// is over 1.
    pub(crate) fn save_prefab_detail(
        &mut self,
        name: &str,
        model: VoxelModel,
        detail: u8,
        description: &str,
        source: String,
        overwrite: bool,
    ) -> ApiResult<PrefabInfo> {
        if detail == 1 {
            return self.save_prefab(name, model, description, source, overwrite);
        }
        let small = crate::session::workshop::downsample(&model, detail as i32);
        let size = model.size().to_array();
        let (hash, _) = self.models.put(model)?;
        self.save_prefab(name, small, description, source, overwrite)?;
        let mut p = self.models.prefab(name)?;
        p.fine = Some(FineModel { model: hash, size, detail });
        self.models.prefab_save(name, &p)?;
        self.prefab_info(name)
    }
}
