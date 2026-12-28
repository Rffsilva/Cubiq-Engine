//! The editor's panels and the viewport (the central area, where the
//! world shows through).

use glam::{DVec3, Vec3};
use voxel_api::materials::MaterialInfo;
use voxel_api::query::{Sampler, raycast_past};
use voxel_core::coords::voxel_size;
use voxel_egui::egui::{self, Color32, Key, Stroke};

use super::tools::{BrushMode, SelectionOp, StampState, Tool, brush_center};
use super::view::{ViewCam, box_edges, sphere_rings};
use super::{Action, EditorState};
use crate::camera::MoveInput;
use crate::engine::Engine;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftTab {
    Build,
    Library,
    Worlds,
    Look,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BottomTab {
    Profiler,
    History,
    Scripts,
    Animation,
    Graphs,
    Effects,
    Paths,
    Splines,
    Cutscenes,
    Screens,
    Dialogue,
    Pins,
    Log,
}

/// Furthest the mouse reaches into the world, metres.
const PICK_RANGE: f64 = 600.0;

fn srgb(c: f32) -> u8 {
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A material's swatch colour: built-in and project materials.
fn material_color(mats: &[MaterialInfo], id: u16) -> Color32 {
    if let Some(c) = mats
        .iter()
        .find(|m| m.id == id)
        .and_then(|m| u32::from_str_radix(m.color.trim_start_matches('#'), 16).ok())
    {
        return Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
    }
    match voxel_core::materials::table().get(id as usize) {
        Some(m) => Color32::from_rgb(srgb(m.albedo[0]), srgb(m.albedo[1]), srgb(m.albedo[2])),
        None => Color32::GRAY,
    }
}

pub fn draw(ui: &mut egui::Ui, eng: &mut Engine, st: &mut EditorState, sampler: &mut Sampler, size: (u32, u32), dt: f64) {
    if st.player.is_some() {
        // Player mode: the game fills the window, nothing of the editor.
        egui::CentralPanel::no_frame().show(ui, |ui| viewport(ui, eng, st, sampler, size, dt));
        return;
    }
    shortcuts(ui.ctx(), eng, st);
    menu_bar(ui, eng, st);
    if st.show_left {
        egui::Panel::left("tools").resizable(true).default_size(260.0).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.left_tab, LeftTab::Build, "Build");
                ui.selectable_value(&mut st.left_tab, LeftTab::Library, "Library");
                ui.selectable_value(&mut st.left_tab, LeftTab::Worlds, "Worlds");
                ui.selectable_value(&mut st.left_tab, LeftTab::Look, "Look");
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| match st.left_tab {
                LeftTab::Build => tools_panel(ui, st),
                LeftTab::Library => super::library::ui(ui, st),
                LeftTab::Worlds => super::worlds::ui(ui, st),
                LeftTab::Look => super::look::ui(ui, st),
            });
        });
    }
    if st.show_right {
        egui::Panel::right("inspector")
            .resizable(true)
            .default_size(280.0)
            .show(ui, |ui| egui::ScrollArea::vertical().show(ui, |ui| inspector(ui, eng, st)));
    }
    if st.show_bottom {
        egui::Panel::bottom("bottom")
            .resizable(true)
            .default_size(230.0)
            .show(ui, |ui| bottom_panel(ui, eng, st));
    }
    egui::CentralPanel::no_frame().show(ui, |ui| viewport(ui, eng, st, sampler, size, dt));
}

fn shortcuts(ctx: &egui::Context, eng: &mut Engine, st: &mut EditorState) {
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    ctx.input(|i| {
        let cmd = i.modifiers.command;
        if cmd && i.key_pressed(Key::Z) {
            st.actions.push(if i.modifiers.shift { Action::Redo } else { Action::Undo });
        }
        if cmd && i.key_pressed(Key::Y) {
            st.actions.push(Action::Redo);
        }
        if cmd {
            return;
        }
        if i.key_pressed(Key::B) {
            st.tools.tool = Tool::Brush;
        }
        if i.key_pressed(Key::V) {
            st.tools.tool = Tool::Select;
        }
        if i.key_pressed(Key::G) {
            st.tools.tool = Tool::Sculpt;
        }
        if i.key_pressed(Key::T) {
            st.tools.tool = Tool::Stamp;
        }
        if i.key_pressed(Key::N) {
            st.tools.tool = Tool::Entity;
        }
        if i.key_pressed(Key::P) {
            st.tools.tool = Tool::Pin;
        }
        if i.key_pressed(Key::R) && st.tools.tool == Tool::Stamp {
            st.tools.stamp.turn();
        }
        if i.key_pressed(Key::Escape) {
            st.tools.selection = None;
            st.tools.corner = None;
        }
        let t = &mut st.tools;
        let r = if t.tool == Tool::Sculpt {
            &mut t.sculpt_radius
        } else {
            &mut t.brush_radius
        };
        if i.key_pressed(Key::OpenBracket) {
            *r = (*r / 1.25).max(0.25);
        }
        if i.key_pressed(Key::CloseBracket) {
            *r = (*r * 1.25).min(16.0);
        }
        if (i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace))
            && let Some((op, label)) = st.tools.selection_op(SelectionOp::Carve)
        {
            st.actions.push(Action::Edit(vec![op], label));
        }
        // Playing: number keys belong to the game.
        for (k, speed) in [(Key::Num1, 6.0), (Key::Num2, 20.0), (Key::Num3, 60.0), (Key::Num4, 250.0)] {
            if st.play.is_none() && i.key_pressed(k) {
                eng.camera.speed = speed;
            }
        }
        if i.key_pressed(Key::F1) {
            let all = st.show_left && st.show_right && st.show_bottom;
            st.show_left = !all;
            st.show_right = !all;
            st.show_bottom = !all;
        }
    });
}

fn menu_bar(ui: &mut egui::Ui, eng: &mut Engine, st: &mut EditorState) {
    egui::Panel::top("menu").show(ui, |ui| {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("Edit", |ui| {
                if ui.button("Undo   (Cmd/Ctrl+Z)").clicked() {
                    st.actions.push(Action::Undo);
                }
                if ui.button("Redo   (Cmd/Ctrl+Shift+Z)").clicked() {
                    st.actions.push(Action::Redo);
                }
                ui.separator();
                if ui.button("Clear selection   (Esc)").clicked() {
                    st.tools.selection = None;
                }
            });
            ui.menu_button("View", |ui| {
                ui.checkbox(&mut st.show_left, "Tools panel");
                ui.checkbox(&mut st.show_right, "Inspector");
                ui.checkbox(&mut st.show_bottom, "Profiler, history and log");
                ui.separator();
                ui.checkbox(&mut st.sound_muted, "Mute sound");
                ui.add(egui::Slider::new(&mut st.sound_volume, 0.0..=1.0).text("sound volume"));
                ui.separator();
                for (i, name) in crate::engine::DEBUG_VIEWS.iter().enumerate() {
                    ui.radio_value(&mut eng.debug_view, i as u32, *name);
                }
            });
            ui.menu_button("Camera", |ui| {
                if ui.button("Go to spawn point").clicked() {
                    st.actions
                        .push(Action::Teleport(DVec3::from_array(st.world.spawn_point) + DVec3::Y * 4.0));
                }
                for (label, s) in [
                    ("Walk 6 m/s (1)", 6.0),
                    ("Ride 20 m/s (2)", 20.0),
                    ("Fly 60 m/s (3)", 60.0),
                    ("Fast 250 m/s (4)", 250.0),
                ] {
                    ui.radio_value(&mut eng.camera.speed, s, label);
                }
            });
            ui.separator();
            play_menu(ui, st);
            ui.separator();
            ui.label(format!("{} / {}", st.project.name, st.world.name));
            if !st.project.writable {
                ui.colored_label(Color32::from_rgb(255, 150, 80), "read-only");
            }
            if let Some(sh) = &st.share_status {
                ui.separator();
                ui.colored_label(Color32::from_rgb(120, 200, 255), sh);
            }
            if let Some(url) = &st.mcp_url {
                ui.separator();
                ui.label("MCP").on_hover_text(format!("AI agents connect at {url}"));
                ui.monospace(url);
            }
        });
    });
}

/// How long player mode shows the controls hint once the game is ready.
const HINT_SECS: f64 = 10.0;

/// Crosshair, script HUD text, chat and network numbers while playing.
/// In player mode (`player` with the seconds since start) the network
/// numbers give way to a short controls hint and the pause notice.
/// The controls line shown when a game starts: only what this game does
/// (digging and building only where the game allows them).
fn controls_hint(digging: bool, look: &str, esc: &str) -> String {
    let click = if digging {
        "click or F attack/use (and dig), Shift+click build"
    } else {
        "click or F attack/use"
    };
    format!("WASD walk, Shift run, Space jump, C dive, {look}, {click}, right click second action, E interact, I items and quests, {esc}")
}

/// The same for a controller, with the names on its buttons.
fn pad_hint(p: &super::play::PlayUi) -> String {
    let (keys, pad) = (&p.first_person.keys, &p.first_person.pad);
    let mut parts = Vec::new();
    for (control, does) in [
        ("forward", "walk"),
        ("run", "run"),
        ("jump", "jump"),
        ("dive", "swim down"),
        ("primary", if p.digging { "attack/use (and dig)" } else { "attack/use" }),
        ("secondary", if p.digging { "second action (and build)" } else { "second action" }),
        ("interact", "interact"),
        ("inventory", "items and quests"),
        ("menu", "pause"),
    ] {
        let name = voxel_net::pad::prompt(control, p.device, keys, pad);
        if !name.is_empty() {
            parts.push(format!("{name}: {does}"));
        }
    }
    parts.join(", ")
}

fn play_hud(ui: &egui::Ui, rect: egui::Rect, p: &super::play::PlayUi, player: Option<(&super::PlayerUi, f64)>) {
    let painter = ui.painter_at(rect);
    let c = rect.center();
    let white = Color32::from_rgba_unmultiplied(255, 255, 255, 220);
    // No crosshair while the mouse points at a menu.
    if player.is_none_or(|(pl, _)| !pl.pointer) {
        painter.line_segment([c - egui::vec2(8.0, 0.0), c + egui::vec2(8.0, 0.0)], Stroke::new(1.5, white));
        painter.line_segment([c - egui::vec2(0.0, 8.0), c + egui::vec2(0.0, 8.0)], Stroke::new(1.5, white));
    }
    let shadowed = |pos: egui::Pos2, align: egui::Align2, text: &str, size: f32, col: Color32| {
        let font = egui::FontId::proportional(size);
        painter.text(
            pos + egui::vec2(1.0, 1.0),
            align,
            text,
            font.clone(),
            Color32::from_black_alpha(200),
        );
        painter.text(pos, align, text, font, col);
    };
    let top = rect.left_top() + egui::vec2(10.0, 8.0);
    // A game with its own screen (HUD) keeps the top of the view: the
    // help line and network numbers would sit on top of its texts.
    let own_screen = p.screen.is_some();
    if let Some((pl, now)) = player {
        if !p.ready {
            shadowed(top, egui::Align2::LEFT_TOP, "Loading...", 15.0, white);
        } else if pl.ready_at.is_some_and(|t| now - t < HINT_SECS)
            && !pl.paused
            && !p.menu
            && !p.first_person.own_inventory
            && p.first_person.keys.is_default()
        {
            // (A game with its own inventory key or keys explains them.)
            let hint = if p.device.is_pad() {
                pad_hint(p)
            } else {
                controls_hint(p.digging, "mouse look", "Esc pause")
            };
            if own_screen {
                // Above the bottom of the view, clear of a top HUD and of
                // a bottom-left health bar.
                shadowed(
                    rect.center_bottom() + egui::vec2(0.0, -12.0 - rect.height() * 0.12),
                    egui::Align2::CENTER_BOTTOM,
                    &hint,
                    14.0,
                    white,
                );
            } else {
                shadowed(top, egui::Align2::LEFT_TOP, &hint, 15.0, white);
            }
        }
    }
    let title = if player.is_some() {
        String::new()
    } else if p.ready {
        format!("{}   {}", p.title, controls_hint(p.digging, "right drag look", "Esc stop"))
    } else {
        format!("{}   joining...", p.title)
    };
    if !own_screen || !p.ready {
        shadowed(top, egui::Align2::LEFT_TOP, &title, 13.0, white);
        // Network and server numbers are for the editor's play mode.
        let stats = if player.is_some() { "" } else { p.stats.as_str() };
        for (i, line) in stats.lines().enumerate() {
            shadowed(
                top + egui::vec2(0.0, 18.0 + 15.0 * i as f32),
                egui::Align2::LEFT_TOP,
                line,
                11.0,
                Color32::from_rgb(150, 220, 255),
            );
        }
    }
    // The items line; games with their own screen show items on the
    // inventory screen (I) instead.
    if !p.items.is_empty() && !own_screen {
        let items: Vec<String> = p.items.iter().take(12).map(|(k, n)| format!("{k} {n}")).collect();
        shadowed(
            rect.right_top() + egui::vec2(-10.0, 8.0),
            egui::Align2::RIGHT_TOP,
            &format!("Items: {}", items.join(", ")),
            13.0,
            white,
        );
    }
    if let Some(h) = &p.hud {
        shadowed(
            rect.center_top() + egui::vec2(0.0, 60.0),
            egui::Align2::CENTER_TOP,
            h,
            22.0,
            Color32::from_rgb(255, 230, 120),
        );
    }
    // Long jobs the game is doing (`game.busy`, `game.job`): a bar each,
    // bottom centre, so the game does not look frozen.
    for (i, b) in p.busy.iter().enumerate() {
        let w = 260.0;
        let at = rect.center_bottom() + egui::vec2(-w / 2.0, -90.0 - 34.0 * i as f32);
        shadowed(at, egui::Align2::LEFT_BOTTOM, &b.describe(), 14.0, white);
        let bar = egui::Rect::from_min_size(at + egui::vec2(0.0, 4.0), egui::vec2(w, 8.0));
        painter.rect_filled(bar, 3.0, Color32::from_black_alpha(140));
        let fill = match b.done {
            Some(d) => d.clamp(0.0, 1.0),
            // Not known: a block that runs along the bar.
            None => -1.0,
        };
        if fill >= 0.0 {
            let done = egui::Rect::from_min_size(bar.min, egui::vec2(w * fill, 8.0));
            painter.rect_filled(done, 3.0, Color32::from_rgb(120, 200, 255));
        } else {
            let t = ui.input(|i| i.time) as f32;
            let x = (t * 0.6).fract() * (w - 50.0);
            let run = egui::Rect::from_min_size(bar.min + egui::vec2(x, 0.0), egui::vec2(50.0, 8.0));
            painter.rect_filled(run, 3.0, Color32::from_rgb(120, 200, 255));
            ui.ctx().request_repaint();
        }
    }
    let n = p.messages.len();
    // Above a bottom-left health bar of the game's screen.
    let messages_up = if own_screen { 10.0 + rect.height() * 0.1 } else { 10.0 };
    for (i, m) in p.messages.iter().enumerate() {
        shadowed(
            rect.left_bottom() + egui::vec2(10.0, -messages_up - 16.0 * (n - 1 - i) as f32),
            egui::Align2::LEFT_BOTTOM,
            m,
            13.0,
            white,
        );
    }
    if let Some((pl, _)) = player
        && pl.paused
    {
        painter.rect_filled(rect, 0.0, Color32::from_black_alpha(110));
        let name = |c: &str| voxel_net::pad::prompt(c, p.device, &p.first_person.keys, &p.first_person.pad);
        let text = if p.device.is_pad() {
            format!("Paused: {} to go on, {} to quit", name("menu_select"), name("menu_quit"))
        } else {
            "Paused: click to resume, Esc again to quit".into()
        };
        shadowed(rect.center(), egui::Align2::CENTER_CENTER, &text, 26.0, white);
    }
}

fn play_menu(ui: &mut egui::Ui, st: &mut EditorState) {
    use super::play::Start;
    if st.play.is_some() {
        if ui
            .button(egui::RichText::new("Stop playing (Esc)").color(Color32::from_rgb(255, 150, 80)))
            .clicked()
        {
            st.actions.push(Action::PlayStop);
        }
        return;
    }
    // Typing an address must not close the menu.
    let config = egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    egui::containers::menu::MenuButton::new("Play").config(config).ui(ui, |ui| {
        if ui
            .button("Play here (single player)")
            .on_hover_text("Walk the open world as a player. Changes made while playing are thrown away when you stop.")
            .clicked()
        {
            st.actions.push(Action::PlayStart(Start::Single));
            ui.close();
        }
        ui.separator();
        let f = &mut st.play_form;
        ui.horizontal(|ui| {
            ui.label("Port");
            ui.add(egui::DragValue::new(&mut f.port).range(1024..=65535));
            if ui
                .button("Host a game")
                .on_hover_text("Others on your network join with your address, this port and the key shown")
                .clicked()
            {
                st.actions.push(Action::PlayStart(Start::Host { port: f.port }));
                ui.close();
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Address");
            ui.add(egui::TextEdit::singleline(&mut f.addr).desired_width(150.0));
        });
        ui.horizontal(|ui| {
            ui.label("Key");
            ui.add(egui::TextEdit::singleline(&mut f.key).desired_width(110.0));
            if ui.button("Join a game").clicked() {
                st.actions.push(Action::PlayStart(Start::Join {
                    addr: f.addr.trim().to_string(),
                    key: f.key.trim().to_string(),
                }));
                ui.close();
            }
        });
    });
}

fn material_picker(ui: &mut egui::Ui, list: &[MaterialInfo], id_salt: &str, value: &mut u16) {
    let name = list
        .iter()
        .find(|m| m.id == *value)
        .map(|m| m.name.clone())
        .unwrap_or_else(|| value.to_string());
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        ui.painter().rect_filled(r, 2.0, material_color(list, *value));
        egui::ComboBox::from_id_salt(id_salt).selected_text(name).show_ui(ui, |ui| {
            for m in list {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, material_color(list, m.id));
                    ui.selectable_value(value, m.id, &m.name).on_hover_text(&m.description);
                });
            }
        });
    });
}

/// The pattern brush's settings: the tool material mixed with a second.
fn texture_options(ui: &mut egui::Ui, materials: &[MaterialInfo], t: &mut super::tools::TextureState) {
    use voxel_api::bake::Pattern as P;
    ui.label("Pattern: the tool material mixed with");
    material_picker(ui, materials, "texture_second", &mut t.second);
    ui.horizontal_wrapped(|ui| {
        for (p, name, tip) in [
            (P::Patches, "Patches", "soft patches, like moss on stone"),
            (P::Random, "Speckle", "each voxel picks at random, like gravel"),
            (P::Layers, "Layers", "horizontal bands, like rock strata"),
            (P::Height, "Height", "first at the bottom, second at the top"),
            (P::Slope, "Slope", "first on flat ground, second on steep sides"),
        ] {
            ui.selectable_value(&mut t.pattern, p, name).on_hover_text(tip);
        }
    });
    ui.add(egui::Slider::new(&mut t.share, 0.0..=1.0).text("share of second"));
    ui.add(egui::Slider::new(&mut t.scale, 0.1..=16.0).logarithmic(true).text("size m"));
    ui.add(egui::Slider::new(&mut t.depth, 0.0..=4.0).text("skin m (0 = solid)"));
    ui.horizontal(|ui| {
        ui.label("seed");
        ui.add(egui::DragValue::new(&mut t.seed));
    });
}

fn tools_panel(ui: &mut egui::Ui, st: &mut EditorState) {
    super::workshop::panel(ui, st);
    let mut action = None;
    let t = &mut st.tools;
    ui.heading("Tools");
    ui.horizontal(|ui| {
        ui.selectable_value(&mut t.tool, Tool::Brush, "Brush (B)");
        ui.selectable_value(&mut t.tool, Tool::Select, "Select (V)");
        ui.selectable_value(&mut t.tool, Tool::Sculpt, "Sculpt (G)");
        ui.selectable_value(&mut t.tool, Tool::Stamp, "Stamp (T)");
        ui.selectable_value(&mut t.tool, Tool::Entity, "Entity (N)");
        ui.selectable_value(&mut t.tool, Tool::Pin, "Pin (P)")
            .on_hover_text("Point at something and tell your AI agent what to change");
    });
    ui.separator();
    ui.label("Material");
    material_picker(ui, &st.materials, "material", &mut t.material);
    ui.add_space(4.0);
    // Palette of swatches for quick picking.
    ui.horizontal_wrapped(|ui| {
        for m in &st.materials {
            let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
            ui.painter().rect_filled(r, 3.0, material_color(&st.materials, m.id));
            if t.material == m.id {
                ui.painter()
                    .rect_stroke(r, 3.0, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Outside);
            }
            if resp.on_hover_text(&m.name).clicked() {
                t.material = m.id;
            }
        }
    });
    ui.separator();
    match t.tool {
        Tool::Brush => {
            ui.label("Brush");
            ui.horizontal(|ui| {
                for m in BrushMode::ALL {
                    ui.selectable_value(&mut t.brush_mode, m, m.label());
                }
            });
            if t.brush_mode == BrushMode::Water {
                ui.add(egui::Slider::new(&mut t.water_depth, 0.25..=8.0).text("depth m"))
                    .on_hover_text("How far above the point you click the water rises");
                ui.weak("Click the lowest point of a hollow (or a water surface, to raise it): water floods it up to that depth and stops at the banks. If it would run out over a low bank, within 16 m of the click, nothing is filled and the message says where: raise the bank or use less depth. Water is opaque and does not flow; characters swim in it.");
            } else {
                ui.add(
                    egui::Slider::new(&mut t.brush_radius, 0.1..=16.0)
                        .logarithmic(true)
                        .text("radius m  [ ]"),
                );
            }
            if t.brush_mode == BrushMode::Texture {
                texture_options(ui, &st.materials, &mut t.texture);
            }
            ui.weak("Left click: apply. Each click is one undo step.");
        }
        Tool::Sculpt => {
            use voxel_api::sculpt::SculptBrush as B;
            ui.label("Sculpt");
            ui.horizontal_wrapped(|ui| {
                for (b, name, tip) in [
                    (B::Raise, "Raise", "push the ground up"),
                    (B::Lower, "Lower", "push the ground down"),
                    (B::Flatten, "Flatten", "level to the height where the stroke starts"),
                    (B::Smooth, "Smooth", "even out bumps and steps"),
                    (B::Erode, "Erode", "wear down steep slopes"),
                ] {
                    ui.selectable_value(&mut t.sculpt_brush, b, name).on_hover_text(tip);
                }
            });
            ui.add(
                egui::Slider::new(&mut t.sculpt_radius, 0.25..=voxel_api::sculpt::MAX_SCULPT_RADIUS)
                    .logarithmic(true)
                    .text("radius m  [ ]"),
            );
            ui.add(egui::Slider::new(&mut t.sculpt_strength, 0.0..=1.0).text("strength"));
            ui.weak("Drag across the ground. One stroke is one undo step.");
        }
        Tool::Entity | Tool::Pin => {}
        Tool::Stamp => {
            ui.label("Stamp a prefab");
            match &t.stamp.prefab {
                Some((name, s)) => {
                    ui.monospace(format!("{name}  {:.2} x {:.2} x {:.2} m", s[0], s[1], s[2]));
                }
                None => {
                    ui.weak("Pick a prefab in the Library tab.");
                }
            }
            super::library::stamp_options(ui, &mut t.stamp);
            ui.weak("Left click: place on the surface. R turns 90 degrees.");
        }
        Tool::Select => {
            ui.label("Select box");
            ui.weak("Click two corners. Esc clears. Delete carves the box.");
            if let Some((lo, hi)) = t.selection {
                let d = hi - lo;
                ui.monospace(format!("{:.2} x {:.2} x {:.2} m", d.x, d.y, d.z));
                ui.horizontal_wrapped(|ui| {
                    for (k, label) in [
                        (SelectionOp::Fill, "Fill"),
                        (SelectionOp::Carve, "Carve"),
                        (SelectionOp::Paint, "Paint"),
                        (SelectionOp::Replace, "Replace"),
                        (SelectionOp::Texture, "Pattern"),
                        (SelectionOp::Scatter, "Scatter"),
                    ] {
                        if ui.button(label).clicked()
                            && let Some((op, l)) = t.selection_op(k)
                        {
                            action = Some(Action::Edit(vec![op], l));
                        }
                    }
                });
                ui.label("Replace this material:");
                material_picker(ui, &st.materials, "replace_from", &mut t.replace_from);
                ui.collapsing("Pattern options", |ui| texture_options(ui, &st.materials, &mut t.texture));
                ui.collapsing("Scatter options", |ui| {
                    match &t.stamp.prefab {
                        Some((name, _)) => ui.label(format!("Prefab: {name}")),
                        None => ui.weak("Pick a prefab in the Library tab first."),
                    };
                    ui.add(
                        egui::Slider::new(&mut t.scatter_density, 0.05..=50.0)
                            .logarithmic(true)
                            .text("per 100 m²"),
                    );
                    ui.weak("Places copies on ground under the box: not too steep, turned at random.");
                });
            }
        }
    }
    if let Some(a) = action {
        st.actions.push(a);
    }
    if st.tools.tool == Tool::Entity {
        super::entities::panel(ui, st);
    }
    if st.tools.tool == Tool::Pin {
        super::pins::panel(ui, st);
    } else if st.tools.tool == Tool::Select {
        super::pins::selection_button(ui, st);
    }
    ui.separator();
    ui.weak("Right drag: look.  WASD, E/Space up, Q/Ctrl down, Shift fast.  1-4: speed.  F1: hide panels.");
}

fn inspector(ui: &mut egui::Ui, eng: &mut Engine, st: &mut EditorState) {
    ui.heading("Inspector");
    egui::CollapsingHeader::new("Under the mouse")
        .default_open(true)
        .show(ui, |ui| match &st.tools.hover {
            Some(h) => {
                ui.monospace(format!("{:.2}, {:.2}, {:.2} m", h.point[0], h.point[1], h.point[2]));
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, material_color(&st.materials, h.material));
                    ui.label(format!("{} ({})", h.material_name, h.material));
                });
                ui.monospace(format!("{:.1} m away", h.distance));
            }
            None => {
                ui.weak("sky, or beyond reach");
            }
        });
    egui::CollapsingHeader::new("Camera").default_open(true).show(ui, |ui| {
        let p = eng.camera.pos.to_metres();
        ui.monospace(format!("{:.1}, {:.1}, {:.1} m", p.x, p.y, p.z));
        ui.monospace(format!(
            "yaw {:.0}°  pitch {:.0}°",
            eng.camera.yaw.to_degrees().rem_euclid(360.0),
            eng.camera.pitch.to_degrees()
        ));
        ui.add(egui::Slider::new(&mut eng.camera.speed, 1.0..=500.0).logarithmic(true).text("m/s"));
        let mut fov = eng.camera.hfov.to_degrees();
        if ui.add(egui::Slider::new(&mut fov, 40.0..=120.0).text("fov °")).changed() {
            eng.camera.hfov = fov.to_radians();
        }
        let mut sun_angle = eng.sun.z.atan2(eng.sun.x).to_degrees();
        if ui.add(egui::Slider::new(&mut sun_angle, -180.0..=180.0).text("sun °")).changed() {
            let a = sun_angle.to_radians();
            let flat = (eng.sun.x * eng.sun.x + eng.sun.z * eng.sun.z).sqrt();
            eng.sun = Vec3::new(a.cos() * flat, eng.sun.y, a.sin() * flat).normalize();
        }
    });
    egui::CollapsingHeader::new("World").default_open(true).show(ui, |ui| {
        let w = &st.world;
        ui.label(format!("{}  (generator {}, seed {})", w.name, w.generator, w.seed));
        ui.label(format!("{} edit ops active, {} journal entries", w.active_ops, w.journal_entries));
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut st.checkpoint_name)
                    .hint_text("checkpoint name")
                    .desired_width(140.0),
            );
            if ui
                .add_enabled(!st.checkpoint_name.trim().is_empty(), egui::Button::new("Save checkpoint"))
                .clicked()
            {
                st.actions.push(Action::Checkpoint(st.checkpoint_name.trim().to_string()));
                st.checkpoint_name.clear();
            }
        });
        if !w.checkpoints.is_empty() {
            ui.label(format!(
                "checkpoints: {}",
                w.checkpoints.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
        ui.weak("Every change is saved to the journal as it happens.");
    });
}

fn bottom_panel(ui: &mut egui::Ui, eng: &mut Engine, st: &mut EditorState) {
    // Wrapped: a row wider than the panel would cut off the last tabs
    // (Log) and make everything below lay itself out too wide.
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Profiler, "Profiler");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::History, "History");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Scripts, "Scripts");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Animation, "Animation");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Graphs, "Graphs");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Effects, "Effects");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Paths, "AI paths");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Splines, "Splines");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Cutscenes, "Cutscenes");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Screens, "Screens");
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Dialogue, "Dialogue");
        let pins_label = st.pins.tab_label();
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Pins, pins_label)
            .on_hover_text("Notes for your AI agent, stuck to places in the world");
        let errors = st.log.iter().filter(|l| l.error).count();
        let log_label = if errors > 0 {
            format!("Log ({errors} errors)")
        } else {
            "Log".into()
        };
        ui.selectable_value(&mut st.bottom_tab, BottomTab::Log, log_label);
    });
    ui.separator();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| match st.bottom_tab {
            BottomTab::Profiler => st.profiler.ui(ui, eng),
            BottomTab::History => history(ui, st),
            BottomTab::Scripts => super::scripts::ui(ui, st),
            BottomTab::Animation => super::animation::ui(ui, st),
            BottomTab::Graphs => super::graphs::ui(ui, st),
            BottomTab::Effects => super::effects::ui(ui, st),
            BottomTab::Paths => super::paths::ui(ui, st),
            BottomTab::Splines => super::splines::ui(ui, st),
            BottomTab::Cutscenes => super::cutscenes::ui(ui, st),
            BottomTab::Screens => super::screens::ui(ui, st),
            BottomTab::Dialogue => super::dialogue::ui(ui, st),
            BottomTab::Pins => super::pins::ui(ui, st),
            BottomTab::Log => {
                for l in st.log.iter().rev() {
                    let text = format!("{:8.1}s  {}", l.at, l.text);
                    if l.error {
                        ui.colored_label(Color32::from_rgb(255, 120, 100), text);
                    } else {
                        ui.monospace(text);
                    }
                }
            }
        });
}

fn history(ui: &mut egui::Ui, st: &mut EditorState) {
    ui.horizontal(|ui| {
        if ui.button("Undo").clicked() {
            st.actions.push(Action::Undo);
        }
        if ui.button("Redo").clicked() {
            st.actions.push(Action::Redo);
        }
        if ui.button("Refresh").clicked() {
            st.actions.push(Action::RefreshHistory);
        }
        ui.weak(format!("Undo and redo apply to your own edits (author \"{}\").", st.author));
    });
    let Some(h) = &st.history else {
        ui.weak("loading");
        return;
    };
    egui::Grid::new("history").striped(true).num_columns(5).show(ui, |ui| {
        ui.strong("#");
        ui.strong("who");
        ui.strong("when (UTC)");
        ui.strong("what");
        ui.strong("ops");
        ui.end_row();
        for it in &h.items {
            let dim = |t: String| {
                if it.active {
                    egui::RichText::new(t)
                } else {
                    egui::RichText::new(t).weak().strikethrough()
                }
            };
            ui.label(dim(it.seq.to_string()));
            ui.label(dim(it.author.clone()));
            ui.label(dim(it.time.clone()));
            ui.label(dim(it.label.clone().unwrap_or_default()));
            ui.label(dim(it.ops.to_string()));
            ui.end_row();
        }
    });
}

/// The arrow of a replay's mouse pointer, over everything.
fn draw_replay_pointer(ctx: &egui::Context, at: egui::Pos2) {
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("replay_pointer")));
    let pts = [
        at,
        at + egui::vec2(0.0, 18.0),
        at + egui::vec2(4.5, 13.5),
        at + egui::vec2(8.0, 20.0),
        at + egui::vec2(10.5, 19.0),
        at + egui::vec2(7.0, 12.5),
        at + egui::vec2(13.0, 12.5),
    ];
    p.add(egui::Shape::convex_polygon(
        pts.to_vec(),
        Color32::WHITE,
        Stroke::new(1.2, Color32::BLACK),
    ));
}

/// What the free mouse pointer did this frame, for games that hear it
/// (`game.set_pointer{events = true}`): presses, releases, and a move or
/// drag.
#[allow(clippy::too_many_arguments)]
fn pointer_events(
    ui: &egui::Ui,
    p: &mut super::play::PlayUi,
    rect: egui::Rect,
    at: egui::Pos2,
    from: [f64; 3],
    dir: [f64; 3],
    over: Option<String>,
    on_screen: bool,
) {
    use voxel_sim::{PointerButton as B, PointerPhase as Ph};
    let screen = [
        ((at.x - rect.min.x) / rect.width().max(1.0)) as f64,
        ((at.y - rect.min.y) / rect.height().max(1.0)) as f64,
    ];
    const BUTTONS: [(egui::PointerButton, B); 3] = [
        (egui::PointerButton::Primary, B::Left),
        (egui::PointerButton::Secondary, B::Right),
        (egui::PointerButton::Middle, B::Middle),
    ];
    let (pressed, released, down, mods) = ui.ctx().input(|i| {
        let f = |g: &dyn Fn(egui::PointerButton) -> bool| BUTTONS.iter().filter(|(e, _)| g(*e)).map(|(_, b)| *b).collect::<Vec<_>>();
        (
            f(&|b| i.pointer.button_pressed(b)),
            f(&|b| i.pointer.button_released(b)),
            f(&|b| i.pointer.button_down(b)),
            i.modifiers,
        )
    });
    let base = voxel_sim::Pointer {
        screen,
        from,
        dir,
        buttons: down.clone(),
        shift: mods.shift,
        ctrl: mods.ctrl || mods.command,
        alt: mods.alt,
        over,
        on_screen,
        ..Default::default()
    };
    for b in pressed {
        p.pointer_start = Some(screen);
        p.pointer_out.push(voxel_sim::Pointer {
            phase: Ph::Press,
            button: Some(b),
            start: Some(screen),
            ..base.clone()
        });
    }
    for b in released {
        p.pointer_out.push(voxel_sim::Pointer {
            phase: Ph::Release,
            button: Some(b),
            start: p.pointer_start,
            ..base.clone()
        });
    }
    if down.is_empty() {
        p.pointer_start = None;
    }
    // Every frame: the view can move under a still pointer too (the
    // client sends only changes, at most once a tick).
    p.pointer_out.push(match down.first() {
        Some(b) => voxel_sim::Pointer {
            phase: Ph::Drag,
            button: Some(*b),
            start: p.pointer_start,
            ..base
        },
        None => voxel_sim::Pointer { phase: Ph::Move, ..base },
    });
}

/// What the world view hears of the mouse. It never takes the keyboard focus:
/// with it (after Tab) every key of a game would count as typing.
const VIEW_SENSE: egui::Sense = egui::Sense::CLICK.union(egui::Sense::DRAG);

/// The world view: camera control, picking, tool clicks and gizmos.
fn viewport(ui: &mut egui::Ui, eng: &mut Engine, st: &mut EditorState, sampler: &mut Sampler, size: (u32, u32), dt: f64) {
    let rect = ui.max_rect();
    st.view_rect = Some(rect);
    if let Some(at) = st.replay_pointer {
        draw_replay_pointer(ui.ctx(), at);
    }
    let resp = ui.interact(rect, ui.scope_id().with("viewport"), VIEW_SENSE);
    let ppp = ui.ctx().pixels_per_point();

    // Camera: right drag looks (relative mouse motion arrives as device
    // events while `looking`), WASD moves when no text field has focus.
    st.tools.looking = match &st.player {
        Some(pl) => pl.grabbed,
        None => resp.dragged_by(egui::PointerButton::Secondary),
    };
    let with_pad = st.play.as_ref().is_some_and(|p| p.device.is_pad());
    ui.ctx().set_cursor_icon(if st.tools.looking || with_pad {
        egui::CursorIcon::None
    } else if st.player.is_some() {
        egui::CursorIcon::Default
    } else {
        egui::CursorIcon::Crosshair
    });
    if let Some(pl) = &mut st.player
        && st.play.is_none()
    {
        // Player mode before the game is up: no editor controls at all.
        if ui.ctx().input(|i| i.key_pressed(Key::Escape)) {
            pl.quit = true;
        }
        let painter = ui.painter_at(rect);
        let at = rect.left_top() + egui::vec2(10.0, 8.0);
        painter.text(
            at,
            egui::Align2::LEFT_TOP,
            "Loading...",
            egui::FontId::proportional(15.0),
            Color32::WHITE,
        );
        return;
    }
    if let Some(p) = &mut st.play {
        let paused = st.player.as_ref().is_some_and(|pl| pl.paused);
        p.read_pad(ui, p.menu || paused || st.together.open, dt);
        let pad = p.pad.clone();
        eng.camera.turn(pad.turn);
        // On the pause screen the menu button goes on, and never quits.
        if paused && let Some(pl) = &mut st.player {
            pl.paused = !["menu_select", "menu_back", "menu"].iter().any(|b| pad.pressed(b));
            pl.quit |= pad.pressed("menu_quit");
            // Nothing under the pause screen hears of it.
            p.pad = Default::default();
        }
        let menu_button = pad.pressed("menu") && !paused;
        // Play: WASD walks relative to where the camera looks.
        let typing = ui.ctx().egui_wants_keyboard_input();
        let keys = p.first_person.keys.clone();
        let (yaw, pitch) = (eng.camera.yaw as f64, eng.camera.pitch as f64);
        let (f, r) = ([yaw.cos(), yaw.sin()], [-yaw.sin(), yaw.cos()]);
        let (mut stop, mut c) = (false, super::play::PlayUi::default().controls);
        let mut own_menu = false;
        ui.ctx().input(|i| {
            let ax = |p: bool, n: bool| (p as i32 - n as i32) as f64;
            let (fw, rt) = if typing {
                (0.0, 0.0)
            } else {
                (
                    ax(control_down(i, &keys, "forward"), control_down(i, &keys, "back")),
                    ax(control_down(i, &keys, "right"), control_down(i, &keys, "left")),
                )
            };
            c.dir_xz = [f[0] * fw + r[0] * rt, f[1] * fw + r[1] * rt];
            // A controller adds to the keys.
            let w = pad.dir_xz(yaw.to_degrees());
            c.dir_xz = [c.dir_xz[0] + w[0], c.dir_xz[1] + w[1]];
            let long = c.dir_xz[0].hypot(c.dir_xz[1]);
            if w != [0.0; 2] && long > 1.0 {
                c.dir_xz = c.dir_xz.map(|v| v / long);
            }
            c.jump = !typing && control_down(i, &keys, "jump") || pad.held("jump");
            c.run = !typing && control_down(i, &keys, "run") || pad.held("run");
            c.dive = !typing && control_down(i, &keys, "dive") || pad.held("dive");
            // Buttons held down (mining), not while the mouse points.
            if st.player.as_ref().is_none_or(|pl| pl.grabbed) {
                c.primary = !typing && control_down(i, &keys, "primary");
                c.secondary = !typing && control_down(i, &keys, "secondary") && st.player.is_some();
            }
            c.primary |= pad.held("primary");
            c.secondary |= pad.held("secondary");
            stop = !typing && control_pressed(i, &keys, "menu") || menu_button;
            p.held_controls = if typing {
                Default::default()
            } else {
                keys.own.keys().filter(|n| control_down(i, &keys, n)).cloned().collect()
            };
            let made = pad.held.iter().filter(|n| p.first_person.made_control(n));
            p.held_controls.extend(made.cloned());
            // A game with its own menu gets the key as an action; in the
            // editor Shift+Esc still stops the test (the editor's key, not
            // the game's).
            if keys.own_menu {
                own_menu = stop;
                stop = !typing && st.player.is_none() && i.modifiers.shift && i.key_pressed(Key::Escape);
            }
        });
        c.yaw_deg = yaw.to_degrees();
        c.pitch_deg = pitch.to_degrees();
        // A game menu with its own "close" button closes with Esc, and the
        // character stands still while one is open.
        let menu = st.player.as_ref().is_some_and(|pl| pl.holds && !pl.paused);
        if menu {
            (c.dir_xz, c.jump, c.run, c.dive) = ([0.0, 0.0], false, false, false);
            p.held_controls.clear();
        }
        // The inventory lies over the game's screen.
        let mut back = pad.pressed("menu_back") && p.menu && !paused && !st.together.open;
        if back && p.inventory_open {
            (p.inventory_open, back) = (false, false);
        }
        if ((stop && menu) || back)
            && let Some((l, v)) = p.screen.clone()
        {
            // A Glass screen has its own way back.
            if let Some(s) = &l.glass {
                let mut done = super::glass::Done::default();
                if p.glass.borrow_mut()[0].escape(s, &v, &mut done) {
                    stop = false;
                }
                p.did(done, false);
            } else if l
                .place(1920.0, 1080.0, &v)
                .iter()
                .any(|e| e.id == "close" && e.kind == voxel_ui::Kind::Button)
            {
                stop = false;
                p.ui_click = Some(super::play::UiClick {
                    id: "close".into(),
                    right: false,
                    shift: false,
                });
            }
        }
        // The "Play together" screen: Esc closes it, and nothing it does
        // reaches the game.
        if st.together.open {
            (c.dir_xz, c.jump, c.run, c.dive) = ([0.0, 0.0], false, false, false);
            p.held_controls.clear();
            if stop || own_menu || pad.pressed("menu_back") {
                st.together.open = false;
            }
            (stop, own_menu) = (false, false);
        }
        p.controls = c;
        if own_menu {
            let (cp, (sy, cy)) = (pitch.cos(), yaw.sin_cos());
            let aim = [cy * cp, pitch.sin(), sy * cp];
            p.press.push((voxel_sim::ActionKind::Menu, aim));
        }
        match &mut st.player {
            // Player mode: Esc frees the mouse, Esc again quits.
            Some(pl) if stop && pl.paused => pl.quit = true,
            Some(pl) if stop => pl.paused = true,
            Some(_) => {}
            None if stop => st.actions.push(Action::PlayStop),
            None => {}
        }
    } else if !ui.ctx().egui_wants_keyboard_input() {
        let input = ui.ctx().input(|i| {
            let ax = |p: bool, n: bool| (p as i32 - n as i32) as f32;
            let m = i.modifiers;
            MoveInput {
                forward: ax(i.key_down(Key::W), i.key_down(Key::S)) * (!m.command) as i32 as f32,
                right: ax(i.key_down(Key::D), i.key_down(Key::A)) * (!m.command) as i32 as f32,
                // Ctrl goes down, except where Ctrl is the shortcut key
                // (Ctrl+Z, Ctrl+Enter on Linux and Windows): there only Q.
                up: ax(
                    i.key_down(Key::E) || i.key_down(Key::Space),
                    i.key_down(Key::Q) || (m.ctrl && !m.command),
                ),
                boost: m.shift,
            }
        });
        eng.camera.update(input, dt.min(0.1) as f32);
    }

    let cam = ViewCam::new(eng.camera.pos.to_metres(), eng.camera.yaw, eng.camera.pitch, eng.camera.hfov, size).rolled(eng.camera.roll);

    // Hover pick on the CPU from the same source the renderer streams, so
    // it is exact at full detail and works for far-away terrain too.
    // With the mouse captured, the crosshair (the viewport centre) picks.
    let hover_px = match &st.player {
        _ if with_pad => Some((rect.center().x * ppp, rect.center().y * ppp)),
        Some(pl) if pl.grabbed => Some((rect.center().x * ppp, rect.center().y * ppp)),
        _ => resp.hover_pos().map(|p| (p.x * ppp, p.y * ppp)),
    };
    // Every frame: the camera and the world move under a still mouse.
    {
        st.tools.hover_px = hover_px;
        let liquids: Vec<u16> = st.materials.iter().filter(|m| m.liquid).map(|m| m.id).collect();
        st.tools.hover = hover_px.and_then(|px| {
            let d = cam.ray(px);
            // Pointing at blocks goes through water, like the game's hits.
            let blocks = st.play.as_ref().is_some_and(|p| p.first_person.cursor.is_some());
            let water = |m: u16| blocks && liquids.contains(&m);
            raycast_past(sampler, cam.pos, d, PICK_RANGE, &water, &|| false).ok().flatten()
        });
    }

    if let Some(o) = &st.cutscene_view {
        super::cutscenes::overlay(ui, rect, o);
    }
    if let Some(p) = &mut st.play {
        // The game screen: a click on one of its buttons goes to the game.
        // A controller has no pointer: it stands on a button.
        let hover = if with_pad { p.pad_point(rect) } else { resp.hover_pos() };
        let pad = p.pad.clone();
        let pointer = st.player.as_ref().is_none_or(|pl| !pl.grabbed);
        let paused = st.player.as_ref().is_some_and(|pl| pl.paused) || st.together.open;
        p.glass_frame(ui, rect, ppp, hover.filter(|_| pointer), paused, st.started.elapsed().as_secs_f64());
        let button = p.screen.as_ref().and_then(|(l, v)| {
            let h = hover?;
            if l.glass.is_some() {
                let g = p.glass.borrow();
                return g[0].button(g[0].pixel(h, ppp));
            }
            l.button_at(
                (h.x - rect.min.x) as f64,
                (h.y - rect.min.y) as f64,
                rect.width() as f64,
                rect.height() as f64,
                v,
            )
        });
        p.icons.upload(ui.ctx());
        if let Some(c) = &p.first_person.cursor
            && let Some(hit) = &st.tools.hover
            && DVec3::from_array(hit.point).distance(DVec3::from_array(p.eye)) <= c.reach
            && !(pointer && st.player.is_some())
        {
            let b = super::hands::cursor_box(c, DVec3::from_array(hit.voxel_center));
            super::hands::draw_cursor(&ui.painter_at(rect), &cam, ppp, b, p.first_person.progress);
        }
        draw_marks(&ui.painter_at(rect), &cam, ppp, rect, &p.marks);
        if let Some((l, v)) = p.screen.as_ref().filter(|s| s.0.glass.is_none()) {
            super::screens::draw(ui, rect, l, v, None, hover.filter(|_| pointer), &p.icons);
            let done = super::screens::play_inputs(ui, rect, l, v, &mut p.typing);
            p.ui_inputs.extend(done);
        }
        // I opens and closes the inventory and quest log, drawn over the
        // game's own screen.
        let keys = p.first_person.keys.clone();
        if !ui.ctx().egui_wants_keyboard_input() && p.dialogue.is_none() && ui.ctx().input(|i| control_pressed(i, &keys, "inventory"))
            || pad.pressed("inventory")
        {
            if p.first_person.own_inventory {
                let aim = cam.ray(hover_px.unwrap_or((size.0 as f32 * 0.5, size.1 as f32 * 0.5))).to_array();
                p.press.push((voxel_sim::ActionKind::Inventory, aim));
            } else {
                p.inventory_open = !p.inventory_open;
            }
        }
        if let Some((l, v)) = p.inventory.as_ref().filter(|s| s.0.glass.is_none()) {
            super::screens::draw(ui, rect, l, v, None, hover, &p.icons);
        }
        // Player mode: the mouse points (instead of looking) while the game
        // screen has buttons, a conversation is open or the inventory shows.
        let buttons = p.screen.as_ref().is_some_and(|(l, v)| {
            if l.glass.is_some() {
                return p.glass.borrow()[0].menu();
            }
            l.place(rect.width() as f64, rect.height() as f64, v)
                .iter()
                .any(|e| e.click || e.kind == voxel_ui::Kind::Input)
        });
        let talking = p.dialogue.is_some() || p.inventory.is_some();
        p.menu = talking || (buttons && !p.first_person.pointer.world_clicks);
        if let Some(pl) = &mut st.player {
            pl.pointer = talking || p.first_person.pointer.free || buttons || st.together.open;
            pl.holds = p.menu || st.together.open;
        }
        // With the mouse captured the cursor is hidden and still, so a
        // press acts at the crosshair; otherwise a click on the view does.
        let grabbed = st.player.as_ref().is_some_and(|pl| pl.grabbed);
        let (pressed, pressed2) = ui.ctx().input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Primary),
                i.pointer.button_pressed(egui::PointerButton::Secondary),
            )
        });
        let click = if grabbed {
            pressed
        } else {
            resp.clicked_by(egui::PointerButton::Primary)
        } || pad.pressed("menu_select");
        let click2 = if grabbed {
            pressed2
        } else {
            resp.clicked_by(egui::PointerButton::Secondary)
        } || pad.pressed("menu_other");
        if let Some(pl) = &mut st.player
            && pl.paused
        {
            // Paused (Esc): a click resumes, nothing else reaches the game.
            if pressed {
                pl.paused = false;
            }
            let now = st.started.elapsed().as_secs_f64();
            play_hud(ui, rect, p, Some((pl, now)));
            return;
        }
        let now = st.started.elapsed().as_secs_f64();
        if let Some((text, colour)) = st.together.notice(now) {
            let font = egui::FontId::proportional(20.0);
            let at = rect.center_top() + egui::vec2(0.0, 24.0);
            let painter = ui.painter_at(rect);
            painter.text(
                at + egui::vec2(1.0, 1.0),
                egui::Align2::CENTER_TOP,
                &text,
                font.clone(),
                Color32::from_black_alpha(200),
            );
            painter.text(at, egui::Align2::CENTER_TOP, &text, font, colour);
        }
        if st.together.open {
            if let Some(ask) = st.together.draw(ui.ctx(), rect) {
                st.actions.push(Action::Together(ask));
            }
            play_hud(ui, rect, p, st.player.as_ref().map(|pl| (pl, now)));
            return;
        }
        // A conversation takes the clicks (and keys 1 to 9) while it is open.
        let talking = p.dialogue.is_some();
        let answer = p.pad_answer();
        if let Some(d) = &p.dialogue
            && let Some(i) = super::dialogue::play_box(ui, rect, d, hover, click, answer)
        {
            p.dialogue_choose = Some(i);
        }
        // Action buttons aim through the mouse pointer (the crosshair when
        // the pointer is not over the view).
        let aim = cam.ray(hover_px.unwrap_or((size.0 as f32 * 0.5, size.1 as f32 * 0.5))).to_array();
        let shift = ui.ctx().input(|i| i.modifiers.shift);
        // What is under the free pointer: the element there, and whether
        // it catches clicks (a panel) so they do not reach the world.
        let (over, on_panel) = match (&p.screen, hover.filter(|_| pointer)) {
            (Some((l, _)), Some(h)) if l.glass.is_some() => {
                let g = p.glass.borrow();
                g[0].under(g[0].pixel(h, ppp))
            }
            (Some((l, v)), Some(h)) => l.under(
                (h.x - rect.min.x) as f64,
                (h.y - rect.min.y) as f64,
                rect.width() as f64,
                rect.height() as f64,
                v,
            ),
            _ => (None, false),
        };
        if pointer {
            p.press_from = Some(cam.pos.to_array());
        }
        if pointer
            && p.first_person.pointer.events
            && let (Some(h), Some(px)) = (hover, hover_px)
        {
            pointer_events(ui, p, rect, h, cam.pos.to_array(), cam.ray(px).to_array(), over, on_panel);
        }
        let (key_attack, key_other, key_interact) = if talking || ui.ctx().egui_wants_keyboard_input() {
            (false, false, false)
        } else {
            // A click of the left (right) button as the primary
            // (secondary) control is handled below, with digging.
            ui.ctx().input(|i| {
                (
                    keys.keys("primary").iter().any(|k| k != "MouseLeft" && key_pressed(i, k)),
                    keys.keys("secondary").iter().any(|k| k != "MouseRight" && key_pressed(i, k)),
                    control_pressed(i, &keys, "interact"),
                )
            })
        };
        let left_is_primary = keys.keys("primary").iter().any(|k| k == "MouseLeft");
        let right_is_secondary = keys.keys("secondary").iter().any(|k| k == "MouseRight");
        // A controller's action buttons (none while a menu shows).
        for which in pad.actions() {
            use voxel_sim::ActionKind as A;
            if matches!(which, A::Menu | A::Inventory) {
                continue;
            }
            p.press.push((which, aim));
            if matches!(which, A::Primary | A::Secondary) {
                p.hand.borrow_mut().click();
                // Where the game lets players dig and build: one trigger
                // each.
                let hit = st.tools.hover.clone().filter(|_| p.digging);
                if which == A::Primary {
                    p.dig = hit;
                } else {
                    p.build = hit;
                }
            }
        }
        if key_attack {
            p.press.push((voxel_sim::ActionKind::Primary, aim));
        }
        if key_other {
            p.press.push((voxel_sim::ActionKind::Secondary, aim));
        }
        if key_interact {
            p.press.push((voxel_sim::ActionKind::Interact, aim));
        }
        if st.player.is_some() && !talking && !ui.ctx().egui_wants_keyboard_input() && ui.ctx().input(|i| control_pressed(i, &keys, "drop"))
        {
            p.press.push((voxel_sim::ActionKind::Drop, aim));
        }
        // Number keys and the mouse wheel reach the game's scripts too
        // (hotbars, abilities); a conversation takes the number keys.
        if !talking && p.inventory.is_none() && !ui.ctx().egui_wants_keyboard_input() {
            const NUMBERS: [&str; 10] = ["key1", "key2", "key3", "key4", "key5", "key6", "key7", "key8", "key9", "key0"];
            let (keys, wheel) = ui.ctx().input(|i| {
                let keys: Vec<usize> = (0..NUMBERS.len()).filter(|&k| control_pressed(i, &keys, NUMBERS[k])).collect();
                let mut wheel = 0.0;
                for e in &i.events {
                    if let egui::Event::MouseWheel { unit, delta, .. } = e {
                        wheel += match unit {
                            egui::MouseWheelUnit::Line => delta.y,
                            egui::MouseWheelUnit::Page => delta.y * 3.0,
                            egui::MouseWheelUnit::Point => delta.y / 40.0,
                        };
                    }
                }
                (keys, wheel)
            });
            for k in keys {
                p.press.push((voxel_sim::ActionKind::NUMBER_KEYS[k], aim));
            }
            if hover_px.is_some() || st.player.is_some() {
                p.wheel += wheel;
            }
            // One press per whole step of the wheel (trackpads send many
            // small ones).
            while p.wheel.abs() >= 1.0 {
                let up = p.wheel > 0.0;
                p.wheel -= p.wheel.signum();
                let which = if up {
                    voxel_sim::ActionKind::ScrollUp
                } else {
                    voxel_sim::ActionKind::ScrollDown
                };
                p.press.push((which, aim));
            }
        }
        if talking {
        } else if p.inventory.is_some() {
            // It has the mouse (`glass_frame`).
        } else if click && !grabbed && button.is_some() && p.screen.as_ref().is_some_and(|s| s.0.glass.is_some()) {
            // Done already, by `glass_frame`.
        } else if (click || click2)
            && !grabbed
            && let Some(id) = button
        {
            p.ui_click = Some(super::play::UiClick { id, right: !click, shift });
        } else if st.player.as_ref().is_some_and(|pl| pl.pointer) && !p.first_person.pointer.world_clicks {
            // Beside the buttons of a menu: nothing in the world is hit
            // (unless the game takes world clicks).
        } else if pointer && on_panel {
            // On a panel of the game's screen: the click stays there.
        } else if click && left_is_primary {
            p.hand.borrow_mut().click();
            // A click attacks (or uses), and digs too in games that let
            // players dig; Shift+click builds instead (where the game
            // allows neither, Shift+click attacks like a click).
            if !shift || !p.digging {
                p.press.push((voxel_sim::ActionKind::Primary, aim));
            }
            if p.digging
                && let Some(hit) = st.tools.hover.clone()
            {
                if shift {
                    p.build = Some(hit);
                } else {
                    p.dig = Some(hit);
                }
            }
        } else if click2 && right_is_secondary {
            p.hand.borrow_mut().click();
            p.press.push((voxel_sim::ActionKind::Secondary, aim));
        }
        if let Some(pl) = &st.player {
            let now = st.started.elapsed().as_secs_f64();
            play_hud(ui, rect, p, Some((pl, now)));
            return;
        }
        play_hud(ui, rect, p, None);
        return;
    }
    let screen_busy = super::screens::viewport(ui, rect, &resp, &mut st.screens);
    if resp.clicked_by(egui::PointerButton::Primary)
        && !screen_busy
        && !st.worlds_ui.previewing
        && let Some(hit) = st.tools.hover.clone()
    {
        match st.tools.tool {
            Tool::Brush => {
                let (op, label) = st.tools.brush_op(&hit);
                st.actions.push(Action::Edit(vec![op], label));
            }
            Tool::Select => st.tools.select_click(&hit, voxel_size(0)),
            Tool::Sculpt => {
                st.tools.stroke_point(DVec3::from_array(hit.point));
                if let Some((op, label)) = st.tools.take_stroke() {
                    st.actions.push(Action::Edit(vec![op], label));
                }
            }
            Tool::Stamp => {
                let at = StampState::at(&hit, voxel_size(0));
                if let Some((op, label)) = st.tools.stamp.op(at) {
                    st.actions.push(Action::Edit(vec![op], label));
                }
            }
            Tool::Entity => {
                if let Some(px) = hover_px {
                    super::entities::click(st, &hit, &cam, px, ppp, voxel_size(0));
                }
            }
            Tool::Pin => {
                if let Some(px) = hover_px {
                    super::pins::click(st, eng, &hit, &cam, px, ppp);
                }
            }
        }
    }
    // Sculpt strokes: collect points while dragging, send on release.
    if st.tools.tool == Tool::Sculpt && !st.worlds_ui.previewing && !screen_busy {
        if resp.dragged_by(egui::PointerButton::Primary)
            && let Some(hit) = &st.tools.hover
        {
            let p = DVec3::from_array(hit.point);
            st.tools.stroke_point(p);
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary)
            && let Some((op, label)) = st.tools.take_stroke()
        {
            st.actions.push(Action::Edit(vec![op], label));
        }
    }

    // Gizmos.
    let painter = ui.painter_at(rect);
    let to_pt = |p: (f32, f32)| egui::pos2(p.0 / ppp, p.1 / ppp);
    let seg = |a: DVec3, b: DVec3, stroke: Stroke| {
        if let Some((pa, pb)) = cam.project_segment(a, b) {
            painter.line_segment([to_pt(pa), to_pt(pb)], stroke);
        }
    };
    if let Some((lo, hi)) = st.workshop.bounds() {
        for (a, b) in box_edges(DVec3::from_array(lo), DVec3::from_array(hi)) {
            seg(a, b, Stroke::new(1.5, Color32::from_rgb(90, 200, 255)));
        }
        // The symmetry planes, through the box centre.
        let (lo, hi) = (DVec3::from_array(lo), DVec3::from_array(hi));
        let c = (lo + hi) * 0.5;
        let plane = Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 200, 255, 140));
        if st.workshop.sym_x {
            for (a, b) in box_edges(DVec3::new(c.x, lo.y, lo.z), DVec3::new(c.x, hi.y, hi.z)) {
                seg(a, b, plane);
            }
        }
        if st.workshop.sym_z {
            for (a, b) in box_edges(DVec3::new(lo.x, lo.y, c.z), DVec3::new(hi.x, hi.y, c.z)) {
                seg(a, b, plane);
            }
        }
    }
    {
        let label = |p: DVec3, text: String, col: Color32| {
            if let Some(pt) = cam.project(p) {
                painter.text(to_pt(pt), egui::Align2::CENTER_BOTTOM, text, egui::FontId::proportional(12.0), col);
            }
        };
        super::entities::draw(st, &seg, &label);
    }
    if let Some((lo, hi)) = st.tools.selection {
        for (a, b) in box_edges(lo, hi) {
            seg(a, b, Stroke::new(2.0, Color32::from_rgb(255, 210, 60)));
        }
    }
    if let Some(hit) = &st.tools.hover {
        match st.tools.tool {
            Tool::Brush => {
                let water = st.tools.brush_mode == BrushMode::Water;
                // Water: a ring at the level the water would reach.
                let r = if water { 1.0 } else { st.tools.brush_radius };
                let mut c = brush_center(st.tools.brush_mode, hit, r);
                if water {
                    c.y += st.tools.water_depth;
                }
                let col = match st.tools.brush_mode {
                    BrushMode::Water => Color32::from_rgb(70, 150, 230),
                    BrushMode::Carve => Color32::from_rgb(255, 110, 90),
                    BrushMode::Fill => Color32::from_rgb(110, 220, 120),
                    BrushMode::Paint | BrushMode::Texture => material_color(&st.materials, st.tools.material),
                };
                for (a, b) in sphere_rings(c, r, 48) {
                    seg(a, b, Stroke::new(1.5, col));
                }
            }
            Tool::Sculpt => {
                let r = st.tools.sculpt_radius;
                let c = DVec3::from_array(hit.point);
                // A ring on the ground, plus the stroke so far.
                let ring: Vec<DVec3> = (0..=48)
                    .map(|i| {
                        let a = i as f64 / 48.0 * std::f64::consts::TAU;
                        c + DVec3::new(a.cos() * r, 0.0, a.sin() * r)
                    })
                    .collect();
                for w in ring.windows(2) {
                    seg(w[0], w[1], Stroke::new(1.5, Color32::from_rgb(120, 200, 255)));
                }
                for w in st.tools.stroke.windows(2) {
                    seg(w[0], w[1], Stroke::new(3.0, Color32::from_rgb(120, 200, 255)));
                }
            }
            Tool::Stamp => {
                let at = StampState::at(hit, voxel_size(0));
                if let Some((lo, hi)) = st.tools.stamp.bounds(at) {
                    for (a, b) in box_edges(lo, hi) {
                        seg(a, b, Stroke::new(1.5, Color32::from_rgb(200, 140, 255)));
                    }
                    // Which way the prefab's +x faces after turning.
                    let r = (st.tools.stamp.rotation as f64).to_radians();
                    let fwd = DVec3::new(r.cos(), 0.0, r.sin()) * ((hi - lo).max_element() * 0.5).max(0.3);
                    seg(at, at + fwd, Stroke::new(2.5, Color32::from_rgb(230, 80, 80)));
                }
            }
            Tool::Entity => {
                let at = super::entities::place_point(hit, voxel_size(0));
                let col = super::entities::colour(&st.entity_tool.kind);
                for (a, b) in box_edges(at - DVec3::new(0.15, 0.0, 0.15), at + DVec3::new(0.15, 0.3, 0.15)) {
                    seg(a, b, Stroke::new(1.5, col));
                }
            }
            Tool::Pin => {
                // A small cross on the surface where the pin would go.
                let p = DVec3::from_array(hit.point);
                let n = DVec3::from_array(hit.normal);
                let a = if n.y.abs() > 0.9 { DVec3::X } else { DVec3::Y };
                let (u, v) = (n.cross(a).normalize(), n.cross(n.cross(a)).normalize());
                let col = Stroke::new(2.0, Color32::from_rgb(255, 140, 30));
                seg(p - u * 0.25, p + u * 0.25, col);
                seg(p - v * 0.25, p + v * 0.25, col);
                seg(p, p + n * 0.5, col);
            }
            Tool::Select => {
                let v = DVec3::from_array(hit.voxel_center);
                let h = voxel_size(0) * 0.5;
                for (a, b) in box_edges(v - h, v + h) {
                    seg(a, b, Stroke::new(1.5, Color32::WHITE));
                }
                if let Some(a) = st.tools.corner {
                    let lo = a.min(v) - h;
                    let hi = a.max(v) + h;
                    for (a, b) in box_edges(lo, hi) {
                        seg(a, b, Stroke::new(1.0, Color32::from_rgb(255, 230, 140)));
                    }
                }
            }
        }
    }
    super::pins::viewport(ui, rect, st, eng, &cam, ppp, &seg);
    // A small axis gizmo in the corner: x red, y green, z blue.
    let origin = rect.left_bottom() + egui::vec2(40.0, -40.0);
    for (axis, col) in [
        (Vec3::X, Color32::from_rgb(230, 80, 80)),
        (Vec3::Y, Color32::from_rgb(80, 220, 80)),
        (Vec3::Z, Color32::from_rgb(90, 140, 255)),
    ] {
        let x = axis.dot(cam.right);
        let y = axis.dot(cam.up);
        painter.line_segment([origin, origin + egui::vec2(x, -y) * 26.0], Stroke::new(2.0, col));
    }
}

/// Is a key held now? Names as [`voxel_net::keys::key_name`] writes them.
fn key_down(i: &egui::InputState, name: &str) -> bool {
    match name {
        "Shift" => i.modifiers.shift,
        "Ctrl" => i.modifiers.ctrl,
        "Alt" => i.modifiers.alt,
        "MouseLeft" => i.pointer.primary_down(),
        "MouseRight" => i.pointer.secondary_down(),
        "MouseMiddle" => i.pointer.middle_down(),
        k => Key::from_name(k).is_some_and(|k| i.key_down(k)),
    }
}

/// Did a key go down this frame? (Shift, Ctrl and Alt only count as held.)
pub fn key_pressed(i: &egui::InputState, name: &str) -> bool {
    match name {
        "Shift" | "Ctrl" | "Alt" => false,
        "MouseLeft" => i.pointer.button_pressed(egui::PointerButton::Primary),
        "MouseRight" => i.pointer.button_pressed(egui::PointerButton::Secondary),
        "MouseMiddle" => i.pointer.button_pressed(egui::PointerButton::Middle),
        k => Key::from_name(k).is_some_and(|k| i.key_pressed(k)),
    }
}

/// Is one of a game control's keys held (`game.set_keys`)?
fn control_down(i: &egui::InputState, keys: &voxel_net::keys::Keys, control: &str) -> bool {
    keys.keys(control).iter().any(|k| key_down(i, k))
}

/// Did one of a game control's keys go down this frame?
fn control_pressed(i: &egui::InputState, keys: &voxel_net::keys::Keys, control: &str) -> bool {
    keys.keys(control).iter().any(|k| key_pressed(i, k))
}

/// Labels, rising text, beams and rings scripts put over the world.
fn draw_marks(painter: &egui::Painter, cam: &ViewCam, ppp: f32, rect: egui::Rect, marks: &[super::play::ShownMark]) {
    use voxel_net::marks::MarkKind;
    let origin = rect.min;
    let pt = |p: (f32, f32)| origin + egui::vec2(p.0 / ppp, p.1 / ppp);
    let scale = rect.height() / 1080.0 * 1.6;
    for m in marks {
        // Timed marks fade over the last third of their life.
        let fade = if m.age > 0.66 { (1.0 - m.age) / 0.34 } else { 1.0 };
        let [r, g, b, a] = m.color;
        let col = Color32::from_rgba_unmultiplied(r, g, b, (a as f64 * fade) as u8);
        let shadow = Color32::from_black_alpha((190.0 * fade) as u8);
        match m.kind {
            // Shines in the world itself.
            MarkKind::Light => {}
            MarkKind::Label | MarkKind::Text => {
                if m.kind == MarkKind::Label && m.at.distance(cam.pos) > 48.0 {
                    continue;
                }
                let Some(p) = cam.project(m.at) else { continue };
                let font = egui::FontId::proportional((m.size * scale).max(8.0));
                let at = pt(p);
                painter.text(
                    at + egui::vec2(1.0, 1.0),
                    egui::Align2::CENTER_BOTTOM,
                    &m.text,
                    font.clone(),
                    shadow,
                );
                painter.text(at, egui::Align2::CENTER_BOTTOM, &m.text, font, col);
            }
            MarkKind::Beam => {
                let Some(to) = m.to else { continue };
                if let Some((a, b)) = cam.project_segment(m.at, to) {
                    let w = (m.size * scale).max(1.0);
                    painter.line_segment([pt(a), pt(b)], Stroke::new(w + 2.0, col.gamma_multiply(0.35)));
                    painter.line_segment([pt(a), pt(b)], Stroke::new(w, col));
                }
            }
            MarkKind::Ring => {
                const N: usize = 48;
                let ring = |i: usize| {
                    let t = i as f64 / N as f64 * std::f64::consts::TAU;
                    m.at + DVec3::new(t.cos() * m.radius, 0.0, t.sin() * m.radius)
                };
                let stroke = Stroke::new((m.size * scale).max(1.0), col);
                for i in 0..N {
                    if let Some((a, b)) = cam.project_segment(ring(i), ring(i + 1)) {
                        painter.line_segment([pt(a), pt(b)], stroke);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod key_tests {
    use voxel_egui::egui;

    #[test]
    fn every_key_name_is_one_the_window_knows() {
        for c in 'A'..='Z' {
            assert!(egui::Key::from_name(&c.to_string()).is_some());
        }
        for (_, keys, _) in voxel_net::keys::CONTROLS {
            for k in *keys {
                assert!(k.starts_with("Mouse") || *k == "Shift" || egui::Key::from_name(k).is_some(), "{k}");
            }
        }
        for k in [
            "Space",
            "Enter",
            "Tab",
            "Escape",
            "Up",
            "Comma",
            "Quote",
            "Backtick",
            "OpenBracket",
            "F12",
            "0",
        ] {
            let n = voxel_net::keys::key_name(k).unwrap();
            assert!(egui::Key::from_name(&n).is_some(), "{n}");
        }
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;

    /// A game may use Tab as a key: walking goes on after it.
    #[test]
    fn tab_does_not_take_the_keys_from_a_game() {
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 600.0));
        for pressed in [false, true, false, false, true, false] {
            let events = Vec::from_iter(pressed.then_some(egui::Event::Key {
                key: Key::Tab,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }));
            let raw = egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                ui.interact(rect, ui.scope_id().with("viewport"), VIEW_SENSE);
                assert!(!ui.ctx().egui_wants_keyboard_input());
            });
            out.textures_delta.clear();
        }
    }
}
