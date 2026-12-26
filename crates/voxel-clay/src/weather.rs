//! What time and use do to a model: rust, dirt, worn edges, scratches,
//! fading, drips, moss. Layers over the finished colours that follow the
//! real form: its hollows, edges and ledges are felt, not named.

use glam::Vec3;

use crate::field::{Around, Paint};
use crate::model::Only;
use crate::noise::{cells_at, hash3, many, rough, smooth};

/// 0 below `a`, 1 above `b`, soft between.
fn ramp(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far from an edge chips lie, in widths of the rubbed line.
pub const REACH: f32 = 4.0;

/// What shows where paint is rubbed off: a metal's own colour, brighter, or
/// the grey ground under paint, told apart from it but never white.
fn bare(own: Vec3, metal: f32) -> Vec3 {
    let l = own.dot(Vec3::new(0.3, 0.59, 0.11));
    if metal > 0.5 {
        return (own * 1.3 + Vec3::splat(0.05)).min(Vec3::ONE);
    }
    let grey = if l > 0.5 { l * 0.62 } else { l * 0.75 + 0.24 };
    Vec3::new(grey, grey * 0.985, grey * 0.955).lerp(own, 0.22)
}

/// How a layer finds its places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Where hollows, edges, height and chance add up.
    Patches,
    /// A brown film, specks, a flaking coat and dark scale, and runs below.
    Rust,
    /// Thin straight lines, any way.
    Scratches,
    /// Down from ledges and holes.
    Drips,
    /// A thin broken line along sharp edges, with chips beside it.
    Edges,
    /// Metal as time leaves it: dark in its hollows, bright on its edges.
    Antique,
}

/// What a kind looks like when the text says nothing else.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    pub name: &'static str,
    pub about: &'static str,
    way: Way,
    rgb: Option<u32>,
    to: Option<u32>,
    /// How much hollows, edges, looking up, broad and fine chance count.
    sums: [f32; 5],
    soft: f32,
    strength: f32,
    rough: Option<f32>,
    metal: Option<f32>,
    /// Height, as a share of the grain: below 0 it eats in.
    depth: f32,
    /// How ragged that height is.
    pits: f32,
}

pub const KINDS: &[Kind] = &[
    Kind {
        name: "rust",
        about: "gathers in corners and low places: a brown film and specks first, then a ragged coat with dark scale, and runs below it",
        way: Way::Rust,
        rgb: Some(0x7a4422),
        to: Some(0x33200f),
        sums: [1.1, 0.25, 0.1, 0.6, 0.55],
        soft: 0.08,
        strength: 1.0,
        rough: Some(0.95),
        metal: Some(0.0),
        depth: 0.12,
        pits: 1.0,
    },
    Kind {
        name: "dirt",
        about: "dark grime in hollows and corners, thin elsewhere",
        way: Way::Patches,
        rgb: Some(0x4a3d2c),
        to: Some(0x2c241a),
        sums: [1.5, -0.6, 0.0, 0.45, 0.2],
        soft: 0.6,
        strength: 0.85,
        rough: Some(0.95),
        metal: Some(0.1),
        depth: 0.0,
        pits: 0.0,
    },
    Kind {
        name: "stains",
        about: "blotches and tide marks, anywhere",
        way: Way::Patches,
        rgb: Some(0x6b5636),
        to: None,
        sums: [0.2, 0.0, 0.0, 1.0, 0.15],
        soft: 0.12,
        strength: 0.45,
        rough: None,
        metal: None,
        depth: 0.0,
        pits: 0.0,
    },
    Kind {
        name: "edges",
        about: "a thin broken line of rubbed paint along sharp edges, with small chips; `color=` is what is under it",
        way: Way::Edges,
        rgb: None,
        to: None,
        sums: [-0.6, 1.9, 0.0, 0.35, 0.5],
        soft: 0.1,
        strength: 1.0,
        rough: None,
        metal: None,
        depth: -0.15,
        pits: 0.0,
    },
    Kind {
        name: "antique",
        about: "old metal: dark in its hollows and grooves, bright on its edges; other things stay as they are",
        way: Way::Antique,
        rgb: None,
        to: None,
        sums: [1.15, 1.0, -0.12, 0.25, 0.22],
        soft: 0.5,
        strength: 1.0,
        rough: None,
        metal: None,
        depth: 0.0,
        pits: 0.0,
    },
    Kind {
        name: "scratches",
        about: "thin bright lines, any way",
        way: Way::Scratches,
        rgb: None,
        to: None,
        sums: [0.0; 5],
        soft: 0.3,
        strength: 0.8,
        rough: None,
        metal: None,
        depth: -0.1,
        pits: 0.0,
    },
    Kind {
        name: "fade",
        about: "bleached by the sun, most where it looks up",
        way: Way::Patches,
        rgb: None,
        to: None,
        sums: [-0.6, 0.3, 0.7, 0.5, 0.1],
        soft: 1.0,
        strength: 0.7,
        rough: None,
        metal: None,
        depth: 0.0,
        pits: 0.0,
    },
    Kind {
        name: "drips",
        about: "streaks that run down from ledges, holes and rims",
        way: Way::Drips,
        rgb: Some(0x3a2a1c),
        to: None,
        sums: [0.0; 5],
        soft: 0.3,
        strength: 0.8,
        rough: Some(0.9),
        metal: Some(0.2),
        depth: 0.0,
        pits: 0.0,
    },
    Kind {
        name: "moss",
        about: "green cushions on top and in hollows",
        way: Way::Patches,
        rgb: Some(0x6f7f35),
        to: Some(0x3f4f20),
        sums: [0.7, 0.0, 0.9, 0.7, 0.4],
        soft: 0.12,
        strength: 1.0,
        rough: Some(1.0),
        metal: Some(0.0),
        depth: 1.0,
        pits: 0.6,
    },
    Kind {
        name: "dust",
        about: "a pale film on what looks up; snow with `color=#ffffff strength=1`",
        way: Way::Patches,
        rgb: Some(0xb8ab94),
        to: None,
        sums: [0.4, 0.0, 1.2, 0.3, 0.15],
        soft: 0.6,
        strength: 0.6,
        rough: Some(1.0),
        metal: Some(0.1),
        depth: 0.0,
        pits: 0.0,
    },
];

/// The numbers of [`Kind::sums`], as the text calls them.
pub const SUMS: [&str; 5] = ["hollows", "edges", "up", "patches", "grain"];

/// One layer of wear.
#[derive(Clone, Debug)]
pub struct Weather {
    pub kind: &'static str,
    pub way: Way,
    /// 0 new, 1 ruined.
    pub amount: f32,
    /// None: a paler shade of what is there.
    pub rgb: Option<Vec3>,
    pub to: Option<Vec3>,
    /// Metres of its finest grain, and how far it creeps out of corners.
    pub size: Option<f32>,
    pub reach: Option<f32>,
    /// Metres it stands out, or eats in (below 0).
    pub depth: Option<f32>,
    pub deep: f32,
    pub pits: f32,
    pub sums: [f32; 5],
    pub soft: f32,
    pub strength: f32,
    /// How many chips there are beside worn edges, 1 is usual.
    pub chips: f32,
    pub rough: Option<f32>,
    pub metal: Option<f32>,
    pub seed: u32,
    /// Names from the text, and what they turned out to be.
    pub only: Vec<String>,
    pub but: Vec<String>,
    pub on: Vec<Only>,
    pub off: Vec<Only>,
    pub line: usize,
}

impl Weather {
    pub fn new(k: &Kind, amount: f32) -> Weather {
        let col = |h: u32| Vec3::new((h >> 16) as f32, (h >> 8 & 255) as f32, (h & 255) as f32) / 255.0;
        Weather {
            kind: k.name,
            way: k.way,
            amount,
            rgb: k.rgb.map(col),
            to: k.to.map(col),
            size: None,
            reach: None,
            depth: None,
            deep: k.depth,
            pits: k.pits,
            sums: k.sums,
            soft: k.soft,
            strength: k.strength,
            chips: 1.0,
            rough: k.rough,
            metal: k.metal,
            seed: 1,
            only: vec![],
            but: vec![],
            on: vec![],
            off: vec![],
            line: 0,
        }
    }

    /// Whether it lies on things of a colour and a part.
    pub fn takes(&self, colour: usize, part: usize) -> bool {
        let has = |l: &[Only]| {
            l.iter().any(|o| match o {
                Only::Colour(c) => *c == colour,
                Only::Parts(p) => p.contains(&part),
            })
        };
        (self.on.is_empty() || has(&self.on)) && !has(&self.off)
    }

    /// Metres of its grain on a model `whole` metres big.
    pub fn grain(&self, whole: f32) -> f32 {
        match self.way {
            Way::Edges | Way::Antique => self.width(whole, 0.0),
            // Coarser it would be one even brown.
            Way::Rust => self.size.unwrap_or(whole * 0.006).min(whole * 0.014),
            _ => self.size.unwrap_or(whole * 0.006),
        }
    }

    /// How wide the rubbed line along an edge is, in metres: a few
    /// millimetres, less on small things. `least`: what can be shown.
    pub fn width(&self, whole: f32, least: f32) -> f32 {
        self.size.unwrap_or((whole * 0.004).clamp(0.0005, 0.01)).max(least)
    }

    /// It follows single edges, felt dot by dot.
    pub fn by_edge(&self) -> bool {
        matches!(self.way, Way::Edges | Way::Antique)
    }

    /// The rubbed line: how much of it there is at a place, and how far
    /// inside it the place is. `w`: how wide it is.
    fn rubbed(&self, p: Vec3, a: &Around, w: f32) -> (f32, f32) {
        let Some(far) = a.rim else { return (0.0, 0.0) };
        // The text's numbers against those of the kind.
        let [_, edges, _, patches, grain] = self.sums;
        let (edges, patches, grain) = (edges / 1.9, patches / 0.35, grain / 0.5);
        let o = Vec3::splat(hash3(3, 1, 4, self.seed) * 70.0);
        // Hands and knocks come to some stretches more than to others.
        let broad = smooth(p / (w * 26.0) + o, 1351) * 0.75 + smooth(p / (w * 8.0) + o, 1353) * 0.45;
        let mid = rough(p / (w * 2.6) + o, 1355);
        let fine = smooth(p / (w * 0.8) + o, 1359);
        let much = self.amount * 1.7 - 0.36 + broad * 1.05 * patches;
        let line = w * edges * (much.min(1.0) * 1.1 + (mid * 0.5 + fine * 0.22) * grain);
        let mut v = line - far;
        if self.chips > 0.0 && far < w * REACH {
            // Fewer and smaller the farther they are from the edge.
            let every = w * 5.0;
            let (d, _, id, _) = cells_at(p / every + o, 1361);
            let near = 1.0 - far / (w * REACH);
            let there = self.amount * self.chips * (0.3 + 0.7 * near) + broad * 0.12;
            if id < there * 0.8 {
                let r = w * (0.35 + 1.0 * hash3((id * 9000.0) as i32, 5, 5, self.seed)) * (0.4 + 0.6 * near);
                v = v.max(r * (1.0 + mid * 0.55 + fine * 0.3) - d * every);
            }
        }
        let soft = (w * self.soft).max(1e-7);
        (ramp(-soft, soft, v), v / w)
    }

    /// How far rust has come at a place: below 0 bare metal, above 0 its
    /// coat, from 0.4 dark scale. With it the fine chance that frays it.
    fn rusting(&self, p: Vec3, n: Vec3, a: &Around, whole: f32) -> (f32, f32) {
        let own = self.grain(whole);
        let o = Vec3::splat(hash3(3, 1, 4, self.seed) * 70.0);
        let [hollows, edges, up, patches, grain] = self.sums;
        let (patches, grain) = (patches / 0.6, grain / 0.55);
        // Bent, so that no patch is a round blob.
        let q = p / (own * 17.0) + o;
        let bend = Vec3::new(smooth(q * 2.3, 1381), smooth(q * 2.3, 1382), smooth(q * 2.3, 1383)) * 0.35;
        let broad = many(q + bend, 3, 1385);
        let fine = many(p / (own * 5.0) + o + bend, 6, 1391);
        // It starts in seams, corners and on edges; old rust is anywhere.
        let (form, chance) = (1.75 - 0.95 * self.amount, 0.6 + 0.55 * self.amount);
        let v = self.amount * 2.3 - 1.4 + (broad * 0.85 * patches + fine * 1.05 * grain) * chance;
        (v + (hollows * a.low + edges * a.out + up * n.y) * form, fine)
    }

    /// Rust in a picture: what a camouflage of two browns is not.
    fn rusted(&self, c: &mut Paint, p: Vec3, n: Vec3, a: &Around, whole: f32) {
        if self.amount <= 0.0 {
            return;
        }
        let new = ramp(0.0, 0.06, self.amount) * self.strength;
        let own = self.grain(whole);
        let o = Vec3::splat(hash3(3, 1, 4, self.seed) * 70.0);
        let (v, fine) = self.rusting(p, n, a, whole);
        let coat = self.rgb.unwrap_or(Vec3::new(0.48, 0.27, 0.13));
        let scale = self.to.unwrap_or(coat * 0.55);
        let fresh = (coat * Vec3::new(1.2, 1.2, 1.16) + Vec3::new(0.02, 0.012, 0.004)).min(Vec3::ONE);
        // A film of brown long before there is a coat.
        let film = ramp(-0.85, 0.1, v) * 0.7;
        // Water carries it down from what rusts above.
        let steep = 1.0 - ramp(0.45, 0.8, n.y.abs());
        let mut run = 0.0;
        if steep > 0.0 {
            let row = Vec3::new(p.x / (own * 2.4), p.y / (own * 60.0), p.z / (own * 2.4)) + o;
            let row = smooth(row, 1401) * 0.7 + smooth(row * Vec3::new(2.7, 1.0, 2.7), 1403) * 0.5;
            if row > 0.1 {
                let above = self.rusting(p + Vec3::Y * own * 14.0, n, a, whole).0;
                run = ramp(0.1, 0.6, row) * ramp(-0.15, 0.5, above) * steep * 0.6;
            }
        }
        // Specks by themselves, more of them the nearer the coat is.
        let (d, _, id, _) = cells_at(p / (own * 1.7) + o, 1405);
        let there = ramp(-1.2, 0.1, v) * 0.8;
        let speck = if id < there {
            1.0 - ramp(0.16, 0.3, d * (1.3 - id / there.max(0.01) * 0.5))
        } else {
            0.0
        };
        let grit = rough(p / (own * 0.7) + o, 1415);
        let coated = ramp(-self.soft * 1.5, self.soft * 3.0, v + grit * 0.16);
        let m = coated.max(speck * 0.8);
        // Under the film the metal still shows.
        let tea = c.rgb * 0.35 + c.rgb * coat * 1.15;
        let thin = film.max(run) * new;
        c.rgb = c.rgb.lerp(tea.lerp(coat, 0.35), thin);
        // However much there is, it is never one brown: old dark stretches,
        // fresh ones, and grit over all.
        let tone = many(p / (own * 9.0) + o, 5, 1411);
        let wide = many(p / (own * 34.0) + o, 3, 1421);
        let mut rgb = coat.lerp(fresh, (ramp(-0.05, 0.5, tone) * 0.7).max(ramp(0.3, 0.0, v) * 0.3));
        let age = v.min(0.7) * 0.75 - tone * 0.45 + wide * 0.55 + grit * 0.3;
        rgb = rgb.lerp(scale, ramp(-0.05, 1.05, age) * 0.92);
        rgb *= 1.0 + (grit * 0.22 + fine * 0.14) * self.pits.min(2.0);
        c.rgb = c.rgb.lerp(rgb, m * new).clamp(Vec3::ZERO, Vec3::ONE);
        let dull = (m * new).max(thin * 0.6);
        if let Some(r) = self.rough {
            c.rough += (r - c.rough) * dull;
        }
        if let Some(k) = self.metal {
            c.metal += (k - c.metal) * dull;
        }
    }

    /// How much of it there is at a place, 0 to 1, how far inside a patch
    /// that is, and its fine chance. `least`: size of the voxels that show
    /// it, else 0.
    fn mask(&self, p: Vec3, n: Vec3, a: &Around, whole: f32, least: f32) -> (f32, f32, f32) {
        if self.amount <= 0.0 {
            return (0.0, 0.0, 0.0);
        }
        let own = self.grain(whole);
        // Voxels show patches of a few of them, not single grains.
        let seen = if least > 0.0 { ramp(0.8, 2.0, own / least).max(0.5) } else { 1.0 };
        let s = own.max(least * 1.4);
        let o = Vec3::new(hash3(1, 2, 3, self.seed), hash3(4, 5, 6, self.seed), hash3(7, 8, 9, self.seed)) * 50.0;
        let fine = rough(p / s * 0.55 + o, 1301);
        let new = ramp(0.0, 0.06, self.amount);
        match self.way {
            Way::Edges if least <= 0.0 => {
                let (m, v) = self.rubbed(p, a, self.width(whole, a.least));
                (m * new, v, fine)
            }
            Way::Antique => (0.0, 0.0, 0.0),
            Way::Rust if least <= 0.0 => {
                let (v, fine) = self.rusting(p, n, a, whole);
                // The coat stands out a little, scale more, in flakes.
                let m = ramp(-self.soft, self.soft * 1.5, v) * 0.6 + ramp(0.3, 0.6, v + fine * 0.35) * 0.4;
                (m * new, v, fine)
            }
            Way::Patches | Way::Rust | Way::Edges => {
                let patch = (own * 9.0).max(least * 3.5);
                // Large stretches that are bad, and spots within them.
                let broad = rough(p / patch + o, 1303) * 0.55 + smooth(p / (patch * 4.0) + o, 1305) * 0.75;
                // Rust and paint flake: flat floors with steep rims.
                let feels = [a.low, a.out, n.y, broad * 1.7, fine * 1.5 * seen];
                // Worn edges stay edges, dust stays on top, until all is gone.
                let (grow, from) = if self.sums[1] > 1.0 || self.sums[2] > 0.8 {
                    (1.7, -1.6)
                } else {
                    (2.4, -1.45)
                };
                // A whole voxel is wide for a rubbed edge: only here and there.
                let from = if self.way == Way::Edges { from - 0.95 } else { from };
                let v = self.amount * grow + from + feels.iter().zip(self.sums).map(|(f, k)| f * k).sum::<f32>();
                (ramp(-self.soft, self.soft, v) * new, v, fine * seen)
            }
            Way::Scratches => {
                let mut m = 0.0f32;
                // On voxels they would be white specks.
                if own * 0.5 < least {
                    return (0.0, 0.0, 0.0);
                }
                let wide = (s * 0.16).max(least * 0.35);
                for k in 0..5 {
                    let h = |c: i32| hash3(k, c, 11, self.seed + 1307) * 2.0 - 1.0;
                    let d = Vec3::new(h(1), h(2), h(3)).normalize_or(Vec3::X);
                    // Head on, a line would be a blot.
                    if n.dot(d).abs() > 0.6 {
                        continue;
                    }
                    let along = n.cross(d).normalize_or(Vec3::Y);
                    let far = s * 7.0;
                    let u = p.dot(d) / far + smooth(p / (s * 60.0), 1311 + k as u32) * 0.5;
                    let row = u.floor();
                    let off = (u - row - 0.2 - 0.6 * hash3(row as i32, k, 1, self.seed)).abs() * far;
                    let v = p.dot(along) / (s * 22.0) + hash3(row as i32, k, 2, self.seed) * 9.0;
                    let (cell, t) = (v.floor(), v - v.floor());
                    let there = hash3(row as i32, cell as i32, k, self.seed + 5);
                    // Thin at both ends.
                    let long = 0.25 + 0.75 * hash3(cell as i32, row as i32, k, self.seed + 6);
                    let e = (t / long * std::f32::consts::PI).sin().max(0.0) * (t < long) as u8 as f32;
                    if there < self.amount * 0.75 && e > 0.0 {
                        m = m.max(1.0 - ramp(wide * e * (1.0 - self.soft), wide * e * (1.0 + self.soft), off));
                    }
                }
                (m * new, m, fine)
            }
            Way::Drips => {
                let steep = 1.0 - ramp(0.45, 0.8, n.y.abs());
                let q = Vec3::new(p.x, p.y * 0.04, p.z) / (s * 2.2) + o;
                let col = smooth(q, 1319) * 0.65 + smooth(q * 0.4, 1321) * 0.6;
                // `drip` falls off with the way down; strong columns run farther.
                let v = a.drip + col * 0.9 + self.amount * 1.3 - 1.35;
                let m = ramp(-self.soft, self.soft, v) * steep * ramp(0.0, 0.25, a.drip) * new;
                (m, v, fine)
            }
        }
    }

    /// Lays it over a colour.
    pub fn over(&self, c: &mut Paint, p: Vec3, n: Vec3, a: &Around, whole: f32, least: f32) {
        if self.way == Way::Antique {
            return self.aged(c, p, n, a, whole, least);
        }
        if self.way == Way::Rust && least <= 0.0 {
            return self.rusted(c, p, n, a, whole);
        }
        // Lamps and glass have no paint to lose.
        if self.way == Way::Edges && (c.clear > 0.0 || c.glow > 0.25) {
            return;
        }
        let (m, v, fine) = self.mask(p, n, a, whole, least);
        let m = m * self.strength;
        if m <= 0.0 {
            return;
        }
        let own = c.rgb;
        let mut rgb = self.rgb.unwrap_or_else(|| {
            let l = own.dot(Vec3::new(0.3, 0.59, 0.11));
            if self.kind == "fade" {
                (own.lerp(Vec3::splat(l), 0.45) * 0.75 + Vec3::splat(0.25)).min(Vec3::ONE)
            } else if self.way == Way::Edges {
                bare(own, c.metal)
            } else {
                (own.lerp(Vec3::splat(l), 0.3) * 1.35 + Vec3::splat(0.14)).min(Vec3::ONE)
            }
        });
        if let Some(to) = self.to {
            // Fresh at the rim, old and dark inside.
            rgb = rgb.lerp(to, ramp(-0.15, 0.6, v + fine * 0.9));
        }
        if self.kind == "stains" {
            // Darkest along the rim, as dried water is.
            let rim = 1.0 - ramp(0.0, 0.35, (v - self.soft).abs());
            rgb *= 1.0 - rim * 0.45;
        }
        if self.pits > 0.0 {
            rgb *= 1.0 + fine * 0.35 * self.pits;
        }
        c.rgb = own.lerp(rgb, m).clamp(Vec3::ZERO, Vec3::ONE);
        if let Some(r) = self.rough {
            c.rough += (r - c.rough) * m;
        }
        if let Some(k) = self.metal {
            c.metal += (k - c.metal) * m;
        }
    }

    /// Metal as it ages: its colour stays, deeper in the hollows and paler
    /// where hands and cloths come.
    fn aged(&self, c: &mut Paint, p: Vec3, n: Vec3, a: &Around, whole: f32, least: f32) {
        if c.metal < 0.3 || self.amount <= 0.0 {
            return;
        }
        let own = c.rgb;
        let w = self.width(whole, a.least.max(least));
        let o = Vec3::splat(hash3(3, 1, 4, self.seed) * 70.0);
        let [hollows, edges, up, patches, grain] = self.sums;
        let broad = rough(p / (w * 34.0) + o, 1371);
        let fine = rough(p / (w * 3.2) + o, 1373);
        let v = hollows * (a.low * 0.9 + a.pit * 1.1 + a.tight * 0.5) + up * n.y + patches * broad + grain * fine;
        let dark = ramp(0.12 - self.soft * 0.4, 0.45 + self.soft * 0.6, v + self.amount * 0.5 - 0.15);
        // The more it covers the darker it is, never black.
        let dark = dark * (0.45 + 0.55 * self.amount) * self.strength;
        let tarnish = self.rgb.unwrap_or(own * Vec3::new(0.27, 0.23, 0.2) + Vec3::new(0.012, 0.01, 0.008));
        c.rgb = c.rgb.lerp(tarnish, dark);
        c.rough += (0.75f32.max(c.rough) - c.rough) * dark * 0.8;
        // Rubbed bright again on ridges and along sharp edges.
        let near = a
            .rim
            .map_or(0.0, |r| 1.0 - ramp(0.2, 1.0, r / (w * 2.2) + fine * 0.35 * grain / 0.25));
        let rub = edges * near.max(ramp(0.35, 0.9, a.out) * 0.8) * (0.35 + 0.65 * self.amount) * self.strength;
        let rub = rub.clamp(0.0, 1.0) * (1.0 - dark * 0.5);
        let pale = self.to.unwrap_or((own * 1.22 + own.lerp(Vec3::ONE, 0.5) * 0.12).min(Vec3::ONE));
        c.rgb = c.rgb.lerp(pale, rub).clamp(Vec3::ZERO, Vec3::ONE);
        c.rough += (c.rough * 0.7 - c.rough) * rub;
        if let Some(r) = self.rough {
            c.rough += (r - c.rough) * dark;
        }
        if let Some(k) = self.metal {
            c.metal += (k - c.metal) * dark;
        }
    }

    /// How far it moves the surface out, in metres.
    pub fn height(&self, p: Vec3, n: Vec3, a: &Around, whole: f32) -> f32 {
        let depth = self.depth.unwrap_or(self.deep * self.grain(whole));
        if depth == 0.0 {
            return 0.0;
        }
        let (m, _, fine) = self.mask(p, n, a, whole, 0.0);
        m * depth * (1.0 + fine * 2.2 * self.pits)
    }
}
