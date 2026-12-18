//! Splines tab: lay a road, path, wall, fence, trench or river along a
//! smooth curve. Points are added where the camera looks; the points and
//! the curve through them are drawn in the world as small markers (like
//! the AI paths tab), and *Build* makes it one undoable edit. Agents use
//! the edit tool's `spline` op and `spline_preview`.

use glam::DVec3;
use voxel_api::spline::{MAX_SPLINE_LENGTH, MAX_SPLINE_POINTS, SplineKind, SplineRun, sample_curve};
use voxel_api::{EditOp, MaterialRef};
use voxel_egui::egui;

use super::paths::Dot;
use super::{Action, EditorState};

pub struct SplinesUi {
    pub points: Vec<[f64; 3]>,
    pub kind: SplineKind,
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub post_spacing: f64,
    /// Empty: the kind's usual material.
    pub material: String,
    /// Empty: none.
    pub edge_material: String,
    pub follow_ground: bool,
    pub closed: bool,
    /// Message from the last button.
    pub status: String,
}

impl Default for SplinesUi {
    fn default() -> Self {
        Self {
            points: Vec::new(),
            kind: SplineKind::Road,
            width: SplineKind::Road.default_width(),
            height: 3.0,
            depth: 1.5,
            post_spacing: 2.0,
            material: String::new(),
            edge_material: String::new(),
            follow_ground: true,
            closed: false,
            status: String::new(),
        }
    }
}

fn label(k: SplineKind) -> &'static str {
    match k {
        SplineKind::Road => "Road",
        SplineKind::Path => "Path",
        SplineKind::Wall => "Wall",
        SplineKind::Fence => "Fence",
        SplineKind::Trench => "Trench",
        SplineKind::River => "River",
    }
}

impl SplinesUi {
    fn closed(&self) -> bool {
        self.closed && self.points.len() >= 3
    }

    /// The curve through the points, a dot's worth apart.
    fn curve(&self) -> Vec<[f64; 3]> {
        sample_curve(&self.points, self.closed(), 0.5)
    }

    /// Length of the curve on the map, metres.
    pub fn length(&self) -> f64 {
        let c = self.curve();
        let mut len: f64 = c.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][2] - w[0][2])).sum();
        if self.closed()
            && let (Some(a), Some(b)) = (c.first(), c.last())
        {
            len += (a[0] - b[0]).hypot(a[2] - b[2]);
        }
        // An empty sum is -0.0, which would show as "-0 m".
        len.max(0.0)
    }

    /// Add a point picked in the world.
    pub fn add(&mut self, p: [f64; 3]) {
        if self.points.len() >= MAX_SPLINE_POINTS {
            self.status = format!("A spline has at most {MAX_SPLINE_POINTS} points. Build this one and start another from its end.");
            return;
        }
        if let Some(l) = self.points.last()
            && (l[0] - p[0]).hypot(l[2] - p[2]) < 0.1
        {
            self.status = "That is the same spot as the last point. Look somewhere else first.".into();
            return;
        }
        self.points.push(p);
        self.status = format!("Point {} at {:.1}, {:.1}, {:.1}.", self.points.len(), p[0], p[1], p[2]);
    }

    /// The edit op for the current points and settings.
    pub fn op(&self) -> SplineRun {
        let name = |s: &str| (!s.is_empty()).then(|| MaterialRef::Name(s.to_string()));
        let k = self.kind;
        SplineRun {
            points: self.points.clone(),
            kind: k,
            width: Some(self.width),
            height: matches!(k, SplineKind::Wall | SplineKind::Fence).then_some(self.height),
            depth: matches!(k, SplineKind::Trench | SplineKind::River).then_some(self.depth),
            material: name(&self.material),
            edge_material: name(&self.edge_material),
            follow_ground: self.follow_ground,
            closed: self.closed(),
            post_spacing: (k == SplineKind::Fence).then_some(self.post_spacing),
        }
    }

    /// Markers for the points (tall red stacks, the first green), the
    /// curve (yellow) and, for wide kinds, both edges (blue).
    pub fn dots(&self) -> Vec<Dot> {
        let mut out = Vec::new();
        for (i, p) in self.points.iter().enumerate() {
            let mat = if i == 0 { "grass" } else { "brick_red" };
            for k in 0..5 {
                out.push((DVec3::from_array(*p) + DVec3::Y * (0.15 + k as f64 * 0.3), 0.2, mat));
            }
        }
        let c = self.curve();
        if c.len() < 2 {
            return out;
        }
        let half = self.width * 0.5;
        let n = c.len();
        for i in 0..n {
            let p = DVec3::from_array(c[i]);
            out.push((p + DVec3::Y * 0.15, 0.12, "placed"));
            if half < 0.75 || i % 2 != 0 {
                continue;
            }
            // Across the curve, flat on the map.
            let (a, b) = (DVec3::from_array(c[i.saturating_sub(1)]), DVec3::from_array(c[(i + 1).min(n - 1)]));
            let along = DVec3::new(b.x - a.x, 0.0, b.z - a.z);
            if along.length() < 1e-6 {
                continue;
            }
            let side = DVec3::new(-along.z, 0.0, along.x).normalize() * half;
            out.push((p + side + DVec3::Y * 0.15, 0.1, "lattice_b"));
            out.push((p - side + DVec3::Y * 0.15, 0.1, "lattice_b"));
        }
        out
    }
}

/// A material by name, with a first choice that means "none given".
fn material_combo(ui: &mut egui::Ui, salt: &str, none: &str, names: &[String], value: &mut String) {
    let shown = if value.is_empty() { none.to_string() } else { value.clone() };
    egui::ComboBox::from_id_salt(salt).selected_text(shown).show_ui(ui, |ui| {
        ui.selectable_value(value, String::new(), none);
        for n in names {
            ui.selectable_value(value, n.clone(), n);
        }
    });
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    let names: Vec<String> = st.materials.iter().map(|m| m.name.clone()).collect();
    let has_water = names.iter().any(|n| n == "water");
    let s = &mut st.splines;
    let mut actions = Vec::new();
    ui.horizontal_wrapped(|ui| {
        ui.label("Splines: roads, paths, walls, fences, trenches and rivers along a smooth curve.");
        ui.weak("Point the middle of the view at the ground and press Add point here; repeat along the route, then Build.");
    });
    ui.horizontal(|ui| {
        if ui.button("Add point here").clicked() {
            actions.push(Action::SplinePick);
        }
        if ui.add_enabled(!s.points.is_empty(), egui::Button::new("Undo last point")).clicked() {
            s.points.pop();
            s.status = format!("{} point(s) left.", s.points.len());
        }
        if ui.add_enabled(!s.points.is_empty(), egui::Button::new("Clear")).clicked() {
            s.points.clear();
            s.status.clear();
        }
        let length = s.length();
        let ready = s.points.len() >= 2 && length <= MAX_SPLINE_LENGTH;
        let build = ui
            .add_enabled(ready, egui::Button::new(format!("Build {}", label(s.kind).to_lowercase())))
            .on_disabled_hover_text(if s.points.len() < 2 {
                "Add at least two points".to_string()
            } else {
                format!("Too long: one spline builds up to {MAX_SPLINE_LENGTH:.0} m. Remove points and build it in parts.")
            });
        if build.clicked() {
            let what = format!("{} {:.0} m long", label(s.kind).to_lowercase(), length);
            actions.push(Action::Edit(vec![EditOp::Spline(s.op())], what.clone()));
            s.status = format!("Building a {what}. Not right? Press Ctrl+Z, change the settings and Build again; Clear to start another.");
        }
        ui.label(format!("{} point(s), {:.0} m", s.points.len(), length));
    });
    ui.horizontal(|ui| {
        ui.label("Kind");
        let before = s.kind;
        egui::ComboBox::from_id_salt("spline kind")
            .selected_text(label(s.kind))
            .show_ui(ui, |ui| {
                for k in SplineKind::ALL {
                    ui.selectable_value(&mut s.kind, k, label(k));
                }
            });
        if s.kind != before {
            // Each kind starts from its own usual size and material.
            s.width = s.kind.default_width();
            s.height = if s.kind == SplineKind::Fence { 1.2 } else { 3.0 };
            s.material.clear();
            s.edge_material.clear();
        }
        let (lo, hi, what) = match s.kind {
            SplineKind::Wall => (0.125, 8.0, "thick "),
            SplineKind::Fence => (0.125, 1.0, "posts "),
            _ => (0.5, 16.0, "wide "),
        };
        s.width = s.width.clamp(lo, hi);
        ui.add(
            egui::DragValue::new(&mut s.width)
                .range(lo..=hi)
                .speed(0.05)
                .prefix(what)
                .suffix(" m"),
        );
        match s.kind {
            SplineKind::Wall | SplineKind::Fence => {
                let (lo, hi) = if s.kind == SplineKind::Wall { (0.25, 16.0) } else { (0.5, 4.0) };
                s.height = s.height.clamp(lo, hi);
                ui.add(
                    egui::DragValue::new(&mut s.height)
                        .range(lo..=hi)
                        .speed(0.05)
                        .prefix("high ")
                        .suffix(" m"),
                );
            }
            SplineKind::Trench | SplineKind::River => {
                ui.add(
                    egui::DragValue::new(&mut s.depth)
                        .range(0.25..=8.0)
                        .speed(0.05)
                        .prefix("deep ")
                        .suffix(" m"),
                );
            }
            _ => {}
        }
        if s.kind == SplineKind::Fence {
            ui.add(
                egui::DragValue::new(&mut s.post_spacing)
                    .range(0.5..=16.0)
                    .speed(0.05)
                    .prefix("a post every ")
                    .suffix(" m"),
            );
        }
        ui.checkbox(&mut s.follow_ground, "follow the ground")
            .on_hover_text("Off: the curve runs straight between the heights of the points you picked (bridges, ramps)");
        ui.add_enabled(s.points.len() >= 3, egui::Checkbox::new(&mut s.closed, "loop"))
            .on_hover_text("Join the last point back to the first (three or more points)");
    });
    ui.horizontal(|ui| {
        let (main, usual, edge) = match s.kind {
            SplineKind::Road => ("Surface", "asphalt (usual)", Some("Edge strip")),
            SplineKind::Path => ("Surface", "sand (usual)", Some("Edge strip")),
            SplineKind::Wall => ("Wall", "concrete (usual)", Some("Top course")),
            SplineKind::Fence => ("Rails", "bark (usual)", Some("Posts")),
            SplineKind::Trench => ("Lining", "bare ground", None),
            SplineKind::River => ("Water", if has_water { "water (usual)" } else { "none (dry bed)" }, Some("Bed")),
        };
        ui.label(main);
        material_combo(ui, "spline material", usual, &names, &mut s.material);
        if let Some(e) = edge {
            ui.label(e);
            let none = if s.kind == SplineKind::River { "as it is" } else { "same" };
            material_combo(ui, "spline edge", none, &names, &mut s.edge_material);
        }
    });
    if s.kind == SplineKind::River && !has_water && s.material.is_empty() {
        ui.weak("This project has no material named \"water\": the river will be a dry bed. Make a blue material called water in the Look tab, or pick any material above.");
    }
    if !s.status.is_empty() {
        ui.label(&s.status);
    }
    ui.weak("Red posts: your points (green: the first). Yellow dots: the curve. Blue dots: the edges. Roads and paths level the ground under them, cut through bumps and fill dips; one Build is one undo step.");
    st.actions.extend(actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_of_no_points_is_plain_zero() {
        let mut s = SplinesUi::default();
        // Shown as "0 point(s), 0 m", never "-0 m".
        assert_eq!(format!("{:.0}", s.length()), "0");
        s.add([0.0, 40.0, 0.0]);
        assert_eq!(format!("{:.0}", s.length()), "0");
        s.add([10.0, 40.0, 0.0]);
        assert!((s.length() - 10.0).abs() < 0.6, "{}", s.length());
        // The same spot twice is refused with a message.
        s.add([10.0, 41.0, 0.05]);
        assert_eq!(s.points.len(), 2);
        assert!(s.status.contains("same spot"));
    }
}
