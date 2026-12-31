//! Takes an effect out of a video clip: which part of every picture is the
//! effect and not the place behind it. Plain arithmetic on pixels, no
//! learned model, so it treats drawings and camera pictures alike.

/// Pictures in a row, RGB8, rows from the top.
#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub width: usize,
    pub height: usize,
    /// Pictures a second.
    pub fps: f64,
    pub frames: Vec<Vec<u8>>,
}

/// What stands behind the effect.
#[derive(Clone, Debug, Default)]
pub enum Behind {
    /// Found from the clip itself: what stays the same behind what changes.
    #[default]
    Find,
    /// One colour.
    Plain([u8; 3]),
    /// The picture at this index shows the place without the effect.
    Picture(usize),
}

/// An effect cut out of its clip.
#[derive(Clone, Debug, Default)]
pub struct Cutout {
    pub width: usize,
    pub height: usize,
    pub fps: f64,
    /// For each picture, how much each pixel is effect, 0 to 1.
    pub cover: Vec<Vec<f32>>,
    /// For each picture, each pixel's colour (Oklab times 100).
    pub lab: Vec<Vec<[f32; 3]>>,
    /// The place behind it, the same way.
    pub behind: Vec<[f32; 3]>,
    /// Pictures that changed as a whole (a flash, an impact frame).
    pub flashes: Vec<bool>,
    /// First and last picture that shows the effect.
    pub first: usize,
    pub last: usize,
    /// It is there from the first picture on, or still there at the last.
    pub open: [bool; 2],
    /// How far the camera moved, in picture widths.
    pub camera: f32,
    /// What each picture shows of the place (the camera may move over it).
    pub(crate) seen: Vec<Vec<bool>>,
    /// Smallest difference that is taken for the effect and not for grain.
    pub(crate) low: f32,
    /// What may have gone wrong.
    pub notes: Vec<String>,
}

/// The longer side pictures are worked on at.
pub const WORK: usize = 160;

/// Light a screen always throws back: without it the darkest greys would
/// be worlds apart.
const VEIL: f32 = 0.006;

/// Oklab times 100 of an sRGB colour: a step of about 2 is just seen.
pub fn lab(rgb: [u8; 3]) -> [f32; 3] {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let c = i as f32 / 255.0;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        })
    });
    let [r, g, b] = rgb.map(|c| (t[c as usize] + VEIL) / (1.0 + VEIL));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        100.0 * (0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s),
        100.0 * (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s),
        100.0 * (0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s),
    ]
}

/// "#rrggbb" of such a colour.
pub fn hex_of(c: [f32; 3]) -> String {
    let [r, g, b] = rgb_of(c);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn rgb_of(c: [f32; 3]) -> [u8; 3] {
    let [l, a, b] = c.map(|v| v / 100.0);
    let cube = |v: f32| v * v * v;
    let (p, q, r) = (
        cube(l + 0.396_337_78 * a + 0.215_803_76 * b),
        cube(l - 0.105_561_346 * a - 0.063_854_17 * b),
        cube(l - 0.089_484_18 * a - 1.291_485_5 * b),
    );
    let rgb = [
        4.076_741_7 * p - 3.307_711_6 * q + 0.230_969_94 * r,
        -1.268_438 * p + 2.609_757_4 * q - 0.341_319_4 * r,
        -0.004_196_086_3 * p - 0.703_418_6 * q + 1.707_614_7 * r,
    ];
    let to = |c: f32| {
        let c = (c * (1.0 + VEIL) - VEIL).clamp(0.0, 1.0);
        let v = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round() as u8
    };
    rgb.map(to)
}

pub(crate) fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Shrinks by averaging whole boxes of pixels.
fn shrink(rgb: &[u8], (w, h): (usize, usize), (tw, th): (usize, usize)) -> Vec<[u8; 3]> {
    let mut out = Vec::with_capacity(tw * th);
    for y in 0..th {
        let (y0, y1) = (y * h / th, ((y + 1) * h / th).max(y * h / th + 1));
        for x in 0..tw {
            let (x0, x1) = (x * w / tw, ((x + 1) * w / tw).max(x * w / tw + 1));
            let mut sum = [0u32; 3];
            for sy in y0..y1 {
                for p in rgb[(sy * w + x0) * 3..(sy * w + x1) * 3].as_chunks::<3>().0 {
                    for (s, v) in sum.iter_mut().zip(p) {
                        *s += *v as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)) as u32;
            out.push(sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    out
}

fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let k = v.len() / 2;
    *v.select_nth_unstable_by(k, f32::total_cmp).1
}

/// How badly two pictures fit when the second slid by `way`. A pixel that
/// differs a lot is effect and says no more than one that differs some.
fn drift(a: &[f32], b: &[f32], (w, h): (usize, usize), way: [i32; 2]) -> f32 {
    let (mut sum, mut n) = (0.0, 0);
    for y in (0..h as i32).step_by(2) {
        let sy = y + way[1];
        if sy < 0 || sy >= h as i32 {
            continue;
        }
        for x in ((y / 2) % 2..w as i32).step_by(2) {
            let sx = x + way[0];
            if sx >= 0 && sx < w as i32 {
                let d = a[y as usize * w + x as usize] - b[sy as usize * w + sx as usize];
                sum += (d * d).min(64.0);
                n += 1;
            }
        }
    }
    if n == 0 { f32::MAX } else { sum / n as f32 }
}

/// Whole pixels the picture slid from `a` to `b`, if the camera moved.
fn slide(a: &[f32], b: &[f32], (w, h): (usize, usize), guess: [i32; 2]) -> [i32; 2] {
    let far = [w as i32 / 3, h as i32 / 3];
    let miss = |dx: i32, dy: i32| drift(a, b, (w, h), [dx, dy]);
    let still = miss(0, 0);
    if guess == [0, 0] && still < 0.3 {
        return guess;
    }
    // Downhill from standing still and from the last picture's way.
    // The last way first: a wall of bricks fits again a brick further on.
    let mut best = (f32::MAX, guess);
    for from in [guess, [0, 0]] {
        let mut at = (miss(from[0], from[1]), from);
        for step in [4, 2, 1] {
            loop {
                let mut next = at;
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, -1), (1, -1), (-1, 1)] {
                    let p = [
                        (at.1[0] + dx * step).clamp(-far[0], far[0]),
                        (at.1[1] + dy * step).clamp(-far[1], far[1]),
                    ];
                    let m = miss(p[0], p[1]);
                    if m < next.0 {
                        next = (m, p);
                    }
                }
                if next.0 >= at.0 {
                    break;
                }
                at = next;
            }
        }
        if at.0 < best.0 * 0.8 {
            best = at;
        }
    }
    // Once it moves, small moves are believed.
    let sure = if guess == [0, 0] { 0.8 } else { 0.97 };
    if best.1 == guess || best.0 < still * sure && everywhere(a, b, (w, h), best.1) {
        best.1
    } else {
        // Not to be told, behind a large effect: as it was.
        guess
    }
}

/// Whether the whole picture slid and not just a thing in it: most parts
/// that have something to go by fit better, and they lie all over.
fn everywhere(a: &[f32], b: &[f32], (w, h): (usize, usize), way: [i32; 2]) -> bool {
    const N: usize = 5;
    let (mut better, mut worse, mut rows, mut columns) = (0, 0, [false; N], [false; N]);
    for part in 0..N * N {
        let (c, r) = (part % N, part / N);
        let (mut then, mut now, mut n) = (0.0, 0.0, 0);
        for y in r * h / N..(r + 1) * h / N {
            for x in c * w / N..(c + 1) * w / N {
                let (sx, sy) = (x as i32 + way[0], y as i32 + way[1]);
                if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 {
                    continue;
                }
                let p = a[y * w + x];
                then += (p - b[y * w + x]).powi(2).min(64.0);
                now += (p - b[sy as usize * w + sx as usize]).powi(2).min(64.0);
                n += 1;
            }
        }
        // Nothing to go by: an even wall, or nothing that moved.
        if n == 0 || then.max(now) < 0.15 * n as f32 {
            continue;
        }
        if now < then * 0.85 {
            better += 1;
            (rows[r], columns[c]) = (true, true);
        } else if now > then * 1.1 {
            worse += 1;
        }
    }
    let wide = |v: [bool; N]| v.iter().filter(|b| **b).count();
    better >= 4 && better >= 2 * worse && (wide(columns) >= 4 || wide(rows) >= 4)
}

/// What of a pixel is left over after [`slide`], each way.
fn part(a: &[f32], b: &[f32], (w, h): (usize, usize), way: [i32; 2]) -> [f32; 2] {
    let miss = |dx: i32, dy: i32| drift(a, b, (w, h), [dx, dy]);
    let here = miss(way[0], way[1]);
    [[1, 0], [0, 1]].map(|d| {
        let (l, r) = (miss(way[0] - d[0], way[1] - d[1]), miss(way[0] + d[0], way[1] + d[1]));
        let bend = l + r - 2.0 * here;
        if bend > 1e-4 {
            ((l - r) / (2.0 * bend)).clamp(-0.5, 0.5)
        } else {
            0.0
        }
    })
}

/// Moves a picture by a part of a pixel: what was at `by` comes to 0.
fn nudge(p: &[[f32; 3]], (w, h): (usize, usize), by: [f32; 2]) -> Vec<[f32; 3]> {
    if by[0].abs() + by[1].abs() < 0.05 {
        return p.to_vec();
    }
    (0..w * h)
        .map(|i| {
            let x = ((i % w) as f32 + by[0]).clamp(0.0, w as f32 - 1.001);
            let y = ((i / w) as f32 + by[1]).clamp(0.0, h as f32 - 1.001);
            let (u, v, q) = (x.fract(), y.fract(), y as usize * w + x as usize);
            std::array::from_fn(|c| {
                (p[q][c] * (1.0 - u) + p[q + 1][c] * u) * (1.0 - v) + (p[q + w][c] * (1.0 - u) + p[q + w + 1][c] * u) * v
            })
        })
        .collect()
}

/// The plate: each pixel's most usual colour, and how sure that is.
fn usual(lab: &[Vec<[f32; 3]>], seen: &[Vec<bool>], near: f32) -> (Vec<[f32; 3]>, Vec<f32>) {
    let n = lab.len();
    let picks: Vec<usize> = (0..n.min(36)).map(|i| i * n / n.min(36)).collect();
    let count = lab[0].len();
    let (mut plate, mut sure) = (vec![[0.0; 3]; count], vec![0.0; count]);
    let mut v: Vec<[f32; 3]> = Vec::with_capacity(picks.len());
    for i in 0..count {
        v.clear();
        v.extend(picks.iter().filter(|&&f| seen[f][i]).map(|&f| lab[f][i]));
        let mut best = (0, 0);
        for (k, a) in v.iter().enumerate() {
            let c = v.iter().filter(|b| apart(*a, **b) < near).count();
            if c > best.0 {
                best = (c, k);
            }
        }
        if best.0 == 0 {
            continue;
        }
        let a = v[best.1];
        let (mut sum, mut c) = ([0.0; 3], 0.0);
        for b in v.iter().filter(|b| apart(a, **b) < near) {
            (0..3).for_each(|k| sum[k] += b[k]);
            c += 1.0;
        }
        plate[i] = sum.map(|s| s / c);
        sure[i] = c / v.len() as f32;
    }
    (plate, sure)
}

/// The one colour everything stands before, if nearly all that keeps still
/// has it: a black studio, a green screen.
fn one_colour(lab: &[Vec<[f32; 3]>]) -> Option<[f32; 3]> {
    let n = lab.len();
    let (mut still, mut all) = (Vec::new(), 0usize);
    for i in (0..n.saturating_sub(3)).step_by((n / 16).max(1)) {
        for p in (0..lab[i].len()).step_by(7) {
            all += 1;
            if apart(lab[i][p], lab[i + 3][p]) < 1.5 {
                still.push(lab[i][p]);
            }
        }
    }
    if still.len() * 6 < all {
        return None;
    }
    let mid: [f32; 3] = std::array::from_fn(|k| median(&mut still.iter().map(|c| c[k]).collect::<Vec<_>>()));
    let near = still.iter().filter(|c| apart(**c, mid) < 4.0).count();
    (near * 100 > still.len() * 90).then_some(mid)
}

/// The heart of a fire is as steady as a wall, but it lies in the flames
/// and its colour shows in them again and again. Such parts are taken out
/// of `out`, the place.
fn hearts(plate: &[[f32; 3]], lab: &[Vec<[f32; 3]>], wild: &[f32], out: &mut [bool], (w, h): (usize, usize)) {
    let calm = |i: usize| wild[i] < 0.4;
    let mut left: Vec<bool> = (0..w * h).map(calm).collect();
    for i in 0..w * h {
        if !left[i] {
            continue;
        }
        left[i] = false;
        let (mut all, mut k) = (vec![i], 0);
        while k < all.len() {
            for q in around(all[k], w, h) {
                if left[q] && apart(plate[all[k]], plate[q]) < 5.0 {
                    left[q] = false;
                    all.push(q);
                }
            }
            k += 1;
        }
        if all.len() < 6 || all.len() * 3 > w * h {
            continue;
        }
        let mut own = vec![false; w * h];
        all.iter().for_each(|&p| own[p] = true);
        let (mut rim, mut burning, mut alike) = (0, 0, 0);
        for &p in &all {
            let (x, y) = ((p % w) as i32, (p / w) as i32);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let at = |k: i32| {
                    let (u, v) = (x + dx * k, y + dy * k);
                    (u >= 0 && v >= 0 && u < w as i32 && v < h as i32).then(|| v as usize * w + u as usize)
                };
                if at(1).is_some_and(|q| own[q]) {
                    continue;
                }
                rim += 1;
                let Some(q) = at(4).filter(|&q| !calm(q)) else { continue };
                burning += 1;
                let step = (lab.len() / 30).max(1);
                let same = lab.iter().step_by(step).filter(|f| apart(f[q], plate[p]) < 9.0).count();
                alike += usize::from(same * step * 12 > lab.len());
            }
        }
        if burning * 5 > rim * 2 && alike * 2 > burning {
            all.iter().for_each(|&p| out[p] = false);
        }
    }
}

/// What appears and then stands still looks like the place itself. The
/// first or the last picture may show what was there before: the one that
/// goes on into what lies round it is the place.
fn came_to_stay(plate: &mut [[f32; 3]], lab: &[Vec<[f32; 3]>], seen: &[Vec<bool>], (w, h): (usize, usize), grain: f32) {
    let n = lab.len();
    let (still, other_colour) = (4.0 + 2.5 * grain, 6.0 + 2.0 * grain);
    for (one, next) in [(0, 1), (n - 1, n - 2)] {
        let other: Vec<f32> = (0..w * h)
            .map(|i| {
                let c = lab[one][i];
                let steady = seen[one][i] && seen[next][i] && apart(c, lab[next][i]) < still;
                f32::from(steady && apart(c, plate[i]) > other_colour)
            })
            .collect();
        let mut left: Vec<bool> = blur(&other, w, h, 1).iter().zip(&other).map(|(b, _)| *b > 0.5).collect();
        for i in 0..w * h {
            if !left[i] {
                continue;
            }
            left[i] = false;
            let (mut all, mut k) = (vec![i], 0);
            while k < all.len() {
                for q in around(all[k], w, h) {
                    if left[q] {
                        left[q] = false;
                        all.push(q);
                    }
                }
                k += 1;
            }
            if all.len() < 6 {
                continue;
            }
            // Two steps out, over the soft rim.
            let mut inside = vec![false; w * h];
            all.iter().for_each(|&p| inside[p] = true);
            let (mut then, mut now) = (Vec::new(), Vec::new());
            for &p in &all {
                let (x, y) = ((p % w) as i32, (p / w) as i32);
                for (dx, dy) in [(3, 0), (-3, 0), (0, 3), (0, -3)] {
                    let (u, v) = (x + dx, y + dy);
                    if u < 0 || v < 0 || u >= w as i32 || v >= h as i32 {
                        continue;
                    }
                    let q = v as usize * w + u as usize;
                    if !inside[q] {
                        then.push(apart(lab[one][p], plate[q]));
                        now.push(apart(plate[p], plate[q]));
                    }
                }
            }
            if median(&mut then) + 1.5 < median(&mut now) {
                all.iter().for_each(|&p| plate[p] = lab[one][p]);
            }
        }
    }
}

/// Fills the holes of the plate from what lies round them.
fn fill(plate: &mut [[f32; 3]], hole: &[bool], w: usize, h: usize) {
    let mut open: Vec<bool> = hole.to_vec();
    // Inward ring by ring, then smoothed.
    loop {
        let mut add = Vec::new();
        for i in (0..w * h).filter(|&i| open[i]) {
            let (mut sum, mut n) = ([0.0; 3], 0.0);
            for j in around(i, w, h).filter(|&j| !open[j]) {
                (0..3).for_each(|k| sum[k] += plate[j][k]);
                n += 1.0;
            }
            if n > 0.0 {
                add.push((i, sum.map(|s| s / n)));
            }
        }
        if add.is_empty() {
            break;
        }
        for (i, c) in add {
            plate[i] = c;
            open[i] = false;
        }
    }
    let holes: Vec<usize> = (0..w * h).filter(|&i| hole[i]).collect();
    for _ in 0..60 {
        for &i in &holes {
            let (mut sum, mut n) = ([0.0; 3], 0.0);
            for j in around(i, w, h) {
                (0..3).for_each(|k| sum[k] += plate[j][k]);
                n += 1.0;
            }
            plate[i] = sum.map(|s| s / n);
        }
    }
}

/// The four pixels beside one.
pub(crate) fn around(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    [
        (x > 0).then(|| i - 1),
        (x + 1 < w).then_some(i + 1),
        (y > 0).then(|| i.wrapping_sub(w)),
        (y + 1 < h).then_some(i + w),
    ]
    .into_iter()
    .flatten()
}

/// Mean over a square of 2r+1 pixels.
pub(crate) fn blur(v: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let line = |src: &[f32], n: usize, m: usize, get: &dyn Fn(usize, usize) -> usize| {
        let mut out = vec![0.0; src.len()];
        for j in 0..m {
            let mut sum = 0.0;
            for i in 0..=r.min(n - 1) {
                sum += src[get(i, j)];
            }
            for i in 0..n {
                let (lo, hi) = (i.saturating_sub(r), (i + r).min(n - 1));
                out[get(i, j)] = sum / (hi - lo + 1) as f32;
                if i + r + 1 < n {
                    sum += src[get(i + r + 1, j)];
                }
                if i >= r {
                    sum -= src[get(i - r, j)];
                }
            }
        }
        out
    };
    let a = line(v, w, h, &|i, j| j * w + i);
    line(&a, h, w, &|i, j| i * w + j)
}

/// Pictures after which the clip shows another place.
pub fn cuts(clip: &Clip) -> Vec<usize> {
    let small: Vec<Vec<[f32; 3]>> = clip
        .frames
        .iter()
        .map(|f| shrink(f, (clip.width, clip.height), (32, 18)).into_iter().map(lab).collect())
        .collect();
    let far = |a: usize, b: usize| {
        let mut v: Vec<f32> = small[a].iter().zip(&small[b]).map(|(p, q)| apart(*p, *q)).collect();
        let k = v.len() * 35 / 100;
        *v.select_nth_unstable_by(k, f32::total_cmp).1
    };
    let n = small.len();
    let mut out = Vec::new();
    for i in 1..n {
        // Not back to what it was: a flash is no cut.
        let (before, after) = (i.saturating_sub(4), (i + 6).min(n - 1));
        if far(i - 1, i) > 9.0 && far(before, after) > 9.0 && far(before, i - 1) < 6.0 && after > i {
            out.push(i);
        }
    }
    out
}

/// Cuts the effect out of a clip. Give the pictures as large as they are,
/// up to some 500 pixels: a small effect is looked at closely.
pub fn cutout(clip: &Clip, behind: &Behind) -> Result<Cutout, String> {
    let (mut far, at) = look(clip, behind)?;
    let Some(near) = closer(clip, &far, &at) else { return Ok(far) };
    let Ok((mut c, _)) = look(&near, behind) else { return Ok(far) };
    c.camera = c.camera.max(far.camera);
    c.flashes = std::mem::take(&mut far.flashes);
    c.notes = far.notes;
    Ok(c)
}

/// The piece of the pictures where the effect is, if that is a small one;
/// it goes along with the camera.
fn closer(clip: &Clip, c: &Cutout, at: &[[i32; 2]]) -> Option<Clip> {
    let (w, h) = (c.width, c.height);
    let mut heat = vec![0.0f32; w * h];
    for f in &c.cover {
        heat.iter_mut().zip(f).for_each(|(a, b)| *a += b);
    }
    let used = |along: usize, other: usize, at: &dyn Fn(usize, usize) -> usize| {
        let hot = |i: &usize| (0..other).map(|j| heat[at(*i, j)]).fold(0.0, f32::max) > 0.9;
        Some(((0..along).find(hot)?, (0..along).rev().find(hot)? + 1))
    };
    let (x0, x1) = used(w, h, &|x, y| y * w + x)?;
    let (y0, y1) = used(h, w, &|y, x| y * w + x)?;
    // Pixels of the clip to one worked on.
    let k = clip.width.max(clip.height) as f32 / WORK as f32;
    let (iw, ih) = (clip.width as f32 / k, clip.height as f32 / k);
    // Only what every picture shows.
    let lo = [0, 1].map(|a| at.iter().map(|p| p[a]).max().unwrap_or(0) as f32);
    let hi = [0, 1].map(|a| at.iter().map(|p| p[a]).min().unwrap_or(0) as f32);
    let pad = 4.0 + 0.12 * (x1 - x0).max(y1 - y0) as f32;
    let (x0, x1) = ((x0 as f32 - pad).max(lo[0]), (x1 as f32 + pad).min(hi[0] + iw));
    let (y0, y1) = ((y0 as f32 - pad).max(lo[1]), (y1 as f32 + pad).min(hi[1] + ih));
    let side = (x1 - x0).max(y1 - y0);
    if k <= 1.05 || side < 8.0 || (x1 - x0).min(y1 - y0) < 4.0 || side > 0.75 * iw.max(ih) {
        return None;
    }
    let (cw, ch) = ((((x1 - x0) * k) as usize).max(16), (((y1 - y0) * k) as usize).max(16));
    let frames = clip
        .frames
        .iter()
        .zip(at)
        .map(|(f, a)| {
            let ox = (((x0 - a[0] as f32) * k).max(0.0) as usize).min(clip.width.saturating_sub(cw));
            let oy = (((y0 - a[1] as f32) * k).max(0.0) as usize).min(clip.height.saturating_sub(ch));
            (oy..oy + ch)
                .flat_map(|y| &f[(y * clip.width + ox) * 3..(y * clip.width + ox + cw) * 3])
                .copied()
                .collect()
        })
        .collect();
    (cw <= clip.width && ch <= clip.height).then_some(Clip {
        width: cw,
        height: ch,
        fps: clip.fps,
        frames,
    })
}

/// One look; also where each picture lies on the canvas.
fn look(clip: &Clip, behind: &Behind) -> Result<(Cutout, Vec<[i32; 2]>), String> {
    let n = clip.frames.len();
    if n < 3 {
        return Err("at least three pictures are needed to see an effect move".into());
    }
    if clip.width < 16 || clip.height < 16 {
        return Err("the pictures are smaller than 16 pixels".into());
    }
    let k = (WORK as f64 / clip.width.max(clip.height) as f64).min(1.0);
    let small = |v: usize| ((v as f64 * k).round() as usize).max(8);
    let (iw, ih) = (small(clip.width), small(clip.height));
    let mut notes = Vec::new();
    let mut pictures: Vec<Vec<[f32; 3]>> = clip
        .frames
        .iter()
        .map(|f| shrink(f, (clip.width, clip.height), (iw, ih)).into_iter().map(lab).collect())
        .collect();

    // Before one plain colour nothing tells how the camera moves, and
    // rising flames would pass for it.
    let one = match behind {
        Behind::Find => one_colour(&pictures),
        _ => None,
    };

    // Where each picture lies on one canvas that stands still.
    let mut at = vec![[0i32; 2]; n];
    if !matches!(behind, Behind::Plain(_)) && one.is_none() {
        let light: Vec<Vec<f32>> = pictures.iter().map(|p| p.iter().map(|c| c[0]).collect()).collect();
        // Against one picture for as long as it still shows, so that slow
        // moves count and small mistakes do not add up.
        let (mut to, mut base) = (0, [0, 0]);
        let (mut way, mut moving) = ([0, 0], false);
        for i in 1..n {
            way = slide(&light[to], &light[i], (iw, ih), way);
            at[i] = [base[0] - way[0], base[1] - way[1]];
            if way != [0, 0] || moving {
                moving = true;
                let part = part(&light[to], &light[i], (iw, ih), way);
                pictures[i] = nudge(&pictures[i], (iw, ih), part);
            }
            if way[0].unsigned_abs() as usize * 5 > iw || way[1].unsigned_abs() as usize * 5 > ih {
                (to, base, way) = (i, at[i], [0, 0]);
            }
        }
    }
    let lo = [0, 1].map(|a| at.iter().map(|p| p[a]).min().unwrap_or(0));
    let hi = [0, 1].map(|a| at.iter().map(|p| p[a]).max().unwrap_or(0));
    let camera = (hi[0] - lo[0]).max(hi[1] - lo[1]) as f32 / iw as f32;
    let (mut w, mut h) = (iw + (hi[0] - lo[0]) as usize, ih + (hi[1] - lo[1]) as usize);
    if w > 3 * iw || h > 3 * ih {
        notes.push("the camera moves too far to follow: cut a shorter piece with from and to".into());
        (w, h) = (iw, ih);
        at = vec![lo; n];
    } else if camera > 0.03 {
        notes.push(format!(
            "the camera moves ({:.0}% of the picture's width); that was taken out (if it stands still, give `behind`)",
            camera * 100.0
        ));
    }
    let mut frames = Vec::with_capacity(n);
    let mut seen = Vec::with_capacity(n);
    for (p, a) in pictures.into_iter().zip(&at) {
        if (w, h) == (iw, ih) {
            frames.push(p);
            seen.push(vec![true; w * h]);
            continue;
        }
        let (mut f, mut s) = (vec![[0.0; 3]; w * h], vec![false; w * h]);
        let (ox, oy) = ((a[0] - lo[0]) as usize, (a[1] - lo[1]) as usize);
        for y in 0..ih {
            let to = (y + oy) * w + ox;
            f[to..to + iw].copy_from_slice(&p[y * iw..(y + 1) * iw]);
            s[to..to + iw].fill(true);
        }
        frames.push(f);
        seen.push(s);
    }

    // Film grain and compression: what changes everywhere all the time.
    let mut quiet: Vec<f32> = Vec::new();
    for i in (1..n).step_by((n / 12).max(1)) {
        let mut d: Vec<f32> = (0..w * h)
            .step_by(5)
            .filter(|&p| seen[i][p] && seen[i - 1][p])
            .map(|p| apart(frames[i][p], frames[i - 1][p]))
            .collect();
        quiet.push(median(&mut d));
    }
    let grain = median(&mut quiet).min(6.0);

    let plate = match behind {
        Behind::Plain(c) => vec![lab(*c); w * h],
        Behind::Picture(i) => {
            let i = (*i).min(n - 1);
            let mut p = frames[i].clone();
            let hole: Vec<bool> = seen[i].iter().map(|s| !s).collect();
            fill(&mut p, &hole, w, h);
            p
        }
        Behind::Find if one.is_some() => vec![one.unwrap_or_default(); w * h],
        Behind::Find => {
            let (mut p, sure) = usual(&frames, &seen, (3.0 * grain).max(2.5));
            came_to_stay(&mut p, &frames, &seen, (w, h), grain);
            // Where nothing is usual an effect burns all the time: what
            // it hides is guessed from what lies round it.
            let wild: Vec<f32> = sure.iter().map(|s| f32::from(*s < 0.3)).collect();
            let wild = blur(&wild, w, h, 2);
            let mut out = vec![false; w * h];
            let mut next: Vec<usize> = (0..w * h)
                .filter(|&i| (i % w == 0 || i % w == w - 1 || i < w || i >= w * (h - 1)) && wild[i] < 0.4)
                .collect();
            next.iter().for_each(|&i| out[i] = true);
            while let Some(i) = next.pop() {
                for j in around(i, w, h) {
                    if !out[j] && wild[j] < 0.4 {
                        out[j] = true;
                        next.push(j);
                    }
                }
            }
            hearts(&p, &frames, &wild, &mut out, (w, h));
            let holes = out.iter().filter(|o| !**o).count();
            if holes * 100 > w * h * 85 {
                notes.push("the whole picture changes all the time: give an area round the effect, or behind".into());
            } else if holes > 0 {
                // A little wider: the rim is half effect.
                let rim: Vec<f32> = out.iter().map(|o| f32::from(!*o)).collect();
                let hole: Vec<bool> = blur(&rim, w, h, 3).iter().map(|v| *v > 0.02).collect();
                if hole.iter().any(|h| !h) {
                    fill(&mut p, &hole, w, h);
                }
            }
            p
        }
    };

    let low = (3.0 * grain).max(4.0);
    let mut out = Cutout {
        width: w,
        height: h,
        fps: clip.fps,
        lab: frames,
        behind: plate,
        camera,
        seen,
        low,
        ..Default::default()
    };
    out.cover();
    let cover = &out.cover;
    let mass: Vec<f32> = cover.iter().map(|c| c.iter().sum()).collect();
    let most = mass.iter().copied().fold(0.0, f32::max);
    if most < 12.0 {
        return Err("no effect was found: nothing in these pictures changes against what stands behind it".into());
    }
    let there = |m: &f32| *m > (most * 0.03).max(3.0);
    let first = mass.iter().position(there).unwrap_or(0);
    let last = mass.iter().rposition(there).unwrap_or(n - 1);
    let open = [first == 0 && mass[0] > most * 0.12, last == n - 1 && mass[n - 1] > most * 0.12];
    if last - first < 2 {
        notes.push("the effect shows in fewer than three pictures: its movement cannot be judged".into());
    }
    (out.first, out.last, out.open, out.notes) = (first, last, open, notes);
    let at = at.iter().map(|a| [a[0] - lo[0], a[1] - lo[1]]).collect();
    Ok((out, at))
}

impl Cutout {
    /// The picture of the `k`th of `of` moments spread over its life.
    pub fn moment(&self, k: usize, of: usize) -> usize {
        let n = self.last - self.first + 1;
        let i = (self.first + ((k as f32 + 0.5) / of as f32 * n as f32) as usize).min(self.last);
        // Beside a flash of the whole picture, not in it.
        (i..=self.last).chain(self.first..i).find(|&j| !self.flashes[j]).unwrap_or(i)
    }

    /// The effect of one picture alone, over a dark grey: RGB8.
    pub fn picture(&self, i: usize) -> Vec<[u8; 3]> {
        const DARK: [f32; 3] = [24.0, 24.0, 28.0];
        self.lab[i]
            .iter()
            .zip(&self.cover[i])
            .map(|(l, v)| {
                let c = rgb_of(*l);
                std::array::from_fn(|k| (DARK[k] + (c[k] as f32 - DARK[k]) * v) as u8)
            })
            .collect()
    }

    /// The colour of the place where the effect is.
    pub fn place(&self) -> [u8; 3] {
        let (mut sum, mut n) = ([0.0; 3], 1e-6);
        for cover in &self.cover {
            for (v, c) in cover.iter().zip(&self.behind).filter(|(v, _)| **v > 0.0) {
                (0..3).for_each(|k| sum[k] += v * c[k]);
                n += v;
            }
        }
        rgb_of(sum.map(|s| s / n))
    }

    /// Works out what of each picture is effect.
    fn cover(&mut self) {
        let (w, h, n) = (self.width, self.height, self.lab.len());
        // Edges of the place wobble by half a pixel when the camera moves.
        let loose = self.camera > 0.0;
        let off = |c: [f32; 3], p: usize| {
            let d = apart(c, self.behind[p]);
            if !loose || d < self.low {
                return d;
            }
            let (x, y) = (p % w, p / w);
            let mut d = d;
            for v in y.saturating_sub(1)..(y + 2).min(h) {
                for u in x.saturating_sub(1)..(x + 2).min(w) {
                    d = d.min(apart(c, self.behind[v * w + u]));
                }
            }
            d
        };
        let mut cover: Vec<Vec<f32>> = Vec::with_capacity(n);
        let mut flashes = vec![false; n];
        for i in 0..n {
            let (lab, seen) = (&self.lab[i], &self.seen[i]);
            let raw: Vec<f32> = (0..w * h)
                .map(|p| {
                    if seen[p] {
                        ((off(lab[p], p) - self.low) / 14.0).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                })
                .collect();
            // A lone pixel is noise.
            let near = blur(&raw, w, h, 1);
            let c: Vec<f32> = raw.iter().zip(&near).map(|(r, n)| if *n < 0.12 { 0.0 } else { *r }).collect();
            let some = c.iter().filter(|v| **v > 0.3).count();
            let all = seen.iter().filter(|s| **s).count().max(1);
            flashes[i] = some * 100 > all * 88;
            cover.push(c);
        }
        if flashes.iter().filter(|f| **f).count() * 2 > n {
            // It fills the picture: that is the effect, not a flash.
            flashes.fill(false);
        }
        for i in 0..n {
            if flashes[i] {
                // What was there just before stands in for it.
                cover[i] = match (0..i).rev().find(|&j| !flashes[j]) {
                    Some(j) => cover[j].clone(),
                    None => vec![0.0; w * h],
                };
            }
        }
        (self.cover, self.flashes) = (cover, flashes);
    }

    /// The same, but blind to what is fainter than the other one's grain.
    pub(crate) fn as_grainy_as(&self, low: f32) -> Option<Cutout> {
        (low > self.low + 0.5).then(|| {
            let mut c = Cutout { low, ..self.clone() };
            c.cover();
            c
        })
    }
}
