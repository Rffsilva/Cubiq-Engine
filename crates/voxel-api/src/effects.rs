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
