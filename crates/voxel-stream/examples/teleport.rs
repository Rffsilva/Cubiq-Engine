//! Seconds until full near detail (and until idle) after a 5 km teleport,
//! streaming only (no GPU), per scene.
//!
//!   cargo run --release -p voxel-stream --example teleport -- m1 4

use std::sync::Arc;
use std::time::{Duration, Instant};
use voxel_core::{Preset, Settings, WorldPos};
use voxel_gen::{EditList, Scene, make_source};
use voxel_stream::{ClipLayout, GpuSink, PoolId, PoolLayout, Streamer, StreamerConfig};

struct Null;
impl GpuSink for Null {
    fn write(&mut self, _: PoolId, _: u64, _: &[u32]) {}
    fn write_clip(&mut self, _: u32, _: u32, _: u32) {}
}

fn main() {
    let preset: Preset = std::env::args().nth(1).unwrap_or("m1".into()).parse().unwrap();
    let workers: usize = std::env::args().nth(2).and_then(|w| w.parse().ok()).unwrap_or(4);
    let s = Settings::preset(preset);
    for scene in Scene::ALL {
        let src = make_source(scene, 1, Arc::new(EditList::default()));
        let spawn = src.spawn_point();
        let cfg = StreamerConfig {
            layout: ClipLayout::new(s.levels, s.level_box_chunks, s.clip_table_chunks),
            pools: PoolLayout::from_settings(&s, 1.0),
            workers,
            upload_budget_bytes: s.upload_budget_bytes_per_frame,
            backlog_bytes: s.payload_backlog_bytes,
        };
        let mut st = Streamer::new(cfg, src.clone());
        let run = |st: &mut Streamer, p: glam::DVec3| {
            let cam = WorldPos::from_metres(p);
            let t = Instant::now();
            let mut full = None;
            loop {
                st.update(cam, glam::Vec3::ZERO, glam::Vec3::X, 1.0 / 60.0, &mut Null);
                if full.is_none() && st.stats().level0_coverage_24m >= 1.0 {
                    full = Some(t.elapsed().as_secs_f64());
                }
                if st.idle() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
            (full.unwrap_or(f64::NAN), t.elapsed().as_secs_f64())
        };
        let (f0, i0) = run(&mut st, spawn);
        let mut q = spawn + glam::DVec3::new(5000.0, 0.0, 300.0);
        q.y = src.ground_height(q.x, q.z) + 1.8;
        let (f1, i1) = run(&mut st, q);
        println!("{scene:8} spawn: full {f0:5.2} s idle {i0:5.2} s | teleport: full {f1:5.2} s idle {i1:5.2} s");
    }
}
