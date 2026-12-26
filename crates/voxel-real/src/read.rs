//! The packed things. Written by tools/pack.py.

use std::collections::HashMap;
use std::io::Read;
use std::sync::{Arc, Mutex, OnceLock};

use glam::{Mat3, Vec2, Vec3};
use serde::Deserialize;

use crate::{Picture, Real};

/// All of them, 58 MB. Programs built to be used carry them inside; while the
/// engine is being worked on they are read from their file, or each of its
/// hundred test programs would hold a copy.
fn pack() -> &'static [u8] {
    #[cfg(not(debug_assertions))]
    {
        include_bytes!("../data/things.bin")
    }
    #[cfg(debug_assertions)]
    {
        const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/data/things.bin");
        static PACK: OnceLock<Vec<u8>> = OnceLock::new();
        PACK.get_or_init(|| std::fs::read(FILE).unwrap_or_else(|e| panic!("{FILE}: {e}")))
    }
}

/// One thing in the list.
#[derive(Debug)]
pub struct Thing {
    pub name: String,
    /// Metres of its longest side.
    pub metres: f32,
    /// How long, high and wide it is, in metres.
    pub size: Vec3,
    /// What sort of thing: `furniture`, `statue`...
    pub kind: String,
    /// What it is, in words.
    pub about: String,
    turn: f32,
    at: usize,
    long: usize,
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "box")]
    size: [f32; 3],
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    points: usize,
    faces: usize,
    /// Bytes of the faces, of the picture and of its shine.
    geo: usize,
    pic: usize,
    shine: usize,
    rough: f32,
    metal: f32,
    uv: [f32; 4],
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> &'a [u8] {
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        a
    }

    fn number(&mut self) -> usize {
        u32::from_le_bytes(self.take(4).as_chunks().0[0]) as usize
    }

    /// `n` rows of `N` numbers kept as steps: low bytes first, then the high
    /// ones, each axis on its own.
    fn rows<const N: usize>(&mut self, n: usize) -> Vec<[u16; N]> {
        let (lo, hi) = (self.take(n * N), self.take(n * N));
        let mut out = vec![[0u16; N]; n];
        for k in 0..N {
            let mut at = 0u16;
            for i in 0..n {
                let z = u16::from_le_bytes([lo[k * n + i], hi[k * n + i]]);
                at = at.wrapping_add((z >> 1) ^ (z & 1).wrapping_neg());
                out[i][k] = at;
            }
        }
        out
    }

    /// A number of seven bits a byte, the low ones first.
    fn short(&mut self) -> u32 {
        let (mut v, mut by) = (0, 0);
        loop {
            let b = self.take(1)[0];
            v |= (b as u32 & 127) << by;
            by += 7;
            if b < 128 {
                return v;
            }
        }
    }
}

fn unpack(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    flate2::read::ZlibDecoder::new(b)
        .read_to_end(&mut out)
        .expect("the packed things are whole");
    out
}

fn start() -> (usize, &'static [u8]) {
    let mut b = Bytes(pack());
    let n = b.number();
    (4 + n, b.take(n))
}

/// Everything there is.
pub fn things() -> &'static [Thing] {
    static T: OnceLock<Vec<Thing>> = OnceLock::new();
    T.get_or_init(|| {
        type Row = (String, f32, f32, String, String, usize, usize);
        let rows: Vec<Row> = serde_json::from_slice(&unpack(start().1)).expect("the packed things have a list");
        rows.into_iter()
            .map(|(name, metres, turn, kind, about, at, long)| {
                let [x, y, z] = head(at, long).0.size;
                let side = (turn / 90.0).round() as i32 % 2 != 0;
                Thing {
                    name,
                    metres,
                    size: metres * if side { Vec3::new(z, y, x) } else { Vec3::new(x, y, z) },
                    kind,
                    about,
                    turn,
                    at,
                    long,
                }
            })
            .collect()
    })
}

pub fn thing(name: &str) -> Option<&'static Thing> {
    things().iter().find(|t| t.name == name)
}

/// `couches` to `couch`, `chairs` to `chair`.
fn one_of(w: &str) -> &str {
    let es = ["ches", "shes", "sses", "xes"].iter().any(|e| w.ends_with(e));
    let short = if es { w.strip_suffix("es") } else { w.strip_suffix('s') };
    short.filter(|w| w.len() > 2).unwrap_or(w)
}

/// The things these words fit best, the best first.
pub fn find(words: &str) -> Vec<&'static Thing> {
    let words: Vec<String> = words
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1 && !["the", "an", "of", "with", "and", "on", "in"].contains(w))
        .map(|w| one_of(w).to_string())
        .collect();
    let has = |text: &str, w: &str| {
        text.split(|c: char| !c.is_alphanumeric())
            .any(|t| t == w || t.strip_suffix('s') == Some(w) || t.strip_suffix("es") == Some(w))
    };
    let toy = words
        .iter()
        .any(|w| ["low", "poly", "lowpoly", "toy", "blocky", "cute", "cartoon", "simple"].contains(&w.as_str()));
    // How well each word fits each thing.
    let fits: Vec<Vec<f32>> = words
        .iter()
        .map(|w| {
            things()
                .iter()
                .map(|t| {
                    let about = t.about.to_lowercase();
                    let inside = w.len() > 3 && (t.name.contains(w.as_str()) || about.contains(w.as_str()));
                    match () {
                        _ if has(&t.name, w) => 1.0,
                        _ if has(&about, w) => 0.8,
                        _ if has(&t.kind, w) => 0.6,
                        _ => inside as u32 as f32 * 0.5,
                    }
                })
                .collect()
        })
        .collect();
    // A word that fits few things says more than one that fits many.
    let says: Vec<f32> = fits
        .iter()
        .map(|f| {
            (things().len() as f32 / (1.0 + f.iter().filter(|v| **v > 0.0).count() as f32))
                .ln()
                .max(0.1)
        })
        .collect();
    let mut all: Vec<(f32, &Thing)> = things()
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let fit: f32 = fits.iter().zip(&says).map(|(f, s)| f[i] * s).sum();
            // A plain toy only before a true likeness when it is asked for.
            (if plain(t) && !toy { fit * 0.85 } else { fit }, t)
        })
        .filter(|t| t.0 > 0.0)
        .collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Of a family of near twins three are enough at first.
    let mut met: HashMap<String, usize> = HashMap::new();
    let (first, rest): (Vec<_>, Vec<_>) = all.into_iter().map(|t| t.1).partition(|t| {
        let n = met.entry(family(&t.name)).or_default();
        *n += 1;
        *n <= 3
    });
    [first, rest].concat()
}

/// Whether a thing is made of few flat faces in few colours.
fn plain(t: &Thing) -> bool {
    ["lowpoly_", "cube_", "blocky_", "cute_", "toy_"]
        .iter()
        .any(|n| t.name.starts_with(n))
}

/// What near twins have in common in their names: `lowpoly_train_carriage`
/// of `lowpoly_train_carriage_coal`, `crate` of `crate_02`.
fn family(name: &str) -> String {
    let mut words: Vec<&str> = name.split('_').collect();
    while words.len() > 1 && words.last().is_some_and(|w| w.len() < 2 || w.chars().all(|c| c.is_ascii_digit())) {
        words.pop();
    }
    if words[0] == "lowpoly" {
        words.truncate(3);
    }
    words.join("_")
}

fn head(at: usize, long: usize) -> (Head, Bytes<'static>) {
    let from = start().0 + at;
    let mut b = Bytes(&pack()[from..from + long]);
    let n = b.number();
    let head = serde_json::from_slice(b.take(n)).expect("a packed thing has a head");
    (head, b)
}

impl Thing {
    /// Its faces and pictures; kept once they are worked out.
    pub fn real(&'static self) -> Arc<Real> {
        static KEPT: Mutex<Option<HashMap<&'static str, Arc<Real>>>> = Mutex::new(None);
        let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let kept = kept.get_or_insert_default();
        kept.entry(&self.name).or_insert_with(|| Arc::new(self.read())).clone()
    }

    fn read(&self) -> Real {
        let (head, mut b) = head(self.at, self.long);
        let mut r = Real {
            points: Vec::new(),
            faces: Vec::new(),
            uv: Vec::new(),
            picture: Vec::new(),
            pictures: Vec::new(),
            piece: Vec::new(),
            pieces: 0,
            tones: Vec::new(),
        };
        let turn = Mat3::from_rotation_y(self.turn.to_radians());
        let mid = Vec3::new(head.size[0] * 0.5, 0.0, head.size[2] * 0.5);
        for g in &head.groups {
            let raw = unpack(b.take(g.geo));
            let mut geo = Bytes(&raw);
            let from = r.points.len() as u32;
            let points = geo.rows::<3>(g.points);
            r.points.extend(
                points
                    .iter()
                    .map(|p| turn * (Vec3::from_array(p.map(|v| v as f32 / 16383.0)) - mid)),
            );
            let [u, v, w, h] = g.uv;
            let uv: Vec<Vec2> = geo
                .rows::<2>(g.points)
                .iter()
                .map(|p| Vec2::new(u, v) + Vec2::new(w, h) * Vec2::from_array(p.map(|v| v as f32 / 4095.0)))
                .collect();
            let (mut flat, mut full) = (0.0, 0.0);
            let mut top = 0;
            for _ in 0..g.faces {
                let t = [0; 3].map(|_| {
                    let i = top - geo.short();
                    top = top.max(i + 1);
                    i
                });
                let (p, q) = (t.map(|i| r.points[(from + i) as usize]), t.map(|i| uv[i as usize]));
                full += (p[1] - p[0]).cross(p[2] - p[0]).length();
                flat += (q[1] - q[0]).perp_dot(q[2] - q[0]).abs();
                r.faces.push(t.map(|i| from + i));
                r.uv.push(q);
                r.picture.push(r.pictures.len() as u16);
            }
            let mut picture = picture(b.take(g.pic), b.take(g.shine), g.rough, g.metal);
            let (w, h) = picture.size();
            picture.dot = (full / (flat * (w * h) as f32).max(1e-9)).sqrt();
            r.pictures.push(picture);
        }
        weld(&mut r);
        (r.piece, r.pieces) = pieces(&r.points, &r.faces);
        r.tones = crate::tones(&r);
        r
    }
}

fn picture(colour: &[u8], shine: &[u8], rough: f32, metal: f32) -> Picture {
    let read = |b: &[u8]| {
        image::load_from_memory_with_format(b, image::ImageFormat::WebP)
            .expect("the packed pictures are whole")
            .to_rgb8()
    };
    let c = read(colour);
    let (w, h) = c.dimensions();
    // Roughness above, metal below.
    let s = (!shine.is_empty()).then(|| read(shine));
    let near = |x: u32, y: u32, low: bool| match &s {
        Some(s) => {
            let (sw, sh) = (s.width(), s.height() / 2);
            s.get_pixel(x * sw / w, y * sh / h + if low { sh } else { 0 }).0[0]
        }
        None => ((if low { metal } else { rough }) * 255.0).round() as u8,
    };
    let dots = c
        .enumerate_pixels()
        .map(|(x, y, p)| [p.0[0], p.0[1], p.0[2], near(x, y, false), near(x, y, true)])
        .collect();
    Picture::new(w as usize, h as usize, dots)
}

/// Corners in one place become one, also where the picture has a seam.
fn weld(r: &mut Real) {
    let mut known: HashMap<[i32; 3], u32> = HashMap::new();
    let mut points = Vec::new();
    let new: Vec<u32> = r
        .points
        .iter()
        .map(|p| {
            *known.entry((*p * 1e5).round().as_ivec3().to_array()).or_insert_with(|| {
                points.push(*p);
                points.len() as u32 - 1
            })
        })
        .collect();
    r.points = points;
    let mut at = 0;
    let faces = std::mem::take(&mut r.faces);
    for (f, t) in faces.iter().enumerate() {
        let t = t.map(|i| new[i as usize]);
        if t[0] != t[1] && t[1] != t[2] && t[2] != t[0] {
            r.faces.push(t);
            (r.uv[at], r.picture[at]) = (r.uv[f], r.picture[f]);
            at += 1;
        }
    }
    r.uv.truncate(at);
    r.picture.truncate(at);
}

/// Loose pieces: what hangs together, and what stands in the same place.
fn pieces(points: &[Vec3], faces: &[[u32; 3]]) -> (Vec<u16>, usize) {
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    let mut known: HashMap<[i32; 3], usize> = HashMap::new();
    let at: Vec<usize> = points
        .iter()
        .map(|p| {
            let n = known.len();
            *known.entry((*p * 8000.0).round().as_ivec3().to_array()).or_insert(n)
        })
        .collect();
    let mut up: Vec<usize> = (0..known.len()).collect();
    for t in faces {
        let [a, b, c] = t.map(|i| at[i as usize]);
        for (a, b) in [(a, b), (b, c)] {
            let (a, b) = (root(&mut up, a), root(&mut up, b));
            up[a] = b;
        }
    }
    // Parts whose boxes run into each other are one piece.
    let mut boxes: HashMap<usize, (Vec3, Vec3)> = HashMap::new();
    for t in faces {
        for i in t {
            let b = boxes.entry(root(&mut up, at[*i as usize])).or_insert((Vec3::MAX, Vec3::MIN));
            *b = (b.0.min(points[*i as usize]), b.1.max(points[*i as usize]));
        }
    }
    let mut list: Vec<(usize, Vec3, Vec3)> = boxes.into_iter().map(|(k, b)| (k, b.0, b.1)).collect();
    list.sort_by_key(|b| b.0);
    let near = Vec3::splat(0.002);
    let mut same: Vec<usize> = (0..list.len()).collect();
    for i in 0..list.len() {
        for j in 0..i {
            if (list[i].1 - near).cmple(list[j].2).all() && (list[j].1 - near).cmple(list[i].2).all() {
                let (a, b) = (root(&mut same, i), root(&mut same, j));
                same[a] = b;
            }
        }
    }
    let of: HashMap<usize, usize> = (0..list.len()).map(|i| (list[i].0, root(&mut same, i))).collect();
    let mine: Vec<usize> = faces.iter().map(|t| of[&root(&mut up, at[t[0] as usize])]).collect();
    let mut area: HashMap<usize, f32> = HashMap::new();
    for (t, m) in faces.iter().zip(&mine) {
        let [a, b, c] = t.map(|i| points[i as usize]);
        *area.entry(*m).or_default() += (b - a).cross(c - a).length();
    }
    let mut order: Vec<(usize, f32)> = area.into_iter().collect();
    order.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let rank: HashMap<usize, u16> = order.iter().enumerate().map(|(i, o)| (o.0, i as u16)).collect();
    (mine.iter().map(|m| rank[m]).collect(), order.len())
}
