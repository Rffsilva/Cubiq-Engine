//! Photographs effects one by one, alone and filling the picture, so that a
//! program can hold them against pictures of real fire, smoke or lightning.
//! `cargo run --release -p voxel-render --example flare_photo -- OUT_DIR [effect.flare ...]
//! [--size 448] [--at 0.1,0.3,0.6] [--night|--day|--floor|--black|--white] [--film 15] [--outdoors]`
//! Effects with a `light` line are taken by night, others by day, unless told.
//! `--outdoors` puts ground under the effect and hills behind it, out of focus.
//! `--black` and `--white` are plain: from the two, a program can cut the effect
//! out and lay it over any photo.
//! `--film` keeps the eye still and takes that many pictures a second, three
//! seconds of a loop or the whole of what ends: for measuring how it moves.
//! `--work 4` draws large lifelike effects as coarse as an M1 would
//! (`Settings::effects_work`); most to see with a large `--size`.
//! Without files: every ready effect. `--at`: shares of each effect's length.
//! Writes OUT_DIR/NAME-K.png and prints name, picture, seconds, shapes.

use std::path::{Path, PathBuf};

use glam::{DVec3, Vec3};
use voxel_flare::{Dummy, Frame, Play, Screen, View};
use voxel_render::GpuContext;
use voxel_render::flare::{Backdrop, FlarePass};

fn view(at: DVec3, far: f64, down: f32) -> View {
    // From the side and a little above, as a camera would watch a fight.
    let forward = Vec3::new(0.0, -down, -1.0).normalize();
    let right = Vec3::X;
    View {
        eye: at - forward.as_dvec3() * far,
        forward,
        right,
        up: right.cross(forward),
        hfov: 0.9,
        aspect: 1.0,
    }
}

/// The eye that sees nearly all of what a moment draws.
fn fit(draw: &dyn Fn(&View) -> Frame, inside: bool) -> Option<View> {
    let mut down = 0.12;
    let mut v = view(DVec3::new(0.5, 1.0, 0.0), 12.0, down);
    for round in 0..4 {
        let f = draw(&v);
        // Shapes' middles and reach, seen by how much of them there is.
        let mut xs = Vec::new();
        let glow = |q: &voxel_flare::Quad| q.shape == voxel_flare::Shape::Glow as u32;
        let only_glow = f.quads.iter().all(glow);
        for q in &f.quads {
            if q.body[3].max(q.core[3]) < 0.05 || q.eaten > 0.95 || (glow(q) && !only_glow) {
                continue;
            }
            for c in q.corner {
                xs.push(v.eye + DVec3::new(c[0] as f64, c[1] as f64, c[2] as f64));
            }
        }
        if xs.is_empty() {
            return None;
        }
        let along = |axis: Vec3| {
            let mut s: Vec<f64> = xs.iter().map(|p| p.dot(axis.as_dvec3())).collect();
            s.sort_by(f64::total_cmp);
            let cut = s.len() / 25;
            (s[cut], s[s.len() - 1 - cut])
        };
        let ((x0, x1), (y0, y1), (z0, z1)) = (along(v.right), along(v.up), along(v.forward));
        // What lies flat is looked down on.
        if round == 0 && y1 - y0 < 0.45 * (x1 - x0) && z1 - z0 > 0.7 * (x1 - x0) {
            down = 0.75;
            v = view(DVec3::new(0.5, 1.0, 0.0), 12.0, down);
            continue;
        }
        let middle = v.right.as_dvec3() * (x0 + x1) * 0.5 + v.up.as_dvec3() * (y0 + y1) * 0.5 + v.forward.as_dvec3() * (z0 + z1) * 0.5;
        let half = ((x1 - x0).max(y1 - y0) * 0.5).max(0.15);
        v = view(
            middle,
            half * if inside {
                0.5
            } else if down > 0.5 {
                0.72
            } else {
                1.15
            } / (v.hfov as f64 * 0.5).tan()
                + (z1 - z0) * 0.5,
            down,
        );
    }
    Some(v)
}

/// Out of focus behind the effect: sky over ground, by day or by night.
fn sky(size: u32, day: bool, down: bool) -> Vec<u8> {
    let (top, low, ground) = if day {
        ([118.0, 146.0, 182.0], [196.0, 206.0, 214.0], [104.0, 100.0, 88.0])
    } else {
        ([7.0, 8.0, 14.0], [22.0, 21.0, 30.0], [9.0, 8.0, 9.0])
    };
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    // A film's grain: nothing a camera sees is perfectly even.
    let mut roll = 1u32;
    for y in 0..size {
        let v = y as f32 / size as f32;
        let up = (v / 0.72).min(1.0);
        // Looking down there is only ground.
        let k = if down { 0.7 + 0.3 * v } else { ((v - 0.72) / 0.1).clamp(0.0, 1.0) };
        for _ in 0..size {
            roll = roll.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let grain = (roll >> 24) as f32 / 255.0 * 5.0 - 2.5;
            let c = |i: usize| {
                let sky: f32 = top[i] + (low[i] - top[i]) * up;
                (sky + (ground[i] - sky) * k + grain) as u8
            };
            out.extend([c(0), c(1), c(2), 255]);
        }
    }
    out
}

/// Smooth noise, 0 to 1.
fn noise(x: f32, y: f32) -> f32 {
    let at = |i: f32, j: f32| {
        let h = (i as i32 as u32).wrapping_mul(0x9e37_79b1) ^ (j as i32 as u32).wrapping_mul(0x85eb_ca77);
        let h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        ((h ^ (h >> 13)) & 0xffff) as f32 / 65535.0
    };
    let (i, j) = (x.floor(), y.floor());
    let s = |v: f32| v * v * (3.0 - 2.0 * v);
    let (u, v) = (s(x - i), s(y - j));
    let row = |j: f32| at(i, j) + (at(i + 1.0, j) - at(i, j)) * u;
    row(j) + (row(j + 1.0) - row(j)) * v
}

/// Several sizes of noise in one.
fn rough(x: f32, y: f32) -> f32 {
    (0..4)
        .map(|k| noise(x * (1 << k) as f32, y * (1 << k) as f32 + 7.3 * k as f32) / (2 << k) as f32)
        .sum()
}

/// A plain place out of doors as this eye sees it: ground at `floor`, hills, sky.
fn outdoors(size: u32, day: bool, v: &View, floor: f64) -> Vec<u8> {
    let (top, low, hill, soil, grass) = if day {
        (
            [104.0, 136.0, 178.0],
            [200.0, 208.0, 214.0],
            [112.0, 126.0, 132.0],
            [128.0, 114.0, 92.0],
            [88.0, 96.0, 64.0],
        )
    } else {
        (
            [6.0, 7.0, 13.0],
            [24.0, 23.0, 32.0],
            [9.0, 10.0, 14.0],
            [17.0, 15.0, 14.0],
            [10.0, 12.0, 10.0],
        )
    };
    let mix = |a: [f32; 3], b: [f32; 3], k: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k.clamp(0.0, 1.0));
    let wide = (v.hfov * 0.5).tan();
    let high = (v.eye.y - floor).max(0.05) as f32;
    let mut roll = 1u32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let s = |p: u32| (p as f32 + 0.5) / size as f32 * 2.0 - 1.0;
            let d = (v.forward + v.right * s(x) * wide - v.up * s(y) * wide).normalize();
            let ridge = 0.02 + 0.09 * rough(d.x * 3.0 + 5.0, 1.0);
            let c = if d.y < 0.0 {
                let far = high / -d.y;
                let (gx, gz) = (v.eye.x as f32 + d.x * far, v.eye.z as f32 + d.z * far);
                let g = mix(soil, grass, rough(gx * 0.35, gz * 0.35) * 3.0 - 1.0);
                // What is finer than a dot at that distance is left out.
                let fine = (1.0 - far * 0.02).max(0.0);
                let g = g.map(|c| c * (1.0 + fine * 0.7 * (rough(gx * 3.0, gz * 3.0) - 0.47)));
                mix(g, hill, 1.0 - (-far / (high * 40.0)).exp())
            } else {
                let sky = mix(low, top, d.y * 1.8 + 0.25 * (rough(d.x * 2.0, d.y * 6.0) - 0.47));
                mix(hill, sky, (d.y - ridge) / 0.012 + 0.5)
            };
            roll = roll.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let grain = (roll >> 24) as f32 / 255.0 * 5.0 - 2.5;
            out.extend(c.map(|c| (c + grain) as u8));
            out.push(255);
        }
    }
    out
}

/// How low what is seen reaches: the ground is there, or at the root.
fn lowest(f: &Frame, v: &View) -> f64 {
    let mut ys: Vec<f64> = (f.quads.iter())
        .filter(|q| q.shape != voxel_flare::Shape::Glow as u32 && q.body[3].max(q.core[3]) > 0.2 && q.eaten < 0.7)
        .map(|q| v.eye.y + q.corner.iter().map(|c| c[1] as f64).sum::<f64>() * 0.25)
        .collect();
    ys.sort_by(f64::total_cmp);
    let low = ys.get(ys.len() / 25).copied().unwrap_or(0.0);
    if low < -0.8 { low * 1.6 } else { 0.0 }
}

fn save(path: &Path, size: u32, rgba: &[u8]) {
    let mut e = png::Encoder::new(std::fs::File::create(path).expect("create"), size, size);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_compression(png::Compression::Fast);
    e.write_header().expect("png").write_image_data(rgba).expect("png");
}

fn main() {
    let (mut files, mut size, mut place) = (Vec::new(), 448u32, String::new());
    let mut film = None;
    let mut work = None;
    let mut open_air = false;
    let mut at = vec![0.08, 0.2, 0.4, 0.65];
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--size" => size = args.next().and_then(|v| v.parse().ok()).expect("--size PIXELS"),
            "--at" => {
                let list = args.next().expect("--at 0.1,0.5");
                at = list.split(',').map(|v| v.parse().expect("a share")).collect();
            }
            "--outdoors" => open_air = true,
            "--work" => work = args.next().and_then(|v| v.parse::<f32>().ok()),
            "--film" => film = args.next().and_then(|v| v.parse::<f64>().ok()),
            "--floor" | "--night" | "--day" | "--black" | "--white" => place = a,
            _ => files.push(PathBuf::from(a)),
        }
    }
    assert!(!files.is_empty(), "say where the pictures go");
    let out = files.remove(0);
    std::fs::create_dir_all(&out).expect("output folder");
    let find = |n: &str| voxel_flare::BUILTIN.iter().find(|(m, _)| *m == n).map(|(_, t)| (*t).to_string());
    let texts: Vec<(String, String)> = if files.is_empty() {
        voxel_flare::BUILTIN.iter().map(|(n, t)| ((*n).into(), (*t).into())).collect()
    } else {
        let name = |p: &PathBuf| p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        files
            .iter()
            .map(|p| (name(p), std::fs::read_to_string(p).expect("an effect")))
            .collect()
    };
    let ctx = wait(GpuContext::new(&GpuContext::instance(), None)).expect("a GPU");
    let skies = [false, true].map(|day| [sky(size, day, false), sky(size, day, true)]);
    let paper: Vec<u8> = (0..size * size)
        .flat_map(|i| [238 - (i / size * 14 / size) as u8, 241, 243, 255])
        .collect();
    let v = if place == "--white" { 255 } else { 0 };
    let plain: Vec<u8> = (0..size * size).flat_map(|_| [v, v, v, 255]).collect();
    let mut pass = FlarePass::new(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);
    if let Some(w) = work {
        pass.lifelike_work = w;
    }
    for (name, text) in &texts {
        let flare = match voxel_flare::parse_with(text, &find) {
            Ok(f) => f,
            Err(e) => {
                println!("{name}\terror\t{e:?}");
                continue;
            }
        };
        let lit = flare.lines.iter().any(|l| l.kind == voxel_flare::Kind::Light);
        let day = place == "--day" || (place.is_empty() && !lit);
        let long = flare.length().unwrap_or(2.0);
        // How it is photographed is noted in the effect, or in what it uses.
        let noted = |what: &str| {
            let used = |l: &str| Some(find(l.split(" use ").nth(1)?.split_whitespace().next()?)?.contains(what));
            text.contains(what) || text.lines().any(|l| used(l) == Some(true))
        };
        let (inside, white) = (noted("// inside"), noted("// before white"));
        let shares: Vec<f64> = match film {
            Some(fps) => {
                let whole = if flare.loops { flare.seconds } else { long };
                let seconds = if flare.loops { 3.0 } else { long.min(8.0) };
                (0..(seconds * fps) as u32).map(|i| f64::from(i) / fps / whole).collect()
            }
            None => at.clone(),
        };
        // A film's eye is set by its middle picture and does not move.
        let mut eye: Option<View> = None;
        for (k, share) in shares.iter().enumerate() {
            // A loop is taken once it is in full swing.
            let now = if flare.loops {
                flare.tail().min(8.0) + flare.seconds * share
            } else {
                long * share
            };
            let draw_at = |now: f64, v: &View| {
                let mut f = Frame::default();
                voxel_flare::play(&flare, &Play::default(), now, v, &Dummy, &mut f);
                f.screen = Screen::default();
                f.finish();
                f
            };
            let draw = |v: &View| draw_at(now, v);
            // Snow and rain are all round the one who looks: `// inside`.
            let seen = if film.is_none() {
                fit(&draw, inside)
            } else {
                if eye.is_none() {
                    let middle = if flare.loops { now } else { long * 0.4 };
                    eye = fit(&|v: &View| draw_at(middle, v), inside);
                }
                eye
            };
            let Some(v) = seen else {
                println!("{name}\tempty\t{now:.3}\t0");
                continue;
            };
            let f = draw(&v);
            let land = (open_air && !white).then(|| outdoors(size, day, &v, lowest(&f, &v)));
            let back = if place == "--floor" {
                Backdrop::Floor(0.0)
            } else if place == "--black" || place == "--white" {
                Backdrop::Image(&plain)
            } else if let Some(land) = &land {
                Backdrop::Image(land)
            } else {
                Backdrop::Image(if white {
                    &paper
                } else {
                    &skies[usize::from(day)][usize::from(v.forward.y < -0.5)]
                })
            };
            let img = pass.picture(&ctx, &f, &v, (size, size), back);
            let file = format!("{name}-{k}.png");
            save(&out.join(&file), size, &img);
            println!("{name}\t{file}\t{now:.3}\t{}", f.quads.len());
        }
    }
}

/// Wait for a future that wgpu resolves at once on native.
fn wait<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}
