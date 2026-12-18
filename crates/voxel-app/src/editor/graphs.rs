//! Graphs tab: procedural graphs as JSON, saved in `assets/graphs`, run
//! on the selected box. Agents use graph_save, graph_preview and the
//! edit tool's `graph` op for the same.

use voxel_api::EditOp;
use voxel_api::graph::{Graph, GraphInfo, GraphRun, GraphSource};
use voxel_egui::egui;

use super::{Action, EditorState};

#[derive(Default)]
pub struct GraphsUi {
    pub list: Vec<GraphInfo>,
    pub loaded: bool,
    pub open: Option<String>,
    pub text: String,
    pub problem: Option<String>,
    pub seed: u32,
    new_name: String,
}

/// A graph to start from: rock on steep ground, a forest thinning out
/// uphill, and a gentle noise to the land.
pub const EXAMPLE: &str = r#"{
  "description": "bumps, rock on steep ground, trees thinning out uphill",
  "nodes": {
    "n": {"type": "noise", "scale": 12, "octaves": 2},
    "bumps": {"type": "remap", "in": "n", "to": [-0.4, 0.8]},
    "s": {"type": "slope"},
    "steep": {"type": "threshold", "in": "s", "at": 35, "soft": 5},
    "h": {"type": "height"},
    "low": {"type": "remap", "in": "h", "from": [40, 0]},
    "woods": {"type": "noise", "scale": 20, "seed": 3},
    "trees": {"type": "mul", "a": "low", "b": "woods"}
  },
  "outputs": [
    {"type": "raise", "amount": "bumps"},
    {"type": "paint", "mask": "steep", "materials": [{"material": "rock"}, {"material": "moss_rock", "weight": 0.4}], "pattern": "patches"},
    {"type": "scatter", "mask": "trees", "prefabs": [{"prefab": "CHANGE_ME"}], "density": 2, "spacing": 2}
  ]
}"#;

impl GraphsUi {
    pub fn opened(&mut self, name: String, g: &Graph) {
        self.text = serde_json::to_string_pretty(g).unwrap_or_default();
        self.open = Some(name);
        self.problem = None;
    }

    fn parse(&mut self) -> Option<Graph> {
        match serde_json::from_str::<Graph>(&self.text) {
            Ok(g) => match g.compile(0) {
                Ok(_) => {
                    self.problem = None;
                    Some(g)
                }
                Err(e) => {
                    self.problem = Some(e.to_string());
                    None
                }
            },
            Err(e) => {
                self.problem = Some(format!("not a graph: {e}"));
                None
            }
        }
    }
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    if !st.graphs.loaded {
        st.graphs.loaded = true;
        st.actions.push(Action::GraphsRefresh);
    }
    let selection = st.tools.selection;
    let g = &mut st.graphs;
    let mut actions = Vec::new();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(200.0);
            ui.label("Graphs");
            egui::ScrollArea::vertical().id_salt("graph list").max_height(150.0).show(ui, |ui| {
                for i in &g.list {
                    let on = g.open.as_deref() == Some(i.name.as_str());
                    let label = format!("{}  ({})", i.name, i.outputs.join(", "));
                    if ui.selectable_label(on, label).on_hover_text(&i.description).clicked() {
                        actions.push(Action::GraphOpen(i.name.clone()));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut g.new_name).hint_text("new name").desired_width(110.0));
                if ui.button("New").on_hover_text("Start from an example graph").clicked() && !g.new_name.trim().is_empty() {
                    g.open = Some(g.new_name.trim().to_string());
                    g.text = EXAMPLE.to_string();
                    g.problem = None;
                    g.new_name.clear();
                }
            });
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(name) = g.open.clone() else {
                ui.weak("Pick a graph, or name a new one. A graph computes numbers over the ground (noise, height, slope, distance to a path) and uses them to raise, paint and scatter. Select a box with the Select tool, then Run.");
                return;
            };
            ui.horizontal(|ui| {
                ui.strong(&name);
                if ui.button("Check").clicked() && g.parse().is_some() {
                    g.problem = Some("looks right".into());
                }
                if ui.button("Save").clicked()
                    && let Some(graph) = g.parse()
                {
                    actions.push(Action::GraphSave(name.clone(), graph));
                }
                ui.label("seed");
                ui.add(egui::DragValue::new(&mut g.seed));
                let run = ui
                    .add_enabled(selection.is_some(), egui::Button::new("Run on selection"))
                    .on_disabled_hover_text("Select a box first (Select tool, V)");
                if run.clicked()
                    && let (Some((lo, hi)), Some(graph)) = (selection, g.parse())
                {
                    let op = EditOp::Graph(GraphRun {
                        graph: GraphSource::Inline(Box::new(graph)),
                        min: [lo.x, lo.z],
                        max: [hi.x, hi.z],
                        seed: g.seed,
                    });
                    actions.push(Action::Edit(vec![op], format!("graph {name} over {:.0} x {:.0} m", hi.x - lo.x, hi.z - lo.z)));
                }
                if ui.button("Delete").clicked() {
                    actions.push(Action::GraphDelete(name.clone()));
                }
            });
            if let Some(p) = &g.problem {
                let col = if p == "looks right" {
                    egui::Color32::from_rgb(120, 220, 120)
                } else {
                    egui::Color32::from_rgb(240, 120, 100)
                };
                ui.colored_label(col, p);
            }
            egui::ScrollArea::vertical().id_salt("graph text").show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut g.text)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(14),
                );
            });
        });
    });
    st.actions.extend(actions);
}
