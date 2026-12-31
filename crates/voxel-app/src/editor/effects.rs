//! Effects tab and particle drawing. Effects are TOML (crate voxel-fx),
//! saved in `assets/effects`; "Show here" plays the text being edited in
//! front of the camera without saving. In a game, effects the server
//! sends (and the built-in dust and debris) are drawn the same way: each
//! particle is a one-voxel object of its material, scaled to its size.

use std::collections::HashMap;

use glam::DVec3;
use voxel_api::session::effects::EffectInfo;
use voxel_egui::egui;
use voxel_fx::{Effect, Emitters, Particle};
use voxel_render::ObjectInstance;

use super::{Action, EditorState};

/// Emitter name of the effect being edited (not saved yet).
pub const PREVIEW: &str = "(preview)";

#[derive(Default)]
pub struct EffectsUi {
    pub list: Vec<EffectInfo>,
    pub loaded: bool,
    pub open: Option<String>,
    pub text: String,
    pub problem: Option<String>,
    /// The text, parsed, while it is shown in the world.
    pub preview: Option<Effect>,
    /// Start the preview again when it ends.
    pub repeat: bool,
    /// Asked to start (another) preview in front of the camera.
    pub show: bool,
    new_name: String,
}

impl EffectsUi {
    pub fn opened(&mut self, name: String, fx: &Effect) {
        self.text = voxel_fx::to_text(fx).unwrap_or_default();
        self.open = Some(name);
        self.problem = None;
    }

    fn parse(&mut self) -> Option<Effect> {
        match voxel_fx::parse(&self.text) {
            Ok(fx) => match fx.problems().into_iter().next() {
                None => {
                    self.problem = None;
                    Some(fx)
                }
                Some((f, m)) => {
                    self.problem = Some(format!("{f}: {m}"));
                    None
                }
            },
            Err(e) => {
                self.problem = Some(e);
                None
            }
        }
    }
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    if !st.effects.loaded {
        st.effects.loaded = true;
        st.actions.push(Action::EffectsRefresh);
    }
    let e = &mut st.effects;
    let mut actions = Vec::new();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(210.0);
            ui.label("Effects");
            egui::ScrollArea::vertical().id_salt("fx list").max_height(150.0).show(ui, |ui| {
                for i in &e.list {
                    let on = e.open.as_deref() == Some(i.name.as_str());
                    let label = if i.builtin { format!("{}  built-in", i.name) } else { i.name.clone() };
                    if ui.selectable_label(on, label).on_hover_text(&i.description).clicked() {
                        actions.push(Action::EffectOpen(i.name.clone()));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut e.new_name).hint_text("new name").desired_width(110.0));
                if ui.button("New").on_hover_text("Start from the sparks effect").clicked() && !e.new_name.trim().is_empty() {
                    let fx = voxel_fx::builtin().remove("sparks").expect("built-in");
                    e.opened(e.new_name.trim().to_string(), &fx);
                    e.new_name.clear();
                }
            });
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(name) = e.open.clone() else {
                ui.weak("Pick an effect. Built-in ones can be opened, changed and saved under their own name to replace them in this project. Scripts start effects with game.effect(name, pos).");
                return;
            };
            ui.horizontal(|ui| {
                ui.strong(&name);
                if ui.button("Show here").on_hover_text("Play it in front of the camera, without saving").clicked()
                    && let Some(fx) = e.parse()
                {
                    e.preview = Some(fx);
                    e.show = true;
                }
                ui.checkbox(&mut e.repeat, "repeat");
                if ui.button("Save").clicked()
                    && let Some(fx) = e.parse()
                {
                    actions.push(Action::EffectSave(name.clone(), fx));
                }
                if ui.button("Delete").on_hover_text("Delete the project's file (a built-in comes back)").clicked() {
                    actions.push(Action::EffectDelete(name.clone()));
                }
            });
            if let Some(p) = &e.problem {
                ui.colored_label(egui::Color32::from_rgb(240, 120, 100), p);
            }
            ui.weak("burst / rate+duration: how many. life, speed, spread (0 jet, 180 all round), gravity (+ rises), drag, size [birth, death], materials over life (glowing ones glow; \"surface\" = what was hit).");
            egui::ScrollArea::vertical().id_salt("fx text").show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut e.text)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(12),
                );
            });
        });
    });
    st.actions.extend(actions);
}

/// Particles as objects: one 1-voxel model per material, scaled.
pub fn instances(particles: &[Particle], mut model: impl FnMut(&str) -> Option<u64>) -> Vec<ObjectInstance> {
    let mut out = Vec::with_capacity(particles.len());
    let mut ids: HashMap<&str, Option<u64>> = HashMap::new();
    for p in particles {
        let id = *ids.entry(p.material.as_str()).or_insert_with(|| model(&p.material));
        if let Some(id) = id {
            out.push(ObjectInstance {
                model: id,
                position: p.pos,
                rotation: p.rotation,
                voxel_size: p.size,
                warp: glam::DMat3::IDENTITY,
                colours: None,
            });
        }
    }
    out
}

/// Running effects of the editor (previews) or a game.
#[derive(Default)]
pub struct Fx {
    pub emitters: Emitters,
    /// Effects by name, loaded once (None: no such effect).
    pub cache: HashMap<String, Option<Effect>>,
    /// The preview's emitter started at this time; to repeat it.
    pub preview_started: Option<f64>,
}

impl Fx {
    pub fn add(&mut self, name: &str, pos: DVec3, dir: Option<[f64; 3]>, material: Option<String>, now: f64) {
        self.add_paced(name, pos, dir, material, now, 1.0);
    }

    /// [`Fx::add`] `pace` times as fast (slow motion where it happens).
    pub fn add_paced(&mut self, name: &str, pos: DVec3, dir: Option<[f64; 3]>, material: Option<String>, now: f64, pace: f64) {
        let dir = dir.map(DVec3::from_array).unwrap_or(DVec3::Y);
        self.emitters.add_paced(name, pos, dir, material, now, pace);
    }
}
