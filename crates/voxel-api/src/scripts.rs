//! Game script files: `scripts/<name>.luau` in the project. The game server
//! runs them (crate voxel-script); this module only stores them.

use schemars::JsonSchema;
use serde::Serialize;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;

/// Largest script accepted.
pub const MAX_SCRIPT_BYTES: usize = 256 * 1024;
/// Most scripts a project may hold.
pub const MAX_SCRIPTS: usize = 500;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScriptInfo {
    /// `coin` for scripts/coin.luau.
    pub name: String,
    pub bytes: u64,
    pub lines: usize,
}

/// The game kit's behaviours, built into the engine (crate voxel-script,
/// `kit::names()`; a test there keeps the two lists the same). Entities may
/// name them in their `script` field without any file in `scripts/`.
pub const KIT_SCRIPTS: &[&str] = &[
    "kit/core",
    "kit/health",
    "kit/score",
    "kit/pickup",
    "kit/door",
    "kit/checkpoint",
    "kit/killzone",
    "kit/platform",
    "kit/spawner",
    "kit/enemy",
    "kit/weapon",
    "kit/npc",
    "kit/talker",
    "kit/quests",
    "kit/race",
    "kit/round",
];

/// Is `name` a built-in kit behaviour (`kit/pickup`)?
pub fn is_kit_script(name: &str) -> bool {
    KIT_SCRIPTS.contains(&name)
}

/// Letters, digits, `_` and `-`; no extension. The only folder is `kit/`:
/// `kit/pickup` (scripts/kit/pickup.luau) replaces the built-in kit
/// behaviour of that name in this project.
pub fn check_script_name(name: &str) -> ApiResult<()> {
    let plain = name.strip_prefix("kit/").unwrap_or(name);
    let ok = !plain.is_empty() && name.len() <= 64 && plain.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(ApiError::invalid(
            "name",
            format!("script name '{name}' must be 1 to 64 letters, digits, '_' or '-' (no folder, no .luau)"),
        ))
    }
}

impl Session {
    fn scripts_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("scripts"))
    }

    /// The project's scripts, sorted by name.
    pub fn script_list(&self) -> ApiResult<Vec<ScriptInfo>> {
        let dir = self.scripts_dir()?;
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return Ok(out);
        };
        for e in rd.flatten() {
            let p = e.path();
            let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".luau")) else {
                continue;
            };
            if check_script_name(name).is_err() {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            out.push(ScriptInfo {
                name: name.to_string(),
                bytes: text.len() as u64,
                lines: text.lines().count(),
            });
        }
        if let Ok(rd) = std::fs::read_dir(dir.join("kit")) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".luau")) else {
                    continue;
                };
                let name = format!("kit/{name}");
                if check_script_name(&name).is_err() {
                    continue;
                }
                let text = std::fs::read_to_string(&p).unwrap_or_default();
                out.push(ScriptInfo {
                    name,
                    bytes: text.len() as u64,
                    lines: text.lines().count(),
                });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    pub fn script_read(&self, name: &str) -> ApiResult<String> {
        check_script_name(name)?;
        let p = self.scripts_dir()?.join(format!("{name}.luau"));
        std::fs::read_to_string(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => {
                ApiError::new(ErrorCode::NotFound, format!("there is no script '{name}'")).with_hint("script_list shows the scripts")
            }
            _ => ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())),
        })
    }

    /// Create or replace a script.
    pub fn script_write(&self, name: &str, source: &str) -> ApiResult<ScriptInfo> {
        self.writable_root()?;
        check_script_name(name)?;
        self.check_claims_file(self.actor(), name)?;
        if source.len() > MAX_SCRIPT_BYTES {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("scripts are at most {} KB; split it and use require", MAX_SCRIPT_BYTES / 1024),
            ));
        }
        let dir = self.scripts_dir()?;
        let p = dir.join(format!("{name}.luau"));
        if !p.exists() && self.script_list()?.len() >= MAX_SCRIPTS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_SCRIPTS} scripts"),
            ));
        }
        let parent = p.parent().unwrap_or(&dir);
        voxel_project::fsutil::create_dir_all(parent).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, source.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok(ScriptInfo {
            name: name.to_string(),
            bytes: source.len() as u64,
            lines: source.lines().count(),
        })
    }

    pub fn script_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        check_script_name(name)?;
        self.check_claims_file(self.actor(), name)?;
        let p = self.scripts_dir()?.join(format!("{name}.luau"));
        std::fs::remove_file(&p).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => ApiError::new(ErrorCode::NotFound, format!("there is no script '{name}'")),
            _ => ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())),
        })
    }
}
