//! Procedural graphs over MCP: save, read, list, delete, and a picture of
//! any node over an area before running the graph with the `edit` tool's
//! `graph` op.

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::graph::{Graph, GraphInfo, GraphRun, GraphSource};

use crate::image as im;
use crate::render_tools::{rel, save};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphList {
    pub graphs: Vec<GraphInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GraphName {
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphFile {
    pub name: String,
    pub graph: Graph,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GraphSave {
    /// a-z, 0-9, '-', '_'.
    pub name: String,
    pub graph: Graph,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphDeleted {
    pub deleted: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GraphPreviewArgs {
    /// A saved graph's name, or a graph object.
    pub graph: GraphSource,
    /// Corners of the area, [x, z] metres.
    pub min: [f64; 2],
    pub max: [f64; 2],
    /// Nodes to show, at most 6 (default: every output's mask or amount).
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default)]
    pub seed: u32,
    /// Pixels per tile side (64 to 512, default 256).
    #[serde(default = "tile")]
    pub size: u32,
}

fn tile() -> u32 {
    256
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NodeRange {
    pub node: String,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphPreview {
    /// Saved PNG, relative to the project folder.
    pub path: String,
    pub width: u32,
    pub height: u32,
    /// Each node's lowest and highest value over the area.
    pub ranges: Vec<NodeRange>,
    pub notes: Vec<String>,
}

/// Dark blue (low) to yellow (high).
fn ramp(t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let stops = [[20.0, 24.0, 70.0], [40.0, 110.0, 150.0], [90.0, 180.0, 100.0], [250.0, 230.0, 80.0]];
    let f = t * 3.0;
    let i = (f.floor() as usize).min(2);
    let k = f - i as f64;
    let (a, b) = (stops[i], stops[i + 1]);
    [0, 1, 2].map(|c| (a[c] + (b[c] - a[c]) * k) as u8)
}

#[tool_router(router = graph_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The project's procedural graphs: name, description, node count and outputs.",
        annotations(read_only_hint = true)
    )]
    async fn graph_list(&self, ct: CancellationToken) -> Result<Json<GraphList>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| Ok(GraphList { graphs: s.graph_list()? }))
            .await
    }

    #[tool(
        description = "One saved procedural graph (nodes and parameters), to read or change.",
        annotations(read_only_hint = true)
    )]
    async fn graph_get(&self, ct: CancellationToken, Parameters(a): Parameters<GraphName>) -> Result<Json<GraphFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(GraphFile {
                graph: s.graph_get(&a.name)?,
                name: a.name,
            })
        })
        .await
    }

    #[tool(
        description = "Save a procedural graph: named nodes computing numbers at every point of the ground, and outputs that change the world by them. Nodes (\"type\"): constant{value}, x{}, z{}, height{} (ground m), slope{} (degrees), noise{scale m, octaves, seed} 0..1, distance{points [[x,z],..]} (m to a path), add/sub/mul/min/max{a,b}, abs/invert{in}, remap{in,from,to}, threshold{in,at,soft} 0..1, blend{a,b,t}, terrace{in,step}. Inputs are numbers or node names. Outputs, run in order: raise{amount (m, negative digs), material?}, paint{mask (>0.5), materials [{material,weight}], pattern, scale, depth, only}, scatter{mask (0..1 chance), prefabs [{prefab,weight}], density per 100 m², spacing, max_slope, turn, sink}. Example, a forest thinning out uphill with rock on steep ground: {\"name\":\"woods\",\"graph\":{\"nodes\":{\"s\":{\"type\":\"slope\"},\"steep\":{\"type\":\"threshold\",\"in\":\"s\",\"at\":35,\"soft\":5},\"h\":{\"type\":\"height\"},\"low\":{\"type\":\"remap\",\"in\":\"h\",\"from\":[140,100]},\"n\":{\"type\":\"noise\",\"scale\":25},\"trees\":{\"type\":\"mul\",\"a\":\"low\",\"b\":\"n\"}},\"outputs\":[{\"type\":\"paint\",\"mask\":\"steep\",\"materials\":[{\"material\":\"rock\"}]},{\"type\":\"scatter\",\"mask\":\"trees\",\"prefabs\":[{\"prefab\":\"pine\"}],\"density\":3}]}}. Look with graph_preview, then run it with the edit tool: {\"op\":\"graph\",\"graph\":\"woods\",\"min\":[x,z],\"max\":[x,z]} (one undo step; up to 128 m a side, raise up to 64 m).",
        annotations(idempotent_hint = true)
    )]
    async fn graph_save(&self, ct: CancellationToken, Parameters(a): Parameters<GraphSave>) -> Result<Json<GraphInfo>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| s.graph_save(&a.name, &a.graph)).await
    }

    #[tool(
        description = "Delete a saved graph. What it already made in worlds stays.",
        annotations(destructive_hint = true)
    )]
    async fn graph_delete(&self, ct: CancellationToken, Parameters(a): Parameters<GraphName>) -> Result<Json<GraphDeleted>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.graph_delete(&a.name)?;
            Ok(GraphDeleted { deleted: a.name })
        })
        .await
    }

    #[tool(
        description = "Maps of a graph's nodes over an area, without changing anything: blue is low, yellow high (each map scaled to its own range, listed in the result). Use it to tune masks and amounts before running the graph with the edit tool.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<GraphPreview>()
    )]
    async fn graph_preview(&self, ct: CancellationToken, Parameters(a): Parameters<GraphPreviewArgs>) -> Result<CallToolResult, ToolError> {
        let _ = ct;
        let go = self.session_call(move |s| {
            if !(64..=512).contains(&a.size) {
                return Err(ApiError::invalid("size", "64 to 512"));
            }
            if a.nodes.len() > 6 {
                return Err(ApiError::invalid("nodes", "at most 6"));
            }
            let run = GraphRun {
                graph: a.graph.clone(),
                min: a.min,
                max: a.max,
                seed: a.seed,
            };
            let (c, _, _) = s.graph_prepare("graph", &run)?;
            let mut nodes = a.nodes.clone();
            if nodes.is_empty() {
                for o in &c.outputs {
                    let i = match o {
                        voxel_api::graph::Output::Raise { amount, .. } => amount,
                        voxel_api::graph::Output::Paint { mask, .. } | voxel_api::graph::Output::Scatter { mask, .. } => mask,
                    };
                    if let voxel_api::graph::Input::Node(n) = i
                        && !nodes.contains(n)
                    {
                        nodes.push(n.clone());
                    }
                }
            }
            if nodes.is_empty() {
                return Err(ApiError::invalid("nodes", "name the nodes to show"));
            }
            let mut tiles = Vec::new();
            let mut ranges = Vec::new();
            for n in nodes.iter().take(6) {
                let (v, nx, nz, lo, hi) = s.graph_sample(&run, Some(n), a.size as usize / 2)?;
                let scale = a.size as f64 / nx.max(nz) as f64;
                let (w, h) = ((nx as f64 * scale).round() as u32, (nz as f64 * scale).round() as u32);
                let mut img = im::blank(w.max(1), h.max(1), [0, 0, 0]);
                for py in 0..img.height {
                    for px in 0..img.width {
                        let x = ((px as f64 / scale) as usize).min(nx - 1);
                        // North (-z) at the top, like render_map.
                        let z = ((py as f64 / scale) as usize).min(nz - 1);
                        let t = if hi > lo { (v[x + nx * z] - lo) / (hi - lo) } else { 0.5 };
                        let c = ramp(t);
                        let i = ((py * img.width + px) * 4) as usize;
                        img.rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                    }
                }
                tiles.push((img, format!("{n} {lo:.2}..{hi:.2}")));
                ranges.push(NodeRange {
                    node: n.clone(),
                    min: lo,
                    max: hi,
                });
            }
            let sheet = im::contact_sheet(&tiles, (tiles.len() as u32).min(3));
            let dir = s.output_dir("renders")?;
            let path = save(&dir, "graph", &sheet)?;
            let root = s.project_root()?;
            Ok((
                sheet.clone(),
                GraphPreview {
                    path: rel(&root, &path),
                    width: sheet.width,
                    height: sheet.height,
                    ranges,
                    notes: vec![format!(
                        "area x {:.0}..{:.0}, z {:.0}..{:.0}; x grows to the right, z downwards",
                        a.min[0].min(a.max[0]),
                        a.min[0].max(a.max[0]),
                        a.min[1].min(a.max[1]),
                        a.min[1].max(a.max[1])
                    )],
                },
            ))
        });
        let (img, data) = go.await.map_err(ToolError)?;
        crate::render_tools::image_result(&img, &data)
    }
}
