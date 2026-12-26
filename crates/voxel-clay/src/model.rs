//! A model after its text has been worked out: parts, shapes in place,
//! colours and the style.

use std::sync::Arc;

use glam::{Affine3A, Mat3A, Vec3};

use crate::body::Body;
use crate::camo::Camo;
use crate::dress::Dress;
use crate::shape::Shape;
use crate::style::Style;

#[derive(Clone, Debug)]
pub struct Model {
    pub name: String,
    pub about: String,
    pub parts: Vec<Part>,
    pub items: Vec<Item>,
    pub colours: Vec<Colour>,
    pub style: Style,
    /// What it should have: ("wing", 6).
    pub meant: Vec<(String, usize)>,
    /// What real thing it should measure like: "office chair".
    pub kind: Option<String>,
    /// Turns of joints for looking at it, away from its rest.
    pub poses: Vec<(usize, Affine3A)>,
    pub notes: Vec<String>,
    /// A real person's body, when the text starts from one.
    pub body: Option<Body>,
    /// Skin, hair and clothes of that person, when the text names any.
    pub dress: Option<Dress>,
    /// People who stand still in it, each a model of their own.
    pub figures: Vec<Figure>,
    /// Meant to be shown smooth, as one bending skin, not as voxels.
    pub smooth: bool,
    /// The text says itself how to show it; otherwise the game does.
    pub told: bool,
    /// People in voxels drawn in plain boxes, or as real bodies cut into cubes;
    /// None when the text does not say.
    pub blocky: Option<bool>,
    /// `output smooth size=1024 faces=12000`: dots along its picture and
    /// faces of its finest copy, when the text chooses them.
    pub smooth_size: Option<usize>,
    pub smooth_faces: Option<usize>,
    /// `output voxels clean=0.5 colours=12`: how much voxels are tidied, 0
    /// to 1, and how many colours there are at most.
    pub clean: f32,
    pub tones: Option<usize>,
    /// Rust, dirt and wear laid over all of it, in the order of the text.
    pub weather: Vec<crate::weather::Weather>,
}

/// A person in a model of something else, or beside another person.
#[derive(Clone, Debug)]
pub struct Figure {
    /// The part they stand on: its frame is where they are.
    pub part: usize,
    pub model: Model,
}

impl Figure {
    /// The person in their own pose, where they stand in the model `m`.
    pub fn stand(&self, m: &Model) -> Model {
        let to = m.parts[self.part].frame;
        let mut f = self.model.posed();
        for i in &mut f.items {
            i.place(to * i.frame);
        }
        for p in &mut f.parts {
            p.frame = to * p.frame;
        }
        // Wear that names the figure lies on it too.
        let named = |w: &&crate::weather::Weather| w.on.iter().any(|o| matches!(o, Only::Parts(p) if p.contains(&self.part)));
        f.weather.extend(m.weather.iter().filter(named).map(|w| crate::weather::Weather {
            on: vec![],
            off: w.off.iter().filter(|o| matches!(o, Only::Colour(_))).cloned().collect(),
            ..w.clone()
        }));
        f
    }
}

impl Model {
    pub fn empty() -> Model {
        Model {
            name: "model".into(),
            about: String::new(),
            parts: vec![],
            items: vec![],
            colours: vec![],
            style: Style::default(),
            meant: vec![],
            kind: None,
            poses: vec![],
            notes: vec![],
            body: None,
            dress: None,
            figures: vec![],
            smooth: false,
            told: false,
            blocky: None,
            smooth_size: None,
            smooth_faces: None,
            clean: 1.0,
            tones: None,
            weather: vec![],
        }
    }

    /// The model with the shapes of its figures as its own, for measures.
    pub fn flat(&self) -> Model {
        let mut m = self.clone();
        for (k, f) in self.figures.iter().enumerate() {
            let s = f.stand(self);
            let n = m.colours.len();
            // People do not rust with the things around them, but what they
            // wear may have wear of its own.
            for w in &mut m.weather {
                w.off.push(Only::Parts(vec![f.part]));
            }
            let there = |o: &Only| match o {
                Only::Colour(c) => Only::Colour(c + n),
                o => o.clone(),
            };
            m.weather.extend(s.weather.iter().map(|w| crate::weather::Weather {
                on: if w.on.is_empty() {
                    vec![Only::Parts(vec![f.part])]
                } else {
                    w.on.iter().map(there).collect()
                },
                off: w.off.iter().map(there).collect(),
                ..w.clone()
            }));
            m.colours.extend(s.colours);
            m.items.extend(s.items.into_iter().map(|i| Item {
                part: f.part,
                colour: i.colour + n,
                only: match i.only {
                    Some(Only::Colour(c)) => Some(Only::Colour(c + n)),
                    _ => None,
                },
                // Pieces cut and paint only what is their own.
                within: std::iter::once(u32::MAX - k as u32).chain(i.within).collect(),
                ..i
            }));
        }
        m.figures.clear();
        m
    }

    /// The part whose shapes a part's own are worked out with: it melts
    /// into that one, or it is that one.
    pub fn melted(&self, mut part: usize) -> usize {
        while let (Some(p), true) = (self.parts[part].parent, self.parts[part].melt > 0.0) {
            part = p;
        }
        part
    }

    /// A person or a creature, not a thing: it has a head and joints.
    pub fn alive(&self) -> bool {
        self.body.is_some() || self.parts.len() > 1 && self.parts.iter().any(|p| p.stem == "head")
    }

    /// The model with its `pose` lines carried out.
    pub fn posed(&self) -> Model {
        let mut m = self.clone();
        if m.poses.is_empty() {
            return m;
        }
        // How each part has moved so far, parents first.
        let mut moved = vec![Affine3A::IDENTITY; m.parts.len()];
        for i in 0..m.parts.len() {
            let from = m.parts[i].parent.map_or(Affine3A::IDENTITY, |p| moved[p]);
            let f = m.parts[i].frame;
            let mut own = Affine3A::IDENTITY;
            for (_, t) in m.poses.iter().filter(|p| p.0 == i) {
                own *= *t;
            }
            moved[i] = from * f * own * f.inverse();
        }
        for i in &mut m.items {
            i.place(moved[i.part] * i.frame);
        }
        for (p, t) in m.parts.iter_mut().zip(&moved) {
            p.frame = *t * p.frame;
        }
        m.poses.clear();
        m
    }
}

#[derive(Clone, Debug)]
pub struct Part {
    /// Unique: "wing1_tip_r".
    pub name: String,
    /// Without number and side: "wing_tip".
    pub stem: String,
    pub index: String,
    /// "l", "r" or "".
    pub side: &'static str,
    pub parent: Option<usize>,
    /// The part's own frame in the model.
    pub frame: Affine3A,
    /// Its shapes bend with the body under them, as cloth does.
    pub cling: bool,
    /// Runs into its parent without a seam, over this distance.
    pub melt: f32,
    /// How much finer than usual it is worked out.
    pub detail: f32,
    /// How much more of the pictures' dots it gets than the rest.
    pub care: f32,
    /// Camouflage over it and all that hangs on it.
    pub camo: Option<Over>,
    pub line: usize,
}

/// Camouflage over several shapes: which of their colours take it.
#[derive(Clone, Debug)]
pub struct Over {
    pub camo: Arc<Camo>,
    /// Names of colours; none: all but glass, lamps, bare metal and black.
    pub only: Vec<String>,
    pub but: Vec<String>,
}

impl Over {
    fn takes(&self, c: &Colour) -> bool {
        if !self.only.is_empty() {
            return self.only.contains(&c.name);
        }
        let plain = c.clear <= 0.0 && c.glow < 0.25 && c.metal <= 0.5 && c.rgb.max_element() > 0.16;
        plain && !self.but.contains(&c.name)
    }

    /// Lays it on shapes that have none of their own.
    pub fn lay<'a>(&self, colours: &[Colour], items: impl Iterator<Item = &'a mut Item>) {
        for i in items {
            let form = i.op == Op::Add && i.word != crate::body::WORD;
            if form && i.camo.is_none() && self.takes(&colours[i.colour]) {
                i.camo = Some(self.camo.clone());
            }
        }
    }
}

impl Part {
    pub fn joint(&self) -> Vec3 {
        self.frame.translation.into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Add,
    Cut,
    Keep,
    Paint,
    /// Lifts the skin under it by this much, or presses it in (below 0).
    Press(f32),
}

/// Whether a shape is laid onto the skin that is there, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Lay {
    /// It stays where it was put; only strokes that press slide a little.
    #[default]
    No,
    /// A thin line that runs along the skin.
    Line,
    /// Its outline is pressed or painted through onto the skin, with a
    /// sharp rim.
    Inlay,
    /// An inlay out of a whole drawing: already where it belongs, and what
    /// overlaps in it is pressed once.
    Stamp,
}

impl Lay {
    /// Pressed or painted by its outline.
    pub fn is_pane(self) -> bool {
        matches!(self, Lay::Inlay | Lay::Stamp)
    }
}

/// What paint keeps to: one colour, or some parts.
#[derive(Clone, Debug, PartialEq)]
pub enum Only {
    Colour(usize),
    Parts(Vec<usize>),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub part: usize,
    pub op: Op,
    pub shape: Shape,
    /// The shape's word in the text.
    pub word: &'static str,
    /// From the shape's frame to the model, and back.
    pub frame: Affine3A,
    pub back: Affine3A,
    /// Shortest stretch of `frame`: keeps distances honest.
    pub stretch: f32,
    pub blend: f32,
    pub hollow: f32,
    /// A cut that goes only so deep under the surface it finds, in metres;
    /// 0: all the way.
    pub depth: f32,
    /// Camouflage of its own, over its colour.
    pub camo: Option<Arc<Camo>>,
    pub colour: usize,
    pub lay: Lay,
    /// The kit pieces it came out of, outermost first: what one cuts
    /// away or paints is only its own.
    pub within: Vec<u32>,
    /// Paint that colours only this.
    pub only: Option<Only>,
    pub line: usize,
}

impl Model {
    /// The camouflage on a shape: its own, or that of its colour.
    pub fn camo<'a>(&'a self, it: &'a Item) -> Option<&'a Camo> {
        let c = it.camo.as_deref().or(self.colours[it.colour].camo.as_deref());
        c.filter(|c| !c.tones.is_empty())
    }

    /// Gives the shapes the camouflage of the parts they are on: the nearest
    /// one counts.
    pub fn camo_parts(&mut self) {
        for k in (0..self.parts.len()).rev() {
            let Some(over) = self.parts[k].camo.take() else { continue };
            let mut on = vec![false; self.parts.len()];
            for i in k..on.len() {
                on[i] = i == k || self.parts[i].parent.is_some_and(|p| on[p]);
            }
            over.lay(&self.colours, self.items.iter_mut().filter(|i| on[i.part]));
        }
    }

    /// How thick the wall of an open pipe is: its bore comes right after it.
    pub fn wall(&self, i: usize) -> Option<f32> {
        let (it, bore) = (&self.items[i], self.items.get(i + 1)?);
        let pipe = bore.op == Op::Cut && matches!(it.word, "tube" | "cyl") && bore.word == it.word && bore.line == it.line;
        (pipe && !it.within.is_empty() && bore.within == it.within && bore.frame == it.frame)
            .then(|| (it.shape.thinnest() - bore.shape.thinnest()).max(1e-5) * 0.5 * it.stretch)
    }
}

impl Item {
    pub fn place(&mut self, frame: Affine3A) {
        self.frame = frame;
        self.back = frame.inverse();
        self.stretch = stretch(&frame.matrix3);
    }

    pub fn distance(&self, p: Vec3) -> f32 {
        let d = self.shape.distance(self.back.transform_point3(p)) * self.stretch;
        if self.hollow > 0.0 { d.max(-d - self.hollow) } else { d }
    }

    /// The distance, or something at least as big as `most` if it is not
    /// nearer than that: far shapes cost less.
    pub fn distance_within(&self, p: Vec3, most: f32) -> f32 {
        if self.hollow > 0.0 {
            return self.distance(p);
        }
        let most = (most / self.stretch.max(1e-9)).max(0.0);
        self.shape.distance_within(self.back.transform_point3(p), most) * self.stretch
    }

    pub fn bounds(&self) -> (Vec3, Vec3) {
        // A tilted box would bound a tilted tube loosely: use the stops.
        if let Shape::Tube { stops, .. } = &self.shape {
            let s = self
                .frame
                .matrix3
                .x_axis
                .length()
                .max(self.frame.matrix3.y_axis.length())
                .max(self.frame.matrix3.z_axis.length());
            return stops.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), t| {
                let (q, r) = (self.frame.transform_point3(t.at), Vec3::splat(t.wide.max(t.thin) * s));
                (a.min(q - r), b.max(q + r))
            });
        }
        let points: Vec<Vec3> = match &self.shape {
            Shape::Hull { points, .. } => points.clone(),
            s => {
                let (a, b) = s.bounds();
                (0..8)
                    .map(|i| Vec3::new([a.x, b.x][i & 1], [a.y, b.y][i >> 1 & 1], [a.z, b.z][i >> 2]))
                    .collect()
            }
        };
        points.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| {
            let q = self.frame.transform_point3(*p);
            (a.min(q), b.max(q))
        })
    }
}

fn stretch(m: &Mat3A) -> f32 {
    m.x_axis.length().min(m.y_axis.length()).min(m.z_axis.length())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    Up,
    Down,
    Front,
    Back,
    /// Away from the middle, to either side.
    Out,
    /// Away from the part's joint.
    Tip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Smooth,
    Rough,
    Rock,
    Scales,
    Fur,
    Bark,
    Planks,
    Bricks,
    Hammered,
    Cloth,
    Skin,
    Leather,
    Horn,
    Hair,
    Worn,
    /// A person's skin: smooth, with pores.
    Pores,
    /// Grain that runs along the piece.
    Wood,
    /// Stone with veins.
    Marble,
    /// Rows of stitches.
    Knit,
    /// Rows of feathers that lie over each other.
    Feathers,
    /// Old grey wood, split along its grain.
    Driftwood,
    /// Stone that broke in layers.
    Layers,
    /// Dried plant skin: fibres and long wrinkles.
    Husk,
    /// A root's: creases and scars across it.
    Rings,
    /// Sheet metal in even waves.
    Corrugated,
    /// Canes woven over and under upright stakes.
    Wicker,
}

impl Surface {
    /// Too fine for faces: felt only in pictures laid on a model.
    pub fn is_deep(self) -> bool {
        matches!(
            self,
            Surface::Skin | Surface::Leather | Surface::Horn | Surface::Hair | Surface::Worn | Surface::Pores
        )
    }

    /// Drawn as large as faces and voxels can show it, see `crate::grain`.
    pub fn is_grain(self) -> bool {
        matches!(
            self,
            Surface::Wood | Surface::Marble | Surface::Knit | Surface::Planks | Surface::Feathers | Surface::Scales | Surface::Wicker
        ) || self.is_grown()
    }

    /// Bark, broken stone and the like: worked out finely, for their form
    /// is what one sees.
    pub fn is_grown(self) -> bool {
        matches!(
            self,
            Surface::Bark | Surface::Rock | Surface::Driftwood | Surface::Layers | Surface::Husk | Surface::Rings
        )
    }

    /// Only colour, no relief.
    pub fn is_flat(self) -> bool {
        matches!(self, Surface::Wood | Surface::Marble | Surface::Fur)
    }

    /// The size of its pattern in metres, when none is given.
    pub fn usual(self) -> f32 {
        match self {
            Surface::Pores => 0.0008,
            Surface::Skin | Surface::Leather | Surface::Worn => 0.006,
            Surface::Horn => 0.012,
            Surface::Hair => 0.003,
            Surface::Wood => 0.009,
            Surface::Marble => 0.15,
            Surface::Knit => 0.012,
            Surface::Wicker => 0.02,
            Surface::Feathers => 0.05,
            Surface::Fur => 0.006,
            Surface::Scales => 0.04,
            Surface::Cloth => 0.02,
            Surface::Driftwood => 0.04,
            Surface::Rock | Surface::Layers => 0.2,
            Surface::Husk | Surface::Rings => 0.01,
            _ => 0.08,
        }
    }
}

pub const SURFACES: &[(&str, Surface)] = &[
    ("smooth", Surface::Smooth),
    ("rough", Surface::Rough),
    ("rock", Surface::Rock),
    ("scales", Surface::Scales),
    ("fur", Surface::Fur),
    ("bark", Surface::Bark),
    ("planks", Surface::Planks),
    ("bricks", Surface::Bricks),
    ("hammered", Surface::Hammered),
    ("cloth", Surface::Cloth),
    ("skin", Surface::Skin),
    ("leather", Surface::Leather),
    ("horn", Surface::Horn),
    ("hair", Surface::Hair),
    ("worn", Surface::Worn),
    ("pores", Surface::Pores),
    ("wood", Surface::Wood),
    ("marble", Surface::Marble),
    ("knit", Surface::Knit),
    ("feathers", Surface::Feathers),
    ("driftwood", Surface::Driftwood),
    ("layers", Surface::Layers),
    ("husk", Surface::Husk),
    ("rings", Surface::Rings),
    ("corrugated", Surface::Corrugated),
    ("wicker", Surface::Wicker),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marks {
    Spots,
    Stripes,
    Patches,
}

#[derive(Clone, Debug)]
pub struct Colour {
    pub name: String,
    /// sRGB, 0 to 1.
    pub rgb: Vec3,
    pub to: Option<(Vec3, Along)>,
    pub rough: f32,
    pub metal: f32,
    /// How much of a sky and a ground is painted into a polished metal, 0 to
    /// 1, so that it looks like metal in a plain light too.
    pub mirror: f32,
    pub glow: f32,
    /// How much light goes through: 0 solid, 1 not there.
    pub clear: f32,
    pub surface: Surface,
    pub depth: f32,
    pub size: f32,
    /// The text gives the size; otherwise it fits the piece it is on.
    pub sized: bool,
    /// The text gives the depth.
    pub deep: bool,
    /// How long the hairs of fur are, when the text says, and how flat they
    /// lie: 1 on the skin, 0 upright.
    pub length: Option<f32>,
    pub lie: f32,
    /// How much light runs over fur, 0 to 1; left out, more on dark fur.
    pub sheen: Option<f32>,
    /// Colour of veins, grain lines and the gaps between stitches.
    pub lines: Option<Vec3>,
    /// The axis of a shape that boards and grain follow, else its longest.
    pub run: Option<usize>,
    pub marks: Option<(Marks, Vec3, f32, f32)>,
    pub camo: Option<Arc<Camo>>,
}

impl Colour {
    /// It has bumps that faces and voxels show. Wood only when the text
    /// says how deep its grain is.
    pub fn is_relief(&self) -> bool {
        let s = self.surface;
        s != Surface::Smooth && !s.is_deep() && (!s.is_flat() || s == Surface::Wood && self.deep)
    }

    pub fn plain(name: &str, rgb: Vec3) -> Colour {
        Colour {
            name: name.into(),
            rgb,
            to: None,
            rough: 0.75,
            metal: 0.0,
            mirror: 0.5,
            glow: 0.0,
            clear: 0.0,
            surface: Surface::Smooth,
            depth: 0.0,
            size: 0.1,
            sized: false,
            deep: false,
            length: None,
            lie: 0.95,
            sheen: None,
            lines: None,
            run: None,
            marks: None,
            camo: None,
        }
    }
}

pub fn hex(s: &str) -> Option<Vec3> {
    let h = s.strip_prefix('#')?;
    let v = u32::from_str_radix(h, 16).ok()?;
    let c = match h.len() {
        6 => [v >> 16, v >> 8 & 255, v & 255],
        3 => [(v >> 8) * 17, (v >> 4 & 15) * 17, (v & 15) * 17],
        _ => return None,
    };
    Some(Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32) / 255.0)
}

pub fn to_hex(c: Vec3) -> String {
    let c = (c.clamp(Vec3::ZERO, Vec3::ONE) * 255.0).round();
    format!("#{:02x}{:02x}{:02x}", c.x as u8, c.y as u8, c.z as u8)
}
