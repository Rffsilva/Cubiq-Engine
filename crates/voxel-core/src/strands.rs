//! Grass, leaves and fur: thin strands that grow on the open faces of a
//! material's voxels. They are drawn only: collision, edits and rays do
//! not see them.

use bytemuck::{Pod, Zeroable};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum StrandKind {
    /// Blades standing on top faces.
    Grass = 1,
    /// Small leaves turned every way, on all open faces.
    Leaves = 2,
    /// Hair lying down the surface, on all open faces.
    Fur = 3,
}

/// One material's strands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strands {
    pub kind: StrandKind,
    /// Metres.
    pub length: f32,
    /// Metres.
    pub width: f32,
    /// Strands per square metre of open face, up close.
    pub density: f32,
    /// 0 (stiff) to 1 (limp).
    pub bend: f32,
    /// Linear colour at the tips; none = a little lighter than the voxel.
    pub tip: Option<[f32; 3]>,
}

impl Strands {
    /// The longest one strand can be drawn (strands_draw.wgsl): lengths vary
    /// by a third, and far leaves are up to twice as big.
    pub fn reach(&self) -> f32 {
        self.length * if self.kind == StrandKind::Leaves { 2.7 } else { 1.35 }
    }

    /// Sensible sizes for a kind.
    pub const fn of(kind: StrandKind) -> Self {
        let (length, width, density, bend) = match kind {
            StrandKind::Grass => (0.16, 0.008, 1400.0, 0.5),
            StrandKind::Leaves => (0.10, 0.05, 420.0, 0.4),
            StrandKind::Fur => (0.05, 0.003, 14_000.0, 0.6),
        };
        Self {
            kind,
            length,
            width,
            density,
            bend,
            tip: None,
        }
    }
}

/// `StrandMat` in voxel-render's strands.wgsl; kind 0 = no strands.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct StrandsGpu {
    pub kind: u32,
    pub length: f32,
    pub width: f32,
    pub density: f32,
    pub tip: [f32; 3],
    pub bend: f32,
}

impl StrandsGpu {
    /// `albedo`: the material's linear colour.
    pub fn new(s: Option<&Strands>, albedo: [f32; 3]) -> Self {
        let Some(s) = s else { return Self::default() };
        let warm = match s.kind {
            StrandKind::Grass => [1.35, 1.25, 0.9],
            StrandKind::Leaves => [1.3, 1.25, 1.0],
            StrandKind::Fur => [1.35, 1.3, 1.25],
        };
        Self {
            kind: s.kind as u32,
            length: s.length,
            width: s.width,
            density: s.density,
            tip: s.tip.unwrap_or_else(|| std::array::from_fn(|i| (albedo[i] * warm[i]).min(1.0))),
            bend: s.bend,
        }
    }
}

/// Strands of the built-in materials (a project may change them).
pub fn builtin(material: u16) -> Option<Strands> {
    use crate::materials::id;
    match material {
        id::GRASS => Some(Strands::of(StrandKind::Grass)),
        id::UNDERGROWTH => Some(Strands {
            length: 0.26,
            width: 0.014,
            density: 700.0,
            ..Strands::of(StrandKind::Grass)
        }),
        id::LEAVES | id::LEAVES_DARK => Some(Strands::of(StrandKind::Leaves)),
        _ => None,
    }
}
