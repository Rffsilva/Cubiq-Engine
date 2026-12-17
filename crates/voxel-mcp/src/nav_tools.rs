//! Navigation over MCP: paths a character would walk, maps of where
//! characters can stand, and sight lines. The same code the game server
//! uses for `game.walk_to` and `game.can_see`.

use glam::DVec3;
use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_sim::nav::{self, NavParams, NavPath};

use crate::image as im;
use crate::render_tools::{rel, save};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

/// Most squares an MCP path search may look at.
const MAX_NODES: usize = 200_000;

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct NavOptions {
    /// Squares the search may look at before giving up (default 6000,
    /// at most 200000). Raise it for long paths.
    #[serde(default)]
    pub max_nodes: Option<usize>,
    /// False: never jump onto ledges (default true: up to about 0.85 m).
    #[serde(default)]
    pub jump: Option<bool>,
    /// Deepest drop to walk off, metres (default 3).
    #[serde(default)]
    pub max_drop: Option<f64>,
}

impl NavOptions {
    fn params(&self) -> Result<NavParams, ApiError> {
        let mut p = NavParams::default();
        if let Some(n) = self.max_nodes {
            if n == 0 || n > MAX_NODES {
                return Err(ApiError::invalid("max_nodes", format!("1 to {MAX_NODES}")));
            }
            p.max_nodes = n;
        }
        if self.jump == Some(false) {
            p.jump_up = 0.0;
        }
        if let Some(d) = self.max_drop {
            if !(0.0..=20.0).contains(&d) {
                return Err(ApiError::invalid("max_drop", "0 to 20 metres"));
            }
            p.max_drop = d;
        }
        Ok(p)
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NavPathArgs {
    /// Start, feet position [x, y, z] metres (moved to the nearest floor
    /// within a few metres).
    pub from: [f64; 3],
    /// Goal, the same way.
    pub to: [f64; 3],
    #[serde(flatten)]
    pub options: NavOptions,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NavPathResult {
    #[serde(flatten)]
    pub path: NavPath,
    /// Straight-line distance from start to goal, metres.
    pub straight: f64,
    /// How far the end is from the goal (0 when complete).
    pub short_by: f64,
    pub millis: f64,
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NavMapArgs {
    /// Corners of the area, [x, z] metres (at most 256 m a side).
    pub min: [f64; 2],
    pub max: [f64; 2],
    /// Height to look around, metres. Default: the ground under each
    /// square (the open terrain). Give a floor height to map one storey
    /// of a building, a cave or a bridge: floors within `range` of it count.
    #[serde(default)]
    pub y: Option<f64>,
    /// Metres up and down from y to look for floors (default 3, at most 64).
    #[serde(default)]
    pub range: Option<f64>,
    /// Square size, metres (default: 0.5, or larger so the map is at most
    /// 160 squares a side).
    #[serde(default)]
    pub cell: Option<f64>,
    /// Also find and draw a path between these two points [x, y, z].
    #[serde(default)]
    pub from: Option<[f64; 3]>,
    #[serde(default)]
    pub to: Option<[f64; 3]>,
    #[serde(flatten)]
    pub options: NavOptions,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NavMap {
    /// Saved PNG, relative to the project folder.
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub cell: f64,
    /// Share of the squares a character can stand in, 0..1.
    pub walkable: f64,
    /// Lowest and highest floor found, metres.
    pub floor_min: Option<f64>,
    pub floor_max: Option<f64>,
    /// The path, when from and to were given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<NavPath>,
    pub notes: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NavSightArgs {
    /// Eye positions [x, y, z] metres (a standing character's eyes are
    /// 1.62 m above its feet).
    pub from: [f64; 3],
    pub to: [f64; 3],
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NavSight {
    pub clear: bool,
    pub distance: f64,
    /// The first solid voxel in the way, when blocked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_at: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<String>,
}

/// Dark blue (low) to yellow (high), like graph_preview.
fn ramp(t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let stops = [
        [30.0, 60.0, 120.0],
        [40.0, 130.0, 140.0],
        [100.0, 190.0, 90.0],
        [245.0, 225.0, 90.0],
    ];
    let f = t * 3.0;
    let i = (f.floor() as usize).min(2);
    let k = f - i as f64;
    let (a, b) = (stops[i], stops[i + 1]);
    [0, 1, 2].map(|c| (a[c] + (b[c] - a[c]) * k) as u8)
}

fn path_notes(p: &NavPath, to: DVec3) -> (f64, Vec<String>) {
    let end = DVec3::from_array(p.points.last().map_or([0.0; 3], |w| w.pos));
    let short = if p.complete { 0.0 } else { (end - to).length() };
    let mut notes = Vec::new();
    if !p.complete {
        notes.push(format!(
            "no full path: it ends {short:.1} m from the goal after looking at {} squares (raise max_nodes if the way is long, or check with nav_map)",
            p.explored
        ));
    }
    let jumps = p.points.iter().filter(|w| w.jump).count();
    if jumps > 0 {
        notes.push(format!("{jumps} jump(s) onto ledges"));
    }
    (short, notes)
}

#[tool_router(router = nav_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "The path a character would walk from one place to another in the open world (around walls, up steps, jumping onto ledges up to ~0.85 m, dropping up to 3 m), the same search game scripts use with game.walk_to. Returns corner points (feet positions; \"jump\" marks a jump), length, and whether it reaches the goal (if not, it ends as close as it got). To see it, pass the points as render_view markers, or use nav_map.",
        annotations(read_only_hint = true)
    )]
    async fn nav_path(&self, ct: CancellationToken, Parameters(a): Parameters<NavPathArgs>) -> Result<Json<NavPathResult>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let p = a.options.params()?;
            let mut w = s.sim_world()?;
            let t = std::time::Instant::now();
            let from = DVec3::from_array(a.from);
            let to = DVec3::from_array(a.to);
            let path = nav::find_path(&mut w, &p, from, to).map_err(|e| ApiError::invalid("from/to", e.to_string()))?;
            let millis = t.elapsed().as_secs_f64() * 1000.0;
            let (short_by, notes) = path_notes(&path, to);
            Ok(NavPathResult {
                path,
                straight: (to - from).length(),
                short_by,
                millis,
                notes,
            })
        })
        .await
    }

    #[tool(
        description = "A top-down map of where a character can stand over an area: coloured squares are floor (blue low to yellow high, by the floor height), dark squares are not (walls, water-free gaps, too low a ceiling, holes). North (-z) is at the top. Give from and to to draw the path between them too (white line, green start, red goal). Use it to check a level is walkable, find blocked doorways and stairs that need a jump, and plan where AI characters can go.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<NavMap>()
    )]
    async fn nav_map(&self, ct: CancellationToken, Parameters(a): Parameters<NavMapArgs>) -> Result<CallToolResult, ToolError> {
        let _ = ct;
        let go = self.session_call(move |s| {
            let mut p = a.options.params()?;
            let (x0, x1) = (a.min[0].min(a.max[0]), a.min[0].max(a.max[0]));
            let (z0, z1) = (a.min[1].min(a.max[1]), a.min[1].max(a.max[1]));
            let side = (x1 - x0).max(z1 - z0);
            if !(side > 0.0 && side <= 256.0) {
                return Err(ApiError::invalid("min/max", "the area must be 0 to 256 m a side"));
            }
            let range = a.range.unwrap_or(3.0);
            if !(0.0..=64.0).contains(&range) {
                return Err(ApiError::invalid("range", "0 to 64 metres"));
            }
            let cell = match a.cell {
                Some(c) if (0.125..=8.0).contains(&c) => c,
                Some(_) => return Err(ApiError::invalid("cell", "0.125 to 8 metres")),
                None => (side / 160.0).max(0.5),
            };
            // Square centres, for the ground heights.
            let nx = (((x1 - x0) / cell).ceil().max(1.0) as usize).min(512);
            let nz = (((z1 - z0) / cell).ceil().max(1.0) as usize).min(512);
            let ground: Option<Vec<Option<f64>>> = match a.y {
                Some(_) => None,
                None => {
                    let pts: Vec<[f64; 2]> = (0..nz)
                        .flat_map(|j| (0..nx).map(move |i| [x0 + (i as f64 + 0.5) * cell, z0 + (j as f64 + 0.5) * cell]))
                        .collect();
                    let c = voxel_api::Cancel::new(None);
                    let mut g = Vec::with_capacity(pts.len());
                    for part in pts.chunks(256) {
                        g.extend(s.ground_height(part, &c)?.into_iter().map(|g| g.height));
                    }
                    Some(g)
                }
            };
            let mut w = s.sim_world()?;
            let route = match (a.from, a.to) {
                (Some(f), Some(t)) => Some(
                    nav::find_path(&mut w, &p, DVec3::from_array(f), DVec3::from_array(t))
                        .map_err(|e| ApiError::invalid("from/to", e.to_string()))?,
                ),
                (None, None) => None,
                _ => return Err(ApiError::invalid("from/to", "give both or neither")),
            };
            p.cell = cell;
            let mut k = 0;
            let mut near = |_: f64, _: f64| {
                k += 1;
                match &ground {
                    Some(g) => g.get(k - 1).copied().flatten(),
                    None => a.y,
                }
            };
            let m = nav::walk_map_with(&mut w, &p, [x0, z0], [x1, z1], &mut near, range);
            let heights: Vec<f64> = m.floor.iter().flatten().copied().collect();
            let lo = heights.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = heights.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let px = (640 / m.width.max(m.depth)).clamp(2, 16) as u32;
            let (iw, ih) = (m.width as u32 * px, m.depth as u32 * px);
            let mut img = im::blank(iw, ih, [28, 22, 26]);
            for j in 0..m.depth {
                for i in 0..m.width {
                    if let Some(f) = m.floor[j * m.width + i] {
                        let t = if hi > lo { (f - lo) / (hi - lo) } else { 0.5 };
                        // A thin dark border shows the squares.
                        let b = if px >= 6 { 1 } else { 0 };
                        im::fill_rect(
                            &mut img,
                            (i as u32 * px) as i32 + b,
                            (j as u32 * px) as i32 + b,
                            px as i32 - b,
                            px as i32 - b,
                            ramp(t),
                            1.0,
                        );
                    }
                }
            }
            let to_px = |x: f64, z: f64| (((x - x0) / cell * px as f64) as i32, ((z - z0) / cell * px as f64) as i32);
            let mut notes = vec![format!(
                "x {x0:.0}..{x1:.0} grows to the right, z {z0:.0}..{z1:.0} downwards; squares are {cell} m; floors within {range} m of {}",
                a.y.map_or("the ground".to_string(), |y| format!("y {y:.2}"))
            )];
            if let Some(r) = &route {
                for seg in r.points.windows(2) {
                    let a = to_px(seg[0].pos[0], seg[0].pos[2]);
                    let b = to_px(seg[1].pos[0], seg[1].pos[2]);
                    im::line(&mut img, a, b, [255, 255, 255], 1.0);
                    im::line(&mut img, (a.0 + 1, a.1), (b.0 + 1, b.1), [255, 255, 255], 1.0);
                }
                let dot = |img: &mut voxel_api::render::Image, p: [f64; 3], c: [u8; 3]| {
                    let (x, y) = to_px(p[0], p[2]);
                    im::fill_rect(img, x - 4, y - 4, 9, 9, c, 1.0);
                };
                if let (Some(f), Some(t)) = (a.from, a.to) {
                    dot(&mut img, f, [60, 220, 60]);
                    dot(&mut img, t, [230, 50, 50]);
                    let (_, n) = path_notes(r, DVec3::from_array(t));
                    notes.extend(n);
                }
                notes.push(format!("path {:.1} m, {} points", r.length, r.points.len()));
            }
            if heights.is_empty() {
                notes.push("no floor anywhere: check y and range".into());
            }
            let dir = s.output_dir("renders")?;
            let path = save(&dir, "navmap", &img)?;
            let root = s.project_root()?;
            Ok((
                img.clone(),
                NavMap {
                    path: rel(&root, &path),
                    width: img.width,
                    height: img.height,
                    cell,
                    walkable: heights.len() as f64 / m.floor.len().max(1) as f64,
                    floor_min: heights.first().map(|_| lo),
                    floor_max: heights.first().map(|_| hi),
                    route,
                    notes,
                },
            ))
        });
        let (img, data) = go.await.map_err(ToolError)?;
        crate::render_tools::image_result(&img, &data)
    }

    #[tool(
        description = "Can one point see another: is the straight line between them free of solid voxels? The same test game scripts use with game.can_see (for an entity they use its eyes, 1.62 m above a character's feet). When blocked, says where and by which material.",
        annotations(read_only_hint = true)
    )]
    async fn nav_sight(&self, ct: CancellationToken, Parameters(a): Parameters<NavSightArgs>) -> Result<Json<NavSight>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, cancel, _| {
            let from = DVec3::from_array(a.from);
            let to = DVec3::from_array(a.to);
            let d = (to - from).length();
            let mut w = s.sim_world()?;
            let clear = nav::line_of_sight(&mut w, from, to);
            let (blocked_at, blocked_by) = if clear || d < 1e-9 {
                (None, None)
            } else {
                match s.raycast(a.from, (to - from).to_array(), d, cancel)? {
                    Some(h) => (Some(h.point), Some(h.material_name)),
                    None => (None, None),
                }
            };
            Ok(NavSight {
                clear,
                distance: d,
                blocked_at,
                blocked_by,
            })
        })
        .await
    }
}
