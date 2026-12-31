//! `cubiq bench-objects`: the roadmap's go/no-go check for moving voxel
//! objects (F3). Renders the terrain scene with 0, 64, 256, 1024 and 4096
//! spinning objects in view and reports what they add to the frame.
//!
//! The rule the roadmap asks for: objects are a "go" for a preset when 256
//! objects in view add at most 15% to the GPU frame time of the same view
//! without objects, and the CPU work to rebuild their hierarchy stays under
//! 1 ms. A relative rule carries over between GPUs better than an absolute
//! one; the absolute numbers are printed too, and on a Mac they feed the
//! M1 estimate like every other benchmark.

use std::path::{Path, PathBuf};
use std::time::Instant;

use glam::{DQuat, DVec3, IVec3};
use serde::Serialize;
use voxel_core::materials::id;
use voxel_gen::Scene;
use voxel_render::ObjectInstance;
use voxel_render::timers::PassTiming;

use crate::Common;
use crate::engine::Engine;
use crate::headless::{FORMAT, save_png};

#[derive(clap::Args, Debug, Clone)]
pub struct ObjectsBenchArgs {
    /// Where the results file goes.
    #[arg(long, default_value = "bench-results")]
    pub out: PathBuf,
    /// Internal render size (the plan's M1 target is 1280x800).
    #[arg(long, default_value_t = 1280)]
    pub width: u32,
    #[arg(long, default_value_t = 800)]
    pub height: u32,
    /// Object counts to measure, comma separated.
    #[arg(long, value_delimiter = ',', default_value = "0,64,256,1024,4096")]
    pub counts: Vec<usize>,
    /// Measure copies of this Clay model (a .clay file) instead of crates.
    #[arg(long)]
    pub clay: Option<PathBuf>,
    /// Its voxels to a world voxel: 1, 2, 4, 8 or 16.
    #[arg(long, default_value_t = 4)]
    pub detail: u8,
    /// Make the copies this tall, metres, by the size of their voxels.
    #[arg(long)]
    pub tall: Option<f64>,
    /// Where the copies stand, metres from the camera: nearest, farthest.
    #[arg(long, num_args = 2, default_values_t = [8.0, 148.0])]
    pub range: Vec<f64>,
    /// Draw every copy at full detail, to see what the coarser ones save.
    #[arg(long)]
    pub always_full: bool,
    /// Frames measured per count.
    #[arg(long, default_value_t = 30)]
    pub frames: u32,
    /// Also save the frame with the most objects as a PNG.
    #[arg(long)]
    pub image: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
pub struct CountResult {
    pub objects: usize,
    pub drawn: usize,
    /// The passes added up.
    pub gpu_ms: f64,
    /// From handing the frame over until the GPU is done, one at a time.
    pub frame_ms: f64,
    pub primary_ms: f64,
    pub shadow_ms: f64,
    pub shade_ms: f64,
    /// Hierarchy rebuild and upload, per frame.
    pub cpu_prepare_ms: f64,
    pub extra_gpu_pct: f64,
}

#[derive(Debug, Serialize)]
pub struct ObjectsReport {
    pub gpu: String,
    pub backend: String,
    pub size: [u32; 2],
    pub results: Vec<CountResult>,
    pub verdict: String,
}

/// Three test models: a plank crate, a rock and a small piece of debris.
fn models() -> Vec<(IVec3, Vec<u16>)> {
    let mut out = Vec::new();
    // 16^3 crate: shell of planks with darker edges.
    let n = 16;
    let mut v = vec![0u16; n * n * n];
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let edge = [x, y, z].iter().filter(|&&c| c == 0 || c == n - 1).count();
                if edge >= 1 {
                    v[x + n * (y + n * z)] = if edge >= 2 { id::BARK } else { id::SAND };
                }
            }
        }
    }
    out.push((IVec3::splat(n as i32), v));
    // 24^3 rock: a lumpy sphere.
    let n = 24;
    let mut v = vec![0u16; n * n * n];
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let p = DVec3::new(x as f64, y as f64, z as f64) - DVec3::splat(11.5);
                let bump = ((x * 7 + y * 13 + z * 5) % 9) as f64 * 0.25;
                if p.length() < 10.0 + bump {
                    v[x + n * (y + n * z)] = if (x + y + z) % 5 == 0 { id::MOSS_ROCK } else { id::ROCK };
                }
            }
        }
    }
    out.push((IVec3::splat(n as i32), v));
    // 8^3 debris: a broken chunk of brick.
    let n = 8;
    let mut v = vec![0u16; n * n * n];
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                if x + y + z < 14 && (x * 3 + y * 5 + z * 7) % 11 != 0 {
                    v[x + n * (y + n * z)] = id::BRICK_RED;
                }
            }
        }
    }
    out.push((IVec3::splat(n as i32), v));
    out
}

/// Deterministic pseudo-random in [0, 1).
fn rnd(i: usize, k: u32) -> f64 {
    voxel_core::hash::hash3(i as i32, k as i32, 7, 99) as f64 / 4294967296.0
}

/// `n` objects spread through the view, turning with `time`.
fn instances(n: usize, cam: DVec3, yaw: f64, time: f64, range: [f64; 2], figure: Option<f64>) -> Vec<ObjectInstance> {
    // The renderer's convention (voxel_render::renderer::camera_basis).
    let fwd = DVec3::new(yaw.cos(), 0.0, yaw.sin());
    let right = fwd.cross(DVec3::Y).normalize();
    (0..n)
        .map(|i| {
            let dist = range[0] + rnd(i, 1) * (range[1] - range[0]);
            if let Some(voxel_size) = figure {
                // Standing in rows across the view, facing about.
                let side = if n == 1 { 0.0 } else { (rnd(i, 2) - 0.5) * dist * 1.2 };
                return ObjectInstance {
                    model: 1,
                    position: cam + fwd * dist + right * side,
                    rotation: DQuat::from_rotation_y(-yaw + std::f64::consts::PI + (rnd(i, 7) - 0.5) + 0.2 * time.sin()),
                    voxel_size,
                    warp: glam::DMat3::IDENTITY,
                    colours: None,
                };
            }
            let side = (rnd(i, 2) - 0.5) * dist * 1.2;
            let up = (rnd(i, 3) - 0.7) * dist * 0.35;
            let axis = DVec3::new(rnd(i, 4) - 0.5, 1.0, rnd(i, 5) - 0.5).normalize();
            ObjectInstance {
                model: (i % 3) as u64 + 1,
                position: cam + fwd * dist + right * side + DVec3::Y * up,
                rotation: DQuat::from_axis_angle(axis, time * (0.5 + rnd(i, 6)) + rnd(i, 7) * 6.0),
                voxel_size: if i % 3 == 2 { 0.03125 } else { 0.0625 },
                warp: glam::DMat3::IDENTITY,
                colours: None,
            }
        })
        .collect()
}

/// A Clay model as voxels of one material, and their size in metres.
fn clay_figure(file: &Path, detail: u8, tall: Option<f64>) -> Result<((IVec3, Vec<u16>), f64), String> {
    let text = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let fine = voxel_api::session::clay::Fineness {
        detail: Some(detail),
        ..Default::default()
    };
    let b = voxel_api::session::clay::build(&text, fine, false).map_err(|e| e.to_string())?;
    let (size, full) = b.filled();
    let v = full.into_iter().map(|f| if f { id::SAND } else { 0 }).collect();
    let voxel_m = match tall {
        Some(m) if m > 0.0 && size.y > 0 => m / size.y as f64,
        _ => b.voxel_m(),
    };
    println!(
        "{}: {} x {} x {} voxels of {:.1} mm",
        file.display(),
        size.x,
        size.y,
        size.z,
        voxel_m * 1000.0
    );
    Ok(((size, v), voxel_m))
}

pub fn run(common: &Common, a: &ObjectsBenchArgs) -> i32 {
    let figure = match &a.clay {
        None => None,
        Some(p) => match clay_figure(p, a.detail, a.tall) {
            Ok(f) => Some(f),
            Err(e) => {
                eprintln!("bench-objects: {}: {e}", p.display());
                return 2;
            }
        },
    };
    let ctx = match pollster::block_on(voxel_render::GpuContext::new(&voxel_render::GpuContext::instance(), None)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("bench-objects: {e}");
            return 2;
        }
    };
    let summary = ctx.summary();
    let size = (a.width, a.height);
    let settings = common.settings();
    let workers = common.workers(&settings);
    let mut eng = Engine::new(ctx, settings, Scene::Terrain, common.pool_scale, FORMAT, size, workers);
    eng.camera.yaw = 0.4;
    eng.camera.pitch = -0.12;
    let t = eng.settle(300.0);
    println!(
        "bench-objects on {} ({}), {}x{}; terrain settled in {}",
        summary.name,
        summary.backend,
        size.0,
        size.1,
        t.map(|t| format!("{t:.1} s")).unwrap_or("300 s (timed out)".into())
    );
    eng.renderer.fixed_scale = Some(1.0);
    {
        let r = &mut eng.renderer;
        let list = match &figure {
            Some((m, _)) => vec![m.clone()],
            None => models(),
        };
        r.objects.coarser = !a.always_full;
        for (i, (dims, v)) in list.into_iter().enumerate() {
            if let Err(e) = r.objects.set_model(&r.ctx.queue, i as u64 + 1, dims, &v) {
                eprintln!("bench-objects: {e}");
                return 1;
            }
        }
        let (used, total) = r.objects.pool_bytes();
        println!("models take {:.1} of {} MB", used as f64 / 1048576.0, total >> 20);
    }
    let target = eng.renderer.offscreen_target(size);
    let view = target.create_view(&Default::default());
    let cam = eng.camera.pos.to_metres();
    let yaw = eng.camera.yaw as f64;
    // GPUs without a clock of their own (virtual Macs): time each pass from
    // outside, in frames of their own.
    let clock = eng.renderer.ctx.device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let mut results: Vec<CountResult> = Vec::new();
    let mut last_img = None;
    for (ci, &n) in a.counts.iter().enumerate() {
        let (mut gpu, mut whole, mut pri, mut sha, mut shd, mut cpu, mut samples) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0u32);
        for f in 0..a.frames + 4 {
            let time = f as f64 / 30.0;
            eng.renderer
                .objects
                .set_instances(instances(n, cam, yaw, time, [a.range[0], a.range[1]], figure.as_ref().map(|f| f.1)));
            let t0 = Instant::now();
            let pixel = 2.0 * (eng.camera.hfov as f64 * 0.5).tan() / a.width as f64;
            eng.renderer.objects.prepare(&eng.renderer.ctx.queue, cam, pixel);
            let prep = t0.elapsed().as_secs_f64() * 1e3;
            let input = eng.frame_input(time as f32, false);
            let t0 = Instant::now();
            eng.renderer.render(&view, size, &input);
            eng.renderer.wait();
            let frame = t0.elapsed().as_secs_f64() * 1e3;
            eng.renderer.poll();
            // The first frames warm caches and pipelines.
            if f < 4 {
                continue;
            }
            let tim = if clock {
                eng.renderer.timers.latest().to_vec()
            } else {
                eng.renderer.split_passes = true;
                eng.renderer.render(&view, size, &input);
                eng.renderer.split_passes = false;
                let times = eng.renderer.split_times();
                // What a submission costs by itself is in every pass.
                let empty = times.iter().find(|p| p.name == "submit").map_or(0.0, |p| p.ms);
                let real = times.iter().filter(|p| !matches!(p.name, "upload" | "submit" | "present"));
                real.map(|p| PassTiming {
                    name: p.name,
                    ms: (p.ms - empty).max(0.0),
                })
                .collect()
            };
            let get = |name: &str| tim.iter().find(|p| p.name == name).map(|p| p.ms).unwrap_or(0.0);
            gpu += tim.iter().filter(|p| p.name != "present+hud").map(|p| p.ms).sum::<f64>();
            pri += get("primary");
            sha += get("shadow");
            shd += get("shade");
            cpu += prep;
            whole += frame;
            samples += 1;
        }
        let k = samples.max(1) as f64;
        let gpu_ms = gpu / k;
        let base = results.first().map(|r| r.gpu_ms).unwrap_or(gpu_ms);
        let r = CountResult {
            objects: n,
            drawn: eng.renderer.objects.drawn,
            gpu_ms,
            frame_ms: whole / k,
            primary_ms: pri / k,
            shadow_ms: sha / k,
            shade_ms: shd / k,
            cpu_prepare_ms: cpu / k,
            extra_gpu_pct: (gpu_ms / base.max(1e-6) - 1.0) * 100.0,
        };
        println!(
            "{:>5} objects: frame {:7.2} ms, GPU {:7.2} ms (primary {:6.2}, shadow {:6.2}, shade {:5.2}), +{:5.1}%, CPU hierarchy {:5.2} ms",
            r.objects, r.frame_ms, r.gpu_ms, r.primary_ms, r.shadow_ms, r.shade_ms, r.extra_gpu_pct, r.cpu_prepare_ms
        );
        results.push(r);
        if ci + 1 == a.counts.len() && a.image.is_some() {
            let input = eng.frame_input(0.0, false);
            last_img = Some(eng.renderer.render_to_image(size, &input));
        }
    }
    let at256 = results.iter().find(|r| r.objects == 256);
    let verdict = match at256 {
        Some(r) if r.extra_gpu_pct <= 15.0 && r.cpu_prepare_ms <= 1.0 => {
            format!(
                "GO: 256 objects add {:.1}% GPU time and {:.2} ms CPU",
                r.extra_gpu_pct, r.cpu_prepare_ms
            )
        }
        Some(r) => format!(
            "NO-GO at 256 objects: +{:.1}% GPU (limit 15%), {:.2} ms CPU (limit 1 ms); cap the object count for this preset",
            r.extra_gpu_pct, r.cpu_prepare_ms
        ),
        None => "no verdict: include 0 and 256 in --counts".into(),
    };
    println!("{verdict}");
    let report = ObjectsReport {
        gpu: summary.name.clone(),
        backend: summary.backend.clone(),
        size: [size.0, size.1],
        results,
        verdict,
    };
    let _ = std::fs::create_dir_all(&a.out);
    let path = a
        .out
        .join(format!("objects-{}.json", crate::results::now_utc().replace([':', '-'], "")));
    match std::fs::write(&path, serde_json::to_string_pretty(&report).unwrap_or_default()) {
        Ok(()) => println!("results: {}", path.display()),
        Err(e) => eprintln!("cannot write {}: {e}", path.display()),
    }
    if let (Some(p), Some(img)) = (&a.image, last_img) {
        save(p, size, &img);
    }
    0
}

fn save(p: &Path, size: (u32, u32), img: &[u8]) {
    match save_png(p, size, img) {
        Ok(()) => println!("image: {}", p.display()),
        Err(e) => eprintln!("cannot write {}: {e}", p.display()),
    }
}
