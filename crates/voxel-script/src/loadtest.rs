//! How many players does a game hold? Fake players join the real server
//! (scripts and all), walk about, press buttons and dig as fast as asked,
//! and the server's work per tick and the bytes each player is sent are
//! measured. Nothing is drawn and no sockets are used, so the result is
//! about this game on this machine, not about a network.

use std::path::Path;
use std::time::Instant;

use schemars::JsonSchema;
use serde::Serialize;
use voxel_net::compact::{self, Encoder};
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::proto::{Action, ClientMsg};
use voxel_net::{MAX_PLAYERS_CEILING, VERSION};
use voxel_sim::{ActionKind, Input, TICK_HZ};

use crate::{Script, ScriptRules};

/// Milliseconds the server has for one tick.
pub const TICK_MS: f64 = 1000.0 / TICK_HZ as f64;
/// Part of a tick the slowest 5% of ticks may take before the game counts
/// as too busy: the rest is for sending, and for slower machines.
pub const COMFORTABLE: f64 = 0.6;
/// Seconds played before measuring (joining is not what is measured).
const WARM_UP_S: u64 = 2;

/// What the fake players do.
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    /// Game seconds measured.
    pub seconds: f64,
    /// Times a second each player digs.
    pub digs_per_s: f64,
    /// Times a second each player presses the attack button.
    pub presses_per_s: f64,
}

/// One number of players, measured.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Load {
    pub players: usize,
    /// Entities in the game at the end, players included.
    pub entities: usize,
    /// The server's work per tick, milliseconds: average, the slowest 5%
    /// start here, and the slowest.
    pub tick_avg_ms: f64,
    pub tick_p95_ms: f64,
    pub tick_max_ms: f64,
    /// Writing the messages, milliseconds per tick for all players
    /// together (a real server does it beside the tick, on other cores).
    pub encode_ms: f64,
    /// Sent to each player, kB (1000 bytes) a second.
    pub down_kb_per_s_per_player: f64,
    /// Sent by each player, kB a second.
    pub up_kb_per_s_per_player: f64,
    /// What the server sends to everyone, megabits a second: the upload
    /// its connection needs.
    pub upload_mbit_per_s: f64,
    /// Keeps up on this machine: 95% of ticks take at most 20 of the
    /// 33.3 ms.
    pub keeps_up: bool,
    /// Script and server errors (the first few).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

struct Walk(u64);

impl Walk {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Does something `per_s` times a second happen on `tick`? `phase` (0 to
/// 1) spreads the players out.
fn due(tick: u64, per_s: f64, phase: f64) -> bool {
    let at = |t: u64| (t as f64 / TICK_HZ as f64 * per_s + phase).floor();
    at(tick + 1) > at(tick)
}

/// Play `world` with `players` fake players in `dir` (emptied first and
/// removed after). `stopped` is asked now and then whether to give up.
#[allow(clippy::too_many_arguments)]
pub fn measure(
    dir: &Path,
    project_root: &Path,
    world: &str,
    files: Vec<(String, Vec<u8>)>,
    scripts: Vec<Script>,
    players: usize,
    plan: Plan,
    stopped: &dyn Fn() -> bool,
) -> Result<Load, String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let r = play(dir, project_root, world, files, scripts, players, plan, stopped);
    let _ = std::fs::remove_dir_all(dir);
    r
}

#[allow(clippy::too_many_arguments)]
fn play(
    dir: &Path,
    project_root: &Path,
    world: &str,
    files: Vec<(String, Vec<u8>)>,
    scripts: Vec<Script>,
    players: usize,
    plan: Plan,
    stopped: &dyn Fn() -> bool,
) -> Result<Load, String> {
    let mut core = ServerCore::new(&dir.join("server"), world, files, "load test")?;
    core.rules = Some(Box::new(ScriptRules::new(scripts)?.with_project_root(project_root)));
    let mut errors = Vec::new();
    let mut note = |core: &mut ServerCore| {
        for l in core.log.drain(..) {
            if let LogLine::Error(e) = l
                && errors.len() < 5
                && !errors.contains(&e)
            {
                errors.push(e);
            }
        }
    };
    // A client's connection as the server has it: its encoder.
    let mut lines: Vec<Encoder> = (0..players).map(|_| Encoder::default()).collect();
    let mut walks: Vec<(Walk, f64)> = (0..players as u64).map(|i| (Walk(0x9E37_79B9_7F4A_7C15 ^ i), 0.0)).collect();
    for i in 0..players {
        // The game's own limit is not what is measured.
        core.limits.players = MAX_PLAYERS_CEILING;
        core.connect(i as u64, VERSION, &format!("load{}", i + 1), true)?;
        for o in core.take_outgoing() {
            lines[o.to as usize].encode(o.msg, &[]).map_err(|e| e.to_string())?;
        }
        if stopped() {
            return Err("cancelled".into());
        }
    }
    let warm = WARM_UP_S * TICK_HZ as u64;
    let ticks = ((plan.seconds * TICK_HZ as f64).round() as u64).max(1);
    let mut ms = Vec::with_capacity(ticks as usize);
    let (mut down, mut up, mut encode_ms) = (0usize, 0usize, 0.0);
    for t in 0..warm + ticks {
        if t % 30 == 0 && stopped() {
            return Err("cancelled".into());
        }
        let mut msgs = Vec::new();
        for (i, (w, yaw)) in walks.iter_mut().enumerate() {
            let phase = (i as f64 * 0.618).fract();
            if t == 0 || w.next() < 0.015 {
                *yaw = w.next() * 360.0;
            }
            let a = yaw.to_radians();
            let input = Input::new(t as u32 + 1, [a.cos(), a.sin()], *yaw, 0.0, w.next() < 0.01, false);
            msgs.push((i as u64, ClientMsg::Input(input)));
            if due(t, plan.presses_per_s, phase) {
                let which = ActionKind::ALL[0];
                msgs.push((
                    i as u64,
                    ClientMsg::Act {
                        which,
                        aim: [0.0; 3],
                        from: None,
                    },
                ));
            }
            if due(t, plan.digs_per_s, phase)
                && let Some(e) = core.clients.get(&(i as u64)).and_then(|c| core.sim.entities.get(&c.entity))
            {
                let p = e.pos;
                msgs.push((
                    i as u64,
                    ClientMsg::Action(Action::Dig {
                        at: [p[0] + a.cos() * 1.5, p[1], p[2] + a.sin() * 1.5],
                        radius: 0.3,
                    }),
                ));
            }
        }
        if t >= warm {
            for (_, m) in &msgs {
                up += compact::encode_client(m).map_err(|e| e.to_string())?.len();
            }
        }
        let t0 = Instant::now();
        for (id, m) in msgs {
            core.handle(id, m);
        }
        core.tick();
        let out = core.take_outgoing();
        let took = t0.elapsed().as_secs_f64() * 1000.0;
        note(&mut core);
        if t < warm {
            for o in out {
                lines[o.to as usize].encode(o.msg, &[]).map_err(|e| e.to_string())?;
            }
            continue;
        }
        ms.push(took);
        let blobs: usize = out.iter().map(|o| o.blob.len()).sum();
        down += blobs;
        let t0 = Instant::now();
        for o in out {
            down += lines[o.to as usize].encode(o.msg, &[]).map_err(|e| e.to_string())?.len();
        }
        encode_ms += t0.elapsed().as_secs_f64() * 1000.0;
    }
    let entities = core.sim.entities.len();
    ms.sort_by(f64::total_cmp);
    let n = ms.len();
    let secs = ticks as f64 / TICK_HZ as f64;
    let per = |b: usize| b as f64 / secs / players as f64 / 1000.0;
    let round = |v: f64, d: f64| (v * d).round() / d;
    let p95 = ms[(n * 95 / 100).min(n - 1)];
    Ok(Load {
        players,
        entities,
        tick_avg_ms: round(ms.iter().sum::<f64>() / n as f64, 100.0),
        tick_p95_ms: round(p95, 100.0),
        tick_max_ms: round(ms[n - 1], 100.0),
        encode_ms: round(encode_ms / n as f64, 100.0),
        down_kb_per_s_per_player: round(per(down), 10.0),
        up_kb_per_s_per_player: round(per(up), 10.0),
        upload_mbit_per_s: round(down as f64 / secs * 8.0 / 1e6, 100.0),
        keeps_up: p95 <= TICK_MS * COMFORTABLE,
        errors,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn rates_come_out_right() {
        for (per_s, want) in [(0.0, 0), (0.5, 5), (2.0, 20), (30.0, 300)] {
            let n = (0..300).filter(|t| super::due(*t, per_s, 0.3)).count();
            assert_eq!(n, want, "{per_s} a second");
        }
    }
}
