//! Streaming: keeps every clipmap level's box filled around the camera.
//!
//! Chunk data flows one way: worker threads generate payloads, the main
//! thread allocates pool pages, patches references and writes through a
//! [`GpuSink`], with the clip table entry last. The GPU frame only reads.
//! Tests drive the whole system through [`CpuSink`].

pub mod clipmap;
pub mod gpu_layout;
pub mod pools;
pub mod sink;
pub mod streamer;

pub use clipmap::{ClipLayout, LevelBox};
pub use pools::{PoolLayout, Pools};
pub use sink::{CpuSink, GpuSink, PoolId, TeeSink};
pub use streamer::{StreamStats, Streamer, StreamerConfig};
