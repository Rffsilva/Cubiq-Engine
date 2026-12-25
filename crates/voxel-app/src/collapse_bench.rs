//! `cubiq bench-collapse`: how fast a machine draws a town while it falls.
//! Houses stand in rows before the camera; all of them come down within a
//! few seconds, as `game.collapse` does it, while frames are drawn as fast
//! as they go. Works on wall-clock time, like `cubiq speed`.

use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use clap::Args;
use glam::DVec3;
use voxel_api::collapse::{Collapse, CollapseSpec, Plan, over_after};
use voxel_api::ops::EditOp;
use voxel_api::{Session, SessionConfig};
use voxel_core::coords::WorldPos;
use voxel_render::GpuContext;

use crate::Common;
use crate::engine::Engine;
use crate::headless::FORMAT;
use crate::ruins::{Building, Ruins, cube};

#[derive(Args, Debug, Clone)]
pub struct CollapseBenchArgs {
    /// Houses that fall.
    #[arg(long, default_value_t = 50)]
    pub houses: usize,
    /// Within this many seconds.
    #[arg(long, default_value_t = 5.0)]
    pub seconds: f64,
    /// Picture size on screen.
    #[arg(long, default_value_t = 2560)]
    pub width: u32,
    #[arg(long, default_value_t = 1600)]
    pub height: u32,
    /// Pieces each house breaks into.
    #[arg(long, default_value_t = voxel_api::collapse::USUAL_PIECES)]
    pub pieces: u16,
    /// How much dust.
    #[arg(long, default_value_t = 1.0)]
    pub dust: f64,
    /// Also say how it went, half a second at a time.
    #[arg(long)]
    pub steps: bool,
    /// Time each pass on its own instead, standing and at the height of it.
    #[arg(long)]
    pub passes: bool,
    /// Stop the fall this many seconds in and measure that moment, with
    /// nothing else going on.
    #[arg(long)]
    pub hold: Option<f64>,
    /// Traced resolution, relative to the preset's.
    #[arg(long, default_value_t = 1.0)]
    pub scale: f32,
}

/// Size of a house's box, metres.
const HOUSE: DVec3 = DVec3::new(7.0, 9.5, 8.0);
/// Seconds from the order to the fall, as in a game.
const AHEAD: f64 = 0.4;

fn corner(i: usize, across: usize) -> DVec3 {
    DVec3::new((i % across) as f64 * 11.0, 0.0, (i / across) as f64 * 12.0)
}

/// Two storeys of 25 cm walls with windows, floors and a stepped roof.
fn house(at: DVec3) -> Vec<EditOp> {
    let shape = |a: [f64; 3], b: [f64; 3]| {
        let (a, b) = (at + DVec3::from_array(a), at + DVec3::from_array(b));
        serde_json::json!({"kind": "box", "min": a.to_array(), "max": b.to_array()})
    };
    let fill = |a, b, m: &str| serde_json::json!({"op": "fill", "shape": shape(a, b), "material": m});
    let carve = |a, b| serde_json::json!({"op": "carve", "shape": shape(a, b)});
    let mut ops = vec![
        fill([0.0; 3], [7.0, 6.0, 8.0], "brick_red"),
        carve([0.25, 0.0, 0.25], [6.75, 2.75, 7.75]),
        carve([0.25, 3.0, 0.25], [6.75, 5.75, 7.75]),
        carve([3.0, 0.0, 0.0], [4.0, 2.2, 0.25]),
    ];
    for storey in [1.0, 4.0] {
        for k in [0.0, 4.0] {
            ops.push(carve([1.0 + k, storey, 0.0], [2.0 + k, storey + 1.2, 8.0]));
            ops.push(carve([0.0, storey, 1.5 + k], [7.0, storey + 1.2, 2.5 + k]));
        }
    }
    for k in 0..7 {
        let k = k as f64 * 0.5;
        ops.push(fill([k, 6.0 + k, 0.0], [7.0 - k, 6.5 + k, 8.0], "roof"));
    }
    ops.into_iter()
        .map(|o| serde_json::from_value(o).expect("the house is written right"))
        .collect()
}

/// Times in order, to ask for a share of them.
fn at(sorted: &[f64], share: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * share) as usize]
}

pub fn run(common: &Common, args: &CollapseBenchArgs) -> i32 {
    match measure(common, args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("bench-collapse: {e}");
            1
        }
    }
}

fn measure(common: &Common, args: &CollapseBenchArgs) -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("cubiq-bench-collapse-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let done = town(common, args, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    done
}

fn town(common: &Common, args: &CollapseBenchArgs, dir: &std::path::Path) -> Result<(), String> {
    let say = |e: voxel_api::ApiError| e.message;
    let mut s = Session::new(SessionConfig {
        projects_root: Some(dir.to_path_buf()),
    });
    s.project_create("town", None, "").map_err(say)?;
    s.world_create("town", "flat", &serde_json::json!({"height": 0}), 1, "", true)
        .map_err(say)?;
    let across = ((args.houses as f64).sqrt() * 1.4).ceil().max(1.0) as usize;
    for i in 0..args.houses {
        s.edit("bench", &house(corner(i, across)), None).map_err(say)?;
    }
    let (_, source, edits) = s.world_source().map_err(say)?;
    let strengths = s.strengths(&Default::default()).map_err(say)?;

    let ctx = pollster::block_on(GpuContext::new(&GpuContext::instance(), None)).map_err(|e| e.to_string())?;
    let gpu = ctx.summary().name;
    let settings = common.settings();
    let size = (args.width, args.height);
    let internal = settings.internal_size(size);
    let workers = common.workers(&settings);
    let mut eng = Engine::with_source(ctx, settings, source, edits, common.pool_scale, FORMAT, size, workers);
    eng.renderer.fixed_scale = Some(internal.1 as f32 / size.1 as f32 * args.scale);
    let middle = across as f64 * 5.5;
    eng.camera.pos = WorldPos::from_metres(DVec3::new(middle, 5.0, -16.0));
    eng.camera.yaw = std::f32::consts::FRAC_PI_2;
    eng.camera.pitch = -0.05;
    eng.settle(300.0).ok_or("the town did not finish loading")?;
    let view = eng.renderer.offscreen_target(size).create_view(&Default::default());
    println!(
        "{} houses within {} s on {gpu}, preset {}, {}x{} traced",
        args.houses,
        args.seconds,
        common.preset,
        (internal.0 as f32 * args.scale) as u32,
        (internal.1 as f32 * args.scale) as u32
    );

    // When each gives way.
    let start = |i: usize| AHEAD + 1.0 + i as f64 * args.seconds / args.houses.max(1) as f64;
    let end = start(args.houses) + over_after(HOUSE.y);
    let mut ruins = Ruins::default();
    let mut plans: Vec<Option<Receiver<voxel_api::ApiResult<Plan>>>> = (0..args.houses).map(|_| None).collect();
    let mut told: Vec<Option<voxel_api::collapse::Told>> = (0..args.houses).map(|_| None).collect();
    let mut fallen = vec![false; args.houses];
    let palette = |m: &str| s.materials().resolve("material", &m.into()).ok();
    let concrete = palette("concrete").ok_or("no concrete")?;
    let (mut still, mut falling, mut cpu, mut most) = (Vec::new(), Vec::new(), Vec::new(), 0);
    for i in 0..20 {
        let input = eng.frame_input(i as f32 / 60.0, false);
        eng.renderer.render(&view, size, &input);
    }
    eng.renderer.wait();
    let mut steps = Vec::new();
    let mut passes = std::collections::BTreeMap::<&'static str, [Vec<f64>; 2]>::new();
    let t0 = Instant::now();
    let mut last = t0;
    loop {
        let begin = Instant::now();
        let real = (begin - t0).as_secs_f64();
        let t = real.min(args.hold.unwrap_or(f64::MAX));
        if real > args.hold.map_or(end, |h| h + 6.0) {
            break;
        }
        for i in 0..args.houses {
            let (at, id) = (corner(i, across), i as u32 + 1);
            if plans[i].is_none() && t >= start(i) - AHEAD {
                let spec = CollapseSpec {
                    min: at.to_array(),
                    max: (at + HOUSE).to_array(),
                    power: voxel_api::breaking::USUAL_POWER,
                    rubble: voxel_api::collapse::USUAL_RUBBLE,
                };
                let job = s.collapse_job(&spec, &strengths, id).map_err(say)?;
                let (tx, rx) = channel();
                std::thread::spawn(move || {
                    let _ = tx.send(job.run());
                });
                plans[i] = Some(rx);
            }
            if told[i].is_none()
                && let Some(Ok(plan)) = plans[i].as_ref().map(|p| p.try_recv())
            {
                let how = Collapse {
                    start: (start(i) / voxel_sim::DT) as u64,
                    seed: id,
                    pieces: args.pieces.clamp(1, voxel_api::collapse::MAX_PIECES),
                    up: 0.0,
                    whole: HOUSE.to_array(),
                    rubble: 0.0,
                    toward: None,
                    dust: args.dust,
                    dust_material: "concrete".into(),
                };
                let t = s.collapse_tell(plan.map_err(say)?).map_err(say)?;
                for p in &t.parts {
                    let model = s.prefab_object(&format!("#{}", p.model)).map_err(say)?.1;
                    let how = Collapse {
                        rubble: t.rubble_m,
                        ..how.clone()
                    };
                    let b = Building {
                        id,
                        foot: p.foot,
                        model,
                        how,
                    };
                    ruins.add(&eng.renderer.objects, eng.camera.pos.to_metres(), b);
                }
                told[i] = Some(t);
            }
            if !fallen[i]
                && t >= start(i)
                && let Some(what) = &told[i]
            {
                s.collapse_lower(what).map_err(say)?;
                eng.invalidate(at - 0.5, at + HOUSE + 0.5);
                fallen[i] = true;
            }
        }
        let r = &mut eng.renderer;
        ruins.keep(&mut r.objects, |id| t < start(id as usize - 1) + over_after(HOUSE.y));
        let queue = &r.ctx.queue;
        let list = ruins.show(&mut r.objects, queue, t, |o, _| cube(o, queue, concrete));
        let shown = list.len();
        most = most.max(shown);
        r.objects.set_instances(list);
        eng.update((begin - last).as_secs_f64());
        let input = eng.frame_input(t as f32, false);
        cpu.push(begin.elapsed().as_secs_f64() * 1e3);
        eng.renderer.split_passes = args.passes;
        let drawing = Instant::now();
        eng.renderer.render(&view, size, &input);
        let ordered = drawing.elapsed().as_secs_f64() * 1e3;
        eng.renderer.wait();
        let peak = match args.hold {
            Some(h) => real > h + 3.0,
            None => t > 1.0 + args.seconds * 0.5 && t < 1.5 + args.seconds,
        };
        if args.passes && (t < 0.9 || peak) {
            let times = eng.renderer.split_times();
            let submit = times.iter().find(|p| p.name == "submit").map_or(0.0, |p| p.ms);
            let mut note = |name: &'static str, ms: f64| passes.entry(name).or_default()[usize::from(peak)].push(ms);
            note("(orders)", ordered);
            for p in times.iter().filter(|p| p.name != "submit") {
                note(p.name, (p.ms - submit).max(0.0));
            }
        }
        let ms = begin.elapsed().as_secs_f64() * 1e3;
        if t < 0.9 {
            still.push(ms);
        } else if args.hold.is_none_or(|h| real > h + 3.0) {
            falling.push(ms);
        }
        steps.push((t, ms, shown));
        last = begin;
    }
    if still.is_empty() || falling.is_empty() {
        return Err("too slow to measure: no frame was finished in time".into());
    }
    if args.hold.is_none() && !fallen.iter().all(|f| *f) {
        return Err("too slow to measure: some houses never fell".into());
    }
    for v in [&mut still, &mut falling, &mut cpu] {
        v.sort_by(f64::total_cmp);
    }
    let fits = falling.iter().filter(|ms| **ms <= 1000.0 / 60.0).count();
    println!("standing: {:.1} ms a frame", at(&still, 0.5));
    println!(
        "falling:  {:.1} ms a frame, 95 of 100 within {:.1} ms, slowest {:.1} ms; {:.0}% of {} frames within 16.7 ms",
        at(&falling, 0.5),
        at(&falling, 0.95),
        at(&falling, 1.0),
        100.0 * fits as f64 / falling.len() as f64,
        falling.len()
    );
    println!(
        "work before drawing: {:.1} ms, 95 of 100 within {:.1} ms, slowest {:.1} ms; at most {most} pieces and puffs",
        at(&cpu, 0.5),
        at(&cpu, 0.95),
        at(&cpu, 1.0)
    );
    for (name, times) in &mut passes {
        let [a, b] = times;
        a.sort_by(f64::total_cmp);
        b.sort_by(f64::total_cmp);
        if let (false, false) = (a.is_empty(), b.is_empty()) {
            println!("{name:>16}: standing {:.2} ms, falling {:.2} ms", at(a, 0.5), at(b, 0.5));
        }
    }
    if args.steps {
        for part in steps.chunk_by(|a, b| (a.0 * 2.0) as u32 == (b.0 * 2.0) as u32) {
            let mut ms: Vec<f64> = part.iter().map(|s| s.1).collect();
            ms.sort_by(f64::total_cmp);
            println!(
                "{:5.1} s: {:.1} ms, slowest {:.1} ms, {} pieces and puffs",
                part[0].0,
                at(&ms, 0.5),
                at(&ms, 1.0),
                part.iter().map(|s| s.2).max().unwrap_or(0)
            );
        }
    }
    let (used, all) = eng.renderer.objects.pool_bytes();
    println!("model pool at the end: {} of {} MB", used >> 20, all >> 20);
    Ok(())
}
