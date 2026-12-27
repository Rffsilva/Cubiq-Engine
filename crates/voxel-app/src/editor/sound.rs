//! Sound while playing: what the server asks for (digs, pieces breaking,
//! script sounds), footsteps of every figure on the material under its
//! feet, your own steps, jumps and landings. Walls between you and a
//! sound muffle it; caves and halls echo. Output is on macOS only.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use glam::DVec3;
use voxel_api::query::Sampler;
use voxel_audio::{Play as Sound, Surface, acoustics};

use super::play::Play;

/// Metres walked per footstep at walking and running speed.
const STRIDE_WALK: f64 = 0.8;
const STRIDE_RUN: f64 = 1.3;
/// Slower time than this (slow motion near standing still) is silent.
const SILENT_PACE: f32 = 0.05;

/// Whose turn it is, and the recordings.
type Takes = (usize, Recordings);

/// A sound's recordings, as read from its files.
type Recordings = Vec<Arc<[f32]>>;

/// Sound files at least this big (long music, ambience) are read and
/// decoded on a thread of their own, so the picture never stops for them.
const READ_ASIDE: u64 = 256 * 1024;

pub struct GameSound {
    out: Option<voxel_audio::Output>,
    tried: bool,
    bank: HashMap<(String, Surface, u32), Arc<[f32]>>,
    /// The project's takes of a sound on a surface, and whose turn it is.
    project: HashMap<(String, Surface), Takes>,
    /// Big sounds being read on their own thread.
    reading: HashMap<(String, Surface), Receiver<Recordings>>,
    variant: u32,
    probe_at: f64,
    occlusion_at: f64,
    walked: f64,
    was_on_ground: bool,
    last_vy: f64,
    pub volume: f32,
    pub muted: bool,
    /// Never open the speakers (`cubiq play --mute`): the game is mixed
    /// silently, so a recording still has its sound.
    pub speakers_off: bool,
    /// Keep what is heard, for `--record`.
    pub recording: bool,
    /// Sounds started (for the stats line).
    pub played: u64,
    /// Looping sounds playing, by slot (`game.loop`): what plays and its
    /// voice in the mixer.
    loops: HashMap<String, (voxel_net::loops::LoopView, voxel_audio::VoiceId)>,
}

impl Default for GameSound {
    fn default() -> Self {
        Self {
            out: None,
            tried: false,
            bank: HashMap::new(),
            project: HashMap::new(),
            reading: HashMap::new(),
            variant: 0,
            probe_at: 0.0,
            occlusion_at: 0.0,
            walked: 0.0,
            was_on_ground: true,
            last_vy: 0.0,
            volume: 0.8,
            muted: false,
            speakers_off: false,
            recording: false,
            played: 0,
            loops: HashMap::new(),
        }
    }
}

fn solid_at(sampler: &mut Sampler, p: DVec3) -> u16 {
    let vs = sampler.voxel_size();
    sampler.voxel((p / vs).floor().as_ivec3())
}

impl GameSound {
    /// `speakers_off`: never open the speakers; `recording`: keep what is
    /// heard (see [`GameSound::take_recording`]).
    pub fn for_test(speakers_off: bool, recording: bool) -> Self {
        Self {
            speakers_off,
            recording,
            ..Default::default()
        }
    }

    /// Another game: its sounds may have the same names.
    pub fn forget_game(&mut self) {
        self.project.clear();
    }

    /// Open the speakers the first time; a line for the log if that fails.
    pub fn start(&mut self) -> Option<String> {
        if self.tried {
            return None;
        }
        self.tried = true;
        let (out, line) = if self.speakers_off {
            (
                Some(voxel_audio::Output::offline()),
                "sound muted (mixed without speakers)".to_string(),
            )
        } else {
            match voxel_audio::Output::start() {
                Ok(o) => (Some(o), "sound on".into()),
                // A recording still needs its sound.
                Err(e) if self.recording => (
                    Some(voxel_audio::Output::offline()),
                    format!("no speakers ({e}); sound is recorded only"),
                ),
                Err(e) => (None, format!("no sound: {e}")),
            }
        };
        if self.recording
            && let Some(o) = &out
        {
            o.record();
        }
        self.out = out;
        Some(line)
    }

    /// The sound heard since the recording started (stereo, interleaved)
    /// and its rate.
    pub fn take_recording(&self) -> Option<(Vec<f32>, u32)> {
        self.out.as_ref().map(|o| (o.stop_recording(), o.rate))
    }

    /// The sound heard since the last call, the recording going on, and
    /// its rate.
    pub fn drain_recording(&self) -> Option<(Vec<f32>, u32)> {
        self.out.as_ref().map(|o| (o.drain_recording(), o.rate))
    }

    /// What to play and how fast: the project's own recording, or else the
    /// built-in sound (a recording, or made from numbers).
    fn samples(&mut self, game: &Play, name: &str, surface: Surface) -> Option<(Arc<[f32]>, f32)> {
        let key = (name.to_string(), surface);
        if !self.project.contains_key(&key) {
            if let Some(rx) = self.reading.get(&key) {
                // Still being read: silent until it is (a loop starts then).
                let takes = rx.try_recv().ok()?;
                self.reading.remove(&key);
                self.project.insert(key.clone(), (0, takes));
            } else {
                let dir = game.client.core.session.sounds_folder().ok();
                let big = dir
                    .as_deref()
                    .is_some_and(|d| voxel_api::session::sounds::sound_size(d, name, surface.name()) >= READ_ASIDE);
                if let (true, Some(dir)) = (big, dir) {
                    let (tx, rx) = channel();
                    let (n, s) = (name.to_string(), surface.name().to_string());
                    std::thread::spawn(move || {
                        let _ = tx.send(voxel_api::session::sounds::takes_in(&dir, &n, &s));
                    });
                    self.reading.insert(key, rx);
                    return None;
                }
                let takes = game.client.core.session.sound_takes(name, surface.name());
                self.project.insert(key.clone(), (0, takes));
            }
        }
        let (turn, takes) = self.project.get_mut(&key)?;
        self.variant = self.variant.wrapping_add(1);
        if !takes.is_empty() {
            let s = takes[*turn % takes.len()].clone();
            *turn += 1;
            // The same recording never sounds quite the same twice.
            let pitch = [1.0, 0.96, 1.04, 0.98, 1.02][self.variant as usize % 5];
            return Some((s, pitch));
        }
        let key = (name.to_string(), surface, self.variant % 5);
        if let Some(s) = self.bank.get(&key) {
            return Some((s.clone(), 1.0));
        }
        let s = voxel_audio::builtin(name, surface, key.2)?;
        self.bank.insert(key, s.clone());
        Some((s, 1.0))
    }

    /// One frame: start the sounds that happened, move the ears.
    ///
    /// Sounds where time runs slower than [`SILENT_PACE`] are not started.
    pub fn update(&mut self, dt: f64, now: f64, game: &mut Play, sampler: &mut Sampler, ear: DVec3, forward: DVec3) {
        let cues = std::mem::take(&mut game.client.core.sounds);
        let steps = std::mem::take(&mut game.clip_events);
        let Some(out) = &self.out else {
            return;
        };
        let mixer = out.mixer.clone();
        let mut plays: Vec<Sound> = Vec::new();
        let surface_under = |sampler: &mut Sampler, game: &Play, feet: DVec3| -> Option<Surface> {
            let m = solid_at(sampler, feet - DVec3::Y * 0.1);
            (m != 0).then(|| Surface::of_material(&game.client.core.session.materials().label(m)))
        };
        // Slow motion (`game.time_scale`) plays sounds lower and slower;
        // where time stands still, they are not heard.
        let game_now = game.now();
        let slow = |game: &Play, by: Option<u32>, at: DVec3| game.client.core.time_scale_for(game_now, by, at) as f32;
        // How loud this player hears each group (`game.set_volume`); master
        // goes on the whole mix below.
        let levels = game.client.core.first_person.volume.clone();
        let level = |group: Option<&str>| levels.group(group.unwrap_or(voxel_net::proto::Volumes::EFFECTS));
        let steps_level = level(None) * levels.group(voxel_net::proto::Volumes::STEPS);
        for c in cues {
            let surface = c.material.as_deref().map(Surface::of_material).unwrap_or_default();
            let k = c.pos.map_or(1.0, |p| slow(game, c.by, DVec3::from_array(p)));
            if k < SILENT_PACE {
                continue;
            }
            if let Some((samples, pitch)) = self.samples(game, &c.name, surface) {
                plays.push(Sound {
                    samples,
                    pos: c.pos.map(DVec3::from_array),
                    volume: c.volume * level(c.group.as_deref()),
                    // Interface sounds and tunes stay in tune.
                    pitch: if c.pos.is_some() { pitch * k } else { 1.0 },
                });
            }
        }
        for (feet, ev, by) in steps {
            if ev != "step" {
                continue;
            }
            let k = slow(game, Some(by), feet);
            if k < SILENT_PACE {
                continue;
            }
            if let Some(surface) = surface_under(sampler, game, feet)
                && let Some((s, pitch)) = self.samples(game, "step", surface)
            {
                plays.push(Sound {
                    pitch: pitch * k,
                    ..voxel_audio::at(s, feet, 0.6 * steps_level)
                });
            }
        }
        // Your own character.
        let c = game.client.core.predicted;
        let feet = DVec3::from_array(c.pos);
        let v = DVec3::from_array(c.vel);
        let speed = DVec3::new(v.x, 0.0, v.z).length();
        let mut own = Vec::new();
        if c.on_ground {
            self.walked += speed * dt;
            let stride = if speed > 5.5 { STRIDE_RUN } else { STRIDE_WALK };
            if speed < 0.3 {
                self.walked = stride * 0.6;
            } else if self.walked >= stride {
                self.walked = 0.0;
                own.push(("step", 0.5));
            }
            if !self.was_on_ground && self.last_vy < -4.0 {
                own.push(("land", ((-self.last_vy as f32 - 3.0) / 10.0).clamp(0.3, 1.0)));
            }
        } else if self.was_on_ground && v.y > 2.0 {
            own.push(("jump", 0.6));
        }
        self.was_on_ground = c.on_ground;
        self.last_vy = v.y;
        let own_k = slow(game, Some(game.client.core.entity), feet);
        for (name, vol) in own {
            if own_k < SILENT_PACE {
                break;
            }
            let surface = surface_under(sampler, game, feet).unwrap_or_default();
            if let Some((s, pitch)) = self.samples(game, name, surface) {
                plays.push(Sound {
                    pitch: pitch * own_k,
                    ..voxel_audio::at(s, feet + DVec3::Y * 0.05, vol * steps_level)
                });
            }
        }
        let env = (now >= self.probe_at).then(|| {
            self.probe_at = now + 0.25;
            acoustics::probe(&mut |p| solid_at(sampler, p) != 0, ear)
        });
        {
            let Ok(mut m) = mixer.lock() else { return };
            m.volume = if self.muted { 0.0 } else { self.volume * levels.master };
        }
        // Without speakers the mix moves on with the frames.
        if let Some(o) = &mut self.out {
            o.pump(dt);
        }
        let Ok(mut m) = mixer.lock() else { return };
        m.listener = voxel_audio::Listener::looking(ear, forward);
        if let Some(env) = env {
            m.set_env(env);
        }
        for p in plays {
            if m.play(p).is_some() {
                self.played += 1;
            }
        }
        // Looping sounds: start, crossfade, fade, follow and stop them as
        // the game's slots say.
        let want = game.client.core.loops.clone();
        let on_entities = want.iter().any(|l| l.entity.is_some());
        let views = if on_entities {
            game.client.core.view(game.now())
        } else {
            Vec::new()
        };
        let place = |l: &voxel_net::loops::LoopView| -> Option<DVec3> {
            match (l.pos, l.entity) {
                (Some(p), _) => Some(DVec3::from_array(p)),
                (None, Some(e)) => Some(
                    views
                        .iter()
                        .find(|v| v.id == e)
                        // Not near enough to know where it is: out of hearing.
                        .map_or(ear + DVec3::Y * 10_000.0, |v| DVec3::from_array(v.pos) + DVec3::Y),
                ),
                (None, None) => None,
            }
        };
        let gone: Vec<String> = self
            .loops
            .keys()
            .filter(|slot| !want.iter().any(|l| &l.slot == *slot && !l.name.is_empty()))
            .cloned()
            .collect();
        for slot in gone {
            if let Some((old, id)) = self.loops.remove(&slot) {
                let fade = want.iter().find(|l| l.slot == slot).map_or(old.fade, |l| l.fade);
                m.stop(id, fade);
            }
        }
        for l in want.iter().filter(|l| !l.name.is_empty()) {
            // At this player's level for its group: a change of level fades
            // like a change of the slot's volume.
            let l = &voxel_net::loops::LoopView {
                volume: l.volume * level(l.group.as_deref()),
                ..l.clone()
            };
            let pos = place(l);
            // A loop at a place or on an entity goes with slow motion.
            let k = pos.map_or(1.0, |p| slow(game, l.entity, p));
            match self.loops.get_mut(&l.slot) {
                Some((old, id)) if old.name == l.name && m.is_playing(*id) => {
                    if old.volume != l.volume {
                        m.fade_to(*id, l.volume, l.fade);
                    }
                    m.set_pos(*id, pos);
                    m.set_pitch(*id, (k * l.pitch).max(SILENT_PACE));
                    *old = l.clone();
                }
                _ => {
                    // Another sound in the slot: crossfade.
                    if let Some((_, id)) = self.loops.remove(&l.slot) {
                        m.stop(id, l.fade);
                    }
                    let Some((samples, _)) = self.samples(game, &l.name, Surface::default()) else {
                        continue;
                    };
                    let play = Sound {
                        samples,
                        pos,
                        volume: 1.0,
                        pitch: (k * l.pitch).max(SILENT_PACE),
                    };
                    if let Some(id) = m.play_loop(play, l.fade) {
                        m.fade_to(id, l.volume, l.fade);
                        self.loops.insert(l.slot.clone(), (l.clone(), id));
                        self.played += 1;
                    }
                }
            }
        }
        if now >= self.occlusion_at {
            self.occlusion_at = now + 0.1;
            for (id, pos) in m.positions() {
                let occ = acoustics::occlusion(&mut |p| solid_at(sampler, p) != 0, ear, pos);
                m.set_occlusion(id, occ);
            }
        }
    }

    /// Plain words about the sound, for the stats line.
    pub fn describe(&self) -> String {
        match &self.out {
            None => "sound off (no output on this machine)".into(),
            Some(o) => match o.mixer.lock() {
                Ok(m) => format!("sound: {} playing, {}", m.playing(), m.env().describe()),
                Err(_) => "sound".into(),
            },
        }
    }
}
