use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use glam::IVec3;
use serde_json::json;
use voxel_core::coords::CHUNK_VOXELS;
use voxel_core::materials::id;
use voxel_core::{ChunkCoord, LevelIndex};

use super::*;
use crate::layered::LayeredSpec;
use crate::{ChunkSource, EditList, Generator, Region, VoxelBox};

fn model(x: i32, y: i32, z: i32) -> Arc<VoxelModel> {
    Arc::new(VoxelModel::new(IVec3::new(x, y, z), vec![id::BRICK_RED; (x * y * z) as usize]).unwrap())
}

fn places(floors: u32) -> serde_json::Value {
    json!({
        "rivers": {"spacing_m": 450, "gather": 1},
        "sites": [
            {"kind": "village", "at": [[0, 0]], "spacing_m": 350, "radius_m": 32, "square_m": 7, "path": 2,
             "pieces": [{"prefabs": ["well"], "area": "centre"}, {"prefabs": ["house"], "count": [4, 8], "tag": "home"}],
             "styles": [{"name": "snowed in", "biomes": ["snow"]}, {"name": "farming", "biomes": ["meadow"]}]},
            {"kind": "harbour", "spacing_m": 600, "radius_m": 24, "water": "beside", "square_m": 5,
             "pieces": [{"prefabs": ["jetty"], "area": "waterside", "faces": "out"}]},
            {"kind": "dungeon", "spacing_m": 500, "radius_m": 10,
             "dungeon": {"floors": floors, "pieces": [{"prefabs": ["chest"], "rooms": "last", "spot": "corner"}]}}
        ],
        "roads": {}
    })
}

fn land(floors: u32) -> LayeredSpec<u16> {
    let v = json!({
        "base_height_m": 10.0, "biome_size_m": 600.0, "climate_spread": 2.2,
        "layers": [{"kind": "hills", "wavelength_m": 420.0, "amplitude_m": 12.0}, {"kind": "hills", "wavelength_m": 90.0, "amplitude_m": 2.0}],
        "biomes": [
            {"name": "meadow", "climate": [0.1, 0.1], "surface": 1, "soil": 2, "rock": 3},
            {"name": "snow", "climate": [-0.8, 0.0], "surface": 4, "soil": 2, "rock": 3}
        ],
        "caves": {},
        "scatter": [{"shape": {"kind": "prefab", "prefabs": ["bush"], "sink_m": 0.1}, "per_hectare": 40.0}],
        "places": places(floors)
    });
    let mut s: LayeredSpec<u16> = serde_json::from_value(v).unwrap();
    for (n, x, y, z) in [
        ("well", 24, 24, 24),
        ("house", 80, 80, 96),
        ("jetty", 160, 16, 40),
        ("chest", 12, 12, 16),
        ("bush", 16, 14, 16),
    ] {
        s.models.0.insert(n.into(), model(x, y, z));
    }
    s.check().unwrap();
    s
}

fn layered(floors: u32) -> Generator {
    Generator::Layered(Box::new(land(floors)))
}

fn blocks(floors: u32) -> Generator {
    let mut b = crate::blocks::example();
    let mut l = land(floors);
    l.scatter.clear();
    b.land = l;
    b.sea_level_m = Some(4);
    b.trees.iter_mut().for_each(|t| t.biomes.clear());
    b.check().unwrap();
    Generator::Blocks(Box::new(b))
}

fn source(g: &Generator, seed: u32) -> Arc<dyn ChunkSource> {
    g.source(seed, Arc::new(EditList::default()))
}

const WIDE: Rect = ([-1500.0, -1500.0], [1500.0, 1500.0]);

#[test]
fn the_same_wherever_one_starts_looking() {
    // Two worlds asked in opposite orders agree on every part.
    let far = ([2000.0, -900.0], [3000.0, 100.0]);
    let (a, b) = (source(&layered(1), 7).places().unwrap(), source(&layered(1), 7).places().unwrap());
    let tell = |p: &Places, r: Rect| {
        let sites: Vec<String> = p.sites_in(r).iter().map(|s| format!("{s:?} {:?}", p.layout(s))).collect();
        let roads: Vec<String> = p.roads_in(r).iter().map(|r| format!("{r:?}")).collect();
        (sites, roads)
    };
    let (a1, a2) = (tell(&a, WIDE), tell(&a, far));
    let (b2, b1) = (tell(&b, far), tell(&b, WIDE));
    assert!(a1 == b1 && a2 == b2);
    assert!(a1.0.len() > 40 && a1.1.len() > 40, "{} {}", a1.0.len(), a1.1.len());
    assert_ne!(tell(&source(&layered(1), 8).places().unwrap(), WIDE), a1);
}

#[test]
fn rivers_run_down_and_stay_in_their_beds() {
    for g in [layered(1), blocks(1)] {
        let p = source(&g, 3).places().unwrap();
        let (rivers, _) = p.waters_in(WIDE);
        assert!(rivers.len() > 5, "{}", rivers.len());
        for r in &rivers {
            assert!(r.level.windows(2).all(|w| w[1] <= w[0] + 1e-3), "{:?}", r.level);
        }
        // Along the middle there is water, and every column beside water is
        // as high as the water, or holds water itself.
        let (mut wet, mut leaks) = (0, 0);
        for r in rivers.iter().filter(|r| overlap(r.area, ([-900.0; 2], [900.0; 2]))) {
            for c in r.points.iter().step_by(9) {
                for i in -60..60 {
                    let q = [(c[0] * 4.0).floor() / 4.0 + i as f32 * 0.25 + 0.125, c[1]];
                    let s = p.column(q, p.natural(q));
                    if s.water <= s.h {
                        continue;
                    }
                    wet += 1;
                    for d in [[0.25, 0.0], [-0.25, 0.0], [0.0, 0.25], [0.0, -0.25]] {
                        let n = [q[0] + d[0], q[1] + d[1]];
                        let n = p.column(n, p.natural(n));
                        leaks += usize::from(n.h.max(n.water) < s.water - 0.3);
                    }
                }
            }
        }
        assert!(wet > 1000, "{wet}");
        // Only where rivers meet at different heights.
        assert!(leaks * 200 < wet, "{leaks} of {wet}");
    }
}

#[test]
fn roads_reach_every_site_and_are_walkable() {
    for g in [layered(1), blocks(1)] {
        let p = source(&g, 5).places().unwrap();
        let sites = p.sites_in(WIDE);
        // Everything well inside is joined to everything else.
        let mut seen = HashSet::from([sites[0].id]);
        let mut open = VecDeque::from([sites[0].clone()]);
        while let Some(s) = open.pop_front() {
            for o in p.links(&s).iter() {
                assert!(p.links(o).iter().any(|b| b.id == s.id), "roads go both ways");
                if seen.insert(o.id) && overlap((o.at, o.at), grow(WIDE, 400.0)) {
                    open.push_back(o.clone());
                }
            }
        }
        for s in &sites {
            assert!(seen.contains(&s.id), "{} is cut off", p.id_text(s.id));
        }
        let roads = p.roads_in(([-600.0; 2], [600.0; 2]));
        assert!(roads.iter().any(|r| !r.bridges.is_empty()));
        for r in &roads {
            assert!(r.steepest < 0.6, "{}", r.steepest);
            // Walk along the surface: no steps, no water.
            let mut last: Option<f32> = None;
            for w in r.points.windows(2) {
                for k in 0..8 {
                    let q = [0, 1].map(|i| lerp(w[0][i], w[1][i], k as f32 / 8.0));
                    let s = p.column(q, p.natural(q));
                    let top = if s.slabs[0].material != 0 { s.slabs[0].hi } else { s.h };
                    let place = || format!("{} to {} at {q:?}: {s:?} after {last:?}", r.from.name, r.to.name);
                    assert!(s.water <= top, "{}", place());
                    if let Some(l) = last {
                        assert!((top - l).abs() < if p.whole { 1.01 } else { 0.5 }, "{}", place());
                    }
                    last = Some(top);
                }
            }
        }
    }
}

#[test]
fn villages_hold_what_the_rules_ask_for() {
    let p = source(&layered(1), 11).places().unwrap();
    let first = p.site_named("village:0:0").unwrap();
    assert_eq!(first.at, [0.0, 0.0]);
    let (mut short, mut all) = (0, 0);
    for s in p.sites_of(0, WIDE) {
        let l = p.layout(&s);
        all += 1;
        short += usize::from(!l.missing.is_empty());
        assert_eq!(p.style_name(&s), Some(if s.biome == "snow" { "snowed in" } else { "farming" }));
        assert!(l.pieces.iter().filter(|q| q.tag == "home").count() <= 8);
        for (i, a) in l.pieces.iter().enumerate() {
            assert!(l.pieces[..i].iter().all(|b| !overlap(a.area, b.area)), "overlap in {}", s.name);
            assert!(
                !l.pieces
                    .iter()
                    .any(|b| overlap(b.area, ([a.door[0], a.door[2]], [a.door[0], a.door[2]])))
                    || a.tag == "well"
            );
        }
        // No house on a road.
        for r in p.roads_in(s.area()) {
            for q in l.pieces.iter().filter(|q| q.tag == "home") {
                assert!(!r.points.iter().any(|c| overlap((*c, *c), q.area)), "house on a road in {}", s.name);
            }
        }
    }
    assert!(short * 5 < all, "{short} of {all} villages lack something");
    // Harbours have their jetty over the water.
    let harbours = p.sites_of(1, WIDE);
    assert!(harbours.len() > 3, "{}", harbours.len());
    let l = p.layout(&harbours[0]);
    let j = l.pieces.iter().find(|q| q.prefab == "jetty").expect("a jetty");
    let c = [j.at[0], j.at[2]];
    assert!(p.column(c, p.natural(c)).water > f32::MIN);
}

/// Reads voxels of a source.
struct Eyes(Arc<dyn ChunkSource>, HashMap<IVec3, [u16; 512]>);

impl Eyes {
    fn at(&mut self, v: IVec3) -> u16 {
        let b = v.div_euclid(IVec3::splat(8)) * 8;
        let brick = self.1.entry(b).or_insert_with(|| {
            let mut out = [0; 512];
            self.0.sample_brick(0, b, &mut out);
            out
        });
        let o = (v - b).as_uvec3();
        brick[voxel_core::format::cell512(o.x, o.y, o.z) as usize]
    }

    /// The floor under a body 1.75 m high at (x, z), from half a step over
    /// `y` down; None when it does not fit.
    fn stand(&mut self, x: f32, y: f32, z: f32, step: f32) -> Option<f32> {
        let v = |v: f32| (v / 0.0625).floor() as i32;
        let top = v(y + step);
        let free = |e: &mut Self, h: i32| e.at(IVec3::new(v(x), h, v(z))) == 0;
        let floor = (top - v(3.0)..=top).rev().find(|h| !free(self, *h))?;
        let fits = (1..=28).all(|k| free(self, floor + k));
        fits.then_some((floor + 1) as f32 * 0.0625)
    }
}

#[test]
fn dungeons_can_be_walked_to_the_last_room() {
    for (g, step, floors) in [(layered(3), 0.55, 3), (blocks(2), 1.05, 2)] {
        let src = source(&g, 5);
        let p = src.places().unwrap();
        for s in p.sites_of(2, WIDE).iter().take(3) {
            let l = p.layout(s);
            let last = l.rooms.iter().find(|r| r.role == "last").expect("a last room");
            assert_eq!(last.floor, floors - 1);
            assert!(l.rooms.iter().any(|r| r.role == "first"));
            assert!(l.pieces.iter().any(|q| q.prefab == "chest"), "{:?}", l.missing);
            for (i, r) in l.rooms.iter().enumerate() {
                assert!(r.links.iter().all(|j| l.rooms[*j].links.contains(&i)), "{:?}", l.rooms);
            }
            let mut eyes = Eyes(src.clone(), HashMap::new());
            let start = l.way_in.unwrap();
            let y = eyes
                .stand(start[0], start[1], start[2], step)
                .expect("open ground before the way in");
            let cell = |x: f32, y: f32, z: f32| ((x * 4.0).round() as i32, (y * 2.0).round() as i32, (z * 4.0).round() as i32);
            let mut seen = HashSet::from([cell(start[0], y, start[2])]);
            let mut open = VecDeque::from([(start[0], y, start[2])]);
            let edge = |r: &Room| [0, 2].map(|k| (r.lo[k] - s.at[k / 2]).abs().max((r.hi[k] - s.at[k / 2]).abs()));
            let reach = l.rooms.iter().flat_map(edge).fold(9.0, f32::max);
            let mut found = false;
            while let Some((x, y, z)) = open.pop_front() {
                if x > last.lo[0] && x < last.hi[0] && z > last.lo[2] && z < last.hi[2] && (y - last.lo[1]).abs() < 0.1 {
                    found = true;
                    break;
                }
                for d in [[0.25, 0.0], [-0.25, 0.0], [0.0, 0.25], [0.0, -0.25]] {
                    let (nx, nz) = (x + d[0], z + d[1]);
                    // Do not wander off over the land, nor fall far.
                    let out = (nx - s.at[0]).abs().max((nz - s.at[1]).abs());
                    if out > if y > s.level - 0.5 { 9.0 } else { reach } {
                        continue;
                    }
                    if let Some(h) = eyes.stand(nx, y, nz, step).filter(|h| y - h <= step)
                        && seen.insert(cell(nx, h, nz))
                    {
                        open.push_back((nx, h, nz));
                    }
                }
            }
            assert!(
                found,
                "{} seed 5: no way to {last:?} from {start:?}, {} spots",
                p.id_text(s.id),
                seen.len()
            );
        }
    }
}

#[test]
fn classify_never_lies() {
    // Bricks around a village, a river, a dungeon and a bridge, at several
    // levels: what classify promises is what is there, asked cold and warm.
    for g in [layered(1), blocks(1)] {
        let src = source(&g, 5);
        let p = src.places().unwrap();
        let road = p.roads_in(WIDE).into_iter().find(|r| !r.bridges.is_empty()).unwrap();
        let bridge = road.bridges[0];
        let dungeon = p.sites_of(2, WIDE)[0].clone();
        let first = p.site_named("village:0:0").unwrap();
        let spots = [
            ([bridge.at[0], bridge.at[1]], bridge.deck),
            (dungeon.at, dungeon.level - 8.0),
            (first.at, first.level),
        ];
        for level in [0 as LevelIndex, 3, 5] {
            // Far levels straight from a source that knows nothing yet.
            let cold = source(&if matches!(g, Generator::Blocks(_)) { blocks(1) } else { layered(1) }, 5);
            let vs = voxel_core::coords::voxel_size(level) as f32;
            for (at, y) in spots {
                let c = IVec3::new((at[0] / vs) as i32, (y / vs) as i32, (at[1] / vs) as i32).div_euclid(IVec3::splat(CHUNK_VOXELS));
                for dy in -2..=2 {
                    let chunk = ChunkCoord((c + IVec3::Y * dy).to_array());
                    let quick = cold.classify(level, chunk);
                    let data = src.generate(level, chunk);
                    use voxel_core::format::ChunkData;
                    match (quick, &data) {
                        (Region::Mixed, _) | (Region::Empty, ChunkData::Empty) => {}
                        (Region::Solid(a), ChunkData::Solid(b)) if a == *b => {}
                        _ => panic!("level {level} chunk {chunk:?}: {quick:?}"),
                    }
                    let min = chunk.as_ivec3() * CHUNK_VOXELS;
                    for k in 0..64 {
                        let b = min + IVec3::new(k * 7 % 32, k * 13 % 32, k * 29 % 32) * 8;
                        let mut out = [0; 512];
                        src.sample_brick(level, b, &mut out);
                        match src.classify_box(level, VoxelBox { min: b, size: 8 }) {
                            Region::Empty => assert_eq!(out, [0; 512], "level {level} {b}"),
                            Region::Solid(m) => assert_eq!(out, [m; 512], "level {level} {b}"),
                            Region::Mixed => {}
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn rules_say_what_is_wrong() {
    let bad = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut v = places(1);
        f(&mut v);
        let s: PlacesSpec<u16> = serde_json::from_value(v).unwrap();
        s.check(&["meadow".into(), "snow".into()]).unwrap_err()
    };
    assert_eq!(bad(&|v| v["sites"][0]["spacing_m"] = json!(60)).0, "sites[0].spacing_m");
    assert_eq!(bad(&|v| v["sites"][0]["kind"] = json!("river")).0, "sites[0].kind");
    assert_eq!(bad(&|v| v["sites"][0]["biomes"] = json!(["moon"])).0, "sites[0].biomes");
    assert_eq!(
        bad(&|v| v["sites"][0]["pieces"][0]["area"] = json!("waterside")).0,
        "sites[0].pieces[0].area"
    );
    assert_eq!(bad(&|v| v["rivers"] = serde_json::Value::Null).0, "sites[1].water");
    assert_eq!(bad(&|v| v["roads"]["max_grade"] = json!(4)).0, "roads.max_grade");
    // Settings read back as they were written.
    let s: PlacesSpec<u16> = serde_json::from_value(places(2)).unwrap();
    let back: PlacesSpec<u16> = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(s, back);
    assert_eq!(s.prefabs().len(), 4);
}

#[test]
fn a_bridge_along_a_falling_river_falls_too() {
    // Here a road once ran down a river on a level deck and ended in a wall.
    let mut b = crate::blocks::example();
    b.land.places = Some(
        serde_json::from_value(json!({
            "rivers": {"spacing_m": 200, "gather": 1, "width_m": [5, 9]},
            "roads": {"width_m": 3},
            "sites": [{"kind": "village", "spacing_m": 300, "radius_m": 24, "max_slope": 0.4}]
        }))
        .unwrap(),
    );
    let p = source(&Generator::Blocks(Box::new(b)), 3).places().unwrap();
    let roads = p.roads_in(WIDE);
    assert!(roads.len() > 100, "{}", roads.len());
    let r = roads.iter().max_by(|a, b| a.steepest.total_cmp(&b.steepest)).unwrap();
    assert!(
        r.steepest < 0.6,
        "{} to {}: {}",
        p.id_text(r.from.id),
        p.id_text(r.to.id),
        r.steepest
    );
}
