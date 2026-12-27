//! Assets from words: sound effects, music and models made by the engine
//! from a few plain words (or exact settings), saved into the project, and
//! described back in numbers and text, because the agent asking cannot
//! hear or (always) see.
//!
//! - `sound_design`: "short high coin" -> assets/sounds/<name>.wav.
//! - `music_compose`: "tense stealth music in D" -> a looping tune.
//! - `model_design`: "big snowy pine" -> a prefab built from shapes.
//! - `model_kinds`: what each knows.

use std::collections::BTreeMap;

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::ApiError;
use voxel_api::modelgen::{self, KindInfo, Model, ModelSpec};
use voxel_api::prefabs::PrefabInfo;
use voxel_api::session::sounds::SoundInfo;
use voxel_audio::music::{self, Composition, Mood, MusicSpec};
use voxel_audio::sfx::{self, SfxParams};

use crate::sound_tools::{Heard, keep};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SoundDesignArgs {
    /// Sound name (a-z, 0-9, '-', '_'); scripts play it with game.sound(name, pos).
    pub name: String,
    /// Plain words: a kind (coin, powerup, jump, land, hit, explosion,
    /// laser, blip, door, magic, alarm, step, splash, win, lose, or close
    /// words like pickup, shoot, boom) and changes (high, low, short, long,
    /// soft, loud, bright, dark, metallic, wobbly, echo, rising, falling,
    /// retro, smooth). Example: "short high retro coin".
    #[serde(default)]
    pub words: Option<String>,
    /// Or a kind by name, exactly (see model_kinds for the list).
    #[serde(default)]
    pub preset: Option<String>,
    /// Or exact settings (every field optional; start from the `params`
    /// a previous call returned and change one thing).
    #[serde(default)]
    pub params: Option<SfxParams>,
    /// Another seed gives another sound of the same kind.
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub overwrite: bool,
    /// Make it by synthesis even when a sound library is there (by
    /// default, words are made from real recordings when the game has a
    /// library: sound_library).
    #[serde(default)]
    pub synth: bool,
    /// Also write <name>_1 ... (2-10 in all), each another seed: other
    /// recordings and small variations, played in turn.
    #[serde(default)]
    pub variants: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct SoundDesigned {
    pub sound: SoundInfo,
    /// "recordings" (layered real takes from the sound library) or
    /// "synthesis".
    pub made_from: String,
    /// Every name written (the sound and its variants).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub variants: Vec<String>,
    /// The recordings it plays, with licence and author.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<voxel_audio::hum::takes::UsedTake>,
    /// Its layers: what each looked for and the recordings it may play.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<voxel_audio::foley::DesignedLayer>,
    /// The sound in Hum, the engine's sound language: change a line and
    /// save it with sound_write to adjust it exactly.
    pub source: String,
    /// How it sounds, as the engine hears it.
    pub verdict: String,
    /// The realism judge's verdict when the sound has a real kind (the
    /// recipe's, or one the words name: blade_clash, punch, explosion,
    /// whoosh, bodyfall, footstep, electricity, fire...): `real_like`,
    /// `glassy`, the failing measures and where each falls among real
    /// recordings of the kind, and `synthetic` / `p_synth` /
    /// `synth_cues`: whether it sounds synthesized rather than recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub real: Option<voxel_audio::hum::real::Realism>,
    /// The exact settings used: pass them back as `params` to tweak.
    pub params: SfxParams,
    /// What the words changed.
    pub used: Vec<String>,
    pub heard: Heard,
    /// Made from recordings: the versions tried (which recordings play
    /// first, how many layers) with how each was judged (realism for the
    /// kind, p_synth, how well its main recording was heard as what the
    /// words name); the chosen one is marked.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<voxel_audio::foley::Candidate>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MusicArgs {
    /// Sound name for the tune (a-z, 0-9, '-', '_').
    pub name: String,
    /// Plain words: a mood (happy, calm, heroic, sad, tense, spooky,
    /// action, mystery, or close words like boss, cave, village, menu,
    /// puzzle) and changes (fast, slow, soft, loud, retro, smooth, bright,
    /// no drums, drums only, no melody, short, long, "in D", "key F#").
    /// Example: "fast boss fight music in E".
    #[serde(default)]
    pub words: Option<String>,
    /// Or exact settings (every field optional; start from the `spec` a
    /// previous call returned).
    #[serde(default)]
    pub spec: Option<MusicSpec>,
    /// About how long the tune lasts, 4 to 60 s.
    #[serde(default)]
    pub seconds: Option<f32>,
    /// Another seed gives another tune with the same settings.
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct Composed {
    pub sound: SoundInfo,
    /// The tune in Hum (every note, chord and instrument): change it and
    /// save with sound_write.
    pub source: String,
    /// How it sounds, as the engine hears it (sound_listen gives the
    /// whole report).
    pub verdict: String,
    pub spec: MusicSpec,
    pub used: Vec<String>,
    /// What was written: chords per bar, melody notes, parts, tempo.
    pub tune: Composition,
    /// Luau that loops the tune for every player.
    pub play_it: String,
    pub heard: Heard,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ModelArgs {
    /// Prefab name (a-z, 0-9, '-', '_').
    pub name: String,
    /// Plain words: a kind (tree, pine, palm, bush, cactus, mushroom, rock,
    /// crystal, house, tower, well, crate, barrel, chest, lamp, fence,
    /// creature, coin), a size (tiny, small, big, huge), a shape (tall,
    /// squat) and materials (snowy, golden, stone, mossy, brick, wooden,
    /// red, blue, orange, dark, sandy, glowing; "red roof" names the part).
    /// Example: "big snowy pine".
    #[serde(default)]
    pub words: Option<String>,
    /// Or exact settings; given with `words`, they win over the words.
    #[serde(default)]
    pub spec: Option<ModelSpec>,
    /// Another seed gives another model of the same kind.
    #[serde(default)]
    pub seed: u32,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ModelMade {
    pub prefab: PrefabInfo,
    /// The settings used: pass them back as `spec` to tweak.
    pub spec: ModelSpec,
    pub used: Vec<String>,
    /// The shapes, for prefab_from_shapes if you want to change one.
    pub model: Model,
    pub next: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AssetKinds {
    pub models: Vec<KindInfo>,
    /// Sound kinds for sound_design and what each is for.
    pub sounds: BTreeMap<String, String>,
    /// Moods for music_compose and what each is for.
    pub moods: BTreeMap<String, String>,
}

fn bad(field: &str, msg: String) -> ApiError {
    ApiError::invalid(field, msg)
}

#[tool_router(router = assetgen_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "What sound_design, music_compose and model_design can make: model kinds with their parts and default materials, sound kinds and music moods, each with what it is for.",
        annotations(read_only_hint = true)
    )]
    async fn model_kinds(&self) -> Result<Json<AssetKinds>, ToolError> {
        Ok(Json(AssetKinds {
            models: modelgen::kinds(),
            sounds: sfx::PRESETS.iter().map(|(k, a)| (k.to_string(), a.to_string())).collect(),
            moods: Mood::ALL.iter().map(|m| (m.name().to_string(), m.about().to_string())).collect(),
        }))
    }

    #[tool(
        description = "Make a game sound effect from words (\"short high retro coin\", \"big low explosion\", \"laser with echo\", \"sword clash\", \"heavy punch\") or exact settings, and save it as a project sound that scripts play with game.sound(name, pos). When the game has a sound library (sound_library), words are made from real recordings the way a foley artist does (a sword clash: a short steel impact, a slower one under it, a punch's body and a low boom), written as Hum takes you can change (the recipe is picked by stemmed, weighted words; generic recipes cover doors, glass, bells, water, weather, wood, metal, guns, animals, vehicles, voices, machines, cloth and scrapes; several versions are rendered and judged, and candidates lists their scores); when nothing in the library fits, it says so and what was searched (it does not fall back to a synthesized blip unless the words are abstract, like a UI beep, a power-up or magic); made_from says which, takes lists the recordings and licences, real says whether the result measures like real recordings of its kind; synth: true makes it by synthesis. Returns the exact settings (tweak one and call again with params), numbers (length, loudness, brightness), a waveform + spectrogram picture and a WAV a person can play. Same words and seed, same sound; another seed, a variation.",
        annotations(destructive_hint = true, idempotent_hint = true),
        output_schema = schema_for_output::<SoundDesigned>()
    )]
    async fn sound_design(&self, ct: CancellationToken, Parameters(a): Parameters<SoundDesignArgs>) -> Result<CallToolResult, ToolError> {
        let Json((img, data)) = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
                // Words, with a sound library at hand: layered real recordings.
                if let (Some(w), None, None, false) = (&a.words, &a.params, &a.preset, a.synth) {
                    let shelf = s.sound_shelf();
                    let designed = if shelf.has_library() {
                        Some(voxel_audio::foley::design_or_explain(w, &shelf, a.seed))
                    } else {
                        None
                    };
                    // Nothing in the library fits: say so, rather than a
                    // synthesized blip, unless the words are abstract (an
                    // interface beep, a power-up, magic).
                    if let Some(Err(nf)) = &designed
                        && !voxel_audio::foley::is_abstract(w)
                    {
                        return Err(bad("words", nf.message.clone()).with_hint(
                            "sound_find {\"words\": ...} shows what the library has; sound_library adds a library; synth: true makes it by synthesis",
                        ));
                    }
                    if let Some(Ok(d)) = designed {
                        let (sound, _, r, hum, names) =
                            s.sound_write_hum_variants(&a.name, &d.source, a.overwrite, a.variants.unwrap_or(1))?;
                        let stereo: Vec<f32> = r.samples.iter().flat_map(|x| [*x, *x]).collect();
                        let (img, heard) = keep(s, &format!("sfx-{}", a.name), &stereo, d.used.clone())?;
                        let (params, _) = sfx::from_words(w, a.seed);
                        let real = d.real_kind.and_then(|k| voxel_audio::hum::real::judge(&r.samples, k));
                        let mut verdict = hum.listening.verdict;
                        if let Some(j) = &real {
                            verdict = format!("{verdict} Realism ({}): {}", j.kind, j.summary);
                        }
                        return Ok((
                            img,
                            SoundDesigned {
                                sound,
                                made_from: "recordings".into(),
                                variants: if names.len() > 1 { names } else { Vec::new() },
                                takes: r.takes,
                                layers: d.layers,
                                source: d.source,
                                verdict,
                                real,
                                params,
                                used: d.used,
                                heard,
                                candidates: d.candidates,
                            },
                        ));
                    }
                }
                let (params, used) = match (&a.params, &a.preset, &a.words) {
                    (Some(p), _, _) => (p.clone(), vec!["exact settings".to_string()]),
                    (None, Some(k), _) => {
                        let p = sfx::preset(k, a.seed).ok_or_else(|| {
                            bad(
                                "preset",
                                format!(
                                    "no sound kind '{k}'; kinds: {}",
                                    sfx::PRESETS.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
                                ),
                            )
                        })?;
                        (p, vec![format!("kind: {k}")])
                    }
                    (None, None, Some(w)) => {
                        // Without a kind it would be a menu blip, whatever
                        // was asked for.
                        let known = sfx::names_a_kind(w) || voxel_audio::foley::is_abstract(w) || voxel_audio::hum::real::kind_for(w).is_some();
                        if !known && !a.synth {
                            return Err(bad(
                                "words",
                                format!(
                                    "'{w}' names no sound that synthesis can make (kinds: {}), and no library of recordings is installed",
                                    sfx::PRESETS.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
                                ),
                            )
                            .with_hint(
                                "install the recordings once (`cubiq sound-install`) and ask again, name the nearest kind, or write it in Hum with sound_write",
                            ));
                        }
                        sfx::from_words(w, a.seed)
                    }
                    (None, None, None) => {
                        return Err(bad("words", "give words, a preset or params".into())
                            .with_hint("for example {\"name\": \"pickup\", \"words\": \"short high coin\"}"));
                    }
                };
                params.validate().map_err(|(f, m)| bad(&format!("params.{f}"), m))?;
                let source = params.to_hum(&used.join(", "));
                let (sound, _, r, hum, names) = s.sound_write_hum_variants(&a.name, &source, a.overwrite, a.variants.unwrap_or(1))?;
                let mono = r.samples;
                let stereo: Vec<f32> = mono.iter().flat_map(|x| [*x, *x]).collect();
                let (img, heard) = keep(s, &format!("sfx-{}", a.name), &stereo, used.clone())?;
                // Words that name a real kind (a punch, a sword clash): say
                // whether the synthesized result passes as recorded.
                let real = a
                    .words
                    .as_deref()
                    .and_then(voxel_audio::hum::real::kind_for)
                    .and_then(|k| voxel_audio::hum::real::judge(&mono, k));
                let mut verdict = hum.listening.verdict;
                if let Some(j) = &real {
                    verdict = format!("{verdict} Realism ({}): {}", j.kind, j.summary);
                }
                Ok((
                    img,
                    SoundDesigned {
                        sound,
                        made_from: "synthesis".into(),
                        variants: if names.len() > 1 { names } else { Vec::new() },
                        takes: Vec::new(),
                        layers: Vec::new(),
                        source,
                        verdict,
                        real,
                        params,
                        used,
                        heard,
                        candidates: Vec::new(),
                    },
                ))
            })
            .await?;
        crate::render_tools::image_result(&img, &data)
    }

    #[tool(
        description = "Compose a short looping piece of game music from words (\"calm village\", \"fast boss fight in E\", \"spooky cave, no drums\") or exact settings: chords, melody, bass, pad and drums, up to 60 s (seconds), the end running into the start. Saved as a project sound; the answer says what was written (key, tempo, chords per bar, melody notes) because you cannot hear it, plus a picture, a WAV for a person and the Luau that loops it for every player.",
        annotations(destructive_hint = true, idempotent_hint = true),
        output_schema = schema_for_output::<Composed>()
    )]
    async fn music_compose(&self, ct: CancellationToken, Parameters(a): Parameters<MusicArgs>) -> Result<CallToolResult, ToolError> {
        let Json((img, data)) = self
            .run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
                let (mut spec, used) = match (&a.spec, &a.words) {
                    (Some(sp), _) => (sp.clone(), vec!["exact settings".to_string()]),
                    (None, Some(w)) => music::from_words(w),
                    (None, None) => (MusicSpec::default(), vec!["defaults (happy, C)".to_string()]),
                };
                if let Some(s) = a.seconds {
                    spec.seconds = s;
                }
                let mut tune = music::compose(&spec, a.seed).map_err(|(f, m)| bad(&format!("spec.{f}"), m))?;
                let words = a.words.clone().unwrap_or_else(|| used.join(", "));
                let source = music::to_hum(&spec, &tune, &words);
                let (sound, _, r, hum) = s.sound_write_hum(&a.name, &source, a.overwrite)?;
                tune.seconds = r.samples.len() as f32 / voxel_audio::RATE as f32;
                let stereo: Vec<f32> = r.samples.iter().flat_map(|x| [*x, *x]).collect();
                let mut notes = used.clone();
                notes.push(format!(
                    "{} bars of {} in {} {} at {} bpm: {}",
                    tune.bars,
                    tune.mood.name(),
                    tune.key,
                    tune.scale,
                    tune.tempo,
                    tune.chords.join(" ")
                ));
                let (img, heard) = keep(s, &format!("music-{}", a.name), &stereo, notes)?;
                let play_it = format!(
                    "-- in scripts/main.luau: the tune plays on for every player, also those who join later\ngame.loop(\"music\", \"{}\", {{volume = 0.5, fade = 1}})",
                    a.name
                );
                Ok((
                    img,
                    Composed {
                        sound,
                        source,
                        verdict: hum.listening.verdict,
                        spec,
                        used,
                        tune,
                        play_it,
                        heard,
                    },
                ))
            })
            .await?;
        crate::render_tools::image_result(&img, &data)
    }

    #[tool(
        description = "Make a prefab from words (\"big snowy pine\", \"small wooden house with a red roof\", \"glowing blue crystal\", \"treasure chest\") or exact settings: the engine lays out shapes for the kind and builds them like prefab_from_shapes. Returns the prefab, the settings (pass back as spec to tweak) and the shapes (change one and use prefab_from_shapes). Another seed gives another one of the same kind. Look at it with prefab_preview; place it with a stamp op or as an entity's model. model_kinds lists the kinds and their parts.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn model_design(&self, ct: CancellationToken, Parameters(a): Parameters<ModelArgs>) -> Result<Json<ModelMade>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, c, _| {
            let (spec, used) = match (&a.spec, &a.words) {
                (Some(sp), Some(w)) => {
                    // The words fill in; the exact settings win.
                    let (mut base, mut used) = modelgen::spec_from_words(w);
                    if sp.kind != ModelSpec::default().kind {
                        base.kind = sp.kind.clone();
                    }
                    if sp.size > 0.0 {
                        base.size = sp.size;
                    }
                    if sp.tall != 1.0 {
                        base.tall = sp.tall;
                    }
                    base.materials.extend(sp.materials.clone());
                    used.push("exact settings over the words".into());
                    (base, used)
                }
                (Some(sp), None) => (sp.clone(), vec!["exact settings".to_string()]),
                (None, Some(w)) => modelgen::spec_from_words(w),
                (None, None) => {
                    return Err(bad("words", "give words or a spec".into())
                        .with_hint("for example {\"name\": \"pine1\", \"words\": \"big snowy pine\"}"));
                }
            };
            let mut model = modelgen::build(&spec, a.seed).map_err(|(f, m)| bad(&format!("spec.{f}"), m))?;
            model.used = used.clone();
            let description = if a.description.is_empty() {
                a.words.clone().unwrap_or_else(|| format!("a {}", model.kind))
            } else {
                a.description.clone()
            };
            let description: String = description.chars().take(200).collect();
            let prefab = s.prefab_from_shapes(&a.name, &description, &model.parts, a.overwrite, c)?;
            Ok(ModelMade {
                next: format!("look at it: prefab_preview {{\"name\": \"{}\"}}", a.name),
                prefab,
                spec,
                used,
                model,
            })
        })
        .await
    }
}
