//! Splines over MCP: a top-down picture and the numbers of a road, wall,
//! fence, trench or river before it is built with the `edit` tool's
//! `spline` op.

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::spline::{ROAD_STEEP_PERCENT, SplineKind, SplineRun};

use crate::image as im;
use crate::render_tools::{rel, save};
use crate::tools::{ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SplinePreviewArgs {
    /// The spline, with the same fields as the edit tool's `spline` op
    /// (without "op"): points, kind, width, height, depth, material,
    /// edge_material, follow_ground, closed, post_spacing.
    pub spline: SplineRun,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SplinePreview {
    /// Saved PNG, relative to the project folder.
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub kind: SplineKind,
    /// Length along the curve, metres.
    pub length_m: f64,
    /// Full width built, metres.
    pub width_m: f64,
    /// Steepest metre along the built surface, percent (10 = 1 m up per
    /// 10 m along), and where it is.
    pub steepest_slope_percent: f64,
    pub steepest_at: [f64; 3],
    /// Total metres climbed and dropped, first point to last.
    pub climb_m: f64,
    pub drop_m: f64,
    /// Lowest and highest point of the built surface, metres.
    pub lowest_m: f64,
    pub highest_m: f64,
    /// Deepest cut into the ground and highest fill over it along the
    /// centre line, metres.
    pub deepest_cut_m: f64,
    pub highest_fill_m: f64,
    /// Ground covered by the strip itself, square metres.
    pub area_m2: f64,
    /// Ground that may change, with the blended edges, square metres.
    pub area_changed_m2: f64,
    /// Corners [x, z] of everything that may change.
    pub min: [f64; 2],
    pub max: [f64; 2],
    /// Problems worth fixing before building.
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
}

/// Ground heights: dark (low) to light (high) grey-green.
fn ground_colour(t: f64) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let (a, b) = ([34.0, 48.0, 40.0], [176.0, 196.0, 160.0]);
    [0, 1, 2].map(|c| (a[c] + (b[c] - a[c]) * t) as u8)
}

fn kind_colour(k: SplineKind) -> [u8; 3] {
    match k {
        SplineKind::Road => [70, 70, 78],
        SplineKind::Path => [222, 196, 130],
        SplineKind::Wall => [200, 90, 70],
        SplineKind::Fence => [150, 100, 60],
        SplineKind::Trench => [110, 70, 40],
        SplineKind::River => [60, 130, 220],
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[tool_router(router = spline_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Look at a spline (road, path, wall, fence, trench or river along a smooth curve) before building it; nothing in the world changes. Returns a top-down map (north, -z, at the top): the ground shaded dark (low) to light (high), the strip in its colour, the blended edges lighter, the centre line white, the control points red and numbered from 0, the steepest spot marked in pink. The JSON gives the length, the steepest slope in percent (a road over about 15% gets a warning), metres climbed and dropped, the deepest cut and highest fill, and the area that would change. Example: {\"spline\":{\"kind\":\"road\",\"points\":[[0,0,0],[20,0,5],[40,0,30]],\"width\":6}}. When it looks right, build it with the edit tool: the same object with \"op\":\"spline\" added.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<SplinePreview>()
    )]
    async fn spline_preview(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<SplinePreviewArgs>,
    ) -> Result<CallToolResult, ToolError> {
        let _ = ct;
        let go = self.session_call(move |s| {
            let plan = s.spline_plan("spline", &a.spline)?;
            // The map: the band and a margin, about 512 pixels across.
            let pad = 4.0;
            let (x0, z0) = (plan.min[0] - pad, plan.min[1] - pad);
            let (x1, z1) = (plan.max[0] + pad, plan.max[1] + pad);
            let side = (x1 - x0).max(z1 - z0);
            let px = (512.0 / side).clamp(1.5, 16.0);
            let (w, h) = ((((x1 - x0) * px).ceil() as u32).max(8), (((z1 - z0) * px).ceil() as u32).max(8));
            let grid = s.ground_grid([x0, z0], [x1, z1], (side / 64.0).clamp(1.0, 4.0))?;
            let (glo, ghi) = grid.range([x0, z0], [x1, z1]);
            let colour = kind_colour(plan.kind);
            let half = plan.width * 0.5;
            let mut img = im::blank(w, h, [0, 0, 0]);
            for py in 0..h {
                for pxi in 0..w {
                    let (x, z) = (x0 + (pxi as f64 + 0.5) / px, z0 + (py as f64 + 0.5) / px);
                    let t = if ghi > glo { (grid.height(x, z) - glo) / (ghi - glo) } else { 0.5 };
                    let g = ground_colour(t);
                    let c = match plan.distance(x, z) {
                        Some(d) if d <= half => colour,
                        Some(_) => [0, 1, 2].map(|i| ((g[i] as u16 * 3 + colour[i] as u16) / 4) as u8),
                        // Thin strips (fences, walls) still show.
                        None => g,
                    };
                    let i = ((py * w + pxi) * 4) as usize;
                    img.rgba[i..i + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
                }
            }
            let to_px = |x: f64, z: f64| (((x - x0) * px) as i32, ((z - z0) * px) as i32);
            let n = plan.samples.len();
            let thin = half * px < 1.5;
            for i in 0..n {
                let j = if i + 1 < n {
                    i + 1
                } else if plan.closed {
                    0
                } else {
                    break;
                };
                let (p, q) = (to_px(plan.samples[i][0], plan.samples[i][2]), to_px(plan.samples[j][0], plan.samples[j][2]));
                if thin {
                    // Narrower than a pixel: draw the strip as a line.
                    im::line(&mut img, (p.0 + 1, p.1), (q.0 + 1, q.1), colour, 1.0);
                    im::line(&mut img, (p.0, p.1 + 1), (q.0, q.1 + 1), colour, 1.0);
                }
                im::line(&mut img, p, q, [255, 255, 255], if thin { 1.0 } else { 0.7 });
            }
            let (steep, at) = plan.steepest();
            if steep > 1.0 {
                let p = to_px(at[0], at[2]);
                im::fill_rect(&mut img, p.0 - 3, p.1 - 3, 7, 7, [255, 60, 200], 1.0);
            }
            for (i, c) in a.spline.points.iter().enumerate() {
                let p = to_px(c[0], c[2]);
                im::fill_rect(&mut img, p.0 - 2, p.1 - 2, 5, 5, [230, 40, 40], 1.0);
                im::label(&mut img, p.0 + 5, p.1 - 4, &i.to_string(), 1, [255, 255, 255]);
            }

            let (climb, drop) = plan.climb_and_drop();
            let (area, changed) = plan.area();
            let (mut lowest, mut highest, mut cut, mut fill) = (f64::MAX, f64::MIN, 0.0f64, 0.0f64);
            for (p, g) in plan.samples.iter().zip(&plan.ground) {
                lowest = lowest.min(p[1]);
                highest = highest.max(p[1]);
                cut = cut.max(g - p[1]);
                fill = fill.max(p[1] - g);
            }
            let mut warnings = Vec::new();
            let name = plan.kind.name();
            match plan.kind {
                SplineKind::Road if steep > ROAD_STEEP_PERCENT => warnings.push(format!(
                    "the road is {steep:.0}% steep near x {:.0}, z {:.0} (over {ROAD_STEEP_PERCENT:.0}% feels like a ramp): add points to go round the hill, or lengthen the climb",
                    at[0], at[2]
                )),
                SplineKind::Path if steep > 40.0 => warnings.push(format!(
                    "the path is {steep:.0}% steep near x {:.0}, z {:.0}: characters may struggle; go round, or build steps",
                    at[0], at[2]
                )),
                SplineKind::River if climb > 0.5 && drop > 0.5 => warnings.push(format!(
                    "the river goes up {climb:.1} m and down {drop:.1} m along its way; water looks right only running downhill, so route it along lower ground or use follow_ground false with falling heights"
                )),
                _ => {}
            }
            if plan.kind.shapes_ground() && cut.max(fill) > 3.0 {
                warnings.push(format!(
                    "the {name} cuts up to {cut:.1} m into the ground and stands up to {fill:.1} m over it; if that is not wanted (trees or buildings under the curve count as ground), move the points or clear the way first"
                ));
            }
            let mut notes = plan.notes.clone();
            if plan.kind == SplineKind::River && notes.is_empty() {
                notes.push("the bed is filled with water up to 0.25 m below the banks: characters swim in it, and it does not flow".into());
            }
            notes.push(format!(
                "map x {x0:.0}..{x1:.0} grows to the right, z {z0:.0}..{z1:.0} downwards; {px:.1} pixels per metre"
            ));
            notes.push("build it with the edit tool: the same spline object with \"op\":\"spline\" added (one undo step)".into());
            let dir = s.output_dir("renders")?;
            let path = save(&dir, "spline", &img)?;
            let root = s.project_root()?;
            let data = SplinePreview {
                path: rel(&root, &path),
                width: img.width,
                height: img.height,
                kind: plan.kind,
                length_m: round2(plan.length),
                width_m: plan.width,
                steepest_slope_percent: round2(steep),
                steepest_at: at.map(round2),
                climb_m: round2(climb),
                drop_m: round2(drop),
                lowest_m: round2(lowest),
                highest_m: round2(highest),
                deepest_cut_m: round2(cut),
                highest_fill_m: round2(fill),
                area_m2: area.round(),
                area_changed_m2: changed.round(),
                min: plan.min.map(round2),
                max: plan.max.map(round2),
                warnings,
                notes,
            };
            Ok((img, data))
        });
        let (img, data) = go.await.map_err(ToolError)?;
        crate::render_tools::image_result(&img, &data)
    }
}
