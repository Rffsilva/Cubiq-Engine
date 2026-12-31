//! Flare: visual effects as text.
//!
//! An effect is a few lines, each putting one drawn thing (a star, a ring,
//! flames, a trail, a flash of the whole picture) at a moment. Playing it
//! is stateless: what shows at time `t` follows from the text, the seed and
//! where things are, so every viewer sees the same and any moment can be
//! looked at. The output is a list of flat shapes with crisp edges.

mod alike;
mod builtin;
mod clip;
pub mod draw;
mod lang;
mod play;
mod report;
mod words;

pub use alike::{Alike, Parts, Told, alike};
pub use builtin::{BUILTIN, SETS};
pub use clip::{Behind, Clip, Cutout, cutout, cuts, hex_of};
pub use draw::*;
pub use lang::{Fault, Flare, KINDS, Kind, LANGUAGE, Line, Paint, Set, hex, parse, parse_set, parse_with};
pub use play::{Play, play};
pub use report::{Dummy, Report, report};
pub use words::{Design, Look, design};

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(text: &str, t: f64) -> Frame {
        let f = parse(text).unwrap_or_else(|e| panic!("{e}: {}", e.hint));
        let v = View {
            eye: glam::DVec3::new(0.0, 1.2, 8.0),
            forward: glam::Vec3::NEG_Z,
            right: glam::Vec3::X,
            up: glam::Vec3::Y,
            hfov: 1.2,
            aspect: 1.7,
        };
        let mut out = Frame::default();
        play(&f, &Play::default(), t, &v, &Dummy, &mut out);
        out.finish();
        out
    }

    #[test]
    fn every_kind_shows_with_no_settings() {
        for (name, kind) in KINDS {
            // A trail needs something that moves.
            let on = if *kind == Kind::Trail { "on=hand_r" } else { "" };
            let text = format!("at 0 {name} {on}\nat 0.6 light");
            let shown = (1..12).any(|i| {
                let f = frame(&text, i as f64 / 24.0 + 0.001);
                !f.is_plain() || !f.lamps.is_empty() || f.screen.shake != [0.0; 3]
            });
            assert!(shown, "{name} {kind:?}");
        }
    }

    #[test]
    fn a_backdrop_covers_everything_or_goes_behind_bodies() {
        let t = "at 0 backdrop of=lines life=1 reach=0>1@0.5>1 dir=0,1,0";
        let half = frame(t, 0.25);
        let p = half.screen.backdrop.unwrap();
        assert!(!p.full && p.reach > 0.3 && p.reach < 0.7 && p.way[1] > 0.99, "{p:?}");
        assert!(!half.stay.is_empty(), "the bodies in front of it");
        let whole = frame(t, 0.75);
        assert!(whole.screen.backdrop.unwrap().full && whole.stay.is_empty() && !whole.is_plain());
        assert!(frame(t, 1.1).is_plain());
        assert!(parse("at 0 backdrop of=stripes").is_err());
    }

    #[test]
    fn an_effect_of_ones_own_is_known_by_its_name() {
        let own = words::design("a small blue campfire with thick black smoke", None, &[]).unwrap();
        let more = [("ghost_fire".to_string(), own.source)];
        let d = words::design("a huge ghost fire", None, &more).unwrap();
        assert!(d.source.contains("use ghost_fire"), "{}", d.source);
    }

    #[test]
    fn words_become_effects() {
        let source = |w: &str| design(w, None, &[]).unwrap_or_else(|e| panic!("{w}: {e}")).source;
        // (words, what the text must say)
        for (words, says) in [
            ("a small campfire", vec!["use campfire", "scale=0.6"]),
            ("a dragon breathing fire", vec!["use fire_breath"]),
            (
                "thick black smoke from a burning tyre",
                vec!["use smoke_plume", "color main #1c1c1e"],
            ),
            ("lightning over the sea", vec!["use lightning"]),
            ("an anime explosion", vec!["use explosion"]),
            ("a heavy punch", vec!["use impact_heavy"]),
            ("a blue sword slash", vec!["use slash_arc", "color main #2c78ff"]),
            ("a cold breath with a few bubbles", vec!["use"]),
            ("a green flame for 2 seconds", vec!["seconds 2", "color main #2cd050"]),
            ("a waterfall with a rainbow", vec!["use waterfall"]),
            ("a dusty day", vec!["use dust_cloud"]),
        ] {
            let s = source(words);
            assert!(says.iter().all(|x| s.contains(x)), "{words}:\n{s}");
        }
        let tall = design("a 3 metre tall bonfire", None, &[]).unwrap();
        assert!(tall.source.contains("scale="), "{}", tall.source);
        assert!(source("a bonfire without sparks").contains("without=spark"));
        assert!(source("realistic punch").contains("look=real") && source("cartoon campfire").contains("look=drawn"));
        assert!(design("qwerty", None, &[]).is_err());
        let d = design("a zorgly campfire", None, &[]).unwrap();
        assert_eq!(d.ignored, ["zorgly"]);
    }

    #[test]
    fn a_used_effect_can_differ() {
        let find = |n: &str| {
            (n == "in").then(|| "loop 1\ncolor main #ff0000\nat 0-1 smoke rate=10 life=1\nat 0-1 flame count=4\nat 0 star".into())
        };
        let f = parse_with("loop 2\nat 0 use in count=2 pace=2 look=real without=star main=#0000ff", &find).unwrap();
        assert_eq!(f.lines.len(), 2);
        let (smoke, flame) = (&f.lines[0], &f.lines[1]);
        assert!(smoke.real && flame.real);
        // The loop goes round with this one; one flame lasts all of it.
        assert_eq!((smoke.t1, smoke.rate, smoke.life.hi), (2.0, 40.0, 0.5));
        assert_eq!((flame.count.hi, flame.life.hi), (8.0, 2.0));
        assert!(f.colors.iter().any(|c| c.1[2] > 0.9));
        assert!(parse_with("at 0 use in without=nothing", &find).is_err());
        assert!(parse_with("at 0 use in rim=#0000ff", &find).is_err());
    }

    #[test]
    fn same_text_same_picture() {
        let t = "loop 0.5\ncolor main #40a0ff\nat 0-0.5 flame rate=30 within=body on=body\nat 0 orb life=0.5";
        assert_eq!(frame(t, 1.7), frame(t, 1.7));
        assert!(frame(t, 1.7).quads.len() > 5);
    }

    #[test]
    fn every_picture_is_new_unless_drawn_in_steps() {
        let ring = "flare ring \"r\"\nat 0 ring size=0>4 life=1";
        let at = |text: &str, i: usize| format!("{:?}", frame(text, 0.2 + i as f64 / 60.0).quads);
        assert!((0..20).all(|i| at(ring, i) != at(ring, i + 1)));
        let steps = format!("{ring}\ndrawn 12");
        assert!((0..20).any(|i| at(&steps, i) == at(&steps, i + 1)));
    }

    #[test]
    fn things_land_and_effects_end() {
        let t = "at 0 shard count=20 lands life=1.5";
        for q in &frame(t, 1.4).quads {
            assert!(q.corner.iter().map(|c| c[1] as f64 + 1.2).fold(f64::MAX, f64::min) > -0.4, "{q:?}");
        }
        assert!(frame(t, 1.6).is_plain());
    }

    #[test]
    fn faults_name_the_line_and_the_fix() {
        let e = parse("flare x\nat 0 star siz=2").unwrap_err();
        assert_eq!((e.line, e.hint.as_str()), (2, "did you mean 'size'?"));
        assert_eq!(parse("at 0 strr").unwrap_err().hint, "did you mean 'star'?");
        assert!(parse("star size=1").unwrap_err().hint.contains("at 0 star"));
        assert!(parse("at 0 star color=main").unwrap_err().message.contains("no colour"));
        assert!(parse("").is_err());
    }

    #[test]
    fn effects_use_each_other() {
        let find = |n: &str| (n == "in").then(|| "color main #ff0000\ncolor edge #00ff00\nat 0 star size=1 life=1".to_string());
        let f = parse_with("color main #0000ff\nat 0.5 use in scale=3", &find).unwrap();
        assert_eq!((f.lines[0].t0, f.lines[0].scale), (0.5, 3.0));
        assert_eq!(f.lines[0].color.stops[0].1, lang::Ink::Named(0));
        assert_eq!(f.colors[1].0, "in.edge");
    }

    #[test]
    fn bodies_stand_apart_in_an_impact_frame() {
        let f = frame("at 0 impact ink=#101010 bodies=ink life=0.2", 0.05);
        assert!(f.screen.bodies[3] == 1.0 && f.screen.cut < 0.0);
        // Two bodies of six limbs, down to the floor they stand on.
        assert_eq!(f.bodies.len(), 12);
        assert!((f.bodies[0].to[3] + 1.2).abs() < 0.05, "{:?}", f.bodies[0]);
        assert_eq!(frame("at 0 dim keep=body amount=0.5 life=1", 0.1).screen.spare, 1.0);
        assert!(frame("at 0 impact life=0.2", 0.05).bodies.is_empty());
    }

    #[test]
    fn places_travel() {
        let x = |t: &str, at: f64| {
            let f = frame(t, at);
            f.quads.iter().map(|q| q.corner[0][0]).fold(f32::MIN, f32::max)
        };
        // Births along the way, and one thing that moves itself.
        let row = "at 0-1 disc every=0.25 pos=0>8,0,0 life=0.1 follow=no size=0.2";
        assert!(x(row, 0.01) < 1.0 && x(row, 0.76) > 5.5, "{} {}", x(row, 0.01), x(row, 0.76));
        let one = "at 0 disc life=1 pos=0>8,0,0 size=0.2 eaten=0";
        assert!(x(one, 0.9) > x(one, 0.1) + 5.0);
        let find = |n: &str| (n == "in").then(|| "at 0 disc life=1 size=0.1 eaten=0".to_string());
        let f = parse_with("at 0 use in scale=2 pos=3,0,0 on=body", &find).unwrap();
        assert_eq!((f.lines[0].pos[0].lo * f.lines[0].scale, f.lines[0].on.as_str()), (3.0, "body"));
    }

    #[test]
    fn a_ribbon_sorts_as_one() {
        let f = frame("at 0 beam dir=1,0,0 long=10 life=1 reach=1", 0.5);
        assert!(f.quads.len() > 6 && f.quads.iter().all(|q| q.depth == f.quads[0].depth));
        let f = frame("at 0 slash arc=120 face=ground size=1 life=1 eaten=0", 0.2);
        let y = |q: &Quad| q.corner.map(|c| c[1]);
        assert!(f.quads.iter().all(|q| y(q).iter().all(|v| (v - y(q)[0]).abs() < 1e-3)), "level");
    }

    /// Fire on a blade covers the whole of it, from where it is told to.
    #[test]
    fn fire_runs_along_the_whole_blade() {
        for (text, from) in [("", 0.0), ("from=0.25", 0.25)] {
            let f = parse(&format!(
                "loop 1\nat 0-1 disc rate=40 life=0.5 within=blade {text} area=0 follow=yes on=hand_r size=0.02 eaten=0 speed=0"
            ))
            .unwrap();
            let now = 2.2;
            let v = View {
                eye: glam::DVec3::new(0.0, 1.2, 8.0),
                forward: glam::Vec3::NEG_Z,
                right: glam::Vec3::X,
                up: glam::Vec3::Y,
                hfov: 1.2,
                aspect: 1.7,
            };
            let mut out = Frame::default();
            play(&f, &Play::default(), now, &v, &Dummy, &mut out);
            let [a, b] = Dummy.spot("hand_r", now).unwrap().line.unwrap();
            let way = (b - a) / (b - a).length_squared();
            let mut at: Vec<f64> = out
                .quads
                .iter()
                .map(|q| {
                    let mid = q
                        .corner
                        .iter()
                        .map(|c| glam::DVec3::new(c[0] as f64, c[1] as f64, c[2] as f64))
                        .sum::<glam::DVec3>()
                        / 4.0;
                    (mid + v.eye - a).dot(way)
                })
                .collect();
            at.sort_by(f64::total_cmp);
            assert!(at.len() > 15 && at[0] >= from - 0.01 && at[0] < from + 0.1, "{at:?}");
            assert!(at[at.len() - 1] > 0.9 && at.windows(2).all(|w| w[1] - w[0] < 0.13), "{at:?}");
        }
    }

    /// A beam within the blade is a sheath: it lies on it from end to end.
    #[test]
    fn a_beam_can_sheathe_the_blade() {
        let f = parse("loop 1\nat 0-1 beam within=blade from=0.25 reach=1 follow=yes on=hand_r size=0.02 rough=0").unwrap();
        let now = 2.2;
        let v = View {
            eye: glam::DVec3::new(0.0, 1.2, 8.0),
            forward: glam::Vec3::NEG_Z,
            right: glam::Vec3::X,
            up: glam::Vec3::Y,
            hfov: 1.2,
            aspect: 1.7,
        };
        let mut out = Frame::default();
        play(&f, &Play::default(), now, &v, &Dummy, &mut out);
        let [a, b] = Dummy.spot("hand_r", now).unwrap().line.unwrap();
        let way = (b - a) / (b - a).length_squared();
        let at: Vec<f64> = out
            .quads
            .iter()
            .flat_map(|q| q.corner)
            .map(|c| (glam::DVec3::new(c[0] as f64, c[1] as f64, c[2] as f64) + v.eye - a).dot(way))
            .collect();
        let (lo, hi) = (at.iter().copied().fold(9.0, f64::min), at.iter().copied().fold(-9.0, f64::max));
        assert!((lo - 0.25).abs() < 0.05 && (hi - 1.0).abs() < 0.05, "{lo} {hi}");
    }

    #[test]
    fn flicker_is_reported() {
        let r = report(&parse("at 0-1 flash every=0.125 life=0.05 amount=1").unwrap());
        assert!(r.flashes_per_second > 3 && r.problems[0].contains("epilepsy"), "{r:?}");
    }

    #[test]
    fn ready_effects_are_sound() {
        for (name, text) in BUILTIN {
            let f = parse(text).unwrap_or_else(|e| panic!("{name}: {e} ({})", e.hint));
            assert_eq!(&f.name, name);
            assert!(!f.about.is_empty(), "{name} says what it is");
            let r = report(&f);
            assert!(r.problems.is_empty(), "{name}: {:?}", r.problems);
        }
        for (name, text) in SETS {
            let s = parse_set(text).unwrap_or_else(|e| panic!("{name}: {e} ({})", e.hint));
            assert_eq!(&s.name, name);
            for e in s.on.values().flatten() {
                assert!(BUILTIN.iter().any(|b| b.0 == e), "{name} names {e}");
            }
        }
    }
}
