//! Villages, roads, rivers and dungeons of generated worlds, for agents and
//! scripts: set the rules, find places, check them, and draw a map in text.
//!
//! The rules live in the generator's settings (`places` of a `layered` or
//! `flat` world, `land.places` of a `blocks` world), so nothing here makes
//! edits. The working out is in `voxel_gen::places`.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_gen::places::{Places, RESERVED, Site};

use super::{Session, WorldInfo};
use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::generators;
use crate::query::Sampler;

/// Farthest a search looks, metres.
pub const MAX_FIND_M: f64 = 20_000.0;
/// Largest radius a check looks at, metres.
pub const MAX_CHECK_M: f64 = 5_000.0;
/// Most places one search returns.
pub const MAX_FOUND: usize = 100;
/// Most columns of a text map.
pub const MAX_MAP_COLUMNS: u32 = 120;

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct FindPlaces {
    /// Look around this point, [x, z].
    pub at: [f64; 2],
    /// Only this kind: one of the rules' own kinds ("village"), or "river",
    /// "lake", "road". Left out: every kind of site.
    #[serde(default)]
    pub kind: Option<String>,
    /// Only sites of this style ("mining village").
    #[serde(default)]
    pub style: Option<String>,
    /// How far to look, metres (default 2000, at most 20000).
    #[serde(default)]
    pub within_m: Option<f64>,
    /// How many to return, nearest first (default 5, at most 100).
    #[serde(default)]
    pub limit: Option<usize>,
    /// Also list what stands in each site: pieces with their doors, rooms.
    #[serde(default)]
    pub detail: bool,
}

/// A prefab the generator put in a site.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlacePiece {
    /// The rule's name for it ("shop"), or the prefab's.
    pub tag: String,
    pub prefab: String,
    /// Middle of its base.
    pub pos: [f64; 3],
    /// Degrees, as game.stamp counts them.
    pub turn: u16,
    /// Where its front looks: the yaw of someone standing at the door and
    /// looking away from it (0 is +x, 90 is +z).
    pub yaw: u16,
    /// On the ground just before its front: where to stand to go in.
    pub door: [f64; 3],
    /// Metres along x, y, z.
    pub size: [f64; 3],
}

/// A room of a dungeon.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlaceRoom {
    /// "stairs", "first" (after the stairs down), "last" (farthest from the
    /// way in: treasure, a boss) or "room".
    pub role: String,
    /// 0 is the top floor.
    pub floor: u32,
    /// The middle of its floor.
    pub pos: [f64; 3],
    /// Metres along x, y, z.
    pub size: [f64; 3],
    /// Rooms it is joined to: places in this list, from 0.
    pub links: Vec<usize>,
    /// Rooms between it and the way in.
    pub steps: u32,
}

/// Where a road from a site goes.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RoadTo {
    pub id: String,
    pub name: String,
    pub kind: String,
    /// Along the road, metres.
    pub length_m: f64,
    /// Compass direction it leaves in ("north" is -z, "east" is +x).
    pub leaves: String,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Place {
    /// Names the place for good: game.place(id).
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub biome: String,
    /// Middle of its ground; for rivers and lakes the nearest water
    /// (y is its surface), for roads the nearest point.
    pub pos: [f64; 3],
    pub distance_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius_m: Option<f64>,
    /// Where roads from here go.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub roads: Vec<RoadTo>,
    /// Middle of the river beside it, and the height of the water.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub water: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pieces: Vec<PlacePiece>,
    /// Ground before the stairs down to the rooms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub way_in: Option<[f64; 3]>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rooms: Vec<PlaceRoom>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlacesFound {
    pub world: String,
    /// Nearest first.
    pub found: Vec<Place>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

/// A road as a line, for things that travel.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct RoadLine {
    pub from: String,
    pub to: String,
    pub length_m: f64,
    /// Rise over run at its steepest.
    pub steepest: f64,
    /// About 4 m apart, on the surface.
    pub points: Vec<[f64; 3]>,
    /// Middle of each bridge's deck.
    pub bridges: Vec<[f64; 3]>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct CheckPlaces {
    /// Middle of the area, [x, z]. Left out: where players start.
    #[serde(default)]
    pub at: Option<[f64; 2]>,
    /// Default 1500, at most 5000.
    #[serde(default)]
    pub radius_m: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct KindCheck {
    pub count: usize,
    /// Styles and how many sites have each.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub styles: BTreeMap<String, usize>,
    /// Straight line from a site to the nearest other of its kind, metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub average_gap_m: Option<f64>,
    /// Prefabs standing in them, on average.
    pub average_pieces: f64,
}

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct PlacesCheck {
    pub world: String,
    pub at: [f64; 2],
    pub radius_m: f64,
    /// True when `problems` is empty.
    pub ok: bool,
    /// In words, each with a way to fix it.
    pub problems: Vec<String>,
    /// Smaller things, true of a few sites only.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    pub sites: BTreeMap<String, KindCheck>,
    pub roads: usize,
    pub road_km: f64,
    /// Rise over run of the steepest road, and where it is.
    pub steepest_road: f64,
    pub bridges: usize,
    pub river_km: f64,
    pub lakes: usize,
    /// Voxels were looked at for this many doors, ways in and roads.
    pub looked_at: usize,
    /// Edits the world holds: places use none.
    pub world_edits: usize,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct MapPlaces {
    /// Middle of the map, [x, z]. Left out: where players start.
    #[serde(default)]
    pub at: Option<[f64; 2]>,
    /// Width of the map in the world, metres (default 2000, at most 10000).
    #[serde(default)]
    pub width_m: Option<f64>,
    /// Characters along a row (default 80, at most 120).
    #[serde(default)]
    pub columns: Option<u32>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlacesMap {
    pub world: String,
    pub at: [f64; 2],
    /// Metres a character is wide, and high.
    pub cell_m: [f64; 2],
    /// Rows from north (-z) to south, west (-x) to east.
    pub map: String,
    /// What each character means.
    pub legend: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct SetPlaces {
    /// The rules, as in the generator's `places` setting (generator_list
    /// shows the schema). null or left out with `remove`: no places.
    #[serde(default)]
    pub places: serde_json::Value,
    /// Take the places away.
    #[serde(default)]
    pub remove: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PlacesSet {
    pub world: WorldInfo,
    /// The area around the start, with the new rules.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<PlacesCheck>,
}

/// Places of one name nearer than this are told, metres.
const SAME_NAME_M: f64 = 1500.0;

fn p2(at: [f64; 2]) -> [f32; 2] {
    at.map(|v| v as f32)
}

fn up(v: [f32; 3]) -> [f64; 3] {
    v.map(|v| (v as f64 * 100.0).round() / 100.0)
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0 + 0.0
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f64 {
    let d = [(a[0] - b[0]) as f64, (a[1] - b[1]) as f64];
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

/// One of the eight compass directions; north is -z.
fn compass(d: [f32; 2]) -> &'static str {
    let (x, z) = (d[0].abs(), d[1].abs());
    let ns = if d[1] < 0.0 { "north" } else { "south" };
    let ew = if d[0] < 0.0 { "west" } else { "east" };
    if x > z * 2.4 {
        ew
    } else if z > x * 2.4 {
        ns
    } else {
        match (ns, ew) {
            ("north", "west") => "north-west",
            ("north", _) => "north-east",
            (_, "west") => "south-west",
            _ => "south-east",
        }
    }
}

fn describe(p: &Places, s: &Arc<Site>, from: [f32; 2], detail: bool) -> Place {
    let roads = p
        .links(s)
        .iter()
        .map(|o| {
            let r = p.road(s, o);
            let n = r.points.len();
            // A little way out, where the road has left the square.
            let k = ((s.radius / 4.0) as usize + 1).min(n - 1);
            let out = if r.from.id == s.id { r.points[k] } else { r.points[n - 1 - k] };
            RoadTo {
                id: p.id_text(o.id),
                name: o.name.clone(),
                kind: p.kind(o.id).into(),
                length_m: round(r.length as f64),
                leaves: compass([out[0] - s.at[0], out[1] - s.at[1]]).into(),
            }
        })
        .collect();
    let mut out = Place {
        id: p.id_text(s.id),
        kind: p.kind(s.id).into(),
        name: s.name.clone(),
        style: p.style_name(s).map(Into::into),
        biome: s.biome.clone(),
        pos: up([s.at[0], s.level, s.at[1]]),
        distance_m: round(dist(s.at, from)),
        radius_m: Some(s.radius as f64),
        roads,
        water: s.water.map(|(at, level)| up([at[0], level, at[1]])),
        ..Default::default()
    };
    if detail {
        let l = p.layout(s);
        out.pieces = l
            .pieces
            .iter()
            .map(|q| PlacePiece {
                tag: q.tag.clone(),
                prefab: q.prefab.clone(),
                pos: up(q.at),
                turn: q.turns as u16 * 90,
                yaw: match [q.door[0] - q.at[0], q.door[2] - q.at[2]] {
                    [x, z] if x.abs() >= z.abs() => 180 * (x < 0.0) as u16,
                    [_, z] => 90 + 180 * (z < 0.0) as u16,
                },
                door: up(q.door),
                size: up([q.area.1[0] - q.area.0[0], q.height, q.area.1[1] - q.area.0[1]]),
            })
            .collect();
        out.way_in = l.way_in.map(up);
        out.rooms = l
            .rooms
            .iter()
            .map(|r| PlaceRoom {
                role: r.role.into(),
                floor: r.floor,
                pos: up([(r.lo[0] + r.hi[0]) * 0.5, r.lo[1], (r.lo[2] + r.hi[2]) * 0.5]),
                size: up([0, 1, 2].map(|k| r.hi[k] - r.lo[k])),
                links: r.links.clone(),
                steps: r.steps,
            })
            .collect();
    }
    out
}

impl Session {
    /// Check generator settings and build the generator, prefabs included.
    pub fn build_generator(&self, id: &str, params: &serde_json::Value) -> ApiResult<(voxel_gen::Generator, serde_json::Value)> {
        generators::build_with(id, params, self.materials(), &|name| {
            let p = self.models.prefab(name)?;
            self.models.get(&p.model)
        })
    }

    /// The open world's places. An error when it has none.
    pub fn places(&self) -> ApiResult<Arc<Places>> {
        let w = self.world()?;
        w.source.places().ok_or_else(|| {
            ApiError::new(ErrorCode::NotFound, format!("the world '{}' has no generated places", w.name)).with_hint(
                "places_set gives a layered, flat or blocks world rules for villages, roads, rivers and dungeons (or `places` in world_create's params)",
            )
        })
    }

    fn start_of(&self, at: Option<[f64; 2]>) -> ApiResult<[f64; 2]> {
        match at {
            Some(p) if p.iter().all(|v| v.is_finite() && v.abs() <= crate::limits::MAX_COORD) => Ok(p),
            Some(_) => Err(ApiError::invalid("at", "must be [x, z] inside the world's limits")),
            None => {
                let s = self.world()?.source.spawn_point();
                Ok([s.x, s.z])
            }
        }
    }

    /// Sites, rivers, lakes or roads near a point, nearest first.
    pub fn places_find(&self, q: &FindPlaces) -> ApiResult<PlacesFound> {
        let p = self.places()?;
        let at = p2(self.start_of(Some(q.at))?);
        let within = q.within_m.unwrap_or(2000.0);
        if !(within > 0.0 && within <= MAX_FIND_M) {
            return Err(ApiError::invalid("within_m", format!("must be above 0 and at most {MAX_FIND_M}")));
        }
        let limit = q.limit.unwrap_or(5).clamp(1, MAX_FOUND);
        let kinds: Vec<&str> = p.spec.sites.iter().map(|s| s.kind.as_str()).collect();
        let mut out = PlacesFound {
            world: self.world_name()?,
            found: Vec::new(),
            notes: Vec::new(),
        };
        let kind = q.kind.as_deref();
        if let Some(k) = kind
            && !kinds.contains(&k)
            && !RESERVED.contains(&k)
        {
            return Err(ApiError::invalid("kind", format!("this world has no places of kind '{k}'"))
                .with_hint(format!("kinds: {}, river, lake, road", kinds.join(", "))));
        }
        if let Some(st) = &q.style
            && !p.spec.sites.iter().flat_map(|s| &s.styles).any(|s| s.name == *st)
        {
            let all: Vec<&str> = p.spec.sites.iter().flat_map(|s| &s.styles).map(|s| s.name.as_str()).collect();
            return Err(ApiError::invalid("style", format!("no kind has a style '{st}'")).with_hint(format!("styles: {}", all.join(", "))));
        }
        // Wider and wider, so that a near one is found without working out
        // the land for kilometres around.
        let mut look = 300.0f64.min(within);
        loop {
            let r = look as f32;
            let area = ([at[0] - r, at[1] - r], [at[0] + r, at[1] + r]);
            let mut found = match kind {
                Some(k @ ("river" | "lake")) => Self::water_places(&p, k, at, area),
                Some("road") => Self::road_places(&p, at, area),
                _ => {
                    let mut sites: Vec<Arc<Site>> = Vec::new();
                    for (i, s) in p.spec.sites.iter().enumerate() {
                        if kind.is_none_or(|k| k == s.kind) {
                            sites.extend(p.sites_of(i as u8, area));
                        }
                    }
                    sites.retain(|s| dist(s.at, at) <= look && (q.style.is_none() || p.style_name(s) == q.style.as_deref()));
                    sites.sort_by(|a, b| dist(a.at, at).total_cmp(&dist(b.at, at)));
                    sites.truncate(limit);
                    sites.iter().map(|s| describe(&p, s, at, q.detail)).collect()
                }
            };
            found.retain(|f| f.distance_m <= look);
            found.sort_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
            if found.len() >= limit || look >= within {
                found.truncate(limit);
                out.found = found;
                break;
            }
            look = (look * 2.0).min(within);
        }
        if out.found.is_empty() {
            out.notes.push(format!(
                "nothing within {within:.0} m; look farther with within_m, or run places_check to see what the rules make"
            ));
        }
        Ok(out)
    }

    fn water_places(p: &Places, kind: &str, at: [f32; 2], area: voxel_gen::places::Rect) -> Vec<Place> {
        let (rivers, lakes) = p.waters_in(area);
        let place = |id: String, pos: [f32; 3], off: f64, radius: f32| Place {
            id,
            kind: kind.into(),
            name: kind.into(),
            pos: up(pos),
            distance_m: round(off.max(0.0)),
            radius_m: Some(round(radius as f64)),
            ..Default::default()
        };
        if kind == "lake" {
            let of = |l: &Arc<voxel_gen::places::Lake>| {
                let id = format!("lake:{:.0}:{:.0}", l.at[0], l.at[1]);
                place(id, [l.at[0], l.level, l.at[1]], dist(l.at, at) - l.radius as f64, l.radius)
            };
            return lakes.iter().map(of).collect();
        }
        rivers
            .iter()
            .map(|r| {
                let near = |a: &usize, b: &usize| dist(r.points[*a], at).total_cmp(&dist(r.points[*b], at));
                let i = (0..r.points.len()).min_by(near).unwrap_or(0);
                let (c, half) = (r.points[i], r.half[i]);
                let id = format!("river:{:.0}:{:.0}", r.points[0][0], r.points[0][1]);
                place(id, [c[0], r.level[i], c[1]], dist(c, at) - half as f64, half)
            })
            .collect()
    }

    fn road_places(p: &Places, at: [f32; 2], area: voxel_gen::places::Rect) -> Vec<Place> {
        p.roads_in(area)
            .iter()
            .map(|r| {
                let near = |a: &usize, b: &usize| dist(r.points[*a], at).total_cmp(&dist(r.points[*b], at));
                let i = (0..r.points.len()).min_by(near).unwrap_or(0);
                let c = r.points[i];
                Place {
                    id: format!("road:{}>{}", p.id_text(r.from.id), p.id_text(r.to.id)),
                    kind: "road".into(),
                    name: format!("road from {} to {}", r.from.name, r.to.name),
                    pos: up([c[0], r.level[i], c[1]]),
                    distance_m: round(dist(c, at)),
                    ..Default::default()
                }
            })
            .collect()
    }

    /// One site by its id, with all that stands in it.
    pub fn place(&self, id: &str) -> ApiResult<Option<Place>> {
        let p = self.places()?;
        Ok(p.site_named(id).map(|s| describe(&p, &s, s.at, true)))
    }

    /// The roads that pass within `within_m` of a point.
    pub fn roads_near(&self, at: [f64; 2], within_m: f64) -> ApiResult<Vec<RoadLine>> {
        let p = self.places()?;
        let at = p2(self.start_of(Some(at))?);
        if !(within_m > 0.0 && within_m <= MAX_CHECK_M) {
            return Err(ApiError::invalid("within_m", format!("must be above 0 and at most {MAX_CHECK_M}")));
        }
        let r = within_m as f32;
        let area = ([at[0] - r, at[1] - r], [at[0] + r, at[1] + r]);
        let near = |r: &voxel_gen::places::Road| r.points.iter().any(|c| dist(*c, at) <= within_m + 4.0);
        Ok(p.roads_in(area)
            .iter()
            .filter(|r| near(r))
            .map(|r| RoadLine {
                from: p.id_text(r.from.id),
                to: p.id_text(r.to.id),
                length_m: round(r.length as f64),
                steepest: round(r.steepest as f64),
                points: r.points.iter().zip(&r.level).map(|(c, h)| up([c[0], *h, c[1]])).collect(),
                bridges: r.bridges.iter().map(|b| up([b.at[0], b.deck, b.at[1]])).collect(),
            })
            .collect())
    }

    /// Look over the places in an area: how many there are, whether each
    /// can be reached and entered, and what the rules asked for in vain.
    pub fn places_check(&self, a: &CheckPlaces) -> ApiResult<PlacesCheck> {
        let p = self.places()?;
        let at = self.start_of(a.at)?;
        let radius = a.radius_m.unwrap_or(1500.0);
        if !(100.0..=MAX_CHECK_M).contains(&radius) {
            return Err(ApiError::invalid("radius_m", format!("must be 100 to {MAX_CHECK_M}")));
        }
        let (c, r) = (p2(at), radius as f32);
        let area = ([c[0] - r, c[1] - r], [c[0] + r, c[1] + r]);
        let w = self.world()?;
        let mut out = PlacesCheck {
            world: w.name.clone(),
            at: at.map(round),
            radius_m: radius,
            world_edits: w.history.active_op_count(),
            ..Default::default()
        };
        let mut sites: Vec<Arc<Site>> = p.sites_in(area).into_iter().filter(|s| dist(s.at, c) <= radius).collect();
        sites.sort_by(|a, b| dist(a.at, c).total_cmp(&dist(b.at, c)));

        let mut missing: BTreeMap<(String, String), usize> = BTreeMap::new();
        for rule in &p.spec.sites {
            let mine: Vec<&Arc<Site>> = sites.iter().filter(|s| p.kind(s.id) == rule.kind).collect();
            let mut k = KindCheck {
                count: mine.len(),
                ..Default::default()
            };
            let (mut gaps, mut pieces) = (Vec::new(), 0);
            for s in &mine {
                if let Some(st) = p.style_name(s) {
                    *k.styles.entry(st.into()).or_default() += 1;
                }
                let gap = mine
                    .iter()
                    .filter(|o| o.id != s.id)
                    .map(|o| dist(o.at, s.at))
                    .fold(f64::MAX, f64::min);
                if gap < f64::MAX {
                    gaps.push(gap);
                }
                let l = p.layout(s);
                pieces += l.pieces.len();
                for (tag, _) in &l.missing {
                    *missing.entry((rule.kind.clone(), tag.clone())).or_default() += 1;
                }
            }
            if !gaps.is_empty() {
                k.average_gap_m = Some(round(gaps.iter().sum::<f64>() / gaps.len() as f64));
            }
            k.average_pieces = round(pieces as f64 / mine.len().max(1) as f64);
            let expected = (std::f64::consts::PI * radius * radius) / (rule.spacing_m as f64 * rule.spacing_m as f64) * rule.chance as f64;
            if mine.is_empty() && expected >= 3.0 {
                out.problems.push(format!(
                    "no '{}' found, though the rules leave room for about {expected:.0}: no spot fits. Allow steeper ground (max_slope {}), a smaller radius_m, more biomes, or a wider height range",
                    rule.kind, rule.max_slope
                ));
            }
            for st in &rule.styles {
                if mine.len() >= 12 && st.weight > 0.0 && !k.styles.contains_key(&st.name) {
                    out.problems.push(format!(
                        "no '{}' has the style '{}': its biomes may be rare here; give it more biomes or weight",
                        rule.kind, st.name
                    ));
                }
            }
            out.sites.insert(rule.kind.clone(), k);
        }
        // Two places of one name near each other: nobody can tell which one
        // a sign or a promise means.
        let mut near = 0;
        let mut twice: Option<(&Arc<Site>, &Arc<Site>)> = None;
        for (i, s) in sites.iter().enumerate() {
            let same = |o: &&Arc<Site>| !s.name.is_empty() && o.name == s.name && dist(o.at, s.at) < SAME_NAME_M;
            if let Some(o) = sites[..i].iter().find(same) {
                near += 1;
                twice.get_or_insert((o, s));
            }
        }
        if let Some((a, b)) = twice {
            out.notes.push(format!(
                "{near} sites share a name with another less than {SAME_NAME_M:.0} m away, e.g. {} and {}, both '{}': give `names` more words, or a list more, or add the biome or a number in the script",
                p.id_text(a.id),
                p.id_text(b.id),
                a.name
            ));
        }
        for ((kind, tag), n) in missing {
            let all = out.sites[&kind].count;
            let text = format!(
                "{n} of {all} '{kind}' sites had no room for every '{tag}': raise radius_m, lower its count or gap_m, or make the prefab smaller"
            );
            // Now and then a site is too crowded: no matter.
            let list = if n * 10 > all { &mut out.problems } else { &mut out.notes };
            list.push(text);
        }

        self.check_roads(&p, &sites, area, &mut out);
        let (rivers, lakes) = p.waters_in(area);
        let long = |r: &Arc<voxel_gen::places::Reach>| r.points.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>();
        out.river_km = round(rivers.iter().map(long).sum::<f64>() / 1000.0);
        out.lakes = lakes.len();
        if p.spec.rivers.is_some() && rivers.is_empty() {
            out.problems.push(
                "no river in this area: lower rivers.spacing_m (200 suits islands and coasts, where rivers are short) or rivers.gather"
                    .into(),
            );
        }
        self.check_doors(&p, &sites, &mut out)?;
        out.ok = out.problems.is_empty();
        Ok(out)
    }

    fn check_roads(&self, p: &Places, sites: &[Arc<Site>], area: voxel_gen::places::Rect, out: &mut PlacesCheck) {
        let Some(rule) = &p.spec.roads else { return };
        let roads = p.roads_in(area);
        out.roads = roads.len();
        out.road_km = round(roads.iter().map(|r| r.length as f64).sum::<f64>() / 1000.0);
        out.bridges = roads.iter().map(|r| r.bridges.len()).sum();
        if let Some(r) = roads.iter().max_by(|a, b| a.steepest.total_cmp(&b.steepest)) {
            out.steepest_road = round(r.steepest as f64);
            if r.steepest > (rule.max_grade * 1.5).max(0.3) {
                let text = format!(
                    "the road from {} to {} rises {:.0}% at its steepest, though max_grade is {:.0}%: those sites lie too high for their distance. Lower the sites' max_slope or below_m, or flatten the land",
                    p.id_text(r.from.id),
                    p.id_text(r.to.id),
                    r.steepest * 100.0,
                    rule.max_grade * 100.0
                );
                // Walkable still, but no road for a cart.
                let list = if r.steepest > 0.6 { &mut out.problems } else { &mut out.notes };
                list.push(text);
            }
        }
        // From the site nearest the middle, along roads.
        let joined: Vec<&Arc<Site>> = sites.iter().filter(|s| p.spec.sites[s.id.rule as usize].road).collect();
        let Some(first) = joined.first() else { return };
        let mut seen = HashSet::from([first.id]);
        let mut open = VecDeque::from([(*first).clone()]);
        let far = out.radius_m * 1.3 + 500.0;
        while let Some(s) = open.pop_front() {
            for o in p.links(&s).iter() {
                if dist(o.at, p2(out.at)) <= far && seen.insert(o.id) {
                    open.push_back(o.clone());
                }
            }
        }
        let cut: Vec<String> = joined.iter().filter(|s| !seen.contains(&s.id)).map(|s| p.id_text(s.id)).collect();
        if !cut.is_empty() {
            out.problems.push(format!(
                "{} of {} sites cannot be reached by road from {}, e.g. {}: raise roads.max_link_m",
                cut.len(),
                joined.len(),
                p.id_text(first.id),
                cut[..cut.len().min(3)].join(", ")
            ));
        }
    }

    /// Stand before doors and ways in, in the voxels themselves.
    fn check_doors(&self, p: &Places, sites: &[Arc<Site>], out: &mut PlacesCheck) -> ApiResult<()> {
        const LOOK: usize = 12;
        let (_, source, _) = self.world_source()?;
        let mut eyes = Sampler::new(source, 0);
        let liquid = self.liquids();
        let vs = crate::limits::VOXEL;
        let mut blocked = Vec::new();
        for s in sites.iter().take(LOOK) {
            let l = p.layout(s);
            let waters = |q: &voxel_gen::places::Placed| s.water.is_some_and(|(_, l)| q.at[1] < l + 1.0);
            let doors = l
                .pieces
                .iter()
                .filter(|q| !waters(q) && l.rooms.iter().all(|r| (q.at[1] - r.lo[1]).abs() > 0.5));
            let doors = doors.map(|q| (q.tag.as_str(), q.door)).chain(l.way_in.map(|w| ("way in", w)));
            for (what, at) in doors {
                out.looked_at += 1;
                let v = |h: f64| {
                    (glam::DVec3::new(at[0] as f64, at[1] as f64 + h, at[2] as f64) / vs)
                        .floor()
                        .as_ivec3()
                };
                let ground = (0..6).any(|k| eyes.voxel(v(-0.03 - k as f64 * vs)) != 0);
                let open = (8..28).all(|k| {
                    let m = eyes.voxel(v(0.03 + k as f64 * vs));
                    m == 0 || liquid.is(m)
                });
                if !(ground && open) {
                    blocked.push(format!(
                        "{} of {} at [{:.1}, {:.1}, {:.1}]",
                        what,
                        p.id_text(s.id),
                        at[0],
                        at[1],
                        at[2]
                    ));
                }
            }
        }
        if !blocked.is_empty() {
            out.problems.push(format!(
                "{} of {} doors looked at cannot be stood before, e.g. {}: something of the world's edits or a neighbouring piece is in the way; raise gap_m or clear it",
                blocked.len(),
                out.looked_at,
                blocked[..blocked.len().min(3)].join("; ")
            ));
        }
        Ok(())
    }

    /// The places of an area as a map made of characters.
    pub fn places_map(&self, a: &MapPlaces) -> ApiResult<PlacesMap> {
        let p = self.places()?;
        let at = self.start_of(a.at)?;
        let width = a.width_m.unwrap_or(2000.0);
        if !(50.0..=10_000.0).contains(&width) {
            return Err(ApiError::invalid("width_m", "must be 50 to 10000"));
        }
        let cols = a.columns.unwrap_or(80);
        if !(20..=MAX_MAP_COLUMNS).contains(&cols) {
            return Err(ApiError::invalid("columns", format!("must be 20 to {MAX_MAP_COLUMNS}")));
        }
        // Characters are about twice as high as wide.
        let (dx, dz) = (width / cols as f64, width / cols as f64 * 2.0);
        let rows = cols / 2;
        let lo = [at[0] - width * 0.5, at[1] - dz * rows as f64 * 0.5];
        let mut legend = BTreeMap::from([
            (".".to_string(), "low ground".to_string()),
            (":".into(), "middling ground".into()),
            ("^".into(), "high ground".into()),
        ]);
        if p.sea.is_some() {
            legend.insert("-".into(), "sea".into());
        }
        let mid = |c: u32, r: u32| [(lo[0] + (c as f64 + 0.5) * dx) as f32, (lo[1] + (r as f64 + 0.5) * dz) as f32];
        let heights: Vec<f32> = (0..rows)
            .flat_map(|r| (0..cols).map(move |c| (c, r)))
            .map(|(c, r)| p.natural(mid(c, r)))
            .collect();
        let (hl, hh) = heights.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        let mut grid: Vec<char> = heights
            .iter()
            .map(|h| match (h - hl) / (hh - hl).max(1.0) {
                _ if p.sea.is_some_and(|s| *h < s) => '-',
                t if t < 0.4 => '.',
                t if t < 0.7 => ':',
                _ => '^',
            })
            .collect();
        let mut put = |q: [f32; 2], ch: char| {
            let (c, r) = ((q[0] as f64 - lo[0]) / dx, (q[1] as f64 - lo[1]) / dz);
            if c >= 0.0 && r >= 0.0 && c < cols as f64 && r < rows as f64 {
                grid[r as usize * cols as usize + c as usize] = ch;
                return true;
            }
            false
        };
        let area = (p2(lo), p2([lo[0] + width, lo[1] + dz * rows as f64]));
        let mut mark = |ch: char, what: &str| {
            legend.entry(ch.to_string()).or_insert_with(|| what.to_string());
        };
        let (rivers, lakes) = p.waters_in(area);
        for c in rivers.iter().flat_map(|r| &r.points) {
            if put(*c, '~') {
                mark('~', "river or lake");
            }
        }
        for l in &lakes {
            for i in -8..=8 {
                for j in -8..=8 {
                    let q = [i as f32 / 8.0, j as f32 / 8.0];
                    if q[0] * q[0] + q[1] * q[1] <= 1.0 && put([l.at[0] + q[0] * l.radius, l.at[1] + q[1] * l.radius], '~') {
                        mark('~', "river or lake");
                    }
                }
            }
        }
        for r in p.roads_in(area) {
            for c in &r.points {
                if put(*c, '+') {
                    mark('+', "road");
                }
            }
            for b in &r.bridges {
                if put(b.at, '=') {
                    mark('=', "bridge");
                }
            }
        }
        // Each kind its own letter: its first that is free.
        let mut used: Vec<char> = Vec::new();
        for (i, rule) in p.spec.sites.iter().enumerate() {
            let own = rule
                .kind
                .chars()
                .filter(|c| c.is_ascii_alphabetic())
                .map(|c| c.to_ascii_uppercase());
            let ch = own.chain('A'..='Z').find(|c| !used.contains(c)).unwrap_or('#');
            used.push(ch);
            for s in p.sites_of(i as u8, area) {
                if put(s.at, ch) {
                    mark(ch, &rule.kind);
                }
            }
        }
        if put(p2(at), '@') {
            mark('@', "the middle of the map");
        }
        let map = grid
            .chunks(cols as usize)
            .map(|r| r.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(PlacesMap {
            world: self.world_name()?,
            at: at.map(round),
            cell_m: [round(dx), round(dz)],
            map,
            legend,
        })
    }

    /// Give the open world other rules for its places (or take them away)
    /// and open it again. Its edits stay where they are.
    pub fn places_set(&mut self, a: &SetPlaces) -> ApiResult<PlacesSet> {
        self.writable_world()?;
        if a.places.is_null() && !a.remove {
            return Err(
                ApiError::invalid("places", "give the rules, or remove: true to take the places away")
                    .with_hint("generator_list shows the schema of `places`; the guide has an example"),
            );
        }
        if a.remove && !a.places.is_null() {
            return Err(ApiError::invalid("remove", "give places or remove, not both"));
        }
        let (name, mut cfg) = {
            let w = self.world()?;
            (w.name.clone(), w.config.clone())
        };
        let mut params = serde_json::to_value(&cfg.params).map_err(|e| ApiError::internal(e.to_string()))?;
        let holder = match cfg.generator.as_str() {
            "layered" | "flat" => &mut params,
            "blocks" => &mut params["land"],
            other => {
                return Err(ApiError::invalid("world", format!("the generator '{other}' cannot have places"))
                    .with_hint("make a world with the generator layered, flat or blocks (world_create)"));
            }
        };
        match holder.as_object_mut() {
            Some(o) if a.remove => {
                o.remove("places");
            }
            Some(o) => {
                o.insert("places".into(), a.places.clone());
            }
            None => return Err(ApiError::internal("generator settings are not a table")),
        }
        let (_, saved) = self.build_generator(&cfg.generator, &params)?;
        cfg.params = toml::Table::try_from(&saved).map_err(|e| ApiError::internal(format!("params to TOML: {e}")))?;
        self.writable_project()?.write_world(&name, &cfg)?;
        let world = self.world_open(&name)?;
        let check = (!a.remove).then(|| self.places_check(&CheckPlaces::default())).transpose()?;
        Ok(PlacesSet { world, check })
    }
}
