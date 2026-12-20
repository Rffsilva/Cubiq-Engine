//! How long a block takes to show after it is placed, in a real project.
//!
//! `cargo run --release -p voxel-api --example edit_latency -- <project> [earlier edits] [blocks per click]`
//!
//! Runs the streamer as the game does (worker threads, 60 frames a second,
//! the M1 preset) without a GPU, and prints the time from each edit to the
//! frame that shows it at full detail.

use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DVec3, Vec3};
use voxel_api::{Session, SessionConfig};
use voxel_core::{ChunkCoord, Preset, Settings, WorldPos, coords::chunk_size};
use voxel_gen::{Edit, EditMode, Shape};
use voxel_stream::{ClipLayout, CpuSink, PoolLayout, Streamer, StreamerConfig};

fn block(lo: DVec3, size: f64, material: u16) -> Edit {
    Edit {
        shape: Shape::Box {
            min: lo,
            max: lo + DVec3::splat(size),
        },
        mode: if material == 0 { EditMode::Carve } else { EditMode::Fill },
        material,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |i: usize, d: usize| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (earlier, per_click) = (num(1, 500), num(2, 1));
    let mut s = Session::new(SessionConfig::default());
    s.project_open(&args[0]).expect("open the project");
    let (_, source, edits) = s.world_source().expect("a world");
    let eye = source.spawn_point() + DVec3::Y * 1.6;
    let ground = |x: f64, z: f64| source.ground_height(x, z);
    for i in 0..earlier {
        let a = i as f64 * 2.399;
        let r = 3.0 + (i % 40) as f64;
        let (x, z) = (eye.x + a.cos() * r, eye.z + a.sin() * r);
        edits.push(block(DVec3::new(x, ground(x, z), z), 0.75, (i % 3) as u16));
    }
    println!("{} edits in the world", edits.len());
    for level in 0..7i8 {
        let c = (eye / chunk_size(level)).floor().as_ivec3();
        let t = Instant::now();
        for _ in 0..3 {
            std::hint::black_box(source.generate(level, ChunkCoord(c.to_array())));
        }
        println!("level {level}: {:.1} ms per chunk", t.elapsed().as_secs_f64() * 1e3 / 3.0);
    }
    let set = Settings::preset(Preset::M1);
    let layout = ClipLayout::new(set.levels, set.level_box_chunks, set.clip_table_chunks);
    let pools = PoolLayout::from_settings(&set, 1.0);
    let mut sink = CpuSink::new(&pools, layout.levels, layout.table as u32);
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    let cfg = StreamerConfig {
        layout,
        pools,
        workers: set.resolved_workers(cores),
        upload_budget_bytes: set.upload_budget_bytes_per_frame,
        backlog_bytes: set.payload_backlog_bytes,
    };
    let mut st = Streamer::new(cfg, Arc::clone(&source));
    let cam = WorldPos::from_metres(eye);
    let step = Duration::from_micros(16_667);
    let t = Instant::now();
    while st.stats().generated_total == 0 || !st.idle() {
        st.update(cam, Vec3::ZERO, Vec3::X, 1.0 / 60.0, &mut sink);
        std::thread::sleep(Duration::from_millis(2));
        if t.elapsed().as_secs() > 60 {
            println!("not settled: {:?}", st.stats());
            break;
        }
    }
    println!("settled in {:.1} s, pools {:?}", t.elapsed().as_secs_f64(), st.stats().pools);
    let mut waiting: Vec<(Instant, DVec3, DVec3)> = Vec::new();
    let mut ms: Vec<f64> = Vec::new();
    let mut worst_frame = 0.0f64;
    for frame in 0..900 {
        let start = Instant::now();
        if frame % 15 == 0 && frame < 600 {
            let k = frame / 15;
            let (x, z) = (eye.x + 2.0 + (k % 6) as f64 * 0.75, eye.z - 3.0 + (k / 6) as f64 * 0.75);
            let lo = DVec3::new(x, ground(x, z), z);
            let hi = lo + DVec3::splat(0.75);
            for j in 0..per_click {
                edits.push(block(lo + DVec3::Y * (j % 4) as f64 * 0.1, 0.4, 3));
                st.invalidate(lo - DVec3::splat(0.5), hi + DVec3::splat(0.5), &mut sink);
            }
            waiting.push((start, lo, hi));
        }
        st.update(cam, Vec3::ZERO, Vec3::X, 1.0 / 60.0, &mut sink);
        worst_frame = worst_frame.max(start.elapsed().as_secs_f64() * 1e3);
        waiting.retain(|(at, lo, hi)| {
            let done = st.box_current(0, *lo, *hi);
            if done {
                ms.push(at.elapsed().as_secs_f64() * 1e3);
            }
            !done
        });
        std::thread::sleep(step.saturating_sub(start.elapsed()));
    }
    ms.sort_by(f64::total_cmp);
    let pick = |q: f64| ms.get(((ms.len() as f64 - 1.0) * q) as usize).copied().unwrap_or(f64::NAN);
    println!(
        "{} shown, {} never: median {:.0} ms, p95 {:.0} ms, worst {:.0} ms; worst main-thread frame {:.1} ms; pool-full events {}",
        ms.len(),
        waiting.len(),
        pick(0.5),
        pick(0.95),
        pick(1.0),
        worst_frame,
        st.stats().pool_full_events
    );
}
