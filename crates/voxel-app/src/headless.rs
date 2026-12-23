//! Runs without a window: self test, screenshots and the headless bench.

use std::path::Path;
use std::time::Instant;

use glam::{DVec3, Vec3};
use voxel_gen::Scene;
use voxel_render::calibration::{CalibResult, CalibUniform, CalibrationPass, read_buffer_u32};
use voxel_render::renderer::{camera_basis, pixel_dir, pixel_noise, scaled_basis_rolled};
use voxel_render::volume::CalibVolume;
use voxel_render::{GpuContext, Toggles};
use voxel_stream::CpuSink;
use voxel_trace_cpu::calibration as cpu;
use voxel_trace_cpu::trace::{RayParams, World};

use crate::bench::BenchRunner;
use crate::engine::{EditMode, Engine};
use crate::machine::{self, MachineInfo};
use crate::results::{BenchResults, DisplayInfo, FrameStats, now_utc};
use crate::{BenchArgs, Common};

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn context() -> Result<GpuContext, String> {
    let instance = GpuContext::instance();
    pollster::block_on(GpuContext::new(&instance, None))
}

fn to_gpu(p: &cpu::CalibParams) -> CalibUniform {
    CalibUniform::new(p.origin, p.forward, p.right, p.up, p.width, p.height, p.steps, p.mode, p.n)
}

pub fn calib_base(n: i32, w: u32, h: u32, mode: u32) -> CalibUniform {
    to_gpu(&cpu::default_camera(n, w, h, 64, mode))
}

pub fn save_png(path: &Path, size: (u32, u32), rgba: &[u8]) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size.0, size.1);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(std::io::Error::other)?;
    w.write_image_data(rgba).map_err(std::io::Error::other)?;
    Ok(())
}

/// Calibration: both ray modes at the calibration resolution. The volume
/// exists only for the measurement.
pub fn run_calibration(ctx: &GpuContext, n: i32, args: &BenchArgs) -> Vec<CalibResult> {
    if args.no_calibration {
        return Vec::new();
    }
    let volume = CalibVolume::new(&ctx.device, &ctx.queue, n);
    let (w, h) = (args.calib_width, args.calib_height);
    let pass = CalibrationPass::new(ctx, &volume, w as u64 * h as u64);
    let steps = [64, 128, 256, 384];
    [0u32, 1]
        .iter()
        .map(|&mode| {
            let r = pass.measure(ctx, calib_base(volume.n, w, h, mode), &steps, args.repeats);
            println!("calibration {:<10} {:.2} M steps/ms", r.mode, r.million_steps_per_ms);
            r
        })
        .collect()
}

/// Calibration for `cubiq speed`: million steps per ms at 1280x800, for
/// coherent and incoherent rays.
pub fn run_calibration_quick(ctx: &GpuContext, n: i32) -> [f64; 2] {
    let volume = CalibVolume::new(&ctx.device, &ctx.queue, n);
    let pass = CalibrationPass::new(ctx, &volume, 1280 * 800);
    [0, 1].map(|mode| {
        pass.measure(ctx, calib_base(volume.n, 1280, 800, mode), &[64, 128, 256, 384], 12)
            .million_steps_per_ms
    })
}

/// Stream until idle, mirroring every write into `mirror`.
fn settle_mirrored(eng: &mut Engine, mirror: &mut CpuSink, max_s: f64) -> bool {
    let start = Instant::now();
    loop {
        eng.update_with(1.0 / 60.0, Some(mirror));
        eng.renderer.world.flush(&eng.renderer.ctx.queue);
        eng.renderer.world.begin_frame();
        if eng.streamer.idle() {
            return true;
        }
        if start.elapsed().as_secs_f64() > max_s {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// Move the camera `fwd` metres along the view and `side` metres to the
/// right, and turn it by `dyaw` radians.
fn advance_camera(eng: &mut Engine, fwd: f32, side: f32, dyaw: f32) {
    let (f, r, _) = camera_basis(eng.camera.yaw, eng.camera.pitch);
    let p = eng.camera.pos.to_metres() + (f * fwd + r * side).as_dvec3();
    eng.camera.pos = voxel_core::WorldPos::from_metres(p);
    eng.camera.yaw += dyaw;
}

/// Moving-camera checks with `toggles.reuse` on: every frame streams
/// (mirrored into the CPU world), then the last frame's primary hits are
/// compared with the CPU tracer, with reuse on and again off at the same pose.
/// Reuse may legitimately miss sub-pixel features, so the moving checks
/// accept 99% agreement where the static ones need 99.5%.
fn moving_check(eng: &mut Engine, mirror: &mut CpuSink, view: &wgpu::TextureView, size: (u32, u32), exact: Toggles, label: &str) -> bool {
    const MOVING_MIN: f64 = 0.99;
    const STATIC_MIN: f64 = 0.995;
    let mut ok = true;
    let on = Toggles { reuse: true, ..exact };
    let off = Toggles { reuse: false, ..exact };
    // One streamed, rendered frame; returns the frame index it used.
    let step = |eng: &mut Engine, mirror: &mut CpuSink, toggles: Toggles| -> u32 {
        eng.toggles = toggles;
        eng.update_with(1.0 / 60.0, Some(mirror));
        let frame = eng.renderer.frame_index;
        let input = eng.frame_input(1.0 / 60.0, false);
        eng.renderer.render(view, size, &input);
        eng.renderer.wait();
        frame
    };
    let report = |eng: &mut Engine, mirror: &CpuSink, name: &str, frame: u32, toggles: Toggles, min: f64| -> bool {
        let c = compare_with_cpu(eng, mirror, size, frame, toggles);
        let rate = c.agree as f64 / c.total as f64;
        println!(
            "moving [{label}] {name}: {:.2}% of {} pixels agree ({} hits, need {:.1}%)",
            rate * 100.0,
            c.total,
            c.hits,
            min * 100.0
        );
        for w in &c.worst {
            println!("  {w}");
        }
        rate >= min && c.hits > c.total / 8
    };
    // Same pose, reuse on then off. Rewinding the frame index keeps the
    // pixel noise identical for the CPU comparison.
    let both = |eng: &mut Engine, mirror: &CpuSink, name: &str, frame: u32| -> bool {
        let a = report(eng, mirror, &format!("{name}, reuse on"), frame, on, MOVING_MIN);
        eng.renderer.frame_index = frame;
        eng.toggles = off;
        eng.reset_history = true;
        let input = eng.frame_input(1.0 / 60.0, false);
        eng.renderer.render(view, size, &input);
        eng.renderer.wait();
        let b = report(eng, mirror, &format!("{name}, reuse off"), frame, off, STATIC_MIN);
        a && b
    };

    // Walking: ~12 m/s forward with a little strafe, 0.75 degree yaw a frame.
    eng.reset_history = true;
    step(eng, mirror, on);
    let mut frame = 0;
    for i in 0..8 {
        advance_camera(eng, 0.2, if i % 2 == 0 { 0.1 } else { -0.1 }, 0.75f32.to_radians());
        frame = step(eng, mirror, on);
    }
    ok &= both(eng, mirror, "8 frames walking", frame);

    // An edit right before a frame, then keep walking while the rebuilt
    // chunks stream in.
    {
        let (f, _, _) = camera_basis(eng.camera.yaw, eng.camera.pitch);
        let centre = (size.1 / 2 * size.0 + size.0 / 2) as usize;
        let d = eng.renderer.read_depth()[centre];
        let point = eng.camera.pos.to_metres() + (f * d.min(30.0)).as_dvec3();
        eng.apply_edit(EditMode::Carve, point, -f, None);
        for i in 0..60 {
            advance_camera(eng, 0.1, 0.0, 0.5f32.to_radians());
            frame = step(eng, mirror, on);
            if i >= 3 && eng.streamer.idle() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        ok &= both(eng, mirror, "edit + streaming", frame);
    }

    // Jump of 30 m with whatever streamed so far, then walk on.
    advance_camera(eng, 30.0, 0.0, 0.0);
    frame = step(eng, mirror, on);
    ok &= both(eng, mirror, "30 m jump", frame);
    for _ in 0..8 {
        advance_camera(eng, 0.2, 0.0, 0.75f32.to_radians());
        frame = step(eng, mirror, on);
    }
    ok &= both(eng, mirror, "walking after the jump", frame);
    ok
}

struct Compare {
    agree: usize,
    total: usize,
    hits: usize,
    worst: Vec<String>,
}

/// GPU primary hits against the CPU reference tracer, pixel by pixel.
fn compare_with_cpu(eng: &mut Engine, mirror: &CpuSink, size: (u32, u32), frame: u32, toggles: Toggles) -> Compare {
    let input = eng.frame_input(0.0, false);
    let depth = eng.renderer.read_depth();
    let ids = eng.renderer.read_ids();
    let basis = scaled_basis_rolled(input.yaw, input.pitch, input.roll, input.hfov, size);
    let pixel_angle = 2.0 * (input.hfov * 0.5).tan() / size.0 as f32;
    let layout = eng.renderer.world.layout.clone();
    let world = World {
        sink: mirror,
        pools: &layout,
        levels: &input.levels,
        table: eng.renderer.world.table as i32,
    };
    let mut c = Compare {
        agree: 0,
        total: 0,
        hits: 0,
        worst: Vec::new(),
    };
    for y in 0..size.1 {
        for x in 0..size.0 {
            let d = pixel_dir(basis, (x as f32 + 0.5, y as f32 + 0.5), size);
            let p = RayParams {
                cone0: 0.0,
                cone_slope: pixel_angle,
                noise: pixel_noise(x, y, frame),
                max_steps: input.max_steps,
                crossfade: toggles.crossfade,
                cone_lod: toggles.cone_lod,
                beam: false,
                bias: 0.0,
            };
            let h = world.trace(Vec3::ZERO, d, 0.0, 1.0e9, 0, &p);
            let i = (y * size.0 + x) as usize;
            let gt = depth[i];
            let gpu_hit = (ids[i] & 7) < 6;
            let ok = match (h.hit, gpu_hit) {
                (true, true) => {
                    let tol = 0.002 * h.t + 2.0 * voxel_core::coords::voxel_size(h.level as i8) as f32;
                    (gt - h.t).abs() <= tol && (ids[i] & 7) == h.face
                }
                (false, false) => true,
                _ => false,
            };
            c.total += 1;
            c.hits += h.hit as usize;
            if ok {
                c.agree += 1;
            } else if c.worst.len() < 5 {
                c.worst.push(format!(
                    "pixel {x},{y}: cpu hit={} t={:.3} level={} face={}; gpu hit={} t={:.3} level={} face={}",
                    h.hit,
                    h.t,
                    h.level,
                    h.face,
                    gpu_hit,
                    gt,
                    (ids[i] >> 3) & 7,
                    ids[i] & 7
                ));
            }
        }
    }
    c
}

pub fn selftest(common: &Common, image: Option<&Path>) -> i32 {
    let ctx = match context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("selftest: {e}");
            return 2;
        }
    };
    let summary = ctx.summary();
    println!(
        "selftest on {} ({}), timestamps: {}",
        summary.name, summary.backend, summary.timestamp_queries
    );
    let mut ok = true;

    // 1. Calibration volume and kernel (P0 checks).
    {
        let n = 128;
        let volume = CalibVolume::new(&ctx.device, &ctx.queue, n);
        let words = (n as u64).pow(3) / 32;
        let gpu_volume = read_buffer_u32(&ctx, &volume.buffer, words);
        let cpu_volume = cpu::build_volume(n);
        let mismatched = gpu_volume.iter().zip(&cpu_volume).filter(|(a, b)| a != b).count();
        println!("calibration volume: {} of {} words differ", mismatched, words);
        ok &= mismatched == 0;
        let pass = CalibrationPass::new(&ctx, &volume, 64 * 48);
        for mode in [0u32, 1] {
            let p = cpu::default_camera(n, 64, 48, 300, mode);
            pass.dispatch_once(&ctx, &to_gpu(&p));
            let gpu = pass.read_checksums(&ctx, 64 * 48);
            let reference = cpu::checksums(&cpu_volume, &p);
            let same = gpu.iter().zip(&reference).filter(|(a, b)| a == b).count();
            let rate = same as f64 / reference.len() as f64;
            println!("calibration mode {mode}: {:.2}% of pixels match the CPU reference", rate * 100.0);
            ok &= rate >= 0.99;
        }
    }

    // 2. World: stream a scene with a CPU mirror, render, compare every
    //    pixel with the reference tracer.
    let mut settings = common.settings();
    settings.levels = 4;
    let size = (240u32, 150u32);
    let workers = common.workers(&settings);
    let mut eng = Engine::new(ctx, settings, Scene::Terrain, common.pool_scale.min(0.25), FORMAT, size, workers);
    let mut mirror = CpuSink::new(&eng.renderer.world.layout, eng.renderer.world.levels, eng.renderer.world.table);
    let t0 = Instant::now();
    let settled = settle_mirrored(&mut eng, &mut mirror, 240.0);
    println!(
        "world: streamed {} chunks in {:.1} s{}",
        eng.streamer.stats().uploaded_chunks_total,
        t0.elapsed().as_secs_f64(),
        if settled { "" } else { " (timed out)" }
    );
    ok &= settled;
    eng.renderer.fixed_scale = Some(1.0);
    eng.camera.yaw = 0.6;
    eng.camera.pitch = -0.25;
    let exact = Toggles {
        beam: false,
        temporal: false,
        jitter: false,
        ..Toggles::default()
    };
    let target = eng.renderer.offscreen_target(size);
    let view = target.create_view(&Default::default());
    for (label, toggles) in [
        (
            "plain",
            Toggles {
                crossfade: false,
                cone_lod: false,
                ..exact
            },
        ),
        ("crossfade + cone LOD", exact),
    ] {
        eng.toggles = toggles;
        let frame = eng.renderer.frame_index;
        let input = eng.frame_input(0.0, false);
        eng.renderer.render(&view, size, &input);
        eng.renderer.wait();
        let c = compare_with_cpu(&mut eng, &mirror, size, frame, toggles);
        let rate = c.agree as f64 / c.total as f64;
        println!(
            "trace vs CPU reference ({label}): {:.2}% of {} pixels agree ({} hits)",
            rate * 100.0,
            c.total,
            c.hits
        );
        for w in &c.worst {
            println!("  {w}");
        }
        ok &= rate >= 0.995 && c.hits > c.total / 4;
    }

    // 2b. Moving camera with reuse (last frame's depth) on.
    {
        let saved = (eng.camera.pos, eng.camera.yaw, eng.camera.pitch);
        eng.camera.pitch = -0.05;
        ok &= moving_check(&mut eng, &mut mirror, &view, size, exact, "terrain");
        let settled = settle_mirrored(&mut eng, &mut mirror, 240.0);
        ok &= settled;
        eng.camera.pos = saved.0;
        eng.camera.yaw = saved.1;
        eng.camera.pitch = saved.2;
        ok &= settle_mirrored(&mut eng, &mut mirror, 240.0);
    }

    // 3. Beam prepass must not change what rays hit.
    {
        eng.toggles = exact;
        let frame = eng.renderer.frame_index;
        let input = eng.frame_input(0.0, false);
        eng.renderer.render(&view, size, &input);
        eng.renderer.wait();
        let off = eng.renderer.read_depth();
        let steps_off: u64 = eng.renderer.read_steps().iter().map(|&s| s as u64).sum();
        eng.renderer.frame_index = frame;
        eng.toggles = Toggles { beam: true, ..exact };
        let input = eng.frame_input(0.0, false);
        eng.renderer.render(&view, size, &input);
        eng.renderer.wait();
        let on = eng.renderer.read_depth();
        let steps_on: u64 = eng.renderer.read_steps().iter().map(|&s| s as u64).sum();
        let differ = off
            .iter()
            .zip(&on)
            .filter(|(a, b)| (**a - **b).abs() > 0.01 * a.min(**b) + 0.05)
            .count();
        let rate = differ as f64 / off.len() as f64;
        println!(
            "beam prepass: {:.3}% of pixels change; primary steps {} -> {} ({:.0}%)",
            rate * 100.0,
            steps_off,
            steps_on,
            steps_on as f64 / steps_off.max(1) as f64 * 100.0
        );
        ok &= rate <= 0.005;
    }

    // 4. Editing: pick the centre pixel, carve, and see the surface move.
    {
        eng.toggles = exact;
        eng.camera.pitch = -0.5;
        let input = eng.frame_input(0.0, false);
        eng.renderer.render(&view, size, &input);
        eng.renderer.wait();
        let centre = (size.1 / 2 * size.0 + size.0 / 2) as usize;
        let before = eng.renderer.read_depth()[centre];
        eng.request_edit(EditMode::Carve);
        let input = eng.frame_input(0.0, false);
        eng.renderer.render(&view, size, &input);
        eng.renderer.wait();
        let mut edited = false;
        for _ in 0..200 {
            eng.update_with(1.0 / 60.0, Some(&mut mirror));
            if eng.edits_applied > 0 && eng.streamer.idle() {
                edited = true;
                break;
            }
            eng.renderer.wait();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let edited = edited && settle_mirrored(&mut eng, &mut mirror, 60.0);
        let input = eng.frame_input(0.0, false);
        eng.renderer.render(&view, size, &input);
        eng.renderer.wait();
        let after = eng.renderer.read_depth()[centre];
        println!(
            "edit: carve of radius {} m at the centre pixel: distance {:.2} -> {:.2} m",
            eng.edit_radius, before, after
        );
        ok &= edited && after > before + 0.3;
        let frame = eng.renderer.frame_index - 1;
        let c = compare_with_cpu(&mut eng, &mirror, size, frame, exact);
        let rate = c.agree as f64 / c.total as f64;
        println!("trace vs CPU reference after the edit: {:.2}% agree", rate * 100.0);
        ok &= rate >= 0.995;
    }

    // 5. Full frames render something sensible, timers report.
    eng.toggles = Toggles::default();
    eng.camera.pitch = -0.12;
    let mut img = Vec::new();
    for i in 0..12 {
        let input = eng.frame_input(i as f32 / 60.0, false);
        img = eng.renderer.render_to_image(size, &input);
        eng.renderer.poll();
    }
    let distinct: std::collections::HashSet<[u8; 4]> = img.as_chunks::<4>().0.iter().copied().collect();
    println!("shaded image: {} distinct colours", distinct.len());
    ok &= distinct.len() > 200;
    if let Some(path) = image {
        match save_png(path, size, &img) {
            Ok(()) => println!("saved {}", path.display()),
            Err(e) => println!("could not save {}: {e}", path.display()),
        }
    }
    if eng.renderer.ctx.timestamps {
        let l = eng.renderer.timers.latest();
        println!(
            "timers: {}",
            l.iter()
                .map(|p| format!("{} {:.3} ms", p.name, p.ms))
                .collect::<Vec<_>>()
                .join(", ")
        );
        ok &= !l.is_empty();
    }

    // 5b. Shadow reuse must not take texels from a frame without shadows
    //     (they all say lit).
    {
        let base = Toggles {
            shadow_reuse: true,
            ..Toggles::default()
        };
        let mut reused = [0usize; 2];
        for (k, first) in [true, false].into_iter().enumerate() {
            eng.reset_history = true;
            for shadows in [first, true] {
                eng.toggles = Toggles { shadows, ..base };
                let input = eng.frame_input(0.0, false);
                eng.renderer.render(&view, size, &input);
                eng.renderer.wait();
            }
            reused[k] = eng.renderer.read_shadow().iter().filter(|s| s[0] >= 2.0).count();
        }
        println!(
            "shadow reuse: {} texels reused after a frame with shadows, {} after one without (need > 0 and 0)",
            reused[0], reused[1]
        );
        ok &= reused[0] > 0 && reused[1] == 0;
    }

    // 6. Depth reuse on the city (flat floors crossed by box-hint steps)
    //    while the internal resolution changes every frame (dynamic
    //    resolution renders into a sub-rect).
    {
        eng.set_scene(Scene::City);
        mirror = CpuSink::new(&eng.renderer.world.layout, eng.renderer.world.levels, eng.renderer.world.table);
        ok &= settle_mirrored(&mut eng, &mut mirror, 240.0);
        eng.camera.yaw = 0.6;
        eng.camera.pitch = -0.15;
        eng.reset_history = true;
        let mut worst = 1.0f64;
        let mut reused = 0;
        for (i, scale) in [1.0f32, 0.75, 0.9, 0.6, 1.0, 0.85, 1.0, 1.0].into_iter().enumerate() {
            eng.renderer.fixed_scale = Some(scale);
            advance_camera(&mut eng, 0.3, if i % 2 == 0 { 0.1 } else { -0.1 }, 1.5f32.to_radians());
            eng.toggles = Toggles { reuse: true, ..exact };
            eng.update_with(1.0 / 60.0, Some(&mut mirror));
            let frame = eng.renderer.frame_index;
            let input = eng.frame_input(1.0 / 60.0, false);
            eng.renderer.render(&view, size, &input);
            eng.renderer.wait();
            reused += eng.renderer.reuse_active as u32;
            let rs = eng.renderer.render_size;
            let toggles = eng.toggles;
            let c = compare_with_cpu(&mut eng, &mirror, rs, frame, toggles);
            let rate = c.agree as f64 / c.total as f64;
            if rate < worst {
                worst = rate;
                for w in &c.worst {
                    println!("  frame {i} {rs:?}: {w}");
                }
            }
        }
        println!(
            "city walk, reuse on, changing resolution: worst frame {:.2}% agree ({reused} of 8 frames reused)",
            worst * 100.0
        );
        ok &= worst >= 0.99 && (reused >= 6 || !voxel_render::shaders::world_const_bool("OPT_REUSE_TILES"));
    }

    println!("selftest: {}", if ok { "PASS" } else { "FAIL" });
    if ok { 0 } else { 1 }
}

/// Lighting JSON (as lighting_set takes it) or "stylised", to renderer
/// light.
fn parse_lighting(s: &str) -> Result<voxel_api::lighting::LightParams, String> {
    use voxel_api::lighting::Lighting;
    let l: Lighting = if s.trim() == "stylised" {
        Lighting::default().stylised()
    } else {
        serde_json::from_str(s).map_err(|e| e.to_string())?
    };
    l.params().map_err(|e| e.to_string())
}

/// `size`: output width, height and a fixed upscale factor (0 = dynamic).
pub fn screenshot(
    common: &Common,
    path: &Path,
    (width, height, upscale): (u32, u32, f32),
    view: u32,
    frames: u32,
    (yaw, pitch): (f32, f32),
    (at, lighting): (Option<Vec<f64>>, Option<&str>),
) -> i32 {
    let light = match lighting.map(parse_lighting).transpose() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("screenshot: --lighting: {e}");
            return 1;
        }
    };
    let ctx = match context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("screenshot: {e}");
            return 2;
        }
    };
    let settings = common.settings();
    let workers = common.workers(&settings);
    let size = (width, height);
    let mut eng = Engine::new(ctx, settings, common.scene, common.pool_scale, FORMAT, size, workers);
    if upscale >= 1.0 {
        eng.renderer.fixed_scale = Some(1.0 / upscale);
    }
    if let Some(a) = at.filter(|a| a.len() == 3) {
        eng.camera.pos = voxel_core::WorldPos::from_metres(DVec3::new(a[0], a[1], a[2]));
    }
    eng.camera.yaw = yaw.to_radians();
    eng.camera.pitch = pitch.to_radians();
    eng.debug_view = view;
    if let Some(p) = &light {
        eng.set_light(p);
    }
    let t = eng.settle(300.0);
    let cam = eng.camera.pos.to_metres();
    println!(
        "{} at {:.0},{:.0},{:.0}: streamed {} chunks in {}",
        common.scene,
        cam.x,
        cam.y,
        cam.z,
        eng.streamer.stats().uploaded_chunks_total,
        t.map(|t| format!("{t:.1} s")).unwrap_or("300 s (timed out)".into())
    );
    let mut img = Vec::new();
    for i in 0..frames.max(1) {
        let input = eng.frame_input(i as f32 / 60.0, false);
        img = eng.renderer.render_to_image(size, &input);
        eng.renderer.poll();
    }
    let timings = eng.renderer.timers.latest();
    if !timings.is_empty() {
        let total: f64 = timings.iter().map(|p| p.ms).sum();
        println!(
            "gpu: {} | total {total:.2} ms",
            timings
                .iter()
                .map(|p| format!("{} {:.2}", p.name, p.ms))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let steps: u64 = eng.renderer.read_steps().iter().map(|&s| (s & 0xffff) as u64).sum();
    let px = (eng.renderer.render_size.0 * eng.renderer.render_size.1) as f64;
    println!("primary steps: {:.1} per pixel", steps as f64 / px);
    if let Some(s) = &eng.renderer.strands {
        let n = s.read_counts(&eng.renderer.ctx);
        println!(
            "strands: {} on {} voxels in {} bricks, density {:.2}",
            n.strands, n.tufts, n.bricks, n.scale
        );
    }
    match save_png(path, size, &img) {
        Ok(()) => {
            let i = eng.renderer.internal_size();
            println!("saved {} ({}x{}, internal {}x{})", path.display(), size.0, size.1, i.0, i.1);
            0
        }
        Err(e) => {
            eprintln!("could not save {}: {e}", path.display());
            1
        }
    }
}

pub fn bench(common: &Common, args: &BenchArgs) -> i32 {
    let ctx = match context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("bench: {e}");
            return 2;
        }
    };
    let adapter = ctx.summary();
    let settings = common.settings();
    let size = (args.width, args.height);
    println!("bench (headless) on {} ({})", adapter.name, adapter.backend);
    let calibration = run_calibration(&ctx, common.volume, args);
    let workers = common.workers(&settings);
    let first = args.plan().scenes.first().copied().unwrap_or(common.scene);
    let mut eng = Engine::new(ctx, settings.clone(), first, common.pool_scale, FORMAT, size, workers);
    if !settings.dynamic_res {
        eng.renderer.fixed_scale = Some(eng.renderer.scale);
    }
    let target = eng.renderer.offscreen_target(size);
    let view = target.create_view(&Default::default());
    let mut runner = BenchRunner::new(args.plan());
    let dt = 1.0 / 60.0;
    let mut last = Instant::now();
    let start = Instant::now();
    let mut mem_peak: Option<f64> = None;
    while !runner.finished {
        runner.before_frame(&mut eng, dt);
        if runner.finished {
            break;
        }
        eng.update(dt);
        let input = eng.frame_input(start.elapsed().as_secs_f32(), false);
        let t_gpu = Instant::now();
        eng.renderer.render(&view, size, &input);
        let mut got = eng.renderer.wait();
        let wall = [voxel_render::PassTiming {
            name: "frame (wall clock)",
            ms: t_gpu.elapsed().as_secs_f64() * 1e3,
        }];
        let now = Instant::now();
        let cpu_ms = (now - last).as_secs_f64() * 1e3;
        last = now;
        let mut latest = eng.renderer.timers.latest().to_vec();
        if !eng.renderer.ctx.timestamps {
            latest = wall.to_vec();
            got = true;
        }
        if got {
            eng.renderer.update_scale(latest.iter().map(|p| p.ms).sum());
        }
        runner.after_frame(&eng, cpu_ms, got.then_some(&latest[..]), || {
            let m = machine::footprint_mb();
            if let Some(v) = m {
                mem_peak = Some(mem_peak.map_or(v, |p: f64| p.max(v)));
            }
            m
        });
    }
    let internal = eng.renderer.internal_size();
    let mut results = BenchResults {
        schema: 2,
        phase: "P1-P7",
        created_utc: now_utc(),
        commit: crate::results::COMMIT,
        release_build: !cfg!(debug_assertions),
        machine: MachineInfo::gather(),
        adapter,
        settings,
        display: DisplayInfo {
            output: [size.0, size.1],
            internal: [internal.0, internal.1],
            scale_factor: 1.0,
            refresh_hz: None,
            vsync: false,
            fullscreen: false,
            headless: true,
        },
        volume_voxels: common.volume,
        calibration,
        frames: FrameStats::default(),
        plan: Some(runner.plan.clone()),
        scenes: std::mem::take(&mut runner.results),
        gpu_pools_mb: eng.renderer.world.bytes() as f64 / 1e6,
        pool_scale: eng.renderer.world.scale,
        memory_mb_samples: Vec::new(),
        memory_peak_mb: mem_peak,
        estimates: None,
        checks: Vec::new(),
        notes: vec!["Headless run: frames are unpaced, camera moves 1/60 s per frame, frame pacing is not measured.".into()],
    };
    finish(&mut results, &args.out)
}

/// Estimates, checks, file, summary. Exit code 0 unless writing failed.
pub fn finish(results: &mut BenchResults, out: &Path) -> i32 {
    if cfg!(debug_assertions) {
        results
            .notes
            .push("Debug build: numbers are not representative. Use --release.".into());
    }
    results.aggregate();
    results.compute_estimates();
    results.compute_checks();
    results.print_summary();
    match results.write(out) {
        Ok(p) => {
            println!("\nresults: {}", p.display());
            0
        }
        Err(e) => {
            eprintln!("could not write results to {}: {e}", out.display());
            1
        }
    }
}

/// One `profile` variant: a name, how it changes the default toggles, and
/// a primary-ray step cap (0 = the preset's).
type Variant = (&'static str, fn(&mut Toggles), u32);
/// Per variant: name, per-pass GPU samples, mean primary steps per pixel.
/// Last field: SIMD efficiency (mean steps / per-8x4-group max steps).
type ProfileRow = (&'static str, Vec<(&'static str, Vec<f64>)>, f64, f64);

const PROFILE_VARIANTS: [Variant; 14] = [
    ("default", |_| {}, 0),
    ("no-textures", |t| t.textures = false, 0),
    ("no-round", |t| t.round = false, 0),
    (
        "flat",
        |t| {
            t.textures = false;
            t.round = false;
        },
        0,
    ),
    ("no-strands", |t| t.strands = false, 0),
    ("no-gi", |t| t.gi = false, 0),
    ("shadow-reuse", |t| t.shadow_reuse = true, 0),
    ("no-ao", |t| t.ao = false, 0),
    ("no-beam", |t| t.beam = false, 0),
    ("no-shadows", |t| t.shadows = false, 0),
    ("no-crossfade", |t| t.crossfade = false, 0),
    ("reuse", |t| t.reuse = true, 0),
    // Fixed per-pixel cost: setup, level loop, stores (rays stop at once).
    ("steps-1", |t| t.shadows = false, 1),
    ("steps-16", |t| t.shadows = false, 16),
];

/// Headless GPU profile: per scene, several fixed views, every variant;
/// prints the median per-pass GPU time and primary steps per pixel. Quick
/// (no window, no vsync), so it can run while the machine is otherwise idle.
pub fn profile(
    common: &Common,
    scenes: &[Scene],
    size: (u32, u32),
    (frames, views): (u32, u32),
    upscale: f32,
    move_speed: f32,
    lighting: Option<&str>,
) -> i32 {
    let light = match lighting.map(parse_lighting).transpose() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("profile: --lighting: {e}");
            return 1;
        }
    };
    let ctx = match context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("profile: {e}");
            return 2;
        }
    };
    let adapter = ctx.summary();
    let move_speed = move_speed.max(0.0);
    let mode = if move_speed > 0.0 {
        format!("camera moving {move_speed} m/s forward, yaw 6 deg/s")
    } else {
        "static camera".to_string()
    };
    println!(
        "profile on {} ({}), preset {:?}, internal {}x{} upscaled x{upscale}, {} views x {} frames, {mode}",
        adapter.name, adapter.backend, common.preset, size.0, size.1, views, frames
    );
    let upscale = upscale.max(1.0);
    let size = ((size.0 as f32 * upscale).round() as u32, (size.1 as f32 * upscale).round() as u32);
    let settings = common.settings();
    let workers = common.workers(&settings);
    let first = scenes.first().copied().unwrap_or(common.scene);
    let mut eng = Engine::new(ctx, settings, first, common.pool_scale, FORMAT, size, workers);
    eng.renderer.fixed_scale = Some(1.0 / upscale);
    if let Some(p) = &light {
        eng.set_light(p);
    }
    let target = eng.renderer.offscreen_target(size);
    let view = target.create_view(&Default::default());
    let mut ok = true;
    for (si, &scene) in scenes.iter().enumerate() {
        if si > 0 {
            eng.set_scene(scene);
        }
        let spawn = eng.camera.pos;
        let mut rows: Vec<ProfileRow> = Vec::new();
        let mut names: Vec<&'static str> = Vec::new();
        let preset_steps = eng.settings.max_ray_steps;
        for (name, apply, cap) in PROFILE_VARIANTS {
            eng.settings.max_ray_steps = if cap > 0 { cap } else { preset_steps };
            let mut per_pass: Vec<(&'static str, Vec<f64>)> = Vec::new();
            let mut steps_total = 0.0;
            let mut simd_total = 0.0;
            for v in 0..views.max(1) {
                eng.camera.pos = spawn;
                eng.camera.yaw = std::f32::consts::TAU * v as f32 / views.max(1) as f32;
                eng.camera.pitch = if v % 2 == 0 { -0.14 } else { 0.05 };
                if eng.settle(300.0).is_none() {
                    ok = false;
                }
                let mut toggles = Toggles::default();
                apply(&mut toggles);
                eng.toggles = toggles;
                eng.reset_history = true;
                for f in 0..frames.max(4) {
                    if move_speed > 0.0 && f > 0 {
                        // Same path for every variant; streaming keeps up as in play.
                        advance_camera(&mut eng, move_speed / 60.0, 0.0, 6.0f32.to_radians() / 60.0);
                        eng.update(1.0 / 60.0);
                    }
                    let input = eng.frame_input(f as f32 / 60.0, false);
                    eng.renderer.render(&view, size, &input);
                    if eng.renderer.wait() && f >= 2 {
                        for p in eng.renderer.timers.latest() {
                            if !names.contains(&p.name) {
                                names.push(p.name);
                            }
                            match per_pass.iter_mut().find(|(n, _)| *n == p.name) {
                                Some((_, v)) => v.push(p.ms),
                                None => per_pass.push((p.name, vec![p.ms])),
                            }
                        }
                    }
                }
                let st = eng.renderer.read_steps();
                let steps: u64 = st.iter().map(|&s| (s & 0xffff) as u64).sum();
                let rs = eng.renderer.render_size;
                steps_total += steps as f64 / (rs.0 as f64 * rs.1 as f64);
                // SIMD-group view: a group of 32 lanes (8x4 pixels) runs as
                // long as its slowest ray.
                let (w, h) = (rs.0 as usize, rs.1 as usize);
                let mut group_max = 0u64;
                for gy in (0..h).step_by(4) {
                    for gx in (0..w).step_by(8) {
                        let mut m = 0u32;
                        for y in gy..(gy + 4).min(h) {
                            for x in gx..(gx + 8).min(w) {
                                m = m.max(st[y * w + x] & 0xffff);
                            }
                        }
                        group_max += m as u64 * 32;
                    }
                }
                simd_total += steps as f64 / group_max.max(1) as f64;
            }
            rows.push((name, per_pass, steps_total / views.max(1) as f64, simd_total / views.max(1) as f64));
        }
        eng.toggles = Toggles::default();
        eng.settings.max_ray_steps = preset_steps;
        eng.camera.pos = spawn;
        println!("\n== {scene} (median ms per pass) ==");
        println!(
            "{:<13} {} {:>8} {:>9} {:>6}",
            "variant",
            names.iter().map(|n| format!(" {n:>w$}", w = col_width(n))).collect::<String>(),
            "total",
            "steps/px",
            "simd"
        );
        for (name, per_pass, steps, simd) in &rows {
            let med: Vec<f64> = names
                .iter()
                .map(|n| {
                    let mut s = per_pass.iter().find(|(m, _)| m == n).map(|(_, v)| v.clone()).unwrap_or_default();
                    s.sort_by(f64::total_cmp);
                    s.get(s.len() / 2).copied().unwrap_or(0.0)
                })
                .collect();
            println!(
                "{:<13} {} {:>8.2} {:>9.1} {:>5.0}%",
                name,
                names
                    .iter()
                    .zip(&med)
                    .map(|(n, m)| format!(" {m:>w$.2}", w = col_width(n)))
                    .collect::<String>(),
                med.iter().sum::<f64>(),
                steps,
                simd * 100.0
            );
        }
    }
    if ok { 0 } else { 1 }
}

/// CPU reference walk statistics for the primary rays of one view: where
/// the steps go, by level and skip size. Diagnostics for optimisation.
pub fn stepstats(common: &Common, size: (u32, u32), (yaw, pitch): (f32, f32), rise: f64) -> i32 {
    let ctx = match context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("stepstats: {e}");
            return 2;
        }
    };
    let settings = common.settings();
    let workers = common.workers(&settings);
    let mut eng = Engine::new(ctx, settings, common.scene, common.pool_scale, FORMAT, size, workers);
    eng.camera.yaw = yaw.to_radians();
    eng.camera.pitch = pitch.to_radians();
    let at = eng.camera.pos.to_metres() + DVec3::new(0.0, rise, 0.0);
    eng.camera.pos = voxel_core::WorldPos::from_metres(at);
    let mut mirror = CpuSink::new(&eng.renderer.world.layout, eng.renderer.world.levels, eng.renderer.world.table);
    if !settle_mirrored(&mut eng, &mut mirror, 240.0) {
        eprintln!("stepstats: streaming did not settle");
        return 1;
    }
    let input = eng.frame_input(0.0, false);
    let basis = scaled_basis_rolled(input.yaw, input.pitch, input.roll, input.hfov, size);
    let pixel_angle = 2.0 * (input.hfov * 0.5).tan() / size.0 as f32;
    let layout = eng.renderer.world.layout.clone();
    let world = World {
        sink: &mirror,
        pools: &layout,
        levels: &input.levels,
        table: eng.renderer.world.table as i32,
    };
    voxel_trace_cpu::trace::STEP_STATS.with(|s| *s.borrow_mut() = [[0; 9]; 8]);
    let mut total = 0u64;
    let mut hit_levels = [0u64; 8];
    // Primary hits (t, face, level) for the shadow statistics below.
    let mut prim: Vec<(f32, u32, u32)> = Vec::with_capacity((size.0 * size.1) as usize);
    for y in 0..size.1 {
        for x in 0..size.0 {
            let d = pixel_dir(basis, (x as f32 + 0.5, y as f32 + 0.5), size);
            let p = RayParams {
                cone0: 0.0,
                cone_slope: pixel_angle,
                noise: pixel_noise(x, y, 0),
                max_steps: input.max_steps,
                crossfade: true,
                cone_lod: true,
                beam: false,
                bias: 0.0,
            };
            let h = world.trace(Vec3::ZERO, d, 0.0, 1.0e9, 0, &p);
            total += h.steps as u64;
            if h.hit {
                hit_levels[(h.level as usize).min(7)] += 1;
            }
            prim.push((h.t, if h.hit { h.face } else { 7 }, h.level));
        }
    }
    let px = (size.0 * size.1) as f64;
    println!(
        "{} at {}x{}: {:.1} steps per pixel (no beam)",
        common.scene,
        size.0,
        size.1,
        total as f64 / px
    );
    println!("empty-cell steps per pixel, by level and skip size:");
    println!(
        "level {}   total  hits%",
        voxel_trace_cpu::trace::STEP_SIZES
            .iter()
            .map(|s| format!("{s:>7}"))
            .collect::<String>()
    );
    voxel_trace_cpu::trace::STEP_STATS.with(|s| {
        for (l, row) in s.borrow().iter().enumerate() {
            let sum: u64 = row.iter().sum();
            if sum == 0 && hit_levels[l] == 0 {
                continue;
            }
            println!(
                "{l:>5} {} {:>7.2} {:>5.1}",
                row.iter().map(|&c| format!("{:>7.2}", c as f64 / px)).collect::<String>(),
                sum as f64 / px,
                hit_levels[l] as f64 / px * 100.0
            );
        }
    });
    shadow_stats(&world, &prim, basis, size, eng.sun.normalize(), pixel_angle, input.shadow_steps);
    0
}

/// CPU mirror of shadow.wgsl for one frame: one sun ray per 2x2 pixel block
/// (from its top-left pixel), without the per-frame jitter. Prints steps per
/// ray, by level and skip size, and the SIMD view (8x4 rays per group).
fn shadow_stats(
    world: &World,
    prim: &[(f32, u32, u32)],
    basis: (Vec3, Vec3, Vec3),
    size: (u32, u32),
    sun: Vec3,
    pixel_angle: f32,
    max_steps: u32,
) {
    use voxel_trace_cpu::trace::{STEP_SIZES, STEP_STATS, face_normal};
    STEP_STATS.with(|s| *s.borrow_mut() = [[0; 9]; 8]);
    let half = (size.0.div_ceil(2), size.1.div_ceil(2));
    let mut steps = vec![0u32; (half.0 * half.1) as usize];
    let (mut traced, mut culled, mut sky, mut shadowed, mut capped) = (0u64, 0u64, 0u64, 0u64, 0u64);
    for hy in 0..half.1 {
        for hx in 0..half.0 {
            let (x, y) = ((hx * 2).min(size.0 - 1), (hy * 2).min(size.1 - 1));
            let (t, face, level) = prim[(y * size.0 + x) as usize];
            if face >= 6 {
                sky += 1;
                continue;
            }
            let n = face_normal(face);
            if n.dot(sun) <= 0.0 {
                culled += 1;
                continue;
            }
            let d = pixel_dir(basis, (x as f32 + 0.5, y as f32 + 0.5), size);
            let vs = world.levels[level as usize].voxel_size;
            let o = d * t + n * (0.5 * vs);
            let p = RayParams {
                cone0: pixel_angle * t,
                cone_slope: pixel_angle * 4.0,
                noise: 0.0,
                max_steps,
                crossfade: false,
                cone_lod: true,
                beam: false,
                bias: 1.5,
            };
            let h = world.trace(o, sun, 0.0, 4000.0, level as usize, &p);
            traced += 1;
            shadowed += h.hit as u64;
            capped += (h.steps >= max_steps) as u64;
            steps[(hy * half.0 + hx) as usize] = h.steps;
        }
    }
    let rays = (half.0 * half.1) as f64;
    // GPU-time proxy: sum over SIMD groups (32 lanes) of their slowest ray,
    // per 8x8 workgroup, with rays in lane order or compacted (traced rays
    // packed to the front of the workgroup).
    let (mut simd_plain, mut simd_compact) = (0u64, 0u64);
    for gy in (0..half.1).step_by(8) {
        for gx in (0..half.0).step_by(8) {
            let mut lanes = Vec::with_capacity(64);
            for y in gy..gy + 8 {
                for x in gx..gx + 8 {
                    let v = if x < half.0 && y < half.1 {
                        steps[(y * half.0 + x) as usize]
                    } else {
                        0
                    };
                    lanes.push(v);
                }
            }
            simd_plain += lanes.chunks(32).map(|c| *c.iter().max().unwrap() as u64).sum::<u64>();
            let packed: Vec<u32> = lanes.iter().copied().filter(|&v| v > 0).collect();
            simd_compact += packed.chunks(32).map(|c| *c.iter().max().unwrap() as u64).sum::<u64>();
        }
    }
    println!("  simd-group time proxy (sum of group max steps): plain {simd_plain}, compacted {simd_compact}");
    let sum: u64 = steps.iter().map(|&s| s as u64).sum();
    let mut group_max = 0u64;
    for gy in (0..half.1).step_by(4) {
        for gx in (0..half.0).step_by(8) {
            let mut m = 0;
            for y in gy..(gy + 4).min(half.1) {
                for x in gx..(gx + 8).min(half.0) {
                    m = m.max(steps[(y * half.0 + x) as usize]);
                }
            }
            group_max += m as u64 * 32;
        }
    }
    println!(
        "\nshadow rays ({}x{}, sun {:.2},{:.2},{:.2}): {:.2} steps per traced ray, {:.1} per half-res pixel, simd {:.0}%",
        half.0,
        half.1,
        sun.x,
        sun.y,
        sun.z,
        sum as f64 / traced.max(1) as f64,
        sum as f64 / rays,
        sum as f64 / group_max.max(1) as f64 * 100.0
    );
    println!(
        "  traced {:.1}%  back-facing (no ray) {:.1}%  sky {:.1}%  shadowed {:.1}% of traced  step cap {:.2}%",
        traced as f64 / rays * 100.0,
        culled as f64 / rays * 100.0,
        sky as f64 / rays * 100.0,
        shadowed as f64 / traced.max(1) as f64 * 100.0,
        capped as f64 / traced.max(1) as f64 * 100.0
    );
    println!("shadow empty-cell steps per traced ray, by level and skip size:");
    println!("level {}   total", STEP_SIZES.iter().map(|s| format!("{s:>7}")).collect::<String>());
    STEP_STATS.with(|s| {
        for (l, row) in s.borrow().iter().enumerate() {
            let sum: u64 = row.iter().sum();
            if sum == 0 {
                continue;
            }
            let tr = traced.max(1) as f64;
            println!(
                "{l:>5} {} {:>7.2}",
                row.iter().map(|&c| format!("{:>7.2}", c as f64 / tr)).collect::<String>(),
                sum as f64 / tr
            );
        }
    });
}

/// Width of a profile table column: at least 8, and wide enough that a
/// long pass name ("gi resolve") keeps a space before it.
fn col_width(name: &str) -> usize {
    name.len().max(8)
}
