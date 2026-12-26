//! Roads: which sites they join, the way they take over the land, and how
//! high they lie.

use std::sync::Arc;

use super::route::{route, smooth_line};
use super::{Network, P2, Places, Rect, Site, SiteId, dist, grow, overlap, rect_of};

/// Metres between the points of a road.
const EVERY: f32 = 4.0;
/// A road's way keeps within this share of its length around the straight
/// line.
const ASIDE: f32 = 0.25;
/// A deck is level where the water under it differs by no more than this.
const STEADY: f32 = 1.5;
/// How far from the water's edge a bridge's deck lies on the ground.
pub(super) const ABUTMENT: f32 = 1.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bridge {
    pub at: P2,
    pub length: f32,
    /// Height of its deck.
    pub deck: f32,
    pub water: f32,
}

/// A road from one site to another.
#[derive(Clone, Debug)]
pub struct Road {
    pub from: Arc<Site>,
    pub to: Arc<Site>,
    pub points: Vec<P2>,
    /// Height of its surface at each point.
    pub level: Vec<f32>,
    pub length: f32,
    /// Steepest part, rise over run.
    pub steepest: f32,
    pub bridges: Vec<Bridge>,
    pub(super) area: Rect,
}

/// Raise heights until no two neighbours differ by more than `rise`.
fn fill_up(h: &mut [f32], rise: f32) {
    for i in 1..h.len() {
        h[i] = h[i].max(h[i - 1] - rise);
    }
    for i in (1..h.len()).rev() {
        h[i - 1] = h[i - 1].max(h[i] - rise);
    }
}

/// The same, cutting down.
fn cut_down(h: &mut [f32], rise: f32) {
    for i in 1..h.len() {
        h[i] = h[i].min(h[i - 1] + rise);
    }
    for i in (1..h.len()).rev() {
        h[i - 1] = h[i - 1].min(h[i] + rise);
    }
}

/// Between which heights a road can lie when some of its points are fixed
/// and neighbours differ by at most `rise`.
fn tied(fixed: &[Option<f32>], rise: f32) -> (Vec<f32>, Vec<f32>) {
    let mut least: Vec<f32> = fixed.iter().map(|f| f.unwrap_or(f32::MIN)).collect();
    let mut most: Vec<f32> = fixed.iter().map(|f| f.unwrap_or(f32::MAX)).collect();
    fill_up(&mut least, rise);
    cut_down(&mut most, rise);
    (least, most)
}

impl Places {
    /// Farthest apart two joined sites may be.
    fn max_link(&self) -> f32 {
        let widest = self.spec.sites.iter().filter(|s| s.road).map(|s| s.spacing_m).fold(0.0, f32::max);
        self.spec.roads.as_ref().and_then(|r| r.max_link_m).unwrap_or(widest * 2.2)
    }

    /// Sites with roads around a point, nearest first.
    fn joined_near(&self, p: P2, within: f32) -> Vec<Arc<Site>> {
        let r = grow((p, p), within);
        let mut out: Vec<Arc<Site>> = Vec::new();
        for (i, s) in self.spec.sites.iter().enumerate() {
            if s.road {
                out.extend(self.sites_of(i as u8, r).into_iter().filter(|s| dist(s.at, p) <= within));
            }
        }
        out.sort_by(|a, b| dist(a.at, p).total_cmp(&dist(b.at, p)).then(a.id.cmp(&b.id)));
        out
    }

    /// The sites a road leads to from this one. Two sites are joined when
    /// no third one lies between them: near both, nearer than they are to
    /// each other. This joins everything that is not too far apart, and the
    /// straight lines never cross.
    pub fn links(&self, site: &Site) -> Arc<Vec<Arc<Site>>> {
        self.links.get(site.id, || {
            let mut out = Vec::new();
            let joined = self.spec.sites[site.id.rule as usize].road;
            if let (Some(rule), true) = (&self.spec.roads, joined) {
                let around = self.joined_near(site.at, self.max_link());
                for (i, b) in around.iter().enumerate().filter(|(_, b)| b.id != site.id) {
                    let ab = dist(site.at, b.at);
                    // Anything between is nearer to the site than `b` is.
                    let between = around[..i].iter().filter(|c| c.id != site.id).any(|c| {
                        let (ac, bc) = (dist(site.at, c.at), dist(b.at, c.at));
                        match rule.network {
                            Network::Few => ac < ab && bc < ab,
                            Network::Many => ac * ac + bc * bc < ab * ab,
                        }
                    });
                    if !between {
                        out.push(b.clone());
                    }
                }
            }
            Arc::new(out)
        })
    }

    /// The road between two sites that [`Self::links`] joins.
    pub fn road(&self, a: &Arc<Site>, b: &Arc<Site>) -> Arc<Road> {
        let (a, b) = if a.id < b.id { (a, b) } else { (b, a) };
        self.roads.get((a.id, b.id), || Arc::new(self.build_road(a, b)))
    }

    fn build_road(&self, a: &Arc<Site>, b: &Arc<Site>) -> Road {
        let rule = self.spec.roads.as_ref().expect("links are empty without roads");
        let apart = dist(a.at, b.at);
        let area = Self::road_area(a, b);
        let others: Vec<Arc<Site>> = self
            .sites_in(grow(area, 60.0))
            .into_iter()
            .filter(|s| s.id != a.id && s.id != b.id)
            .collect();
        let grade = rule.max_grade;
        let ground = |p: P2| {
            for s in [a, b] {
                if dist(p, s.at) < s.radius {
                    return (s.level, 1.0);
                }
            }
            let mut price = 1.0;
            let h = match self.wet(p) {
                Some(w) if w.off < 1.0 => {
                    // Bridges cost, long ones above all: cross straight.
                    price += 6.0;
                    w.level + rule.bridge_height_m
                }
                wet => self.drained(wet, self.rough(p)),
            };
            if self.sea.is_some_and(|s| h < s + 1.0) {
                price += 10.0;
            }
            if others.iter().any(|s| dist(p, s.at) < s.radius + 6.0) {
                price += 8.0;
            }
            (h, price)
        };
        let climb = |slope: f32| {
            let s = slope / grade;
            1.0 + 3.0 * s * s
        };
        let step = (apart / 70.0).clamp(6.0, 20.0);
        let points = smooth_line(&route(a.at, b.at, area, step, ground, climb), EVERY);
        let n = points.len();
        let gaps: Vec<f32> = points.windows(2).map(|w| dist(w[0], w[1])).collect();
        let length: f32 = gaps.iter().sum();
        let gap = length / (n - 1) as f32;

        // The land along it, level in the two sites, and the decks.
        let mut level = Vec::with_capacity(n);
        let mut home: Vec<Option<f32>> = Vec::with_capacity(n);
        let mut water: Vec<Option<f32>> = vec![None; n];
        for (i, p) in points.iter().enumerate() {
            let site = [a, b].into_iter().chain(&others).find(|s| dist(*p, s.at) < s.radius + EVERY);
            home.push(site.map(|s| s.level));
            let wet = self.wet(*p);
            let sea = self.sea.filter(|s| site.is_none() && self.natural(*p) < *s);
            let over = wet.filter(|w| w.off < ABUTMENT + EVERY * 0.5).map(|w| w.level);
            water[i] = match (over, sea) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            level.push(match (site, water[i]) {
                (Some(s), None) => s.level,
                (_, Some(w)) => w + rule.bridge_height_m,
                _ => self.drained(wet, self.rough(*p)),
            });
        }
        for _ in 0..3 {
            let old = level.clone();
            for i in 1..n - 1 {
                level[i] = (old[i - 1] + old[i] + old[i + 1]) / 3.0;
            }
        }
        // In every site it crosses it lies on the site's ground.
        let mut rise = gap * grade;
        let (mut least, mut most) = tied(&home, rise);
        // Steeper only when the sites' heights leave no other way.
        while least.iter().zip(&most).any(|(l, m)| l > m) {
            rise *= 1.25;
            (least, most) = tied(&home, rise);
        }
        // Otherwise as steep as allowed, between cutting and filling.
        let (mut up, mut down) = (level.clone(), level);
        fill_up(&mut up, rise);
        cut_down(&mut down, rise);
        let mut level: Vec<f32> = (0..n).map(|i| ((up[i] + down[i]) * 0.5).clamp(least[i], most[i])).collect();
        // Decks lie level and clear of the water, with ramps up to them.
        let mut bridges = Vec::new();
        let mut decks = vec![f32::MIN; n];
        let mut i = 0;
        while i < n {
            if water[i].is_none() {
                i += 1;
                continue;
            }
            let end = (i..n).find(|k| water[*k].is_none()).unwrap_or(n);
            let high = water[i..end].iter().flatten().fold(f32::MIN, |m, w| m.max(*w));
            let deck = self.settle(high + rule.bridge_height_m);
            let deck = level[i..end].iter().fold(deck, |m, l| m.max(*l));
            let low = water[i..end].iter().flatten().fold(f32::MAX, |m, w| m.min(*w));
            if high - low <= STEADY {
                decks[i..end].fill(deck);
            } else {
                // Along a river that falls, the deck falls with it.
                for k in i..end {
                    decks[k] = water[k].map_or(f32::MIN, |w| self.settle(w + rule.bridge_height_m));
                }
            }
            bridges.push(Bridge {
                at: points[(i + end) / 2],
                length: (end - i) as f32 * gap,
                deck: decks[(i + end) / 2],
                water: high,
            });
            i = end;
        }
        let bare = decks.clone();
        fill_up(&mut decks, rise);
        // A ramp close to a site gets steeper, not into its ground.
        let (_, most) = tied(&home, rise * 3.0);
        for (i, l) in level.iter_mut().enumerate() {
            *l = l.max(decks[i]).min(most[i].max(*l)).max(bare[i]);
        }
        let steepest = level.windows(2).map(|w| (w[1] - w[0]).abs() / gap).fold(0.0, f32::max);
        let area = grow(rect_of(points.iter().copied()), rule.width_m + 14.0);
        Road {
            from: a.clone(),
            to: b.clone(),
            points,
            level,
            length,
            steepest,
            bridges,
            area,
        }
    }

    fn road_area(a: &Site, b: &Site) -> Rect {
        grow(rect_of([a.at, b.at]), 24.0 + dist(a.at, b.at) * ASIDE)
    }

    /// Roads that may shape land in a box of the map.
    pub fn roads_in(&self, r: Rect) -> Vec<Arc<Road>> {
        let Some(rule) = &self.spec.roads else {
            return Vec::new();
        };
        let link = self.max_link();
        // A road lies within 0.25 of its length around its straight line,
        // so one of its ends is no farther than this.
        let mut near: Vec<Arc<Site>> = Vec::new();
        let around = grow(r, link * (0.5 + ASIDE) + rule.width_m + 40.0);
        for (i, s) in self.spec.sites.iter().enumerate() {
            if s.road {
                near.extend(self.sites_of(i as u8, around));
            }
        }
        let mut out: Vec<Arc<Road>> = Vec::new();
        let mut seen: Vec<(SiteId, SiteId)> = Vec::new();
        for s in &near {
            for o in self.links(s).iter() {
                let key = if s.id < o.id { (s.id, o.id) } else { (o.id, s.id) };
                let wide = grow(Self::road_area(s, o), rule.width_m + 14.0);
                if !overlap(wide, r) || seen.contains(&key) {
                    continue;
                }
                seen.push(key);
                let road = self.road(s, o);
                if overlap(road.area, r) {
                    out.push(road);
                }
            }
        }
        out.sort_by_key(|x| (x.from.id, x.to.id));
        out
    }
}
