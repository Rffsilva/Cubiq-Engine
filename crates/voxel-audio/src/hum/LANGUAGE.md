# Hum: Cubiq's sound language

Hum is how you make and understand sound without ears. You write a sound
effect or a piece of music as a few lines of text; the engine renders it
to audio (deterministic: the same text always gives the same samples),
saves it as a project sound, and *listens* to it for you: it reports the
notes and chords it hears, the key, tempo, loudness, tonal balance,
clashes, clicks and harshness, a mood, scores out of 10 and a verdict in
plain words, plus exact findings from your source (which note in which
bar clashes with which). Write, read the verdict, fix, write again.

`//` starts a comment. One statement per line. Indented lines under a
`voice` are its modules; lines starting with `|` continue a part's bars.

## Song settings (all optional)

    tempo 120          // beats per minute (quarter notes), 20-400
    meter 4/4          // 3/4, 6/8...
    key A minor        // major, minor, dorian, phrygian, lydian, mixolydian,
                       // locrian, harmonic_minor, pentatonic, minor_pentatonic, blues
    swing 0.2          // delay off-beats, 0-0.5 (0.33 = triplet feel)
    loop               // music that repeats: tails wrap to the start, no click
    gain -3            // master level, dB
    reverb 0.15        // master room, 0-1
    length 1.5         // fixed length in seconds (else from the score)
    seed 3             // other recordings of each take's pool (below)
    band 40 9000       // only this band is heard (Hz; 24 dB/octave each
                       // side, 0 = no high-pass): trims rumble and hiss
    eq low=+2 mid=0 high=-3   // tone of the whole mix (dB around 250 Hz / 4 kHz)
    curve 0:-12 4:0 28:0 32:-20  // loudness of the whole mix over time
                       // (seconds:dB, joined): fade in, build, fade out
    bright 0:-12 8:0   // brightness over time (dB above ~2 kHz): a mix
                       // that opens up, or darkens for a calm part

    meant footstep     // what it is for: the ears check it fits (below)

Sounds are at most 20 s. `key` makes the checks exact (notes outside it
are listed).

## Voices: how something sounds

    voice NAME = PRESET            // start from a built-in voice
    voice NAME = PRESET: mod; mod  // and change it on one line
    voice NAME = OTHER: mod; mod   // or from a voice defined above
    voice NAME                     // build from nothing, modules below
      osc saw unison=3 detune=12
      filter lp cut=1800 res=0.2 env=2 d=0.3
      amp 0.01 0.2 0.6 0.3

Under a preset (or another voice), a new `osc`/`noise` line replaces all the preset's
sources, a new `filter` its filters, a new effect its effects; `amp`,
`pitch`, `level` and `note` change just what they set.

Modules (values take units: `2k` = 2000, `20ms`, `-6db`):

- `osc WAVE [key=value...]`: a source. Waves: sine, tri, saw, square,
  pulse (`pw=` width 0.05-0.95), noise, pink, brown. Settings: `oct=-1`,
  `semi=7`, `cents=5` (offset from the note), `level=0.5` (0-4, sources
  add), `unison=3` + `detune=12` (copies spread in cents: wide, thick),
  `fm=RATIO:DEPTH` (+ `fmdecay=0.5` s: bells, e-piano, metal),
  `fixed=55` (Hz, ignores the note: drums), `lp=3000` / `hp=200` (tone
  of this source alone), `decay=0.1` (this source fades out fast).
- `noise [LEVEL] [color=white|pink|brown] [lp= hp= decay=]`: shorthand
  for a noise source.
- `filter lp|hp|bp|notch cut=HZ [res=0-1] [env=OCTAVES a= d=] [key=0-1]`:
  on the whole voice. `env` opens (+) or closes (-) the filter and falls
  back over `d` seconds (plucks, wah); `key` makes higher notes brighter.
- `amp A D S R`: attack, decay (seconds), sustain (level 0-1), release.
  Percussive: `amp 0.001 0.3 0 0.1`. Pad: `amp 0.5 1 0.8 1.2`.
- `pitch from=SEMIS time=S` (start away and fall/rise to the note: kicks,
  lasers), `slide=SEMIS` (move over the note), `vib=RATE/DEPTH` (Hz /
  semitones), `glide=S` (slide from the previous note), `jump=SEMIS@S`
  (one jump: a coin), `arp=0,4,7 rate=0.05` (retro arpeggio).
- Effects, in order: `drive 0.3`, `crush 6 8000` (bits, rate: lo-fi),
  `delay 3/16 0.3 0.2` (time as a note fraction or seconds, feedback,
  mix), `chorus 0.3`, `reverb 0.3 0.7` (amount, size), `tremolo 6 0.3`
  (rate, depth), `eq low=+3 mid=0 high=-2` (dB around 250 Hz / 4 kHz).
- `level -6`: the voice's loudness, dB. `note C2`: what an `x` hit plays.
- `curve 0:-30 2:0 5:-6`: the voice's loudness over the sound's time
  (seconds from the start : dB, joined in between, held past the ends),
  on top of `level`: a bed that swells in, strings that fade out.

Built-in voices (all balanced to similar loudness): see `sound_language`
for each one's modules. Pitched: piano, pluck, pad, strings, lead, flute,
bell, organ, choir, brass, marimba, harp, bass, sub, chip, chipbass.
Drums (hit with `x`): kick, snare, hat, openhat, clap, tom, shaker,
crash. Effects: boom, crack, whoosh, zap, blip, rumble. Creatures:
growl (play it low, E2-E3; `pitch slide=-5` makes a roar).

## Real recordings: takes

A `take` is a voice that plays a real recording instead of oscillators:
real steel, a real punch, a real footstep, picked from the game's sound
libraries (`sound_find` finds them by words) or from its own files. It
is called a take because each recording is one performance; several in
one take are a pool, and each hit plays the next one, so repeated hits
differ.

    take steel = sword-clash-03 sword-clash-07 sword-clash-11: trim 0 0.35; onset; vary 30 1
      filter hp cut=300
    take body = punch-heavy-002: speed 0.8; level -4
    take door = sfx/door.ogg               // a file in the game's assets/sounds
    take tick = builtin/impact_metal_light_000   // the engine's own recordings
    take cut = "sfx/my clang.wav"@1.2+0.3  // its own cut: @FROM+LENGTH (s)
    voice crack = crack                    // synthesized layers mix in
    at 0 steel x                           // no length: the whole cut
    at 0.004 body x
    at 0 crack x 0.1

Recordings: a library id (`sound_find` lists ids, licences and
lengths), `builtin/NAME`, or a WAV/OGG/FLAC file named by its path in
the game's sounds folder (it ends in .wav, .ogg or .flac; quote it when
it has spaces). `ID@FROM` and `ID@FROM+LEN` cut one recording.

Take modules (on the line after `:`, or indented below):

- `trim FROM [LEN]`: the cut, seconds, for recordings without their own.
- `speed 0.8`: tape speed (0.25-4): slower is lower and longer.
- `semi -3`: semitones up or down, on top of the speed.
- `reverse`: plays the cut backwards (a swell into a hit).
- `fade IN OUT`: fades of each cut, seconds (default 0.002 0.01).
- `norm -12`: the cut's loudest 50 ms at this RMS level, dBFS
  (default -12, so recordings from different packs match); `norm off`
  keeps the file's level.
- `onset`: starts right on the hit (silence before it cut; the trim
  length counts from there), so layers line up.
- `vary CENTS DB`: each hit up to that far from the recording in pitch
  and level (`vary 30 1.5`): repeated hits never sound the same.
- `pick cycle` (default: the next recording each hit) or `pick random`.
- And every voice module but sources: `filter` (lp, hp, bp, notch, with
  env), `amp` (default `amp 0 0 1 0.02`: as recorded, a short release
  after the note's length), `pitch` (from, slide, jump, vib: they move
  the tape speed), `drive`, `crush`, `delay`, `chorus`, `reverb`,
  `tremolo`, `eq`, `level`, `curve`, `note`.

A take plays at the note it is given: `note` (default C4) is the
recording as it is, `x` plays that, `E4` four semitones higher; a take
can play in parts like any voice (`k: | x . x . |`). At the default
velocity (0.8) it plays at its `norm` level. `at SECONDS TAKE x` with no
length plays the whole cut.

`seed 3` (a statement) picks other recordings of every pool and other
`vary` moves: another take of the same sound. `sound_write` with
`variants: 4` writes NAME, NAME_1... each with another seed, and the game
plays them in turn.

Hum is mono: there is no pan or width (the game places sounds in 3D).
A take needs the sound library, so it renders through `sound_write`,
`sound_listen` and `sound_compare`; recordings that cannot be found are
errors on the take's line that say what to do (close ids, or how to add
a library). Each sound's answer lists the recordings it played with
licence and author; CC-BY ones are credited in the game's CREDITS.md,
and recordings with any other licence are refused until a person
confirms them (`credits_add` with `confirmed_by_person`).

## Parts: what plays, bar by bar

    part NAME voice=VOICE vol=-3 oct=4 gate=0.9
      | C4 E4 G4 C5 | B4 - - . |
    VOICE: | C4 E4 G4 C5 |          // shorthand: a part named after its voice
    VOICE vol=-6: | ... |           // with settings

Each bar between `|` is split evenly among its tokens: 4 tokens are
quarter notes in 4/4, 8 are eighths, 3 are a triplet.

- `C4`, `F#3`, `Bb5`: a note (without octave: the part's `oct`, 4).
- `[C4 E4 G4]`: notes together. `{Am}`, `{G7}`, `{Fmaj7/3}`: a chord by
  name (octave after `/`, default one below the part's): C, Cm, Cdim,
  Caug, Csus2, Csus4, C5, C6, Cm6, C7, Cmaj7, Cm7, Cm7b5, Cdim7, Cadd9,
  C9, Cm9.
- `x` a hit (the voice's own note: drums), `X` an accented hit.
- `.` rest, `-` hold the previous note longer (also across bars).
- `(C4 D4)` split one slot further; `x*4` or `(x .)*2` repeat in a slot.
- After a note: `!` accent, `?` soft, `'` short (staccato), `@0.6` exact
  velocity.
- `%` repeat the previous bar, `%3` three times.

Parts shorter than their section repeat to fill it: a one-bar drum
pattern plays under a four-bar melody.

## Sections and song order

    section verse
    pad: | {Am} | {F} | {C} | {G} |
    section chorus
    pad: | {F} | {G} | {Am} | {Am} |
    song verse verse chorus verse

## Sound effects: events in seconds

    voice body = boom          // the low rumble
    voice crack = crack        // the bite on top (1-5 kHz)
    at 0 body x 1.2           // at SECONDS VOICE NOTE LENGTH [VELOCITY]
    at 0 crack x 0.3 0.9

## Examples

A coin:

    tempo 300
    voice c = chip
    c: | (B5 E6) - - . |

A laser: `voice z = zap` then `at 0 z C5 0.25`.

A calm loop:

    tempo 96
    key A minor
    loop
    voice pad = pad
    voice bass = bass
    voice lead = flute
    voice kick = kick
    voice hat = hat
    pad vol=-6:  | {Am} | {F} | {C} | {G} |
    bass vol=-2: | A2 - . A2 | F2 - . F2 | C3 - . C3 | G2 - . G2 |
    lead:        | E5 - D5 C5 | A4 - - . | G4 - C5 E5 | D5 - - . |
    kick:        | x . . . x . . . |
    hat:         | x*8 |

## Does it fit its job? `meant`

A sound can be clean and still wrong for its job. `meant WHAT` names
the job; when the ears know it, they check the sound against what
players expect and report `doesnt_fit` (bad) with the reason:

| job (any of these words) | expects |
|---|---|
| step, footstep | heard 0.2 s at most, 40%+ noise, at most 35% below 250 Hz |
| land, landing | heard 0.35 s at most, 30%+ noise, at most 50% below 250 Hz |
| splash, water, wave | heard 0.3 s or more, 60%+ noise, at most 20% below 250 Hz (no crack or thump: they ring like metal) |
| door, gate, hatch | 25%+ noise (a pure tone is a beep, not a machine) |
| laser, zap, blaster | heard 0.18 s or more (time to hear it fall) |
| explosion, boom, blast | heard 0.35 s or more, 60%+ noise |
| blip, click, select | heard 0.25 s at most |
| ambience, ambient, atmosphere, air, room, wind, courtyard, forest, night | heard 2 s or more, 50%+ noise |
| creature, monster, animal, beast, growl, roar, snarl, howl, grunt, hiss | heard 0.25 s or more, 15-90% noise (a voiced, rough sound) |
| tension, suspense, dread, drone, riser, build, film | heard 1.5 s or more, at most 70% noise (held tones) |
| music: stealth, sneak, tense | 50-95 bpm |
| music: boss, battle, fight, combat, chase | 130-220 bpm |
| music: calm, sad, peaceful, lullaby, sleep, rain | 50-110 bpm |

Set or change checks on the line: `meant hover car len=0.5-2 noise=0-0.3
low=40 moves=-3-3 tempo=60-90` (seconds heard, noise share 0-1, most
percent below 250 Hz, pitch move in semitones, beats per minute).

## Exact sound: recordings written as Hum

Any heard sound can be written exactly, as a recording would be. The
`sound_match` tool writes these lines from a real recording; you can
also write or edit them yourself.

    length 1.8                   // seconds
    limit off                    // keep levels exact (no limiter)
    tone: 0:640:-30 0.12:690:-24 0.4:650:-40    // TIME:HZ:DB ... a sine
                                 // following the path (smooth, no clicks)
    ring: 0.012:180:-12:40:90 0.012:410:-20:15  // a hit: struck modes,
                                 // SECONDS:HZ:DB:MS[:DEGREES] each
    shape hop=4ms lo=400 hi=22000 bands=64 at=0 // noise, per band over time
    ~ -60 -58 -61 ...            // one row per hop: dB of each band
    ~= 12                        // the previous row 12 more times
    envelope hop=2.5ms           // right after a shape: its gain curve
    ~ 0 0 -3 -12 ...             // dB every hop, joined smoothly
    wave rate=1000 at=0          // a low waveform, sample by sample
    ~ 0 0.012 0.0541 -0.2 ...    // samples (1 = full scale), rows join on

- `tone:` points are time (s), frequency (Hz) and level (dB, 0 = full
  scale sine). Pitch and level glide between points.
- `ring:` points are struck modes: a sine that starts at once at time
  (s), frequency (Hz) and level (dB), falls 60 dB in MS milliseconds
  (exponentially) and starts at a phase (degrees of a cosine, default
  0). Clicks, knocks, wood and drum hits are a few of these per hit;
  they keep the hit's exact waveform, which noise cannot.
- `shape`: noise whose level per band follows the rows. Bands are
  log-spaced from `lo` to `hi`; a level of 0 dB is white noise at full
  scale in that band. Use long hops (10-20 ms) for lows and short ones
  (2-5 ms) for highs.
- `envelope` after a shape shapes only that shape; on its own line
  elsewhere it shapes the whole sound (all but waves). It brings back
  sharp hits and silent gaps that a shape's frames blur.
- `wave`: the sound itself, `rate` samples a second from `at`, joined
  smoothly (nothing above half the rate). It keeps what bands cannot:
  the exact thump of a kick, the glide of an 808, the push of a boom.
  `sound_match` writes everything under about 250 Hz this way (rate
  1000). Gain curves do not touch it.
- `limit fit` instead of `limit off`: levels stay exact, but where the
  sum goes over full scale the peaks are folded back while every moment
  keeps its spectrum (clip, then restore each frame's spectrum, a few
  times), the way a loud, dense recording (distorted guitar, shouted
  voice) fits under full scale. `limit off` clips such peaks hard,
  which adds hiss and buzz. The matcher writes `fit` when it is closer.
- Mix with everything else: a matched recording can get a voice or a
  `meant` line on top.

## Is it like the real thing? (`listening.real`)

Clean is not real. Effects whose `meant` names a kind of real sound
(and any sound given `meant` in `sound_listen`) are measured against
real recordings of that kind: blade_clash (sword, blade, clash, parry,
block), metal_clang (clang, anvil, metal, hammer, bell), punch (punch,
hit, kick, impact), bodyfall (fall, land, drop), footstep (step, walk),
explosion (boom, blast), whoosh (swish, swing, dash), fire, electricity
(zap, spark), wind. The measures, on the loudest hit:

| measure | what | real hits |
|---|---|---|
| tonal_hf | share of the energy above 1 kHz in steady tonal peaks | punches and falls about 0; sword clashes up to 0.45 |
| tonal_mid | the same in 1-4 kHz, where glass rings | real blades almost never ring here |
| tonal_tail | tonal share from 100 ms after the peak | |
| ring_s | seconds the tonal peaks take to fall 30 dB | real blades 0.4 s at most |
| ring_vs_noise | tonal decay time over the noise's | real hits about 1 or less |
| partials | partials above 1 kHz lasting 250 ms+ | |
| ring_khz | where the ringing sits (only when it rings) | steel blades 5-10 kHz |
| decay_s | seconds the whole sound takes to fall 30 dB | |
| low_body, attack_flat, centroid_khz | body under 200 Hz, noisy attack, brightness | reported, never fail |

A measure fails when it is past the real recordings' 99th percentile
(1st for ring_khz) by a quarter of their spread; `glassy` is true when
a tonal one fails, and the problem `glassy` (bad) says how to fix it:
shorter, higher, quieter `ring:` modes under more noise, or start from
a real recording (`sound_match`). Of held-out real recordings 95% pass (94% when whole packs are held out);
all 7 ringing hand-written blocks, clangs and tinks of the old battle and the
hand-written anvil fail.

### Synthetic: does it sound synthesized rather than recorded?

The measures above passed old synthesized punches, kicks and falls at
80-95% match. A second judge, trained on 2,285 real recordings and
1,780 synthesized sounds (Hum renders, sfx presets, built-in sounds),
says whether a sound gives its synthesis away: `real.synthetic`,
`real.p_synth` (0..1), `real.synth_threshold` (0.74: 92% of held-out
real recordings stay under it) and `real.synth_cues`, the measures past
the real recordings' 5th/95th percentile on the synthesized side. Its
13 measures (below 7.5 kHz only) and which way synthesis leans:

| measure | what | synthesized |
|---|---|---|
| spec_fixed | fixed fine structure in the spectrum (resonances, room) | low |
| spec_line | how far the 1-7 kHz spectrum is from a straight line | low (ideal filter slopes) |
| slope_max | steepest fall of the spectrum, dB/octave | high |
| noise_still | how much the noise jitters over random noise | low (stationary noise) |
| comod | how the bands jitter together (grit, debris) | low |
| env_resid | dB off an exactly exponential decay | low |
| band_decay_sd | spread of the decay rate over octave bands | low (one envelope for all) |
| band_env_corr | how alike the bands' envelopes are | high |
| sub_pure, sub_glide | one pure line under 300 Hz, gliding | high (a sine sub) |
| periodic | how exactly the waveform repeats (2-20 ms) | high |
| early_kurt, early_rough | spikiness / raggedness of the first 50 ms | low |

A model of 300 small trees on these and the realism measures gives
`p_synth`; it is the DSP half of the Python judge (hum-library/judge,
`judge2.py`, whose YAMNet half the engine does not have) and agrees with
it. Held out (whole packs and sources): 92% of real recordings pass, 85%
of synthesized sounds and all 19 old battle hits are flagged; `sound_match`
copies of real recordings mostly pass. A flag makes `real_like` false
and adds the problem `synthetic` (warn, never bad: it says the sound
will not pass as recorded, not that it sounds poor). The fix is to
build the sound from real recordings: find them with `sound_find`,
layer them as takes, shape them in Hum. Real heavy hits with a big
clean sub can read as synthetic (`low_body` and `sub_pure` weigh a
lot). Judge sounds dry and alone.

## Comparing two sounds

`sound_compare` (and every `sound_match`) scores how alike two sounds
are, 0-100, on twelve measures used in audio research: loudness (dB),
loudness over time, mel spectrogram, MFCC timbre, brightness (spectral
centroid), roll-off (85%), noisiness (spectral flatness), zero
crossings, pitch accuracy (YIN: share of pitched moments within half a
semitone), harmony (chroma), onsets (F-measure at 50 ms) and length.
For scale: a 64 kbps Ogg copy of a recording scores about 90, a 32 kbps
MP3 about 75, and another five seconds of the same recording about 40.

It also lists `fixes`: what to change in the second sound to come closer
to the first, largest first: where and in which of five bands it is too
loud or too quiet ("1.1-1.6 s, over 8 kHz: 20 dB too quiet"), hits it
misses or adds (in seconds), and whether it is too noisy or too tonal.
Writing a recording by hand: write, compare, apply the fixes, repeat.

`real.match_percent` is a second score on the realism measures above:
100 = identical, about 96 a 64 kbps Ogg copy, 50 = as alike as two
typical real recordings of one kind, each further step halving it; a
glassy copy of a sword clash or an anvil scores under 10.
`real.a_synth` and `real.b_synth` are the synthetic verdict of each
sound, kind or not.

## Reading what the engine hears

Every render answers with `listening` and `score`:

- `verdict`: good or bad, what it sounds like, the biggest problem and
  its fix. `scores`: clean, balance, harmony, rhythm, interest, overall
  (out of 10: 8+ good, 6-8 okay, under 6 bad; any "bad" problem caps
  it at 5.5). The bands are tuned to a person's own good/okay/bad
  ratings, and they are strict on effects: a bare oscillator beep
  ("plain"), one flat pitch ("static"), detuned copies or reverb on a
  short tone ("smeared"), a pitch sweep in a tiny note ("unsettled"), a boxy 250-500 Hz tone (unless a high-pass or
  band-pass keeps it out of 250-600 Hz) or an all-rumble explosion
  ("muddy") and a raw saw above 1 kHz ("harsh") are not good, however
  clean. In music, a melody with the same stop-start rhythm in every
  bar is "same_rhythm" and under 2 note starts a second is "sparse".
- `problems`: each with `kind` (clipping, click, loop_seam, too_quiet,
  too_loud, muddy, boomy, thin, harsh, hiss, dull, rough, clash,
  off_key, masking, buried, repetitive, static, mechanical, unsteady,
  ...), `what` (with times or bars) and `fix` (what to change in Hum).
- `facts`: loudness in LUFS (music about -16, effects -20 to -10 at
  their loudest), energy per band against the mids, brightness,
  noisiness, roughness, tension (how much notes rub), attack and decay,
  pitch movement, tempo, key, chords per bar, structure ("A A B A").
- `timeline`: one line per beat (or slice): a loudness meter, the notes
  heard, the chord, brightness and hits.
- `score` (from the source, exact): chords per bar, each part's range,
  loudness and main band, and issues by bar, beat and part.

Rules of thumb that the checks encode: keep melody notes on chord tones
on strong beats; below C3 use only roots and fifths; give the melody
its own octave and keep it the loudest pitched part; avoid long notes a
semitone (or a semitone plus an octave) apart; vary velocities; change
chords every bar or two and add a second section for loops over ~8 s;
fade sounds in and out (a few ms of attack and release) so they never
click. Music needs something moving (about one new sound a second or
more). Effects that sound good are layered and alive: a noise
transient for the attack, a body (tone or sub), movement (filter env,
a pitch move) and a touch of space (reverb or delay). Never put
unison/detune or reverb on a short tonal effect (they smear it: muddy,
out of tune; keep rooms for noise hits and sounds over 0.3 s); no tone
layer at 200-300 Hz under a short effect; hold a note with a pitch
sweep at least 80 ms (a sweep inside 50 ms is "unsettled"); slide
boldly (7+ semitones) or not at all ("sag"); keep vibrato slow and
shallow (fast deep vib is a "warble"); no fast 'from' drop-in on blips
("chirp": use a clean jump instead); no pitched sine sweep above 80 Hz
inside a noise hit ("boing"); hold noise hits 50 ms or more
("thin_hit"); prefer square over raw saw in short effects; keep
square and saw tones above about 300 Hz (lower they turn boxy); close
the filter on saws above 1 kHz (cut about 2-3x the pitch); give
one-note blips a pitch move (from=7 time=0.03, or a jump); explosions
need a crack at 1-5 kHz on top of the rumble; tiny blips need level
(they read quieter than the meter says).
