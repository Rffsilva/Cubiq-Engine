//! `voxel cpuframes`: main-thread CPU time per frame while streaming, without
//! a window or a render. Measures `Engine::update`, `frame_input` and the
//! world flush (clip upload plus an empty submit), the parts of a frame that
//! run on the main thread and must not spike.
//!
//! Reports wall and thread-CPU time (wall includes preemption on a shared
//! machine), the streamer's own stages, upload KiB per frame and how long
//! full level-0 detail within 24 m takes to return after a teleport or a
//! scene switch. `CPUF_DBG=1` prints streaming state every 10 frames while
//! that is pending.

use std::time::{Duration, Instant};

use glam::{DVec3, Vec3};
use voxel_gen::Scene;
use voxel_render::GpuContext;

use crate::engine::{EditMode, Engine};
use crate::stats::Percentiles;
use crate::{Common, CpuFramesArgs};

#[derive(Default)]
struct Series {
    total: Vec<f64>,
    cpu: Vec<f64>,
    update: Vec<f64>,
    input: Vec<f64>,
    clip: Vec<f64>,
    submit: Vec<f64>,
    stages: [Vec<f64>; 4],
    upload_kib: Vec<f64>,
}

fn ms(a: Instant, b: Instant) -> f64 {
    (b - a).as_secs_f64() * 1e3
}

/// CPU time of the calling thread, ms: unlike wall time it does not count
/// time the thread was preempted (this machine is shared), so it shows the
/// work itself.
#[cfg(unix)]
fn thread_cpu_ms() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: valid pointer to a timespec; the clock id is supported on Linux and macOS.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as f64 * 1e3 + t.tv_nsec as f64 * 1e-6
}

#[cfg(not(unix))]
fn thread_cpu_ms() -> f64 {
    0.0
}

/// One frame's worth of main-thread work. Returns (update, input, clip
/// flush, submit) ms.
fn frame(eng: &mut Engine, dt: f64, t: f32) -> (f64, f64, f64, f64) {
    let t0 = Instant::now();
    eng.update(dt);
    let t1 = Instant::now();
    let input = eng.frame_input(t, false);
    std::hint::black_box(&input);
    let t2 = Instant::now();
    let r = &mut eng.renderer;
    r.world.flush(&r.ctx.queue);
    r.world.begin_frame();
    let t3 = Instant::now();
    r.ctx.queue.submit([]);
    let _ = r.ctx.device.poll(wgpu::PollType::Poll);
    let t4 = Instant::now();
    (ms(t0, t1), ms(t1, t2), ms(t2, t3), ms(t3, t4))
}

fn row(name: &str, v: &[f64]) -> String {
    let p = Percentiles::of(v);
    format!(
        "{name:<8} p50 {:6.2}  p95 {:6.2}  p99 {:6.2}  max {:7.2}",
        p.median, p.p95, p.p99, p.max
    )
}

pub fn run(common: &Common, args: &CpuFramesArgs) -> i32 {
    let instance = GpuContext::instance();
    let ctx = match pollster::block_on(GpuContext::new(&instance, None)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("cpuframes: {e}");
            return 2;
        }
    };
    let settings = common.settings();
    let workers = common.workers(&settings);
    let mut eng = Engine::new(
        ctx,
        settings,
        common.scene,
        common.pool_scale,
        crate::headless::FORMAT,
        (640, 400),
        workers,
    );
    let frame_s = 1.0 / 60.0;
    let pace = |used: Instant| {
        let left = Duration::from_secs_f64(frame_s).saturating_sub(used.elapsed());
        std::thread::sleep(left);
    };
    println!(
        "cpuframes: scene {:?}, preset box {} chunks, {} workers, {:.0} s per scenario",
        common.scene, eng.settings.level_box_chunks, workers, args.seconds
    );
    eng.settle(120.0);
    for i in 0..30 {
        frame(&mut eng, frame_s, i as f32 * 0.016);
    }
    let frames = (args.seconds * 60.0) as usize;
    for scenario in ["walk6", "walk20", "walk60", "teleport", "edit", "scene"] {
        if let Some(only) = &args.only
            && only != scenario
        {
            continue;
        }
        let mut s = Series::default();
        let mut near_ms: Vec<f64> = Vec::new();
        let speed = match scenario {
            "walk6" => 6.0,
            "walk20" => 20.0,
            "walk60" => 60.0,
            _ => 0.0,
        };
        let mut tp_at: Option<Instant> = None;
        for i in 0..frames {
            let begin = Instant::now();
            let cpu0 = thread_cpu_ms();
            let (forward, _, _) = voxel_render::renderer::camera_basis(eng.camera.yaw, eng.camera.pitch);
            let flat = Vec3::new(forward.x, 0.0, forward.z).normalize_or_zero();
            if speed > 0.0 {
                eng.camera.pos = eng.camera.pos.translate(flat * speed * frame_s as f32);
                eng.camera.yaw += 0.004;
            }
            match scenario {
                "teleport" if i % 240 == 120 => {
                    let m = eng.camera.pos.to_metres();
                    let k = (i / 240) as f64 + 1.0;
                    eng.teleport((m.x + 1500.0 * k, m.z - 900.0 * k));
                    tp_at = Some(Instant::now());
                }
                "edit" if i % 6 == 0 => {
                    let m = eng.camera.pos.to_metres();
                    let p = DVec3::new(m.x + 4.0, m.y - 1.0, m.z + 3.0);
                    eng.apply_edit(if i % 12 == 0 { EditMode::Carve } else { EditMode::Place }, p, Vec3::Y, None);
                }
                "scene" if i % 240 == 120 => {
                    let next = Scene::ALL[(i / 240 + 1) % Scene::ALL.len()];
                    eng.set_scene(next);
                    tp_at = Some(Instant::now());
                }
                _ => {}
            }
            let (u, f, c, w) = frame(&mut eng, frame_s, i as f32 * frame_s as f32);
            let total = ms(begin, Instant::now());
            s.cpu.push(thread_cpu_ms() - cpu0);
            s.update.push(u);
            s.input.push(f);
            s.clip.push(c);
            s.submit.push(w);
            let st = eng.streamer.stats();
            s.upload_kib.push(st.uploaded_bytes_frame as f64 / 1024.0);
            for (k, v) in [st.ms_boxes, st.ms_schedule, st.ms_upload, st.ms_stats].into_iter().enumerate() {
                s.stages[k].push(v as f64);
            }
            s.total.push(total);
            if let Some(t) = tp_at
                && eng.streamer.stats().level0_coverage_24m >= 1.0
            {
                near_ms.push(t.elapsed().as_secs_f64() * 1e3);
                tp_at = None;
            }
            if std::env::var_os("CPUF_DBG").is_some() && (tp_at.is_some() || i % 60 == 0) && i % 10 == 0 {
                let st = eng.streamer.stats();
                eprintln!(
                    "  frame {i}: near {:.2} queued {} waiting {} generated {} gen_ms_mean {:.1} per level {:?}",
                    st.level0_coverage_24m, st.queued, st.waiting_upload, st.generated_total, st.gen_ms_mean, st.queued_per_level
                );
            }
            pace(begin);
        }
        println!("\n[{scenario}]");
        println!("  {}  (wall)", row("total", &s.total));
        println!("  {}  (thread CPU)", row("cpu", &s.cpu));
        println!("  {}", row("update", &s.update));
        println!("  {}", row("input", &s.input));
        println!("  {}", row("clip", &s.clip));
        println!("  {}  (lavapipe here: runs the copies)", row("submit", &s.submit));
        for (k, n) in ["boxes", "schedule", "upload", "stats"].iter().enumerate() {
            println!("    stream {}", row(n, &s.stages[k]));
        }
        if !near_ms.is_empty() {
            let p = Percentiles::of(&near_ms);
            println!(
                "  near detail complete after teleport/switch: median {:.0} ms, max {:.0} ms ({} events)",
                p.median,
                p.max,
                near_ms.len()
            );
        }
        let up = Percentiles::of(&s.upload_kib);
        println!("  upload KiB/frame: p50 {:.0}  p95 {:.0}  max {:.0}", up.median, up.p95, up.max);
        let st = eng.streamer.stats();
        println!(
            "  queued {} waiting_upload {} uploaded_total {} MiB",
            st.queued,
            st.waiting_upload,
            st.uploaded_bytes_total >> 20
        );
    }
    0
}
