//! Grass blades, leaves and fur as agents write them: a material's
//! `strands`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use voxel_core::strands::{StrandKind, Strands};

use crate::error::{ApiError, ApiResult};
use crate::materials::parse_color;

/// Thin strands growing on a material's open faces, moved by the wind.
/// Only a look: nothing collides with them. Fields left out take the
/// kind's usual size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StrandSpec {
    /// "grass" (blades standing on top faces), "leaves" (small leaves
    /// turned every way, on all faces), "fur" (hair lying down the
    /// surface, on all faces) or "none".
    pub kind: String,
    /// Metres, 0.005 to 1.5. Usual: grass 0.16, leaves 0.1, fur 0.05.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    /// Metres, 0.0005 to 0.3. Usual: grass 0.008, leaves 0.05, fur 0.003.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// How thickly they grow: 1 = usual, 0.2 = sparse, 2 = lush; 0.01 to 4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f64>,
    /// 0 = stiff (stubble, needles, bristles), 1 = limp (long grass, a
    /// shaggy coat). Limp strands move more in the wind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bend: Option<f64>,
    /// Colour at the tips, sRGB `#rrggbb`; the roots have the material's
    /// colour. Left out: a little lighter than the material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tip_color: Option<String>,
}

const KINDS: [(&str, StrandKind); 3] = [
    ("grass", StrandKind::Grass),
    ("leaves", StrandKind::Leaves),
    ("fur", StrandKind::Fur),
];

impl StrandSpec {
    /// The usual strands of a kind ("grass", "leaves" or "fur").
    pub fn of(kind: &str) -> Self {
        Self {
            kind: kind.into(),
            length: None,
            width: None,
            density: None,
            bend: None,
            tip_color: None,
        }
    }

    /// Checked and with the usual sizes filled in; `None` for "none".
    pub fn build(&self) -> ApiResult<Option<Strands>> {
        if self.kind == "none" {
            return Ok(None);
        }
        let kind = KINDS.iter().find(|k| k.0 == self.kind).map(|k| k.1).ok_or_else(|| {
            ApiError::invalid("strands.kind", format!("'{}' is not a kind of strands", self.kind))
                .with_hint("use grass, leaves, fur or none")
        })?;
        let mut s = Strands::of(kind);
        let within = |f: &str, v: Option<f64>, lo: f64, hi: f64| match v {
            Some(v) if !(v.is_finite() && (lo..=hi).contains(&v)) => {
                Err(ApiError::invalid(format!("strands.{f}"), format!("must be {lo} to {hi}")))
            }
            v => Ok(v.map(|v| v as f32)),
        };
        if let Some(v) = within("length", self.length, 0.005, 1.5)? {
            s.length = v;
        }
        if let Some(v) = within("width", self.width, 0.0005, 0.3)? {
            s.width = v;
        }
        if let Some(v) = within("density", self.density, 0.01, 4.0)? {
            s.density *= v;
        }
        if let Some(v) = within("bend", self.bend, 0.0, 1.0)? {
            s.bend = v;
        }
        if let Some(c) = &self.tip_color {
            s.tip = Some(voxel_core::materials::from_srgb(parse_color("strands.tip_color", c)?, 0, 0).albedo);
        }
        Ok(Some(s))
    }

    /// How an agent would write `s` in full.
    pub fn describe(s: &Strands) -> Self {
        let round = |v: f32| (v as f64 * 1e4).round() / 1e4;
        Self {
            kind: KINDS.iter().find(|k| k.1 == s.kind).map_or("none", |k| k.0).into(),
            length: Some(round(s.length)),
            width: Some(round(s.width)),
            density: Some(round(s.density / Strands::of(s.kind).density)),
            bend: Some(round(s.bend)),
            tip_color: s.tip.map(|t| {
                let c = t.map(crate::materials::to_srgb);
                format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_filled_in_and_checked() {
        let g = StrandSpec::of("grass").build().unwrap().unwrap();
        assert_eq!(g, Strands::of(StrandKind::Grass));
        assert_eq!(StrandSpec::of("none").build().unwrap(), None);
        let e = StrandSpec::of("hair").build().unwrap_err();
        assert_eq!(e.field.as_deref(), Some("strands.kind"));
        assert!(e.hint.unwrap().contains("fur"));
        let long = StrandSpec {
            length: Some(9.0),
            ..StrandSpec::of("fur")
        };
        assert_eq!(long.build().unwrap_err().field.as_deref(), Some("strands.length"));
        let own = StrandSpec {
            length: Some(0.4),
            density: Some(0.5),
            tip_color: Some("#d8c060".into()),
            ..StrandSpec::of("grass")
        };
        let s = own.build().unwrap().unwrap();
        assert_eq!(s.length, 0.4);
        // Said back in full, and read again, it is the same.
        let d = StrandSpec::describe(&s);
        assert_eq!((d.density, d.tip_color.as_deref()), (Some(0.5), Some("#d8c060")));
        assert_eq!(d.build().unwrap().unwrap().density, s.density);
    }
}
