//! What a world's places are, as data: rivers, sites (villages, camps,
//! dungeons) and the roads between them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Places put into the land by rules, everywhere, for ever: rivers and
/// lakes, sites (villages, camps, dungeons...) and roads that join them.
/// They are part of the generated world, so they use none of its edits and
/// look the same on every computer. All lengths are metres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct PlacesSpec<M> {
    /// Rivers that run downhill into each other and end in lakes (or the
    /// sea of a `blocks` world).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rivers: Option<Rivers<M>>,
    /// Kinds of site, most important first: where two would overlap, the
    /// earlier kind stays and the later one looks for another spot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sites: Vec<SiteRule<M>>,
    /// Roads that join the sites, with bridges over rivers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roads: Option<Roads<M>>,
}

/// `[2, 4]`, or `3` for exactly three.
fn least_most<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[u32; 2], D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged, expecting = "expected a whole number, or [least, most]")]
    enum Count {
        One(u32),
        Range([u32; 2]),
    }
    Ok(match Count::deserialize(d)? {
        Count::One(n) => [n, n],
        Count::Range(r) => r,
    })
}

/// Rivers and lakes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct Rivers<M> {
    /// Distance between the points a river runs through, 100 to 5000:
    /// smaller makes more rivers.
    #[serde(default = "river_spacing")]
    pub spacing_m: f32,
    /// How many such points must drain into one before a river shows, 1
    /// (streams everywhere) to 6 (few, larger rivers).
    #[serde(default = "gather")]
    pub gather: u32,
    /// Width at the spring and of a large river, 2 to 60.
    #[serde(default = "river_width")]
    pub width_m: [f32; 2],
    /// Depth in the middle of a large river, 0.5 to 12.
    #[serde(default = "two")]
    pub depth_m: f32,
    /// How much rivers wind, 0 (straight) to 1.
    #[serde(default = "half")]
    pub winding: f32,
    /// How far from the water the land bends down (or up) to meet it, 5
    /// to 100.
    #[serde(default = "valley")]
    pub valley_m: f32,
    /// Radius of a small and a large lake; [0, 0] for none (rivers then
    /// end in a small pool).
    #[serde(default = "lakes")]
    pub lake_radius_m: [f32; 2],
    /// Default "water".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<M>,
    /// Under the water. Default "sand".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bed: Option<M>,
    /// Beside the water; left out: what grows there anyway.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bank: Option<M>,
    #[serde(default = "two")]
    pub bank_width_m: f32,
}

/// Where a site stands to rivers and lakes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NearWater {
    /// On dry land, clear of the water.
    #[default]
    Away,
    /// On the bank: harbours, mills, fishing huts.
    Beside,
}

/// A kind of site: a village, a camp, a ruin, a dungeon.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct SiteRule<M> {
    /// What it is, for finding it again: "village", "dungeon" (a-z, 0-9,
    /// `_`, `-`; not "river", "lake" or "road").
    pub kind: String,
    /// The land is cut in squares this wide, each with at most one site.
    #[serde(default = "site_spacing")]
    pub spacing_m: f32,
    /// Share of the squares that get one, 0 to 1 (fewer when no spot in a
    /// square fits).
    #[serde(default = "onef")]
    pub chance: f32,
    /// Always one exactly here, [x, z] each, whatever the ground (a first
    /// village to start in), besides those of the squares; with `chance` 0
    /// these are all there are. Players start at the first one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<[f32; 2]>,
    /// Only in these biomes (empty: any).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub biomes: Vec<String>,
    /// Not where the ground rises more than this (rise over run).
    #[serde(default = "site_slope")]
    pub max_slope: f32,
    /// Only on ground between these heights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub above_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below_m: Option<f32>,
    #[serde(default)]
    pub water: NearWater,
    /// Radius of the level ground it stands on, 2 to 200.
    #[serde(default = "site_radius")]
    pub radius_m: f32,
    /// Over how far that ground runs out into the land around it.
    #[serde(default = "blend")]
    pub blend_m: f32,
    /// Material of the whole level ground; left out: the biome's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<M>,
    /// Radius of the paved square in the middle, 0 for none.
    #[serde(default)]
    pub square_m: f32,
    /// Default "concrete".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub square: Option<M>,
    /// Paths from the doors of `ring` pieces to the square; left out: none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<M>,
    /// Names are made of one word from each list, joined:
    /// [["Ash", "Oak"], ["ford", "wick"]] gives Ashford, Oakwick... Left
    /// out: made-up village names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<Vec<String>>,
    /// Joined to the roads.
    #[serde(default = "yes")]
    pub road: bool,
    /// What stands there, placed in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Piece>,
    /// Variants: each site takes one that its biome allows and adds its
    /// pieces ("mining village", "farming village").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub styles: Vec<Style>,
    /// Rooms and corridors under the site, with stairs down from its
    /// middle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dungeon: Option<Dungeon<M>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Style {
    pub name: String,
    /// Only in these biomes (empty: any).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub biomes: Vec<String>,
    /// How often it is taken against the others.
    #[serde(default = "onef")]
    pub weight: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<Piece>,
}

/// Which part of a site a piece stands in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// In the very middle (roads end there).
    Centre,
    /// On the square.
    Square,
    /// Around the square: houses.
    #[default]
    Ring,
    /// Near the rim: fences, fields, watch towers.
    Edge,
    /// Anywhere on the level ground.
    Anywhere,
    /// Out over the water's edge: jetties, water wheels (sites with
    /// `water: "beside"` only).
    Waterside,
}

/// Which way a piece's front looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Faces {
    /// To the middle of the site.
    #[default]
    Centre,
    /// Away from it.
    Out,
    /// Any way.
    Any,
}

/// The side of a prefab that is its front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Side {
    /// As the library's prefabs are made.
    #[default]
    #[serde(rename = "+x")]
    PlusX,
    #[serde(rename = "+z")]
    PlusZ,
    #[serde(rename = "-x")]
    MinusX,
    #[serde(rename = "-z")]
    MinusZ,
}

/// Prefabs that stand in a site.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    /// Prefabs of the project; each piece takes one of them.
    pub prefabs: Vec<String>,
    /// How many: at least and at most, or one number.
    #[serde(default = "one_one", deserialize_with = "least_most")]
    pub count: [u32; 2],
    /// Chance that a site has them at all.
    #[serde(default = "onef")]
    pub chance: f32,
    #[serde(default)]
    pub area: Area,
    #[serde(default)]
    pub faces: Faces,
    #[serde(default)]
    pub front: Side,
    /// Free ground kept around it.
    #[serde(default = "gap")]
    pub gap_m: f32,
    /// How deep it sits in the ground (a well, a cellar, foundations).
    #[serde(default)]
    pub sink_m: f32,
    /// A name for scripts to find it by ("shop", "home"); left out: the
    /// prefab's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag: String,
}

/// Rooms and corridors under a site.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct Dungeon<M> {
    /// Rooms on each floor: at least and at most (1 to 40), or one number.
    #[serde(default = "rooms", deserialize_with = "least_most")]
    pub rooms: [u32; 2],
    /// Sides of a room: least and most (3 to 30).
    #[serde(default = "room_size")]
    pub room_m: [f32; 2],
    /// Height of rooms, 2.5 to 12.
    #[serde(default = "room_height")]
    pub height_m: f32,
    /// Width of corridors, 1 to 6.
    #[serde(default = "two")]
    pub corridor_m: f32,
    /// Floors, one under the other, 1 to 6.
    #[serde(default = "one")]
    pub floors: u32,
    /// Ground left above the top floor, 1 to 60.
    #[serde(default = "cover")]
    pub cover_m: f32,
    /// Share of neighbouring rooms joined though there is another way: 0
    /// gives a tree of dead ends, 1 a grid.
    #[serde(default = "loops")]
    pub loops: f32,
    /// Default "rock".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<M>,
    /// Default "concrete".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<M>,
    /// Panels in the ceilings. Default "window", which glows a little; a
    /// project material with more `emission` gives more light.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<M>,
    /// No panels at all: bring a torch.
    #[serde(default)]
    pub dark: bool,
    /// What stands in the rooms.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<RoomPiece>,
}

/// Which rooms of a dungeon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    #[default]
    All,
    /// The room after the stairs from the surface.
    First,
    /// The one farthest from the way in: treasure, a boss.
    Last,
    /// All but the first and the last.
    Middle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Spot {
    /// Against a wall, front to the room.
    #[default]
    Wall,
    Corner,
    Centre,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoomPiece {
    /// Prefabs of the project; each piece takes one of them.
    pub prefabs: Vec<String>,
    /// How many in a room: at least and at most, or one number.
    #[serde(default = "one_one", deserialize_with = "least_most")]
    pub count: [u32; 2],
    /// Chance that a room has them at all.
    #[serde(default = "onef")]
    pub chance: f32,
    #[serde(default)]
    pub rooms: Which,
    #[serde(default)]
    pub spot: Spot,
    #[serde(default)]
    pub front: Side,
    /// A name for scripts to find it by; left out: the prefab's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Network {
    /// Just enough roads to reach every site.
    #[default]
    Few,
    /// More, so there is often a choice of ways.
    Many,
}

/// Roads between sites.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[serde(bound(deserialize = "M: Deserialize<'de>"))]
pub struct Roads<M> {
    /// 1 to 20.
    #[serde(default = "road_width")]
    pub width_m: f32,
    /// Default "dirt".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<M>,
    /// Steepest a road gets (rise over run), 0.03 to 0.5: it winds, cuts
    /// into hills and crosses dips on banks to keep to it.
    #[serde(default = "grade")]
    pub max_grade: f32,
    #[serde(default)]
    pub network: Network,
    /// Sites farther apart than this are not joined; left out: 2.2 times
    /// the widest site spacing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_link_m: Option<f32>,
    /// Deck of bridges. Default "bark".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge: Option<M>,
    /// Height of a bridge over the water, 0.3 to 20.
    #[serde(default = "clearance")]
    pub bridge_height_m: f32,
    /// Bridges get rails.
    #[serde(default = "yes")]
    pub rails: bool,
}

fn river_spacing() -> f32 {
    500.0
}
fn gather() -> u32 {
    2
}
fn river_width() -> [f32; 2] {
    [6.0, 16.0]
}
fn two() -> f32 {
    2.0
}
fn half() -> f32 {
    0.5
}
fn valley() -> f32 {
    30.0
}
fn lakes() -> [f32; 2] {
    [18.0, 45.0]
}
fn site_spacing() -> f32 {
    400.0
}
fn onef() -> f32 {
    1.0
}
fn site_slope() -> f32 {
    0.2
}
fn site_radius() -> f32 {
    30.0
}
fn blend() -> f32 {
    12.0
}
fn yes() -> bool {
    true
}
fn one_one() -> [u32; 2] {
    [1, 1]
}
fn gap() -> f32 {
    1.5
}
fn rooms() -> [u32; 2] {
    [6, 10]
}
fn room_size() -> [f32; 2] {
    [5.0, 9.0]
}
fn room_height() -> f32 {
    3.5
}
fn one() -> u32 {
    1
}
fn cover() -> f32 {
    3.0
}
fn loops() -> f32 {
    0.2
}
fn road_width() -> f32 {
    3.5
}
fn grade() -> f32 {
    0.15
}
fn clearance() -> f32 {
    1.2
}

/// Kinds that rivers and roads answer to.
pub const RESERVED: [&str; 3] = ["river", "lake", "road"];

type Bad = (String, String);

struct Check(String);

impl Check {
    fn range(&self, field: &str, v: f32, lo: f32, hi: f32) -> Result<(), Bad> {
        if v.is_finite() && (lo..=hi).contains(&v) {
            return Ok(());
        }
        Err((format!("{}{field}", self.0), format!("is {v}; must be {lo} to {hi}")))
    }

    fn pair(&self, field: &str, v: [f32; 2], lo: f32, hi: f32) -> Result<(), Bad> {
        self.range(field, v[0], lo, hi)?;
        self.range(field, v[1], lo, hi)?;
        if v[0] > v[1] {
            return self.bad(field, "the first number must not be larger than the second");
        }
        Ok(())
    }

    fn count(&self, field: &str, v: [u32; 2], lo: u32, hi: u32) -> Result<(), Bad> {
        self.pair(field, v.map(|v| v as f32), lo as f32, hi as f32)
    }

    fn bad<T>(&self, field: &str, m: impl Into<String>) -> Result<T, Bad> {
        Err((format!("{}{field}", self.0), m.into()))
    }

    fn biomes(&self, names: &[String], known: &[String]) -> Result<(), Bad> {
        match names.iter().find(|n| !known.contains(n)) {
            Some(n) => self.bad(
                "biomes",
                format!("names a biome that does not exist: '{n}' (there are: {})", known.join(", ")),
            ),
            None => Ok(()),
        }
    }
}

fn check_piece(c: &Check, prefabs: &[String], count: [u32; 2], chance: f32) -> Result<(), Bad> {
    if prefabs.is_empty() || prefabs.len() > 32 {
        return c.bad("prefabs", "needs 1 to 32 prefab names");
    }
    c.count("count", count, 0, 60)?;
    c.range("chance", chance, 0.0, 1.0)
}

fn check_pieces(at: &str, pieces: &[Piece], beside: bool) -> Result<(), Bad> {
    if pieces.len() > 32 {
        return Err((format!("{at}pieces"), "at most 32 entries".into()));
    }
    for (i, p) in pieces.iter().enumerate() {
        let c = Check(format!("{at}pieces[{i}]."));
        check_piece(&c, &p.prefabs, p.count, p.chance)?;
        c.range("gap_m", p.gap_m, 0.0, 50.0)?;
        c.range("sink_m", p.sink_m, 0.0, 30.0)?;
        if p.area == Area::Waterside && !beside {
            return c.bad(
                "area",
                "\"waterside\" needs a site that stands at the water: set the site's `water` to \"beside\"",
            );
        }
    }
    Ok(())
}

impl<M> PlacesSpec<M> {
    /// Problems that make the rules unusable, as (field, message).
    /// `biomes` are the names the world has.
    pub fn check(&self, biomes: &[String]) -> Result<(), Bad> {
        if let Some(r) = &self.rivers {
            let c = Check("rivers.".into());
            c.range("spacing_m", r.spacing_m, 100.0, 5000.0)?;
            c.range("gather", r.gather as f32, 1.0, 6.0)?;
            c.pair("width_m", r.width_m, 2.0, 60.0)?;
            c.range("depth_m", r.depth_m, 0.5, 12.0)?;
            c.range("winding", r.winding, 0.0, 1.0)?;
            c.range("valley_m", r.valley_m, 5.0, 100.0)?;
            c.pair("lake_radius_m", r.lake_radius_m, 0.0, 150.0)?;
            c.range("bank_width_m", r.bank_width_m, 0.0, 30.0)?;
            if r.lake_radius_m[1] + r.valley_m > r.spacing_m * 0.5 {
                return c.bad(
                    "lake_radius_m",
                    "a lake and its valley (valley_m) must fit in half of rivers.spacing_m",
                );
            }
            if r.width_m[1] > r.spacing_m * 0.1 {
                return c.bad("width_m", "at most a tenth of rivers.spacing_m");
            }
        }
        if self.sites.len() > 12 {
            return Err(("sites".into(), "at most 12 kinds of site".into()));
        }
        for (i, s) in self.sites.iter().enumerate() {
            let at = format!("sites[{i}].");
            let c = Check(at.clone());
            let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
            if s.kind.is_empty() || s.kind.len() > 40 || !s.kind.bytes().all(plain) {
                return c.bad("kind", "needs a short name of a-z, 0-9, '_' and '-'");
            }
            if RESERVED.contains(&s.kind.as_str()) {
                return c.bad("kind", format!("'{}' already means the generator's own {}s", s.kind, s.kind));
            }
            if self.sites[..i].iter().any(|o| o.kind == s.kind) {
                return c.bad("kind", format!("'{}' is there twice; give one entry `styles` for variants", s.kind));
            }
            c.range("radius_m", s.radius_m, 2.0, 200.0)?;
            c.range("blend_m", s.blend_m, 1.0, 100.0)?;
            c.range("spacing_m", s.spacing_m, 40.0, 20_000.0)?;
            if s.spacing_m < s.room() * 2.2 {
                return c.bad(
                    "spacing_m",
                    format!(
                        "too close: a site is {:.0} m across with its rim (radius_m + blend_m on each side), so use at least {:.0}",
                        s.room() * 2.0,
                        (s.room() * 2.2).ceil()
                    ),
                );
            }
            c.range("chance", s.chance, 0.0, 1.0)?;
            c.range("max_slope", s.max_slope, 0.0, 5.0)?;
            c.range("square_m", s.square_m, 0.0, s.radius_m)?;
            c.biomes(&s.biomes, biomes)?;
            if s.at.len() > 64 {
                return c.bad("at", "at most 64 fixed sites");
            }
            for (k, p) in s.at.iter().enumerate() {
                c.range(&format!("at[{k}]"), p[0], -1e6, 1e6)?;
                c.range(&format!("at[{k}]"), p[1], -1e6, 1e6)?;
                let near = |o: &[f32; 2]| super::dist(*o, *p) < 2.0 * s.room();
                if s.at[..k].iter().any(near) || s.at[..k].iter().any(|o| s.cell(*o) == s.cell(*p)) {
                    return c.bad(
                        &format!("at[{k}]"),
                        "too close to an earlier fixed site: one fits in each square of spacing_m",
                    );
                }
            }
            for (n, v) in [("above_m", s.above_m), ("below_m", s.below_m)] {
                c.range(n, v.unwrap_or(0.0), -1e5, 1e5)?;
            }
            if s.names.iter().any(|l| l.is_empty()) || s.names.len() > 4 {
                return c.bad("names", "needs 1 to 4 lists, each with a word");
            }
            let beside = s.water == NearWater::Beside;
            if beside && self.rivers.is_none() {
                return c.bad("water", "\"beside\" needs `rivers`");
            }
            check_pieces(&at, &s.pieces, beside)?;
            if s.styles.len() > 32 {
                return c.bad("styles", "at most 32");
            }
            for (k, t) in s.styles.iter().enumerate() {
                let at = format!("{at}styles[{k}].");
                let c = Check(at.clone());
                c.biomes(&t.biomes, biomes)?;
                c.range("weight", t.weight, 0.0, 1000.0)?;
                check_pieces(&at, &t.pieces, beside)?;
            }
            if let Some(d) = &s.dungeon {
                let at = format!("{at}dungeon.");
                let c = Check(at.clone());
                c.count("rooms", d.rooms, 1, 40)?;
                c.pair("room_m", d.room_m, 3.0, 30.0)?;
                c.range("height_m", d.height_m, 2.5, 12.0)?;
                c.range("corridor_m", d.corridor_m, 1.0, 6.0)?;
                if d.corridor_m > d.room_m[0] {
                    return c.bad("corridor_m", "wider than the smallest room (room_m)");
                }
                c.range("floors", d.floors as f32, 1.0, 6.0)?;
                c.range("cover_m", d.cover_m, 1.0, 60.0)?;
                c.range("loops", d.loops, 0.0, 1.0)?;
                if s.radius_m < 6.0 {
                    return c.bad("", "the way down needs a site with radius_m of 6 or more");
                }
                for (k, p) in d.pieces.iter().enumerate() {
                    check_piece(&Check(format!("{at}pieces[{k}].")), &p.prefabs, p.count, p.chance)?;
                }
            }
        }
        if let Some(r) = &self.roads {
            let c = Check("roads.".into());
            c.range("width_m", r.width_m, 1.0, 20.0)?;
            c.range("max_grade", r.max_grade, 0.03, 0.5)?;
            c.range("bridge_height_m", r.bridge_height_m, 0.3, 20.0)?;
            if let Some(m) = r.max_link_m {
                c.range("max_link_m", m, 50.0, 10_000.0)?;
            }
        }
        Ok(())
    }

    /// Every prefab the rules name, with the field that names it.
    pub fn prefabs(&self) -> Vec<(String, &str)> {
        let mut out = Vec::new();
        for (i, s) in self.sites.iter().enumerate() {
            let own = s.pieces.iter().enumerate().map(|(k, p)| (format!("pieces[{k}]"), &p.prefabs));
            let styled = s.styles.iter().enumerate().flat_map(|(j, t)| {
                let named = t.pieces.iter().enumerate();
                named.map(move |(k, p)| (format!("styles[{j}].pieces[{k}]"), &p.prefabs))
            });
            let below = s.dungeon.iter().flat_map(|d| d.pieces.iter().enumerate());
            let below = below.map(|(k, p)| (format!("dungeon.pieces[{k}]"), &p.prefabs));
            for (at, names) in own.chain(styled).chain(below) {
                out.extend(
                    names
                        .iter()
                        .enumerate()
                        .map(|(n, p)| (format!("sites[{i}].{at}.prefabs[{n}]"), p.as_str())),
                );
            }
        }
        out
    }

    /// Change how materials are named. Stops at the first error.
    pub fn map_materials<N, E>(self, mut f: impl FnMut(&str, M) -> Result<N, E>) -> Result<PlacesSpec<N>, E> {
        let mut opt = |at: String, m: Option<M>| m.map(|m| f(&at, m)).transpose();
        let rivers = match self.rivers {
            Some(r) => Some(Rivers {
                spacing_m: r.spacing_m,
                gather: r.gather,
                width_m: r.width_m,
                depth_m: r.depth_m,
                winding: r.winding,
                valley_m: r.valley_m,
                lake_radius_m: r.lake_radius_m,
                water: opt("rivers.water".into(), r.water)?,
                bed: opt("rivers.bed".into(), r.bed)?,
                bank: opt("rivers.bank".into(), r.bank)?,
                bank_width_m: r.bank_width_m,
            }),
            None => None,
        };
        let mut sites = Vec::with_capacity(self.sites.len());
        for (i, s) in self.sites.into_iter().enumerate() {
            let p = format!("sites[{i}]");
            let dungeon = match s.dungeon {
                Some(d) => Some(Dungeon {
                    rooms: d.rooms,
                    room_m: d.room_m,
                    height_m: d.height_m,
                    corridor_m: d.corridor_m,
                    floors: d.floors,
                    cover_m: d.cover_m,
                    loops: d.loops,
                    wall: opt(format!("{p}.dungeon.wall"), d.wall)?,
                    floor: opt(format!("{p}.dungeon.floor"), d.floor)?,
                    light: opt(format!("{p}.dungeon.light"), d.light)?,
                    dark: d.dark,
                    pieces: d.pieces,
                }),
                None => None,
            };
            sites.push(SiteRule {
                kind: s.kind,
                spacing_m: s.spacing_m,
                chance: s.chance,
                at: s.at,
                biomes: s.biomes,
                max_slope: s.max_slope,
                above_m: s.above_m,
                below_m: s.below_m,
                water: s.water,
                radius_m: s.radius_m,
                blend_m: s.blend_m,
                ground: opt(format!("{p}.ground"), s.ground)?,
                square_m: s.square_m,
                square: opt(format!("{p}.square"), s.square)?,
                path: opt(format!("{p}.path"), s.path)?,
                names: s.names,
                road: s.road,
                pieces: s.pieces,
                styles: s.styles,
                dungeon,
            });
        }
        let roads = match self.roads {
            Some(r) => Some(Roads {
                width_m: r.width_m,
                material: opt("roads.material".into(), r.material)?,
                max_grade: r.max_grade,
                network: r.network,
                max_link_m: r.max_link_m,
                bridge: opt("roads.bridge".into(), r.bridge)?,
                bridge_height_m: r.bridge_height_m,
                rails: r.rails,
            }),
            None => None,
        };
        Ok(PlacesSpec { rivers, sites, roads })
    }
}

impl<M> SiteRule<M> {
    /// Radius with the rim.
    pub(crate) fn room(&self) -> f32 {
        self.radius_m + self.blend_m
    }

    /// The square of `spacing_m` a point lies in.
    pub(crate) fn cell(&self, p: [f32; 2]) -> [i32; 2] {
        p.map(|v| (v / self.spacing_m).floor() as i32)
    }
}
