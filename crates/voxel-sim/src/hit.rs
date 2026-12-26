//! Hits: rays and spheres against the voxels and the entities of a game.
//!
//! Attacks use these on the server: a sword swing is a small sphere in
//! front of the attacker, a bullet a ray, a flying projectile a short ray
//! each tick (see [`crate::projectile`]).

use glam::{DVec3, IVec3};

use crate::collide::{Aabb, VoxelWorld};
use crate::controller::CharacterParams;
use crate::entity::{Entity, EntityId, kinds};
use crate::sim::Sim;

/// Longest ray, metres.
pub const MAX_RANGE: f64 = 300.0;

/// What a player's free mouse pointer did, for games that ask
/// (`game.set_pointer{events = true}`): box select, a building preview
/// under the pointer, dragging.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
pub struct Pointer {
    pub phase: PointerPhase,
    /// The button pressed or let go (press, release; drag: the one held).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<PointerButton>,
    /// Where on the screen: 0 to 1 from the left and from the top.
    pub screen: [f64; 2],
    /// Where a drag started on the screen (drag, release after a drag).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<[f64; 2]>,
    /// The ray through the pointer: where the camera is, metres...
    pub from: [f64; 3],
    /// ...and the direction (length 1).
    pub dir: [f64; 3],
    /// Mouse buttons held now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<PointerButton>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shift: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ctrl: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alt: bool,
    /// Game-made controls held now (`game.set_keys{controls = ...}`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<String>,
    /// The id of the screen element under the pointer, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<String>,
    /// The element there catches clicks (a panel): they do not reach the
    /// world behind it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_screen: bool,
}

impl Pointer {
    /// Made safe to use: numbers in range, a direction of length 1,
    /// names short and few. None if it cannot be.
    pub fn checked(mut self) -> Option<Self> {
        let ok2 = |v: [f64; 2]| v.iter().all(|c| c.is_finite());
        if !ok2(self.screen) || !self.start.is_none_or(ok2) || !self.from.iter().all(|c| c.is_finite() && c.abs() < 1e7) {
            return None;
        }
        self.screen = self.screen.map(|c| c.clamp(0.0, 1.0));
        self.start = self.start.map(|s| s.map(|c| c.clamp(0.0, 1.0)));
        let d = glam::DVec3::from_array(self.dir);
        self.dir = d.is_finite().then(|| d.try_normalize()).flatten()?.to_array();
        self.buttons.truncate(3);
        self.held.truncate(16);
        self.held.retain(|n| n.len() <= 64);
        if self.over.as_ref().is_some_and(|o| o.len() > 64) {
            self.over = None;
        }
        Some(self)
    }
}

/// What the pointer did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PointerPhase {
    /// Moved with no button held.
    #[default]
    Move,
    /// A button went down.
    Press,
    /// Moved with a button held.
    Drag,
    /// A button came up.
    Release,
}

impl PointerPhase {
    pub fn name(self) -> &'static str {
        match self {
            Self::Move => "move",
            Self::Press => "press",
            Self::Drag => "drag",
            Self::Release => "release",
        }
    }
}

/// A mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    Left,
    Right,
    Middle,
}

impl PointerButton {
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
        }
    }
}

/// Which button a player pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    /// Attack or use (left mouse, F in the editor).
    Primary,
    /// The other mouse button.
    Secondary,
    /// The interact key (E).
    Interact,
    /// Number keys 1 to 9 and 0 (hotbar slots, abilities).
    Key1,
    Key2,
    Key3,
    Key4,
    Key5,
    Key6,
    Key7,
    Key8,
    Key9,
    Key0,
    /// The mouse wheel turned one step away from the player.
    ScrollUp,
    /// The mouse wheel turned one step towards the player.
    ScrollDown,
    /// The inventory key (I), in games that show their own inventory.
    Inventory,
    /// The drop key (Q).
    Drop,
    /// The menu key (Esc), in games that show their own pause menu
    /// (`game.set_keys{own_menu = true}`).
    Menu,
}

impl ActionKind {
    pub const ALL: [ActionKind; 18] = [
        ActionKind::Primary,
        ActionKind::Secondary,
        ActionKind::Interact,
        ActionKind::Key1,
        ActionKind::Key2,
        ActionKind::Key3,
        ActionKind::Key4,
        ActionKind::Key5,
        ActionKind::Key6,
        ActionKind::Key7,
        ActionKind::Key8,
        ActionKind::Key9,
        ActionKind::Key0,
        ActionKind::ScrollUp,
        ActionKind::ScrollDown,
        ActionKind::Inventory,
        ActionKind::Drop,
        ActionKind::Menu,
    ];

    /// Number keys in keyboard order: 1 to 9, then 0.
    pub const NUMBER_KEYS: [ActionKind; 10] = [
        ActionKind::Key1,
        ActionKind::Key2,
        ActionKind::Key3,
        ActionKind::Key4,
        ActionKind::Key5,
        ActionKind::Key6,
        ActionKind::Key7,
        ActionKind::Key8,
        ActionKind::Key9,
        ActionKind::Key0,
    ];

    pub fn name(self) -> &'static str {
        match self {
            ActionKind::Primary => "primary",
            ActionKind::Secondary => "secondary",
            ActionKind::Interact => "interact",
            ActionKind::Key1 => "key1",
            ActionKind::Key2 => "key2",
            ActionKind::Key3 => "key3",
            ActionKind::Key4 => "key4",
            ActionKind::Key5 => "key5",
            ActionKind::Key6 => "key6",
            ActionKind::Key7 => "key7",
            ActionKind::Key8 => "key8",
            ActionKind::Key9 => "key9",
            ActionKind::Key0 => "key0",
            ActionKind::ScrollUp => "scroll_up",
            ActionKind::ScrollDown => "scroll_down",
            ActionKind::Inventory => "inventory",
            ActionKind::Drop => "drop",
            ActionKind::Menu => "menu",
        }
    }

    /// The button called `name` ([`Self::name`]).
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

#[cfg(test)]
mod action_tests {
    use super::ActionKind;

    #[test]
    fn names_match_serde_and_index() {
        for (i, k) in ActionKind::ALL.into_iter().enumerate() {
            assert_eq!(k.index(), i);
            assert_eq!(serde_json::to_value(k).unwrap(), serde_json::json!(k.name()));
            assert_eq!(ActionKind::from_name(k.name()), Some(k));
        }
    }
}

/// What a ray met first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// The entity hit; None: the voxels (a wall, the ground).
    pub entity: Option<EntityId>,
    pub point: DVec3,
    /// Metres from the start of the ray.
    pub distance: f64,
    /// Pointing away from the surface hit.
    pub normal: DVec3,
}

fn sign(v: f64) -> i32 {
    if v > 0.0 {
        1
    } else if v < 0.0 {
        -1
    } else {
        0
    }
}

/// The first solid voxel along a ray: how far, and the face it was
/// entered through. `dir` has length 1.
pub fn ray_voxels(w: &mut dyn VoxelWorld, from: DVec3, dir: DVec3, range: f64) -> Option<(f64, DVec3)> {
    let vs = w.voxel_size();
    let mut v = (from / vs).floor().as_ivec3();
    if w.solid(v) {
        return Some((0.0, -dir));
    }
    // Amanatides-Woo voxel walk.
    let step = IVec3::new(sign(dir.x), sign(dir.y), sign(dir.z));
    let next = |c: i32, s: i32| if s > 0 { (c + 1) as f64 * vs } else { c as f64 * vs };
    let t_of = |o: f64, dd: f64, b: f64| if dd.abs() < 1e-12 { f64::INFINITY } else { (b - o) / dd };
    let mut t_max = DVec3::new(
        t_of(from.x, dir.x, next(v.x, step.x)),
        t_of(from.y, dir.y, next(v.y, step.y)),
        t_of(from.z, dir.z, next(v.z, step.z)),
    );
    let delta = DVec3::new(
        if dir.x.abs() < 1e-12 { f64::INFINITY } else { vs / dir.x.abs() },
        if dir.y.abs() < 1e-12 { f64::INFINITY } else { vs / dir.y.abs() },
        if dir.z.abs() < 1e-12 { f64::INFINITY } else { vs / dir.z.abs() },
    );
    let limit = 4 * ((range / vs) as usize + 3);
    for _ in 0..limit {
        let axis = if t_max.x < t_max.y {
            if t_max.x < t_max.z { 0 } else { 2 }
        } else if t_max.y < t_max.z {
            1
        } else {
            2
        };
        let t = t_max[axis];
        if t > range {
            return None;
        }
        v[axis] += step[axis];
        t_max[axis] += delta[axis];
        if w.solid(v) {
            let mut n = DVec3::ZERO;
            n[axis] = -step[axis] as f64;
            return Some((t, n));
        }
    }
    None
}

/// Where a ray enters a box: how far, and the face. A ray starting inside
/// hits at once. `dir` has length 1.
pub fn ray_box(from: DVec3, dir: DVec3, range: f64, b: &Aabb) -> Option<(f64, DVec3)> {
    let (mut t0, mut t1) = (0.0f64, range);
    let mut normal = -dir;
    for a in 0..3 {
        if dir[a].abs() < 1e-12 {
            if from[a] < b.min[a] || from[a] > b.max[a] {
                return None;
            }
            continue;
        }
        let (mut near, mut far) = ((b.min[a] - from[a]) / dir[a], (b.max[a] - from[a]) / dir[a]);
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        if near > t0 {
            t0 = near;
            normal = DVec3::ZERO;
            normal[a] = -dir[a].signum();
        }
        t1 = t1.min(far);
        if t0 > t1 {
            return None;
        }
    }
    Some((t0, normal))
}

/// The box attacks hit an entity in. None: it cannot be hit (spawn
/// points, triggers, projectiles, things with neither a body nor a shape,
/// things hidden as untouchable).
pub fn hit_box(e: &Entity, params: &CharacterParams) -> Option<Aabb> {
    if e.untouchable && e.hidden() {
        return None;
    }
    if e.projectile.is_some() || matches!(e.kind.as_str(), kinds::SPAWN | kinds::TRIGGER | kinds::PROJECTILE) {
        return None;
    }
    if let Some(b) = crate::limp::limp_box(e) {
        return Some(b);
    }
    if let Some(c) = e.character {
        return Some(match e.moves {
            Some(m) if m.height.is_some() || m.width.is_some() => c.aabb(&m.apply(params)),
            _ => c.aabb(params),
        });
    }
    if e.rot.is_some() {
        // Tumbling things: `pos` is the centre of their box.
        let h = DVec3::from_array(e.size?) * 0.5;
        let r = h.length().min(h.max_element() * 1.2);
        return Some(Aabb::new(e.pos() - DVec3::splat(r), e.pos() + DVec3::splat(r)));
    }
    if e.size.is_some() {
        return e.zone();
    }
    if e.rig.is_some() {
        return Some(Aabb::standing(e.pos(), params.half_width, params.height));
    }
    if e.model.is_some() {
        return Some(Aabb::standing(e.pos(), 0.3, 0.6));
    }
    None
}

/// Distance from a point to a box (0 inside).
pub fn box_distance(b: &Aabb, p: DVec3) -> f64 {
    (p.clamp(b.min, b.max) - p).length()
}

impl Sim {
    /// The first thing a ray meets within `range` metres: an entity that
    /// can be hit, or the voxels. `dir` need not have length 1.
    pub fn hit_scan(&self, w: &mut dyn VoxelWorld, from: DVec3, dir: DVec3, range: f64, ignore: &[EntityId]) -> Option<Hit> {
        let dir = dir.try_normalize()?;
        let range = range.clamp(0.0, MAX_RANGE);
        let mut best = ray_voxels(w, from, dir, range).map(|(t, n)| Hit {
            entity: None,
            point: from + dir * t,
            distance: t,
            normal: n,
        });
        for e in self.entities.values() {
            if ignore.contains(&e.id) {
                continue;
            }
            // Cheap reject before the box test.
            let reach = best.map_or(range, |b| b.distance);
            let extent = e.size.map_or(2.0, |s| s[0].max(s[1]).max(s[2])) + 1.0;
            if (e.pos() - from).length_squared() > (reach + extent) * (reach + extent) {
                continue;
            }
            let Some(b) = hit_box(e, &self.params) else { continue };
            // Things with a body are hit where they are solid: a shot goes
            // past a statue's neck.
            let found = match &e.body {
                Some(body) => body
                    .ray(from, dir, reach)
                    .map(|t| (t, ray_box(from, dir, reach, &b).map_or(-dir, |h| h.1))),
                None => ray_box(from, dir, reach, &b),
            };
            if let Some((t, n)) = found
                && best.is_none_or(|b| t < b.distance)
            {
                best = Some(Hit {
                    entity: Some(e.id),
                    point: from + dir * t,
                    distance: t,
                    normal: n,
                });
            }
        }
        best
    }

    /// The entities that can be hit within `radius` metres of `center`,
    /// nearest first, with their distance. With a world, those behind
    /// walls are left out.
    pub fn hit_sphere(&self, mut w: Option<&mut dyn VoxelWorld>, center: DVec3, radius: f64, ignore: &[EntityId]) -> Vec<(EntityId, f64)> {
        let mut out = Vec::new();
        for e in self.entities.values() {
            if ignore.contains(&e.id) {
                continue;
            }
            let Some(b) = hit_box(e, &self.params) else { continue };
            let d = box_distance(&b, center);
            if d > radius {
                continue;
            }
            if let Some(w) = w.as_deref_mut() {
                // From the middle of the entity towards the centre, stopping
                // a little short: the centre is often on a wall's surface.
                let mid = (b.min + b.max) * 0.5;
                let to = center - mid;
                let len = to.length();
                if len > 0.3 && !crate::nav::line_is_open(w, mid, mid + to * ((len - 0.25) / len)) {
                    continue;
                }
            }
            out.push((e.id, d));
        }
        out.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collide::TestWorld;

    fn flat() -> TestWorld {
        TestWorld {
            vs: 0.0625,
            ground_below: Some(0),
            ..Default::default()
        }
    }

    #[test]
    fn rays_hit_walls_entities_and_whichever_is_first() {
        let mut w = flat();
        // A wall at x = 5 m, 2.5 m high.
        for y in 0..40 {
            for z in -32..32 {
                w.solid.insert(IVec3::new(80, y, z));
            }
        }
        let mut sim = Sim::new(&[], DVec3::ZERO);
        let eye = DVec3::new(0.0, 1.6, 0.0);
        let h = sim.hit_scan(&mut w, eye, DVec3::X, 50.0, &[]).unwrap();
        assert!(
            h.entity.is_none() && (h.distance - 5.0).abs() < 1e-9 && h.normal == -DVec3::X,
            "{h:?}"
        );
        assert!(sim.hit_scan(&mut w, eye, DVec3::X, 4.0, &[]).is_none());
        // The ground, looking down.
        let h = sim.hit_scan(&mut w, eye, DVec3::new(1.0, -1.0, 0.0), 50.0, &[]).unwrap();
        assert!((h.point.y).abs() < 1e-9 && h.normal == DVec3::Y, "{h:?}");
        // A character in front of the wall is hit first; behind it, not.
        let mut front = Entity::new("enemy", [3.0, 0.0, 0.0]);
        front.rig = Some("player".into());
        let front = sim.spawn(front);
        let mut behind = Entity::new("enemy", [7.0, 0.0, 0.0]);
        behind.rig = Some("player".into());
        let behind = sim.spawn(behind);
        let h = sim.hit_scan(&mut w, eye, DVec3::X, 50.0, &[]).unwrap();
        assert_eq!(h.entity, Some(front));
        assert!((h.distance - 2.7).abs() < 1e-9, "{h:?}");
        let h = sim.hit_scan(&mut w, eye, DVec3::X, 50.0, &[front]).unwrap();
        assert_eq!(h.entity, None, "the wall hides the one behind it");
        // Spheres: walls block unless asked not to; markers are never hit.
        sim.spawn(Entity::new("spawn", [4.0, 0.0, 0.0]));
        let near = sim.hit_sphere(Some(&mut w), DVec3::new(4.5, 1.0, 0.0), 3.0, &[]);
        assert_eq!(near.iter().map(|x| x.0).collect::<Vec<_>>(), [front]);
        let all = sim.hit_sphere(None, DVec3::new(4.5, 1.0, 0.0), 3.0, &[]);
        assert_eq!(all.iter().map(|x| x.0).collect::<Vec<_>>(), [front, behind]);
    }
}
