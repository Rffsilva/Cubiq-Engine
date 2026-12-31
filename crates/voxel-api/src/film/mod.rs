//! Films: a scene written as data (models, placement, actors with their
//! movement and cloth, falling things, a camera and light), drawn moment
//! by moment. Nothing here needs a game to run.
//!
//! An actor's body is worked out anew for every picture from its Clay text
//! and its Kata movement, so skin and cloth bend instead of turning like
//! the parts of a puppet.

pub mod cloth;
mod flares;

pub use flares::{FilmFlare, FilmTarget};

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use glam::{Affine3A, DQuat, DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_clay::{Model, Paint};
use voxel_core::materials::{self, MaterialGpu, Palette};
use voxel_core::smooth::SmoothMesh;
use voxel_gen::{EditList, Generator, VoxelModel, flat::Flat};
use voxel_kata::motion::{Motion, Placed};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::lighting::Lighting;
use crate::people::mould::Mould;
use crate::people::{Named, ScenePerson};
use crate::render::{CameraPose, SceneObject, WorldRef, look_angles};
use cloth::{Drape, Garment, Wardrobe};

/// Moments of cloth kept for each second (motion blur looks between frames).
const DRAPES: f64 = 96.0;
const MAX_SECONDS: f64 = 120.0;

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Film {
    pub seconds: f64,
    #[serde(default = "fps")]
    pub fps: f64,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub light: Lighting,
    pub camera: Camera,
    /// Clay models by name: file, from the film's folder, and voxel size.
    #[serde(default)]
    pub models: HashMap<String, FilmModel>,
    /// Things that stand still.
    #[serde(default)]
    pub props: Vec<Prop>,
    #[serde(default)]
    pub actors: Vec<Actor>,
    #[serde(default)]
    pub falling: Vec<Falling>,
    /// Effects written in Flare: hits, auras, trails, flashes.
    #[serde(default)]
    pub flares: Vec<FilmFlare>,
    /// Height of the plain ground under everything.
    #[serde(default)]
    pub ground: f64,
    /// Stretches drawn with motion blur.
    #[serde(default)]
    pub blur: Vec<Blur>,
    /// A sound file (WAV), from the film's folder, that starts with the film.
    #[serde(default)]
    pub sound: Option<String>,
}

fn fps() -> f64 {
    24.0
}
fn one() -> f64 {
    1.0
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct Camera {
    /// Horizontal field of view, degrees.
    pub fov: f64,
    pub keys: Vec<CameraKey>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
pub struct CameraKey {
    pub t: f64,
    pub pos: [f64; 3],
    /// Where to look; or give yaw and pitch.
    #[serde(default)]
    pub look_at: Option<[f64; 3]>,
    #[serde(default)]
    pub yaw_deg: f64,
    #[serde(default)]
    pub pitch_deg: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FilmModel {
    pub clay: String,
    /// Edge of a voxel, metres.
    pub voxel: f64,
    /// Most colours it keeps.
    #[serde(default = "colours")]
    pub colours: usize,
    /// Multiplies the light it gives off.
    #[serde(default = "one")]
    pub glow: f64,
    /// Makes its colours darker (below 1) or brighter.
    #[serde(default = "one")]
    pub bright: f64,
    /// Speckle of its voxels, 0 to 1.
    #[serde(default = "speckle")]
    pub speckle: f64,
}

fn colours() -> usize {
    32
}
fn speckle() -> f64 {
    0.06
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct Prop {
    pub model: String,
    /// The model's own origin.
    pub pos: [f64; 3],
    /// Turn as x, y, z, w; or `yaw` in degrees.
    #[serde(default)]
    pub quat: Option<[f64; 4]>,
    #[serde(default)]
    pub yaw: f64,
    #[serde(default = "one")]
    pub scale: f64,
    /// Seconds before which it is not there.
    #[serde(default)]
    pub from: f64,
    /// Moves and turns with the camera: a moon, far mountains.
    #[serde(default)]
    pub with_camera: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    /// Clay text of the body, its joints named as in Kata. With `output
    /// smooth` in it the body is drawn smooth instead of in voxels.
    #[serde(default)]
    pub clay: String,
    /// A smooth person instead of a body of voxels.
    #[serde(default)]
    pub person: Option<crate::people::Person>,
    /// Kata text of the movement.
    pub motion: String,
    #[serde(default = "fine")]
    pub voxel: f64,
    /// Finer voxels for a bone and all on it: {"head": 0.004}.
    #[serde(default)]
    pub finer: BTreeMap<String, f64>,
    #[serde(default)]
    pub cloth: Vec<Garment>,
    #[serde(default)]
    pub held: Vec<Held>,
    #[serde(default)]
    pub pos: [f64; 3],
}

fn fine() -> f64 {
    0.0125
}

/// A thing in an actor's hand.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Held {
    pub model: String,
    pub bone: String,
    /// The grip in the bone's own frame.
    #[serde(default)]
    pub at: [f64; 3],
    /// Where its up side points and its front side faces, in the world, at
    /// each moment.
    #[serde(default)]
    pub aim: Vec<Aim>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
pub struct Aim {
    pub t: f64,
    pub up: [f64; 3],
    pub front: [f64; 3],
}

/// Many small things drifting down: petals, leaves, snow.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Falling {
    pub model: String,
    pub count: u32,
    /// The box they are in when half of `seconds` has passed.
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub velocity: [f64; 3],
    #[serde(default = "one")]
    pub scale: f64,
    #[serde(default)]
    pub from: f64,
    pub to: f64,
    #[serde(default)]
    pub seed: u32,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
pub struct Blur {
    pub from: f64,
    pub to: f64,
    /// Pictures laid over each other for one.
    pub samples: u32,
    /// Share of a frame the shutter stays open.
    pub shutter: f64,
}

struct Shape {
    key: String,
    model: Arc<VoxelModel>,
    /// Middle of its box from its own origin, metres.
    middle: DVec3,
    voxel: f64,
}

struct Player {
    motion: Motion,
    /// Named moments of the movement.
    events: Vec<crate::flare_run::Moment>,
    rest: Placed,
    body: Model,
    /// The Kata bone that moves each part.
    moved_by: Vec<Option<usize>>,
    wardrobe: Wardrobe,
    drapes: Vec<Drape>,
    person: Option<Arc<crate::people::Made>>,
    /// The body when its text says `output smooth`.
    smooth: Option<Mould>,
}

/// A film with its models built and its cloth worked out.
pub struct Set {
    pub film: Film,
    folder: PathBuf,
    shapes: HashMap<String, Shape>,
    /// What smooth people hold, as smooth shapes.
    solids: HashMap<String, Named<SmoothMesh>>,
    players: Vec<Player>,
    book: flares::Book,
    table: Table,
    light: crate::lighting::LightParams,
    edits: Arc<EditList>,
    source: Arc<dyn voxel_gen::ChunkSource>,
}

/// Colours as materials: a few steps of each, shared by all models.
#[derive(Default)]
struct Table {
    list: Vec<MaterialGpu>,
    ids: HashMap<(u32, u8, u8, bool, u8), u16>,
    ready: Option<Arc<Palette>>,
}

impl Table {
    fn id(&mut self, rgb: [u8; 3], rough: f32, glow: f32, metal: bool, speckle: f64) -> u16 {
        let u = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let hex = (rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[2] as u32;
        let key = (hex, u((rough * 10.0).round() / 10.0), u(glow), metal, u(speckle as f32));
        if let Some(i) = self.ids.get(&key) {
            return *i;
        }
        if self.list.is_empty() {
            self.list = materials::table();
        }
        if self.list.len() >= materials::TABLE_SIZE {
            // Full: the nearest colour there is.
            let far = |k: &(u32, u8, u8, bool, u8)| {
                (0..3)
                    .map(|i| ((k.0 >> (8 * i) & 255) as i32 - (hex >> (8 * i) & 255) as i32).pow(2))
                    .sum::<i32>()
                    + (k.2 as i32 - key.2 as i32).pow(2)
                    + if k.3 == metal { 0 } else { 20_000 }
            };
            return self.ids.iter().min_by_key(|(k, i)| (far(k), **i)).map_or(1, |(_, i)| *i);
        }
        let mut m = materials::from_srgb(hex, key.1, key.2);
        m.packed = materials::pack(key.1, key.2, metal, key.4);
        let id = self.list.len() as u16;
        self.list.push(m);
        self.ids.insert(key, id);
        self.ready = None;
        id
    }

    fn table(&mut self) -> Arc<Palette> {
        if self.list.is_empty() {
            self.list = materials::table();
        }
        self.ready.get_or_insert_with(|| Arc::new(Palette::new(self.list.clone()))).clone()
    }
}

type Cells = HashMap<IVec3, Paint>;

fn coarse(p: &Paint) -> [u8; 3] {
    p.rgb.to_array().map(|v| ((v.clamp(0.0, 1.0) * 51.0).round() * 5.0) as u8)
}

/// Cells to a voxel model; its colours become materials.
fn shape(cells: &Cells, voxel: f64, most: usize, glow: f64, speckle: f64, table: &mut Table) -> ApiResult<Shape> {
    let (lo, hi) = cells.keys().fold((IVec3::MAX, IVec3::MIN), |(a, b), c| (a.min(*c), b.max(*c)));
    let size = hi - lo + IVec3::ONE;
    if cells.is_empty() {
        return Err(ApiError::invalid("models", "nothing is left of a model at that voxel size"));
    }
    let mut count: [HashMap<[u8; 3], u64>; 3] = Default::default();
    let kind = |p: &Paint| if p.glow > 0.02 { 2 } else { (p.metal > 0.5) as usize };
    for p in cells.values() {
        *count[kind(p)].entry(coarse(p)).or_default() += 1;
    }
    let less = count.map(|c| crate::mesh_import::reduce_colours(&c, most.max(1)));
    let mut voxels = vec![0u16; size.x as usize * size.y as usize * size.z as usize];
    let mut order: Vec<_> = cells.iter().collect();
    order.sort_unstable_by_key(|(c, _)| (c.z, c.y, c.x));
    for (c, p) in order {
        let q = *c - lo;
        let rgb = *less[kind(p)].get(&coarse(p)).unwrap_or(&coarse(p));
        let g = (((p.glow as f64 * glow) * 20.0).round() / 20.0) as f32;
        voxels[(q.x + size.x * (q.y + size.y * q.z)) as usize] = table.id(rgb, p.rough, g, p.metal > 0.5, speckle);
    }
    let mut h = blake3::Hasher::new();
    h.update(bytemuck_bytes(&size.to_array(), &voxels).as_slice());
    let model = VoxelModel::new(size, voxels).ok_or_else(|| {
        ApiError::new(
            ErrorCode::LimitExceeded,
            format!("a model of {} x {} x {} voxels is too big", size.x, size.y, size.z),
        )
        .with_hint("give it bigger voxels")
    })?;
    Ok(Shape {
        key: h.finalize().to_hex().to_string(),
        model: Arc::new(model),
        middle: (lo.as_dvec3() + size.as_dvec3() * 0.5) * voxel,
        voxel,
    })
}

fn bytemuck_bytes(size: &[i32; 3], v: &[u16]) -> Vec<u8> {
    size.iter()
        .flat_map(|x| x.to_le_bytes())
        .chain(v.iter().flat_map(|x| x.to_le_bytes()))
        .collect()
}

fn fill(m: &Model, voxel: f64) -> Cells {
    let cell = voxel as f32;
    let v = voxel_clay::voxels::voxels(m, cell, true);
    let from = (v.origin / cell).round().as_ivec3();
    v.cells.into_iter().map(|(p, c, _)| (p + from, c)).collect()
}

fn io(p: &Path, e: std::io::Error) -> ApiError {
    ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))
}

fn random(seed: u32) -> impl FnMut() -> f64 {
    let mut s = seed.wrapping_mul(2_654_435_769).wrapping_add(0x9e37_79b9) as u64;
    move || {
        s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}

impl Set {
    /// Reads `file` (JSON) and builds everything in it.
    pub fn load(file: &Path) -> ApiResult<Set> {
        let text = std::fs::read_to_string(file).map_err(|e| io(file, e))?;
        let film: Film = serde_json::from_str(&text).map_err(|e| ApiError::invalid("film", format!("{}: {e}", file.display())))?;
        Self::build(film, file.parent().unwrap_or(Path::new(".")))
    }

    pub fn build(film: Film, folder: &Path) -> ApiResult<Set> {
        if !(film.seconds > 0.0 && film.seconds <= MAX_SECONDS) {
            return Err(ApiError::invalid("seconds", format!("more than 0, at most {MAX_SECONDS}")));
        }
        if film.camera.keys.is_empty() {
            return Err(ApiError::invalid(
                "camera.keys",
                "the camera needs at least one key {t, pos, look_at}",
            ));
        }
        let light = film.light.params().map_err(|e| e.with_field("light"))?;
        let mut table = Table::default();
        let read = |p: &str, field: &str| {
            let p = folder.join(p);
            std::fs::read_to_string(&p).map_err(|e| io(&p, e).with_field(field))
        };
        let clay = |p: &str, field: &str| -> ApiResult<Model> {
            crate::session::clay::parse(&read(p, field)?, None).map_err(|e| ApiError::invalid(field, format!("{p}: {}", e.message)))
        };
        let mut shapes = HashMap::new();
        let mut names: Vec<&String> = film.models.keys().collect();
        names.sort();
        for n in names {
            let m = &film.models[n];
            let field = format!("models.{n}");
            if !(0.002..=1.0).contains(&m.voxel) {
                return Err(ApiError::invalid(format!("{field}.voxel"), "0.002 to 1 m"));
            }
            let mut cells = fill(&clay(&m.clay, &field)?.posed(), m.voxel);
            if m.bright != 1.0 {
                cells.values_mut().for_each(|p| p.rgb *= m.bright.max(0.0) as f32);
            }
            shapes.insert(
                n.clone(),
                shape(&cells, m.voxel, m.colours, m.glow, m.speckle, &mut table).map_err(|e| e.with_field(field))?,
            );
        }
        let known = |n: &str, field: String| {
            if film.models.contains_key(n) {
                Ok(())
            } else {
                Err(ApiError::invalid(field, format!("there is no model '{n}' in `models`")))
            }
        };
        for (i, p) in film.props.iter().enumerate() {
            known(&p.model, format!("props[{i}].model"))?;
        }
        for (i, p) in film.falling.iter().enumerate() {
            known(&p.model, format!("falling[{i}].model"))?;
        }
        let mut players = Vec::new();
        for (i, a) in film.actors.iter().enumerate() {
            let field = format!("actors[{i}]");
            if a.finer.values().chain([&a.voxel]).any(|v| !(0.002..=0.25).contains(v)) {
                return Err(ApiError::invalid(
                    format!("{field}.voxel"),
                    "voxels of an actor are 0.002 to 0.25 m",
                ));
            }
            for h in &a.held {
                known(&h.model, format!("{field}.held.model"))?;
            }
            let kata = voxel_kata::lang::parse(&read(&a.motion, &field)?).map_err(|p| {
                let all: Vec<String> = p.iter().map(|p| format!("line {}: {}", p.line, p.message)).collect();
                ApiError::invalid(format!("{field}.motion"), all.join("; "))
            })?;
            let mut motion = kata.motion(DRAPES);
            // The Clay text of an actor may say who it is.
            let (mut who, mut worn, mut body) = (a.person.clone(), None, None);
            if who.is_none() {
                let m = clay(&a.clay, &field)?;
                if let Some((p, glb)) = crate::session::clay::dressed(&m)? {
                    who = Some(p);
                    worn = glb;
                }
                body = Some(m);
            }
            let person = match &who {
                Some(p) => {
                    let mut made = crate::people::make(p).map_err(|e| ApiError::invalid(format!("{field}.person"), e))?;
                    if let Some(glb) = &worn {
                        let m = Mould::read(glb).map_err(|e| ApiError::invalid(format!("{field}.clay"), e))?;
                        made.wear(&m);
                    }
                    fit(&mut motion, &made.figure);
                    Some(Arc::new(made))
                }
                None => None,
            };
            let body = match body {
                Some(b) => b,
                None if a.clay.is_empty() => {
                    voxel_clay::parse("model none\nball size=0.01").map_err(|e| ApiError::internal(e.to_string()))?
                }
                None => clay(&a.clay, &field)?,
            };
            let smooth = if body.smooth && person.is_none() {
                let bytes = crate::session::clay::smooth_glb(&body, None)?.0;
                Some(Mould::read(&bytes).map_err(|e| ApiError::invalid(format!("{field}.clay"), e))?)
            } else {
                None
            };
            let turns = vec![DQuat::IDENTITY; motion.body.bones.len()];
            let root = motion.body.bones.first().map_or(DVec3::ZERO, |b| b.at);
            let rest = voxel_kata::motion::place(&motion.body, root, &turns);
            let mut moved_by: Vec<Option<usize>> = Vec::new();
            for p in &body.parts {
                let own = motion.body.bones.iter().position(|b| b.name == p.name);
                moved_by.push(own.or(p.parent.and_then(|q| moved_by[q])));
            }
            let mut wardrobe = Wardrobe::new(&motion.body, &rest, &a.cloth).map_err(|e| ApiError::invalid(&field, e))?;
            if let Some(p) = &person {
                wardrobe.fit(&p.figure);
            }
            let drapes = if a.cloth.is_empty() {
                Vec::new()
            } else {
                let pose = |t: f64| {
                    let (root, turns) = motion.at(t);
                    voxel_kata::motion::place(&motion.body, root, &turns)
                };
                wardrobe.run(&motion.body, &pose, film.seconds, DRAPES)
            };
            players.push(Player {
                events: flares::events(&kata, &motion.body),
                motion,
                rest,
                body,
                moved_by,
                wardrobe,
                drapes,
                person,
                smooth,
            });
        }
        let mut solids = HashMap::new();
        for h in film
            .actors
            .iter()
            .zip(&players)
            .filter(|(_, p): &(_, &Player)| p.person.is_some() || p.smooth.is_some())
            .flat_map(|(a, _)| &a.held)
        {
            if let Some(m) = film.models.get(&h.model) {
                let model = clay(&m.clay, &format!("models.{}", h.model))?.posed();
                solids.insert(
                    h.model.clone(),
                    Named {
                        key: crate::people::key(("solid", &h.model, folder)),
                        is: Arc::new(crate::people::solid::solid(&model, 220.0)),
                    },
                );
            }
        }
        let book = flares::Book::read(&film, &players, folder)?;
        let edits = Arc::new(EditList::default());
        let ground = Generator::Flat(Flat {
            height: film.ground,
            top: materials::id::DIRT,
            under: materials::id::DIRT,
            top_depth: 0.25,
        });
        Ok(Set {
            folder: folder.to_path_buf(),
            source: ground.source(1, edits.clone()),
            edits,
            film,
            shapes,
            solids,
            players,
            book,
            table,
            light,
        })
    }

    pub fn frames(&self) -> usize {
        (self.film.seconds * self.film.fps).round().max(1.0) as usize
    }

    /// The film's sound file, if it has one.
    pub fn sound(&self) -> Option<PathBuf> {
        self.film.sound.as_ref().map(|s| self.folder.join(s))
    }

    /// The moments the picture at `t` seconds is made of: more than one
    /// where the film has motion blur.
    pub fn moments(&self, t: f64) -> Vec<f64> {
        match self.film.blur.iter().find(|b| t >= b.from - 1e-6 && t <= b.to + 1e-6) {
            Some(b) if b.samples > 1 => (0..b.samples)
                .map(|k| (t + ((k as f64 + 0.5) / b.samples as f64 - 0.5) * b.shutter / self.film.fps).clamp(0.0, self.film.seconds))
                .collect(),
            _ => vec![t],
        }
    }

    pub fn camera(&self, t: f64) -> CameraPose {
        let k = &self.film.camera.keys;
        let angles = |c: &CameraKey| match c.look_at {
            Some(to) => {
                let (y, p) = look_angles(DVec3::from_array(to) - DVec3::from_array(c.pos));
                (y as f64, p as f64)
            }
            None => (c.yaw_deg, c.pitch_deg),
        };
        let b = k.partition_point(|c| c.t <= t).min(k.len() - 1);
        let a = b.saturating_sub(1);
        let u = if k[b].t > k[a].t {
            ((t - k[a].t) / (k[b].t - k[a].t)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let (ya, pa) = angles(&k[a]);
        let (yb, pb) = angles(&k[b]);
        let turn = (yb - ya + 180.0).rem_euclid(360.0) - 180.0;
        CameraPose {
            position: DVec3::from_array(k[a].pos).lerp(DVec3::from_array(k[b].pos), u).to_array(),
            yaw_deg: (ya + turn * u) as f32,
            pitch_deg: (pa + (pb - pa) * u) as f32,
            fov_deg: self.film.camera.fov as f32,
        }
    }

    fn put(&self, s: &Shape, at: DVec3, rot: DQuat, scale: f64) -> SceneObject {
        SceneObject {
            key: s.key.clone(),
            model: s.model.clone(),
            position: at + rot * (s.middle * scale),
            rotation: rot,
            voxel_size: s.voxel * scale,
            warp: glam::DMat3::IDENTITY,
            colours: None,
            names: Default::default(),
        }
    }

    /// Everything as it is at `t` seconds.
    pub fn scene(&mut self, t: f64) -> ApiResult<WorldRef> {
        self.scene_of(t, None)
    }

    /// Only the actors a backdrop leaves, when there is one.
    fn scene_of(&mut self, t: f64, alone: Option<&crate::flare_run::Alone>) -> ApiResult<WorldRef> {
        let stays = |actor: usize| alone.is_none_or(|a| a.keeps(actor as u32 + 1, true));
        let mut table = std::mem::take(&mut self.table);
        let bodies: ApiResult<Vec<(Vec<Shape>, Placed)>> = self
            .players
            .iter()
            .zip(&self.film.actors)
            .map(|(p, a)| {
                if p.person.is_some() || p.smooth.is_some() {
                    Ok((Vec::new(), placed(p, t)))
                } else {
                    player(p, a, t, &mut table)
                }
            })
            .collect();
        self.table = table;
        let bodies = bodies?;
        let cam = self.camera(t);
        let first = self.camera(0.0);
        let swing = DQuat::from_rotation_y((first.yaw_deg - cam.yaw_deg).to_radians() as f64);
        let mut out = Vec::with_capacity(self.film.props.len() + 64);
        for p in &self.film.props {
            if t < p.from || alone.is_some() {
                continue;
            }
            let rot = p
                .quat
                .map_or(DQuat::from_rotation_y(p.yaw.to_radians()), |q| DQuat::from_array(q).normalize());
            let mut at = DVec3::from_array(p.pos);
            let mut turn = rot;
            if p.with_camera {
                at = DVec3::from_array(cam.position) + swing * (at - DVec3::from_array(first.position));
                turn = swing * rot;
            }
            out.push(self.put(&self.shapes[&p.model], at, turn, p.scale));
        }
        for f in &self.film.falling {
            if t < f.from || t > f.to || alone.is_some() {
                continue;
            }
            let mut r = random(f.seed);
            let (lo, hi) = (DVec3::from_array(f.min), DVec3::from_array(f.max));
            let mid = (f.from + f.to) * 0.5;
            for _ in 0..f.count {
                let at = lo + (hi - lo) * DVec3::new(r(), r(), r());
                let (sway, phase, pace, size) = (0.04 + 0.08 * r(), r() * 6.3, 1.5 + 2.5 * r(), 0.7 + 0.6 * r());
                let axis = DVec3::new(r() - 0.5, r() - 0.5, r() - 0.5).normalize_or(DVec3::Y);
                let speed = 0.7 + 0.6 * r();
                let a = pace * t + phase;
                let p =
                    at + DVec3::from_array(f.velocity) * ((t - mid) * speed) + DVec3::new(a.sin(), 0.3 * (2.0 * a).cos(), a.cos()) * sway;
                if p.y < self.film.ground + 0.02 {
                    continue;
                }
                let rot = DQuat::from_axis_angle(axis, a * 1.7);
                out.push(self.put(&self.shapes[&f.model], p, rot, f.scale * size));
            }
        }
        let mut people = Vec::new();
        for (n, (a, p)) in self.film.actors.iter().zip(&self.players).enumerate() {
            if !stays(n) {
                continue;
            }
            if let Some(made) = &p.person {
                people.extend(person(made, p, a, t, &self.solids)?);
            } else if let Some(m) = &p.smooth {
                people.push(smooth(m, p, a, t));
            }
        }
        for (n, ((body, placed), (a, p))) in bodies.iter().zip(self.film.actors.iter().zip(&self.players)).enumerate() {
            if !stays(n) {
                continue;
            }
            let shift = DVec3::from_array(a.pos);
            for b in body {
                out.push(self.put(b, shift, DQuat::IDENTITY, 1.0));
            }
            for h in a.held.iter().filter(|_| p.person.is_none()) {
                let Some(b) = p.motion.body.bones.iter().position(|b| b.name == h.bone) else {
                    return Err(ApiError::invalid("actors.held.bone", format!("no bone '{}'", h.bone)));
                };
                let at = shift + placed.at[b] + placed.rot[b] * DVec3::from_array(h.at);
                let turn = aim(&h.aim, t).unwrap_or(placed.rot[b]);
                match self.solids.get(&h.model).filter(|_| p.smooth.is_some()) {
                    Some(m) => people.push(stiff(m, at, turn)),
                    None => out.push(self.put(&self.shapes[&h.model], at, turn, 1.0)),
                }
            }
        }
        Ok(WorldRef {
            name: "film".into(),
            source: self.source.clone(),
            edits: self.edits.clone(),
            palette: self.table.table(),
            light: self.light,
            objects: Arc::new(out),
            lamps: Default::default(),
            flares: Default::default(),
            people: Arc::new(people),
        })
    }
}

/// A smooth person at one moment, with its cloth and what it holds.
fn person(
    made: &Arc<crate::people::Made>,
    p: &Player,
    a: &Actor,
    t: f64,
    solids: &HashMap<String, Named<SmoothMesh>>,
) -> ApiResult<Vec<ScenePerson>> {
    let (root, turns) = p.motion.at(t);
    let bones = &p.motion.body;
    let mut own: HashMap<&str, glam::Quat> = bones
        .bones
        .iter()
        .zip(&turns)
        .map(|(b, q)| (b.name.as_str(), q.as_quat()))
        .collect();
    let step = (root - bones.bones[0].at).as_vec3();
    let place = glam::DAffine3::from_translation(DVec3::from_array(a.pos));
    let grips = ["hand_l", "hand_r"].map(|b| a.held.iter().any(|h| h.bone == b));
    // The wrist turns so that the handle lies in the fist.
    let still = voxel_kata::motion::place(bones, root, &turns);
    for h in &a.held {
        let (Some(q), Some(i)) = (aim(&h.aim, t), bones.index(&h.bone)) else {
            continue;
        };
        let arm = bones.bones[i].parent.map_or(glam::Quat::IDENTITY, |u| still.rot[u].as_quat());
        if let Some(b) = own.get_mut(h.bone.as_str()) {
            *b = crate::people::rigged::wrist(arm, q.as_quat());
        }
    }
    let mut one = made.posed(|n| own.get(n).copied(), step, place, grips);
    let mut out = Vec::new();
    for h in &a.held {
        let Some((at, hand)) = made.grip(&one.joints, &h.bone) else {
            return Err(ApiError::invalid(
                "actors.held.bone",
                format!("a person holds things in hand_l or hand_r, not '{}'", h.bone),
            ));
        };
        // In a hand that hangs, up is forward.
        let turn = aim(&h.aim, t).unwrap_or((hand * glam::Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2)).as_dquat());
        let at = DVec3::from_array(a.pos) + at.as_dvec3() + turn * DVec3::from_array(h.at);
        out.push(stiff(&solids[&h.model], at, turn));
    }
    drape(&mut one, p, t);
    out.insert(0, one);
    Ok(out)
}

/// A stiff smooth thing.
fn stiff(mesh: &Named<SmoothMesh>, at: DVec3, turn: DQuat) -> ScenePerson {
    let far = mesh.is.vertices.iter().map(|v| glam::Vec3::from(v.at).length()).fold(0.0, f32::max);
    ScenePerson {
        meshes: vec![mesh.clone()],
        pictures: Vec::new(),
        place: glam::DAffine3::from_rotation_translation(turn, at),
        joints: vec![glam::Mat4::IDENTITY],
        rods: Vec::new(),
        ball: (glam::Vec3::ZERO, far + 0.02),
    }
}

/// A smooth Clay body at one moment, with its cloth.
fn smooth(m: &Mould, p: &Player, a: &Actor, t: f64) -> ScenePerson {
    let now = placed(p, t);
    let bones: Vec<Option<usize>> = m.names().map(|n| p.motion.body.index(n)).collect();
    let own = |i: usize| {
        let b = bones[i]?;
        Some(glam::Mat4::from_rotation_translation(now.rot[b].as_quat(), now.at[b].as_vec3()))
    };
    let shift = (now.at[0] - p.rest.at[0]).as_vec3();
    let full = ["hand_l", "hand_r"].map(|b| a.held.iter().any(|h| h.bone == b));
    let mut one = m.stood(glam::DAffine3::from_translation(DVec3::from_array(a.pos)), own, shift, full);
    drape(&mut one, p, t);
    one
}

/// Hangs the cloth on a figure as it is at `t`.
fn drape(one: &mut ScenePerson, p: &Player, t: f64) {
    if !p.drapes.is_empty() {
        let k = ((t * DRAPES).round() as usize).min(p.drapes.len() - 1);
        let on = one.joints.len() as u8;
        one.joints.push(glam::Mat4::IDENTITY);
        let shells = p.wardrobe.shells(&p.drapes[k], on);
        // What is near keeps the light off.
        let mut solid: Vec<[glam::Vec3; 3]> = shells
            .iter()
            .flat_map(|(s, _)| s.faces.iter().map(|f| f.map(|i| s.corners[i as usize].at)))
            .collect();
        solid.extend(one.rods.iter().flat_map(|r| crate::people::shape::tube(r.a, r.b, r.r * 0.9)));
        let rays = crate::people::shape::Rays::new(solid);
        let mut all = Vec::new();
        let mut parts = Vec::new();
        for (mut s, colour) in shells {
            rays.open(&mut s.corners, 0.0016, 0.25, 40);
            parts.push(crate::people::cloth_part(colour, crate::people::add(&mut all, s)));
        }
        let (lo, hi) = all
            .iter()
            .fold((glam::Vec3::MAX, glam::Vec3::MIN), |(l, h), c| (l.min(c.at), h.max(c.at)));
        let (c, r) = one.ball;
        let (lo, hi) = (lo.min(c - r * 0.58), hi.max(c + r * 0.58));
        one.ball = ((lo + hi) * 0.5, (hi - lo).length() * 0.5);
        one.meshes.push(Named {
            key: crate::people::key(("cloth", p.drapes.as_ptr() as usize, k)),
            is: Arc::new(SmoothMesh {
                vertices: all.iter().map(crate::people::shape::Corner::packed).collect(),
                parts,
            }),
        });
    }
}

fn placed(p: &Player, t: f64) -> Placed {
    let (root, turns) = p.motion.at(t);
    voxel_kata::motion::place(&p.motion.body, root, &turns)
}

/// Gives a movement the lengths of a person's bones, so that feet stay on
/// the floor and everything that hangs on the bones fits.
fn fit(m: &mut Motion, f: &voxel_human::Figure) {
    let before = m.body.bones[0].at.y;
    for b in &mut m.body.bones {
        if let Some(i) = f.find(&b.name) {
            // Joints between two of Kata's bones belong to the lower one.
            let mut at = f.joints[i].at.as_dvec3();
            let mut up = f.joints[i].parent;
            while let Some(u) = up.filter(|u| b.parent.is_some() && f.joints[*u].name.contains("twist")) {
                at += f.joints[u].at.as_dvec3();
                up = f.joints[u].parent;
            }
            b.at = at;
        }
    }
    let k = m.body.bones[0].at.y / before.max(1e-6);
    m.root.iter_mut().for_each(|r| *r *= k);
}

/// How a held thing is turned: its up side along `up`, its front `front`.
fn aim(keys: &[Aim], t: f64) -> Option<DQuat> {
    let turn = |a: &Aim| {
        let up = DVec3::from_array(a.up).normalize_or(DVec3::Y);
        let f = DVec3::from_array(a.front);
        let f = (f - up * f.dot(up)).normalize_or(up.any_orthonormal_vector());
        DQuat::from_mat3(&glam::DMat3::from_cols(f, up, f.cross(up)))
    };
    let b = keys.partition_point(|k| k.t <= t).min(keys.len().checked_sub(1)?);
    let a = b.saturating_sub(1);
    let u = if keys[b].t > keys[a].t {
        ((t - keys[a].t) / (keys[b].t - keys[a].t)).clamp(0.0, 1.0)
    } else {
        1.0
    };
    Some(turn(&keys[a]).slerp(turn(&keys[b]), u))
}

/// An actor's body and cloth at one moment, as one model.
fn player(p: &Player, a: &Actor, t: f64, table: &mut Table) -> ApiResult<(Vec<Shape>, Placed)> {
    let (root, turns) = p.motion.at(t);
    let placed = voxel_kata::motion::place(&p.motion.body, root, &turns);
    let mut m = p.body.clone();
    m.poses.clear();
    // A part goes where its bone goes: its joint to the bone's joint.
    let moved: Vec<Affine3A> = p
        .moved_by
        .iter()
        .enumerate()
        .map(|(i, b)| match b {
            Some(b) => {
                let name = &p.motion.body.bones[*b].name;
                let from = m.parts.iter().find(|q| q.name == *name).map_or(m.parts[i].joint(), |q| q.joint());
                Affine3A::from_rotation_translation(placed.rot[*b].as_quat(), placed.at[*b].as_vec3()) * Affine3A::from_translation(-from)
            }
            None => Affine3A::from_translation((placed.at[0] - p.rest.at[0]).as_vec3()),
        })
        .collect();
    for i in &mut m.items {
        i.place(moved[i.part] * i.frame);
    }
    for (q, t) in m.parts.iter_mut().zip(&moved) {
        q.frame = *t * q.frame;
    }
    // Parts with finer voxels are models of their own.
    let mut out = Vec::new();
    let mut taken = vec![false; m.parts.len()];
    for (bone, voxel) in &a.finer {
        let mut on = vec![false; m.parts.len()];
        for (i, q) in m.parts.iter().enumerate() {
            on[i] = !taken[i] && (q.name == *bone || q.parent.is_some_and(|p| on[p]));
        }
        let mut fine = m.clone();
        fine.items.retain(|i| on[i.part]);
        if fine.items.is_empty() {
            return Err(ApiError::invalid("actors.finer", format!("the body has nothing on '{bone}'")));
        }
        taken.iter_mut().zip(&on).for_each(|(t, o)| *t |= o);
        out.push(shape(&fill(&fine, *voxel), *voxel, 64, 1.0, 0.0, table)?);
    }
    m.items.retain(|i| !taken[i.part]);
    let mut cells = fill(&m, a.voxel);
    if let Some(d) = p.drapes.get(((t * DRAPES).round() as usize).min(p.drapes.len().saturating_sub(1))) {
        let v = a.voxel as f32;
        for f in p.wardrobe.faces(d) {
            let paint = Paint {
                rgb: f.colour,
                rough: 0.9,
                metal: 0.0,
                glow: 0.0,
                ..Default::default()
            };
            let [p0, p1, p2] = f.at;
            let n = (p1 - p0).cross(p2 - p0).normalize_or_zero();
            let long = (p1 - p0).length().max((p2 - p0).length()).max((p2 - p1).length());
            let k = (long / (v * 0.45)).ceil().max(1.0) as i32;
            for i in 0..=k {
                for j in 0..=k - i {
                    let q = p0 + (p1 - p0) * (i as f32 / k as f32) + (p2 - p0) * (j as f32 / k as f32);
                    for side in [-0.35, 0.35] {
                        cells.insert(((q + n * (v * side)) / v).floor().as_ivec3(), paint);
                    }
                }
            }
        }
    }
    out.push(shape(&cells, a.voxel, 96, 1.0, 0.03, table)?);
    Ok((out, placed))
}
