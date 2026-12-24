//! An effect in words and numbers.

use schemars::JsonSchema;
use serde::Serialize;

use crate::Flare;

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

pub fn report(_flare: &Flare) -> Report {
    Report::default()
}
