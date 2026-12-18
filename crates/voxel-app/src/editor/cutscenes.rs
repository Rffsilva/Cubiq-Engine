//! Cutscenes tab: build a camera move by flying the editor camera to each
//! shot and pressing "Add key", then play it in the viewport with its
//! bars and captions. The text below is the cutscene file itself
//! (`assets/cutscenes/<name>.toml`), for exact numbers and captions. Games
//! play cutscenes with `game.cutscene(player, name)`; the player's camera
//! then follows the same curve.

use voxel_api::session::cutscenes::CutsceneInfo;
use voxel_cutscene::{Cutscene, Key};
use voxel_egui::egui;

use super::{Action, EditorState};

/// What the viewport shows over a playing cutscene.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub bars: bool,
    pub captions: Vec<String>,
}

#[derive(Default)]
pub struct CutscenesUi {
    pub list: Vec<CutsceneInfo>,
    pub loaded: bool,
    pub open: Option<String>,
    pub text: String,
    pub problem: Option<String>,
    /// Playing in the viewport: the cutscene and the editor clock when it
    /// started.
    pub playing: Option<(Cutscene, f64)>,
    /// Asked to start playing (the editor knows the clock).
    pub play: bool,
    /// Asked to show one moment.
    pub show_at: Option<f64>,
    pub scrub: f64,
    new_name: String,
}

impl CutscenesUi {
    pub fn opened(&mut self, name: String, c: &Cutscene) {
        self.text = voxel_cutscene::to_text(c).unwrap_or_default();
        self.open = Some(name);
        self.problem = None;
        self.scrub = 0.0;
    }

    pub fn parse(&mut self) -> Option<Cutscene> {
        match voxel_cutscene::parse(&self.text) {
            Ok(c) => match c.problems().into_iter().next() {
                None => {
                    self.problem = None;
                    Some(c)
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

    /// Add a key at the camera, 3 s after the last one.
    pub fn add_key(&mut self, pos: [f64; 3], look_at: [f64; 3], fov: f64) {
        let Ok(mut c) = voxel_cutscene::parse(&self.text) else {
            self.problem = Some("fix the text first".into());
            return;
        };
        let t = c.keys.last().map_or(0.0, |k| k.t + 3.0);
        c.keys.push(Key {
            t,
            pos,
            look_at,
            fov: (fov * 10.0).round() / 10.0,
            cut: false,
            hold: false,
        });
        self.text = voxel_cutscene::to_text(&c).unwrap_or_default();
        self.problem = None;
    }
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    if !st.cutscenes.loaded {
        st.cutscenes.loaded = true;
        st.actions.push(Action::CutscenesRefresh);
    }
    let c = &mut st.cutscenes;
    let mut actions = Vec::new();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(210.0);
            ui.label("Cutscenes");
            egui::ScrollArea::vertical().id_salt("cut list").max_height(150.0).show(ui, |ui| {
                for i in &c.list {
                    let on = c.open.as_deref() == Some(i.name.as_str());
                    let label = format!("{}  {:.1} s", i.name, i.seconds);
                    if ui.selectable_label(on, label).on_hover_text(&i.description).clicked() {
                        actions.push(Action::CutsceneOpen(i.name.clone()));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut c.new_name).hint_text("new name").desired_width(110.0));
                if ui.button("New").on_hover_text("Start with a slow move towards what the camera looks at").clicked()
                    && !c.new_name.trim().is_empty()
                {
                    actions.push(Action::CutsceneNew(c.new_name.trim().to_string()));
                    c.new_name.clear();
                }
            });
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(name) = c.open.clone() else {
                ui.weak("Pick a cutscene or make a new one. Fly the camera to each shot and press Add key; Play shows it here. Scripts play it for players with game.cutscene(player, name).");
                return;
            };
            ui.horizontal(|ui| {
                ui.strong(&name);
                if ui.button("Add key").on_hover_text("A key where the camera is now, 3 s after the last").clicked() {
                    actions.push(Action::CutsceneAddKey);
                }
                if c.playing.is_some() {
                    if ui.button("Stop").clicked() {
                        c.playing = None;
                    }
                } else if ui.button("Play").on_hover_text("Play it in the viewport, without saving").clicked() {
                    c.play = true;
                }
                if ui.button("Save").clicked()
                    && let Some(cs) = c.parse()
                {
                    actions.push(Action::CutsceneSave(name.clone(), cs));
                }
                if ui.button("Delete").clicked() {
                    actions.push(Action::CutsceneDelete(name.clone()));
                }
            });
            let len = voxel_cutscene::parse(&c.text).map(|cs| cs.length()).unwrap_or(0.0);
            ui.horizontal(|ui| {
                let r = ui.add(egui::Slider::new(&mut c.scrub, 0.0..=len.max(0.1)).text("s: camera at this moment"));
                if r.changed() {
                    c.show_at = Some(c.scrub);
                }
            });
            if let Some(p) = &c.problem {
                ui.colored_label(egui::Color32::from_rgb(240, 120, 100), p);
            }
            ui.weak("keys: t (s), pos, look_at, fov (smaller zooms in), cut = jump there, hold = stay until the next key. captions: t, seconds, text. bars, ease.");
            egui::ScrollArea::vertical().id_salt("cut text").show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut c.text)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(12),
                );
            });
        });
    });
    st.actions.extend(actions);
}

/// Black bars and captions over the viewport.
pub fn overlay(ui: &egui::Ui, rect: egui::Rect, o: &Overlay) {
    let painter = ui.painter_at(rect);
    let bar = rect.height() * 0.1;
    if o.bars {
        painter.rect_filled(
            egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), bar)),
            0.0,
            egui::Color32::BLACK,
        );
        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(rect.min.x, rect.max.y - bar), egui::vec2(rect.width(), bar)),
            0.0,
            egui::Color32::BLACK,
        );
    }
    let n = o.captions.len();
    for (i, text) in o.captions.iter().enumerate() {
        let pos = egui::pos2(rect.center().x, rect.max.y - bar - 12.0 - 26.0 * (n - 1 - i) as f32);
        let font = egui::FontId::proportional(20.0);
        painter.text(
            pos + egui::vec2(1.5, 1.5),
            egui::Align2::CENTER_BOTTOM,
            text,
            font.clone(),
            egui::Color32::from_black_alpha(220),
        );
        painter.text(pos, egui::Align2::CENTER_BOTTOM, text, font, egui::Color32::WHITE);
    }
}
