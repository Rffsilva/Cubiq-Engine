//! Poses are plain text: data/poses.txt says how to write one.

use std::collections::BTreeMap;
use std::sync::OnceLock;

/// What the numbers of a word mean is in data/poses.txt.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    pub name: String,
    pub about: String,
    pub words: BTreeMap<String, Vec<f32>>,
    /// Joints it cannot do without; `a|b` is one of them.
    pub needs: Vec<String>,
    /// Joints turned further, after the pose: bend, yaw, roll.
    pub more: BTreeMap<String, [f32; 3]>,
}

impl Pose {
    pub fn read(text: &str) -> Result<Vec<Pose>, String> {
        let mut out: Vec<Pose> = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.split("//").next().unwrap_or("").trim();
            if let Some(rest) = line.strip_prefix("pose ") {
                let (name, about) = rest.split_once(' ').unwrap_or((rest, ""));
                out.push(Pose {
                    name: name.into(),
                    about: about.trim().trim_matches('"').into(),
                    ..Pose::default()
                });
                continue;
            }
            for w in line.split_whitespace() {
                let bad = || format!("line {}: '{w}' is not a word=number,number of a pose", n + 1);
                let (k, v) = w.split_once('=').ok_or_else(bad)?;
                if k == "needs" {
                    let p = out.last_mut().ok_or_else(bad)?;
                    p.needs = v.split(',').map(String::from).collect();
                    continue;
                }
                let v: Result<Vec<f32>, _> = v.split(',').map(str::parse).collect();
                let p = out.last_mut().ok_or_else(bad)?;
                p.words.insert(k.into(), v.map_err(|_| bad())?);
            }
        }
        Ok(out)
    }

    /// The first thing it needs that these joints lack.
    pub fn lacks<'a>(&self, joints: impl Iterator<Item = &'a str> + Clone) -> Option<&str> {
        let has = |w: &str| joints.clone().any(|j| j == w || j.strip_suffix("_r") == Some(w));
        self.needs.iter().map(|n| n.as_str()).find(|n| !n.split('|').any(has))
    }

    /// Of one side, or of both.
    pub fn side(&self, word: &str, side: &str) -> Option<&[f32]> {
        self.words
            .get(&format!("{word}{side}"))
            .or_else(|| self.words.get(word))
            .map(|v| &v[..])
    }

    pub fn one(&self, word: &str, plain: f32) -> f32 {
        self.words.get(word).and_then(|v| v.first().copied()).unwrap_or(plain)
    }
}

pub fn poses() -> &'static [Pose] {
    static P: OnceLock<Vec<Pose>> = OnceLock::new();
    P.get_or_init(|| Pose::read(include_str!("../data/poses.txt")).expect("the poses can be read"))
}

pub fn pose(name: &str) -> Option<&'static Pose> {
    poses().iter().find(|p| p.name == name)
}
