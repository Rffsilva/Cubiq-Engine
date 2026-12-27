//! Procedural node graphs: small data-flow graphs of numbers over the
//! ground (noise, height, slope, distance to a path, maths) whose outputs
//! raise or lower the terrain, paint it, and scatter prefabs. A graph is
//! saved as `assets/graphs/<name>.json` and run on an area with the
//! `graph` edit op, which bakes into stamps like every other baked op: one
//! undo step, replayed exactly by every client.
//!
//! Nodes are evaluated point by point (x, z), in the order they depend on
//! each other; every node is a number, usually 0..1 for masks or metres
//! for heights.

use std::collections::BTreeMap;

use glam::{DVec2, DVec3, IVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::{MODEL_KEEP, VoxelModel};

use crate::bake::{Mix, Pattern, Scatter, ScatterItem, Texture, noise};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::limits::VOXEL;
use crate::materials::MaterialRef;
use crate::ops::{ShapeSpec, StoredOp};
use crate::query::Sampler;
use crate::session::Session;

/// Most nodes in one graph.
pub const MAX_NODES: usize = 200;
/// Most outputs in one graph.
pub const MAX_OUTPUTS: usize = 16;
/// Largest side of the area a graph runs on, metres.
pub const MAX_GRAPH_SIDE: f64 = 512.0;
/// Larger areas are worked through in parts of this side, metres.
const GRAPH_PART: f64 = 128.0;
/// Most a `raise` output moves the ground, metres either way.
pub const MAX_RAISE_M: f64 = 32.0;
const MAX_GRAPH_BYTES: usize = 64 * 1024;
const MAX_GRAPHS: usize = 500;

/// A node's input: a number, or the name of another node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Input {
    Value(f64),
    Node(String),
}

impl Default for Input {
    fn default() -> Self {
        Input::Value(0.0)
    }
}

fn one() -> Input {
    Input::Value(1.0)
}
fn unit_range() -> [f64; 2] {
    [0.0, 1.0]
}
fn ten() -> f64 {
    10.0
}
fn one_u() -> u32 {
    1
}
fn half() -> f64 {
    0.5
}
fn thirty() -> f64 {
    30.0
}
fn yes() -> bool {
    true
}
fn one_f() -> f64 {
    1.0
}

/// One node. Each produces a number at every point of the area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Node {
    /// A fixed number.
    Constant {
        value: f64,
    },
    /// World x or z of the point, metres.
    X {},
    Z {},
    /// Height of the ground, metres.
    Height {},
    /// Steepness of the ground, degrees (0 flat, 90 a wall).
    Slope {},
    /// Smooth noise 0..1 with features about `scale` metres across;
    /// more `octaves` add finer detail.
    Noise {
        #[serde(default = "ten")]
        scale: f64,
        #[serde(default = "one_u")]
        octaves: u32,
        #[serde(default)]
        seed: u32,
    },
    /// Metres to the nearest point of a path ([[x, z], ...]); one point
    /// is a distance to that point. Use for roads, rivers, clearings.
    Distance {
        points: Vec<[f64; 2]>,
    },
    Add {
        a: Input,
        b: Input,
    },
    Sub {
        a: Input,
        b: Input,
    },
    Mul {
        a: Input,
        #[serde(default = "one")]
        b: Input,
    },
    Min {
        a: Input,
        b: Input,
    },
    Max {
        a: Input,
        b: Input,
    },
    Abs {
        #[serde(rename = "in")]
        input: Input,
    },
    /// 1 - in: turn a mask inside out.
    Invert {
        #[serde(rename = "in")]
        input: Input,
    },
    /// Map `from` onto `to`, clamped (e.g. a slope 20..40 degrees onto
    /// 0..1).
    Remap {
        #[serde(rename = "in")]
        input: Input,
        #[serde(default = "unit_range")]
        from: [f64; 2],
        #[serde(default = "unit_range")]
        to: [f64; 2],
    },
    /// 0 below `at`, 1 above, with a soft edge `soft` wide either side.
    Threshold {
        #[serde(rename = "in")]
        input: Input,
        at: Input,
        #[serde(default)]
        soft: f64,
    },
    /// a where t is 0, b where t is 1, in between in between.
    Blend {
        a: Input,
        b: Input,
        t: Input,
    },
    /// Round down to steps `step` apart: terraces, mesas.
    Terrace {
        #[serde(rename = "in")]
        input: Input,
        step: f64,
    },
}

/// What a graph does to the world, in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Output {
    /// Move the ground up (positive metres) or down. Raised ground takes
    /// the surface's own material unless `material` is set.
    Raise {
        amount: Input,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<MaterialRef>,
    },
    /// Paint the ground's skin where `mask` is above 0.5.
    Paint {
        mask: Input,
        materials: Vec<Mix>,
        #[serde(default)]
        pattern: Pattern,
        #[serde(default = "one_f")]
        scale: f64,
        #[serde(default = "half")]
        depth: f64,
        #[serde(default)]
        only: Vec<MaterialRef>,
    },
    /// Place prefabs; `mask` (0..1) is the chance a spot is used, so soft
    /// masks thin out forests at their edges.
    Scatter {
        mask: Input,
        prefabs: Vec<ScatterItem>,
        /// Copies per 100 m² where the mask is 1.
        density: f64,
        #[serde(default = "one_f")]
        spacing: f64,
        #[serde(default = "thirty")]
        max_slope: f64,
        #[serde(default = "yes")]
        turn: bool,
        #[serde(default)]
        sink: f64,
    },
}

/// A procedural graph: named nodes and the outputs that use them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    #[serde(default)]
    pub description: String,
    pub nodes: BTreeMap<String, Node>,
    pub outputs: Vec<Output>,
}

/// Which graph the `graph` op runs: a saved name or the graph itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum GraphSource {
    Name(String),
    Inline(Box<Graph>),
}

/// Run a graph over an area of the ground (the `graph` edit op).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphRun {
    /// A saved graph's name, or a graph object.
    pub graph: GraphSource,
    /// Corners of the area, [x, z] metres (at most 512 m a side; a whole
    /// town's hills take a minute or more).
    pub min: [f64; 2],
    pub max: [f64; 2],
    /// Added to every noise seed: another layout from the same graph.
    #[serde(default)]
    pub seed: u32,
}

/// Where a point is: its position and the ground there.
#[derive(Clone, Copy, Debug, Default)]
pub struct Here {
    pub x: f64,
    pub z: f64,
    pub height: f64,
    pub slope: f64,
}

/// A checked graph, nodes in evaluation order.
pub struct Compiled {
    names: Vec<String>,
    nodes: Vec<CNode>,
    pub outputs: Vec<Output>,
    index: BTreeMap<String, usize>,
}

#[derive(Clone, Copy)]
enum Arg {
    V(f64),
    N(usize),
}

enum CNode {
    Constant(f64),
    X,
    Z,
    Height,
    Slope,
    Noise { scale: f64, octaves: u32, seed: u32 },
    Distance(Vec<DVec2>),
    Bin(fn(f64, f64) -> f64, Arg, Arg),
    Un(fn(f64) -> f64, Arg),
    Remap(Arg, [f64; 2], [f64; 2]),
    Threshold(Arg, Arg, f64),
    Blend(Arg, Arg, Arg),
    Terrace(Arg, f64),
}

fn deps(n: &Node) -> Vec<&Input> {
    match n {
        Node::Add { a, b } | Node::Sub { a, b } | Node::Mul { a, b } | Node::Min { a, b } | Node::Max { a, b } => vec![a, b],
        Node::Abs { input } | Node::Invert { input } | Node::Remap { input, .. } | Node::Terrace { input, .. } => vec![input],
        Node::Threshold { input, at, .. } => vec![input, at],
        Node::Blend { a, b, t } => vec![a, b, t],
        _ => Vec::new(),
    }
}

fn dist_to_path(p: DVec2, path: &[DVec2]) -> f64 {
    if path.len() == 1 {
        return (p - path[0]).length();
    }
    path.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = b - a;
            let l2 = ab.length_squared();
            let t = if l2 > 0.0 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
            (p - (a + ab * t)).length()
        })
        .fold(f64::MAX, f64::min)
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    if e1 <= e0 {
        return if x >= e0 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl Graph {
    /// Check the graph and put its nodes in order. Errors name the node or
    /// output at fault.
    pub fn compile(&self, seed: u32) -> ApiResult<Compiled> {
        if self.nodes.len() > MAX_NODES {
            return Err(ApiError::invalid("nodes", format!("at most {MAX_NODES} nodes")));
        }
        if self.outputs.is_empty() || self.outputs.len() > MAX_OUTPUTS {
            return Err(ApiError::invalid("outputs", format!("give 1 to {MAX_OUTPUTS} outputs")));
        }
        for (name, n) in &self.nodes {
            let f = |s: &str| format!("nodes.{name}.{s}");
            for i in deps(n) {
                if let Input::Node(d) = i
                    && !self.nodes.contains_key(d)
                {
                    return Err(ApiError::invalid(
                        format!("nodes.{name}"),
                        format!("uses '{d}', which is not a node"),
                    ));
                }
                if let Input::Value(v) = i
                    && !v.is_finite()
                {
                    return Err(ApiError::invalid(format!("nodes.{name}"), "numbers must be finite"));
                }
            }
            match n {
                Node::Noise { scale, octaves, .. } => {
                    if !(scale.is_finite() && (0.1..=100_000.0).contains(scale)) {
                        return Err(ApiError::invalid(f("scale"), "0.1 to 100000 m"));
                    }
                    if !(1..=8).contains(octaves) {
                        return Err(ApiError::invalid(f("octaves"), "1 to 8"));
                    }
                }
                Node::Distance { points } => {
                    if points.is_empty() || points.len() > 256 || points.iter().flatten().any(|v| !v.is_finite()) {
                        return Err(ApiError::invalid(f("points"), "1 to 256 finite [x, z] points"));
                    }
                }
                Node::Terrace { step, .. } if !(step.is_finite() && *step > 0.0) => {
                    return Err(ApiError::invalid(f("step"), "above 0"));
                }
                Node::Remap { from, .. } if !(from[0].is_finite() && from[1].is_finite() && from[0] != from[1]) => {
                    return Err(ApiError::invalid(f("from"), "two different numbers"));
                }
                Node::Constant { value } if !value.is_finite() => return Err(ApiError::invalid(f("value"), "must be finite")),
                _ => {}
            }
        }
        // Order: depth-first, refusing cycles.
        let mut order: Vec<String> = Vec::new();
        let mut state: BTreeMap<&str, u8> = BTreeMap::new();
        fn visit<'a>(g: &'a Graph, n: &'a str, state: &mut BTreeMap<&'a str, u8>, order: &mut Vec<String>) -> ApiResult<()> {
            match state.get(n) {
                Some(2) => return Ok(()),
                Some(1) => {
                    return Err(ApiError::invalid(
                        format!("nodes.{n}"),
                        "is part of a loop: a node cannot depend on itself",
                    ));
                }
                _ => {}
            }
            state.insert(n, 1);
            for i in deps(&g.nodes[n]) {
                if let Input::Node(d) = i {
                    visit(g, d, state, order)?;
                }
            }
            state.insert(n, 2);
            order.push(n.to_string());
            Ok(())
        }
        for n in self.nodes.keys() {
            visit(self, n, &mut state, &mut order)?;
        }
        let index: BTreeMap<String, usize> = order.iter().enumerate().map(|(i, n)| (n.clone(), i)).collect();
        let arg = |i: &Input| match i {
            Input::Value(v) => Arg::V(*v),
            Input::Node(n) => Arg::N(index[n]),
        };
        let nodes = order
            .iter()
            .map(|name| match &self.nodes[name] {
                Node::Constant { value } => CNode::Constant(*value),
                Node::X {} => CNode::X,
                Node::Z {} => CNode::Z,
                Node::Height {} => CNode::Height,
                Node::Slope {} => CNode::Slope,
                Node::Noise { scale, octaves, seed: s } => CNode::Noise {
                    scale: *scale,
                    octaves: *octaves,
                    seed: s.wrapping_add(seed),
                },
                Node::Distance { points } => CNode::Distance(points.iter().map(|p| DVec2::new(p[0], p[1])).collect()),
                Node::Add { a, b } => CNode::Bin(|a, b| a + b, arg(a), arg(b)),
                Node::Sub { a, b } => CNode::Bin(|a, b| a - b, arg(a), arg(b)),
                Node::Mul { a, b } => CNode::Bin(|a, b| a * b, arg(a), arg(b)),
                Node::Min { a, b } => CNode::Bin(f64::min, arg(a), arg(b)),
                Node::Max { a, b } => CNode::Bin(f64::max, arg(a), arg(b)),
                Node::Abs { input } => CNode::Un(f64::abs, arg(input)),
                Node::Invert { input } => CNode::Un(|v| 1.0 - v, arg(input)),
                Node::Remap { input, from, to } => CNode::Remap(arg(input), *from, *to),
                Node::Threshold { input, at, soft } => CNode::Threshold(arg(input), arg(at), soft.abs()),
                Node::Blend { a, b, t } => CNode::Blend(arg(a), arg(b), arg(t)),
                Node::Terrace { input, step } => CNode::Terrace(arg(input), *step),
            })
            .collect();
        // Outputs name existing nodes.
        for (i, o) in self.outputs.iter().enumerate() {
            let input = match o {
                Output::Raise { amount, .. } => amount,
                Output::Paint { mask, .. } | Output::Scatter { mask, .. } => mask,
            };
            if let Input::Node(n) = input
                && !index.contains_key(n)
            {
                return Err(ApiError::invalid(
                    format!("outputs[{i}]"),
                    format!("uses '{n}', which is not a node"),
                ));
            }
        }
        Ok(Compiled {
            names: order,
            nodes,
            outputs: self.outputs.clone(),
            index,
        })
    }
}

impl std::fmt::Debug for Compiled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Compiled").field("nodes", &self.names).finish()
    }
}

impl Compiled {
    /// Every node's value at one point, in evaluation order.
    pub fn eval(&self, h: &Here, out: &mut Vec<f64>) {
        out.clear();
        for n in &self.nodes {
            let get = |a: Arg, out: &Vec<f64>| match a {
                Arg::V(v) => v,
                Arg::N(i) => out[i],
            };
            let v = match n {
                CNode::Constant(v) => *v,
                CNode::X => h.x,
                CNode::Z => h.z,
                CNode::Height => h.height,
                CNode::Slope => h.slope,
                CNode::Noise { scale, octaves, seed } => {
                    let (mut sum, mut amp, mut norm, mut f) = (0.0, 1.0, 0.0, 1.0 / scale);
                    for o in 0..*octaves {
                        sum += amp * noise(DVec3::new(h.x * f, o as f64 * 17.3, h.z * f), seed.wrapping_add(o * 101));
                        norm += amp;
                        amp *= 0.5;
                        f *= 2.0;
                    }
                    // Value noise bunches around 0.5: spread it to fill 0..1.
                    ((sum / norm - 0.5) * 1.8 + 0.5).clamp(0.0, 1.0)
                }
                CNode::Distance(p) => dist_to_path(DVec2::new(h.x, h.z), p),
                CNode::Bin(f, a, b) => f(get(*a, out), get(*b, out)),
                CNode::Un(f, a) => f(get(*a, out)),
                CNode::Remap(a, from, to) => {
                    let t = ((get(*a, out) - from[0]) / (from[1] - from[0])).clamp(0.0, 1.0);
                    to[0] + (to[1] - to[0]) * t
                }
                CNode::Threshold(a, at, soft) => {
                    let at = get(*at, out);
                    smoothstep(at - soft, at + soft, get(*a, out))
                }
                CNode::Blend(a, b, t) => {
                    let t = get(*t, out).clamp(0.0, 1.0);
                    get(*a, out) * (1.0 - t) + get(*b, out) * t
                }
                CNode::Terrace(a, step) => (get(*a, out) / step).floor() * step,
            };
            out.push(if v.is_finite() { v } else { 0.0 });
        }
    }

    /// An input's value given the node values at a point.
    pub fn input(&self, i: &Input, vals: &[f64]) -> f64 {
        match i {
            Input::Value(v) => *v,
            Input::Node(n) => vals[self.index[n]],
        }
    }

    /// Node names in evaluation order.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    pub fn node_index(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }
}

/// Ground heights on a grid over an area, for slopes and heights between.
pub struct GroundGrid {
    pub min: [f64; 2],
    pub step: f64,
    pub nx: usize,
    pub nz: usize,
    pub h: Vec<f64>,
}

impl GroundGrid {
    pub fn height(&self, x: f64, z: f64) -> f64 {
        let fx = ((x - self.min[0]) / self.step).clamp(0.0, (self.nx - 1) as f64);
        let fz = ((z - self.min[1]) / self.step).clamp(0.0, (self.nz - 1) as f64);
        let (ix, iz) = ((fx as usize).min(self.nx - 2), (fz as usize).min(self.nz - 2));
        let (tx, tz) = (fx - ix as f64, fz - iz as f64);
        let g = |x: usize, z: usize| self.h[x + self.nx * z];
        let a = g(ix, iz) * (1.0 - tx) + g(ix + 1, iz) * tx;
        let b = g(ix, iz + 1) * (1.0 - tx) + g(ix + 1, iz + 1) * tx;
        a * (1.0 - tz) + b * tz
    }

    pub fn here(&self, x: f64, z: f64) -> Here {
        let d = self.step;
        let gx = (self.height(x + d, z) - self.height(x - d, z)) / (2.0 * d);
        let gz = (self.height(x, z + d) - self.height(x, z - d)) / (2.0 * d);
        Here {
            x,
            z,
            height: self.height(x, z),
            slope: (gx * gx + gz * gz).sqrt().atan().to_degrees(),
        }
    }

    /// Lowest and highest ground over a box of the grid.
    pub fn range(&self, lo: [f64; 2], hi: [f64; 2]) -> (f64, f64) {
        let ix = |x: f64| (((x - self.min[0]) / self.step).floor().max(0.0) as usize).min(self.nx - 1);
        let iz = |z: f64| (((z - self.min[1]) / self.step).floor().max(0.0) as usize).min(self.nz - 1);
        let (mut a, mut b) = (f64::MAX, f64::MIN);
        for z in iz(lo[1])..=(iz(hi[1]) + 1).min(self.nz - 1) {
            for x in ix(lo[0])..=(ix(hi[0]) + 1).min(self.nx - 1) {
                let v = self.h[x + self.nx * z];
                a = a.min(v);
                b = b.max(v);
            }
        }
        (a, b)
    }
}

/// One tile of a raise: the stamps of the voxels it changes and where
/// they go (more than one above another where it holds a high cliff). `(tx, tz, sx, sz)` is the tile's corner and size, voxels.
fn raise_tile(
    source: &std::sync::Arc<dyn voxel_gen::ChunkSource>,
    grid: &GroundGrid,
    material: Option<u16>,
    amount: &(dyn Fn(f64, f64, &mut Vec<f64>) -> f64 + Sync),
    liquids: voxel_core::materials::Liquids,
    (tx, tz, sx, sz): (i32, i32, i32, i32),
) -> ApiResult<Vec<(crate::models::Prepared, [i32; 3])>> {
    let mut vals = Vec::new();
    // Amounts per column (voxels), and the tile's height range.
    let mut amt = vec![0i32; (sx * sz) as usize];
    let mut most = 0i32;
    for z in 0..sz {
        for x in 0..sx {
            let (wx, wz) = ((tx + x) as f64 + 0.5, (tz + z) as f64 + 0.5);
            let v = (amount(wx * VOXEL, wz * VOXEL, &mut vals) / VOXEL).round() as i32;
            amt[(x + sx * z) as usize] = v;
            most = most.max(v.abs());
        }
    }
    if most == 0 {
        return Ok(Vec::new());
    }
    let (gl, gh) = grid.range(
        [tx as f64 * VOXEL, tz as f64 * VOXEL],
        [(tx + sx) as f64 * VOXEL, (tz + sz) as f64 * VOXEL],
    );
    let y0 = (gl / VOXEL).floor() as i32 - most - 16;
    let y1 = (gh / VOXEL).ceil() as i32 + most + 16;
    let sy = y1 - y0;
    if (sx * sy * sz) as usize > voxel_gen::MAX_MODEL_VOXELS {
        return Err(ApiError::new(
            ErrorCode::LimitExceeded,
            "the ground here is too steep to raise in one go; use a smaller area",
        ));
    }
    let mut s = Sampler::new(source.clone(), 0);
    let idx = |x: i32, y: i32, z: i32| (x + sx * (y + sy * z)) as usize;
    let mut block = vec![0u16; (sx * sy * sz) as usize];
    s.read_box(IVec3::new(tx, y0, tz), IVec3::new(sx, sy, sz), &mut block);
    // Water is not ground: columns are shaped from their bed.
    for m in block.iter_mut() {
        if liquids.is(*m) {
            *m = 0;
        }
    }
    let mut out = vec![MODEL_KEEP; block.len()];
    let mut changed = false;
    for z in 0..sz {
        for x in 0..sx {
            let d = amt[(x + sx * z) as usize];
            if d == 0 {
                continue;
            }
            // The column's top: topmost solid with air above.
            let Some(top) = (0..sy).rev().find(|&y| block[idx(x, y, z)] != 0) else {
                continue;
            };
            let surface = block[idx(x, top, z)];
            let under = (1..8)
                .map(|k| top - k)
                .find(|&y| y >= 0 && block[idx(x, y, z)] != 0 && block[idx(x, y, z)] != surface);
            let under = under.map_or(surface, |y| block[idx(x, y, z)]);
            let skin = 4;
            let new_top = (top + d).clamp(0, sy - 1);
            let mut set = |y: i32, m: u16| {
                if block[idx(x, y, z)] != m {
                    out[idx(x, y, z)] = m;
                    changed = true;
                }
            };
            if new_top > top {
                let top_mat = material.unwrap_or(surface);
                for y in (top - skin + 1).max(0)..=new_top {
                    set(y, if y > new_top - skin { top_mat } else { under });
                }
            } else {
                for y in (new_top + 1)..=top {
                    set(y, 0);
                }
                let top_mat = material.unwrap_or(surface);
                for y in (new_top - skin + 1).max(0)..=new_top {
                    if block[idx(x, y, z)] != 0 {
                        set(y, top_mat);
                    }
                }
            }
        }
    }
    if !changed {
        return Ok(Vec::new());
    }
    let row = |y: i32| (0..sz).flat_map(move |z| (0..sx).map(move |x| (x, y, z)));
    let used = |y: i32| row(y).any(|(x, y, z)| out[idx(x, y, z)] != MODEL_KEEP);
    let mut parts = Vec::new();
    let mut y = 0;
    while y < sy {
        if !used(y) {
            y += 1;
            continue;
        }
        let mut top = (y + voxel_gen::MAX_MODEL_EDGE).min(sy);
        while !used(top - 1) {
            top -= 1;
        }
        let mut part = Vec::with_capacity((sx * (top - y) * sz) as usize);
        for z in 0..sz {
            part.extend_from_slice(&out[idx(0, y, z)..idx(0, top, z)]);
        }
        let model =
            VoxelModel::new(IVec3::new(sx, top - y, sz), part).ok_or_else(|| ApiError::internal("raise block out of model limits"))?;
        parts.push((crate::models::Prepared::new(model), [tx, y0 + y, tz]));
        y = top;
    }
    Ok(parts)
}

fn check_name(name: &str) -> ApiResult<()> {
    voxel_project::validate_name("graph", name).map_err(|e| ApiError::from(e).with_field("name"))
}

/// One saved graph in a listing.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct GraphInfo {
    pub name: String,
    pub description: String,
    pub nodes: usize,
    pub outputs: Vec<String>,
}

impl Session {
    fn graphs_dir(&self) -> ApiResult<std::path::PathBuf> {
        Ok(self.project_root()?.join("assets").join("graphs"))
    }

    /// The project's saved graphs.
    pub fn graph_list(&self) -> ApiResult<Vec<GraphInfo>> {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(self.graphs_dir()?) {
            for e in rd.flatten() {
                let p = e.path();
                let Some(name) = p.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".json")) else {
                    continue;
                };
                if let Ok(g) = self.graph_get(name) {
                    out.push(GraphInfo {
                        name: name.to_string(),
                        description: g.description.clone(),
                        nodes: g.nodes.len(),
                        outputs: g
                            .outputs
                            .iter()
                            .map(|o| match o {
                                Output::Raise { .. } => "raise",
                                Output::Paint { .. } => "paint",
                                Output::Scatter { .. } => "scatter",
                            })
                            .map(str::to_string)
                            .collect(),
                    });
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    pub fn graph_get(&self, name: &str) -> ApiResult<Graph> {
        check_name(name)?;
        let p = self.graphs_dir()?.join(format!("{name}.json"));
        let text = std::fs::read_to_string(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::new(ErrorCode::NotFound, format!("no graph '{name}'")).with_hint("graph_list shows the saved graphs")
            } else {
                ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))
            }
        })?;
        serde_json::from_str(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display())))
    }

    /// Check and save a graph (replacing one with that name).
    pub fn graph_save(&self, name: &str, g: &Graph) -> ApiResult<GraphInfo> {
        self.writable_root()?;
        check_name(name)?;
        let c = g.compile(0)?;
        self.graph_outputs_check(&c)?;
        let text = serde_json::to_string_pretty(g).map_err(|e| ApiError::internal(e.to_string()))?;
        if text.len() > MAX_GRAPH_BYTES {
            return Err(ApiError::new(ErrorCode::LimitExceeded, "a graph is at most 64 KB"));
        }
        let dir = self.graphs_dir()?;
        let p = dir.join(format!("{name}.json"));
        if !p.exists() && self.graph_list()?.len() >= MAX_GRAPHS {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a project holds at most {MAX_GRAPHS} graphs"),
            ));
        }
        voxel_project::fsutil::create_dir_all(&dir).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        Ok(self.graph_list()?.into_iter().find(|i| i.name == name).expect("just saved"))
    }

    pub fn graph_delete(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        check_name(name)?;
        let p = self.graphs_dir()?.join(format!("{name}.json"));
        std::fs::remove_file(&p).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                ApiError::new(ErrorCode::NotFound, format!("no graph '{name}'"))
            } else {
                ApiError::new(ErrorCode::Io, e.to_string())
            }
        })
    }

    /// Materials and prefabs the outputs name must exist.
    fn graph_outputs_check(&self, c: &Compiled) -> ApiResult<()> {
        for (i, o) in c.outputs.iter().enumerate() {
            let f = |s: &str| format!("outputs[{i}].{s}");
            match o {
                Output::Raise { material, .. } => {
                    if let Some(m) = material {
                        self.materials().resolve(&f("material"), m)?;
                    }
                }
                Output::Paint { materials, only, .. } => {
                    if materials.is_empty() || materials.len() > 16 {
                        return Err(ApiError::invalid(f("materials"), "give 1 to 16 materials"));
                    }
                    for (k, m) in materials.iter().enumerate() {
                        self.materials().resolve(&f(&format!("materials[{k}].material")), &m.material)?;
                    }
                    for (k, m) in only.iter().enumerate() {
                        self.materials().resolve(&f(&format!("only[{k}]")), m)?;
                    }
                }
                Output::Scatter { prefabs, .. } => {
                    if prefabs.is_empty() {
                        return Err(ApiError::invalid(f("prefabs"), "give at least one prefab"));
                    }
                    for (k, p) in prefabs.iter().enumerate() {
                        self.models
                            .prefab(&p.prefab)
                            .map_err(|e| e.with_field(f(&format!("prefabs[{k}].prefab"))))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Ground heights over an area (with a margin) on a grid `step` apart.
    pub fn ground_grid(&self, min: [f64; 2], max: [f64; 2], step: f64) -> ApiResult<GroundGrid> {
        let m = step * 2.0;
        let lo = [min[0] - m, min[1] - m];
        let nx = (((max[0] - min[0]) + 2.0 * m) / step).ceil() as usize + 1;
        let nz = (((max[1] - min[1]) + 2.0 * m) / step).ceil() as usize + 1;
        let mut pts = Vec::with_capacity(nx * nz);
        for z in 0..nz {
            for x in 0..nx {
                pts.push([lo[0] + x as f64 * step, lo[1] + z as f64 * step]);
            }
        }
        let mut h = Vec::with_capacity(pts.len());
        let mut last = 0.0;
        for g in self.ground_heights(&pts)? {
            last = g.unwrap_or(last);
            h.push(last);
        }
        Ok(GroundGrid { min: lo, step, nx, nz, h })
    }

    /// Resolve a graph op's graph and area.
    pub fn graph_prepare(&self, field: &str, run: &GraphRun) -> ApiResult<(Compiled, [f64; 2], [f64; 2])> {
        let g = match &run.graph {
            GraphSource::Name(n) => self.graph_get(n).map_err(|e| e.with_field(format!("{field}.graph")))?,
            GraphSource::Inline(g) => (**g).clone(),
        };
        let c = g.compile(run.seed).map_err(|e| {
            let f = e.field.clone().unwrap_or_default();
            e.with_field(format!("{field}.graph.{f}"))
        })?;
        self.graph_outputs_check(&c)?;
        let lo = [run.min[0].min(run.max[0]), run.min[1].min(run.max[1])];
        let hi = [run.min[0].max(run.max[0]), run.min[1].max(run.max[1])];
        if lo.iter().chain(&hi).any(|v| !v.is_finite()) || hi[0] - lo[0] > MAX_GRAPH_SIDE || hi[1] - lo[1] > MAX_GRAPH_SIDE {
            return Err(ApiError::invalid(
                format!("{field}.min"),
                format!("finite corners, sides at most {MAX_GRAPH_SIDE} m (run it again beside this for more)"),
            ));
        }
        Ok((c, lo, hi))
    }

    /// Bake a graph op: each output in order, each seeing the last.
    pub(crate) fn graph_bake(&self, field: &str, run: &GraphRun) -> ApiResult<Vec<StoredOp>> {
        let (c, lo, hi) = self.graph_prepare(field, run)?;
        let cuts = |a: f64, b: f64| -> Vec<(f64, f64)> {
            let n = ((b - a) / GRAPH_PART).ceil().max(1.0) as usize;
            let at = |k: usize| if k == n { b } else { a + k as f64 * GRAPH_PART };
            (0..n).map(|k| (at(k), at(k + 1))).collect()
        };
        let mut out = Vec::new();
        // A large area in parts, one output after the other over all of it,
        // so that each output sees the whole of the one before.
        for i in 0..c.outputs.len() {
            for z in cuts(lo[1], hi[1]) {
                for x in cuts(lo[0], hi[0]) {
                    out.extend(self.graph_bake_part(field, run, &c, i, [x.0, z.0], [x.1, z.1])?);
                }
            }
        }
        Ok(out)
    }

    /// One output of a graph over one part of its area.
    fn graph_bake_part(&self, field: &str, run: &GraphRun, c: &Compiled, i: usize, lo: [f64; 2], hi: [f64; 2]) -> ApiResult<Vec<StoredOp>> {
        let step = if hi[0] - lo[0] > 64.0 || hi[1] - lo[1] > 64.0 { 2.0 } else { 1.0 };
        let grid = self.ground_grid(lo, hi, step)?;
        let mut out = Vec::new();
        // Each part of a large area scatters its own way.
        let corner = [run.min[0].min(run.max[0]), run.min[1].min(run.max[1])];
        let part = [0, 1].map(|k| ((lo[k] - corner[k]) / GRAPH_PART).round() as u32);
        let part = part[0] * 104_729 + part[1] * 1_299_709;
        {
            let f = format!("{field}.outputs[{i}]");
            match &c.outputs[i] {
                Output::Raise { amount, material } => {
                    let mat = material.as_ref().map(|m| self.materials().resolve(&f, m)).transpose()?;
                    let amount_at = |x: f64, z: f64, vals: &mut Vec<f64>| {
                        c.eval(&grid.here(x, z), vals);
                        c.input(amount, vals).clamp(-MAX_RAISE_M, MAX_RAISE_M)
                    };
                    let ops = self.raise_bake(&grid, lo, hi, mat, &amount_at)?;
                    out.extend(ops);
                }
                Output::Paint {
                    mask,
                    materials,
                    pattern,
                    scale,
                    depth,
                    only,
                } => {
                    // Columns where the mask says yes, at voxel resolution.
                    let a = [(lo[0] / VOXEL).floor() as i32, (lo[1] / VOXEL).floor() as i32];
                    let b = [(hi[0] / VOXEL).ceil() as i32, (hi[1] / VOXEL).ceil() as i32];
                    let (sx, sz) = ((b[0] - a[0]) as usize, (b[1] - a[1]) as usize);
                    // A row of columns at a time, rows side by side.
                    let grid = &grid;
                    let rows = crate::par::map(sz, |z| {
                        let mut vals = Vec::new();
                        let mut row = Vec::with_capacity(sx);
                        for x in 0..sx {
                            let (wx, wz) = ((a[0] + x as i32) as f64 + 0.5, (a[1] + z as i32) as f64 + 0.5);
                            c.eval(&grid.here(wx * VOXEL, wz * VOXEL), &mut vals);
                            row.push(c.input(mask, &vals) > 0.5);
                        }
                        row
                    });
                    let yes = rows.concat();
                    if !yes.iter().any(|v| *v) {
                        return Ok(out);
                    }
                    let tex = |lo: [f64; 2], hi: [f64; 2]| {
                        let (gl, gh) = grid.range(lo, hi);
                        Texture {
                            shape: ShapeSpec::Box {
                                min: [lo[0], gl - depth - 1.0, lo[1]],
                                max: [hi[0], gh + 1.0, hi[1]],
                            },
                            materials: materials.clone(),
                            pattern: *pattern,
                            scale: *scale,
                            depth: Some(*depth),
                            only: only.clone(),
                            seed: run.seed,
                        }
                    };
                    let m = |x: i32, z: i32| {
                        let (ix, iz) = (x - a[0], z - a[1]);
                        ix >= 0 && iz >= 0 && (ix as usize) < sx && (iz as usize) < sz && yes[ix as usize + sx * iz as usize]
                    };
                    // Steep ground makes the box tall: halve it until it is
                    // one a brush can take, and leave out what the mask does.
                    let mut boxes = vec![(lo, hi)];
                    while let Some((lo, hi)) = boxes.pop() {
                        let (gl, gh) = grid.range(lo, hi);
                        let (w, d) = (hi[0] - lo[0], hi[1] - lo[1]);
                        let voxels = (w / VOXEL + 2.0) * (d / VOXEL + 2.0) * ((gh - gl + depth + 2.0) / VOXEL + 2.0);
                        if voxels > crate::bake::MAX_TEXTURE_VOXELS as f64 && w.max(d) > 1.0 {
                            // On whole voxels, so the halves share no column.
                            let k = usize::from(d > w);
                            let mid = ((lo[k] + hi[k]) / 2.0).round();
                            if mid > lo[k] && mid < hi[k] {
                                let (mut a, mut b) = (hi, lo);
                                a[k] = mid;
                                b[k] = mid;
                                boxes.push((b, hi));
                                boxes.push((lo, a));
                                continue;
                            }
                        }
                        let ix = |v: f64, k: usize| ((v / VOXEL).floor() as i32 - a[k]).max(0) as usize;
                        let any = (ix(lo[1], 1)..ix(hi[1], 1).max(ix(lo[1], 1) + 1).min(sz))
                            .any(|z| yes[z * sx + ix(lo[0], 0).min(sx)..z * sx + (ix(hi[0], 0) + 1).min(sx)].contains(&true));
                        if any {
                            out.extend(self.texture_bake_masked(&f, &tex(lo, hi), Some(&m))?);
                        }
                    }
                }
                Output::Scatter {
                    mask,
                    prefabs,
                    density,
                    spacing,
                    max_slope,
                    turn,
                    sink,
                } => {
                    let sc = Scatter {
                        prefabs: prefabs.clone(),
                        min: lo,
                        max: hi,
                        density: *density,
                        spacing: *spacing,
                        max_slope: *max_slope,
                        on: Vec::new(),
                        heights: None,
                        turn: *turn,
                        sink: *sink,
                        seed: run.seed.wrapping_add(i as u32 * 7919).wrapping_add(part),
                    };
                    let cell = std::cell::RefCell::new(Vec::new());
                    let m = |x: f64, z: f64, y: f64, slope: f64| {
                        let mut v = cell.borrow_mut();
                        let h = Here { x, z, height: y, slope };
                        c.eval(&h, &mut v);
                        c.input(mask, &v).clamp(0.0, 1.0)
                    };
                    out.extend(self.scatter_bake_masked(&f, &sc, Some(&m))?);
                }
            }
        }
        Ok(out)
    }

    /// Move the ground of an area by `amount(x, z, scratch)` metres, in
    /// 8 m tiles. A tile reads and changes only its own columns, so tiles
    /// are worked out side by side and stored in order.
    fn raise_bake(
        &self,
        grid: &GroundGrid,
        lo: [f64; 2],
        hi: [f64; 2],
        material: Option<u16>,
        amount: &(dyn Fn(f64, f64, &mut Vec<f64>) -> f64 + Sync),
    ) -> ApiResult<Vec<StoredOp>> {
        const TILE: i32 = 128;
        let a = [(lo[0] / VOXEL).floor() as i32, (lo[1] / VOXEL).floor() as i32];
        let b = [(hi[0] / VOXEL).ceil() as i32, (hi[1] / VOXEL).ceil() as i32];
        let mut tiles = Vec::new();
        for tz in (a[1]..b[1]).step_by(TILE as usize) {
            for tx in (a[0]..b[0]).step_by(TILE as usize) {
                tiles.push((tx, tz, (b[0] - tx).min(TILE), (b[1] - tz).min(TILE)));
            }
        }
        // On a cliff a tile is very tall: cut it smaller until its block
        // is one a model can hold.
        let mut k = 0;
        while k < tiles.len() {
            let (tx, tz, sx, sz) = tiles[k];
            let (gl, gh) = grid.range(
                [tx as f64 * VOXEL, tz as f64 * VOXEL],
                [(tx + sx) as f64 * VOXEL, (tz + sz) as f64 * VOXEL],
            );
            let rows = ((gh - gl + 2.0 * MAX_RAISE_M) / VOXEL) as usize + 34;
            if (sx * sz) as usize * rows > voxel_gen::MAX_MODEL_VOXELS && sx.max(sz) > 16 {
                let (hx, hz) = ((sx / 2).max(8).min(sx), (sz / 2).max(8).min(sz));
                tiles[k] = (tx, tz, hx, hz);
                for (x, z, w, d) in [
                    (tx + hx, tz, sx - hx, hz),
                    (tx, tz + hz, hx, sz - hz),
                    (tx + hx, tz + hz, sx - hx, sz - hz),
                ] {
                    if w > 0 && d > 0 {
                        tiles.push((x, z, w, d));
                    }
                }
            } else {
                k += 1;
            }
        }
        let (_, source, edits) = self.world_source()?;
        let mut ops = Vec::new();
        let threads = crate::par::threads();
        let liquids = self.liquids();
        for batch in tiles.chunks(threads * 2) {
            let baked = crate::par::map_on(threads, batch.len(), |i| {
                raise_tile(&source, grid, material, amount, liquids, batch[i])
            });
            for stamp in baked {
                for (model, origin) in stamp? {
                    let (hash, _) = self.models.put_prepared(model)?;
                    let op = StoredOp::Stamp {
                        model: hash,
                        origin,
                        turns: 0,
                        mirror: false,
                        carve_air: true,
                    };
                    edits.push(op.to_edit(&self.models)?);
                    ops.push(op);
                }
            }
        }
        Ok(ops)
    }

    /// One node's values over an area as a grid (row-major, z rows), for
    /// pictures; also the node's lowest and highest value.
    pub fn graph_sample(&self, run: &GraphRun, node: Option<&str>, cells: usize) -> ApiResult<(Vec<f64>, usize, usize, f64, f64)> {
        let (c, lo, hi) = self.graph_prepare("graph", run)?;
        let target = match node {
            Some(n) => c.node_index(n).ok_or_else(|| ApiError::invalid("node", format!("no node '{n}'")))?,
            None => c
                .nodes
                .len()
                .checked_sub(1)
                .ok_or_else(|| ApiError::invalid("node", "the graph has no nodes"))?,
        };
        let side = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(1.0);
        let cell = side / cells.clamp(8, 512) as f64;
        let nx = ((hi[0] - lo[0]) / cell).ceil().max(1.0) as usize;
        let nz = ((hi[1] - lo[1]) / cell).ceil().max(1.0) as usize;
        let grid = self.ground_grid(lo, hi, (cell * 2.0).clamp(1.0, 4.0))?;
        let mut vals = Vec::new();
        let mut out = Vec::with_capacity(nx * nz);
        let (mut a, mut b) = (f64::MAX, f64::MIN);
        for z in 0..nz {
            for x in 0..nx {
                let (wx, wz) = (lo[0] + (x as f64 + 0.5) * cell, lo[1] + (z as f64 + 0.5) * cell);
                c.eval(&grid.here(wx, wz), &mut vals);
                let v = vals[target];
                a = a.min(v);
                b = b.max(v);
                out.push(v);
            }
        }
        Ok((out, nx, nz, a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(json: serde_json::Value) -> Graph {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn compile_orders_and_evaluates() {
        let gr = g(serde_json::json!({
            "nodes": {
                "steep": {"type": "remap", "in": "s", "from": [20, 40]},
                "s": {"type": "slope"},
                "high": {"type": "threshold", "in": "h", "at": 100, "soft": 5},
                "h": {"type": "height"},
                "both": {"type": "mul", "a": "steep", "b": "high"},
                "road": {"type": "distance", "points": [[0, 0], [10, 0]]}
            },
            "outputs": [{"type": "paint", "mask": "both", "materials": [{"material": "rock"}]}]
        }));
        let c = gr.compile(0).unwrap();
        let mut v = Vec::new();
        c.eval(
            &Here {
                x: 5.0,
                z: 3.0,
                height: 120.0,
                slope: 30.0,
            },
            &mut v,
        );
        assert!((c.input(&Input::Node("steep".into()), &v) - 0.5).abs() < 1e-9);
        assert_eq!(c.input(&Input::Node("high".into()), &v), 1.0);
        assert!((c.input(&Input::Node("both".into()), &v) - 0.5).abs() < 1e-9);
        assert!((c.input(&Input::Node("road".into()), &v) - 3.0).abs() < 1e-9);
    }

    #[test]
    fn loops_and_unknown_names_are_refused() {
        let e = g(serde_json::json!({
            "nodes": {"a": {"type": "add", "a": "b", "b": 1}, "b": {"type": "mul", "a": "a"}},
            "outputs": [{"type": "raise", "amount": "a"}]
        }))
        .compile(0)
        .unwrap_err();
        assert!(e.message.contains("loop"), "{}", e.message);
        let e = g(serde_json::json!({
            "nodes": {"a": {"type": "add", "a": "nope", "b": 1}},
            "outputs": [{"type": "raise", "amount": "a"}]
        }))
        .compile(0)
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("nodes.a"));
        let e = g(serde_json::json!({
            "nodes": {"a": {"type": "noise"}},
            "outputs": [{"type": "raise", "amount": "zzz"}]
        }))
        .compile(0)
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("outputs[0]"));
    }

    #[test]
    fn noise_fills_the_range_and_seeds_differ() {
        let gr = g(serde_json::json!({
            "nodes": {"n": {"type": "noise", "scale": 5, "octaves": 3}},
            "outputs": [{"type": "raise", "amount": "n"}]
        }));
        let (a, b) = (gr.compile(0).unwrap(), gr.compile(1).unwrap());
        let (mut lo, mut hi, mut diff) = (1.0f64, 0.0f64, 0);
        let (mut va, mut vb) = (Vec::new(), Vec::new());
        for i in 0..400 {
            let h = Here {
                x: (i % 20) as f64 * 1.7,
                z: (i / 20) as f64 * 1.7,
                ..Default::default()
            };
            a.eval(&h, &mut va);
            b.eval(&h, &mut vb);
            lo = lo.min(va[0]);
            hi = hi.max(va[0]);
            diff += ((va[0] - vb[0]).abs() > 0.05) as i32;
        }
        assert!(lo < 0.2 && hi > 0.8, "{lo} {hi}");
        assert!(diff > 100);
    }
}
