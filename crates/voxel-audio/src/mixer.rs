//! The 3D mixer: plays sounds at places in the world for a listener.
//! Sounds get quieter with distance, come from the left or right, are
//! muffled when voxels stand between them and the listener (occlusion),
//! and echo in caves and halls (a reverb set from the voxels around the
//! listener, see [`crate::acoustics`]).

use std::sync::Arc;

use glam::DVec3;

use crate::RATE;
use crate::acoustics::Env;

/// Distance at which a sound plays at its own volume, metres.
pub const REF_DISTANCE: f64 = 2.0;
/// Sounds further than this are not heard, metres.
pub const MAX_DISTANCE: f64 = 80.0;
/// Most sounds playing at once; the quietest stop first.
pub const MAX_VOICES: usize = 48;

/// Where the ears are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub pos: DVec3,
    /// Unit vector to the listener's right (horizontal).
    pub right: DVec3,
}

impl Default for Listener {
    fn default() -> Self {
        Self {
            pos: DVec3::ZERO,
            right: DVec3::Z,
        }
    }
}

impl Listener {
    /// A listener at `pos` looking along `forward` (y up).
    pub fn looking(pos: DVec3, forward: DVec3) -> Self {
        let f = DVec3::new(forward.x, 0.0, forward.z).normalize_or(DVec3::X);
        Self {
            pos,
            right: f.cross(DVec3::Y).normalize_or(DVec3::Z),
        }
    }
}

/// A sound to play.
#[derive(Clone, Debug)]
pub struct Play {
    /// Mono samples at [`RATE`].
    pub samples: Arc<[f32]>,
    /// None: inside the listener's head (interface sounds, music).
    pub pos: Option<DVec3>,
    pub volume: f32,
    /// 1 = as made; 2 = an octave up and twice as fast.
    pub pitch: f32,
}

pub type VoiceId = u64;

struct Voice {
    id: VoiceId,
    play: Play,
    at: f64,
    /// The pitch now: it slides to a new one, so an engine that speeds up
    /// has no steps in it.
    pitch: f64,
    /// 0 clear .. 1 fully blocked.
    occlusion: f32,
    lp: [f32; 2],
    /// Gains last used (smoothed between blocks to avoid clicks).
    gain: [f32; 2],
    /// Starts again at its end until stopped ([`Mixer::play_loop`]).
    looped: bool,
    /// A fade on top of the volume: now, where it goes, and how much it
    /// moves per output sample.
    fade: f32,
    fade_to: f32,
    fade_step: f32,
    /// Stops once faded out ([`Mixer::stop`]).
    stopping: bool,
}

impl Voice {
    fn new(id: VoiceId, play: Play) -> Self {
        Self {
            id,
            pitch: play.pitch as f64,
            play,
            at: 0.0,
            occlusion: 0.0,
            lp: [0.0; 2],
            gain: [-1.0; 2],
            looped: false,
            fade: 1.0,
            fade_to: 1.0,
            fade_step: 0.0,
            stopping: false,
        }
    }

    fn finished(&self) -> bool {
        (self.stopping && self.fade <= 0.0) || (!self.looped && (self.at as usize) + 1 >= self.play.samples.len())
    }
}

/// Freeverb-style echo: four combs and two all-passes per side.
struct Reverb {
    combs: Vec<(Vec<f32>, usize, f32)>,
    alls: Vec<(Vec<f32>, usize)>,
    feedback: f32,
    damp: f32,
}

impl Reverb {
    fn new(rate: u32) -> Self {
        let k = rate as f32 / 44100.0;
        let sizes = [1116, 1188, 1277, 1356, 1139, 1211, 1300, 1379];
        let alls = [556, 441, 579, 464];
        Self {
            combs: sizes.iter().map(|s| (vec![0.0; ((*s as f32) * k) as usize + 1], 0, 0.0)).collect(),
            alls: alls.iter().map(|s| (vec![0.0; ((*s as f32) * k) as usize + 1], 0)).collect(),
            feedback: 0.7,
            damp: 0.3,
        }
    }

    fn run(&mut self, x: f32) -> [f32; 2] {
        let mut out = [0.0f32; 2];
        for (i, (buf, pos, store)) in self.combs.iter_mut().enumerate() {
            let y = buf[*pos];
            *store = y * (1.0 - self.damp) + *store * self.damp;
            buf[*pos] = x + *store * self.feedback;
            *pos = (*pos + 1) % buf.len();
            out[i / 4] += y;
        }
        for (side, o) in out.iter_mut().enumerate() {
            for (buf, pos) in &mut self.alls[side * 2..side * 2 + 2] {
                let b = buf[*pos];
                buf[*pos] = *o + b * 0.5;
                *pos = (*pos + 1) % buf.len();
                *o = b - *o;
            }
            *o *= 0.25;
        }
        out
    }
}

/// Mixes playing sounds into stereo.
pub struct Mixer {
    rate: u32,
    voices: Vec<Voice>,
    next: VoiceId,
    pub listener: Listener,
    env: Env,
    reverb: Reverb,
    /// Master volume 0..1.
    pub volume: f32,
}

impl Mixer {
    /// A mixer writing `rate` samples per second.
    pub fn new(rate: u32) -> Self {
        Self {
            rate,
            voices: Vec::new(),
            next: 1,
            listener: Listener::default(),
            env: Env::default(),
            reverb: Reverb::new(rate),
            volume: 0.8,
        }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn playing(&self) -> usize {
        self.voices.len()
    }

    /// The room around the listener (sets the echo).
    pub fn set_env(&mut self, env: Env) {
        self.env = env;
        self.reverb.feedback = env.feedback();
        self.reverb.damp = 0.2 + 0.3 * (1.0 - env.enclosed);
    }

    pub fn env(&self) -> Env {
        self.env
    }

    /// Start a sound. Too far away to hear: not started (returns None).
    pub fn play(&mut self, play: Play) -> Option<VoiceId> {
        if let Some(p) = play.pos
            && p.distance(self.listener.pos) > MAX_DISTANCE
        {
            return None;
        }
        if play.samples.is_empty() || play.volume <= 0.0 {
            return None;
        }
        self.make_room();
        let id = self.next;
        self.next += 1;
        self.voices.push(Voice::new(id, play));
        Some(id)
    }

    /// Drop the quietest sound when all voices are in use; loops last.
    fn make_room(&mut self) {
        if self.voices.len() < MAX_VOICES {
            return;
        }
        let l = self.listener;
        if let Some((i, _)) = self
            .voices
            .iter()
            .enumerate()
            .map(|(i, v)| (i, (v.looped, loudness(&l, &v.play) * v.fade)))
            .min_by(|a, b| a.1.0.cmp(&b.1.0).then(a.1.1.total_cmp(&b.1.1)))
        {
            self.voices.swap_remove(i);
        }
    }

    /// Start a sound that plays over and over (rain, birds, music),
    /// fading in over `fade` seconds. It keeps playing wherever the
    /// listener goes (out of hearing it is silent) until [`Self::stop`].
    pub fn play_loop(&mut self, play: Play, fade: f32) -> Option<VoiceId> {
        if play.samples.len() < 2 {
            return None;
        }
        self.make_room();
        let id = self.next;
        self.next += 1;
        let mut v = Voice::new(id, play);
        v.looped = true;
        v.fade = 0.0;
        v.fade_step = self.fade_step(1.0, fade);
        self.voices.push(v);
        Some(id)
    }

    fn fade_step(&self, change: f32, seconds: f32) -> f32 {
        if seconds <= 0.0 {
            f32::INFINITY
        } else {
            change.abs() / (seconds * self.rate as f32)
        }
    }

    /// Fade a sound to `volume` times its own over `seconds`.
    pub fn fade_to(&mut self, id: VoiceId, volume: f32, seconds: f32) {
        let Some(i) = self.voices.iter().position(|v| v.id == id) else {
            return;
        };
        let target = volume.max(0.0);
        let step = self.fade_step(target - self.voices[i].fade, seconds);
        let v = &mut self.voices[i];
        v.fade_to = target;
        v.fade_step = step;
    }

    /// Fade a sound out over `seconds`, then stop it.
    pub fn stop(&mut self, id: VoiceId, seconds: f32) {
        self.fade_to(id, 0.0, seconds);
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
            v.stopping = true;
        }
    }

    /// Move a playing sound (one on a moving thing).
    pub fn set_pos(&mut self, id: VoiceId, pos: Option<DVec3>) {
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
            v.play.pos = pos;
        }
    }

    /// Change a playing sound's pitch and pace (slow motion).
    pub fn set_pitch(&mut self, id: VoiceId, pitch: f32) {
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
            v.play.pitch = pitch.max(0.01);
        }
    }

    /// Change a playing sound's own volume.
    pub fn set_volume(&mut self, id: VoiceId, volume: f32) {
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
            v.play.volume = volume.max(0.0);
        }
    }

    /// Whether the sound is still playing.
    pub fn is_playing(&self, id: VoiceId) -> bool {
        self.voices.iter().any(|v| v.id == id)
    }

    /// Positions of the sounds playing, for working out occlusion.
    pub fn positions(&self) -> Vec<(VoiceId, DVec3)> {
        self.voices.iter().filter_map(|v| Some((v.id, v.play.pos?))).collect()
    }

    pub fn set_occlusion(&mut self, id: VoiceId, occlusion: f32) {
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
            v.occlusion = occlusion.clamp(0.0, 1.0);
        }
    }

    /// Fill `out` (stereo, interleaved) and advance.
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let frames = out.len() / 2;
        let step_base = RATE as f64 / self.rate as f64;
        let l = self.listener;
        let mut send = vec![0.0f32; frames];
        for v in &mut self.voices {
            let (target, wet_k) = gains(&l, &v.play, v.occlusion);
            if v.gain[0] < 0.0 {
                v.gain = target;
            }
            // Muffling: a low-pass from 18 kHz (clear) down to 600 Hz,
            // also a little with distance (air).
            let dist = v.play.pos.map_or(0.0, |p| p.distance(l.pos)) as f32;
            let cut = 18000.0 * (1.0 - v.occlusion).powi(2) + 600.0;
            let cut = cut / (1.0 + dist / 60.0);
            let a = 1.0 - (-2.0 * std::f32::consts::PI * cut / self.rate as f32).exp();
            let slide = 1.0 - (-1.0 / (0.05 * self.rate as f64)).exp();
            let s = &v.play.samples;
            for f in 0..frames {
                let mut i = v.at as usize;
                if i + 1 >= s.len() {
                    if !v.looped {
                        v.at = s.len() as f64;
                        break;
                    }
                    // Round again, keeping the fraction (no click).
                    v.at -= (s.len() - 1) as f64;
                    i = v.at as usize;
                }
                if v.fade != v.fade_to {
                    v.fade = if v.fade < v.fade_to {
                        (v.fade + v.fade_step).min(v.fade_to)
                    } else {
                        (v.fade - v.fade_step).max(v.fade_to)
                    };
                }
                let fr = (v.at - i as f64) as f32;
                let x = (s[i] + (s[i + 1] - s[i]) * fr) * v.fade;
                let k = f as f32 / frames as f32;
                for c in 0..2 {
                    v.lp[c] += a * (x - v.lp[c]);
                    let g = v.gain[c] + (target[c] - v.gain[c]) * k;
                    out[f * 2 + c] += v.lp[c] * g;
                }
                send[f] += v.lp[0] * (target[0] + target[1]) * 0.5 * wet_k;
                v.pitch += (v.play.pitch as f64 - v.pitch) * slide;
                v.at += step_base * v.pitch;
            }
            v.gain = target;
        }
        self.voices.retain(|v| !v.finished());
        let wet = self.env.wet();
        for (f, x) in send.iter().enumerate() {
            let r = self.reverb.run(*x);
            for c in 0..2 {
                let o = &mut out[f * 2 + c];
                *o = soft_clip((*o + r[c] * wet) * self.volume);
            }
        }
    }
}

fn soft_clip(x: f32) -> f32 {
    if x.abs() < 0.8 {
        x
    } else {
        x.signum() * (0.8 + 0.2 * ((x.abs() - 0.8) / 0.2).tanh())
    }
}

fn loudness(l: &Listener, p: &Play) -> f32 {
    p.volume
        * p.pos
            .map_or(1.0, |pos| (REF_DISTANCE / pos.distance(l.pos).max(REF_DISTANCE)) as f32)
}

/// Left and right gains and the echo send for a sound.
fn gains(l: &Listener, p: &Play, occlusion: f32) -> ([f32; 2], f32) {
    let Some(pos) = p.pos else {
        let g = p.volume * std::f32::consts::FRAC_1_SQRT_2;
        return ([g, g], 0.3);
    };
    let d = pos - l.pos;
    let dist = d.length();
    let att = (REF_DISTANCE / dist.max(REF_DISTANCE)) as f32;
    // Fade to nothing at the edge of hearing.
    let edge = (1.0 - ((dist - MAX_DISTANCE * 0.75) / (MAX_DISTANCE * 0.25)).clamp(0.0, 1.0)) as f32;
    let side = if dist > 1e-6 { (d.dot(l.right) / dist) as f32 } else { 0.0 };
    // Equal-power pan, never fully one-sided.
    let pan = (side * 0.8 + 1.0) * 0.5;
    let blocked = 1.0 - 0.75 * occlusion;
    let g = p.volume * att * edge * blocked;
    let th = pan * std::f32::consts::FRAC_PI_2;
    ([g * th.cos(), g * th.sin()], 1.0 + occlusion)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone() -> Arc<[f32]> {
        (0..RATE as usize / 2).map(|i| (i as f32 * 0.05).sin() * 0.5).collect()
    }

    fn energy(out: &[f32], c: usize) -> f32 {
        out.chunks(2).map(|f| f[c] * f[c]).sum()
    }

    #[test]
    fn a_loops_pitch_slides_to_a_new_one() {
        let mut m = Mixer::new(RATE);
        let play = Play {
            samples: tone(),
            pos: None,
            volume: 1.0,
            pitch: 1.0,
        };
        let id = m.play_loop(play, 0.0).unwrap();
        let mut out = vec![0.0; 64];
        m.render(&mut out);
        m.set_pitch(id, 2.0);
        m.render(&mut out);
        assert!((1.0..1.1).contains(&m.voices[0].pitch), "{}", m.voices[0].pitch);
        let mut out = vec![0.0; RATE as usize];
        m.render(&mut out);
        assert!((m.voices[0].pitch - 2.0).abs() < 1e-3);
    }

    #[test]
    fn loops_go_round_fade_in_and_stop_after_fading_out() {
        let mut m = Mixer::new(RATE);
        let id = m
            .play_loop(
                Play {
                    samples: tone(),
                    pos: None,
                    volume: 1.0,
                    pitch: 1.0,
                },
                0.5,
            )
            .unwrap();
        // 0.1 s blocks: the first is still fading in.
        let block = |m: &mut Mixer| {
            let mut out = vec![0.0; RATE as usize / 10 * 2];
            m.render(&mut out);
            energy(&out, 0)
        };
        let first = block(&mut m);
        for _ in 0..4 {
            block(&mut m);
        }
        let full = block(&mut m);
        assert!(first < full * 0.5, "{first} {full}");
        // The tone is 0.5 s long: two seconds later it still plays.
        for _ in 0..20 {
            block(&mut m);
        }
        assert!(m.is_playing(id));
        assert!((block(&mut m) - full).abs() < full * 0.2);
        // Half volume, then stop: gone after the fade.
        m.fade_to(id, 0.5, 0.0);
        let half = block(&mut m);
        assert!((half - full * 0.25).abs() < full * 0.05, "{half} {full}");
        m.stop(id, 0.2);
        block(&mut m);
        block(&mut m);
        block(&mut m);
        assert!(!m.is_playing(id));
        assert_eq!(m.playing(), 0);
    }

    #[test]
    fn distance_pan_and_occlusion() {
        let play = |pos: DVec3, occ: f32| {
            let mut m = Mixer::new(RATE);
            m.listener = Listener::looking(DVec3::ZERO, DVec3::X);
            let id = m.play(Play {
                samples: tone(),
                pos: Some(pos),
                volume: 1.0,
                pitch: 1.0,
            });
            if let Some(id) = id {
                m.set_occlusion(id, occ);
            }
            let mut out = vec![0.0; 4800 * 2];
            m.render(&mut out);
            (energy(&out, 0), energy(&out, 1))
        };
        let near = play(DVec3::new(3.0, 0.0, 0.0), 0.0);
        let far = play(DVec3::new(30.0, 0.0, 0.0), 0.0);
        assert!(near.0 > far.0 * 20.0, "{near:?} {far:?}");
        // Looking along +x, +z is to the right.
        let right = play(DVec3::new(0.0, 0.0, 3.0), 0.0);
        assert!(right.1 > right.0 * 4.0, "{right:?}");
        let behind_wall = play(DVec3::new(3.0, 0.0, 0.0), 1.0);
        assert!(behind_wall.0 < near.0 * 0.3, "{behind_wall:?} {near:?}");
        assert_eq!(play(DVec3::new(500.0, 0.0, 0.0), 0.0), (0.0, 0.0));
    }

    #[test]
    fn caves_echo() {
        let tail = |env: Env| {
            let mut m = Mixer::new(RATE);
            m.set_env(env);
            let click: Arc<[f32]> = (0..2400).map(|i| if i < 100 { 0.9 } else { 0.0 }).collect();
            m.play(Play {
                samples: click,
                pos: Some(DVec3::new(2.0, 0.0, 0.0)),
                volume: 1.0,
                pitch: 1.0,
            });
            let mut out = vec![0.0; RATE as usize];
            m.render(&mut out);
            // Energy after the click has ended.
            out[9600..].iter().map(|x| x * x).sum::<f32>()
        };
        let open = tail(Env::default());
        let cave = tail(Env {
            enclosed: 1.0,
            size_m: 12.0,
        });
        assert!(cave > open * 5.0, "{cave} {open}");
    }
}
