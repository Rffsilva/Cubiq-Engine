//! From a screen and its values to shapes on a screen of any size, with
//! what moves, what has the focus and what a click does.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

use crate::data::{self, Cond, Entry, Scope, Values, plain, truthy};
use crate::font::{Fonts, REACH, Sheet, Words};
use crate::lang::{Glass, Node, State, What};
use crate::paint::{self, Picture, Prim, Rgba, Sheets, centre};
use crate::style::{Corner, Ink, Paint, Side, Style, contrast, hex, light, over, readable, wanted};

/// Own value that holds the pages a player came through.
const BEFORE: &str = "pages_before";

/// Height of the screen sizes are given for.
pub const DESIGN: f32 = 1080.0;

/// The moment a screen is drawn for.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Pixels.
    pub size: [f32; 2],
    /// Seconds, going up; what moves goes by this.
    pub time: f64,
    /// The game's own clock, for cooldowns.
    pub game_time: f64,
    pub pointer: Option<[f32; 2]>,
    /// The button of the pointer is down.
    pub down: bool,
    /// Everything that comes in or changes is already there (still pictures).
    pub still: bool,
    /// Larger or smaller than designed: 1 is as written.
    pub zoom: f32,
}

impl View {
    pub fn still(width: f32, height: f32) -> Self {
        Self {
            size: [width, height],
            time: 100.0,
            game_time: 0.0,
            pointer: None,
            down: false,
            still: true,
            zoom: 1.0,
        }
    }
}

/// Something on the screen that players see as one thing.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Its id; copies made by `each` have ".1", ".2" after it.
    pub id: String,
    pub kind: &'static str,
    pub what: What,
    /// Left, top, width, height, pixels.
    pub rect: [f32; 4],
    pub text: String,
    /// Players can click it (and it can have the focus).
    pub click: bool,
    /// It is switched off.
    pub off: bool,
    pub on: bool,
    /// Bars, rings, sliders: 0 to 1.
    pub fill: f32,
    /// A slot's item.
    pub item: Option<Value>,
    /// Clicks on it do not reach the world behind.
    pub catches: bool,
    /// It hangs on the pointer: clicks go through it.
    pub follow: bool,
    pub first: bool,
    /// Size of its letters, pixels, and their colour.
    pub font: f32,
    pub color: Rgba,
    /// How much smaller its letters were made to fit (1: not at all), and
    /// over how many lines they run.
    pub squeezed: f32,
    pub lines: usize,
    /// Names of ids the focus goes to instead of the nearest: up, down, left, right.
    pub ways: [Option<String>; 4],
    pub hint: String,
    pub letters: usize,
    pub line: usize,
    /// The key that also clicks it.
    pub key: String,
    /// Line or shadow round its letters that keeps them readable.
    pub edge: Option<Rgba>,
    /// Which of the hits it stands in.
    pub parent: Option<usize>,
    pub classes: Vec<String>,
}

/// What a click or a key did.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    /// Tell the game: this was clicked.
    Click(String),
    /// Tell the game: a toggle, slider or choice now holds this.
    Change(String, Value),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Up,
    Down,
    Left,
    Right,
}

/// What a thing remembers between pictures.
#[derive(Clone, Debug)]
struct Memo {
    born: f64,
    /// When its `if` stopped holding.
    gone: Option<f64>,
    /// How far into each state: on, focus, press, off.
    mix: [f32; 4],
    shown: Option<f64>,
    ghost: f64,
    ghost_hold: f64,
    seen: Option<Value>,
    reacted: f64,
    counts: HashMap<String, f64>,
}

/// One player's view of a screen: page, focus, what moves, letters drawn.
pub struct Stage {
    /// Values the screen set itself (tabs, toggles, the open page).
    pub own: Values,
    pub focus: Option<String>,
    fonts: Arc<Fonts>,
    pub sheet: Sheet,
    pub pictures: Album,
    memos: HashMap<String, Memo>,
    last: Option<f64>,
    name: String,
    /// What was on the screen in the last picture.
    pub hits: Vec<Hit>,
    /// The focus was moved with keys, not the pointer: draw it.
    keys: bool,
    /// Only find out what is where: no letters are drawn.
    pub dry: bool,
    /// What is being typed into inputs (by id), and after how many letters
    /// the caret stands in the one that has the keyboard.
    pub typed: HashMap<String, (String, Option<usize>)>,
    /// The pointer of the last picture: it takes the focus when it moves.
    pointed: Option<[f32; 2]>,
    /// What the game said about the values the screen set itself, and when
    /// the screen set them: a later change by the game wins.
    told: HashMap<String, (Option<Value>, Value, f64)>,
}

impl std::fmt::Debug for Stage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stage").field("own", &self.own).field("focus", &self.focus).finish()
    }
}

/// Pictures of items and art, in one sheet.
pub struct Album {
    pub sheet: Picture,
    cells: HashMap<String, Option<[f32; 4]>>,
    pen: [usize; 3],
    pub version: u64,
    /// Names asked for and not there yet.
    pub wanted: Vec<String>,
}

pub const ALBUM: usize = 2048;

impl Default for Album {
    fn default() -> Self {
        Self {
            sheet: Picture {
                width: ALBUM,
                height: ALBUM,
                rgba: vec![0; ALBUM * ALBUM * 4],
            },
            cells: HashMap::new(),
            pen: [0; 3],
            version: 1,
            wanted: vec![],
        }
    }
}

impl Album {
    pub fn is_empty(&self) -> bool {
        self.version == 1
    }

    /// Give a picture that was `wanted`; None: there is none of that name.
    pub fn put(&mut self, name: &str, p: Option<&Picture>) {
        self.wanted.retain(|w| w != name);
        let Some(p) = p.filter(|p| p.width > 0 && p.width < ALBUM && p.height < ALBUM) else {
            self.cells.insert(name.into(), None);
            return;
        };
        // The same name and size again (a canvas a script painted on):
        // over the old one, in its place.
        if let Some(Some(r)) = self.cells.get(name)
            && (r[2] - r[0]) as usize == p.width
            && (r[3] - r[1]) as usize == p.height
        {
            let (x0, y0) = (r[0] as usize, r[1] as usize);
            for y in 0..p.height {
                let (d, s) = (((y0 + y) * ALBUM + x0) * 4, y * p.width * 4);
                self.sheet.rgba[d..d + p.width * 4].copy_from_slice(&p.rgba[s..s + p.width * 4]);
            }
            self.version += 1;
            return;
        }
        if self.pen[0] + p.width + 2 > ALBUM {
            self.pen = [0, self.pen[1] + self.pen[2] + 2, 0];
        }
        if self.pen[1] + p.height + 2 > ALBUM {
            // Full: start again, the rest is asked for anew.
            self.cells.clear();
            self.pen = [0; 3];
        }
        let (x0, y0) = (self.pen[0], self.pen[1]);
        for y in 0..p.height {
            let (d, s) = (((y0 + y) * ALBUM + x0) * 4, y * p.width * 4);
            self.sheet.rgba[d..d + p.width * 4].copy_from_slice(&p.rgba[s..s + p.width * 4]);
        }
        self.pen[0] += p.width + 2;
        self.pen[2] = self.pen[2].max(p.height);
        self.version += 1;
        let r = [x0 as f32, y0 as f32, (x0 + p.width) as f32, (y0 + p.height) as f32];
        self.cells.insert(name.into(), Some(r));
    }

    fn find(&mut self, name: &str) -> Option<[f32; 4]> {
        if name.is_empty() {
            return None;
        }
        match self.cells.get(name) {
            Some(c) => *c,
            None => {
                if !self.wanted.iter().any(|w| w == name) {
                    self.wanted.push(name.into());
                }
                None
            }
        }
    }

    fn read(&self, u: f32, v: f32) -> Rgba {
        let (u, v) = ((u - 0.5).clamp(0.0, ALBUM as f32 - 1.0), (v - 0.5).clamp(0.0, ALBUM as f32 - 1.0));
        let (x, y) = (u as usize, v as usize);
        let (fx, fy) = (u - x as f32, v - y as f32);
        let mut out = [0.0; 4];
        for (dx, dy, k) in [
            (0, 0, (1.0 - fx) * (1.0 - fy)),
            (1, 0, fx * (1.0 - fy)),
            (0, 1, (1.0 - fx) * fy),
            (1, 1, fx * fy),
        ] {
            let i = ((y + dy).min(ALBUM - 1) * ALBUM + (x + dx).min(ALBUM - 1)) * 4;
            for c in 0..4 {
                out[c] += self.sheet.rgba[i + c] as f32 / 255.0 * k;
            }
        }
        out
    }
}

struct Look<'a> {
    stage: &'a Stage,
    behind: &'a paint::Blurred,
}

impl Sheets for Look<'_> {
    fn letter(&self, u: f32, v: f32) -> f32 {
        self.stage.sheet.read(u, v)
    }
    fn picture(&self, u: f32, v: f32) -> Rgba {
        self.stage.pictures.read(u, v)
    }
    fn behind(&self, x: f32, y: f32) -> [f32; 3] {
        self.behind.at(x, y)
    }
}

/// One copy of a node, with its values in place.
struct Inst<'a> {
    node: &'a Node,
    key: String,
    style: Style,
    text: String,
    /// Which characters have a colour of their own.
    inks: Vec<(usize, usize, Rgba)>,
    kids: Vec<Inst<'a>>,
    words: Option<(f32, Words)>,
    icon: Option<String>,
    /// 0 to 1 while it comes in, and the way it does.
    come: Option<(f32, &'a str)>,
    delay: f32,
    age: f32,
    react: Option<(f32, &'a str)>,
    on: bool,
    off: bool,
    click: bool,
    fill: f32,
    ghost: f32,
    item: Option<Value>,
    value: Option<Value>,
    tip: String,
    /// The key that also clicks it.
    cap: String,
    want: [f32; 2],
    /// `x` and `y`, a number or a value of the game.
    nudge: [Option<f32>; 2],
}

/// Take what is marked `follow` out of the things and their boxes, where it
/// has no room of its own. An empty slot is not carried.
fn take_held<'a>(from: &mut Vec<Inst<'a>>, held: &mut Vec<Inst<'a>>) {
    let mut k = 0;
    while k < from.len() {
        if !from[k].node.has("follow") {
            take_held(&mut from[k].kids, held);
            k += 1;
            continue;
        }
        let i = from.remove(k);
        let name = i.item.as_ref().and_then(|v| v.as_str().or_else(|| v.get("icon")?.as_str()));
        if i.node.kind.what != What::Slot || name.is_some_and(|n| !n.is_empty()) {
            held.push(i);
        }
    }
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

fn spring(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.7 * t * t * t + 1.7 * t * t
}

const PLAIN_BOX: Corner = Corner {
    shape: paint::BOX,
    size: 0.0,
    which: 15,
};

impl Stage {
    pub fn new(fonts: Arc<Fonts>) -> Self {
        Self {
            own: Values::new(),
            focus: None,
            fonts,
            sheet: Sheet::default(),
            pictures: Album::default(),
            memos: HashMap::new(),
            last: None,
            name: String::new(),
            hits: vec![],
            keys: false,
            dry: false,
            typed: HashMap::new(),
            pointed: None,
            told: HashMap::new(),
        }
    }

    pub fn fonts(&self) -> &Arc<Fonts> {
        &self.fonts
    }

    /// Forget the page, the focus and what moved: the screen was closed.
    pub fn close(&mut self) {
        self.own.clear();
        self.focus = None;
        self.memos.clear();
        self.last = None;
        self.name.clear();
        self.hits.clear();
        self.keys = false;
        self.typed.clear();
        self.pointed = None;
        self.told.clear();
    }

    /// Is this the screen it draws now?
    pub fn shows(&self, g: &Glass) -> bool {
        !self.name.is_empty() && self.name == g.name
    }

    /// Values the game changed since the screen set its own win. The first
    /// moment after is the game's answer to what was set, and is let by.
    fn listen(&mut self, values: &Values, now: f64) {
        let told = &mut self.told;
        told.retain(|k, _| self.own.contains_key(k));
        self.own.retain(|k, own| {
            if k == BEFORE {
                return true;
            }
            let new = values.get(k);
            let t = told.entry(k.clone()).or_insert_with(|| (new.cloned(), own.clone(), now));
            if t.1 != *own {
                (t.1, t.2) = (own.clone(), now);
            }
            if t.0.as_ref() == new {
                return true;
            }
            t.0 = new.cloned();
            now - t.2 < 0.5
        });
    }

    /// The page that shows: what a click or the game's value `page` chose,
    /// else the first.
    pub fn page<'g>(&self, g: &'g Glass, values: &Values) -> Option<&'g crate::lang::Page> {
        let want = self.own.get("page").or_else(|| values.get("page")).and_then(|v| v.as_str());
        want.and_then(|w| g.pages.iter().find(|p| p.name == w)).or_else(|| g.pages.first())
    }

    /// The shapes of a screen now, in drawing order. `hits` then holds what
    /// is where.
    pub fn draw(&mut self, g: &Glass, values: &Values, view: &View) -> Vec<Prim> {
        if self.name != g.name {
            self.close();
            self.name = g.name.clone();
        }
        self.sheet.tidy();
        for (k, v) in &g.starts {
            if !values.contains_key(k) && !self.own.contains_key(k) {
                self.own.insert(k.clone(), Value::String(v.clone()));
            }
        }
        self.listen(values, view.time);
        let dt = self.last.map_or(0.0, |l| (view.time - l).clamp(0.0, 0.25)) as f32;
        self.last = Some(view.time);
        let s = view.size[1] / DESIGN * view.zoom;
        let screen = [view.size[0] / s, view.size[1] / s];
        if self.hits.is_empty() && self.focus.is_none() {
            // The first picture: the thing marked `first` has the focus.
            let page = self.page(g, values).map(|p| &p.nodes[..]).unwrap_or(&[]);
            self.focus = first_of(page).or_else(|| first_of(&g.nodes));
            self.keys = self.focus.is_some();
        }
        // The pointer takes the focus.
        if let Some(p) = view.pointer
            && (view.down || self.pointed.is_some_and(|q| q != p))
            && let Some(h) = self.at(p).map(|h| h.id.clone())
        {
            self.focus = Some(h);
        }
        self.pointed = view.pointer;
        let scope = Scope {
            game: values,
            own: &self.own.clone(),
            entry: None,
        };
        let menu = self.menu(g);
        let page = self.page(g, values).map(|p| (p.name.clone(), &p.nodes[..]));
        let mut used = HashSet::new();
        let mut all = Vec::new();
        {
            let mut e = Expand {
                stage: self,
                look: &g.look,
                view,
                dt,
                used: &mut used,
                focusing: menu,
                ground: false,
            };
            e.kids(&g.nodes, &scope, "", 0.0, None, &mut all);
            if let Some((p, nodes)) = page {
                // Another page is another set of things: they come in anew.
                e.kids(nodes, &scope, &format!("{p}/"), 0.0, None, &mut all);
            }
        }
        self.memos.retain(|k, _| used.contains(k));
        let mut out = Out {
            stage: self,
            prims: Vec::new(),
            hits: Vec::new(),
            within: None,
            ground: None,
            s,
            view,
        };
        let m = g.look.margin;
        let mut held = Vec::new();
        take_held(&mut all, &mut held);
        for i in &mut all {
            out.root(i, screen, m);
        }
        // What the player carries covers what a tip would tell about.
        if held.is_empty() {
            out.tip(&mut all, &g.look, screen);
        }
        for i in &mut held {
            out.hang(i, screen, m);
        }
        let (prims, mut hits) = (out.prims, out.hits);
        for h in &mut hits {
            h.rect = h.rect.map(|v| v * s);
        }
        self.hits = hits;
        // A copy made by `each` was named `first`: its first copy has it.
        let gone = |f: &String| !self.hits.iter().any(|h| h.id == *f);
        let menu = self.menu(g);
        if menu && self.focus.as_ref().is_none_or(gone) {
            let first = self.hits.iter().find(|h| h.first && h.click && !h.off);
            let next = first.map(|h| h.id.clone());
            if view.still && next.is_some() && next != self.focus {
                self.focus = next;
                return self.draw(g, values, view);
            }
            self.focus = next;
        }
        prims
    }

    /// Lay the shapes of `draw` over a picture of the world.
    pub fn paint(&self, img: &mut Picture, prims: &[Prim]) {
        let behind = if prims.iter().any(|p| p.more[1] > 0.0) {
            img.blurred()
        } else {
            Default::default()
        };
        paint::draw(
            img,
            prims,
            &Look {
                stage: self,
                behind: &behind,
            },
        );
    }

    /// Does it take the mouse and the keys now: a menu, or a HUD while a
    /// button marked `first` shows ("Play again" when a round is over)?
    pub fn menu(&self, g: &Glass) -> bool {
        g.is_menu() || self.hits.iter().any(|h| h.first && h.click && !h.off)
    }

    /// What the pointer is over among the things that can be clicked.
    pub fn at(&self, p: [f32; 2]) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.click && !h.off && inside(h.rect, p))
    }

    /// Is a click there kept from the world behind?
    pub fn catches(&self, p: [f32; 2]) -> bool {
        self.hits.iter().any(|h| h.catches && inside(h.rect, p))
    }

    /// Move the focus. A slider or choice that has it changes instead when
    /// the way is left or right.
    pub fn go(&mut self, g: &Glass, values: &Values, way: Way) -> Vec<Deed> {
        self.keys = true;
        let here = self
            .focus
            .as_ref()
            .and_then(|f| self.hits.iter().find(|h| h.id == *f && h.click))
            .cloned();
        let Some(h) = here else {
            let next = self
                .hits
                .iter()
                .find(|h| h.first && h.click)
                .or_else(|| self.hits.iter().find(|h| h.click && !h.off));
            self.focus = next.map(|h| h.id.clone());
            return vec![];
        };
        if matches!(way, Way::Left | Way::Right) && matches!(h.what, What::Slider | What::Choice) {
            return self.change(g, values, &h.id, if way == Way::Left { -1.0 } else { 1.0 }, None);
        }
        self.focus = next(&self.hits, &h, way).map(|h| h.id.clone()).or(self.focus.take());
        vec![]
    }

    /// The slider whose track is at a pixel; its name beside the track only
    /// takes the focus.
    pub fn slider_at(&self, p: [f32; 2]) -> Option<String> {
        let h = self.at(p).filter(|h| h.what == What::Slider)?;
        (p[0] >= slider_track(h.rect)[0] - h.rect[3] * 0.4).then(|| h.id.clone())
    }

    /// Click a thing by its id: opens pages, sets values, and says what to
    /// tell the game. `at`: where, for sliders and choices.
    pub fn click(&mut self, g: &Glass, values: &Values, id: &str, at: Option<[f32; 2]>) -> Vec<Deed> {
        let Some(h) = self.hits.iter().find(|h| h.id == id && h.click && !h.off).cloned() else {
            return vec![];
        };
        let name = id.split('.').next().unwrap_or(id);
        let Some(n) = g.find(name) else { return vec![] };
        self.focus = Some(id.into());
        let mut out = Vec::new();
        match n.kind.what {
            What::Toggle => {
                let v = n.get("value").unwrap_or_default().to_string();
                let now = truthy(self.scope(values).get(&v).as_ref());
                self.own.insert(v, Value::Bool(!now));
                out.push(Deed::Change(id.into(), Value::Bool(!now)));
            }
            What::Slider | What::Choice => {
                let by = at.map_or(1.0, |p| if p[0] < h.rect[0] + h.rect[2] * 0.66 { -1.0 } else { 1.0 });
                return self.change(g, values, id, by, at);
            }
            What::Input => {}
            _ => {
                if let Some((k, v)) = n.get("set").and_then(|s| s.split_once(':')) {
                    let v = data::fill(v, &|x| self.scope(values).get(x));
                    let v = v
                        .parse::<f64>()
                        .ok()
                        .and_then(serde_json::Number::from_f64)
                        .map_or(Value::String(v), Value::Number);
                    self.own.insert(k.into(), v);
                }
                match n.get("go") {
                    Some("back") => self.back(),
                    Some(p) => {
                        let now = self.page(g, values).map(|p| p.name.clone()).unwrap_or_default();
                        if now != p {
                            let mut before = self.before();
                            before.push(now);
                            self.own.insert(BEFORE.into(), before.into());
                            self.own.insert("page".into(), p.into());
                            self.focus = g.pages.iter().find(|x| x.name == p).and_then(|x| first_of(&x.nodes));
                            self.keys = true;
                        }
                    }
                    None => {}
                }
                out.push(Deed::Click(id.into()));
            }
        }
        out
    }

    fn scope<'a>(&'a self, values: &'a Values) -> Scope<'a> {
        Scope {
            game: values,
            own: &self.own,
            entry: None,
        }
    }

    /// To the page before; the first page stays.
    pub fn back(&mut self) {
        let mut before = self.before();
        if let Some(p) = before.pop() {
            self.own.insert("page".into(), p.into());
            self.own.insert(BEFORE.into(), before.into());
            self.focus = None;
        }
    }

    /// Esc, or the back button of a controller: clicks the thing with the
    /// key Esc or a button called `close`, else goes back a page. None: it
    /// is not for this screen.
    pub fn escape(&mut self, g: &Glass, values: &Values) -> Option<Vec<Deed>> {
        let esc = |k: &str| k.eq_ignore_ascii_case("esc") || k.eq_ignore_ascii_case("escape");
        let mut hits = self.hits.iter().filter(|h| h.click && !h.off);
        let id = hits.find(|h| esc(&h.key) || h.id == "close").map(|h| h.id.clone());
        match id {
            Some(id) => Some(self.click(g, values, &id, None)),
            None if self.deep() => {
                self.back();
                Some(vec![])
            }
            None => None,
        }
    }

    /// Is there a page to go back to?
    pub fn deep(&self) -> bool {
        !self.before().is_empty()
    }

    fn before(&self) -> Vec<String> {
        let list = self.own.get(BEFORE).and_then(|v| v.as_array());
        list.map_or(vec![], |a| a.iter().filter_map(|v| Some(v.as_str()?.to_string())).collect())
    }

    /// The thing a key clicks (`key=Esc`), if it shows.
    pub fn key(&self, name: &str) -> Option<&Hit> {
        self.hits
            .iter()
            .find(|h| h.click && !h.off && !h.key.is_empty() && h.key.eq_ignore_ascii_case(name))
    }

    /// A slider or choice moved by steps, or a slider to where the pointer is.
    fn change(&mut self, g: &Glass, values: &Values, id: &str, by: f64, at: Option<[f32; 2]>) -> Vec<Deed> {
        let Some(n) = g.find(id.split('.').next().unwrap_or(id)) else {
            return vec![];
        };
        let Some(h) = self.hits.iter().find(|h| h.id == id).cloned() else {
            return vec![];
        };
        let v = n.get("value").unwrap_or_default().to_string();
        let scope = self.scope(values);
        let new = if n.kind.what == What::Choice {
            let all: Vec<&str> = n.get("options").unwrap_or_default().split('|').collect();
            let now = scope.get(&v).map(|v| plain(&v)).unwrap_or_default();
            let i = all.iter().position(|o| *o == now).unwrap_or(0) as i64 + by as i64;
            Value::from(all[i.rem_euclid(all.len() as i64) as usize])
        } else {
            let lo = n.get("min").and_then(|m| scope.num(m)).unwrap_or(0.0);
            let hi = n.get("max").map_or(100.0, |m| scope.num(m).unwrap_or(100.0));
            let step = n.num("step").map_or((hi - lo) / 20.0, |s| s as f64).max(1e-6);
            let now = scope.num(&v).unwrap_or(lo);
            let x = match at {
                Some(p) => {
                    let track = slider_track(h.rect);
                    lo + (hi - lo) * ((p[0] - track[0]) / track[2]).clamp(0.0, 1.0) as f64
                }
                None => now + by * step,
            };
            let x = (lo + ((x - lo) / step).round() * step).clamp(lo, hi);
            Value::from((x * 1e4).round() / 1e4)
        };
        self.own.insert(v, new.clone());
        vec![Deed::Change(id.into(), new)]
    }
}

/// Where the track of a slider is in its box.
fn slider_track(r: [f32; 4]) -> [f32; 4] {
    let w = r[2] * 0.4;
    let end = r[3] * 0.4;
    [r[0] + r[2] - w - end, r[1], w, r[3]]
}

fn inside(r: [f32; 4], p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[1] >= r[1] && p[0] < r[0] + r[2] && p[1] < r[1] + r[3]
}

/// Is anything marked `first`?
pub(crate) fn has_first(g: &Glass) -> bool {
    first_of(&g.nodes).is_some() || g.pages.iter().any(|p| first_of(&p.nodes).is_some())
}

fn first_of(nodes: &[Node]) -> Option<String> {
    nodes
        .iter()
        .find_map(|n| if n.has("first") { Some(n.id.clone()) } else { first_of(&n.kids) })
}

/// The thing the focus goes to: the nearest that way, straight ahead first;
/// from the last one round to the far side.
pub fn next<'a>(hits: &'a [Hit], h: &Hit, way: Way) -> Option<&'a Hit> {
    if let Some(id) = &h.ways[way as usize]
        && let Some(t) = hits.iter().find(|t| t.id == *id && t.click && !t.off)
    {
        return Some(t);
    }
    let others: Vec<&Hit> = hits.iter().filter(|t| t.click && !t.off && t.id != h.id).collect();
    let rects: Vec<_> = others.iter().map(|t| t.rect).collect();
    nearest(h.rect, &rects, way).map(|i| others[i])
}

/// Which of the boxes (left, top, width, height) is next from `here`.
pub fn nearest(here: [f32; 4], others: &[[f32; 4]], way: Way) -> Option<usize> {
    let mid = |r: &[f32; 4]| (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
    let (cx, cy) = mid(&here);
    let far = |t: &[f32; 4], wrap: bool| {
        let (x, y) = mid(t);
        // Ahead, and how far to the side of what it lines up with.
        let (ahead, side) = match way {
            Way::Up => (cy - y, gap(here[0], here[2], t[0], t[2])),
            Way::Down => (y - cy, gap(here[0], here[2], t[0], t[2])),
            Way::Left => (cx - x, gap(here[1], here[3], t[1], t[3])),
            Way::Right => (x - cx, gap(here[1], here[3], t[1], t[3])),
        };
        let off = match way {
            Way::Up | Way::Down => (x - cx).abs(),
            _ => (y - cy).abs(),
        };
        if wrap {
            return (ahead < -1.0 && side <= 0.0).then_some(ahead + off * 0.01);
        }
        (ahead > 1.0).then_some(ahead + side.max(0.0) * 3.0 + off * 0.05)
    };
    let best = |wrap: bool| {
        let all = others.iter().enumerate();
        all.filter_map(|(i, t)| Some((far(t, wrap)?, i)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|x| x.1)
    };
    best(false).or_else(|| best(true))
}

/// Room between two stretches; 0 or less: they overlap.
fn gap(a: f32, aw: f32, b: f32, bw: f32) -> f32 {
    (b - (a + aw)).max(a - (b + bw)).max(0.0)
}

struct Expand<'s, 'a> {
    stage: &'s mut Stage,
    look: &'a crate::lang::Look,
    view: &'a View,
    dt: f32,
    used: &'s mut HashSet<String>,
    focusing: bool,
    /// Inside something with a ground of its own.
    ground: bool,
}

/// The style of a thing in its states: from the look's rules for its kind,
/// for that kind with a class, for the class, then its own line. `open`: it
/// stands right on the world, not on a panel, and has the class `open` too.
pub(crate) fn styled(look: &crate::lang::Look, n: &Node, states: &[State], open: bool) -> Style {
    let mut out = Style::default();
    // The class written last, how many classes, how near the kind.
    let rank = |on: &str| {
        let mut parts = on.split('.');
        let kind = parts.next().unwrap_or("");
        // Every class it names must be there; more of them count more.
        let mut c = (0, 0);
        for class in parts {
            let at = match class {
                "open" if open => 1,
                class => n.classes.iter().position(|x| x[1..] == *class)? + 2,
            };
            c = (c.0.max(at), c.1 + 1);
        }
        let k = match kind {
            "" => 0,
            k if k == n.kind.name => 2,
            k if k == n.kind.from => 1,
            _ => return None,
        };
        // `text.open` is less than what `title` says of itself.
        Some(if c.0 == 1 {
            ((0, 0), k, 1)
        } else if c.1 == 0 {
            ((0, 0), k, 0)
        } else {
            (c, k, 0)
        })
    };
    let mut mine: Vec<_> = look.rules.iter().filter_map(|r| Some((rank(&r.on)?, r))).collect();
    mine.sort_by_key(|m| m.0);
    for r in mine.iter().filter(|m| m.1.state == State::Plain) {
        out.over(&r.1.style);
    }
    // A colour the screen gives an icon itself beats the look's colour for
    // icons in general.
    if n.kind.name == "icon" && n.style.color.is_some() && n.style.icon_color.is_none() {
        out.icon_color = None;
    }
    out.over(&n.style);
    for s in states {
        for r in mine.iter().filter(|m| m.1.state == *s) {
            out.over(&r.1.style);
        }
    }
    out
}

impl<'a> Expand<'_, 'a> {
    #[allow(clippy::too_many_arguments)]
    fn kids(&mut self, nodes: &'a [Node], scope: &Scope, path: &str, delay: f32, parent: Option<(&Node, &Style)>, out: &mut Vec<Inst<'a>>) {
        let stagger = parent.and_then(|p| p.0.num("stagger")).unwrap_or(0.0);
        let mut k = 0;
        for n in nodes {
            let mut one = |me: &mut Self, scope: &Scope, tail: &str, out: &mut Vec<Inst<'a>>| {
                let d = delay + stagger * k as f32;
                if let Some(i) = me.one(n, scope, path, tail, d, parent.map(|p| p.1)) {
                    out.push(i);
                    k += 1;
                }
            };
            match n.get("each") {
                Some(e) => {
                    let Some(Value::Array(list)) = scope.get(e) else { continue };
                    for (i, v) in list.iter().take(crate::lang::MAX_EACH).enumerate() {
                        let entry = Entry {
                            name: n.get("as").unwrap_or("it"),
                            value: v,
                            i: i + 1,
                            outer: scope.entry,
                        };
                        let s = Scope {
                            game: scope.game,
                            own: scope.own,
                            entry: Some(&entry),
                        };
                        one(self, &s, &format!(".{}", i + 1), out);
                    }
                }
                None => one(self, scope, "", out),
            }
        }
    }

    fn one(&mut self, n: &'a Node, scope: &Scope, path: &str, tail: &str, delay: f32, parent: Option<&Style>) -> Option<Inst<'a>> {
        let now = self.view.time;
        // Copies inside copies carry every number.
        let outer: String = path.rsplit('/').next().unwrap_or("").to_string();
        let key = format!("{}{outer}{tail}", n.id);
        let memo_key = if n.twin {
            format!("{path}{key}@{}", n.line)
        } else {
            format!("{path}{key}")
        };
        let holds = |k: &str| n.get(k).and_then(|c| Cond::parse(c).ok()).map(|c| c.holds(scope));
        let shown = holds("if").unwrap_or(true);
        let still = self.view.still;
        let known = self.stage.memos.contains_key(&memo_key);
        if !shown && (!known || still) {
            return None;
        }
        let focus = self.focusing && self.stage.focus.as_deref() == Some(&key);
        let m = self.stage.memos.entry(memo_key.clone()).or_insert_with(|| Memo {
            born: now,
            gone: None,
            mix: [0.0; 4],
            shown: None,
            ghost: 0.0,
            ghost_hold: 0.0,
            seen: None,
            reacted: -1e9,
            counts: HashMap::new(),
        });
        let two = |k: &str| {
            n.get(k).map(|v| {
                let (a, b) = v.split_once(',').unwrap_or((v, "0.3"));
                (a, b.parse::<f32>().unwrap_or(0.3).max(0.001))
            })
        };
        let mut come = None;
        if shown {
            if m.gone.take().is_some() {
                m.born = now;
            }
            if let Some((how, secs)) = two("enter") {
                let t = ((now - m.born) as f32 - n.num("delay").unwrap_or(0.0) - delay) / secs;
                if !still && t < 1.0 {
                    come = Some((t.max(0.0), how));
                }
            } else if delay > 0.0 && !still && ((now - m.born) as f32) < delay {
                come = Some((0.0, "fade"));
            }
        } else {
            let gone = *m.gone.get_or_insert(now);
            let (how, secs) = two("leave")?;
            let t = (now - gone) as f32 / secs;
            if t >= 1.0 {
                return None;
            }
            come = Some((1.0 - t, how));
        }
        self.used.insert(memo_key);
        let mut on = holds("on").unwrap_or(false);
        if n.kind.name == "tab"
            && !n.has("on")
            && let Some((k, v)) = n.get("set").and_then(|s| s.split_once(':'))
        {
            on = scope.get(k).map(|x| plain(&x)) == Some(data::fill(v, &|x| scope.get(x)));
        }
        let off = holds("off").unwrap_or(false);
        let value = n.get("value").and_then(|v| scope.get(v));
        let item = (n.kind.what == What::Slot).then(|| value.clone().unwrap_or(Value::Null));
        if let Some(i) = &item {
            on |= i.get("on").is_some_and(|v| truthy(Some(v)));
        }
        if n.kind.what == What::Toggle {
            on |= truthy(value.as_ref());
        }
        let click = matches!(n.kind.what, What::Button | What::Toggle | What::Slider | What::Choice | What::Input) || n.has("click");
        let press = focus && self.view.down && self.view.pointer.is_some();
        // Each state comes and goes at its own time.
        let open = !self.ground;
        let base = styled(self.look, n, &[], open);
        let ease = base.ease.unwrap_or(0.12);
        // A switch shows itself whether it is on.
        let lit = on && n.kind.what != What::Toggle;
        for (i, want) in [lit, focus && !off, press, off].into_iter().enumerate() {
            let want = want as i32 as f32;
            let x = &mut m.mix[i];
            if still || !known || ease <= 0.0 {
                *x = want;
            } else {
                let step = self.dt / ease;
                *x = if want > *x { (*x + step).min(want) } else { (*x - step).max(want) };
            }
        }
        let mix = m.mix;
        // Numbers and bars run after their value.
        let run = |x: &mut f64, to: f64, rate: f32| {
            if still || !known {
                *x = to;
            } else {
                *x += (to - *x) * (1.0 - (-(rate * self.dt) as f64).exp());
            }
        };
        let (mut fill, mut ghost) = (0.0, 0.0);
        if matches!(n.kind.what, What::Bar | What::Ring | What::Slider) {
            let hi = n.get("max").map_or(100.0, |m| scope.num(m).unwrap_or(100.0));
            let lo = n.get("min").and_then(|m| scope.num(m)).unwrap_or(0.0);
            let v = match &value {
                Some(Value::String(s)) => s.parse().unwrap_or(0.0),
                Some(v) => v.as_f64().unwrap_or(0.0),
                None => 0.0,
            };
            let f = if hi > lo { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
            let old = m.shown.unwrap_or(f);
            let mut x = old;
            run(&mut x, f, 18.0);
            m.shown = Some(x);
            // What was just lost stays a moment, then runs after.
            if m.ghost < f || still || !known {
                m.ghost = f;
                m.ghost_hold = now;
            } else if f < old - 1e-4 {
                m.ghost_hold = now + 0.35;
            } else if now > m.ghost_hold {
                let mut g = m.ghost;
                run(&mut g, f, 7.0);
                m.ghost = g;
            }
            (fill, ghost) = (x as f32, m.ghost.max(x) as f32);
        }
        let mut react = None;
        if let Some((v, how)) = n.get("react").and_then(|r| r.split_once(',')) {
            let v = scope.get(v);
            if m.seen.is_some() && m.seen != v {
                m.reacted = now;
            }
            m.seen = Some(v.unwrap_or(Value::Null));
            let t = (now - m.reacted) as f32 / 0.4;
            if (0.0..1.0).contains(&t) && !still {
                react = Some((t, how));
            }
        }
        let count = n.has("count");
        let counts = &mut m.counts;
        let mut moved = HashMap::new();
        if count {
            for name in data::names(&n.text) {
                if let Some(v) = scope.num(&name) {
                    let x = counts.entry(name.clone()).or_insert(v);
                    let far = v - *x;
                    run(x, v, 10.0);
                    if far.abs() < 0.6 {
                        *x = v;
                    }
                    moved.insert(name, if v.fract() == 0.0 { x.round() } else { *x });
                }
            }
        }
        let age = (now - m.born) as f32;
        let get = |name: &str| match moved.get(name) {
            Some(x) => Some(Value::from(*x)),
            None => scope.get(name),
        };
        let look = self.look;
        let (mut text, inks) = data::coloured(&data::fill(&n.text, &get), &|c| match crate::style::ink(c, &look.colours) {
            Ok(crate::style::Ink::Plain(c)) => Some(c),
            _ => None,
        });
        // From plain through each state it is partly in.
        let mut style = base;
        let mut have: Vec<State> = Vec::new();
        for (i, st) in [State::On, State::Focus, State::Press, State::Off].into_iter().enumerate() {
            if mix[i] > 0.0 {
                have.push(st);
                let to = styled(self.look, n, &have, open);
                style = Style::between(&style, &to, ease_out(mix[i]));
            }
        }
        style.resolve(&|n| hex(get(n)?.as_str()?.strip_prefix('#')?));
        for (k, v) in &n.sizes {
            // A value that is not there yet, or no number, sets nothing.
            let v = data::fill(v, &get);
            let v = match v.split_once('%') {
                Some((v, _)) => v.trim().parse().map(|v: f32| format!("{}%", v.clamp(0.0, 400.0))),
                None => v.trim().parse().map(|v: f32| v.clamp(0.0, 8000.0).to_string()),
            };
            if let Ok(v) = v {
                let _ = style.set(k, &v, &look.colours);
            }
        }
        if style.color.is_none()
            && let Some(p) = parent
        {
            style.color = p.color.clone();
        }
        if style.upper == Some(true) {
            text = text.to_uppercase();
        }
        if let Some((t, "type")) = come {
            let k = (text.chars().count() as f32 * t) as usize;
            text = text.chars().take(k).collect();
        }
        let mut inst = Inst {
            node: n,
            key,
            text,
            inks,
            kids: vec![],
            words: None,
            icon: n.get("icon").map(|i| data::fill(i, &get)).filter(|i| !i.is_empty()),
            come,
            delay,
            age,
            react,
            on,
            off,
            click,
            fill,
            ghost,
            item,
            value,
            tip: n.get("tip").map(|t| data::fill(t, &get)).unwrap_or_default(),
            cap: n.get("key").map(|t| data::fill(t, &get)).unwrap_or_default(),
            want: [0.0; 2],
            nudge: ["x", "y"].map(|k| data::fill(n.get(k)?, &get).trim().parse().ok().filter(|v: &f32| v.is_finite())),
            style,
        };
        let deeper = delay
            + if come.is_some() || n.has("enter") {
                n.num("delay").unwrap_or(0.0)
            } else {
                0.0
            };
        let tail_path = if tail.is_empty() {
            path.to_string()
        } else {
            format!("{path}{tail}")
        };
        let style = inst.style.clone();
        let mut kids = Vec::new();
        let before = self.ground;
        self.ground |= matches!(n.kind.name, "panel" | "card" | "plate" | "button" | "tab");
        self.kids(&n.kids, scope, &tail_path, deeper, Some((n, &style)), &mut kids);
        self.ground = before;
        inst.kids = kids;
        Some(inst)
    }
}

/// Which way a box lays its children out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    Down,
    Across,
    Grid(usize),
    Over,
}

/// A thing in a row, column or grid, moved from its place by `x` and `y`;
/// the others stay where they are.
fn moved(i: &Inst, r: [f32; 4]) -> [f32; 4] {
    [r[0] + i.nudge[0].unwrap_or(0.0), r[1] + i.nudge[1].unwrap_or(0.0), r[2], r[3]]
}

fn flow(n: &Node) -> Flow {
    match n.kind.name {
        "row" | "plate" | "button" | "tab" => Flow::Across,
        "grid" => Flow::Grid(n.num("cols").unwrap_or(4.0).max(1.0) as usize),
        "stack" => Flow::Over,
        _ => Flow::Down,
    }
}

/// A dark and a light world to lay a see-through box over.
const WORLDS: [[f32; 3]; 2] = [[0.15; 3], [0.78; 3]];

struct Out<'a> {
    stage: &'a mut Stage,
    prims: Vec<Prim>,
    hits: Vec<Hit>,
    /// Pixels to a unit.
    s: f32,
    view: &'a View,
    /// The box being filled, among the hits.
    within: Option<usize>,
    /// The colour behind what is drawn now, over a dark and over a light world;
    /// none where nothing but the world is there.
    ground: Option<[[f32; 3]; 2]>,
}

fn place_of(at: &str) -> (f32, f32) {
    let y = if at.starts_with("top") {
        0.0
    } else if at.starts_with("bottom") {
        1.0
    } else {
        0.5
    };
    let x = if at.ends_with("left") {
        0.0
    } else if at.ends_with("right") {
        1.0
    } else {
        0.5
    };
    (x, y)
}

impl Out<'_> {
    fn font(&self, st: &Style) -> crate::font::Font {
        let f = &self.stage.fonts;
        st.font.as_deref().and_then(|n| f.find(n)).or_else(|| f.find("barlow")).unwrap()
    }

    fn words<'w>(&self, i: &'w mut Inst, width: f32) -> &'w Words {
        // Lines made for a wider room stay as they are while they fit: a box
        // shrinks to its longest line, and rounding must not break it again.
        let fresh = i.words.as_ref().is_some_and(|w| {
            w.0 == width || (w.1.width <= width + 0.01 && (width <= w.0 || w.1.lines.len() == i.text.matches('\n').count() + 1))
        });
        if !fresh {
            let st = &i.style;
            let font = self.font(st);
            let (track, lead) = (st.track.unwrap_or(0.0), st.lead.unwrap_or(1.3));
            let fonts = &self.stage.fonts;
            let mut size = st.size.unwrap_or(28.0);
            // A word that does not fit makes the letters smaller; it is not
            // broken unless it would become too small to read.
            if width < 1e5 {
                let words = i.text.split_whitespace().collect::<Vec<_>>().join("\n");
                let long = fonts.lay(&words, font, size, track, lead, 1e6).width;
                if long > width {
                    size *= (width / long * 0.995).max(0.4);
                }
            }
            let w = fonts.lay(&i.text, font, size, track, lead, width);
            i.words = Some((width, w));
        }
        &i.words.as_ref().unwrap().1
    }

    /// Room it wants in a space `max` wide (units), edges included.
    fn measure(&mut self, i: &mut Inst, parent: [f32; 2], max: f32) -> [f32; 2] {
        let st = i.style.clone();
        let pad = st.pad.unwrap_or([0.0; 4]);
        let (px, py) = (pad[0] + pad[2], pad[1] + pad[3]);
        let fixed_w = st.w.map(|w| w.of(parent[0]));
        let cap = st.max_w.unwrap_or(f32::MAX);
        let room = (fixed_w.unwrap_or(max).min(cap) - px).max(1.0);
        let size = st.size.unwrap_or(28.0);
        let icon = i.icon.as_ref().map_or(0.0, |_| st.icon_size.unwrap_or(size));
        let gap = st.gap.unwrap_or(0.0);
        let what = i.node.kind.what;
        let mut inner = match what {
            What::Text | What::Button | What::Toggle | What::Slider | What::Choice | What::Input | What::Key if i.kids.is_empty() => {
                let side = if icon > 0.0 {
                    icon + if i.text.is_empty() { 0.0 } else { gap.max(size * 0.4) }
                } else {
                    0.0
                };
                let key = if i.cap.is_empty() {
                    0.0
                } else {
                    let k = &i.cap;
                    size * (1.0 + k.chars().count() as f32 * 0.5) + gap.max(size * 0.4)
                };
                let ask = match what {
                    What::Text | What::Button => (room - side - key).max(1.0),
                    _ => 1e6,
                };
                let extra = match what {
                    What::Toggle => size * 2.6,
                    What::Slider | What::Choice => size * 9.0,
                    _ => 0.0,
                };
                let w = self.words(i, ask);
                let (ww, wh) = (w.width, w.height);
                [ww + side + key + extra, wh.max(icon)]
            }
            What::Bar => [200.0, 20.0],
            What::Ring => [96.0; 2],
            What::Slot => [72.0; 2],
            What::Icon | What::Picture => [st.icon_size.unwrap_or(size); 2],
            What::Rule => [0.0, st.thick.unwrap_or(2.0)],
            What::Space => [0.0; 2],
            _ => {
                let h = (st.h.map_or(parent[1], |h| h.of(parent[1])) - py).max(0.0);
                self.flow_size(i, [room, h], gap)
            }
        };
        if what == What::Key {
            inner[0] = inner[0].max(inner[1]);
        }
        let w = fixed_w.unwrap_or(inner[0] + px).max(st.min_w.unwrap_or(0.0)).min(cap);
        let h = st.h.map_or(inner[1] + py, |h| h.of(parent[1])).max(st.min_h.unwrap_or(0.0));
        i.want = [w, h];
        i.want
    }

    /// Room the children of a box take together.
    fn flow_size(&mut self, i: &mut Inst, room: [f32; 2], gap: f32) -> [f32; 2] {
        let f = flow(i.node);
        let mut kids: Vec<&mut Inst> = i.kids.iter_mut().filter(|k| !k.node.has("at")).collect();
        let n = kids.len();
        if n == 0 {
            // Only pinned children: as large as the largest.
            let mut m = [0.0f32; 2];
            for k in &mut i.kids {
                let w = self.measure(k, room, room[0]);
                m = [m[0].max(w[0]), m[1].max(w[1])];
            }
            return m;
        }
        match f {
            Flow::Down => {
                let (mut w, mut h) = (0.0f32, gap * (n - 1) as f32);
                for k in kids {
                    let m = self.measure(k, room, room[0]);
                    w = w.max(m[0]);
                    h += m[1];
                }
                [w, h]
            }
            Flow::Across => {
                // Those that do not grow first; the rest share what is left.
                let mut left = room[0] - gap * (n - 1) as f32;
                let (mut w, mut h) = (gap * (n - 1) as f32, 0.0f32);
                let grows: f32 = kids.iter().map(|k| k.style.grow.unwrap_or(0.0)).sum();
                for k in kids.iter_mut().filter(|k| k.style.grow.unwrap_or(0.0) <= 0.0) {
                    let m = self.measure(k, room, left.max(1.0));
                    left -= m[0];
                    w += m[0];
                    h = h.max(m[1]);
                }
                for k in kids.iter_mut().filter(|k| k.style.grow.unwrap_or(0.0) > 0.0) {
                    let share = (left * k.style.grow.unwrap_or(0.0) / grows).max(1.0);
                    let m = self.measure(k, room, share);
                    w += m[0].min(share);
                    h = h.max(m[1]);
                }
                [w, h]
            }
            Flow::Grid(cols) => {
                let cell = (room[0] - gap * (cols - 1) as f32) / cols as f32;
                let (mut w, mut h, mut row) = (0.0f32, 0.0f32, 0.0f32);
                for (j, k) in kids.iter_mut().enumerate() {
                    let m = self.measure(k, [cell, room[1]], cell);
                    w = w.max(m[0]);
                    row = row.max(m[1]);
                    if j % cols == cols - 1 || j == n - 1 {
                        h += row + if j < n - 1 { gap } else { 0.0 };
                        row = 0.0;
                    }
                }
                let c = cols.min(n) as f32;
                [w * c + gap * (c - 1.0), h]
            }
            Flow::Over => {
                let mut m = [0.0f32; 2];
                for k in kids {
                    let w = self.measure(k, room, room[0]);
                    m = [m[0].max(w[0]), m[1].max(w[1])];
                }
                m
            }
        }
    }

    /// Something on the screen itself: pinned to a corner, edge or the middle.
    fn root(&mut self, i: &mut Inst, screen: [f32; 2], margin: f32) {
        self.pinned(i, [0.0, 0.0, screen[0], screen[1]], margin, "center");
    }

    /// Draw a carried thing with its middle at the pointer; without one on
    /// what has the focus (a controller, a still picture), else at its place.
    /// Clicks go through it.
    fn hang(&mut self, i: &mut Inst, screen: [f32; 2], margin: f32) {
        let s = self.s;
        let focus = self.stage.focus.as_ref().filter(|_| self.stage.keys || self.view.still);
        let on = focus.and_then(|f| self.hits.iter().find(|h| h.id == *f && h.click));
        let at = match (self.view.pointer, on) {
            (Some(p), _) => Some([p[0] / s, p[1] / s]),
            // A little lower, so that both can be seen.
            (None, Some(h)) => Some([h.rect[0] + h.rect[2] * 0.7, h.rect[1] + h.rect[3] * 0.7]),
            _ => None,
        };
        if i.node.kind.what == What::Slot {
            // The thing alone, without the slot's ground and edge.
            let st = &mut i.style;
            (st.fill, st.line, st.pattern, st.shadow, st.inner) = (None, None, None, None, None);
            (st.glow, st.double, st.brackets, st.stripe, st.studs) = (None, None, None, None, None);
            st.frost = None;
        }
        self.ground = None;
        let from = self.hits.len();
        match at {
            Some([x, y]) => {
                let [w, h] = self.measure(i, screen, screen[0]);
                self.put(i, [x - w * 0.5, y - h * 0.5, w, h]);
            }
            None if self.view.still => self.root(i, screen, margin),
            // The mouse has left the window.
            None => {}
        }
        for h in &mut self.hits[from..] {
            (h.follow, h.click, h.catches) = (true, false, false);
        }
    }

    fn pinned(&mut self, i: &mut Inst, area: [f32; 4], margin: f32, usual: &str) {
        let [w, h] = self.measure(i, [area[2], area[3]], area[2]);
        let (fx, fy) = place_of(i.node.get("at").unwrap_or(usual));
        let edge = |given: Option<f32>, f: f32, size: f32, area: f32| {
            given.unwrap_or(if size >= area - 0.5 { 0.0 } else { margin * (1.0 - 2.0 * f) })
        };
        let x = area[0] + (area[2] - w) * fx + edge(i.nudge[0], fx, w, area[2]);
        let y = area[1] + (area[3] - h) * fy + edge(i.nudge[1], fy, h, area[3]);
        self.put(i, [x, y, w, h]);
    }

    /// Give the children of a box their places.
    fn lay(&mut self, i: &mut Inst, r: [f32; 4]) {
        let st = &i.style;
        let pad = st.pad.unwrap_or([0.0; 4]);
        let gap = st.gap.unwrap_or(0.0);
        let c = [
            r[0] + pad[0],
            r[1] + pad[1],
            (r[2] - pad[0] - pad[2]).max(0.0),
            (r[3] - pad[1] - pad[3]).max(0.0),
        ];
        let f = flow(i.node);
        let along = st.along.unwrap_or(if i.node.kind.what == What::Button {
            Side::Middle
        } else {
            Side::Start
        });
        let across = st.across.unwrap_or(if f == Flow::Down { Side::Fill } else { Side::Middle });
        let (mut free, mut pinned): (Vec<&mut Inst>, Vec<&mut Inst>) = (Vec::new(), Vec::new());
        for k in &mut i.kids {
            if k.node.has("at") { pinned.push(k) } else { free.push(k) }
        }
        let n = free.len();
        let shift = |s: Side, room: f32| match s {
            Side::Middle => room * 0.5,
            Side::End => room,
            _ => 0.0,
        };
        match f {
            Flow::Over => {
                for k in free {
                    let m = self.measure(k, [c[2], c[3]], c[2]);
                    let w = if k.style.w.is_none() && k.node.kind.what == What::Box {
                        c[2]
                    } else {
                        m[0]
                    };
                    let h = if k.style.h.is_none() && k.node.kind.what == What::Box {
                        c[3]
                    } else {
                        m[1]
                    };
                    self.put(k, moved(k, [c[0] + (c[2] - w) * 0.5, c[1] + (c[3] - h) * 0.5, w, h]));
                }
            }
            Flow::Grid(cols) => {
                let cell = (c[2] - gap * (cols - 1) as f32) / cols as f32;
                let sizes: Vec<[f32; 2]> = free.iter_mut().map(|k| self.measure(k, [cell, c[3]], cell)).collect();
                let mut y = c[1];
                for (row, ks) in free.chunks_mut(cols).enumerate() {
                    let h = (0..ks.len())
                        .map(|j| {
                            let (m, st) = (sizes[row * cols + j], &ks[j].style);
                            if st.w.is_some() && st.h.is_some() {
                                m[1] * (cell / m[0]).min(1.0)
                            } else {
                                m[1]
                            }
                        })
                        .fold(0.0, f32::max);
                    for (j, k) in ks.iter_mut().enumerate() {
                        let mut m = sizes[row * cols + j];
                        if k.style.w.is_some() && m[0] > cell {
                            // Too wide for its cell: smaller, same shape.
                            m = [cell, if k.style.h.is_some() { m[1] * cell / m[0] } else { m[1] }];
                        }
                        let w = if k.style.w.is_some() || k.node.kind.what == What::Slot {
                            m[0]
                        } else {
                            cell
                        };
                        // Things narrower than their cell stand as close as they can.
                        let step = if across == Side::Fill || w >= cell - 0.5 || st.w.is_none() && k.style.w.is_some() {
                            cell.max(w).min(if k.style.w.is_some() { w.max(cell.min(w)) } else { cell })
                        } else {
                            w
                        };
                        let high = if across == Side::Fill { h } else { m[1] };
                        self.put(k, moved(k, [c[0] + (step + gap) * j as f32, y, w, high]));
                    }
                    y += h + gap;
                }
            }
            Flow::Down | Flow::Across => {
                let down = f == Flow::Down;
                let (len, wide) = if down { (c[3], c[2]) } else { (c[2], c[3]) };
                let grows: f32 = free.iter().map(|k| k.style.grow.unwrap_or(0.0)).sum();
                let mut sizes = Vec::with_capacity(n);
                let mut left = len - gap * n.saturating_sub(1) as f32;
                for pass in [false, true] {
                    let before = left;
                    for (j, k) in free.iter_mut().enumerate() {
                        let g = k.style.grow.unwrap_or(0.0);
                        if (g > 0.0) != pass {
                            continue;
                        }
                        let max = if down {
                            c[2]
                        } else if g > 0.0 {
                            (before * g / grows).max(1.0)
                        } else {
                            left.max(1.0)
                        };
                        // What grows down a column: its share is all the height there is.
                        let tall = if down && g > 0.0 { (before * g / grows).max(1.0) } else { c[3] };
                        let m = self.measure(k, [c[2], tall], max);
                        let mut a = if down { m[1] } else { m[0] };
                        if g > 0.0 {
                            a = if down { a.max(0.0) } else { max };
                        }
                        left -= a;
                        sizes.push((j, a, if down { m[0] } else { m[1] }));
                    }
                }
                sizes.sort_by_key(|s| s.0);
                if down && grows > 0.0 && left > 0.0 {
                    for s in &mut sizes {
                        s.1 += left * free[s.0].style.grow.unwrap_or(0.0) / grows;
                    }
                    left = 0.0;
                }
                let (mut p, mut step) = (shift(along, left.max(0.0)), gap);
                if along == Side::Apart && n > 1 {
                    step += left.max(0.0) / (n - 1) as f32;
                } else if along == Side::Apart {
                    p = 0.0;
                }
                for (j, a, b) in sizes {
                    let k = &mut *free[j];
                    let own = if down { k.style.w } else { k.style.h };
                    let stretch = across == Side::Fill
                        && own.is_none()
                        && !matches!(k.node.kind.what, What::Slot | What::Icon | What::Picture | What::Ring | What::Key);
                    // A plain picture or slot in a stretching column stands at its start.
                    let b2 = if stretch { wide } else { b };
                    let q = shift(across, wide - b2);
                    let rect = if down {
                        [c[0] + q, c[1] + p, b2, a]
                    } else {
                        [c[0] + p, c[1] + q, a, b2]
                    };
                    self.put(k, moved(k, rect));
                    p += a + step;
                }
            }
        }
        for k in pinned {
            self.pinned(k, r, 0.0, "center");
        }
    }

    /// A shape with a style's fill: pixels.
    fn shape(&self, r: [f32; 4], st: &Style, i: &Inst) -> Prim {
        let c = st.corner.unwrap_or(PLAIN_BOX);
        let mut p = Prim {
            at: centre(r),
            form: [
                st.turn.unwrap_or(0.0).to_radians(),
                st.lean.unwrap_or(0.0).to_radians().tan(),
                (c.shape | c.which << 4) as f32,
                (c.size * self.s).min(if c.shape == paint::BOX { r[3].min(r[2]) * 0.5 } else { f32::MAX }),
            ],
            soft: [0.0, 0.0, st.rough.unwrap_or(0.0) * self.s, (i.node.line % 97) as f32 * 1.37],
            ..Default::default()
        };
        p.more[3] = i.age;
        p
    }

    fn filled(p: &mut Prim, paint: &Paint) {
        p.fill = paint.three(&|_| None);
        let [_, _, hw, hh] = p.at;
        let a = paint.angle.to_radians();
        let (dx, dy) = (a.sin(), a.cos());
        let l = (dx.abs() * hw + dy.abs() * hh).max(0.01) * 2.0;
        p.run = [dx / l, dy / l, 0.5, if paint.round { -paint.mid.max(0.001) } else { paint.mid }];
    }

    /// Draw a thing and what it holds.
    fn put(&mut self, i: &mut Inst, r: [f32; 4]) {
        let from = self.prims.len();
        let hit_from = self.hits.len();
        let mut st = i.style.clone();
        let s = self.s;
        let px = r.map(|v| v * s);
        let what = i.node.kind.what;
        let behind = self.ground;
        self.ground = self.beneath(&st);
        if !matches!(what, What::Bar | What::Ring | What::Icon | What::Picture | What::Slot) {
            self.legible(&mut st, &mut i.inks);
        }
        // Things without a name of their own count as one with their box,
        // but text and bars are always worth telling.
        let solid = st.fill.is_some() || st.pattern.is_some();
        let color = st.color.as_ref().map_or([1.0; 4], |c| c.three(&|_| None)[1]);
        self.hits.push(Hit {
            id: i.key.clone(),
            kind: i.node.kind.name,
            what,
            rect: r,
            text: match what {
                What::Icon | What::Picture => i.node.get("say").unwrap_or("").to_string(),
                What::Slider => format!("{} {}", i.text, i.value.as_ref().map(plain).unwrap_or_default()),
                What::Choice => format!("{}: {}", i.text, i.value.as_ref().map(plain).unwrap_or_default()),
                What::Button if i.text.is_empty() => label(i),
                _ => i.text.clone(),
            },
            click: i.click,
            off: i.off,
            on: i.on,
            fill: i.fill,
            item: i.item.clone(),
            catches: i.click
                || (solid && !matches!(what, What::Text | What::Icon)) && i.node.kind.name != "veil"
                || i.node.kind.name == "veil" && i.come.is_none(),
            follow: false,
            first: i.node.has("first"),
            font: st.size.unwrap_or(28.0) * s,
            color,
            squeezed: 1.0,
            lines: 1,
            ways: ["up", "down", "left", "right"].map(|w| i.node.get(w).map(|s| s.to_string())),
            hint: i.node.get("hint").unwrap_or("").to_string(),
            letters: i.node.num("letters").unwrap_or(100.0).clamp(1.0, 1000.0) as usize,
            line: i.node.line,
            key: i.cap.clone(),
            edge: match (&st.outline, &st.drop) {
                (Some(o), _) if o.0 >= 2.0 => Some(o.1.three(&|_| None)[0]),
                (_, Some(d)) => Some(d.1.three(&|_| None)[0]),
                _ => None,
            },
            parent: self.within,
            classes: i.node.classes.clone(),
        });
        if !matches!(what, What::Ring | What::Rule | What::Space) {
            self.boxed(i, px, &st);
        }
        self.content(i, r, &st);
        if let Some((_, w)) = &i.words {
            self.hits[hit_from].squeezed = w.size / st.size.unwrap_or(28.0);
            self.hits[hit_from].lines = w.lines.len();
        }
        if matches!(what, What::Box | What::Button) && !i.kids.is_empty() {
            let outer = self.within.replace(hit_from);
            self.lay(i, r);
            self.within = outer;
        }
        self.ground = behind;
        self.move_about(i, r, &st, from, hit_from);
    }

    /// The colour a box leaves behind what stands in it.
    fn beneath(&self, st: &Style) -> Option<[[f32; 3]; 2]> {
        let Some(f) = &st.fill else { return self.ground };
        let [a, c, b] = f.three(&|_| None);
        // One that fades away is there for some of what stands in it only.
        if (a[3] - b[3]).abs().max((c[3] - a[3]).abs()) > 0.3 {
            return None;
        }
        match self.ground {
            // Nearly clear: the world decides, so the look's own colour stays.
            None if c[3] < 0.45 => None,
            g => Some(g.unwrap_or(WORLDS).map(|g| over(c, g))),
        }
    }

    /// Letters keep a colour that reads on what is behind them, whatever the
    /// look and the game chose, unless `readable=no`.
    fn legible(&self, st: &mut Style, inks: &mut [(usize, usize, Rgba)]) {
        if st.readable == Some(false) {
            return;
        }
        let want = wanted(st.size.unwrap_or(28.0) * self.s).1 * 1.2;
        let line = match (&st.outline, &st.drop) {
            (Some(o), _) if o.0 >= 2.0 => Some(o.1.three(&|_| None)[0]),
            (_, Some(d)) => Some(d.1.three(&|_| None)[0]),
            _ => None,
        };
        // Right over the world, letters must at least part from their own edge.
        let Some(ground) = self.ground.or(line.filter(|e| e[3] >= 0.6).map(|e| WORLDS.map(|g| over(e, g)))) else {
            return;
        };
        let edge = line.filter(|e| e[3] > 0.3).map(|e| ground.map(|g| light(over(e, g))));
        let fix = |c: Rgba| match edge {
            Some(e) if (0..2).all(|i| contrast(light(over(c, ground[i])), e[i]) >= want) => c,
            _ => readable(c, &ground, want),
        };
        for k in inks {
            k.2 = fix(k.2);
        }
        if let Some(p) = &mut st.color {
            for ink in &mut p.stops {
                if let Ink::Plain(c) = ink {
                    *c = fix(*c);
                }
            }
        }
    }

    /// The box of a thing: shadow, glow, fill, edge and marks.
    fn boxed(&mut self, i: &Inst, r: [f32; 4], st: &Style) {
        let s = self.s;
        let base = self.shape(r, st, i);
        if let Some(([dx, dy, soft], p)) = &st.shadow {
            let mut q = base;
            q.at[0] += dx * s;
            q.at[1] += dy * s;
            q.soft[0] = soft * s;
            Self::filled(&mut q, p);
            self.prims.push(q);
        }
        if let Some((w, p)) = &st.glow
            && *w > 0.0
        {
            let mut q = base;
            q.soft[0] = w * s;
            Self::filled(&mut q, p);
            self.prims.push(q);
        }
        if st.fill.is_some() || st.line.is_some() || st.pattern.is_some() || st.inner.is_some() || st.frost.is_some() {
            let mut q = base;
            if let Some(f) = &st.fill {
                Self::filled(&mut q, f);
            }
            if let Some((w, p)) = &st.line {
                // A thin bar keeps most of its height for what it shows.
                q.edge[0] = if i.node.kind.what == What::Bar {
                    (w * s).min(r[3] * 0.18)
                } else {
                    w * s
                };
                let c = p.three(&|_| None);
                q.line = [c[0], c[2]];
            }
            if let Some((w, p)) = &st.inner {
                q.edge[1] = w * s;
                q.inner = p.three(&|_| None)[0];
            }
            if let Some((k, size, p)) = &st.pattern {
                q.edge[2] = *k as f32;
                // A gleam's size is seconds, rays' how many there are.
                q.edge[3] = if matches!(k, 9 | 12) { *size } else { size * s };
                q.pattern = p.three(&|_| None)[0];
            }
            q.more[1] = st.frost.unwrap_or(0.0);
            self.prims.push(q);
        }
        if let Some((w, gap, p)) = &st.double
            && *w > 0.0
        {
            let g = gap * s;
            let mut q = self.shape([r[0] + g, r[1] + g, r[2] - g * 2.0, r[3] - g * 2.0], st, i);
            q.form[3] = (q.form[3] - if q.shape() == paint::NOTCH { 0.0 } else { g * 0.6 }).max(0.0);
            q.edge[0] = w * s;
            let c = p.three(&|_| None);
            q.line = [c[0], c[2]];
            self.prims.push(q);
        }
        if let Some((side, w, p)) = &st.stripe
            && *w > 0.0
        {
            // The band is the box itself, cut to one side.
            let mut q = base;
            Self::filled(&mut q, p);
            q.edge[0] = 0.0;
            let w = w * s;
            match side {
                0 => q.part[1] = -q.at[2] + w,
                2 => q.part[0] = q.at[2] - w,
                1 => q.clip[3] = r[1] + w,
                _ => q.clip[1] = r[1] + r[3] - w,
            }
            self.prims.push(q);
        }
        if let Some((l, w, p)) = &st.brackets
            && *w > 0.0
        {
            let (l, w) = (l * s, w * s);
            let c = p.three(&|_| None)[1];
            let (x0, y0, x1, y1) = (r[0], r[1], r[0] + r[2], r[1] + r[3]);
            for b in [
                [x0, y0, l, w],
                [x0, y0, w, l],
                [x1 - l, y0, l, w],
                [x1 - w, y0, w, l],
                [x0, y1 - w, l, w],
                [x0, y1 - l, w, l],
                [x1 - l, y1 - w, l, w],
                [x1 - w, y1 - l, w, l],
            ] {
                self.prims.push(Prim::solid(b, c));
            }
        }
        if let Some((size, p, corners)) = &st.studs
            && *size > 0.0
        {
            let d = size * s;
            let (cx, cy) = (r[0] + r[2] * 0.5, r[1] + r[3] * 0.5);
            let (x1, y1) = (r[0] + r[2], r[1] + r[3]);
            let at = if *corners {
                [[r[0], r[1]], [x1, r[1]], [r[0], y1], [x1, y1]]
            } else {
                [[r[0], cy], [x1, cy], [cx, r[1]], [cx, y1]]
            };
            for a in at.iter().take(if *corners || r[3] > d * 8.0 { 4 } else { 2 }) {
                let mut q = Prim::solid([a[0] - d * 0.5, a[1] - d * 0.5, d, d], paint::CLEAR);
                q.form[2] = paint::DIAMOND as f32;
                Self::filled(&mut q, p);
                self.prims.push(q);
            }
        }
    }

    /// Letters at a place (units), each layer of all letters before the next.
    #[allow(clippy::too_many_arguments)]
    fn letters(
        &mut self,
        w: &Words,
        x: f32,
        y: f32,
        width: f32,
        align: Side,
        st: &Style,
        color: Option<&Paint>,
        inks: &[(usize, usize, Rgba)],
    ) {
        if self.stage.dry {
            return;
        }
        let s = self.s;
        let white = Paint::plain([1.0; 4]);
        let ink = color.or(st.color.as_ref()).unwrap_or(&white);
        let caps = self.stage.fonts.caps(self.font(st)) * w.size;
        let mut base = Vec::with_capacity(w.letters());
        let mut own = Vec::new();
        for (lw, line) in &w.lines {
            let from = match align {
                Side::Middle => (width - lw) * 0.5,
                Side::End => width - lw,
                _ => 0.0,
            };
            for l in line {
                let fonts = self.stage.fonts.clone();
                let Some(c) = self.stage.sheet.cell(&fonts, l.font, l.glyph) else {
                    continue;
                };
                let r = [
                    (x + from + l.x + c.at[0] * w.size) * s,
                    (y + l.y + c.at[1] * w.size) * s,
                    c.at[2] * w.size * s,
                    c.at[3] * w.size * s,
                ];
                let mut p = Prim {
                    at: centre(r),
                    form: [0.0, 0.0, paint::GLYPH as f32, 0.0],
                    part: c.uv,
                    ..Default::default()
                };
                p.more[2] = REACH * w.size * s;
                // The fill runs over the capitals of the line, or along it.
                let foot = (y + l.y) * s;
                let a = ink.angle.to_radians();
                let (dx, dy) = (a.sin() / (lw * s).max(0.01), a.cos() / (caps * s).max(0.01));
                let left = (x + from) * s;
                p.run = [
                    dx,
                    dy,
                    (p.at[0] - left) * dx + (p.at[1] - (foot - caps * s)) * dy,
                    if ink.round { -ink.mid } else { ink.mid },
                ];
                base.push(p);
                if let Some(k) = inks.iter().find(|k| (k.0..k.1).contains(&l.n)) {
                    own.push((base.len() - 1, k.2));
                }
            }
        }
        let most = REACH * w.size * s * 0.92;
        if let Some(([dx, dy, soft], p)) = &st.drop {
            let c = p.three(&|_| None);
            let grow = st.outline.as_ref().map_or(0.0, |o| o.0 * s);
            for b in &base {
                let mut q = *b;
                q.at[0] += dx * s;
                q.at[1] += dy * s;
                q.soft[1] = grow.min(most);
                q.soft[0] = (soft * s).min(most - q.soft[1]);
                q.fill = [c[0]; 3];
                self.prims.push(q);
            }
        }
        if let Some((w, p)) = &st.halo
            && *w > 0.0
        {
            let c = p.three(&|_| None);
            for b in &base {
                let mut q = *b;
                q.soft[0] = (w * s).min(most);
                q.fill = [c[0]; 3];
                self.prims.push(q);
            }
        }
        if let Some((w, p)) = &st.outline
            && *w > 0.0
        {
            let c = p.three(&|_| None);
            for b in &base {
                let mut q = *b;
                q.soft[1] = (w * s).min(most);
                q.fill = c;
                self.prims.push(q);
            }
        }
        let c = ink.three(&|_| None);
        for b in &mut base {
            b.fill = c;
        }
        for (i, c) in own {
            base[i].fill = [c; 3];
        }
        self.prims.extend(base);
    }

    /// An icon in the middle of a square, units.
    fn icon(&mut self, name: &str, cx: f32, cy: f32, size: f32, paint: &Paint, st: &Style) {
        if self.stage.dry {
            return;
        }
        let s = self.s;
        let fonts = self.stage.fonts.clone();
        let Some(ch) = crate::font::icon(name) else { return };
        let Some((f, g)) = fonts.glyph(fonts.icons(), ch) else { return };
        let Some(c) = self.stage.sheet.cell(&fonts, f, g) else { return };
        let (w, h) = (c.at[2] * size * s, c.at[3] * size * s);
        let r = [cx * s - w * 0.5, cy * s - h * 0.5, w, h];
        let mut p = Prim {
            at: centre(r),
            form: [0.0, 0.0, paint::GLYPH as f32, 0.0],
            part: c.uv,
            ..Default::default()
        };
        p.more[2] = REACH * size * s;
        let most = p.more[2] * 0.92;
        Self::filled(&mut p, paint);
        for (soft, grow, off, col) in [
            st.drop.as_ref().map(|(d, c)| (d[2], 0.0, [d[0], d[1]], c)),
            st.halo.as_ref().map(|(w, c)| (*w, 0.0, [0.0; 2], c)),
            st.outline.as_ref().map(|(w, c)| (0.0, *w, [0.0; 2], c)),
        ]
        .into_iter()
        .flatten()
        {
            let mut q = p;
            q.at[0] += off[0] * s;
            q.at[1] += off[1] * s;
            q.soft[0] = (soft * s).min(most);
            q.soft[1] = (grow * s).min(most);
            q.fill = col.three(&|_| None);
            self.prims.push(q);
        }
        self.prims.push(p);
    }

    /// A picture of an item, or the icon of that name when there is none.
    fn picture(&mut self, name: &str, r: [f32; 4], dim: bool, i: &Inst, st: &Style) {
        let s = self.s;
        if let Some(uv) = self.stage.pictures.find(name) {
            // The whole picture, not stretched.
            let (w, h) = (uv[2] - uv[0], uv[3] - uv[1]);
            let k = (r[2] / w).min(r[3] / h);
            let (w, h) = (w * k, h * k);
            let q = [r[0] + (r[2] - w) * 0.5, r[1] + (r[3] - h) * 0.5, w, h].map(|v| v * s);
            let mut p = Prim::solid(q, [1.0, 1.0, 1.0, if dim { 0.3 } else { 1.0 }]);
            p.form[2] = paint::PICTURE as f32;
            p.part = uv;
            self.prims.push(p);
            return;
        }
        let white = Paint::plain([1.0, 1.0, 1.0, 0.92]);
        let mut paint = st.icon_color.clone().or(st.color.clone()).unwrap_or(white);
        if st.icon_color.is_none()
            && let Some(c) = i
                .item
                .as_ref()
                .and_then(|x| x.get("color")?.as_str()?.strip_prefix('#').and_then(hex))
        {
            paint = Paint::plain(c);
        }
        if dim {
            for k in &mut paint.stops {
                if let crate::style::Ink::Plain(c) = k {
                    c[3] *= 0.3;
                }
            }
        }
        let name = if crate::font::icon(name).is_some() { name } else { "question" };
        self.icon(name, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5, r[2].min(r[3]), &paint, st);
    }

    /// A key cap, `h` high (units), its right edge at `x`. Returns its width.
    fn cap(&mut self, key: &str, x: f32, cy: f32, h: f32, st: &Style) -> f32 {
        let font = self.stage.fonts.find("condensed-bold").unwrap();
        let w = self.stage.fonts.lay(key, font, h * 0.72, 0.0, 1.0, 1e6);
        let width = (w.width + h * 0.5).max(h);
        let c = st.color.as_ref().map_or([1.0; 4], |c| c.three(&|_| None)[1]);
        let s = self.s;
        let r = [x - width, cy - h * 0.5, width, h];
        let mut p = Prim::solid(r.map(|v| v * s), [c[0], c[1], c[2], 0.14 * c[3]]);
        p.form[3] = h * 0.2 * s;
        p.edge[0] = (h * 0.06 * s).max(1.0);
        p.line = [[c[0], c[1], c[2], 0.75 * c[3]]; 2];
        self.prims.push(p);
        let own = Style {
            font: Some("condensed-bold".into()),
            ..Default::default()
        };
        self.letters(
            &w,
            r[0],
            cy - w.height * 0.5,
            width,
            Side::Middle,
            &own,
            Some(&Paint::plain(c)),
            &[],
        );
        width
    }

    /// Text, bars, items: what is in a box that holds no others.
    fn content(&mut self, i: &mut Inst, r: [f32; 4], st: &Style) {
        let s = self.s;
        let pad = st.pad.unwrap_or([0.0; 4]);
        let c = [
            r[0] + pad[0],
            r[1] + pad[1],
            (r[2] - pad[0] - pad[2]).max(1.0),
            (r[3] - pad[1] - pad[3]).max(1.0),
        ];
        let size = st.size.unwrap_or(28.0);
        let white = Paint::plain([1.0; 4]);
        let color = st.color.clone().unwrap_or(white.clone());
        let icon_color = st.icon_color.clone().unwrap_or(color.clone());
        let mid = c[1] + c[3] * 0.5;
        match i.node.kind.what {
            What::Text | What::Button | What::Toggle | What::Slider | What::Choice | What::Input if i.kids.is_empty() => {
                let what = i.node.kind.what;
                let gap = st.gap.unwrap_or(0.0).max(size * 0.4);
                let icon = i.icon.as_ref().map_or(0.0, |_| st.icon_size.unwrap_or(size));
                let side = if icon > 0.0 {
                    icon + if i.text.is_empty() { 0.0 } else { gap }
                } else {
                    0.0
                };
                let mut key_w = 0.0;
                if !i.cap.is_empty() {
                    let k = i.cap.clone();
                    key_w = self.cap(&k, c[0] + c[2], mid, size * 1.05, st) + gap;
                }
                let align = st
                    .text_align
                    .unwrap_or(if what == What::Button { Side::Middle } else { Side::Start });
                let mut caret = None;
                if what == What::Input
                    && let Some((t, c)) = self.stage.typed.get(&i.key)
                {
                    (i.text, i.words, caret) = (t.clone(), None, *c);
                    i.inks.clear();
                }
                let hint = what == What::Input && i.text.is_empty();
                if hint {
                    i.text = i.node.get("hint").unwrap_or("").to_string();
                }
                let room = (c[2] - side - key_w).max(1.0);
                let w = self
                    .words(i, if matches!(what, What::Text | What::Button) { room } else { 1e6 })
                    .clone();
                let from = match align {
                    Side::Middle => (c[2] - key_w - side - w.width) * 0.5,
                    Side::End => c[2] - key_w - side - w.width,
                    _ => 0.0,
                };
                if let Some(n) = i.icon.clone() {
                    self.icon(&n, c[0] + from + icon * 0.5, mid, icon, &icon_color, st);
                }
                // An input's own letters are drawn by whoever takes the typing.
                let mut own = st.clone();
                if hint {
                    own.opacity = Some(0.5);
                }
                let faint = hint.then(|| {
                    let mut p = color.clone();
                    for k in &mut p.stops {
                        if let crate::style::Ink::Plain(c) = k {
                            c[3] *= 0.45;
                        }
                    }
                    p
                });
                self.letters(
                    &w,
                    c[0] + side + from,
                    mid - w.height * 0.5,
                    w.width,
                    align,
                    &own,
                    faint.as_ref(),
                    &i.inks,
                );
                if let Some(n) = caret
                    && self.view.time.fract() < 0.6
                {
                    let line = w.lines.first().filter(|_| !hint);
                    let x = line.map_or(0.0, |(end, l)| if n == 0 { 0.0 } else { l.get(n - 1).map_or(*end, |l| l.end) });
                    let mut q = Prim {
                        at: [
                            (c[0] + side + from + x + size * 0.05) * s,
                            mid * s,
                            (size * 0.035 * s).max(0.75),
                            size * 0.55 * s,
                        ],
                        ..Default::default()
                    };
                    Self::filled(&mut q, &color);
                    self.prims.push(q);
                }
                match what {
                    What::Toggle => self.toggle(i, c, size, st),
                    What::Slider => self.slider(i, r, size, st),
                    What::Choice => self.choice(i, c, size, st),
                    _ => {}
                }
            }
            What::Key => {
                let w = self.words(i, 1e6).clone();
                self.letters(&w, c[0], mid - w.height * 0.5, c[2], Side::Middle, st, None, &[]);
            }
            What::Bar => self.bar(i, r, st),
            What::Ring => {
                let d = r[2].min(r[3]) * s;
                let thick = st.thick.unwrap_or(10.0) * s;
                let (start, sweep) = (
                    i.node.num("start").unwrap_or(0.0).to_radians(),
                    i.node.num("sweep").unwrap_or(360.0).to_radians(),
                );
                let pieces = st.pieces.unwrap_or(0.0);
                let at = [(r[0] + r[2] * 0.5) * s, (r[1] + r[3] * 0.5) * s, d * 0.5, d * 0.5];
                let ring = |from: f32, to: f32, grow: f32| Prim {
                    at,
                    form: [0.0, 0.0, paint::RING as f32, 0.0],
                    soft: [grow, 0.0, 0.0, 0.0],
                    part: [start + sweep * from, sweep * (to - from).max(0.0), thick, pieces * (to - from)],
                    ..Default::default()
                };
                if let Some(f) = &st.fill {
                    let mut q = ring(0.0, 1.0, 0.0);
                    Self::filled(&mut q, f);
                    if let Some((w, p)) = &st.line {
                        q.edge[0] = w * s;
                        let c = p.three(&|_| None);
                        q.line = [c[0], c[2]];
                    }
                    self.prims.push(q);
                }
                if i.ghost > i.fill + 0.002
                    && let Some(g) = &st.ghost
                {
                    let mut q = ring(i.fill, i.ghost, 0.0);
                    Self::filled(&mut q, g);
                    self.prims.push(q);
                }
                if i.fill > 0.001 {
                    let full = st.full.clone().unwrap_or(color);
                    if let Some((w, p)) = &st.glow {
                        let mut q = ring(0.0, i.fill, w * s);
                        q.part[3] = 0.0;
                        Self::filled(&mut q, p);
                        self.prims.push(q);
                    }
                    let mut q = ring(0.0, i.fill, 0.0);
                    Self::filled(&mut q, &full);
                    self.prims.push(q);
                }
                if let Some(n) = i.icon.clone() {
                    self.icon(
                        &n,
                        r[0] + r[2] * 0.5,
                        r[1] + r[3] * 0.5,
                        st.icon_size.unwrap_or(r[3] * 0.45),
                        &icon_color,
                        st,
                    );
                } else if !i.text.is_empty() {
                    let w = self.words(i, 1e6).clone();
                    self.letters(&w, r[0], r[1] + r[3] * 0.5 - w.height * 0.5, r[2], Side::Middle, st, None, &[]);
                }
            }
            What::Slot => self.slot(i, r, st),
            What::Icon => {
                let n = i.text.clone();
                let side = st.icon_size.unwrap_or(c[2].min(c[3]));
                self.icon(&n, c[0] + c[2] * 0.5, mid, side, &icon_color, st);
            }
            What::Picture => {
                let n = i.text.clone();
                self.picture(&n, c, false, i, st);
            }
            What::Rule => {
                let paint = st.fill.clone().unwrap_or(color);
                let mut p = Prim::solid(r.map(|v| v * s), paint::CLEAR);
                Self::filled(&mut p, &paint);
                // A rule runs along itself.
                if paint.angle == 0.0 && !paint.round && r[2] > r[3] {
                    p.run = [1.0 / (r[2] * s).max(0.01), 0.0, 0.5, paint.mid];
                }
                self.prims.push(p);
                if let Some((d, paint, _)) = &st.studs {
                    let d = d * s;
                    let (cx, cy) = ((r[0] + r[2] * 0.5) * s, (r[1] + r[3] * 0.5) * s);
                    let mut q = Prim::solid([cx - d * 0.5, cy - d * 0.5, d, d], paint::CLEAR);
                    q.form[2] = paint::DIAMOND as f32;
                    Self::filled(&mut q, paint);
                    self.prims.push(q);
                }
            }
            _ => {}
        }
    }

    fn bar(&mut self, i: &mut Inst, r: [f32; 4], st: &Style) {
        let s = self.s;
        let pad = st.pad.unwrap_or([0.0; 4]).map(|p| p.min(r[3] * 0.22));
        let q = [
            r[0] + pad[0],
            r[1] + pad[1],
            (r[2] - pad[0] - pad[2]).max(1.0),
            (r[3] - pad[1] - pad[3]).max(1.0),
        ]
        .map(|v| v * s);
        let mut p = self.shape(q, st, i);
        if st.corner.is_some_and(|c| c.shape != paint::HEX) {
            p.form[3] = (p.form[3] - pad[0].min(pad[1]) * s * 0.6).max(0.0);
        }
        p.soft[2] = 0.0;
        let back = i.node.has("back");
        let hw = p.at[2] + (p.form[1].abs() * p.at[3]) * 0.0;
        let cut = |p: &mut Prim, a: f32, b: f32| {
            let (a, b) = if back { (1.0 - b, 1.0 - a) } else { (a, b) };
            if a > 0.0 {
                p.part[0] = -hw + 2.0 * hw * a;
            }
            if b < 1.0 {
                p.part[1] = -hw + 2.0 * hw * b;
            }
        };
        let pieces = st.pieces.unwrap_or(0.0);
        if pieces > 1.0 {
            p.part[2] = pieces;
            p.part[3] = st.piece_gap.unwrap_or(4.0) * s;
        }
        if i.ghost > i.fill + 0.002
            && let Some(g) = &st.ghost
        {
            let mut g2 = p;
            Self::filled(&mut g2, g);
            cut(&mut g2, i.fill, i.ghost);
            self.prims.push(g2);
        }
        if i.fill > 0.001 {
            let full = st.full.clone().or(st.color.clone()).unwrap_or(Paint::plain([0.9, 0.25, 0.25, 1.0]));
            let mut f = p;
            Self::filled(&mut f, &full);
            // A lit upper edge: bars read as solid things, not as paint.
            cut(&mut f, 0.0, i.fill);
            self.prims.push(f);
        }
        if !i.text.is_empty() {
            let w = self.words(i, 1e6).clone();
            let align = st.text_align.unwrap_or(Side::Middle);
            let edge = if align == Side::Middle {
                0.0
            } else {
                st.size.unwrap_or(28.0) * 0.5
            };
            self.letters(
                &w,
                r[0] + edge,
                r[1] + (r[3] - w.height) * 0.5,
                r[2] - edge * 2.0,
                align,
                st,
                None,
                &[],
            );
        }
    }

    fn part_paints(&self, st: &Style) -> (Paint, Paint) {
        let c = st.color.clone().unwrap_or(Paint::plain([1.0; 4]));
        let full = st.full.clone().unwrap_or(c.clone());
        let mut faint = c;
        for k in &mut faint.stops {
            if let crate::style::Ink::Plain(c) = k {
                c[3] *= 0.22;
            }
        }
        (full, faint)
    }

    fn toggle(&mut self, i: &Inst, c: [f32; 4], size: f32, st: &Style) {
        let (full, faint) = self.part_paints(st);
        let (h, w) = (size * 0.95, size * 1.8);
        let r = [c[0] + c[2] - w, c[1] + (c[3] - h) * 0.5, w, h];
        let round = st.corner.is_some_and(|c| c.shape == paint::BOX && c.size > 0.0);
        let mut p = Prim::solid(r.map(|v| v * self.s), paint::CLEAR);
        p.form[3] = if round { h * 0.5 * self.s } else { 0.0 };
        Self::filled(&mut p, if i.on { &full } else { &faint });
        self.prims.push(p);
        let d = h * 0.7;
        let x = if i.on { r[0] + w - d - h * 0.15 } else { r[0] + h * 0.15 };
        let mut k = Prim::solid([x, r[1] + h * 0.15, d, d].map(|v| v * self.s), [1.0; 4]);
        k.form[3] = if round { d * 0.5 * self.s } else { 0.0 };
        self.prims.push(k);
    }

    fn slider(&mut self, i: &Inst, r: [f32; 4], size: f32, st: &Style) {
        let (full, faint) = self.part_paints(st);
        let t = slider_track(r);
        let h = size * 0.28;
        let y = r[1] + r[3] * 0.5;
        let s = self.s;
        let round = st.corner.is_some_and(|c| c.shape == paint::BOX && c.size > 0.0);
        for (w, p) in [(t[2], &faint), (t[2] * i.fill, &full)] {
            let mut q = Prim::solid([t[0], y - h * 0.5, w.max(0.01), h].map(|v| v * s), paint::CLEAR);
            q.form[3] = if round { h * 0.5 * s } else { 0.0 };
            Self::filled(&mut q, p);
            self.prims.push(q);
        }
        let d = size * 0.85;
        let mut k = Prim::solid([t[0] + t[2] * i.fill - d * 0.5, y - d * 0.5, d, d].map(|v| v * s), [1.0; 4]);
        k.form[2] = if round { paint::ELLIPSE } else { paint::DIAMOND } as f32;
        k.edge[0] = d * 0.16 * s;
        k.line = full.three(&|_| None).map(|c| [c[0], c[1], c[2], 1.0])[1..].try_into().unwrap();
        self.prims.push(k);
    }

    fn choice(&mut self, i: &Inst, c: [f32; 4], size: f32, st: &Style) {
        let w = size * 9.0;
        let x = c[0] + c[2] - w;
        let y = c[1] + c[3] * 0.5;
        let color = st.color.clone().unwrap_or(Paint::plain([1.0; 4]));
        self.icon("caret-left", x + size * 0.5, y, size * 0.8, &color, st);
        self.icon("caret-right", x + w - size * 0.5, y, size * 0.8, &color, st);
        let t = i.value.as_ref().map(plain).unwrap_or_default();
        let t = if st.upper == Some(true) { t.to_uppercase() } else { t };
        let words = self.stage.fonts.lay(&t, self.font(st), size, st.track.unwrap_or(0.0), 1.2, 1e6);
        self.letters(&words, x, y - words.height * 0.5, w, Side::Middle, st, None, &[]);
    }

    fn slot(&mut self, i: &mut Inst, r: [f32; 4], st: &Style) {
        let s = self.s;
        let item = i.item.clone().unwrap_or(Value::Null);
        let name = item
            .as_str()
            .or_else(|| item.get("icon").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        let num = |k: &str| item.get(k).and_then(|v| v.as_f64());
        let dim = truthy(item.get("dim"));
        if let Some(c) = item.get("color").and_then(|c| c.as_str()?.strip_prefix('#').and_then(hex)) {
            // Rarity: a wash from below and an edge in its colour.
            let mut p = self.shape(r.map(|v| v * s), st, i);
            p.fill = [[c[0], c[1], c[2], 0.0], [c[0], c[1], c[2], 0.12], [c[0], c[1], c[2], 0.5]];
            p.run = [0.0, 1.0 / (r[3] * s), 0.5, 0.45];
            p.edge[0] = 2.0 * s;
            p.line = [[c[0], c[1], c[2], 0.55], c];
            self.prims.push(p);
        }
        if name.is_empty() {
            // An empty slot shows its text or icon, faint.
            if let Some(n) = i.icon.clone() {
                let p = Paint::plain([1.0, 1.0, 1.0, 0.16]);
                self.icon(&n, r[0] + r[2] * 0.5, r[1] + r[3] * 0.5, r[3] * 0.5, &p, &Style::default());
            }
        } else {
            let k = 0.13;
            self.picture(
                &name,
                [r[0] + r[2] * k, r[1] + r[3] * k, r[2] * (1.0 - 2.0 * k), r[3] * (1.0 - 2.0 * k)],
                dim,
                i,
                st,
            );
        }
        let left = match num("cooldown_until") {
            Some(until) => {
                let l = until - self.view.game_time;
                (l > 0.0).then(|| (l / num("cooldown_for").filter(|t| *t > 0.0).unwrap_or(l.max(1e-6)), Some(l)))
            }
            None => num("cooldown").filter(|c| *c > 0.001).map(|c| (c.min(1.0), None)),
        };
        if let Some((share, secs)) = left {
            let share = share.clamp(0.0, 1.0) as f32;
            let q = r.map(|v| v * s);
            let d = (q[2] * q[2] + q[3] * q[3]).sqrt();
            let tau = std::f32::consts::TAU;
            self.prims.push(Prim {
                at: [q[0] + q[2] * 0.5, q[1] + q[3] * 0.5, d * 0.5, d * 0.5],
                form: [0.0, 0.0, paint::RING as f32, 0.0],
                part: [tau * (1.0 - share), tau * share, d * 0.5, 0.0],
                clip: [q[0], q[1], q[0] + q[2], q[1] + q[3]],
                fill: [[0.0, 0.0, 0.0, 0.62]; 3],
                ..Default::default()
            });
            if let Some(l) = secs.filter(|l| *l >= 0.05) {
                let t = if l >= 1.0 {
                    format!("{}", l.ceil() as i64)
                } else {
                    format!("{l:.1}")
                };
                self.tag(&t, r[0], r[1] + r[3] * 0.5, r[2], Side::Middle, r[3] * 0.42);
            }
        }
        let small = (r[3] * 0.27).max(12.0);
        if let Some(n) = num("count").filter(|n| *n > 1.0) {
            self.tag(
                &format!("{}", n as i64),
                r[0],
                r[1] + r[3] - small * 0.62,
                r[2] - r[2] * 0.08,
                Side::End,
                small,
            );
        }
        if !i.cap.is_empty() {
            let k = i.cap.clone();
            self.tag(&k, r[0] + r[2] * 0.08, r[1] + small * 0.62, r[2], Side::Start, small * 0.9);
        }
        if let Some(l) = num("left").filter(|l| *l < 0.999) {
            let l = l.clamp(0.0, 1.0) as f32;
            let b = [r[0] + r[2] * 0.12, r[1] + r[3] * 0.9, r[2] * 0.76, (r[3] * 0.045).max(3.0)];
            self.prims.push(Prim::solid(b.map(|v| v * s), [0.0, 0.0, 0.0, 0.8]));
            let c = crate::style::blend([0.92, 0.25, 0.2, 1.0], [0.4, 0.85, 0.35, 1.0], l);
            self.prims.push(Prim::solid([b[0], b[1], b[2] * l, b[3]].map(|v| v * s), c));
        }
    }

    /// Small text with a dark edge, for counts and keys on pictures.
    fn tag(&mut self, t: &str, x: f32, cy: f32, w: f32, align: Side, size: f32) {
        let st = Style {
            font: Some("condensed-bold".into()),
            outline: Some((size * 0.11, Paint::plain([0.0, 0.0, 0.0, 0.85]))),
            ..Default::default()
        };
        let words = self.stage.fonts.lay(t, self.font(&st), size, 0.0, 1.0, 1e6);
        self.letters(
            &words,
            x,
            cy - words.height * 0.5,
            w,
            align,
            &st,
            Some(&Paint::plain([1.0; 4])),
            &[],
        );
    }

    /// Coming in, going, looping, reacting, growing under the focus: move
    /// everything drawn for this thing at once.
    fn move_about(&mut self, i: &Inst, r: [f32; 4], st: &Style, from: usize, hit_from: usize) {
        let s = self.s;
        let (mut dx, mut dy) = st.shift.map_or((0.0, 0.0), |p| (p[0], p[1]));
        let (mut kx, mut ky) = (st.scale.unwrap_or(1.0), st.scale.unwrap_or(1.0));
        let (mut turn, mut op) = (0.0f32, st.opacity.unwrap_or(1.0));
        let mut clip: Option<[f32; 4]> = None;
        let settled = (dx, dy);
        if let Some((t, how)) = i.come {
            let e = ease_out(t);
            let far = 1.0 - e;
            match how {
                "rise" => dy += 40.0 * far,
                "fall" => dy -= 40.0 * far,
                "left" => dx -= 90.0 * far,
                "right" => dx += 90.0 * far,
                "grow" => (kx, ky) = (kx * (0.85 + 0.15 * e), ky * (0.85 + 0.15 * e)),
                "pop" => {
                    let p = spring(t).max(0.0);
                    (kx, ky) = (kx * (0.5 + 0.5 * p), ky * (0.5 + 0.5 * p));
                }
                "drop" => {
                    let k = 1.0 + 0.9 * (1.0 - t).powi(3);
                    (kx, ky) = (kx * k, ky * k);
                }
                "wipe" => clip = Some([r[0] - 60.0, r[1] - 60.0, r[0] - 60.0 + (r[2] + 120.0) * e, r[1] + r[3] + 60.0]),
                "unfold" => {
                    let (m, h) = (r[1] + r[3] * 0.5, (r[3] * 0.5 + 30.0) * e);
                    clip = Some([r[0] - 60.0, m - h, r[0] + r[2] + 60.0, m + h]);
                }
                _ => {}
            }
            if !matches!(how, "wipe" | "unfold" | "type" | "none") {
                op *= (t * 1.8).min(1.0);
            }
            if t <= 0.0 && how != "none" {
                op = 0.0;
            }
        }
        if let Some((how, secs)) = i.node.get("loop").map(|l| l.split_once(',').unwrap_or((l, "1.2"))) {
            let secs = secs.parse::<f32>().unwrap_or(1.2).max(0.05);
            let w = ((i.age - i.delay).max(0.0) / secs * std::f32::consts::TAU).sin();
            if !self.view.still {
                match how {
                    "pulse" => (kx, ky) = (kx * (1.0 + 0.04 * w), ky * (1.0 + 0.04 * w)),
                    "blink" => op *= 0.65 + 0.35 * w,
                    "bob" => dy += 6.0 * w,
                    "spin" => turn += i.age / secs * std::f32::consts::TAU,
                    "shake" => dx += 2.0 * (i.age * 47.0).sin(),
                    "sway" => turn += 0.05 * w,
                    _ => {}
                }
            }
        }
        if let Some((t, how)) = i.react {
            let k = (1.0 - t) * (1.0 - t);
            match how {
                "shake" => dx += 9.0 * k * (t * 40.0).sin(),
                "punch" => (kx, ky) = (kx * (1.0 + 0.16 * k), ky * (1.0 + 0.16 * k)),
                _ => {
                    for p in &mut self.prims[from..] {
                        for c in p.fill.iter_mut() {
                            for v in &mut c[..3] {
                                *v += (1.0 - *v) * k * 0.8;
                            }
                        }
                    }
                }
            }
        }
        if let Some(c) = clip {
            for p in &mut self.prims[from..] {
                let c = c.map(|v| v * s);
                p.clip = [p.clip[0].max(c[0]), p.clip[1].max(c[1]), p.clip[2].min(c[2]), p.clip[3].min(c[3])];
            }
        }
        if dx == 0.0 && dy == 0.0 && kx == 1.0 && ky == 1.0 && turn == 0.0 && op == 1.0 {
            return;
        }
        let (cx, cy) = ((r[0] + r[2] * 0.5) * s, (r[1] + r[3] * 0.5) * s);
        let k = (kx * ky).sqrt();
        let (sn, cs) = turn.sin_cos();
        for p in &mut self.prims[from..] {
            let (x, y) = ((p.at[0] - cx) * kx, (p.at[1] - cy) * ky);
            p.at = [
                cx + x * cs - y * sn + dx * s,
                cy + x * sn + y * cs + dy * s,
                p.at[2] * kx,
                p.at[3] * ky,
            ];
            p.form[0] += turn;
            p.form[3] *= k;
            for v in &mut p.soft[..3] {
                *v *= k;
            }
            p.edge[0] *= k;
            p.edge[1] *= k;
            if !matches!(p.edge[2] as u32, 9 | 12) {
                p.edge[3] *= k;
            }
            p.more[2] *= k;
            p.run[0] /= kx;
            p.run[1] /= ky;
            p.more[0] *= op;
            match p.shape() {
                paint::GLYPH | paint::PICTURE => {}
                paint::RING => p.part[2] *= k,
                _ => {
                    for j in [0, 1, 3] {
                        p.part[j] *= k;
                    }
                }
            }
            if p.clip[0] > -1e5 || p.clip[2] < 1e5 || p.clip[1] > -1e5 || p.clip[3] < 1e5 {
                p.clip = [
                    cx + (p.clip[0] - cx) * kx + dx * s,
                    cy + (p.clip[1] - cy) * ky + dy * s,
                    cx + (p.clip[2] - cx) * kx + dx * s,
                    cy + (p.clip[3] - cy) * ky + dy * s,
                ];
            }
        }
        // Where it rests is where it is clicked.
        for h in &mut self.hits[hit_from..] {
            h.rect[0] += settled.0;
            h.rect[1] += settled.1;
        }
    }

    /// The box beside what the pointer or the focus is on.
    fn tip(&mut self, all: &mut [Inst], look: &crate::lang::Look, screen: [f32; 2]) -> Option<()> {
        fn find<'x>(all: &'x [Inst], id: &str) -> Option<&'x Inst<'x>> {
            all.iter().find_map(|i| if i.key == id { Some(i) } else { find(&i.kids, id) })
        }
        let id = self.stage.focus.clone()?;
        let i = find(all, &id)?;
        let from_item = i.item.as_ref().and_then(|x| x.get("tip")?.as_str().map(|s| s.to_string()));
        let text = if i.tip.is_empty() { from_item? } else { i.tip.clone() };
        if text.is_empty() {
            return None;
        }
        let hit = self.hits.iter().find(|h| h.id == id)?.rect;
        let rule = |n: &str| {
            let mut s = Style::default();
            for r in look.rules.iter().filter(|r| r.on == n && r.state == State::Plain) {
                s.over(&r.style);
            }
            s
        };
        let mut boxed = rule("panel");
        boxed.over(&rule(".tip"));
        let mut small = rule("text");
        small.over(&rule("small"));
        let mut head = rule("text");
        head.over(&rule("label"));
        let (title, rest) = text.split_once('\n').unwrap_or((&text, ""));
        let lay = |me: &Self, t: &str, st: &Style| {
            let t = if st.upper == Some(true) { t.to_uppercase() } else { t.into() };
            me.stage.fonts.lay(
                &t,
                me.font(st),
                st.size.unwrap_or(24.0),
                st.track.unwrap_or(0.0),
                st.lead.unwrap_or(1.3),
                420.0,
            )
        };
        let (a, b) = (lay(self, title, &head), lay(self, rest, &small));
        let p = boxed.pad.unwrap_or([18.0; 4]).map(|v| v.min(22.0));
        let b_h = if rest.is_empty() { 0.0 } else { b.height + 4.0 };
        let (w, h) = (a.width.max(b.width) + p[0] + p[2], a.height + b_h + p[1] + p[3]);
        let right = hit[0] + hit[2] + 14.0;
        let (x, y) = match self.view.pointer {
            Some(q) => (q[0] / self.s + 22.0, q[1] / self.s + 14.0),
            None if right + w < screen[0] - 12.0 => (right, hit[1]),
            None if hit[0] - w - 14.0 > 12.0 => (hit[0] - w - 14.0, hit[1]),
            None => (hit[0] + hit[2] - w, hit[1] + hit[3] + 8.0),
        };
        let x = x.min(screen[0] - w - 12.0).max(12.0);
        let y = y.min(screen[1] - h - 12.0).max(12.0);
        let node = i.node;
        let color = |s: &Style| s.color.clone();
        let fake = Inst {
            inks: vec![],
            node,
            key: String::new(),
            style: boxed.clone(),
            text: String::new(),
            kids: vec![],
            words: None,
            icon: None,
            come: None,
            delay: 0.0,
            age: 0.0,
            react: None,
            on: false,
            off: false,
            click: false,
            fill: 0.0,
            ghost: 0.0,
            item: None,
            value: None,
            tip: String::new(),
            cap: String::new(),
            want: [0.0; 2],
            nudge: [None; 2],
        };
        self.boxed(&fake, [x, y, w, h].map(|v| v * self.s), &boxed);
        self.letters(&a, x + p[0], y + p[1], a.width, Side::Start, &head, color(&head).as_ref(), &[]);
        self.letters(
            &b,
            x + p[0],
            y + p[1] + a.height + 4.0,
            b.width,
            Side::Start,
            &small,
            color(&small).as_ref(),
            &[],
        );
        Some(())
    }
}

/// The words inside a button made of other things.
fn label(i: &Inst) -> String {
    let mut out = Vec::new();
    fn go(i: &Inst, out: &mut Vec<String>) {
        for k in &i.kids {
            if !k.text.is_empty() && !matches!(k.node.kind.what, What::Icon | What::Picture | What::Key) {
                out.push(k.text.clone());
            }
            go(k, out);
        }
    }
    if let Some(s) = i.node.get("say") {
        return s.into();
    }
    go(i, &mut out);
    out.join(", ")
}
