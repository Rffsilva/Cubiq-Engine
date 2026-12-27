//! `cubiq speed`: how fast a machine draws the game, measured the same way
//! on every GPU. Works on wall-clock time, because the Macs GitHub lends out
//! (real M1s behind a virtual GPU) have no GPU timers. The machine may be
//! shared, so the result to trust is the fast end of the samples: other
//! work can only make a frame slower.

use std::path::PathBuf;
use std::time::Instant;

use clap::Args;
use serde::{Deserialize, Serialize};
use voxel_api::people::ScenePerson;
use voxel_gen::Scene;
use voxel_render::{GpuContext, Toggles};

use crate::Common;
use crate::camera::FlyCamera;
use crate::engine::Engine;
use crate::headless::{FORMAT, run_calibration_quick};
use crate::machine::{self, MachineInfo};

/// 60 frames a second.
const FRAME_BUDGET_MS: f64 = 1000.0 / 60.0;

#[derive(Args, Debug, Clone)]
pub struct SpeedArgs {
    /// Scenes, comma separated (default: all four).
    #[arg(long, value_delimiter = ',')]
    pub scenes: Option<Vec<Scene>>,
    /// Picture size on screen (the M1 Air's panel is 2560x1600).
    #[arg(long, default_value_t = 2560)]
    pub width: u32,
    #[arg(long, default_value_t = 1600)]
    pub height: u32,
    /// Frames timed per camera direction.
    #[arg(long, default_value_t = 30)]
    pub frames: u32,
    /// Camera directions per scene, spread around the spawn.
    #[arg(long, default_value_t = 4)]
    pub views: u32,
    /// Traced resolutions to time, relative to the preset's (1 = 1280x800
    /// on m1, 0.6 = the lowest dynamic resolution goes).
    #[arg(long, value_delimiter = ',', default_values_t = [1.0, 0.8, 0.6])]
    pub scales: Vec<f32>,
    /// Also time each scene with one feature switched at a time.
    #[arg(long)]
    pub variants: bool,
    /// Also time the first scene with this many smooth people in front of
    /// the camera, for example 1,8,64: in the real light and in the drawn
    /// look (`figure_light = "toon"`), at every one of `--scales`, and the
    /// time per pass with the most people, drawn.
    #[arg(long, value_delimiter = ',')]
    pub people: Vec<u32>,
    /// Also time the first scene with these ready effects five metres before
    /// the camera, for example campfire,smoke_plume:4 (four at once).
    #[arg(long, value_delimiter = ',')]
    pub effects: Vec<String>,
    /// Skip the raw ray speed test (a few seconds).
    #[arg(long)]
    pub no_calibration: bool,
    /// Write the numbers here as JSON (for `cubiq speed-compare`).
    #[arg(long)]
    pub out: Option<PathBuf>,
}

#[derive(Args, Debug, Clone)]
pub struct CompareArgs {
    /// Results of the old version, comma separated.
    #[arg(long, value_delimiter = ',', required = true)]
    pub before: Vec<PathBuf>,
    /// Results of the new version, comma separated.
    #[arg(long, value_delimiter = ',', required = true)]
    pub after: Vec<PathBuf>,
}

/// Times of one thing in every camera direction, ms.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Time {
    /// Fast end (10th percentile) per direction, averaged over directions.
    pub fast: f64,
    /// Median per direction, averaged over directions.
    pub median: f64,
    /// Fast end of the slowest direction.
    pub worst: f64,
}

impl Time {
    /// `views`: the samples of each camera direction. Directions are not
    /// pooled: the fast end of a pool would be the easiest direction alone.
    fn of(mut views: Vec<Vec<f64>>) -> Self {
        views.retain(|v| !v.is_empty());
        let n = views.len() as f64;
        let mut t = Self {
            fast: 0.0,
            median: 0.0,
            worst: 0.0,
        };
        for v in &mut views {
            v.sort_by(f64::total_cmp);
            let at = |q: f64| v[(v.len() as f64 * q) as usize];
            t.fast += at(0.1) / n;
            t.median += at(0.5) / n;
            t.worst = at(0.1).max(t.worst);
        }
        t
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Named {
    pub name: String,
    pub time: Time,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneSpeed {
    pub scene: String,
    /// One frame from submit to finished, per traced scale.
    pub frames: Vec<(f32, Time)>,
    /// The same frames without waiting for each one, ms per frame.
    pub streaming_frames_ms: f64,
    /// Largest traced scale that fits 60 fps in every direction
    /// (interpolated), if any does.
    pub scale_for_60: Option<f64>,
    /// Time per pass at scale 1, less the cost of a submission.
    pub passes: Vec<Named>,
    pub variants: Vec<Named>,
    pub settle_s: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpeedResult {
    pub commit: String,
    pub gpu: String,
    pub chip: String,
    pub preset: String,
    pub output: [u32; 2],
    pub internal: [u32; 2],
    /// Ray steps the GPU does, millions per ms (coherent, incoherent rays).
    pub million_steps_per_ms: Option<[f64; 2]>,
    pub scenes: Vec<SceneSpeed>,
    pub memory_mb: Option<f64>,
}

type Variant = (&'static str, fn(&mut Toggles));

const VARIANTS: [Variant; 8] = [
    ("no bounced light", |t| t.gi = false),
    ("no shadows", |t| t.shadows = false),
    ("no ambient occlusion", |t| t.ao = false),
    ("no beam pass", |t| t.beam = false),
    ("no level crossfade", |t| t.crossfade = false),
    ("no temporal upscaler", |t| t.temporal = false),
    ("shadow reuse", |t| t.shadow_reuse = true),
    ("depth reuse", |t| t.reuse = true),
];

/// Largest scale whose frame fits `budget`, between the measured ones.
/// None when even the smallest is too slow.
fn scale_for(frames: &[(f32, Time)], budget: f64) -> Option<f64> {
    let mut v: Vec<(f64, f64)> = frames.iter().map(|(s, t)| (*s as f64, t.worst)).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut above: Option<(f64, f64)> = None;
    for (s, ms) in v {
        if ms <= budget {
            return Some(match above {
                Some((s1, ms1)) if ms1 > ms => s + (s1 - s) * (budget - ms) / (ms1 - ms),
                _ => s,
            });
        }
        above = Some((s, ms));
    }
    None
}

/// People as different as a small game has them.
const CROWD: [&str; 3] = [
    r##"{"body":"woman athletic asian=1 height=1.66","hair":"ponytail","hair_length":0.4,"wear":[
        {"kind":"shoes","colour":"#efece6"},{"kind":"trousers","colour":"#a81d28"},
        {"kind":"top","colour":"#e9e7e4","neck":"crossed","trim":"#b9b2ad"},
        {"kind":"skirt","colour":"#a81d28","hang":{"pleats":20}},{"kind":"belt","colour":"#7c1a28","low":0.13,"loose":0.034}]}"##,
    r##"{"body":"man athletic age=38 height=1.78","hair":"crop","stubble":0.6}"##,
    r##"{"body":"woman african=1 height=1.72","hair":"long","skin":"#7a4f38"}"##,
];

/// The crowd's three people, made.
pub fn crowd_made() -> Result<Vec<voxel_api::people::Made>, String> {
    CROWD
        .iter()
        .map(|p| voxel_api::people::make(&serde_json::from_str(p).expect("the crowd's words")))
        .collect()
}

/// `many` people walking on the spot in rows, 2.5 m and more ahead of `cam`.
/// `stride`: how far into their steps they are, radians.
pub fn crowd(made: &[voxel_api::people::Made], many: u32, stride: f32, cam: &FlyCamera) -> Vec<ScenePerson> {
    use glam::{DAffine3, DQuat, DVec3, Quat, Vec3};
    let yaw = cam.yaw as f64;
    let (flat, side) = ahead(cam);
    let eye = cam.pos.to_metres();
    let across = (many as f64).sqrt().ceil().max(1.0) as u32;
    let pose = |i: u32| {
        let (row, col) = ((i / across) as f64, (i % across) as f64 - (across as f64 - 1.0) * 0.5);
        let at = eye + flat * (2.5 + 1.3 * row) + side * (col * 1.1) - DVec3::Y * 1.5;
        let place = DAffine3::from_rotation_translation(DQuat::from_rotation_y(yaw + i as f64), at);
        let swing = (i as f32 * 1.7 + stride).sin() * 0.5;
        let turn = move |n: &str| match n {
            "leg_l" | "arm_r" => Some(Quat::from_rotation_z(swing)),
            "leg_r" | "arm_l" => Some(Quat::from_rotation_z(-swing)),
            _ => None,
        };
        made[i as usize % made.len()].posed(turn, Vec3::ZERO, place, [false; 2])
    };
    (0..many).map(pose).collect()
}

/// Level directions ahead of the camera and to its right.
fn ahead(cam: &FlyCamera) -> (glam::DVec3, glam::DVec3) {
    let forward = voxel_render::renderer::camera_basis(cam.yaw, 0.0).0.as_dvec3();
    let flat = glam::DVec3::new(forward.x, 0.0, forward.z).normalize_or(glam::DVec3::X);
    (flat, flat.cross(glam::DVec3::Y))
}

/// Effects asked for as `campfire` or `campfire:4` (four at once).
pub fn ready_effect(ask: &str) -> Result<(voxel_flare::Flare, u32), String> {
    let (name, many) = ask.split_once(':').unwrap_or((ask, "1"));
    let ready = |n: &str| voxel_flare::BUILTIN.iter().find(|(m, _)| *m == n).map(|(_, t)| (*t).to_string());
    let flare = ready(name).and_then(|t| voxel_flare::parse_with(&t, &ready).ok());
    match (flare, many.parse()) {
        (Some(f), Ok(n)) => Ok((f, n)),
        _ => Err(format!(
            "--effects takes names of ready effects, as campfire or campfire:4, not '{ask}'"
        )),
    }
}

/// `many` of an effect side by side five metres ahead, `now` seconds in.
pub fn play_ahead(flare: &voxel_flare::Flare, many: u32, now: f64, cam: &FlyCamera, aspect: f32, out: &mut voxel_flare::Frame) {
    use glam::DVec3;
    use voxel_flare::{Play, Spot, Stage, View};
    struct At(DVec3);
    impl Stage for At {
        fn spot(&self, _: &str, _: f64) -> Option<Spot> {
            Some(Spot::at(self.0))
        }
    }
    let (forward, right, up) = voxel_render::renderer::camera_basis(cam.yaw, cam.pitch);
    let eye = cam.pos.to_metres();
    let view = View {
        eye,
        forward,
        right,
        up,
        hfov: cam.hfov,
        aspect,
    };
    let (flat, side) = ahead(cam);
    for k in 0..many {
        let x = (k as f64 - (many as f64 - 1.0) * 0.5) * 1.5;
        let play = Play {
            seed: k + 1,
            ..Play::default()
        };
        voxel_flare::play(flare, &play, now, &view, &At(eye + flat * 5.0 + side * x - DVec3::Y * 1.5), out);
    }
}

/// Times per pass, collected over camera directions.
#[derive(Default)]
struct PassTimes(Vec<(&'static str, Vec<Vec<f64>>)>);

impl PassTimes {
    /// One frame's passes in camera direction `view`, less the cost of a
    /// submission.
    fn add(&mut self, view: usize, times: &[voxel_render::PassTiming]) {
        let submit = times.iter().find(|p| p.name == "submit").map_or(0.0, |p| p.ms);
        for p in times {
            let ms = if p.name == "submit" { p.ms } else { (p.ms - submit).max(0.0) };
            let k = self.0.iter().position(|(n, _)| *n == p.name).unwrap_or_else(|| {
                self.0.push((p.name, Vec::new()));
                self.0.len() - 1
            });
            let views = &mut self.0[k].1;
            views.resize(views.len().max(view + 1), Vec::new());
            views[view].push(ms);
        }
    }

    fn named(self) -> Vec<Named> {
        let one = |(name, v): (&str, _)| Named {
            name: name.into(),
            time: Time::of(v),
        };
        self.0.into_iter().map(one).collect()
    }
}

struct Bench<'a> {
    eng: Engine,
    view: wgpu::TextureView,
    size: (u32, u32),
    args: &'a SpeedArgs,
}

impl Bench<'_> {
    /// Run `each` for every camera direction with the world loaded and the
    /// picture warmed up.
    fn views(&mut self, scale: f32, toggles: Toggles, mut each: impl FnMut(&mut Self)) {
        let base = self.eng.settings.internal_size(self.size).1 as f32 / self.size.1 as f32;
        self.eng.renderer.fixed_scale = Some(base * scale);
        self.eng.toggles = toggles;
        let n = self.args.views.max(1);
        for v in 0..n {
            self.eng.camera.yaw = std::f32::consts::TAU * v as f32 / n as f32;
            self.eng.camera.pitch = if v % 2 == 0 { -0.14 } else { 0.05 };
            self.eng.settle(300.0);
            self.eng.reset_history = true;
            for i in 0..4 {
                self.draw(i);
                self.eng.renderer.wait();
            }
            each(self);
        }
    }

    fn draw(&mut self, i: u32) {
        let input = self.eng.frame_input(i as f32 / 60.0, false);
        self.eng.renderer.render(&self.view, self.size, &input);
    }

    fn whole_frames(&mut self, scale: f32, toggles: Toggles) -> Time {
        let frames = self.args.frames;
        let mut ms = Vec::new();
        self.views(scale, toggles, |b| {
            let frame = |i| {
                let t = Instant::now();
                b.draw(i);
                b.eng.renderer.wait();
                t.elapsed().as_secs_f64() * 1e3
            };
            ms.push((0..frames).map(frame).collect());
        });
        Time::of(ms)
    }

    /// Frames queued as in play (two in flight), best direction-by-direction
    /// average of short bursts.
    fn queued_frames(&mut self) -> f64 {
        let mut total = 0.0;
        self.views(1.0, Toggles::default(), |b| {
            let burst = 10;
            let best = (0..(b.args.frames / burst).max(1))
                .map(|_| {
                    let t = Instant::now();
                    (0..burst).for_each(|i| b.draw(i));
                    b.eng.renderer.wait();
                    t.elapsed().as_secs_f64() * 1e3 / burst as f64
                })
                .fold(f64::INFINITY, f64::min);
            total += best;
        });
        total / self.args.views.max(1) as f64
    }

    /// Frames with `many` people walking on the spot in rows before the
    /// camera, in the real light or `drawn`, at a traced `scale`. Posing
    /// them counts too. With `passes`, those are timed instead.
    fn people(
        &mut self,
        made: &[voxel_api::people::Made],
        (many, drawn, scale): (u32, bool, f32),
        mut passes: Option<&mut PassTimes>,
    ) -> Time {
        let (frames, mut ms, mut meshes) = (self.args.frames, Vec::new(), Vec::new());
        // The drawn look as a game gets it, with the soft shadows under feet.
        let look = voxel_api::lighting::Lighting {
            figure_light: voxel_api::lighting::FigureLight::Toon,
            ..Default::default()
        };
        let drawn_as = look.params().expect("the default drawn look");
        let light = &mut self.eng.renderer.light;
        let before = (light.toon, light.contact);
        (light.toon, light.contact) = if drawn { (1.0, drawn_as.contact_shadow) } else { (0.0, 0.0) };
        self.eng.renderer.split_passes = passes.is_some();
        let mut view = 0;
        self.views(scale, Toggles::default(), |b| {
            let frame = |i| {
                let t = Instant::now();
                let people = crowd(made, many, i as f32 * 0.12, &b.eng.camera);
                crate::people_draw::show(&mut b.eng.renderer, &people, &mut meshes);
                b.draw(i);
                b.eng.renderer.wait();
                let ms = t.elapsed().as_secs_f64() * 1e3;
                if let Some(p) = passes.as_deref_mut().filter(|_| i >= 3) {
                    p.add(view, b.eng.renderer.split_times());
                }
                ms
            };
            // The first frames upload and start afresh.
            ms.push((0..frames + 3).map(frame).skip(3).collect());
            view += 1;
        });
        self.eng.renderer.split_passes = false;
        crate::people_draw::show(&mut self.eng.renderer, &[], &mut meshes);
        let light = &mut self.eng.renderer.light;
        (light.toon, light.contact) = before;
        Time::of(ms)
    }

    /// Frames with `many` of one effect playing side by side.
    fn effects(&mut self, flare: &voxel_flare::Flare, many: u32) -> Time {
        use voxel_flare::Frame;
        let (frames, mut ms) = (self.args.frames, Vec::new());
        let aspect = self.size.0 as f32 / self.size.1 as f32;
        self.views(1.0, Toggles::default(), |b| {
            // A loop in full swing, what ends at its fullest.
            let start = if flare.loops {
                flare.tail().min(8.0)
            } else {
                flare.length().unwrap_or(1.0) * 0.35
            };
            let frame = |i: u32| {
                let mut f = Frame::default();
                play_ahead(flare, many, start + i as f64 / 120.0, &b.eng.camera, aspect, &mut f);
                f.finish();
                b.eng.set_flares(&f, aspect);
                let t = Instant::now();
                b.draw(i);
                b.eng.renderer.wait();
                t.elapsed().as_secs_f64() * 1e3
            };
            ms.push((0..frames + 3).map(frame).skip(3).collect());
        });
        self.eng.set_flares(&Frame::default(), aspect);
        Time::of(ms)
    }

    fn passes(&mut self) -> Vec<Named> {
        let mut all = PassTimes::default();
        let mut view = 0;
        self.views(1.0, Toggles::default(), |b| {
            b.eng.renderer.split_passes = true;
            for i in 0..b.args.frames {
                b.draw(i);
                b.eng.renderer.wait();
                all.add(view, b.eng.renderer.split_times());
            }
            view += 1;
            b.eng.renderer.split_passes = false;
        });
        all.named()
    }
}

pub fn run(common: &Common, args: &SpeedArgs) -> i32 {
    if args.scales.is_empty() || args.scales.iter().any(|s| !(0.1..=1.0).contains(s)) {
        eprintln!("speed: --scales must be numbers from 0.1 to 1, for example 1,0.8,0.6");
        return 1;
    }
    let ctx = match pollster::block_on(GpuContext::new(&GpuContext::instance(), None)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("speed: {e}");
            return 2;
        }
    };
    let scenes = args.scenes.clone().unwrap_or_else(|| Scene::ALL.to_vec());
    let Some(&first) = scenes.first() else {
        eprintln!("speed: --scenes is empty");
        return 1;
    };
    let gpu = ctx.summary().name;
    let machine = MachineInfo::gather();
    let settings = common.settings();
    let size = (args.width, args.height);
    let internal = settings.internal_size(size);
    println!(
        "speed on {gpu} ({}), preset {}, {}x{} traced, {}x{} on screen",
        machine.chip, common.preset, internal.0, internal.1, size.0, size.1
    );
    let steps = (!args.no_calibration).then(|| run_calibration_quick(&ctx, common.volume));
    if let Some(s) = steps {
        println!("ray steps: {:.1} M/ms coherent, {:.1} incoherent", s[0], s[1]);
    }

    let workers = common.workers(&settings);
    let eng = Engine::new(ctx, settings, first, common.pool_scale, FORMAT, size, workers);
    let view = eng.renderer.offscreen_target(size).create_view(&Default::default());
    let mut b = Bench { eng, view, size, args };
    let mut out = Vec::new();
    for (i, &scene) in scenes.iter().enumerate() {
        if i > 0 {
            b.eng.set_scene(scene);
        }
        let t = Instant::now();
        if b.eng.settle(600.0).is_none() {
            eprintln!("speed: {scene} did not finish loading in 10 minutes");
            return 1;
        }
        let settle_s = t.elapsed().as_secs_f64();
        let frames: Vec<(f32, Time)> = args.scales.iter().map(|&s| (s, b.whole_frames(s, Toggles::default()))).collect();
        let streaming_frames_ms = b.queued_frames();
        let passes = b.passes();
        let variants: Vec<Named> = if args.variants {
            VARIANTS
                .iter()
                .map(|(name, apply)| {
                    let mut t = Toggles::default();
                    apply(&mut t);
                    Named {
                        name: (*name).into(),
                        time: b.whole_frames(1.0, t),
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let people = if i == 0 && !args.people.is_empty() {
            match crowd_made() {
                Ok(made) => {
                    let mut out = Vec::new();
                    for &scale in &args.scales {
                        for &n in &args.people {
                            for drawn in [false, true].into_iter().filter(|d| n > 0 || !d) {
                                out.push(Named {
                                    name: format!("{n} smooth people{} at {scale:.1}x", if drawn { ", drawn" } else { "" }),
                                    time: b.people(&made, (n, drawn, scale), None),
                                });
                            }
                        }
                    }
                    let most = args.people.iter().copied().max().unwrap_or(0);
                    let mut passes = PassTimes::default();
                    b.people(&made, (most, true, 1.0), Some(&mut passes));
                    out.extend(passes.named().into_iter().map(|p| Named {
                        name: format!("{most} drawn: {}", p.name),
                        ..p
                    }));
                    out
                }
                Err(e) => {
                    eprintln!("speed: {e}");
                    return 1;
                }
            }
        } else {
            Vec::new()
        };
        let mut effects = Vec::new();
        for ask in args.effects.iter().filter(|_| i == 0) {
            let (flare, many) = match ready_effect(ask) {
                Ok(e) => e,
                Err(e) => {
                    eprintln!("speed: {e}");
                    return 1;
                }
            };
            let name = ask.split(':').next().unwrap_or(ask);
            effects.push(Named {
                name: format!("{many} {name}"),
                time: b.effects(&flare, many),
            });
        }
        let variants = variants.into_iter().chain(people).chain(effects).collect();
        let s = SceneSpeed {
            scene: scene.to_string(),
            scale_for_60: scale_for(&frames, FRAME_BUDGET_MS),
            frames,
            streaming_frames_ms,
            passes,
            variants,
            settle_s,
        };
        print_scene(&s);
        out.push(s);
    }
    let result = SpeedResult {
        commit: crate::results::COMMIT.into(),
        gpu,
        chip: machine.chip,
        preset: common.preset.to_string(),
        output: [size.0, size.1],
        internal: [internal.0, internal.1],
        million_steps_per_ms: steps,
        scenes: out,
        memory_mb: machine::footprint_mb(),
    };
    if let Some(m) = result.memory_mb {
        println!("\nmemory: {m:.0} MB");
    }
    if let Some(path) = &args.out {
        let json = serde_json::to_string_pretty(&result).expect("plain data");
        if let Err(e) = std::fs::write(path, json) {
            eprintln!("speed: could not write {}: {e}", path.display());
            return 1;
        }
        println!("saved {}", path.display());
    }
    0
}

fn print_scene(s: &SceneSpeed) {
    println!("\n== {} (loaded in {:.1} s) ==", s.scene, s.settle_s);
    for (scale, t) in &s.frames {
        println!(
            "frame at {scale:.2}x: {:>7.2} ms (median {:.2}, slowest direction {:.2})",
            t.fast, t.median, t.worst
        );
    }
    println!(
        "queued frames: {:.2} ms each = {:.0} fps",
        s.streaming_frames_ms,
        1000.0 / s.streaming_frames_ms
    );
    match s.scale_for_60 {
        Some(x) => println!("holds 60 fps in every direction at {x:.2}x"),
        None => println!("does not hold 60 fps in every direction at any measured scale"),
    }
    for p in &s.passes {
        println!("  {:<12} {:>7.2} ms (median {:.2})", p.name, p.time.fast, p.time.median);
    }
    for v in &s.variants {
        println!("  {:<32} {:>7.2} ms (median {:.2})", v.name, v.time.fast, v.time.median);
    }
}

fn load(paths: &[PathBuf]) -> Result<Vec<SpeedResult>, String> {
    paths
        .iter()
        .map(|p| {
            let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))
        })
        .collect()
}

/// Best run of each value over several results of one version: (scene,
/// what) and ms, in the order first seen.
fn best(results: &[SpeedResult]) -> Vec<((String, String), f64)> {
    let mut rows: Vec<((String, String), f64)> = Vec::new();
    let mut add = |scene: &str, what: String, ms: f64| {
        let key = (scene.to_string(), what);
        match rows.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => *v = v.min(ms),
            None => rows.push((key, ms)),
        }
    };
    for s in results.iter().flat_map(|r| &r.scenes) {
        for (scale, t) in &s.frames {
            add(&s.scene, format!("frame at {scale:.1}x"), t.fast);
        }
        add(&s.scene, "queued frame".into(), s.streaming_frames_ms);
        for p in &s.passes {
            add(&s.scene, p.name.clone(), p.time.fast);
        }
    }
    rows
}

/// Markdown table of the best runs, so it reads well in a GitHub summary.
fn compare_table(before: &[SpeedResult], after: &[SpeedResult]) -> String {
    use std::fmt::Write;
    let old = best(before);
    let mut s = String::from("| scene | what | before ms | after ms | change |\n|---|---|---:|---:|---:|\n");
    for ((scene, what), new) in best(after) {
        let Some((_, was)) = old.iter().find(|(k, _)| *k == (scene.clone(), what.clone())) else {
            let _ = writeln!(s, "| {scene} | {what} | new | {new:.2} | |");
            continue;
        };
        let _ = writeln!(
            s,
            "| {scene} | {what} | {was:.2} | {new:.2} | {:+.2} ({:+.0}%) |",
            new - was,
            (new / was.max(1e-6) - 1.0) * 100.0
        );
    }
    s
}

pub fn compare(args: &CompareArgs) -> i32 {
    match (load(&args.before), load(&args.after)) {
        (Ok(b), Ok(a)) => {
            print!("{}", compare_table(&b, &a));
            0
        }
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("speed-compare: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ms: f64) -> Time {
        Time {
            fast: ms,
            median: ms,
            worst: ms,
        }
    }

    fn result(ms: f64) -> SpeedResult {
        SpeedResult {
            commit: "x".into(),
            gpu: "g".into(),
            chip: "c".into(),
            preset: "m1".into(),
            output: [2, 2],
            internal: [1, 1],
            million_steps_per_ms: None,
            scenes: vec![SceneSpeed {
                scene: "city".into(),
                frames: vec![(1.0, t(ms))],
                streaming_frames_ms: ms,
                scale_for_60: None,
                passes: vec![],
                variants: vec![],
                settle_s: 0.0,
            }],
            memory_mb: None,
        }
    }

    #[test]
    fn scale_for_60_is_between_the_measured_ones() {
        let f = [(1.0, t(20.0)), (0.8, t(14.0)), (0.6, t(9.0))];
        assert!((scale_for(&f, 17.0).unwrap() - 0.9).abs() < 1e-6);
        assert_eq!(scale_for(&f, 25.0), Some(1.0));
        assert_eq!(scale_for(&f, 5.0), None);
    }

    #[test]
    fn compare_takes_the_best_run_of_each_side() {
        let s = compare_table(&[result(10.0), result(12.0)], &[result(9.0), result(5.0)]);
        assert!(s.contains("| city | frame at 1.0x | 10.00 | 5.00 | -5.00 (-50%) |"), "{s}");
    }

    #[test]
    fn times_take_the_fast_end() {
        let v = Time::of(vec![(0..100).rev().map(f64::from).collect(), vec![30.0; 5], vec![]]);
        assert_eq!((v.fast, v.median, v.worst), (20.0, 40.0, 30.0));
    }
}
