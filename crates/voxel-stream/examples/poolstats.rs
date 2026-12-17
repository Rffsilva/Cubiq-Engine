//! How much of each pool a scene needs at the spawn point, per preset.
//!
//!   cargo run --release -p voxel-stream --example poolstats -- m1

use std::sync::Arc;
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
    let s = Settings::preset(preset);
    // Generous pools so nothing starves; report what was used.
    let pools = PoolLayout::from_settings(&s, 4.0);
    for scene in Scene::ALL {
        let layout = ClipLayout::new(s.levels, s.level_box_chunks, s.clip_table_chunks);
        let src = make_source(scene, 1, Arc::new(EditList::default()));
        let cam = WorldPos::from_metres(src.spawn_point());
        let cfg = StreamerConfig {
            layout,
            pools: pools.clone(),
            workers: 4,
            upload_budget_bytes: u64::MAX,
            backlog_bytes: 1 << 30,
        };
        let mut st = Streamer::new(cfg, src);
        let t = std::time::Instant::now();
        loop {
            st.update(cam, glam::Vec3::ZERO, glam::Vec3::X, 0.016, &mut Null);
            if st.idle() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let u = st.pools().usage();
        let per_level = st.stats().queued_per_level.clone();
        println!(
            "{scene:8} {:5.1} s  bricks {:>9} ({:5.1}% of preset)  sectors {:>6} ({:5.1}%)  chunks {:>5} ({:5.1}%)  mats {:?}  queued {per_level:?}",
            t.elapsed().as_secs_f64(),
            u.bricks.0,
            u.bricks.0 as f64 / s.brick_pool as f64 * 100.0,
            u.sectors.0,
            u.sectors.0 as f64 / s.sector_pool as f64 * 100.0,
            u.chunks.0,
            u.chunks.0 as f64 / s.chunk_pool as f64 * 100.0,
            u.mat_blocks.map(|m| m.0),
        );
    }
}
