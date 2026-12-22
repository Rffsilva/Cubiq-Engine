//! Learning from pictures: what colours a picture has and where, how it
//! is drawn, the outline of the thing in it, and how like it a model
//! looks. Naming the art style is left to the agent, which sees better.

use std::collections::VecDeque;
use std::fmt::Write;

use glam::{Vec2, Vec3};

use crate::compare::lab;
use crate::draw::{Picture, View, draw, seen};
use crate::mesh::Mesh;
use crate::model::to_hex;
use crate::report::palette;
use crate::style::{Style, styles};

/// Longest side a picture is worked on at.
const SIDE: usize = 320;

/// A picture with the thing in it cut out of its background.
#[derive(Clone, Debug)]
pub struct Seen {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<Vec3>,
    /// True where the thing is.
    pub on: Vec<bool>,
    /// The background was plain enough to cut the thing out.
    pub cut_out: bool,
}

/// How a picture is drawn, in numbers.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hand {
    /// Average lightness, 0 to 100.
    pub light: f32,
    /// From the darkest twentieth to the lightest.
    pub contrast: f32,
    /// Average strength of colour, 0 grey to about 100.
    pub colour: f32,
    /// Warm (+, yellow) or cold (-, blue).
    pub warm: f32,
    /// Share of the outline that has a dark line along it, 0 to 1.
    pub lines: f32,
    /// Share of the surface with one even colour, 0 to 1.
    pub flat: f32,
    /// Fine roughness of the surface.
    pub grain: f32,
}

impl Hand {
    fn list(&self) -> [f32; 7] {
        // Each over what makes a plain difference to the eye.
        [
            self.light / 14.0,
            self.contrast / 16.0,
            self.colour / 14.0,
            self.warm / 20.0,
            self.lines / 0.14,
            self.flat / 0.16,
            self.grain / 0.8,
        ]
    }

    pub fn from(&self, o: &Hand) -> f32 {
        let (a, b) = (self.list(), o.list());
        (a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>() / a.len() as f32).sqrt()
    }
}

impl Seen {
    /// From the bytes of a PNG, JPEG or WebP file.
    pub fn read(bytes: &[u8]) -> Result<Seen, String> {
        let i = image::load_from_memory(bytes).map_err(|e| format!("this is not a PNG, JPEG or WebP picture: {e}"))?;
        let i = i.thumbnail(SIDE as u32, SIDE as u32).to_rgba8();
        let (w, h) = (i.width() as usize, i.height() as usize);
        if w < 8 || h < 8 {
            return Err("the picture is too small".into());
        }
        let clear = i.pixels().filter(|p| p.0[3] < 128).count() > w * h / 50;
        let rgb = i
            .pixels()
            .map(|p| Vec3::new(p.0[0] as f32, p.0[1] as f32, p.0[2] as f32) / 255.0)
            .collect();
        if clear {
            return Ok(Seen {
                width: w,
                height: h,
                rgb,
                on: i.pixels().map(|p| p.0[3] >= 128).collect(),
                cut_out: true,
            });
        }
        Ok(Seen::cut(w, h, rgb))
    }

    /// Our own drawing, without floor or shadow.
    pub fn of(m: &Mesh, v: &View, s: &Style) -> Seen {
        let v = View { ground: false, ..*v };
        let p = draw(m, &v, s);
        let rgb = p
            .rgb
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) / 255.0)
            .collect();
        Seen {
            width: v.width,
            height: v.height,
            rgb,
            on: seen(m, &v).iter().map(|f| *f != u32::MAX).collect(),
            cut_out: true,
        }
    }

    /// Takes away what runs in from the borders without a sharp edge.
    fn cut(w: usize, h: usize, rgb: Vec<Vec3>) -> Seen {
        let l: Vec<Vec3> = rgb.iter().map(|c| lab(*c)).collect();
        let edge: Vec<usize> = (0..w)
            .flat_map(|x| [x, (h - 1) * w + x])
            .chain((0..h).flat_map(|y| [y * w, y * w + w - 1]))
            .collect();
        // The border's usual colour.
        let mut mid = Vec3::ZERO;
        for k in 0..3 {
            let mut v: Vec<f32> = edge.iter().map(|i| l[*i][k]).collect();
            v.sort_by(f32::total_cmp);
            mid[k] = v[v.len() / 2];
        }
        let like = edge.iter().filter(|i| (l[**i] - mid).length() < 22.0).count() as f32 / edge.len() as f32;
        let mut on = vec![true; w * h];
        if like > 0.7 {
            let mut q: VecDeque<usize> = edge.iter().copied().filter(|i| (l[*i] - mid).length() < 22.0).collect();
            for i in &q {
                on[*i] = false;
            }
            while let Some(i) = q.pop_front() {
                let (x, y) = (i % w, i / w);
                let next = [
                    (x > 0).then(|| i - 1),
                    (x + 1 < w).then(|| i + 1),
                    (y > 0).then(|| i - w),
                    (y + 1 < h).then(|| i + w),
                ];
                for j in next.into_iter().flatten() {
                    // Soft shading of a studio wall is still wall.
                    if on[j] && (l[j] - l[i]).length() < 5.0 && (l[j] - mid).length() < 34.0 {
                        on[j] = false;
                        q.push_back(j);
                    }
                }
            }
        }
        let left = on.iter().filter(|o| **o).count() as f32 / on.len() as f32;
        let cut_out = like > 0.7 && (0.02..0.93).contains(&left);
        if !cut_out {
            on = vec![true; w * h];
        }
        Seen {
            width: w,
            height: h,
            rgb,
            on,
            cut_out,
        }
    }

    /// Corners of the thing: left, top, right, bottom in pixels.
    pub fn frame(&self) -> (usize, usize, usize, usize) {
        let mut b = (usize::MAX, usize::MAX, 0, 0);
        for (i, _) in self.on.iter().enumerate().filter(|o| *o.1) {
            let (x, y) = (i % self.width, i / self.width);
            b = (b.0.min(x), b.1.min(y), b.2.max(x + 1), b.3.max(y + 1));
        }
        if b.0 == usize::MAX { (0, 0, self.width, self.height) } else { b }
    }

    /// Main colours: colour, share, and where it is (0 top to 1 bottom).
    pub fn colours(&self, most: usize) -> Vec<(Vec3, f32, f32)> {
        let mut bins = std::collections::BTreeMap::<[i32; 3], (Vec3, f32)>::new();
        for (c, _) in self.rgb.iter().zip(&self.on).filter(|o| *o.1) {
            let b = bins.entry((*c * 20.0).round().as_ivec3().to_array()).or_default();
            b.0 += *c;
            b.1 += 1.0;
        }
        let all: f32 = bins.values().map(|b| b.1).sum();
        let p = palette(bins.into_values().map(|(c, n)| (c / n, n / all.max(1.0))).collect(), most);
        let (_, top, _, low) = self.frame();
        let mut at = vec![(0.0f32, 0.0f32); p.len()];
        let ls: Vec<Vec3> = p.iter().map(|c| lab(c.0)).collect();
        for (i, c) in self.rgb.iter().enumerate().filter(|c| self.on[c.0]) {
            let l = lab(*c);
            if let Some(k) = (0..ls.len()).min_by(|a, b| (ls[*a] - l).length().total_cmp(&(ls[*b] - l).length())) {
                at[k].0 += ((i / self.width) as f32 + 0.5 - top as f32) / (low - top).max(1) as f32;
                at[k].1 += 1.0;
            }
        }
        p.into_iter()
            .zip(at)
            .map(|((c, w), a)| (c, w, if a.1 > 0.0 { a.0 / a.1 } else { 0.5 }))
            .collect()
    }

    pub fn hand(&self) -> Hand {
        let l: Vec<Vec3> = self.rgb.iter().map(|c| lab(*c)).collect();
        let (w, h) = (self.width, self.height);
        let mut light: Vec<f32> = l.iter().zip(&self.on).filter(|o| *o.1).map(|l| l.0.x).collect();
        if light.is_empty() {
            return Hand::default();
        }
        light.sort_by(f32::total_cmp);
        let n = light.len() as f32;
        let mut o = Hand {
            light: light.iter().sum::<f32>() / n,
            contrast: light[(n * 0.95) as usize] - light[(n * 0.05) as usize],
            ..Hand::default()
        };
        for (l, _) in l.iter().zip(&self.on).filter(|o| *o.1) {
            o.colour += Vec2::new(l.y, l.z).length() / n;
            o.warm += l.z / n;
        }
        let (mut ring, mut dark, mut plain, mut smooth) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut rough: Vec<f32> = Vec::new();
        for y in 4..h.saturating_sub(4) {
            for x in 4..w.saturating_sub(4) {
                let i = y * w + x;
                if !self.on[i] {
                    continue;
                }
                let c = l[i];
                let near = [1, w];
                let step = near.iter().map(|k| (l[i + k] - l[i - k]).length()).fold(0.0, f32::max);
                // Just inside the outline: a drawn line is darker than what
                // comes after it.
                for (out, inn) in [(i - 1, i + 4), (i + 1, i - 4), (i - w, i + 4 * w), (i + w, i - 4 * w)] {
                    if !self.on[out] && self.on[inn] && l[inn].x > 25.0 {
                        ring += 1.0;
                        dark += (l[i].x.min(l[(i + inn) / 2].x) < l[inn].x - 14.0 && l[i].x < 40.0) as u8 as f32;
                    }
                }
                if step <= 16.0 && self.on[i - 1] && self.on[i + 1] && self.on[i - w] && self.on[i + w] {
                    smooth += 1.0;
                    let far = near.iter().map(|k| (l[i + 3 * k] - l[i - 3 * k]).length()).fold(0.0, f32::max);
                    plain += (far < 1.6) as u8 as f32;
                    rough.push((c * 4.0 - l[i - 1] - l[i + 1] - l[i - w] - l[i + w]).length() * 0.25);
                }
            }
        }
        o.lines = dark / ring.max(1.0);
        o.flat = plain / smooth.max(1.0);
        rough.sort_by(f32::total_cmp);
        o.grain = rough.get(rough.len() / 2).copied().unwrap_or(0.0);
        o
    }

    /// The outline cut to its frame, `n` rows high and as wide, standing in
    /// the middle.
    fn shape(&self, n: usize) -> Vec<bool> {
        let (x0, y0, x1, y1) = self.frame();
        let k = (y1 - y0).max(x1 - x0) as f32 / n as f32;
        let mid = (x0 + x1) as f32 * 0.5;
        let mut out = vec![false; n * n];
        for y in 0..n {
            for x in 0..n {
                let (px, py) = (
                    mid + (x as f32 + 0.5 - n as f32 * 0.5) * k,
                    y1 as f32 - (n as f32 - y as f32 - 0.5) * k,
                );
                if px >= 0.0 && py >= 0.0 && (px as usize) < self.width && (py as usize) < self.height {
                    out[y * n + x] = self.on[py as usize * self.width + px as usize];
                }
            }
        }
        out
    }

    /// The outline in letters, for reading.
    pub fn letters(&self) -> String {
        const N: usize = 56;
        let s = self.shape(N);
        let rows: Vec<String> = (0..N / 2)
            .map(|y| {
                (0..N)
                    .map(|x| if s[y * 2 * N + x] || s[(y * 2 + 1) * N + x] { '#' } else { ' ' })
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect();
        let left = rows
            .iter()
            .filter(|r| !r.is_empty())
            .map(|r| r.len() - r.trim_start().len())
            .min()
            .unwrap_or(0);
        rows.iter()
            .skip_while(|r| r.is_empty())
            .map(|r| r.get(left..).unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Width of the thing at each tenth of its height, from the top, as a
    /// share of its height.
    pub fn widths(&self) -> Vec<f32> {
        let (x0, y0, x1, y1) = self.frame();
        let h = (y1 - y0).max(1);
        (0..10)
            .map(|k| {
                let y = y0 + (k * 2 + 1) * h / 20;
                let row: Vec<usize> = (x0..x1).filter(|x| self.on[y.min(self.height - 1) * self.width + x]).collect();
                row.last().map_or(0.0, |l| (l + 1 - row[0]) as f32 / h as f32)
            })
            .collect()
    }
}

/// A picture in words: colours to write, style to start from, outline.
pub fn describe(p: &Seen) -> String {
    let mut o = String::new();
    let (x0, y0, x1, y1) = p.frame();
    let h = p.hand();
    if p.cut_out {
        let _ = writeln!(
            o,
            "the thing in it is {:.2} times as wide as it is tall",
            (x1 - x0) as f32 / (y1 - y0).max(1) as f32
        );
    } else {
        let _ = writeln!(
            o,
            "the background is busy, so everything below is about the whole picture; crop or cut out the thing for its outline"
        );
    }
    let _ = writeln!(o, "colours, most first (ready to paste; where = height in the picture):");
    for (i, (c, w, at)) in p.colours(8).iter().enumerate() {
        let at = [
            "at the top",
            "above the middle",
            "in the middle",
            "below the middle",
            "at the bottom",
        ][((at * 5.0) as usize).min(4)];
        let _ = writeln!(o, "  color c{} {}    // {:.0}%, {at}", i + 1, to_hex(*c), w * 100.0);
    }
    let _ = writeln!(
        o,
        "how it is drawn: lightness {:.0} of 100, light to dark {:.0}, colour strength {:.0}, {} ({:+.0}), a dark line along {:.0}% of the outline, even colour on {:.0}% of the surface, grain {:.2}",
        h.light,
        h.contrast,
        h.colour,
        if h.warm > 6.0 {
            "warm"
        } else if h.warm < -6.0 {
            "cold"
        } else {
            "neutral"
        },
        h.warm,
        h.lines * 100.0,
        h.flat * 100.0,
        h.grain
    );
    // The colours above are as painted, so the style need not push them.
    let mut set = vec!["sat=1 bright=1 contrast=1 warm=0".to_string()];
    if h.lines > 0.2 {
        set.push(format!("outline={}", if h.lines > 0.4 { 3 } else { 2 }));
    }
    set.push(if h.flat > 0.55 {
        "bands=3 grain=0".into()
    } else {
        format!("grain={:.2}", (h.grain * 0.05).clamp(0.0, 0.15))
    });
    let _ = writeln!(o, "settings it asks for: {}", set.join(" "));
    let _ = writeln!(
        o,
        "Look at the picture yourself to name its style, then write `style NAME {}`. Styles:",
        set.join(" ")
    );
    for s in styles().iter().filter(|s| s.name != "plain") {
        let _ = writeln!(o, "  {}: {}", s.name, s.about);
    }
    if p.cut_out {
        let _ = writeln!(
            o,
            "width at each tenth of the height, from the top, as a share of the height: {}",
            p.widths().iter().map(|w| format!("{w:.2}")).collect::<Vec<_>>().join(" ")
        );
        let _ = writeln!(o, "outline:\n{}", p.letters());
    }
    o
}

#[derive(Clone, Debug)]
pub struct Like {
    /// 0 to 100.
    pub score: f32,
    pub outline: f32,
    pub colours: f32,
    pub drawn: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub text: String,
}

/// Share two outlines have in common.
fn common(a: &[bool], b: &[bool]) -> f32 {
    let (s, u) = a
        .iter()
        .zip(b)
        .fold((0, 0), |(s, u), (a, b)| (s + (*a && *b) as u32, u + (*a || *b) as u32));
    s as f32 / u.max(1) as f32
}

/// How like the picture a model looks, from the side that fits best (or
/// from `from`, yaw and pitch).
pub fn like(m: &Mesh, s: &Style, p: &Seen, from: Option<(f32, f32)>) -> Like {
    const N: usize = 96;
    let want = p.shape(N);
    let outline = |yaw: f32, pitch: f32| {
        let v = View {
            width: 200,
            height: 200,
            yaw,
            pitch,
            ground: false,
            ..View::default()
        };
        let on: Vec<bool> = seen(m, &v).iter().map(|f| *f != u32::MAX).collect();
        let o = Seen {
            width: 200,
            height: 200,
            rgb: Vec::new(),
            on,
            cut_out: true,
        };
        (common(&o.shape(N), &want), yaw, pitch)
    };
    let best = |v: Vec<(f32, f32)>| v.into_iter().map(|(y, p)| outline(y, p)).max_by(|a, b| a.0.total_cmp(&b.0));
    let mut at = (0.0, 30.0, 10.0);
    if let Some((y, p)) = from {
        at = outline(y, p);
    } else if p.cut_out {
        at = best((0..24).flat_map(|k| [0.0, 25.0].map(|p| (k as f32 * 15.0, p))).collect()).unwrap_or(at);
        at = best(
            [-7.0, 0.0, 7.0]
                .iter()
                .flat_map(|a| [-10.0, 0.0, 10.0].map(|b| (at.1 + a, at.2 + b)))
                .collect(),
        )
        .unwrap_or(at);
    }
    let ours = Seen::of(
        m,
        &View {
            width: 320,
            height: 320,
            yaw: at.1,
            pitch: at.2,
            ..View::default()
        },
        s,
    );
    let (a, b) = (ours.colours(10), p.colours(10));
    // How far each colour is from the nearest one of the other side.
    let miss = |a: &[(Vec3, f32, f32)], b: &[(Vec3, f32, f32)]| {
        let all: f32 = a.iter().map(|c| c.1).sum();
        a.iter()
            .map(|c| {
                c.1 * b
                    .iter()
                    .map(|d| ((lab(c.0) - lab(d.0)).length() + (c.2 - d.2).abs() * 15.0 + (1.0 - (d.1 / c.1).min(1.0)) * 12.0).min(70.0))
                    .fold(70.0, f32::min)
            })
            .sum::<f32>()
            / all.max(1e-6)
    };
    let colours = 100.0 * (-(miss(&a, &b) + miss(&b, &a)) * 0.5 / 32.0).exp();
    let (ha, hb) = (ours.hand(), p.hand());
    let drawn = 100.0 * (-ha.from(&hb) * 0.7).exp();
    let shape = at.0 * 100.0;
    let score = if p.cut_out {
        shape * 0.5 + colours * 0.3 + drawn * 0.2
    } else {
        colours * 0.6 + drawn * 0.4
    };

    let mut t = String::new();
    let _ = writeln!(
        t,
        "{score:.0} of 100 alike, seen from yaw {:.0}, pitch {:.0}",
        (at.1 + 360.0) % 360.0,
        at.2
    );
    if p.cut_out {
        let _ = writeln!(t, "outline {shape:.0} (share that both cover; 85 is very close)");
        let (wa, wb) = (ours.widths(), p.widths());
        let mut off: Vec<(usize, f32)> = wa
            .iter()
            .zip(&wb)
            .map(|(a, b)| a - b)
            .enumerate()
            .filter(|o| o.1.abs() > 0.05)
            .collect();
        off.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
        for (k, d) in off.iter().take(4) {
            let _ = writeln!(
                t,
                "  at {:.0}% of the height ours is {} ({:.2} of the height, the picture has {:.2})",
                95.0 - *k as f32 * 10.0,
                if *d > 0.0 { "too wide" } else { "too narrow" },
                wa[*k],
                wb[*k]
            );
        }
    }
    let _ = writeln!(t, "colours {colours:.0}");
    for (c, w, _) in b.iter().filter(|c| c.1 > 0.02) {
        let near = a.iter().map(|d| (lab(d.0) - lab(*c)).length()).fold(f32::MAX, f32::min);
        if near > 20.0 {
            let _ = writeln!(t, "  missing: {} covers {:.0}% of the picture", to_hex(*c), w * 100.0);
        }
    }
    for (c, w, _) in a.iter().filter(|c| c.1 > 0.02) {
        let near = b.iter().map(|d| (lab(d.0) - lab(*c)).length()).fold(f32::MAX, f32::min);
        if near > 20.0 {
            let _ = writeln!(t, "  not in the picture: {} covers {:.0}% of ours", to_hex(*c), w * 100.0);
        }
    }
    let _ = writeln!(t, "way of drawing {drawn:.0}");
    let hints = [
        (ha.light - hb.light, 10.0, "too light: lower `bright`", "too dark: raise `bright`"),
        (
            ha.contrast - hb.contrast,
            14.0,
            "too much light and dark: lower `contrast` and `shade`",
            "too even: raise `contrast` and `shade`",
        ),
        (ha.colour - hb.colour, 9.0, "too colourful: lower `sat`", "too grey: raise `sat`"),
        (ha.warm - hb.warm, 10.0, "too warm: lower `warm`", "too cold: raise `warm`"),
        (
            ha.lines - hb.lines,
            0.12,
            "too many dark lines: lower `outline`",
            "the picture has more dark lines: raise `outline`",
        ),
        (
            ha.flat - hb.flat,
            0.15,
            "too flat: raise `grain` and `shade`, lower `bands`",
            "the picture is flatter: lower `grain` and `shade`, set `bands`",
        ),
    ];
    for (d, big, over, under) in hints {
        if d.abs() > big {
            let _ = writeln!(t, "  {}", if d > 0.0 { over } else { under });
        }
    }
    Like {
        score,
        outline: shape,
        colours,
        drawn,
        yaw: at.1,
        pitch: at.2,
        text: t,
    }
}

/// Ours left, the picture right.
pub fn beside(m: &Mesh, s: &Style, p: &Seen, l: &Like, size: usize) -> Picture {
    let mut o = Picture::new(size * 2, size, [255; 3]);
    o.put(
        &draw(
            m,
            &View {
                width: size,
                height: size,
                yaw: l.yaw,
                pitch: l.pitch,
                ..View::default()
            },
            s,
        ),
        0,
        0,
    );
    let k = p.width.max(p.height) as f32 / size as f32;
    let (dx, dy) = ((size as f32 - p.width as f32 / k) * 0.5, (size as f32 - p.height as f32 / k) * 0.5);
    let mut q = Picture::new(size, size, [255; 3]);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = ((x as f32 - dx) * k, (y as f32 - dy) * k);
            if px >= 0.0 && py >= 0.0 && (px as usize) < p.width && (py as usize) < p.height {
                let c = (p.rgb[py as usize * p.width + px as usize] * 255.0).round();
                q.rgb[(y * size + x) * 3..(y * size + x) * 3 + 3].copy_from_slice(&[c.x as u8, c.y as u8, c.z as u8]);
            }
        }
    }
    o.put(&q, size, 0);
    o
}
