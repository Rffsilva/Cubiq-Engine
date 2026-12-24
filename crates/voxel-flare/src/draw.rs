//! What an effect turns into at one moment: flat shapes in the world
//! ([`Quad`]), lamps, and what happens to the whole picture ([`Screen`]).
//! A renderer needs nothing else to draw any effect.

use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Vec3};
use serde::Serialize;

/// Most shapes one picture draws, over all effects.
pub const MAX_QUADS: usize = 6000;

/// The drawing inside a quad. `u` runs left to right (or along a ribbon,
/// from its oldest end to its newest), `v` bottom to top (or across).
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Shape {
    /// A soft ball of light, brightest in the middle.
    Glow = 0,
    /// A hard-edged disc with bands of colour: core, body, edge.
    Disc = 1,
    /// A ring; `width` is its thickness as a share of its radius.
    Ring = 2,
    /// An impact star with uneven `points`; `width` is how fat its spikes are.
    Star = 3,
    /// A tongue of flame, root at v 0, tip at v 1, licking upward with `time`.
    Flame = 4,
    /// A drawn puff of smoke: round lobes, lit from above in flat bands.
    Smoke = 5,
    /// A spark: a line, thick at u 1 (its head), a point at u 0 (its tail).
    Streak = 6,
    /// A sword's crescent, a ribbon: sharp bright leading rim at v 1,
    /// breaking into strands towards u 0.
    Slash = 7,
    /// A smooth ribbon that thins and fades towards u 0.
    Trail = 8,
    /// A beam, a ribbon: core, body, edge across v; energy runs along u.
    Beam = 9,
    /// Lightning, a ribbon: thin hard core and a glow around it.
    Bolt = 10,
    /// A flat splinter of rock or glass (a kite with one lit side).
    Shard = 11,
    /// A ball of energy: core, turning swirls, bright rim.
    Orb = 12,
    /// Cracks spreading from the middle (on the ground, on a wall).
    Crack = 13,
    /// Lines rushing in from the rim to an empty middle; `width` is the
    /// size of the empty middle.
    Lines = 14,
    /// A long thin gleam with a shorter one across it.
    Gleam = 15,
}

/// `Quad::flags`: drawn over everything, whatever stands in front.
pub const ON_TOP: u32 = 1;

/// One shape. Corners are bottom left, bottom right, top right, top left;
/// ribbons are chains of quads that share corners.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Quad {
    /// Metres from the eye along the world's axes; the fourth number is how
    /// visible the shape is at that corner, 0 to 1.
    pub corner: [[f32; 4]; 4],
    /// Place in the drawing, 0 to 1 over the whole shape.
    pub uv: [[f32; 2]; 4],
    /// Colours as linear light (1 is as bright as the screen goes) and
    /// opacity: the middle, the main colour, the rim.
    pub core: [f32; 4],
    pub body: [f32; 4],
    pub edge: [f32; 4],
    /// How much of the shape noise has eaten, 0 whole to 1 gone. Eaten edges
    /// stay sharp: this is how drawn effects vanish.
    pub eaten: f32,
    /// How far noise pushes the outline in and out, 0 to 1.
    pub rough: f32,
    /// Noise features across the shape.
    pub cells: f32,
    /// Seconds, for whatever moves inside the shape.
    pub time: f32,
    /// See [`Shape`].
    pub width: f32,
    pub points: f32,
    /// Turns the drawing bends round its middle.
    pub twist: f32,
    /// Width of the dark drawn outline, a share of the shape (0 none).
    pub outline: f32,
    /// 0 crisp edges, 1 all glow.
    pub soft: f32,
    /// 0 covers like paint, 1 adds like light.
    pub add: f32,
    /// Bends the picture behind it, metres of push (0 none).
    pub warp: f32,
    /// Length over breadth, so that noise and outlines are not stretched.
    pub aspect: f32,
    pub shape: u32,
    pub flags: u32,
    /// Any number: another roll of the dice.
    pub seed: f32,
    /// Distance from the eye to the middle, metres (sorting).
    pub depth: f32,
}

/// A lamp an effect lights the world with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub pos: DVec3,
    pub radius: f32,
    /// Linear colour.
    pub color: [f32; 3],
    pub strength: f32,
}

/// What happens to the whole picture. The default does nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// Linear colour laid over the picture, and how much.
    pub flash: [f32; 4],
    /// An impact frame: the picture in two flat tones. 0 off, 1 full.
    pub impact: f32,
    /// Its dark and its light, linear.
    pub ink: [f32; 3],
    pub paper: [f32; 3],
    /// Brightness (as seen, 0 to 1) where paper begins.
    pub cut: f32,
    /// Everything but effects loses its colour and darkens, 0 to 1.
    pub dim: f32,
    /// Smear away from `centre`, share of the picture's height.
    pub blur: f32,
    /// Red and blue pulled apart, share of the picture's height.
    pub split: f32,
    /// Manga focus lines round `centre`: linear colour and strength.
    pub lines: [f32; 4],
    /// Their empty middle, share of the picture's height.
    pub hole: f32,
    /// A new number draws them anew.
    pub lines_seed: f32,
    /// In the picture: 0,0 top left to 1,1 bottom right.
    pub centre: [f32; 2],
    /// Move the camera: right and up, share of the picture's height, and
    /// roll in radians.
    pub shake: [f32; 3],
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            flash: [0.0; 4],
            impact: 0.0,
            ink: [0.0; 3],
            paper: [1.0; 3],
            cut: 0.45,
            dim: 0.0,
            blur: 0.0,
            split: 0.0,
            lines: [0.0; 4],
            hole: 0.35,
            lines_seed: 0.0,
            centre: [0.5; 2],
            shake: [0.0; 3],
        }
    }
}

impl Screen {
    /// Whether the picture stays as it is (a shake moves the camera, not
    /// the finished picture).
    pub fn plain(&self) -> bool {
        self.flash[3] <= 0.0 && self.impact <= 0.0 && self.dim <= 0.0 && self.blur <= 0.0 && self.split <= 0.0 && self.lines[3] <= 0.0
    }
}

/// Everything running effects show at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub quads: Vec<Quad>,
    pub lamps: Vec<Lamp>,
    pub screen: Screen,
}

impl Frame {
    pub fn is_plain(&self) -> bool {
        self.quads.is_empty() && self.screen.plain()
    }

    /// Farthest first, and no more than [`MAX_QUADS`] (the nearest stay).
    pub fn finish(&mut self) {
        self.quads.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        let over = self.quads.len().saturating_sub(MAX_QUADS);
        self.quads.drain(..over);
    }
}

/// The eye that looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub eye: DVec3,
    /// Unit vectors.
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    /// Horizontal field of view, radians.
    pub hfov: f32,
    /// Picture width over height.
    pub aspect: f32,
}

impl View {
    /// Where a place shows in the picture (0,0 top left), if it is ahead.
    pub fn project(&self, p: DVec3) -> Option<[f32; 2]> {
        let d = (p - self.eye).as_vec3();
        let z = d.dot(self.forward);
        if z < 0.05 {
            return None;
        }
        let half = (self.hfov * 0.5).tan();
        let x = d.dot(self.right) / (z * half);
        let y = d.dot(self.up) / (z * half / self.aspect);
        Some([x * 0.5 + 0.5, 0.5 - y * 0.5])
    }
}

/// A place effects hang on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub pos: DVec3,
    /// The way it faces or travels, unit.
    pub dir: Vec3,
    /// Its up, unit.
    pub up: Vec3,
    /// The two ends of a blade, a hand, a foot: root and tip.
    pub line: Option<[DVec3; 2]>,
    /// Size of the body it belongs to, metres (0 unknown).
    pub height: f32,
    pub breadth: f32,
}

impl Spot {
    pub fn at(pos: DVec3) -> Self {
        Self {
            pos,
            dir: Vec3::Y,
            up: Vec3::Y,
            line: None,
            height: 0.0,
            breadth: 0.0,
        }
    }
}

/// Knows where things are, now and a moment ago (trails look back up to
/// [`LOOK_BACK`] seconds). Names: `here` (where the effect was started),
/// `body` (the entity it follows: its feet), `target`, a body part or held
/// thing (`hand_r`, `sword`).
pub trait Stage {
    fn spot(&self, name: &str, t: f64) -> Option<Spot>;
}

/// How far back a trail may ask, seconds.
pub const LOOK_BACK: f64 = 1.0;
