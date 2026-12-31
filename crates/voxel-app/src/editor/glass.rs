//! Game screens in the Glass language in the window: what they draw this
//! frame, and what the mouse and keys do on them. The shapes are drawn
//! after the world and under everything egui draws (`voxel_egui::glass`).

use std::collections::BTreeMap;

use voxel_egui::egui::{self, Key};
use voxel_ui::glass::lang::scene::Way;
use voxel_ui::glass::lang::{Deed, Hit, Picture, Prim, Stage, View, What};
use voxel_ui::glass::{Screen, told};

type Values = BTreeMap<String, serde_json::Value>;

/// Seconds between the values a dragged slider tells the game.
const TELL_EVERY: f64 = 0.1;

/// One screen being shown: the game's, or the inventory or a conversation over it.
#[derive(Default)]
pub struct Layer {
    pub stage: Option<Stage>,
    /// What to draw this frame, in pixels from `origin`.
    pub prims: Vec<Prim>,
    pub origin: [f32; 2],
    pub size: [f32; 2],
    /// The slider being dragged, and when it last told its value.
    drag: Option<(String, f64)>,
    /// What the left button went down on.
    held: Option<String>,
    menu: bool,
    /// Canvases in its album, by the version put there.
    canvases: std::collections::HashMap<String, u64>,
}

/// What the player did on a screen this frame.
#[derive(Debug, Default)]
pub struct Done {
    /// Ids clicked with the left button or keys.
    pub clicks: Vec<String>,
    /// (id, value) of what they changed.
    pub changes: Vec<(String, String)>,
}

impl Done {
    fn take(&mut self, deeds: Vec<Deed>) {
        for d in deeds {
            match d {
                Deed::Click(id) => self.clicks.push(id),
                Deed::Change(id, v) => self.changes.push((id, told(&v))),
            }
        }
    }
}

impl std::fmt::Debug for Layer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Layer({} shapes)", self.prims.len())
    }
}

impl Layer {
    /// No Glass screen shows here now.
    pub fn clear(&mut self) {
        if self.stage.is_some() {
            *self = Self::default();
        }
    }

    /// What stands on it changed: the focus goes to the first thing again.
    pub fn clear_focus(&mut self) {
        if let Some(s) = &mut self.stage {
            s.focus = None;
        }
    }

    /// Work out this frame. `pointer` is where the free mouse is.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        s: &Screen,
        values: &Values,
        rect: egui::Rect,
        ppp: f32,
        pointer: Option<egui::Pos2>,
        down: bool,
        time: f64,
        game_time: f64,
    ) {
        self.origin = [rect.min.x * ppp, rect.min.y * ppp].map(f32::round);
        self.size = [rect.width() * ppp, rect.height() * ppp].map(f32::round);
        let view = View {
            size: self.size,
            time,
            game_time,
            pointer: pointer.map(|p| self.pixel(p, ppp)),
            down,
            still: false,
            zoom: 1.0,
        };
        let stage = self.stage.get_or_insert_with(|| Stage::new(s.fonts.0.clone()));
        if !std::sync::Arc::ptr_eq(stage.fonts(), &s.fonts.0) {
            *stage = Stage::new(s.fonts.0.clone());
        }
        self.prims = stage.draw(&s.glass, values, &view);
        self.menu = stage.menu(&s.glass) && !stage.hits.is_empty();
    }

    pub fn pixel(&self, p: egui::Pos2, ppp: f32) -> [f32; 2] {
        [p.x * ppp - self.origin[0], p.y * ppp - self.origin[1]]
    }

    /// The mouse points while it shows.
    pub fn menu(&self) -> bool {
        self.menu
    }

    /// What is under a pixel: the topmost thing, and whether a click there
    /// stays on the screen.
    pub fn under(&self, p: [f32; 2]) -> (Option<String>, bool) {
        let Some(s) = &self.stage else { return (None, false) };
        let on = |h: &&Hit| p[0] >= h.rect[0] && p[1] >= h.rect[1] && p[0] < h.rect[0] + h.rect[2] && p[1] < h.rect[1] + h.rect[3];
        (s.hits.iter().rev().find(on).map(|h| h.id.clone()), s.catches(p))
    }

    /// The middle of the thing with an id, 0 to 1 across the view.
    pub fn find(&self, id: &str) -> Option<[f64; 2]> {
        let h = self.stage.as_ref()?.hits.iter().find(|h| h.id == id)?;
        Some([0, 1].map(|i| ((h.rect[i] + h.rect[i + 2] * 0.5) / self.size[i].max(1.0)) as f64))
    }

    /// The thing a click at a pixel is on.
    pub fn button(&self, p: [f32; 2]) -> Option<String> {
        self.stage.as_ref()?.at(p).map(|h| h.id.clone())
    }

    /// A left click there.
    fn click(&mut self, s: &Screen, values: &Values, p: [f32; 2], done: &mut Done) {
        let Some(stage) = &mut self.stage else { return };
        let Some((id, what)) = stage.at(p).map(|h| (h.id.clone(), h.what)) else {
            return;
        };
        // Sliders follow the button held down (`drag`).
        if what != What::Slider {
            done.take(stage.click(&s.glass, values, &id, Some(p)));
        }
    }

    /// Clicks, let go over what they were pressed on however long that
    /// took, and sliders, which follow the mouse while its button is down.
    #[allow(clippy::too_many_arguments)]
    pub fn drag(&mut self, s: &Screen, values: &Values, p: Option<[f32; 2]>, pressed: bool, down: bool, now: f64, done: &mut Done) {
        if pressed {
            self.held = p.and_then(|p| self.button(p));
        }
        if !down
            && let Some(id) = self.held.take()
            && let Some(p) = p
            && self.button(p) == Some(id)
        {
            self.click(s, values, p, done);
        }
        let Some(stage) = &mut self.stage else { return };
        if pressed && let Some(p) = p {
            self.drag = stage.slider_at(p).map(|id| (id, f64::MIN));
        }
        let (Some((id, last)), Some(p)) = (&mut self.drag, p) else {
            return;
        };
        let deeds = stage.click(&s.glass, values, id, Some(p));
        if !down || now - *last >= TELL_EVERY {
            *last = now;
            done.take(deeds);
        }
        if !down {
            self.drag = None;
        }
    }

    /// Arrows move the focus, Enter clicks, and things with a key click
    /// with it.
    pub fn keys(
        &mut self,
        s: &Screen,
        values: &Values,
        i: &egui::InputState,
        pressed: &dyn Fn(&egui::InputState, &str) -> bool,
        done: &mut Done,
    ) {
        let Some(stage) = &mut self.stage else { return };
        if self.menu {
            for (k, way) in [
                (Key::ArrowUp, Way::Up),
                (Key::ArrowDown, Way::Down),
                (Key::ArrowLeft, Way::Left),
                (Key::ArrowRight, Way::Right),
            ] {
                if i.key_pressed(k) {
                    done.take(stage.go(&s.glass, values, way));
                }
            }
            if i.key_pressed(Key::Enter)
                && let Some(f) = stage.focus.clone()
            {
                done.take(stage.click(&s.glass, values, &f, None));
            }
        }
        // Esc belongs to `escape`.
        let hit = stage
            .hits
            .iter()
            .find(|h| h.click && !h.off && !h.key.is_empty() && !is_escape(&h.key) && pressed(i, &h.key))
            .map(|h| h.id.clone());
        if let Some(id) = hit {
            done.take(stage.click(&s.glass, values, &id, None));
        }
    }

    /// Esc: the thing with that key, a button called `close`, or back a
    /// page. False: it is not for this screen.
    pub fn escape(&mut self, s: &Screen, values: &Values, done: &mut Done) -> bool {
        let Some(deeds) = self.stage.as_mut().and_then(|t| t.escape(&s.glass, values)) else {
            return false;
        };
        done.take(deeds);
        true
    }

    /// What a controller does on it: go to the next thing, or click the
    /// one with the focus.
    pub fn pad(&mut self, s: &Screen, values: &Values, f: &voxel_net::pad::PadFrame, done: &mut Done) {
        let Some(stage) = self.stage.as_mut().filter(|_| self.menu) else {
            return;
        };
        if let Some(way) = f.way {
            done.take(stage.go(&s.glass, values, way));
        }
        if f.pressed("menu_select")
            && let Some(id) = stage.focus.clone()
        {
            done.take(stage.click(&s.glass, values, &id, None));
        }
    }

    /// Its inputs, in points from the corner of the view.
    pub fn inputs(&self, ppp: f32) -> Vec<voxel_ui::Placed> {
        let hits = self.stage.iter().flat_map(|s| &s.hits).filter(|h| h.what == What::Input && !h.off);
        hits.enumerate()
            .map(|(i, h)| {
                let mut h = h.clone();
                h.rect = h.rect.map(|v| v / ppp);
                h.font /= ppp;
                voxel_ui::glass::placed(i, h)
            })
            .collect()
    }

    /// Pictures of items it wants, a few a frame; canvases scripts paint
    /// (`game.canvas`) come from `canvases`, again each time they change.
    pub fn fetch(
        &mut self,
        canvases: &std::collections::BTreeMap<String, voxel_net::canvas::Shown>,
        mut icon: impl FnMut(&str) -> Option<voxel_api::render::Image>,
    ) {
        let Some(stage) = &mut self.stage else { return };
        let put = |stage: &mut Stage, name: &str, c: &voxel_net::canvas::Shown| {
            let (w, h, rgba) = voxel_net::canvas::picture(c);
            let p = Picture {
                width: w as usize,
                height: h as usize,
                rgba,
            };
            stage.pictures.put(name, Some(&p));
        };
        for (name, version) in self.canvases.iter_mut() {
            if let Some(c) = name.strip_prefix("canvas:").and_then(|n| canvases.get(n))
                && c.version != *version
            {
                *version = c.version;
                put(stage, name, c);
            }
        }
        let wanted: Vec<String> = stage.pictures.wanted.clone();
        for name in wanted.iter().filter(|n| n.starts_with("canvas:")) {
            if let Some(c) = canvases.get(&name["canvas:".len()..]) {
                self.canvases.insert(name.clone(), c.version);
                put(stage, name, c);
            }
        }
        for name in wanted
            .iter()
            .filter(|n| !n.starts_with("canvas:"))
            .take(4)
            .cloned()
            .collect::<Vec<_>>()
        {
            let p = icon(&name).map(|i| Picture {
                width: i.width as usize,
                height: i.height as usize,
                rgba: i.rgba,
            });
            stage.pictures.put(&name, p.as_ref());
        }
    }
}

fn is_escape(k: &str) -> bool {
    k.eq_ignore_ascii_case("esc") || k.eq_ignore_ascii_case("escape")
}
