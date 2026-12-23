//! A texture in words, and as a picture.

use schemars::JsonSchema;
use serde::Serialize;

use crate::bake::Baked;
use crate::lang::Recipe;

/// What a texture is like, for a reader who cannot see it.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Report {
    /// Metres one tile covers before it repeats.
    pub size_m: f32,
    /// From the lowest to the highest place, millimetres.
    pub relief_mm: f32,
    /// How steep it is on average, degrees.
    pub steep_deg: f32,
    /// Brightness of the dark and the light places (the darkest and
    /// lightest twentieth); the material's own colour is 1.
    pub dark: f32,
    pub light: f32,
    /// About how wide one feature is, across and up, millimetres.
    pub feature_mm: [f32; 2],
    /// Things to fix or know.
    pub notes: Vec<String>,
    /// The tile in characters, dark to light ` .:-=+*#%@`, top row first.
    pub drawing: Vec<String>,
}

fn light(t: &[f32; 3]) -> f32 {
    0.2126 * t[0] + 0.7152 * t[1] + 0.0722 * t[2]
}

pub fn report(r: &Recipe, b: &Baked) -> Report {
    let n = b.side as usize;
    let l: Vec<f32> = b.tint.iter().map(light).collect();
    let mut sorted = l.clone();
    sorted.sort_by(f32::total_cmp);
    let at = |q: f32| sorted[((sorted.len() - 1) as f32 * q) as usize];
    let (lo, hi) = b.height.iter().fold((f32::MAX, f32::MIN), |(a, c), h| (a.min(*h), c.max(*h)));
    let px = r.size / n as f32;
    let (mut steep, mut clipped) = (0.0, 0usize);
    for i in 0..n * n {
        let (x, y) = (i % n, i / n);
        let h = |x: usize, y: usize| b.height[(y % n) * n + x % n];
        let s = ((h(x + 1, y) - b.height[i]) / px).hypot((h(x, y + 1) - b.height[i]) / px);
        steep += s.atan();
        clipped += (s > crate::SLOPE_MAX) as usize;
    }
    let steep_deg = (steep / (n * n) as f32).to_degrees();
    // Feature size: how often brightness (or height) crosses its middle.
    let field: Vec<f32> = if at(0.95) - at(0.05) > 0.05 { l.clone() } else { b.height.clone() };
    let mean = field.iter().sum::<f32>() / field.len() as f32;
    let cross = |dx: usize, dy: usize| {
        let c = (0..n * n)
            .filter(|i| {
                let j = ((i / n + dy) % n) * n + (i % n + dx) % n;
                (field[*i] > mean) != (field[j] > mean)
            })
            .count();
        // Crossings per line; one feature and one gap make two.
        r.size * 1000.0 / (c as f32 / n as f32 / 2.0).max(1.0)
    };
    let mut notes = Vec::new();
    if at(0.95) - at(0.05) < 0.05 && hi - lo < 0.0005 {
        notes.push("almost nothing to see: give a pattern 'height' (metres, such as 0.004) or 'low' and 'high'".into());
    }
    if clipped * 20 > n * n {
        notes.push("very steep in many places, which looks like noise: less height, or bigger cells".into());
    }
    if at(0.95) > 2.5 || at(0.05) < 0.08 {
        notes.push("very strong light and dark: it will flicker and hide the material's colour; bring low and high closer to 1".into());
    }
    let feature_mm = [cross(1, 0), cross(0, 1)];
    if feature_mm[0].min(feature_mm[1]) < 6.0 {
        notes.push("features under 6 mm can only be seen from very near; from a few metres they fade to an even colour".into());
    }
    if r.size < 0.4 && r.ops.len() > 1 {
        notes.push("a tile under 0.4 m repeats visibly on big surfaces".into());
    }
    let ramp = b" .:-=+*#%@";
    let (w, h) = (48, 24);
    let (a, z) = (at(0.02), at(0.98).max(at(0.02) + 0.05));
    let drawing = (0..h)
        .map(|row| {
            (0..w)
                .map(|col| {
                    let (x0, x1) = (col * n / w, ((col + 1) * n / w).max(col * n / w + 1));
                    let (y1, y0) = (n - row * n / h, n - ((row + 1) * n / h).max(row * n / h + 1));
                    let (mut s, mut k) = (0.0, 0);
                    for y in y0..y1 {
                        for x in x0..x1.min(n) {
                            s += l[y * n + x];
                            k += 1;
                        }
                    }
                    let v = (s / k.max(1) as f32 - a) / (z - a);
                    ramp[(v.clamp(0.0, 0.999) * 10.0) as usize] as char
                })
                .collect()
        })
        .collect();
    Report {
        size_m: r.size,
        relief_mm: (hi - lo) * 1000.0,
        steep_deg,
        dark: at(0.05),
        light: at(0.95),
        feature_mm,
        notes,
        drawing,
    }
}

/// The texture on a wall of `rgb` (linear), lit from the upper left: RGB
/// rows from the top. Two by two tiles, so a seam would show.
pub fn picture(b: &Baked, rgb: [f32; 3], side: u32) -> Vec<u8> {
    let n = b.side as usize;
    let sun = [-0.5f32, 0.55, 0.67];
    let mut out = Vec::with_capacity((side * side * 3) as usize);
    for y in 0..side {
        for x in 0..side {
            let u = (x as f32 + 0.5) / side as f32 * 2.0;
            let v = (1.0 - (y as f32 + 0.5) / side as f32) * 2.0;
            let i = ((v * n as f32) as usize % n) * n + (u * n as f32) as usize % n;
            let s = [b.slope[0][i * 2], b.slope[0][i * 2 + 1]].map(|s| s as f32 / 127.0 * crate::SLOPE_MAX);
            let l = (1.0 + s[0] * s[0] + s[1] * s[1]).sqrt();
            let sunny = ((-s[0] * sun[0] - s[1] * sun[1] + sun[2]) / l).max(0.0);
            for (c, base) in rgb.iter().enumerate() {
                let v = base * b.tint[i][c] * (sunny * 1.15 + 0.25);
                let v = if v <= 0.003_130_8 {
                    v * 12.92
                } else {
                    1.055 * v.min(1.0).powf(1.0 / 2.4) - 0.055
                };
                out.push((v.clamp(0.0, 1.0) * 255.0).round() as u8);
            }
        }
    }
    out
}
