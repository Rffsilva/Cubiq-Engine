//! The text form of effects and of sets.

use std::collections::BTreeMap;
use std::fmt;

/// The reference agents read (`flare_language`).
pub const LANGUAGE: &str = include_str!("LANGUAGE.md");

/// What is wrong, where, and what to write instead.
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    /// Line, from 1 (0: the whole text).
    pub line: usize,
    pub message: String,
    pub hint: String,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.line > 0 {
            write!(f, "line {}: ", self.line)?;
        }
        f.write_str(&self.message)
    }
}

/// One effect.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Flare {
    pub name: String,
    pub about: String,
    /// Seconds the text describes. A looping effect repeats them.
    pub seconds: f64,
    pub loops: bool,
}

impl Flare {
    /// Seconds from start until nothing shows; None while it loops until stopped.
    pub fn length(&self) -> Option<f64> {
        (!self.loops).then_some(self.seconds)
    }
}

pub fn parse(_text: &str) -> Result<Flare, Fault> {
    Ok(Flare::default())
}

/// Which effect shows for each event of a character's movements:
/// `on hit: impact_blue`. An event may start several.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Set {
    pub name: String,
    pub about: String,
    pub on: BTreeMap<String, Vec<String>>,
    /// Colours that replace the effects' own (`color main #ff8020`).
    pub colors: BTreeMap<String, [f32; 3]>,
}

pub fn parse_set(_text: &str) -> Result<Set, Fault> {
    Ok(Set::default())
}
