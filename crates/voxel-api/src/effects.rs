//! Particle effects: the built-in ones (crate voxel-fx: dust, debris,
//! sparks, smoke, splash) and the project's own,
//! `assets/effects/<name>.toml`. Games start them by name.

use schemars::JsonSchema;
use serde::Serialize;
use voxel_fx::Effect;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::materials::MaterialRef;
use crate::session::Session;

/// Most effects a project may hold.
pub const MAX_EFFECTS: usize = 500;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EffectInfo {
    pub name: String,
    pub description: String,
    /// Built in (a project file of the same name replaces it).
    pub builtin: bool,
    /// Particles in all, and seconds until the last one dies.
    pub particles: u32,
    pub seconds: f64,
}

impl EffectInfo {
    fn of(name: &str, fx: &Effect, builtin: bool) -> Self {
        Self {
            name: name.into(),
            description: fx.description.clone(),
            builtin,
            particles: fx.count(),
            seconds: fx.length(),
        }
    }
}

impl Session {
    fn effects_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("effects"))
    }

    /// Built-in effects and the project's (which replace built-ins of the
    /// same name), by name.
    pub fn effect_list(&self) -> ApiResult<Vec<EffectInfo>> {
        let mut all: std::collections::BTreeMap<String, EffectInfo> = voxel_fx::builtin()
            .iter()
            .map(|(n, fx)| (n.clone(), EffectInfo::of(n, fx, true)))
            .collect();
        if let Ok(rd) = std::fs::read_dir(self.effects_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".toml")) else {
                    continue;
                };
                if let Ok(fx) = self.effect_get(name) {
                    all.insert(name.to_string(), EffectInfo::of(name, &fx, false));
                }
            }
        }
        Ok(all.into_values().collect())
    }

    /// One effect: the project's file, else the built-in.
    pub fn effect_get(&self, name: &str) -> ApiResult<Effect> {
        voxel_project::validate_name("effect", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.effects_dir()?.join(format!("{name}.toml"));
        match std::fs::read_to_string(&p) {
            Ok(t) => voxel_fx::parse(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()))),
            Err(_) => voxel_fx::builtin()
                .remove(name)
                .ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("no effect '{name}'")).with_hint("effect_list shows them")),
        }
    }

    /// Problems with an effect, each naming its field.
    pub fn effect_problems(&self, fx: &Effect) -> Vec<(String, String)> {
        let mut out = fx.problems();
        for (i, m) in fx.materials.iter().enumerate() {
            if m != voxel_fx::SURFACE && self.materials().resolve("m", &MaterialRef::Name(m.clone())).is_err() {
                out.push((format!("materials[{i}]"), format!("'{m}' is not a material (or \"surface\")")));
            }
        }
        out
    }

    /// Check and save an effect (a built-in name replaces the built-in in
    /// this project).
    pub fn effect_save(&self, name: &str, fx: &Effect) -> ApiResult<EffectInfo> {
        self.writable_root()?;
        voxel_project::validate_name("effect", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if let Some((f, m)) = self.effect_problems(fx).into_iter().next() {
            return Err(ApiError::invalid(format!("effect.{f}"), m));
        }
        let dir = self.effects_dir()?;
        let p = dir.join(format!("{name}.toml"));
        if !p.exists() && self.effect_list()?.iter().filter(|e| !e.builtin).count() >= MAX_EFFECTS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_EFFECTS} effects"),
            ));
        }
        let text = voxel_fx::to_text(fx).map_err(ApiError::internal)?;
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok(EffectInfo::of(name, fx, false))
    }

    /// Delete the project's effect (a built-in of that name comes back).
    pub fn effect_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        voxel_project::validate_name("effect", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.effects_dir()?.join(format!("{name}.toml"));
        std::fs::remove_file(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::new(
                    ErrorCode::NotFound,
                    format!("the project has no effect file '{name}' (built-ins can't be deleted)"),
                )
            } else {
                ApiError::new(ErrorCode::Io, e.to_string())
            }
        })
    }
}

/// An effect a game started, to draw in a picture (see
/// [`Session::effect_objects`]).
#[derive(Clone, Debug, PartialEq)]
pub struct EffectShot {
    pub name: String,
    pub pos: glam::DVec3,
    /// The effect's up; None: straight up.
    pub dir: Option<glam::DVec3>,
    /// What "surface" means in it.
    pub material: Option<String>,
    /// When it started, seconds of game time.
    pub start: f64,
}

impl EffectShot {
    /// The same effect started at the same place and moment always
    /// scatters the same way, so pictures are repeatable.
    fn seed(&self) -> u32 {
        let mut h: u32 = 0x811c_9dc5;
        let start = (self.start * 1000.0).round() as i64;
        for b in self
            .name
            .bytes()
            .chain(start.to_le_bytes())
            .chain(self.pos.to_array().iter().flat_map(|c| ((c * 1000.0).round() as i64).to_le_bytes()))
        {
            h = (h ^ b as u32).wrapping_mul(0x0100_0193);
        }
        h
    }
}

impl Session {
    /// The particles of running effects at game time `t` (seconds), as the
    /// game window draws them: each one a one-voxel object of its material,
    /// scaled to its size. Effects or materials that cannot be found are
    /// left out; at most [`voxel_fx::MAX_DRAWN`] particles, nearest to
    /// `eye` first.
    pub fn effect_objects(&self, shots: &[EffectShot], t: f64, eye: glam::DVec3) -> Vec<crate::render::SceneObject> {
        use std::collections::HashMap;
        use std::sync::Arc;
        let mut effects: HashMap<&str, Option<Effect>> = HashMap::new();
        let mut list: Vec<&EffectShot> = shots.iter().collect();
        list.sort_by(|a, b| a.pos.distance_squared(eye).total_cmp(&b.pos.distance_squared(eye)));
        let mut parts = Vec::new();
        for s in list {
            if parts.len() >= voxel_fx::MAX_DRAWN {
                break;
            }
            let Some(fx) = effects.entry(&s.name).or_insert_with(|| self.effect_get(&s.name).ok()) else {
                continue;
            };
            let em = voxel_fx::Emitter {
                effect: s.name.clone(),
                pos: s.pos,
                dir: s.dir.unwrap_or(glam::DVec3::Y),
                surface: s.material.clone(),
                seed: s.seed(),
                start: s.start,
                pace: 1.0,
            };
            em.particles(fx, t, &mut parts);
        }
        parts.truncate(voxel_fx::MAX_DRAWN);
        let mut models: HashMap<String, Option<(String, Arc<voxel_gen::VoxelModel>)>> = HashMap::new();
        let mut out = Vec::with_capacity(parts.len());
        for p in parts {
            let m = models
                .entry(p.material.clone())
                .or_insert_with(|| {
                    let id = self.materials().resolve("material", &MaterialRef::Name(p.material.clone())).ok()?;
                    let model = voxel_gen::VoxelModel::new(glam::IVec3::ONE, vec![id])?;
                    Some((format!("particle:{id}"), Arc::new(model)))
                })
                .clone();
            if let Some((key, model)) = m {
                out.push(crate::render::SceneObject {
                    key,
                    model,
                    position: p.pos,
                    rotation: p.rotation,
                    voxel_size: p.size,
                    warp: glam::DMat3::IDENTITY,
                    colours: None,
                    names: Default::default(),
                });
            }
        }
        out
    }
}
