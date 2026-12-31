//! Physics bodies for things of a game: what a crate, a door, a wheel or a
//! whole figure weighs and how it slides and bounces.
//!
//! A thing gets a body from its model, voxel by voxel, or from the parts of
//! its rig as they stand at rest: by a script (`game.set_body`) or by its
//! `body` property. Joints between bodies come from `game.joint` or from
//! the `joints` property.

use std::collections::BTreeMap;

use glam::{DQuat, DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_api::fracture::Style;
use voxel_sim::body::{Body, WATER_DENSITY};
use voxel_sim::vehicle::{Vehicle, VehicleKind, VehicleSpec, WheelSpec};
use voxel_sim::{Entity, EntityId, JointSpec, exact};

use crate::breaking::BREAKS;
use crate::core::{CoreAccess, LogLine};

/// The property that gives an entity a body.
pub const BODY: &str = "body";
/// The property that joins it to others.
pub const JOINTS: &str = "joints";
/// The property that makes it a vehicle.
pub const VEHICLE: &str = "vehicle";

/// Whether a `body`, `vehicle` or `joints` prop is meant for the physics:
/// `true` or a table. Text, numbers and `false` are a game's own values
/// under the same name, and left alone (dev team issue #272: a game kept
/// the name of a rig in `body`).
pub fn physics_prop(v: &serde_json::Value) -> bool {
    matches!(
        v,
        serde_json::Value::Bool(true) | serde_json::Value::Object(_) | serde_json::Value::Array(_)
    )
}
/// Most cells in the grid of a body: finer models are taken in bigger
/// steps.
const MAX_CELLS: usize = 150_000;
/// Cells along the longest side of a body made from a rig.
const FIGURE_CELLS: f64 = 64.0;

/// How a thing moves: its `body` property, or `game.set_body`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BodySpec {
    /// Kilograms. Left out: by its size and what it is made of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<f64>,
    /// How dense it is, times water: below 1 it floats (wood 0.6, stone
    /// 2.4). Left out: by its material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    /// How much it grips what it touches: 0 ice, 0.7 usual, 1.5 rubber.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<f64>,
    /// How much of a hard hit it springs back with: 0 none, 0.15 usual,
    /// 0.9 a rubber ball.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounce: Option<f64>,
    /// Times the usual pull downwards: 0 floats in the air, below 0 rises.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gravity: Option<f64>,
    /// How much the air slows it, per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drag: Option<f64>,
    /// Nothing moves it: a post, a wall others are joined to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed: Option<bool>,
    /// Its centre of mass, metres from its foot in its own frame (x the way
    /// it faces, y up). Lower makes it harder to tip over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centre: Option<[f64; 3]>,
    /// Parts of its rig that are only drawn and bump into nothing: an
    /// arrow over a car, a flame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub without: Vec<String>,
}

impl BodySpec {
    /// Read from the property (`true` means all as usual).
    pub fn read(v: &serde_json::Value) -> Result<Self, String> {
        let s: Self = match v {
            serde_json::Value::Bool(true) => Self::default(),
            // An empty Lua table arrives as a list.
            serde_json::Value::Array(a) if a.is_empty() => Self::default(),
            v => serde_json::from_value(v.clone())
                .map_err(|e| format!("body: {e} (fields: mass, density, friction, bounce, gravity, drag, fixed, centre, without)"))?,
        };
        s.check()?;
        Ok(s)
    }

    pub fn check(&self) -> Result<(), String> {
        for (what, v, lo, hi) in [
            ("mass", self.mass, 0.01, 1e7),
            ("density", self.density, 0.01, 30.0),
            ("friction", self.friction, 0.0, 10.0),
            ("bounce", self.bounce, 0.0, 1.0),
            ("gravity", self.gravity, -10.0, 10.0),
            ("drag", self.drag, 0.0, 60.0),
        ] {
            if v.is_some_and(|v| !(lo..=hi).contains(&v)) {
                return Err(format!("body.{what} must be a number from {lo} to {hi}"));
            }
        }
        if self.centre.is_some_and(|c| c.iter().any(|c| !(c.is_finite() && c.abs() <= 1000.0))) {
            return Err("body.centre must be three numbers of metres from its foot".into());
        }
        Ok(())
    }

    /// Set what it says on a body; the rest stays. `foot`: where the foot of
    /// the thing is, from the middle of the body in body axes.
    pub fn apply(&self, b: &mut Body, foot: DVec3) {
        let volume = b.count() as f64 * b.voxel_size.powi(3);
        match (self.mass, self.density) {
            (Some(m), d) => {
                b.set_mass(m);
                b.density = d.map_or(m / volume.max(1e-9), |d| d * WATER_DENSITY);
            }
            (None, Some(d)) => {
                b.density = d * WATER_DENSITY;
                b.set_mass(volume * b.density);
            }
            _ => {}
        }
        b.friction = self.friction.unwrap_or(b.friction);
        b.bounce = self.bounce.unwrap_or(b.bounce);
        b.gravity = self.gravity.unwrap_or(b.gravity);
        b.drag = self.drag.unwrap_or(b.drag);
        if let Some(c) = self.centre {
            b.com = foot + DVec3::from_array(c);
        }
        if let Some(f) = self.fixed {
            b.fixed = f;
            if f {
                (b.vel, b.ang) = (DVec3::ZERO, DVec3::ZERO);
            }
        }
        b.make_exact();
        b.wake();
    }
}

/// A thing as a grid of cells.
#[derive(Default)]
pub struct Shape {
    pub size: IVec3,
    pub solid: Vec<bool>,
    pub cell: f64,
    /// The middle of the grid from the thing's foot, in its own frame.
    pub middle: DVec3,
    /// Cubic metres that are filled.
    pub volume: f64,
    /// What most of it is made of.
    pub material: Option<String>,
}

/// A wheel's middle, radius and width as its part or model is made.
type Made = ([f64; 3], f64, f64);

impl Shape {
    /// Cubic metres with the hollow inside, column by column: how big a
    /// car is for its weight.
    fn hull(&self) -> f64 {
        let s = self.size;
        let mut n = 0;
        for z in 0..s.z {
            for x in 0..s.x {
                let full = |y: &i32| self.solid[(x + s.x * (y + s.y * z)) as usize];
                if let (Some(lo), Some(hi)) = ((0..s.y).find(full), (0..s.y).rev().find(full)) {
                    n += hi - lo + 1;
                }
            }
        }
        n as f64 * self.cell.powi(3)
    }

    /// The lowest and highest corner in the thing's own frame.
    pub fn bounds(&self) -> [DVec3; 2] {
        let half = self.size.as_dvec3() * self.cell * 0.5;
        [self.middle - half, self.middle + half]
    }

    /// Cells of `k` of the old ones along each side: solid when a wall one
    /// old cell thick goes through at least half of them.
    fn coarser(self, k: i32) -> Self {
        let size = (self.size + IVec3::splat(k - 1)) / k;
        let mut n = vec![0i32; (size.x * size.y * size.z) as usize];
        let mut i = 0;
        for z in 0..self.size.z {
            for y in 0..self.size.y {
                for x in 0..self.size.x {
                    if self.solid[i] {
                        n[(x / k + size.x * (y / k + size.y * (z / k))) as usize] += 1;
                    }
                    i += 1;
                }
            }
        }
        let cell = self.cell * k as f64;
        Self {
            solid: n.into_iter().map(|n| n * 2 >= k * k).collect(),
            middle: self.middle + (size.as_dvec3() * cell - self.size.as_dvec3() * self.cell) * 0.5,
            size,
            cell,
            ..self
        }
    }

    pub fn body(self, pos: DVec3, rot: DQuat) -> Result<Body, String> {
        let mut b = Body::from_voxels(self.size, self.solid, self.cell, pos).ok_or("its model is empty")?;
        b.rot = rot;
        let wood = self.material.as_deref().is_some_and(|m| Style::of(m) == Style::Wood);
        if wood {
            b.density = 600.0;
        }
        b.set_mass((self.volume * b.density).max(0.01));
        Ok(b)
    }
}

impl CoreAccess<'_> {
    /// The shape of an entity, from its model or from its rig at rest but
    /// for the parts `without` says.
    pub fn shape_of(&self, e: &Entity, without: impl Fn(&str) -> bool) -> Result<Shape, String> {
        let scale = e.scale.unwrap_or(1.0);
        if let Some(rig) = &e.rig {
            return self.rig_shape(rig, scale, without);
        }
        let name = e
            .model
            .as_deref()
            .ok_or("it needs a model or a rig to have a body: that is its shape")?;
        let (_, model, voxel) = self.session.prefab_object(name).map_err(|e| e.message)?;
        let voxel = voxel * scale;
        let voxels = model.voxels();
        let solid: Vec<bool> = voxels.iter().map(|v| *v != 0).collect();
        let size = model.size();
        let count = solid.iter().filter(|s| **s).count();
        let shape = Shape {
            size,
            cell: voxel,
            middle: DVec3::Y * (size.y as f64 * voxel * 0.5),
            volume: count as f64 * voxel.powi(3),
            material: most(voxels.iter().copied()).map(|m| self.session.materials().label(m)),
            solid,
        };
        // What can break goes by its own voxels.
        let mut k = 1;
        while !e.props.contains_key(BREAKS) && shape.solid.len() / ((k * k * k) as usize) > MAX_CELLS {
            k += 1;
        }
        Ok(if k > 1 { shape.coarser(k) } else { shape })
    }

    fn rig_shape(&self, name: &str, scale: f64, without: impl Fn(&str) -> bool) -> Result<Shape, String> {
        let rig = self.session.rig_shared(name).map_err(|e| e.message)?;
        let mut parts = Vec::new();
        for (p, at) in rig.parts.iter().zip(rig.pose(&rig.rest())) {
            if p.model.is_empty() || without(&p.name) {
                continue;
            }
            let (_, m, vs) = self.session.prefab_object(&p.model).map_err(|e| e.message)?;
            parts.push((m, vs * scale, at.centre * scale, at.rot));
        }
        raster(self.session, &parts, FIGURE_CELLS, 0.0).ok_or_else(|| format!("no part of the rig '{name}' has a model to make a body of"))
    }

    /// Give an entity a body, or change the one it has. Returns its mass.
    pub fn set_body(&mut self, id: EntityId, spec: &BodySpec) -> Result<f64, String> {
        self.set_body_without(id, spec, |_| false)
    }

    pub(crate) fn set_body_without(&mut self, id: EntityId, spec: &BodySpec, without: impl Fn(&str) -> bool) -> Result<f64, String> {
        spec.check()?;
        let e = self.sim.entities.get(&id).ok_or_else(|| format!("there is no entity {}", id.0))?;
        if e.player.is_some() || e.character.is_some() {
            return Err("characters move by themselves and have no body (game.limp makes one go limp)".into());
        }
        let has = e.body.as_deref().cloned();
        let mut b = match has {
            Some(b) => b,
            None => {
                if self.sim.body_count() >= MAX_BODIES {
                    return Err(format!("the game already has {MAX_BODIES} physics bodies"));
                }
                let e = &self.sim.entities[&id];
                let shape = self.shape_of(e, |p| without(p) || spec.without.iter().any(|w| w == p))?;
                let (middle, facing) = (shape.middle, exact::facing(e.yaw));
                // A thing with a model is then placed by the middle of its
                // box, a figure stays on its foot.
                let foot = e.pos();
                let size = match (&e.rig, &e.model) {
                    (None, Some(m)) => self.session.prefab_object(m).ok().map(|(_, m, v)| m.size().as_dvec3() * v),
                    _ => None,
                };
                let size = size.map(|s| s * e.scale.unwrap_or(1.0));
                let mut b = shape.body(foot + facing * middle, facing)?;
                b.origin = -middle + size.map_or(DVec3::ZERO, |s| DVec3::Y * (s.y * 0.5));
                b.fixed = false;
                if let (Some(s), Some(e)) = (size, self.sim.entities.get_mut(&id)) {
                    e.size = Some(s.to_array());
                }
                b
            }
        };
        let e = self.sim.entities.get_mut(&id).ok_or("it is gone")?;
        // The foot, from the middle of the body.
        let half = b.size.as_dvec3() * b.voxel_size * 0.5;
        let foot = match (&e.rig, e.size) {
            (Some(_), _) => b.origin,
            (None, Some(s)) => b.origin - DVec3::Y * (s[1] * 0.5),
            _ => b.origin - DVec3::Y * half.y,
        };
        spec.apply(&mut b, foot);
        let mass = b.mass();
        e.walk = None;
        e.pos = b.entity_pos().to_array();
        if e.rig.is_none() {
            e.rot = Some(b.rot.to_array());
        }
        e.body = Some(Box::new(b));
        Ok(mass)
    }

    /// [`voxel_sim::Sim::stand`], in this world.
    pub fn stand(&mut self, id: EntityId, to: Option<DVec3>) -> Option<DVec3> {
        self.sim.stand(self.world, id, to)
    }

    /// Take the body away: it stands where it lay, upright.
    pub fn drop_body(&mut self, id: EntityId) {
        let Some(e) = self.sim.entities.get_mut(&id) else { return };
        if let Some(b) = e.body.take()
            && e.rig.is_none()
        {
            e.pos[1] -= e.size.map_or(0.0, |s| s[1]) * 0.5;
            e.yaw = exact::heading(b.rot).0;
            e.rot = None;
        }
        if let Some(d) = &mut e.drawn {
            d.lean = None;
        }
    }

    /// Make a thing a vehicle, or change how it drives: the fields of
    /// [`VehicleSpec`], and `body` with those of [`BodySpec`]. What is left
    /// out is as usual, or as it was on something that is a vehicle.
    pub fn set_vehicle(&mut self, id: EntityId, v: &serde_json::Value) -> Result<(), String> {
        let mut map = match v {
            serde_json::Value::Bool(true) => Default::default(),
            serde_json::Value::Array(a) if a.is_empty() => Default::default(),
            serde_json::Value::Object(m) => m.clone(),
            _ => return Err("vehicle must be true or a table like {accel = 7, top_speed = 18}".into()),
        };
        let read = |m: serde_json::Map<String, serde_json::Value>| -> Result<VehicleSpec, String> {
            let s: VehicleSpec = serde_json::from_value(m.into()).map_err(|e| format!("vehicle: {e}"))?;
            Ok(s)
        };
        let body = map.remove("body").map(|b| BodySpec::read(&b)).transpose()?;
        let e = self
            .sim
            .entities
            .get_mut(&id)
            .ok_or_else(|| format!("there is no entity {}", id.0))?;
        let same = !map.contains_key("wheels") && !map.contains_key("kind") && body.is_none();
        if same
            && let Some(b) = e.body.as_deref_mut()
            && let Some(v) = b.vehicle.as_deref_mut()
        {
            let old = serde_json::to_value(&v.spec).map_err(|e| e.to_string())?;
            let mut all = old.as_object().cloned().unwrap_or_default();
            all.extend(map);
            v.change(read(all)?).map_err(|e| format!("vehicle: {e}"))?;
            b.wake();
            return Ok(());
        }
        if e.player.is_some() || e.character.is_some() {
            return Err(
                "a character cannot be a vehicle; make the vehicle an entity of its own and seat the character on it (game.sit)".into(),
            );
        }
        let mut spec = read(map)?;
        let was = e.body.as_ref().map(|b| (b.vel, b.ang, b.vehicle.as_ref().and_then(|v| v.controls)));
        let own = e.props.get(BODY).filter(|b| b.is_object()).map(BodySpec::read).transpose()?;
        let body = body.or(own).unwrap_or_default();
        let e = &self.sim.entities[&id];
        let (rig, scale) = (e.rig.clone(), e.scale.unwrap_or(1.0));
        let wheels = self.find_wheels(&mut spec, rig.as_deref(), scale)?;
        spec.check().map_err(|e| format!("vehicle: {e}"))?;
        let without = |p: &str| wheels.iter().any(|w| w == p) || body.without.iter().any(|w| w == p);
        let hull = self.shape_of(&self.sim.entities[&id], without)?.hull();
        self.drop_body(id);
        self.set_body_without(id, &body, without)?;
        let foot = self.foot_of(id);
        let e = self.sim.entities.get_mut(&id).ok_or("it is gone")?;
        let b = e.body.as_deref_mut().ok_or("it has no body")?;
        let boat = spec.kind == VehicleKind::Boat;
        if body.mass.is_none() && body.density.is_none() {
            b.set_mass(hull * if boat { 80.0 } else { 120.0 });
        }
        if body.density.is_none() {
            b.density = if boat { 350.0 } else { 1200.0 };
        }
        if body.centre.is_none() {
            // Engines and floors are heavy, roofs are not.
            let n = spec.wheels.len().max(1) as f64;
            let axle = spec.wheels.iter().map(|w| w.at[1]).sum::<f64>() / n + foot.y;
            let low = if spec.wheels.is_empty() {
                -b.size.y as f64 * b.voxel_size * 0.5
            } else {
                axle
            };
            let share = if spec.wheels.is_empty() { 0.5 } else { 0.35 };
            b.com.y = low + (b.com.y - low) * share;
            if !spec.wheels.is_empty() {
                let xs = spec.wheels.iter().map(|w| w.at[0] + foot.x);
                let (lo, hi) = (xs.clone().fold(f64::MAX, f64::min), xs.fold(f64::MIN, f64::max));
                let rest = (hi - lo) * 0.35;
                b.com.x = b.com.x.clamp(lo + rest, hi - rest);
                b.com.z = 0.5 * (b.com.z + spec.wheels.iter().map(|w| w.at[2]).sum::<f64>() / n + foot.z);
            }
        }
        b.make_exact();
        let mut v = Vehicle::new(spec, b, foot)?;
        if let Some((vel, ang, controls)) = was {
            (b.vel, b.ang, v.controls) = (vel, ang, controls);
        }
        b.vehicle = Some(Box::new(v));
        b.wake();
        Ok(())
    }

    /// Fill in what the wheels do not say from the rig or their models, and
    /// find them by name when none are given. Returns the parts of the rig
    /// that are wheels, with all that hangs on them.
    fn find_wheels(&self, spec: &mut VehicleSpec, rig: Option<&str>, scale: f64) -> Result<Vec<String>, String> {
        let sized = |model: &str| -> Result<(f64, f64), String> {
            let (_, m, vs) = self.session.prefab_object(model).map_err(|e| e.message)?;
            let s = m.size().as_dvec3() * vs;
            Ok((s.x.max(s.y) * 0.5, s.z))
        };
        let mut parts: BTreeMap<String, Made> = BTreeMap::new();
        let rig = rig.map(|r| self.session.rig_shared(r)).transpose().map_err(|e| e.message)?;
        if let Some(rig) = &rig {
            let named = |n: &str| {
                let n = n.to_lowercase();
                n.contains("wheel") && !n.contains("steering")
            };
            for (p, at) in rig.parts.iter().zip(rig.pose(&rig.rest())) {
                let asked = spec.wheels.iter().any(|w| w.part.as_deref() == Some(&p.name));
                let within = p.parent.as_ref().is_some_and(|n| parts.contains_key(n));
                if p.model.is_empty() || !(asked || spec.wheels.is_empty() && named(&p.name) && !within) {
                    continue;
                }
                let (r, wide) = sized(&p.model)?;
                parts.insert(p.name.clone(), ((at.joint(p.offset) * scale).to_array(), r * scale, wide * scale));
            }
            if spec.wheels.is_empty() {
                spec.wheels = parts
                    .keys()
                    .map(|n| WheelSpec {
                        part: Some(n.clone()),
                        ..Default::default()
                    })
                    .collect();
            }
        }
        for (i, w) in spec.wheels.iter_mut().enumerate() {
            let made: Option<Made> = match (&w.part, &w.model) {
                (Some(p), _) => Some(*parts.get(p).ok_or_else(|| {
                    let all: Vec<&str> = rig.iter().flat_map(|r| &r.parts).map(|p| p.name.as_str()).collect();
                    format!(
                        "vehicle: wheels[{}].part: its rig has no part '{p}' with a model; it has: {}",
                        i + 1,
                        all.join(", ")
                    )
                })?),
                (None, Some(m)) => Some(
                    sized(m)
                        .map(|(r, wide)| (w.at, r, wide))
                        .map_err(|e| format!("vehicle: wheels[{}].model: {e}", i + 1))?,
                ),
                _ => None,
            };
            if let Some((at, r, wide)) = made {
                if w.at == [0.0; 3] {
                    w.at = at;
                }
                if w.radius == 0.0 {
                    w.radius = r;
                }
                w.width = w.width.or(Some(wide));
            }
        }
        // What hangs on a wheel turns with it.
        let mut on: Vec<String> = spec.wheels.iter().filter_map(|w| w.part.clone()).collect();
        for p in rig.iter().flat_map(|r| &r.parts) {
            if p.parent.as_ref().is_some_and(|n| on.contains(n)) && !on.contains(&p.name) {
                on.push(p.name.clone());
            }
        }
        Ok(on)
    }

    /// Where one sits on a thing when nobody says: at the part of its rig
    /// with "seat" in the name, else in the middle, a third of the way up.
    pub fn seat_of(&self, on: EntityId) -> [f64; 3] {
        let Some(e) = self.sim.entities.get(&on) else { return [0.0; 3] };
        let rig = e.rig.as_deref().and_then(|r| self.session.rig_shared(r).ok());
        if let Some(rig) = &rig
            && let Some((p, at)) = rig
                .parts
                .iter()
                .zip(rig.pose(&rig.rest()))
                .find(|(p, _)| p.name.to_lowercase().contains("seat"))
        {
            return (at.joint(p.offset) * e.scale.unwrap_or(1.0)).to_array();
        }
        let Some(b) = e.body.as_deref() else {
            // On a creature's back: three quarters of its height up.
            if e.character.is_some() {
                return [0.0, self.sim.params_of(on).height * 0.75, 0.0];
            }
            return [0.0; 3];
        };
        let half = b.size.y as f64 * b.voxel_size * 0.5;
        let foot = self.foot_of(on);
        let up = if b.vehicle.is_some() { half * 2.0 / 3.0 } else { half * 2.0 };
        [-foot.x, -half - foot.y + up, -foot.z]
    }

    /// Where the foot of a thing is from the middle of its body, in body
    /// axes: what offsets in its own frame count from.
    pub fn foot_of(&self, id: EntityId) -> DVec3 {
        let Some(e) = self.sim.entities.get(&id) else { return DVec3::ZERO };
        let Some(b) = e.body.as_deref() else { return DVec3::ZERO };
        let up = if e.rig.is_some() { 0.0 } else { e.size.map_or(0.0, |s| s[1] * 0.5) };
        b.origin - DVec3::Y * up
    }

    /// Bodies and joints that properties ask for. Once a tick.
    pub(crate) fn tend_bodies(&mut self) {
        let mut bodies = Vec::new();
        let mut vehicles = Vec::new();
        let mut joints = Vec::new();
        for e in self.sim.entities.values() {
            if self.breaking.wrong.contains(&e.id) {
                continue;
            }
            if let Some(v) = e.props.get(VEHICLE).filter(|v| physics_prop(v))
                && e.body.as_ref().is_none_or(|b| b.vehicle.is_none())
            {
                vehicles.push((e.id, v.clone()));
            } else if let Some(v) = e.props.get(BODY).filter(|v| physics_prop(v))
                && e.body.is_none()
            {
                bodies.push((e.id, BodySpec::read(v)));
            }
            if let Some(v) = e.props.get(JOINTS).filter(|v| physics_prop(v))
                && !self.breaking.joined.contains(&e.id)
            {
                joints.push((e.id, v.clone()));
            }
        }
        for (id, spec) in bodies {
            if let Err(why) = spec.and_then(|s| self.set_body(id, &s)) {
                self.wrong(id, &why);
            }
        }
        for (id, v) in vehicles {
            if let Err(why) = self.set_vehicle(id, &v) {
                self.wrong(id, &why);
            }
        }
        for (id, v) in joints {
            self.breaking.joined.insert(id);
            if let Err(why) = self.join_as_said(id, &v) {
                self.wrong(id, &why);
            }
        }
        self.put_on_their_feet();
    }

    /// Figures with feet that a moving body comes near can be hit by it,
    /// also those that have never walked: they stand on the ground from now
    /// on. (Lamps, windmills and other rigs without feet stay scenery.)
    fn put_on_their_feet(&mut self) {
        let moving: Vec<(DVec3, f64)> = self
            .sim
            .entities
            .values()
            .filter_map(|e| e.body.as_deref())
            .filter(|b| b.exact && !b.fixed && !b.sleeping)
            .map(|b| (b.pos, b.radius + 2.0 + b.vel.length() * 0.2))
            .collect();
        if moving.is_empty() {
            return;
        }
        let near: Vec<EntityId> = self
            .sim
            .entities
            .values()
            .filter(|e| e.character.is_none() && e.player.is_none() && e.body.is_none() && e.rot.is_none())
            .filter(|e| !e.hover && !e.untouchable && e.seat.is_none() && e.limp.is_none())
            .filter(|e| moving.iter().any(|(at, r)| at.distance(e.pos()) < *r))
            .filter(|e| {
                let rig = e.rig.as_deref().and_then(|r| self.session.rig_shared(r).ok());
                rig.is_some_and(|r| {
                    r.parts
                        .iter()
                        .any(|p| ["foot", "paw", "hoof"].iter().any(|n| p.name.starts_with(n)))
                })
            })
            .map(|e| e.id)
            .collect();
        for id in near {
            let _ = self.sim.walker(id);
        }
    }

    pub(crate) fn wrong(&mut self, id: EntityId, why: &str) {
        self.breaking.wrong.insert(id);
        let name = self.sim.entities.get(&id).map(|e| e.name.clone()).unwrap_or_default();
        self.log.push(LogLine::Error(format!("entity {} '{name}': {why}", id.0)));
    }

    /// The joints of a `joints` property: places are metres from the foot
    /// of the entity in its own frame, `with` names what it is joined to.
    fn join_as_said(&mut self, id: EntityId, v: &serde_json::Value) -> Result<(), String> {
        let list = match v {
            serde_json::Value::Array(l) => l.clone(),
            v => vec![v.clone()],
        };
        let e = self.sim.entities.get(&id).ok_or("it is gone")?;
        let b = e
            .body
            .as_deref()
            .ok_or("joints: it has no physics body; give it `body = true` too")?;
        let foot = match (&e.rig, e.size) {
            (None, Some(s)) => e.pos() - b.rot * DVec3::Y * (s[1] * 0.5),
            _ => e.pos(),
        };
        let turn = b.rot;
        for (i, mut j) in list.into_iter().enumerate() {
            let at = |why: String| format!("joints[{i}]: {why}");
            let map = j
                .as_object_mut()
                .ok_or_else(|| at("must be a table like {kind = \"hinge\", at = {0, 0, 0.5}}".into()))?;
            let with = map.remove("with");
            map.insert("a".into(), id.0.into());
            let mut spec: JointSpec = serde_json::from_value(j).map_err(|e| at(e.to_string()))?;
            spec.b = match with {
                None => spec.b,
                Some(serde_json::Value::Number(n)) => Some(n.as_u64().unwrap_or(0) as u32),
                Some(serde_json::Value::String(n)) => Some(
                    self.sim
                        .entities
                        .values()
                        .find(|e| e.name == n)
                        .ok_or_else(|| at(format!("with: there is no entity named '{n}'")))?
                        .id
                        .0,
                ),
                Some(_) => return Err(at("with must be the name or the id of an entity".into())),
            };
            let here = |p: [f64; 3]| (foot + turn * DVec3::from_array(p)).to_array();
            spec.at = spec.at.map(here);
            spec.to = spec.to.map(here);
            spec.axis = spec.axis.map(|a| (turn * DVec3::from_array(a)).to_array());
            self.join(spec).map_err(at)?;
        }
        Ok(())
    }

    /// Join two things ([`voxel_sim::Sim::add_joint`]). One without a body
    /// that has a model gets one: held fast when it is what the other hangs
    /// on.
    pub fn join(&mut self, spec: JointSpec) -> Result<u32, String> {
        spec.check()?;
        if let Some(m) = &spec.made_of {
            self.session
                .materials()
                .resolve("made_of", &m.as_str().into())
                .map_err(|e| e.message)?;
        }
        for (id, fixed) in [(Some(spec.a), false), (spec.b, true)] {
            let Some(id) = id else { continue };
            let e = self
                .sim
                .entities
                .get(&EntityId(id))
                .ok_or_else(|| format!("there is no entity {id}"))?;
            if e.body.is_some() {
                continue;
            }
            let own = e.props.get(BODY).filter(|v| physics_prop(v)).map(BodySpec::read).transpose()?;
            let body = own.unwrap_or(BodySpec {
                fixed: fixed.then_some(true),
                ..Default::default()
            });
            self.set_body(EntityId(id), &body)
                .map_err(|e| format!("entity {id} cannot be joined: {e}"))?;
        }
        self.sim.add_joint(spec)
    }
}

/// Most physics bodies a game may make itself (debris is counted apart).
pub const MAX_BODIES: usize = 500;

/// The commonest material.
fn most(voxels: impl Iterator<Item = u16>) -> Option<u16> {
    let mut n: BTreeMap<u16, usize> = BTreeMap::new();
    for v in voxels.filter(|v| *v != 0) {
        *n.entry(v).or_default() += 1;
    }
    n.into_iter().max_by_key(|m| m.1).map(|m| m.0)
}

/// A model, its voxel size, and where its middle is and how it is turned.
pub(crate) type Placed = (std::sync::Arc<voxel_gen::VoxelModel>, f64, DVec3, DQuat);

/// Several models as one grid of about `cells` cells along its longest
/// side, none smaller than `least` or than the voxels it is made of.
pub(crate) fn raster(session: &voxel_api::Session, parts: &[Placed], cells: f64, least: f64) -> Option<Shape> {
    let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
    for (m, vs, at, rot) in parts {
        let half = m.size().as_dvec3() * *vs * 0.5;
        for k in 0..8 {
            let c = DVec3::new((k & 1) as f64, (k >> 1 & 1) as f64, (k >> 2 & 1) as f64) * 2.0 - 1.0;
            let p = *at + *rot * (half * c);
            (lo, hi) = (lo.min(p), hi.max(p));
        }
    }
    if parts.is_empty() {
        return None;
    }
    let finest = parts.iter().map(|p| p.1).fold(0.0, f64::max);
    let cell = finest.max(least).max((hi - lo).max_element() / cells);
    let size = ((hi - lo) / cell - 1e-6).ceil().as_ivec3().max(IVec3::ONE);
    let mut full = vec![0.0f64; (size.x * size.y * size.z) as usize];
    let mut volume = 0.0;
    let mut made: BTreeMap<u16, usize> = BTreeMap::new();
    for (m, vs, at, rot) in parts {
        let half = m.size().as_dvec3() * 0.5;
        let s = m.size();
        let share = (vs / cell).powi(3);
        for (i, v) in m.voxels().iter().enumerate().filter(|v| *v.1 != 0) {
            let i = i as i32;
            let v3 = IVec3::new(i % s.x, i / s.x % s.y, i / (s.x * s.y));
            let p = *at + *rot * ((v3.as_dvec3() + 0.5 - half) * *vs);
            let c = ((p - lo) / cell).floor().as_ivec3().clamp(IVec3::ZERO, size - 1);
            full[(c.x + size.x * (c.y + size.y * c.z)) as usize] += share;
            volume += vs.powi(3);
            *made.entry(*v).or_default() += 1;
        }
    }
    Some(Shape {
        size,
        solid: full.into_iter().map(|f| f > 0.2).collect(),
        cell,
        middle: lo + size.as_dvec3() * cell * 0.5,
        volume,
        material: made.into_iter().max_by_key(|m| m.1).map(|m| session.materials().label(m.0)),
    })
}
