//! Draws a screen to a picture, over a picture or a plain scene:
//! glass_view OUT.png SCREEN|FILE.glass [look=NAME] [size=1920x1080] [back=PICTURE.png] [page=NAME] [focus=ID] [at=SECONDS]

use std::sync::Arc;
use voxel_glass::{Fonts, Picture, Stage, View, builtin_look, parse, ready_screen};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| a.iter().find_map(|x| x.strip_prefix(&format!("{k}=")).map(|s| s.to_string()));
    let mut text = ready_screen(&a[1])
        .map(|s| s.to_string())
        .unwrap_or_else(|| std::fs::read_to_string(&a[1]).unwrap());
    if let Some(l) = opt("look") {
        text = text
            .lines()
            .map(|x| {
                if x.starts_with("look ") {
                    format!("look {l}")
                } else {
                    x.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    let g = match parse(&text, &|n| {
        std::fs::read_to_string(format!("crates/voxel-glass/looks/{n}.look"))
            .ok()
            .or_else(|| builtin_look(n))
    }) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{}: {e}", a[1]);
            std::process::exit(1)
        }
    };
    let (w, h) = opt("size")
        .and_then(|s| s.split_once('x').map(|(w, h)| (w.parse().unwrap(), h.parse().unwrap())))
        .unwrap_or((1920usize, 1080usize));
    let mut img = match opt("back") {
        Some(p) => {
            let i = image::open(p)
                .unwrap()
                .resize_exact(w as u32, h as u32, image::imageops::FilterType::Triangle)
                .to_rgba8();
            Picture {
                width: w,
                height: h,
                rgba: i.into_raw(),
            }
        }
        None => scene(w, h),
    };
    let mut stage = Stage::new(Arc::new(Fonts::new(vec![], vec![])));
    if let Some(p) = opt("page") {
        stage.own.insert("page".into(), p.into());
    }
    let mut view = View::still(w as f32, h as f32);
    stage.draw(&g, &g.preview, &view);
    stage.focus = opt("focus").or(stage.focus.take());
    if let Some(t) = opt("at") {
        let t: f64 = t.parse().unwrap();
        stage.close();
        view.still = false;
        let mut now = 0.0;
        while now < t {
            view.time = 10.0 + now;
            stage.draw(&g, &g.preview, &view);
            now += 1.0 / 60.0;
        }
    }
    let t0 = std::time::Instant::now();
    let prims = stage.draw(&g, &g.preview, &view);
    let t1 = std::time::Instant::now();
    stage.paint(&mut img, &prims);
    eprintln!(
        "{} shapes, laid out in {:?}, drawn in {:?}; no picture of: {:?}",
        prims.len(),
        t1 - t0,
        t1.elapsed(),
        stage.pictures.wanted
    );
    image::RgbaImage::from_raw(w as u32, h as u32, img.rgba)
        .unwrap()
        .save(&a[0])
        .unwrap();
}

/// Evening hills, so that there is something behind.
fn scene(w: usize, h: usize) -> Picture {
    let mut rgba = vec![255; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / h as f32, y as f32 / h as f32);
            let mut c = [0.25 + 0.55 * v, 0.38 + 0.28 * v, 0.62 - 0.12 * v];
            for k in 0..4 {
                let f = k as f32;
                let q = (u * 16.0).floor() / 16.0;
                let hill = 0.45 + f * 0.13 + 0.05 * (q * (3.0 + f) + f * 2.0).sin() + 0.02 * (q * 9.0 + f).sin();
                if v > (hill * 32.0).floor() / 32.0 {
                    let d = 1.0 - f * 0.24;
                    let n = (((x / 34) * 7919 + (y / 34) * 104729 + k) % 13) as f32 / 13.0 * 0.05;
                    c = [0.30 * d + 0.03 + n, 0.42 * d + 0.03 + n, 0.36 * d + 0.05 + n];
                }
            }
            for i in 0..3 {
                rgba[(y * w + x) * 4 + i] = (c[i].clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
    }
    Picture { width: w, height: h, rgba }
}
