//! Nature: trees, bushes, rocks, plants. One voxel is 6.25 cm unless the
//! item says 3 cm (small plants).

use crate::PropModel;
use crate::c::*;
use crate::grid::{Grid, noise, smooth};
use crate::props::PropDef;
use glam::Vec3;

pub const NATURE: &[PropDef] = &[
    ("tree_oak", "A broad oak, about 6 m tall.", &["nature", "tree", "forest"], oak),
    (
        "tree_oak_small",
        "A young oak, about 3.5 m.",
        &["nature", "tree", "forest"],
        oak_small,
    ),
    (
        "tree_oak_large",
        "A huge old oak, about 9 m, a landmark.",
        &["nature", "tree", "forest", "landmark"],
        oak_large,
    ),
    ("tree_pine", "A pine, about 8 m.", &["nature", "tree", "forest", "mountain"], pine),
    (
        "tree_pine_small",
        "A small pine, about 4 m.",
        &["nature", "tree", "forest", "mountain"],
        pine_small,
    ),
    ("tree_birch", "A white birch, about 6 m.", &["nature", "tree", "forest"], birch),
    (
        "tree_autumn",
        "An oak in autumn colours.",
        &["nature", "tree", "forest", "autumn"],
        autumn,
    ),
    ("tree_dead", "A dead, bare tree.", &["nature", "tree", "spooky"], dead_tree),
    ("bush", "A round green bush, 1 m.", &["nature", "plant", "bush"], bush),
    (
        "bush_berry",
        "A bush with red berries.",
        &["nature", "plant", "bush", "food"],
        bush_berry,
    ),
    ("rock_small", "A small grey rock, 0.5 m.", &["nature", "rock"], rock_small),
    ("rock_large", "A large rock, 2 m.", &["nature", "rock", "mountain"], rock_large),
    (
        "boulder_mossy",
        "A big mossy boulder, 3 m.",
        &["nature", "rock", "forest", "landmark"],
        boulder,
    ),
    ("stump", "A tree stump with rings on top.", &["nature", "wood", "forest"], stump),
    (
        "log_fallen",
        "A fallen mossy log, 3 m along x.",
        &["nature", "wood", "forest"],
        log_fallen,
    ),
    (
        "mushroom_red",
        "A red toadstool with white spots (3 cm voxels).",
        &["nature", "plant", "forest", "magic"],
        mushroom,
    ),
    (
        "mushrooms_cluster",
        "A cluster of brown and red mushrooms (3 cm voxels).",
        &["nature", "plant", "forest"],
        mushrooms,
    ),
    (
        "flowers_yellow",
        "A patch of yellow flowers (3 cm voxels).",
        &["nature", "plant", "flower"],
        flowers_yellow,
    ),
    (
        "flowers_blue",
        "A patch of blue flowers (3 cm voxels).",
        &["nature", "plant", "flower"],
        flowers_blue,
    ),
    (
        "flowers_red",
        "A patch of red flowers (3 cm voxels).",
        &["nature", "plant", "flower"],
        flowers_red,
    ),
    (
        "grass_tuft",
        "A tuft of tall grass (3 cm voxels); scatter many.",
        &["nature", "plant", "grass"],
        grass_tuft,
    ),
    (
        "reeds",
        "Reeds for a pond edge (3 cm voxels).",
        &["nature", "plant", "water"],
        reeds,
    ),
    (
        "crystal_cluster",
        "Glowing blue crystals, 1 m.",
        &["nature", "magic", "cave", "light"],
        crystals,
    ),
];

fn world(grid: Grid) -> PropModel {
    PropModel { detail: 1, grid }
}

fn fine(grid: Grid) -> PropModel {
    PropModel { detail: 2, grid }
}

/// A trunk with roots and branches, then a crown of lumpy leaf balls.
struct TreeShape {
    w: i32,
    h: i32,
    trunk_r: f32,
    trunk_h: f32,
    crowns: Vec<([f32; 3], [f32; 3])>,
    seed: u32,
    bark: u8,
    leaves: [u8; 3],
}

fn tree(t: TreeShape) -> Grid {
    let mut g = Grid::new(t.w, t.h, t.w);
    let c = t.w as f32 / 2.0;
    // Trunk: tapering, leaning a little.
    let lean = Vec3::new(noise(1, 0, 0, t.seed) - 0.5, 0.0, noise(2, 0, 0, t.seed) - 0.5) * 3.0;
    let top = Vec3::new(c, t.trunk_h, c) + lean;
    g.line2([c, 0.0, c], top.to_array(), t.trunk_r, t.trunk_r * 0.6, t.bark);
    // Roots flare at the base.
    for k in 0..5 {
        let a = k as f32 / 5.0 * std::f32::consts::TAU + noise(k, 3, 0, t.seed);
        let (s, co) = a.sin_cos();
        let r = t.trunk_r * 2.2;
        g.line2(
            [c, t.trunk_r * 1.2, c],
            [c + co * r, 0.3, c + s * r],
            t.trunk_r * 0.55,
            t.trunk_r * 0.25,
            t.bark,
        );
    }
    // Branches to each crown ball.
    for (centre, _) in &t.crowns {
        let from = Vec3::new(c, t.trunk_h * 0.6, c) + lean * 0.6;
        g.line2(from.to_array(), *centre, t.trunk_r * 0.45, t.trunk_r * 0.2, t.bark);
    }
    for (i, (centre, r)) in t.crowns.iter().enumerate() {
        g.lumpy(*centre, *r, 0.28, t.seed + i as u32, t.leaves[0]);
    }
    // Shade: darker underneath, lighter on top, speckled.
    let (lo, hi) = (t.leaves[1], t.leaves[2]);
    let base = t.leaves[0];
    let copy = g.clone();
    g.paint(|x, y, z, col| {
        if col != base {
            return col;
        }
        let n = smooth(Vec3::new(x as f32, y as f32, z as f32), 3.0, t.seed + 50);
        let above_air = copy.get(x, y + 1, z) == 0;
        if above_air && n > 0.45 {
            hi
        } else if copy.get(x, y - 1, z) == 0 || n < 0.3 {
            lo
        } else {
            base
        }
    });
    g.paint(|x, y, z, col| {
        if col == t.bark && noise(x, y / 2, z, t.seed) < 0.2 {
            WOOD_D
        } else {
            col
        }
    });
    g
}

fn crown_ring(c: f32, y: f32, spread: f32, r: f32, n: u32, seed: u32) -> Vec<([f32; 3], [f32; 3])> {
    let mut v = vec![([c, y + r * 0.5, c], [r * 1.1, r * 0.9, r * 1.1])];
    for k in 0..n {
        let a = k as f32 / n as f32 * std::f32::consts::TAU + noise(k as i32, 0, 0, seed) * 0.8;
        let (s, co) = a.sin_cos();
        let rr = r * (0.75 + 0.3 * noise(k as i32, 1, 0, seed));
        v.push((
            [
                c + co * spread,
                y - rr * 0.1 + noise(k as i32, 2, 0, seed) * r * 0.4,
                c + s * spread,
            ],
            [rr, rr * 0.8, rr],
        ));
    }
    v
}

fn oak_of(scale: f32, seed: u32, leaves: [u8; 3]) -> Grid {
    let w = (64.0 * scale) as i32;
    let h = (96.0 * scale) as i32;
    let c = w as f32 / 2.0;
    tree(TreeShape {
        w,
        h,
        trunk_r: 3.2 * scale,
        trunk_h: 55.0 * scale,
        crowns: crown_ring(c, 62.0 * scale, 16.0 * scale, 15.0 * scale, 5, seed),
        seed,
        bark: BARK,
        leaves,
    })
    .trimmed()
}

fn oak() -> PropModel {
    world(oak_of(1.0, 1, [LEAF, LEAF_D, LEAF_L]))
}

fn oak_small() -> PropModel {
    world(oak_of(0.6, 2, [LEAF, LEAF_D, LEAF_L]))
}

fn oak_large() -> PropModel {
    world(oak_of(1.5, 3, [LEAF, LEAF_D, LEAF_L]))
}

fn autumn() -> PropModel {
    world(oak_of(1.0, 4, [LEAF_A, BRIGHT_RED, YELLOW]))
}

fn pine_of(scale: f32, seed: u32) -> Grid {
    let w = (48.0 * scale) as i32;
    let h = (130.0 * scale) as i32;
    let c = w as f32 / 2.0;
    let mut g = Grid::new(w, h, w);
    g.cyl_y(c, c, 2.4 * scale, 0, h - 4, BARK);
    // Layered skirts of needles, smaller towards the top.
    let layers = 7;
    for k in 0..layers {
        let t = k as f32 / layers as f32;
        let y0 = (20.0 + t * 95.0) * scale;
        let r = (22.0 * (1.0 - t * 0.85)) * scale;
        let lh = 22.0 * scale * (1.0 - t * 0.4);
        g.shape([0, y0 as i32, 0], [w, (y0 + lh) as i32 + 1, w], LEAF_D, |p| {
            let u = (p.y - y0) / lh;
            let rr = r * (1.0 - u) + 1.0;
            let wob = 1.0 + 0.25 * (smooth(p, 4.0, seed + k as u32) - 0.5);
            (p.x - c).powi(2) + (p.z - c).powi(2) <= (rr * wob).powi(2)
        });
    }
    g.paint(|x, y, z, col| if col == LEAF_D && noise(x, y, z, seed) < 0.2 { LEAF } else { col });
    g.trimmed()
}

fn pine() -> PropModel {
    world(pine_of(1.0, 5))
}

fn pine_small() -> PropModel {
    world(pine_of(0.5, 6))
}

fn birch() -> PropModel {
    let w = 48;
    let c = w as f32 / 2.0;
    let mut g = tree(TreeShape {
        w,
        h: 100,
        trunk_r: 2.0,
        trunk_h: 70.0,
        crowns: vec![
            ([c, 78.0, c], [11.0, 14.0, 11.0]),
            ([c - 7.0, 62.0, c + 3.0], [9.0, 10.0, 9.0]),
            ([c + 6.0, 66.0, c - 4.0], [9.0, 11.0, 9.0]),
            ([c + 2.0, 52.0, c + 6.0], [7.0, 8.0, 7.0]),
        ],
        seed: 7,
        bark: WHITE,
        leaves: [LEAF_L, LEAF, YELLOW],
    });
    g.paint(|x, y, z, col| {
        if col == WHITE && noise(x, y / 2, z, 33) < 0.22 {
            BLACK
        } else {
            col
        }
    });
    // WOOD_D speckle from the trunk pass does not suit birch.
    g.paint(|x, y, z, col| {
        if col == WOOD_D {
            if noise(x, y, z, 1) < 0.5 { WHITE } else { BLACK }
        } else {
            col
        }
    });
    world(g.trimmed())
}

fn dead_tree() -> PropModel {
    let (w, h) = (52, 90);
    let c = w as f32 / 2.0;
    let mut g = Grid::new(w, h, w);
    g.line2([c, 0.0, c], [c + 2.0, 60.0, c - 1.0], 3.0, 1.4, BARK);
    let branches = [
        ([c + 1.0, 30.0, c], [c + 18.0, 55.0, c + 4.0]),
        ([c + 1.0, 38.0, c], [c - 16.0, 62.0, c - 6.0]),
        ([c + 2.0, 50.0, c], [c + 6.0, 80.0, c + 14.0]),
        ([c + 2.0, 45.0, c], [c - 4.0, 75.0, c - 18.0]),
        ([c + 12.0, 46.0, c + 2.0], [c + 22.0, 52.0, c + 12.0]),
        ([c - 10.0, 53.0, c - 4.0], [c - 20.0, 70.0, c + 2.0]),
    ];
    for (a, b) in branches {
        g.line2(a, b, 1.3, 0.5, BARK);
    }
    for k in 0..4 {
        let a = k as f32 * 1.6;
        g.line2([c, 3.0, c], [c + a.cos() * 8.0, 0.3, c + a.sin() * 8.0], 1.6, 0.6, BARK);
    }
    g.paint(|x, y, z, _| if noise(x, y / 2, z, 2) < 0.3 { STONE_D } else { BARK });
    world(g.trimmed())
}

fn bush_of(berries: bool) -> Grid {
    let mut g = Grid::new(20, 16, 20);
    g.lumpy([10.0, 6.0, 10.0], [9.0, 9.0, 9.0], 0.3, 12, LEAF);
    g.lumpy([6.0, 4.5, 12.0], [5.0, 5.0, 5.0], 0.3, 13, LEAF);
    g.lumpy([14.0, 4.5, 8.0], [5.0, 5.0, 5.0], 0.3, 14, LEAF);
    let copy = g.clone();
    g.paint(|x, y, z, _| {
        let n = noise(x, y, z, 15);
        if berries && copy.exposed(x, y, z) && n < 0.06 {
            BRIGHT_RED
        } else if copy.get(x, y + 1, z) == 0 && n > 0.6 {
            LEAF_L
        } else if n < 0.3 {
            LEAF_D
        } else {
            LEAF
        }
    });
    g.trimmed()
}

fn bush() -> PropModel {
    world(bush_of(false))
}

fn bush_berry() -> PropModel {
    world(bush_of(true))
}

fn rock(size: [f32; 3], seed: u32, moss: bool) -> Grid {
    let n = [(size[0] * 2.0) as i32 + 2, (size[1] * 2.0) as i32 + 2, (size[2] * 2.0) as i32 + 2];
    let mut g = Grid::new(n[0], n[1], n[2]);
    let c = [n[0] as f32 / 2.0, size[1] * 0.75, n[2] as f32 / 2.0];
    g.lumpy(c, size, 0.3, seed, STONE);
    let copy = g.clone();
    g.paint(|x, y, z, _| {
        let s = smooth(Vec3::new(x as f32, y as f32, z as f32), 3.0, seed + 1);
        if moss && copy.get(x, y + 1, z) == 0 && s > 0.35 {
            MOSS
        } else if s < 0.4 || noise(x, y, z, seed) < 0.1 {
            STONE_D
        } else {
            STONE
        }
    });
    g.trimmed()
}

fn rock_small() -> PropModel {
    world(rock([4.5, 3.5, 4.0], 20, false))
}

fn rock_large() -> PropModel {
    world(rock([16.0, 12.0, 13.0], 21, false))
}

fn boulder() -> PropModel {
    world(rock([24.0, 18.0, 22.0], 22, true))
}

fn stump() -> PropModel {
    let mut g = Grid::new(16, 9, 16);
    g.cyl_y(8.0, 8.0, 5.0, 0, 9, BARK);
    for k in 0..4 {
        let a = k as f32 * 1.57 + 0.4;
        g.line2([8.0, 3.0, 8.0], [8.0 + a.cos() * 7.5, 0.3, 8.0 + a.sin() * 7.5], 2.0, 0.8, BARK);
    }
    g.paint(|x, y, z, c| {
        let d = (((x as f32 - 7.5).powi(2) + (z as f32 - 7.5).powi(2)).sqrt()) as i32;
        if y == 8 && d < 5 {
            if d % 2 == 0 { WOOD_L } else { WOOD }
        } else if noise(x, y, z, 3) < 0.15 {
            MOSS
        } else {
            c
        }
    });
    world(g.trimmed())
}

fn log_fallen() -> PropModel {
    let mut g = Grid::new(48, 9, 10);
    g.cyl_x(4.5, 5.0, 4.4, 0, 48, BARK);
    g.line2([30.0, 6.0, 5.0], [36.0, 8.5, 8.0], 1.2, 0.6, BARK);
    let copy = g.clone();
    g.paint(|x, y, z, c| {
        if x == 0 || x == 47 {
            let d = ((y as f32 - 4.0).powi(2) + (z as f32 - 4.5).powi(2)).sqrt() as i32;
            if d % 2 == 0 { WOOD_L } else { WOOD }
        } else if copy.get(x, y + 1, z) == 0 && smooth(Vec3::new(x as f32, 0.0, z as f32), 4.0, 8) > 0.45 {
            MOSS
        } else {
            c
        }
    });
    world(g)
}

fn mushroom() -> PropModel {
    let mut g = Grid::new(14, 14, 14);
    g.cyl_y(7.0, 7.0, 1.8, 0, 8, WHITE);
    g.shape([0, 7, 0], [14, 14, 14], BRIGHT_RED, |p| {
        let d = ((p.x - 7.0).powi(2) + (p.z - 7.0).powi(2)).sqrt();
        let top = 7.0 + 6.5 * (1.0 - (d / 6.8).powi(2)).max(0.0).sqrt();
        d <= 6.8 && p.y <= top
    });
    let copy = g.clone();
    g.paint(|x, y, z, c| {
        if c == BRIGHT_RED && copy.exposed(x, y, z) && noise(x / 2, y / 2, z / 2, 4) < 0.18 {
            WHITE
        } else {
            c
        }
    });
    fine(g)
}

fn mushrooms() -> PropModel {
    let mut g = Grid::new(20, 12, 20);
    let caps = [
        (5.0, 6.0, 8.0, 4.0, BRIGHT_RED),
        (12.0, 9.0, 6.0, 3.0, FUR_B),
        (14.0, 14.0, 5.0, 2.5, FUR_B),
        (7.0, 14.0, 4.0, 2.0, BRIGHT_RED),
    ];
    for (x, z, h, r, col) in caps {
        g.cyl_y(x, z, r * 0.35, 0, h as i32, WHITE);
        g.ball([x, h, z], [r, r * 0.6, r], col);
    }
    fine(g)
}

fn flowers(petal: u8, seed: u32) -> Grid {
    let mut g = Grid::new(24, 10, 24);
    for k in 0..9 {
        let x = 2.0 + noise(k, 0, 0, seed) * 20.0;
        let z = 2.0 + noise(k, 1, 0, seed) * 20.0;
        let h = 5.0 + noise(k, 2, 0, seed) * 3.0;
        g.line([x, 0.0, z], [x + 0.5, h, z], 0.5, LEAF);
        g.ball([x + 0.5, h + 0.8, z], [1.6, 0.8, 1.6], petal);
        g.set(x as i32, (h + 1.0) as i32, z as i32, YELLOW);
        g.line([x, 1.0, z], [x + 1.5, 2.5, z - 1.0], 0.5, LEAF_L);
    }
    g
}

fn flowers_yellow() -> PropModel {
    fine(flowers(YELLOW, 40))
}

fn flowers_blue() -> PropModel {
    fine(flowers(FLOWER_B, 41))
}

fn flowers_red() -> PropModel {
    fine(flowers(BRIGHT_RED, 42))
}

fn grass_tuft() -> PropModel {
    let mut g = Grid::new(12, 14, 12);
    for k in 0..12 {
        let a = k as f32 * 0.52;
        let h = 8.0 + noise(k, 0, 0, 50) * 5.0;
        let col = if k % 3 == 0 { LEAF_L } else { LEAF };
        g.line([6.0, 0.0, 6.0], [6.0 + a.cos() * 4.5, h, 6.0 + a.sin() * 4.5], 0.5, col);
    }
    fine(g)
}

fn reeds() -> PropModel {
    let mut g = Grid::new(16, 40, 16);
    for k in 0..10 {
        let x = 2.0 + noise(k, 0, 0, 60) * 12.0;
        let z = 2.0 + noise(k, 1, 0, 60) * 12.0;
        let h = 24.0 + noise(k, 2, 0, 60) * 12.0;
        g.line([x, 0.0, z], [x + 1.0, h, z + 0.5], 0.5, LEAF_D);
        if k % 2 == 0 {
            g.line([x + 0.9, h - 6.0, z + 0.5], [x + 1.0, h - 1.0, z + 0.5], 0.9, FUR_B);
        }
    }
    fine(g)
}

fn crystals() -> PropModel {
    let mut g = Grid::new(18, 18, 18);
    g.lumpy([9.0, 1.0, 9.0], [7.0, 2.5, 7.0], 0.3, 70, STONE_D);
    let spikes = [
        ([9.0, 1.0, 9.0], [9.0, 17.0, 9.5], 2.4),
        ([8.0, 1.0, 8.0], [3.0, 11.0, 5.0], 1.8),
        ([10.0, 1.0, 10.0], [15.0, 10.0, 13.0], 1.7),
        ([9.0, 1.0, 10.0], [8.0, 9.0, 16.0], 1.4),
        ([10.0, 1.0, 8.0], [14.0, 8.0, 3.0], 1.3),
    ];
    for (a, b, r) in spikes {
        g.line2(a, b, r, 0.3, CRYSTAL);
    }
    world(g)
}
