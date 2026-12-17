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
use voxel_gen::{Edit, EditMode, Shape};

use crate::error::{ApiError, ApiResult};
use crate::limits::*;
use crate::materials::{MaterialRef, resolve};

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
}

/// An op as stored in the journal: shape plus numeric materials.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum StoredOp {
    Carve { shape: ShapeSpec },
    Fill { shape: ShapeSpec, material: u16 },
    Paint { shape: ShapeSpec, material: u16 },
    Replace { shape: ShapeSpec, from: u16, to: u16 },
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

fn size(field: &str, v: f64) -> ApiResult<f64> {
    if !v.is_finite() || v < MIN_SHAPE_SIZE {
        return Err(
            ApiError::invalid(field, format!("must be at least {MIN_SHAPE_SIZE} m (half a voxel), got {v}"))
                .with_hint(format!("voxels are {VOXEL} m; features smaller than one voxel cannot show")),
        );
    }
    Ok(v)
}

impl ShapeSpec {
    /// Check and convert. `field` is the argument path for errors.
    pub fn to_shape(&self, field: &str) -> ApiResult<Shape> {
        let f = |s: &str| format!("{field}.{s}");
        let shape = match *self {
            ShapeSpec::Sphere { center, radius } => Shape::Sphere {
                center: finite3(&f("center"), center)?,
                radius: size(&f("radius"), radius)?,
            },
            ShapeSpec::Box { min, max } => {
                let (a, b) = (finite3(&f("min"), min)?, finite3(&f("max"), max)?);
                let (lo, hi) = (a.min(b), a.max(b));
                if (hi - lo).min_element() < VOXEL * 0.5 {
                    return Err(ApiError::invalid(field, "box is thinner than half a voxel on some axis")
                        .with_hint(format!("make every side at least {} m", VOXEL)));
                }
                Shape::Box { min: lo, max: hi }
            }
            ShapeSpec::Cylinder { base, height, radius } => Shape::Cylinder {
                base: finite3(&f("base"), base)?,
                height: size(&f("height"), height)?,
                radius: size(&f("radius"), radius)?,
            },
            ShapeSpec::Capsule { a, b, radius } => Shape::Capsule {
                a: finite3(&f("a"), a)?,
                b: finite3(&f("b"), b)?,
                radius: size(&f("radius"), radius)?,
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
    pub fn resolve(&self, field: &str) -> ApiResult<StoredOp> {
        let sf = format!("{field}.shape");
        Ok(match self {
            EditOp::Carve { shape } => {
                shape.to_shape(&sf)?;
                StoredOp::Carve { shape: shape.clone() }
            }
            EditOp::Fill { shape, material } => {
                shape.to_shape(&sf)?;
                StoredOp::Fill {
                    shape: shape.clone(),
                    material: resolve(&format!("{field}.material"), material)?,
                }
            }
            EditOp::Paint { shape, material } => {
                shape.to_shape(&sf)?;
                StoredOp::Paint {
                    shape: shape.clone(),
                    material: resolve(&format!("{field}.material"), material)?,
                }
            }
            EditOp::Replace { shape, from, to } => {
                shape.to_shape(&sf)?;
                StoredOp::Replace {
                    shape: shape.clone(),
                    from: resolve(&format!("{field}.from"), from)?,
                    to: resolve(&format!("{field}.to"), to)?,
                }
            }
        })
    }
}

impl StoredOp {
    pub fn shape(&self) -> &ShapeSpec {
        match self {
            StoredOp::Carve { shape } | StoredOp::Fill { shape, .. } | StoredOp::Paint { shape, .. } | StoredOp::Replace { shape, .. } => {
                shape
            }
        }
    }

    /// The engine edit. Stored ops were validated when written; a damaged
    /// journal line that no longer converts is reported as corrupt.
    pub fn to_edit(&self) -> ApiResult<Edit> {
        let shape = self
            .shape()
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
        })
    }
}

/// One line of a world's journal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
    /// A named point to return to.
    Checkpoint { name: String },
    /// Turn off every edit entry after `to`, by any author. Not redoable.
    Revert { to: u64 },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shapes() {
        let op: EditOp =
            serde_json::from_str(r#"{"op":"fill","shape":{"kind":"box","min":[0,0,0],"max":[2,1,2]},"material":"rock"}"#).unwrap();
        let s = op.resolve("ops[0]").unwrap();
        assert!(matches!(s, StoredOp::Fill { material: 3, .. }));
        let e = s.to_edit().unwrap();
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
        assert_eq!(bad.resolve("ops[2]").unwrap_err().field.as_deref(), Some("ops[2].shape.center[1]"));
        let big = EditOp::Carve {
            shape: ShapeSpec::Box {
                min: [0.0; 3],
                max: [600.0, 1.0, 1.0],
            },
        };
        assert_eq!(big.resolve("o").unwrap_err().code, crate::error::ErrorCode::LimitExceeded);
        let tiny = EditOp::Carve {
            shape: ShapeSpec::Sphere {
                center: [0.0; 3],
                radius: 0.001,
            },
        };
        assert_eq!(tiny.resolve("o").unwrap_err().field.as_deref(), Some("o.shape.radius"));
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
