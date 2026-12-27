//! Dialogue tab: write conversations and walk through them. The text is
//! the dialogue file itself (`assets/dialogue/<name>.toml`): nodes (what
//! someone says) joined by choices (what the player answers). "Try it"
//! plays the text as written, without saving or starting the game, with
//! the same rules the game server uses. Games start a dialogue with
//! `game.talk(player, name)`; in play mode it shows as a box at the bottom
//! of the view.

use voxel_api::session::dialogue::{self, Dialogue, DialogueInfo};
use voxel_egui::egui;
use voxel_net::core::Talk;
use voxel_net::players::PlayerData;
use voxel_net::proto::DialogueView;

use super::{Action, EditorState};

/// The name `{name}` shows while trying a dialogue in the tab.
const TRY_PLAYER: &str = "Player";

/// A walk through the open dialogue, in the tab.
pub struct Trial {
    dialogue: Dialogue,
    /// Where the walk is; None: the conversation ended.
    talk: Option<Talk>,
    /// What the pretend player has saved so far.
    data: PlayerData,
    /// What was said and answered, oldest first.
    trail: Vec<String>,
    key: String,
}

#[derive(Default)]
pub struct DialogueUi {
    pub list: Vec<DialogueInfo>,
    pub loaded: bool,
    pub open: Option<String>,
    pub text: String,
    /// What is wrong with the text, one line each.
    pub problems: Vec<String>,
    pub trial: Option<Trial>,
    new_name: String,
}

impl DialogueUi {
    pub fn opened(&mut self, name: String, d: &Dialogue) {
        self.text = dialogue::to_text(d).unwrap_or_default();
        self.open = Some(name);
        self.problems.clear();
        self.trial = None;
    }

    /// The text as a dialogue, when nothing is wrong with it.
    pub fn parse(&mut self) -> Option<Dialogue> {
        match dialogue::parse(&self.text) {
            Ok(d) => {
                self.problems = d.problems().into_iter().map(|(f, m)| format!("{f}: {m}")).collect();
                self.problems.is_empty().then_some(d)
            }
            Err(e) => {
                self.problems = vec![e];
                None
            }
        }
    }

    fn start_trial(&mut self, keep: Option<PlayerData>) {
        let Some(d) = self.parse() else {
            self.trial = None;
            return;
        };
        let data = keep.unwrap_or_default();
        let name = self.open.clone().unwrap_or_default();
        let talk = Talk::at(&d, &name, d.start_id(), TRY_PLAYER, &data);
        self.trial = Some(Trial {
            dialogue: d,
            talk,
            data,
            trail: Vec::new(),
            key: String::new(),
        });
    }
}

impl Trial {
    fn pick(&mut self, index: usize) {
        let Some(t) = self.talk.take() else { return };
        let Some(p) = t.pick(Some(&self.dialogue), index, TRY_PLAYER, &mut self.data) else {
            self.talk = Some(t);
            return;
        };
        let who = if t.view.speaker.is_empty() { "-" } else { &t.view.speaker };
        self.trail.push(format!("{who}: {}", t.view.text));
        self.trail.push(format!("    > {}", t.view.choices[index]));
        self.trail.extend(p.problems);
        self.talk = p.next;
    }

    fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut again = false;
        egui::ScrollArea::vertical().id_salt("dlg try").show(ui, |ui| {
            for line in &self.trail {
                ui.weak(line);
            }
            let mut picked = None;
            match &self.talk {
                Some(t) => {
                    if !t.view.speaker.is_empty() {
                        ui.strong(&t.view.speaker);
                    }
                    ui.label(&t.view.text);
                    for (i, c) in t.view.choices.iter().enumerate() {
                        if ui.button(format!("{}. {c}", i + 1)).clicked() {
                            picked = Some(i);
                        }
                    }
                }
                None => {
                    ui.label("The conversation ended.");
                }
            }
            if let Some(i) = picked {
                self.pick(i);
            }
            ui.separator();
            let saved: Vec<String> = self
                .data
                .data
                .iter()
                .map(|(k, v)| format!("{k} = {v}"))
                .chain(self.data.items.iter().map(|(k, n)| format!("{n} x {k}")))
                .collect();
            if saved.is_empty() {
                ui.weak("The player has nothing saved yet.");
            } else {
                ui.weak(format!("The player has: {}", saved.join(", ")));
            }
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.key)
                        .hint_text("value or item")
                        .desired_width(110.0),
                );
                let key = self.key.trim().to_string();
                if ui
                    .button("Have / not have")
                    .on_hover_text("Pretend the player has this saved value or item (or no longer has it), then start again to see which answers appear")
                    .clicked()
                    && !key.is_empty()
                {
                    if self.data.allows(&key) {
                        let _ = self.data.set(&key, None);
                        let n = self.data.count(&key);
                        self.data.take(&key, n);
                    } else {
                        let _ = self.data.set(&key, Some(serde_json::Value::Bool(true)));
                    }
                    again = true;
                }
            });
        });
        again
    }
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    if !st.dialogue.loaded {
        st.dialogue.loaded = true;
        st.actions.push(Action::DialoguesRefresh);
    }
    let c = &mut st.dialogue;
    let mut actions = Vec::new();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(210.0);
            ui.label("Dialogue");
            egui::ScrollArea::vertical().id_salt("dlg list").max_height(150.0).show(ui, |ui| {
                for i in &c.list {
                    let on = c.open.as_deref() == Some(i.name.as_str());
                    let label = format!("{}  {} nodes", i.name, i.nodes);
                    if ui.selectable_label(on, label).on_hover_text(&i.description).clicked() {
                        actions.push(Action::DialogueOpen(i.name.clone()));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut c.new_name).hint_text("new name").desired_width(110.0));
                if ui.button("New").on_hover_text("Start with a short example conversation").clicked() && !c.new_name.trim().is_empty() {
                    let name = c.new_name.trim().to_string();
                    c.opened(name, &dialogue::example());
                    c.new_name.clear();
                }
            });
            if ui
                .small_button("Forget play-test saves")
                .on_hover_text("Playing from the editor remembers each player's saved values and items between plays, like a real game. This forgets them, so the next play starts fresh.")
                .clicked()
            {
                actions.push(Action::PlayForgetPlayers);
            }
        });
        ui.separator();
        let Some(name) = c.open.clone() else {
ui.vertical(|ui| {
                ui.weak("Pick a dialogue or make a new one. A dialogue is a conversation: nodes (what someone says) joined by choices (what the player answers). Scripts start it for a player with game.talk(player, name).");
            });
            return;
        };
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() * if c.trial.is_some() { 0.55 } else { 1.0 }).max(260.0));
            ui.horizontal(|ui| {
                ui.strong(&name);
                if ui.button("Check").on_hover_text("List what is wrong, without saving").clicked() {
                    c.parse();
                }
                if c.trial.is_some() {
                    if ui.button("Close try").clicked() {
                        c.trial = None;
                    }
                } else if ui
                    .button("Try it")
                    .on_hover_text("Walk through the conversation here, as written, without saving")
                    .clicked()
                {
                    c.start_trial(None);
                }
                if ui.button("Save").clicked()
                    && let Some(d) = c.parse()
                {
                    actions.push(Action::DialogueSave(name.clone(), d));
                }
                if ui.button("Delete").clicked() {
                    actions.push(Action::DialogueDelete(name.clone()));
                }
            });
            for p in &c.problems {
                // Monospace: a TOML error points at its column with a caret.
                ui.label(egui::RichText::new(p).monospace().color(egui::Color32::from_rgb(240, 120, 100)));
            }
            ui.weak("start = first node's id. [[nodes]]: id, speaker, text ({name} and {saved value} are filled in). [[nodes.choices]]: text, goto = a node id or \"end\", if = \"value\" (only offered while the player has it; \"!value\" for the opposite), set = { value = true } (saved when picked).");
            egui::ScrollArea::vertical().id_salt("dlg text").show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut c.text)
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(12),
                );
            });
        });
        if c.trial.is_some() {
            ui.separator();
            ui.vertical(|ui| {
                let mut restart = false;
                ui.horizontal(|ui| {
                    ui.strong("Try it");
                    restart = ui
                        .button("Start again")
                        .on_hover_text("From the first node, with the text as it is now; what the player has stays")
                        .clicked();
                    if ui.button("Forget everything").on_hover_text("Start again as a player with nothing saved").clicked() {
                        c.start_trial(None);
                    }
                });
                let again = c.trial.as_mut().is_some_and(|t| t.ui(ui));
                if restart || again {
                    let keep = c.trial.as_ref().map(|t| t.data.clone());
                    c.start_trial(keep);
                }
            });
        }
    });
    st.actions.extend(actions);
}

/// The conversation box at the bottom of the play view: who speaks, what
/// they say and the numbered answers. Returns the answer picked (from 0)
/// by a click or keys 1 to 9 (Enter when there is only one). `at`: the
/// answer a controller stands on.
pub fn play_box(
    ui: &egui::Ui,
    rect: egui::Rect,
    d: &DialogueView,
    hover: Option<egui::Pos2>,
    clicked: bool,
    at: Option<u32>,
) -> Option<u32> {
    let painter = ui.painter_at(rect);
    let width = (rect.width() - 40.0).clamp(120.0, 760.0);
    let pad = 14.0;
    let inner = width - pad * 2.0;
    let white = egui::Color32::from_rgb(240, 240, 240);
    let text = painter.layout(d.text.clone(), egui::FontId::proportional(18.0), white, inner);
    let choices: Vec<_> = d
        .choices
        .iter()
        .enumerate()
        .map(|(i, c)| painter.layout(format!("{}. {c}", i + 1), egui::FontId::proportional(16.0), white, inner - 12.0))
        .collect();
    let speaker_h = if d.speaker.is_empty() { 0.0 } else { 26.0 };
    let row_gap = 6.0;
    let choices_h: f32 = choices.iter().map(|g| g.size().y + 8.0 + row_gap).sum();
    let height = pad + speaker_h + text.size().y + 12.0 + choices_h + pad - row_gap;
    let min = egui::pos2(rect.center().x - width / 2.0, (rect.max.y - 24.0 - height).max(rect.min.y));
    let frame = egui::Rect::from_min_size(min, egui::vec2(width, height));
    painter.rect_filled(frame, 8.0, egui::Color32::from_rgba_unmultiplied(12, 14, 20, 225));
    let mut y = min.y + pad;
    if !d.speaker.is_empty() {
        painter.text(
            egui::pos2(min.x + pad, y),
            egui::Align2::LEFT_TOP,
            &d.speaker,
            egui::FontId::proportional(18.0),
            egui::Color32::from_rgb(255, 214, 110),
        );
        y += speaker_h;
    }
    let text_h = text.size().y;
    painter.galley(egui::pos2(min.x + pad, y), text, white);
    y += text_h + 12.0;
    let mut picked = None;
    for (i, g) in choices.into_iter().enumerate() {
        let h = g.size().y + 8.0;
        let row = egui::Rect::from_min_size(egui::pos2(min.x + pad, y), egui::vec2(inner, h));
        let over = hover.is_some_and(|p| row.contains(p));
        let fill = if over || at == Some(i as u32) {
            egui::Color32::from_rgb(58, 96, 150)
        } else {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 22)
        };
        painter.rect_filled(row, 5.0, fill);
        painter.galley(egui::pos2(row.min.x + 6.0, y + 4.0), g, white);
        if over && clicked {
            picked = Some(i as u32);
        }
        y += h + row_gap;
    }
    if picked.is_none() && !ui.ctx().egui_wants_keyboard_input() {
        use egui::Key;
        const KEYS: [Key; 9] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        ui.ctx().input(|i| {
            for (n, k) in KEYS.iter().enumerate().take(d.choices.len()) {
                if i.key_pressed(*k) {
                    picked = Some(n as u32);
                }
            }
            if d.choices.len() == 1 && i.key_pressed(Key::Enter) {
                picked = Some(0);
            }
        });
    }
    picked
}
