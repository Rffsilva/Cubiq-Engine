//! An effect in words and numbers.

use glam::{DVec3, Vec3};
use schemars::JsonSchema;
use serde::Serialize;

use crate::lang::{Ink, Kind, Line, Way, Within};
use crate::{Flare, Frame, Limb, Play, Spot, Stage, View, play};

#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Report {
    /// What happens, moment by moment, one line each.
    pub story: Vec<String>,
    /// What is wrong or unwise, with the fix.
    pub problems: Vec<String>,
    /// Seconds until nothing shows (none: loops until stopped).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    /// Most shapes in one picture.
    pub most_shapes: usize,
    /// Farthest it reaches from where it starts, metres.
    pub reach: f64,
    /// Bright flashes of the whole picture in the busiest second.
    pub flashes_per_second: u32,
}

/// Someone standing still, 1.75 m tall, facing +x, whose right hand swings
/// a blade; a target 6 m ahead.
pub struct Dummy;

impl Stage for Dummy {
    fn spot(&self, name: &str, t: f64) -> Option<Spot> {
        let body = |x: f64| Spot {
            dir: Vec3::X,
            front: Vec3::X,
            height: 1.75,
            breadth: 0.5,
            ..Spot::at(DVec3::new(x, 0.0, 0.0))
        };
        Some(match name {
            "body" | "ground" | "ahead" => body(0.0),
            "target" => body(6.0),
            "here" => Spot {
                dir: Vec3::X,
                front: Vec3::X,
                ..Spot::at(DVec3::new(0.4, 1.2, 0.0))
            },
            _ => {
                let a = (t * 12.0).sin() * 1.4;
                let way = DVec3::new(a.cos(), 0.3, a.sin()).normalize();
                let hand = DVec3::new(0.2, 1.2, 0.2) + way * 0.5;
                Spot {
                    line: Some([hand, hand + way * 0.9]),
                    dir: way.as_vec3(),
                    front: way.as_vec3(),
                    ..body(0.0)
                }
            }
        })
    }

    fn limbs(&self, name: &str, _t: f64) -> Vec<Limb> {
        let x = if name == "target" { 6.0 } else { 0.0 };
        let l = |a: [f64; 3], b: [f64; 3], radius: f32| Limb {
            ends: [a, b].map(|p| DVec3::from_array(p) + DVec3::X * x),
            radius,
        };
        vec![
            l([0.0, 0.9, 0.0], [0.0, 1.4, 0.0], 0.14),
            l([0.0, 1.55, 0.0], [0.0, 1.68, 0.0], 0.1),
            l([0.0, 1.4, -0.2], [0.1, 0.9, -0.3], 0.05),
            l([0.0, 1.4, 0.2], [0.4, 1.2, 0.3], 0.05),
            l([0.0, 0.9, -0.1], [0.0, 0.05, -0.15], 0.07),
            l([0.0, 0.9, 0.1], [0.0, 0.05, 0.15], 0.07),
        ]
    }
}

fn num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn way(l: &Line) -> &'static str {
    match l.dir {
        Way::Out => " flying outward",
        Way::In => " rushing in",
        Way::Up => " upward",
        Way::Down => " downward",
        Way::Ahead => " ahead",
        Way::Forward => " forward",
        Way::Back => " backward",
        Way::Front => " where it looks",
        Way::Target => " to the target",
        Way::Any => " every way",
        Way::Fixed(_) => " one way",
    }
}

fn tell(f: &Flare, l: &Line) -> String {
    let when = if l.t1 > l.t0 {
        format!("{} to {} s", num(l.t0), num(l.t1))
    } else {
        format!("{} s", num(l.t0))
    };
    let life = if l.life.lo == l.life.hi {
        num(l.life.hi)
    } else {
        format!("{} to {}", num(l.life.lo), num(l.life.hi))
    };
    let mut s = format!("{when}: ");
    if l.kind == Kind::Backdrop {
        let what = format!("{:?}", l.paint).to_lowercase();
        return s + &format!("the world gives way to a painted backdrop ({what}) for {life} s");
    }
    if l.kind.is_screen() {
        let what = match l.kind {
            Kind::Flash => "the picture flashes",
            Kind::Impact => "impact frame",
            Kind::Dim => "the world darkens",
            Kind::Blur => "the picture smears outward",
            Kind::Split => "colours split",
            Kind::Focus => "focus lines",
            _ => "the camera shakes",
        };
        s += &format!("{what}, up to {} for {life} s", num(l.amount.most()));
        return s;
    }
    let many = if l.rate > 0.0 {
        format!("{} {}s a second", num(l.rate), l.kind.word())
    } else if l.every > 0.0 {
        format!("{} {} every {} s", num(l.count.hi), l.kind.word(), num(l.every))
    } else if l.count.hi > 1.0 {
        format!("{} {}s", num(l.count.hi), l.kind.word())
    } else {
        format!("a {}", l.kind.word())
    };
    s += &many;
    let sizes: Vec<String> = l
        .size
        .stops
        .iter()
        .map(|v| {
            let unit = if v.1.body { "h" } else { "" };
            if v.1.lo == v.1.hi {
                format!("{}{unit}", num(v.1.hi))
            } else {
                format!("{}..{}{unit}", num(v.1.lo), num(v.1.hi))
            }
        })
        .collect();
    s += &format!(", {} m", sizes.join(" to "));
    if let Ink::Named(i) = l.color.stops[0].1 {
        s += &format!(", {}", f.colors[i].0);
    }
    if l.speed.is_some() || matches!(l.dir, Way::In) {
        s += way(l);
    }
    if !l.on.is_empty() {
        s += &format!(", on {}", l.on);
    }
    if l.within == Within::Body {
        s += ", all over the body";
    }
    if !l.to.is_empty() {
        s += &format!(", to {}", l.to);
    }
    s + &format!(", each {life} s")
}

pub fn report(flare: &Flare) -> Report {
    let mut order: Vec<&Line> = flare.lines.iter().collect();
    order.sort_by(|a, b| a.t0.total_cmp(&b.t0));
    let mut r = Report {
        story: order.iter().map(|l| tell(flare, l)).collect(),
        seconds: flare.length(),
        ..Default::default()
    };
    // Play it past a still camera and count.
    let eye = DVec3::new(0.4, 1.4, 14.0);
    let view = View {
        eye,
        forward: Vec3::NEG_Z,
        right: Vec3::X,
        up: Vec3::Y,
        hfov: 1.4,
        aspect: 16.0 / 9.0,
    };
    let long = flare.length().unwrap_or(flare.seconds * 2.0 + flare.tail()).min(12.0);
    let n = (long * 24.0).ceil().max(2.0) as usize;
    let mut seen = vec![false; n];
    let mut bright = Vec::with_capacity(n);
    for (i, seen) in seen.iter_mut().enumerate() {
        let mut out = Frame::default();
        play(flare, &Play::default(), i as f64 / 24.0 + 1e-6, &view, &Dummy, &mut out);
        r.most_shapes = r.most_shapes.max(out.quads.len());
        for q in &out.quads {
            for c in q.corner {
                let p = Vec3::new(c[0], c[1], c[2]).as_dvec3() + eye;
                r.reach = r.reach.max(p.distance(DVec3::new(0.4, 1.2, 0.0)));
            }
        }
        *seen = !out.is_plain() || !out.lamps.is_empty();
        let f = out.screen.flash;
        bright.push((f[0] + f[1] + f[2]) / 3.0 * f[3] > 0.25 || out.screen.impact > 0.5);
    }
    r.reach = (r.reach * 10.0).round() / 10.0;
    let starts: Vec<usize> = (0..n).filter(|&i| bright[i] && (i == 0 || !bright[i - 1])).collect();
    r.flashes_per_second = starts
        .iter()
        .map(|a| starts.iter().filter(|b| **b >= *a && **b < a + 24).count() as u32)
        .max()
        .unwrap_or(0);
    if r.flashes_per_second > 3 {
        r.problems.push(format!(
            "{} bright flashes in a second can hurt people with epilepsy: keep it to 3 (longer gaps, or a lower amount)",
            r.flashes_per_second
        ));
    }
    if r.most_shapes > 700 {
        r.problems.push(format!(
            "{} shapes at once is slow on small machines and hard to read: fewer, bigger ones",
            r.most_shapes
        ));
    }
    if !seen.iter().any(|s| *s) {
        r.problems
            .push("nothing shows at any moment: check size, fade and the times".into());
    }
    for l in &flare.lines {
        let at = format!("line {}, {}", l.at_line, l.kind.word());
        if l.life.hi < 1.0 / 30.0 && flare.drawn > 0.0 {
            r.problems.push(format!(
                "{at}: a life of {} s may fall between two drawings: at least 0.042",
                num(l.life.hi)
            ));
        }
        if l.kind == Kind::Star && l.life.hi > 0.35 && !l.real {
            r.problems.push(format!(
                "{at}: a star that stays {} s looks like a sticker: 0.08 to 0.2",
                num(l.life.hi)
            ));
        }
        if l.kind == Kind::Impact && l.life.hi > 0.25 {
            r.problems.push(format!(
                "{at}: an impact frame of {} s is a pause, not a blow: 0.042 to 0.13",
                num(l.life.hi)
            ));
        }
        // Streaks are long: thinner ones still show.
        let least = if l.kind == Kind::Spark { 0.008 } else { 0.02 };
        if !l.kind.is_screen() && l.kind != Kind::Light && l.size.most() * l.scale < least {
            r.problems.push(format!("{at}: {} m is too small to see", num(l.size.most())));
        }
    }
    r
}
