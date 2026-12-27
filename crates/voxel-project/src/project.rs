//! The project folder and its small TOML files.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::fsutil::{atomic_write, create_dir_all, read_to_string};
use crate::lock::ProjectLock;
use crate::names::validate_name;
use crate::{ProjectError, ProjectErrorKind, Result};

pub const MANIFEST_FILE: &str = "voxel.project.toml";
pub const MANIFEST_FORMAT: u32 = 1;
pub const WORLD_FORMAT: u32 = 1;
pub const CAMERAS_FORMAT: u32 = 1;
pub const MATERIALS_FORMAT: u32 = 1;

/// How a game shows its models, unless a model's own text says so.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// All of it in voxels, characters too, people as the engine usually
    /// makes them.
    #[default]
    Voxels,
    /// All of it in voxels, people in plain boxes: simple faces, flat
    /// colours, clothes with clean lines.
    Blocky,
    /// All of it in voxels, people as real bodies cut into small cubes.
    Lifelike,
    /// People and creatures smooth, things in voxels.
    SmoothCharacters,
    /// Characters and things smooth, in a world of voxels.
    Smooth,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Engine version that last wrote the manifest.
    pub engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_world: Option<String>,
    #[serde(default, skip_serializing_if = "is_voxels")]
    pub look: Look,
    pub created: String,
}

fn is_voxels(l: &Look) -> bool {
    *l == Look::Voxels
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorldConfig {
    pub format: u32,
    /// Generator id, for example `flat` or `terrain`.
    pub generator: String,
    pub seed: u32,
    /// Generator settings. Checked by the engine, not here.
    #[serde(default)]
    #[schemars(with = "std::collections::BTreeMap<String, serde_json::Value>")]
    pub params: toml::Table,
    #[serde(default)]
    pub description: String,
    /// Games keep the changes players and scripts make to this world
    /// (digging, building) between sessions, in the game's save folder
    /// (`saves/worlds/`), not in the world itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub save_world: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bookmark {
    pub name: String,
    pub world: String,
    /// Metres.
    pub position: [f64; 3],
    /// Degrees.
    pub yaw: f32,
    pub pitch: f32,
    pub fov: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cameras {
    pub format: u32,
    #[serde(default, rename = "bookmark")]
    pub bookmarks: Vec<Bookmark>,
}

/// Current time as RFC 3339 UTC, to the second.
pub fn now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}

/// Migrations from one format to the next, per file kind. `from` is the
/// file's version; the function returns the table at `from + 1`.
pub type Migration = fn(from: u32, toml::Table) -> std::result::Result<toml::Table, String>;

fn no_migrations(from: u32, _: toml::Table) -> std::result::Result<toml::Table, String> {
    Err(format!("no migration from format {from}"))
}

/// Read a versioned TOML file, migrating it forward if it is older than
/// `current`. A migrated file is written back (when `writable`) after the
/// original is copied to `<file>.v<N>.bak`.
pub fn load_versioned<T: DeserializeOwned>(path: &Path, current: u32, migrate: Migration, writable: bool) -> Result<T> {
    let text = read_to_string(path)?;
    let mut table: toml::Table = toml::from_str(&text).map_err(|e| ProjectError::corrupt(path, e.message()))?;
    let found = match table.get("format") {
        Some(toml::Value::Integer(n)) if *n >= 1 => *n as u32,
        _ => {
            return Err(ProjectError::corrupt(
                path,
                "missing or invalid 'format' (a whole number, 1 or more)",
            ));
        }
    };
    if found > current {
        return Err(ProjectError::new(
            ProjectErrorKind::TooNew,
            format!(
                "{} uses format {found}, written by a newer engine; this engine reads up to format {current}. Update the engine.",
                path.display()
            ),
        ));
    }
    if found < current {
        for v in found..current {
            table = migrate(v, table).map_err(|e| ProjectError::corrupt(path, e))?;
            table.insert("format".into(), toml::Value::Integer(v as i64 + 1));
        }
        if writable {
            let bak = path.with_file_name(format!("{}.v{found}.bak", path.file_name().unwrap().to_string_lossy()));
            std::fs::copy(path, &bak).map_err(|e| ProjectError::io(&bak, e))?;
            let out = toml::to_string_pretty(&table).map_err(|e| ProjectError::corrupt(path, e))?;
            atomic_write(path, out.as_bytes())?;
            log::info!("{} migrated from format {found} to {current}", path.display());
        }
    }
    toml::Value::Table(table)
        .try_into()
        .map_err(|e: toml::de::Error| ProjectError::corrupt(path, e.message()))
}

pub fn save_toml<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let text = toml::to_string_pretty(value).map_err(|e| ProjectError::corrupt(path, e))?;
    atomic_write(path, text.as_bytes())
}

/// An open project. Holds the write lock unless opened read-only.
#[derive(Debug)]
pub struct Project {
    root: PathBuf,
    manifest: Manifest,
    lock: Option<ProjectLock>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub path: String,
    pub message: String,
}

impl Project {
    /// Make a new project in `root`, which must not exist or be empty.
    pub fn create(root: &Path, name: &str, description: &str, engine_version: &str) -> Result<Self> {
        validate_name("project", name)?;
        if root.exists() {
            let empty = std::fs::read_dir(root).map_err(|e| ProjectError::io(root, e))?.next().is_none();
            if !empty {
                return Err(ProjectError::new(
                    ProjectErrorKind::AlreadyExists,
                    format!("{} already exists and is not empty; pick a new folder", root.display()),
                ));
            }
        }
        for d in ["worlds", "prefabs", ".voxel"] {
            create_dir_all(&root.join(d))?;
        }
        let lock = ProjectLock::acquire(&root.join(".voxel/lock"))?;
        atomic_write(
            &root.join(".gitignore"),
            b"# Engine caches, logs, renders and the lock file\n.voxel/\n",
        )?;
        save_toml(
            &root.join("cameras.toml"),
            &Cameras {
                format: CAMERAS_FORMAT,
                bookmarks: Vec::new(),
            },
        )?;
        atomic_write(
            &root.join("materials.toml"),
            format!("# Project materials (coming in a later engine version)\nformat = {MATERIALS_FORMAT}\n").as_bytes(),
        )?;
        let manifest = Manifest {
            format: MANIFEST_FORMAT,
            name: name.to_string(),
            description: description.to_string(),
            engine: engine_version.to_string(),
            default_world: None,
            look: Look::default(),
            created: now_rfc3339(),
        };
        // The manifest goes last: a folder without one is not a project, so
        // a crash during creation never leaves a half-made project.
        save_toml(&root.join(MANIFEST_FILE), &manifest)?;
        Ok(Self {
            root: root.to_path_buf(),
            manifest,
            lock: Some(lock),
        })
    }

    /// Open a project. With `writable`, take the write lock or fail.
    pub fn open(root: &Path, writable: bool) -> Result<Self> {
        let mpath = root.join(MANIFEST_FILE);
        if !mpath.exists() {
            return Err(ProjectError::new(
                ProjectErrorKind::NotFound,
                format!("{} is not a voxel project (no {MANIFEST_FILE})", root.display()),
            ));
        }
        let lock = if writable {
            create_dir_all(&root.join(".voxel"))?;
            Some(ProjectLock::acquire(&root.join(".voxel/lock"))?)
        } else {
            None
        };
        let manifest: Manifest = load_versioned(&mpath, MANIFEST_FORMAT, no_migrations, writable)?;
        validate_name("project", &manifest.name).map_err(|e| ProjectError::corrupt(&mpath, e.message))?;
        let root = std::fs::canonicalize(root).map_err(|e| ProjectError::io(root, e))?;
        Ok(Self { root, manifest, lock })
    }

    /// Read the manifest again, after its file was replaced on disk (a
    /// project restore). The lock is kept.
    pub fn reload_manifest(&mut self) -> Result<()> {
        let mpath = self.root.join(MANIFEST_FILE);
        let manifest: Manifest = load_versioned(&mpath, MANIFEST_FORMAT, no_migrations, self.writable())?;
        validate_name("project", &manifest.name).map_err(|e| ProjectError::corrupt(&mpath, e.message))?;
        self.manifest = manifest;
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn writable(&self) -> bool {
        self.lock.is_some()
    }

    fn check_writable(&self) -> Result<()> {
        if self.writable() {
            Ok(())
        } else {
            Err(ProjectError::new(ProjectErrorKind::Locked, "the project is open read-only"))
        }
    }

    pub fn set_look(&mut self, look: Look) -> Result<()> {
        self.check_writable()?;
        let mut m = self.manifest.clone();
        m.look = look;
        save_toml(&self.root.join(MANIFEST_FILE), &m)?;
        self.manifest = m;
        Ok(())
    }

    pub fn set_default_world(&mut self, world: Option<&str>) -> Result<()> {
        self.check_writable()?;
        let mut m = self.manifest.clone();
        m.default_world = world.map(str::to_string);
        save_toml(&self.root.join(MANIFEST_FILE), &m)?;
        self.manifest = m;
        Ok(())
    }

    pub fn world_dir(&self, world: &str) -> PathBuf {
        self.root.join("worlds").join(world)
    }

    pub fn world_config_path(&self, world: &str) -> PathBuf {
        self.world_dir(world).join("world.toml")
    }

    pub fn journal_path(&self, world: &str) -> PathBuf {
        self.world_dir(world).join("journal.jsonl")
    }

    pub fn voxel_dir(&self) -> PathBuf {
        self.root.join(".voxel")
    }

    /// World names, sorted. A folder without world.toml is not a world.
    pub fn list_worlds(&self) -> Result<Vec<String>> {
        let dir = self.root.join("worlds");
        let mut out = Vec::new();
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(ProjectError::io(&dir, e)),
        };
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().into_owned();
            if validate_name("world", &name).is_ok() && ent.path().join("world.toml").is_file() {
                out.push(name);
            }
        }
        out.sort();
        Ok(out)
    }

    pub fn read_world(&self, world: &str) -> Result<WorldConfig> {
        validate_name("world", world)?;
        let p = self.world_config_path(world);
        if !p.exists() {
            return Err(ProjectError::new(ProjectErrorKind::NotFound, format!("no world named '{world}'")));
        }
        load_versioned(&p, WORLD_FORMAT, no_migrations, self.writable())
    }

    pub fn create_world(&self, world: &str, cfg: &WorldConfig) -> Result<()> {
        self.check_writable()?;
        validate_name("world", world)?;
        if self.world_config_path(world).exists() {
            return Err(ProjectError::new(
                ProjectErrorKind::AlreadyExists,
                format!("a world named '{world}' already exists"),
            ));
        }
        create_dir_all(&self.world_dir(world))?;
        save_toml(&self.world_config_path(world), cfg)
    }

    pub fn write_world(&self, world: &str, cfg: &WorldConfig) -> Result<()> {
        self.check_writable()?;
        validate_name("world", world)?;
        save_toml(&self.world_config_path(world), cfg)
    }

    pub fn read_cameras(&self) -> Result<Cameras> {
        let p = self.root.join("cameras.toml");
        if !p.exists() {
            return Ok(Cameras {
                format: CAMERAS_FORMAT,
                bookmarks: Vec::new(),
            });
        }
        load_versioned(&p, CAMERAS_FORMAT, no_migrations, self.writable())
    }

    pub fn write_cameras(&self, c: &Cameras) -> Result<()> {
        self.check_writable()?;
        save_toml(&self.root.join("cameras.toml"), c)
    }

    /// Check every file parses and every reference resolves. Returns the
    /// problems found; an empty list means the project is sound.
    pub fn validate(&self) -> Vec<Issue> {
        let mut issues = Vec::new();
        let rel = |p: &Path| p.strip_prefix(&self.root).unwrap_or(p).display().to_string();
        let worlds = match self.list_worlds() {
            Ok(w) => w,
            Err(e) => {
                issues.push(Issue {
                    path: "worlds".into(),
                    message: e.message,
                });
                Vec::new()
            }
        };
        if let Some(d) = &self.manifest.default_world
            && !worlds.contains(d)
        {
            issues.push(Issue {
                path: MANIFEST_FILE.into(),
                message: format!("default_world '{d}' does not exist"),
            });
        }
        for w in &worlds {
            if let Err(e) = load_versioned::<WorldConfig>(&self.world_config_path(w), WORLD_FORMAT, no_migrations, false) {
                issues.push(Issue {
                    path: rel(&self.world_config_path(w)),
                    message: e.message,
                });
            }
        }
        match self.read_cameras() {
            Ok(c) => {
                for b in &c.bookmarks {
                    if !worlds.contains(&b.world) {
                        issues.push(Issue {
                            path: "cameras.toml".into(),
                            message: format!("bookmark '{}' points at missing world '{}'", b.name, b.world),
                        });
                    }
                }
            }
            Err(e) => issues.push(Issue {
                path: "cameras.toml".into(),
                message: e.message,
            }),
        }
        issues
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world() -> WorldConfig {
        WorldConfig {
            format: WORLD_FORMAT,
            generator: "flat".into(),
            seed: 7,
            params: toml::Table::new(),
            description: String::new(),
            save_world: false,
        }
    }

    #[test]
    fn create_open_and_lock() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("game");
        let p = Project::create(&root, "my-game", "test", "0.0.1").unwrap();
        assert!(root.join(".gitignore").exists());
        // A second writer is refused while the first is open; readers are fine.
        assert_eq!(Project::open(&root, true).unwrap_err().kind, ProjectErrorKind::Locked);
        let ro = Project::open(&root, false).unwrap();
        assert!(!ro.writable());
        assert!(ro.create_world("x", &world()).is_err());
        drop(p);
        let mut p = Project::open(&root, true).unwrap();
        p.create_world("main", &world()).unwrap();
        assert_eq!(p.create_world("main", &world()).unwrap_err().kind, ProjectErrorKind::AlreadyExists);
        p.set_default_world(Some("main")).unwrap();
        assert_eq!(p.list_worlds().unwrap(), vec!["main".to_string()]);
        assert_eq!(p.read_world("main").unwrap(), world());
        assert!(p.validate().is_empty(), "{:?}", p.validate());
        assert!(Project::create(&root, "other", "", "0.0.1").is_err());
    }

    #[test]
    fn newer_format_is_refused_and_validate_finds_damage() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("game");
        let p = Project::create(&root, "g", "", "0.0.1").unwrap();
        p.create_world("w", &world()).unwrap();
        std::fs::write(p.world_config_path("w"), "format = 99\ngenerator = 'flat'\nseed = 1\n").unwrap();
        assert_eq!(p.read_world("w").unwrap_err().kind, ProjectErrorKind::TooNew);
        std::fs::write(p.world_config_path("w"), "format = 1\ngenerator = \n").unwrap();
        let issues = p.validate();
        assert_eq!(issues.len(), 1);
        assert!(issues[0].path.ends_with("world.toml"));
    }

    #[test]
    fn migration_runs_and_keeps_a_backup() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("w.toml");
        std::fs::write(&path, "format = 1\ngenerator = 'flat'\nseed = 3\n").unwrap();
        fn rename_seed(from: u32, mut t: toml::Table) -> std::result::Result<toml::Table, String> {
            assert_eq!(from, 1);
            let s = t.remove("seed").ok_or("no seed")?;
            t.insert("world_seed".into(), s);
            Ok(t)
        }
        #[derive(Deserialize)]
        struct V2 {
            format: u32,
            world_seed: u32,
        }
        let v: V2 = load_versioned(&path, 2, rename_seed, true).unwrap();
        assert_eq!((v.format, v.world_seed), (2, 3));
        assert!(d.path().join("w.toml.v1.bak").exists());
        assert!(std::fs::read_to_string(&path).unwrap().contains("format = 2"));
    }

    #[test]
    fn time_format() {
        let t = now_rfc3339();
        assert_eq!(t.len(), 20);
        assert!(t.starts_with("20") && t.ends_with('Z'));
    }
}
