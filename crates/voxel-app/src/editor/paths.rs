//! Paths tab: try the navigation AI characters use. Set a start and a goal
//! where the camera looks, find the path a character would walk, and see
//! where characters can stand around a place. Paths and walkable squares
//! are drawn in the world as small markers (one-voxel objects, like
//! particles); nothing is saved.

use glam::DVec3;
use voxel_egui::egui;
use voxel_sim::nav::{NavPath, WalkMap};

use super::{Action, EditorState};

/// Which point "where I look" sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavPoint {
    Start,
    Goal,
    Area,
}

pub struct PathsUi {
    pub start: Option<[f64; 3]>,
    pub goal: Option<[f64; 3]>,
    pub path: Option<NavPath>,
    pub map: Option<WalkMap>,
    /// Message from the last search.
    pub status: String,
    pub jump: bool,
    pub max_nodes: usize,
    /// Half the side of the walkable area shown, metres.
    pub area: f64,
}

impl Default for PathsUi {
    fn default() -> Self {
        Self {
            start: None,
            goal: None,
            path: None,
            map: None,
            status: String::new(),
            jump: true,
            max_nodes: 20_000,
            area: 12.0,
        }
    }
}

/// A marker to draw: position (centre), size in metres, material name.
pub type Dot = (DVec3, f64, &'static str);

impl PathsUi {
    /// Markers for the start, goal, path and walkable squares.
    pub fn dots(&self) -> Vec<Dot> {
        let mut out = Vec::new();
        let up = |p: [f64; 3], h: f64| DVec3::from_array(p) + DVec3::Y * h;
        if let Some(m) = &self.map {
            for j in 0..m.depth {
                for i in 0..m.width {
                    if let Some(f) = m.floor[j * m.width + i] {
                        let x = m.min[0] + (i as f64 + 0.5) * m.cell;
                        let z = m.min[1] + (j as f64 + 0.5) * m.cell;
                        out.push((DVec3::new(x, f + 0.04, z), 0.08, "lattice_b"));
                    }
                }
            }
        }
        if let Some(p) = &self.path {
            for seg in p.points.windows(2) {
                let (a, b) = (DVec3::from_array(seg[0].pos), DVec3::from_array(seg[1].pos));
                let n = ((b - a).length() / 0.25).ceil().max(1.0) as usize;
                let mat = if seg[1].jump { "lattice_a" } else { "placed" };
                for k in 0..n {
                    let t = k as f64 / n as f64;
                    out.push((a.lerp(b, t) + DVec3::Y * 0.1, 0.1, mat));
                }
            }
        }
        for (p, mat) in [(self.start, "grass"), (self.goal, "brick_red")] {
            if let Some(p) = p {
                for k in 0..6 {
                    out.push((up(p, 0.15 + k as f64 * 0.3), 0.2, mat));
                }
            }
        }
        out
    }
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    let p = &mut st.paths;
    let mut actions = Vec::new();
    ui.horizontal_wrapped(|ui| {
        ui.label("AI paths: where a character can walk.");
        ui.weak("Point the camera at the ground (the middle of the view) and press a button.");
    });
    ui.horizontal(|ui| {
        if ui.button("Start here").clicked() {
            actions.push(Action::NavPick(NavPoint::Start));
        }
        if ui.button("Goal here").clicked() {
            actions.push(Action::NavPick(NavPoint::Goal));
        }
        let can = p.start.is_some() && p.goal.is_some();
        if ui.add_enabled(can, egui::Button::new("Find path")).clicked() {
            actions.push(Action::NavFind);
        }
        ui.checkbox(&mut p.jump, "can jump");
        ui.add(
            egui::DragValue::new(&mut p.max_nodes)
                .range(500..=200_000)
                .speed(500.0)
                .prefix("search up to ")
                .suffix(" squares"),
        );
    });
    ui.horizontal(|ui| {
        if ui
            .button("Show walkable here")
            .on_hover_text("Squares a character can stand on around where you look")
            .clicked()
        {
            actions.push(Action::NavPick(NavPoint::Area));
        }
        ui.add(egui::Slider::new(&mut p.area, 4.0..=40.0).text("m around"));
        if ui.button("Clear").clicked() {
            *p = PathsUi {
                jump: p.jump,
                max_nodes: p.max_nodes,
                area: p.area,
                ..Default::default()
            };
        }
    });
    let fmt = |v: Option<[f64; 3]>| v.map_or("-".to_string(), |v| format!("{:.1}, {:.1}, {:.1}", v[0], v[1], v[2]));
    ui.label(format!("start {}   goal {}", fmt(p.start), fmt(p.goal)));
    if !p.status.is_empty() {
        ui.label(&p.status);
    }
    ui.weak("Yellow dots: the path (orange where it jumps). Blue dots: floor a character fits on. Scripts use the same search: game.walk_to, game.follow, game.path, game.can_see.");
    st.actions.extend(actions);
}

/// The text after a search.
pub fn describe(p: &NavPath, millis: f64) -> String {
    let jumps = p.points.iter().filter(|w| w.jump).count();
    let how = if p.complete {
        "reaches the goal"
    } else {
        "does NOT reach the goal (ends as close as it got)"
    };
    format!(
        "Path {:.1} m, {} corners, {jumps} jumps: {how}. Looked at {} squares in {millis:.0} ms.",
        p.length,
        p.points.len(),
        p.explored
    )
}
