//! Runs without a window: self test, screenshots and the headless bench.

use glam::DVec3;
use std::path::Path;
use std::time::Instant;

use voxel_core::Settings;
use voxel_render::calibration::{CalibUniform, CalibrationPass, read_buffer_u32};
use voxel_render::{FrameInput, GpuContext, Renderer};
use voxel_trace_cpu::calibration as cpu;

use crate::camera::FlyCamera;
use crate::machine::{self, MachineInfo};
use crate::results::{BenchResults, DisplayInfo, FrameStats, now_utc};
use crate::stats::Percentiles;
use crate::{BenchArgs, Common};

pub const START_METRES: DVec3 = DVec3::new(23.7, 21.0, 34.2);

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

fn frame_input(cam: &FlyCamera, n: i32, view: u32, time: f32) -> FrameInput {
    FrameInput {
        camera_voxels: cam.volume_voxels(n),
        yaw: cam.yaw,
        pitch: cam.pitch,
        hfov: cam.hfov,
        debug_view: view,
        max_steps: 384,
        time,
        hud_enabled: false,
    }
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
    let n = 128;
    let mut renderer = Renderer::new(
        ctx,
        Settings::preset(common.preset),
        n,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        (320, 200),
    );
    let mut ok = true;

    // 1. Volume content: GPU init pass vs CPU build, every word.
    let words = (n as u64).pow(3) / 32;
    let gpu_volume = read_buffer_u32(&renderer.ctx, &renderer.volume.buffer, words);
    let cpu_volume = cpu::build_volume(n);
    let mismatched = gpu_volume.iter().zip(&cpu_volume).filter(|(a, b)| a != b).count();
    println!("volume words: {} of {} differ", mismatched, words);
    ok &= mismatched == 0;

    // 2. Calibration kernel: checksums per pixel, both modes.
    let pass = CalibrationPass::new(&renderer.ctx, &renderer.volume, 64 * 48);
    for mode in [0u32, 1] {
        let p = cpu::default_camera(n, 64, 48, 300, mode);
        pass.dispatch_once(&renderer.ctx, &to_gpu(&p));
        let gpu = pass.read_checksums(&renderer.ctx, 64 * 48);
        let reference = cpu::checksums(&cpu_volume, &p);
        let same = gpu.iter().zip(&reference).filter(|(a, b)| a == b).count();
        let rate = same as f64 / reference.len() as f64;
        println!("calibration mode {mode}: {:.2}% of pixels match the CPU reference", rate * 100.0);
        ok &= rate >= 0.99;
    }

    // 3. The test image renders and is not blank.
    let cam = FlyCamera::new(START_METRES);
    let img = renderer.render_to_image((320, 200), &frame_input(&cam, n, 0, 0.0));
    let distinct: std::collections::HashSet<[u8; 4]> = img.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect();
    println!("test image: {} distinct colours", distinct.len());
    ok &= distinct.len() > 50;
    if let Some(path) = image {
        match save_png(path, (320, 200), &img) {
            Ok(()) => println!("saved {}", path.display()),
            Err(e) => println!("could not save {}: {e}", path.display()),
        }
    }

    // 4. Timers produce numbers when the adapter supports them.
    if renderer.ctx.timestamps {
        let mut got = false;
        for _ in 0..8 {
            renderer.render_to_image((320, 200), &frame_input(&cam, n, 0, 0.0));
            renderer.poll();
            if !renderer.timers.latest().is_empty() {
                got = true;
                println!("timers: {:?}", renderer.timers.latest());
                break;
            }
        }
        ok &= got;
    }

    println!("selftest: {}", if ok { "PASS" } else { "FAIL" });
    if ok { 0 } else { 1 }
}

pub fn screenshot(common: &Common, path: &Path, size: (u32, u32), view: u32) -> i32 {
    let ctx = match context() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("screenshot: {e}");
            return 2;
        }
    };
    let n = common.volume;
    let mut renderer = Renderer::new(ctx, Settings::preset(common.preset), n, wgpu::TextureFormat::Rgba8UnormSrgb, size);
    let cam = FlyCamera::new(START_METRES);
    let img = renderer.render_to_image(size, &frame_input(&cam, n, view, 0.0));
    match save_png(path, size, &img) {
        Ok(()) => {
            println!(
                "saved {} ({}x{}, internal {}x{})",
                path.display(),
                size.0,
                size.1,
                renderer.internal_size().0,
                renderer.internal_size().1
            );
            0
        }
        Err(e) => {
            eprintln!("could not save {}: {e}", path.display());
            1
        }
    }
}

/// Calibration: both ray modes at the calibration resolution.
pub fn run_calibration(renderer: &Renderer, args: &BenchArgs) -> Vec<voxel_render::calibration::CalibResult> {
    let (w, h) = (args.calib_width, args.calib_height);
    let pass = CalibrationPass::new(&renderer.ctx, &renderer.volume, w as u64 * h as u64);
    let steps = [64, 128, 256, 384];
    [0u32, 1]
        .iter()
        .map(|&mode| {
            let r = pass.measure(&renderer.ctx, calib_base(renderer.volume.n, w, h, mode), &steps, args.repeats);
            println!("calibration {:<10} {:.2} M steps/ms", r.mode, r.million_steps_per_ms);
            r
        })
        .collect()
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
    let settings = Settings::preset(common.preset);
    let size = (args.width, args.height);
    let mut renderer = Renderer::new(ctx, settings.clone(), common.volume, wgpu::TextureFormat::Rgba8UnormSrgb, size);
    println!("bench (headless) on {} ({})", adapter.name, adapter.backend);
    let calibration = run_calibration(&renderer, args);

    // Offscreen frames along the spin path; one frame at a time.
    let texture = renderer.ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench output"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = texture.create_view(&Default::default());
    let mut cam = FlyCamera::new(START_METRES);
    let mut cpu_ms = Vec::new();
    let mut gpu_total = Vec::new();
    let mut passes: std::collections::BTreeMap<String, Vec<f64>> = Default::default();
    let mut mem = Vec::new();
    let start = Instant::now();
    let mut last = Instant::now();
    let frame_dt = 1.0 / 60.0;
    let mut t = 0.0f32;
    while start.elapsed().as_secs_f64() < args.seconds {
        cam.yaw += std::f32::consts::PI * frame_dt;
        t += frame_dt;
        renderer.render(&view, size, &frame_input(&cam, common.volume, 0, t));
        let _ = renderer.ctx.device.poll(wgpu::PollType::wait_indefinitely());
        if renderer.poll() {
            let l = renderer.timers.latest();
            gpu_total.push(l.iter().map(|p| p.ms).sum());
            for p in l {
                passes.entry(p.name.to_string()).or_default().push(p.ms);
            }
        }
        let now = Instant::now();
        cpu_ms.push((now - last).as_secs_f64() * 1e3);
        last = now;
        if cpu_ms.len() % 30 == 0
            && let Some(m) = machine::footprint_mb()
        {
            mem.push(m);
        }
    }
    let frames = FrameStats {
        path: "spin (headless, unpaced)".into(),
        duration_s: start.elapsed().as_secs_f64(),
        cpu_frame_ms: Percentiles::of(&cpu_ms),
        gpu_total_ms: Percentiles::of(&gpu_total),
        passes_ms: passes.iter().map(|(k, v)| (k.clone(), Percentiles::of(v))).collect(),
        frames_over_16_6ms: cpu_ms.iter().filter(|&&x| x > 16.6).count(),
        frames_over_25ms: cpu_ms.iter().filter(|&&x| x > 25.0).count(),
    };
    let internal = renderer.internal_size();
    let mut results = BenchResults {
        schema: 1,
        phase: "P0",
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
        frames,
        memory_peak_mb: mem.iter().copied().reduce(f64::max),
        memory_mb_samples: mem,
        estimates: None,
        checks: Vec::new(),
        notes: vec!["Headless run: frame pacing and presentation are not measured.".into()],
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
