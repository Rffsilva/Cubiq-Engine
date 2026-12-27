//! Edit operations: what agents send, how they are checked, and how they
//! are stored in the journal.
//!
//! Agents name materials; the journal stores the resolved numeric ids, so
//! replaying a journal never depends on a name lookup. Everything here is
//! plain data with no clock or randomness: the same ops give the same world
//! on every machine, which is what multiplayer replication will rely on.

use glam::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{Edit, EditMode, Placement, Shape};

use crate::error::{ApiError, ApiResult};
use crate::limits::*;
use crate::materials::{MaterialRef, Materials};
use crate::models::ModelStore;

/// A point or vector in metres: `[x, y, z]`, y up.
pub type Vec3m = [f64; 3];

/// A shape in world metres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShapeSpec {
    Sphere {
        center: Vec3m,
        radius: f64,
    },
    /// Axis-aligned box between two opposite corners (any order).
    Box {
        min: Vec3m,
        max: Vec3m,
    },
    /// Upright cylinder standing on `base` (centre of the bottom disc).
    Cylinder {
        base: Vec3m,
        height: f64,
        radius: f64,
    },
    /// A rounded line from `a` to `b`: paths, tunnels, beams, branches.
    Capsule {
        a: Vec3m,
        b: Vec3m,
        radius: f64,
    },
}

/// One edit. Later ops win where they overlap.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum EditOp {
    /// Remove everything inside the shape.
    Carve { shape: ShapeSpec },
    /// Make everything inside the shape solid `material`.
    Fill { shape: ShapeSpec, material: MaterialRef },
    /// Recolour solid voxels inside the shape; air stays air.
    Paint { shape: ShapeSpec, material: MaterialRef },
    /// Inside the shape, change voxels of material `from` to `to`.
    Replace {
        shape: ShapeSpec,
        from: MaterialRef,
        to: MaterialRef,
    },
    /// Reshape the ground with a brush along a path: raise, lower,
    /// flatten, smooth or erode. Example: {"op":"sculpt","brush":"raise",
    /// "path":[[0,10,0],[8,10,4]],"radius":3,"strength":0.4}.
    Sculpt(crate::sculpt::SculptStroke),
    /// Paint solid voxels with a pattern of materials: patches, random
    /// speckle, layers, by height or by slope (grass on flat ground, rock
    /// on cliffs). Example: {"op":"texture","shape":{...},"materials":
    /// [{"material":"grass"},{"material":"rock"}],"pattern":"slope",
    /// "depth":0.5}.
    Texture(crate::bake::Texture),
    /// Place prefabs over the ground of an area: forests, flowers, rocks.
    /// Example: {"op":"scatter","prefabs":[{"prefab":"pine"}],"min":[0,0],
    /// "max":[60,60],"density":3,"spacing":3,"on":["grass"]}.
    Scatter(crate::bake::Scatter),
    /// Run a procedural graph (saved with graph_save, or given inline) over
    /// an area: raise or lower ground, paint it and scatter prefabs by
    /// rules (noise, height, slope, distance to a path). Example:
    /// {"op":"graph","graph":"forest_edge","min":[0,0],"max":[60,60]}.
    Graph(crate::graph::GraphRun),
    /// Lay a road, path, wall, fence, trench or river along a smooth curve
    /// through points, following the ground. Example: {"op":"spline",
    /// "kind":"road","points":[[0,0,0],[20,0,5],[40,0,30]],"width":6}.
    Spline(crate::spline::SplineRun),
    /// Fill a hollow with water: flood from a point up to a level, kept
    /// inside a box; refused if it would leak out. Example:
    /// {"op":"fill_water","at":[10,-1,10],"level":-0.25}.
    FillWater(crate::water::FillWater),
    /// Place a copy of a prefab (see prefab_list) with its own materials.
    Stamp {
        prefab: String,
        /// Where the prefab goes, metres. With the default anchor this is
        /// the centre of its bottom face: put it on the ground height.
        at: Vec3m,
        /// Turn about the vertical axis, degrees: 0, 90, 180 or 270
        /// (90 turns the prefab's +x towards +z).
        #[serde(default)]
        rotation: u16,
        /// Mirror the prefab across its x axis before turning.
        #[serde(default)]
        mirror: bool,
        /// Clear the world where the prefab has air (inside its box).
        #[serde(default)]
        carve_air: bool,
        #[serde(default)]
        anchor: Anchor,
    },
}

/// Which point of a prefab `at` refers to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    /// Centre of the bottom face (after turning).
    #[default]
    BottomCenter,
    /// The minimum corner (after turning).
    MinCorner,
}

/// An op as stored in the journal: shape plus numeric materials.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum StoredOp {
    Carve {
        shape: ShapeSpec,
    },
    Fill {
        shape: ShapeSpec,
        material: u16,
    },
    Paint {
        shape: ShapeSpec,
        material: u16,
    },
    Replace {
        shape: ShapeSpec,
        from: u16,
        to: u16,
    },
    /// A model by content hash, at a level-0 voxel origin.
    Stamp {
        model: String,
        origin: [i32; 3],
        turns: u8,
        mirror: bool,
        carve_air: bool,
    },
}

fn finite3(field: &str, v: Vec3m) -> ApiResult<DVec3> {
    for (i, c) in v.iter().enumerate() {
        if !c.is_finite() {
            return Err(ApiError::invalid(format!("{field}[{i}]"), "must be a finite number"));
        }
        if c.abs() > MAX_COORD {
            return Err(ApiError::new(
                crate::error::ErrorCode::LimitExceeded,
                format!("coordinate {c} m is beyond +-{MAX_COORD} m"),
            )
            .with_field(format!("{field}[{i}]")));
        }
    }
    Ok(DVec3::from_array(v))
}

/// Check a point: finite and inside the world limits.
pub fn finite3_pub(field: &str, v: Vec3m) -> ApiResult<DVec3> {
    finite3(field, v)
}

/// Checks a radius or height against half of a `voxel` (metres).
fn size(field: &str, v: f64, voxel: f64) -> ApiResult<f64> {
    let min = voxel * 0.5;
    if !v.is_finite() || v < min {
        return Err(
            ApiError::invalid(field, format!("must be at least {min} m (half a voxel), got {v}"))
                .with_hint(format!("voxels are {voxel} m; features smaller than one voxel cannot show")),
        );
    }
    Ok(v)
}

impl ShapeSpec {
    /// Check and convert. `field` is the argument path for errors.
    pub fn to_shape(&self, field: &str) -> ApiResult<Shape> {
        debug_assert_eq!(MIN_SHAPE_SIZE, VOXEL * 0.5);
        self.to_shape_voxel(field, VOXEL)
    }

    /// [`Self::to_shape`] for voxels of `voxel` metres (a finer prefab):
    /// shapes may be as thin as half of one of those.
    pub fn to_shape_voxel(&self, field: &str, voxel: f64) -> ApiResult<Shape> {
        let f = |s: &str| format!("{field}.{s}");
        let shape = match *self {
            ShapeSpec::Sphere { center, radius } => Shape::Sphere {
                center: finite3(&f("center"), center)?,
                radius: size(&f("radius"), radius, voxel)?,
            },
            ShapeSpec::Box { min, max } => {
                let (a, b) = (finite3(&f("min"), min)?, finite3(&f("max"), max)?);
                let (lo, hi) = (a.min(b), a.max(b));
                if (hi - lo).min_element() < voxel * 0.5 {
                    return Err(ApiError::invalid(field, "box is thinner than half a voxel on some axis")
                        .with_hint(format!("make every side at least {} m (voxels here are {voxel} m)", voxel * 0.5)));
                }
                Shape::Box { min: lo, max: hi }
            }
            ShapeSpec::Cylinder { base, height, radius } => Shape::Cylinder {
                base: finite3(&f("base"), base)?,
                height: size(&f("height"), height, voxel)?,
                radius: size(&f("radius"), radius, voxel)?,
            },
            ShapeSpec::Capsule { a, b, radius } => Shape::Capsule {
                a: finite3(&f("a"), a)?,
                b: finite3(&f("b"), b)?,
                radius: size(&f("radius"), radius, voxel)?,
            },
        };
        let (lo, hi) = shape.bounds();
        let ext = (hi - lo).max_element();
        if ext > MAX_SHAPE_EXTENT {
            return Err(ApiError::new(
                crate::error::ErrorCode::LimitExceeded,
                format!("shape spans {ext:.1} m; the limit is {MAX_SHAPE_EXTENT} m"),
            )
            .with_field(field)
            .with_hint("split it into several shapes"));
        }
        Ok(shape)
    }
}

impl EditOp {
    /// Ops that read the world and are baked when committed.
    pub fn is_baked(&self) -> bool {
        matches!(
            self,
            EditOp::Sculpt(_) | EditOp::Texture(_) | EditOp::Scatter(_) | EditOp::Graph(_) | EditOp::Spline(_) | EditOp::FillWater(_)
        )
    }

    /// Check an op and turn it into its journal form. Prefab names are
    /// looked up in `models` and stored by content hash.
    pub fn resolve(&self, field: &str, models: &ModelStore, materials: &Materials) -> ApiResult<StoredOp> {
        let sf = format!("{field}.shape");
        Ok(match self {
            EditOp::Sculpt(_) | EditOp::Texture(_) | EditOp::Scatter(_) | EditOp::Graph(_) | EditOp::Spline(_) | EditOp::FillWater(_) => {
                return Err(ApiError::internal("brushes are baked by the session, not resolved alone").with_field(field.to_string()));
            }
            EditOp::Stamp {
                prefab,
                at,
                rotation,
                mirror,
                carve_air,
                anchor,
            } => {
                let at = finite3(&format!("{field}.at"), *at)?;
                if ![0, 90, 180, 270].contains(rotation) {
                    return Err(ApiError::invalid(format!("{field}.rotation"), "must be 0, 90, 180 or 270"));
                }
                let p = models.prefab(prefab).map_err(|e| e.with_field(format!("{field}.prefab")))?;
                let size = glam::IVec3::from_array(p.size);
                let turns = (rotation / 90) as u8;
                let placed = Placement {
                    origin: glam::IVec3::ZERO,
                    turns,
                    mirror: *mirror,
                }
                .placed_size(size);
                let base = (at / VOXEL).floor().as_ivec3();
                let origin = match anchor {
                    Anchor::BottomCenter => base - glam::IVec3::new(placed.x / 2, 0, placed.z / 2),
                    Anchor::MinCorner => base,
                };
                // Load now so a missing blob fails the batch, not a replay.
                models.get(&p.model).map_err(|e| e.with_field(format!("{field}.prefab")))?;
                StoredOp::Stamp {
                    model: p.model,
                    origin: origin.to_array(),
                    turns,
                    mirror: *mirror,
                    carve_air: *carve_air,
                }
            }
            EditOp::Carve { shape } => {
                shape.to_shape(&sf)?;
                StoredOp::Carve { shape: shape.clone() }
            }
            EditOp::Fill { shape, material } => {
                shape.to_shape(&sf)?;
                StoredOp::Fill {
                    shape: shape.clone(),
                    material: materials.resolve(&format!("{field}.material"), material)?,
                }
            }
            EditOp::Paint { shape, material } => {
                shape.to_shape(&sf)?;
                StoredOp::Paint {
                    shape: shape.clone(),
                    material: materials.resolve(&format!("{field}.material"), material)?,
                }
            }
            EditOp::Replace { shape, from, to } => {
                shape.to_shape(&sf)?;
                StoredOp::Replace {
                    shape: shape.clone(),
                    from: materials.resolve(&format!("{field}.from"), from)?,
                    to: materials.resolve(&format!("{field}.to"), to)?,
                }
            }
        })
    }
}

impl StoredOp {
    /// Only adds or recolours material: nothing becomes air, so nothing
    /// can be cut loose by it.
    pub fn adds_only(&self) -> bool {
        match self {
            StoredOp::Fill { .. } | StoredOp::Paint { .. } => true,
            StoredOp::Stamp { carve_air, .. } => !carve_air,
            StoredOp::Carve { .. } | StoredOp::Replace { .. } => false,
        }
    }

    /// The model this op places, if any.
    pub fn model(&self) -> Option<&str> {
        match self {
            StoredOp::Stamp { model, .. } => Some(model),
            _ => None,
        }
    }

    pub fn shape(&self) -> Option<&ShapeSpec> {
        match self {
            StoredOp::Carve { shape } | StoredOp::Fill { shape, .. } | StoredOp::Paint { shape, .. } | StoredOp::Replace { shape, .. } => {
                Some(shape)
            }
            StoredOp::Stamp { .. } => None,
        }
    }

    /// The engine edit. Stored ops were validated when written; a damaged
    /// journal line that no longer converts is reported as corrupt.
    pub fn to_edit(&self, models: &ModelStore) -> ApiResult<Edit> {
        if let StoredOp::Stamp {
            model,
            origin,
            turns,
            mirror,
            carve_air,
        } = self
        {
            if *turns > 3 || origin.iter().any(|c| (*c as f64 * VOXEL).abs() > MAX_COORD) {
                return Err(ApiError::new(crate::error::ErrorCode::Corrupt, "stamp op out of range"));
            }
            return Ok(Edit {
                shape: Shape::Model {
                    model: models.get(model)?,
                    at: Placement {
                        origin: glam::IVec3::from_array(*origin),
                        turns: *turns,
                        mirror: *mirror,
                    },
                },
                mode: EditMode::Stamp { carve_air: *carve_air },
                material: 0,
            });
        }
        let shape = self
            .shape()
            .expect("non-stamp ops have shapes")
            .to_shape("op.shape")
            .map_err(|e| ApiError::new(crate::error::ErrorCode::Corrupt, e.message))?;
        Ok(match *self {
            StoredOp::Carve { .. } => Edit {
                shape,
                mode: EditMode::Carve,
                material: 0,
            },
            StoredOp::Fill { material, .. } => Edit {
                shape,
                mode: EditMode::Fill,
                material,
            },
            StoredOp::Paint { material, .. } => Edit {
                shape,
                mode: EditMode::Paint,
                material,
            },
            StoredOp::Replace { from, to, .. } => Edit {
                shape,
                mode: EditMode::Replace { from },
                material: to,
            },
            StoredOp::Stamp { .. } => unreachable!("handled above"),
        })
    }
}

/// One line of a world's journal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Record {
    /// A batch of ops, applied and undone as one step.
    Edit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        ops: Vec<StoredOp>,
    },
    /// Turn off the edit entry `target` (the author's latest active one).
    Undo { target: u64 },
    /// Turn `target` back on.
    Redo { target: u64 },
    /// A named point to return to, with an optional note on what it holds.
    Checkpoint {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// Turn off every edit entry after `to`, by any author. Its author can
    /// undo it (an `Undo` whose target is the revert) and redo it.
    Revert { to: u64 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shapes() {
        let op: EditOp =
            serde_json::from_str(r#"{"op":"fill","shape":{"kind":"box","min":[0,0,0],"max":[2,1,2]},"material":"rock"}"#).unwrap();
        let s = op.resolve("ops[0]", &ModelStore::default(), &Materials::default()).unwrap();
        assert!(matches!(s, StoredOp::Fill { material: 3, .. }));
        let e = s.to_edit(&ModelStore::default()).unwrap();
        assert_eq!(e.mode, EditMode::Fill);
        // Unknown fields are refused rather than silently ignored.
        assert!(
            serde_json::from_str::<EditOp>(r#"{"op":"carve","shape":{"kind":"sphere","center":[0,0,0],"radius":1,"colour":2}}"#).is_err()
        );
    }

    #[test]
    fn limits_and_paths() {
        let bad = EditOp::Carve {
            shape: ShapeSpec::Sphere {
                center: [0.0, f64::NAN, 0.0],
                radius: 1.0,
            },
        };
        assert_eq!(
            bad.resolve("ops[2]", &ModelStore::default(), &Materials::default())
                .unwrap_err()
                .field
                .as_deref(),
            Some("ops[2].shape.center[1]")
        );
        let big = EditOp::Carve {
            shape: ShapeSpec::Box {
                min: [0.0; 3],
                max: [600.0, 1.0, 1.0],
            },
        };
        assert_eq!(
            big.resolve("o", &ModelStore::default(), &Materials::default()).unwrap_err().code,
            crate::error::ErrorCode::LimitExceeded
        );
        let tiny = EditOp::Carve {
            shape: ShapeSpec::Sphere {
                center: [0.0; 3],
                radius: 0.001,
            },
        };
        assert_eq!(
            tiny.resolve("o", &ModelStore::default(), &Materials::default())
                .unwrap_err()
                .field
                .as_deref(),
            Some("o.shape.radius")
        );
        // Corners in any order make the same box.
        let s = ShapeSpec::Box {
            min: [2.0, 1.0, 2.0],
            max: [0.0, 0.0, 0.0],
        }
        .to_shape("s")
        .unwrap();
        assert_eq!(
            s,
            Shape::Box {
                min: DVec3::ZERO,
                max: DVec3::new(2.0, 1.0, 2.0)
            }
        );
    }
}
