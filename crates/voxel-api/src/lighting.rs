//! World lighting: time of day, sun and moon, sky colours, ambient and
//! bounced light, fog, glow and exposure. Saved per world in
//! `worlds/<w>/lighting.toml`; a change emits `Event::LightingChanged`.
//!
//! [`Lighting`] is what people and agents write (a few plain settings);
//! [`LightParams`] is what the renderer needs (directions and linear
//! colours), worked out by [`Lighting::params`]. With no `time` the
//! params are the engine's classic fixed afternoon light, so worlds that
//! never touch lighting look exactly as before.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::materials::parse_color;
use crate::session::{Event, Session};

pub const LIGHTING_FILE: &str = "lighting.toml";

/// A world's light settings. Every field is optional; leave fields out
/// to keep the defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lighting {
    /// Hour of the day, 0 to 24 (6 sunrise, 12 noon, 18 sunset, 0
    /// midnight with moonlight). Leave out for the classic fixed
    /// afternoon sun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    /// Compass direction the sun rises from, degrees: 0 = +x, 90 = +z.
    #[serde(default)]
    pub sun_heading: f64,
    /// Highest sun of the day (at noon), degrees above the horizon.
    #[serde(default = "sixty")]
    pub sun_height: f64,
    /// Multiplies the sun (or moon) light.
    #[serde(default = "one")]
    pub sun_strength: f64,
    /// Sun colour as "#rrggbb", replacing the time-of-day colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sun_colour: Option<String>,
    /// Sky colour straight up, "#rrggbb".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky_colour: Option<String>,
    /// Sky colour at the horizon (also the fog colour), "#rrggbb".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon_colour: Option<String>,
    /// Multiplies the soft light from the sky (shadows get lighter).
    #[serde(default = "one")]
    pub ambient: f64,
    /// Colour of the soft light from the sky, "#rrggbb", replacing the
    /// time-of-day colour (its brightness stays; `ambient` changes that).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient_colour: Option<String>,
    /// Bounced light: sunlight reflected off the ground onto surfaces
    /// facing down or sideways (under roofs, overhangs). 0 = none.
    #[serde(default = "one")]
    pub bounce: f64,
    /// Colour of the ground that light bounces off, "#rrggbb".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_colour: Option<String>,
    /// Sky light in closed rooms and caves: 1 = every room gets some, so
    /// unlit rooms are dark grey; 0 = truly dark, only light that comes in
    /// through openings or from lamps and glowing materials; between, part
    /// of it.
    #[serde(default = "one")]
    pub room_light: f64,
    /// Distance in metres at which fog hides about two thirds of a view.
    /// Small numbers make thick fog.
    #[serde(default = "fog_default")]
    pub fog_m: f64,
    /// Brightness of the final picture (1 = normal).
    #[serde(default = "one")]
    pub exposure: f64,
    /// Multiplies how bright glowing materials are.
    #[serde(default = "one")]
    pub glow: f64,
    /// Height fog: a low layer of thick fog (6 times `fog_m`'s) at
    /// `fog_base`, thinning to a third every `fog_height` metres up, on
    /// top of the normal fog. 0 = none. Around 20-80 fills valleys and
    /// leaves peaks clear.
    #[serde(default)]
    pub fog_height: f64,
    /// Height (world y, metres) of the bottom of the height fog layer;
    /// usually the valley floor or water level.
    #[serde(default)]
    pub fog_base: f64,
    /// Sunlight scattered in the fog: a warm glow towards the sun through
    /// haze. 0 = none, 1 = clear, 3 = strong.
    #[serde(default)]
    pub fog_sun: f64,
    /// Glow around bright light (sun, sky, glowing materials). 0 = none,
    /// 0.3 subtle, 1 strong.
    #[serde(default)]
    pub bloom: f64,
    /// Colour intensity: 1 = unchanged, 0 = grey, 1.3 = vivid.
    #[serde(default = "one")]
    pub saturation: f64,
    /// 1 = unchanged; above 1 darker darks and brighter lights.
    #[serde(default = "one")]
    pub contrast: f64,
    /// Colour temperature: negative cooler (blue), positive warmer
    /// (orange); -1 to 1.
    #[serde(default)]
    pub warmth: f64,
    /// Darkens the corners of the picture: 0 = none, 0.3 subtle, 1 strong.
    #[serde(default)]
    pub vignette: f64,
    /// Waves on water and other liquids: 0 = a calm mirror, 1 = a light
    /// breeze, 3 = choppy.
    #[serde(default = "one")]
    pub water_waves: f64,
    /// Wind that moves grass, leaves and fur: 0 = still air, 1 = a breeze,
    /// 3 = a storm.
    #[serde(default = "one")]
    pub wind: f64,
    /// Where the wind blows to, degrees from +x towards +z.
    #[serde(default = "wind_heading_default")]
    pub wind_heading: f64,
    /// How smooth figures (characters and creatures made of smooth
    /// models) are lit: "real" (soft light, highlights, darker corners)
    /// or "toon", a drawn anime look: two flat tones with a clear edge,
    /// shadow as a tint, no gloss, sunlight with a hard edge and a dark
    /// line round each figure and where one part passes in front of
    /// another. The voxel world (props, trees, voxel characters) gets the
    /// same look.
    #[serde(default, skip_serializing_if = "FigureLight::is_real")]
    pub figure_light: FigureLight,
    /// "toon": the colour of the shadow side, "#rrggbb" (multiplies the
    /// figure's colour; default "#d5c2d5", a soft violet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toon_shadow: Option<String>,
    /// "toon": the line's colour, "#rrggbb" (default: a dark shade of the
    /// figure's own colour).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_colour: Option<String>,
    /// "toon": the line's width in pixels of a picture 1080 high (wider
    /// pictures get a wider line); 0 = no line.
    #[serde(default = "outline_width_default")]
    pub outline_width: f64,
    /// "toon": how many flat tones, 2 to 5 (2: lit and shade).
    #[serde(default = "two")]
    pub toon_tones: u32,
    /// "toon": how much the line swells on the shaded side, 0 (even) to 3
    /// (four times as wide in full shade).
    #[serde(default)]
    pub line_swell: f64,
    /// "toon": a thin rim of this colour round smooth figures, "#rrggbb"
    /// (none when left out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rim_colour: Option<String>,
    /// A black-and-white drawn picture: "ink" (white paper, black ink,
    /// hatching in the shade of toon figures and world) or "inverted"
    /// (white on black); "none" (default) keeps the colours.
    #[serde(default, skip_serializing_if = "Ink::is_none")]
    pub ink: Ink,
    /// With `ink`: the one colour kept, "#rrggbb" (what is near this hue
    /// stays in colour, like a cat's orange); none when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink_keep: Option<String>,
    /// A soft shadow on the ground under smooth figures where they touch
    /// it, 0 (none) to 1 (dark), so that they stand on it. None: 0.75 with
    /// "toon" (the drawn look has no other cue), 0 with "real".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact_shadow: Option<f64>,
}

/// A black-and-white drawn picture (see [`Lighting::ink`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Ink {
    #[default]
    None,
    Ink,
    Inverted,
}

impl Ink {
    fn is_none(&self) -> bool {
        *self == Ink::None
    }
}

fn two() -> u32 {
    2
}

/// How smooth figures are lit (see [`Lighting::figure_light`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FigureLight {
    #[default]
    Real,
    Toon,
}

impl FigureLight {
    fn is_real(&self) -> bool {
        *self == FigureLight::Real
    }
}

/// How dark the shadow under toon figures is when a game sets none.
pub const TOON_CONTACT: f64 = 0.75;

fn outline_width_default() -> f64 {
    2.5
}

/// The default toon shadow tint, "#d5c2d5".
pub const TOON_SHADOW: &str = "#d5c2d5";

fn wind_heading_default() -> f64 {
    30.0
}

fn one() -> f64 {
    1.0
}
fn sixty() -> f64 {
    60.0
}
fn fog_default() -> f64 {
    CLASSIC_FOG
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            time: None,
            sun_heading: 0.0,
            sun_height: 60.0,
            sun_strength: 1.0,
            sun_colour: None,
            sky_colour: None,
            horizon_colour: None,
            ambient: 1.0,
            ambient_colour: None,
            bounce: 1.0,
            ground_colour: None,
            room_light: 1.0,
            fog_m: CLASSIC_FOG,
            exposure: 1.0,
            glow: 1.0,
            fog_height: 0.0,
            fog_base: 0.0,
            fog_sun: 0.0,
            bloom: 0.0,
            saturation: 1.0,
            contrast: 1.0,
            warmth: 0.0,
            vignette: 0.0,
            water_waves: 1.0,
            wind: 1.0,
            wind_heading: wind_heading_default(),
            figure_light: FigureLight::Real,
            toon_shadow: None,
            outline_colour: None,
            outline_width: outline_width_default(),
            toon_tones: 2,
            line_swell: 0.0,
            rim_colour: None,
            ink: Ink::None,
            ink_keep: None,
            contact_shadow: None,
        }
    }
}

impl Lighting {
    /// The engine's stylised look on top of these settings: valley haze
    /// with sun glow, soft bloom and a warm, slightly vivid grade. Fields
    /// already changed from their defaults are kept.
    pub fn stylised(mut self) -> Self {
        let d = Self::default();
        let set = |v: &mut f64, dv: f64, new: f64| {
            if *v == dv {
                *v = new;
            }
        };
        set(&mut self.fog_height, d.fog_height, 40.0);
        set(&mut self.fog_sun, d.fog_sun, 1.0);
        set(&mut self.bloom, d.bloom, 0.3);
        set(&mut self.saturation, d.saturation, 1.06);
        set(&mut self.contrast, d.contrast, 1.04);
        set(&mut self.warmth, d.warmth, 0.08);
        set(&mut self.vignette, d.vignette, 0.2);
        self
    }
}

/// What the renderer needs: unit direction to the light, linear colours.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, JsonSchema)]
pub struct LightParams {
    /// Unit vector towards the sun, or the moon at night.
    pub sun_dir: [f32; 3],
    pub sun_colour: [f32; 3],
    /// Tint of the sun's disc and glow in the sky.
    pub sun_disc: [f32; 3],
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    /// Sky light on surfaces facing up.
    pub ambient_sky: [f32; 3],
    /// Bounced light on surfaces facing down.
    pub ambient_ground: [f32; 3],
    pub fog_m: f32,
    pub exposure: f32,
    pub glow: f32,
    /// Sun height above the horizon, degrees (negative: night).
    pub sun_elevation: f32,
    pub fog_height: f32,
    pub fog_base: f32,
    pub fog_sun: f32,
    pub bloom: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub warmth: f32,
    pub vignette: f32,
    pub water_waves: f32,
    pub room_light: f32,
    pub wind: f32,
    pub wind_heading: f32,
    /// Smooth figures drawn in two tones with a line.
    pub toon: bool,
    /// Linear colour of the toon shadow side (multiplies the figure's).
    pub toon_shadow: [f32; 3],
    /// Linear colour of the toon line; None: a dark shade of the figure's.
    pub outline_colour: Option<[f32; 3]>,
    /// Width of the toon line, pixels of a picture 1080 high.
    pub outline_width: f32,
    /// Flat tones of the toon look, 2 to 5.
    pub toon_tones: f32,
    /// How much the toon line swells in the shade (0 = even).
    pub line_swell: f32,
    /// Linear colour of the rim round smooth figures; None: no rim.
    pub rim_colour: Option<[f32; 3]>,
    /// 0: colour; 1: black ink on white; 2: white on black.
    pub ink: f32,
    /// Linear colour whose hue stays in colour under ink; None: none.
    pub ink_keep: Option<[f32; 3]>,
    /// How dark the shadow under smooth figures where they touch the
    /// ground is, 0 to 1.
    pub contact_shadow: f32,
}

impl LightParams {
    /// Classic light with no stylised effects (struct update base).
    const NEUTRAL: Self = Self {
        sun_dir: [0.0, 1.0, 0.0],
        sun_colour: CLASSIC_SUN,
        sun_disc: CLASSIC_DISC,
        zenith: CLASSIC_ZENITH,
        horizon: CLASSIC_HORIZON,
        ambient_sky: CLASSIC_AMBIENT,
        ambient_ground: CLASSIC_BOUNCE,
        fog_m: CLASSIC_FOG as f32,
        exposure: 1.0,
        glow: 1.0,
        sun_elevation: 0.0,
        fog_height: 0.0,
        fog_base: 0.0,
        fog_sun: 0.0,
        bloom: 0.0,
        saturation: 1.0,
        contrast: 1.0,
        warmth: 0.0,
        vignette: 0.0,
        water_waves: 1.0,
        room_light: 1.0,
        wind: 1.0,
        wind_heading: 30.0,
        toon: false,
        toon_shadow: [0.665, 0.540, 0.665],
        outline_colour: None,
        outline_width: 2.5,
        toon_tones: 2.0,
        line_swell: 0.0,
        rim_colour: None,
        ink: 0.0,
        ink_keep: None,
        contact_shadow: 0.0,
    };

    /// The classic fixed afternoon light (previews, worlds without
    /// lighting settings).
    pub fn classic() -> Self {
        Lighting::default().params().expect("default light is valid")
    }
}

pub const CLASSIC_SUN_DIR: [f32; 3] = [0.48, 0.72, 0.30];
pub const CLASSIC_SUN: [f32; 3] = [2.7, 2.5, 2.2];
pub const CLASSIC_DISC: [f32; 3] = [1.0, 0.85, 0.6];
pub const CLASSIC_ZENITH: [f32; 3] = [0.16, 0.32, 0.72];
pub const CLASSIC_HORIZON: [f32; 3] = [0.62, 0.74, 0.88];
pub const CLASSIC_AMBIENT: [f32; 3] = [0.34, 0.42, 0.56];
pub const CLASSIC_BOUNCE: [f32; 3] = [0.10, 0.09, 0.07];
pub const CLASSIC_FOG: f64 = 2200.0;

type C3 = [f32; 3];

fn mix(a: C3, b: C3, t: f32) -> C3 {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
fn mul(a: C3, s: f32) -> C3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn mulc(a: C3, b: C3) -> C3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}
fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// sRGB "#rrggbb" to linear.
fn linear(field: &str, c: &str) -> ApiResult<C3> {
    let rgb = parse_color(field, c)?;
    let f = |v: u32| {
        let x = v as f32 / 255.0;
        if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    Ok([f(rgb >> 16 & 255), f(rgb >> 8 & 255), f(rgb & 255)])
}
fn normalize(v: [f64; 3]) -> C3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
    [(v[0] / l) as f32, (v[1] / l) as f32, (v[2] / l) as f32]
}

impl Lighting {
    /// Reject values out of range, naming the field.
    pub fn check(&self) -> ApiResult<()> {
        let range = |f: &str, v: f64, lo: f64, hi: f64| {
            if v.is_finite() && (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(ApiError::invalid(f, format!("{lo} to {hi}")))
            }
        };
        if let Some(t) = self.time {
            range("time", t, 0.0, 24.0)?;
        }
        range("sun_heading", self.sun_heading, -360.0, 360.0)?;
        range("sun_height", self.sun_height, 5.0, 90.0)?;
        range("sun_strength", self.sun_strength, 0.0, 10.0)?;
        range("ambient", self.ambient, 0.0, 10.0)?;
        range("bounce", self.bounce, 0.0, 10.0)?;
        range("fog_m", self.fog_m, 5.0, 100_000.0)?;
        range("exposure", self.exposure, 0.05, 20.0)?;
        range("glow", self.glow, 0.0, 20.0)?;
        range("fog_height", self.fog_height, 0.0, 10_000.0)?;
        range("fog_base", self.fog_base, -100_000.0, 100_000.0)?;
        range("fog_sun", self.fog_sun, 0.0, 10.0)?;
        range("bloom", self.bloom, 0.0, 4.0)?;
        range("saturation", self.saturation, 0.0, 3.0)?;
        range("contrast", self.contrast, 0.25, 3.0)?;
        range("warmth", self.warmth, -1.0, 1.0)?;
        range("vignette", self.vignette, 0.0, 1.0)?;
        range("water_waves", self.water_waves, 0.0, 5.0)?;
        range("room_light", self.room_light, 0.0, 1.0)?;
        range("wind", self.wind, 0.0, 5.0)?;
        range("wind_heading", self.wind_heading, -360.0, 360.0)?;
        range("outline_width", self.outline_width, 0.0, 12.0)?;
        range("line_swell", self.line_swell, 0.0, 3.0)?;
        if let Some(c) = self.contact_shadow {
            range("contact_shadow", c, 0.0, 1.0)?;
        }
        if !(2..=5).contains(&self.toon_tones) {
            return Err(ApiError::invalid("toon_tones", "2 to 5"));
        }
        for (f, c) in [
            ("sun_colour", &self.sun_colour),
            ("sky_colour", &self.sky_colour),
            ("horizon_colour", &self.horizon_colour),
            ("ground_colour", &self.ground_colour),
            ("ambient_colour", &self.ambient_colour),
            ("toon_shadow", &self.toon_shadow),
            ("outline_colour", &self.outline_colour),
            ("rim_colour", &self.rim_colour),
            ("ink_keep", &self.ink_keep),
        ] {
            if let Some(c) = c {
                parse_color(f, c)?;
            }
        }
        Ok(())
    }

    /// Settings that do nothing with the others as they are, and why.
    pub fn idle(&self) -> Vec<String> {
        let plain = Self::default();
        let mut v = Vec::new();
        if self.time.is_none() && (self.sun_heading, self.sun_height) != (plain.sun_heading, plain.sun_height) {
            v.push("sun_heading and sun_height do nothing without time: the classic fixed sun is used (give time, for example 15)".into());
        }
        v
    }

    /// Unit vector to the sun at `hours` (it may be below the horizon).
    pub fn sun_at(&self, hours: f64) -> C3 {
        let h = self.sun_heading.to_radians();
        let east = [h.cos(), 0.0, h.sin()];
        let side = [-h.sin(), 0.0, h.cos()];
        let el = self.sun_height.to_radians();
        // 0 at sunrise (6 h), pi at sunset (18 h).
        let a = (hours - 6.0) / 12.0 * std::f64::consts::PI;
        let (s, c) = a.sin_cos();
        normalize([
            east[0] * c + side[0] * el.cos() * s,
            el.sin() * s,
            east[2] * c + side[2] * el.cos() * s,
        ])
    }

    /// The renderer's light for these settings.
    pub fn params(&self) -> ApiResult<LightParams> {
        self.check()?;
        let mut p = match self.time {
            None => LightParams {
                sun_dir: normalize(CLASSIC_SUN_DIR.map(f64::from)),
                sun_colour: CLASSIC_SUN,
                sun_disc: CLASSIC_DISC,
                zenith: CLASSIC_ZENITH,
                horizon: CLASSIC_HORIZON,
                ambient_sky: CLASSIC_AMBIENT,
                ambient_ground: CLASSIC_BOUNCE,
                fog_m: self.fog_m as f32,
                exposure: 1.0,
                glow: 1.0,
                sun_elevation: 0.0,
                ..LightParams::NEUTRAL
            },
            Some(t) => self.time_params(t),
        };
        if self.time.is_none() {
            p.sun_elevation = p.sun_dir[1].clamp(-1.0, 1.0).asin().to_degrees();
        }
        // Overrides and multipliers.
        if let Some(c) = &self.sun_colour {
            let lum = |v: C3| v[0] * 0.3 + v[1] * 0.5 + v[2] * 0.2;
            let k = lum(p.sun_colour).max(1e-4);
            let c = linear("sun_colour", c)?;
            p.sun_colour = mul(c, k / lum(c).max(1e-4));
        }
        if let Some(c) = &self.sky_colour {
            p.zenith = linear("sky_colour", c)?;
        }
        if let Some(c) = &self.horizon_colour {
            p.horizon = linear("horizon_colour", c)?;
        }
        p.sun_colour = mul(p.sun_colour, self.sun_strength as f32);
        if let Some(c) = &self.ambient_colour {
            let lum = |v: C3| v[0] * 0.3 + v[1] * 0.5 + v[2] * 0.2;
            let k = lum(p.ambient_sky);
            let c = linear("ambient_colour", c)?;
            p.ambient_sky = mul(c, k / lum(c).max(1e-4));
        }
        p.ambient_sky = mul(p.ambient_sky, self.ambient as f32);
        if self.time.is_none() && self.ground_colour.is_none() {
            p.ambient_ground = mul(p.ambient_ground, self.bounce as f32);
        } else {
            let ground = match &self.ground_colour {
                Some(c) => linear("ground_colour", c)?,
                None => [0.12, 0.11, 0.09],
            };
            // Sunlight that reaches the ground, plus sky light on it.
            let up = p.sun_dir[1].max(0.0);
            let lit = mul(p.sun_colour, up * 0.32);
            let total = [
                lit[0] + p.ambient_sky[0] * 0.5,
                lit[1] + p.ambient_sky[1] * 0.5,
                lit[2] + p.ambient_sky[2] * 0.5,
            ];
            p.ambient_ground = mul(mulc(ground, total), self.bounce as f32);
        }
        p.fog_m = self.fog_m as f32;
        p.exposure *= self.exposure as f32;
        p.glow = self.glow as f32;
        p.fog_height = self.fog_height as f32;
        p.fog_base = self.fog_base as f32;
        p.fog_sun = self.fog_sun as f32;
        p.bloom = self.bloom as f32;
        p.saturation = self.saturation as f32;
        p.contrast = self.contrast as f32;
        p.warmth = self.warmth as f32;
        p.vignette = self.vignette as f32;
        p.water_waves = self.water_waves as f32;
        p.room_light = self.room_light as f32;
        p.wind = self.wind as f32;
        p.wind_heading = self.wind_heading as f32;
        p.toon = self.figure_light == FigureLight::Toon;
        p.toon_shadow = linear("toon_shadow", self.toon_shadow.as_deref().unwrap_or(TOON_SHADOW))?;
        p.outline_colour = match &self.outline_colour {
            Some(c) => Some(linear("outline_colour", c)?),
            None => None,
        };
        p.outline_width = self.outline_width as f32;
        p.toon_tones = self.toon_tones as f32;
        p.line_swell = self.line_swell as f32;
        p.rim_colour = self.rim_colour.as_deref().map(|c| linear("rim_colour", c)).transpose()?;
        p.ink = match self.ink {
            Ink::None => 0.0,
            Ink::Ink => 1.0,
            Ink::Inverted => 2.0,
        };
        p.ink_keep = self.ink_keep.as_deref().map(|c| linear("ink_keep", c)).transpose()?;
        p.contact_shadow = self.contact_shadow.unwrap_or(if p.toon { TOON_CONTACT } else { 0.0 }) as f32;
        Ok(p)
    }

    fn time_params(&self, hours: f64) -> LightParams {
        let sun = self.sun_at(hours);
        let e = sun[1].asin().to_degrees();
        // Day 1 at e >= 10, 0 below -6; warm near the horizon.
        let day = smooth(-6.0, 10.0, e);
        let warm = 1.0 - smooth(2.0, 25.0, e);
        let sunset: C3 = [2.6, 1.25, 0.5];
        let moon: C3 = [0.11, 0.14, 0.25];
        let sun_light = mul(mix(CLASSIC_SUN, sunset, warm), smooth(-3.0, 4.0, e));
        let moon_light = mul(moon, 1.0 - smooth(-6.0, -1.0, e));
        let sun_strong = sun_light.iter().sum::<f32>() >= moon_light.iter().sum::<f32>();
        let (dir, colour) = if sun_strong {
            (sun, sun_light)
        } else {
            ([-sun[0], -sun[1], -sun[2]], moon_light)
        };
        let night_zenith: C3 = [0.004, 0.007, 0.022];
        let night_horizon: C3 = [0.02, 0.028, 0.055];
        let dusk_zenith: C3 = [0.18, 0.22, 0.45];
        let dusk_horizon: C3 = [0.95, 0.5, 0.25];
        let zenith = mix(night_zenith, mix(CLASSIC_ZENITH, dusk_zenith, warm), day);
        let horizon = mix(night_horizon, mix(CLASSIC_HORIZON, dusk_horizon, warm * 0.85), day);
        let ambient = mix([0.02, 0.026, 0.05], mix(CLASSIC_AMBIENT, [0.32, 0.3, 0.36], warm), day);
        LightParams {
            sun_dir: dir,
            sun_colour: colour,
            sun_disc: mix(CLASSIC_DISC, [1.0, 0.55, 0.25], warm),
            zenith,
            horizon,
            ambient_sky: ambient,
            ambient_ground: CLASSIC_BOUNCE,
            fog_m: self.fog_m as f32,
            // Eyes adapt: nights are brightened, though still dark.
            exposure: 1.0 + 0.8 * (1.0 - day),
            glow: 1.0,
            sun_elevation: e,
            ..LightParams::NEUTRAL
        }
    }
}

impl LightParams {
    /// Part of the way (`t`, 0 to 1) from this light to `to`, for a look
    /// that fades in. Switches (toon, ink) and colours only one side has
    /// change half way.
    pub fn mix(&self, to: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let f = |a: f32, b: f32| a + (b - a) * t;
        let c = |a: C3, b: C3| [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])];
        fn pick<T>(t: f32, a: T, b: T) -> T {
            if t < 0.5 { a } else { b }
        }
        let both = |a: Option<C3>, b: Option<C3>| match (a, b) {
            (Some(a), Some(b)) => Some(c(a, b)),
            (a, b) => pick(t, a, b),
        };
        let dir = c(self.sun_dir, to.sun_dir);
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt().max(1e-6);
        Self {
            sun_dir: [dir[0] / len, dir[1] / len, dir[2] / len],
            sun_colour: c(self.sun_colour, to.sun_colour),
            sun_disc: c(self.sun_disc, to.sun_disc),
            zenith: c(self.zenith, to.zenith),
            horizon: c(self.horizon, to.horizon),
            ambient_sky: c(self.ambient_sky, to.ambient_sky),
            ambient_ground: c(self.ambient_ground, to.ambient_ground),
            fog_m: f(self.fog_m, to.fog_m),
            exposure: f(self.exposure, to.exposure),
            glow: f(self.glow, to.glow),
            sun_elevation: f(self.sun_elevation, to.sun_elevation),
            fog_height: f(self.fog_height, to.fog_height),
            fog_base: f(self.fog_base, to.fog_base),
            fog_sun: f(self.fog_sun, to.fog_sun),
            bloom: f(self.bloom, to.bloom),
            saturation: f(self.saturation, to.saturation),
            contrast: f(self.contrast, to.contrast),
            warmth: f(self.warmth, to.warmth),
            vignette: f(self.vignette, to.vignette),
            water_waves: f(self.water_waves, to.water_waves),
            room_light: f(self.room_light, to.room_light),
            wind: f(self.wind, to.wind),
            wind_heading: f(self.wind_heading, to.wind_heading),
            toon: pick(t, self.toon, to.toon),
            toon_shadow: c(self.toon_shadow, to.toon_shadow),
            outline_colour: both(self.outline_colour, to.outline_colour),
            outline_width: f(self.outline_width, to.outline_width),
            toon_tones: pick(t, self.toon_tones, to.toon_tones),
            line_swell: f(self.line_swell, to.line_swell),
            rim_colour: both(self.rim_colour, to.rim_colour),
            ink: pick(t, self.ink, to.ink),
            ink_keep: both(self.ink_keep, to.ink_keep),
            contact_shadow: f(self.contact_shadow, to.contact_shadow),
        }
    }
}

/// Where a project keeps its named looks: `assets/looks/<name>.json`, each
/// the lighting settings it changes (any of [`Lighting`]'s fields).
pub const LOOKS_DIR: &str = "assets/looks";

/// Largest file of a look.
const MAX_LOOK_BYTES: u64 = 64 * 1024;

/// `base` with a look's settings over it.
pub fn with_look(base: &Lighting, look: &serde_json::Map<String, serde_json::Value>) -> ApiResult<Lighting> {
    let mut all = serde_json::to_value(base).map_err(|e| ApiError::internal(e.to_string()))?;
    if let serde_json::Value::Object(m) = &mut all {
        for (k, v) in look {
            m.insert(k.clone(), v.clone());
        }
    }
    let l: Lighting = serde_json::from_value(all).map_err(|e| ApiError::invalid("look", e.to_string()))?;
    l.params()?;
    Ok(l)
}

impl Session {
    fn look_path(&self, name: &str) -> ApiResult<std::path::PathBuf> {
        voxel_project::validate_name("look", name)?;
        Ok(self.project_root()?.join(LOOKS_DIR).join(format!("{name}.json")))
    }

    /// Save a named look (`None` removes it). Its settings are checked over
    /// the default lighting.
    pub fn look_save(&mut self, name: &str, look: Option<&serde_json::Map<String, serde_json::Value>>) -> ApiResult<()> {
        self.writable_project()?;
        let path = self.look_path(name)?;
        let Some(look) = look else {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    Err(ApiError::new(ErrorCode::NotFound, format!("there is no look '{name}'")))
                }
                r => r.map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))),
            };
        };
        if look.contains_key("time") {
            return Err(ApiError::invalid(
                "look.time",
                "a look keeps the time of day as it is; leave time out",
            ));
        }
        with_look(&Lighting::default(), look)?;
        let text = serde_json::to_string_pretty(look).map_err(|e| ApiError::internal(e.to_string()))?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", dir.display())))?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(&tmp, &path))
            .map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))
    }

    /// A named look's settings.
    pub fn look_get(&self, name: &str) -> ApiResult<serde_json::Map<String, serde_json::Value>> {
        let path = self.look_path(name)?;
        let meta = std::fs::metadata(&path)
            .map_err(|_| ApiError::new(ErrorCode::NotFound, format!("there is no look '{name}'")).with_hint("save one with look_save"))?;
        if meta.len() > MAX_LOOK_BYTES {
            return Err(ApiError::new(ErrorCode::Corrupt, format!("{}: too big", path.display())));
        }
        let text = std::fs::read_to_string(&path).map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))?;
        serde_json::from_str(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display())))
    }

    /// The project's looks, by name, sorted.
    pub fn look_list(&self) -> ApiResult<Vec<(String, serde_json::Map<String, serde_json::Value>)>> {
        let mut names: Vec<String> = std::fs::read_dir(self.project_root()?.join(LOOKS_DIR))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".json")?.to_string()))
            .filter(|n| voxel_project::validate_name("look", n).is_ok())
            .collect();
        names.sort();
        names.into_iter().map(|n| Ok((n.clone(), self.look_get(&n)?))).collect()
    }

    fn lighting_path(&self) -> ApiResult<std::path::PathBuf> {
        let w = self.world_name()?;
        Ok(self.project()?.world_dir(&w).join(LIGHTING_FILE))
    }

    /// The open world's light settings (defaults when it has none).
    pub fn lighting(&self) -> ApiResult<Lighting> {
        let path = self.lighting_path()?;
        match std::fs::read_to_string(&path) {
            Ok(t) => toml::from_str(&t).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Lighting::default()),
            Err(e) => Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display()))),
        }
    }

    /// Replace the open world's light settings.
    pub fn lighting_set(&mut self, l: &Lighting) -> ApiResult<LightParams> {
        let params = l.params()?;
        self.writable_project()?;
        let path = self.lighting_path()?;
        let text = toml::to_string(l).map_err(|e| ApiError::internal(e.to_string()))?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(&tmp, &path))
            .map_err(|e| ApiError::new(ErrorCode::Io, format!("{}: {e}", path.display())))?;
        let world = self.world_name()?;
        self.emit(Event::LightingChanged { world });
        Ok(params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_by_default() {
        let p = Lighting::default().params().unwrap();
        assert_eq!(p.sun_colour, CLASSIC_SUN);
        assert_eq!(p.ambient_ground, CLASSIC_BOUNCE);
        assert_eq!(p.exposure, 1.0);
        let text = toml::to_string(&Lighting::default()).unwrap();
        let back: Lighting = toml::from_str(&text).unwrap();
        assert_eq!(back, Lighting::default());
        assert_eq!(toml::from_str::<Lighting>("").unwrap(), Lighting::default());
    }

    #[test]
    fn toon_figures_stand_in_their_shadow() {
        assert_eq!(Lighting::default().params().unwrap().contact_shadow, 0.0);
        let toon = Lighting {
            figure_light: FigureLight::Toon,
            ..Default::default()
        };
        assert_eq!(toon.params().unwrap().contact_shadow, TOON_CONTACT as f32);
        let none = Lighting {
            contact_shadow: Some(0.0),
            ..toon.clone()
        };
        assert_eq!(none.params().unwrap().contact_shadow, 0.0);
        let bad = Lighting {
            contact_shadow: Some(2.0),
            ..toon
        };
        assert!(bad.params().is_err());
    }

    #[test]
    fn day_and_night() {
        let l = |t| Lighting {
            time: Some(t),
            ..Default::default()
        };
        let noon = l(12.0).params().unwrap();
        assert!((noon.sun_elevation - 60.0).abs() < 0.5, "{}", noon.sun_elevation);
        let dawn = l(6.5).params().unwrap();
        assert!(dawn.sun_elevation > 0.0 && dawn.sun_elevation < 15.0);
        // Warm light at dawn: more red than blue.
        assert!(dawn.sun_colour[0] > dawn.sun_colour[2] * 2.0);
        let night = l(0.0).params().unwrap();
        // Moonlight from above, dim and blue.
        assert!(night.sun_dir[1] > 0.5);
        assert!(night.sun_colour[2] > night.sun_colour[0]);
        assert!(night.sun_colour[2] < 1.0);
        assert!(night.zenith[2] < 0.05);
        // Sun from +x in the morning, -x in the evening (heading 0).
        assert!(l(8.0).sun_at(8.0)[0] > 0.3);
        assert!(l(16.0).sun_at(16.0)[0] < -0.3);
    }

    #[test]
    fn bad_values_name_the_field() {
        let e = Lighting {
            time: Some(25.0),
            ..Default::default()
        }
        .params()
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("time"));
        let e = Lighting {
            sky_colour: Some("blue".into()),
            ..Default::default()
        }
        .params()
        .unwrap_err();
        assert_eq!(e.field.as_deref(), Some("sky_colour"));
    }
}
