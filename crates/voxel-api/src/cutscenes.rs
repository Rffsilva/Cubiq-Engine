//! Cutscenes (crate voxel-cutscene): camera moves with captions, saved as
//! `assets/cutscenes/<name>.toml`. Games play them for players by name.

use schemars::JsonSchema;
use serde::Serialize;
use voxel_cutscene::Cutscene;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;

/// Most cutscenes a project may hold.
pub const MAX_CUTSCENES: usize = 500;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct CutsceneInfo {
    pub name: String,
    pub description: String,
    pub keys: usize,
    pub captions: usize,
    pub seconds: f64,
}

impl CutsceneInfo {
    fn of(name: &str, c: &Cutscene) -> Self {
        Self {
            name: name.into(),
            description: c.description.clone(),
            keys: c.keys.len(),
            captions: c.captions.len(),
            seconds: c.length(),
        }
    }
}

impl Session {
    fn cutscenes_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("cutscenes"))
    }

    /// The project's cutscenes, by name.
    pub fn cutscene_list(&self) -> ApiResult<Vec<CutsceneInfo>> {
        let mut all = std::collections::BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(self.cutscenes_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".toml")) else {
                    continue;
                };
                if let Ok(c) = self.cutscene_get(name) {
                    all.insert(name.to_string(), CutsceneInfo::of(name, &c));
                }
            }
        }
        Ok(all.into_values().collect())
    }

    pub fn cutscene_get(&self, name: &str) -> ApiResult<Cutscene> {
        voxel_project::validate_name("cutscene", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.cutscenes_dir()?.join(format!("{name}.toml"));
        match std::fs::read_to_string(&p) {
            Ok(t) => voxel_cutscene::parse(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()))),
            Err(_) => Err(ApiError::new(ErrorCode::NotFound, format!("no cutscene '{name}'")).with_hint("cutscene_list shows them")),
        }
    }

    /// Check and save a cutscene.
    pub fn cutscene_save(&self, name: &str, c: &Cutscene) -> ApiResult<CutsceneInfo> {
        self.writable_root()?;
        voxel_project::validate_name("cutscene", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if let Some((f, m)) = c.problems().into_iter().next() {
            return Err(ApiError::invalid(format!("cutscene.{f}"), m));
        }
        let dir = self.cutscenes_dir()?;
        let p = dir.join(format!("{name}.toml"));
        if !p.exists() && self.cutscene_list()?.len() >= MAX_CUTSCENES {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_CUTSCENES} cutscenes"),
            ));
        }
        let text = voxel_cutscene::to_text(c).map_err(ApiError::internal)?;
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok(CutsceneInfo::of(name, c))
    }

    pub fn cutscene_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        voxel_project::validate_name("cutscene", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.cutscenes_dir()?.join(format!("{name}.toml"));
        std::fs::remove_file(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::new(ErrorCode::NotFound, format!("no cutscene '{name}'"))
            } else {
                ApiError::new(ErrorCode::Io, e.to_string())
            }
        })
    }
}
