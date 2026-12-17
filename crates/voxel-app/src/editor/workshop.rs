//! Model workshop panel: build one prefab in a world of its own, with
//! symmetry, mirroring and save (see voxel_api::session::workshop).

use voxel_api::EditOp;
use voxel_api::session::workshop::{MirrorAxis, MirrorFrom, WorkshopInfo, WorkshopMirror, WorkshopOpen, mirror_op};
use voxel_egui::egui;

use super::{Action, EditorState};

pub struct WorkshopUi {
    /// Set while the open world is a workshop.
    pub info: Option<WorkshopInfo>,
    /// The world that was open before the workshop, to go back to.
    pub return_world: Option<String>,
    /// Every brush and box edit is repeated on the other side of the box.
    pub sym_x: bool,
    pub sym_z: bool,
    pub new_name: String,
    pub new_size: [i32; 3],
    pub new_detail: u8,
}

impl Default for WorkshopUi {
    fn default() -> Self {
        Self {
            info: None,
            return_world: None,
            sym_x: false,
            sym_z: false,
            new_name: "new-model".into(),
            new_size: [32, 32, 32],
            new_detail: 1,
        }
    }
}

impl WorkshopUi {
    /// The ops plus their mirror images for the symmetry that is on.
    pub fn symmetric(&self, ops: Vec<EditOp>) -> Vec<EditOp> {
        let Some(w) = &self.info else {
            return ops;
        };
        let centre = |axis: MirrorAxis| {
            let i = match axis {
                MirrorAxis::X => 0,
                MirrorAxis::Z => 2,
            };
            (w.box_min[i] + w.box_max[i]) / 2.0
        };
        let mut out = ops;
        for (on, axis) in [(self.sym_x, MirrorAxis::X), (self.sym_z, MirrorAxis::Z)] {
            if on {
                let c = centre(axis);
                let mirrored: Vec<EditOp> = out.iter().filter_map(|o| mirror_op(o, axis, c)).collect();
                out.extend(mirrored);
            }
        }
        out
    }

    /// The build box, metres, for the viewport outline.
    pub fn bounds(&self) -> Option<([f64; 3], [f64; 3])> {
        self.info.as_ref().map(|w| (w.box_min, w.box_max))
    }
}

/// The panel at the top of the Build tab while a workshop is open.
pub fn panel(ui: &mut egui::Ui, st: &mut EditorState) {
    let ws = &mut st.workshop;
    let Some(w) = &ws.info else {
        return;
    };
    let mut actions = Vec::new();
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.heading(format!("Model: {}", w.prefab));
        let r = w.real_size_m;
        ui.label(format!(
            "Box {} x {} x {} voxels, real size {:.2} x {:.2} x {:.2} m",
            w.size[0], w.size[1], w.size[2], r[0], r[1], r[2]
        ));
        if w.detail > 1 {
            ui.weak(format!(
                "Fine voxels ({:.1} cm): shown {}x bigger here.",
                w.model_voxel_m * 100.0,
                w.detail
            ));
        }
        ui.horizontal(|ui| {
            ui.label("Symmetry");
            ui.checkbox(&mut ws.sym_x, "Left/right (X)")
                .on_hover_text("Every brush and box edit is repeated on the other side");
            ui.checkbox(&mut ws.sym_z, "Front/back (Z)");
        });
        ui.horizontal(|ui| {
            ui.label("Mirror half");
            for (axis, from, text, tip) in [
                (
                    MirrorAxis::X,
                    MirrorFrom::Low,
                    "X: low to high",
                    "Copy the -x half onto the +x half",
                ),
                (
                    MirrorAxis::X,
                    MirrorFrom::High,
                    "X: high to low",
                    "Copy the +x half onto the -x half",
                ),
                (
                    MirrorAxis::Z,
                    MirrorFrom::Low,
                    "Z: low to high",
                    "Copy the -z half onto the +z half",
                ),
                (
                    MirrorAxis::Z,
                    MirrorFrom::High,
                    "Z: high to low",
                    "Copy the +z half onto the -z half",
                ),
            ] {
                if ui.small_button(text).on_hover_text(tip).clicked() {
                    actions.push(Action::WorkshopMirror(WorkshopMirror { axis, from }));
                }
            }
        });
        ui.horizontal(|ui| {
            if ui
                .button("Save model")
                .on_hover_text("Save everything in the box as the prefab. Copies already placed stay as they were.")
                .clicked()
            {
                actions.push(Action::WorkshopSave);
            }
            if let Some(back) = &ws.return_world
                && ui.button(format!("Back to {back}")).clicked()
            {
                actions.push(Action::OpenWorld(back.clone()));
            }
        });
    });
    st.actions.extend(actions);
    ui.add_space(6.0);
}

/// "New model" form for the Library tab.
pub fn new_model_form(ui: &mut egui::Ui, st: &mut EditorState) {
    let ws = &mut st.workshop;
    ui.label("Build a new model");
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut ws.new_name).desired_width(140.0));
        egui::ComboBox::from_id_salt("detail")
            .selected_text(detail_label(ws.new_detail))
            .show_ui(ui, |ui| {
                for d in [1u8, 2, 4] {
                    ui.selectable_value(&mut ws.new_detail, d, detail_label(d));
                }
            })
            .response
            .on_hover_text("Finer voxels for small detailed props and moving objects");
    });
    ui.horizontal(|ui| {
        ui.label("Box");
        for v in &mut ws.new_size {
            ui.add(egui::DragValue::new(v).range(4..=256));
        }
        ui.weak("voxels");
    });
    if ui.button("Open workshop").clicked() {
        st.actions.push(Action::WorkshopOpen(WorkshopOpen {
            prefab: ws.new_name.trim().to_string(),
            size: Some(ws.new_size),
            detail: Some(ws.new_detail),
        }));
    }
}

fn detail_label(d: u8) -> &'static str {
    match d {
        2 => "3.1 cm voxels",
        4 => "1.6 cm voxels",
        _ => "6.25 cm voxels",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symmetry_doubles_and_quadruples_edits() {
        let mut ws = WorkshopUi {
            info: Some(WorkshopInfo {
                world: "model-a".into(),
                prefab: "a".into(),
                detail: 1,
                box_min: [-1.0, 0.0, -1.0],
                box_max: [1.0, 2.0, 1.0],
                size: [32, 32, 32],
                model_voxel_m: 0.0625,
                real_size_m: [2.0, 2.0, 2.0],
                created: false,
                hint: String::new(),
            }),
            ..Default::default()
        };
        let op: EditOp = serde_json::from_value(serde_json::json!({
            "op": "carve", "shape": {"kind": "sphere", "center": [0.5, 1, 0.25], "radius": 0.1}
        }))
        .unwrap();
        assert_eq!(ws.symmetric(vec![op.clone()]).len(), 1);
        ws.sym_x = true;
        let two = ws.symmetric(vec![op.clone()]);
        assert_eq!(
            serde_json::to_value(&two[1]).unwrap()["shape"]["center"],
            serde_json::json!([-0.5, 1.0, 0.25])
        );
        ws.sym_z = true;
        assert_eq!(ws.symmetric(vec![op]).len(), 4);
    }
}
