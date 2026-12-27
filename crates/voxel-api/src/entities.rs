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

pub const ENTITIES_FILE: &str = "entities.toml";
/// Most entities in one level.
pub const MAX_LEVEL_ENTITIES: usize = 20_000;

/// `worlds/<w>/entities.toml`.
#[derive(Default, Serialize, Deserialize, JsonSchema)]
pub struct EntitiesFile {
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
    /// The entity's id. Leave it out (or 0) and give `entity` instead.
    #[serde(default)]
    pub id: u32,
    /// The entity's current name, instead of `id` (the names
    /// `world_describe` and `game_check` use). To rename it, give the new
    /// name in `name`.
    #[serde(default)]
    pub entity: Option<String>,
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

/// The id of the entity named by `id` or, when that is 0, by `name`.
fn entity_id(list: &[LevelEntity], id: u32, name: Option<&str>) -> ApiResult<u32> {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    match (id, name) {
        (0, None) => Err(ApiError::invalid("id", "say which entity: give its id or its name in `entity`")
            .with_hint("entity_list or world_describe shows every entity with its id and name")),
        (0, Some(n)) => list.iter().find(|e| e.name == n).map(|e| e.id).ok_or_else(|| {
            let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).filter(|n| !n.is_empty()).take(20).collect();
            ApiError::new(ErrorCode::NotFound, format!("no entity is named '{n}'"))
                .with_field("entity")
                .with_hint(if names.is_empty() {
                    "no entity in this world has a name; use its id from entity_list".to_string()
                } else {
                    format!("named entities: {}", names.join(", "))
                })
        }),
        (id, _) => list
            .iter()
            .any(|e| e.id == id)
            .then_some(id)
            .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no entity {id}")).with_field("id")),
    }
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
        self.check_entity_claims(&list)?;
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

    /// Entities added, moved, changed or removed must not sit in another
    /// agent's claimed region (team.rs).
    fn check_entity_claims(&self, new: &[LevelEntity]) -> ApiResult<()> {
        let who = self.actor().to_string();
        if who.is_empty() {
            return Ok(());
        }
        let old = self.entity_list()?;
        let world = self.world()?.name.clone();
        let same = |a: &LevelEntity, b: &LevelEntity| serde_json::to_value(a).ok() == serde_json::to_value(b).ok();
        let touched = old
            .iter()
            .filter(|o| !new.iter().any(|n| n.id == o.id && same(n, o)))
            .chain(new.iter().filter(|n| !old.iter().any(|o| o.id == n.id && same(n, o))));
        for e in touched {
            self.check_claims_box(&who, &world, e.pos, e.pos).map_err(|err| {
                err.with_field(if e.name.is_empty() {
                    format!("entity {}", e.id)
                } else {
                    format!("entity '{}'", e.name)
                })
            })?;
        }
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
        let id = entity_id(&list, req.id, req.entity.as_deref())?;
        let i = list.iter().position(|e| e.id == id).expect("entity_id found it");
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

    /// Delete an entity found by id or, with `id` 0, by its name.
    pub fn entity_delete_by(&mut self, id: u32, name: Option<&str>) -> ApiResult<u32> {
        let id = entity_id(&self.entity_list()?, id, name)?;
        self.entity_delete(id)?;
        Ok(id)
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
    /// map.
    cache: Vec<(IVec3, [u64; 8], [u64; 8])>,
    /// Every brick looked at, by sector (8 bricks a side): its place in
    /// `kept`, or [`UNSEEN`]. A path search across a large world looks at
    /// a million bricks, and sampling one costs far more than finding it
    /// here.
    index: voxel_core::hash::IntMap<IVec3, Box<[u32; 512]>>,
    /// Solid and liquid bits; the first two are all air and all solid,
    /// which most bricks are.
    kept: Vec<([u64; 8], [u64; 8])>,
    /// Places in `kept` to use again.
    free: Vec<u32>,
}

/// A brick not looked at yet.
const UNSEEN: u32 = u32::MAX;
/// Sectors a [`SimWorld`] remembers before it starts over (2 KB each).
const MAX_SECTORS: usize = 1 << 14;
/// Bricks it remembers that are part solid (128 bytes each).
const MAX_MIXED: usize = 1 << 19;

/// The place of brick `b` in its sector.
fn in_sector(b: IVec3) -> usize {
    ((b.x & 7) | (b.y & 7) << 3 | (b.z & 7) << 6) as usize
}

/// Bricks kept as solid and liquid bits (140 bytes each); a power of two.
const SOLID_CACHE: usize = 1 << 14;
/// No brick has this coordinate.
const NO_BRICK: IVec3 = IVec3::splat(i32::MIN);

impl SimWorld {
    /// Collision against a source where only the built-in water is
    /// liquid; [`Session::sim_world`] knows the project's liquids too.
    pub fn new(source: std::sync::Arc<dyn voxel_gen::ChunkSource>) -> Self {
        Self::from_sampler(Sampler::new(source, 0), Default::default())
    }

    /// Forget what was cached about a box (metres) that changed.
    pub fn forget(&mut self, lo: glam::DVec3, hi: glam::DVec3) {
        self.sampler.forget(lo, hi);
        let free = &mut self.free;
        let vs = self.sampler.voxel_size();
        let b0 = (lo / vs).floor().as_ivec3().div_euclid(IVec3::splat(8)) - IVec3::ONE;
        let b1 = (hi / vs).floor().as_ivec3().div_euclid(IVec3::splat(8)) + IVec3::ONE;
        for e in &mut self.cache {
            if !(e.0.cmplt(b0).any() || e.0.cmpgt(b1).any()) {
                e.0 = NO_BRICK;
            }
        }
        for (sector, bricks) in &mut self.index {
            let first = *sector * 8;
            let (lo, hi) = (b0.max(first), b1.min(first + 7));
            for z in lo.z..=hi.z {
                for y in lo.y..=hi.y {
                    for x in lo.x..=hi.x {
                        let at = std::mem::replace(&mut bricks[in_sector(IVec3::new(x, y, z))], UNSEEN);
                        if at > 1 && at != UNSEEN {
                            free.push(at);
                        }
                    }
                }
            }
        }
    }

    /// The material of voxel `v` (0 = air), for words about the world
    /// (what a player stands on), not for collision.
    pub fn material(&mut self, v: IVec3) -> u16 {
        self.sampler.voxel(v)
    }

    fn from_sampler(sampler: Sampler, liquids: voxel_core::materials::Liquids) -> Self {
        Self {
            sampler,
            liquids,
            cache: vec![(NO_BRICK, [0; 8], [0; 8]); SOLID_CACHE],
            index: Default::default(),
            kept: vec![([0; 8], [0; 8]), ([u64::MAX; 8], [0; 8])],
            free: Vec::new(),
        }
    }

    /// Sample brick `b` and keep its bits: their place in `kept`.
    #[cold]
    fn load(&mut self, b: IVec3) -> u32 {
        if self.index.len() >= MAX_SECTORS || self.kept.len() - self.free.len() >= MAX_MIXED {
            self.index.clear();
            self.kept.truncate(2);
            self.free.clear();
        }
        let mut brick = [0u16; 512];
        let (mut solid, mut liquid) = ([0u64; 8], [0u64; 8]);
        if !self.sampler.brick_once(b, &mut brick) {
            // In the open sky: the sampler knows that for a whole sector.
            return 0;
        }
        for ((s, l), slice) in solid.iter_mut().zip(liquid.iter_mut()).zip(brick.as_chunks::<64>().0) {
            for (i, m) in slice.iter().enumerate() {
                if *m != 0 {
                    if self.liquids.is(*m) {
                        *l |= 1 << i;
                    } else {
                        *s |= 1 << i;
                    }
                }
            }
        }
        let bits = (solid, liquid);
        let at = match self.kept[..2].iter().position(|k| *k == bits) {
            Some(i) => i as u32,
            None => match self.free.pop() {
                Some(at) => {
                    self.kept[at as usize] = bits;
                    at
                }
                None => {
                    self.kept.push(bits);
                    self.kept.len() as u32 - 1
                }
            },
        };
        self.index.entry(b >> 3i32).or_insert_with(|| Box::new([UNSEEN; 512]))[in_sector(b)] = at;
        at
    }

    /// Solid and liquid bits of brick `b`: word `z`, bit `x + 8 * y`.
    #[inline]
    fn bits(&mut self, b: IVec3) -> &(IVec3, [u64; 8], [u64; 8]) {
        // Neighbouring bricks land in different places: 5 bits of x and z
        // (path searches spread out sideways), 4 of y.
        let h = ((b.x & 31) | (b.y & 15) << 5 | (b.z & 31) << 9) as usize;
        if self.cache[h].0 != b {
            let at = match self.index.get(&(b >> 3i32)).map(|s| s[in_sector(b)]) {
                Some(at) if at != UNSEEN => at,
                _ => self.load(b),
            };
            let (solid, liquid) = self.kept[at as usize];
            self.cache[h] = (b, solid, liquid);
        }
        &self.cache[h]
    }
}

impl voxel_sim::VoxelWorld for SimWorld {
    fn voxel_size(&self) -> f64 {
        self.sampler.voxel_size()
    }

    #[inline]
    fn solid(&mut self, v: IVec3) -> bool {
        let bits = &self.bits(IVec3::new(v.x >> 3, v.y >> 3, v.z >> 3)).1;
        bits[(v.z & 7) as usize] >> ((v.x & 7) | (v.y & 7) << 3) & 1 != 0
    }

    fn liquid(&mut self, v: IVec3) -> bool {
        let bits = &self.bits(IVec3::new(v.x >> 3, v.y >> 3, v.z >> 3)).2;
        bits[(v.z & 7) as usize] >> ((v.x & 7) | (v.y & 7) << 3) & 1 != 0
    }

    fn see_through(&mut self, v: IVec3) -> bool {
        // Asked only where a line of sight meets something solid.
        let m = self.sampler.voxel(v);
        self.liquids.clear(m)
    }

    /// A brick at a time: one mask per brick picks the voxels of the box
    /// out of each layer of solid bits.
    fn any_solid(&mut self, lo: IVec3, hi: IVec3) -> bool {
        if lo.cmpge(hi).any() {
            return false;
        }
        let (b0, b1): (IVec3, IVec3) = (lo >> 3i32, (hi - IVec3::ONE) >> 3i32);
        for by in b0.y..=b1.y {
            let y0 = lo.y.max(by * 8) - by * 8;
            let y1 = hi.y.min(by * 8 + 8) - by * 8;
            for bz in b0.z..=b1.z {
                let z0 = lo.z.max(bz * 8) - bz * 8;
                let z1 = hi.z.min(bz * 8 + 8) - bz * 8;
                for bx in b0.x..=b1.x {
                    let x0 = lo.x.max(bx * 8) - bx * 8;
                    let x1 = hi.x.min(bx * 8 + 8) - bx * 8;
                    // Bits x0..x1 of one row, repeated for rows y0..y1.
                    let row = (0xffu64 >> (8 - (x1 - x0))) << x0;
                    let rows = row.wrapping_mul(0x0101_0101_0101_0101);
                    let mask = rows & (u64::MAX >> (64 - 8 * (y1 - y0))) << (8 * y0);
                    let bits = &self.bits(IVec3::new(bx, by, bz)).1;
                    if bits[z0 as usize..z1 as usize].iter().any(|w| w & mask != 0) {
                        return true;
                    }
                }
            }
        }
        false
    }
}
