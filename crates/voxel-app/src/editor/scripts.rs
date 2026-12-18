//! Scripts tab: write the Luau scripts that make a level into a game.
//! Saving checks the script; a game running in the editor reloads it.

use voxel_api::session::scripts::ScriptInfo;
use voxel_egui::egui;
use voxel_egui::egui::Color32;
use voxel_script::Problem;

use super::{Action, EditorState};

/// A new script starts as a behaviour for trigger entities.
const TEMPLATE: &str = r#"-- A behaviour: put this script's name in an entity's "script" field.
-- Tick "Show reference" in the Scripts tab for everything game.* can do.
local Behaviour = {}

function Behaviour.init(self)
    -- Runs once when the game starts (or the entity appears).
end

function Behaviour.enter(self, who)
    -- A player walked into this trigger.
    game.hud(who, "You found " .. self.name)
end

return Behaviour
"#;

pub struct ScriptsUi {
    pub list: Vec<ScriptInfo>,
    /// The script in the editor and its text.
    pub open: Option<String>,
    pub text: String,
    /// The text as last saved, to show unsaved changes.
    pub saved: String,
    pub problems: Vec<Problem>,
    pub new_name: String,
    pub dirty: bool,
    pub show_reference: bool,
}

impl Default for ScriptsUi {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            open: None,
            text: String::new(),
            saved: String::new(),
            problems: Vec::new(),
            new_name: "goal".into(),
            dirty: true,
            show_reference: false,
        }
    }
}

impl ScriptsUi {
    /// After a script was read from the project.
    pub fn opened(&mut self, name: String, text: String) {
        self.problems = voxel_script::check(&[voxel_script::Script {
            name: name.clone(),
            source: text.clone(),
        }]);
        self.open = Some(name);
        self.saved = text.clone();
        self.text = text;
    }

    /// After a save: check it again.
    pub fn saved_now(&mut self, name: &str, text: &str) {
        self.saved = text.to_string();
        self.problems = voxel_script::check(&[voxel_script::Script {
            name: name.to_string(),
            source: text.to_string(),
        }]);
        self.dirty = true;
    }
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    if st.scripts.dirty {
        st.scripts.dirty = false;
        st.actions.push(Action::ScriptsRefresh);
    }
    let s = &mut st.scripts;
    let mut actions = Vec::new();
    // Ctrl+S saves.
    let save_key = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(170.0);
            ui.strong("Scripts");
            if s.list.is_empty() {
                ui.weak("No scripts yet.");
            }
            for info in &s.list {
                let selected = s.open.as_deref() == Some(info.name.as_str());
                if ui
                    .selectable_label(selected, format!("{}  ({} lines)", info.name, info.lines))
                    .clicked()
                    && !selected
                {
                    actions.push(Action::ScriptOpen(info.name.clone()));
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut s.new_name).desired_width(90.0));
                let valid = voxel_script::check_name(&s.new_name).is_ok() && !s.list.iter().any(|i| i.name == s.new_name);
                if ui
                    .add_enabled(valid, egui::Button::new("New"))
                    .on_hover_text("Make scripts/<name>.luau from a template")
                    .clicked()
                {
                    actions.push(Action::ScriptSave {
                        name: s.new_name.clone(),
                        source: TEMPLATE.into(),
                    });
                    actions.push(Action::ScriptOpen(s.new_name.clone()));
                }
            });
            ui.checkbox(&mut s.show_reference, "Show reference");
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(name) = s.open.clone() else {
                ui.weak("Pick a script, or make one. Scripts run when you press Play.");
                return;
            };
            let changed = s.text != s.saved;
            ui.horizontal(|ui| {
                ui.strong(format!("scripts/{name}.luau{}", if changed { "  (not saved)" } else { "" }));
                if ui.add_enabled(changed, egui::Button::new("Save")).on_hover_text("Ctrl+S").clicked() || (save_key && changed) {
                    actions.push(Action::ScriptSave {
                        name: name.clone(),
                        source: s.text.clone(),
                    });
                }
                if ui.add_enabled(changed, egui::Button::new("Revert")).clicked() {
                    s.text = s.saved.clone();
                }
                if ui.button("Delete").clicked() {
                    actions.push(Action::ScriptDelete(name.clone()));
                }
            });
            for p in &s.problems {
                let at = p.line.map(|l| format!("line {l}: ")).unwrap_or_default();
                ui.colored_label(Color32::from_rgb(255, 120, 100), format!("{at}{}", p.message));
            }
            if s.problems.is_empty() && !changed {
                ui.weak("No problems found.");
            }
            egui::ScrollArea::both().id_salt("script_text").show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut s.text)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(18),
                );
            });
        });
        if s.show_reference {
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(360.0);
                egui::ScrollArea::vertical().id_salt("script_ref").show(ui, |ui| {
                    ui.monospace(voxel_script::API_DOC);
                });
            });
        }
    });
    st.actions.extend(actions);
}
