//! Sites: where villages, camps and dungeons stand, what they are called
//! and which style they have. Each kind has its own squares of land and at
//! most one site in each.

use std::sync::Arc;

use super::{NearWater, P2, Places, Rect, Rng, dist, grow, overlap};

/// Spots tried in a square before it stays empty.
const TRIES: u32 = 14;

/// Names one site for good: its kind (as the rules list them) and square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SiteId {
    pub rule: u8,
    pub cell: [i32; 2],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub id: SiteId,
    pub name: String,
    pub at: P2,
    /// Height of its level ground.
    pub level: f32,
    pub radius: f32,
    pub blend: f32,
    pub biome: String,
    /// Which of the rule's styles, if it has any.
    pub style: Option<u16>,
    /// Beside a river: a point in the middle of it, and the water's height.
    pub water: Option<(P2, f32)>,
}

impl Site {
    /// Its level ground and rim.
    pub(super) fn area(&self) -> Rect {
        grow((self.at, self.at), self.radius + self.blend)
    }
}

const FIRST: [&str; 24] = [
    "Ash", "Bram", "Corn", "Dun", "Elder", "Fen", "Green", "Hazel", "Iron", "Kest", "Lark", "Marl", "North", "Oak", "Penn", "Quill",
    "Raven", "Sil", "Thorn", "Under", "Vale", "Wether", "Yar", "Amber",
];
const SECOND: [&str; 14] = [
    "ford", "wick", "ton", "stead", "brook", "mere", "field", "holt", "bury", "gate", "dale", "combe", "ham", "worth",
];

impl Places {
    /// The text form of an id: "village:3:-2".
    pub fn id_text(&self, id: SiteId) -> String {
        format!("{}:{}:{}", self.kind(id), id.cell[0], id.cell[1])
    }

    pub fn kind(&self, id: SiteId) -> &str {
        &self.spec.sites[id.rule as usize].kind
    }

    pub fn site_named(&self, text: &str) -> Option<Arc<Site>> {
        let mut it = text.split(':');
        let kind = it.next()?;
        let rule = self.spec.sites.iter().position(|s| s.kind == kind)? as u8;
        let cell = [it.next()?.parse().ok()?, it.next()?.parse().ok()?];
        if it.next().is_some() {
            return None;
        }
        self.site(SiteId { rule, cell })
    }

    pub fn style_name(&self, s: &Site) -> Option<&str> {
        let rule = &self.spec.sites[s.id.rule as usize];
        s.style.map(|i| rule.styles[i as usize].name.as_str())
    }

    /// The site of a square, if it has one.
    pub fn site(&self, id: SiteId) -> Option<Arc<Site>> {
        self.sites.get(id, || self.find_site(id).map(Arc::new))
    }

    fn find_site(&self, id: SiteId) -> Option<Site> {
        let rule = &self.spec.sites[id.rule as usize];
        let mut rng = Rng::new(self.seed, &[0x517e, id.rule as i32, id.cell[0], id.cell[1]]);
        let fixed = rule.at.iter().find(|p| rule.cell(**p) == id.cell);
        if let Some(at) = fixed {
            return Some(self.make_site(id, *at, None, &mut rng));
        }
        if rng.unit() >= rule.chance {
            return None;
        }
        let (s, room) = (rule.spacing_m, rule.room());
        let lo = id.cell.map(|c| c as f32 * s + room);
        let wide = s - 2.0 * room;
        // The flattest of the spots that will do.
        let mut best: Option<(f32, P2, Option<P2>)> = None;
        for _ in 0..TRIES {
            let mut p = [lo[0] + rng.unit() * wide, lo[1] + rng.unit() * wide];
            let mut river = None;
            if rule.water == NearWater::Beside {
                let (spot, water) = self.beside(p, rule.radius_m, &mut rng)?;
                let inside = |k: usize| spot[k] >= lo[k] && spot[k] <= lo[k] + wide;
                if !(inside(0) && inside(1)) {
                    continue;
                }
                p = spot;
                river = Some(water);
            }
            if rule.at.iter().any(|a| dist(*a, p) < 2.0 * room + 10.0) {
                continue;
            }
            let Some(rough) = self.suits(id.rule, p, river.is_some()) else {
                continue;
            };
            if best.is_none_or(|b| rough < b.0) {
                best = Some((rough, p, river));
            }
        }
        let (_, at, river) = best?;
        Some(self.make_site(id, at, river, &mut rng))
    }

    /// How uneven the ground at a spot is, if a site of this kind may stand
    /// there.
    fn suits(&self, rule: u8, p: P2, at_river: bool) -> Option<f32> {
        let r = &self.spec.sites[rule as usize];
        if !r.biomes.is_empty() && !r.biomes.iter().any(|b| b == self.biome_at(p)) {
            return None;
        }
        let h = self.rough(p);
        if r.above_m.is_some_and(|a| h < a) || r.below_m.is_some_and(|b| h > b) || self.sea.is_some_and(|s| h < s + 1.5) {
            return None;
        }
        // The rise between opposite points of the rim and half way in.
        let mut rough = 0.0f32;
        for k in 0..4 {
            let d = super::dir(k as f32 / 8.0);
            for far in [r.radius_m, r.radius_m * 0.5] {
                let (a, b) = (self.rough(super::along(p, d, far)), self.rough(super::along(p, d, -far)));
                rough = rough.max((a - b).abs() / (2.0 * far)).max((a - h).abs().max((b - h).abs()) / far);
            }
        }
        if rough > r.max_slope {
            return None;
        }
        // Water: clear of every river, or only of those it does not stand at.
        let keep = if at_river { r.radius_m * 0.45 } else { r.radius_m + 3.0 };
        if self.water_near(p, keep).is_some() {
            return None;
        }
        // Earlier kinds come first.
        let room = r.room();
        for (i, o) in self.spec.sites[..rule as usize].iter().enumerate() {
            let reach = room + o.room();
            for s in self.sites_of(i as u8, grow((p, p), reach)) {
                if dist(s.at, p) < reach {
                    return None;
                }
            }
        }
        Some(rough)
    }

    fn make_site(&self, id: SiteId, at: P2, river: Option<P2>, rng: &mut Rng) -> Site {
        let rule = &self.spec.sites[id.rule as usize];
        // Level with the middle of its ground.
        let mut sum = self.rough(at) * 2.0;
        for k in 0..8 {
            sum += self.rough(super::along(at, super::dir(k as f32 / 8.0), rule.radius_m * 0.6));
        }
        let mut level = sum / 10.0;
        let water = river.map(|w| (w, self.wet(w).map_or(level - 1.0, |w| w.level)));
        if let Some((_, l)) = water {
            // A quay a little over the water.
            level = level.clamp(l + 0.75, l + 1.75);
        }
        let biome = self.biome_at(at).to_string();
        let mut fits: Vec<(u16, f32)> = Vec::new();
        for (i, s) in rule.styles.iter().enumerate() {
            if s.weight > 0.0 && (s.biomes.is_empty() || s.biomes.contains(&biome)) {
                fits.push((i as u16, s.weight));
            }
        }
        let mut pick = rng.unit() * fits.iter().map(|f| f.1).sum::<f32>();
        let mut style = fits.last().map(|f| f.0);
        for (i, w) in &fits {
            if pick < *w {
                style = Some(*i);
                break;
            }
            pick -= w;
        }
        let name = if rule.names.is_empty() {
            format!("{}{}", FIRST[rng.below(FIRST.len())], SECOND[rng.below(SECOND.len())])
        } else {
            rule.names.iter().map(|l| l[rng.below(l.len())].as_str()).collect()
        };
        Site {
            id,
            name,
            at,
            level: self.settle(level),
            radius: rule.radius_m,
            blend: rule.blend_m,
            biome,
            style,
            water,
        }
    }

    /// Sites of one kind whose middle lies in a box of the map.
    pub fn sites_of(&self, rule: u8, r: Rect) -> Vec<Arc<Site>> {
        let s = &self.spec.sites[rule as usize];
        let (a, b) = (s.cell(r.0), s.cell(r.1));
        let mut out = Vec::new();
        for z in a[1]..=b[1] {
            for x in a[0]..=b[0] {
                let found = self.site(SiteId { rule, cell: [x, z] });
                out.extend(found.filter(|s| overlap((s.at, s.at), r)));
            }
        }
        out
    }

    /// Sites of every kind whose middle lies in a box of the map.
    pub fn sites_in(&self, r: Rect) -> Vec<Arc<Site>> {
        (0..self.spec.sites.len()).flat_map(|i| self.sites_of(i as u8, r)).collect()
    }
}
