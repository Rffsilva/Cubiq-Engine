//! Viewport tools: what a click in the world does, and the gizmo drawn for
//! it. Tools only produce session commands (`EditOp`s); they never touch
//! voxels, so an agent over MCP can do everything a tool can.

use glam::DVec3;
use voxel_api::query::RayHit;
use voxel_api::sculpt::{SculptBrush, SculptStroke};
use voxel_api::{EditOp, MaterialRef, ShapeSpec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Click two corners to select a box.
    Select,
    /// Sphere brush.
    Brush,
    /// Terrain brushes along a dragged stroke.
    Sculpt,
    /// Place copies of the prefab picked in the Library.
    Stamp,
    /// Place and change level entities (spawns, triggers, props).
    Entity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushMode {
    Carve,
    Fill,
    Paint,
}

impl BrushMode {
    pub const ALL: [BrushMode; 3] = [BrushMode::Carve, BrushMode::Fill, BrushMode::Paint];
    pub fn label(self) -> &'static str {
        match self {
            BrushMode::Carve => "Carve",
            BrushMode::Fill => "Fill",
            BrushMode::Paint => "Paint",
        }
    }
}

pub struct ToolState {
    pub tool: Tool,
    pub brush_mode: BrushMode,
    pub brush_radius: f64,
    pub material: u16,
    pub replace_from: u16,
    /// What the mouse is over.
    pub hover: Option<RayHit>,
    pub hover_px: Option<(f32, f32)>,
    /// First corner while selecting.
    pub corner: Option<DVec3>,
    /// Selected box, metres.
    pub selection: Option<(DVec3, DVec3)>,
    /// Right mouse held: mouse motion turns the camera.
    pub looking: bool,
    pub sculpt_brush: SculptBrush,
    pub sculpt_radius: f64,
    pub sculpt_strength: f64,
    /// Points of the stroke being dragged.
    pub stroke: Vec<DVec3>,
    pub stamp: StampState,
}

/// What the Stamp tool places.
#[derive(Clone, Debug, Default)]
pub struct StampState {
    /// Prefab name and its size in metres (x, y, z, unturned).
    pub prefab: Option<(String, [f64; 3])>,
    /// Degrees: 0, 90, 180 or 270.
    pub rotation: u16,
    pub mirror: bool,
    pub carve_air: bool,
}

impl StampState {
    /// Where a click on `hit` puts the prefab's bottom centre: on the
    /// surface, snapped to the voxel grid.
    pub fn at(hit: &RayHit, voxel: f64) -> DVec3 {
        (DVec3::from_array(hit.point) / voxel).round() * voxel
    }

    /// The box the prefab will fill when placed at `at`.
    pub fn bounds(&self, at: DVec3) -> Option<(DVec3, DVec3)> {
        let (_, s) = self.prefab.as_ref()?;
        let (sx, sz) = if self.rotation % 180 == 90 { (s[2], s[0]) } else { (s[0], s[2]) };
        let half = DVec3::new(sx * 0.5, 0.0, sz * 0.5);
        Some((at - half, at + half + DVec3::Y * s[1]))
    }

    pub fn op(&self, at: DVec3) -> Option<(EditOp, String)> {
        let (name, _) = self.prefab.as_ref()?;
        Some((
            EditOp::Stamp {
                prefab: name.clone(),
                at: at.to_array(),
                rotation: self.rotation,
                mirror: self.mirror,
                carve_air: self.carve_air,
                anchor: Default::default(),
            },
            format!("stamp {name}"),
        ))
    }

    pub fn turn(&mut self) {
        self.rotation = (self.rotation + 90) % 360;
    }
}

impl Default for ToolState {
    fn default() -> Self {
        Self {
            tool: Tool::Brush,
            brush_mode: BrushMode::Carve,
            brush_radius: 1.0,
            material: voxel_core::materials::id::ROCK,
            replace_from: voxel_core::materials::id::GRASS,
            hover: None,
            hover_px: None,
            corner: None,
            selection: None,
            looking: false,
            sculpt_brush: SculptBrush::Raise,
            sculpt_radius: 2.0,
            sculpt_strength: 0.3,
            stroke: Vec::new(),
            stamp: StampState::default(),
        }
    }
}

/// Where the brush sits for a hit: carving centres a little inside the
/// surface, filling a little outside, painting on it.
pub fn brush_center(mode: BrushMode, hit: &RayHit, r: f64) -> DVec3 {
    let p = DVec3::from_array(hit.point);
    let n = DVec3::from_array(hit.normal);
    match mode {
        BrushMode::Carve => p - n * (r * 0.3),
        BrushMode::Fill => p + n * (r * 0.8),
        BrushMode::Paint => p,
    }
}

impl ToolState {
    /// The op a brush click makes.
    pub fn brush_op(&self, hit: &RayHit) -> (EditOp, String) {
        let c = brush_center(self.brush_mode, hit, self.brush_radius);
        let shape = ShapeSpec::Sphere {
            center: c.to_array(),
            radius: self.brush_radius,
        };
        let m = MaterialRef::Id(self.material);
        let label = format!("{} sphere r={:.2} m", self.brush_mode.label().to_lowercase(), self.brush_radius);
        let op = match self.brush_mode {
            BrushMode::Carve => EditOp::Carve { shape },
            BrushMode::Fill => EditOp::Fill { shape, material: m },
            BrushMode::Paint => EditOp::Paint { shape, material: m },
        };
        (op, label)
    }

    /// Add a point to the stroke being dragged, spaced a third of the
    /// radius apart so long drags stay small.
    pub fn stroke_point(&mut self, p: DVec3) {
        let far = self.stroke.last().is_none_or(|l| (*l - p).length() >= self.sculpt_radius / 3.0);
        if far && self.stroke.len() < 256 {
            self.stroke.push(p);
        }
    }

    /// The op for the finished stroke (one undo step).
    pub fn take_stroke(&mut self) -> Option<(EditOp, String)> {
        if self.stroke.is_empty() {
            return None;
        }
        let path: Vec<[f64; 3]> = self.stroke.drain(..).map(|p| p.to_array()).collect();
        let label = format!(
            "sculpt {:?} r={:.1} m, {} points",
            self.sculpt_brush,
            self.sculpt_radius,
            path.len()
        )
        .to_lowercase();
        Some((
            EditOp::Sculpt(SculptStroke {
                brush: self.sculpt_brush,
                path,
                radius: self.sculpt_radius,
                strength: self.sculpt_strength,
                target_height: None,
                material: None,
            }),
            label,
        ))
    }

    /// Select: first click sets a corner, second click closes the box.
    /// Corners snap to the voxel the mouse is on, so the box covers it.
    pub fn select_click(&mut self, hit: &RayHit, voxel: f64) {
        let v = DVec3::from_array(hit.voxel_center);
        match self.corner.take() {
            None => {
                self.corner = Some(v);
                self.selection = Some((v - voxel * 0.5, v + voxel * 0.5));
            }
            Some(a) => {
                let lo = a.min(v) - voxel * 0.5;
                let hi = a.max(v) + voxel * 0.5;
                self.selection = Some((lo, hi));
            }
        }
    }

    pub fn selection_op(&self, kind: SelectionOp) -> Option<(EditOp, String)> {
        let (lo, hi) = self.selection?;
        let shape = ShapeSpec::Box {
            min: lo.to_array(),
            max: hi.to_array(),
        };
        let m = MaterialRef::Id(self.material);
        let d = hi - lo;
        let size = format!("{:.2} x {:.2} x {:.2} m", d.x, d.y, d.z);
        Some(match kind {
            SelectionOp::Fill => (EditOp::Fill { shape, material: m }, format!("fill box {size}")),
            SelectionOp::Carve => (EditOp::Carve { shape }, format!("carve box {size}")),
            SelectionOp::Paint => (EditOp::Paint { shape, material: m }, format!("paint box {size}")),
            SelectionOp::Replace => (
                EditOp::Replace {
                    shape,
                    from: MaterialRef::Id(self.replace_from),
                    to: m,
                },
                format!("replace in box {size}"),
            ),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionOp {
    Fill,
    Carve,
    Paint,
    Replace,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(p: [f64; 3], n: [f64; 3]) -> RayHit {
        RayHit {
            point: p,
            normal: n,
            distance: 1.0,
            material: 3,
            material_name: "rock".into(),
            voxel_center: p,
        }
    }

    #[test]
    fn selection_box_spans_both_corners() {
        let mut t = ToolState::default();
        t.select_click(&hit([1.0, 2.0, 3.0], [0.0, 1.0, 0.0]), 0.0625);
        t.select_click(&hit([-1.0, 0.0, 5.0], [0.0, 1.0, 0.0]), 0.0625);
        let (lo, hi) = t.selection.unwrap();
        assert!((lo - DVec3::new(-1.03125, -0.03125, 2.96875)).length() < 1e-9);
        assert!((hi - DVec3::new(1.03125, 2.03125, 5.03125)).length() < 1e-9);
        let (op, _) = t.selection_op(SelectionOp::Carve).unwrap();
        assert!(matches!(
            op,
            EditOp::Carve {
                shape: ShapeSpec::Box { .. }
            }
        ));
    }

    #[test]
    fn fill_brush_sits_outside_the_surface() {
        let t = ToolState {
            brush_mode: BrushMode::Fill,
            ..Default::default()
        };
        let (op, _) = t.brush_op(&hit([0.0, 10.0, 0.0], [0.0, 1.0, 0.0]));
        let EditOp::Fill {
            shape: ShapeSpec::Sphere { center, .. },
            ..
        } = op
        else {
            panic!()
        };
        assert!(center[1] > 10.0);
    }
}
