//! What a person is like, in words and numbers.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use glam::Vec3;

use crate::base::{Base, base};

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    /// 0 a man, 1 a woman, and anything between.
    pub female: f32,
    /// Years, 18 to 90.
    pub age: f32,
    /// 0 none to 1 a body builder; 0.5 is average.
    pub muscle: f32,
    /// 0 very thin to 1 very heavy; 0.5 is average.
    pub weight: f32,
    /// Metres.
    pub height: f32,
    /// 0 odd to 1 ideal; 0.5 is average.
    pub proportions: f32,
    /// How much of the face and build comes from where; any amounts.
    pub african: f32,
    pub asian: f32,
    pub european: f32,
    /// How soft the face is, 0 to 1: see [`SOFT`]. None: as much as
    /// `female`.
    pub soft: Option<f32>,
    /// -1 a frown, 0 as the face hangs, 1 a wide smile.
    pub smile: f32,
    /// How far the mouth is open, 0 to 1.
    pub open: f32,
    /// Only head, neck and shoulders, with a flat end this high.
    pub bust: Option<f32>,
    /// How high the heels are off the floor, metres: the foot stands on its
    /// ball and the whole body is higher.
    pub heels: f32,
    /// Named changes from [`changes`], -1 to 1.
    pub changes: BTreeMap<String, f32>,
}

/// How a face looks when nothing is said: friendly, not hanging.
pub const CALM: f32 = 0.25;

/// What makes a face soft: small chin, jaw and nose, open eyes, full lips,
/// high brows, a slim neck. The base's own woman has little of it.
const SOFT: &[(&str, f32)] = &[
    ("mouth_scale_horiz", -0.15),
    ("mouth_lowerlip_volume", 0.35),
    ("mouth_upperlip_volume", 0.5),
    ("eye_scale", 0.45),
    ("eye_height2", 0.2),
    ("chin_width", -0.35),
    ("chin_height", -0.3),
    ("chin_bones", -0.4),
    ("nose_scale_horiz", -0.45),
    ("nose_volume", -0.4),
    ("nose_scale_vert", -0.15),
    ("nose_point_width", -0.25),
    ("nose_point_up", 0.2),
    ("nose_scale_depth", -0.2),
    ("forehead_trans_forward", 0.2),
    ("forehead_nubian", 0.3),
    ("eyebrows_trans_up", 0.2),
    ("neck_scale_horiz", -0.35),
    ("cheek_bones", 0.3),
    ("head_fat", 0.1),
];

/// What a full smile and a full frown do to a face.
const SMILE: &[(&str, f32)] = &[
    ("mouth-angles-up", 1.45),
    ("mouth-scale-horiz-incr", 0.6),
    ("mouth-lowerlip-ext-up", 0.25),
    ("mouth-laugh-lines-in", 0.3),
    ("l-cheek-volume-incr", 0.35),
    ("r-cheek-volume-incr", 0.35),
    ("l-cheek-trans-up", 0.5),
    ("r-cheek-trans-up", 0.5),
    ("l-eye-height2-decr", 0.25),
    ("r-eye-height2-decr", 0.25),
];
const FROWN: &[(&str, f32)] = &[
    ("mouth-angles-down", 1.0),
    ("mouth-scale-horiz-decr", 0.25),
    ("eyebrows-trans-down", 0.6),
    ("eyebrows-angle-down", 1.0),
    ("mouth-laugh-lines-in", 0.4),
    ("l-eye-height2-decr", 0.2),
    ("r-eye-height2-decr", 0.2),
];

impl Person {
    pub fn man() -> Self {
        Person {
            female: 0.0,
            age: 28.0,
            muscle: 0.55,
            weight: 0.5,
            height: 1.78,
            proportions: 0.7,
            african: 1.0,
            asian: 1.0,
            european: 1.0,
            soft: None,
            smile: CALM,
            open: 0.0,
            bust: None,
            heels: 0.0,
            changes: BTreeMap::new(),
        }
    }

    pub fn woman() -> Self {
        Person {
            female: 1.0,
            height: 1.66,
            muscle: 0.5,
            ..Person::man()
        }
    }
}

/// One thing that can be changed: the shape at 1 and, if it goes both
/// ways, at -1. Both sides of the body change together unless named.
#[derive(Clone, Debug, PartialEq)]
pub struct Knob {
    pub group: String,
    pub up: Vec<String>,
    pub down: Vec<String>,
}

/// Every named change, such as `nose_scale_horiz` or `hand_fingers_length`.
pub fn changes() -> &'static BTreeMap<String, Knob> {
    static KNOBS: OnceLock<BTreeMap<String, Knob>> = OnceLock::new();
    KNOBS.get_or_init(|| {
        const PAIRS: [(&str, &str, bool); 9] = [
            ("decr", "incr", false),
            ("down", "up", true),
            ("in", "out", true),
            ("backward", "forward", true),
            ("compress", "uncompress", false),
            ("concave", "convex", true),
            ("square", "round", true),
            ("pointed", "triangle", true),
            ("min", "max", false),
        ];
        let mut all: BTreeMap<String, Knob> = BTreeMap::new();
        for (name, c) in &base().changes {
            if c.group == "macrodetails" {
                continue;
            }
            let plain = name.strip_prefix("l-").or_else(|| name.strip_prefix("r-")).unwrap_or(name);
            let (stem, end) = plain.rsplit_once('-').unwrap_or((plain, ""));
            let way = PAIRS.iter().find(|p| p.0 == end || p.1 == end);
            let (key, up) = match way {
                Some((_, _, false)) => (stem.to_string(), way.is_some_and(|p| p.1 == end)),
                Some((_, hi, true)) => (format!("{stem}-{hi}"), *hi == end),
                None => (plain.to_string(), true),
            };
            let knob = all.entry(key.replace('-', "_")).or_insert_with(|| Knob {
                group: c.group.clone(),
                up: vec![],
                down: vec![],
            });
            if up { &mut knob.up } else { &mut knob.down }.push(name.clone());
        }
        all
    })
}

/// Everyday names for some of them.
pub const SHORT: &[(&str, &str)] = &[
    ("nose_width", "nose_scale_horiz"),
    ("nose_length", "nose_scale_vert"),
    ("nose_depth", "nose_scale_depth"),
    ("mouth_width", "mouth_scale_horiz"),
    ("lips", "mouth_lowerlip_volume"),
    ("upper_lip", "mouth_upperlip_volume"),
    ("eye_size", "eye_scale"),
    ("chin_width", "chin_width"),
    ("face_fat", "head_fat"),
    ("face_width", "head_scale_horiz"),
    ("face_length", "head_scale_vert"),
    ("cheekbones", "cheek_bones"),
    ("cheeks", "cheek_volume"),
    ("hand_size", "hand_scale"),
    ("foot_size", "foot_scale"),
    ("finger_length", "hand_fingers_length"),
    ("finger_width", "hand_fingers_diameter"),
    ("hips_width", "hip_scale_horiz"),
    ("torso_width", "torso_scale_horiz"),
    ("shoulders", "measure_shoulder_dist"),
    ("v_shape", "torso_vshape"),
    ("neck_width", "neck_scale_horiz"),
    ("neck_length", "neck_scale_vert"),
];

fn full(name: &str) -> &str {
    SHORT.iter().find(|s| s.0 == name).map_or(name, |s| s.1)
}

/// Close in spelling, for "did you mean".
fn like(word: &str) -> Vec<String> {
    let parts: Vec<&str> = word.split('_').filter(|p| p.len() > 2).collect();
    let mut all: Vec<(usize, String)> = SHORT
        .iter()
        .map(|s| s.0.to_string())
        .chain(changes().keys().cloned())
        .map(|k| (parts.iter().filter(|p| k.contains(**p)).count(), k))
        .filter(|k| k.0 > 0)
        .collect();
    all.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.len().cmp(&b.1.len())));
    all.into_iter().take(5).map(|k| k.1).collect()
}

/// Reads "woman age=30 muscle=0.7 height=1.68 nose_width=-0.4".
pub fn parse(text: &str) -> Result<Person, String> {
    let mut p = Person::man();
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.contains(&"woman") {
        p = Person::woman();
    }
    let mut mix = None;
    for w in words {
        let Some((key, v)) = w.split_once('=') else {
            match w {
                "man" | "woman" => {}
                "slim" => (p.weight, p.muscle) = (0.38, 0.45),
                "athletic" => (p.weight, p.muscle, p.proportions) = (0.47, 0.72, 0.9),
                "strong" => (p.weight, p.muscle, p.proportions) = (0.58, 0.88, 0.8),
                "heavy" => (p.weight, p.muscle) = (0.82, 0.5),
                "old" => p.age = 70.0,
                "young" => p.age = 21.0,
                "bust" => p.bust = Some(0.0),
                "smile" => p.smile = 0.75,
                "frown" => p.smile = -0.8,
                "laugh" => (p.smile, p.open) = (1.0, 0.45),
                "shout" => (p.smile, p.open) = (-0.5, 1.0),
                _ => {
                    return Err(format!(
                        "'{w}' is no word I know: man, woman, slim, athletic, strong, heavy, young, old, bust, smile, frown, laugh, shout, or name=number"
                    ));
                }
            }
            continue;
        };
        let v: f32 = v.parse().map_err(|_| format!("{key}: '{v}' is not a number"))?;
        let within = |lo: f32, hi: f32| {
            if (lo..=hi).contains(&v) {
                Ok(v)
            } else {
                Err(format!("{key}={v}: must be {lo} to {hi}"))
            }
        };
        match key {
            "female" => p.female = within(0.0, 1.0)?,
            "age" => p.age = within(18.0, 90.0)?,
            "muscle" => p.muscle = within(0.0, 1.0)?,
            "weight" => p.weight = within(0.0, 1.0)?,
            "height" => p.height = within(1.3, 2.3)?,
            "proportions" => p.proportions = within(0.0, 1.0)?,
            "soft" => p.soft = Some(within(0.0, 1.0)?),
            "smile" => p.smile = within(-1.0, 1.0)?,
            "mouth_open" => p.open = within(0.0, 1.0)?,
            "bust" => p.bust = Some(within(0.0, 20.0)?),
            "heels" => p.heels = within(0.0, 0.12)?,
            "african" | "asian" | "european" => {
                let m = mix.get_or_insert([0.0f32; 3]);
                m[["african", "asian", "european"].iter().position(|k| *k == key).unwrap_or(0)] = within(0.0, 1.0)?;
            }
            _ => {
                let name = full(key);
                let Some(k) = changes().get(name) else {
                    let near = like(key);
                    let near = if near.is_empty() {
                        String::new()
                    } else {
                        format!("; near it: {}", near.join(", "))
                    };
                    return Err(format!("nothing to change is called '{key}'{near}"));
                };
                let lo = if k.down.is_empty() { 0.0 } else { -1.0 };
                p.changes.insert(name.to_string(), within(lo, 1.0)?);
            }
        }
    }
    if let Some([a, b, c]) = mix {
        if a + b + c <= 0.0 {
            return Err("african, asian and european cannot all be 0".into());
        }
        (p.african, p.asian, p.european) = (a, b, c);
    }
    Ok(p)
}

/// Shares of low, middle and high for a slider of 0 to 1.
fn three(v: f32) -> [f32; 3] {
    let v = v.clamp(0.0, 1.0);
    [(1.0 - 2.0 * v).max(0.0), 1.0 - (2.0 * v - 1.0).abs(), (2.0 * v - 1.0).max(0.0)]
}

impl Person {
    /// The corners of the base as this person has them, in tenths of a
    /// millimetre, and how far it had to be scaled for the height.
    pub fn corners(&self) -> Vec<Vec3> {
        let b = base();
        let mut at = b.corners.clone();
        let old = ((self.age - 25.0) / 65.0).clamp(0.0, 1.0);
        let all = (self.african + self.asian + self.european).max(1e-6);
        // Every mix of sex, age, muscle and weight that has a share in it.
        let mut mixes: Vec<(String, f32)> = Vec::new();
        for (sex, a) in [("male", 1.0 - self.female), ("female", self.female)] {
            for (age, o) in [("young", 1.0 - old), ("old", old)] {
                for (from, r) in [("african", self.african), ("asian", self.asian), ("caucasian", self.european)] {
                    b.change(&mut at, &format!("{from}-{sex}-{age}"), a * o * r / all);
                }
                for (m, ms) in ["min", "average", "max"].iter().zip(three(self.muscle)) {
                    for (w, ws) in ["min", "average", "max"].iter().zip(three(self.weight)) {
                        let k = a * o * ms * ws;
                        if k > 0.0 {
                            b.change(&mut at, &format!("universal-{sex}-{age}-{m}muscle-{w}weight"), k);
                            mixes.push((format!("{sex}-{age}-{m}muscle-{w}weight"), k));
                        }
                    }
                }
            }
        }
        let ideal = self.proportions * 2.0 - 1.0;
        let kind = if ideal > 0.0 { "ideal" } else { "uncommon" };
        for (m, k) in &mixes {
            b.change(&mut at, &format!("{m}-{kind}proportions"), k * ideal.abs());
        }
        // The base's feet are small for a woman's height.
        for side in ["l", "r"] {
            b.change(&mut at, &format!("{side}-foot-scale-incr"), 0.35 * self.female);
        }
        let soft = self.soft();
        // The base looks sleepy and grim: eyes and brows a little up.
        for (name, by) in [("eye-height2-incr", 0.22), ("eye-height1-incr", 0.15)] {
            for side in ["l", "r"] {
                b.change(&mut at, &format!("{side}-{name}"), by);
            }
        }
        b.change(&mut at, "eyebrows-trans-up", 0.2);
        let own = self.changes.iter().map(|(n, by)| (n.as_str(), *by));
        for (name, by) in own.chain(SOFT.iter().map(|(n, by)| (*n, by * soft))) {
            let Some(k) = changes().get(name) else { continue };
            for t in if by > 0.0 { &k.up } else { &k.down } {
                b.change(&mut at, t, by.abs());
            }
        }
        for (name, by) in if self.smile > 0.0 { SMILE } else { FROWN } {
            b.change(&mut at, name, by * self.smile.abs());
        }
        // Tall and small people are built differently; what is left over is
        // scaled.
        let tall = |at: &[Vec3]| Self::tall(b, at);
        let (want, now) = (self.height * 10000.0, tall(&at));
        let kind = if want > now { "max" } else { "min" };
        let mut far = at.clone();
        for (m, k) in &mixes {
            b.change(&mut far, &format!("{m}-{kind}height"), *k);
        }
        let reach = tall(&far) - now;
        let t = if reach.abs() > 1.0 {
            ((want - now) / reach).clamp(0.0, 0.6)
        } else {
            0.0
        };
        for (a, f) in at.iter_mut().zip(&far) {
            *a = a.lerp(*f, t);
        }
        let scale = want / tall(&at);
        for a in &mut at {
            *a *= scale;
        }
        at
    }

    /// How soft the face is, 0 to 1.
    pub fn soft(&self) -> f32 {
        self.soft.unwrap_or(self.female).clamp(0.0, 1.0)
    }

    fn tall(b: &Base, at: &[Vec3]) -> f32 {
        let skin = &b.parts[0].levels[2];
        let y = |t: &[u32; 3]| t.map(|p| at[b.corner[p as usize] as usize].y);
        let (lo, hi) = skin.iter().flat_map(y).fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
        hi - lo
    }
}
