//! The starter library (crate `voxel-library`) as project commands: find
//! items, look at them, and copy them into the game.
//!
//! Adding copies an item into the project as the game's own files: a
//! prop becomes a prefab, a character a rig plus one prefab per part, a
//! sound a WAV, an effect an effect file. Their colours become project
//! materials named `lib_*` (made once, then shared; a game can recolour
//! them with material_define). Engine updates never change a game that
//! already holds an item.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::VoxelModel;
use voxel_library::{Grid, Kind};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::materials::{MaterialRef, MaterialSpec, Materials};
use crate::models::FineModel;
use crate::session::Session;

/// Most items one library_add call takes.
pub const MAX_ADD: usize = 100;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LibraryItem {
    pub name: String,
    /// prop, character, sound or effect.
    pub kind: String,
    pub description: String,
    pub tags: Vec<String>,
    /// Already in this game (added before, or a project file of that name
    /// exists).
    pub in_game: bool,
    /// Props: size in metres along x, y, z.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_m: Option<[f64; 3]>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LibraryList {
    pub items: Vec<LibraryItem>,
    /// Every tag, to narrow a search.
    pub tags: Vec<String>,
    /// Items in the whole library, by kind.
    pub totals: HashMap<String, usize>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct LibrarySearch {
    /// prop, character, sound or effect (left out: all).
    #[serde(default)]
    pub kind: Option<String>,
    /// One tag, e.g. "tree", "container", "light", "pickup", "farm".
    #[serde(default)]
    pub tag: Option<String>,
    /// Words that must all appear in the name, description or tags.
    #[serde(default)]
    pub search: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct LibraryAdd {
    /// Library item names, e.g. ["barrel", "tree_oak", "wolf", "bell", "fire"].
    pub names: Vec<String>,
    /// Replace the game's own copy if it already has one. Default false:
    /// items already in the game are skipped (and reported).
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct AddedItem {
    pub name: String,
    pub kind: String,
    /// What was made in the game: "prefab barrel", "rig wolf", ...
    pub made: Vec<String>,
    /// How to use it next.
    pub how_to_use: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Skipped {
    pub name: String,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LibraryAdded {
    pub added: Vec<AddedItem>,
    pub skipped: Vec<Skipped>,
    /// Project materials made for library colours in this call.
    pub materials_created: Vec<String>,
}

/// A library item drawn for a picture: voxels (with material ids from a
/// palette that includes the library colours), voxel size, and the
/// palette.
pub struct LibraryPicture {
    pub model: Arc<VoxelModel>,
    pub voxel_size: f64,
    pub palette: Arc<Vec<voxel_core::materials::MaterialGpu>>,
    pub kind: Kind,
}

pub(crate) fn not_found(name: &str) -> ApiError {
    let near: Vec<&str> = voxel_library::catalog()
        .iter()
        .filter(|e| {
            let stem = name.split('_').next().unwrap_or(name);
            e.name.contains(stem) || name.contains(e.name)
        })
        .take(6)
        .map(|e| e.name)
        .collect();
    let hint = if near.is_empty() {
        "library_list shows every item; search by words or a tag".to_string()
    } else {
        format!("did you mean: {}? library_list shows every item", near.join(", "))
    };
    ApiError::new(ErrorCode::NotFound, format!("the library has no item '{name}'"))
        .with_field("names")
        .with_hint(hint)
}

/// Make sure every library colour a grid uses is a material in `mats`;
/// returns colour number -> material id and the names newly made.
fn ensure_colours(mats: &mut Materials, grids: &[&Grid], created: &mut Vec<String>) -> ApiResult<[u16; 256]> {
    let mut used = [false; 256];
    for g in grids {
        for &v in &g.voxels {
            used[v as usize] = true;
        }
    }
    let mut map = [0u16; 256];
    for (i, &u) in used.iter().enumerate().skip(1) {
        if !u {
            continue;
        }
        let lib = voxel_library::colour(i as u8).ok_or_else(|| ApiError::internal(format!("library colour {i}")))?;
        map[i] = ensure_material(mats, lib, created)?;
    }
    Ok(map)
}

fn ensure_material(mats: &mut Materials, lib: &voxel_library::LibMaterial, created: &mut Vec<String>) -> ApiResult<u16> {
    // A game that recoloured a lib_ material keeps its colour.
    if let Ok(id) = mats.resolve("material", &MaterialRef::Name(lib.name.to_string())) {
        return Ok(id);
    }
    let id = mats.define_full(&MaterialSpec {
        name: lib.name.into(),
        color: format!("#{:06x}", lib.color),
        roughness: lib.roughness,
        emission: lib.emission,
        metal: lib.metal,
        variation: 0.15,
        liquid: false,
        strands: voxel_library::strands(lib.name).map(|s| crate::strands::StrandSpec {
            length: Some(s.length),
            width: Some(s.width),
            density: Some(s.density),
            bend: Some(s.bend),
            ..crate::strands::StrandSpec::of(s.kind)
        }),
        description: format!("{} (starter library)", lib.description),
    })?;
    created.push(lib.name.to_string());
    Ok(id)
}

fn to_model(g: &Grid, map: &[u16; 256]) -> ApiResult<VoxelModel> {
    let voxels = g.voxels.iter().map(|&v| map[v as usize]).collect();
    VoxelModel::new(g.size, voxels).ok_or_else(|| ApiError::internal("library model size"))
}

impl Session {
    fn library_in_game(&self, e: &voxel_library::Entry) -> bool {
        let root = match self.project_root() {
            Ok(r) => r,
            Err(_) => return false,
        };
        let f = |dir: &str, ext: &str| root.join("assets").join(dir).join(format!("{}.{ext}", e.name)).is_file();
        match e.kind {
            Kind::Prop => f("prefabs", "toml"),
            Kind::Character => f("rigs", "toml"),
            Kind::Sound => f("sounds", "wav"),
            Kind::Effect => f("effects", "toml"),
        }
    }

    /// Find library items by kind, tag and words.
    pub fn library_list(&self, q: &LibrarySearch) -> ApiResult<LibraryList> {
        let kind = match q.kind.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            None => None,
            Some(k) => Some(Kind::parse(k).ok_or_else(|| {
                ApiError::invalid("kind", format!("'{k}' is not a kind")).with_hint("use prop, character, sound or effect")
            })?),
        };
        let tag = q.tag.as_deref().map(str::trim).filter(|t| !t.is_empty());
        if let Some(t) = tag
            && !voxel_library::tags().iter().any(|x| x.eq_ignore_ascii_case(t))
        {
            return Err(ApiError::invalid("tag", format!("no item has the tag '{t}'"))
                .with_hint(format!("tags: {}", voxel_library::tags().join(", "))));
        }
        let found = voxel_library::search(kind, tag, q.search.as_deref());
        let items = found
            .iter()
            .map(|e| LibraryItem {
                name: e.name.to_string(),
                kind: e.kind.name().to_string(),
                description: e.description.to_string(),
                tags: e.tags.iter().map(|t| t.to_string()).collect(),
                in_game: self.library_in_game(e),
                size_m: (e.kind == Kind::Prop).then(|| {
                    voxel_library::prop(e.name).map_or([0.0; 3], |p| {
                        let v = VOXEL / p.detail as f64;
                        let s = p.grid.size;
                        let r = |x: i32| (x as f64 * v * 100.0).round() / 100.0;
                        [r(s.x), r(s.y), r(s.z)]
                    })
                }),
            })
            .collect::<Vec<_>>();
        let mut totals = HashMap::new();
        for e in voxel_library::catalog() {
            *totals.entry(e.kind.name().to_string()).or_insert(0) += 1;
        }
        let mut notes = vec![
            "every item is made by the engine itself: free to use, change and ship, no credit needed".to_string(),
            "library_preview shows a prop or character (or plays a sound) before adding; library_add copies items into the game"
                .to_string(),
        ];
        if items.is_empty() {
            notes.push("nothing matched: try fewer words, or only a kind or a tag".into());
        }
        Ok(LibraryList {
            items,
            tags: voxel_library::tags().into_iter().map(str::to_string).collect(),
            totals,
            notes,
        })
    }

    /// Copy library items into the game.
    pub fn library_add(&mut self, req: &LibraryAdd) -> ApiResult<LibraryAdded> {
        self.writable_root()?;
        if req.names.is_empty() {
            return Err(ApiError::invalid("names", "name at least one item").with_hint("library_list shows the items"));
        }
        if req.names.len() > MAX_ADD {
            return Err(ApiError::new(ErrorCode::LimitExceeded, format!("at most {MAX_ADD} items per call")).with_field("names"));
        }
        let mut entries = Vec::new();
        for n in &req.names {
            let e = voxel_library::find(n.trim()).ok_or_else(|| not_found(n.trim()))?;
            if !entries.iter().any(|x: &&voxel_library::Entry| x.name == e.name) {
                entries.push(e);
            }
        }
        let mut added = Vec::new();
        let mut skipped = Vec::new();
        let mut created = Vec::new();
        for e in entries {
            if !req.overwrite && self.library_in_game(e) {
                skipped.push(Skipped {
                    name: e.name.into(),
                    reason: format!(
                        "the game already has a {} named '{}' (pass overwrite: true to replace it)",
                        e.kind.name(),
                        e.name
                    ),
                });
                continue;
            }
            let item = match e.kind {
                Kind::Prop => self.library_add_prop(e, &mut created)?,
                Kind::Character => self.library_add_character(e, &mut created)?,
                Kind::Sound => {
                    let samples = voxel_library::sound(e.name).ok_or_else(|| not_found(e.name))?;
                    self.sound_save_samples(e.name, &samples, true)?;
                    AddedItem {
                        name: e.name.into(),
                        kind: "sound".into(),
                        made: vec![format!("sound {} (assets/sounds/{}.wav)", e.name, e.name)],
                        how_to_use: format!("scripts play it with game.sound(\"{}\", position)", e.name),
                    }
                }
                Kind::Effect => {
                    let fx = voxel_library::effect(e.name).ok_or_else(|| not_found(e.name))?;
                    let mut mats = self.materials().clone();
                    for m in &fx.materials {
                        if let Some(lib) = voxel_library::colour_named(m) {
                            ensure_material(&mut mats, lib, &mut created)?;
                        }
                    }
                    if mats.list().len() != self.materials().list().len() {
                        self.commit_materials(mats)?;
                    }
                    self.effect_save(e.name, &fx)?;
                    AddedItem {
                        name: e.name.into(),
                        kind: "effect".into(),
                        made: vec![format!("effect {} (assets/effects/{}.toml)", e.name, e.name)],
                        how_to_use: format!(
                            "scripts start it with game.effect(\"{}\", position); effect_preview shows it",
                            e.name
                        ),
                    }
                }
            };
            added.push(item);
        }
        Ok(LibraryAdded {
            added,
            skipped,
            materials_created: created,
        })
    }

    /// Save a grid as a prefab; detail 2 keeps the fine voxels for moving
    /// objects and stamps a world-size copy.
    fn library_save_model(
        &mut self,
        name: &str,
        grid: &Grid,
        detail: u8,
        map: &[u16; 256],
        description: &str,
    ) -> ApiResult<crate::prefabs::PrefabInfo> {
        let model = to_model(grid, map)?;
        let source = "starter library (made by the engine, free to use)".to_string();
        if detail <= 1 {
            return self.save_prefab(name, model, description, source, true);
        }
        let small = crate::session::workshop::downsample(&model, detail as i32);
        let fs = model.size();
        let (hash, _) = self.models.put(model)?;
        self.save_prefab(name, small, description, source, true)?;
        let mut p = self.models.prefab(name)?;
        p.fine = Some(FineModel {
            model: hash,
            size: fs.to_array(),
            detail,
        });
        self.models.prefab_save(name, &p)?;
        Ok(crate::prefabs::info(name, &p, self.materials()))
    }

    fn library_add_prop(&mut self, e: &voxel_library::Entry, created: &mut Vec<String>) -> ApiResult<AddedItem> {
        let p = voxel_library::prop(e.name).ok_or_else(|| not_found(e.name))?;
        let mut mats = self.materials().clone();
        let map = ensure_colours(&mut mats, &[&p.grid], created)?;
        if mats.list().len() != self.materials().list().len() {
            self.commit_materials(mats)?;
        }
        let info = self.library_save_model(e.name, &p.grid, p.detail, &map, e.description)?;
        let [x, y, z] = info.size_m;
        Ok(AddedItem {
            name: e.name.into(),
            kind: "prop".into(),
            made: vec![format!("prefab {} ({x:.2} x {y:.2} x {z:.2} m)", e.name)],
            how_to_use: format!(
                "place copies with the edit tool's stamp op (prefab \"{0}\"), scatter it, or make it a moving prop entity with model \"{0}\"",
                e.name
            ),
        })
    }

    fn library_add_character(&mut self, e: &voxel_library::Entry, created: &mut Vec<String>) -> ApiResult<AddedItem> {
        let ch = voxel_library::character(e.name).ok_or_else(|| not_found(e.name))?;
        let mut mats = self.materials().clone();
        let grids: Vec<&Grid> = ch.parts.iter().map(|p| &p.1).collect();
        let map = ensure_colours(&mut mats, &grids, created)?;
        if mats.list().len() != self.materials().list().len() {
            self.commit_materials(mats)?;
        }
        let mut made = Vec::new();
        for (pname, g) in &ch.parts {
            self.library_save_model(
                pname,
                g,
                ch.detail,
                &map,
                &format!("part of the '{}' character (starter library)", e.name),
            )?;
            made.push(format!("prefab {pname}"));
        }
        self.rig_save(e.name, &ch.rig)?;
        made.insert(
            0,
            format!(
                "rig {} (clips: {})",
                e.name,
                ch.rig.clips.keys().cloned().collect::<Vec<_>>().join(", ")
            ),
        );
        Ok(AddedItem {
            name: e.name.into(),
            kind: "character".into(),
            made,
            how_to_use: format!(
                "give an entity rig \"{0}\" (entity_add or scripts); idle, walk and run play by themselves; rig_preview shows its clips",
                e.name
            ),
        })
    }

    /// A library prop or character as one model, for pictures, without
    /// changing the game: characters stand in their rest pose.
    pub fn library_picture(&self, name: &str) -> ApiResult<LibraryPicture> {
        let e = voxel_library::find(name).ok_or_else(|| not_found(name).with_field("name"))?;
        let mut mats = self.materials().clone();
        let mut created = Vec::new();
        match e.kind {
            Kind::Prop => {
                let p = voxel_library::prop(name).ok_or_else(|| not_found(name))?;
                let map = ensure_colours(&mut mats, &[&p.grid], &mut created)?;
                Ok(LibraryPicture {
                    model: Arc::new(to_model(&p.grid, &map)?),
                    voxel_size: VOXEL / p.detail as f64,
                    palette: Arc::new(mats.gpu_table()),
                    kind: e.kind,
                })
            }
            Kind::Character => {
                let ch = voxel_library::character(name).ok_or_else(|| not_found(name))?;
                let grids: Vec<&Grid> = ch.parts.iter().map(|p| &p.1).collect();
                let map = ensure_colours(&mut mats, &grids, &mut created)?;
                let vs = VOXEL / ch.detail as f64;
                let mut parts = Vec::new();
                for p in &ch.rig.parts {
                    let g = ch
                        .parts
                        .iter()
                        .find(|x| x.0 == p.model)
                        .ok_or_else(|| ApiError::internal(format!("part {}", p.model)))?;
                    parts.push((Arc::new(to_model(&g.1, &map)?), vs));
                }
                let (model, v, _) = crate::session::rigs::pose_model(&ch.rig, &ch.rig.rest(), &parts)?;
                Ok(LibraryPicture {
                    model: Arc::new(model),
                    voxel_size: v,
                    palette: Arc::new(mats.gpu_table()),
                    kind: e.kind,
                })
            }
            Kind::Sound | Kind::Effect => Err(
                ApiError::invalid("name", format!("'{name}' is a {}, not something to draw", e.kind.name()))
                    .with_hint("library_preview plays sounds; for an effect, library_add it then use effect_preview"),
            ),
        }
    }
}

/// Centre of a model's bottom face in its own voxels (for placing it on
/// the ground in pictures).
pub fn bottom_centre(m: &VoxelModel) -> IVec3 {
    let s = m.size();
    IVec3::new(s.x / 2, 0, s.z / 2)
}

/// Metres a model spans at its voxel size.
pub fn extent(m: &VoxelModel, voxel_size: f64) -> DVec3 {
    m.size().as_dvec3() * voxel_size
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_map_to_new_materials_once() {
        let mut mats = Materials::default();
        let mut created = Vec::new();
        let p = voxel_library::prop("barrel").unwrap();
        let map = ensure_colours(&mut mats, &[&p.grid], &mut created).unwrap();
        assert!(created.contains(&"lib_iron".to_string()));
        let n = created.len();
        let map2 = ensure_colours(&mut mats, &[&p.grid], &mut created).unwrap();
        assert_eq!(created.len(), n, "made twice");
        assert_eq!(map, map2);
        let m = to_model(&p.grid, &map).unwrap();
        assert_eq!(m.voxels().iter().filter(|&&v| v != 0).count(), p.grid.count());
    }
}
