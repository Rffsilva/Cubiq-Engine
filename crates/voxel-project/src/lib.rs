//! A game project on disk.
//!
//! ```text
//! my-game/
//!   voxel.project.toml        name, format version, default world
//!   materials.toml            project materials (M3)
//!   cameras.toml              named camera bookmarks
//!   worlds/<name>/world.toml  generator, seed, parameters
//!   worlds/<name>/journal.jsonl  every change, append-only
//!   prefabs/                  voxel models (M3)
//!   .voxel/                   lock, logs, renders: never committed
//! ```
//!
//! Everything a person might diff or merge is text. Every file names its
//! format version; older ones are migrated on open (the original is kept
//! next to it as `<file>.v<N>.bak`), newer ones are refused. Whole-file
//! writes go to a temporary file that is then renamed over the old one, so
//! a crash leaves either the old file or the new one, never half of each.
//! The journal is appended line by line and a torn last line is dropped on
//! open.

mod error;
pub mod fsutil;
pub mod journal;
pub mod lock;
pub mod names;
pub mod project;

pub use error::{ProjectError, ProjectErrorKind};
pub use journal::{Journal, OpenReport};
pub use names::validate_name;
pub use project::{Bookmark, Cameras, Look, Manifest, Project, WorldConfig};

pub type Result<T> = std::result::Result<T, ProjectError>;
