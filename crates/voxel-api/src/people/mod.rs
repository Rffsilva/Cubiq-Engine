//! Smooth people: a body from words (`voxel_human`), with skin, eyes, hair
//! and clothes, moved by Kata's turns and drawn as triangles. The simple
//! body of rods that goes with it is what the rest of the engine uses.

pub mod paint;
pub mod shape;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use glam::{DAffine3, Mat4, Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::smooth::{Rod, SmoothLook, SmoothMesh, SmoothPart, Surface};
use voxel_human::Figure;

use paint::{Picture, Tone};
use shape::{Corner, Rays, Shell};

/// A person in words and numbers.
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Person {
    /// The body: "woman athletic height=1.68 nose_width=-0.3".
    pub body: String,
    /// Colours "#rrggbb".
    #[serde(default = "skin")]
    pub skin: String,
    #[serde(default = "eyes")]
    pub eyes: String,
    #[serde(default = "hair")]
    pub hair_colour: String,
    #[serde(default)]
    pub lips: Option<String>,
    /// 0 to 1.
    #[serde(default = "half")]
    pub brows: f32,
    #[serde(default)]
    pub stubble: f32,
    #[serde(default)]
    pub freckles: f32,
}

fn skin() -> String {
    "#d3a184".into()
}
fn eyes() -> String {
    "#5b3d22".into()
}
fn hair() -> String {
    "#2a1c14".into()
}
fn half() -> f32 {
    0.5
}

/// A mesh with a name that says what is in it.
#[derive(Clone, Debug)]
pub struct Named<T> {
    pub key: u64,
    pub is: Arc<T>,
}

/// A person as a renderer draws one.
#[derive(Clone, Debug)]
pub struct ScenePerson {
    pub meshes: Vec<Named<SmoothMesh>>,
    pub pictures: Vec<Named<Picture>>,
    pub place: DAffine3,
    pub joints: Vec<Mat4>,
    pub rods: Vec<Rod>,
    pub ball: (Vec3, f32),
}

/// A person made ready once, to be posed many times.
pub struct Made {
    pub figure: Figure,
    pub meshes: Vec<Named<SmoothMesh>>,
    pub pictures: Vec<Named<Picture>>,
}

pub fn colour(s: &str) -> Result<Vec3, String> {
    let h = s.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii()).ok_or(format!("'{s}' is not a colour like \"#d3a184\""))?;
    let v = u32::from_str_radix(h, 16).map_err(|_| format!("'{s}' is not a colour like \"#d3a184\""))?;
    Ok(paint::linear([(v >> 16) as u8, (v >> 8) as u8, v as u8]))
}

pub fn key(parts: impl Hash) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// All corners of a figure, and its triangles by part.
pub fn corners(f: &Figure) -> Vec<Corner> {
    (0..f.at.len())
        .map(|i| Corner {
            at: f.at[i],
            normal: f.normal[i],
            tangent: f.tangent[i],
            uv: f.uv[i],
            joint: f.joint[i],
            weight: f.weight[i],
            tint: Vec3::ONE,
            open: 1.0,
        })
        .collect()
}

pub fn make(p: &Person) -> Result<Made, String> {
    let body = voxel_human::parse(&p.body)?;
    let f = Figure::new(&body);
    let (skin, iris, hair) = (colour(&p.skin)?, colour(&p.eyes)?, colour(&p.hair_colour)?);
    let lips = match &p.lips {
        Some(l) => colour(l)?,
        None => skin * Vec3::new(0.80, 0.46, 0.46),
    };
    let id = serde_json::to_string(p).unwrap_or_default();
    let named = |what: &str, is: Picture| Named {
        key: key((&id, what)),
        is: Arc::new(is),
    };
    let tone = Tone {
        skin,
        lips,
        hair,
        stubble: p.stubble,
        freckles: p.freckles,
        scalp: Box::new(|_| 0.0),
    };
    let pictures = vec![
        named("skin", paint::skin(&f, 2048, &tone)),
        named("eye", paint::eye(iris)),
        named("brow", paint::brow(hair, p.brows)),
        Named {
            key: key("pores"),
            is: Arc::new(paint::pores()),
        },
        Named {
            key: key("weave"),
            is: Arc::new(paint::weave()),
        },
    ];
    let mut all = corners(&f);
    // Eyes: their own picture, straight on.
    for side in ["eye_l", "eye_r"] {
        let j = f.find(side).ok_or("no eyes")?;
        let c = f.joints[j].bound;
        let idx: Vec<usize> = f.part("eye").ok_or("no eyes")?.levels[0].iter().flatten().map(|i| *i as usize).filter(|i| f.joint[*i][0] as usize == j).collect();
        let r = idx.iter().map(|i| (all[*i].at - c).length()).fold(0.0, f32::max).max(1e-4);
        for i in idx {
            let d = (all[i].at - c) / r;
            all[i].uv = glam::Vec2::new(d.z * 0.5 + 0.5, 0.5 - d.y * 0.5);
            if d.x < 0.0 {
                all[i].uv = glam::Vec2::new(d.z, -d.y).normalize_or_zero() * 0.5 + 0.5;
            }
        }
    }
    let solid: Vec<[Vec3; 3]> = ["skin", "eye", "teeth"]
        .iter()
        .filter_map(|n| f.part(n))
        .flat_map(|p| &p.levels[0])
        .map(|t| t.map(|i| f.at[i as usize]))
        .collect();
    Rays::new(solid).open(&mut all, 0.14, 48);
    let mut parts = Vec::new();
    let mut part = |name: &str, look: SmoothLook| {
        if let Some(p) = f.part(name) {
            parts.push(SmoothPart {
                look,
                levels: p.levels.clone(),
            });
        }
    };
    let of = |n: &str| Some(key((&id, n)));
    part(
        "skin",
        SmoothLook {
            surface: Surface::Skin,
            colour: [1.0; 3],
            rough: 0.46,
            picture: of("skin"),
            relief: Some(key("pores")),
            relief_repeat: 26.0,
            relief_depth: 0.55,
            ..Default::default()
        },
    );
    part(
        "eye",
        SmoothLook {
            surface: Surface::Eye,
            colour: [1.0; 3],
            rough: 0.1,
            picture: of("eye"),
            ..Default::default()
        },
    );
    part(
        "teeth",
        SmoothLook {
            colour: [0.75, 0.70, 0.60],
            rough: 0.25,
            ..Default::default()
        },
    );
    part(
        "tongue",
        SmoothLook {
            colour: [0.45, 0.16, 0.15],
            rough: 0.35,
            ..Default::default()
        },
    );
    part(
        "lashes",
        SmoothLook {
            surface: Surface::Hair,
            colour: [0.02, 0.015, 0.012],
            two_sided: true,
            ..Default::default()
        },
    );
    part(
        "brows",
        SmoothLook {
            surface: Surface::Hair,
            colour: [1.0; 3],
            picture: of("brow"),
            cut: true,
            two_sided: true,
            ..Default::default()
        },
    );
    let mesh = SmoothMesh {
        vertices: all.iter().map(Corner::packed).collect(),
        parts,
    };
    Ok(Made {
        figure: f,
        meshes: vec![Named {
            key: key((&id, "body")),
            is: Arc::new(mesh),
        }],
        pictures,
    })
}

impl Made {
    /// The person with Kata's turns, its hips moved by `step` from where
    /// they rest.
    pub fn posed(&self, turn: impl Fn(&str) -> Option<Quat>, step: Vec3, place: DAffine3) -> ScenePerson {
        let turn = |n: &str| turn(n).unwrap_or_else(|| rest(n));
        let joints = self.figure.pose(turn, step);
        let rods = rods(&self.figure, &joints);
        let (lo, hi) = rods
            .iter()
            .fold((Vec3::MAX, Vec3::MIN), |(l, h), r| (l.min(r.a.min(r.b) - r.r), h.max(r.a.max(r.b) + r.r)));
        ScenePerson {
            meshes: self.meshes.clone(),
            pictures: self.pictures.clone(),
            place,
            joints,
            rods,
            ball: ((lo + hi) * 0.5, (hi - lo).length() * 0.5 + 0.12),
        }
    }
}

/// How a hand hangs when nothing says how its fingers are.
fn rest(name: &str) -> Quat {
    let side = if name.ends_with("_r") { 1.0 } else { -1.0 };
    let stem = name.trim_end_matches("_l").trim_end_matches("_r");
    let curl: f32 = match stem {
        "index" => 0.18,
        "index2" => 0.26,
        "index3" => 0.16,
        "middle" => 0.26,
        "middle2" => 0.34,
        "middle3" => 0.2,
        "ring" => 0.32,
        "ring2" => 0.4,
        "ring3" => 0.22,
        "little" => 0.36,
        "little2" => 0.42,
        "little3" => 0.24,
        _ => return Quat::IDENTITY,
    };
    Quat::from_rotation_x(curl * side)
}

/// The simple body: one rod for each bone, as thick as the skin there.
pub fn rods(f: &Figure, joints: &[Mat4]) -> Vec<Rod> {
    let place = |i: usize, p: Vec3| joints[i].transform_point3(p);
    let tall = f.at.iter().map(|p| p.y).fold(0.0, f32::max);
    let mut out = Vec::new();
    let find = |n: &str| f.find(n);
    let mut add = |a: &str, b: &str, r: f32| {
        if let (Some(i), Some(j)) = (find(a), find(b)) {
            out.push(Rod {
                a: place(i, f.joints[i].bound),
                b: place(j, f.joints[j].bound),
                r: r * tall,
            });
        }
    };
    add("hips", "spine", 0.075);
    add("spine", "chest", 0.072);
    add("chest", "neck", 0.075);
    add("neck", "head", 0.034);
    for s in ["_l", "_r"] {
        let n = |x: &str| format!("{x}{s}");
        add("hips", &n("leg"), 0.062);
        add(&n("collar"), &n("arm"), 0.036);
        add(&n("arm"), &n("elbow"), 0.028);
        add(&n("elbow"), &n("hand"), 0.020);
        add(&n("hand"), &n("middle2"), 0.021);
        add(&n("leg"), &n("knee"), 0.044);
        add(&n("knee"), &n("foot"), 0.030);
        add(&n("foot"), &n("toe"), 0.022);
    }
    if let Some(i) = f.find("head") {
        let b = f.joints[i].bound;
        let up = f.joints[i].end.map_or(b + Vec3::Y * 0.1 * tall, |e| e);
        out.push(Rod {
            a: place(i, b + Vec3::new(0.01, 0.035, 0.0) * tall),
            b: place(i, b.lerp(up, 0.55) + Vec3::new(0.008, 0.0, 0.0) * tall),
            r: 0.050 * tall,
        });
    }
    out
}

/// People made before, by their words.
#[derive(Default)]
pub struct Crowd(HashMap<String, Arc<Made>>);

impl Crowd {
    pub fn get(&mut self, p: &Person) -> Result<Arc<Made>, String> {
        let id = serde_json::to_string(p).unwrap_or_default();
        if let Some(m) = self.0.get(&id) {
            return Ok(m.clone());
        }
        let m = Arc::new(make(p)?);
        self.0.insert(id, m.clone());
        Ok(m)
    }
}

/// The part of a body's shape that clothes are cut from, by itself.
pub fn shell(f: &Figure, all: &[Corner], part: &str) -> Shell {
    let mut s = Shell {
        corners: all.to_vec(),
        faces: f.part(part).map(|p| p.levels[0].clone()).unwrap_or_default(),
    };
    s.tidy();
    s
}
