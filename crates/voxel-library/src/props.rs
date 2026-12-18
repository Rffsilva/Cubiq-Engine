//! Village props: containers, furniture, street things and building
//! pieces. One voxel is 6.25 cm; fronts face +x.

use crate::PropModel;
use crate::c::*;
use crate::grid::{Grid, noise};

/// Name, description, tags, maker.
pub type PropDef = (&'static str, &'static str, &'static [&'static str], fn() -> PropModel);

pub const PROPS: &[PropDef] = &[
    (
        "crate",
        "A wooden crate, 0.75 m, braced planks.",
        &["container", "village", "wood"],
        crate_big,
    ),
    (
        "crate_small",
        "A small wooden crate, 0.5 m; stack on bigger ones.",
        &["container", "village", "wood"],
        crate_small,
    ),
    (
        "barrel",
        "An oak barrel with iron hoops, 0.9 m.",
        &["container", "village", "wood"],
        barrel,
    ),
    (
        "chest",
        "A treasure chest with iron bands and a gold lock, front faces +x.",
        &["container", "treasure", "wood"],
        chest,
    ),
    ("sack", "A tied sack of grain, 0.6 m.", &["container", "village", "farm"], sack),
    ("clay_pot", "A clay pot, 0.6 m.", &["container", "village"], clay_pot),
    (
        "basket_apples",
        "A woven basket full of apples.",
        &["container", "farm", "food"],
        basket,
    ),
    ("table", "A plank table, 1.25 x 0.75 m, 0.75 m high.", &["furniture", "wood"], table),
    (
        "chair",
        "A wooden chair, seat 0.45 m high, facing +x.",
        &["furniture", "wood"],
        chair,
    ),
    ("bench", "A long bench, 1.5 m.", &["furniture", "wood", "village"], bench),
    (
        "bed",
        "A bed with a red blanket and a pillow at the -x end.",
        &["furniture", "house"],
        bed,
    ),
    (
        "bookshelf",
        "A 2 m bookshelf full of books, front faces +x.",
        &["furniture", "house"],
        bookshelf,
    ),
    ("stool", "A three-legged stool.", &["furniture", "wood"], stool),
    (
        "fence",
        "A 2 m fence section along z, 1 m high; line them up end to end.",
        &["village", "farm", "wall"],
        fence,
    ),
    (
        "gate",
        "A 2 m wooden gate along z that fits between fences.",
        &["village", "farm", "wall"],
        gate,
    ),
    (
        "lamp_post",
        "A 3 m iron lamp post with a glowing lantern.",
        &["village", "light", "street"],
        lamp_post,
    ),
    (
        "well",
        "A stone well with a roof, rope and bucket.",
        &["village", "water", "landmark"],
        well,
    ),
    ("signpost", "A signpost with two arrow boards.", &["village", "street"], signpost),
    (
        "market_stall",
        "A market stall with a striped awning and goods, front faces +x.",
        &["village", "market", "landmark"],
        market_stall,
    ),
    (
        "cart",
        "A wooden hand cart, handles towards +x.",
        &["village", "farm", "vehicle"],
        cart,
    ),
    ("haystack", "A round haystack, 1.5 m.", &["farm", "village"], haystack),
    ("woodpile", "A pile of split logs.", &["village", "farm", "wood"], woodpile),
    ("anvil", "A blacksmith's anvil on a stump.", &["village", "smithy"], anvil),
    (
        "campfire",
        "A ring of stones with logs and glowing embers; add the fire effect on top.",
        &["light", "camp", "fire"],
        campfire,
    ),
    (
        "torch",
        "A standing torch, 1.4 m, flame glows (3 cm voxels).",
        &["light", "fire", "dungeon"],
        torch,
    ),
    (
        "ladder",
        "A 3 m wooden ladder (along z, lean it on a wall).",
        &["village", "wood"],
        ladder,
    ),
    (
        "door",
        "A 2.25 m plank door with iron hinges (thin along x).",
        &["house", "wood"],
        door,
    ),
    ("tent", "A green canvas tent, opening towards +x.", &["camp", "cloth"], tent),
    (
        "cottage",
        "A small timber-framed cottage, 5 x 6 m, thatched roof, door at +x.",
        &["house", "building", "village", "landmark"],
        cottage,
    ),
    (
        "wall_stone",
        "A 2 m section of stone wall with battlements, along z.",
        &["wall", "castle", "building"],
        wall_stone,
    ),
    (
        "tower_watch",
        "A wooden watchtower, 7 m, with a ladder and a lookout.",
        &["building", "village", "landmark"],
        tower_watch,
    ),
    (
        "bridge_plank",
        "A 4 m plank footbridge along x with rope rails.",
        &["village", "water", "wood"],
        bridge,
    ),
];

fn world(grid: Grid) -> PropModel {
    PropModel { detail: 1, grid }
}

/// Plank colours with seams every `w` voxels along `u`, a little varied.
fn plank(u: i32, w: i32, seed: u32) -> u8 {
    let n = noise(u / w, 0, 0, seed);
    if u % w == 0 {
        WOOD_D
    } else if n < 0.35 {
        WOOD
    } else {
        WOOD_L
    }
}

fn crate_of(n: i32) -> Grid {
    let mut g = Grid::new(n, n, n);
    g.fill([0, 0, 0], [n, n, n], WOOD_L);
    g.hollow(1);
    let e = |v: i32| v <= 0 || v >= n - 1;
    g.paint(|x, y, z, _| {
        let edges = e(x) as i32 + e(y) as i32 + e(z) as i32;
        if edges >= 2 {
            return WOOD_D;
        }
        // A diagonal brace on each side face.
        let (u, v) = if e(x) {
            (z, y)
        } else if e(z) {
            (x, y)
        } else {
            (x, z)
        };
        if (u - v).abs() <= 0 && !e(y) {
            WOOD_D
        } else {
            plank(v, 4, (x * 7 + z) as u32)
        }
    });
    g
}

fn crate_big() -> PropModel {
    world(crate_of(12))
}

fn crate_small() -> PropModel {
    world(crate_of(8))
}

fn barrel() -> PropModel {
    let h = 14;
    let mut g = Grid::new(12, h, 12);
    for y in 0..h {
        let t = (y as f32 + 0.5) / h as f32;
        let r = 4.6 + 1.3 * (t * std::f32::consts::PI).sin();
        g.cyl_y(6.0, 6.0, r, y, y + 1, WOOD);
    }
    g.paint(|x, y, z, _| {
        if y == 2 || y == 3 || y == h - 3 || y == h - 4 {
            return IRON;
        }
        if y == h - 1 && (x - 6).pow(2) + (z - 6).pow(2) < 14 {
            return WOOD_D;
        }
        let a = ((z as f32 - 5.5).atan2(x as f32 - 5.5) + 3.2) * 3.0;
        if (a as i32) % 2 == 0 { WOOD } else { WOOD_L }
    });
    world(g)
}

fn chest() -> PropModel {
    let (dx, w) = (9, 14);
    let mut g = Grid::new(dx, 11, w);
    g.fill([0, 0, 0], [dx, 6, w], WOOD);
    // A rounded lid.
    g.shape([0, 6, 0], [dx, 11, w], WOOD, |p| {
        let u = (p.x - dx as f32 / 2.0) / (dx as f32 / 2.0);
        p.y - 6.0 <= 4.6 * (1.0 - u * u).max(0.0).sqrt()
    });
    g.paint(|x, y, z, _| {
        if z <= 1 || z >= w - 2 || (z == w / 2 && y < 6) {
            IRON
        } else if y == 5 || y == 6 {
            WOOD_D
        } else if x == dx - 1 && (z == 6 || z == 7) && (4..=6).contains(&y) {
            GOLD
        } else {
            plank(z, 3, 3)
        }
    });
    world(g)
}

fn sack() -> PropModel {
    let mut g = Grid::new(10, 11, 10);
    g.lumpy([5.0, 4.0, 5.0], [4.6, 4.5, 4.6], 0.08, 11, ROPE);
    g.fill([0, 0, 0], [10, 1, 10], 0);
    g.lumpy([5.0, 3.5, 5.0], [4.6, 3.6, 4.6], 0.05, 11, ROPE);
    g.cyl_y(5.0, 5.0, 1.6, 8, 11, ROPE);
    g.cyl_y(5.0, 5.0, 2.0, 8, 9, WOOD_D);
    g.paint(|x, y, z, c| if c == ROPE && noise(x, y, z, 5) < 0.15 { HAY } else { c });
    world(g.trimmed())
}

fn clay_pot() -> PropModel {
    let h = 10;
    let mut g = Grid::new(10, h, 10);
    for y in 0..h {
        let t = y as f32 / h as f32;
        let r = if t < 0.75 {
            2.8 + 2.0 * (t / 0.75 * std::f32::consts::PI).sin()
        } else {
            2.4 + (t - 0.75) * 4.0
        };
        g.cyl_y(5.0, 5.0, r, y, y + 1, TILE);
    }
    g.cyl_y(5.0, 5.0, 2.0, 3, h, 0);
    g.paint(|_, y, _, c| if y == 4 || y == 5 { WOOD_D } else { c });
    world(g)
}

fn basket() -> PropModel {
    let mut g = Grid::new(11, 8, 11);
    g.cyl_y(5.5, 5.5, 5.4, 0, 5, WOOD_L);
    g.cyl_y(5.5, 5.5, 4.3, 1, 5, 0);
    g.paint(|x, y, z, _| if (x + y + z) % 2 == 0 { WOOD_L } else { ROPE });
    for (i, (ax, az)) in [(3.5, 4.0), (6.5, 3.5), (4.5, 7.0), (7.5, 6.5), (5.5, 5.5)].iter().enumerate() {
        let y = if i == 4 { 6.0 } else { 4.8 };
        g.ball([*ax, y, *az], [1.6, 1.5, 1.6], BRIGHT_RED);
    }
    world(g)
}

fn table() -> PropModel {
    let (dx, h, w) = (12, 12, 20);
    let mut g = Grid::new(dx, h, w);
    g.fill([0, h - 2, 0], [dx, h, w], WOOD_L);
    g.paint(|_, _, z, _| plank(z, 4, 9));
    for (x, z) in [(1, 1), (dx - 3, 1), (1, w - 3), (dx - 3, w - 3)] {
        g.fill([x, 0, z], [x + 2, h - 2, z + 2], WOOD_D);
    }
    g.fill([2, 3, 2], [3, 4, w - 2], WOOD_D);
    g.fill([dx - 3, 3, 2], [dx - 2, 4, w - 2], WOOD_D);
    world(g)
}

fn chair() -> PropModel {
    let mut g = Grid::new(9, 16, 8);
    g.fill([0, 6, 0], [9, 7, 8], WOOD_L);
    for (x, z) in [(0, 0), (7, 0), (0, 6), (7, 6)] {
        g.fill([x, 0, z], [x + 2, 6, z + 2], WOOD_D);
    }
    // Back at -x.
    g.fill([0, 7, 0], [1, 16, 2], WOOD_D);
    g.fill([0, 7, 6], [1, 16, 8], WOOD_D);
    g.fill([0, 10, 0], [1, 15, 8], WOOD);
    world(g)
}

fn bench() -> PropModel {
    let mut g = Grid::new(6, 7, 24);
    g.fill([0, 5, 0], [6, 7, 24], WOOD);
    g.paint(|x, _, _, _| if x % 3 == 0 { WOOD_D } else { WOOD });
    for z in [2, 20] {
        g.fill([1, 0, z], [5, 5, z + 2], WOOD_D);
    }
    world(g)
}

fn bed() -> PropModel {
    let (l, h, w) = (32, 13, 16);
    let mut g = Grid::new(l, h, w);
    g.fill([0, 1, 0], [l, 4, w], WOOD_D);
    for (x, z) in [(0, 0), (l - 2, 0), (0, w - 2), (l - 2, w - 2)] {
        g.fill([x, 0, z], [x + 2, 1, z + 2], WOOD_D);
    }
    g.fill([0, 4, 0], [2, 13, w], WOOD_D);
    g.fill([0, 11, 1], [2, 13, w - 1], WOOD);
    g.fill([l - 2, 4, 0], [l, 8, w], WOOD_D);
    g.fill([2, 4, 1], [l - 2, 6, w - 1], WHITE);
    g.fill([3, 6, 3], [8, 8, w - 3], WHITE);
    g.fill([10, 6, 0], [l - 2, 7, w], RED);
    g.fill([10, 4, 0], [l - 2, 6, 1], RED);
    g.fill([10, 4, w - 1], [l - 2, 6, w], RED);
    g.paint(|x, y, z, c| if c == RED && (x + z) % 6 == 0 && y == 6 { WHITE } else { c });
    world(g)
}

fn bookshelf() -> PropModel {
    let (d, h, w) = (6, 32, 16);
    let mut g = Grid::new(d, h, w);
    g.fill([0, 0, 0], [d, h, w], WOOD_D);
    // Open shelves with books.
    let colours = [RED, BLUE, GREEN, PURPLE, PAPER, WOOD, BLACK];
    for s in 0..4 {
        let y0 = 1 + s * 8;
        g.fill([1, y0, 1], [d, y0 + 7, w - 1], 0);
        let mut z = 1;
        while z < w - 1 {
            let k = (noise(s, z, 0, 77) * colours.len() as f32) as usize;
            let bh = 4 + (noise(s, z, 1, 78) * 3.0) as i32;
            let bw = 1 + (noise(s, z, 2, 79) < 0.3) as i32;
            if noise(s, z, 3, 80) > 0.12 {
                g.fill([1, y0, z], [d - 1, y0 + bh, (z + bw).min(w - 1)], colours[k]);
            }
            z += bw;
        }
    }
    world(g)
}

fn stool() -> PropModel {
    let mut g = Grid::new(8, 8, 8);
    g.cyl_y(4.0, 4.0, 3.6, 7, 8, WOOD_L);
    for (x, z) in [(1.8, 2.0), (6.2, 2.0), (4.0, 6.4)] {
        g.line([x, 0.0, z], [4.0 + (x - 4.0) * 0.6, 7.0, 4.0 + (z - 4.0) * 0.6], 0.6, WOOD_D);
    }
    world(g)
}

fn fence() -> PropModel {
    let (h, w) = (16, 32);
    let mut g = Grid::new(2, h + 1, w);
    for z in [0, w - 2] {
        g.fill([0, 0, z], [2, h, z + 2], WOOD_D);
        g.fill([0, h, z], [2, h + 1, z + 1], WOOD_D);
    }
    for y in [5, 11] {
        g.fill([0, y, 0], [2, y + 2, w], WOOD);
    }
    world(g)
}

fn gate() -> PropModel {
    let (h, w) = (16, 32);
    let mut g = Grid::new(2, h, w);
    for y in [2, 7, 12] {
        g.fill([0, y, 1], [2, y + 2, w - 1], WOOD_L);
    }
    for z in [1, w - 3] {
        g.fill([0, 1, z], [2, h - 1, z + 2], WOOD);
    }
    // A diagonal brace and an iron latch.
    g.line([1.0, 2.5, 3.0], [1.0, 13.5, w as f32 - 3.0], 0.8, WOOD);
    g.fill([0, 8, w - 4], [2, 10, w - 2], IRON);
    g.fill([0, 0, 1], [2, 1, w - 1], WOOD);
    world(g)
}

fn lamp_post() -> PropModel {
    let mut g = Grid::new(8, 48, 8);
    g.fill([1, 0, 1], [7, 3, 7], STONE);
    g.fill([2, 3, 2], [6, 4, 6], STONE_D);
    g.fill([3, 4, 3], [5, 39, 5], IRON);
    // Lantern: iron frame, glowing panes.
    g.fill([1, 39, 1], [7, 40, 7], IRON);
    g.fill([1, 40, 1], [7, 45, 7], LAMP);
    g.paint(|x, y, z, c| {
        if c == LAMP && ((x == 1 || x == 6) && (z == 1 || z == 6)) && y < 45 {
            IRON
        } else {
            c
        }
    });
    g.cone_y(4.0, 4.0, 3.8, 0.6, 45, 48, IRON);
    world(g)
}

fn well() -> PropModel {
    let n = 24;
    let mut g = Grid::new(n, 40, n);
    let cx = n as f32 / 2.0;
    g.cyl_y(cx, cx, 10.5, 0, 11, STONE);
    g.cyl_y(cx, cx, 7.5, 1, 11, 0);
    g.cyl_y(cx, cx, 7.5, 1, 6, WATER);
    g.paint(|x, y, z, c| {
        if c == STONE && (noise(x / 2, y, z / 2, 21) < 0.3 || y % 3 == 0) {
            STONE_D
        } else {
            c
        }
    });
    g.fill([2, 11, 2], [n - 2, 12, n - 2], 0);
    // Posts, crossbar, rope and bucket.
    for z in [1, n - 3] {
        g.fill([11, 10, z], [13, 32, z + 2], WOOD_D);
    }
    g.cyl_z(12.0, 27.0, 1.0, 1, n - 1, WOOD);
    g.fill([12, 17, 12], [13, 27, 13], ROPE);
    g.cyl_y(12.5, 12.5, 2.2, 13, 17, WOOD);
    g.fill([11, 16, 11], [14, 17, 14], IRON);
    // Gable roof along z.
    g.shape([0, 31, 0], [n, 40, n], TILE, |p| {
        let d = (p.x - cx).abs();
        let top = 39.5 - d * 0.75;
        p.y <= top && p.y >= top - 1.6
    });
    world(g)
}

fn signpost() -> PropModel {
    let mut g = Grid::new(4, 32, 22);
    g.fill([1, 0, 10], [3, 30, 12], WOOD_D);
    g.cone_y(2.0, 11.0, 1.5, 0.3, 30, 32, WOOD_D);
    // Arrow boards pointing +z and -z.
    g.shape([1, 22, 0], [3, 26, 22], WOOD_L, |p| {
        let tip = 22.0 - (p.y - 24.0).abs();
        p.z >= 9.0 && p.z <= tip
    });
    g.shape([1, 15, 0], [3, 19, 22], WOOD_L, |p| {
        let tip = (p.y - 17.0).abs();
        p.z <= 13.0 && p.z >= tip
    });
    g.paint(|_, y, z, c| {
        if c == WOOD_L && (y == 24 || y == 17) && z % 3 == 1 {
            BLACK
        } else {
            c
        }
    });
    world(g)
}

fn market_stall() -> PropModel {
    let (d, h, w) = (24, 40, 32);
    let mut g = Grid::new(d, h, w);
    g.fill([10, 0, 1], [20, 14, w - 1], WOOD);
    g.paint(|_, y, z, _| plank(z + y / 7 * 2, 4, 31));
    g.fill([10, 14, 0], [21, 15, w], WOOD_L);
    for (x, z) in [(10, 0), (10, w - 2), (0, 0), (0, w - 2)] {
        let top = if x == 0 { 30 } else { 36 };
        g.fill([x + 1, 0, z], [x + 3, top, z + 2], WOOD_D);
    }
    // Striped awning sloping down towards the back.
    g.shape([0, 28, 0], [d, h, w], RED, |p| {
        let top = 30.0 + p.x * 0.4;
        p.y <= top && p.y >= top - 1.5
    });
    g.paint(|_, y, z, c| if c == RED && (z / 4) % 2 == 1 && y >= 28 { WHITE } else { c });
    // Goods: apples, bread, a crate.
    for i in 0..6 {
        let z = 3.0 + i as f32 * 4.5;
        g.ball([15.0, 16.0, z], [1.6, 1.4, 1.6], if i % 2 == 0 { BRIGHT_RED } else { YELLOW });
    }
    g.fill([12, 15, 22], [18, 19, 28], WOOD_L);
    world(g)
}

fn cart() -> PropModel {
    let (l, w) = (36, 22);
    let mut g = Grid::new(l, 17, w);
    g.fill([0, 6, 2], [24, 8, w - 2], WOOD);
    g.paint(|x, _, _, _| plank(x, 4, 41));
    g.fill([0, 8, 2], [24, 14, 3], WOOD_L);
    g.fill([0, 8, w - 3], [24, 14, w - 2], WOOD_L);
    g.fill([0, 8, 2], [1, 14, w - 2], WOOD_L);
    for z in [4.0, w as f32 - 4.0] {
        g.line([20.0, 7.0, z], [35.5, 9.0, z], 0.9, WOOD_D);
    }
    for z0 in [0, w - 2] {
        g.cyl_z(12.0, 6.0, 6.0, z0, z0 + 2, WOOD_D);
        g.cyl_z(12.0, 6.0, 4.8, z0, z0 + 2, 0);
        g.cyl_z(12.0, 6.0, 1.3, z0, z0 + 2, IRON);
        for a in 0..4 {
            let t = a as f32 * std::f32::consts::FRAC_PI_4;
            let (s, c) = t.sin_cos();
            g.line(
                [12.0 - c * 5.0, 6.0 - s * 5.0, z0 as f32 + 1.0],
                [12.0 + c * 5.0, 6.0 + s * 5.0, z0 as f32 + 1.0],
                0.5,
                WOOD,
            );
        }
    }
    g.cyl_z(12.0, 6.0, 0.8, 0, w, IRON);
    world(g)
}

fn haystack() -> PropModel {
    let mut g = Grid::new(26, 22, 26);
    g.lumpy([13.0, 4.0, 13.0], [12.5, 17.5, 12.5], 0.06, 3, HAY);
    g.paint(|x, y, z, _| if noise(x, y, z, 13) < 0.3 { THATCH } else { HAY });
    world(g.trimmed())
}

fn woodpile() -> PropModel {
    let mut g = Grid::new(16, 12, 26);
    let r = 2.4;
    for row in 0..3 {
        let n = 3 - row;
        for i in 0..n {
            let x = 2.5 + i as f32 * 5.0 + row as f32 * 2.5 + 0.5;
            let y = r + row as f32 * 4.3;
            let z0 = (noise(row, i, 0, 9) * 3.0) as i32;
            g.cyl_z(x, y, r, z0, 23 + z0, BARK);
        }
    }
    // Cut ends: the first and last voxel of each log along z.
    let copy = g.clone();
    g.paint(|x, y, z, c| {
        if copy.get(x, y, z - 1) == 0 || copy.get(x, y, z + 1) == 0 {
            WOOD_L
        } else {
            c
        }
    });
    world(g.trimmed())
}

fn anvil() -> PropModel {
    let mut g = Grid::new(18, 17, 10);
    g.cyl_y(9.0, 5.0, 4.8, 0, 7, WOOD);
    g.paint(|x, y, z, _| {
        if y == 6 && ((x - 9).pow(2) + (z - 5).pow(2)) % 5 == 0 {
            WOOD_L
        } else {
            BARK
        }
    });
    g.fill([6, 7, 3], [12, 9, 7], IRON);
    g.fill([7, 9, 4], [11, 12, 6], IRON);
    g.fill([3, 12, 2], [15, 16, 8], IRON);
    g.line2([15.0, 14.0, 5.0], [18.0, 14.5, 5.0], 2.0, 0.6, IRON);
    world(g)
}

fn campfire() -> PropModel {
    let mut g = Grid::new(20, 7, 20);
    for k in 0..10 {
        let a = k as f32 / 10.0 * std::f32::consts::TAU;
        let (s, c) = a.sin_cos();
        g.lumpy(
            [10.0 + c * 8.0, 1.0, 10.0 + s * 8.0],
            [1.8, 1.6, 1.8],
            0.2,
            k,
            if k % 3 == 0 { STONE_D } else { STONE },
        );
    }
    g.line([4.5, 1.2, 6.0], [15.5, 4.0, 14.0], 1.2, BARK);
    g.line([15.0, 1.2, 5.0], [5.0, 4.0, 15.0], 1.2, BARK);
    g.line([10.0, 1.0, 3.5], [10.0, 4.5, 16.5], 1.1, WOOD_D);
    g.cyl_y(10.0, 10.0, 3.0, 0, 2, EMBER);
    g.cone_y(10.0, 10.0, 2.5, 0.4, 3, 7, FLAME);
    world(g)
}

fn torch() -> PropModel {
    // 3.125 cm voxels.
    let mut g = Grid::new(8, 46, 8);
    g.fill([3, 0, 3], [5, 38, 5], WOOD_D);
    g.fill([2, 34, 2], [6, 39, 6], ROPE);
    g.cyl_y(4.0, 4.0, 1.3, 39, 41, EMBER);
    g.cone_y(4.0, 4.0, 2.6, 0.3, 40, 46, FLAME);
    PropModel { detail: 2, grid: g }
}

fn ladder() -> PropModel {
    let mut g = Grid::new(2, 48, 10);
    g.fill([0, 0, 0], [2, 48, 2], WOOD);
    g.fill([0, 0, 8], [2, 48, 10], WOOD);
    for y in (3..48).step_by(6) {
        g.fill([0, y, 2], [2, y + 1, 8], WOOD_L);
    }
    world(g)
}

fn door() -> PropModel {
    let (h, w) = (36, 16);
    let mut g = Grid::new(2, h, w);
    g.fill([0, 0, 0], [2, h, w], WOOD);
    g.paint(|_, _, z, _| plank(z, 4, 51));
    for y in [5, h - 7] {
        g.fill([0, y, 0], [2, y + 2, 10], IRON);
    }
    g.fill([2 - 1, 16, w - 4], [2, 20, w - 2], IRON);
    g.set(0, 17, w - 3, 0);
    g.set(0, 18, w - 3, 0);
    // Rounded top.
    g.shape([0, h - 5, 0], [2, h, w], 0, |p| {
        let u = (p.z - w as f32 / 2.0) / (w as f32 / 2.0);
        p.y > h as f32 - 5.0 + 5.0 * (1.0 - u * u).max(0.0).sqrt()
    });
    world(g)
}

fn tent() -> PropModel {
    let (l, h, w) = (40, 30, 34);
    let mut g = Grid::new(l, h, w);
    let cz = w as f32 / 2.0;
    g.shape([0, 0, 0], [l, h, w], GREEN, |p| {
        let half = (h as f32 - p.y) * (cz / h as f32);
        let d = (p.z - cz).abs();
        d <= half && d >= half - 1.6
    });
    // Back wall closed, front open in the middle.
    g.shape([0, 0, 0], [2, h, w], GREEN, |p| {
        (p.z - cz).abs() <= (h as f32 - p.y) * (cz / h as f32)
    });
    g.shape([l - 2, 0, 0], [l, h, w], GREEN, |p| {
        let d = (p.z - cz).abs();
        d <= (h as f32 - p.y) * (cz / h as f32) && (d > 5.0 || p.y > 18.0)
    });
    g.paint(|x, _, _, c| if x % 8 == 0 { LEAF_D } else { c });
    g.fill([l - 1, 0, w / 2 - 1], [l, h, w / 2 + 1], WOOD_D);
    g.fill([0, 0, w / 2 - 1], [1, h, w / 2 + 1], WOOD_D);
    g.fill([0, h - 2, w / 2 - 1], [l, h - 1, w / 2 + 1], WOOD_D);
    world(g)
}

fn cottage() -> PropModel {
    let (l, w) = (80, 96);
    let wall = 48;
    let roof_h = 36;
    let mut g = Grid::new(l + 8, wall + roof_h + 8, w + 8);
    let (x0, z0) = (4, 4);
    let (x1, z1) = (x0 + l, z0 + w);
    // Stone footing, plaster walls, plank floor.
    g.fill([x0, 0, z0], [x1, 4, z1], STONE);
    g.paint(|x, y, z, _| if noise(x / 3, y, z / 3, 61) < 0.35 { STONE_D } else { STONE });
    g.fill([x0, 4, z0], [x1, wall, z1], PLASTER);
    g.fill([x0 + 2, 3, z0 + 2], [x1 - 2, wall, z1 - 2], 0);
    g.fill([x0 + 2, 3, z0 + 2], [x1 - 2, 4, z1 - 2], WOOD);
    // Timber frame: corners, sill, mid and top beams, braces.
    let beam = |g: &mut Grid, lo: [i32; 3], hi: [i32; 3]| g.fill(lo, hi, WOOD_D);
    for (x, z) in [(x0, z0), (x1 - 3, z0), (x0, z1 - 3), (x1 - 3, z1 - 3)] {
        beam(&mut g, [x, 4, z], [x + 3, wall, z + 3]);
    }
    for y in [4, 25, wall - 3] {
        beam(&mut g, [x0, y, z0], [x1, y + 2, z0 + 2]);
        beam(&mut g, [x0, y, z1 - 2], [x1, y + 2, z1]);
        beam(&mut g, [x0, y, z0], [x0 + 2, y + 2, z1]);
        beam(&mut g, [x1 - 2, y, z0], [x1, y + 2, z1]);
    }
    for k in 0..3 {
        let za = z0 as f32 + 8.0 + k as f32 * 30.0;
        g.line([x0 as f32 + 0.5, 6.0, za], [x0 as f32 + 0.5, 24.0, za + 14.0], 1.0, WOOD_D);
        g.line([x1 as f32 - 0.5, 6.0, za], [x1 as f32 - 0.5, 24.0, za + 14.0], 1.0, WOOD_D);
    }
    // Door on +x, windows on every side.
    let zc = (z0 + z1) / 2;
    g.fill([x1 - 2, 4, zc - 8], [x1, 40, zc + 8], 0);
    g.fill([x1 - 2, 4, zc - 7], [x1 - 1, 39, zc + 7], WOOD);
    g.paint(|x, y, z, c| {
        if x == x1 - 2 && (zc - 7..zc + 7).contains(&z) && y < 39 {
            if (y == 10 || y == 30) && z < zc + 2 {
                IRON
            } else {
                plank(z, 4, 71)
            }
        } else {
            c
        }
    });
    let window = |g: &mut Grid, axis_x: bool, at: i32, c: i32| {
        let (y0, y1) = (28, 41);
        if axis_x {
            g.fill([at, y0 - 1, c - 7], [at + 2, y1 + 1, c + 7], WOOD_D);
            g.fill([at, y0, c - 6], [at + 2, y1, c + 6], GLASS);
            g.fill([at, y0, c], [at + 2, y1, c + 1], WOOD_D);
        } else {
            g.fill([c - 7, y0 - 1, at], [c + 7, y1 + 1, at + 2], WOOD_D);
            g.fill([c - 6, y0, at], [c + 6, y1, at + 2], GLASS);
            g.fill([c, y0, at], [c + 1, y1, at + 2], WOOD_D);
        }
    };
    for c in [z0 + 20, z1 - 20] {
        window(&mut g, true, x0, c);
        window(&mut g, true, x1 - 2, c);
    }
    let xc = (x0 + x1) / 2;
    window(&mut g, false, z0, xc);
    window(&mut g, false, z1 - 2, xc);
    // Gable ends and a thatched roof along z, overhanging 4 voxels.
    let cx = (x0 + x1) as f32 / 2.0;
    let slope = roof_h as f32 / (l as f32 / 2.0 + 4.0);
    g.shape([x0, wall, z0], [x1, wall + roof_h, z0 + 2], PLASTER, |p| {
        p.y - wall as f32 <= (l as f32 / 2.0 - (p.x - cx).abs()) * slope
    });
    g.shape([x0, wall, z1 - 2], [x1, wall + roof_h, z1], PLASTER, |p| {
        p.y - wall as f32 <= (l as f32 / 2.0 - (p.x - cx).abs()) * slope
    });
    let top = (wall + roof_h + 4) as f32;
    g.shape([0, wall - 4, 0], [l + 8, wall + roof_h + 8, w + 8], THATCH, move |p| {
        let surf = top - (p.x - cx).abs() * slope;
        p.y <= surf && p.y >= surf - 3.2
    });
    g.paint(|x, y, z, c| {
        if c == THATCH {
            if noise(x, y / 2, z, 83) < 0.25 {
                HAY
            } else if y % 5 == 0 {
                WOOD_L
            } else {
                THATCH
            }
        } else {
            c
        }
    });
    // Chimney.
    g.fill([x0 + 14, wall, z1 - 22], [x0 + 22, wall + roof_h + 6, z1 - 14], STONE);
    g.paint(|x, y, z, c| {
        if c == STONE && y > wall && (y % 3 == 0 || noise(x, y, z, 7) < 0.2) {
            STONE_D
        } else {
            c
        }
    });
    g.fill([x0 + 16, wall + 4, z1 - 20], [x0 + 20, wall + roof_h + 6, z1 - 16], 0);
    world(g.trimmed())
}

fn wall_stone() -> PropModel {
    let (d, h, w) = (8, 28, 32);
    let mut g = Grid::new(d, h, w);
    g.fill([0, 0, 0], [d, 24, w], STONE);
    for k in 0..4 {
        if k % 2 == 0 {
            g.fill([0, 24, k * 8], [d, h, k * 8 + 8], STONE);
        }
    }
    g.paint(|x, y, z, _| {
        let row = y / 4;
        let off = if row % 2 == 0 { 0 } else { 4 };
        if y % 4 == 0 || (z + off) % 8 == 0 || (x + off) % 8 == 0 {
            STONE_D
        } else if noise(x / 3, row, (z + off) / 8, 91) < 0.12 {
            MOSS
        } else {
            STONE
        }
    });
    world(g)
}

fn tower_watch() -> PropModel {
    let (n, h) = (40, 112);
    let mut g = Grid::new(n, h, n);
    // Four splayed legs with cross braces.
    for (cx, cz) in [(3.0, 3.0), (37.0, 3.0), (3.0, 37.0), (37.0, 37.0)] {
        g.line([cx, 0.0, cz], [cx + (20.0 - cx) * 0.25, 80.0, cz + (20.0 - cz) * 0.25], 1.5, WOOD_D);
    }
    for y in [20.0f32, 50.0] {
        let k = 1.0 - y / 80.0 * 0.25;
        let a = 20.0 - 17.0 * k;
        let b = 20.0 + 17.0 * k;
        for (p, q) in [([a, b], [b, b]), ([a, a], [b, a]), ([a, a], [a, b]), ([b, a], [b, b])] {
            g.line([p[0], y, p[1]], [q[0], y, q[1]], 0.9, WOOD);
        }
        g.line([a, y, a], [b, y + 26.0, a], 0.8, WOOD);
        g.line([a, y, b], [b, y + 26.0, b], 0.8, WOOD);
    }
    // Platform, railing, roof.
    g.fill([4, 80, 4], [36, 82, 36], WOOD);
    g.paint(|x, y, _, c| if (80..82).contains(&y) && x % 4 == 0 { WOOD_D } else { c });
    for (x, z) in [(4, 4), (34, 4), (4, 34), (34, 34)] {
        g.fill([x, 82, z], [x + 2, 100, z + 2], WOOD_D);
    }
    for (lo, hi) in [
        ([4, 89, 4], [36, 90, 5]),
        ([4, 89, 35], [36, 90, 36]),
        ([4, 89, 4], [5, 90, 36]),
        ([35, 89, 4], [36, 90, 36]),
    ] {
        g.fill(lo, hi, WOOD);
    }
    g.shape([0, 99, 0], [n, h, n], TILE, |p| {
        let d = (p.x - 20.0).abs().max((p.z - 20.0).abs());
        let top = 111.5 - d * 0.6;
        p.y <= top && p.y >= top - 1.8 && d <= 21.0
    });
    // Ladder up the +x side.
    for z in [17, 22] {
        g.line([36.0, 0.0, z as f32 + 0.5], [33.0, 80.0, z as f32 + 0.5], 0.6, WOOD);
    }
    for y in (4..80).step_by(6) {
        let x = 36.0 - y as f32 / 80.0 * 3.0;
        g.line([x, y as f32, 17.5], [x, y as f32, 22.5], 0.5, WOOD_L);
    }
    world(g.trimmed())
}

fn bridge() -> PropModel {
    let (l, w) = (64, 20);
    let mut g = Grid::new(l, 20, w);
    // A gentle arch of planks.
    g.shape([0, 0, 2], [l, 8, w - 2], WOOD, |p| {
        let u = (p.x - l as f32 / 2.0) / (l as f32 / 2.0);
        let top = 1.5 + 5.0 * (1.0 - u * u);
        p.y <= top && p.y >= top - 1.6
    });
    g.paint(|x, _, _, c| {
        if x % 3 == 0 {
            WOOD_D
        } else if c == WOOD && noise(x, 0, 0, 3) < 0.3 {
            WOOD_L
        } else {
            c
        }
    });
    for z in [2, w - 4] {
        for x in (2..l).step_by(10) {
            let u = (x as f32 + 1.0 - l as f32 / 2.0) / (l as f32 / 2.0);
            let base = (1.5 + 5.0 * (1.0 - u * u)) as i32;
            g.fill([x, 0.max(base - 2), z], [x + 2, base + 12, z + 2], WOOD_D);
        }
        g.shape([0, 0, z], [l, 20, z + 2], ROPE, |p| {
            let u = (p.x - l as f32 / 2.0) / (l as f32 / 2.0);
            let top = 1.5 + 5.0 * (1.0 - u * u) + 10.5;
            (p.y - top).abs() < 0.6
        });
    }
    world(g)
}
