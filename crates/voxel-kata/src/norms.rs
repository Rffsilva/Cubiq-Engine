//! What real movement measures: limits taken from recordings of people.

use crate::eyes::{Facts, Gauges};

pub const FALL: (f64, f64) = (0.6, 1.5);
pub const SKATE: (f64, f64) = (0.35, 0.8);
pub const GLIDE: (f64, f64) = (0.35, 0.7);
pub const SINK: (f64, f64) = (0.045, 0.12);
pub const SHAKE: (f64, f64) = (8.0, 25.0);
pub const SNAP: (f64, f64) = (3700.0, 7000.0);
pub const JOLT: (f64, f64) = (4.2, 6.0);
pub const SLIP: (f64, f64) = (0.65, 0.85);
pub const HAND_SPEED: f64 = 13.0;
pub const FOOT_SPEED: f64 = 15.0;
pub const TIPPING: (f64, f64) = (0.8, 2.5);
pub const SPREAD: (f64, f64) = (0.045, 0.02);
pub const THROUGH: f64 = 0.06;

/// How far a person's joints go, for each of a bone's three numbers:
/// what all but 3 in 1,000 recordings stay within, plus the reach that
/// anatomy adds (an arm straight overhead is 180). A trunk or neck bone may
/// take the whole of its group's share, as people who write often do.
pub fn limits(stem: &str) -> Option<[(f64, f64); 3]> {
    Some(match stem {
        "spine" | "chest" => [(-60.0, 90.0), (-50.0, 50.0), (-50.0, 50.0)],
        "neck" | "head" => [(-65.0, 75.0), (-50.0, 50.0), (-85.0, 85.0)],
        "arm" => [(-90.0, 200.0), (-75.0, 190.0), (-180.0, 180.0)],
        "elbow" => [(-10.0, 160.0), (-25.0, 25.0), (-100.0, 100.0)],
        "leg" => [(-60.0, 160.0), (-50.0, 105.0), (-120.0, 120.0)],
        "knee" => [(-15.0, 165.0), (-25.0, 25.0), (-50.0, 50.0)],
        _ => return None,
    })
}

struct Check {
    /// What is measured, in words, with its unit.
    what: &'static str,
    of: fn(&Facts, &Gauges) -> f64,
    /// Fine from..to; what to do when under and when over.
    good: (f64, f64),
    under: &'static str,
    over: &'static str,
}

struct Job {
    names: &'static [&'static str],
    checks: &'static [Check],
}

const ANY: f64 = f64::INFINITY;

fn foot(f: &Facts) -> f64 {
    f.fastest_foot.as_ref().map_or(0.0, |p| p.speed)
}
fn hand(f: &Facts) -> f64 {
    f.fastest_hand.as_ref().map_or(0.0, |p| p.speed)
}

/// Each range holds about 19 of 20 real recordings of its kind.
static JOBS: &[Job] = &[
    Job {
        names: &["kick"],
        checks: &[
            Check {
                what: "the kicking foot's top speed, m/s",
                of: |f, _| foot(f),
                good: (4.5, 16.0),
                under: "give the hit 0.08-0.15 s and `snap`, from a knee folded to 100 or more",
                over: "give the hit more time",
            },
            Check {
                what: "how high the foot gets, share of height",
                of: |f, _| f.highest_foot,
                good: (0.25, ANY),
                under: "raise the thigh (leg swing=) and open the knee at the hit",
                over: "",
            },
        ],
    },
    Job {
        names: &["punch", "strike", "slash"],
        checks: &[Check {
            what: "the hand's top speed, m/s",
            of: |f, _| hand(f),
            good: (3.4, 13.0),
            under: "give the hit 0.08-0.15 s and `snap`, wind up first, turn the hips and chest into it",
            over: "give the hit more time",
        }],
    },
    Job {
        names: &["throw"],
        checks: &[Check {
            what: "the hand's top speed, m/s",
            of: |f, _| hand(f),
            good: (5.0, 16.0),
            under: "wind the arm up behind and overhead, then bring it through in 0.1-0.2 s with a step and a turn of the chest",
            over: "give the throw more time",
        }],
    },
    Job {
        names: &["jump"],
        checks: &[
            Check {
                what: "time off the floor, s",
                of: |f, _| f.airtime,
                good: (0.2, 1.1),
                under: "add `air T0-T1` of 0.3 s or more",
                over: "shorten the `air`: people stay up 0.7 s at most in one jump",
            },
            Check {
                what: "how low the hips go before or after, share of standing",
                of: |f, _| f.hips_low,
                good: (0.0, 0.93),
                under: "",
                over: "bend the knees and hips before leaving the floor and on landing",
            },
        ],
    },
    Job {
        names: &["walk", "sneak", "limp", "march"],
        checks: &[
            Check {
                what: "the hips' top speed, m/s",
                of: |f, _| f.top_speed,
                good: (0.3, 2.4),
                under: "move the hips `fwd` by a step's length for every step (about 0.7 m)",
                over: "shorten the steps or take more time; over 2.4 m/s people run",
            },
            Check {
                what: "time off the floor, s",
                of: |f, _| f.airtime,
                good: (0.0, 0.1),
                under: "",
                over: "keep one foot down at every moment",
            },
        ],
    },
    Job {
        names: &["run", "sprint", "jog"],
        checks: &[
            Check {
                what: "the hips' top speed, m/s",
                of: |f, _| f.top_speed,
                good: (2.0, 9.0),
                under: "longer steps in less time: 2.5-3.5 steps a second, 1 m or more each",
                over: "slower: the fastest people run 12 m/s",
            },
            Check {
                what: "time off the floor, s",
                of: |f, _| f.airtime,
                good: (0.04, ANY),
                under: "leave the floor between steps: `air` of 0.08-0.15 s each",
                over: "",
            },
        ],
    },
    Job {
        names: &["idle", "stand", "wait"],
        checks: &[
            Check {
                what: "the hands' top speed, m/s",
                of: |f, _| hand(f),
                good: (0.01, 1.4),
                under: "let it breathe: `wave chest bend=2 every=3`",
                over: "calmer: smaller or slower moves of the arms",
            },
            Check {
                what: "the hips' top speed, m/s",
                of: |f, _| f.top_speed,
                good: (0.0, 0.5),
                under: "",
                over: "keep the hips in place, only shifting the weight",
            },
        ],
    },
    Job {
        names: &["backflip"],
        checks: &[Check {
            what: "somersaults (backward is minus)",
            of: |f, _| f.somersaults,
            good: (-1.2, -0.85),
            under: "one whole turn: hips bend from 0 to -360",
            over: "turn the hips all the way round backward: bend from 0 to -360, with beats at about -90, -180 and -270",
        }],
    },
    Job {
        names: &["frontflip", "flip"],
        checks: &[Check {
            what: "somersaults (forward is plus)",
            of: |f, _| f.somersaults,
            good: (0.85, 1.2),
            under: "turn the hips all the way round forward: bend from 0 to 360, with beats at about 90, 180 and 270",
            over: "one whole turn: hips bend from 0 to 360",
        }],
    },
    Job {
        names: &["cartwheel"],
        checks: &[
            Check {
                what: "cartwheel turns",
                of: |f, _| f.cartwheels.abs(),
                good: (0.85, 1.2),
                under: "turn the hips all the way round sideways: lean from 0 to 360",
                over: "one whole turn: hips lean from 0 to 360",
            },
            Check {
                what: "share of the time on the hands",
                of: |f, _| f.on_hands,
                good: (0.05, ANY),
                under: "reach the floor with the hands: arms overhead (swing=180), hips at 0.9 m or so while upside down",
                over: "",
            },
        ],
    },
    Job {
        names: &["sit", "crouch"],
        checks: &[Check {
            what: "lowest hips, share of standing",
            of: |f, _| f.hips_low,
            good: (0.0, 0.75),
            under: "",
            over: "fold hips and knees more: legs swing=90, knees bend=90",
        }],
    },
    Job {
        names: &["crawl", "roll"],
        checks: &[Check {
            what: "lowest hips, share of standing",
            of: |f, _| f.hips_low,
            good: (0.0, 0.55),
            under: "",
            over: "bring the hips down to the floor",
        }],
    },
    Job {
        names: &["fall"],
        checks: &[Check {
            what: "hips at the end, share of standing",
            of: |f, _| f.hips_end,
            good: (0.0, 0.5),
            under: "",
            over: "end lying or sitting: bring the hips all the way down to the floor and let the arms and legs give way",
        }],
    },
    Job {
        names: &["handstand"],
        checks: &[Check {
            what: "share of the time on the hands",
            of: |f, _| f.on_hands,
            good: (0.2, ANY),
            under: "hips bend=180, arms swing=180, and both hands `on=` the floor",
            over: "",
        }],
    },
    Job {
        names: &["climb"],
        checks: &[Check {
            what: "how high the hips get, share of standing",
            of: |f, _| f.hips_high,
            good: (1.1, ANY),
            under: "climb with `hips up=` and put hands and feet `on=` the steps",
            over: "",
        }],
    },
];

/// The words `meant` can check.
pub fn jobs() -> Vec<&'static str> {
    JOBS.iter().flat_map(|j| j.names.iter().copied()).collect()
}

/// What a movement meant to be `what` lacks: level, what, fix. `None` when
/// there is no check for that word.
pub fn job(what: &str, f: &Facts, g: &Gauges) -> Option<Vec<(&'static str, String, String)>> {
    let j = JOBS.iter().find(|j| j.names.contains(&what))?;
    let mut out = Vec::new();
    for c in j.checks {
        let x = (c.of)(f, g);
        let (lo, hi) = c.good;
        if (lo..=hi).contains(&x) {
            continue;
        }
        let (edge, fix) = if x < lo { (lo, c.under) } else { (hi, c.over) };
        // Far off is not the thing at all; a little off is a weak one.
        let level = if (x - edge).abs() > 0.35 * edge.abs().max(0.1) {
            "bad"
        } else {
            "warn"
        };
        let real = if hi == ANY {
            format!("{lo} or more")
        } else {
            format!("{lo} to {hi}")
        };
        out.push((
            level,
            format!("for a {what}, {} is {x:.2}; real ones have {real}", c.what),
            fix.to_string(),
        ));
    }
    Some(out)
}

/// The table of jobs, for the written guide.
pub fn table() -> String {
    let mut s = String::from("| meant | what is checked | real ones |\n|---|---|---|\n");
    for j in JOBS {
        for c in j.checks {
            let (lo, hi) = c.good;
            let r = if hi == ANY {
                format!("{lo} or more")
            } else {
                format!("{lo} to {hi}")
            };
            s += &format!("| {} | {} | {r} |\n", j.names.join(", "), c.what);
        }
    }
    s
}
