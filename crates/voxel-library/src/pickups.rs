//! Small things to pick up, hold or collect, at 3.125 cm voxels so they
//! stay crisp as moving objects. Upright ones stand on their base.

use crate::PropModel;
use crate::c::*;
use crate::grid::Grid;
use crate::props::PropDef;

pub const PICKUPS: &[PropDef] = &[
    (
        "coin",
        "A gold coin standing on its edge, 0.3 m; spin it as a pickup.",
        &["pickup", "treasure", "gold"],
        coin,
    ),
    ("gem_blue", "A glowing blue gem.", &["pickup", "treasure", "magic"], gem_blue),
    ("gem_purple", "A glowing purple gem.", &["pickup", "treasure", "magic"], gem_purple),
    ("key_gold", "A gold key.", &["pickup", "quest"], key),
    (
        "potion_red",
        "A red potion in a glass bottle.",
        &["pickup", "potion", "magic"],
        potion_red,
    ),
    (
        "potion_green",
        "A glowing green healing potion.",
        &["pickup", "potion", "magic", "heal"],
        potion_green,
    ),
    ("heart", "A red heart, for health pickups.", &["pickup", "heal"], heart),
    ("apple", "An apple.", &["pickup", "food"], apple),
    ("bread", "A loaf of bread.", &["pickup", "food"], bread),
    ("sword", "A sword standing on its tip, 1 m.", &["weapon", "pickup", "metal"], sword),
    (
        "shield",
        "A round wooden shield with an iron rim, face towards +x.",
        &["weapon", "pickup", "wood"],
        shield,
    ),
    ("axe", "A woodcutter's axe.", &["weapon", "tool", "pickup"], axe),
    ("pickaxe", "A pickaxe.", &["tool", "pickup", "mining"], pickaxe),
    ("lantern", "A hand lantern that glows.", &["light", "pickup"], lantern),
    ("book", "A closed book.", &["pickup", "quest", "house"], book),
    ("scroll", "A rolled parchment scroll.", &["pickup", "quest", "magic"], scroll),
];

fn fine(grid: Grid) -> PropModel {
    PropModel { detail: 2, grid }
}

fn coin() -> PropModel {
    let mut g = Grid::new(3, 10, 10);
    g.cyl_x(5.0, 5.0, 4.9, 0, 3, GOLD);
    g.cyl_x(5.0, 5.0, 3.6, 0, 1, WOOD_L);
    g.cyl_x(5.0, 5.0, 3.6, 2, 3, WOOD_L);
    g.paint(|_, y, z, c| {
        if c == WOOD_L && !((4..6).contains(&y) || (4..6).contains(&z)) {
            GOLD
        } else if c == WOOD_L {
            YELLOW
        } else {
            c
        }
    });
    fine(g)
}

fn gem(col: u8) -> Grid {
    let mut g = Grid::new(11, 14, 11);
    g.shape([0, 0, 0], [11, 14, 11], col, |p| {
        let d = (p.x - 5.5).abs() + (p.z - 5.5).abs();
        if p.y < 8.0 { d <= p.y * 0.68 } else { d <= 5.4 - (p.y - 8.0) * 0.6 }
    });
    g.paint(|x, y, z, c| if (x + y + z) % 5 == 0 { WHITE } else { c });
    g
}

fn gem_blue() -> PropModel {
    fine(gem(CRYSTAL))
}

fn gem_purple() -> PropModel {
    fine(gem(MAGIC))
}

fn key() -> PropModel {
    let mut g = Grid::new(2, 18, 8);
    g.cyl_x(13.5, 4.0, 3.8, 0, 2, GOLD);
    g.cyl_x(13.5, 4.0, 2.0, 0, 2, 0);
    g.fill([0, 0, 3], [2, 10, 5], GOLD);
    g.fill([0, 1, 5], [2, 3, 7], GOLD);
    g.fill([0, 4, 5], [2, 6, 6], GOLD);
    fine(g)
}

fn potion(liquid: u8) -> Grid {
    let mut g = Grid::new(10, 16, 10);
    g.ball([5.0, 4.6, 5.0], [4.6, 4.6, 4.6], GLASS);
    g.fill([0, 0, 0], [10, 1, 10], 0);
    g.ball([5.0, 4.3, 5.0], [4.4, 4.2, 4.4], GLASS);
    g.cyl_y(5.0, 5.0, 1.6, 8, 13, GLASS);
    g.cyl_y(5.0, 5.0, 1.8, 13, 16, WOOD_L);
    let copy = g.clone();
    g.paint(|x, y, z, c| if c == GLASS && !copy.exposed(x, y, z) && y < 7 { liquid } else { c });
    // A band of liquid shows on the surface too.
    g.paint(|_, y, _, c| if c == GLASS && (1..6).contains(&y) { liquid } else { c });
    g
}

fn potion_red() -> PropModel {
    fine(potion(RED))
}

fn potion_green() -> PropModel {
    fine(potion(HEAL))
}

fn heart() -> PropModel {
    let mut g = Grid::new(4, 13, 14);
    g.shape([0, 0, 0], [4, 13, 14], RED, |p| {
        let (u, v) = ((p.z - 7.0) / 6.5, (p.y - 5.5) / 6.5);
        let (u, v) = (u * 1.15, v * 1.15);
        let a = u * u + v * v - 1.0;
        a * a * a - u * u * v * v * v <= 0.0
    });
    g.paint(|x, y, z, c| {
        if (x == 0 || x == 3) && y > 8 && (3..6).contains(&z) {
            PINK
        } else {
            c
        }
    });
    fine(g.trimmed())
}

fn apple() -> PropModel {
    let mut g = Grid::new(10, 12, 10);
    g.ball([5.0, 4.6, 5.0], [4.6, 4.4, 4.6], BRIGHT_RED);
    g.fill([4, 9, 4], [6, 9, 6], 0);
    g.fill([5, 8, 5], [6, 11, 6], WOOD_D);
    g.ball([6.8, 9.8, 5.0], [1.6, 0.6, 1.0], LEAF);
    g.paint(|x, y, z, c| if c == BRIGHT_RED && y > 5 && x < 4 && z < 5 { RED } else { c });
    fine(g.trimmed())
}

fn bread() -> PropModel {
    let mut g = Grid::new(16, 8, 9);
    g.lumpy([8.0, 1.5, 4.5], [7.5, 5.5, 4.0], 0.05, 3, WOOD_L);
    g.paint(|x, y, _, c| if y > 4 && x % 4 == 1 { HAY } else { c });
    fine(g.trimmed())
}

fn sword() -> PropModel {
    let mut g = Grid::new(3, 34, 12);
    g.fill([0, 0, 5], [3, 1, 7], IRON);
    g.fill([1, 1, 4], [2, 22, 8], IRON);
    g.fill([0, 2, 5], [3, 22, 7], IRON);
    g.fill([1, 0, 5], [2, 2, 7], IRON);
    g.fill([0, 22, 0], [3, 24, 12], GOLD);
    g.fill([0, 24, 5], [3, 31, 7], WOOD_D);
    g.paint(|_, y, _, c| if c == WOOD_D && y % 2 == 0 { ROPE } else { c });
    g.ball([1.5, 32.0, 6.0], [1.5, 1.8, 1.8], GOLD);
    g.paint(|x, y, z, c| {
        if c == IRON && x == 1 && (5..7).contains(&z) && (4..20).contains(&y) {
            WHITE
        } else {
            c
        }
    });
    fine(g)
}

fn shield() -> PropModel {
    let mut g = Grid::new(4, 22, 22);
    g.cyl_x(11.0, 11.0, 10.8, 0, 3, BLUE);
    g.paint(|_, y, z, _| {
        let d = ((y as f32 - 10.5).powi(2) + (z as f32 - 10.5).powi(2)).sqrt();
        if d > 9.6 {
            IRON
        } else if (y - z).abs() <= 1 || (y + z - 21).abs() <= 1 {
            YELLOW
        } else {
            BLUE
        }
    });
    g.ball([3.0, 11.0, 11.0], [1.6, 2.6, 2.6], IRON);
    g.fill([0, 0, 0], [1, 22, 22], 0);
    g.cyl_x(11.0, 11.0, 10.8, 0, 1, WOOD);
    fine(g)
}

fn axe() -> PropModel {
    let mut g = Grid::new(3, 32, 14);
    g.fill([1, 0, 3], [2, 30, 5], WOOD);
    g.fill([0, 0, 3], [3, 30, 4], WOOD);
    g.shape([0, 20, 4], [3, 32, 14], IRON, |p| {
        let u = (p.z - 4.0) / 10.0;
        (p.y - 26.0).abs() <= 2.5 + u * 3.5
    });
    g.paint(|_, _, z, c| if c == IRON && z >= 12 { WHITE } else { c });
    fine(g)
}

fn pickaxe() -> PropModel {
    let mut g = Grid::new(3, 32, 24);
    g.fill([0, 0, 11], [3, 30, 13], WOOD);
    g.shape([0, 22, 0], [3, 32, 24], IRON, |p| {
        let u = (p.z - 12.0) / 12.0;
        let curve = 28.0 - u * u * 5.0;
        (p.y - curve).abs() <= 1.5 * (1.0 - u.abs()) + 0.6
    });
    g.fill([0, 26, 10], [3, 30, 14], IRON);
    fine(g)
}

fn lantern() -> PropModel {
    let mut g = Grid::new(10, 18, 10);
    g.fill([1, 0, 1], [9, 2, 9], IRON);
    g.fill([1, 2, 1], [9, 12, 9], LAMP);
    g.paint(|x, y, z, c| {
        if c == LAMP && (x == 1 || x == 8) && (z == 1 || z == 8) && y >= 2 {
            IRON
        } else {
            c
        }
    });
    g.cone_y(5.0, 5.0, 4.9, 1.0, 12, 15, IRON);
    g.cyl_z(5.0, 15.5, 2.0, 4, 6, IRON);
    g.cyl_z(5.0, 15.5, 1.0, 4, 6, 0);
    fine(g)
}

fn book() -> PropModel {
    let mut g = Grid::new(12, 4, 9);
    g.fill([0, 0, 0], [12, 4, 9], RED);
    g.fill([1, 1, 0], [12, 3, 8], PAPER);
    g.fill([0, 0, 8], [12, 4, 9], RED);
    g.fill([5, 3, 2], [7, 4, 7], GOLD);
    fine(g)
}

fn scroll() -> PropModel {
    let mut g = Grid::new(6, 6, 16);
    g.cyl_z(3.0, 3.0, 2.8, 1, 15, PAPER);
    g.cyl_z(3.0, 3.0, 1.0, 0, 16, WOOD_D);
    g.fill([0, 0, 7], [6, 6, 9], 0);
    g.cyl_z(3.0, 3.0, 3.0, 7, 9, RED);
    fine(g)
}
