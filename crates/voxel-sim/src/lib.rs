//! Game simulation, shared by server and client.
//!
//! The server runs the simulation at a fixed rate ([`TICK_HZ`]) and is the
//! one authority. A client runs the same character controller on its own
//! inputs to predict its player between server updates, so the controller
//! must give the same result everywhere for the same input: it uses only
//! `+ - * /` and `sqrt` on `f64` (exact under IEEE 754 on every machine),
//! and inputs arrive already quantized, with no trigonometry inside a tick.

pub mod acting;
pub mod body;
pub mod collide;
pub mod controller;
pub mod drawn;
pub mod entity;
pub mod exact;
pub mod hit;
pub mod joined;
pub mod joint;
pub mod limp;
pub mod nav;
pub mod platform;
pub mod projectile;
pub mod riding;
pub mod sim;
pub mod solver;
pub mod time;
pub mod vehicle;

pub use collide::{Aabb, VoxelWorld};
pub use controller::{CharacterParams, CharacterState, Input, MoveEffect, Moves};
pub use entity::{Attachment, Collapse, Entity, EntityId, LevelEntity};
pub use hit::{ActionKind, Hit, Pointer, PointerButton, PointerPhase};
pub use joint::{Joint, JointKind, JointSpec, Motor};
pub use nav::{NavArea, NavParams, NavPath, Waypoint};
pub use sim::{PlayerId, Sim, SimEvent};
pub use solver::Physics;
pub use time::{Slow, Slows};

/// Simulation steps per second.
pub const TICK_HZ: u32 = 30;
/// Seconds per tick.
pub const DT: f64 = 1.0 / TICK_HZ as f64;
