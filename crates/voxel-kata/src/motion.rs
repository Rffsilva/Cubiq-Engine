//! A movement as frames: where the hips are and how every bone is turned,
//! at an even rate. Everything (written, recorded, or a game clip) becomes
//! one of these to be looked at, compared or drawn.

use glam::{DQuat, DVec3};

use crate::body::{Body, exp, log};

#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    pub body: Body,
    pub fps: f64,
    /// Root joint position per frame, metres.
    pub root: Vec<DVec3>,
    /// Turns from the parent, `frame * bones + bone`.
    pub turns: Vec<DQuat>,
    pub looped: bool,
}

/// One frame placed in the world.
#[derive(Clone, Debug, Default)]
pub struct Placed {
    pub at: Vec<DVec3>,
    pub rot: Vec<DQuat>,
}

impl Motion {
    pub fn frames(&self) -> usize {
        self.root.len()
    }

    /// Seconds from the first frame to the last (a loop: once round).
    pub fn length(&self) -> f64 {
        let n = self.frames();
        if self.looped {
            n as f64 / self.fps
        } else {
            n.saturating_sub(1) as f64 / self.fps
        }
    }

    pub fn turns_of(&self, frame: usize) -> &[DQuat] {
        let n = self.body.bones.len();
        &self.turns[frame * n..(frame + 1) * n]
    }

    pub fn placed(&self, frame: usize) -> Placed {
        place(&self.body, self.root[frame], self.turns_of(frame))
    }

    pub fn all_placed(&self) -> Vec<Placed> {
        (0..self.frames()).map(|f| self.placed(f)).collect()
    }

    /// Frames `a..b`.
    pub fn cut(&self, a: usize, b: usize) -> Motion {
        let n = self.body.bones.len();
        let b = b.min(self.frames());
        let a = a.min(b);
        Motion {
            body: self.body.clone(),
            fps: self.fps,
            root: self.root[a..b].to_vec(),
            turns: self.turns[a * n..b * n].to_vec(),
            looped: false,
        }
    }

    /// Moved and turned so it starts at the origin facing +x.
    pub fn from_origin(mut self) -> Motion {
        if self.root.is_empty() {
            return self;
        }
        let n = self.body.bones.len();
        let yaw = heading(self.turns[0]);
        let r = DQuat::from_rotation_y(yaw);
        let o = DVec3::new(self.root[0].x, 0.0, self.root[0].z);
        for p in &mut self.root {
            *p = r * (*p - o);
        }
        for f in 0..self.root.len() {
            self.turns[f * n] = r * self.turns[f * n];
        }
        self
    }

    /// Set on the floor: the height the feet rest at becomes 0.
    pub fn on_floor(mut self) -> Motion {
        let n = self.frames();
        if n == 0 {
            return self;
        }
        // Where the lowest point rests: frames where it barely moves. A
        // jump's landing or a slipped marker may dip below that.
        let low: Vec<(f64, DVec3)> = (0..n).map(|f| lowest_point(&self.body, &self.placed(f))).collect();
        let gap = ((self.fps * 0.05).round() as usize).max(1);
        let mut still: Vec<f64> = (gap..n)
            .filter(|&f| low[f].1.distance(low[f - gap].1) * self.fps / (gap as f64) < 0.25 * self.body.height())
            .map(|f| low[f].0)
            .collect();
        let y = if still.len() * 20 >= n && still.len() > 5 {
            still.sort_by(f64::total_cmp);
            still[still.len() / 5]
        } else {
            let mut all: Vec<f64> = low.iter().map(|l| l.0).collect();
            all.sort_by(f64::total_cmp);
            all[n / 50]
        };
        for p in &mut self.root {
            p.y -= y;
        }
        self
    }

    /// The pose at `t` seconds, between frames.
    pub fn at(&self, t: f64) -> (DVec3, Vec<DQuat>) {
        let n = self.frames();
        let bones = self.body.bones.len();
        if n == 0 {
            return (DVec3::ZERO, vec![DQuat::IDENTITY; bones]);
        }
        let x = t * self.fps;
        let (a, b, u) = if self.looped {
            let x = x.rem_euclid(n as f64);
            let a = (x.floor() as usize).min(n - 1);
            (a, (a + 1) % n, x - a as f64)
        } else {
            let x = x.clamp(0.0, (n - 1) as f64);
            let a = x.floor() as usize;
            (a, (a + 1).min(n - 1), x - a as f64)
        };
        let q = self
            .turns_of(a)
            .iter()
            .zip(self.turns_of(b))
            .map(|(p, q)| (*p * exp(log(p.inverse() * *q) * u)).normalize())
            .collect();
        (self.root[a].lerp(self.root[b], u), q)
    }

    /// The same movement at another frame rate.
    pub fn resampled(&self, fps: f64) -> Motion {
        if (fps - self.fps).abs() < 1e-6 {
            return self.clone();
        }
        let n = if self.looped {
            (self.length() * fps).round() as usize
        } else {
            (self.length() * fps + 0.02).floor() as usize + 1
        };
        let mut out = Motion {
            body: self.body.clone(),
            fps,
            root: Vec::with_capacity(n),
            turns: Vec::with_capacity(n * self.body.bones.len()),
            looped: self.looped,
        };
        for i in 0..n {
            let (r, q) = self.at(i as f64 / fps);
            out.root.push(r);
            out.turns.extend(q);
        }
        out
    }
}

/// The way a root turn faces, as a turn about y (radians): forward for an
/// upright body, and for one lying or upside down the way that keeps the
/// rest of the turn a pure tilt.
pub fn heading(q: DQuat) -> f64 {
    let l = (q.y * q.y + q.w * q.w).sqrt();
    if l < 1e-6 { 0.0 } else { -2.0 * q.y.atan2(q.w) }
}

pub fn place(body: &Body, root: DVec3, turns: &[DQuat]) -> Placed {
    let n = body.bones.len();
    let mut out = Placed {
        at: Vec::with_capacity(n),
        rot: Vec::with_capacity(n),
    };
    for (i, b) in body.bones.iter().enumerate() {
        let (p, r) = match b.parent {
            Some(p) => (out.at[p] + out.rot[p] * b.at, out.rot[p]),
            None => (root, DQuat::IDENTITY),
        };
        out.at.push(p);
        out.rot.push(r * turns[i]);
    }
    out
}

impl Placed {
    /// Where bone `i` ends.
    pub fn end(&self, body: &Body, i: usize) -> DVec3 {
        self.at[i] + self.rot[i] * body.bones[i].tip.unwrap_or(DVec3::ZERO)
    }
}

/// Height of the lowest point of the body (joints and tips).
pub fn lowest(body: &Body, p: &Placed) -> f64 {
    lowest_point(body, p).0
}

/// The lowest point of the body and its height.
pub fn lowest_point(body: &Body, p: &Placed) -> (f64, DVec3) {
    let mut best = (f64::MAX, DVec3::ZERO);
    for i in 0..body.bones.len() {
        for q in [p.at[i], p.end(body, i)] {
            if q.y < best.0 {
                best = (q.y, q);
            }
        }
    }
    best
}

/// Shares of body weight (de Leva 1996), along the bone from its joint.
fn weight(name: &str) -> (f64, f64) {
    match crate::body::stem(name) {
        "hips" => (0.11, 0.3),
        "spine" => (0.16, 0.5),
        "chest" => (0.16, 0.5),
        "neck" => (0.01, 0.5),
        "head" => (0.07, 0.6),
        "arm" => (0.027, 0.5),
        "elbow" => (0.016, 0.45),
        "hand" => (0.006, 0.6),
        "leg" => (0.142, 0.42),
        "knee" => (0.043, 0.44),
        "foot" => (0.01, 0.5),
        "toe" => (0.004, 0.5),
        "collar" => (0.0, 0.0),
        "tail" => (0.005, 0.5),
        _ => (0.01, 0.5),
    }
}

/// How the weight is spread over a body's bones.
pub struct Weights(Vec<(f64, f64, Option<usize>)>);

impl Weights {
    pub fn of(body: &Body) -> Self {
        Self(
            (0..body.bones.len())
                .map(|i| {
                    let (share, along) = weight(&body.bones[i].name);
                    let next = if body.bones[i].tip.is_none() {
                        body.children(i).next()
                    } else {
                        None
                    };
                    (share, along, next)
                })
                .collect(),
        )
    }

    /// The middle of the body's weight.
    pub fn middle(&self, body: &Body, p: &Placed) -> DVec3 {
        let (mut s, mut t) = (DVec3::ZERO, 0.0);
        for (i, &(share, along, next)) in self.0.iter().enumerate() {
            let end = next.map_or_else(|| p.end(body, i), |c| p.at[c]);
            s += p.at[i].lerp(end, along) * share;
            t += share;
        }
        if t > 0.0 { s / t } else { p.at[0] }
    }
}
