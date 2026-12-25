//! Screens written in the Glass language (crate voxel-glass): text in
//! `assets/ui/<name>.glass`, looks of the game's own in
//! `assets/ui/<name>.look`. They stand in for a [`Layout`] everywhere: the
//! server checks clicks on them, bots read and click them, windows and
//! pictures draw them.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use voxel_glass::{Deed, Fault, Fonts, Glass, Hit, Picture, Stage, View, What};

use crate::{Align, Kind, Layout, Placed, SlotItem};

pub use voxel_glass as lang;

type Values = BTreeMap<String, serde_json::Value>;

/// A Glass screen, read.
#[derive(Clone, Debug)]
pub struct Screen {
    pub text: Arc<str>,
    pub glass: Arc<Glass>,
    pub fonts: SharedFonts,
}

impl PartialEq for Screen {
    fn eq(&self, o: &Self) -> bool {
        self.text == o.text && self.glass.look == o.glass.look
    }
}

/// The engine's fonts and a game's own, shared by all its screens.
#[derive(Clone)]
pub struct SharedFonts(pub Arc<Fonts>);

impl std::fmt::Debug for SharedFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("fonts")
    }
}

/// The engine's fonts with a game's own (name, file) before them. Each set
/// is read once and kept.
pub fn fonts(own: &[(String, Vec<u8>)]) -> SharedFonts {
    use std::hash::{Hash, Hasher};
    static ALL: OnceLock<Mutex<BTreeMap<u64, SharedFonts>>> = OnceLock::new();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    own.hash(&mut h);
    let mut all = ALL.get_or_init(Default::default).lock().unwrap();
    all.entry(h.finish())
        .or_insert_with(|| {
            let spare = crate::fonts::engine_fonts().iter().map(|f| f.to_vec()).collect();
            SharedFonts(Arc::new(Fonts::new(own.to_vec(), spare)))
        })
        .clone()
}

/// Read a screen. `find` gives the game's own looks by name.
pub fn read(text: &str, find: &dyn Fn(&str) -> Option<String>, fonts: SharedFonts) -> Result<Layout, Fault> {
    let g = voxel_glass::parse(text, &|n| find(n).or_else(|| voxel_glass::builtin_look(n)))?;
    Ok(Layout {
        description: g.about.clone(),
        elements: vec![],
        preview: g.preview.clone(),
        glass: Some(Screen {
            text: text.into(),
            glass: Arc::new(g),
            fonts,
        }),
    })
}

fn kind(w: What) -> Kind {
    match w {
        What::Text | What::Key => Kind::Text,
        What::Bar | What::Ring => Kind::Bar,
        What::Button | What::Toggle | What::Slider | What::Choice => Kind::Button,
        What::Input => Kind::Input,
        What::Slot => Kind::Slot,
        What::Icon | What::Picture => Kind::Icon,
        What::Box | What::Rule | What::Space => Kind::Panel,
    }
}

/// Things players change by themselves tell the game with "ui_input".
fn sets(w: What) -> bool {
    matches!(w, What::Toggle | What::Slider | What::Choice)
}

pub fn placed(index: usize, h: Hit) -> Placed {
    Placed {
        index,
        kind: kind(h.what),
        rect: h.rect.map(|v| v as f64),
        text: h.text,
        font: h.font as f64,
        align: Align::Left,
        color: h.color.map(|v| (v.clamp(0.0, 1.0) * 255.0) as u8),
        background: None,
        fill: h.fill as f64,
        item: h.item.as_ref().map(|i| SlotItem::read(Some(i))),
        click: h.click && !h.off && h.what != What::Input,
        follow: false,
        catches: h.catches,
        hint: h.hint,
        letters: if h.what == What::Input {
            h.letters
        } else {
            60 * sets(h.what) as usize
        },
        frame: false,
        id: h.id,
    }
}

impl Screen {
    fn stage(&self) -> Stage {
        let mut s = Stage::new(self.fonts.0.clone());
        s.dry = true;
        s
    }

    pub(crate) fn place(&self, width: f64, height: f64, values: &Values) -> Vec<Placed> {
        let mut s = self.stage();
        s.draw(&self.glass, values, &View::still(width as f32, height as f32));
        s.hits.into_iter().enumerate().map(|(i, h)| placed(i, h)).collect()
    }

    /// Click a thing by id on a screen no window shows (a bot's). `own`
    /// holds the page and what the screen set itself, and is changed.
    /// Returns what to tell the game.
    pub fn click(&self, values: &Values, own: &mut Values, id: &str) -> Vec<Deed> {
        voxel_glass::click(&self.glass, &self.fonts.0, values, own, id)
    }

    /// Set a slider, toggle or choice of such a screen to a text.
    pub fn set(&self, own: &mut Values, id: &str, text: &str) {
        let Some(n) = self.glass.find(id.split('.').next().unwrap_or(id)).filter(|n| sets(n.kind.what)) else {
            return;
        };
        let v = serde_json::from_str(text)
            .ok()
            .filter(|v: &serde_json::Value| v.is_number() || v.is_boolean())
            .unwrap_or_else(|| text.into());
        own.insert(n.get("value").unwrap_or_default().into(), v);
    }

    /// Draw it over a picture as [`Screen::paint`] does, with the focus on
    /// `focus`. Returns what is where, and what has the focus.
    pub fn show(
        &self,
        rgba: &mut Vec<u8>,
        size: (u32, u32),
        values: &Values,
        focus: Option<&str>,
        icon: &mut dyn FnMut(&str) -> Option<(u32, u32, Vec<u8>)>,
    ) -> (Vec<Hit>, Option<String>) {
        self.lay_over(rgba, size, values, 0.0, focus, icon)
    }

    /// Draw it over a picture (RGBA, `width` x `height`). `icon` gives the
    /// game's pictures of items, about `ICON` pixels wide.
    pub fn paint(
        &self,
        rgba: &mut Vec<u8>,
        size: (u32, u32),
        values: &Values,
        game_time: f64,
        icon: &mut dyn FnMut(&str) -> Option<(u32, u32, Vec<u8>)>,
    ) {
        self.lay_over(rgba, size, values, game_time, None, icon);
    }

    fn lay_over(
        &self,
        rgba: &mut Vec<u8>,
        size: (u32, u32),
        values: &Values,
        game_time: f64,
        focus: Option<&str>,
        icon: &mut dyn FnMut(&str) -> Option<(u32, u32, Vec<u8>)>,
    ) -> (Vec<Hit>, Option<String>) {
        let mut s = Stage::new(self.fonts.0.clone());
        let mut view = View::still(size.0 as f32, size.1 as f32);
        view.game_time = game_time;
        s.draw(&self.glass, values, &view);
        if let Some(f) = focus {
            s.focus = Some(f.into());
        }
        for name in std::mem::take(&mut s.pictures.wanted) {
            let p = icon(&name).map(|(w, h, rgba)| Picture {
                width: w as usize,
                height: h as usize,
                rgba,
            });
            s.pictures.put(&name, p.as_ref());
        }
        let prims = s.draw(&self.glass, values, &view);
        let mut img = Picture {
            width: size.0 as usize,
            height: size.1 as usize,
            rgba: std::mem::take(rgba),
        };
        s.paint(&mut img, &prims);
        *rgba = img.rgba;
        (s.hits, s.focus)
    }

    /// Names of the pictures it would like from the game.
    pub fn pictures(&self, values: &Values) -> Vec<String> {
        let mut s = self.stage();
        s.draw(&self.glass, values, &View::still(1920.0, 1080.0));
        s.pictures.wanted
    }
}

/// Side of the item pictures a screen is given.
pub const ICON: u32 = 160;

impl Layout {
    /// May players click the thing of this id? (Checked by the server.)
    pub fn takes_click(&self, id: &str) -> bool {
        match &self.glass {
            Some(s) => s
                .glass
                .find(id.split('.').next().unwrap_or(id))
                .is_some_and(|n| matches!(n.kind.what, What::Button | What::Toggle | What::Slider | What::Choice) || n.has("click")),
            None => self.elements.iter().any(|e| e.id == id && e.clickable()),
        }
    }

    /// How many letters the game takes from an input of this id; None: it
    /// is not one. Glass sliders, toggles and choices tell their value too.
    pub fn takes_text(&self, id: &str) -> Option<usize> {
        match &self.glass {
            Some(s) => {
                let n = s.glass.find(id.split('.').next().unwrap_or(id))?;
                match n.kind.what {
                    What::Input => Some(n.num("letters").unwrap_or(100.0).clamp(1.0, crate::MAX_INPUT as f32) as usize),
                    w if sets(w) => Some(60),
                    _ => None,
                }
            }
            None => self
                .elements
                .iter()
                .find(|e| e.id == id && e.kind == Kind::Input)
                .map(|e| e.letters()),
        }
    }

    /// Ids of what players can click.
    pub fn buttons(&self) -> Vec<String> {
        match &self.glass {
            Some(s) => {
                let mut out = vec![];
                s.glass.each(&mut |n| {
                    if n.named && self.takes_click(&n.id) {
                        out.push(n.id.clone());
                    }
                });
                out
            }
            None => self.elements.iter().filter(|e| e.clickable()).map(|e| e.id.clone()).collect(),
        }
    }

    /// How many things it is made of.
    pub fn count(&self) -> usize {
        match &self.glass {
            Some(s) => {
                let mut n = 0;
                s.glass.each(&mut |_| n += 1);
                n
            }
            None => self.elements.len(),
        }
    }
}

/// How a value a player set is told to the game.
pub fn told(v: &serde_json::Value) -> String {
    voxel_glass::data::plain(v)
}
