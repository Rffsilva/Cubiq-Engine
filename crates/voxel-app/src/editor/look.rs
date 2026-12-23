//! Look tab: the world's lighting (time of day, sun, sky, bounce light,
//! fog, exposure) and the project's material editor (colour, shine,
//! metal, glow, speckle). Both save through the session, so an agent sees
//! the same settings over MCP (`lighting_*`, `material_define`).

use voxel_api::lighting::{LightParams, Lighting};
use voxel_api::materials::{MaterialInfo, MaterialSpec};
use voxel_egui::egui;

use super::{Action, EditorState};

#[derive(Default)]
pub struct LookUi {
    /// The settings being edited, and their params for the live preview.
    pub lighting: Lighting,
    pub params: Option<LightParams>,
    /// Shown in the viewport before saving (while a slider is dragged).
    pub preview: Option<LightParams>,
    pub mat: Option<MaterialSpec>,
    pub problem: Option<String>,
}

impl LookUi {
    /// The world's saved settings arrived.
    pub fn loaded(&mut self, l: Lighting, p: LightParams) {
        self.lighting = l;
        self.params = Some(p);
        self.preview = None;
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn rgb(s: &str) -> [u8; 3] {
    let v = u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0x808080);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

/// An optional colour override: a checkbox and a picker.
fn colour_override(ui: &mut egui::Ui, label: &str, tip: &str, value: &mut Option<String>, default: &str) -> (bool, bool) {
    let mut changed = false;
    let mut done = false;
    ui.horizontal(|ui| {
        let mut on = value.is_some();
        if ui.checkbox(&mut on, label).on_hover_text(tip).changed() {
            *value = on.then(|| default.to_string());
            changed = true;
            done = true;
        }
        if let Some(v) = value {
            let mut c = rgb(v);
            let r = ui.color_edit_button_srgb(&mut c);
            if r.changed() {
                *v = hex(c);
                changed = true;
            }
            // The picker is a popup: save when it closes.
            done |= r.changed() && !ui.ctx().is_being_dragged(r.id);
        }
    });
    (changed, done)
}

pub fn ui(ui: &mut egui::Ui, st: &mut EditorState) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        lighting(ui, st);
        ui.separator();
        materials(ui, st);
    });
}

fn lighting(ui: &mut egui::Ui, st: &mut EditorState) {
    ui.heading("Lighting");
    let lk = &mut st.look;
    let l = &mut lk.lighting;
    // `changed`: preview now; `done`: save (a slider let go, a click).
    let mut changed = false;
    let mut done = false;
    let mut rs: Vec<egui::Response> = Vec::new();
    let mut day = l.time.is_some();
    let r = ui
        .checkbox(&mut day, "Time of day")
        .on_hover_text("Off: the fixed afternoon light. On: the sun moves with the hour, with warm dawns and moonlit nights.");
    if r.changed() {
        l.time = day.then_some(10.0);
    }
    rs.push(r);
    if let Some(t) = &mut l.time {
        rs.push(ui.add(egui::Slider::new(t, 0.0..=24.0).step_by(0.05).text("hour")));
        ui.horizontal(|ui| {
            for (h, name) in [(6.3, "Dawn"), (10.0, "Morning"), (13.0, "Noon"), (17.5, "Dusk"), (0.0, "Night")] {
                if ui.small_button(name).clicked() {
                    *t = h;
                    changed = true;
                    done = true;
                }
            }
        });
        rs.push(ui.add(egui::Slider::new(&mut l.sun_heading, -180.0..=180.0).text("sunrise direction °")));
        rs.push(ui.add(egui::Slider::new(&mut l.sun_height, 5.0..=90.0).text("noon sun height °")));
    }
    rs.push(ui.add(egui::Slider::new(&mut l.sun_strength, 0.0..=3.0).text("sun strength")));
    rs.push(
        ui.add(egui::Slider::new(&mut l.ambient, 0.0..=3.0).text("sky light"))
            .on_hover_text("Soft light from the whole sky: higher makes shadows lighter"),
    );
    rs.push(
        ui.add(egui::Slider::new(&mut l.bounce, 0.0..=4.0).text("bounced light"))
            .on_hover_text("Sunlight reflected off the ground onto ceilings, overhangs and the undersides of things"),
    );
    rs.push(
        ui.add(
            egui::Slider::new(&mut l.fog_m, 20.0..=20_000.0)
                .logarithmic(true)
                .text("fog distance m"),
        )
        .on_hover_text("Small numbers make thick fog"),
    );
    rs.push(ui.add(egui::Slider::new(&mut l.exposure, 0.2..=4.0).logarithmic(true).text("exposure")));
    rs.push(
        ui.add(egui::Slider::new(&mut l.glow, 0.0..=4.0).text("glow"))
            .on_hover_text("How bright glowing materials are"),
    );
    ui.collapsing("Stylised look", |ui| {
        if ui
            .button("Apply stylised look")
            .on_hover_text("Valley haze with sun glow, soft bloom and a warm grade (fields you changed are kept)")
            .clicked()
        {
            *l = l.clone().stylised();
            changed = true;
            done = true;
        }
        rs.push(
            ui.add(egui::Slider::new(&mut l.fog_height, 0.0..=400.0).text("height fog m"))
                .on_hover_text("Thick low fog that thins going up: fills valleys, leaves peaks clear. 0 = off"),
        );
        rs.push(
            ui.add(egui::Slider::new(&mut l.fog_base, -200.0..=2000.0).text("height fog base y"))
                .on_hover_text("Height of the bottom of the height fog: the valley floor or water level"),
        );
        rs.push(
            ui.add(egui::Slider::new(&mut l.fog_sun, 0.0..=4.0).text("sun haze"))
                .on_hover_text("Sunlight glowing through the fog and haze"),
        );
        rs.push(
            ui.add(egui::Slider::new(&mut l.bloom, 0.0..=2.0).text("bloom"))
                .on_hover_text("Glow around the sun, bright sky and glowing materials"),
        );
        rs.push(ui.add(egui::Slider::new(&mut l.saturation, 0.0..=2.0).text("saturation")));
        rs.push(ui.add(egui::Slider::new(&mut l.contrast, 0.5..=2.0).text("contrast")));
        rs.push(
            ui.add(egui::Slider::new(&mut l.warmth, -1.0..=1.0).text("warmth"))
                .on_hover_text("Negative cooler (blue), positive warmer (orange)"),
        );
        rs.push(
            ui.add(egui::Slider::new(&mut l.vignette, 0.0..=1.0).text("vignette"))
                .on_hover_text("Darker corners"),
        );
        rs.push(
            ui.add(egui::Slider::new(&mut l.room_light, 0.0..=1.0).text("room light"))
                .on_hover_text("Sky light in closed rooms: 1 = dark grey, 0 = black unless light gets in"),
        );
        rs.push(
            ui.add(egui::Slider::new(&mut l.water_waves, 0.0..=3.0).text("water waves"))
                .on_hover_text("0 = a calm mirror, 1 = a light breeze, 3 = choppy"),
        );
    });
    ui.collapsing("Colours", |ui| {
        for (label, tip, v, d) in [
            ("Sun", "Tint of sunlight", &mut l.sun_colour, "#fff2d8"),
            ("Sky", "Colour straight up", &mut l.sky_colour, "#6e9bdc"),
            ("Horizon", "Colour at the horizon, also the fog's", &mut l.horizon_colour, "#cfdcec"),
            ("Ground", "Colour of light bounced off the ground", &mut l.ground_colour, "#5e5a4e"),
        ] {
            let (c, d) = colour_override(ui, label, tip, v, d);
            changed |= c;
            done |= d;
        }
        if ui.small_button("Save colours").clicked() {
            done = true;
        }
    });
    if ui.button("Reset to default light").clicked() {
        *l = Lighting::default();
        changed = true;
        done = true;
    }
    for r in &rs {
        changed |= r.changed();
        done |= r.drag_stopped() || (r.changed() && !r.dragged());
    }
    if changed || done {
        match l.params() {
            Ok(p) => {
                lk.preview = Some(p);
                lk.problem = None;
                if done {
                    st.actions.push(Action::LightingSet(l.clone()));
                }
            }
            Err(e) => lk.problem = Some(e.to_string()),
        }
    }
    if let Some(p) = &lk.problem {
        ui.colored_label(egui::Color32::from_rgb(240, 120, 100), p);
    }
    if let Some(p) = lk.preview.or(lk.params) {
        ui.weak(format!(
            "Sun {:.0}° above the horizon{}",
            p.sun_elevation,
            if p.sun_elevation < 0.0 { " (moonlight)" } else { "" }
        ));
    }
    ui.weak("Agents: lighting_get, lighting_set, lighting_preview.");
}

fn spec_of(m: &MaterialInfo) -> MaterialSpec {
    MaterialSpec {
        surface: m.surface.clone(),
        name: if m.project { m.name.clone() } else { format!("my_{}", m.name) },
        color: m.color.clone(),
        roughness: m.roughness,
        emission: m.emission,
        metal: m.metal,
        variation: m.variation,
        liquid: m.liquid,
        transparency: m.transparency,
        strands: m.strands.clone(),
        description: m.description.clone(),
    }
}

fn materials(ui: &mut egui::Ui, st: &mut EditorState) {
    ui.heading("Materials");
    ui.weak("Built-in materials are fixed: open one to start a copy. Changing a project material recolours every voxel that uses it.");
    let mut open = None;
    egui::ScrollArea::vertical().id_salt("mat list").max_height(160.0).show(ui, |ui| {
        for m in &st.materials {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                let c = rgb(&m.color);
                ui.painter().rect_filled(r, 2.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
                let mut tags = Vec::new();
                if m.metal {
                    tags.push("metal");
                }
                if m.emission > 0.0 {
                    tags.push("glows");
                }
                if m.roughness < 0.5 {
                    tags.push("shiny");
                }
                if m.liquid {
                    tags.push("liquid");
                }
                let label = if tags.is_empty() {
                    m.name.clone()
                } else {
                    format!("{}  ({})", m.name, tags.join(", "))
                };
                let label = if m.project { label } else { format!("{label}  built-in") };
                if ui
                    .selectable_label(st.look.mat.as_ref().is_some_and(|s| s.name == m.name), label)
                    .clicked()
                {
                    open = Some(spec_of(m));
                }
            });
        }
    });
    if let Some(s) = open {
        st.look.mat = Some(s);
    }
    if ui.button("New material").clicked() {
        st.look.mat = Some(MaterialSpec {
            surface: None,
            name: "new_material".into(),
            color: "#8a7f72".into(),
            roughness: 0.8,
            emission: 0.0,
            metal: false,
            variation: voxel_api::materials::default_variation(),
            liquid: false,
            transparency: 0.0,
            strands: None,
            description: String::new(),
        });
    }
    let Some(m) = &mut st.look.mat else { return };
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Name");
        ui.text_edit_singleline(&mut m.name);
    });
    ui.horizontal(|ui| {
        ui.label("Colour");
        let mut c = rgb(&m.color);
        if ui.color_edit_button_srgb(&mut c).changed() {
            m.color = hex(c);
        }
        ui.monospace(&m.color);
    });
    ui.add(egui::Slider::new(&mut m.roughness, 0.0..=1.0).text("roughness"))
        .on_hover_text("0 is polished (sharp highlights, reflects the sky), 1 is matte. Below 0.5 it shines.");
    ui.checkbox(&mut m.metal, "Metal")
        .on_hover_text("Highlights and reflections take the colour: gold, copper, steel");
    ui.add(egui::Slider::new(&mut m.emission, 0.0..=1.0).text("glow"))
        .on_hover_text("Lights itself: lamps, lava, screens. Shows at night too.");
    ui.add(egui::Slider::new(&mut m.variation, 0.0..=1.0).text("speckle"))
        .on_hover_text("Brightness differs a little per voxel: 0 looks like plastic, 0.2 like stone, higher like gravel");
    ui.add(egui::Slider::new(&mut m.transparency, 0.0..=1.0).text("see-through"))
        .on_hover_text(
            "0 is solid, 1 is clear. Glass: how much light gets through a pane. Liquids: how much gets through a metre. Not for metal.",
        );
    ui.checkbox(&mut m.liquid, "Liquid").on_hover_text(
        "Characters swim in it and nothing collides with it: lava, swamp, acid. Pour it with the Water brush or an agent's fill_water.",
    );
    ui.horizontal(|ui| {
        ui.label("Notes");
        ui.text_edit_singleline(&mut m.description);
    });
    let (mut save, mut close) = (false, false);
    ui.horizontal(|ui| {
        save = ui.button("Save material").clicked();
        close = ui.button("Close").clicked();
    });
    if save {
        let spec = m.clone();
        st.actions.push(Action::MaterialSave(spec));
    }
    if close {
        st.look.mat = None;
    }
    ui.weak("Agents: material_define, material_preview.");
}
