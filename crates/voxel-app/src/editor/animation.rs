//! Animation tab: rigs (rigid voxel parts on pivots) and their keyframed
//! clips. Pick a rig and a clip, scrub or play it, and change keys; the
//! figure plays in the world in front of the camera ("Show in world").

use std::sync::Arc;

use glam::{DVec3, EulerRot};
use voxel_anim::{Clip, Ease, Key, LocalPose, Rig};
use voxel_api::session::rigs::RigInfo;
use voxel_egui::egui;
use voxel_egui::egui::Color32;

use super::{Action, EditorState};

pub struct AnimUi {
    pub list: Vec<RigInfo>,
    pub dirty: bool,
    /// The rig being edited, and as last saved.
    pub name: Option<String>,
    pub rig: Option<Rig>,
    pub saved: Option<Rig>,
    pub clip: Option<String>,
    pub part: Option<String>,
    pub playing: bool,
    pub time: f64,
    /// Where the figure stands in the world (feet, facing degrees).
    pub stage: Option<(DVec3, f64)>,
    pub new_rig: String,
    pub new_clip: String,
}

impl Default for AnimUi {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            dirty: true,
            name: None,
            rig: None,
            saved: None,
            clip: None,
            part: None,
            playing: true,
            time: 0.0,
            stage: None,
            new_rig: "hero".into(),
            new_clip: "wave".into(),
        }
    }
}

impl AnimUi {
    pub fn opened(&mut self, name: String, rig: Rig) {
        if !rig.clips.contains_key(self.clip.as_deref().unwrap_or("")) {
            self.clip = rig.clips.keys().next().cloned();
        }
        if rig.part_index(self.part.as_deref().unwrap_or("")).is_none() {
            self.part = rig.parts.first().map(|p| p.name.clone());
        }
        self.name = Some(name);
        self.saved = Some(rig.clone());
        self.rig = Some(rig);
        self.time = 0.0;
    }

    fn local(&self) -> Option<LocalPose> {
        let rig = self.rig.as_ref()?;
        Some(match self.clip.as_ref().and_then(|c| rig.clips.get(c)) {
            Some(c) => rig.sample(c, self.time),
            None => rig.rest(),
        })
    }

    /// The figure to draw in the world, if it is shown.
    pub fn stage_pose(&self, _t: f64) -> Option<(Arc<Rig>, LocalPose, DVec3, f64)> {
        let (at, yaw) = self.stage?;
        Some((Arc::new(self.rig.clone()?), self.local()?, at, yaw))
    }
}

/// Degrees (x, y, z) of a turn made by [`voxel_anim::euler`].
fn degrees(q: glam::DQuat) -> [f64; 3] {
    let (z, y, x) = q.to_euler(EulerRot::ZYX);
    let r = |v: f64| (v.to_degrees() * 10.0).round() / 10.0;
    [r(x), r(y), r(z)]
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    if st.anim.dirty {
        st.anim.dirty = false;
        st.actions.push(Action::AnimRefresh);
    }
    let dt = ui.input(|i| i.stable_dt as f64).min(0.1);
    let a = &mut st.anim;
    let mut actions = Vec::new();
    ui.horizontal_top(|ui| {
        // Rigs.
        ui.vertical(|ui| {
            ui.set_width(170.0);
            ui.strong("Rigs");
            for info in &a.list {
                let selected = a.name.as_deref() == Some(info.name.as_str());
                let label = if info.builtin {
                    format!("{}  (built in)", info.name)
                } else {
                    format!("{}  ({} parts)", info.name, info.parts.len())
                };
                if ui.selectable_label(selected, label).clicked() && !selected {
                    actions.push(Action::AnimOpen(info.name.clone()));
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut a.new_rig).desired_width(80.0));
                let valid = voxel_project::validate_name("rig", &a.new_rig).is_ok() && !a.list.iter().any(|i| i.name == a.new_rig);
                if ui
                    .add_enabled(valid && a.rig.is_some(), egui::Button::new("Copy"))
                    .on_hover_text("Save a copy of this rig under the new name")
                    .clicked()
                {
                    actions.push(Action::AnimSave(a.new_rig.clone(), a.rig.clone().unwrap()));
                    actions.push(Action::AnimOpen(a.new_rig.clone()));
                }
            });
            ui.weak("Parts are prefabs: make them in the model workshop, then point a part's model at them (rig_save over MCP edits everything).");
        });
        ui.separator();
        let Some(rig) = a.rig.as_mut() else {
            ui.weak("Pick a rig. \"player\" is the built-in person every player uses.");
            return;
        };
        let name = a.name.clone().unwrap_or_default();
        // Clips and parts.
        ui.vertical(|ui| {
            ui.set_width(150.0);
            ui.strong("Clips");
            let names: Vec<String> = rig.clips.keys().cloned().collect();
            for c in names {
                if ui.selectable_label(a.clip.as_deref() == Some(c.as_str()), &c).clicked() {
                    a.clip = Some(c);
                    a.time = 0.0;
                }
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut a.new_clip).desired_width(70.0));
                let valid = voxel_project::validate_name("clip", &a.new_clip).is_ok() && !rig.clips.contains_key(&a.new_clip);
                if ui.add_enabled(valid, egui::Button::new("New clip")).clicked() {
                    rig.clips.insert(
                        a.new_clip.clone(),
                        Clip {
                            length: 1.0,
                            looping: false,
                            tracks: Default::default(),
                            events: Vec::new(),
                            speed: None,
                        },
                    );
                    a.clip = Some(a.new_clip.clone());
                    a.time = 0.0;
                }
            });
            ui.separator();
            ui.strong("Parts");
            for p in &rig.parts {
                if ui.selectable_label(a.part.as_deref() == Some(p.name.as_str()), &p.name).clicked() {
                    a.part = Some(p.name.clone());
                }
            }
        });
        ui.separator();
        // Timeline and keys.
        ui.vertical(|ui| {
            let changed = a.saved.as_ref() != Some(rig);
            ui.horizontal(|ui| {
                ui.strong(format!("{name}{}", if changed { "  (not saved)" } else { "" }));
                if ui.add_enabled(changed, egui::Button::new("Save")).clicked() {
                    actions.push(Action::AnimSave(name.clone(), rig.clone()));
                }
                if ui.add_enabled(changed, egui::Button::new("Revert")).clicked()
                    && let Some(s) = &a.saved
                {
                    *rig = s.clone();
                }
                if a.stage.is_none() {
                    if ui.button("Show in world").on_hover_text("Stand the figure in front of the camera").clicked() {
                        actions.push(Action::AnimStage);
                    }
                } else {
                    if ui.button("Move here").on_hover_text("Stand the figure in front of the camera").clicked() {
                        actions.push(Action::AnimStage);
                    }
                    if ui.button("Hide").clicked() {
                        a.stage = None;
                    }
                }
            });
            for p in rig.check() {
                ui.colored_label(Color32::from_rgb(255, 120, 100), p);
            }
            let Some(clip_name) = a.clip.clone() else {
                ui.weak("This rig has no clips: make one.");
                return;
            };
            let Some(clip) = rig.clips.get_mut(&clip_name) else {
                return;
            };
            let mut delete = false;
            ui.horizontal(|ui| {
                if ui.button(if a.playing { "Pause" } else { "Play" }).clicked() {
                    a.playing = !a.playing;
                }
                if a.playing {
                    a.time += dt;
                    if a.time > clip.length {
                        a.time = if clip.looping { a.time % clip.length } else { 0.0 };
                    }
                    ui.ctx().request_repaint();
                }
                ui.add(egui::Slider::new(&mut a.time, 0.0..=clip.length).text("s"));
                ui.label("length");
                ui.add(egui::DragValue::new(&mut clip.length).range(0.05..=600.0).speed(0.01).suffix(" s"));
                ui.checkbox(&mut clip.looping, "loops");
                delete = ui.button("Delete clip").clicked();
            });
            if delete {
                rig.clips.remove(&clip_name);
                a.clip = rig.clips.keys().next().cloned();
                return;
            }
            let Some(part) = a.part.clone() else {
                return;
            };
            ui.label(format!(
                "Keys of '{part}' in '{clip_name}': turn in degrees (z swings forward and back, x sideways, y turns), shift in metres."
            ));
            let now = a.time;
            let pi = rig.part_index(&part);
            let current = pi.and_then(|i| {
                let l = rig.sample(rig.clips.get(&clip_name)?, now);
                Some(l.0[i])
            });
            let clip = rig.clips.get_mut(&clip_name).unwrap();
            let keys = clip.tracks.entry(part.clone()).or_default();
            let mut remove = None;
            egui::Grid::new("anim_keys").striped(true).show(ui, |ui| {
                for h in ["time", "turn x", "turn y", "turn z", "shift y", "ease", ""] {
                    ui.strong(h);
                }
                ui.end_row();
                for (i, k) in keys.iter_mut().enumerate() {
                    ui.add(egui::DragValue::new(&mut k.t).range(0.0..=clip.length).speed(0.01));
                    for r in &mut k.rot {
                        ui.add(egui::DragValue::new(r).speed(0.5).range(-360.0..=360.0));
                    }
                    ui.add(egui::DragValue::new(&mut k.pos[1]).speed(0.005));
                    egui::ComboBox::from_id_salt(("ease", i))
                        .selected_text(format!("{:?}", k.ease).to_lowercase())
                        .show_ui(ui, |ui| {
                            for e in [Ease::Smooth, Ease::Linear, Ease::Step, Ease::Flow] {
                                ui.selectable_value(&mut k.ease, e, format!("{e:?}").to_lowercase());
                            }
                        });
                    if ui.small_button("✕").clicked() {
                        remove = Some(i);
                    }
                    ui.end_row();
                }
            });
            if let Some(i) = remove {
                keys.remove(i);
            }
            if ui.button(format!("Add a key at {now:.2} s")).clicked() {
                let (rot, pos) = current.unwrap_or_default();
                keys.push(Key {
                    t: (now * 100.0).round() / 100.0,
                    rot: degrees(rot),
                    pos: pos.to_array(),
                    ease: Ease::Smooth,
                });
            }
            keys.sort_by(|x, y| x.t.total_cmp(&y.t));
            if keys.is_empty() {
                clip.tracks.remove(&part);
            }
        });
    });
    st.actions.extend(actions);
}
