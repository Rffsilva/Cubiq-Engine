//! The one shape everything is drawn with, and how it looks at a pixel.
//!
//! A [`Prim`] is a box, cut-corner plate, ellipse, ring, hexagon, letter or
//! picture with a gradient fill, a pattern, an edge and an inner glow.
//! [`shade`] says what colour it has at a pixel; `glass.wgsl` (crate
//! voxel-egui) is the same arithmetic on the GPU, so a picture an agent
//! looks at and the game window agree.

use bytemuck::{Pod, Zeroable};

/// Colour, 0 to 1 each, not multiplied by its opacity.
pub type Rgba = [f32; 4];

pub const CLEAR: Rgba = [0.0; 4];

/// Shapes ([`Prim::form`]).
pub const BOX: u32 = 0;
pub const CUT: u32 = 1;
pub const NOTCH: u32 = 2;
pub const ELLIPSE: u32 = 3;
pub const RING: u32 = 4;
pub const HEX: u32 = 5;
pub const GLYPH: u32 = 6;
pub const PICTURE: u32 = 7;
pub const DIAMOND: u32 = 8;

/// Patterns, by number in [`Prim::edge`].
pub const PATTERNS: &[&str] = &[
    "none", "stripes", "dots", "grid", "scan", "noise", "hexes", "paper", "halftone", "shine", "brush", "checks", "rays",
];

/// One thing to draw. Lengths are pixels.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct Prim {
    /// Centre x, y, half width, half height.
    pub at: [f32; 4],
    /// Turn (radians), lean (x per y), shape + 16 x corner bits (top left 1,
    /// top right 2, bottom right 4, bottom left 8), corner size.
    pub form: [f32; 4],
    /// Softness outwards (0 crisp), growth, roughness of the outline, seed.
    pub soft: [f32; 4],
    /// Boxes: drawn from x to x (from the centre), pieces, gap between
    /// them. Rings: start, sweep (radians, clockwise from the top), width,
    /// pieces. Letters and pictures: place in the sheet (left, top, right, bottom).
    pub part: [f32; 4],
    /// Left, top, right, bottom it is cut to.
    pub clip: [f32; 4],
    pub fill: [Rgba; 3],
    /// Direction the fill runs (per pixel), where it is at the centre, place
    /// of the middle colour (negative: from the middle outwards).
    pub run: [f32; 4],
    /// Edge colour at the top and at the bottom.
    pub line: [Rgba; 2],
    /// Edge width, inner glow width, pattern, pattern size.
    pub edge: [f32; 4],
    pub inner: Rgba,
    pub pattern: Rgba,
    /// Opacity, how much of the blurred world shows through, letters: pixels
    /// from the outline to the end of the sheet's distances, moment (s).
    pub more: [f32; 4],
}

impl Default for Prim {
    fn default() -> Self {
        Self {
            at: [0.0; 4],
            form: [0.0, 0.0, (15 << 4) as f32, 0.0],
            soft: [0.0; 4],
            part: [-1e6, 1e6, 0.0, 0.0],
            clip: [-1e6, -1e6, 1e6, 1e6],
            fill: [CLEAR; 3],
            run: [0.0, 0.0, 0.5, 0.5],
            line: [CLEAR; 2],
            edge: [0.0; 4],
            inner: CLEAR,
            pattern: CLEAR,
            more: [1.0, 0.0, 0.0, 0.0],
        }
    }
}

impl Prim {
    pub fn shape(&self) -> u32 {
        self.form[2] as u32 & 15
    }

    pub fn solid(rect: [f32; 4], c: Rgba) -> Self {
        Self {
            at: centre(rect),
            fill: [c; 3],
            ..Default::default()
        }
    }

    /// Left, top, right, bottom of the pixels it can touch.
    pub fn bounds(&self) -> [f32; 4] {
        let [cx, cy, hw, hh] = self.at;
        let far = match self.shape() {
            GLYPH | PICTURE => 0.5,
            _ => self.soft[0] + self.soft[1].max(0.0) + self.soft[2] + 1.5,
        };
        let (hw, hh) = (hw + far + self.form[1].abs() * hh, hh + far);
        let (s, c) = self.form[0].sin_cos();
        let (w, h) = (hw * c.abs() + hh * s.abs(), hw * s.abs() + hh * c.abs());
        [
            (cx - w).max(self.clip[0]),
            (cy - h).max(self.clip[1]),
            (cx + w).min(self.clip[2]),
            (cy + h).min(self.clip[3]),
        ]
    }
}

/// Left, top, width, height as centre and halves.
pub fn centre(r: [f32; 4]) -> [f32; 4] {
    [r[0] + r[2] * 0.5, r[1] + r[3] * 0.5, r[2] * 0.5, r[3] * 0.5]
}

/// Sheets the shapes read: letters as distances, pictures, the world
/// behind blurred.
pub trait Sheets {
    /// 0 to 1, a half on the outline; pixel coordinates in the sheet.
    fn letter(&self, u: f32, v: f32) -> f32;
    fn picture(&self, u: f32, v: f32) -> Rgba;
    /// Pixel of the screen.
    fn behind(&self, x: f32, y: f32) -> [f32; 3];
}

fn fract(x: f32) -> f32 {
    x - x.floor()
}

fn hash(x: f32, y: f32) -> f32 {
    let (mut a, mut b, mut c) = (fract(x * 0.1031), fract(y * 0.1031), fract(x * 0.1031));
    let d = a * (b + 33.33) + b * (c + 33.33) + c * (a + 33.33);
    a += d;
    b += d;
    c += d;
    fract((a + b) * c)
}

fn noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash(ix, iy) + (hash(ix + 1.0, iy) - hash(ix, iy)) * sx;
    let b = hash(ix, iy + 1.0) + (hash(ix + 1.0, iy + 1.0) - hash(ix, iy + 1.0)) * sx;
    a + (b - a) * sy
}

fn fbm(x: f32, y: f32) -> f32 {
    noise(x, y) * 0.5 + noise(x * 2.03 + 17.0, y * 2.03 + 5.0) * 0.3 + noise(x * 4.1 + 3.0, y * 4.1 + 31.0) * 0.2
}

fn sat(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn len(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// How much of a pattern lies at a place, 0 to 1. `t`: down the box.
fn pattern(kind: u32, x: f32, y: f32, s: f32, t: f32, w: f32, time: f32) -> f32 {
    let s = s.max(1.0);
    match kind {
        1 => sat((fract((x + y) / s) - 0.5).abs() * s - s * 0.25 + 0.5),
        2 => sat(s * 0.18 - len((fract(x / s) - 0.5) * s, (fract(y / s) - 0.5) * s) + 0.5),
        3 => sat(1.0 - (fract(x / s) * s).min(fract(y / s) * s)),
        4 => sat((fract(y / s) - 0.5).abs() * s - s * 0.25 + 0.5),
        5 => hash(x.floor(), y.floor()),
        6 => {
            // The distance to the nearest edge of a honeycomb.
            let (hx, hy) = (1.0, 1.732_050_8);
            let (px, py) = (x / s, y / s);
            let a = ((fract(px / hx) - 0.5) * hx, (fract(py / hy) - 0.5) * hy);
            let b = ((fract(px / hx + 0.5) - 0.5) * hx, (fract(py / hy + 0.5) - 0.5) * hy);
            let g = if a.0 * a.0 + a.1 * a.1 < b.0 * b.0 + b.1 * b.1 { a } else { b };
            let d = g.0.abs().max(g.0.abs() * 0.5 + g.1.abs() * 0.866_025_4);
            sat((d - 0.5) * s + 1.5)
        }
        7 => {
            let n = fbm(x / s, y / s);
            sat((n - 0.45) * 3.0) * 0.7 + 0.3 * noise(x / 1.7, y / 1.7)
        }
        8 => {
            let (u, v) = ((x + y) * 0.707, (x - y) * 0.707);
            sat(s * 0.72 * t - len((fract(u / s) - 0.5) * s, (fract(v / s) - 0.5) * s) + 0.5)
        }
        9 => {
            // A gleam that passes now and then; `s` is seconds between.
            let at = (fract(time / s) * 3.0 - 0.5) * w * 2.0 - w;
            let d = (x + y * 0.5 - at).abs() / (w * 0.22).max(1.0);
            sat(1.0 - d) * sat(1.0 - d)
        }
        10 => sat((fbm(x / (s * 9.0), y / s * 1.6) - 0.42) * 4.0),
        11 => {
            let k = (x / s).floor() + (y / s).floor();
            if (k * 0.5).floor() * 2.0 == k { 1.0 } else { 0.0 }
        }
        12 => {
            let a = y.atan2(x) / std::f32::consts::TAU * s;
            sat((fract(a) - 0.5).abs() * 6.0 - 1.0)
        }
        _ => 0.0,
    }
}

/// Distance to the outline of the shape before growth, negative inside.
fn distance(p: &Prim, qx: f32, qy: f32, sheets: &dyn Sheets) -> f32 {
    let [_, _, hw, hh] = p.at;
    let bits = p.form[2] as u32;
    let shape = bits & 15;
    let corner = match (qx < 0.0, qy < 0.0) {
        (true, true) => 1,
        (false, true) => 2,
        (false, false) => 4,
        (true, false) => 8,
    };
    let r = if (bits >> 4) & corner != 0 { p.form[3] } else { 0.0 };
    let (ax, ay) = (qx.abs(), qy.abs());
    match shape {
        ELLIPSE => {
            let k = len(ax / hw.max(0.01), ay / hh.max(0.01));
            let g = len(ax / (hw * hw).max(0.01), ay / (hh * hh).max(0.01));
            if g < 1e-6 { -hw.min(hh) } else { k * (k - 1.0) / g }
        }
        RING => {
            let l = len(qx, qy);
            let half = p.part[2] * 0.5;
            let ring = (l - (hw - half)).abs() - half;
            let h = p.part[1] * 0.5;
            if h > std::f32::consts::PI - 1e-4 {
                return ring;
            }
            let (s, c) = (p.part[0] + h).sin_cos();
            // The middle of the arc points up.
            let (mx, my) = ((qx * c + qy * s).abs(), qx * s - qy * c);
            let (hs, hc) = h.sin_cos();
            let mut d = ring.max(mx * hc - my * hs);
            if p.part[3] > 1.5 {
                let a = (qx * c + qy * s).atan2(my) + h;
                let step = p.part[1] / p.part[3];
                let k = (fract(a / step) - 0.5).abs() * step * l;
                d = d.max(k - step * l * 0.5 + half * 0.22);
            }
            d
        }
        HEX => {
            // Pointed left and right; the corner is how far the points reach.
            let r = p.form[3].max(1.0).min(hw);
            let n = len(hh, r);
            (ay - hh).max((ax - hw) * hh / n + ay * r / n)
        }
        DIAMOND => {
            let n = len(hw, hh).max(0.01);
            (ax * hh + ay * hw - hw * hh) / n
        }
        // Its cell already holds the room it needs; beyond it are others.
        GLYPH if ax > hw || ay > hh => 1e6,
        GLYPH => {
            let u = p.part[0] + (qx / hw * 0.5 + 0.5) * (p.part[2] - p.part[0]);
            let v = p.part[1] + (qy / hh * 0.5 + 0.5) * (p.part[3] - p.part[1]);
            (0.5 - sheets.letter(u, v)) * 2.0 * p.more[2]
        }
        CUT => {
            let b = (ax - hw).max(ay - hh);
            b.max((ax - hw + ay - hh + r) * std::f32::consts::FRAC_1_SQRT_2)
        }
        NOTCH => {
            let b = (ax - hw).max(ay - hh);
            if r > 0.0 { b.max(r - len(ax - hw, ay - hh)) } else { b }
        }
        _ => {
            let r = r.min(hw).min(hh);
            let (dx, dy) = (ax - hw + r, ay - hh + r);
            len(dx.max(0.0), dy.max(0.0)) + dx.max(dy).min(0.0) - r
        }
    }
}

/// The colour of a shape at a pixel, multiplied by its opacity.
pub fn shade(p: &Prim, x: f32, y: f32, sheets: &dyn Sheets) -> Rgba {
    let [cx, cy, hw, hh] = p.at;
    let (s, c) = p.form[0].sin_cos();
    let (dx, dy) = (x - cx, y - cy);
    let (mut qx, qy) = (dx * c + dy * s, dy * c - dx * s);
    qx += p.form[1] * qy;
    let shape = p.shape();
    let mut d = distance(p, qx, qy, sheets) - p.soft[1];
    if p.soft[2] > 0.0 {
        let k = (p.soft[2] * 2.2).max(3.0);
        d += (fbm(qx / k + p.soft[3], qy / k + p.soft[3] * 1.7) - 0.3) * p.soft[2] * 2.0;
    }
    if shape < RING || shape == HEX || shape == DIAMOND {
        d = d.max(p.part[0] - qx).max(qx - p.part[1]);
        if p.part[2] > 1.5 {
            let step = (hw * 2.0 + p.part[3]) / p.part[2];
            let k = fract((qx + hw) / step) * step;
            d = d.max(k - (step - p.part[3])).max(-k);
        }
    }
    let lean = 1.0 / (1.0 + p.form[1] * p.form[1]).sqrt();
    let cover = if p.soft[0] > 0.0 {
        let k = sat(1.0 - d.max(0.0) / p.soft[0]);
        k * k * (if shape == RING { sat(1.5 - (d - p.soft[0])) } else { 1.0 })
    } else {
        sat(0.5 - d * lean)
    };
    if cover <= 0.0 {
        return CLEAR;
    }
    // Where along the fill.
    let t = if p.run[3] < 0.0 {
        sat(len(qx / hw.max(0.01), qy / hh.max(0.01)) * 0.8)
    } else {
        sat(qx * p.run[0] + qy * p.run[1] + p.run[2])
    };
    let m = p.run[3].abs().clamp(0.001, 0.999);
    let mut col = if t < m {
        mix(p.fill[0], p.fill[1], t / m)
    } else {
        mix(p.fill[1], p.fill[2], (t - m) / (1.0 - m))
    };
    let down = sat(qy / (hh * 2.0).max(0.01) + 0.5);
    if shape == PICTURE {
        let u = p.part[0] + (qx / hw * 0.5 + 0.5) * (p.part[2] - p.part[0]);
        let v = p.part[1] + (down) * (p.part[3] - p.part[1]);
        let q = sheets.picture(u, v);
        col = std::array::from_fn(|i| col[i] * q[i]);
    }
    let kind = p.edge[2] as u32;
    if kind > 0 {
        let k = pattern(kind, qx, qy, p.edge[3], down, hw, p.more[3]) * p.pattern[3];
        // A pattern on nothing is drawn by itself.
        let a = k + col[3] * (1.0 - k);
        if a > 0.0 {
            let w = if col[3] <= 0.0 { 1.0 } else { k / a };
            col = [
                col[0] + (p.pattern[0] - col[0]) * w,
                col[1] + (p.pattern[1] - col[1]) * w,
                col[2] + (p.pattern[2] - col[2]) * w,
                if col[3] <= 0.0 { k } else { a.max(col[3]) },
            ];
        }
    }
    if p.edge[1] > 0.0 {
        let k = sat(1.0 + d / p.edge[1]);
        let k = k * k * p.inner[3];
        let a = k + col[3] * (1.0 - k);
        if a > 0.0 {
            for i in 0..3 {
                col[i] = (p.inner[i] * k + col[i] * col[3] * (1.0 - k)) / a;
            }
            col[3] = a;
        }
    }
    if p.more[1] > 0.0 {
        // Frosted: the blurred world under the fill, then all of it opaque.
        let b = sheets.behind(x, y);
        let k = p.more[1] * (1.0 - col[3]);
        let a = col[3] + k;
        if a > 0.0 {
            for i in 0..3 {
                col[i] = (col[i] * col[3] + b[i] * k) / a;
            }
            col[3] = a;
        }
    }
    let mut out = [col[0] * col[3], col[1] * col[3], col[2] * col[3], col[3]];
    if p.edge[0] > 0.0 {
        let w = p.edge[0] * 0.5;
        let k = sat(0.5 - ((d + w).abs() - w) * lean);
        let l = mix(p.line[0], p.line[1], down);
        let k = k * l[3];
        for i in 0..3 {
            out[i] = l[i] * k + out[i] * (1.0 - k);
        }
        out[3] = k + out[3] * (1.0 - k);
    }
    let k = cover * p.more[0];
    out.map(|v| v * k)
}

/// A picture, red green blue alpha bytes, rows from the top.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn plain(width: usize, height: usize, c: [u8; 3]) -> Self {
        Self {
            width,
            height,
            rgba: [c[0], c[1], c[2], 255].repeat(width * height),
        }
    }

    /// The picture made smaller by whole steps and smoothed: what frosted
    /// panels show of the world behind them.
    pub fn blurred(&self) -> Blurred {
        let step = (self.height / 135).max(1);
        let (w, h) = (self.width.div_ceil(step), self.height.div_ceil(step));
        let mut px = vec![[0.0f32; 3]; w * h];
        for y in 0..h {
            for x in 0..w {
                let (mut s, mut n) = ([0.0f32; 3], 0.0);
                for yy in (y * step..((y + 1) * step).min(self.height)).step_by(2.min(step)) {
                    for xx in (x * step..((x + 1) * step).min(self.width)).step_by(2.min(step)) {
                        let i = (yy * self.width + xx) * 4;
                        for k in 0..3 {
                            s[k] += self.rgba[i + k] as f32 / 255.0;
                        }
                        n += 1.0;
                    }
                }
                px[y * w + x] = s.map(|v| v / n);
            }
        }
        for _ in 0..3 {
            for (dx, dy) in [(1i32, 0i32), (0, 1)] {
                let old = px.clone();
                for y in 0..h as i32 {
                    for x in 0..w as i32 {
                        let mut s = [0.0f32; 3];
                        for k in -2..=2 {
                            let (xx, yy) = ((x + dx * k).clamp(0, w as i32 - 1), (y + dy * k).clamp(0, h as i32 - 1));
                            let q = old[yy as usize * w + xx as usize];
                            for i in 0..3 {
                                s[i] += q[i] / 5.0;
                            }
                        }
                        px[y as usize * w + x as usize] = s;
                    }
                }
            }
        }
        Blurred {
            step: step as f32,
            w,
            h,
            px,
        }
    }
}

/// A small, smooth copy of the world behind.
#[derive(Clone, Debug, Default)]
pub struct Blurred {
    step: f32,
    w: usize,
    h: usize,
    px: Vec<[f32; 3]>,
}

impl Blurred {
    pub fn at(&self, x: f32, y: f32) -> [f32; 3] {
        if self.w == 0 {
            return [0.1; 3];
        }
        let (x, y) = (
            (x / self.step - 0.5).clamp(0.0, self.w as f32 - 1.0),
            (y / self.step - 0.5).clamp(0.0, self.h as f32 - 1.0),
        );
        let (ix, iy) = (x as usize, y as usize);
        let (fx, fy) = (x - ix as f32, y - iy as f32);
        let g = |x: usize, y: usize| self.px[y.min(self.h - 1) * self.w + x.min(self.w - 1)];
        let (a, b, c, d) = (g(ix, iy), g(ix + 1, iy), g(ix, iy + 1), g(ix + 1, iy + 1));
        std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    }
}

/// Draw shapes over a picture, in order. Rows are shared between threads.
pub fn draw(img: &mut Picture, prims: &[Prim], sheets: &(dyn Sheets + Sync)) {
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 {
        return;
    }
    let boxes: Vec<[i64; 4]> = prims
        .iter()
        .map(|p| {
            let b = p.bounds();
            [
                (b[0].floor() as i64).clamp(0, w as i64),
                (b[1].floor() as i64).clamp(0, h as i64),
                (b[2].ceil() as i64).clamp(0, w as i64),
                (b[3].ceil() as i64).clamp(0, h as i64),
            ]
        })
        .collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(16);
    let band = 16;
    let rows: std::sync::Mutex<Vec<(usize, &mut [u8])>> = std::sync::Mutex::new(img.rgba.chunks_mut(w * 4 * band).enumerate().collect());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                loop {
                    let Some((i, px)) = rows.lock().unwrap().pop() else { return };
                    let y0 = (i * band) as i64;
                    let y1 = y0 + (px.len() / (w * 4)) as i64;
                    for (p, b) in prims.iter().zip(&boxes) {
                        for y in b[1].max(y0)..b[3].min(y1) {
                            for x in b[0]..b[2] {
                                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                                if fx < p.clip[0] || fy < p.clip[1] || fx > p.clip[2] || fy > p.clip[3] {
                                    continue;
                                }
                                let c = shade(p, fx, fy, sheets);
                                if c[3] <= 0.0005 && c[0] + c[1] + c[2] <= 0.0005 {
                                    continue;
                                }
                                let o = ((y - y0) as usize * w + x as usize) * 4;
                                for k in 0..3 {
                                    let v = px[o + k] as f32 * (1.0 - c[3]) + c[k] * 255.0;
                                    px[o + k] = (v + 0.5).clamp(0.0, 255.0) as u8;
                                }
                                px[o + 3] = (px[o + 3] as f32 * (1.0 - c[3]) + c[3] * 255.0 + 0.5) as u8;
                            }
                        }
                    }
                }
            });
        }
    });
}
