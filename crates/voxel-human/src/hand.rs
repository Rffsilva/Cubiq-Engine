//! What hands do: how each joint of the fingers is turned in a fist, round
//! a handle, pointing. Turns are those of a right hand as it hangs, palm to
//! the thigh; the left one mirrors them.

use glam::{EulerRot, Quat, Vec3};

use crate::figure::Figure;

pub const SHAPES: &str = "rest fist grip point open flat thumb";
pub const FINGERS: [&str; 5] = ["thumb", "index", "middle", "ring", "little"];

/// Half as thick as the handle the `grip` numbers are for, metres.
const HANDLE: f32 = 0.015;

/// A hand in words: "fist", "point thumb=0", "grip thick=0.05".
#[derive(Clone, Debug, PartialEq)]
pub struct Hand {
    pub shape: String,
    /// How far each finger is closed, 0 straight to 1; none: as the shape
    /// has it.
    pub closed: [Option<f32>; 5],
    /// What a `grip` is round, metres across.
    pub thick: Option<f32>,
}

impl Hand {
    pub fn new(shape: &str) -> Hand {
        Hand {
            shape: shape.into(),
            closed: [None; 5],
            thick: None,
        }
    }

    pub fn parse(text: &str) -> Result<Hand, String> {
        let mut out: Option<Hand> = None;
        for w in text.split_whitespace() {
            match (w.split_once('='), &mut out) {
                (None, None) if SHAPES.split(' ').any(|s| s == w) => out = Some(Hand::new(w)),
                (None, Some(h)) => return Err(format!("a hand has one shape: '{}' or '{w}'", h.shape)),
                (Some((k, v)), Some(h)) => {
                    let n: f32 = v.parse().map_err(|_| format!("{k}: '{v}' is not a number"))?;
                    if k == "thick" && h.shape == "grip" {
                        if !(0.004..=0.12).contains(&n) {
                            return Err(format!("thick={v}: a hand closes round 0.004 to 0.12 metres"));
                        }
                        h.thick = Some(n);
                    } else if let Some(i) = FINGERS.iter().position(|f| *f == k) {
                        if !(0.0..=1.0).contains(&n) {
                            return Err(format!("{k}={v}: 0 is a straight finger, 1 a closed one"));
                        }
                        h.closed[i] = Some(n);
                    } else {
                        return Err(format!(
                            "a hand has no '{k}': {} (0 straight to 1 closed); a grip has thick= (metres)",
                            FINGERS.map(|f| format!("{f}=")).join(" ")
                        ));
                    }
                }
                _ => return Err(format!("a hand cannot do '{w}': {SHAPES}")),
            }
        }
        out.ok_or_else(|| format!("what does the hand do? {SHAPES}"))
    }

    /// The words again.
    pub fn text(&self) -> String {
        let mut out = self.shape.clone();
        if let Some(t) = self.thick {
            out += &format!(" thick={t}");
        }
        for (f, c) in FINGERS.iter().zip(&self.closed) {
            if let Some(c) = c {
                out += &format!(" {f}={c}");
            }
        }
        out
    }

    /// The turn of a joint of this hand, a right one; `None` for what is no
    /// finger. `fit`: from [`Figure::closes`].
    pub fn turn(&self, joint: &str, fit: &Fit) -> Option<Quat> {
        let (i, k) = finger(joint)?;
        let apart = if i == 0 { 0.0 } else { fit.apart[i - 1] };
        Some(match self.closed[i] {
            Some(s) => shape("fist", i, k, s, apart),
            None if self.shape == "grip" => shape("grip", i, k, fit.reach[i], apart),
            None => shape(&self.shape, i, k, 1.0, apart),
        })
    }
}

/// How a hand's shape fits a figure's fingers.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    /// How far each finger goes round what is held, as a share of `grip`.
    pub reach: [f32; 5],
    /// How far index to little stand apart from the way the hand points,
    /// radians.
    pub apart: [f32; 4],
}

impl Default for Fit {
    fn default() -> Self {
        Fit {
            reach: [1.0; 5],
            apart: [0.0; 4],
        }
    }
}

/// Which finger a joint is of, and how far down it.
fn finger(joint: &str) -> Option<(usize, usize)> {
    let stem = joint.trim_end_matches("_l").trim_end_matches("_r");
    let i = FINGERS.iter().position(|f| stem.trim_end_matches(['2', '3']) == *f)?;
    let k = match stem.as_bytes().last() {
        Some(b'2') => 1,
        Some(b'3') => 2,
        _ => 0,
    };
    Some((i, k))
}

/// The same turn of a left hand.
pub fn mirror(q: Quat) -> Quat {
    Quat::from_xyzw(-q.x, -q.y, q.z, q.w)
}

/// `much`: how far it is closed. `apart`: how far the finger stands from the
/// way the hand points.
fn shape(name: &str, i: usize, k: usize, much: f32, apart: f32) -> Quat {
    let straight = [[0.02, 0.03, 0.02]; 4];
    // Bent hard, tips in the palm.
    let shut = [[1.42, 1.62, 0.85], [1.45, 1.66, 0.90], [1.45, 1.64, 0.90], [1.35, 1.40, 0.75]];
    // The curl of index to little, joint by joint; how far they come
    // together; how far each leans to the thumb's side; the thumb's turns.
    let (curl, close, lean, thumb) = match name {
        "fist" => (
            shut,
            0.92,
            [0.0; 4],
            [[0.03, -0.22, -0.44], [-0.07, 0.21, -0.52], [-0.32, 0.45, -0.95]],
        ),
        // Round a handle 3 cm thick, the thumb laid over the fingers.
        "grip" => (
            [[0.49, 0.66, 0.90], [0.62, 0.84, 1.04], [0.54, 0.68, 1.04], [0.15, 0.55, 0.80]],
            0.75,
            [0.0; 4],
            [[0.02, 0.46, -0.29], [0.05, 0.23, 0.0], [-0.15, 0.12, 0.0]],
        ),
        "point" => (
            [straight[0], shut[1], shut[2], shut[3]],
            0.92,
            [0.0; 4],
            [[0.05, -0.10, -0.40], [-0.07, 0.25, -0.60], [-0.32, 0.45, -0.95]],
        ),
        "thumb" => (shut, 0.92, [0.0; 4], [[-0.10, -0.15, 0.62], [0.0, -0.10, 0.0], [0.0, -0.20, 0.0]]),
        "open" => (
            [[0.0; 3]; 4],
            0.0,
            [0.10, 0.02, -0.07, -0.16],
            [[-0.10, -0.10, 0.28], [0.0; 3], [0.0; 3]],
        ),
        "flat" => (straight, 0.95, [0.0; 4], [[0.0, 0.10, -0.42], [0.0, 0.08, 0.0], [0.0; 3]]),
        _ => (
            // Each a little more bent than the last, none touching.
            [[0.12, 0.22, 0.14], [0.24, 0.34, 0.20], [0.34, 0.44, 0.24], [0.42, 0.50, 0.28]],
            0.15,
            [0.04, 0.01, -0.02, -0.06],
            [[0.0; 3]; 3],
        ),
    };
    if i == 0 {
        let [x, y, z] = thumb[k];
        let q = Quat::from_euler(EulerRot::XYZ, x, y, z);
        return Quat::from_scaled_axis(q.to_scaled_axis() * much);
    }
    let (curl, lean) = (curl[i - 1][k] * much, lean[i - 1] - apart * close * much.min(1.0));
    match k {
        // First over to its neighbours, then down.
        0 => Quat::from_rotation_x(curl) * Quat::from_rotation_z(lean),
        // The hinges of a finger lie across it.
        _ => Quat::from_axis_angle(Quat::from_rotation_z(-lean) * Vec3::X, curl),
    }
}

/// The way a held thing points out of a closed hand, thumb's side first,
/// and its edge, in the hand's own space: across the palm, a little
/// forward, as people hold tools.
pub fn along() -> (Vec3, Vec3) {
    let (s, c) = 75f32.to_radians().sin_cos();
    (Vec3::new(s, -c, 0.0), Vec3::new(-c, -s, 0.0))
}

impl Figure {
    /// The middle of what a hand holds that is `thick` metres across, in
    /// the hand's own space.
    pub fn palm(&self, hand: &str, thick: f32) -> Option<Vec3> {
        let side = if hand.ends_with("_r") { 1.0 } else { -1.0 };
        let end = if side > 0.0 { "_r" } else { "_l" };
        let (h, m, l) = (
            self.find(hand)?,
            self.find(&format!("middle{end}"))?,
            self.find(&format!("ring{end}"))?,
        );
        let own = |p: Vec3| self.joints[h].undo.transform_point3(p);
        let k = own((self.joints[m].bound + self.joints[l].bound) * 0.5) * 0.94;
        let off = HANDLE * k.length() / 0.09;
        Some(k + Vec3::new(0.0, 0.0, -side) * (off + (off + thick * 0.5 - HANDLE)))
    }

    /// How the fingers of a hand stand, and how far each closes until it lies
    /// on a handle `thick` metres across.
    pub fn closes(&self, right: bool, thick: f32) -> Fit {
        let end = if right { "_r" } else { "_l" };
        let hand = format!("hand{end}");
        let (Some(h), Some(mid)) = (self.find(&hand), self.palm(&hand, thick)) else {
            return Fit::default();
        };
        let mut fit = Fit::default();
        for (a, name) in fit.apart.iter_mut().zip(&FINGERS[1..]) {
            let at = |n: &str| self.find(&format!("{name}{n}{end}")).map(|j| self.joints[j].bound);
            if let (Some(p), Some(q)) = (at(""), at("3")) {
                let v = self.joints[h].undo.transform_vector3(q - p);
                *a = v.x.atan2(-v.y);
            }
        }
        let (way, _) = along();
        // The skin of each finger.
        let mut own: [Vec<(usize, f32)>; 5] = Default::default();
        let used: std::collections::BTreeSet<u32> = self
            .part("skin")
            .map(|p| p.levels[1].iter().flatten().copied().collect())
            .unwrap_or_default();
        for i in used.into_iter().map(|i| i as usize) {
            let k = (1..4).fold(0, |a, b| if self.weight[i][b] > self.weight[i][a] { b } else { a });
            let name = &self.joints[self.joint[i][k] as usize].name;
            if name.ends_with(end)
                // Its root lies beside the handle, not round it.
                && let Some((f, k @ 1..)) = finger(name)
            {
                // The flesh of the middle gives way, the tip lies on it.
                own[f].push((i, thick * 0.5 - [0.0, 0.006, 0.0005][k]));
            }
        }
        let grip = Hand::new("grip");
        fit.reach = [0.0; 5];
        let mut going = [true; 5];
        const STEP: f32 = 0.04;
        while going.contains(&true) {
            let next = Fit {
                reach: fit.reach.map(|s| s + STEP),
                ..fit
            };
            let turn = |n: &str| {
                let q = Some(n).filter(|n| n.ends_with(end)).and_then(|n| grip.turn(n, &next));
                let q = q.unwrap_or(Quat::IDENTITY);
                if right { q } else { mirror(q) }
            };
            let m = self.pose(turn, Vec3::ZERO);
            let wrist = m[h].transform_point3(self.joints[h].bound);
            for f in 0..5 {
                let free = own[f].iter().all(|(i, need)| {
                    let p = crate::bust::mix(&m, &self.joint[*i], &self.weight[*i]).transform_point3(self.at[*i]);
                    let v = p - wrist - mid;
                    (v - way * v.dot(way)).length() > *need
                });
                going[f] &= free && next.reach[f] <= if f == 0 { 1.1 } else { 1.6 };
                if going[f] {
                    fit.reach[f] = next.reach[f];
                }
            }
        }
        fit
    }
}
