//! Screens tab: game screens (HUDs and menus, crate voxel-ui). The text is
//! the screen file itself (`assets/ui/<name>.toml`); "Preview on viewport"
//! draws it over the world with its example values, where clicking an
//! element selects it and dragging moves it. Games show screens with
//! `game.ui(player, name)` and fill them with `game.ui_set`; in play mode
//! the player's screen is drawn the same way and its buttons click.

use std::collections::BTreeMap;

use voxel_api::session::screens::ScreenInfo;
use voxel_egui::egui::{self, Color32, Stroke};
use voxel_ui::{Anchor, Kind, Layout, Placed};

use super::{Action, EditorState};

#[derive(Default)]
pub struct ScreensUi {
    pub list: Vec<ScreenInfo>,
    pub loaded: bool,
    pub open: Option<String>,
    pub text: String,
    pub problem: Option<String>,
    /// Draw the screen over the viewport.
    pub preview: bool,
    /// Element picked in the preview (index into the layout's elements).
    pub selected: Option<usize>,
    /// Dragging an element: its index and where the pointer grabbed it,
    /// from its top-left corner, points.
    drag: Option<(usize, egui::Vec2)>,
    /// The text last parsed and its layout (None: it does not parse).
    cached: Option<(String, Option<Layout>)>,
    new_name: String,
}

impl ScreensUi {
    pub fn opened(&mut self, name: String, l: &Layout) {
        self.text = voxel_ui::to_text(l).unwrap_or_default();
        self.open = Some(name);
        self.problem = None;
        self.selected = None;
        self.drag = None;
    }

    /// The text as a layout, parsed once per change.
    pub fn layout(&mut self) -> Option<&Layout> {
        if self.cached.as_ref().is_none_or(|(t, _)| *t != self.text) {
            self.cached = Some((self.text.clone(), voxel_ui::parse(&self.text).ok()));
        }
        self.cached.as_ref().and_then(|(_, l)| l.as_ref())
    }

    /// The text as a layout to save, or the first problem.
    pub fn parse(&mut self) -> Option<Layout> {
        match voxel_ui::parse(&self.text) {
            Ok(l) => match l.problems().into_iter().next() {
                None => {
                    self.problem = None;
                    Some(l)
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

    /// Change the layout and write it back as text.
    fn change(&mut self, f: impl FnOnce(&mut Layout)) {
        let Some(mut l) = self.layout().cloned() else {
            self.problem = Some("fix the text first".into());
            return;
        };
        f(&mut l);
        self.text = voxel_ui::to_text(&l).unwrap_or_default();
        self.problem = None;
    }

    fn add(&mut self, kind: Kind) {
        let mut at = None;
        self.change(|l| at = Some(l.add(kind)));
        if at.is_some() {
            self.selected = at;
        }
    }
}

fn anchor_name(a: Anchor) -> &'static str {
    match a {
        Anchor::TopLeft => "top left",
        Anchor::Top => "top",
        Anchor::TopRight => "top right",
        Anchor::Left => "left",
        Anchor::Center => "center",
        Anchor::Right => "right",
        Anchor::BottomLeft => "bottom left",
        Anchor::Bottom => "bottom",
        Anchor::BottomRight => "bottom right",
    }
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    if !st.screens.loaded {
        st.screens.loaded = true;
        st.actions.push(Action::ScreensRefresh);
    }
    let c = &mut st.screens;
    let mut actions = Vec::new();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(210.0);
            ui.label("Screens");
            egui::ScrollArea::vertical().id_salt("screen list").max_height(150.0).show(ui, |ui| {
                for i in &c.list {
                    let on = c.open.as_deref() == Some(i.name.as_str());
                    let label = format!("{}  ({} elements)", i.name, i.elements);
                    let mut hover = i.description.clone();
                    if !i.buttons.is_empty() {
                        hover += &format!("\nbuttons: {}", i.buttons.join(", "));
                    }
                    if !i.values.is_empty() {
                        hover += &format!("\nvalues: {}", i.values.join(", "));
                    }
                    if ui.selectable_label(on, label).on_hover_text(hover).clicked() {
                        actions.push(Action::ScreenOpen(i.name.clone()));
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut c.new_name).hint_text("new name").desired_width(110.0));
                if ui
                    .button("New")
                    .on_hover_text("Start with a health bar, a score and a message line")
                    .clicked()
                    && !c.new_name.trim().is_empty()
                {
                    let name = c.new_name.trim().to_string();
                    c.opened(name, &voxel_ui::example());
                    c.preview = true;
                    c.new_name.clear();
                }
            });
            ui.checkbox(&mut c.preview, "Preview on viewport")
                .on_hover_text("Draw the screen over the world with its example values. Click an element there to pick it, drag to move it.");
        });
        ui.separator();
        ui.vertical(|ui| {
            let Some(name) = c.open.clone() else {
                ui.weak("Pick a screen or make a new one. A screen is a HUD (health, score) or a menu (buttons) drawn over the game. Scripts show it with game.ui(player, name) and fill in values with game.ui_set(player, \"score\", 10).");
                return;
            };
            ui.horizontal(|ui| {
                ui.strong(&name);
                if ui.button("Save").clicked()
                    && let Some(l) = c.parse()
                {
                    actions.push(Action::ScreenSave(name.clone(), l));
                }
                if ui.button("Delete").clicked() {
                    actions.push(Action::ScreenDelete(name.clone()));
                }
                ui.separator();
                for (label, kind) in [
                    ("Add text", Kind::Text),
                    ("Add bar", Kind::Bar),
                    ("Add panel", Kind::Panel),
                    ("Add button", Kind::Button),
                    ("Add item slot", Kind::Slot),
                    ("Add input field", Kind::Input),
                ] {
                    if ui.button(label).clicked() {
                        c.add(kind);
                        c.preview = true;
                    }
                }
            });
            if let Some(p) = &c.problem {
                ui.colored_label(egui::Color32::from_rgb(240, 120, 100), p);
            }
            selected_fields(ui, c);
            ui.weak("Sizes are pixels of a 1920 x 1080 screen; other screens scale with their height. anchor pins an element to a corner, edge or the centre; offset moves it from there. text can show values: \"Score: {score}\". preview holds example values.");
            egui::ScrollArea::vertical().id_salt("screen text").show(ui, |ui| {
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

/// Small fields for the element picked in the preview.
fn selected_fields(ui: &mut egui::Ui, c: &mut ScreensUi) {
    let Some(i) = c.selected else {
        if c.preview {
            ui.weak("Click an element in the viewport to pick it.");
        }
        return;
    };
    let Some(mut e) = c.layout().and_then(|l| l.elements.get(i)).cloned() else {
        c.selected = None;
        return;
    };
    let before = e.clone();
    let mut remove = false;
    ui.horizontal(|ui| {
        ui.label(format!("{:?}", e.kind).to_lowercase());
        ui.label("id");
        ui.add(egui::TextEdit::singleline(&mut e.id).desired_width(90.0));
        ui.label("anchor");
        egui::ComboBox::from_id_salt("screen anchor")
            .selected_text(anchor_name(e.anchor))
            .show_ui(ui, |ui| {
                for a in Anchor::ALL {
                    ui.selectable_value(&mut e.anchor, a, anchor_name(a));
                }
            });
        ui.label("size");
        ui.add(egui::DragValue::new(&mut e.size[0]).range(1.0..=4000.0).speed(2.0));
        ui.add(egui::DragValue::new(&mut e.size[1]).range(1.0..=4000.0).speed(2.0));
        ui.label("font");
        ui.add(egui::DragValue::new(&mut e.font).range(4.0..=300.0));
        if ui.button("Remove").clicked() {
            remove = true;
        }
    });
    ui.horizontal(|ui| {
        ui.label("text");
        ui.add(egui::TextEdit::singleline(&mut e.text).desired_width(200.0));
        if e.kind == Kind::Slot {
            ui.label("item value");
            ui.add(egui::TextEdit::singleline(&mut e.value).desired_width(80.0));
            ui.checkbox(&mut e.click, "can be clicked");
        }
        if e.kind == Kind::Bar {
            ui.label("value");
            ui.add(egui::TextEdit::singleline(&mut e.value).desired_width(80.0));
            ui.label("max");
            ui.add(egui::TextEdit::singleline(&mut e.max).desired_width(50.0));
        }
        ui.label("show if");
        ui.add(egui::TextEdit::singleline(&mut e.show_if).desired_width(80.0))
            .on_hover_text("Shown only while this value is set (and not 0, \"\" or false). Empty: always shown.");
    });
    if remove {
        c.change(|l| {
            if i < l.elements.len() {
                l.elements.remove(i);
            }
        });
        c.selected = None;
    } else if e != before {
        // Keep it where it is on screen when its anchor changes.
        if e.anchor != before.anchor {
            let r = before.rect(voxel_ui::DESIGN_WIDTH, voxel_ui::DESIGN_HEIGHT);
            let o = e.offset_for(r[0], r[1], voxel_ui::DESIGN_WIDTH, voxel_ui::DESIGN_HEIGHT);
            e.offset = o.map(f64::round);
        }
        c.change(|l| {
            if let Some(x) = l.elements.get_mut(i) {
                *x = e;
            }
        });
    }
}

fn col(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

fn screen_rect(rect: egui::Rect, p: &Placed) -> egui::Rect {
    egui::Rect::from_min_size(
        rect.min + egui::vec2(p.rect[0] as f32, p.rect[1] as f32),
        egui::vec2(p.rect[2] as f32, p.rect[3] as f32),
    )
}

/// Pictures of the prefabs slots show.
#[derive(Clone, Default)]
pub struct Icons {
    /// Drawn pixels not uploaded yet, and textures (None: no such prefab).
    pub pixels: Vec<(String, voxel_api::render::Image)>,
    pub textures: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    /// Game time now (seconds, as `game.time()`), for cooldown sweeps.
    pub time: f64,
}

impl std::fmt::Debug for Icons {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Icons({})", self.textures.len())
    }
}

impl Icons {
    /// Pixels of an item's picture.
    pub const PX: u32 = 96;

    /// Upload pictures drawn since the last frame.
    pub fn upload(&mut self, ctx: &egui::Context) {
        for (name, i) in self.pixels.drain(..) {
            let img = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
            let t = ctx.load_texture(format!("item-{name}"), img, egui::TextureOptions::LINEAR);
            self.textures.insert(name, Some(t));
        }
    }

    /// Draw pictures this screen needs and does not have, a few a frame.
    pub fn fetch(
        &mut self,
        layout: &Layout,
        values: &BTreeMap<String, serde_json::Value>,
        mut draw: impl FnMut(&str) -> Option<voxel_api::render::Image>,
    ) {
        for e in &layout.elements {
            if self.pixels.len() >= 8 {
                return;
            }
            let icon = match e.kind {
                Kind::Slot => voxel_ui::SlotItem::read(values.get(&e.value)).icon,
                Kind::Icon => voxel_ui::fill(&e.text, values),
                _ => continue,
            };
            if icon.is_empty() || self.textures.contains_key(&icon) {
                continue;
            }
            self.textures.insert(icon.clone(), None);
            if let Some(i) = draw(&icon) {
                self.pixels.push((icon, i));
            }
        }
    }
}

/// An item's picture, count and wear bar in a slot.
fn draw_item(painter: &egui::Painter, r: egui::Rect, p: &Placed, item: &voxel_ui::SlotItem, icons: &Icons) {
    if !item.icon.is_empty() {
        let inner = r.shrink(r.height() * 0.1);
        let tint = if item.dim { Color32::from_white_alpha(80) } else { Color32::WHITE };
        match icons.textures.get(&item.icon) {
            Some(Some(t)) => {
                let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
                painter.image(t.id(), inner, uv, tint);
            }
            _ => {
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    &item.icon,
                    game_font(painter, (r.height() * 0.2).max(1.0)),
                    Color32::WHITE,
                );
            }
        }
    }
    let n = item.count_text();
    if !n.is_empty() {
        let font = game_font(painter, (p.font as f32).clamp(1.0, r.height() * 0.5));
        let at = r.right_bottom() - egui::vec2(r.width() * 0.07, r.height() * 0.01);
        let d = (font.size * 0.08).max(1.0);
        painter.text(
            at + egui::vec2(d, d),
            egui::Align2::RIGHT_BOTTOM,
            &n,
            font.clone(),
            Color32::from_black_alpha(230),
        );
        painter.text(at, egui::Align2::RIGHT_BOTTOM, &n, font, col(p.color));
    }
    if let Some((share, secs)) = item.cooling(icons.time) {
        draw_sweep(painter, r, share as f32);
        if let Some(s) = secs.filter(|s| *s >= 1.0) {
            let font = game_font(painter, (r.height() * 0.34).max(1.0));
            let t = format!("{}", s.ceil() as i64);
            painter.text(
                r.center() + egui::vec2(1.0, 1.0),
                egui::Align2::CENTER_CENTER,
                &t,
                font.clone(),
                Color32::BLACK,
            );
            painter.text(r.center(), egui::Align2::CENTER_CENTER, &t, font, Color32::WHITE);
        }
    }
    if let Some(left) = item.left.filter(|l| *l < 0.999) {
        let h = (r.height() * 0.06).max(2.0);
        let mut b = egui::Rect::from_min_size(
            egui::pos2(r.min.x + r.width() * 0.14, r.max.y - h * 2.4),
            egui::vec2(r.width() * 0.72, h),
        );
        painter.rect_filled(b, 0.0, Color32::BLACK);
        let l = left.clamp(0.0, 1.0) as f32;
        b.set_width(b.width() * l);
        painter.rect_filled(b, 0.0, Color32::from_rgb((255.0 * (1.0 - l)) as u8, (220.0 * l) as u8 + 20, 40));
    }
}

/// A dark wedge over a slot for the share still cooling down, from 12
/// o'clock clockwise to where it ends (it shrinks as `share` falls).
fn draw_sweep(painter: &egui::Painter, r: egui::Rect, share: f32) {
    let painter = painter.with_clip_rect(r.intersect(painter.clip_rect()));
    let c = r.center();
    let rad = r.width().hypot(r.height());
    let mut mesh = egui::Mesh::default();
    let shade = Color32::from_black_alpha(150);
    mesh.colored_vertex(c, shade);
    let steps = (48.0 * share).ceil().max(1.0) as u32;
    // The wedge left over is the part still to come: from the angle the
    // sweep has reached round to 12 o'clock.
    let start = (1.0 - share) * std::f32::consts::TAU;
    for i in 0..=steps {
        let a = start + share * std::f32::consts::TAU * i as f32 / steps as f32;
        mesh.colored_vertex(c + egui::vec2(a.sin(), -a.cos()) * rad, shade);
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The box that tells what the mouse is over.
fn draw_tip(painter: &egui::Painter, at: egui::Pos2, tip: &str, scale: f32) {
    let size = 24.0 * scale;
    let lines: Vec<_> = tip
        .lines()
        .enumerate()
        .map(|(i, l)| {
            let c = if i == 0 { Color32::WHITE } else { Color32::from_rgb(170, 176, 200) };
            painter.layout_no_wrap(l.to_string(), game_font(painter, if i == 0 { size } else { size * 0.82 }), c)
        })
        .collect();
    let w = lines.iter().map(|g| g.size().x).fold(0.0, f32::max);
    let h: f32 = lines.iter().map(|g| g.size().y).sum();
    let pad = 9.0 * scale;
    let mut b = egui::Rect::from_min_size(
        at + egui::vec2(18.0 * scale, -10.0 * scale),
        egui::vec2(w + pad * 2.0, h + pad * 2.0),
    );
    let room = painter.clip_rect();
    if b.max.x > room.max.x {
        b = b.translate(egui::vec2(at.x - 12.0 * scale - b.max.x, 0.0));
    }
    b = b.translate(egui::vec2(0.0, (room.max.y - b.max.y).min(0.0) + (room.min.y - b.min.y).max(0.0)));
    painter.rect_filled(b, 4.0 * scale, Color32::from_rgba_unmultiplied(16, 12, 26, 242));
    painter.rect_stroke(
        b,
        4.0 * scale,
        Stroke::new(1.5, Color32::from_rgb(92, 74, 140)),
        egui::StrokeKind::Inside,
    );
    let mut y = b.min.y + pad;
    for g in lines {
        let step = g.size().y;
        painter.galley(egui::pos2(b.min.x + pad, y), g, Color32::WHITE);
        y += step;
    }
}

/// Draw a screen over the viewport `rect`. Placed in points, so text
/// sizes come out right at any pixels-per-point. `edit`: thin outlines
/// round every element and a yellow one round `selected`.
pub fn draw(
    ui: &egui::Ui,
    rect: egui::Rect,
    layout: &Layout,
    values: &BTreeMap<String, serde_json::Value>,
    edit: Option<Option<usize>>,
    hover: Option<egui::Pos2>,
    icons: &Icons,
) {
    let painter = ui.painter_at(rect);
    let placed = layout.place(rect.width() as f64, rect.height() as f64, values);
    for p in &placed {
        let mut r = screen_rect(rect, p);
        if p.follow && edit.is_none() {
            // The carried stack: at the pointer, and only with one.
            let Some(h) = hover else { continue };
            r = egui::Rect::from_center_size(h, r.size());
        }
        let round = |k: f32| (r.height() * k).min(10.0);
        let text_col = if p.kind == Kind::Bar { Color32::WHITE } else { col(p.color) };
        match p.kind {
            Kind::Panel => {
                if let Some(bg) = p.background {
                    painter.rect_filled(r, round(0.04), col(bg));
                }
            }
            Kind::Bar => {
                let bg = p.background.map_or(Color32::from_black_alpha(150), col);
                painter.rect_filled(r, round(0.2), bg);
                let mut f = r;
                f.set_width(r.width() * p.fill as f32);
                if f.width() > 0.5 {
                    painter.rect_filled(f, round(0.2), col(p.color));
                }
            }
            Kind::Button => {
                let bg = p.background.map_or(Color32::from_rgba_unmultiplied(43, 93, 140, 230), col);
                painter.rect_filled(r, round(0.2), bg);
                if hover.is_some_and(|h| r.contains(h)) {
                    painter.rect_filled(r, round(0.2), Color32::from_white_alpha(40));
                }
                painter.rect_stroke(
                    r,
                    round(0.2),
                    Stroke::new(1.0, Color32::from_white_alpha(110)),
                    egui::StrokeKind::Inside,
                );
            }
            Kind::Input => {
                let bg = p.background.map_or(Color32::from_black_alpha(170), col);
                painter.rect_filled(r, round(0.15), bg);
                painter.rect_stroke(
                    r,
                    round(0.15),
                    Stroke::new(1.0, Color32::from_white_alpha(120)),
                    egui::StrokeKind::Inside,
                );
                // While playing, the field itself draws the letters
                // (play_input); in the editor the hint shows while empty.
                if edit.is_some() && p.text.is_empty() && !p.hint.is_empty() {
                    painter.text(
                        egui::pos2(r.left() + 8.0, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        &p.hint,
                        game_font(&painter, (p.font as f32).max(1.0)),
                        Color32::from_white_alpha(110),
                    );
                }
            }
            Kind::Slot => {
                let item = p.item.clone().unwrap_or_default();
                if !p.frame
                    && let Some(bg) = p.background.filter(|_| !p.follow)
                {
                    painter.rect_filled(r, 0.0, col(bg));
                } else if let Some(bg) = p.background.filter(|_| !p.follow) {
                    // Sunk into the panel: dark top left, light bottom right.
                    painter.rect_filled(r, 0.0, col(bg));
                    let w = (r.height() * 0.045).max(1.0);
                    let (dark, light) = (Color32::from_black_alpha(130), Color32::from_white_alpha(90));
                    let bar = |a: egui::Pos2, b: egui::Pos2, c| painter.rect_filled(egui::Rect::from_min_max(a, b), 0.0, c);
                    bar(r.min, egui::pos2(r.max.x, r.min.y + w), dark);
                    bar(r.min, egui::pos2(r.min.x + w, r.max.y), dark);
                    bar(egui::pos2(r.min.x, r.max.y - w), r.max, light);
                    bar(egui::pos2(r.max.x - w, r.min.y), r.max, light);
                }
                draw_item(&painter, r, p, &item, icons);
                if p.click && !p.follow && hover.is_some_and(|h| r.contains(h)) {
                    painter.rect_filled(r, 0.0, Color32::from_white_alpha(70));
                }
                if item.on {
                    let w = (r.height() * 0.07).max(2.0);
                    painter.rect_stroke(r, 2.0, Stroke::new(w, Color32::WHITE), egui::StrokeKind::Middle);
                }
            }
            Kind::Text => {
                if let Some(bg) = p.background {
                    painter.rect_filled(r, round(0.1), col(bg));
                }
            }
            Kind::Icon => {
                if let Some(bg) = p.background {
                    painter.rect_filled(r, round(0.1), col(bg));
                }
                if let Some(Some(t)) = icons.textures.get(&p.text) {
                    let side = r.width().min(r.height());
                    let sq = egui::Rect::from_center_size(r.center(), egui::vec2(side, side));
                    painter.image(
                        t.id(),
                        sq,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
        }
        let empty_slot = p.item.as_ref().is_some_and(|i| i.icon.is_empty());
        // An icon shows its name only while the screen is being edited.
        let words = match p.kind {
            Kind::Panel => false,
            Kind::Slot => empty_slot,
            Kind::Icon | Kind::Input => edit.is_some(),
            _ => true,
        };
        if !p.text.is_empty() && words {
            let font = game_font(&painter, (p.font as f32).max(1.0));
            let shadow = (p.font as f32 * 0.06).max(1.0);
            // Lines break at "\n" (also written as the two characters \ n)
            // and wrap to the element's width.
            let text = p.text.replace("\\n", "\n");
            let width = (r.width() - 4.0).max(8.0);
            let (align, x) = match p.align {
                voxel_ui::Align::Left => (egui::Align::Min, r.left() + 2.0),
                voxel_ui::Align::Center => (egui::Align::Center, r.center().x),
                voxel_ui::Align::Right => (egui::Align::Max, r.right() - 2.0),
            };
            let lay = |c: Color32| {
                let mut job = egui::text::LayoutJob::simple(text.clone(), font.clone(), c, width);
                job.halign = align;
                painter.layout_job(job)
            };
            let g = lay(text_col);
            let at = egui::pos2(x, r.center().y - g.size().y * 0.5);
            painter.galley(at + egui::vec2(shadow, shadow), lay(Color32::from_black_alpha(170)), Color32::BLACK);
            painter.galley(at, g, text_col);
        }
    }
    // What the mouse is over, unless the player carries something.
    let carrying = placed
        .iter()
        .any(|p| p.follow && p.item.as_ref().is_some_and(|i| !i.icon.is_empty()));
    if let Some(h) = hover
        && !carrying
        && let Some(p) = placed.iter().rev().find(|p| p.click && screen_rect(rect, p).contains(h))
        && let Some(item) = &p.item
        && !item.tip.is_empty()
    {
        draw_tip(&painter, h, &item.tip, rect.height() / voxel_ui::DESIGN_HEIGHT as f32);
    }
    if let Some(selected) = edit {
        for p in &placed {
            let r = screen_rect(rect, p);
            let (w, c) = if Some(p.index) == selected {
                (2.0, Color32::from_rgb(255, 210, 60))
            } else {
                (1.0, Color32::from_white_alpha(70))
            };
            painter.rect_stroke(r, 0.0, Stroke::new(w, c), egui::StrokeKind::Outside);
        }
    }
}

/// The preview in the editor: draw the open screen, pick and drag its
/// elements. Returns true when the mouse is busy with the screen (tools
/// should leave this click alone).
pub fn viewport(ui: &egui::Ui, rect: egui::Rect, resp: &egui::Response, c: &mut ScreensUi) -> bool {
    if !c.preview || c.open.is_none() {
        c.drag = None;
        return false;
    }
    let Some(layout) = c.layout().cloned() else {
        return false;
    };
    let (w, h) = (rect.width() as f64, rect.height() as f64);
    let values = layout.preview.clone();
    let (pressed, down, pos) = ui
        .ctx()
        .input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.interact_pos()));
    // A quick click can press and let go within one frame: the element
    // it picked must still take that click, or the tool behind the
    // screen (the brush) would get it as well.
    let mut busy = c.drag.is_some();
    if pressed
        && resp.hovered()
        && let Some(pos) = pos
    {
        let (x, y) = ((pos.x - rect.min.x) as f64, (pos.y - rect.min.y) as f64);
        let hit = layout
            .place(w, h, &values)
            .into_iter()
            .rev()
            .find(|p| x >= p.rect[0] && y >= p.rect[1] && x < p.rect[0] + p.rect[2] && y < p.rect[1] + p.rect[3]);
        match hit {
            Some(p) => {
                c.selected = Some(p.index);
                c.drag = Some((p.index, pos - screen_rect(rect, &p).min));
                busy = true;
            }
            None => c.selected = None,
        }
    }
    if let Some((i, grab)) = c.drag {
        if down {
            if let (Some(pos), Some(e)) = (pos, layout.elements.get(i)) {
                let tl = pos - grab - rect.min;
                let o = e.offset_for(tl.x as f64, tl.y as f64, w, h).map(f64::round);
                if o != e.offset {
                    c.change(|l| l.elements[i].offset = o);
                }
            }
        } else {
            c.drag = None;
        }
    }
    let layout = c.layout().cloned().unwrap_or(layout);
    draw(ui, rect, &layout, &values, Some(c.selected), None, &Icons::default());
    busy || c.drag.is_some()
}

/// What players type into the inputs of the game screen.
#[derive(Clone, Debug, Default)]
pub struct Typing {
    /// Input id -> (the starting text it was given, what it holds now,
    /// what was last sent).
    fields: std::collections::HashMap<String, (String, String, String)>,
}

/// Draw the inputs of the game screen as fields players type into.
/// Returns (id, text) of the fields finished this frame: Enter pressed,
/// or the field left after a change.
pub fn play_inputs(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    layout: &Layout,
    values: &BTreeMap<String, serde_json::Value>,
    typing: &mut Typing,
) -> Vec<(String, String)> {
    let mut placed = layout.place(rect.width() as f64, rect.height() as f64, values);
    placed.retain(|p| p.kind == Kind::Input);
    type_in(ui, rect, placed, typing, None)
}

/// The same for inputs already placed (points from the corner of `rect`).
/// With `glass`, that screen draws the letters and the caret itself.
pub fn type_in(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    placed: Vec<Placed>,
    typing: &mut Typing,
    mut glass: Option<&mut voxel_ui::glass::lang::Stage>,
) -> Vec<(String, String)> {
    typing.fields.retain(|id, _| placed.iter().any(|p| &p.id == id));
    let mut done = Vec::new();
    for p in &placed {
        let r = screen_rect(rect, p).shrink2(egui::vec2(6.0, 2.0));
        let field = typing
            .fields
            .entry(p.id.clone())
            .or_insert_with(|| (p.text.clone(), p.text.clone(), p.text.clone()));
        // A script gave it a new starting text.
        if field.0 != p.text {
            *field = (p.text.clone(), p.text.clone(), p.text.clone());
        }
        let font = game_font(ui.painter(), (p.font as f32).max(1.0));
        let align = match p.align {
            voxel_ui::Align::Left => egui::Align2::LEFT_CENTER,
            voxel_ui::Align::Center => egui::Align2::CENTER_CENTER,
            voxel_ui::Align::Right => egui::Align2::RIGHT_CENTER,
        };
        let hidden = glass.is_some();
        if hidden {
            let v = ui.visuals_mut();
            v.text_cursor.stroke = Stroke::NONE;
            v.selection.bg_fill = Color32::TRANSPARENT;
            v.selection.stroke = Stroke::NONE;
        }
        let id = ui.make_persistent_id(("game_input", &p.id));
        let resp = ui.put(
            r,
            egui::TextEdit::singleline(&mut field.1)
                .id(id)
                .font(font)
                .text_color(if hidden { Color32::TRANSPARENT } else { col(p.color) })
                .hint_text(egui::RichText::new(if hidden { "" } else { &p.hint }).color(Color32::from_white_alpha(110)))
                .char_limit(p.letters.max(1))
                .align(align)
                .frame(egui::Frame::NONE)
                .desired_width(r.width()),
        );
        if let Some(g) = &mut glass {
            let caret = resp.has_focus().then(|| {
                let at = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range());
                at.map_or(usize::MAX, |c| c.primary.index.0)
            });
            g.typed.insert(p.id.clone(), (field.1.clone(), caret));
        }
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if enter || (resp.lost_focus() && field.1 != field.2) {
            done.push((p.id.clone(), field.1.clone()));
            field.2 = field.1.clone();
        }
    }
    done
}

/// The font family game screens draw with: the game's own fonts
/// (`assets/fonts`), then the engine's (Ubuntu Light, icons, symbols).
pub const GAME_FONTS: &str = "game";

/// Install the fonts: the engine's symbols after egui's own for the
/// editor, and the [`GAME_FONTS`] family for game screens with the
/// project's fonts first.
pub fn install_fonts(ctx: &egui::Context, own: Vec<Vec<u8>>) {
    let mut defs = egui::FontDefinitions::default();
    defs.font_data.insert(
        "cubiq-symbols".into(),
        std::sync::Arc::new(egui::FontData::from_static(voxel_ui::fonts::SYMBOLS)),
    );
    for fam in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        defs.families.entry(fam).or_default().push("cubiq-symbols".into());
    }
    let mut game: Vec<String> = Vec::new();
    for (i, b) in own.into_iter().enumerate() {
        let name = format!("game-font-{i}");
        defs.font_data
            .insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(b)));
        game.push(name);
    }
    game.extend(defs.families.get(&egui::FontFamily::Proportional).cloned().unwrap_or_default());
    defs.families.insert(egui::FontFamily::Name(GAME_FONTS.into()), game);
    ctx.set_fonts(defs);
}

/// A game screen's font of `size` points (egui's own where the game
/// family is not installed, as in tests).
fn game_font(painter: &egui::Painter, size: f32) -> egui::FontId {
    let fam = egui::FontFamily::Name(GAME_FONTS.into());
    let has = painter.ctx().fonts(|f| f.families().contains(&fam));
    egui::FontId::new(size, if has { fam } else { egui::FontFamily::Proportional })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One egui frame with these pointer events over a 1000 x 600 viewport
    /// showing the screen; returns what `viewport` said (true: the click
    /// was the screen's).
    fn frame(ctx: &egui::Context, c: &mut ScreensUi, events: Vec<egui::Event>) -> bool {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
        let raw = egui::RawInput {
            screen_rect: Some(rect),
            events,
            ..Default::default()
        };
        let mut busy = false;
        let mut out = ctx.run_ui(raw, |ui| {
            let resp = ui.interact(rect, ui.scope_id().with("viewport"), egui::Sense::click_and_drag());
            busy = viewport(ui, rect, &resp, c);
        });
        // No GPU here to take the font texture.
        out.textures_delta.clear();
        busy
    }

    fn button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    #[test]
    fn a_click_on_an_element_is_not_passed_to_the_tool_behind() {
        let layout = voxel_ui::example();
        let mut c = ScreensUi::default();
        c.opened("hud".into(), &layout);
        c.preview = true;
        // The middle of the first element, where the preview draws it.
        let p = layout.place(1000.0, 600.0, &layout.preview).remove(0);
        let at = egui::pos2((p.rect[0] + p.rect[2] / 2.0) as f32, (p.rect[1] + p.rect[3] / 2.0) as f32);
        let ctx = egui::Context::default();
        assert!(!frame(&ctx, &mut c, vec![egui::Event::PointerMoved(at)]));
        // Pressed and let go within one frame (a quick click, a slow frame).
        assert!(frame(&ctx, &mut c, vec![button(at, true), button(at, false)]));
        assert_eq!(c.selected, Some(p.index));
        assert!(!frame(&ctx, &mut c, vec![]), "the drag ended with the click");
        // Pressed in one frame, let go in a later one: busy for both.
        assert!(frame(&ctx, &mut c, vec![button(at, true)]));
        assert!(frame(&ctx, &mut c, vec![button(at, false)]));
        // A click beside every element goes to the tool, and unpicks.
        let empty = egui::pos2(500.0, 300.0);
        assert!(!frame(&ctx, &mut c, vec![egui::Event::PointerMoved(empty)]));
        assert!(!frame(&ctx, &mut c, vec![button(empty, true), button(empty, false)]));
        assert_eq!(c.selected, None);
    }
}
