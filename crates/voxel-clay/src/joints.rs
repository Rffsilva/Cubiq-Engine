//! Clothes in voxels where a body bends. A rig turns stiff pieces, so what
//! was inside comes out at a knee or a shoulder: there it has the colour of
//! the cloth over it. And a garment ends in one line that stays with one
//! piece: a shirt goes with the belly, trousers go with the hips.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::{IVec3, Vec3};

use crate::field::Paint;
use crate::model::Model;

type Cell = (IVec3, Paint, u32);

/// A garment, for the layers of cloth it is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Garment {
    /// The same for all its layers.
    pub id: u32,
    /// Goes round each leg on its own: trousers and boots, no skirt.
    pub legs: bool,
}

/// A cell that cloth or hair fills.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub layer: u32,
    /// The way out of the cloth.
    pub out: Vec3,
    /// None: hair, or a stiff thing that does not bend.
    pub of: Option<Garment>,
}

const SIDES: [IVec3; 6] = [IVec3::X, IVec3::Y, IVec3::Z, IVec3::NEG_X, IVec3::NEG_Y, IVec3::NEG_Z];
/// Cloth this far from the skin still covers it, metres.
const LOOSE: f32 = 0.06;
/// Who gets this far from the skin is out in the open, metres.
const FREE: f32 = 0.12;
/// With [`around`] 1, the 26 cells around one.
const CORNERS: [IVec3; 8] = [
    IVec3::new(1, 1, 1),
    IVec3::new(1, 1, -1),
    IVec3::new(1, -1, 1),
    IVec3::new(1, -1, -1),
    IVec3::new(-1, 1, 1),
    IVec3::new(-1, 1, -1),
    IVec3::new(-1, -1, 1),
    IVec3::new(-1, -1, -1),
];
/// How far around a cell the edge between two garments is evened, in cells.
const EVEN: i32 = 3;
/// How far along it a step in that edge is looked for, in cells.
const ROW: i32 = 14;

struct Cover {
    cell: f32,
    full: HashMap<IVec3, usize>,
    /// By part: it belongs to a leg.
    leg: Vec<bool>,
}

impl Cover {
    /// The garment over the cloth at `c`, if there is one.
    fn over(&self, sheets: &HashMap<IVec3, Sheet>, c: IVec3, s: &Sheet) -> bool {
        let n = (LOOSE / self.cell).ceil() as i32;
        (1..=n).any(|k| {
            let q = (c.as_vec3() + 0.5 + s.out * k as f32).floor().as_ivec3();
            let there = sheets.get(&q);
            there
                .is_some_and(|t| t.layer > s.layer && t.out.dot(s.out) > 0.3 && t.of.is_some_and(|g| s.of.is_none_or(|own| own.id != g.id)))
        })
    }

    /// Whether skin on the outside of the body is bare: some of the ways from
    /// there lead out, or to the outside of cloth, as from an arm to the
    /// chest beside it. Under cloth hardly any does.
    fn bare(&self, sheets: &HashMap<IVec3, Sheet>, c: IVec3, part: u32, worn: impl Fn(Garment) -> bool) -> bool {
        let n = (FREE / self.cell).ceil() as i32;
        let free = |d: &IVec3| {
            let way = d.as_vec3().normalize();
            for k in 1..=(n as f32 / d.as_vec3().length()).ceil() as i32 {
                let q = c + *d * k;
                match sheets.get(&q) {
                    // Legs under a skirt are bare.
                    Some(t) if t.of.is_some_and(|g| !g.legs) && self.leg[part as usize] => {}
                    // A sleeve may touch the side of its own shirt.
                    Some(t) => return t.of.is_none_or(|g| t.out.dot(way) < -0.2 && k > if worn(g) { 3 } else { 1 }),
                    None if self.full.contains_key(&q) => return false,
                    None => {}
                }
            }
            true
        };
        around(1).chain(CORNERS).filter(free).count() >= 5
    }
}

/// The steps to all cells at most `r` away.
fn around(r: i32) -> impl Iterator<Item = IVec3> {
    let all = (-r..=r).flat_map(move |x| (-r..=r).flat_map(move |y| (-r..=r).map(move |z| IVec3::new(x, y, z))));
    all.filter(move |d| *d != IVec3::ZERO && d.length_squared() <= r * r + 1)
}

/// Dresses the joints of a model. Gives the cells of cloth that a part next
/// to theirs must not have as well: they would tear the edge of a garment.
pub fn dress(model: &Model, cell: f32, sheets: &mut HashMap<IVec3, Sheet>, cells: &mut [Cell], covered: &mut [Cell]) -> Vec<(IVec3, u32)> {
    if !sheets.values().any(|s| s.of.is_some()) {
        return vec![];
    }
    let n = model.parts.len();
    let up = |i: usize| std::iter::successors(Some(i), |i| model.parts[*i].parent);
    let stem = |i: usize| model.parts[i].stem.as_str();
    let head: Vec<bool> = (0..n).map(|i| up(i).any(|i| stem(i) == "head")).collect();
    let trunk: Vec<bool> = (0..n).map(|i| matches!(stem(i), "hips" | "spine" | "chest" | "leg")).collect();
    let cover = Cover {
        cell,
        full: cells.iter().enumerate().map(|(i, c)| (c.0, i)).collect(),
        leg: (0..n).map(|i| up(i).any(|i| stem(i) == "leg")).collect(),
    };
    let full = &cover.full;
    sheets.retain(|c, _| full.contains_key(c));
    let mut own: Vec<IVec3> = sheets.iter().filter(|s| s.1.of.is_some()).map(|s| *s.0).collect();
    own.sort_unstable_by_key(|c| c.to_array());

    // A turned hem faces inward; it goes with the cloth around it.
    let near: Vec<IVec3> = around(EVEN).collect();
    let ways: Vec<Vec3> = own
        .iter()
        .map(|c| {
            let s = &sheets[c];
            let by = near.iter().filter_map(|d| sheets.get(&(*c + *d)));
            let sum: Vec3 = by.filter(|t| t.of == s.of).map(|t| t.out).sum();
            (sum + s.out).normalize_or(s.out)
        })
        .collect();
    for (c, w) in own.iter().zip(ways) {
        if let Some(s) = sheets.get_mut(c) {
            s.out = w;
        }
    }

    // How much of each garment is on each part, and which shows most there.
    let mut count: HashMap<(usize, u32), usize> = HashMap::new();
    let mut shown: HashMap<(usize, u32), usize> = HashMap::new();
    let mut under: HashSet<IVec3> = HashSet::new();
    let seen: HashSet<IVec3> = own.iter().filter(|c| !cover.over(sheets, **c, &sheets[*c])).copied().collect();
    for c in &own {
        let s = &sheets[c];
        let key = (cells[full[c]].2 as usize, s.of.map_or(0, |g| g.id));
        *count.entry(key).or_default() += 1;
        // Single cells do as those around them.
        let by = near.iter().map(|d| *c + *d).filter(|q| sheets.get(q).is_some_and(|t| t.of == s.of));
        let (on, all) = by.fold((0, 0), |n, q| (n.0 + seen.contains(&q) as u32, n.1 + 1));
        if on * 2 < all {
            under.insert(*c);
        } else {
            *shown.entry(key).or_default() += 1;
        }
    }
    let most = |of: &HashMap<(usize, u32), usize>, fits: &dyn Fn(&(usize, u32)) -> bool| {
        let all = of.iter().filter(|e| fits(e.0));
        all.max_by_key(|e| (*e.1, std::cmp::Reverse(*e.0))).map(|e| *e.0)
    };
    let main: Vec<Option<u32>> = (0..n).map(|p| most(&shown, &|k| k.0 == p).map(|k| k.1)).collect();

    even(&main, &trunk, &under, &own, full, sheets, cells);

    // The part that a garment goes with where another one is the main one.
    let mut goes: HashMap<(usize, u32), usize> = HashMap::new();
    for (p, g) in count.keys().copied().filter(|(p, g)| trunk[*p] && main[*p] != Some(*g)) {
        let far = |q: usize| {
            let steps = |a: usize, b: usize| up(a).position(|i| i == b);
            steps(p, q).or_else(|| steps(q, p)).unwrap_or(n)
        };
        let to = (0..n)
            .filter(|q| trunk[*q] && !cover.leg[*q] && main[*q] == Some(g))
            .min_by_key(|q| far(*q));
        // One that shows most nowhere, as a shirt under a jacket, only
        // leaves the legs.
        let above = || up(p).find(|q| cover.leg[p] && trunk[*q] && !cover.leg[*q]);
        if let Some(to) = to.or_else(above) {
            goes.insert((p, g), to);
        }
    }
    let mut alone = Vec::new();
    for c in &own {
        let (i, g) = (full[c], sheets[c].of.map_or(0, |g| g.id));
        let hidden = under.contains(c);
        let to = goes.get(&(cells[i].2 as usize, g));
        if let Some(to) = to.filter(|_| !hidden || cover.leg[cells[i].2 as usize]) {
            cells[i].2 = *to as u32;
        }
        if hidden {
            continue;
        }
        let p = cells[i].2 as usize;
        for q in (0..n).filter(|q| trunk[*q] && *q != p && main[*q].is_some_and(|m| m != g)) {
            alone.push((*c, q as u32));
        }
    }

    // A garment is on a part or the one before it.
    let worn = |part: usize, g: Garment| {
        let on = |p: usize| count.contains_key(&(p, g.id));
        on(part) || model.parts[part].parent.is_some_and(on)
    };
    // Skin that shows; a single cell does as those around it.
    let open = |c: IVec3| {
        SIDES
            .iter()
            .any(|s| !full.contains_key(&(c + *s)) || sheets.contains_key(&(c + *s)))
    };
    let skin: HashMap<IVec3, bool> = cells
        .iter()
        .filter(|c| !sheets.contains_key(&c.0) && open(c.0))
        .map(|c| {
            let on = |g: Garment| count.contains_key(&(c.2 as usize, g.id));
            (c.0, cover.bare(sheets, c.0, c.2, on))
        })
        .collect();
    let bare = |c: &IVec3| {
        let by = near.iter().filter_map(|d| skin.get(&(*c + *d)));
        let (on, all) = by.fold((0, 0), |n, b| (n.0 + *b as u32, n.1 + 1));
        skin.get(c).is_some_and(|b| *b && on * 2 >= all)
    };

    // What is on the outside keeps its colour and gives it to what is not.
    let (lo, hi) = cells.iter().fold((IVec3::MAX, IVec3::MIN), |(a, b), c| (a.min(c.0), b.max(c.0)));
    let size = hi - lo + 1;
    let at = |c: IVec3| {
        let q = c - lo;
        (q.cmpge(IVec3::ZERO).all() && q.cmplt(size).all()).then(|| (q.x + size.x * (q.y + size.y * q.z)) as usize)
    };
    const NONE: u32 = u32::MAX;
    let mut from = vec![NONE; size.x as usize * size.y as usize * size.z as usize];
    let mut fixed = vec![false; cells.len()];
    let mut next = VecDeque::new();
    for (i, (c, _, part)) in cells.iter().enumerate() {
        let part = *part as usize;
        let gives = match sheets.get(c) {
            Some(Sheet { of: None, .. }) => {
                fixed[i] = true;
                false
            }
            // A shirt's end that is tucked in shows as trousers, but
            // trousers under a long shirt stay what they are.
            Some(Sheet { of: Some(g), .. }) => {
                let of = |g: u32| count.get(&(part, g)).copied().unwrap_or(0);
                !under.contains(c) || main[part].is_none_or(|m| of(g.id) * 2 >= of(m))
            }
            None => bare(c),
        };
        if gives {
            fixed[i] = true;
            if let Some(k) = at(*c) {
                from[k] = i as u32;
                next.push_back(*c);
            }
        }
    }
    while let Some(c) = next.pop_front() {
        let own = at(c).map_or(NONE, |k| from[k]);
        for s in SIDES {
            if let Some(k) = at(c + s).filter(|k| from[*k] == NONE) {
                from[k] = own;
                next.push_back(c + s);
            }
        }
    }
    let paint: Vec<Paint> = cells.iter().map(|c| c.1).collect();
    let cells_at: Vec<IVec3> = cells.iter().map(|c| c.0).collect();
    let dye = |c: &mut Cell| {
        let Some(i) = at(c.0).map(|k| from[k] as usize).filter(|i| *i < paint.len()) else {
            return;
        };
        // A hand beside a skirt is no skirt.
        if sheets.get(&cells_at[i]).and_then(|s| s.of).is_none_or(|g| worn(c.2 as usize, g))
            && !head[c.2 as usize]
            && c.1.clear <= 0.0
            && c.1.glow <= 0.0
        {
            c.1 = Paint {
                glow: 0.0,
                clear: 0.0,
                ..paint[i]
            };
        }
    };
    cells.iter_mut().zip(&fixed).filter(|c| !c.1).for_each(|c| dye(c.0));
    // What another part hides under cloth is cloth too.
    let ours = |c: &IVec3| {
        full.get(c)
            .is_none_or(|i| !fixed[*i] || sheets.get(c).is_some_and(|s| s.of.is_some()))
    };
    covered.iter_mut().filter(|c| ours(&c.0)).for_each(dye);
    alone
}

/// Makes the edge between two garments one even line: a cell with mostly the
/// other one around it goes to that one.
fn even(
    main: &[Option<u32>],
    trunk: &[bool],
    under: &HashSet<IVec3>,
    own: &[IVec3],
    full: &HashMap<IVec3, usize>,
    sheets: &mut HashMap<IVec3, Sheet>,
    cells: &mut [Cell],
) {
    let large: HashSet<u32> = main.iter().zip(trunk).filter(|m| *m.1).filter_map(|m| *m.0).collect();
    if large.len() < 2 {
        return;
    }
    let of = |s: &Sheet| s.of.map(|g| g.id).filter(|g| large.contains(g));
    let ball: Vec<IVec3> = around(EVEN).collect();
    let rows: Vec<IVec3> = around(ROW).filter(|d| d.y.abs() <= 1).collect();
    for _ in 0..3 {
        let mut new = Vec::new();
        for c in own.iter().filter(|c| trunk[cells[full[*c]].2 as usize] && !under.contains(*c)) {
            let s = &sheets[c];
            let Some(g) = of(s) else { continue };
            let (mut same, mut all, mut other) = (0, 0, None::<(i32, IVec3)>);
            for d in &ball {
                let q = *c + *d;
                let Some(t) = sheets.get(&q).filter(|t| t.out.dot(s.out) > 0.3 && !under.contains(&q)) else {
                    continue;
                };
                let Some(k) = of(t) else { continue };
                all += 1;
                if k == g {
                    same += 1;
                } else if other.is_none_or(|o| d.length_squared() < o.0) {
                    other = Some((d.length_squared(), q));
                }
            }
            // Where it ends above or below another, its last row is a step in
            // the line unless it goes on to the sides.
            let by = |d: &IVec3| {
                let t = sheets.get(&(*c + *d)).filter(|t| t.out.dot(s.out) > 0.3)?;
                of(t)
            };
            let step = other.is_some_and(|(_, q)| {
                let k = of(&sheets[&q]);
                let at = |y: i32, g: Option<u32>| {
                    rows.iter()
                        .filter(|d| d.y == y && d.x.abs().max(d.z.abs()) <= 1)
                        .any(|d| by(d) == g)
                };
                let ends = |y: i32| at(y, k) && !at(y, Some(g)) && !at(-y, k);
                let row = |g: Option<u32>| rows.iter().filter(|d| d.y == 0 && by(d) == g).count();
                (ends(1) || ends(-1)) && row(Some(g)) < row(k)
            });
            if let Some((_, q)) = other.filter(|_| step || same * 100 < all * 45) {
                new.push((*c, sheets[&q], cells[full[&q]].1));
            }
        }
        if new.is_empty() {
            return;
        }
        for (c, s, p) in new {
            sheets.insert(c, Sheet { out: sheets[&c].out, ..s });
            cells[full[&c]].1 = p;
        }
    }
}
