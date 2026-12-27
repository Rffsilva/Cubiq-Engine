//! `cubiq steady`: is the game smooth to play here? Walks, looks round,
//! rides, digs and fights through the scenes for a while as a game does,
//! with automatic sharpness on, and counts the pictures that would have come
//! too late for a 60 Hz screen. No window: the screen is imitated (a picture
//! shows at the first refresh after it is done, two may wait), so it runs on
//! machines without one, such as the Macs GitHub lends out.
//!
//! `cubiq speed` says how long one frame takes; this says whether they keep
//! coming on time while the world loads and changes.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use clap::Args;
use glam::{DVec3, Vec3};
use serde::Serialize;
use voxel_core::WorldPos;
use voxel_gen::Scene;
use voxel_render::GpuContext;

use crate::engine::{EditMode, Engine};
use crate::headless::FORMAT;
use crate::machine::MachineInfo;
use crate::{Common, speed};

#[derive(Args, Debug, Clone)]
pub struct SteadyArgs {
    /// Scenes, comma separated (default: terrain, forest and city).
    #[arg(long, value_delimiter = ',')]
    pub scenes: Option<Vec<Scene>>,
    /// Only these parts, comma separated.
    #[arg(long, value_delimiter = ',')]
    pub parts: Option<Vec<Part>>,
    /// Seconds each part lasts.
    #[arg(long, default_value_t = 8.0)]
    pub seconds: f64,
    /// Refreshes of the screen a second.
    #[arg(long, default_value_t = 60.0)]
    pub hz: f64,
    /// Picture size on screen (the M1 Air's panel is 2560x1600).
    #[arg(long, default_value_t = 2560)]
    pub width: u32,
    #[arg(long, default_value_t = 1600)]
    pub height: u32,
    /// Smooth people in the part `people`.
    #[arg(long, default_value_t = 8)]
    pub people: u32,
    /// Say what each late picture was waiting for.
    #[arg(long)]
    pub late: bool,
    /// Exit with 1 when fewer than this share of the pictures of any part
    /// came on time (0 to 1).
    #[arg(long)]
    pub at_least: Option<f64>,
    /// Write the numbers here as JSON.
    #[arg(long)]
    pub out: Option<PathBuf>,
}

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Part {
    /// Walk at 6 m/s, turning gently.
    Walk,
    /// Look round fast, standing.
    Look,
    /// Ride at 20 m/s: the world loads fast.
    Ride,
    /// Dig and build four times a second.
    Dig,
    /// People walk before the camera.
    People,
    /// Fire, smoke and explosions one after the other.
    Effects,
}

impl Part {
    const ALL: [Self; 6] = [Self::Walk, Self::Look, Self::Ride, Self::Dig, Self::People, Self::Effects];
}

/// Effects of the part [`Part::Effects`], a new one every second and a half.
const SHOW: [&str; 5] = ["campfire", "explosion", "smoke_plume", "blast", "splash"];

/// Where the main thread's time went in one frame, ms, and the GPU's.
#[derive(Clone, Copy, Debug, Default, Serialize)]
struct Work {
    /// Moving things, posing people, playing effects.
    scene: f64,
    /// Streaming and edits.
    world: f64,
    /// Giving the GPU its orders, without waiting for the screen.
    orders: f64,
    gpu: f64,
}

#[derive(Clone, Debug, Serialize)]
struct PartResult {
    part: Part,
    /// Pictures shown.
    pictures: usize,
    /// Of those, how many came at the refresh right after the one before.
    on_time: usize,
    /// Longest a picture stood, ms.
    longest_ms: f64,
    /// Sharpness (traced height, 1 = the preset's): average and least.
    sharpness: [f64; 2],
    /// GPU time a frame: median, 95th and 99th percentile.
    gpu_ms: [f64; 3],
    /// Main thread's work a frame: median, 95th and 99th percentile.
    cpu_ms: [f64; 3],
}

impl PartResult {
    fn share(&self) -> f64 {
        self.on_time as f64 / self.pictures.max(1) as f64
    }
}

#[derive(Serialize)]
struct SceneResult {
    scene: String,
    parts: Vec<PartResult>,
}

#[derive(Serialize)]
struct SteadyResult {
    commit: String,
    gpu: String,
    chip: String,
    preset: String,
    hz: f64,
    scenes: Vec<SceneResult>,
}

/// The refresh a picture shows at: the first after it is done, and after
/// the one of the picture before.
fn refresh_of(done_s: f64, period_s: f64, before: Option<u64>) -> u64 {
    let first = (done_s / period_s).ceil().max(0.0) as u64;
    before.map_or(first, |b| first.max(b + 1))
}

/// A screen that is not there: which picture shows at which refresh.
struct Screen {
    start: Instant,
    period: f64,
    /// First frame of the clock this screen has seen.
    base: Option<u64>,
    /// Refresh each picture shows at, in order.
    shown: Vec<u64>,
    gpu: Vec<f64>,
}

impl Screen {
    /// Take in what the GPU finished.
    fn collect(&mut self, eng: &mut Engine) {
        eng.renderer.poll();
        for f in eng.renderer.clock.take() {
            eng.renderer.update_scale(f.ms);
            let base = *self.base.get_or_insert(f.frame);
            debug_assert_eq!(f.frame - base, self.shown.len() as u64);
            let done = f.done.saturating_duration_since(self.start).as_secs_f64();
            self.shown.push(refresh_of(done, self.period, self.shown.last().copied()));
            self.gpu.push(f.ms);
        }
    }

    /// Wait until picture `i` is on the screen.
    fn wait_for(&mut self, i: usize, eng: &mut Engine) {
        let asked = Instant::now();
        loop {
            assert!(asked.elapsed().as_secs() < 30, "the GPU has not finished a frame for 30 seconds");
            self.collect(eng);
            let now = self.start.elapsed().as_secs_f64();
            let left = match self.shown.get(i) {
                Some(&r) => r as f64 * self.period - now,
                None => 0.0002,
            };
            if left <= 0.0 {
                return;
            }
            std::thread::sleep(Duration::from_secs_f64(left.min(0.0005)));
        }
    }
}

fn quantiles(v: &[f64]) -> [f64; 3] {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v.get(((v.len().max(1) - 1) as f64 * q) as usize).copied().unwrap_or(0.0);
    [at(0.5), at(0.95), at(0.99)]
}

struct Steady<'a> {
    eng: Engine,
    view: wgpu::TextureView,
    args: &'a SteadyArgs,
    people: Vec<voxel_api::people::Made>,
    effects: Vec<voxel_flare::Flare>,
}

impl Steady<'_> {
    /// Move the camera and the scene `dt` seconds on, at `t` of the part.
    fn play(&mut self, part: Part, t: f64, dt: f64, digs: &mut u32, meshes: &mut Vec<u64>) {
        let eng = &mut self.eng;
        let speed = match part {
            Part::Look => 0.0,
            Part::Ride => 20.0,
            Part::Walk => 6.0,
            _ => 1.5,
        };
        let src = eng.streamer.source().clone();
        let turn = match (part, src.play_radius()) {
            (Part::Look, _) => 2.5,
            // Finite scenes: circle tightly enough to stay inside.
            (_, Some(r)) => (speed / r).max(0.08),
            _ => 0.08,
        };
        let cam = &mut eng.camera;
        cam.yaw += (turn * dt) as f32;
        cam.pitch = -0.05;
        let forward = DVec3::new(cam.yaw.cos() as f64, 0.0, cam.yaw.sin() as f64);
        let p = cam.pos.to_metres() + forward * speed * dt;
        let ground = src.ground_height(p.x, p.z) + 1.8;
        let y = p.y + (ground - p.y) * (1.0 - (-6.0 * dt).exp());
        cam.pos = WorldPos::from_metres(DVec3::new(p.x, y, p.z));
        match part {
            Part::Dig if t >= *digs as f64 * 0.25 => {
                *digs += 1;
                let at = p + forward * 5.0;
                let at = DVec3::new(at.x, src.ground_height(at.x, at.z), at.z);
                let mode = if digs.is_multiple_of(2) { EditMode::Carve } else { EditMode::Place };
                eng.apply_edit(mode, at, Vec3::Y, None);
            }
            Part::People => {
                let crowd = speed::crowd(&self.people, self.args.people, t as f32 * 7.0, &eng.camera);
                crate::people_draw::show(&mut eng.renderer, &crowd, meshes);
            }
            Part::Effects => {
                let aspect = self.args.width as f32 / self.args.height as f32;
                let mut f = voxel_flare::Frame::default();
                let k = (t / 1.5) as usize;
                for i in k.saturating_sub(1)..=k {
                    let flare = &self.effects[i % self.effects.len()];
                    speed::play_ahead(flare, 1, t - i as f64 * 1.5, &eng.camera, aspect, &mut f);
                }
                f.finish();
                eng.set_flares(&f, aspect);
            }
            _ => {}
        }
    }

    fn part(&mut self, part: Part) -> PartResult {
        let size = (self.args.width, self.args.height);
        self.eng.settle(120.0);
        self.eng.renderer.wait();
        self.eng.renderer.clock.take();
        let period = 1.0 / self.args.hz;
        let mut screen = Screen {
            start: Instant::now(),
            period,
            base: None,
            shown: Vec::new(),
            gpu: Vec::new(),
        };
        let (mut digs, mut meshes) = (0, Vec::new());
        let (mut works, mut scales) = (Vec::<Work>::new(), Vec::new());
        let mut last = screen.start;
        // The first second warms up: sharpness finds its place.
        let warm = 1.0;
        let mut first_measured = 0;
        loop {
            let i = works.len();
            let begin = Instant::now();
            let t = (begin - screen.start).as_secs_f64();
            if t < warm {
                first_measured = i + 1;
            }
            if t > warm + self.args.seconds {
                break;
            }
            let dt = (begin - last).as_secs_f64().min(0.1);
            last = begin;
            self.play(part, t, dt, &mut digs, &mut meshes);
            let played = Instant::now();
            self.eng.update(dt);
            let updated = Instant::now();
            // A picture to draw into comes free when the one before the
            // last is on the screen.
            if i >= 2 {
                screen.wait_for(i - 2, &mut self.eng);
            }
            let free = Instant::now();
            let input = self.eng.frame_input(t as f32, false);
            self.eng.renderer.render(&self.view, size, &input);
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e3;
            works.push(Work {
                scene: ms(begin, played),
                world: ms(played, updated),
                orders: ms(free, Instant::now()),
                gpu: 0.0,
            });
            scales.push(self.eng.renderer.dynres_scale().unwrap_or(1.0) as f64);
            screen.collect(&mut self.eng);
        }
        self.eng.renderer.wait();
        screen.collect(&mut self.eng);
        crate::people_draw::show(&mut self.eng.renderer, &[], &mut meshes);
        self.eng.set_flares(&Default::default(), 1.6);
        for (w, g) in works.iter_mut().zip(&screen.gpu) {
            w.gpu = *g;
        }
        let from = first_measured.min(screen.shown.len().saturating_sub(1)).max(1);
        let gaps: Vec<u64> = (from..screen.shown.len()).map(|i| screen.shown[i] - screen.shown[i - 1]).collect();
        if self.args.late {
            for (k, gap) in gaps.iter().enumerate().filter(|(_, g)| **g > 1) {
                let i = from + k;
                let w = |i: usize| {
                    let w = &works[i];
                    format!("scene {:.1} world {:.1} orders {:.1} gpu {:.1}", w.scene, w.world, w.orders, w.gpu)
                };
                println!(
                    "    late by {}: picture {i} at {:.2} s, sharpness {:.2}: {}; the one before: {}",
                    gap - 1,
                    screen.shown[i] as f64 * period,
                    scales[i],
                    w(i),
                    w(i - 1)
                );
            }
        }
        let works = &works[from.min(works.len())..];
        let scales = &scales[from.min(scales.len())..];
        let of = |f: fn(&Work) -> f64| quantiles(&works.iter().map(f).collect::<Vec<_>>());
        PartResult {
            part,
            pictures: gaps.len(),
            on_time: gaps.iter().filter(|g| **g == 1).count(),
            longest_ms: gaps.iter().max().copied().unwrap_or(0) as f64 * period * 1e3,
            sharpness: [
                scales.iter().sum::<f64>() / scales.len().max(1) as f64,
                scales.iter().copied().fold(1.0, f64::min),
            ],
            gpu_ms: of(|w| w.gpu),
            cpu_ms: of(|w| w.scene + w.world + w.orders),
        }
    }
}

pub fn run(common: &Common, args: &SteadyArgs) -> i32 {
    match measure(common, args) {
        Ok(good) => i32::from(!good),
        Err(e) => {
            eprintln!("steady: {e}");
            2
        }
    }
}

fn measure(common: &Common, args: &SteadyArgs) -> Result<bool, String> {
    if !(20.0..=240.0).contains(&args.hz) || !(1.0..=600.0).contains(&args.seconds) {
        return Err("--hz takes 20 to 240, --seconds 1 to 600".into());
    }
    let scenes = args
        .scenes
        .clone()
        .unwrap_or_else(|| vec![Scene::Terrain, Scene::Forest, Scene::City]);
    let first = *scenes.first().ok_or("--scenes is empty")?;
    let ctx = pollster::block_on(GpuContext::new(&GpuContext::instance(), None))?;
    let gpu = ctx.summary().name;
    let settings = common.viewer_settings(false);
    let workers = common.workers(&settings);
    let size = (args.width, args.height);
    let chip = MachineInfo::gather().chip;
    println!(
        "steady on {gpu} ({chip}), preset {}, {}x{} on a {} Hz screen, sharpness {}",
        common.preset,
        size.0,
        size.1,
        args.hz,
        if settings.dynamic_res { "automatic" } else { "fixed" }
    );
    let parts = args.parts.clone().unwrap_or_else(|| Part::ALL.to_vec());
    let people = if parts.contains(&Part::People) {
        speed::crowd_made()?
    } else {
        Vec::new()
    };
    let effects = SHOW
        .iter()
        .map(|e| speed::ready_effect(e).map(|(f, _)| f))
        .collect::<Result<_, _>>()?;
    let eng = Engine::new(ctx, settings, first, common.pool_scale, FORMAT, size, workers);
    let view = eng.renderer.offscreen_target(size).create_view(&Default::default());
    let mut s = Steady {
        eng,
        view,
        args,
        people,
        effects,
    };
    let mut out = Vec::new();
    for (i, &scene) in scenes.iter().enumerate() {
        if i > 0 {
            s.eng.set_scene(scene);
        }
        println!("\n== {scene} ==");
        println!("part      on time  pictures  longest  sharpness (least)   GPU ms (95%, 99%)     CPU ms (95%, 99%)");
        let mut done = Vec::new();
        for &part in &parts {
            // Every part starts where the scene does.
            s.eng.camera.pos = WorldPos::from_metres(s.eng.streamer.source().spawn_point());
            s.eng.camera.yaw = 0.0;
            s.eng.reset_history = true;
            let r = s.part(part);
            println!(
                "{:<9} {:>5.1}%  {:>8}  {:>4.0} ms  {:>6.2} ({:.2})     {:>6.1} ({:.1}, {:.1})      {:>6.1} ({:.1}, {:.1})",
                format!("{part:?}").to_lowercase(),
                r.share() * 100.0,
                r.pictures,
                r.longest_ms,
                r.sharpness[0],
                r.sharpness[1],
                r.gpu_ms[0],
                r.gpu_ms[1],
                r.gpu_ms[2],
                r.cpu_ms[0],
                r.cpu_ms[1],
                r.cpu_ms[2]
            );
            done.push(r);
        }
        out.push(SceneResult {
            scene: scene.to_string(),
            parts: done,
        });
    }
    let worst = out
        .iter()
        .flat_map(|s| s.parts.iter().map(move |p| (p.share(), &s.scene, p.part)))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let mut good = true;
    if let Some((share, scene, part)) = worst {
        println!("\nleast on time: {:.1}% ({scene}, {part:?})", share * 100.0);
        good = args.at_least.is_none_or(|a| share >= a);
    }
    if let Some(path) = &args.out {
        let r = SteadyResult {
            commit: crate::results::COMMIT.into(),
            gpu,
            chip,
            preset: common.preset.to_string(),
            hz: args.hz,
            scenes: out,
        };
        let json = serde_json::to_string_pretty(&r).expect("plain data");
        std::fs::write(path, json).map_err(|e| format!("could not write {}: {e}", path.display()))?;
        println!("saved {}", path.display());
    }
    Ok(good)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_shows_at_the_first_refresh_after_it_is_done() {
        let p = 1.0 / 60.0;
        assert_eq!(refresh_of(0.010, p, None), 1);
        assert_eq!(refresh_of(0.020, p, Some(1)), 2);
        // Done early: it waits for its turn.
        assert_eq!(refresh_of(0.021, p, Some(2)), 3);
        // Done late: one refresh showed the old picture again.
        assert_eq!(refresh_of(0.070, p, Some(3)), 5);
    }

    #[test]
    fn quantiles_of_little() {
        assert_eq!(quantiles(&[]), [0.0; 3]);
        assert_eq!(quantiles(&[3.0]), [3.0; 3]);
        let v: Vec<f64> = (0..=100).map(f64::from).collect();
        assert_eq!(quantiles(&v), [50.0, 95.0, 99.0]);
    }
}
