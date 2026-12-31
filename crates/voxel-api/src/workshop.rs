//! Model workshop: build or change one prefab in a world of its own.
//!
//! A workshop is an ordinary project world (`model-<prefab>`) with a
//! concrete floor and a box where the model is built. Every editing tool
//! works there unchanged, edits are journaled and undoable, and a shared
//! world can be a workshop too, so people and agents build models the same
//! way they build levels.
//!
//! A model can be finer than the world: with `detail` 2 to 16, each world
//! voxel of the workshop stands for one model voxel of 3.1 cm down to 4 mm,
//! so the model is built at 2x or 4x its real size. Saving stores both the
//! fine voxels (for moving objects) and a copy shrunk to world voxels (for
//! stamping into a world).

use std::sync::Arc;

use glam::IVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MAX_MODEL_EDGE, MAX_MODEL_VOXELS, VoxelModel};

use super::act::CUBE;
use super::{Cancel, EditResult, Session};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::fracture;
use crate::limits::{DETAILS, DETAILS_HELP, VOXEL};
use crate::models;
use crate::ops::{EditOp, ShapeSpec, StoredOp};
use crate::prefabs::{PrefabInfo, check_description};
use crate::query::Sampler;

/// The workshop settings file in the world's folder.
pub const WORKSHOP_FILE: &str = "workshop.toml";
/// World name prefix of workshops.
pub const WORKSHOP_PREFIX: &str = "model-";
/// Empty space kept around an existing prefab when it opens, voxels.
const MARGIN: i32 = 4;

/// Open (or start) the workshop of a prefab.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkshopOpen {
    /// The prefab to build or change. A name with no prefab yet starts an
    /// empty box; an existing prefab is placed in the box to work on.
    pub prefab: String,
    /// Box size for a new model, in model voxels [x, y, z]. Default
    /// [32, 32, 32]. An existing prefab gets a box that fits it with 4
    /// voxels to spare at the sides and top.
    #[serde(default)]
    pub size: Option<[i32; 3]>,
    /// Model voxels per world voxel edge, for a new model: 1 (6.25 cm, the
    /// world's own size), 2 (3.1 cm), 4 (1.6 cm), 8 (8 mm) or 16 (4 mm). Default 1.
    /// Use 2 or 4 for small detailed things: tools, weapons, furniture,
    /// props; 8 or 16 for faces, hands and jewellery.
    #[serde(default)]
    pub detail: Option<u8>,
}

/// What `workshop.toml` holds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Workshop {
    pub prefab: String,
    pub detail: u8,
    /// Box minimum corner, workshop world voxels.
    pub min: [i32; 3],
    /// Box size, voxels.
    pub size: [i32; 3],
}

impl Workshop {
    pub fn lo(&self) -> IVec3 {
        IVec3::from_array(self.min)
    }

    pub fn hi(&self) -> IVec3 {
        self.lo() + IVec3::from_array(self.size)
    }

    /// The plane through the box centre across `axis`, metres.
    pub fn centre_m(&self, axis: MirrorAxis) -> f64 {
        let i = axis.index();
        (self.min[i] as f64 + self.size[i] as f64 / 2.0) * VOXEL
    }
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct WorkshopInfo {
    /// The workshop world (now open).
    pub world: String,
    pub prefab: String,
    /// Model voxels per world voxel edge (1, 2, 4, 8 or 16).
    pub detail: u8,
    /// Build inside this box (metres in the workshop world). Everything
    /// solid in it is the model when you save.
    pub box_min: [f64; 3],
    pub box_max: [f64; 3],
    /// Box size, model voxels.
    pub size: [i32; 3],
    /// Real size of one model voxel, metres.
    pub model_voxel_m: f64,
    /// Real size of the whole box once saved, metres.
    pub real_size_m: [f64; 3],
    /// True if this call made the workshop.
    pub created: bool,
    pub hint: String,
}

/// Save the workshop's box as its prefab.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkshopSave {
    /// Save under another name instead (a copy); the workshop stays tied
    /// to its own prefab.
    #[serde(default)]
    pub save_as: Option<String>,
    /// New description; the old one is kept when left out.
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MirrorAxis {
    /// Mirror left and right (across the box's middle in x).
    X,
    /// Mirror front and back (across the box's middle in z).
    Z,
}

impl MirrorAxis {
    fn index(self) -> usize {
        match self {
            MirrorAxis::X => 0,
            MirrorAxis::Z => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MirrorFrom {
    /// Copy the low half (smaller x or z) onto the high half.
    Low,
    /// Copy the high half onto the low half.
    High,
}

/// Copy one half of the workshop box onto the other, mirrored.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkshopMirror {
    pub axis: MirrorAxis,
    pub from: MirrorFrom,
}

/// The world name of a prefab's workshop.
pub fn workshop_world(prefab: &str) -> ApiResult<String> {
    voxel_project::validate_name("prefab", prefab).map_err(|e| ApiError::from(e).with_field("prefab"))?;
    let w = format!("{WORKSHOP_PREFIX}{prefab}");
    if w.len() > voxel_project::names::MAX_NAME {
        return Err(ApiError::invalid(
            "prefab",
            "the name is too long for a workshop (at most 58 characters)",
        ));
    }
    Ok(w)
}

/// Shrink a model by `d` per edge: a block becomes solid when at least
/// half of it is, with its most common material. Thin parts that would
/// vanish entirely keep the model from going empty: if nothing survives,
/// any solid voxel counts.
pub fn downsample(m: &VoxelModel, d: i32) -> VoxelModel {
    let m = m.open();
    let shrink = |half: bool| {
        let s = m.size();
        let out = (s + IVec3::splat(d - 1)) / d;
        let mut voxels = Vec::with_capacity((out.x * out.y * out.z) as usize);
        let mut counts: Vec<(u16, u32)> = Vec::new();
        for oz in 0..out.z {
            for oy in 0..out.y {
                for ox in 0..out.x {
                    counts.clear();
                    let mut solid = 0;
                    for z in oz * d..(oz * d + d).min(s.z) {
                        for y in oy * d..(oy * d + d).min(s.y) {
                            for x in ox * d..(ox * d + d).min(s.x) {
                                let v = m.get(IVec3::new(x, y, z)).unwrap_or(0);
                                if v == 0 || v == voxel_gen::MODEL_KEEP {
                                    continue;
                                }
                                solid += 1;
                                match counts.iter_mut().find(|c| c.0 == v) {
                                    Some(c) => c.1 += 1,
                                    None => counts.push((v, 1)),
                                }
                            }
                        }
                    }
                    let need = if half { (d * d * d) as u32 / 2 } else { 1 };
                    let v = if solid >= need.max(1) {
                        // Most common; ties go to the lower id (deterministic).
                        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                        counts[0].0
                    } else {
                        0
                    };
                    voxels.push(v);
                }
            }
        }
        VoxelModel::new(out, voxels).expect("size from a valid model")
    };
    let half = shrink(true);
    if half.voxels().iter().any(|&v| v != 0) {
        half
    } else {
        shrink(false)
    }
}

/// The same edit on the other side of a mirror plane at `c` metres across
/// `axis`, or None for ops that have no simple mirror (stamps, brushes).
pub fn mirror_op(op: &EditOp, axis: MirrorAxis, c: f64) -> Option<EditOp> {
    let i = axis.index();
    let m = |p: [f64; 3]| {
        let mut q = p;
        q[i] = 2.0 * c - p[i];
        q
    };
    let shape = |s: &ShapeSpec| match s {
        ShapeSpec::Sphere { center, radius } => ShapeSpec::Sphere {
            center: m(*center),
            radius: *radius,
        },
        ShapeSpec::Box { min, max } => ShapeSpec::Box {
            min: m(*min),
            max: m(*max),
        },
        ShapeSpec::Cylinder { base, height, radius } => ShapeSpec::Cylinder {
            base: m(*base),
            height: *height,
            radius: *radius,
        },
        ShapeSpec::Capsule { a, b, radius } => ShapeSpec::Capsule {
            a: m(*a),
            b: m(*b),
            radius: *radius,
        },
    };
    Some(match op {
        EditOp::Carve { shape: s } => EditOp::Carve { shape: shape(s) },
        EditOp::Fill { shape: s, material } => EditOp::Fill {
            shape: shape(s),
            material: material.clone(),
        },
        EditOp::Paint { shape: s, material } => EditOp::Paint {
            shape: shape(s),
            material: material.clone(),
        },
        EditOp::Replace { shape: s, from, to } => EditOp::Replace {
            shape: shape(s),
            from: from.clone(),
            to: to.clone(),
        },
        EditOp::Stamp { .. }
        | EditOp::Sculpt(_)
        | EditOp::Texture(_)
        | EditOp::Scatter(_)
        | EditOp::Graph(_)
        | EditOp::Spline(_)
        | EditOp::FillWater(_) => {
            return None;
        }
    })
}

fn check_box(size: [i32; 3]) -> ApiResult<()> {
    let s = IVec3::from_array(size);
    if s.min_element() < 1 || s.max_element() > MAX_MODEL_EDGE {
        return Err(ApiError::invalid("size", format!("each side must be 1 to {MAX_MODEL_EDGE} voxels")));
    }
    if s.x as u64 * s.y as u64 * s.z as u64 > MAX_MODEL_VOXELS as u64 {
        return Err(ApiError::new(
            ErrorCode::LimitExceeded,
            format!("the box holds more than {MAX_MODEL_VOXELS} voxels"),
        )
        .with_field("size"));
    }
    Ok(())
}

impl Session {
    /// Open the workshop of a prefab, making it first if needed.
    pub fn workshop_open(&mut self, author: &str, req: &WorkshopOpen) -> ApiResult<WorkshopInfo> {
        let world = workshop_world(&req.prefab)?;
        self.writable_project()?;
        if let Some(d) = req.detail
            && !DETAILS.contains(&d)
        {
            return Err(ApiError::invalid("detail", DETAILS_HELP));
        }
        let exists = self.project()?.list_worlds()?.contains(&world);
        if exists {
            self.world_open(&world)?;
            let ws = self.workshop()?.ok_or_else(|| {
                ApiError::new(ErrorCode::Corrupt, format!("world '{world}' has no {WORKSHOP_FILE}"))
                    .with_hint("delete that world, then open the workshop again")
            })?;
            return Ok(self.workshop_info_of(&world, &ws, false));
        }
        let prefab = self.models.prefab(&req.prefab).ok();
        // What to place in the box, and its size in model voxels.
        let (start, detail, size) = match &prefab {
            Some(p) => {
                let (hash, size, detail) = match &p.fine {
                    Some(f) => (f.model.clone(), f.size, f.detail),
                    None => (p.model.clone(), p.size, 1),
                };
                self.models.get(&hash)?;
                let s = IVec3::from_array(size) + IVec3::new(2 * MARGIN, MARGIN, 2 * MARGIN);
                let s = s.min(IVec3::splat(MAX_MODEL_EDGE));
                (Some((hash, size)), detail, s.to_array())
            }
            None => (None, req.detail.unwrap_or(1), req.size.unwrap_or([32, 32, 32])),
        };
        check_box(size)?;
        let ws = Workshop {
            prefab: req.prefab.clone(),
            detail,
            min: [-size[0] / 2, 0, -size[2] / 2],
            size,
        };
        let params = serde_json::json!({"height": 0.0, "top": "concrete", "under": "concrete"});
        let desc = format!("Workshop for the prefab '{}' (model building, not a level)", req.prefab);
        self.world_create(&world, "flat", &params, 0, &desc, false)?;
        let text = toml::to_string(&ws).map_err(|e| ApiError::internal(e.to_string()))?;
        let path = self.project()?.world_dir(&world).join(WORKSHOP_FILE);
        std::fs::write(&path, text).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))?;
        if let Some((hash, msize)) = start {
            let free = IVec3::from_array(size) - IVec3::from_array(msize);
            let origin = ws.lo() + IVec3::new(free.x / 2, 0, free.z / 2);
            let op = StoredOp::Stamp {
                model: hash,
                origin: origin.to_array(),
                turns: 0,
                mirror: false,
                carve_air: false,
            };
            self.commit_stored(author, Some("open in workshop"), vec![op], 1)?;
        }
        Ok(self.workshop_info_of(&world, &ws, true))
    }

    /// The open world's workshop settings, or None if it is not a workshop.
    pub fn workshop(&self) -> ApiResult<Option<Workshop>> {
        let w = self.world()?.name.clone();
        let path = self.project()?.world_dir(&w).join(WORKSHOP_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))),
        };
        let ws: Workshop =
            toml::from_str(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("worlds/{w}/{WORKSHOP_FILE}: {e}")))?;
        if !DETAILS.contains(&ws.detail) || check_box(ws.size).is_err() {
            return Err(ApiError::new(
                ErrorCode::Corrupt,
                format!("worlds/{w}/{WORKSHOP_FILE}: bad detail or size"),
            ));
        }
        Ok(Some(ws))
    }

    fn need_workshop(&self) -> ApiResult<Workshop> {
        self.workshop()?.ok_or_else(|| {
            ApiError::precondition("the open world is not a model workshop").with_hint("call workshop_open with the prefab's name first")
        })
    }

    pub fn workshop_info(&self) -> ApiResult<WorkshopInfo> {
        let ws = self.need_workshop()?;
        Ok(self.workshop_info_of(&self.world()?.name, &ws, false))
    }

    fn workshop_info_of(&self, world: &str, ws: &Workshop, created: bool) -> WorkshopInfo {
        let v = VOXEL / ws.detail as f64;
        WorkshopInfo {
            world: world.into(),
            prefab: ws.prefab.clone(),
            detail: ws.detail,
            box_min: ws.lo().as_dvec3().to_array().map(|c| c * VOXEL),
            box_max: ws.hi().as_dvec3().to_array().map(|c| c * VOXEL),
            size: ws.size,
            model_voxel_m: v,
            real_size_m: ws.size.map(|s| s as f64 * v),
            created,
            hint: if ws.detail == 1 {
                "build inside the box with edit ops, then call workshop_save".into()
            } else {
                format!(
                    "the model is shown {}x its real size: one 6.25 cm voxel here is one {:.4} m model voxel; build inside the box, then call workshop_save",
                    ws.detail, v
                )
            },
        }
    }

    fn workshop_voxels(&self, lo: IVec3, size: IVec3, cancel: &Cancel) -> ApiResult<VoxelModel> {
        let (_, source, _) = self.world_source()?;
        let mut s = Sampler::new(source, 0);
        let mut voxels = Vec::with_capacity((size.x * size.y * size.z) as usize);
        for z in 0..size.z {
            cancel.check()?;
            for y in 0..size.y {
                for x in 0..size.x {
                    voxels.push(s.voxel(lo + IVec3::new(x, y, z)));
                }
            }
        }
        Ok(VoxelModel::new(size, voxels).expect("box checked"))
    }

    /// Save what is in the workshop box as the prefab (replacing it).
    /// Places that already stamped the old version keep it.
    pub fn workshop_save(&mut self, req: &WorkshopSave, cancel: &Cancel) -> ApiResult<PrefabInfo> {
        self.writable_check()?;
        let ws = self.need_workshop()?;
        let name = req.save_as.clone().unwrap_or_else(|| ws.prefab.clone());
        voxel_project::validate_name("prefab", &name).map_err(|e| ApiError::from(e).with_field("save_as"))?;
        if let Some(d) = &req.description {
            check_description(d)?;
        }
        let old = self.models.prefab(&name).ok();
        let description = req
            .description
            .clone()
            .or_else(|| old.as_ref().map(|p| p.description.clone()))
            .unwrap_or_default();
        let full = self.workshop_voxels(ws.lo(), IVec3::from_array(ws.size), cancel)?;
        let Some((l, h)) = models::solid_bounds(&full) else {
            return Err(ApiError::precondition("the workshop box is empty").with_hint("build something inside the box first"));
        };
        let fine = models::crop(&full, l, h);
        let source = format!("built in the workshop '{}'", self.world()?.name);
        cancel.check()?;
        self.save_prefab_detail(&name, fine, ws.detail, &description, source, true)
    }

    /// Copy one half of the box onto the other half, mirrored, as one
    /// undoable edit. Build one side, then mirror for a symmetric model.
    pub fn workshop_mirror(&mut self, author: &str, req: &WorkshopMirror, cancel: &Cancel) -> ApiResult<EditResult> {
        let ws = self.need_workshop()?;
        let i = req.axis.index();
        let (lo, size) = (ws.lo(), IVec3::from_array(ws.size));
        let n = size[i];
        if n < 2 {
            return Err(ApiError::precondition("the box is one voxel wide on that axis"));
        }
        // Destination half (the middle slice of an odd box stays).
        let (d0, d1) = match req.from {
            MirrorFrom::Low => ((n + 1) / 2, n),
            MirrorFrom::High => (0, n / 2),
        };
        let full = self.workshop_voxels(lo, size, cancel)?;
        let mut dsize = size;
        dsize[i] = d1 - d0;
        let mut voxels = Vec::with_capacity((dsize.x * dsize.y * dsize.z) as usize);
        for z in 0..dsize.z {
            for y in 0..dsize.y {
                for x in 0..dsize.x {
                    let mut v = IVec3::new(x, y, z);
                    v[i] += d0;
                    v[i] = n - 1 - v[i];
                    voxels.push(full.get(v).unwrap_or(0));
                }
            }
        }
        let model = VoxelModel::new(dsize, voxels).expect("half of a valid box");
        let (hash, _): (String, Arc<VoxelModel>) = self.models.put(model)?;
        let mut origin = lo;
        origin[i] += d0;
        let op = StoredOp::Stamp {
            model: hash,
            origin: origin.to_array(),
            turns: 0,
            mirror: false,
            carve_air: true,
        };
        let label = format!(
            "mirror {} half onto {}",
            match req.from {
                MirrorFrom::Low => "low",
                MirrorFrom::High => "high",
            },
            match req.axis {
                MirrorAxis::X => "x",
                MirrorAxis::Z => "z",
            }
        );
        self.commit_stored(author, Some(&label), vec![op], 1)
    }

    /// A prefab's voxels for a moving object: the fine version when there
    /// is one, with the size of one voxel in metres.
    /// `#<hash>` names a stored model directly (debris, runtime objects);
    /// `@<name>` a built-in model (the parts of built-in rigs).
    pub fn prefab_object(&self, name: &str) -> ApiResult<(String, Arc<VoxelModel>, f64)> {
        if name.contains(fracture::CUT) {
            let (p, voxel) = self.broken_piece(name)?;
            return Ok((p.hash.clone(), p.model.clone(), voxel));
        }
        if let Some(hash) = name.strip_prefix('#') {
            return Ok((hash.to_string(), self.models.get(hash)?, VOXEL));
        }
        if let Some(m) = name.strip_prefix(CUBE) {
            let id = self.materials().resolve("material", &m.into())?;
            let cube = VoxelModel::new(IVec3::ONE, vec![id]).ok_or_else(|| ApiError::invalid("material", "not a material"))?;
            return Ok((models::hash(&cube), Arc::new(cube), VOXEL));
        }
        if name.starts_with('@') {
            return super::rigs::builtin_object(name);
        }
        let p = self.models.prefab(name)?;
        match &p.fine {
            Some(f) => Ok((f.model.clone(), self.models.get(&f.model)?, VOXEL / f.detail as f64)),
            None => Ok((p.model.clone(), self.models.get(&p.model)?, VOXEL)),
        }
    }

    /// The colours a prefab names, which an entity can draw in others
    /// (none for `#<hash>` models, cubes and built-in ones).
    pub fn prefab_colours(&self, name: &str) -> Vec<crate::models::PrefabColour> {
        if name.starts_with(['#', '@']) || name.starts_with(CUBE) || name.contains(fracture::CUT) {
            return Vec::new();
        }
        self.models.prefab(name).map(|p| p.colours).unwrap_or_default()
    }

    /// A piece of a broken thing from its name (see [`fracture`]), and its
    /// voxel size.
    pub fn broken_piece(&self, name: &str) -> ApiResult<(Arc<fracture::Piece>, f64)> {
        let (whole, cuts) =
            fracture::parse_name(name).ok_or_else(|| ApiError::invalid("model", format!("'{name}' does not name a piece of a model")))?;
        let (hash, model, voxel) = self.prefab_object(whole)?;
        Ok((fracture::piece(&hash, &model, &cuts)?, voxel))
    }
}
