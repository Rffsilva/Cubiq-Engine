//! Game screens (crate voxel-ui): HUDs and menus, saved as
//! `assets/ui/<name>.toml`. Games show them to players by name.

use schemars::JsonSchema;
use serde::Serialize;
use voxel_ui::Layout;

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;

/// Most screens a project may hold.
pub const MAX_SCREENS: usize = 500;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ScreenInfo {
    pub name: String,
    pub description: String,
    pub elements: usize,
    /// Ids of its buttons (scripts get "ui_click" with these).
    pub buttons: Vec<String>,
    /// Value names its text, bars and show_if use.
    pub values: Vec<String>,
}

impl ScreenInfo {
    fn of(name: &str, c: &Layout) -> Self {
        Self {
            name: name.into(),
            description: c.description.clone(),
            elements: c.elements.len(),
            buttons: c
                .elements
                .iter()
                .filter(|e| e.kind == voxel_ui::Kind::Button)
                .map(|e| e.id.clone())
                .collect(),
            values: {
                let mut v = std::collections::BTreeSet::new();
                for e in &c.elements {
                    let mut rest = e.text.as_str();
                    while let Some(i) = rest.find('{') {
                        let Some(j) = rest[i..].find('}') else { break };
                        v.insert(rest[i + 1..i + j].to_string());
                        rest = &rest[i + j + 1..];
                    }
                    for n in [&e.value, &e.max, &e.show_if] {
                        if !n.is_empty() && n.parse::<f64>().is_err() {
                            v.insert(n.clone());
                        }
                    }
                }
                v.into_iter().collect()
            },
        }
    }
}

impl Session {
    fn screens_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("ui"))
    }

    /// The project's screens, by name.
    pub fn ui_list(&self) -> ApiResult<Vec<ScreenInfo>> {
        let mut all = std::collections::BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(self.screens_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".toml")) else {
                    continue;
                };
                if let Ok(c) = self.ui_get(name) {
                    all.insert(name.to_string(), ScreenInfo::of(name, &c));
                }
            }
        }
        Ok(all.into_values().collect())
    }

    pub fn ui_get(&self, name: &str) -> ApiResult<Layout> {
        voxel_project::validate_name("screen", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.screens_dir()?.join(format!("{name}.toml"));
        match std::fs::read_to_string(&p) {
            Ok(t) => voxel_ui::parse(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()))),
            Err(_) => Err(ApiError::new(ErrorCode::NotFound, format!("no screen '{name}'")).with_hint("ui_list shows them")),
        }
    }

    /// Check and save a screen.
    pub fn ui_save(&self, name: &str, c: &Layout) -> ApiResult<ScreenInfo> {
        self.writable_root()?;
        voxel_project::validate_name("screen", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if let Some((f, m)) = c.problems().into_iter().next() {
            return Err(ApiError::invalid(format!("screen.{f}"), m));
        }
        let dir = self.screens_dir()?;
        let p = dir.join(format!("{name}.toml"));
        if !p.exists() && self.ui_list()?.len() >= MAX_SCREENS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_SCREENS} screens"),
            ));
        }
        let text = voxel_ui::to_text(c).map_err(ApiError::internal)?;
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok(ScreenInfo::of(name, c))
    }

    pub fn ui_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        voxel_project::validate_name("screen", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let p = self.screens_dir()?.join(format!("{name}.toml"));
        std::fs::remove_file(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::new(ErrorCode::NotFound, format!("no screen '{name}'"))
            } else {
                ApiError::new(ErrorCode::Io, e.to_string())
            }
        })
    }
}
