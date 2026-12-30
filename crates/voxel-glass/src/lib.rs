//! Glass: the engine's language for what is on the screen over the world:
//! menus, HUDs, inventories, dialogue. A screen is text ([`parse`]); a
//! [`Look`] says how every kind of thing is drawn; a [`Stage`] lays a screen
//! out for a player's window, moves it, and says what a click does. What
//! comes out is one kind of flat shape ([`Prim`]), drawn by the game's
//! graphics or, without any, by [`Stage::paint`].
#![allow(clippy::needless_range_loop)]

pub mod data;
pub mod font;
pub mod lang;
pub mod paint;
pub mod report;
pub mod scene;
pub mod style;

pub use data::Values;
pub use font::Fonts;
pub use lang::{Fault, Glass, LANGUAGE, Look, Sort, What, parse, parse_look};
pub use paint::{Picture, Prim};
pub use report::{Note, check};
pub use scene::{Deed, Hit, Stage, View, Way};

macro_rules! texts {
    ($dir:literal, $ext:literal, $($n:literal),* $(,)?) => {
        &[$(($n, include_str!(concat!("../", $dir, "/", $n, ".", $ext)))),*]
    };
}

/// The looks that come with the engine: name, text.
pub const LOOKS: &[(&str, &str)] = texts!(
    "looks",
    "look",
    "plain",
    "ember",
    "neon",
    "tactical",
    "brawl",
    "candy",
    "parchment",
    "blocks",
    "arcade",
    "orbit",
    "comic",
    "royal",
    "dread",
    "ink"
);

/// Ready screens to start from: name, text.
pub const SCREENS: &[(&str, &str)] = texts!(
    "screens",
    "glass",
    "adventure_hud",
    "boss_hud",
    "character_select",
    "cosy_hud",
    "crafting",
    "defeat",
    "dialogue",
    "fighter_hud",
    "bag",
    "inventory",
    "loading",
    "lobby",
    "pause",
    "quest_log",
    "racing_hud",
    "settings",
    "shooter_hud",
    "shop",
    "skill_tree",
    "strategy_hud",
    "survival_hud",
    "title",
    "victory"
);

pub fn builtin_look(name: &str) -> Option<String> {
    LOOKS.iter().find(|l| l.0 == name).map(|l| l.1.to_string())
}

pub fn ready_screen(name: &str) -> Option<&'static str> {
    SCREENS.iter().find(|l| l.0 == name).map(|l| l.1)
}

/// A line of what a look or screen says about itself.
pub fn about(text: &str) -> &str {
    let first = text
        .lines()
        .find(|l| !l.trim().is_empty() && !l.trim().starts_with("//"))
        .unwrap_or("");
    first.split('"').nth(1).unwrap_or("")
}

/// Click a thing on a screen that is not drawn anywhere (a bot's, a test's):
/// `own` holds the page and what the screen set itself, and is changed.
pub fn click(g: &Glass, fonts: &std::sync::Arc<Fonts>, values: &Values, own: &mut Values, id: &str) -> Vec<Deed> {
    let mut s = Stage::new(fonts.clone());
    s.draw(g, values, &View::still(1920.0, 1080.0));
    s.own = std::mem::take(own);
    s.draw(g, values, &View::still(1920.0, 1080.0));
    let out = s.click(g, values, id, None);
    *own = s.own;
    out
}

/// Something a player does on a menu without a pointer (keys or a
/// controller).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Steer {
    /// Nothing: only find out what has the focus.
    Look,
    Go(Way),
    Select,
    Back,
}

/// Does a screen no window shows take the mouse now ([`Stage::menu`])?
pub fn takes_mouse(g: &Glass, fonts: &std::sync::Arc<Fonts>, values: &Values, own: &Values) -> bool {
    if g.is_menu() || !scene::has_first(g) {
        return g.is_menu();
    }
    let mut s = Stage::new(fonts.clone());
    s.dry = true;
    s.own = own.clone();
    s.draw(g, values, &View::still(1920.0, 1080.0));
    s.menu(g)
}

/// Do that on a screen no window shows, as [`click`] does. `focus` is the
/// id that has the focus, and is changed. None: going back is not for this
/// screen.
pub fn steer(
    g: &Glass,
    fonts: &std::sync::Arc<Fonts>,
    values: &Values,
    own: &mut Values,
    focus: &mut Option<String>,
    what: Steer,
) -> Option<Vec<Deed>> {
    let mut s = Stage::new(fonts.clone());
    s.dry = true;
    let view = View::still(1920.0, 1080.0);
    s.draw(g, values, &view);
    s.own = std::mem::take(own);
    s.focus = focus.take();
    s.draw(g, values, &view);
    let out = match what {
        Steer::Look => Some(vec![]),
        Steer::Go(way) => Some(s.go(g, values, way)),
        Steer::Select => {
            let id = s.focus.clone();
            Some(id.map_or(vec![], |f| s.click(g, values, &f, None)))
        }
        Steer::Back => s.escape(g, values),
    };
    // Another page has a first thing of its own.
    s.draw(g, values, &view);
    (*own, *focus) = (s.own, s.focus);
    out
}
