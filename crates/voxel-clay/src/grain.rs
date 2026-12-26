//! Surfaces that follow the piece they are on: boards, the grain of wood,
//! rows of stitches; and veined stone. Drawn larger where faces or voxels
//! are too coarse to show them.

use std::f32::consts::TAU;

use glam::{Vec3, Vec3Swizzles};

use crate::model::{Colour, Item, Surface};
use crate::noise::{cells, cells_at, hash1, hash3, rough, smooth};
use crate::shape::Shape;

/// 0 below `a`, 1 above `b`, soft between.
fn ramp(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Which way a shape is long, and how big it is there.
#[derive(Clone, Copy, Debug)]
pub struct Lie {
    /// Axes: along, across, and the last one.
    axes: [usize; 3],
    mid: Vec3,
    /// Half sizes in the order of `axes`, in metres.
    half: Vec3,
    /// Turned round the axis along: staves and stitches go around it.
    round: bool,
    /// Scales point to the far end of the axis along (1) or back (-1).
    tip: f32,
    ball: bool,
    /// Where hair and scales point, for shapes with flat sides: a roof has
    /// rows of shingles down each of its slopes.
    flat: Option<Vec3>,
}

/// A place on a piece, in metres.
struct Spot {
    along: f32,
    a: f32,
    b: f32,
}

impl Lie {
    /// `way`: where hair and scales point, in the shape's own frame.
    pub fn new(i: &Item, c: &Colour, way: Vec3) -> Lie {
        let knit = matches!(c.surface, Surface::Knit | Surface::Feathers | Surface::Wicker);
        let (lo, hi) = i.shape.bounds();
        let e = hi - lo;
        let mut axes = [0usize, 1, 2];
        axes.sort_by(|x, y| e[*y].total_cmp(&(e[*x] * 1.0001)));
        if let Shape::Loft { plane, .. } = &i.shape {
            let k = plane.across();
            axes.sort_by_key(|x| *x != k);
        }
        // Stitches run up a hat, a sleeve or a jumper, however wide it is,
        // and feathers hang down a body.
        let run = c.run.or(knit.then_some(1));
        if let Some(k) = run {
            axes.sort_by_key(|x| *x != k);
        }
        let half = Vec3::new(e[axes[0]], e[axes[1]], e[axes[2]]) * 0.5 * i.stretch;
        let (half, round) = match &i.shape {
            Shape::Tube { stops, .. } => {
                let long = stops.windows(2).map(|w| w[0].at.distance(w[1].at)).sum::<f32>();
                let r = stops.iter().map(|s| s.wide.max(s.thin)).fold(0.0, f32::max);
                (Vec3::new(long * 0.5, r, r) * i.stretch, true)
            }
            Shape::Ring { big, wide, tall, .. } => (Vec3::new(big * TAU * 0.5, *wide, *tall) * i.stretch, true),
            Shape::Cyl { .. } | Shape::Lathe { .. } | Shape::Ball { .. } => (half, axes[0] == 1),
            _ => (half, false),
        };
        // A tube counts from its start on, others along their axis.
        let on = match &i.shape {
            Shape::Tube { stops, .. } => {
                let k = stops.len() / 2;
                way.dot(stops[k].at - stops[k.saturating_sub(1)].at)
            }
            _ => way[axes[0]],
        };
        Lie {
            axes,
            mid: (lo + hi) * 0.5,
            half: half.max(Vec3::splat(1e-6)),
            round,
            tip: if on < 0.0 { -1.0 } else { 1.0 },
            ball: matches!(i.shape, Shape::Ball { .. }),
            flat: matches!(i.shape, Shape::Box { .. } | Shape::Hull { .. } | Shape::Plate { .. }).then(|| match c.run {
                Some(k) => Vec3::AXES[k] * if way[k] > 0.0 { 1.0 } else { -1.0 },
                None => way.normalize_or(Vec3::NEG_Y),
            }),
        }
    }

    fn spot(&self, i: &Item, p: Vec3) -> Spot {
        let k = i.stretch;
        match &i.shape {
            Shape::Tube { .. } => {
                let (along, a, b) = i.shape.beside(p);
                Spot {
                    along: along * k - self.half.x,
                    a: a * k,
                    b: b * k,
                }
            }
            Shape::Ring { big, .. } => Spot {
                along: p.z.atan2(p.x) * big * k,
                a: (p.x.hypot(p.z) - big) * k,
                b: p.y * k,
            },
            _ => {
                let q = (p - self.mid) * k;
                Spot {
                    along: q[self.axes[0]],
                    a: q[self.axes[1]],
                    b: q[self.axes[2]],
                }
            }
        }
    }

    /// How large the pattern is on this piece. Without a size of its own it
    /// is no larger than suits the piece: boards are at most a quarter as
    /// wide as it is.
    pub fn size(&self, c: &Colour) -> f32 {
        let most = match c.surface {
            _ if c.sized => return c.size,
            Surface::Planks => 0.5,
            Surface::Wood => 0.2,
            Surface::Marble => 1.5,
            Surface::Rough => 0.6,
            Surface::Rock => 0.8,
            Surface::Layers => 0.25,
            Surface::Driftwood => 0.5,
            Surface::Husk => 0.25,
            Surface::Rings => 0.4,
            Surface::Bark | Surface::Bricks => 0.4,
            Surface::Scales => 0.3,
            Surface::Hammered | Surface::Feathers => 0.35,
            Surface::Knit => 0.2,
            Surface::Wicker => 0.3,
            Surface::Cloth => 0.12,
            Surface::Fur => 0.08,
            _ => return c.size,
        };
        c.size.min(self.half.y * most).max(2e-4)
    }

    /// How deep it is: when the text does not say, an eighth of its size and
    /// little against the thickness of the piece.
    pub fn depth(&self, c: &Colour) -> f32 {
        if c.deep {
            return c.depth;
        }
        let share = match c.surface {
            // A sheet is bent as a whole, however thin.
            Surface::Corrugated => return self.size(c) * 0.2,
            Surface::Cloth => 0.04,
            Surface::Bark | Surface::Rock => 0.16,
            Surface::Layers => 0.25,
            Surface::Rings => 0.08,
            _ => 0.12,
        };
        (self.size(c) * share).min(self.half.z * 0.12)
    }

    /// Height (-1 to 1), tint, and how much of the colour of lines there is.
    /// `least`: size of the faces or voxels that show it.
    pub fn feel(&self, i: &Item, c: &Colour, nth: usize, p: Vec3, least: f32) -> (f32, f32, f32) {
        let own = |k: i32| hash3(nth as i32, k, 7, 905);
        match c.surface {
            Surface::Planks => {
                let (h, t) = self.planks(&self.spot(i, p), self.size(c).max(least * 3.0), least);
                (h, t, 0.0)
            }
            Surface::Wood => {
                let (t, l) = wood(&self.spot(i, p), self.size(c).max(least * 2.5), own(1), own(2), least);
                // Deep only when the text says how deep.
                (if c.deep { -l } else { 0.0 }, t, l)
            }
            Surface::Marble => {
                let size = self.size(c);
                let q = p * i.stretch / size + Vec3::new(own(1), own(2), own(3)) * 40.0;
                let (t, l) = marble(q, least / size);
                (0.0, t, l)
            }
            Surface::Wicker => self.wicker(&self.spot(i, p), self.size(c).max(least * 5.0)),
            Surface::Feathers => self.feathers(&self.spot(i, p), self.size(c).max(least * 4.0)),
            Surface::Scales => {
                let size = self.size(c).max(least * 3.4);
                self.scales(self.down(i, p, size).unwrap_or_else(|| self.around(&self.spot(i, p), size)), size)
            }
            Surface::Rock | Surface::Layers => {
                let size = self.size(c).max(least * 3.5);
                let q = p * i.stretch / size + Vec3::new(own(1), own(2), own(3)) * 40.0;
                if c.surface == Surface::Rock {
                    rock(q)
                } else {
                    // Lying flat, or across the way that `run` says.
                    layers(match c.run {
                        Some(0) => q.yxz(),
                        Some(2) => q.xzy(),
                        _ => q,
                    })
                }
            }
            Surface::Bark | Surface::Driftwood | Surface::Husk | Surface::Rings => {
                let size = self.size(c).max(least * if c.surface == Surface::Rings { 5.0 } else { 3.2 });
                let s = self.spot(i, p);
                let q = Vec3::new(s.along, s.a, s.b) / size + Vec3::new(own(1), own(2), own(3)) * 40.0;
                match c.surface {
                    Surface::Bark => bark(q),
                    Surface::Driftwood => driftwood(q),
                    Surface::Husk => husk(q),
                    _ => rings(q),
                }
            }
            _ => self.knit(&self.spot(i, p), self.size(c).max(least * 2.5)),
        }
    }

    /// The side a place is on, as the place across it and half its width.
    fn side(&self, s: &Spot) -> (f32, f32) {
        let (l, a, b) = (s.along.abs() / self.half.x, s.a.abs() / self.half.y, s.b.abs() / self.half.z);
        // Ends show the same boards as the wide sides.
        if b >= a || l > a { (s.a, self.half.y) } else { (s.b, self.half.z) }
    }

    fn planks(&self, s: &Spot, size: f32, least: f32) -> (f32, f32) {
        // Whole boards on every side, or whole staves round a barrel.
        let end = s.along.abs() / self.half.x > s.a.hypot(s.b) / self.half.y;
        let (v, n, closed) = if self.round && !end {
            let n = (TAU * self.half.y / size).round().max(5.0);
            ((s.b.atan2(s.a) / TAU + 0.5) * n, n, true)
        } else {
            let (q, half) = self.side(s);
            let n = (2.0 * half / size).round().max(1.0);
            ((q / half * 0.5 + 0.5) * n, n, false)
        };
        let row = v.floor().clamp(0.0, n - 1.0);
        let f = v - row;
        let wide = (1.0f32 / 14.0).max(0.6 * least / size).min(0.3);
        let mut gap = 9.0f32;
        if closed || row > 0.0 {
            gap = gap.min(f / wide);
        }
        if closed || row < n - 1.0 {
            gap = gap.min((1.0 - f) / wide);
        }
        // Boards are long: only a floor has ends in the middle of it.
        let mut nth = 0.0;
        if self.half.x * 2.0 > size * 14.0 {
            let long = size * 9.0;
            let q = s.along / long + hash1(row) * 7.0;
            nth = q.floor();
            let f = q - nth;
            gap = gap.min(f.min(1.0 - f) * long / (size * wide));
        }
        let h = -(1.0 - gap.clamp(0.0, 1.0));
        let grain = Vec3::new(s.along / size * 0.35, v * 5.0, row * 3.1);
        let shade = hash1(row * 3.7 + nth * 1.3 + if self.round { 0.0 } else { self.side(s).1 }) - 0.5;
        (h, h * 0.55 + shade * 0.3 + smooth(grain, 41) * 0.12)
    }

    /// Tips that lie over the next row: each row covers the roots of the one
    /// below it, half a feather further round.
    fn feathers(&self, s: &Spot, size: f32) -> (f32, f32, f32) {
        // Around a body; straight across a flat wing.
        let (wide, thin) = (self.half.y.max(self.half.z), self.half.y.min(self.half.z));
        let round = wide < thin * 2.0;
        let n = (TAU * (self.half.y + self.half.z) * 0.5 / size).round().max(4.0);
        let u = if round {
            s.b.atan2(s.a) / TAU * n
        } else if self.half.y >= self.half.z {
            s.a / size
        } else {
            s.b / size
        };
        let v = -s.along / size * 1.15;
        // The topmost feather here: of the rows above it, the one whose
        // round tip still reaches this place.
        let row = v.floor();
        let (mut best, mut id, mut f, mut t) = (row, 0.0, 0.0, 1.0);
        for k in 0..3 {
            let r = row - 1.0 + k as f32 - 1.0;
            let q = u + r.rem_euclid(2.0) * 0.5;
            let mid = q.floor() + 0.5;
            let wild = hash3(mid as i32, r as i32, 5, 907) - 0.5;
            let x = (q - mid) * 2.0;
            // Its tip hangs lowest in its middle.
            let long = 1.55 + wild * 0.25 - x.abs().powf(2.4) * 0.75;
            if v - r < long {
                (best, id, f, t) = (r, mid, x, (v - r) / long);
                break;
            }
        }
        let wild = hash3(id as i32, best as i32, 9, 911) - 0.5;
        let shaft = 1.0 - ramp(0.03, 0.12, f.abs());
        let rim = ramp(0.72, 1.0, t);
        // Fine barbs run out from the shaft to the tip.
        let barbs = smooth(Vec3::new(f.abs() * 4.0 - t * 9.0, f.signum() + id * 3.1, best * 1.7) * 2.0, 913);
        let h = (t * 1.3 - 0.75 + shaft * 0.15 - f * f * 0.25).clamp(-1.0, 1.0);
        (
            h,
            wild * 0.22 + barbs * 0.07 - (1.0 - ramp(0.0, 0.45, t)) * 0.3,
            rim * 0.45 + shaft * 0.12,
        )
    }

    /// A place on a flat side: across it, in scales, and down it, in metres.
    /// Nothing on sides that scales point straight at or away from.
    fn down(&self, i: &Item, p: Vec3, size: f32) -> Option<(f32, f32, f32)> {
        let to = self.flat?;
        let step = self.half.z / i.stretch * 0.02;
        let d = |a: Vec3| i.shape.distance(p + a * step) - i.shape.distance(p - a * step);
        let n = Vec3::new(d(Vec3::X), d(Vec3::Y), d(Vec3::Z)).try_normalize()?;
        let along = to - n * to.dot(n);
        if along.length() < 0.2 {
            return None;
        }
        let along = along.normalize();
        let q = (p - self.mid) * i.stretch;
        Some((q.dot(n.cross(along)) / size, q.dot(along), 1e6))
    }

    /// The same on a round piece, where whole scales go round it.
    fn around(&self, s: &Spot, size: f32) -> (f32, f32, f32) {
        let (hy, hz) = (self.half.y, self.half.z);
        let n = (TAU * ((hy * hy + hz * hz) * 0.5).sqrt() / size).round().max(5.0);
        let u = if self.round || hz * 4.0 > hy {
            (s.b / hz).atan2(s.a / hy) / TAU * n
        } else {
            s.a / size
        };
        // Along the bend of a ball, not straight through it.
        let along = if self.ball {
            (s.along / self.half.x).clamp(-1.0, 1.0).asin() * self.half.x
        } else {
            s.along
        };
        (u, along * self.tip, n)
    }

    /// Rows of round scales, each over the roots of the next, half a scale
    /// further round.
    fn scales(&self, (u, v, n): (f32, f32, f32), size: f32) -> (f32, f32, f32) {
        let v = v / size * 1.55 + 1000.0;
        let row = v.floor();
        let (mut best, mut id, mut f, mut t, mut edge) = (row, 0.0, 0.0, 0.0, 1.0);
        for k in 0..3 {
            let r = row - 2.0 + k as f32;
            let q = u + r.rem_euclid(2.0) * 0.5;
            let mid = q.floor() + 0.5;
            let x = (q - mid) * 2.0;
            let long = 1.05 + 1.0 * (1.0 - x * x).max(0.0).sqrt();
            if v - r < long {
                (best, id, f, t, edge) = (r, mid.rem_euclid(n), x, (v - r) / long, long - (v - r));
                break;
            }
        }
        let wild = hash3(id as i32, best as i32, 9, 917) - 0.5;
        // Dark where the one above ends, light along its own rim.
        let root = 1.0 - ramp(0.45, 0.72, t);
        let rim = 1.0 - ramp(0.0, 0.28, edge);
        let h = (t * 1.9 - 1.1 - f * f * 0.3).clamp(-1.0, 1.0);
        (h, wild * 0.14 + (t - 0.6) * 0.18 - root * 0.42, rim * 0.3)
    }

    fn knit(&self, s: &Spot, size: f32) -> (f32, f32, f32) {
        let u = if self.round {
            let n = (TAU * self.half.y.max(self.half.z) / size).round().max(4.0);
            s.b.atan2(s.a) / TAU * n
        } else {
            self.side(s).0 / size
        };
        // Each stitch is a V: two legs that go up and out.
        let f = u - u.floor() - 0.5;
        let w = s.along / size * 1.25 - f.abs() * 1.5;
        let w = w - w.floor();
        let leg = 1.0 - ((f.abs() - 0.25) * 4.0).powi(2);
        let bow = (1.0 - (w * 2.0 - 1.0).powi(2)).max(0.0).sqrt();
        let h = (leg * bow).clamp(0.0, 1.0);
        (h * 2.0 - 1.0, (h - 0.6) * 0.12, (1.0 - h).powi(2) * 0.8)
    }

    /// Thin canes that run round, in front of one stake and behind the
    /// next; every row the other way about. `size`: from stake to stake.
    fn wicker(&self, s: &Spot, size: f32) -> (f32, f32, f32) {
        let end = s.along.abs() / self.half.x > s.a.hypot(s.b) / self.half.y.max(self.half.z);
        let (u, across) = if self.round && !end {
            // An even number of stakes, so that the rows meet.
            let n = ((TAU * self.half.y.max(self.half.z) / size * 0.5).round() * 2.0).max(6.0);
            (s.b.atan2(s.a) / TAU * n, s.along)
        } else if end {
            (s.a / size, s.b)
        } else {
            (self.side(s).0 / size, s.along)
        };
        let v = across / size * 2.4;
        let row = v.floor();
        let f = (v - row) * 2.0 - 1.0;
        let wave = (std::f32::consts::PI * (u + row)).sin();
        let cane = (1.0 - f * f).max(0.0).sqrt() * (0.62 + 0.38 * wave);
        let g = (u - 0.5 - (u - 0.5).round()) * 3.2;
        let stake = (1.0 - g * g).max(0.0).sqrt() * 0.5;
        let h = cane.max(stake);
        let own = hash3(row as i32, ((u + row) * 0.5).floor() as i32, 3, 919) - 0.5;
        let fibre = smooth(Vec3::new(u * 1.2, v * 9.0, row * 5.3), 921);
        (
            h * 2.0 - 1.0,
            own * 0.2 + fibre * 0.1 - if stake > cane { 0.18 } else { 0.0 },
            (1.0 - h).powi(2) * 0.9,
        )
    }
}

/// How much of a pattern is left where faces or voxels of size `least` can
/// hardly show it: finer than those it would be nothing but noise.
pub fn shown(size: f32, least: f32) -> f32 {
    if least <= 0.0 { 1.0 } else { ramp(1.2, 2.4, size / least) }
}

/// Rings of growth round a heart that lies beside the piece, drawn out
/// along it.
fn wood(s: &Spot, size: f32, x: f32, y: f32, least: f32) -> (f32, f32) {
    let p = Vec3::new(s.along, s.a, s.b) / size;
    let o = Vec3::new(x * 50.0, y * 50.0, 0.0);
    let bend = smooth(p * Vec3::new(0.05, 0.22, 0.22) + o, 921) * 1.1 + smooth(p * Vec3::new(0.018, 0.08, 0.08) + o, 922) * 2.4;
    let r = (p.y + 1.5 + 4.0 * x).hypot(p.z + 1.0 + 3.0 * y) + bend;
    let ring = r.floor();
    let t = r - ring;
    // Slowly darker, then a sharp edge.
    let late = t.powf(2.2) * (1.0 - ramp(0.86, 1.0, t));
    let streak = smooth(p * Vec3::new(0.12, 3.1, 3.1) + o, 925);
    let broad = rough(p * Vec3::new(0.03, 0.15, 0.15) + o, 927);
    let line = late * (0.65 + 0.5 * hash1(ring * 0.37 + x)) + (streak - 0.25).max(0.0) * 0.35;
    // Fibres and short dark pores, where they can be seen.
    let seen = ramp(1.5, 3.0, size / 5.0 / least.max(1e-6));
    let (fibre, pore) = if seen > 0.0 {
        let fine = p * Vec3::new(0.22, 5.0, 5.0) + o;
        (
            smooth(fine, 931) * seen,
            ramp(0.45, 0.8, smooth(fine * Vec3::new(1.6, 1.7, 1.7), 933)) * seen,
        )
    } else {
        (0.0, 0.0)
    };
    let line = line * 0.85 + pore * 0.3;
    (
        fibre * 0.09 + broad * 0.11 + (hash1(ring * 0.71) - 0.5) * 0.08,
        line.clamp(0.0, 1.0),
    )
}

/// Plates of old bark, long along the trunk, with deep cracks between.
fn bark(q: Vec3) -> (f32, f32, f32) {
    let bend = Vec3::new(0.0, smooth(q * 0.7, 1401), smooth(q * 0.7, 1402)) * 0.45;
    let (a, b, id) = cells(q * Vec3::new(0.3, 1.0, 1.0) + bend, 1403);
    let crack = 1.0 - ramp(0.03, 0.3, b - a);
    let fibre = smooth(q * Vec3::new(0.5, 4.5, 4.5), 1405);
    let flake = smooth(q * Vec3::new(1.6, 2.2, 2.2), 1407);
    let h = (1.0 - crack) * (0.75 + 0.5 * id) - 0.35 - crack * 0.65 + fibre * 0.16 + flake * 0.14;
    (h.clamp(-1.0, 1.0), (id - 0.5) * 0.3 + fibre * 0.12 + flake * 0.12, crack * 0.85)
}

/// Fibres that run along, and splits between them that open here and there.
fn driftwood(q: Vec3) -> (f32, f32, f32) {
    let w = q + Vec3::new(0.0, smooth(q * 0.35, 1411), smooth(q * 0.35, 1412)) * 0.5;
    let split = |k: f32, seed: u32, wide: f32| {
        let open = ramp(-0.05, 0.4, smooth(w * Vec3::new(0.16, 0.7, 0.7) * k, seed + 1));
        (1.0 - ramp(0.0, wide, smooth(w * Vec3::new(0.05, 1.0, 1.0) * k, seed).abs())) * open
    };
    let deep = split(1.0, 1413, 0.13).max(split(2.3, 1417, 0.2) * 0.6);
    let fibre = smooth(w * Vec3::new(0.1, 5.0, 5.0), 1421) * 0.6 + smooth(w * Vec3::new(0.06, 2.4, 2.4), 1423) * 0.6;
    let broad = rough(q * Vec3::new(0.12, 0.35, 0.35), 1425);
    (
        (0.3 + fibre * 0.4 + broad * 0.3 - deep * 1.3).clamp(-1.0, 1.0),
        fibre * 0.26 + broad * 0.3,
        deep * 0.9,
    )
}

/// Faces of broken stone, each tilted its own way, with cracks between some.
fn rock(q: Vec3) -> (f32, f32, f32) {
    let bend = Vec3::new(smooth(q * 1.3, 1431), smooth(q * 1.3, 1432), smooth(q * 1.3, 1433)) * 0.12;
    let (a, b, id, v) = cells_at(q + bend, 1435);
    let h = |k: i32| hash3((id * 65_000.0) as i32, k, 3, 1437) * 2.0 - 1.0;
    let way = Vec3::new(h(1), h(2), h(3)).normalize_or(Vec3::Y);
    let crack = (1.0 - ramp(0.0, 0.07, b - a)) * ramp(-0.1, 0.25, smooth(q * 0.8, 1439));
    let grit = rough(q * 5.0, 1441);
    let up = (id - 0.5) * 0.7 + v.dot(way) * 1.1 + grit * 0.16 - crack * 0.5;
    (
        up.clamp(-1.0, 1.0),
        h(4) * 0.09 + grit * 0.16 + rough(q * 0.5, 1443) * 0.14,
        crack * 0.7,
    )
}

/// Beds of stone one on the other, up along y: some stand out, some have
/// crumbled back, all are broken across here and there.
fn layers(q: Vec3) -> (f32, f32, f32) {
    let y = q.y + smooth(q * Vec3::new(0.25, 0.1, 0.25), 1451) * 0.7 + smooth(q * Vec3::new(1.4, 0.3, 1.4), 1452) * 0.08;
    // Thick and thin beds.
    let y = y + smooth(Vec3::new(3.0, y * 0.45, 5.0), 1453) * 1.1;
    let row = y.floor();
    let t = y - row;
    let r = |k: i32| hash3(row as i32, k, 7, 1455) - 0.5;
    let gap = 1.0 - ramp(0.01, 0.09, t.min(1.0 - t));
    let (a, b, id) = cells(Vec3::new(q.x * 0.45 + row * 3.7, 0.5, q.z * 0.45 + row * 1.9), 1457);
    let split = (1.0 - ramp(0.0, 0.05, b - a)) * ramp(0.0, 0.3, smooth(q * 0.6, 1458));
    let grit = rough(q * Vec3::new(3.0, 6.0, 3.0), 1459);
    let h = r(1) * 1.3 + (id - 0.5) * 0.5 + grit * 0.2 - gap.max(split * 0.5) * 0.4;
    (
        h.clamp(-1.0, 1.0),
        r(2) * 0.34 + (id - 0.5) * 0.1 + grit * 0.12,
        gap.max(split) * 0.6,
    )
}

/// Wrinkles and fibres of a dried leaf or stalk, darker where it is oldest.
fn husk(q: Vec3) -> (f32, f32, f32) {
    let w = q + Vec3::new(0.0, smooth(q * 0.3, 1461), smooth(q * 0.3, 1462)) * 0.7;
    let fold = 1.0 - (rough(w * Vec3::new(0.14, 1.0, 1.0), 1463).abs() * 3.2).min(1.0);
    let fibre = smooth(w * Vec3::new(0.12, 4.0, 4.0), 1465);
    let old = ramp(-0.05, 0.55, rough(q * Vec3::new(0.12, 0.35, 0.35), 1467) + fold * 0.2);
    (
        (fold * 1.5 - 0.7 + fibre * 0.25).clamp(-1.0, 1.0),
        fibre * 0.2 + fold * 0.14,
        old * 0.75,
    )
}

/// Short creases across a root, each only part of the way round, and pale
/// dry scars beside them.
fn rings(q: Vec3) -> (f32, f32, f32) {
    let bend = smooth(q * 0.5, 1471) * 0.35;
    let mark = |k: f32, seed: u32, wide: f32| {
        let p = Vec3::new((q.x + bend) * k, q.y * 0.3, q.z * 0.3);
        let here = ramp(0.0, 0.35, smooth(Vec3::new(q.x * k * 0.7, q.y * 0.55, q.z * 0.55), seed + 1));
        (1.0 - ramp(0.0, wide, smooth(p, seed).abs())) * here
    };
    let (crease, scar) = (mark(0.9, 1473, 0.16), mark(1.7, 1477, 0.2));
    let swell = smooth(Vec3::new(q.x * 0.35, q.y * 0.12, q.z * 0.12), 1481);
    let blotch = rough(q * Vec3::new(0.4, 0.3, 0.3), 1483);
    (
        (swell * 0.7 - crease * 1.1 - scar * 0.3).clamp(-1.0, 1.0),
        blotch * 0.2 - crease * 0.35,
        scar * 0.75,
    )
}

/// Veins: a few strong ones that wander, thin ones between, and clouds.
fn marble(p: Vec3, least: f32) -> (f32, f32) {
    let w = Vec3::new(smooth(p * 0.9, 941), smooth(p * 0.9, 942), smooth(p * 0.9, 943)) * 0.8
        + Vec3::new(smooth(p * 3.1, 944), smooth(p * 3.1, 945), smooth(p * 3.1, 946)) * 0.16;
    // Leaning, as layers in a block do.
    let q = p + w;
    let q = Vec3::new(q.x * 0.55 + q.y * 0.45, q.y * 0.6 - q.x * 0.35, q.z * 0.6 + q.y * 0.25);
    let vein = |v: Vec3, seed: u32, wide: f32| {
        let d = smooth(v, seed).abs();
        (1.0 - ramp(0.0, wide, d)).max((1.0 - ramp(0.0, wide * 5.0, d)) * 0.28)
    };
    let big = vein(q, 951, 0.05f32.max(least * 3.0)) * ramp(-0.45, 0.25, smooth(p * 0.5, 953));
    let small =
        vein(q * 2.3, 955, 0.05f32.max(least * 7.0)) * ramp(-0.1, 0.5, smooth(p * 0.8, 957)) * 0.55 * (0.09 / (least * 7.0).max(0.09));
    (rough(p * 0.6, 959) * 0.06, (big * 0.85).max(small))
}

/// The colour of veins, grain and gaps when the text gives none.
pub fn usual_lines(s: Surface, rgb: Vec3) -> Vec3 {
    let light = rgb.dot(Vec3::new(0.3, 0.59, 0.11));
    match s {
        Surface::Marble if light < 0.35 => rgb.lerp(Vec3::splat(0.92), 0.7),
        Surface::Marble => rgb * Vec3::new(0.52, 0.54, 0.58),
        Surface::Wood => rgb * Vec3::new(0.56, 0.5, 0.45),
        Surface::Scales => rgb.lerp(Vec3::ONE, 0.45),
        Surface::Bark => rgb * Vec3::new(0.36, 0.33, 0.31),
        Surface::Driftwood => rgb * Vec3::new(0.3, 0.27, 0.25),
        Surface::Rock => rgb * 0.45,
        Surface::Husk => rgb * Vec3::new(0.5, 0.4, 0.34),
        Surface::Rings => rgb.lerp(Vec3::new(0.9, 0.8, 0.68), 0.5),
        _ => rgb * 0.55,
    }
}
