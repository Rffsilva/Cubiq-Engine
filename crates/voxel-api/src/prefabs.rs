//! Prefab commands: copy a region of a world, import a `.vox` file, list,
//! inspect and delete. Placing a prefab is an `EditOp::Stamp` in an edit
//! batch, so it is journaled, undoable and replayable like any edit.

use std::collections::HashMap;
use std::sync::Arc;

use glam::IVec3;
use schemars::JsonSchema;
use serde::Serialize;
use voxel_gen::{MAX_MODEL_EDGE, MAX_MODEL_VOXELS, VoxelModel};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::{DETAILS, DETAILS_HELP, VOXEL};
use crate::materials;
use crate::models::{self, Prefab};
use crate::ops::Vec3m;
use crate::query::Sampler;
use crate::session::{Cancel, Session};

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MaterialShare {
    pub name: String,
    pub voxels: u64,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PrefabInfo {
    pub name: String,
    /// Voxels along x, y, z.
    pub size: [i32; 3],
    /// Metres along x, y, z.
    pub size_m: [f64; 3],
    pub solid_voxels: u64,
    pub materials: Vec<MaterialShare>,
    pub description: String,
    pub source: String,
    pub created: String,
    /// Content hash; edits that placed this prefab keep working even if
    /// the prefab is later replaced or deleted.
    pub model: String,
    /// Model voxels per world voxel edge: 1 = world voxels (6.25 cm),
    /// 2 = 3.1 cm, 4 = 1.6 cm, 8 = 8 mm, 16 = 4 mm. Finer prefabs are stamped into the
    /// world at world size; moving objects use the fine voxels.
    pub detail: u8,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ImportReport {
    pub prefab: PrefabInfo,
    /// Further prefabs made by the same import (one per object when a
    /// MagicaVoxel scene is imported with separate objects).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more: Vec<PrefabInfo>,
    /// How each colour in the file became a material.
    pub colours: Vec<ColourMapping>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ColourMapping {
    /// `#rrggbb` from the file.
    pub colour: String,
    pub material: String,
}

pub(crate) fn info(name: &str, p: &Prefab, mats: &materials::Materials) -> PrefabInfo {
    PrefabInfo {
        name: name.into(),
        size: p.size,
        size_m: p.size.map(|v| v as f64 * VOXEL),
        solid_voxels: p.solid,
        materials: p
            .materials
            .iter()
            .map(|&(m, n)| MaterialShare {
                name: mats.label(m),
                voxels: n,
            })
            .collect(),
        description: p.description.clone(),
        source: p.source.clone(),
        created: p.created.clone(),
        model: p.model.clone(),
        detail: p.fine.as_ref().map_or(1, |f| f.detail),
    }
}

/// Material ids with their colours, what imported colours match against.
pub(crate) type ImportPalette = Vec<(u16, [u8; 3])>;

pub(crate) fn check_description(d: &str) -> ApiResult<()> {
    if d.chars().count() > 500 || d.chars().any(|c| c.is_control() && c != '\n') {
        return Err(ApiError::invalid("description", "at most 500 printable characters"));
    }
    Ok(())
}

impl Session {
    pub fn writable_check(&self) -> ApiResult<()> {
        if !self.project_info()?.writable {
            return Err(ApiError::new(ErrorCode::ReadOnly, "the project is open read-only"));
        }
        Ok(())
    }

    pub(crate) fn save_prefab(
        &self,
        name: &str,
        model: VoxelModel,
        description: &str,
        source: String,
        overwrite: bool,
    ) -> ApiResult<PrefabInfo> {
        if !overwrite && self.models.prefab(name).is_ok() {
            return Err(ApiError::new(ErrorCode::AlreadyExists, format!("prefab '{name}' already exists"))
                .with_field("name")
                .with_hint("pass overwrite: true to replace it; places that already use it keep the old voxels"));
        }
        let (hash, model) = self.models.put(model)?;
        let p = Prefab::describe(&model, hash, description, source);
        self.models.prefab_save(name, &p)?;
        Ok(info(name, &p, self.materials()))
    }

    /// Copy the voxels in a box of the open world (edits included) into a
    /// prefab. With `trim`, the prefab shrinks to its solid voxels.
    #[allow(clippy::too_many_arguments)]
    pub fn prefab_from_region(
        &mut self,
        name: &str,
        min: Vec3m,
        max: Vec3m,
        description: &str,
        trim: bool,
        overwrite: bool,
        cancel: &Cancel,
    ) -> ApiResult<PrefabInfo> {
        self.writable_check()?;
        voxel_project::validate_name("prefab", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        check_description(description)?;
        let a = crate::ops::finite3_pub("min", min)?;
        let b = crate::ops::finite3_pub("max", max)?;
        let (lo, hi) = (a.min(b), a.max(b));
        let v0 = (lo / VOXEL).floor().as_ivec3();
        let v1 = (hi / VOXEL).ceil().as_ivec3();
        let size = v1 - v0;
        if size.min_element() < 1 {
            return Err(ApiError::invalid("max", "the box has no volume"));
        }
        let count = size.x as u64 * size.y as u64 * size.z as u64;
        if size.max_element() > MAX_MODEL_EDGE || count > MAX_MODEL_VOXELS as u64 {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "the box is {} x {} x {} voxels; a prefab can be at most {MAX_MODEL_EDGE} per side and {MAX_MODEL_VOXELS} voxels",
                    size.x, size.y, size.z
                ),
            )
            .with_field("max")
            .with_hint(format!(
                "{} m per side at most; split big structures into parts",
                MAX_MODEL_EDGE as f64 * VOXEL
            )));
        }
        let (world, source, _) = self.world_source()?;
        let mut s = Sampler::new(source, 0);
        let mut voxels = Vec::with_capacity(count as usize);
        for z in 0..size.z {
            cancel.check()?;
            for y in 0..size.y {
                for x in 0..size.x {
                    voxels.push(s.voxel(v0 + IVec3::new(x, y, z)));
                }
            }
        }
        let mut model = VoxelModel::new(size, voxels).expect("size checked");
        if trim {
            match models::solid_bounds(&model) {
                Some((l, h)) => model = models::crop(&model, l, h),
                None => {
                    return Err(ApiError::invalid("min", "the box holds no solid voxels").with_hint("check the box with region_stats"));
                }
            }
        }
        let source = format!(
            "copied from world '{world}', box [{:.3}, {:.3}, {:.3}] to [{:.3}, {:.3}, {:.3}]",
            lo.x, lo.y, lo.z, hi.x, hi.y, hi.z
        );
        self.save_prefab(name, model, description, source, overwrite)
    }

    /// A file to import: inside the project (relative path) or anywhere in
    /// the projects folder (absolute path), at most 64 MB.
    pub fn import_path(&self, path: &str) -> ApiResult<std::path::PathBuf> {
        let root = self.project_root()?;
        let file = if std::path::Path::new(path).is_absolute() {
            let p = std::path::PathBuf::from(path);
            let projects = self
                .projects_root()
                .ok_or_else(|| ApiError::invalid("path", "give a path inside the project"))?;
            let canon = p
                .canonicalize()
                .map_err(|e| ApiError::new(ErrorCode::NotFound, format!("{path}: {e}")).with_field("path"))?;
            let base = projects.canonicalize().unwrap_or(projects);
            if !canon.starts_with(&base) {
                return Err(ApiError::invalid("path", "the file must be inside the projects folder")
                    .with_hint("copy it into the project, for example into assets/import/"));
            }
            canon
        } else {
            voxel_project::fsutil::resolve_inside(&root, path).map_err(|e| ApiError::from(e).with_field("path"))?
        };
        let meta = std::fs::metadata(&file).map_err(|e| ApiError::new(ErrorCode::NotFound, format!("{path}: {e}")).with_field("path"))?;
        if meta.len() > 64 << 20 {
            return Err(ApiError::new(ErrorCode::LimitExceeded, "the file is larger than 64 MB").with_field("path"));
        }
        Ok(file)
    }

    /// The materials imported colours (0xRRGGBB) are matched against.
    /// With `exact`, every colour without a project material gets one of
    /// exactly that colour (named `<name>_N`, reused across imports), and
    /// only project materials are matched; otherwise colours snap to the
    /// built-in materials. Returns the palette and notes for the report.
    pub(crate) fn import_materials(
        &mut self,
        name: &str,
        path: &str,
        mut colours: Vec<u32>,
        exact: bool,
        extras: &HashMap<u32, crate::vox::VoxMaterial>,
    ) -> ApiResult<(ImportPalette, Vec<String>)> {
        let mut notes = Vec::new();
        if exact {
            colours.sort_unstable();
            colours.dedup();
            let mut mats = self.materials().clone();
            let mut created = 0;
            let base: String = name.chars().take(56).collect();
            let mut k = 0;
            for rgb in &colours {
                if mats.by_color(*rgb).is_none() {
                    // A fresh name: never recolour another import's material.
                    while mats.name_of_str(&format!("{base}_{k}")) {
                        k += 1;
                    }
                    let mname = format!("{base}_{k}");
                    let x = extras.get(rgb).copied().unwrap_or_default();
                    mats.define_full(&crate::materials::MaterialSpec {
                        surface: None,
                        name: mname,
                        color: format!("#{rgb:06x}"),
                        roughness: if x.glass {
                            0.05
                        } else if x.metal {
                            x.roughness.min(0.6)
                        } else {
                            0.85
                        },
                        emission: x.emission,
                        metal: x.metal,
                        variation: 0.2,
                        liquid: false,
                        transparency: if x.glass && !x.metal { 0.75 } else { 0.0 },
                        strands: None,
                        description: format!("colour from {path}"),
                    })?;
                    created += 1;
                }
            }
            if created > 0 {
                self.commit_materials(mats)?;
                notes.push(format!(
                    "created {created} project materials for the file's colours (named {name}_N); rename or recolour them with material_define"
                ));
            }
        } else {
            notes.push("colours were matched to the nearest built-in material".to_string());
        }
        let palette = self
            .materials()
            .list()
            .into_iter()
            .filter(|m| !m.emissive && m.project == exact && !voxel_core::materials::is_figure(m.id))
            .filter_map(|m| {
                let c = u32::from_str_radix(m.color.trim_start_matches('#'), 16).ok()?;
                Some((m.id, [(c >> 16) as u8, (c >> 8) as u8, c as u8]))
            })
            .collect();
        Ok((palette, notes))
    }

    /// Import a MagicaVoxel `.vox` file from inside the projects folder:
    /// the whole visible scene as one prefab. With `exact_colours`, every
    /// colour becomes a project material of exactly that colour;
    /// otherwise colours snap to built-in materials.
    pub fn prefab_import_vox(
        &mut self,
        name: &str,
        path: &str,
        description: &str,
        overwrite: bool,
        exact_colours: bool,
    ) -> ApiResult<ImportReport> {
        self.prefab_import_vox_with(name, path, description, overwrite, exact_colours, false)
    }

    /// As [`Session::prefab_import_vox`]; with `separate`, each object of
    /// the scene becomes its own prefab, named `<name>_<object name>` (or
    /// `<name>_<n>`), and the report lists them in `more`.
    pub fn prefab_import_vox_with(
        &mut self,
        name: &str,
        path: &str,
        description: &str,
        overwrite: bool,
        exact_colours: bool,
        separate: bool,
    ) -> ApiResult<ImportReport> {
        self.writable_check()?;
        voxel_project::validate_name("prefab", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        check_description(description)?;
        let file = self.import_path(path)?;
        let bytes = std::fs::read(&file).map_err(|e| ApiError::new(ErrorCode::Io, format!("{path}: {e}")))?;
        let vox = models::parse_vox(&bytes).map_err(|e| ApiError::invalid("path", e))?;
        let groups = crate::vox::groups(&vox, separate);
        let mut placed = Vec::new();
        for (obj, inst) in &groups {
            let (size, pts) = crate::vox::place(&vox, inst).map_err(|e| ApiError::invalid("path", e))?;
            placed.push((obj.clone(), size, pts));
        }
        let rgb = |ci: u8| {
            let p = vox.palette[ci as usize];
            (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32
        };
        let colours: Vec<u32> = placed.iter().flat_map(|p| p.2.iter().map(|(_, ci)| rgb(*ci))).collect();
        let extras: HashMap<u32, crate::vox::VoxMaterial> = vox.materials.iter().map(|(ci, m)| (rgb(*ci), *m)).collect();
        let (palette, mut notes) = self.import_materials(name, path, colours, exact_colours, &extras)?;
        let mut map: HashMap<u8, u16> = HashMap::new();
        let mut used: Vec<([u8; 3], u16)> = Vec::new();
        for (_, _, pts) in &placed {
            for (_, ci) in pts {
                map.entry(*ci).or_insert_with(|| {
                    let p = vox.palette[*ci as usize];
                    let m = models::nearest_material(&palette, [p[0], p[1], p[2]]);
                    used.push(([p[0], p[1], p[2]], m));
                    m
                });
            }
        }
        used.sort();
        used.dedup();
        if !vox.own_palette {
            notes.push("the file has no palette of its own: MagicaVoxel's default palette was used".into());
        }
        if !vox.materials.is_empty() && exact_colours {
            notes.push(format!(
                "{} colours carry MagicaVoxel material settings (metal, glass or glow)",
                vox.materials.len()
            ));
        }
        if vox.models > 1 && !separate {
            notes.push(format!(
                "the scene's {} objects were imported together, as laid out in MagicaVoxel (separate: true makes one prefab each)",
                groups[0].1.len()
            ));
        }
        let file_name = file.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
        let mut infos = Vec::new();
        let mut taken: Vec<String> = Vec::new();
        for (k, (obj, size, pts)) in placed.iter().enumerate() {
            let pname = if separate {
                let stem: String = obj
                    .as_deref()
                    .map(crate::packs::clean_name)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| k.to_string());
                let mut n = format!("{}_{}", name, stem).chars().take(63).collect::<String>();
                let mut j = 2;
                while taken.contains(&n) {
                    n = format!("{}_{}_{j}", name, stem).chars().take(63).collect();
                    j += 1;
                }
                n
            } else {
                name.to_string()
            };
            taken.push(pname.clone());
            let model = crate::vox::to_model(*size, pts, &map).map_err(|e| ApiError::invalid("path", e))?;
            let src = match obj {
                Some(o) if separate => format!("imported from {file_name} (object '{o}')"),
                _ => format!("imported from {file_name}"),
            };
            infos.push(self.save_prefab(&pname, model, description, src, overwrite)?);
        }
        let mut infos = infos.into_iter();
        let prefab = infos
            .next()
            .ok_or_else(|| ApiError::invalid("path", "the file has nothing to import"))?;
        Ok(ImportReport {
            prefab,
            more: infos.collect(),
            colours: used
                .into_iter()
                .map(|(c, m)| ColourMapping {
                    colour: format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
                    material: self.materials().label(m),
                })
                .collect(),
            notes,
        })
    }

    pub fn prefab_list(&self) -> ApiResult<Vec<PrefabInfo>> {
        self.project_root()?;
        let mut out = Vec::new();
        let names = self.models.prefab_names()?;
        let read = crate::par::map(names.len(), |i| self.models.prefab(&names[i]));
        for (n, p) in names.into_iter().zip(read) {
            match p {
                Ok(p) => out.push(info(&n, &p, self.materials())),
                Err(e) => log::warn!("prefab {n}: {e}"),
            }
        }
        Ok(out)
    }

    pub fn prefab_info(&self, name: &str) -> ApiResult<PrefabInfo> {
        Ok(info(name, &self.models.prefab(name)?, self.materials()))
    }

    pub fn prefab_delete(&mut self, name: &str) -> ApiResult<()> {
        self.writable_check()?;
        self.models.prefab_delete(name)?;
        self.clay_release(name)
    }

    /// The prefab's voxels, for previews.
    pub fn prefab_model(&self, name: &str) -> ApiResult<Arc<VoxelModel>> {
        let p = self.models.prefab(name)?;
        self.models.get(&p.model)
    }
}

/// One shape of a prefab built from shapes ([`Session::prefab_from_shapes`]).
#[derive(Clone, Debug, PartialEq, serde::Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShapePart {
    /// The shape, in metres. Only where the shapes are relative to each
    /// other matters: the prefab is trimmed to its solid voxels.
    pub shape: crate::ops::ShapeSpec,
    /// What to fill it with (a material name or id). Leave out with
    /// `carve`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<materials::MaterialRef>,
    /// Cut this shape out of the shapes before it (a hole, a doorway, a
    /// hollow).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub carve: bool,
}

/// Most shapes in one prefab.
pub const MAX_SHAPE_PARTS: usize = 64;
/// Longest side of a prefab built from shapes, metres.
pub const MAX_SHAPES_SIDE: f64 = 16.0;

impl Session {
    /// Build a prefab from boxes, spheres, cylinders and capsules, in
    /// order (later shapes win where they overlap; `carve` cuts), without
    /// building it in a world first.
    pub fn prefab_from_shapes(
        &mut self,
        name: &str,
        description: &str,
        parts: &[ShapePart],
        overwrite: bool,
        cancel: &Cancel,
    ) -> ApiResult<PrefabInfo> {
        self.prefab_from_shapes_detail(name, description, parts, 1, overwrite, cancel)
    }

    /// [`Self::prefab_from_shapes`] with finer voxels: `detail` model
    /// voxels per world voxel edge (1: 6.25 cm, 2: 3.1 cm, 4: 1.6 cm, 8: 8 mm, 16: 4 mm).
    /// Finer prefabs keep their fine voxels for moving objects (rig parts,
    /// held things) and stamp a world-size copy.
    pub fn prefab_from_shapes_detail(
        &mut self,
        name: &str,
        description: &str,
        parts: &[ShapePart],
        detail: u8,
        overwrite: bool,
        cancel: &Cancel,
    ) -> ApiResult<PrefabInfo> {
        self.writable_check()?;
        if !DETAILS.contains(&detail) {
            return Err(ApiError::invalid("detail", DETAILS_HELP));
        }
        let vox = VOXEL / detail as f64;
        let max_side = if detail == 1 { MAX_SHAPES_SIDE } else { 8.0 / detail as f64 };
        voxel_project::validate_name("prefab", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        check_description(description)?;
        if parts.is_empty() || parts.len() > MAX_SHAPE_PARTS {
            return Err(ApiError::invalid("parts", format!("give 1 to {MAX_SHAPE_PARTS} shapes")));
        }
        let mut shapes = Vec::with_capacity(parts.len());
        let (mut lo, mut hi) = (glam::DVec3::splat(f64::INFINITY), glam::DVec3::splat(f64::NEG_INFINITY));
        for (i, p) in parts.iter().enumerate() {
            let field = format!("parts[{i}]");
            let shape = p.shape.to_shape_voxel(&format!("{field}.shape"), vox)?;
            let material = match (&p.material, p.carve) {
                (Some(_), true) => {
                    return Err(ApiError::invalid(format!("{field}.material"), "a carve shape takes no material"));
                }
                (None, false) => {
                    return Err(
                        ApiError::invalid(format!("{field}.material"), "give the material to fill the shape with")
                            .with_hint("for example \"material\": \"gold\", or \"carve\": true to cut a hole"),
                    );
                }
                (Some(m), false) => self.materials().resolve(&format!("{field}.material"), m)?,
                (None, true) => 0,
            };
            if !p.carve {
                let (a, b) = shape.bounds();
                lo = lo.min(a);
                hi = hi.max(b);
            }
            shapes.push((shape, material, p.carve));
        }
        if !lo.is_finite() {
            return Err(ApiError::invalid("parts", "every shape carves: nothing is left to keep")
                .with_hint("give at least one shape with a material"));
        }
        let side = (hi - lo).max_element();
        if side > max_side {
            return Err(ApiError::invalid(
                "parts",
                format!("the shapes span {side:.1} m; a prefab from shapes at detail {detail} is at most {max_side} m on a side"),
            )
            .with_hint(if detail > 1 {
                "use a lower detail, or make the thing from several prefabs"
            } else {
                "build bigger things in a world and save them with prefab_from_region"
            }));
        }
        // Every voxel whose centre is inside the shapes.
        let v0 = (lo / vox).floor().as_ivec3();
        let v1 = (hi / vox).ceil().as_ivec3();
        let size = v1 - v0;
        let mut voxels = vec![0u16; (size.x * size.y * size.z) as usize];
        let (mut smin, mut smax) = (IVec3::MAX, IVec3::MIN);
        for z in 0..size.z {
            cancel.check()?;
            for y in 0..size.y {
                for x in 0..size.x {
                    let c = ((v0 + IVec3::new(x, y, z)).as_dvec3() + 0.5) * vox;
                    let mut m = 0u16;
                    for (shape, material, carve) in &shapes {
                        if shape.sdf(c) <= 0.0 {
                            m = if *carve { 0 } else { *material };
                        }
                    }
                    if m != 0 {
                        voxels[(x + size.x * (y + size.y * z)) as usize] = m;
                        let v = IVec3::new(x, y, z);
                        smin = smin.min(v);
                        smax = smax.max(v);
                    }
                }
            }
        }
        if smin.x > smax.x {
            return Err(ApiError::invalid(
                "parts",
                format!("the shapes hold no voxel (each side must be at least {:.4} m)", vox),
            ));
        }
        // Trim to the solid voxels.
        let t = smax - smin + IVec3::ONE;
        let mut trimmed = Vec::with_capacity((t.x * t.y * t.z) as usize);
        for z in smin.z..=smax.z {
            for y in smin.y..=smax.y {
                for x in smin.x..=smax.x {
                    trimmed.push(voxels[(x + size.x * (y + size.y * z)) as usize]);
                }
            }
        }
        let model = VoxelModel::new(t, trimmed).ok_or_else(|| ApiError::invalid("parts", "the prefab is too big"))?;
        let source = format!("built from {} shape(s)", parts.len());
        self.save_prefab_detail(name, model, detail, description, source, overwrite)
    }

    /// Saves a model of `detail` voxels to a world voxel: moving objects show
    /// those, the world gets them shrunk to its own size.
    pub(crate) fn save_prefab_detail(
        &mut self,
        name: &str,
        model: VoxelModel,
        detail: u8,
        description: &str,
        source: String,
        overwrite: bool,
    ) -> ApiResult<PrefabInfo> {
        if detail <= 1 {
            return self.save_prefab(name, model, description, source, overwrite);
        }
        let small = crate::session::workshop::downsample(&model, detail as i32);
        let size = model.size().to_array();
        let (hash, _) = self.models.put(model)?;
        self.save_prefab(name, small, description, source, overwrite)?;
        let mut p = self.models.prefab(name)?;
        p.fine = Some(crate::models::FineModel { model: hash, size, detail });
        self.models.prefab_save(name, &p)?;
        Ok(info(name, &p, self.materials()))
    }
}
