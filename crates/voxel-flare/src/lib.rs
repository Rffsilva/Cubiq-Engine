//! Flare: visual effects as text.
//!
//! An effect is a few lines, each putting one drawn thing (a star, a ring,
//! flames, a trail, a flash of the whole picture) at a moment. Playing it
//! is stateless: what shows at time `t` follows from the text, the seed and
//! where things are, so every viewer sees the same and any moment can be
//! looked at. The output is a list of flat shapes with crisp edges.

mod builtin;
pub mod draw;
mod lang;
mod play;
mod report;

pub use builtin::{BUILTIN, SETS};
pub use draw::*;
pub use lang::{Fault, Flare, KINDS, Kind, LANGUAGE, Line, Set, hex, parse, parse_set, parse_with};
pub use play::{Play, play};
pub use report::{Dummy, Report, report};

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
    fn same_text_same_picture() {
        let t = "loop 0.5\ncolor main #40a0ff\nat 0-0.5 flame rate=30 within=body on=body\nat 0 orb life=0.5";
        assert_eq!(frame(t, 1.7), frame(t, 1.7));
        assert!(frame(t, 1.7).quads.len() > 5);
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
