//! Contact sheets of the drawn effects, without a world: every shape as it
//! ages and vanishes, on grey and on dark, and the whole-picture effects.
//! `cargo run --release -p voxel-render --example flare_sheet -- OUT_DIR [name...]`
//! (software GPU: `WGPU_BACKEND=vulkan`). Names: a shape, `screen` or `scene`.

use std::path::Path;

use glam::{DVec3, Vec3};
use voxel_flare::{Frame, Quad, Screen, Shape, View};
use voxel_render::GpuContext;
use voxel_render::flare::{Backdrop, FlarePass};

const SHAPES: [(Shape, &str); 21] = [
    (Shape::Glow, "glow"),
    (Shape::Disc, "disc"),
    (Shape::Ring, "ring"),
    (Shape::Star, "star"),
    (Shape::Flame, "flame"),
    (Shape::Smoke, "smoke"),
    (Shape::Streak, "streak"),
    (Shape::Slash, "slash"),
    (Shape::Trail, "trail"),
    (Shape::Beam, "beam"),
    (Shape::Bolt, "bolt"),
    (Shape::Shard, "shard"),
    (Shape::Orb, "orb"),
    (Shape::Crack, "crack"),
    (Shape::Lines, "lines"),
    (Shape::Gleam, "gleam"),
    (Shape::Spray, "spray"),
    (Shape::Bubble, "bubble"),
    (Shape::Curtain, "curtain"),
    (Shape::Crust, "crust"),
    (Shape::Pool, "pool"),
];

/// Cells across a sheet, and pixels along a cell.
const COLUMNS: usize = 8;
const CELL: u32 = 240;

fn hex(h: u32, a: f32) -> [f32; 4] {
    let c = |s: u32| {
        let v = ((h >> s) & 255) as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    [c(16), c(8), c(0), a]
}

/// Each shape in colours that suit it, with sensible numbers.
fn sample(shape: Shape) -> Quad {
    let (core, body, edge) = match shape {
        Shape::Flame => (0xfff6c8, 0xffa51f, 0xe0330c),
        Shape::Smoke => (0xf4ead8, 0xb9a994, 0x6d6070),
        Shape::Star => (0xffffff, 0xffe14a, 0xff6a10),
        Shape::Slash => (0xffffff, 0x7fe3ff, 0x1f6fe8),
        Shape::Bolt => (0xffffff, 0x9fd8ff, 0x3f6dff),
        Shape::Shard => (0xd9cdb8, 0x9a8a78, 0x54484a),
        Shape::Orb => (0xffffff, 0x58c8ff, 0x1a55e0),
        Shape::Crack => (0xfff2b0, 0xff8a1c, 0x2a1518),
        Shape::Lines => (0xffffff, 0xffffff, 0xffe9b0),
        Shape::Gleam => (0xffffff, 0xfff0a0, 0xffb030),
        Shape::Beam => (0xffffff, 0x8ff0ff, 0x2a7cf0),
        Shape::Trail => (0xffffff, 0xff9ad0, 0xd83a9a),
        Shape::Spray | Shape::Bubble | Shape::Curtain | Shape::Pool => (0xffffff, 0x9ab4c0, 0x34505c),
        Shape::Crust => (0xffd050, 0xff4a08, 0x38302e),
        _ => (0xffffff, 0xffd84a, 0xf0701a),
    };
    Quad {
        core: hex(core, 1.0),
        body: hex(body, 1.0),
        edge: hex(edge, 1.0),
        shape: shape as u32,
        seed: 3.0,
        aspect: 1.0,
        rough: match shape {
            Shape::Bolt => 0.6,
            Shape::Star => 0.0,
            _ => 0.3,
        },
        points: if shape == Shape::Bolt { 3.0 } else { 0.0 },
        outline: if matches!(shape, Shape::Smoke | Shape::Shard) { 0.03 } else { 0.0 },
        ..Default::default()
    }
}

/// How long a shape is for its breadth, and how many quads bend it.
fn form(shape: Shape) -> (f32, usize) {
    match shape {
        Shape::Slash => (4.0, 24),
        Shape::Trail => (6.0, 24),
        Shape::Beam => (5.0, 1),
        Shape::Bolt => (4.0, 1),
        Shape::Streak => (8.0, 1),
        Shape::Gleam => (2.5, 1),
        Shape::Flame => (1.0 / 1.5, 1),
        _ => (1.0, 1),
    }
}

/// One shape in a square of `half` metres round `at`, on a plane 10 m off.
fn put(out: &mut Frame, q: Quad, shape: Shape, at: [f32; 2], half: f32) {
    let (long, pieces) = form(shape);
    let z = -10.0;
    let depth = 10.0 - out.quads.len() as f32 * 1.0e-4;
    if pieces > 1 {
        // A swing: an arc from lower left over the top.
        let (r0, r1) = if shape == Shape::Slash { (0.42, 0.95) } else { (0.62, 0.9) };
        for i in 0..pieces {
            let ends = [i, i + 1].map(|k| k as f32 / pieces as f32);
            let p = |u: f32, r: f32| {
                let a = 3.5 - 3.6 * u;
                [at[0] + a.cos() * r * half, at[1] + (a.sin() * r - 0.25) * half, z, 1.0]
            };
            out.quads.push(Quad {
                corner: [p(ends[0], r0), p(ends[1], r0), p(ends[1], r1), p(ends[0], r1)],
                uv: [[ends[0], 0.0], [ends[1], 0.0], [ends[1], 1.0], [ends[0], 1.0]],
                aspect: long,
                depth,
                ..q
            });
        }
        return;
    }
    let (w, h) = if long >= 1.0 { (half, half / long) } else { (half * long, half) };
    let c = |x: f32, y: f32| [at[0] + x * w, at[1] + y * h, z, 1.0];
    out.quads.push(Quad {
        corner: [c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)],
        uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        aspect: if shape == Shape::Flame { 1.5 } else { long },
        depth,
        ..q
    });
}

fn view() -> View {
    View {
        eye: DVec3::new(0.0, 1.7, 0.0),
        forward: Vec3::NEG_Z,
        right: Vec3::X,
        up: Vec3::Y,
        hfov: 1.2,
        aspect: 1.0,
    }
}

fn save(path: &Path, size: (u32, u32), rgba: &[u8]) {
    let mut e = png::Encoder::new(std::fs::File::create(path).expect("create"), size.0, size.1);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header().expect("png").write_image_data(rgba).expect("png");
    println!("{}", path.display());
}

/// Rows of cells: `quads(row, column)`.
fn sheet(rows: usize, cell: impl Fn(usize, usize) -> (Quad, Shape)) -> (Frame, (u32, u32)) {
    let size = (COLUMNS as u32 * CELL, rows as u32 * CELL);
    let metres = 2.0 * 10.0 * (view().hfov * 0.5).tan() / size.0 as f32 * CELL as f32;
    let mut f = Frame::default();
    for r in 0..rows {
        for c in 0..COLUMNS {
            let (q, shape) = cell(r, c);
            let at = [
                (c as f32 + 0.5 - COLUMNS as f32 / 2.0) * metres,
                (rows as f32 / 2.0 - r as f32 - 0.5) * metres,
            ];
            put(&mut f, q, shape, at, metres * 0.47);
        }
    }
    (f, size)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let out = std::path::PathBuf::from(args.next().unwrap_or_else(|| "flare-sheets".into()));
    let names: Vec<String> = args.collect();
    let want = |n: &str| names.is_empty() || names.iter().any(|w| w == n);
    std::fs::create_dir_all(&out).expect("output folder");
    // The view does not matter to the shapes, only to the floor.
    let ctx = wgpu_block(GpuContext::new(&GpuContext::instance(), None)).expect("a GPU");
    let mut pass = FlarePass::new(&ctx, wgpu::TextureFormat::Rgba8UnormSrgb);

    // Whole at three moments, then half and mostly eaten, then other seeds.
    let vary = |q: Quad, c: usize| Quad {
        time: [0.0, 0.12, 0.31, 0.4, 0.5, 0.6, 0.2, 0.2][c],
        eaten: [0.0, 0.0, 0.0, 0.3, 0.55, 0.8, 0.0, 0.0][c],
        seed: [3.0, 3.0, 3.0, 3.0, 3.0, 3.0, 11.0, 24.0][c],
        ..q
    };
    for (sheet_no, group) in SHAPES.chunks(4).enumerate() {
        if !names.is_empty() {
            break;
        }
        let (f, size) = sheet(8, |r, c| (vary(sample(group[r % 4].0), c), group[r % 4].0));
        // Upper half on mid grey, lower half on near black.
        let px: Vec<u8> = (0..size.0 * size.1)
            .flat_map(|i| {
                if i / size.0 < size.1 / 2 {
                    [118, 122, 128, 255]
                } else {
                    [14, 15, 22, 255]
                }
            })
            .collect();
        let img = pass.picture(&ctx, &f, &view(), size, Backdrop::Image(&px));
        save(&out.join(format!("shapes-{}.png", sheet_no + 1)), size, &img);
    }
    // One shape large, on grey: moments, ages, numbers.
    for (shape, name) in SHAPES {
        if names.is_empty() || !want(name) {
            continue;
        }
        let (f, size) = sheet(4, |r, c| {
            let q = vary(sample(shape), c);
            let q = match r {
                0 => q,
                1 => Quad {
                    outline: 0.05,
                    rough: 0.8,
                    ..q
                },
                2 => Quad { soft: 0.6, add: 1.0, ..q },
                _ => Quad {
                    rough: 0.0,
                    width: q.width + [0.05, 0.15, 0.3, 0.5, 0.1, 0.2, 0.4, 0.8][c],
                    points: [3.0, 5.0, 8.0, 14.0, 4.0, 6.0, 20.0, 30.0][c],
                    eaten: 0.0,
                    ..q
                },
            };
            (q, shape)
        });
        let img = pass.picture(&ctx, &f, &view(), size, Backdrop::Plain([0.12, 0.13, 0.15]));
        save(&out.join(format!("{name}.png")), size, &img);
    }
    if want("scene") || want("screen") {
        scenes(&ctx, &mut pass, &out, 0.0, "");
        scenes(&ctx, &mut pass, &out, 16.0, "-far");
    }
}

/// A blow in a small scene, and the same picture under each screen effect.
/// `back`: metres the eye steps back.
fn scenes(ctx: &GpuContext, pass: &mut FlarePass, out: &Path, back: f64, name: &str) {
    let size = (960u32, 540u32);
    let v = View {
        hfov: 1.4,
        eye: DVec3::new(0.0, 1.7 + back * 0.3, back),
        ..view()
    };
    let mut f = Frame::default();
    let mut add = |shape: Shape, at: [f32; 3], half: [f32; 2], flat: bool, change: &dyn Fn(&mut Quad)| {
        let eye = v.eye.as_vec3();
        let c = |x: f32, y: f32| {
            let o = if flat {
                [x * half[0], 0.0, -y * half[1]]
            } else {
                [x * half[0], y * half[1], 0.0]
            };
            [at[0] + o[0] - eye.x, at[1] + o[1] - eye.y, at[2] + o[2] - eye.z, 1.0]
        };
        let mut q = Quad {
            corner: [c(-1.0, -1.0), c(1.0, -1.0), c(1.0, 1.0), c(-1.0, 1.0)],
            uv: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            depth: (Vec3::from(at) - eye).length(),
            aspect: half[0].max(half[1]) / half[0].min(half[1]),
            ..sample(shape)
        };
        change(&mut q);
        f.quads.push(q);
    };
    add(Shape::Crack, [0.0, 0.0, -5.0], [1.8, 1.8], true, &|_| {});
    add(Shape::Ring, [0.0, 0.05, -5.0], [2.6, 2.6], true, &|q| {
        q.warp = 0.3;
        q.eaten = 0.25;
    });
    for i in 0..9 {
        let a = i as f32 * 0.7;
        add(Shape::Smoke, [a.cos() * 2.2, 0.35, -5.0 + a.sin() * 1.4], [0.6, 0.6], false, &|q| {
            q.seed = i as f32;
            q.eaten = 0.1 + 0.05 * i as f32;
        });
    }
    add(Shape::Flame, [-2.7, 1.0, -5.0], [0.8, 1.2], false, &|q| q.warp = 0.1);
    add(Shape::Orb, [2.6, 1.7, -5.0], [0.7, 0.7], false, &|_| {});
    add(Shape::Star, [0.0, 1.5, -4.8], [1.5, 1.5], false, &|q| q.warp = 0.4);
    add(Shape::Bolt, [1.2, 2.4, -4.9], [1.4, 0.4], false, &|_| {});
    f.finish();
    let base = pass.picture(ctx, &f, &v, size, Backdrop::Floor(0.0));
    save(&out.join(format!("scene{name}.png")), size, &base);

    let red = hex(0xff2010, 1.0);
    let screens = [
        Screen {
            dim: 0.8,
            ..Default::default()
        },
        Screen {
            impact: 1.0,
            cut: 0.5,
            ..Default::default()
        },
        Screen {
            impact: 1.0,
            ink: [0.02, 0.0, 0.0],
            paper: [red[0], red[1], red[2]],
            lines: [0.0, 0.0, 0.0, 1.0],
            cut: 0.4,
            ..Default::default()
        },
        Screen {
            blur: 0.18,
            split: 0.012,
            ..Default::default()
        },
        Screen {
            lines: [1.0, 1.0, 1.0, 1.0],
            lines_seed: 4.0,
            dim: 0.4,
            ..Default::default()
        },
        Screen {
            flash: [1.0, 0.95, 0.8, 0.5],
            ..Default::default()
        },
    ];
    let (w, h) = (size.0 as usize * 4, size.1 as usize);
    let mut all = vec![0u8; w * 2 * h * 3];
    for (i, s) in screens.into_iter().enumerate() {
        f.screen = s;
        let img = pass.picture(ctx, &f, &v, size, Backdrop::Floor(0.0));
        for y in 0..h {
            let at = (i / 2 * h + y) * w * 2 + (i % 2) * w;
            all[at..at + w].copy_from_slice(&img[y * w..(y + 1) * w]);
        }
    }
    save(&out.join(format!("screen{name}.png")), (size.0 * 2, size.1 * 3), &all);
}

/// Wait for a future that wgpu resolves at once on native.
fn wgpu_block<F: std::future::Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}
