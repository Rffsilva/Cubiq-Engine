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
///
/// How each looks is in voxel-render's `shaders/flare_shapes.wgsl`; the
/// contact sheets of its `flare_sheet` example show them. `width`, `points`
/// and `cells` of 0 mean "as usual" and are given below where a shape uses
/// them. Shapes not named as ribbons are drawn for a square quad unless
/// their `aspect` says otherwise.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub enum Shape {
    /// A soft ball of light, brightest in the middle. Never has an edge;
    /// `rough` makes it flicker, `eaten` shrinks it to nothing.
    Glow = 0,
    /// A hard-edged disc with bands of colour: core, body, edge.
    Disc = 1,
    /// A ring; `width` is its thickness as a share of its radius (usual
    /// 0.3). A clean outer rim with the core's colour, brush marks inside;
    /// it swells to one side. Seen on the ground or facing the eye.
    Ring = 2,
    /// An impact star with uneven `points` (usual 13); `width` is how fat its
    /// spikes are (usual 0.28). `eaten` hollows it from the middle until
    /// only slivers of the spikes fly on.
    Star = 3,
    /// A tongue of flame, root at v 0, tip at v 1, licking upward with
    /// `time`. Set `aspect` to height over breadth (1.5 looks best); `rough`
    /// makes it wilder; `eaten` tears it into flying scraps.
    Flame = 4,
    /// A drawn puff of smoke: round lobes, lit from above in flat bands
    /// (core lit, body half lit, edge in shade) however the quad is turned.
    /// `outline` also draws thinner lines between the lobes. Its lobes
    /// shrink away one by one as it is `eaten`.
    Smoke = 5,
    /// A spark: a line, thick at u 1 (its head), a point at u 0 (its tail).
    /// `eaten` shortens it from the tail.
    Streak = 6,
    /// A sword's crescent, a ribbon: sharp bright leading rim at v 1,
    /// breaking into strands towards u 0. The drawing itself tapers to a
    /// point at both ends, so the ribbon can keep its full breadth. `width`:
    /// the share of the breadth it fills (usual 1). The rim goes last.
    Slash = 7,
    /// A smooth ribbon that thins and fades towards u 0; cut straight at u 1,
    /// where the thing that draws it is.
    Trail = 8,
    /// A beam, a ribbon: core, body, edge across v; energy runs along u.
    /// Both ends are round. `width`: the core's share of it (usual 0.5);
    /// `rough`: how much its rim ripples.
    Beam = 9,
    /// Lightning, a ribbon: thin hard core and a glow around it, both ends
    /// points. `rough` is how far it zigzags inside the ribbon (0: down the
    /// middle, for ribbons that are bent themselves), `points` how many
    /// forks leave it (0 to 5), `width` its core's half thickness as a share
    /// of the ribbon's (usual 0.1). Drawn anew 12 times a second of `time`.
    Bolt = 10,
    /// A flat splinter of rock or glass (a kite with one lit side), tips at
    /// v 0 and 1; `width` its breadth (usual 0.6). `eaten` shrinks it.
    Shard = 11,
    /// A ball of energy: core, turning swirls, bright rim, a halo in the
    /// edge's colour; the ball fills about 0.77 of the quad, `rough` makes its
    /// rim lick outward.
    Orb = 12,
    /// Cracks spreading from the middle (on the ground, on a wall): the edge
    /// is their dark wall, the core what glows inside. `points` main cracks
    /// (usual 7), `width` their thickness (usual 0.055). Shows over bumps up
    /// to 0.12 m high.
    Crack = 13,
    /// Lines rushing in from the rim to an empty middle; `width` is the
    /// size of the empty middle (usual 0.35), `points` how many (usual 46).
    Lines = 14,
    /// A long thin gleam with a shorter one across it; `width` its thickness
    /// (usual 0.14). With an `aspect` of 1.5 and up the short one spans the
    /// quad's breadth.
    Gleam = 15,
    /// Water torn apart, root at v 0: webs of foam breaking into drops.
    /// `cells` how fine. Lifelike in either look.
    Spray = 16,
    /// A soap bubble. Lifelike in either look.
    Bubble = 17,
    /// A sheet of falling water (`soft` 0) up to hanging light (`soft` 1),
    /// foot at v 0. `cells` strands, `rough` how torn. Lifelike in either look.
    Curtain = 18,
    /// Dark plates over a glow: lava, coals. `cells` plates across, `width`
    /// how wide the seams, `rough` how much is still molten. Lifelike in either look.
    Crust = 19,
    /// Still water with rings on it: `cells` rings, `rough` how choppy;
    /// `twist` arms turn the rings into a whirlpool. Lifelike in either look.
    Pool = 20,
}

/// `Quad::flags`: drawn over everything, whatever stands in front.
pub const ON_TOP: u32 = 1;

/// `Quad::flags`: as a camera sees it instead of drawn: soft edges, no flat
/// bands, no outline (`shaders/flare_real.wgsl`). `Slash`, `Trail`, `Crack`
/// and `Lines` stay drawings.
pub const REAL: u32 = 2;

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
    /// Width of the dark drawn outline, a share of the shape (0 none; 0.03
    /// to 0.05 looks drawn). Its colour is the edge's, nearly black. `Bolt`,
    /// `Glow` and `Gleam` have none.
    pub outline: f32,
    /// 0 crisp edges, 1 all glow.
    pub soft: f32,
    /// 0 covers like paint, 1 adds like light.
    pub add: f32,
    /// Bends the picture behind it, metres of push (0 none): outward from
    /// the middle, a ring along itself, and wavering like hot air behind
    /// `Flame`, `Smoke`, `Trail` and `Beam`. Works without any colour too.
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

/// A picture painted in the world's place, behind the bodies the effect is
/// about ([`Frame::stay`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Painting {
    /// Which one: [`crate::Paint`] as a number.
    pub kind: u32,
    /// It covers everything: whoever draws the picture leaves the world and
    /// all other bodies out, or they would cut into those that stay.
    pub full: bool,
    /// Linear colours: its brightest lines, its ground, its dark lines.
    pub core: [f32; 3],
    pub body: [f32; 3],
    pub edge: [f32; 3],
    /// How far it has opened from `centre`, 0 to 1; how much of it noise has
    /// eaten, 0 to 1; how solid it is, 0 to 1.
    pub reach: f32,
    pub eaten: f32,
    pub fade: f32,
    /// In the picture, 0,0 top left to 1,1 bottom right.
    pub centre: [f32; 2],
    /// The way things move in the picture, unit: right and up.
    pub way: [f32; 2],
    /// Seconds times its flow.
    pub time: f32,
    pub seed: f32,
    /// How many lines (0: as usual), and how wild.
    pub points: f32,
    pub rough: f32,
    /// The calm middle, share of the picture's height.
    pub hole: f32,
}

/// What happens to the whole picture. The default does nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// Linear colour laid over the picture, and how much.
    pub flash: [f32; 4],
    /// An impact frame: the picture in two flat tones, effects included,
    /// with an ink line round solid effects. 0 off, 1 full.
    pub impact: f32,
    /// Its dark and its light, linear.
    pub ink: [f32; 3],
    pub paper: [f32; 3],
    /// Brightness (as seen, 0 to 1) where paper begins; below 0: the middle
    /// brightness of the picture itself.
    pub cut: f32,
    /// The tone all of [`Frame::bodies`] get in it, linear, and whether
    /// they do (1).
    pub bodies: [f32; 4],
    /// Effects keep their colours in it, 0 or 1.
    pub keep: f32,
    /// Everything but effects loses its colour and darkens, 0 to 1.
    pub dim: f32,
    /// Bodies stay as they are while it does, 0 or 1.
    pub spare: f32,
    /// Smear away from `centre`, share of the picture's height.
    pub blur: f32,
    /// What stands in the world's place.
    pub backdrop: Option<Painting>,
    /// Red and blue pulled apart, share of the picture's height; effects
    /// too.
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
            bodies: [0.0; 4],
            keep: 0.0,
            dim: 0.0,
            spare: 0.0,
            backdrop: None,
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
        self.backdrop.is_none()
            && self.flash[3] <= 0.0
            && self.impact <= 0.0
            && self.dim <= 0.0
            && self.blur <= 0.0
            && self.split <= 0.0
            && self.lines[3] <= 0.0
    }
}

/// A stick of a body: surfaces near it belong to the body.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Stick {
    /// Metres from the eye, and how far around the stick counts.
    pub from: [f32; 4],
    /// Metres from the eye, and the height (from the eye) under which is
    /// the ground it stands on.
    pub to: [f32; 4],
}

impl Stick {
    /// `limbs` seen from `eye`.
    pub fn all(limbs: &[Limb], eye: DVec3) -> Vec<Self> {
        let low = |l: &Limb| l.ends[0].y.min(l.ends[1].y) - l.radius as f64;
        limbs
            .iter()
            .map(|l| {
                let body = limbs.iter().filter(|o| (o.ends[0] - l.ends[0]).with_y(0.0).length() < 1.5);
                let floor = body.map(low).fold(f64::MAX, f64::min) - eye.y;
                let [a, b] = l.ends.map(|e| (e - eye).as_vec3());
                Self {
                    // Clothes and hair stand off the limbs.
                    from: a.extend(l.radius * 1.5 + 0.06).into(),
                    to: b.extend(floor as f32 + 0.05).into(),
                }
            })
            .collect()
    }
}

/// Everything running effects show at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub quads: Vec<Quad>,
    pub lamps: Vec<Lamp>,
    pub screen: Screen,
    /// Bodies the screen treats apart ([`Screen::bodies`], [`Screen::spare`]).
    pub bodies: Vec<Stick>,
    /// Bodies a [`Painting`] that does not cover everything goes behind.
    pub stay: Vec<Stick>,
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
    /// Where it looks, unit: a face, a hand's fingers, a blade's point.
    pub front: Vec3,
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
            front: Vec3::Y,
            line: None,
            height: 0.0,
            breadth: 0.0,
        }
    }
}

/// Knows where things are, now and a moment ago (trails look back up to
/// [`LOOK_BACK`] seconds). Names: `here` (where the effect was started),
/// `body` (the entity it follows: its feet), `target`, a body part or held
/// thing (`hand_r`, `sword`), one of the target (`target.head`).
///
/// `ground` is the height things land on, where a stage knows it. `ahead`:
/// a place whose `dir` is the way the game said the effect goes, else the
/// way the body faces.
pub trait Stage {
    fn spot(&self, name: &str, t: f64) -> Option<Spot>;

    /// The limbs of the body `name` stands for (`body`, `target`), for
    /// figures drawn from energy and flames that hug it.
    fn limbs(&self, _name: &str, _t: f64) -> Vec<Limb> {
        Vec::new()
    }

    /// Bodies a backdrop goes behind: those the effect is about.
    fn stay(&self, t: f64) -> Vec<Limb> {
        self.bodies(t)
    }

    /// Every body near, with what it holds, for impact frames that keep
    /// their shapes apart.
    fn bodies(&self, t: f64) -> Vec<Limb> {
        let mut out = self.limbs("body", t);
        out.extend(self.limbs("target", t));
        out
    }
}

/// A rounded stick: one limb, the trunk, the head.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limb {
    pub ends: [DVec3; 2],
    /// Metres.
    pub radius: f32,
}

/// How far back a trail may ask, seconds.
pub const LOOK_BACK: f64 = 1.0;
