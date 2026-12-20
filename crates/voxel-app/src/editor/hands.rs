//! The player's own view of themselves: an arm, the thing it holds, and
//! the outline (and cracks) of the block at the crosshair. Scripts choose
//! them with `game.hold`, `game.swing`, `game.block_cursor` and
//! `game.block_progress`.
//!
//! The arm is drawn as small objects just in front of the camera. They are
//! shrunk towards the eye (which looks the same) so they stay clear of a
//! wall the player stands against.

use glam::{DMat3, DQuat, DVec3, IVec3};
use voxel_egui::egui::{self, Color32, Stroke};
use voxel_net::proto::{BlockCursor, FirstPerson, Hand};
use voxel_render::ObjectInstance;

use super::view::{ViewCam, box_edges};

/// Object model id of the plain arm.
pub const ARM_MODEL: u64 = 0xF1A7_0000_0000_0002;
/// The arm and held things are drawn this much smaller and nearer.
const SHRINK: f64 = 0.25;
/// Seconds of one swing, and of drawing a newly held thing.
const SWING: f64 = 0.28;
const DRAW: f64 = 0.22;

/// A drawable model: (renderer id, voxel size, box in metres).
pub type HandModel = (u64, f64, DVec3);

/// A plain arm, its long side along z: a sleeve and a hand.
pub fn arm_model() -> (IVec3, Vec<u16>) {
    let id = |n: &str| voxel_api::materials::resolve("m", &n.into()).unwrap_or(1);
    let (sleeve, skin) = (id("brick_red"), id("sand"));
    let s = IVec3::new(4, 4, 12);
    let mut v = Vec::with_capacity((s.x * s.y * s.z) as usize);
    for z in 0..s.z {
        v.extend(std::iter::repeat_n(if z < 6 { sleeve } else { skin }, (s.x * s.y) as usize));
    }
    (s, v)
}

/// The moving parts of the arm.
#[derive(Debug, Default)]
pub struct HandState {
    /// What is in view, and since when.
    shown: Option<Hand>,
    since: f64,
    /// When the running swing began.
    swing: Option<f64>,
    swings: u32,
    /// Walking: how far along the step, and how much the arm sways.
    step: f64,
    sway: f64,
    last: f64,
}

impl HandState {
    /// The player clicked: swing, unless a swing has just begun.
    pub fn click(&mut self) {
        let now = self.last;
        if self.swing.is_none_or(|t| now - t > SWING * 0.5) {
            self.swing = Some(now);
        }
    }

    /// Move on to time `now` (seconds). `held`: the attack button is
    /// down (the arm keeps swinging); `speed`: along the ground, m/s.
    pub fn update(&mut self, view: &FirstPerson, held: bool, speed: f64, now: f64) {
        let dt = (now - self.last).clamp(0.0, 0.1);
        self.last = now;
        if view.swings != self.swings {
            self.swings = view.swings;
            self.click();
        }
        if self.swing.is_some_and(|t| now - t >= SWING) {
            self.swing = held.then_some(now);
        } else if held && self.swing.is_none() {
            self.swing = Some(now);
        }
        if self.shown != view.hand {
            self.shown = view.hand.clone();
            self.since = now;
        }
        self.step += speed.min(8.0) * dt * 1.9;
        self.sway += ((speed / 4.5).min(1.3) - self.sway) * (dt * 9.0).min(1.0);
    }

    /// Prefabs to have ready before [`HandState::objects`].
    pub fn models(&self) -> Vec<String> {
        let h = self.shown.iter();
        h.flat_map(|h| [h.model.clone(), h.arm.clone()]).flatten().collect()
    }

    /// The arm or the held thing, for a camera at `eye` with this basis.
    pub fn objects(
        &self,
        eye: DVec3,
        (fwd, right, up): (DVec3, DVec3, DVec3),
        now: f64,
        mut model: impl FnMut(Option<&str>) -> Option<HandModel>,
    ) -> Vec<ObjectInstance> {
        let Some(hand) = &self.shown else { return Vec::new() };
        let pi = std::f64::consts::PI;
        let s = self.swing.map_or(0.0, |t| ((now - t) / SWING).clamp(0.0, 1.0));
        let (hit, arc) = ((s.sqrt() * pi).sin(), (s * pi).sin());
        // Right, up and forward from the eye, metres at full size.
        let mut at = DVec3::new(-0.32 * hit, 0.16 * (s.sqrt() * 2.0 * pi).sin(), 0.18 * arc);
        let drawn = ((now - self.since) / DRAW).clamp(0.0, 1.0);
        at.y -= 0.55 * (1.0 - drawn).powi(2);
        at.x += self.step.sin() * 0.030 * self.sway;
        at.y -= (self.step.cos() * 0.035).abs() * self.sway;
        let turn = |yaw: f64, pitch: f64, roll: f64| {
            DQuat::from_rotation_y(yaw.to_radians())
                * DQuat::from_rotation_x(pitch.to_radians())
                * DQuat::from_rotation_z(roll.to_radians())
        };
        // In hand space x is right, y up and z towards the player.
        let (name, place, pose, size) = match &hand.model {
            None => {
                let p = DVec3::new(0.68, -0.58, 0.90);
                (
                    hand.arm.as_deref(),
                    p,
                    turn(196.0 + 34.0 * hit, -16.0 - 26.0 * arc, 8.0 - 18.0 * hit),
                    0.85,
                )
            }
            Some(m) => {
                let Some((_, _, b)) = model(Some(m)) else { return Vec::new() };
                if b.min_element() < b.max_element() * 0.3 {
                    // Flat things (tools) are seen from the side, their top
                    // right corner pointing away and up.
                    let p = DVec3::new(0.57, -0.35, 0.95);
                    let q = turn(28.0 + 22.0 * hit, 0.0, 0.0) * turn(-30.0 * arc, 0.0, 12.0 + 52.0 * arc);
                    (Some(m.as_str()), p, q, 0.58)
                } else {
                    let p = DVec3::new(0.64, -0.50, 1.05);
                    (Some(m.as_str()), p, turn(45.0 + 24.0 * hit, -34.0 * arc, 0.0), 0.31)
                }
            }
        };
        let Some((id, voxel, bounds)) = model(name) else {
            return Vec::new();
        };
        // The game's own size, place and turn for this item (game.hold).
        let mut p = place + at;
        if let Some([r, u, f]) = hand.offset {
            p += DVec3::new(r, u, f);
        }
        let pose = match hand.turn {
            Some([y, pi, r]) => pose * turn(y, pi, r),
            None => pose,
        };
        let size = size * hand.scale.unwrap_or(1.0);
        let to_world = DQuat::from_mat3(&DMat3::from_cols(right, up, -fwd));
        vec![ObjectInstance {
            model: id,
            position: eye + (right * p.x + up * p.y + fwd * p.z) * SHRINK,
            rotation: (to_world * pose).normalize(),
            voxel_size: voxel * size / bounds.max_element() * SHRINK,
        }]
    }
}

/// The block at the crosshair: the one holding the voxel centred at
/// `voxel`.
pub fn cursor_box(c: &BlockCursor, voxel: DVec3) -> (DVec3, DVec3) {
    let lo = (voxel / c.size).floor() * c.size;
    (lo, lo + DVec3::splat(c.size))
}

/// Outline a block, and crack it by `progress` (0 to 1).
pub fn draw_cursor(painter: &egui::Painter, cam: &ViewCam, ppp: f32, (lo, hi): (DVec3, DVec3), progress: f32) {
    let origin = painter.clip_rect().min;
    let seg = |a: DVec3, b: DVec3, stroke: Stroke| {
        if let Some((pa, pb)) = cam.project_segment(a, b) {
            let pt = |p: (f32, f32)| origin + egui::vec2(p.0 / ppp, p.1 / ppp);
            painter.line_segment([pt(pa), pt(pb)], stroke);
        }
    };
    let faces: Vec<(usize, f64)> = (0..3)
        .filter_map(|a| match cam.pos[a] {
            p if p < lo[a] => Some((a, lo[a])),
            p if p > hi[a] => Some((a, hi[a])),
            _ => None,
        })
        .collect();
    // Only the edges of faces turned to the camera.
    let line = Stroke::new(2.0, Color32::from_black_alpha(210));
    for (a, b) in box_edges(lo, hi) {
        if faces.iter().any(|&(x, at)| (a[x] - at).abs() < 1e-9 && (b[x] - at).abs() < 1e-9) {
            seg(a, b, line);
        }
    }
    if progress <= 0.0 {
        return;
    }
    // Cracks run out from the middle of each face, pixel by pixel on a
    // 16 x 16 grid, more and longer as the block gives way. The same block
    // always cracks alike.
    let key = (lo * 16.0).as_ivec3();
    let rnd = |i: u32| voxel_gen::noise::rand01(voxel_gen::noise::cell_hash3(key.x, key.y ^ (i as i32) << 8, key.z, 77)) as f64;
    let size = hi.x - lo.x;
    for (f, &(axis, at)) in faces.iter().enumerate() {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut dark = std::collections::BTreeSet::from([(7, 7), (8, 8)]);
        for arm in 0..3 + (progress * 6.0) as u32 {
            let k = f as u32 * 1000 + arm * 20;
            let mut angle = (arm as f64 * 2.4 + rnd(k) * 0.8) % std::f64::consts::TAU;
            let (mut x, mut y) = (7.5, 7.5);
            for step in 0..2 + (progress * 9.0) as u32 {
                if step % 2 == 0 {
                    angle += (rnd(k + step + 1) - 0.5) * 1.9;
                }
                (x, y) = (x + angle.cos(), y + angle.sin());
                let p = (x.round() as i32, y.round() as i32);
                if (0..16).contains(&p.0) && (0..16).contains(&p.1) {
                    dark.insert(p);
                }
            }
        }
        for (x, y) in dark {
            let corner = |dx: i32, dy: i32| {
                let mut p = DVec3::ZERO;
                p[axis] = at;
                p[u] = lo[u] + (x + dx) as f64 / 16.0 * size;
                p[v] = lo[v] + (y + dy) as f64 / 16.0 * size;
                cam.project(p).map(|p| origin + egui::vec2(p.0 / ppp, p.1 / ppp))
            };
            if let (Some(a), Some(b), Some(c), Some(d)) = (corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)) {
                painter.add(egui::Shape::convex_polygon(
                    vec![a, b, c, d],
                    Color32::from_black_alpha(165),
                    Stroke::NONE,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hold(model: Option<&str>) -> FirstPerson {
        FirstPerson {
            hand: Some(Hand {
                model: model.map(str::to_string),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn draw(h: &HandState, now: f64) -> Vec<ObjectInstance> {
        let basis = (DVec3::X, DVec3::Z, DVec3::Y);
        h.objects(DVec3::ZERO, basis, now, |n| {
            Some(match n {
                None => (ARM_MODEL, 0.0625, DVec3::new(0.25, 0.25, 0.75)),
                Some("pick") => (7, 0.0625, DVec3::new(1.0, 1.0, 0.0625)),
                Some(_) => (8, 0.0625, DVec3::ONE),
            })
        })
    }

    #[test]
    fn the_arm_holds_swings_and_stays_out_of_walls() {
        let mut h = HandState::default();
        h.update(&FirstPerson::default(), false, 0.0, 1.0);
        assert!(draw(&h, 1.0).is_empty(), "no hand until a script gives one");
        for (name, id) in [(None, ARM_MODEL), (Some("pick"), 7), (Some("dirt"), 8)] {
            h.update(&hold(name), false, 0.0, 2.0);
            let o = draw(&h, 3.0);
            assert_eq!(o.len(), 1);
            assert_eq!(o[0].model, id);
            // In front, to the right, below the middle, and nearer than the
            // 0.3 m a wall can be.
            let p = o[0].position;
            assert!(p.x > 0.05 && p.z > 0.05 && p.y < 0.0 && p.length() < 0.4, "{p}");
            h.update(&hold(None), false, 0.0, 4.0);
        }
        // A click moves it for a moment; held down it goes on.
        let rest = draw(&h, 5.0)[0].position;
        h.update(&hold(None), false, 0.0, 5.0);
        h.click();
        h.update(&hold(None), false, 0.0, 5.1);
        assert!(draw(&h, 5.1)[0].position.distance(rest) > 0.02);
        h.update(&hold(None), false, 0.0, 5.5);
        assert!(draw(&h, 5.5)[0].position.distance(rest) < 1e-9);
        h.update(&hold(None), true, 0.0, 6.0);
        h.update(&hold(None), true, 0.0, 6.1);
        assert!(draw(&h, 6.1)[0].position.distance(rest) > 0.02);
        // Scripts can swing it too.
        let mut v = hold(None);
        h.update(&v, false, 0.0, 8.0);
        v.swings = 1;
        h.update(&v, false, 0.0, 8.5);
        h.update(&v, false, 0.0, 8.6);
        assert!(draw(&h, 8.6)[0].position.distance(rest) > 0.02);
    }

    #[test]
    fn games_size_and_place_each_held_thing() {
        let mut h = HandState::default();
        h.update(&hold(Some("dirt")), false, 0.0, 1.0);
        let plain = draw(&h, 3.0)[0];
        let mut v = hold(Some("dirt"));
        if let Some(hand) = &mut v.hand {
            hand.scale = Some(2.0);
            hand.offset = Some([0.0, 0.2, 0.0]);
            hand.turn = Some([90.0, 0.0, 0.0]);
        }
        h.update(&v, false, 0.0, 4.0);
        let o = draw(&h, 6.0)[0];
        assert!((o.voxel_size / plain.voxel_size - 2.0).abs() < 1e-9);
        // 0.2 m up, shrunk like the rest.
        assert!(
            (o.position.y - plain.position.y - 0.2 * SHRINK).abs() < 1e-6,
            "{} {}",
            o.position,
            plain.position
        );
        assert!(o.rotation.angle_between(plain.rotation) > 1.0);
    }

    #[test]
    fn the_cursor_snaps_to_blocks() {
        let c = BlockCursor { size: 1.0, reach: 5.0 };
        let (lo, hi) = cursor_box(&c, DVec3::new(-0.03, 5.97, 2.5));
        assert_eq!((lo, hi), (DVec3::new(-1.0, 5.0, 2.0), DVec3::new(0.0, 6.0, 3.0)));
    }
}
