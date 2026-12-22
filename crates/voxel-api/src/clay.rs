//! Models written in Clay, the engine's 3D model language (crate
//! voxel-clay): the text is kept in `assets/clay/<name>.clay`, and becomes
//! a prefab with its own materials and, if it has joints, a rig.
//!
//! Building a model takes seconds, so [`build`] works without a session;
//! only [`Session::clay_save`] needs the project.

use std::collections::HashMap;

use glam::IVec3;
use schemars::JsonSchema;
use serde::Serialize;
use voxel_clay::model::Surface;
use voxel_clay::report::{Report, report};
use voxel_clay::{Field, Fine, Mesh, Model, Paint};
use voxel_gen::{MAX_MODEL_EDGE, MAX_MODEL_VOXELS, VoxelModel};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::materials::{MaterialSpec, ProjectMaterial};
use crate::mesh_import::reduce_colours;
use crate::models::FineModel;
use crate::prefabs::{PrefabInfo, check_description};
use crate::session::Session;
use crate::session::rigs::RigInfo;

/// Largest text: a copy of a detailed model runs to a few MB.
const MAX_SOURCE: usize = 16 << 20;
/// Most parts a rig made from a model gets; small ones join their parent.
const RIG_PARTS: usize = 48;

/// Voxels of a model or of one of its parts, with the box they fill.
struct Cells {
    lo: IVec3,
    size: IVec3,
    cells: Vec<(IVec3, Paint)>,
}

struct RigPart {
    name: String,
    parent: Option<usize>,
    /// Joint, voxels from the model's origin on the floor.
    joint: glam::Vec3,
    cells: Cells,
}

/// A model worked out and looked at, ready to save.
pub struct Built {
    pub source: String,
    pub model: Model,
    pub mesh: Mesh,
    pub report: Report,
    detail: u8,
    whole: Cells,
    rig: Vec<RigPart>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ClaySaved {
    /// `assets/clay/<name>.clay`.
    pub file: String,
    pub prefab: PrefabInfo,
    /// The rig, when the model has joints.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig: Option<RigInfo>,
    /// Materials made for its colours.
    pub new_materials: usize,
    pub notes: Vec<String>,
}

/// Reads a text; mistakes name their line.
pub fn parse(source: &str, style: Option<&str>) -> ApiResult<Model> {
    if source.len() > MAX_SOURCE {
        return Err(ApiError::new(ErrorCode::LimitExceeded, "a Clay text is at most 16 MB").with_field("source"));
    }
    let style = match style {
        None => None,
        Some(s) => Some(voxel_clay::style(s).ok_or_else(|| {
            let all: Vec<&str> = voxel_clay::styles().iter().map(|s| s.name.as_str()).collect();
            ApiError::invalid("style", format!("there is no style '{s}'")).with_hint(format!("styles: {}", all.join(" ")))
        })?),
    };
    voxel_clay::parse_with(source, style)
        .map_err(|e| ApiError::invalid("source", e.to_string()).with_hint("model_language has the whole language; nothing was saved"))
}

/// The report on a model as it stands when posed.
pub fn look(model: &Model) -> (Model, Mesh, Report) {
    let m = model.posed();
    let mesh = voxel_clay::mesh(&m, Fine::default());
    let names: Vec<String> = m.parts.iter().map(|p| p.name.clone()).collect();
    let r = report(&mesh, &names, Some(&m));
    (m, mesh, r)
}

fn boxed(cells: Vec<(IVec3, Paint)>) -> Cells {
    let (lo, hi) = cells.iter().fold((IVec3::MAX, IVec3::MIN), |(a, b), c| (a.min(c.0), b.max(c.0)));
    Cells {
        lo,
        size: hi - lo + IVec3::ONE,
        cells,
    }
}

/// Works a text out. `detail`: 1, 2 or 4 model voxels to a world voxel,
/// or None for the finest that fits. `rig`: also cut it at its joints.
pub fn build(source: &str, detail: Option<u8>, rig: bool) -> ApiResult<Built> {
    if detail.is_some_and(|d| ![1, 2, 4].contains(&d)) {
        return Err(ApiError::invalid(
            "detail",
            "detail is 1 (6.25 cm voxels), 2 (3.125 cm) or 4 (1.5625 cm)",
        ));
    }
    let model = parse(source, None)?;
    if voxel_clay::mesh::is_empty(&model) {
        return Err(ApiError::invalid("source", "the model has no shapes").with_hint("add one, for example: ball size=0.5"));
    }
    let posed = model.posed();
    let f = Field::new(&posed);
    let size = (f.hi - f.lo).as_dvec3();
    let fits = |d: u8| {
        let n = (size / (VOXEL / d as f64)).ceil() + 2.0;
        n.max_element() <= MAX_MODEL_EDGE as f64 && n.x * n.y * n.z <= MAX_MODEL_VOXELS as f64
    };
    let detail = match detail {
        Some(d) if fits(d) => d,
        Some(_) if fits(1) => {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "a model of {:.1} x {:.1} x {:.1} m is too big for that detail",
                    size.x, size.y, size.z
                ),
            )
            .with_field("detail")
            .with_hint("leave detail out to get the finest that fits"));
        }
        _ => [4, 2, 1].into_iter().find(|d| fits(*d)).ok_or_else(|| {
            ApiError::new(
                ErrorCode::LimitExceeded,
                format!(
                    "the model is {:.1} x {:.1} x {:.1} m: too big for one prefab",
                    size.x, size.y, size.z
                ),
            )
            .with_field("source")
            .with_hint(format!(
                "at most {:.0} m on a side and {MAX_MODEL_VOXELS} voxels in its box; make it smaller, or write it as several models",
                MAX_MODEL_EDGE as f64 * VOXEL
            ))
        })?,
    };
    let cell = (VOXEL / detail as f64) as f32;
    let voxels = |m: &Model| {
        let v = voxel_clay::voxels::voxels(m, cell, true);
        let from = (v.origin / cell).round().as_ivec3();
        v.cells.into_iter().map(move |(p, c, part)| (p + from, c, part)).collect::<Vec<_>>()
    };
    let whole = boxed(voxels(&posed).into_iter().map(|c| (c.0, c.1)).collect());
    if whole.cells.is_empty() {
        return Err(ApiError::invalid(
            "source",
            format!("at {:.1} mm a voxel nothing of the model is left: it is too small", cell * 1000.0),
        )
        .with_hint("sizes are in metres"));
    }
    let rig = if rig && model.parts.len() > 1 {
        joints(&model, voxels(&model), cell)
    } else {
        Vec::new()
    };
    let (_, mesh, report) = look(&model);
    Ok(Built {
        source: source.into(),
        model,
        mesh,
        report,
        detail,
        whole,
        rig,
    })
}

/// Cuts the voxels of a model at rest into parts that turn on joints. A
/// ball of voxels around each joint goes to both sides, so that bending
/// opens no gap.
fn joints(m: &Model, cells: Vec<(IVec3, Paint, u32)>, cell: f32) -> Vec<RigPart> {
    let n = m.parts.len();
    let mut count = vec![0usize; n];
    for c in &cells {
        count[c.2 as usize] += 1;
    }
    let mut kept: Vec<bool> = count.iter().map(|c| *c > 0).collect();
    let above = |kept: &[bool], i: usize| {
        let mut p = m.parts[i].parent;
        while let Some(q) = p {
            if kept[q] {
                return Some(q);
            }
            p = m.parts[q].parent;
        }
        None
    };
    while kept.iter().filter(|k| **k).count() > RIG_PARTS {
        let Some(i) = (0..n).filter(|i| kept[*i] && above(&kept, *i).is_some()).min_by_key(|i| count[*i]) else {
            break;
        };
        kept[i] = false;
        if let Some(p) = above(&kept, i) {
            count[p] += count[i];
        }
    }
    let ids: Vec<usize> = (0..n).filter(|i| kept[*i]).collect();
    let own: Vec<Option<usize>> = (0..n).map(|i| if kept[i] { Some(i) } else { above(&kept, i) }).collect();
    let at = |i: usize| ids.iter().position(|k| *k == i);
    let field = Field::new(m);
    let floor = m.items.iter().fold(f32::MAX, |a, i| {
        if i.op == voxel_clay::model::Op::Add {
            a.min(i.bounds().0.y)
        } else {
            a
        }
    });
    let floor = cells.iter().map(|c| c.0.y).min().map_or(floor, |y| y as f32 * cell);
    let base = glam::Vec3::new(0.0, floor / cell, 0.0);
    let mut out: Vec<Vec<(IVec3, Paint)>> = vec![Vec::new(); ids.len()];
    let first = 0;
    let up: Vec<Option<usize>> = ids.iter().map(|i| above(&kept, *i).and_then(at)).collect();
    let balls: Vec<(usize, usize, glam::Vec3, f32)> = ids
        .iter()
        .enumerate()
        .filter_map(|(k, i)| {
            let j = m.parts[*i].joint();
            // As big as the ball that fits inside there.
            let r = -field.whole(j, 1e3);
            (r > cell * 0.5)
                .then(|| (k, up[k], j, r))
                .and_then(|(k, p, j, r)| Some((k, p?, j / cell, r / cell)))
        })
        .collect();
    for (p, c, part) in cells {
        let k = own[part as usize].and_then(at).unwrap_or(first);
        out[k].push((p, c));
        for (kid, par, j, r) in &balls {
            if (k == *kid || k == *par) && (p.as_vec3() + 0.5 - *j).length() < *r {
                out[if k == *kid { *par } else { *kid }].push((p, c));
            }
        }
    }
    ids.iter()
        .zip(out)
        .enumerate()
        .map(|(k, (i, mut c))| {
            c.sort_by_key(|c| c.0.to_array());
            c.dedup_by_key(|c| c.0);
            RigPart {
                name: m.parts[*i].name.clone(),
                parent: up[k],
                joint: m.parts[*i].joint() / cell - base,
                cells: boxed(c.into_iter().map(|c| (c.0 - base.as_ivec3(), c.1)).collect()),
            }
        })
        .collect()
}

/// Matt, metal or glowing.
/// Textures for the surfaces Clay can name, where the voxels do not
/// already show the pattern themselves.
const TEXTURES: [Option<&str>; 7] = [
    None,
    Some("skin"),
    Some("leather"),
    Some("fur"),
    Some("bark"),
    Some("cloth"),
    Some("worn_metal"),
];

/// Plain, metal or glowing, for each of the textures.
fn kind(p: &Paint) -> usize {
    let texture = match p.surface {
        Surface::Skin | Surface::Pores => 1,
        Surface::Leather => 2,
        Surface::Fur | Surface::Hair => 3,
        Surface::Bark | Surface::Horn => 4,
        Surface::Cloth => 5,
        Surface::Worn | Surface::Hammered => 6,
        _ => 0,
    };
    texture * 3 + if p.glow > 0.25 { 2 } else { (p.metal > 0.5) as usize }
}

fn rgb(p: &Paint) -> [u8; 3] {
    // A little coarser than the eye sees: grain does not need materials.
    p.rgb.to_array().map(|v| ((v * 51.0).round() * 5.0) as u8)
}

impl Session {
    fn clay_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("clay"))
    }

    /// The text of a saved model.
    pub fn clay_source(&self, name: &str) -> ApiResult<String> {
        voxel_project::validate_name("model", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.clay_dir()?.join(format!("{name}.clay"));
        std::fs::read_to_string(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                let have = self.clay_list().unwrap_or_default();
                let have = if have.is_empty() {
                    "none yet; make one with model_write".to_string()
                } else {
                    have.join(", ")
                };
                ApiError::new(ErrorCode::NotFound, format!("there is no Clay model '{name}'"))
                    .with_field("name")
                    .with_hint(format!("models: {have}"))
            }
            _ => ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())),
        })
    }

    /// Names of the saved models.
    pub fn clay_list(&self) -> ApiResult<Vec<String>> {
        let mut out = Vec::new();
        if let Ok(d) = std::fs::read_dir(self.clay_dir()?) {
            for e in d.flatten() {
                if let Some(n) = e.file_name().to_str().and_then(|n| n.strip_suffix(".clay")) {
                    out.push(n.to_string());
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Checks that saving can work, before the long build.
    pub fn clay_check(&self, name: &str, overwrite: bool) -> ApiResult<()> {
        self.writable_check()?;
        voxel_project::validate_name("model", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if !overwrite && (self.models.prefab(name).is_ok() || self.clay_dir()?.join(format!("{name}.clay")).exists()) {
            return Err(
                ApiError::new(ErrorCode::AlreadyExists, format!("a model or prefab '{name}' already exists"))
                    .with_field("name")
                    .with_hint("pass overwrite: true to replace it"),
            );
        }
        Ok(())
    }

    /// Saves a built model: its text, a prefab, and a rig if it has joints.
    /// Its colours become at most `colours` project materials.
    pub fn clay_save(&mut self, name: &str, b: &Built, colours: u32, overwrite: bool) -> ApiResult<ClaySaved> {
        self.clay_check(name, overwrite)?;
        if !(1..=128).contains(&colours) {
            return Err(ApiError::invalid("colours", "must be 1 to 128"));
        }
        let about: String = b.model.about.chars().take(200).collect();
        check_description(&about)?;
        let (map, new_materials) = self.clay_materials(name, &b.whole.cells, colours as usize)?;
        let mut notes = Vec::new();
        let source = format!("written in Clay (assets/clay/{name}.clay)");
        let prefab = self.clay_prefab(name, &b.whole, &map, b.detail, &about, source, overwrite)?;
        let mut rig = None;
        if !b.rig.is_empty() {
            let v = VOXEL / b.detail as f64;
            let mut parts = Vec::new();
            let short: String = name.chars().take(28).collect();
            for p in &b.rig {
                let part: String = p.name.chars().take(34).collect();
                let model = format!("{short}--{part}");
                let desc = format!("part of the model {name}");
                self.clay_prefab(
                    &model,
                    &p.cells,
                    &map,
                    b.detail,
                    &desc,
                    format!("part of assets/clay/{name}.clay"),
                    true,
                )?;
                let from = p.parent.map_or(glam::Vec3::ZERO, |q| b.rig[q].joint);
                let mid = p.cells.lo.as_dvec3() + p.cells.size.as_dvec3() * 0.5;
                parts.push(voxel_anim::Part {
                    name: p.name.chars().take(40).collect(),
                    model,
                    parent: p.parent.map(|q| b.rig[q].name.chars().take(40).collect()),
                    pivot: ((p.joint - from).as_dvec3() * v).to_array(),
                    offset: ((mid - p.joint.as_dvec3()) * v).to_array(),
                    carry: None,
                });
            }
            // Moves made for it earlier stay, as far as its parts do.
            let mut clips = std::collections::BTreeMap::new();
            if let Ok(old) = self.rig_get(name) {
                for (n, mut c) in old.clips {
                    c.tracks.retain(|t, _| parts.iter().any(|p| p.name == *t));
                    clips.insert(n, c);
                }
            }
            let made = voxel_anim::Rig {
                description: about.clone(),
                parts,
                clips,
            };
            rig = Some(self.rig_save(name, &made)?);
            if b.model.parts.len() > b.rig.len() {
                notes.push(format!(
                    "the rig has {} parts for the model's {}: empty joints and the smallest pieces joined their parent",
                    b.rig.len(),
                    b.model.parts.len()
                ));
            }
        }
        if b.detail > 1 {
            notes.push(format!(
                "as an entity or rig it shows voxels of {:.4} m; stamped into the world, {VOXEL} m",
                VOXEL / b.detail as f64
            ));
        }
        let dir = self.clay_dir()?;
        let io = |e: String| ApiError::new(ErrorCode::Io, e);
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| io(e.to_string()))?;
        voxel_project::fsutil::atomic_write(&dir.join(format!("{name}.clay")), b.source.as_bytes()).map_err(|e| io(e.to_string()))?;
        Ok(ClaySaved {
            file: format!("assets/clay/{name}.clay"),
            prefab,
            rig,
            new_materials,
            notes,
        })
    }

    /// A project material for each colour, reduced to about `most`.
    #[allow(clippy::type_complexity)]
    fn clay_materials(&mut self, name: &str, cells: &[(IVec3, Paint)], most: usize) -> ApiResult<(HashMap<(usize, [u8; 3]), u16>, usize)> {
        let mut hist: [HashMap<[u8; 3], u64>; 3 * TEXTURES.len()] = Default::default();
        let mut rough = [(0.0f64, 0u64); 3 * TEXTURES.len()];
        for (_, p) in cells {
            let k = kind(p);
            *hist[k].entry(rgb(p)).or_default() += 1;
            rough[k].0 += p.rough as f64;
            rough[k].1 += 1;
        }
        let kinds = hist.iter().filter(|h| !h.is_empty()).count();
        // Plain colours share by how much of the model they cover.
        let plain: u64 = rough.iter().step_by(3).map(|r| r.1).sum();
        let mut used = std::collections::HashSet::new();
        let mut mats = self.materials().clone();
        let mut map = HashMap::new();
        let base: String = name.chars().take(56).collect();
        let (mut made, mut n) = (0, 0);
        for (k, h) in hist.iter().enumerate().filter(|h| !h.1.is_empty()) {
            // Metal and light need few shades.
            let share = if kinds == 1 {
                most
            } else if k % 3 == 0 {
                ((most * 3 * rough[k].1 as usize).div_ceil(4 * plain.max(1) as usize)).max(2)
            } else {
                (most / 8).max(1)
            };
            let (metal, glow) = (k % 3 == 1, if k % 3 == 2 { 0.8f32 } else { 0.0 });
            let look = crate::textures::Surface {
                texture: TEXTURES[k / 3].map(String::from),
                ..crate::textures::Surface::rounded()
            };
            let mut ids: HashMap<[u8; 3], u16> = HashMap::new();
            let less = reduce_colours(h, share);
            let mut order: Vec<_> = less.iter().collect();
            order.sort_unstable();
            for (from, to) in order {
                let id = match ids.get(to) {
                    Some(i) => *i,
                    None => {
                        let color = format!("#{:02x}{:02x}{:02x}", to[0], to[1], to[2]);
                        // The model's own colours keep the texture they were
                        // given; others only fit when they look the same.
                        let own = |n: &str| n.strip_prefix(&base).is_some_and(|r| r.starts_with('_'));
                        let same = |m: &&ProjectMaterial| {
                            m.color == color && m.metal == metal && (m.emission > 0.0) == (glow > 0.0) && !m.liquid && !used.contains(&m.id)
                        };
                        let all = mats.project();
                        let have = all
                            .iter()
                            .filter(same)
                            .find(|m| m.surface.as_ref() == Some(&look))
                            .or_else(|| all.iter().filter(same).find(|m| own(&m.name)))
                            .map(|m| (m.id, m.name.clone(), m.surface.is_none()));
                        if let Some((_, n, true)) = &have {
                            mats.set_surface(n, look.clone());
                            made += 1;
                        }
                        let have = have.map(|h| h.0);
                        match have {
                            Some(i) => i,
                            None => {
                                while mats.name_of_str(&format!("{base}_{n}")) {
                                    n += 1;
                                }
                                made += 1;
                                mats.define_full(&MaterialSpec {
                                    surface: Some(look.clone()),
                                    name: format!("{base}_{n}"),
                                    color,
                                    roughness: ((rough[k].0 / rough[k].1.max(1) as f64) as f32).clamp(0.05, 1.0),
                                    emission: glow,
                                    metal,
                                    variation: 0.06,
                                    liquid: false,
                                    transparency: 0.0,
                                    description: format!("a {}colour of the model {name}", ["", "metal ", "glowing "][k % 3]),
                                })?
                            }
                        }
                    }
                };
                ids.insert(*to, id);
                used.insert(id);
                map.insert((k, *from), id);
            }
        }
        if made > 0 {
            self.commit_materials(mats)?;
        }
        Ok((map, made))
    }

    #[allow(clippy::too_many_arguments)]
    fn clay_prefab(
        &mut self,
        name: &str,
        c: &Cells,
        map: &HashMap<(usize, [u8; 3]), u16>,
        detail: u8,
        about: &str,
        source: String,
        overwrite: bool,
    ) -> ApiResult<PrefabInfo> {
        let s = c.size;
        let mut voxels = vec![0u16; s.x as usize * s.y as usize * s.z as usize];
        // Joint balls bring in colours of the rest pose that may be new.
        let any = map.values().next().copied().unwrap_or(1);
        for (p, paint) in &c.cells {
            let q = *p - c.lo;
            let key = (kind(paint), rgb(paint));
            let id = map.get(&key).copied().unwrap_or_else(|| {
                let far = |k: &(usize, [u8; 3])| {
                    (0..3).map(|i| (k.1[i] as i32 - key.1[i] as i32).pow(2)).sum::<i32>() + if k.0 == key.0 { 0 } else { 40_000 }
                };
                map.iter().min_by_key(|m| (far(m.0), *m.0)).map_or(any, |m| *m.1)
            });
            voxels[(q.x + s.x * (q.y + s.y * q.z)) as usize] = id;
        }
        let model = VoxelModel::new(s, voxels)
            .ok_or_else(|| ApiError::new(ErrorCode::LimitExceeded, "the model is too big").with_field("source"))?;
        if detail == 1 {
            return self.save_prefab(name, model, about, source, overwrite);
        }
        let small = crate::session::workshop::downsample(&model, detail as i32);
        let (hash, _) = self.models.put(model)?;
        self.save_prefab(name, small, about, source, overwrite)?;
        let mut p = self.models.prefab(name)?;
        p.fine = Some(FineModel {
            model: hash,
            size: s.to_array(),
            detail,
        });
        self.models.prefab_save(name, &p)?;
        Ok(crate::prefabs::info(name, &p, self.materials()))
    }
}
