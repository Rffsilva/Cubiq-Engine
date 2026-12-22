//! The whole model as one distance, with its colours.

use glam::Vec3;

use crate::model::*;
use crate::noise;
use crate::shape::Shape;

/// What a place on the surface is made of. sRGB, 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    pub rgb: Vec3,
    pub rough: f32,
    pub metal: f32,
    pub glow: f32,
}

impl Default for Paint {
    fn default() -> Self {
        Paint {
            rgb: Vec3::splat(0.7),
            rough: 0.75,
            metal: 0.0,
            glow: 0.0,
        }
    }
}

impl Paint {
    pub fn mix(self, b: Paint, t: f32) -> Paint {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Paint {
            rgb: self.rgb.lerp(b.rgb, t),
            rough: l(self.rough, b.rough),
            metal: l(self.metal, b.metal),
            glow: l(self.glow, b.glow),
        }
    }
}

/// Shapes worked out together: they blend into or cut each other.
#[derive(Clone, Debug)]
pub struct Group {
    pub items: Vec<usize>,
    pub lo: Vec3,
    pub hi: Vec3,
    /// Its thinnest shape.
    pub thin: f32,
    pub detail: f32,
    steps: Vec<Step>,
}

/// A group's shapes in order, with kit pieces worked out on their own.
#[derive(Clone, Debug)]
enum Step {
    Item(usize),
    /// Start of a piece: its box, how it joins, and where it ends.
    In(Vec3, Vec3, f32, usize),
    Out(f32),
}

pub struct Field<'a> {
    pub model: &'a Model,
    pub groups: Vec<Group>,
    pub lo: Vec3,
    pub hi: Vec3,
    pub size: f32,
    boxes: Vec<(Vec3, Vec3)>,
    /// Bounds of each part's own shapes, and how far they reach from the joint.
    parts: Vec<(Vec3, Vec3, f32)>,
    round: f32,
    wobble: f32,
    detail: f32,
}

/// Which way boards run on a shape, and which way they are split.
fn board_axes(i: &Item) -> (usize, usize) {
    let (a, b) = i.shape.bounds();
    let e = b - a;
    let mut ax = [0usize, 1, 2];
    ax.sort_by(|x, y| e[*y].total_cmp(&e[*x]));
    (ax[0], ax[1])
}

/// Height (-1 to 1) and tint of a surface at a place.
fn relief(s: Surface, p: Vec3, axes: (usize, usize)) -> (f32, f32) {
    match s {
        Surface::Smooth => (0.0, 0.0),
        Surface::Rough => {
            let n = noise::rough(p, 11);
            (n, n * 0.25)
        }
        Surface::Rock => {
            let (a, b, id) = noise::cells(p * 0.7, 3);
            let h = ((b - a) * 3.0).min(1.0) * 0.8 + noise::rough(p * 1.7, 5) * 0.3 - 0.5;
            (h, h * 0.3 + (id - 0.5) * 0.35)
        }
        Surface::Scales => {
            let (a, b, id) = noise::cells(p * Vec3::new(1.0, 0.75, 1.0), 9);
            let h = ((b - a) * 2.6).min(1.0);
            (h - 0.5, (h - 1.0) * 0.5 + (id - 0.5) * 0.2)
        }
        Surface::Fur => {
            let n = noise::rough(p * Vec3::new(2.2, 0.45, 2.2), 21);
            (n, n * 0.4)
        }
        Surface::Bark => {
            let n = noise::rough(p * Vec3::new(1.6, 0.3, 1.6), 31);
            let h = 1.0 - (n.abs() * 3.0).min(1.0);
            (-h, -h * 0.55)
        }
        Surface::Planks => {
            let (run, across) = axes;
            let v = p[across];
            let row = v.floor();
            let g = (0.5 - ((v - row) - 0.5).abs()) * 2.0;
            let q = p[run] * 0.3 + noise::hash1(row) * 7.0;
            let end = (0.5 - ((q - q.floor()) - 0.5).abs()) * 20.0;
            let h = -(1.0 - (g * 7.0).min(1.0).min(end.min(1.0)));
            let mut grain = p * 5.0;
            grain[run] *= 0.08;
            (
                h,
                h * 0.6 + (noise::hash1(row * 3.7 + q.floor()) - 0.5) * 0.35 + noise::smooth(grain, 41) * 0.12,
            )
        }
        Surface::Bricks => {
            let row = (p.y * 2.0).floor();
            let u = p.x + p.z + if row.rem_euclid(2.0) < 1.0 { 0.5 } else { 0.0 };
            let (fu, fv) = (u - u.floor(), p.y * 2.0 - row);
            let g = (0.5 - (fu - 0.5).abs()).min((0.5 - (fv - 0.5).abs()) * 0.5);
            let h = -(1.0 - (g * 12.0).min(1.0));
            (h, h * 0.45 + (noise::hash1(row * 7.3 + u.floor()) - 0.5) * 0.4)
        }
        Surface::Hammered => {
            let (a, _, _) = noise::cells(p, 13);
            let h = a.min(1.0) - 0.6;
            (h, h * 0.15)
        }
        Surface::Cloth => {
            let n = (p.x * 9.0).sin() * (p.y * 9.0).sin();
            (n * 0.5 + noise::smooth(p * 0.8, 51), n * 0.08 + noise::smooth(p, 52) * 0.1)
        }
    }
}

pub struct Hit {
    pub d: f32,
    /// The shape that is felt here.
    pub item: usize,
}

impl<'a> Field<'a> {
    pub fn new(model: &'a Model) -> Field<'a> {
        let st = &model.style;
        let boxes: Vec<(Vec3, Vec3)> = model.items.iter().map(|i| i.bounds()).collect();
        let mut parts = vec![(Vec3::MAX, Vec3::MIN, 0.0f32); model.parts.len()];
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for (i, b) in model.items.iter().zip(&boxes) {
            if i.op != Op::Add {
                continue;
            }
            let p = &mut parts[i.part];
            p.0 = p.0.min(b.0);
            p.1 = p.1.max(b.1);
            lo = lo.min(b.0);
            hi = hi.max(b.1);
        }
        for (p, m) in parts.iter_mut().zip(&model.parts) {
            let j = m.joint();
            p.2 = (p.1 - j).abs().max((j - p.0).abs()).length().max(1e-4);
        }
        let size = (hi - lo).max_element().max(1e-6);
        // Which group a part's shapes start in: melting parts join their parent.
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut root: Vec<usize> = (0..model.parts.len()).collect();
        for i in 0..model.parts.len() {
            if let (Some(p), true) = (model.parts[i].parent, model.parts[i].melt > 0.0) {
                root[i] = root[p];
            }
        }
        let melted: Vec<bool> = (0..root.len())
            .map(|i| root.iter().enumerate().any(|(j, r)| j != i && *r == root[i]))
            .collect();
        for r in 0..model.parts.len() {
            let mine: Vec<usize> = (0..model.items.len()).filter(|&i| root[model.items[i].part] == r).collect();
            if mine.is_empty() {
                continue;
            }
            // Up to the last cut or paint everything belongs together.
            let last = mine.iter().rposition(|&i| model.items[i].op != Op::Add).map_or(0, |i| i + 1);
            let last = if melted[r] {
                mine.iter()
                    .rposition(|&i| model.items[i].blend > 0.0 || model.parts[model.items[i].part].melt > 0.0)
                    .map_or(last, |i| last.max(i + 1))
            } else {
                last
            };
            let mut cur: Vec<usize> = mine[..last].to_vec();
            for &i in &mine[last..] {
                if model.items[i].blend <= 0.0 && !cur.is_empty() {
                    groups.push(std::mem::take(&mut cur));
                }
                cur.push(i);
            }
            groups.push(cur);
        }
        let mut f = Field {
            model,
            groups: vec![],
            lo,
            hi,
            size,
            boxes,
            parts,
            round: st.get("round") * size,
            wobble: st.get("wobble") * size,
            detail: st.get("detail"),
        };
        for g in groups {
            let adds = || g.iter().filter(|&&i| model.items[i].op == Op::Add);
            if adds().count() == 0 {
                continue;
            }
            let (mut a, mut b, mut thin, mut pad, mut detail) = (Vec3::MAX, Vec3::MIN, f32::MAX, 0.0f32, 1.0f32);
            for &i in adds() {
                let it = &model.items[i];
                a = a.min(f.boxes[i].0);
                b = b.max(f.boxes[i].1);
                let t = it.shape.thinnest() * it.stretch;
                thin = thin.min(if it.hollow > 0.0 { it.hollow } else { t });
                let c = &model.colours[it.colour];
                pad = pad.max(it.blend * 0.3 + c.depth * f.detail);
                detail = detail.max(model.parts[it.part].detail);
            }
            let pad = Vec3::splat(pad + f.wobble * 1.5 + f.round.min(thin) * 0.4 + size * 1e-3);
            let steps = f.steps(&g);
            f.groups.push(Group {
                items: g,
                lo: a - pad,
                hi: b + pad,
                thin,
                detail,
                steps,
            });
        }
        f
    }

    fn steps(&self, items: &[usize]) -> Vec<Step> {
        let m = self.model;
        // Only pieces that cut or paint need to stand alone.
        let mut sharp: Vec<u32> = items
            .iter()
            .filter(|&&i| m.items[i].op != Op::Add)
            .flat_map(|&i| m.items[i].within.clone())
            .collect();
        sharp.sort_unstable();
        sharp.dedup();
        let mut out: Vec<Step> = Vec::new();
        let mut open: Vec<(u32, usize)> = Vec::new();
        let close = |out: &mut Vec<Step>, open: &mut Vec<(u32, usize)>| {
            if let Some((_, at)) = open.pop() {
                let end = out.len();
                if let Step::In(_, _, k, e) = &mut out[at] {
                    *e = end;
                    let k = *k;
                    out.push(Step::Out(k));
                }
            }
        };
        for &i in items {
            let it = &m.items[i];
            let path: Vec<u32> = it.within.iter().copied().filter(|w| sharp.binary_search(w).is_ok()).collect();
            while open.len() > path.len() || open.iter().zip(&path).any(|(a, b)| a.0 != *b) {
                close(&mut out, &mut open);
            }
            for w in &path[open.len()..] {
                let k = it.blend.max(m.parts[it.part].melt);
                open.push((*w, out.len()));
                out.push(Step::In(Vec3::MAX, Vec3::MIN, k, 0));
            }
            if it.op == Op::Add {
                for (_, at) in &open {
                    if let Step::In(lo, hi, ..) = &mut out[*at] {
                        *lo = lo.min(self.boxes[i].0);
                        *hi = hi.max(self.boxes[i].1);
                    }
                }
            }
            out.push(Step::Item(i));
        }
        while !open.is_empty() {
            close(&mut out, &mut open);
        }
        out
    }

    /// The box of a group of one shape, in a turned frame.
    pub fn tight(&self, g: &Group, back: glam::Mat3) -> Option<(Vec3, Vec3)> {
        let [i] = g.items[..] else { return None };
        let it = &self.model.items[i];
        let (a, b) = it.shape.bounds();
        let pad = (g.hi - self.boxes[i].1).max_element();
        let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
        for k in 0..8 {
            let q = back
                * it.frame
                    .transform_point3(Vec3::new([a.x, b.x][k & 1], [a.y, b.y][k >> 1 & 1], [a.z, b.z][k >> 2]));
            lo = lo.min(q);
            hi = hi.max(q);
        }
        Some((lo - Vec3::splat(pad), hi + Vec3::splat(pad)))
    }

    /// Rounding grows small things a little too: that is what makes them bold.
    fn soften(&self, g: &Group) -> f32 {
        self.round.min(g.thin * 0.3)
    }

    pub fn at(&self, g: &Group, p: Vec3) -> Hit {
        let q = if self.wobble > 0.0 {
            let k = 5.5 / self.size;
            p + Vec3::new(noise::smooth(p * k, 1), noise::smooth(p * k, 2), noise::smooth(p * k, 3)) * self.wobble
        } else {
            p
        };
        let soft = self.soften(g);
        let m = self.model;
        let mut d = 1e9f32;
        let mut item = g.items[0];
        let mut outer: Vec<(f32, usize)> = Vec::new();
        let mut at = 0;
        while let Some(step) = g.steps.get(at) {
            at += 1;
            let i = match step {
                Step::Item(i) => *i,
                Step::In(lo, hi, k, end) => {
                    if (*lo - q).max(q - *hi).max(Vec3::ZERO).length() > d + k.max(soft * 1.5) {
                        at = end + 1;
                    } else {
                        outer.push((std::mem::replace(&mut d, 1e9), item));
                    }
                    continue;
                }
                Step::Out(k) => {
                    if let Some((e, was)) = outer.pop() {
                        let k = k.max(soft * 1.5);
                        if e < d {
                            item = was;
                        }
                        d = if k > 0.0 && d < 1e8 && e < 1e8 {
                            let h = (k - (d - e).abs()).max(0.0) / k;
                            d.min(e) - h * h * k * 0.25
                        } else {
                            d.min(e)
                        };
                    }
                    continue;
                }
            };
            let it = &m.items[i];
            if it.op == Op::Paint {
                continue;
            }
            let (lo, hi) = self.boxes[i];
            let far = (lo - q).max(q - hi).max(Vec3::ZERO).length();
            // Joints melt over the longer of the two distances.
            let k = it.blend.max(if it.op == Op::Add {
                m.parts[it.part].melt.max(soft * 1.5)
            } else {
                0.0
            });
            match it.op {
                Op::Add => {
                    if far > d + k {
                        continue;
                    }
                    let e = it.distance(q);
                    if e < d {
                        item = i;
                    }
                    d = if k > 0.0 && d < 1e8 {
                        let h = (k - (d - e).abs()).max(0.0) / k;
                        d.min(e) - h * h * k * 0.25
                    } else {
                        d.min(e)
                    };
                }
                Op::Cut => {
                    if d > 1e8 || far > 0.0 && k - far < d {
                        continue;
                    }
                    // The rounding added at the end must not fill the cut.
                    let e = soft * 0.35 - it.distance(q);
                    let h = if k > 0.0 { (k - (d - e).abs()).max(0.0) / k } else { 0.0 };
                    if e > d {
                        item = if it.colour == m.items[item].colour { item } else { i };
                    }
                    d = d.max(e) + h * h * k * 0.25;
                }
                Op::Keep => {
                    let e = it.distance(q) + soft * 0.35;
                    let h = if k > 0.0 { (k - (d - e).abs()).max(0.0) / k } else { 0.0 };
                    d = d.max(e) + h * h * k * 0.25;
                }
                Op::Paint => {}
            }
        }
        // Rounded: shrunk by the smooth joins, then grown back.
        d -= soft * 0.35;
        let c = &m.colours[m.items[item].colour];
        if c.surface != Surface::Smooth && self.detail > 0.0 {
            let depth = c.depth * self.detail;
            if d.abs() < depth * 3.0 {
                let it = &m.items[item];
                let local = it.back.transform_point3(q) * it.stretch / c.size;
                d -= relief(c.surface, local, board_axes(it)).0 * depth;
            }
            d *= 0.8;
        }
        Hit { d, item }
    }

    pub fn slope(&self, g: &Group, p: Vec3, e: f32) -> Vec3 {
        let f = |v: Vec3| self.at(g, p + v * e).d - self.at(g, p - v * e).d;
        Vec3::new(f(Vec3::X), f(Vec3::Y), f(Vec3::Z)).normalize_or(Vec3::Y)
    }

    /// All groups at once.
    pub fn whole(&self, p: Vec3, near: f32) -> f32 {
        let mut d = near;
        for g in &self.groups {
            let far = (g.lo - p).max(p - g.hi).max(Vec3::ZERO).length();
            if far < d {
                d = d.min(self.at(g, p).d);
            }
        }
        d
    }

    fn item_paint(&self, i: usize, p: Vec3) -> Paint {
        let it = &self.model.items[i];
        let c = &self.model.colours[it.colour];
        let mut rgb = c.rgb;
        if let Shape::Skin(s) = &it.shape {
            rgb = Vec3::from_array(s.colour(it.back.transform_point3(p)));
        }
        if let Some((to, along)) = c.to {
            let (lo, hi, reach) = self.parts[it.part];
            let part = &self.model.parts[it.part];
            let e = (hi - lo).max(Vec3::splat(1e-5));
            let u = (p - lo) / e;
            let t = match along {
                Along::Up => u.y,
                Along::Down => 1.0 - u.y,
                Along::Front => u.x,
                Along::Back => 1.0 - u.x,
                Along::Out => (u.z * 2.0 - 1.0).abs(),
                Along::Tip => (p - part.joint()).length() / reach * 1.15,
            };
            let t = t.clamp(0.0, 1.0);
            rgb = rgb.lerp(to, t * t * (3.0 - 2.0 * t));
        }
        let local = it.back.transform_point3(p) * it.stretch;
        if let Some((kind, to, every, amount)) = c.marks {
            let q = local / every;
            let on = match kind {
                Marks::Spots => {
                    let (a, _, id) = noise::cells(q, 77);
                    a < amount * (0.6 + id * 0.6)
                }
                Marks::Stripes => {
                    let v = q.y + noise::smooth(q * 0.8, 78) * 0.45;
                    v - v.floor() < amount
                }
                Marks::Patches => noise::rough(q * 0.8, 79) * 0.5 + 0.5 < amount,
            };
            if on {
                rgb = to;
            }
        }
        if c.surface != Surface::Smooth && self.detail > 0.0 {
            let t = relief(c.surface, local / c.size, board_axes(it)).1 * self.detail.min(1.5);
            rgb *= 1.0 + t;
        }
        Paint {
            rgb,
            rough: c.rough,
            metal: c.metal,
            glow: c.glow,
        }
    }

    /// The colour at a place on (or near) a group's surface.
    pub fn paint(&self, g: &Group, p: Vec3) -> (Paint, usize) {
        let m = self.model;
        let soft = self.soften(g);
        let mut d = 1e9f32;
        let mut out = Paint::default();
        let mut item = g.items[0];
        let mut outer: Vec<(f32, Paint, usize)> = Vec::new();
        let mut at = 0;
        while let Some(step) = g.steps.get(at) {
            at += 1;
            let i = match step {
                Step::Item(i) => *i,
                Step::In(lo, hi, k, end) => {
                    if (*lo - p).max(p - *hi).max(Vec3::ZERO).length() > d + k.max(soft * 1.5) {
                        at = end + 1;
                    } else {
                        outer.push((std::mem::replace(&mut d, 1e9), out, item));
                    }
                    continue;
                }
                Step::Out(k) => {
                    if let Some((e, was, wi)) = outer.pop() {
                        let kc = (k * 0.1).max(1e-6);
                        let t = if e > 1e8 {
                            0.0
                        } else if d > 1e8 {
                            1.0
                        } else {
                            ((d - e) / kc * 0.5 + 0.5).clamp(0.0, 1.0)
                        };
                        out = out.mix(was, t);
                        if e < d {
                            item = wi;
                        }
                        d = d.min(e);
                    }
                    continue;
                }
            };
            let it = &m.items[i];
            let (lo, hi) = self.boxes[i];
            let far = (lo - p).max(p - hi).max(Vec3::ZERO).length();
            let k = it.blend.max(m.parts[it.part].melt).max(soft * 1.5);
            match it.op {
                Op::Add => {
                    if far > d + k {
                        continue;
                    }
                    let e = it.distance(p);
                    // Colours meet over a much shorter way than shapes do.
                    let kc = (k * 0.1).max(1e-6);
                    let t = ((d - e) / kc * 0.5 + 0.5).clamp(0.0, 1.0);
                    let t = if d > 1e8 { 1.0 } else { t };
                    if t > 0.0 {
                        out = if t >= 1.0 {
                            self.item_paint(i, p)
                        } else {
                            out.mix(self.item_paint(i, p), t)
                        };
                    }
                    if e < d {
                        item = i;
                    }
                    let h = (k - (d - e).abs()).max(0.0) / k.max(1e-9);
                    d = d.min(e) - h * h * k * 0.25;
                }
                Op::Paint => {
                    if far > 0.0 {
                        continue;
                    }
                    let e = it.distance(p);
                    let t = if it.blend > 0.0 {
                        (0.5 - e / it.blend).clamp(0.0, 1.0)
                    } else {
                        (e < 0.0) as u8 as f32
                    };
                    if t > 0.0 {
                        out = out.mix(self.item_paint(i, p), t);
                    }
                }
                Op::Cut => {
                    if far > self.size * 0.01 {
                        continue;
                    }
                    let e = -it.distance(p);
                    if e > -self.size * 0.002 && it.colour != m.items[item].colour {
                        out = self.item_paint(i, p);
                    }
                    d = d.max(e);
                }
                Op::Keep => d = d.max(it.distance(p)),
            }
        }
        (out, item)
    }

    /// Colour with the style laid over it. `n` points out of the surface.
    pub fn finish(&self, paint: Paint, p: Vec3, n: Vec3) -> Paint {
        let s = &self.model.style;
        let mut o = paint;
        let k = self.size;
        let mut c = o.rgb;
        let mono = s.get("mono") as i32;
        if mono > 0 {
            let l = c.dot(Vec3::new(0.3, 0.59, 0.11));
            let (dark, pale, rough, metal) = match mono {
                1 => (0x6f6b64, 0xb9b3a6, 0.9, 0.0),
                2 => (0x4a2f18, 0xa9713a, 0.45, 0.85),
                3 => (0x8e4b34, 0xc9805f, 0.85, 0.0),
                4 => (0x6d4526, 0xb98550, 0.7, 0.0),
                5 => (0x1c1a1a, 0xf1ead9, 1.0, 0.0),
                6 => (0x9c6a14, 0xf2c14e, 0.3, 0.95),
                _ => (0x5fa8cf, 0xdff4ff, 0.12, 0.0),
            };
            let col = |h: u32| Vec3::new((h >> 16) as f32, (h >> 8 & 255) as f32, (h & 255) as f32) / 255.0;
            c = col(dark).lerp(col(pale), (l * 0.9 + 0.12).clamp(0.0, 1.0));
            o.rough = rough;
            o.metal = metal;
        }
        let flat = c.dot(Vec3::new(0.3, 0.59, 0.11));
        c = Vec3::splat(flat) + (c - Vec3::splat(flat)) * s.get("sat");
        c = (c - Vec3::splat(0.45)) * s.get("contrast") + Vec3::splat(0.45);
        c *= s.get("bright");
        let warm = s.get("warm");
        c += Vec3::new(warm, warm * 0.2, -warm);
        let grain = s.get("grain");
        if grain > 0.0 {
            let v = noise::rough(p * (9.0 / k), 61) * 0.7 + noise::rough(p * (34.0 / k), 62) * 0.3;
            c *= 1.0 + v * grain * 2.0;
        }
        let light = s.get("light");
        if light > 0.0 {
            let h = ((p.y - self.lo.y) / (self.hi.y - self.lo.y).max(1e-6)).clamp(0.0, 1.0);
            c *= 1.0 + light * (h - 0.6) * 0.9 + light * n.y * 0.45;
        }
        let shade = s.get("shade");
        let edges = s.get("edges");
        if shade > 0.0 {
            // How open the place is: what is met going straight out.
            let (mut hid, mut w) = (0.0, 0.5);
            for i in 1..=4 {
                let h = k * 0.011 * i as f32 * i as f32;
                let d = self.whole(p + n * h, h);
                hid += w * (1.0 - (d / h).clamp(0.0, 1.0));
                w *= 0.75;
            }
            let hid = (hid * 0.95).min(1.0);
            // Shadows lean to a cooler, deeper colour, as painters do.
            c = c.lerp(c * Vec3::new(0.36, 0.28, 0.4), hid * shade.min(1.0));
        }
        if edges > 0.0 {
            let h = k * 0.006;
            let d = self.whole(p - n * h, h);
            // On a ridge the way in is short on all sides.
            let e = ((h + d) / h).clamp(0.0, 1.0);
            let side = n.any_orthonormal_vector();
            let up = n.cross(side);
            let ridge: f32 = [side, -side, up, -up]
                .iter()
                .map(|v| (self.whole(p + *v * h * 1.4 - n * h * 0.25, h * 2.0) / h).clamp(0.0, 1.0))
                .sum::<f32>()
                * 0.4;
            let r = (ridge + e * 0.3).clamp(0.0, 1.0) * edges;
            c = c.lerp((c * 1.45 + Vec3::splat(0.07)).min(Vec3::ONE), r);
        }
        let steps = s.get("steps");
        if steps >= 2.0 {
            // Steps of light, not of each colour: no odd hues between.
            let l = c.max_element().max(1e-4);
            c *= ((l * steps).round().max(0.35) / steps) / l;
        }
        o.rough = (o.rough - s.get("gloss")).clamp(0.05, 1.0);
        o.rgb = c.clamp(Vec3::ZERO, Vec3::ONE);
        o
    }
}
