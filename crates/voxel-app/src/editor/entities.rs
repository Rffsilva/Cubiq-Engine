//! Entity tool: place, pick and change level entities (spawn points,
//! trigger zones, props, and kinds scripts give meaning to).

use glam::DVec3;
use voxel_api::query::RayHit;
use voxel_api::session::entities::{EntityPlace, EntityUpdate, LevelEntity};
use voxel_egui::egui::{self, Color32, Stroke};

use super::tools::StampState;
use super::view::{ViewCam, box_edges};
use super::{Action, EditorState};

/// Kinds offered in the picker; "other" takes a typed name.
const KINDS: [(&str, &str); 4] = [
    ("spawn", "Players appear here when they join"),
    ("trigger", "A box that tells scripts when players enter or leave"),
    ("prop", "A prefab drawn as its own object (it can move later)"),
    ("other", "Any kind your scripts use: coin, door, enemy..."),
];

/// Clicks within this many points of an entity pick it.
const PICK_PX: f32 = 14.0;

pub struct EntityTool {
    pub kind: String,
    pub custom: String,
    pub model: Option<String>,
    pub size: [f64; 3],
    pub name: String,
    pub selected: Option<u32>,
    /// The next click moves the selected entity there.
    pub moving: bool,
    /// Edit buffer for the selected entity's props (JSON text).
    pub props_text: String,
    pub props_for: Option<u32>,
    /// Edit buffers for the selected entity's name and script: what is
    /// typed stays here until the field is left.
    pub name_text: String,
    pub script_text: String,
    /// Why the props text was not taken.
    pub props_problem: Option<String>,
}

impl Default for EntityTool {
    fn default() -> Self {
        Self {
            kind: "spawn".into(),
            custom: "coin".into(),
            model: None,
            size: [2.0, 2.0, 2.0],
            name: String::new(),
            selected: None,
            moving: false,
            props_text: "{}".into(),
            props_for: None,
            name_text: String::new(),
            script_text: String::new(),
            props_problem: None,
        }
    }
}

impl EntityTool {
    fn kind_to_place(&self) -> String {
        if self.kind == "other" {
            self.custom.trim().to_string()
        } else {
            self.kind.clone()
        }
    }
}

/// Where a click puts an entity: on top of the clicked voxel.
pub fn place_point(hit: &RayHit, voxel: f64) -> DVec3 {
    StampState::at(hit, voxel)
}

/// The box drawn for an entity.
pub fn bounds(e: &LevelEntity, model_size: Option<[f64; 3]>) -> (DVec3, DVec3) {
    let p = DVec3::from_array(e.pos);
    let s = match (e.size, model_size, e.kind.as_str()) {
        (Some(s), _, _) => DVec3::from_array(s),
        (None, Some(m), _) => DVec3::from_array(m),
        (None, None, "spawn") => DVec3::new(0.6, 1.8, 0.6),
        _ => DVec3::splat(0.5),
    };
    (p - DVec3::new(s.x / 2.0, 0.0, s.z / 2.0), p + DVec3::new(s.x / 2.0, s.y, s.z / 2.0))
}

pub fn colour(kind: &str) -> Color32 {
    match kind {
        "spawn" => Color32::from_rgb(90, 230, 120),
        "trigger" => Color32::from_rgb(255, 160, 60),
        "prop" => Color32::from_rgb(200, 200, 200),
        _ => Color32::from_rgb(90, 200, 255),
    }
}

/// A click in the viewport with the entity tool: move the selected entity,
/// pick one near the mouse, or place a new one.
pub fn click(st: &mut EditorState, hit: &RayHit, cam: &ViewCam, px: (f32, f32), ppp: f32, voxel: f64) {
    let at = place_point(hit, voxel);
    let t = &mut st.entity_tool;
    if t.moving
        && let Some(id) = t.selected
    {
        t.moving = false;
        st.actions.push(Action::EntityUpdate(EntityUpdate {
            id,
            pos: Some(at.to_array()),
            ..Default::default()
        }));
        return;
    }
    let near = st
        .entities
        .iter()
        .filter_map(|e| {
            let (lo, hi) = bounds(e, None);
            let c = (lo + hi) * 0.5;
            let (x, y) = cam.project(c)?;
            let d = ((x - px.0).powi(2) + (y - px.1).powi(2)).sqrt() / ppp;
            (d < PICK_PX).then_some((d, e.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((_, id)) = near {
        t.selected = Some(id);
        return;
    }
    let kind = t.kind_to_place();
    let size = (kind == "trigger").then_some(t.size);
    let model = if kind == "spawn" || kind == "trigger" {
        None
    } else {
        t.model.clone()
    };
    st.actions.push(Action::EntityPlace(EntityPlace {
        kind,
        name: t.name.trim().to_string(),
        pos: at.to_array(),
        yaw: 0.0,
        model,
        size,
        script: None,
        rig: None,
        props: Default::default(),
    }));
    t.name.clear();
}

/// Viewport gizmos for every entity.
pub fn draw(st: &EditorState, seg: &dyn Fn(DVec3, DVec3, Stroke), label: &dyn Fn(DVec3, String, Color32)) {
    for e in &st.entities {
        let selected = st.entity_tool.selected == Some(e.id);
        let col = colour(&e.kind);
        let w = if selected { 3.0 } else { 1.5 };
        let (lo, hi) = bounds(e, None);
        for (a, b) in box_edges(lo, hi) {
            seg(a, b, Stroke::new(w, col));
        }
        // Facing arrow from the bottom centre.
        let p = DVec3::from_array(e.pos);
        let r = e.yaw.to_radians();
        let fwd = DVec3::new(r.cos(), 0.0, r.sin()) * 0.6;
        seg(
            p + DVec3::Y * 0.05,
            p + DVec3::Y * 0.05 + fwd,
            Stroke::new(w, Color32::from_rgb(230, 80, 80)),
        );
        let text = if e.name.is_empty() {
            format!("{} #{}", e.kind, e.id)
        } else {
            format!("{} {}", e.kind, e.name)
        };
        label(DVec3::new(p.x, hi.y + 0.15, p.z), text, col);
    }
}

/// A one-line text field over an edit buffer that outlives the frame.
/// Returns the trimmed text when the field is left (Tab, Enter, a click
/// elsewhere) holding something other than `current`.
fn commit_field(ui: &mut egui::Ui, buf: &mut String, current: &str, hint: &str, tip: &str) -> Option<String> {
    let mut r = ui.add(egui::TextEdit::singleline(buf).desired_width(150.0).hint_text(hint));
    if !tip.is_empty() {
        r = r.on_hover_text(tip);
    }
    let text = buf.trim();
    (r.lost_focus() && text != current).then(|| text.to_string())
}

/// The tool panel: what to place, the list, and the selected entity.
pub fn panel(ui: &mut egui::Ui, st: &mut EditorState) {
    let mut actions = Vec::new();
    let prefabs: Vec<String> = st.library.prefabs.iter().map(|p| p.name.clone()).collect();
    let t = &mut st.entity_tool;
    ui.label("Place");
    ui.horizontal_wrapped(|ui| {
        for (k, tip) in KINDS {
            ui.selectable_value(&mut t.kind, k.to_string(), k).on_hover_text(tip);
        }
    });
    if t.kind == "other" {
        ui.horizontal(|ui| {
            ui.label("Kind");
            ui.add(egui::TextEdit::singleline(&mut t.custom).desired_width(120.0));
        });
    }
    if t.kind == "trigger" {
        ui.horizontal(|ui| {
            ui.label("Size m");
            for v in &mut t.size {
                ui.add(egui::DragValue::new(v).range(0.25..=256.0).speed(0.05));
            }
        });
    }
    if t.kind == "prop" || t.kind == "other" {
        egui::ComboBox::from_label("Model")
            .selected_text(t.model.clone().unwrap_or_else(|| "none".into()))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut t.model, None, "none");
                for p in &prefabs {
                    ui.selectable_value(&mut t.model, Some(p.clone()), p);
                }
            });
    }
    ui.horizontal(|ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut t.name).desired_width(120.0).hint_text("optional"));
    });
    ui.weak("Left click: place on the surface, or pick an entity near the mouse.");

    ui.separator();
    ui.label(format!("Entities in this world ({})", st.entities.len()));
    egui::ScrollArea::vertical().id_salt("entities").max_height(160.0).show(ui, |ui| {
        for e in &st.entities {
            let text = if e.name.is_empty() {
                format!("#{}  {}", e.id, e.kind)
            } else {
                format!("#{}  {}  {}", e.id, e.kind, e.name)
            };
            if ui
                .selectable_label(t.selected == Some(e.id), egui::RichText::new(text).color(colour(&e.kind)))
                .clicked()
            {
                t.selected = Some(e.id);
            }
        }
    });

    let Some(e) = t.selected.and_then(|id| st.entities.iter().find(|e| e.id == id)).cloned() else {
        return;
    };
    if t.props_for != Some(e.id) {
        t.props_for = Some(e.id);
        t.props_text = serde_json::to_string(&e.props).unwrap_or_else(|_| "{}".into());
        t.name_text = e.name.clone();
        t.script_text = e.script.clone().unwrap_or_default();
        t.props_problem = None;
    }
    ui.separator();
    ui.label(format!("Selected: {} #{}", e.kind, e.id));
    ui.monospace(format!("at [{:.2}, {:.2}, {:.2}]", e.pos[0], e.pos[1], e.pos[2]));
    let mut upd = EntityUpdate {
        id: e.id,
        ..Default::default()
    };
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Name");
        if let Some(name) = commit_field(ui, &mut t.name_text, &e.name, "optional", "") {
            upd.name = Some(name);
            changed = true;
        }
    });
    let mut yaw = e.yaw;
    ui.horizontal(|ui| {
        ui.label("Facing");
        if ui
            .add(egui::DragValue::new(&mut yaw).range(-360.0..=360.0).suffix(" deg"))
            .changed()
        {
            upd.yaw = Some(yaw);
            changed = true;
        }
        if ui.small_button("+90").clicked() {
            upd.yaw = Some((e.yaw + 90.0).rem_euclid(360.0));
            changed = true;
        }
    });
    if let Some(mut size) = e.size {
        ui.horizontal(|ui| {
            ui.label("Size m");
            let mut any = false;
            for v in &mut size {
                any |= ui.add(egui::DragValue::new(v).range(0.25..=256.0).speed(0.05)).changed();
            }
            if any {
                upd.size = Some(size);
                changed = true;
            }
        });
    }
    ui.horizontal(|ui| {
        ui.label("Script");
        let tip =
            "A script of this project (Scripts tab), or a built-in kit behaviour: kit/pickup, kit/door, kit/checkpoint... Empty: none.";
        if let Some(script) = commit_field(
            ui,
            &mut t.script_text,
            e.script.as_deref().unwrap_or(""),
            "name, or kit/pickup",
            tip,
        ) {
            upd.script = Some(script);
            changed = true;
        }
    });
    if st.anim.dirty {
        st.anim.dirty = false;
        actions.push(Action::AnimRefresh);
    }
    ui.horizontal(|ui| {
        ui.label("Rig");
        let current = e.rig.clone().unwrap_or_default();
        egui::ComboBox::from_id_salt("entity_rig")
            .selected_text(if current.is_empty() { "(none)" } else { current.as_str() })
            .show_ui(ui, |ui| {
                let mut pick = current.clone();
                ui.selectable_value(&mut pick, String::new(), "(none)");
                for r in &st.anim.list {
                    ui.selectable_value(&mut pick, r.name.clone(), &r.name);
                }
                if pick != current {
                    upd.rig = Some(pick);
                    changed = true;
                }
            })
            .response
            .on_hover_text("Draw it from a rig's parts, animated (Animation tab)");
    });
    ui.label("Props (JSON)");
    if ui
        .add(egui::TextEdit::multiline(&mut t.props_text).desired_rows(2).code_editor())
        .lost_focus()
    {
        match serde_json::from_str(&t.props_text) {
            Ok(p) => {
                t.props_problem = None;
                if p != e.props {
                    upd.props = Some(p);
                    changed = true;
                }
            }
            Err(err) => t.props_problem = Some(format!("not valid JSON, not saved: {err}")),
        }
    }
    if let Some(p) = &t.props_problem {
        ui.colored_label(Color32::from_rgb(255, 120, 100), p);
    }
    if changed {
        actions.push(Action::EntityUpdate(upd));
    }
    ui.horizontal(|ui| {
        if ui
            .selectable_label(t.moving, "Move")
            .on_hover_text("Then click where it should go")
            .clicked()
        {
            t.moving = !t.moving;
        }
        if ui.button("Go to").clicked() {
            actions.push(Action::Teleport(DVec3::from_array(e.pos) + DVec3::new(0.0, 2.0, -4.0)));
        }
        if ui.button("Delete").clicked() {
            actions.push(Action::EntityDelete(e.id));
            t.selected = None;
        }
    });
    st.actions.extend(actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One egui frame showing a `commit_field` over `buf`; `focus` puts
    /// the cursor in it first. Returns what the field committed.
    fn frame(ctx: &egui::Context, buf: &mut String, current: &str, events: Vec<egui::Event>, focus: bool) -> Option<String> {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0))),
            events,
            ..Default::default()
        };
        let mut out = None;
        let mut full = ctx.run_ui(raw, |ui| {
            if focus {
                // The field is the first widget: the id it is about to get.
                let id = ui.next_auto_id();
                ui.memory_mut(|m| m.request_focus(id));
            }
            out = commit_field(ui, buf, current, "hint", "");
        });
        // No GPU here to take the font texture.
        full.textures_delta.clear();
        out
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn typed_text_survives_frames_and_commits_when_the_field_is_left() {
        let ctx = egui::Context::default();
        // The buffer starts as the entity's script (none).
        let mut buf = String::new();
        assert_eq!(frame(&ctx, &mut buf, "", vec![], true), None);
        // Each key arrives in its own frame; nothing is saved while typing.
        for part in ["kit/", "pick", "up "] {
            assert_eq!(frame(&ctx, &mut buf, "", vec![egui::Event::Text(part.into())], false), None);
        }
        assert_eq!(buf, "kit/pickup ");
        // Enter leaves the field: the trimmed text is the new script.
        assert_eq!(
            frame(&ctx, &mut buf, "", vec![key(egui::Key::Enter)], false).as_deref(),
            Some("kit/pickup")
        );
        // Leaving a field that still holds the current value changes nothing.
        let mut same = "kit/pickup".to_string();
        assert_eq!(frame(&ctx, &mut same, "kit/pickup", vec![], true), None);
        assert_eq!(frame(&ctx, &mut same, "kit/pickup", vec![key(egui::Key::Enter)], false), None);
    }
}
