//! sound_report: what an agent that cannot hear can still check about a
//! game's sounds: loudness, harshness, clipping and clicks for each
//! sound, sounds much louder than the rest, and (from the running test
//! game) sounds that repeat too often.

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiResult;
use voxel_audio::check::{Repeats, SoundCheck};

use crate::sound_tools::{samples, surface};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SoundReportArgs {
    /// Sounds to check (default: every built-in and project sound).
    #[serde(default)]
    pub names: Vec<String>,
    /// The material built-in sounds come from ("rock", "wood", "metal"...;
    /// default stone).
    #[serde(default)]
    pub material: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundReport {
    /// One line: how many sounds have problems, and the worst.
    pub summary: String,
    /// Sounds with problems first.
    pub sounds: Vec<SoundCheck>,
    /// From the running test game (play_start), if any: how often each
    /// sound played, problems first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub repeats: Vec<Repeats>,
    /// Game seconds the repeats were counted over.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_seconds: Option<f32>,
}

/// How much louder than the median a sound may be, dB.
const LOUDER_THAN_REST_DB: f32 = 9.0;

#[tool_router(router = soundcheck_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Check the game's sounds without hearing them: for each sound its peak and loudness (dB), harshness (share of energy above 3 kHz: hiss, screech, piercing beeps), clipping and clicks, and sounds much louder than the rest, each problem in plain words with what to do. While a test game runs (play_start, play_step), it also counts how often each sound played: the same sound many times a minute, or a burst of it within 2 seconds, tires players. Run it after making or importing sounds and after a playtest. Example: {} or {\"names\": [\"coin\", \"bell\"]}.",
        annotations(read_only_hint = true)
    )]
    async fn sound_report(
        &self,
        ct: CancellationToken,
        Parameters(a): Parameters<SoundReportArgs>,
    ) -> Result<Json<SoundReport>, ToolError> {
        let slot = self.play_slot().clone();
        // The running game's sound log, each sound once (several bots hear
        // the same one).
        let log: Option<(Vec<(f32, String)>, f32)> = tokio::task::spawn_blocking(move || {
            let g = slot.lock().unwrap();
            let p = g.as_ref()?;
            let mut seen = std::collections::BTreeSet::new();
            let mut log = Vec::new();
            for s in p.sounds_since(0) {
                let key = (s.tick, s.name.clone(), s.pos.map(|v| v.map(|x| (x * 100.0) as i64)));
                if seen.insert(key) {
                    log.push((s.tick as f32 / voxel_sim::TICK_HZ as f32, s.name));
                }
            }
            Some((log, p.tick() as f32 / voxel_sim::TICK_HZ as f32))
        })
        .await
        .ok()
        .flatten();
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| -> ApiResult<SoundReport> {
            let names: Vec<String> = if a.names.is_empty() {
                s.sound_list()?.into_iter().map(|i| i.name).collect()
            } else {
                a.names.clone()
            };
            let surf = surface(a.material.as_deref());
            let mut sounds = Vec::new();
            for n in &names {
                let mono = samples(s, n, surf, 0).map_err(|e| e.with_field("names"))?;
                sounds.push(voxel_audio::check::check(n, &mono, voxel_audio::RATE));
            }
            // Much louder than the others.
            let mut levels: Vec<f32> = sounds.iter().filter(|c| c.peak_db > -100.0).map(|c| c.loudness_db).collect();
            levels.sort_by(f32::total_cmp);
            if levels.len() >= 3 {
                let median = levels[levels.len() / 2];
                for c in sounds.iter_mut() {
                    if c.loudness_db > median + LOUDER_THAN_REST_DB {
                        c.problems.push(format!(
                            "{:.0} dB louder than the game's other sounds (most are about {median:.0} dB): it will jump out; lower its volume",
                            c.loudness_db - median
                        ));
                    }
                }
            }
            sounds.sort_by(|x, y| y.problems.len().cmp(&x.problems.len()).then_with(|| x.name.cmp(&y.name)));
            let (repeats, game_seconds) = match &log {
                Some((l, secs)) if !l.is_empty() => {
                    let mut r = voxel_audio::check::repeats(l, *secs);
                    r.sort_by_key(|x| x.problem.is_none());
                    (r, Some(*secs))
                }
                _ => (Vec::new(), None),
            };
            let bad = sounds.iter().filter(|c| !c.problems.is_empty()).count();
            let rep = repeats.iter().filter(|r| r.problem.is_some()).count();
            let mut summary = if bad == 0 {
                format!("{} sounds checked: none too loud, harsh, distorted or clicking", sounds.len())
            } else {
                format!(
                    "{bad} of {} sounds have problems; worst: {}: {}",
                    sounds.len(),
                    sounds[0].name,
                    sounds[0].problems[0]
                )
            };
            if let Some(r) = repeats.iter().find(|r| r.problem.is_some()) {
                summary += &format!(
                    ". In the test game {rep} sound(s) repeat too much; worst: {}: {}",
                    r.name,
                    r.problem.as_deref().unwrap_or("")
                );
            }
            Ok(SoundReport {
                summary,
                sounds,
                repeats,
                game_seconds,
            })
        })
        .await
    }
}
