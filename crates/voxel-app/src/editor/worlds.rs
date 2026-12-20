//! Worlds workspace: open another world of the project, or design a new
//! one with a generator and preview it live before creating it.
//!
//! A preview is not saved and cannot be edited: it only swaps what the
//! viewport shows. "Create world" runs the same `world_create` command an
//! agent would.

use voxel_api::generators::GeneratorInfo;
use voxel_api::session::WorldSummary;
use voxel_egui::egui;

use super::{Action, EditorState};

pub struct WorldsState {
    pub worlds: Vec<WorldSummary>,
    pub generators: Vec<GeneratorInfo>,
    pub generator: String,
    /// Generator settings as JSON text (what world_create takes).
    pub params: String,
    pub seed: u32,
    pub new_name: String,
    pub error: Option<String>,
    /// The viewport shows a preview, not the open world.
    pub previewing: bool,
    /// Re-preview automatically after a quick-settings change.
    pub live: bool,
    pub dirty: bool,
}

impl Default for WorldsState {
    fn default() -> Self {
        let mut s = Self {
            worlds: Vec::new(),
            generators: voxel_api::generators::list(),
            generator: "layered".into(),
            params: String::new(),
            seed: 1,
            new_name: "world-2".into(),
            error: None,
            previewing: false,
            live: true,
            dirty: false,
        };
        s.reset_params();
        s
    }
}

impl WorldsState {
    /// The generator's defaults, as world_create would save them.
    pub fn reset_params(&mut self) {
        self.params = match voxel_api::generators::build(&self.generator, &serde_json::Value::Null, &Default::default()) {
            Ok((_, saved)) => serde_json::to_string_pretty(&saved).unwrap_or_default(),
            Err(e) => {
                self.error = Some(e.to_string());
                "{}".into()
            }
        };
    }

    pub fn parsed(&self) -> Result<serde_json::Value, String> {
        serde_json::from_str(&self.params).map_err(|e| format!("settings are not valid JSON: {e}"))
    }
}

/// A slider bound to one number inside the JSON settings.
fn json_slider(
    ui: &mut egui::Ui,
    v: &mut serde_json::Value,
    path: &[&str],
    range: std::ops::RangeInclusive<f64>,
    label: &str,
    log: bool,
) -> bool {
    let mut cur = v;
    for p in path {
        let next = match p.parse::<usize>() {
            Ok(i) => cur.get_mut(i),
            Err(_) => cur.get_mut(*p),
        };
        match next {
            Some(n) => cur = n,
            None => return false,
        }
    }
    let Some(mut x) = cur.as_f64() else { return false };
    let r = ui.add(egui::Slider::new(&mut x, range).logarithmic(log).text(label));
    if r.changed() {
        *cur = serde_json::json!((x * 100.0).round() / 100.0);
    }
    r.drag_stopped() || (r.changed() && !r.dragged())
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    let w = &mut st.worlds_ui;
    let mut actions = Vec::new();
    ui.heading("Worlds");
    if w.previewing {
        ui.colored_label(egui::Color32::from_rgb(255, 200, 90), "Previewing: not saved, editing is off.");
        if ui.button("Back to the open world").clicked() {
            actions.push(Action::Preview(false));
        }
    }
    ui.label(format!("Open: {}", st.world.name));
    for s in &w.worlds {
        ui.horizontal(|ui| {
            let label = format!("{}{}  ({})", s.name, if s.is_default { " *" } else { "" }, s.generator);
            ui.label(label).on_hover_text(&s.description);
            if !s.is_open && ui.small_button("Open").clicked() {
                actions.push(Action::OpenWorld(s.name.clone()));
            }
        });
    }
    ui.separator();
    ui.heading("New world");
    let before = w.generator.clone();
    egui::ComboBox::from_label("generator")
        .selected_text(&w.generator)
        .show_ui(ui, |ui| {
            for g in &w.generators {
                ui.selectable_value(&mut w.generator, g.id.clone(), &g.id)
                    .on_hover_text(&g.description);
            }
        });
    if w.generator != before {
        w.reset_params();
        w.dirty = true;
    }
    if let Some(g) = w.generators.iter().find(|g| g.id == w.generator) {
        ui.weak(&g.description);
    }
    let mut seed = w.seed as i64;
    if ui
        .add(egui::DragValue::new(&mut seed).range(0..=u32::MAX as i64).prefix("seed "))
        .changed()
    {
        w.seed = seed as u32;
        w.dirty = true;
    }
    if w.generator == "layered"
        && let Ok(mut v) = w.parsed()
    {
        ui.label("Quick settings");
        let mut changed = false;
        changed |= json_slider(ui, &mut v, &["base_height_m"], -200.0..=400.0, "base height m", false);
        if let Some(n) = v.get("layers").and_then(|l| l.as_array()).map(|a| a.len()) {
            for i in 0..n {
                let is = i.to_string();
                changed |= json_slider(
                    ui,
                    &mut v,
                    &["layers", &is, "amplitude_m"],
                    0.0..=600.0,
                    &format!("layer {} height m", i + 1),
                    false,
                );
                changed |= json_slider(
                    ui,
                    &mut v,
                    &["layers", &is, "wavelength_m"],
                    2.0..=6000.0,
                    &format!("layer {} size m", i + 1),
                    true,
                );
            }
        }
        changed |= json_slider(ui, &mut v, &["biome_size_m"], 100.0..=8000.0, "biome size m", true);
        changed |= json_slider(ui, &mut v, &["caves", "thickness"], 0.0..=0.3, "cave thickness", false);
        if let Some(n) = v.get("scatter").and_then(|l| l.as_array()).map(|a| a.len()) {
            for i in 0..n {
                let is = i.to_string();
                changed |= json_slider(
                    ui,
                    &mut v,
                    &["scatter", &is, "per_hectare"],
                    0.0..=300.0,
                    &format!("scatter {} per ha", i + 1),
                    false,
                );
            }
        }
        let text = serde_json::to_string_pretty(&v).unwrap_or_default();
        if text != w.params {
            w.params = text;
        }
        if changed {
            w.dirty = true;
        }
    }
    egui::CollapsingHeader::new("All settings (JSON)").show(ui, |ui| {
        if ui
            .add(
                egui::TextEdit::multiline(&mut w.params)
                    .code_editor()
                    .desired_rows(12)
                    .desired_width(f32::INFINITY),
            )
            .changed()
        {
            w.error = None;
        }
        if ui.small_button("Reset to defaults").clicked() {
            w.reset_params();
            w.dirty = true;
        }
    });
    ui.checkbox(&mut w.live, "Preview as I change settings");
    ui.horizontal(|ui| {
        if ui.button("Preview").clicked() {
            w.dirty = true;
            w.live = w.live || !w.previewing;
            actions.push(Action::Preview(true));
        }
        ui.add(egui::TextEdit::singleline(&mut w.new_name).desired_width(100.0));
        if ui.button("Create world").clicked() {
            match w.parsed() {
                Ok(params) => actions.push(Action::CreateWorld {
                    name: w.new_name.trim().to_string(),
                    generator: w.generator.clone(),
                    params,
                    seed: w.seed,
                }),
                Err(e) => w.error = Some(e),
            }
        }
    });
    if w.dirty && w.live && w.previewing {
        actions.push(Action::Preview(true));
    }
    if let Some(e) = &w.error {
        ui.colored_label(egui::Color32::from_rgb(255, 120, 100), e);
    }
    st.actions.extend(actions);
}
