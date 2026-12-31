//! GPU side of the engine: device setup, world pools, shaders, passes and
//! timers.

pub mod bloom;
pub mod calibration;
pub mod flare;
pub mod flare_stage;
pub mod font_data;
pub mod frame;
pub mod frame_clock;
pub mod gpu;
pub mod objects;
pub mod passes;
pub mod present;
pub mod renderer;
pub mod reuse_mask;
pub mod shaders;
pub mod smooth;
pub mod strands;
pub mod textures;
pub mod timers;
pub mod volume;
pub mod world;

pub use gpu::{AdapterSummary, GpuContext};
pub use objects::{Colours, NamedColour, ObjectInstance, ObjectsGpu};
pub use renderer::{FrameInput, Pick, Renderer, Toggles};
pub use timers::{GpuTimers, PassTiming};
pub use world::WorldGpu;
