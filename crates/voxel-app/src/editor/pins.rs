//! Feedback pins: point at something in the world and say what should
//! change. The Pin tool (P) sticks a numbered note to the clicked spot,
//! saved with the camera you were looking through; the Pins tab lists
//! them. Agents read the notes over MCP (`pin_list`, `pin_view`), see the
//! exact spot and your view, and answer when they are done; they can
//! leave notes for you as well. Saved in `worlds/<w>/pins.toml`.

use glam::DVec3;
use voxel_api::query::RayHit;
use voxel_api::render::CameraPose;
use voxel_api::session::pins::{Pin, PinAdd, PinStatus};
use voxel_egui::egui::{self, Color32, Stroke};

use super::view::{ViewCam, box_edges};
use super::{Action, EditorState};

/// Clicks within this many points of a marker pick that pin.
const PICK_PX: f32 = 13.0;
const MARKER_R: f32 = 9.0;

/// A pin being written: placed in the world, not saved yet.
pub struct Draft {
    pub pos: [f64; 3],
    pub normal: [f64; 3],
    pub camera: CameraPose,
    pub selection: Option<[[f64; 3]; 2]>,
    /// Entity it is about, with a short description for the popup.
    pub entity: Option<(u32, String)>,
    pub text: String,
    /// Put the cursor in the text field on the first frame.
    focus: bool,
}

pub struct PinsUi {
    pub list: Vec<Pin>,
    pub draft: Option<Draft>,
    /// Highlighted in the viewport and the tab.
    pub selected: Option<u32>,
    pub show_markers: bool,
    pub show_done: bool,
    /// Asked to pin the selection box (the viewport knows the camera).
    pub pin_selection: bool,
    /// Notes and answers from others not looked at yet.
    pub unseen: usize,
}

impl Default for PinsUi {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            draft: None,
            selected: None,
            show_markers: true,
            show_done: false,
            pin_selection: false,
            unseen: 0,
        }
    }
}

impl PinsUi {
    pub fn open_count(&self) -> usize {
        self.list.iter().filter(|p| p.status == PinStatus::Open).count()
    }

    /// The bottom tab's name, with what is waiting.
    pub fn tab_label(&self) -> String {
        match (self.open_count(), self.unseen) {
            (0, 0) => "Pins".into(),
            (n, 0) => format!("Pins ({n})"),
            (n, u) => format!("Pins ({n}, {u} new)"),
        }
    }

    fn shown(&self, p: &Pin) -> bool {
        p.status == PinStatus::Open || self.show_done || self.selected == Some(p.id)
    }

    /// Take a fresh list from the session.
    pub fn set(&mut self, list: Vec<Pin>) {
        if self.selected.is_some_and(|id| !list.iter().any(|p| p.id == id)) {
            self.selected = None;
        }
        self.list = list;
    }
}

fn short(text: &str, max: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() > max {
        format!("{}...", one_line.chars().take(max).collect::<String>())
    } else {
        one_line
    }
}

/// What changed between two pin lists that `me` should hear about: notes
/// and answers written by someone else.
pub fn news(old: &[Pin], new: &[Pin], me: &str) -> Vec<String> {
    let mut out = Vec::new();
    for p in new {
        match old.iter().find(|o| o.id == p.id) {
            None if p.author != me => out.push(format!("pin {}: new note from {}: {}", p.id, p.author, short(&p.text, 100))),
            Some(o) if (o.reply != p.reply || o.status != p.status) && !p.reply.is_empty() && p.reply_author != me => {
                let what = if p.status == PinStatus::Done { "done" } else { "answer" };
                out.push(format!("pin {} {what}, {} says: {}", p.id, p.reply_author, short(&p.reply, 100)));
            }
            _ => {}
        }
    }
    out
}

fn pose_of(eng: &crate::engine::Engine) -> CameraPose {
    CameraPose {
        position: eng.camera.pos.to_metres().to_array(),
        yaw_deg: eng.camera.yaw.to_degrees(),
        pitch_deg: eng.camera.pitch.to_degrees(),
        fov_deg: eng.camera.hfov.to_degrees(),
    }
}

fn pin_colour(p: &Pin, me: &str) -> Color32 {
    match (p.status, p.author == me) {
        (PinStatus::Done, _) => Color32::from_rgb(95, 150, 105),
        (PinStatus::Open, true) => Color32::from_rgb(255, 140, 30),
        (PinStatus::Open, false) => Color32::from_rgb(70, 160, 255),
    }
}

/// A click in the viewport with the Pin tool: pick the pin under the
/// mouse, or start a note at the clicked spot.
pub fn click(st: &mut EditorState, eng: &crate::engine::Engine, hit: &RayHit, cam: &ViewCam, px: (f32, f32), ppp: f32) {
    let dist = |p: DVec3| {
        let (x, y) = cam.project(p)?;
        Some(((x - px.0).powi(2) + (y - px.1).powi(2)).sqrt() / ppp)
    };
    if st.pins.show_markers && st.pins.draft.is_none() {
        let near = st
            .pins
            .list
            .iter()
            .filter(|p| st.pins.shown(p))
            .filter_map(|p| Some((dist(DVec3::from_array(p.pos))?, p.id)))
            .filter(|(d, _)| *d < PICK_PX)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, id)) = near {
            st.pins.selected = Some(id);
            st.pins.unseen = 0;
            st.bottom_tab = super::ui::BottomTab::Pins;
            st.show_bottom = true;
            return;
        }
    }
    // A click on an entity's marker makes the note about that entity.
    let entity = st
        .entities
        .iter()
        .filter_map(|e| {
            let (lo, hi) = super::entities::bounds(e, None);
            let d = dist((lo + hi) * 0.5)?;
            (d < PICK_PX).then_some((d, e))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, e)| {
            let name = if e.name.is_empty() {
                e.kind.clone()
            } else {
                format!("{} \"{}\"", e.kind, e.name)
            };
            (e.id, name)
        });
    let text = st.pins.draft.take().map(|d| d.text).unwrap_or_default();
    st.pins.draft = Some(Draft {
        pos: hit.point,
        normal: hit.normal,
        camera: pose_of(eng),
        selection: None,
        entity,
        text,
        focus: true,
    });
}

/// Start a note about the selection box, if there is one.
fn pin_selection(st: &mut EditorState, eng: &crate::engine::Engine) {
    let Some((lo, hi)) = st.tools.selection else {
        st.log(true, "select a box first: Select tool (V), click two corners");
        return;
    };
    // The marker sits on top of the box, in the middle.
    let top = DVec3::new((lo.x + hi.x) * 0.5, hi.y, (lo.z + hi.z) * 0.5);
    let text = st.pins.draft.take().map(|d| d.text).unwrap_or_default();
    st.pins.draft = Some(Draft {
        pos: top.to_array(),
        normal: [0.0, 1.0, 0.0],
        camera: pose_of(eng),
        selection: Some([lo.to_array(), hi.to_array()]),
        entity: None,
        text,
        focus: true,
    });
}

fn marker(painter: &egui::Painter, at: egui::Pos2, label: &str, fill: Color32, ring: Option<Color32>) {
    painter.circle_filled(at + egui::vec2(1.0, 1.5), MARKER_R + 1.0, Color32::from_black_alpha(140));
    painter.circle_filled(at, MARKER_R, fill);
    painter.circle_stroke(at, MARKER_R, Stroke::new(1.5, Color32::from_black_alpha(220)));
    if let Some(c) = ring {
        painter.circle_stroke(at, MARKER_R + 3.0, Stroke::new(2.0, c));
    }
    painter.text(
        at,
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(if label.len() > 2 { 9.5 } else { 12.0 }),
        Color32::BLACK,
    );
}

/// How big the "New pin" popup is before it has been laid out once.
const POPUP_SIZE: egui::Vec2 = egui::vec2(316.0, 170.0);
/// Space kept between a pin's marker and its popup, points.
const POPUP_GAP: f32 = MARKER_R + 9.0;

/// Where the popup of a pin being written goes (its top left corner): a
/// box of `size` beside the marker at `at`, inside `view`, never over the
/// marker. Right of it and a little below when there is room; left of it
/// near the right edge; above or below it in a narrow view.
fn popup_pos(view: egui::Rect, at: egui::Pos2, size: egui::Vec2) -> egui::Pos2 {
    let view = view.shrink(4.0);
    let clamp = |v: f32, lo: f32, hi: f32| v.min(hi).max(lo);
    let (max_x, max_y) = (view.max.x - size.x, view.max.y - size.y);
    let beside = [at.x + POPUP_GAP, at.x - POPUP_GAP - size.x]
        .into_iter()
        .find(|x| *x >= view.min.x && *x <= max_x);
    if let Some(x) = beside {
        return egui::pos2(x, clamp(at.y + 14.0, view.min.y, max_y));
    }
    let x = clamp(at.x - size.x / 2.0, view.min.x, max_x);
    let over = [at.y + POPUP_GAP, at.y - POPUP_GAP - size.y]
        .into_iter()
        .find(|y| *y >= view.min.y && *y <= max_y);
    match over {
        Some(y) => egui::pos2(x, y),
        // A view smaller than the popup: nothing fits, stay inside.
        None => egui::pos2(clamp(at.x + POPUP_GAP, view.min.x, max_x), clamp(at.y + 14.0, view.min.y, max_y)),
    }
}

/// Where the popup was drawn last frame is kept under this id.
fn popup_id() -> egui::Id {
    egui::Id::unique("new_pin_popup_rect")
}

/// The popup of a pin being written, beside its marker at `at` (None:
/// the spot is out of view). Returns (save, cancel).
fn draft_window(ctx: &egui::Context, rect: egui::Rect, at: Option<egui::Pos2>, d: &mut Draft) -> (bool, bool) {
    let (mut save, mut cancel) = (false, false);
    // Its real size is known from the frame before.
    let size = ctx.data(|m| m.get_temp::<egui::Rect>(popup_id())).map_or(POPUP_SIZE, |r| r.size());
    let pos = match at {
        Some(at) => popup_pos(rect, at, size),
        None => rect.center() - size / 2.0,
    };
    let shown = egui::Window::new("New pin")
        .collapsible(false)
        .resizable(false)
        .movable(false)
        .current_pos(pos)
        .constrain_to(rect)
        .show(ctx, |ui| {
            ui.set_width(300.0);
            let about = match (&d.entity, d.selection) {
                (Some((id, name)), _) => format!("About entity {id} ({name})"),
                (None, Some([lo, hi])) => format!(
                    "About the selected box, {:.1} x {:.1} x {:.1} m",
                    hi[0] - lo[0],
                    hi[1] - lo[1],
                    hi[2] - lo[2]
                ),
                (None, None) => format!("At {:.1}, {:.1}, {:.1} m", d.pos[0], d.pos[1], d.pos[2]),
            };
            ui.weak(about);
            let r = ui.add(
                egui::TextEdit::multiline(&mut d.text)
                    .hint_text("What should change here?")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            if std::mem::take(&mut d.focus) {
                r.request_focus();
            }
            let (enter, esc) = ui.input(|i| {
                (
                    i.modifiers.command && i.key_pressed(egui::Key::Enter),
                    i.key_pressed(egui::Key::Escape),
                )
            });
            ui.horizontal(|ui| {
                let ready = !d.text.trim().is_empty();
                if ui
                    .add_enabled(ready, egui::Button::new("Save pin"))
                    .on_hover_text("Cmd/Ctrl+Enter")
                    .clicked()
                    || (ready && enter)
                {
                    save = true;
                }
                if ui.button("Cancel").clicked() || esc {
                    cancel = true;
                }
            });
            ui.weak("Saved with the view you have now, so your agent sees what you see.");
        });
    if let Some(r) = shown {
        ctx.data_mut(|m| m.insert_temp(popup_id(), r.response.rect));
    }
    (save, cancel)
}

/// Markers, the selected pin's box, the note under the mouse, and the
/// popup for a pin being written. Called from the viewport every frame.
pub fn viewport(
    ui: &egui::Ui,
    rect: egui::Rect,
    st: &mut EditorState,
    eng: &crate::engine::Engine,
    cam: &ViewCam,
    ppp: f32,
    seg: &dyn Fn(DVec3, DVec3, Stroke),
) {
    if std::mem::take(&mut st.pins.pin_selection) {
        pin_selection(st, eng);
    }
    let painter = ui.painter_at(rect);
    let to_pt = |p: (f32, f32)| egui::pos2(p.0 / ppp, p.1 / ppp);
    let mouse = st.tools.hover_px.map(to_pt);
    let yellow = Stroke::new(1.5, Color32::from_rgb(255, 210, 60));
    if st.pins.show_markers {
        let mut hovered: Option<&Pin> = None;
        for p in st.pins.list.iter().filter(|p| st.pins.shown(p)) {
            let selected = st.pins.selected == Some(p.id);
            if selected && let Some([lo, hi]) = p.selection {
                for (a, b) in box_edges(DVec3::from_array(lo), DVec3::from_array(hi)) {
                    seg(a, b, yellow);
                }
            }
            let Some(at) = cam.project(DVec3::from_array(p.pos)).map(to_pt) else {
                continue;
            };
            if !rect.expand(MARKER_R).contains(at) {
                continue;
            }
            marker(
                &painter,
                at,
                &p.id.to_string(),
                pin_colour(p, &st.author),
                selected.then_some(Color32::WHITE),
            );
            if mouse.is_some_and(|m| m.distance(at) < PICK_PX) {
                hovered = Some(p);
            }
        }
        // The note under the mouse, readable without opening the tab.
        if let (Some(p), Some(m), None) = (hovered, mouse, &st.pins.draft) {
            let mut text = format!("{} ({}): {}", p.id, p.author, p.text);
            if !p.replies.is_empty() {
                text.push('\n');
                text.push_str(&p.thread_text());
            }
            let galley = painter.layout(text, egui::FontId::proportional(13.0), Color32::WHITE, 300.0);
            let size = galley.size();
            let mut pos = m + egui::vec2(16.0, 12.0);
            pos.x = pos.x.min(rect.max.x - size.x - 8.0).max(rect.min.x + 8.0);
            pos.y = pos.y.min(rect.max.y - size.y - 8.0).max(rect.min.y + 8.0);
            painter.rect_filled(
                egui::Rect::from_min_size(pos, size).expand(6.0),
                4.0,
                Color32::from_black_alpha(215),
            );
            painter.galley(pos, galley, Color32::WHITE);
        }
    }

    let Some(d) = &mut st.pins.draft else { return };
    if let Some([lo, hi]) = d.selection {
        for (a, b) in box_edges(DVec3::from_array(lo), DVec3::from_array(hi)) {
            seg(a, b, yellow);
        }
    }
    let at = cam.project(DVec3::from_array(d.pos)).map(to_pt);
    if let Some(at) = at {
        marker(&painter, at, "+", Color32::from_rgb(255, 140, 30), Some(Color32::WHITE));
    }
    let (save, cancel) = draft_window(ui.ctx(), rect, at, d);
    if save && let Some(d) = st.pins.draft.take() {
        st.actions.push(Action::PinAdd(PinAdd {
            pos: d.pos,
            normal: Some(d.normal),
            text: d.text,
            camera: Some(d.camera),
            selection: d.selection,
            entity: d.entity.map(|e| e.0),
            ..Default::default()
        }));
        st.bottom_tab = super::ui::BottomTab::Pins;
    } else if cancel {
        st.pins.draft = None;
    }
}

/// The Pin tool's part of the Build tab.
pub fn panel(ui: &mut egui::Ui, st: &mut EditorState) {
    ui.label("Pin a note");
    ui.weak(
        "Click on anything in the world and type what should change there. Your AI agent reads the note, sees the exact spot and the view you had, and answers in the Pins tab below.",
    );
    selection_button(ui, st);
    if st.tools.selection.is_none() {
        ui.weak("To point at a whole area: Select tool (V), click two corners, then Pin selection.");
    }
    ui.weak("Click a numbered marker to pick that pin.");
}

/// "Pin selection": a note about the selected box.
pub fn selection_button(ui: &mut egui::Ui, st: &mut EditorState) {
    if st.tools.selection.is_some()
        && ui
            .button("Pin selection")
            .on_hover_text("Write a note about the selected box for your AI agent")
            .clicked()
    {
        st.pins.pin_selection = true;
    }
}

/// The Pins bottom tab.
pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    st.pins.unseen = 0;
    let mut actions = Vec::new();
    let me = st.author.clone();
    let pins = &mut st.pins;
    let (open, total) = (pins.open_count(), pins.list.len());
    ui.horizontal(|ui| {
        ui.label(format!("{open} open, {} done", total - open));
        ui.checkbox(&mut pins.show_done, "Show done");
        ui.checkbox(&mut pins.show_markers, "Show markers in the world");
        ui.weak("P: Pin tool. Click a number to fly to the view it was written from.");
    });
    if total == 0 {
        ui.add_space(6.0);
        ui.label("No pins yet.");
        ui.weak(
            "Press P, click on something in the world and type what should change (\"make this wall taller\", \"more trees here\"). Your AI agent reads the notes, sees exactly what you pointed at, and writes back here when it is done.",
        );
        return;
    }
    let rows: Vec<&Pin> = pins
        .list
        .iter()
        .rev()
        .filter(|p| pins.show_done || p.status == PinStatus::Open || pins.selected == Some(p.id))
        .collect();
    if rows.is_empty() {
        ui.weak("Nothing open. Tick Show done to see finished pins.");
    }
    let mut select = None;
    egui::Grid::new("pins").striped(true).num_columns(5).show(ui, |ui| {
        ui.strong("#");
        ui.strong("from");
        ui.strong("note");
        ui.strong("answer");
        ui.strong("");
        ui.end_row();
        for p in rows {
            let done = p.status == PinStatus::Done;
            let dim = |t: String| {
                if done {
                    egui::RichText::new(t).weak()
                } else {
                    egui::RichText::new(t)
                }
            };
            let number = egui::RichText::new(format!(" {} ", p.id))
                .strong()
                .color(Color32::BLACK)
                .background_color(pin_colour(p, &me));
            if ui
                .selectable_label(pins.selected == Some(p.id), number)
                .on_hover_text("Fly to the view this pin was written from")
                .clicked()
            {
                select = Some(p.id);
                actions.push(Action::SetCamera(p.camera));
            }
            ui.label(dim(p.author.clone()));
            let mut note = short(&p.text, 90);
            if p.selection.is_some() {
                note.push_str("  [box]");
            }
            if let Some(e) = p.entity {
                note.push_str(&format!("  [entity {e}]"));
            }
            ui.label(dim(note)).on_hover_text(&p.text);
            if p.reply.is_empty() {
                ui.weak(if done { "done" } else { "" });
            } else {
                let n = p.replies.len();
                let more = if n > 1 { format!(" ({n} replies)") } else { String::new() };
                ui.label(dim(format!("{}: {}{more}", p.reply_author, short(&p.reply, 90))))
                    .on_hover_text(p.thread_text());
            }
            ui.horizontal(|ui| {
                if done {
                    if ui
                        .small_button("Reopen")
                        .on_hover_text("Not right yet: put it back on the list")
                        .clicked()
                    {
                        actions.push(Action::PinDone(p.id, false));
                    }
                } else if ui.small_button("Done").clicked() {
                    actions.push(Action::PinDone(p.id, true));
                }
                if ui.small_button("Delete").clicked() {
                    actions.push(Action::PinDelete(p.id));
                }
            });
            ui.end_row();
        }
    });
    if select.is_some() {
        pins.selected = select;
    }
    st.actions.extend(actions);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(id: u32, author: &str) -> Pin {
        Pin {
            id,
            pos: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            text: "make this\n  taller".into(),
            author: author.into(),
            status: PinStatus::Open,
            created: 0,
            reply: String::new(),
            reply_author: String::new(),
            replies: Vec::new(),
            tags: Vec::new(),
            image: None,
            added_ms: 0,
            selection: None,
            entity: None,
            camera: CameraPose {
                position: [0.0, 5.0, 0.0],
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                fov_deg: 70.0,
            },
        }
    }

    /// The popup as the app shows it, for a marker at `at`: its rect
    /// after two frames (the second knows the real size).
    fn popup_rect(ctx: &egui::Context, view: egui::Rect, at: egui::Pos2) -> egui::Rect {
        let mut d = Draft {
            pos: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
            camera: pin(1, "me").camera,
            selection: None,
            entity: None,
            text: String::new(),
            focus: true,
        };
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            ..Default::default()
        };
        for _ in 0..3 {
            let mut full = ctx.run_ui(input(), |ui| {
                draft_window(ui.ctx(), view, Some(at), &mut d);
            });
            // No GPU here to take the font texture.
            full.textures_delta.clear();
        }
        ctx.data(|m| m.get_temp::<egui::Rect>(popup_id())).expect("the popup is shown")
    }

    #[test]
    fn the_new_pin_popup_stays_in_view_and_off_its_marker() {
        // The viewport: right of a side panel, above the bottom tabs.
        let view = egui::Rect::from_min_max(egui::pos2(260.0, 40.0), egui::pos2(1280.0, 620.0));
        let spots = [
            ("middle", egui::pos2(700.0, 300.0)),
            ("bottom right corner", egui::pos2(1270.0, 612.0)),
            ("right edge", egui::pos2(1275.0, 300.0)),
            ("bottom edge", egui::pos2(700.0, 615.0)),
            ("top left corner", egui::pos2(265.0, 45.0)),
            ("bottom left corner", egui::pos2(264.0, 616.0)),
            ("top right corner", egui::pos2(1276.0, 44.0)),
        ];
        for (name, at) in spots {
            let ctx = egui::Context::default();
            let r = popup_rect(&ctx, view, at);
            assert!(view.contains_rect(r), "{name}: popup {r:?} leaves the view {view:?}");
            let marker = egui::Rect::from_center_size(at, egui::Vec2::splat(MARKER_R * 2.0));
            assert!(!r.intersects(marker), "{name}: popup {r:?} covers the marker at {at:?}");
            // And it stays next to it, not somewhere else on screen.
            assert!(r.distance_to_pos(at) < 40.0, "{name}: popup {r:?} is far from {at:?}");
        }
        // Where there is room it opens right of the marker and below, as before.
        let r = popup_rect(&egui::Context::default(), view, egui::pos2(700.0, 300.0));
        assert!(r.min.x > 700.0 && r.min.y > 300.0, "{r:?}");
    }

    #[test]
    fn popup_placement_in_views_too_narrow_to_stand_beside_the_marker() {
        let size = egui::vec2(316.0, 170.0);
        // 400 wide: no room left or right of a marker in the middle.
        let view = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(400.0, 600.0));
        for at in [egui::pos2(200.0, 100.0), egui::pos2(200.0, 590.0)] {
            let r = egui::Rect::from_min_size(popup_pos(view, at, size), size);
            assert!(view.contains_rect(r), "{r:?}");
            assert!(!r.expand(MARKER_R).contains(at), "{r:?} covers {at:?}");
        }
        // Smaller than the popup: it still stays at the view's top left.
        let tiny = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(200.0, 100.0));
        let p = popup_pos(tiny, egui::pos2(100.0, 50.0), size);
        assert_eq!(p, egui::pos2(4.0, 4.0));
    }

    #[test]
    fn news_is_what_others_wrote() {
        let old = vec![pin(1, "sam")];
        // My own new pin is not news; an agent's is.
        let mut new = vec![pin(1, "sam"), pin(2, "sam"), pin(3, "agent")];
        assert_eq!(news(&old, &new, "sam"), vec!["pin 3: new note from agent: make this taller"]);
        // An agent resolving my pin with a reply is news.
        new[0].status = PinStatus::Done;
        new[0].reply = "raised it to 5 m".into();
        new[0].reply_author = "agent".into();
        let n = news(&old, &new[..1], "sam");
        assert_eq!(n, vec!["pin 1 done, agent says: raised it to 5 m"]);
        // Nothing changed: nothing to say. Marking done myself: nothing.
        assert!(news(&new, &new, "sam").is_empty());
        let mut mine = old.clone();
        mine[0].status = PinStatus::Done;
        assert!(news(&old, &mine, "sam").is_empty());
    }

    #[test]
    fn tab_label_counts_open_and_new() {
        let mut ui = PinsUi::default();
        assert_eq!(ui.tab_label(), "Pins");
        let mut done = pin(2, "sam");
        done.status = PinStatus::Done;
        ui.set(vec![pin(1, "sam"), done]);
        assert_eq!(ui.tab_label(), "Pins (1)");
        ui.unseen = 2;
        assert_eq!(ui.tab_label(), "Pins (1, 2 new)");
        ui.selected = Some(9);
        ui.set(vec![pin(1, "sam")]);
        assert_eq!(ui.selected, None);
    }
}
