//! A smooth person moved by a rig: the rig's parts keep doing their work
//! (clips, hits, things carried) and are not drawn; the person goes where
//! they go, joint by joint, by name.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use glam::{DAffine3, Quat, Vec3};
use voxel_anim::{LocalPose, Rig};

use super::{Extra, Made, Person, ScenePerson, make_with};

pub struct Rigged {
    pub made: Made,
    /// Hands that hold something: the hand, and what is in it.
    held: Vec<(String, String)>,
}

fn bones(rig: &Rig) -> impl Iterator<Item = (&str, &str, Vec3)> {
    rig.parts
        .iter()
        .filter_map(|p| Some((p.name.as_str(), p.parent.as_deref()?, Vec3::from(p.pivot.map(|v| v as f32)))))
}

/// The turn a wrist needs so that a handle lies in the closed fist: blade
/// out at the thumb, its edge where the knuckles point.
pub fn wrist(arm: Quat, blade: Quat) -> Quat {
    let (x, down) = (blade * Vec3::Y, blade * Vec3::X);
    let want = Quat::from_mat3(&glam::Mat3::from_cols(x, -down, x.cross(-down)));
    let turn = (arm.inverse() * want).normalize();
    let turn = if turn.w < 0.0 { -turn } else { turn };
    let far = turn.to_axis_angle().1;
    Quat::IDENTITY.slerp(turn, (1.5 / far.max(1e-3)).min(1.0)).normalize()
}

impl Rigged {
    pub fn new(p: &Person, rig: &Rig) -> Result<Rigged, String> {
        let plain = voxel_human::Figure::new(&voxel_human::parse(&p.body)?);
        let mut held = Vec::new();
        let extras: Vec<Extra> = bones(rig)
            .filter(|(n, _, _)| plain.find(n).is_none())
            .map(|(name, parent, at)| {
                let mut at = at;
                if parent.starts_with("hand_") && p.things.iter().any(|t| t.on == name) {
                    held.push((parent.to_string(), name.to_string()));
                    at = super::palm(&plain, parent).unwrap_or(at);
                }
                Extra {
                    name: name.into(),
                    parent: parent.into(),
                    at,
                }
            })
            .collect();
        Ok(Rigged {
            made: make_with(p, &extras)?,
            held,
        })
    }

    /// `place`: from the figure's space (feet at the origin, facing +x) to
    /// the world.
    pub fn posed(&self, rig: &Rig, local: &LocalPose, place: DAffine3) -> ScenePerson {
        let f = &self.made.figure;
        let part = |n: &str| rig.part_index(n);
        let mut turns: HashMap<&str, Quat> = rig
            .parts
            .iter()
            .zip(&local.0)
            .map(|(p, l)| (p.name.as_str(), l.0.as_quat().normalize()))
            .collect();
        // Turns from the figure down to a part.
        let whole = |turns: &HashMap<&str, Quat>, n: &str| {
            let mut q = Quat::IDENTITY;
            let mut at = part(n);
            while let Some(i) = at {
                q = turns[rig.parts[i].name.as_str()] * q;
                at = rig.parts[i].parent.as_deref().and_then(part);
            }
            q
        };
        let mut grips = [false; 2];
        for (hand, thing) in &self.held {
            let Some(arm) = part(hand).and_then(|i| rig.parts[i].parent.as_deref()) else {
                continue;
            };
            let blade = whole(&turns, thing);
            let arm = whole(&turns, arm);
            let turn = wrist(arm, blade);
            if let Some(t) = turns.get_mut(hand.as_str()) {
                *t = turn;
            }
            if let Some(t) = turns.get_mut(thing.as_str()) {
                *t = ((arm * turn).inverse() * blade).normalize();
            }
            grips[hand.ends_with("_r") as usize] = true;
        }
        let step = match (part("hips"), f.find("hips")) {
            (Some(i), Some(j)) => {
                let pivot = rig.parts[i].pivot;
                let k = f.joints[j].bound.y / (pivot[1] as f32).max(0.1);
                // Clips are written round the pivot; the body's own hips
                // may stand a little before or behind it.
                local.0.get(i).map_or(Vec3::ZERO, |l| l.1.as_vec3() * k)
            }
            _ => Vec3::ZERO,
        };
        self.made.posed(|n| turns.get(n).copied(), step, place, grips)
    }
}

/// People made before or being made, shared by rigs with the same parts.
type Ready = OnceLock<Result<Arc<Rigged>, String>>;

fn shelf() -> &'static Mutex<HashMap<u64, Arc<Ready>>> {
    static S: OnceLock<Mutex<HashMap<u64, Arc<Ready>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn slot(p: &Person, rig: &Rig) -> (Arc<Ready>, bool) {
    let parts: Vec<_> = rig.parts.iter().map(|q| (&q.name, &q.parent, q.pivot.map(f64::to_bits))).collect();
    let key = super::key((serde_json::to_string(p).unwrap_or_default(), parts));
    let mut all = shelf().lock().unwrap_or_else(|e| e.into_inner());
    let new = !all.contains_key(&key);
    (all.entry(key).or_default().clone(), new)
}

/// The person for this rig, made now if it has to be (a second or two).
pub fn get(p: &Person, rig: &Rig) -> Result<Arc<Rigged>, String> {
    slot(p, rig).0.get_or_init(|| Rigged::new(p, rig).map(Arc::new)).clone()
}

/// The same without waiting: none while it is made in the background.
pub fn soon(p: &Person, rig: &Rig) -> Option<Result<Arc<Rigged>, String>> {
    let (s, new) = slot(p, rig);
    if new {
        let (s, p, rig) = (
            s.clone(),
            p.clone(),
            Rig {
                clips: Default::default(),
                ..rig.clone()
            },
        );
        std::thread::spawn(move || {
            s.get_or_init(|| Rigged::new(&p, &rig).map(Arc::new));
        });
    }
    s.get().cloned()
}
