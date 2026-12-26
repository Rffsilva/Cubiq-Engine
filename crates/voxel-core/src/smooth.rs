//! Smooth, jointed meshes as data: what the renderer draws for people,
//! clothes and hair, without anything of a GPU.

use bytemuck::{Pod, Zeroable};
use glam::{DAffine3, Mat4, Vec3};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SmoothVertex {
    pub at: [f32; 3],
    pub normal: [f32; 3],
    /// Along the texture's u (hair: along the strand); w is the side of v.
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
    pub joint: [u8; 4],
    /// Shares of 255.
    pub weight: [u8; 4],
    /// Multiplies the colour; the last is how open the place is to light.
    pub tint: [u8; 4],
}

/// How light meets a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Surface {
    /// Metal, wood, leather, lacquer.
    Plain = 0,
    Skin = 1,
    Hair = 2,
    Cloth = 3,
    Eye = 4,
}

/// What a part of a mesh is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmoothLook {
    pub surface: Surface,
    /// Linear colour, multiplies the picture.
    pub colour: [f32; 3],
    pub rough: f32,
    pub metal: f32,
    /// Light of its own, as a material's: 1 is a lamp.
    pub glow: f32,
    /// Picture ids given to the renderer.
    pub picture: Option<u64>,
    /// Fine relief: x and y of the normal in red and green, dents in blue.
    pub relief: Option<u64>,
    /// How often the relief repeats across the texture, and how strong it is.
    pub relief_repeat: f32,
    pub relief_depth: f32,
    /// See-through edges come from the picture's alpha.
    pub cut: bool,
    /// Glass, above 0: one sees through it as far as the picture's alpha,
    /// times this, says.
    pub glass: f32,
    pub two_sided: bool,
}

impl Default for SmoothLook {
    fn default() -> Self {
        Self {
            surface: Surface::Plain,
            colour: [0.8; 3],
            rough: 0.6,
            metal: 0.0,
            glow: 0.0,
            picture: None,
            relief: None,
            relief_repeat: 1.0,
            relief_depth: 1.0,
            cut: false,
            glass: 0.0,
            two_sided: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SmoothPart {
    pub look: SmoothLook,
    /// Triangles, finest first; an empty one draws nothing.
    pub levels: [Vec<[u32; 3]>; 4],
}

#[derive(Clone, Debug, Default)]
pub struct SmoothMesh {
    pub vertices: Vec<SmoothVertex>,
    pub parts: Vec<SmoothPart>,
}

/// A round-ended rod in the figure's own space after posing, metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rod {
    pub a: Vec3,
    pub b: Vec3,
    pub r: f32,
}

/// One figure to draw: meshes that share a place and a pose.
#[derive(Clone, Debug, PartialEq)]
pub struct SmoothFigure {
    pub meshes: Vec<u64>,
    /// From the figure's space to the world, metres.
    pub place: DAffine3,
    /// One matrix a joint, in the figure's space.
    pub joints: Vec<Mat4>,
    pub rods: Vec<Rod>,
    /// A ball round it in its own space: the middle and the radius.
    pub ball: (Vec3, f32),
}
