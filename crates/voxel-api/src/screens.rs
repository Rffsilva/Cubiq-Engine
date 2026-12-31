//! Game screens (crate voxel-ui): HUDs and menus, saved as
//! `assets/ui/<name>.toml`, or as text in the Glass language in
//! `assets/ui/<name>.glass`. Games show them to players by name.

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
    /// Letters the game's fonts do not have (they show as empty boxes),
    /// in its texts, hints and preview values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl ScreenInfo {
    fn of(name: &str, c: &Layout) -> Self {
        Self {
            name: name.into(),
            description: c.description.clone(),
            elements: c.count(),
            buttons: c.buttons(),
            values: c.value_names(),
            warnings: Vec::new(),
        }
    }
}

/// The warning for letters no font has, if any.
pub fn letters_warning(missing: &[String]) -> Option<String> {
    (!missing.is_empty()).then(|| {
        format!(
            "letters the game's fonts do not have show as empty boxes: {}; use others (arrows ⬅ ➡ ⬆ ⬇ ← → ↑ ↓, marks ✔ ✓ ★ ● ◆ ▲ ▼ are there) or add a font with them to assets/fonts",
            missing.join("; ")
        )
    })
}

impl Session {
    /// The project's own fonts (`assets/fonts/*.ttf` or `.otf`, by name),
    /// which game screens use before the engine's. Files that are not
    /// fonts are left out.
    pub fn project_fonts(&self) -> Vec<Vec<u8>> {
        self.named_fonts().into_iter().map(|f| f.1).collect()
    }

    /// The same with the names Glass styles call them by: their file names.
    fn named_fonts(&self) -> Vec<(String, Vec<u8>)> {
        let Ok(root) = self.project_root() else { return Vec::new() };
        let Ok(rd) = std::fs::read_dir(root.join("assets").join("fonts")) else {
            return Vec::new();
        };
        let mut files: Vec<std::path::PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("ttf") || e.eq_ignore_ascii_case("otf"))
            })
            .collect();
        files.sort();
        files
            .iter()
            .take(8)
            .filter_map(|p| Some((p.file_stem()?.to_str()?.to_lowercase(), std::fs::read(p).ok()?)))
            .filter(|(_, b)| b.len() <= 32 << 20 && voxel_ui::fonts::readable(b))
            .collect()
    }

    fn screens_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("ui"))
    }

    /// The project's screens, by name.
    pub fn ui_list(&self) -> ApiResult<Vec<ScreenInfo>> {
        let mut all = std::collections::BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(self.screens_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".toml").or(n.strip_suffix(".glass")))
                else {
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
        if let Some(r) = self.glass_text(name) {
            return self
                .glass_read(&r?)
                .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("assets/ui/{name}.glass {e}")));
        }
        let p = self.screens_dir()?.join(format!("{name}.toml"));
        match std::fs::read_to_string(&p) {
            Ok(t) => voxel_ui::parse(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()))),
            Err(_) => Err(ApiError::new(ErrorCode::NotFound, format!("no screen '{name}'")).with_hint("ui_list shows them")),
        }
    }

    /// The text of a screen written in the Glass language, if it is one.
    pub fn glass_text(&self, name: &str) -> Option<ApiResult<String>> {
        let p = self.screens_dir().ok()?.join(format!("{name}.glass"));
        p.exists()
            .then(|| std::fs::read_to_string(&p).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))))
    }

    /// The text of a look: the project's `assets/ui/<name>.look`, or None.
    pub fn screen_look(&self, name: &str) -> Option<String> {
        voxel_project::validate_name("look", name).ok()?;
        std::fs::read_to_string(self.screens_dir().ok()?.join(format!("{name}.look"))).ok()
    }

    /// The project's own looks: name and what they say about themselves.
    pub fn screen_looks(&self) -> Vec<(String, String)> {
        let dir = self.screens_dir().ok().and_then(|d| std::fs::read_dir(d).ok());
        let mut out: Vec<(String, String)> = dir
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_str()?.strip_suffix(".look")?.to_string();
                let about = voxel_ui::glass::lang::about(&self.screen_look(&n)?).to_string();
                Some((n, about))
            })
            .collect();
        out.sort();
        out
    }

    /// One of the engine's own screens (the bag, the conversation box): the
    /// project's screen of that name, else the engine's in the game's look.
    pub fn engine_screen(&self, name: &str) -> Layout {
        let own = self.ui_get(name).ok();
        // A conversation is drawn by Glass alone.
        if let Some(l) = own.filter(|l| l.glass.is_some() || name != voxel_ui::DIALOGUE) {
            return l;
        }
        [self.game_look(), "plain".into()]
            .iter()
            .find_map(|look| self.glass_read(&voxel_ui::builtin(name, look)?).ok())
            .unwrap_or_default()
    }

    /// The look the game's screens have: `assets/ui/game.look` when there is
    /// one, else that of its HUD, else of its first Glass screen, else plain.
    pub fn game_look(&self) -> String {
        if self.screen_look("game").is_some() {
            return "game".into();
        }
        let of = |name: &str| {
            let text = self.glass_text(name)?.ok()?;
            text.lines()
                .find_map(|l| l.strip_prefix("look "))
                .map(|l| l.split_whitespace().next().unwrap_or_default().to_string())
        };
        let mut names: Vec<String> = std::iter::once("hud".to_string()).chain(self.glass_names()).collect();
        names.retain(|n| !n.is_empty());
        names.iter().find_map(|n| of(n)).unwrap_or_else(|| "plain".into())
    }

    /// The names of the project's Glass screens, sorted.
    fn glass_names(&self) -> Vec<String> {
        let dir = self.screens_dir().ok().and_then(|d| std::fs::read_dir(d).ok());
        let mut out: Vec<String> = dir
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".glass")?.to_string()))
            .collect();
        out.sort();
        out
    }

    /// Read Glass text with the project's looks and fonts.
    pub fn glass_read(&self, text: &str) -> Result<Layout, voxel_ui::glass::lang::Fault> {
        voxel_ui::glass::read(text, &|n| self.screen_look(n), voxel_ui::glass::fonts(&self.named_fonts()))
    }

    /// Check and save a Glass screen, or a look (its text starts with `look`).
    pub fn glass_save(&self, name: &str, text: &str) -> ApiResult<Option<ScreenInfo>> {
        self.writable_root()?;
        voxel_project::validate_name("screen", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let bad = |e: voxel_ui::glass::lang::Fault| ApiError::invalid("text", format!("line {}: {}", e.line, e.message)).with_hint(e.hint);
        let look = text.trim_start().starts_with("look ");
        let info = if look {
            let find = |n: &str| self.screen_look(n).or_else(|| voxel_ui::glass::lang::builtin_look(n));
            voxel_ui::glass::lang::parse_look(text, &find).map_err(bad)?;
            None
        } else {
            Some(ScreenInfo::of(name, &self.glass_read(text).map_err(bad)?))
        };
        let dir = self.screens_dir()?;
        let p = dir.join(format!("{name}.{}", if look { "look" } else { "glass" }));
        if !p.exists() && self.ui_list()?.len() >= MAX_SCREENS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_SCREENS} screens"),
            ));
        }
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok(info)
    }

    /// Check and save a screen.
    pub fn ui_save(&self, name: &str, c: &Layout) -> ApiResult<ScreenInfo> {
        self.writable_root()?;
        voxel_project::validate_name("screen", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if self.glass_text(name).is_some() {
            return Err(ApiError::invalid(
                "name",
                format!("'{name}' is a screen in the Glass language; save its text with glass_save, or delete it first"),
            ));
        }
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
        let mut info = ScreenInfo::of(name, c);
        info.warnings
            .extend(letters_warning(&c.missing_letters(&c.preview, &self.project_fonts())));
        Ok(info)
    }

    pub fn ui_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        voxel_project::validate_name("screen", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let dir = self.screens_dir()?;
        let glass = dir.join(format!("{name}.glass"));
        let p = if glass.exists() { glass } else { dir.join(format!("{name}.toml")) };
        std::fs::remove_file(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::new(ErrorCode::NotFound, format!("no screen '{name}'"))
            } else {
                ApiError::new(ErrorCode::Io, e.to_string())
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_own_screens_take_the_games_look() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Session::new(crate::SessionConfig {
            projects_root: Some(dir.path().to_path_buf()),
        });
        s.project_create("g", None, "").unwrap();
        let look = |s: &Session, name: &str| {
            let g = s.engine_screen(name).glass.expect("written in Glass");
            g.text.lines().find_map(|l| l.strip_prefix("look ")).unwrap().to_string()
        };
        assert_eq!((look(&s, "inventory"), look(&s, "dialogue")), ("plain".into(), "plain".into()));
        // The HUD's look, then the game's own.
        s.glass_save("a", "glass a \"x\"\nlook brawl\nhud\ntext \"a\"\n").unwrap();
        assert_eq!(look(&s, "dialogue"), "brawl");
        s.glass_save("hud", "glass hud \"x\"\nlook ember\nhud\ntext \"a\"\n").unwrap();
        assert_eq!(look(&s, "dialogue"), "ember");
        s.glass_save("game", "look game from parchment \"ours\"\n").unwrap();
        assert_eq!(look(&s, "inventory"), "game");
        // The game's own screen comes first; a list of elements can be a bag
        // but not a conversation.
        s.ui_save("inventory", &voxel_ui::example()).unwrap();
        s.ui_save("dialogue", &voxel_ui::example()).unwrap();
        assert!(s.engine_screen("inventory").glass.is_none());
        assert_eq!(look(&s, "dialogue"), "game");
    }
}
