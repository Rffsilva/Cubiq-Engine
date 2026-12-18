//! Level entities: spawn points, trigger zones, props and anything scripts
//! give meaning to, saved per world in `worlds/<w>/entities.toml`.
//!
//! Entities are a small list, so a change rewrites the file (atomically)
//! instead of going through the voxel journal; `Event::EntitiesChanged`
//! tells viewers and joined editors to reload it.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
pub use voxel_sim::LevelEntity;
use voxel_sim::entity::{RUNTIME_IDS, kinds};

use super::{Event, Session};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::MAX_COORD;
use crate::query::Sampler;
use glam::IVec3;
use voxel_core::format::cell512;

pub const ENTITIES_FILE: &str = "entities.toml";
/// Most entities in one level.
pub const MAX_LEVEL_ENTITIES: usize = 20_000;

#[derive(Default, Serialize, Deserialize)]
struct EntitiesFile {
    #[serde(default)]
    entity: Vec<LevelEntity>,
}

/// Place a new entity in the open world.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntityPlace {
    /// "spawn" (players appear here), "trigger" (a box that reports
    /// players entering and leaving), "prop" (a prefab drawn as its own
    /// object), "platform" (a solid box of `size` players stand on; scripts
    /// move it), or any lowercase name your scripts use ("coin", "door").
    pub kind: String,
    /// Optional name scripts can find it by.
    #[serde(default)]
    pub name: String,
    /// Metres: bottom centre (stand it on the ground height).
    pub pos: [f64; 3],
    /// Facing, degrees (0 = +x, 90 = +z).
    #[serde(default)]
    pub yaw: f64,
    /// Prefab to draw (props and custom kinds).
    #[serde(default)]
    pub model: Option<String>,
    /// Box size in metres; triggers default to [2, 2, 2].
    #[serde(default)]
    pub size: Option<[f64; 3]>,
    /// Script for it: scripts/<name>.luau, or a built-in kit behaviour
    /// like "kit/pickup" (kit_list shows them).
    #[serde(default)]
    pub script: Option<String>,
    /// Rig that animates it (rig_list shows them; "player" is built in).
    /// Drawn from the rig's parts instead of `model`.
    #[serde(default)]
    pub rig: Option<String>,
    #[serde(default)]
    pub props: BTreeMap<String, serde_json::Value>,
}

/// Change fields of an entity; fields left out stay as they are.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EntityUpdate {
    pub id: u32,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub pos: Option<[f64; 3]>,
    #[serde(default)]
    pub yaw: Option<f64>,
    /// "" removes the model.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub size: Option<[f64; 3]>,
    /// "" removes the script.
    #[serde(default)]
    pub script: Option<String>,
    /// "" removes the rig.
    #[serde(default)]
    pub rig: Option<String>,
    /// Replaces all props when given.
    #[serde(default)]
    pub props: Option<BTreeMap<String, serde_json::Value>>,
}

fn check_word(field: &str, s: &str, max: usize) -> ApiResult<()> {
    let ok = !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        && s.as_bytes()[0].is_ascii_lowercase();
    if ok {
        Ok(())
    } else {
        Err(ApiError::invalid(
            field,
            format!("'{s}': use 1 to {max} characters of a-z, 0-9, '_' or '-', starting with a letter"),
        ))
    }
}

impl Session {
    fn entities_path(&self) -> ApiResult<std::path::PathBuf> {
        let w = self.world()?.name.clone();
        Ok(self.project()?.world_dir(&w).join(ENTITIES_FILE))
    }

    /// The open world's level entities, by id.
    pub fn entity_list(&self) -> ApiResult<Vec<LevelEntity>> {
        let path = self.entities_path()?;
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))),
        };
        let f: EntitiesFile = toml::from_str(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display())))?;
        let mut v = f.entity;
        v.sort_by_key(|e| e.id);
        Ok(v)
    }

    fn entities_write(&mut self, list: Vec<LevelEntity>) -> ApiResult<()> {
        self.writable_project()?;
        let path = self.entities_path()?;
        let text = toml::to_string(&EntitiesFile { entity: list }).map_err(|e| ApiError::internal(e.to_string()))?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(&tmp, &path))
            .map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))?;
        let world = self.world()?.name.clone();
        self.emit(Event::EntitiesChanged { world });
        Ok(())
    }

    pub(crate) fn check_entity(&self, e: &LevelEntity) -> ApiResult<()> {
        check_word("kind", &e.kind, 32)?;
        if e.kind == kinds::PLAYER {
            return Err(ApiError::invalid("kind", "players are made by the game; place a 'spawn' instead"));
        }
        if !e.name.is_empty() {
            check_word("name", &e.name, 64)?;
        }
        if e.pos.iter().any(|c| !c.is_finite() || c.abs() > MAX_COORD) {
            return Err(ApiError::invalid("pos", "must be finite and inside the world"));
        }
        if !e.yaw.is_finite() {
            return Err(ApiError::invalid("yaw", "must be finite"));
        }
        if let Some(s) = e.size
            && s.iter().any(|c| !c.is_finite() || *c <= 0.0 || *c > 1024.0)
        {
            return Err(ApiError::invalid("size", "each side must be above 0 and at most 1024 m"));
        }
        if e.kind == kinds::TRIGGER && e.size.is_none() {
            return Err(ApiError::invalid("size", "a trigger needs a size"));
        }
        if let Some(m) = &e.model {
            self.models
                .prefab(m)
                .map_err(|err| err.with_field("model").with_hint("prefab_list shows the prefabs"))?;
        }
        if let Some(s) = &e.script {
            // "kit/pickup": a built-in kit behaviour.
            match s.strip_prefix("kit/") {
                Some(k) => check_word("script", k, 60)?,
                None => check_word("script", s, 64)?,
            }
        }
        if let Some(r) = &e.rig {
            self.rig_get(r).map_err(|err| err.with_field("rig"))?;
        }
        if serde_json::to_string(&e.props).map(|s| s.len()).unwrap_or(usize::MAX) > 16 * 1024 {
            return Err(ApiError::invalid("props", "at most 16 KB of props per entity"));
        }
        Ok(())
    }

    pub fn entity_place(&mut self, req: &EntityPlace) -> ApiResult<LevelEntity> {
        self.writable_project()?;
        let mut list = self.entity_list()?;
        if list.len() >= MAX_LEVEL_ENTITIES {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a level holds at most {MAX_LEVEL_ENTITIES} entities"),
            ));
        }
        let id = list.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        if id >= RUNTIME_IDS {
            return Err(ApiError::new(ErrorCode::LimitExceeded, "entity ids are used up in this level"));
        }
        let size = req
            .size
            .or((req.kind == kinds::TRIGGER).then_some([2.0, 2.0, 2.0]))
            .or((req.kind == kinds::PLATFORM).then_some([2.0, 0.5, 2.0]));
        let e = LevelEntity {
            id,
            kind: req.kind.clone(),
            name: req.name.clone(),
            pos: req.pos,
            yaw: req.yaw,
            model: req.model.clone().filter(|m| !m.is_empty()),
            size,
            script: req.script.clone().filter(|s| !s.is_empty()),
            rig: req.rig.clone().filter(|s| !s.is_empty()),
            props: req.props.clone(),
        };
        self.check_entity(&e)?;
        if !e.name.is_empty() && list.iter().any(|o| o.name == e.name) {
            return Err(ApiError::new(ErrorCode::AlreadyExists, format!("an entity is already named '{}'", e.name)).with_field("name"));
        }
        list.push(e.clone());
        self.entities_write(list)?;
        Ok(e)
    }

    pub fn entity_update(&mut self, req: &EntityUpdate) -> ApiResult<LevelEntity> {
        self.writable_project()?;
        let mut list = self.entity_list()?;
        let i = list
            .iter()
            .position(|e| e.id == req.id)
            .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no entity {}", req.id)).with_field("id"))?;
        let mut e = list[i].clone();
        if let Some(v) = &req.kind {
            e.kind = v.clone();
        }
        if let Some(v) = &req.name {
            e.name = v.clone();
        }
        if let Some(v) = req.pos {
            e.pos = v;
        }
        if let Some(v) = req.yaw {
            e.yaw = v;
        }
        if let Some(v) = &req.model {
            e.model = Some(v.clone()).filter(|m| !m.is_empty());
        }
        if let Some(v) = req.size {
            e.size = Some(v);
        }
        if let Some(v) = &req.script {
            e.script = Some(v.clone()).filter(|s| !s.is_empty());
        }
        if let Some(v) = &req.rig {
            e.rig = Some(v.clone()).filter(|s| !s.is_empty());
        }
        if let Some(v) = &req.props {
            e.props = v.clone();
        }
        self.check_entity(&e)?;
        if !e.name.is_empty() && list.iter().any(|o| o.id != e.id && o.name == e.name) {
            return Err(ApiError::new(ErrorCode::AlreadyExists, format!("an entity is already named '{}'", e.name)).with_field("name"));
        }
        list[i] = e.clone();
        self.entities_write(list)?;
        Ok(e)
    }

    pub fn entity_delete(&mut self, id: u32) -> ApiResult<()> {
        self.writable_project()?;
        let mut list = self.entity_list()?;
        let n = list.len();
        list.retain(|e| e.id != id);
        if list.len() == n {
            return Err(ApiError::new(ErrorCode::NotFound, format!("no entity {id}")).with_field("id"));
        }
        self.entities_write(list)
    }

    /// Replace the open world's entity file with `bytes` (a joined editor
    /// receiving the host's file). Checked before it is written.
    pub fn entities_receive(&mut self, bytes: &[u8]) -> ApiResult<()> {
        if self.replica.is_none() {
            return Err(ApiError::precondition("only a joined editor receives entities"));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| ApiError::invalid("entities", "not UTF-8"))?;
        toml::from_str::<EntitiesFile>(text).map_err(|e| ApiError::invalid("entities", e.to_string()))?;
        let path = self.entities_path()?;
        std::fs::write(&path, bytes).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))?;
        let world = self.world()?.name.clone();
        self.emit(Event::EntitiesChanged { world });
        Ok(())
    }

    /// The open world's entity file as bytes (empty if there is none).
    pub fn entities_bytes(&self) -> ApiResult<Vec<u8>> {
        match std::fs::read(self.entities_path()?) {
            Ok(b) => Ok(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(ApiError::new(ErrorCode::Io, e.to_string())),
        }
    }

    /// Collision for the simulation against the open world (edits included).
    pub fn sim_world(&self) -> ApiResult<SimWorld> {
        let (_, source, _) = self.world_source()?;
        Ok(SimWorld::from_sampler(Sampler::new(source, 0), self.liquids()))
    }
}

/// The voxel world as the simulation sees it. Make a new one after the
/// world changes: it caches bricks.
pub struct SimWorld {
    sampler: Sampler,
    liquids: voxel_core::materials::Liquids,
    /// Solid and liquid bits of recently used bricks (direct-mapped by
    /// brick), so the many lookups of collision and path finding skip the
    /// sampler's map.
    cache: Vec<(IVec3, [u64; 8], [u64; 8])>,
}

/// Bricks kept as solid and liquid bits (128 bytes each).
const SOLID_CACHE: usize = 1024;

impl SimWorld {
    /// Collision against a source where only the built-in water is
    /// liquid; [`Session::sim_world`] knows the project's liquids too.
    pub fn new(source: std::sync::Arc<dyn voxel_gen::ChunkSource>) -> Self {
        Self::from_sampler(Sampler::new(source, 0), Default::default())
    }

    /// Forget what was cached about a box (metres) that changed.
    pub fn forget(&mut self, lo: glam::DVec3, hi: glam::DVec3) {
        self.sampler.forget(lo, hi);
        let vs = self.sampler.voxel_size();
        let b0 = (lo / vs).floor().as_ivec3().div_euclid(IVec3::splat(8)) - IVec3::ONE;
        let b1 = (hi / vs).floor().as_ivec3().div_euclid(IVec3::splat(8)) + IVec3::ONE;
        for e in &mut self.cache {
            if !(e.0.cmplt(b0).any() || e.0.cmpgt(b1).any()) {
                e.0 = IVec3::splat(i32::MIN);
            }
        }
    }

    fn from_sampler(sampler: Sampler, liquids: voxel_core::materials::Liquids) -> Self {
        Self {
            sampler,
            liquids,
            cache: vec![(IVec3::splat(i32::MIN), [0; 8], [0; 8]); SOLID_CACHE],
        }
    }

    /// The cache slot holding the brick of voxel `v`, and the voxel's bit.
    fn slot(&mut self, v: IVec3) -> (usize, usize, u64) {
        let b = v.div_euclid(IVec3::splat(8));
        let h = (b.x.wrapping_mul(73_856_093) ^ b.y.wrapping_mul(19_349_663) ^ b.z.wrapping_mul(83_492_791)) as u32 as usize % SOLID_CACHE;
        if self.cache[h].0 != b {
            let brick = self.sampler.brick(b);
            let (mut solid, mut liquid) = ([0u64; 8], [0u64; 8]);
            for z in 0..8u32 {
                for y in 0..8u32 {
                    for x in 0..8u32 {
                        let m = brick[cell512(x, y, z) as usize];
                        if m != 0 {
                            let i = x + 8 * (y + 8 * z);
                            let bits = if self.liquids.is(m) { &mut liquid } else { &mut solid };
                            bits[(i / 64) as usize] |= 1 << (i % 64);
                        }
                    }
                }
            }
            self.cache[h] = (b, solid, liquid);
        }
        let l = v - b * 8;
        let i = (l.x + 8 * (l.y + 8 * l.z)) as u32;
        (h, (i / 64) as usize, 1 << (i % 64))
    }
}

impl voxel_sim::VoxelWorld for SimWorld {
    fn voxel_size(&self) -> f64 {
        self.sampler.voxel_size()
    }

    fn solid(&mut self, v: IVec3) -> bool {
        let (h, word, bit) = self.slot(v);
        self.cache[h].1[word] & bit != 0
    }

    fn liquid(&mut self, v: IVec3) -> bool {
        let (h, word, bit) = self.slot(v);
        self.cache[h].2[word] & bit != 0
    }
}
