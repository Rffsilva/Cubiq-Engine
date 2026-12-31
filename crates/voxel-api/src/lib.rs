//! The engine's command layer.
//!
//! Everything that reads or changes a game project goes through a
//! [`Session`]: the MCP server, the viewer's live link, scripts and tests.
//! Commands check every argument against [`limits`] before doing anything,
//! return [`ApiError`]s an agent can act on, and write each change to the
//! world's journal before applying it, which is what gives undo, crash
//! safety and (later) multiplayer replication.

pub mod bake;
pub use session::breaking;
pub mod checks;
pub mod clean;
pub mod merge;
pub use session::collapse;
pub mod compact;
pub mod error;
pub mod film;
pub mod flare_run;
pub mod fracture;
pub mod generators;
pub mod graph;
pub mod handle;
pub mod hands;
pub mod history;
pub mod library_icon;
pub mod limits;
pub mod materials;
pub mod mesh_import;
pub mod modelgen;
pub mod models;
pub mod ops;
pub mod packs;
pub mod par;
pub mod people;
pub mod prefabs;
pub mod query;
pub mod render;
pub mod sculpt;
pub mod session;
pub mod spline;
pub mod strands;
pub mod textures;
pub mod vox;
pub mod voxels;
pub mod water;
pub use session::{digest, lighting, overview, places};

pub use error::{ApiError, ApiResult, ErrorCode};
pub use handle::SessionHandle;
pub use materials::MaterialRef;
pub use ops::{EditOp, ShapeSpec, Vec3m};
pub use session::{Cancel, Event, Session, SessionConfig};
