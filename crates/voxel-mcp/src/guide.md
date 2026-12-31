# Cubiq: guide for agents

You are driving a voxel game engine. A **project** is a folder holding one
game. A project has **worlds** (levels, maps). A world is a **generator**
(flat ground, procedural terrain, nothing) plus a journal of **edits**.

## Start here

1. `project_overview {}`: the whole project in one call: worlds (size,
   last change, entities, checkpoints), assets by kind, saved tests,
   open pins, warnings and `next` calls. No project open? It lists them.
2. `world_describe {}`: the open world in one call (see "Understanding a
   world fast"), then `world_text_map` and `render_view`.
3. `tool_help {"game": "platformer"}` (also arena, rpg, sandbox,
   collect): the dozen tools that kind of game needs, out of ~220, and
   the guide sections to read. `tool_help {"task": "what you want to
   do"}`: the few tools that matter for one job.
4. `recipe {}`: step-by-step workflows (`build_level`, `fix_pins`,
   `playtest`, `make_game`), also offered as MCP prompts.
5. Build, then prove it (`world_check`, `test_save`, `play_test_save`),
   then tell the person (`pin_add` with `capture: true`).
6. End the session with `report_make`: one page that shows the person
   what you did (see "Showing the person your work").

MCP tools not connected (a new session has not picked up `.mcp.json`
yet, or the client lost them)? Every tool also works from a shell
inside the game folder: `cubiq tool <name> '<json arguments>'` prints
the tool's answer as JSON (exit code 1 when the tool reports an error);
`cubiq tool --list` lists the tools and `cubiq tool guide` prints this
guide. Each call starts fresh: running games (`play_start`) do not carry
over between calls, so use a saved play test (`play_test_run`) or
`game_check` for play testing that way.

## Finding tools

- `tool_help {}` is the index: tool groups (start, inspect, author,
  assets, render, test, play, script, nav, audio, effects, cutscenes,
  lighting, pins, team, jobs), one line each with their tool names.
- `tool_help {"game": "sandbox"}`: where to start for a kind of game
  (platformer, arena, rpg, sandbox, collect; words like "minecraft",
  "mining", "shooter" or "quest" pick the nearest).
- `tool_help {"group": "pins"}`: one line per tool in a group.
- `tool_help {"task": "pin a comment"}`: plain words in, the most
  relevant tools, guide sections and recipes out.
- `tool_help {"tool": "edit"}`: the full description, every input
  (type, required, meaning) and an example call to start from.
- The index is built from the live tool list, so it is always current.

## Worlds of whole blocks

- `world_create` with the generator `blocks` makes a landscape of whole
  1 m blocks on whole metres (block x, y, z fills x to x + 1 and so on),
  with lakes, caves, ores and trees of blocks. `land` takes the same
  settings as `layered`; `trees`, `ores`, `sea_level_m` and `floor_m` are
  its own. Project materials work in it. Its surfaces are sealed cubes,
  so it also streams many times faster than a smooth landscape.
- In scripts: `game.set_fall_limit(0)` (blocks stay where they are),
  `game.set_movement{jump = 1.28}` (jump one block),
  `game.block_cursor`, `game.held` + `game.aim` (hold to mine; in third
  person `game.aim`'s third value is the point under the crosshair, and
  `game.aim(p, {screen = true})` the camera's own line),
  `game.block_progress` (cracks), `game.box` and `game.stamp` (one edit
  per block, seen within a frame or two), `game.hold` (the arm and what
  it holds). `script_reference` has a whole mining script.
- Over the world: `game.label` (name tags), `game.float_text` (damage
  numbers; kit/health does them with the rules prop `damage_numbers`),
  `game.beam`, `game.ring`, `game.light` (a lamp that lights the world
  round a place or an entity: lantern, torch, fireball, flash), `game.follow_effect` (effects that follow an
  entity). Bots read them in `play_state` `marks` and `play_observe`,
  each with its colour in words and as #rrggbb.
- `game.hide(id, seconds?)` / `game.show(id)` / `game.hidden(id)`: stop
  drawing a character or thing for a while (invisibility, hiding
  places). `play_state` marks it `hidden`; bots' pictures and
  `play_observe` leave it out. `{untouchable = true}` as a third argument
  lets attacks pass through it too (a burrowed boss keeps its id).
- Ambience and music: `game.loop(slot, name, {volume, pitch, fade, at, player})`
  keeps a looping sound playing in a named slot ("weather", "place",
  "music"); another name crossfades, `nil` fades out; `game.loop_to(p,
  slot, ...)` gives one player their own (a cave), `game.end_loop(slot,
  p)` brings back everyone's. Up to 32 slots for everyone plus 32 of each
  player's own. `play_state` bots list `loops`;
  `play_step` `sounds` show each change with its `slot`.
- A volume setting: `game.set_volume(p, {master = 0.8, music = 0.6,
  effects = 1, steps = 0.5})` sets how loud one player hears everything,
  the engine's own steps too, on their own machine. Sounds and loops name
  their group (`game.sound(name, pos, vol, material, "music")`,
  `game.loop(slot, name, {group = "music"})`); `game.volume(p)` reads the
  levels back, and bots see them in `play_state` `volume`.
- `game.attach(id, part, model, {scale, offset, turn})` /
  `game.detach(id, part?)` / `game.attached(id)`: weapons, helmets and
  armour on a rig's parts, seen by every player and in `play_view`
  (`"body"` for entities without a rig). `play_state` lists them under
  each entity's `attached`. `game.hold` only sets a player's own
  first-person hand, so arm a player with both.
- One model, many looks: `game.set_model(id, "person", {colors = {skin =
  "#8d5a3b", hair = "#c9a227"}})`, `game.set_colors(id, {...})` and
  `colors` in `game.attach`'s options draw one entity in other colours by
  the names its Clay model gives them (`color skin #c98b6b`, a `person`'s
  skin, hair and clothes), keeping shading and texture, with no new
  materials: write a body once, not once per skin tone, hair colour or
  team. `game.color_names(model)` lists a model's names; `play_state`
  shows each entity's `colours`.
- `game.movement_effect(id, name, {speed, jump, stun}, seconds?)`: slows,
  stuns and hastes that add up (they multiply; the same name replaces),
  unlike `game.set_movement`, whose settings replace each other.
  `game.end_movement_effect(id, name?)` ends them. `play_state` entities
  have `body` (height, width, scale, walk/run speed and jump now, the
  effects) and `size` is the body as it is now, so a giant shows as one;
  `play_observe` says `big: 5.4 m tall (x3 size)` and lists effects.
- Slow motion: `game.time_scale(0.25, {except = {cat}, fade = 0.3})`
  slows everything but the cat (focus mode); 0 stands still, up to 4 is
  faster. `only = {ids}` slows just those, `at = pos or id, radius = m`
  just a place, and `name = "pond"` keeps several at once (they
  multiply; the same name replaces; `game.time_scale(1, {fade = 0.5})`
  goes back). Falling and thrown things, walkers, players' movement (and
  their prediction), clips, a script's `tick(self, dt)` `dt`, sounds
  (lower pitch, silent below x0.05) and particles and Flare effects all
  go with it, each at the pace of its entity or place. `game.after`
  timers and `game.time()` keep the real clock. `play_state` has
  `slow_motion` and each slowed character's `body.time_scale`;
  `play_observe` says `slow motion: main: x0.25, except 12`.
- `game.biome(x, z)`: the biome's name at a place (layered and blocks
  worlds); `ground_height` gives `biome` per point too, and
  `world_describe` lists the area's `biomes` with their share and a point
  in each (to place one boss per biome).
- A failed `play_expect` check or a refused click says `the game is busy:
  ...` while a script's long job (`game.job`, `game.busy`) is running.
- `game.job(text, count, step, done?)` spreads a big job over ticks and
  shows players a progress bar; `game.busy(text, done)` /
  `game.not_busy(text?)` show one for work you spread yourself. Bots
  see `busy` in `play_state` and `game busy:` in `play_observe`, so a
  long job does not look like a frozen game.
- Biomes: the climate map of `layered` and `blocks` worlds (`land`) has
  `climate_spread` (0.5 to 4). Worlds made before it read 1, where biomes
  near the map's corners (the example's desert and tundra) almost never
  appear; the ready-made example now uses 2.5. `world_open` and
  `world_create` add a `warning:` note naming biomes that are missing or
  under 2% of the land.
- **First person, two ways.** Quick: `game.hold` puts one thing in front of
  the eyes, `game.swing(p, "slash")` (or `swing = "slash"` in `game.hold`)
  chooses how it moves, and `rig = "fp_arms"` holds a figure of your own
  there. Better for a game with weapons and skills:
  `game.set_camera({body = true}, p)` shows the character's own body from
  its eyes, so every clip, weapon (`game.attach`) and effect made for third
  person works in first person too; tune `back`, `arms` and `follow` with
  `play_view` through a bot, and give a clip that hides the view a second
  version named `<clip>_first`. Write those clips in Kata (`motion_write`),
  as for third person. To stay in view, keep the hand 1.3 to 1.6 m high
  and at least 0.5 m in front (`hand_r at=0.58,1.36,0.24` for a guard),
  hold the weapon with `hold sword hand_r ... blade`, point it with
  `sword to=`, and play it over the upper body
  (`game.play(p, "slash", {over = "belly", once = true})`) so the legs
  keep walking.
- `game.hold(p, model, nil, {scale, offset, turn})` sizes and places
  each held item; `play_view` through that bot's eyes draws it (or the
  bare arm) just as the game window does, swinging after a primary
  press, `hold_primary` or `game.swing`, so tune scale, offset and turn
  from pictures; slots show a cooldown sweep (`cooldown_until`,
  `cooldown_for`).
- kit/enemy and kit/npc hunt other kinds too: prop `targets =
  "player,pet"`.
- `play_eval`: look into the running test game's scripts. Without code it
  lists a script's variables; code sees them by name (`wave, #enemies`),
  may change them (`gold = 500`) and may call the script's functions, so
  you can go straight to wave 9 or a nearly lost game to test it.
- `play_press`: presses every button of the screens a bot is shown at a
  person's pace and lists those that fail, do nothing or only click.
- `play_profile`: where script time goes in the running test game, per
  script and handler.
- Nothing is reserved: `game.set_keys` changes the key of every control
  (walking, jump, run, the action buttons, number keys, the inventory
  and the menu key; Esc can open the game's own menu instead of
  pausing) and the built-in sounds are all replaceable (below).
- Bots mine with `play_step` `{"bot": "ana", "hold_primary": true,
  "aim_at": [x, y, z]}` and click menus with `"click": "<element id>"`
  (`"right": true`, `"shift": true`).

## Scale and coordinates

- Metres, right-handed, **y is up**. Flat worlds have their ground at
  y = 0 (or the `height` given); generated landscapes (`terrain`,
  `layered`) can lie tens to a couple of hundred metres up, so always
  ask `ground_height` (or look at the spawn point) before placing
  things. `ground_height` gives the ground under trees, not their
  leaves (`canopy` is the treetop there). In scripts `game.ground(x, z)`
  answers places asked before from memory until the world changes, and
  `game.grounds(min, max, step)` gives a whole area in one call; a
  game needs no height map of its own.
- One voxel is **0.0625 m** (6.25 cm, 16 voxels per metre). A person is
  about 1.8 m tall: 29 voxels. A door is about 1 m by 2.1 m.
- Shapes smaller than half a voxel are refused; a feature thinner than one
  voxel will not show. In `prefab_from_shapes` with `detail`, that is half
  of the prefab's own finer voxel (a 2.5 cm armour plate works at detail 4).
- Worlds are effectively unlimited; coordinates are accepted to +-100 km.
- What a player can climb: walking goes up steps of up to **0.55 m**
  by itself; a jump reaches ledges up to about **0.85 m** higher. A
  higher ledge needs steps in between (stairs of 0.25 to 0.5 m are
  comfortable). Bots in `game_check` and `nav_path` walk down drops of
  up to 3 m. These are the numbers the path finder uses too.
- Gaps: a running jump clears about **2.4 m** from edge to edge on the
  level and about 1.9 m onto a ledge 0.5 m higher (parkour courses: 1 to
  1.5 m gaps are fair). Paths mark such jumps `leap: true`. Paths keep
  the middle of the character over ground, never on the very rim of a
  ledge, and keep above a `kit/killzone`'s `below` height (falling under
  it counts as dying, not as a way down).
- Things to pick up float about 0.5 m over the ground: use
  `ground_height` for y and add 0.5. An entity inside solid ground can
  not be seen or reached; `world_describe` lists such entities in its
  notes.

## Workflow

Orient first: in a world you did not just build, start with
`world_describe` (see "Understanding a world"). `world_summary` gives the
same world as a grid of cells with placed prefabs and problems, and goes
with scenes (see "Describe a world and write whole levels as scenes").

0. In a project that already exists, call `pin_list` first: the owner's
   pins say what to work on (see "Pins: pointing at things").
1. `project_create` (or `project_open`), then `world_create` with the
   `flat` generator for hand-built levels, `terrain` for open landscapes, or
   `layered` with `places` for endless land with villages, roads, rivers and
   dungeons (see "Places in generated worlds").
2. Look before you build: `world_describe` first (see below), then
   `ground_height`, `raycast`, `region_stats`.
3. Build with `edit`: a batch of up to 1000 ops (`fill`, `carve`, `paint`,
   `replace`) with shapes (`box`, `sphere`, `cylinder`, `capsule`). A batch
   is applied whole or not at all and undone as one step, so group the
   parts of one feature (a house, a bridge) into one batch with a `label`.
4. Check the result with queries; `undo` and `redo` step through your own
   edits. Before a risky change, `checkpoint_save`; `revert` goes back to
   it (see "Experiment safely" below).

## Good practice

- Later ops win where they overlap: fill a box, then carve the rooms, then
  carve doors and windows.
- `paint` only recolours existing solid voxels: good for paths, roads, moss.
- Prefer several medium shapes over thousands of tiny ones.
- Every change is saved immediately; there is no save step.
- Calls you send at the same time may run in any order. Wait for a call's
  result before sending one that depends on it.
- After thousands of edits (`world_info` says so), `world_compact` makes
  the world fast to load and stream again. It changes no voxel, but undo
  history and checkpoints before it are gone, so finish undoing first.
- A setting a tool does not have is refused before anything happens, and
  the answer names the one it takes instead; nothing is ignored in silence.
- Errors carry a `code`, the `field` at fault and a `hint`: read them and
  correct the call rather than retrying it unchanged.

## Understanding a world fast

When you open a world you did not just build (or come back to one a person
has been editing), get the picture in three calls before changing anything:

1. `world_describe {}`: one small JSON answer (under 8 KB) with the area
   that holds anything, ground heights, a coarse grid (`heights`, `top`
   material letters, `shape`: `.` plain, `^` raised, `R` roofed, `v` dug),
   materials by volume, prefab stamps, entities by kind, project assets,
   light, who edited last, and `notes` (no spawn, a spawn in the air,
   triggers nothing listens to, missing scripts or prefabs). Fix the
   notes first. Its `next` field holds the calls to make next.
2. `world_text_map {"min": [x, z], "max": [x, z], "cell": 1}`: the area as
   text, one character per cell (at most 120 x 60): material letters
   (UPPERCASE where the top is raised: walls, roofs), entities on top (`S`
   spawn, `T` trigger, `P` prop, `@` named). `mode: "height"` shows height
   bands, `"shape"` shows rooms and overhangs, and `"side"` with `axis` and
   `at` cuts a vertical slice (floors, ceilings, caves). Read `axes` for
   which way rows and columns run. Use it to plan coordinates: cell
   (col, row) is at x = origin.x + col * cell, z = origin.z + row * cell.
3. `render_view` (or `render_map`): look at the place you will change.

`world_changes {"since": seq}` lists what anyone changed after a journal
entry: author, kind (edit, undo, redo, revert), op kinds, materials,
prefabs and box, plus a summary per author. When a person is editing in
the editor at the same time, call it before each step and keep its
`next_since`. Entities and scripts are files, not journal entries:
`world_describe` shows their current state.

## Experiment safely

Nothing you do needs to lose work. Pick the smallest safety net that fits:

- **One world, a few steps**: `undo` and `redo` (your own edits only).
- **One world, an experiment**: `checkpoint_save {"name": "walls-done",
  "note": "before trying a moat"}` first. Then build. If it is worse,
  `revert {"checkpoint": "walls-done"}` turns off every edit after it (by
  anyone). A revert deletes nothing and is itself undoable: your next
  `undo` turns the edits back on, `redo` reverts again.
  `checkpoint_list` shows each checkpoint with its note and how many edits
  came after it.
- **Compare**: `world_diff {"from": "walls-done"}` (to now) lists the edit
  batches added and removed, op kinds, materials, the changed box and
  solid voxel counts per material. `from` and `to` take a checkpoint name,
  a journal entry number or `"now"`. Use it to tell the person what an
  experiment changed.
- **Try two versions side by side**: `world_copy {"to": "level-1-moat"}`
  copies the open world (voxels, settings, entities, lighting, bookmarks);
  add `"checkpoint"` or `"upto_seq"` to branch from an earlier state, and
  `"open": true` to switch to the copy. Keep the one you like:
  `world_rename` it, and `world_delete` the other.
- **Deleting is never final**: `world_delete` moves a world to the
  project trash; `world_list` shows it under `trash` with an id, and
  `world_restore {"id": "...", "as": "new-name"}` brings it back.
- **Project-wide changes** (materials, prefabs, scripts, many worlds):
  `project_snapshot {"name": "before-rework", "note": "..."}` copies the
  whole project (not the `.voxel` caches). `project_restore {"name":
  "before-rework"}` puts it all back, after saving the current state as
  `before-restore-<n>`, so a restore can be undone too.
  `project_snapshot_list` lists them.
- **Clean up**: `project_clean {}` lists the project materials and model
  files that nothing uses; `{"apply": true, "keep": ["lava_*"]}` removes
  them. A world, prefab, script, rig or settings file that names one keeps
  it, and so does an edit that can be redone or a deleted world. A name
  that a script puts together from pieces is not seen: put it in `keep`.
  Clay models written again or deleted give back their old colours by
  themselves. A project can have 3,840 materials; from three quarters of
  that `model_write` and `project_info` say so. `{"share": true, "apply":
  true}` then also merges the colours of Clay models that look nearly the
  same, in all prefabs (models placed in a world before stay as they are).
- **Merging git branches**: two branches that each made models gave the
  same material numbers to different colours. After `git merge <branch>`
  (also in the middle of one, with `materials.toml` in conflict) call
  `project_merge {}`, or `project_merge {"path": "<folder>"}` when the
  project does not open, or run `cubiq merge-materials <folder>`. It puts
  both tables together, gives the other branch's colours free numbers and
  saves its prefabs and worlds with them. Then `git add -A` and commit. A
  prefab or world changed on both sides needs one side whole first
  (`git checkout --ours FILE` or `--theirs FILE`).

Name experiments clearly (`level-1-moat-try`, not `test2`), write a note
on each checkpoint, and tell the person which checkpoint or snapshot to
go back to if they do not like the result.

## Materials and colours

- `material_list` shows the built-in materials (grass, dirt, rock, bark,
  ...) and the project's own.
- The `figure_*` materials (skin, hair, leather, cloth and fur) are what
  the built-in people and beasts are made of. Use them, or your own, for
  characters and never the world's: a coat of `leaves` grows leaves and
  one of `roof` is laid with tiles. Changing one (`material_texture`,
  `material_strands`) changes every built-in figure that wears it.
- `material_define` makes a project material with an exact colour:
  `{"name": "lava", "color": "#ff5a1f", "emission": 0.8}`. Use the name in
  any op. Defining an existing name changes it, and every voxel using it
  recolours in every world of the project: handy for team colours or
  trying a palette.
- Give materials meaningful names (`roof_tile`, `team_red`), not colours,
  so a later recolour still reads right.
- Materials can shine (`roughness` under 0.5), be `metal` (gold, copper,
  steel), glow (`emission`, also lights up at night) and have per-voxel
  `variation` (0 plastic, 0.2 stone, higher gravel), or be `liquid`
  (swum in, never solid: see *Water*).
- See-through: `glass` is built in (clear panes for windows, solid to
  walk into). For another kind give `transparency` (0 solid, 1 clear) to
  a material: `{"name": "green_glass", "color": "#7fd08a", "roughness":
  0.05, "variation": 0, "transparency": 0.7}`. For a solid it is the
  share of light one pane lets through, whatever its thickness; for a
  liquid the share one metre lets through. The colour tints what is
  behind and the sunlight that falls through. Characters and
  `game.can_see` look through glass; shots and blasts are stopped. The
  old `window` material is solid.
  Smooth Clay models have glass too: `color glass #dfe9ea clear=0.8
  rough=0.05`, with a drink or a candle inside as a part of its own.
- Always look with
  `material_preview` (a ball and a block per material) before using one.
- **Grass, leaves and fur** are real strands, not a pattern: built-in
  `grass`, `undergrowth` and `leaves` grow them already, and
  `material_strands` gives them to any material, changes them or takes
  them away: `{"material": "bear_brown", "strands": {"kind": "fur",
  "length": 0.09, "bend": 0.8}}`. `kind` is `grass` (blades on top
  faces: lawns, wheat, reeds), `leaves` (every open face: trees, hedges,
  ivy) or `fur` (hair lying down the surface: animals, beards, rugs);
  `length` and `width` in metres, `density` (1 = usual), `bend` (0 stiff
  to 1 limp) and `tip_color` are optional. `material_define` takes the
  same `strands`. They take the material's colour, sway with the world's
  `wind` (`lighting_set`: 0 still, 1 breeze, 3 storm; `wind_heading`) and
  bend away from characters walking through. They are only a look: they
  collide with nothing, `raycast` and `ground_height` ignore them, and
  they are drawn near the camera only (14 m, 32 m on fast computers), so
  a player cannot hide in them unless a script says so. Characters get
  fur too: use the material on the model's voxels. For a mown path, paint
  the ground with a material without strands. Seen through glass or
  water, a surface shows its texture but not its strands.
- Day and night in a game: scripts set the hour with
  `game.set_time_of_day(6, 20)` (dawn, then a whole day every 20 real
  minutes) and change fog, sky and the rest with `game.set_lighting{...}`
  while the game runs (`script_reference`, "Time of day and lighting").
  A player id as the last argument changes it for that player only.
  `play_view` shows the light of that moment and `play_state` its
  `time_of_day`.
- Light belongs to each world. `lighting_set {"time": 17.5}` gives a warm
  dusk with long shadows, `{"time": 0}` a moonlit night, `{}` the classic
  afternoon. Also: `fog_m` (small = thick fog), `ambient` (sky light,
  lighter shadows), `bounce` (light reflected off the ground under
  overhangs), `exposure`, `glow`, and colour overrides. Compare times
  with `lighting_preview` from one camera before choosing.
- A drawn, anime look for smooth figures: `lighting_set {"figure_light":
  "toon"}` (or `game.set_lighting{figure_light = "toon"}` for the whole
  game) lights every smooth character in two flat tones with a clear
  edge, from a key light tied to the camera. The shadow side is a tint
  (`toon_shadow`, default `"#d5c2d5"`, a soft violet), there is no gloss
  or corner darkening, cast sunlight keeps a hard edge, and a line is
  drawn where a figure ends or one part passes in front of another
  (`outline_width` in pixels of a 1080-high picture, default 2.5, 0 = no
  line; `outline_colour`, default a dark shade of the figure's own
  colour). The voxel world, props, trees and voxel characters get the same
  look: two tones, the same tint, no gloss and a line of the same width
  where they stand in front of what is behind them (grass blades and water
  are not drawn this way). Check with `play_view` against `model_look`,
  which draws Clay's `style anime` the same way. More for fights:
  `toon_tones` (2 to 5 flat tones), `line_swell` (0 to 3: the line swells
  on the shaded side), `rim_colour` (a thin rim round figures), `ink`
  (`"ink"`: a black-and-white drawing with hatching in the shade;
  `"inverted"`: white on black) and `ink_keep` (the one colour ink keeps,
  such as a cat's orange). Smooth figures leave a soft shadow on the
  ground where they stand, smaller and fainter as they jump, so they do
  not float (`contact_shadow` 0 to 1; default 0.75 with toon, 0 with real
  light, where the sun's own shadows show it). The drawn look follows the
  time of day: warm at dusk, blue at night; a look per time of day
  (`look_save`) changes its colours further.
- What drawn figures cost: no more than in the real light. 60 pictures a
  second allow 16.7 ms for each. 20 smooth people walking in view, all
  drawn (`cubiq speed`, terrain, 2560 x 1600 on screen), take 3 ms on an
  RTX 4060 Ti under Windows. An M1 Mac takes 27 ms at full sharpness
  (1280 x 800 traced; 19 ms with nobody in view) and 14.4 ms at 0.6 of it,
  the lowest the game goes to by itself. So 20 is about the most for an M1
  in an open landscape; in a forest, which is slower to draw, plan fewer.
  `cubiq speed --scenes terrain --scales 1,0.6 --people 20` measures
  another computer, step by step, without the game's own rules.
- Named looks switch the whole picture in one tick. `look_save {"name":
  "ember", "look": {"figure_light": "toon", "toon_tones": 3, "line_swell":
  1.5, "rim_colour": "#ffb040", "sky_colour": "#401010", "fog_m": 120}}`
  saves `assets/looks/ember.json`: any lighting settings but `time`.
  Scripts switch with `game.set_look("ember")` (everybody) or
  `game.set_look("ink", {player = p})` (one player), `fade = 0.5` to
  blend over half a second (default 0: a hard cut on that tick), and
  `game.set_look(nil)` for the world's own light again. A look goes over
  the world's own lighting, so nothing of the last look is left; the time
  of day goes on. `game.look(p)` says which look is on. `look_list` shows
  them all.
- Light bounces on its own: the engine traces bounced light (a light
  cache on every preset), so walls take colour from the sunlit ground
  and each other, rooms and caves are dim unless light gets in, and
  glowing materials (`emission`) light the surfaces around them. Make an
  interior bright with openings (windows, a door, a skylight) or glowing
  lamps, not by raising `ambient`. `render_view` with `"view":
  "bounced_light"` shows only that light (no sun, no colours), which
  tells you where a room is too dark.
- An unlit closed room is dark grey, so players still find their way.
  For horror, caves and dungeons set `room_light` in `lighting_set`: `0`
  makes it truly black, with only the light that comes in through
  openings or from lamps and glowing materials; `0.2` leaves a little.
  Then place lamps and look with `render_view` from inside.
- Never paint big areas with one material: real ground is mixed. The
  `texture` op paints a pattern of several weighted materials over what is
  already solid: `"pattern": "patches"` (moss on stone, dirt in grass,
  `scale` = patch size in m), `"random"` (gravel speckle), `"layers"`
  (strata `scale` m thick), `"height"` (bottom to top of the shape) or
  `"slope"` (first material on flat ground, last on steep sides: grass on
  top, rock on cliffs). `depth` paints only the skin (metres from air),
  `only` limits it to some materials (so props stay untouched). Example:
  `{"op": "texture", "shape": {...}, "materials": [{"material": "grass"},
  {"material": "rock"}], "pattern": "slope", "depth": 1}`. Texture the
  ground before placing props on it.

## Vegetation and scatter

- The `scatter` op places many copies of prefabs (trees, rocks, bushes,
  flowers) over the ground of an area in one undo step:
  `{"op": "scatter", "prefabs": [{"prefab": "pine"}, {"prefab": "rock",
  "weight": 0.3}], "min": [x, z], "max": [x, z], "density": 3}`. Density is
  copies per 100 m²; `spacing` keeps them apart (m), `max_slope` (degrees,
  default 30) skips cliffs, `on` only uses ground of some materials,
  `heights` [low, high] a band of altitude, `turn` gives random turns and
  `sink` pushes them into the ground (m). Change `seed` for another layout.
  Check the result from above with `render_map`.

## Starter library: ready-made assets

Before building or importing anything, look in the starter library: about
130 items made by the engine itself for a fantasy village and the nature
around it, free to use, change and sell, with no credit needed.

- `library_list {}` lists everything; narrow with `kind` (prop,
  character, sound, effect), a `tag` ("tree", "container", "light",
  "pickup", "farm", "weapon", "house", "magic"...) or `search` words.
  Props show their size in metres; every item says if the game has it.
- Props (71): crates, barrels, chests, furniture, fences and a gate, lamp
  posts, a well, a market stall, a cart, a campfire, a cottage, a stone
  wall, a watchtower, a footbridge; oaks, pines, birches, autumn and dead
  trees, bushes, rocks, flowers, mushrooms, reeds, crystals; pickups and
  held things at 3 cm detail (coin, gems, key, potions, heart, apple,
  sword, shield, axe, pickaxe, lantern, book, scroll). Fronts face +x.
- Characters (14): villagers (farmer, baker, merchant), knight, guard,
  wizard, skeleton, wolf, dog, pig, sheep, cow, chicken, slime. Each is a
  rig whose idle, walk and run play by themselves, plus an action clip a
  script plays with `game.play(id, "wave" | "attack" | "cast" | "eat")`.
- Sounds (28): doors, chest, bell, pickups, level-up and win/lose
  jingles, UI clicks, sword swing and hit, bow, boom, splash, magic, heal,
  animal calls, and 4-6 s loops (fire, wind, rain, birds).
- Effects (15): fire, torch flame, chimney smoke, embers, explosion,
  magic sparkle, heal aura, level up, poof, coin sparkle, fireflies,
  falling leaves, rain, snow, hit. Steady ones run 10-20 s: a script
  starts them again to keep them going.
- `library_preview {"name": "cottage"}` shows a prop or character from
  four sides (or a sound as a picture and a WAV) without changing the
  game. Effects: add them, then `effect_preview`.
- `library_icon {"names": ["chest", "knight", "bell"], "size": 96}`
  draws item icons, the same ones the editor's Library tab shows: the
  item's own picture with a kind badge in the corner (props amber, characters
  blue, sounds purple over their waveform, effects red over a burst of
  their colours). `save: true` also writes `assets/icons/<name>.png`, ready
  for an inventory, shop or menu screen.
- `library_add {"names": ["barrel", "tree_oak", "wolf", "bell", "fire"]}`
  copies items into the game as its own files: props become prefabs (stamp
  or scatter them), characters a rig plus part prefabs (give an entity
  `rig: "wolf"`), sounds and effects project files. Their colours become
  project materials named `lib_*`; recolour one with `material_define` and
  every library item using it changes. Items already in the game are
  skipped unless `overwrite: true`. Engine updates never change a game's
  copies.
- Change a library prop like any prefab: `workshop_open {"prefab":
  "cottage"}`, edit, `workshop_save`.

## Art and sound packs from the web

Free packs (MagicaVoxel models, glTF/GLB/OBJ models, WAV/OGG sounds) fill
gaps the library leaves. The rule: **CC0 and CC-BY packs only**, unless
the person confirms another licence.

1. Unzip the pack into the project, e.g. `assets/import/nature-kit/`.
2. `pack_import {"path": "assets/import/nature-kit", "dry_run": true}`:
   the licence found in its LICENSE/readme file, the author, and every
   asset it would make (named `<prefix>_<file name>`; prefix defaults to
   the folder name). One model shipped in several formats is taken once
   (.vox, then .glb, .gltf, .obj); FBX, Blender and MP3 files are listed
   as not supported.
3. Run it again without `dry_run`. CC0 and CC-BY go ahead; the credit is
   written to `assets/credits.toml` and `CREDITS.md` (which ships with
   the game). CC-BY needs the author's name: found in the licence file or
   passed as `author`. No licence file: read the pack's web page and pass
   `licence: "CC0"` or `"CC-BY"`.
4. Non-commercial, share-alike, no-derivatives or unknown licences stop
   the import. Ask the person (non-commercial forbids selling the game);
   only if they say yes, pass `confirmed_by_person: true`.
5. Look at a few results with `prefab_preview`; 3D models without a size
   come in at the file's own size read as metres (pass `size_m` for the
   longest side otherwise).

- `credits_list` shows the credits and the CREDITS.md text: put it on a
  credits screen, because CC-BY requires players to see it.
  `credits_add` records a credit for a single file imported on its own.
- `prefab_import_vox` reads whole MagicaVoxel scenes (moved, turned and
  grouped objects; hidden objects and layers left out), uses MagicaVoxel's
  default palette when a file has none, and keeps metal, glass and glow
  settings. `separate: true` makes one prefab per object.
- `sound_import` and packs read WAV and Ogg Vorbis (.ogg) files. An Ogg
  file stays Ogg in `assets/sounds/` (several times smaller than WAV, good
  for long music); a `.wav` of the same name wins. The window reads big
  sounds (256 KB and up) on a thread of its own: a long piece starts a
  moment later instead of stopping the picture, and a loop starts as soon
  as it is read.

## Sound you can hear: Hum, the sound language

You cannot hear, so the engine gives you a sound language you can write
and ears that answer in words. Read `sound_language` once: the whole
reference plus every built-in voice (piano, pluck, pad, strings, lead,
flute, bell, organ, choir, brass, marimba, harp, bass, sub, chip,
chipbass, kick, snare, hat, openhat, clap, tom, shaker, crash, boom,
whoosh, zap, blip, growl (creatures: growls, roars), rumble). For
animals and monsters, `meant creature` (or monster, roar, growl...).

- `sound_write {"name": "theme", "source": "..."}` renders a Hum source
  (voices + bars of notes, or timed events for an effect), saves it as a
  project sound and answers how it sounds: a `verdict` (good or bad,
  what it is like, the biggest problem and its fix), `scores` out of 10
  (clean, balance, harmony, rhythm, interest, overall), `problems` with
  fixes, `facts` (loudness, tonal balance, key, tempo, chords, roughness,
  clashes, mood) and a `timeline` of the notes and chords heard per
  beat. Its `score` checks the source exactly: chords per bar, each
  part's range and loudness, and every clash, off-key note, muddy low
  chord, buried melody and pair of parts covering each other, by bar,
  beat and part. Fix the lines it names and write again until the
  verdict is good (overall 8+ with no "bad" problem; 6-8 is okay,
  under 6 bad). Effects are judged strictly: a bare oscillator beep is
  "plain", an explosion with nothing above 500 Hz is "muddy", unison
  detune or reverb on a short tone is "smeared", one flat pitch is
  "static" and a pitch sweep inside 50 ms is "unsettled" (also "sag" for timid slides, "warble" for fast deep vibrato,
  "chirp" for fast drop-ins, "boing" for pitched bodies in noise hits and
  "thin_hit" for hits under 50 ms); give hits a
  noise thump, keep short tones dry and square/saw tones above about
  300 Hz, and save reverb for noise hits and longer sounds. In music, vary
  the melody's rhythm between bars ("same_rhythm" otherwise).
  Start every source with `meant WHAT` ("meant footstep", "meant tense
  stealth"): the ears then check the sound fits its job and say
  "doesnt_fit" (bad) when it does not: a footstep that booms, a door
  that is a pure beep, a splash with a crack or thump (it rings like
  metal), a laser too short to hear fall, stealth music over 95 bpm.
  Add checks of your own on the line: `len=0.1-0.3` (seconds heard),
  `noise=0.4-1`, `low=35` (most % below 250 Hz), `moves=-24--5`
  (semitones), `tempo=60-90`. `sound_language` lists the built-in jobs.
- `sound_listen {"name": "coin"}` hears any sound the same way: Hum,
  designed, imported (WAV/OGG) or built-in; `{"source": "..."}` hears a
  draft without saving it.
  With `"meant": "sword clash"` (or a kind: blade_clash, metal_clang,
  punch, bodyfall, footstep, explosion, whoosh, fire, electricity,
  wind) it is also judged against real recordings of that kind (Hum
  sources use their `meant` line): `listening.real` says `real_like`,
  `glassy` (it rings like glass: the classic fault of hand-written hits,
  long clean sine modes from `ring:` lines over a short noise burst),
  the failing measures and, per measure, its value, its percentile among
  the real recordings and their 5th/50th/95th percentiles. A failure
  also shows as a `glassy` (bad) or `unreal` (warn) problem. Trust it
  over your own reading of the numbers: it was calibrated on 1,244 real
  recordings and fails all 7 ringing battle hits the owner rejected.
  It also says whether the sound sounds synthesized rather than
  recorded: `real.synthetic`, `real.p_synth` (0..1; synthetic at
  `synth_threshold`, 0.74, which 92% of real recordings stay under) and
  `real.synth_cues`, the measures that give it away, each with its value
  and the real recordings' 5th..95th range (`spec_line` low: a smooth,
  straight filtered-noise spectrum; `noise_still` low: noise that never
  changes; `env_resid` low: an exactly exponential decay; `sub_pure` /
  `sub_glide` high: one pure gliding sine under the hit; `periodic`
  high: a waveform that repeats exactly; `early_kurt` / `early_rough`
  low: no grit in the first 50 ms...). Then `real_like` is false and a
  `synthetic` problem (warn) says so. Its fix is to build the sound
  from real recordings (`sound_find`, Hum takes, `sound_design` words
  with a sound library), not to tweak synthesis: held out, it flags 85%
  of synthesized sounds and all 19 old synthesized battle hits, while
  Hum copies of real recordings (`sound_match`) mostly pass. A sound
  meant to sound synthetic (retro, sci-fi) needs no `meant` kind. Judge
  sounds dry and alone; in a mix the measures mean nothing.
- `sound_source {"name": "theme"}` gives a sound's Hum source to edit.
- `sound_match {"file": "refs/anvil.ogg", "save_as": "anvil"}` writes a
  real recording (WAV/OGG in the project, or a project sound by `name`)
  as exact Hum: the deep part (under about 250 Hz: kicks, sub bass,
  booms) as a `wave` written sample by sample, tone paths for what has
  pitch, `ring:` struck modes
  (damped sines) for clicks, knocks and drum hits, a noise shape per band for the rest and gain curves for the
  hits (`limit fit` when the copy is loud enough to go over full scale:
  peaks fold back keeping each moment's spectrum instead of clipping).
  You can write a ring yourself: `ring: 0:180:-12:40:90 0:410:-20:15`
  is a knock at 0 s, a 180 Hz mode at -12 dB that falls 60 dB in 40 ms,
  starting at 90 degrees, plus a fainter 410 Hz one. It says how close
  the copy
  is (0-100 over twelve measures; about 90 is as close as a 64 kbps Ogg
  copy). Use it to start from a real sound and edit the text, or to
  learn how a sound is built before writing your own.
- `sound_compare {"a": {"file": "refs/door.ogg"}, "b": {"name": "door"}}`
  measures how alike two sounds are (names, files or Hum sources): loudness, loudness
  over time, mel spectrum, timbre, brightness, roll-off, noisiness, zero
  crossings, pitch accuracy, harmony, onsets and length, each with both
  values and a score, plus `fixes`: what to change in b to come closer
  to a, in words ("1.1-1.6 s, over 8 kHz: 20 dB too quiet", "hits
  missing at 0.12, 2.43 s", "too noisy: the first is mostly clear
  tones"). To recreate a recording by hand, write Hum, compare it with
  the recording, apply the fixes, repeat. Tools for that in Hum: `band
  40 9000` (only that band is heard), `curve 0:-30 2:0 5:-6` in a voice
  (its level over the sound's time: swells and fades); for the whole
  mix `curve 0:-12 4:0`, `bright 0:-12 8:0` (brightness over time) and
  `eq low=+2 high=-3`; `real.match_percent` is the match % on the
  realism measures (100 = identical, about 96 = a 64 kbps Ogg copy,
  50 = as alike as two typical real recordings of one kind, under 10 =
  another kind or a glassy copy) with `real.differences` in words; pass
  `"meant": "punch"` to also judge b against real punches
  (`real.b_realism`); `real.a_synth` / `real.b_synth` say whether each
  sounds synthesized (`p_synth`, `synthetic`, `cues`), kind or not.
  `voice b = a:
  ...` (start from a voice defined above and change it), and `meant
  ambience` / `meant film tension`.
  If the answer has "squashed", the limiter is holding a too-loud mix
  down: lower `gain` by the dB it names.
  `sound_design` and `music_compose` also write Hum: their answer has
  the `source` and a `verdict`, so you can start from words and refine
  the text.

### Real recordings in Hum: takes and sound libraries

For realistic effects (fights, footsteps, impacts, explosions, doors),
build from real recordings, not only synthesis. A `take` in Hum is a
voice that plays a real recording, cut and shaped: `take steel =
sword-clash-03 sword-clash-07: trim 0 0.35; onset; vary 30 1` then
`at 0 steel x`. Several recordings in one take are a pool (each hit
plays the next), `vary` moves each hit a little in pitch and level,
`speed 0.8` / `semi -3` re-pitch it like tape, `reverse` turns it into a
swell, and every voice module works on it (`filter hp cut=300`, `amp`,
`pitch`, `drive`, `eq`, `reverb`, `level`, `curve`). Takes layer with
each other and with synthesized voices; see "Real recordings: takes" in
`sound_language`.

- First, if `sound_library {}` lists no library but "builtin", install
  the Cubiq sound library: `sound_library {"install": true}` (or
  `cubiq sound-install`) downloads about 11,000 real CC0 and CC-BY
  recordings (~640 MB, from the Rffsilva/Cubiq-Sounds repository) into
  `~/.voxel/sounds/cubiq-sounds`, labelled with what a listening model
  heard in each. Every game on the machine then reaches it as the
  "installed" library, and `sound_design` builds sounds from words with
  it (179 of 321 test descriptions match unseen real recordings with
  it; with only the built-in recordings, few do). `{"installed": false}`
  leaves it out of one game; install again to update.
  `CUBIQ_SOUND_PACK_DIR` moves it, `CUBIQ_SOUND_PACK_URL` installs from
  another address or a local .tar.gz.
- `sound_library {}` shows the libraries the game reaches: folders of
  recordings with an index (id, licence, author, length, tags and
  measures of every WAV/OGG/FLAC). `{"add": "/path/to/recordings"}`
  indexes a folder (an `index.tsv` there with columns path, licence,
  author, source, tags gives each file its licence) and lists it in the
  game's `sound_library.toml`; `{"index": "...", "index_file": "..."}`
  refreshes an index (only new or changed files are measured) and can
  keep it outside a shared folder. A machine-wide library is set with
  the `CUBIQ_SOUND_LIBRARY` environment variable (folders, like PATH);
  `cubiq sound-index FOLDER` indexes from the command line. The game's
  own files in `assets/sounds` are takes too, by path (`take d =
  sfx/door.ogg`), and `builtin/...` are the engine's own recordings.
- `sound_find {"words": "sword clash"}` lists the best recordings: id
  (write it in a take), licence and author, length, tags and a short
  description from measures ("0.80 s, sharp attack (5 ms), rings
  0.22 s, bright (7.4 kHz), noisy, little low end"). `max_seconds`
  leaves out long ones. You cannot hear them: pick by the words and the
  measures, write the take, then read the verdict.
- `sound_write` renders takes like any Hum and answers with `takes`:
  each recording used, its cut, licence and author. CC-BY recordings are
  credited in `CREDITS.md` automatically (it ships with the packaged
  game: put it on a credits screen); recordings with any other or no
  known licence are refused until a person confirms them (`credits_add`
  with `confirmed_by_person`). `variants: 4` also writes `NAME_1`...
  with other `seed`s (other recordings of each pool, other small
  variations): the game plays them in turn, so a sound heard often never
  repeats exactly.
- `sound_design {"name": "clash", "words": "sword clash"}` builds from
  real recordings when the game has a library (`made_from:
  "recordings"`), the way foley is made: a sword clash is a short steel
  impact, a slower steel under it and a little body (cut short: real
  clashes fall away in 0.07-0.22 s); a punch is a body and a low thump;
  also slaps, stabs, stones dropped, falls in mud or on gravel, metal hits, explosions, guns, whooshes, landings,
  footsteps (the surface from your words), runs, bone and other breaks,
  zaps and fire. Generic recipes cover doors (knock, slam, creak),
  glass, bells, water (splash, pour, drip, waves), weather (rain,
  thunder, wind), wood, animals, vehicles, voices and crowds, machines,
  cloth and paper, scrapes, small things (coins, keys, chains), pops,
  food and drink (eating, slurping, sizzling, fizzing), hisses and
  whistles (steam, air, a kettle), the body (a heartbeat), ball games
  (bouncing, bowling, tennis, golf, baseball), writing and scratching (a pencil, a record) and
  strings (a bow string released):
  they take the 1-3 recordings whose names, tags or folders match your
  words, or that a listening model heard as what the words name, and
  shape them lightly. The recipe is the one whose words weigh most,
  stemmed ("falls" is "fall", "knocked" is "knock"): a word that names
  the thing outweighs a broad one, so "metal pipe hit" is a metal hit
  and "blade cuts through cloth" is cloth, not a punch or a clash.
  Libraries whose index has the columns `yamnet_top3` (`class:score;...`,
  AudioSet class names a listening model heard), `synth_p` and
  `recorded` (also read from a library's `index.tsv`) are searched by
  sound too: recordings heard as what the words name come first, and
  recordings before designed or synthesized sounds; `sound_find` shows
  `classes`, `synth_p` and `recorded`. The classes come from a table of
  everyday words ("rooster" is "Chicken, rooster" and "Crowing", "tap
  running" is "Water tap, faucet") and from the AudioSet class names
  your words say ("person coughing" is "Cough", "toilet flush" is
  "Toilet flush", "fire alarm" is "Fire alarm" before "Fire"; music
  genres never count). Each word counts: a recording heard as both
  "glass" and "breaking" beats a glass clink. For the layer that carries
  your words, being heard as what they name weighs more than the file's
  name. Some layers only play recordings named, tagged or filed as the
  thing (a punch, a slap, mud, gravel, bone, a tennis ball), when the
  library has one, so name your own recordings for what they are. A sound that goes on (rain, fire, a crowd, an engine, typing, or
  steps in the plural: "footsteps", "walking") takes about 4 s of a
  longer recording; a single hit stays short. Up to 12 versions are
  rendered and judged: each of the best recordings (by what it was heard
  as, and by name) leading, the first two layers, and the lead layer
  alone (everyday sounds are often best as one well-chosen recording);
  realism for the kind, p_synth and how strongly the lead recording was
  heard as the words decide. That last one is what the library's index
  says about the source file (the engine has no listening model of its
  own), not a hearing of the rendered mix. The best is kept and
  `candidates` lists them all with their scores (the chosen one marked,
  also said in `used`); about 1-2 s per sound. When nothing in
  the library fits, `sound_design` says so (an error naming what was
  searched: words and classes) and points to `sound_find`,
  `sound_library` and `synth: true`; it only synthesizes by itself when
  the words are abstract (a UI beep, a coin, a power-up, a laser,
  magic). The answer has the Hum `source` (takes and
  their `at` lines: change any of it with `sound_write`), the `layers`
  (what each looked for and found) and the `takes` with licences, and
  `real`: the realism judge's verdict on the result for the recipe's
  kind (a clash as `blade_clash`, a landing as `bodyfall`, a zap as
  `electricity`; also punch, explosion, whoosh, footstep, fire), with
  `real_like`, `glassy`, `synthetic` / `p_synth` and the failing
  measures (also added to `verdict`). With no library, or `synth: true`,
  it synthesizes as before; words that name a real kind then also get
  `real`, which usually says `synthetic`.
- A packaged game ships the rendered WAV of sounds made from takes (the
  library stays on your machine).

A tiny example (a coin): `tempo 300` / `voice c = chip` /
`c: | (B5 E6) - - . |`. A loop: `tempo 96`, `key A minor`, `loop`,
voices `pad`, `bass`, `flute`, `kick`, `hat`, and parts like
`pad vol=-6: | {Am} | {F} | {C} | {G} |`.

## Movement you can see: Kata, the animation language

You cannot watch an animation, so the engine gives you a movement
language you can write and eyes that answer in words. Read
`motion_language` once: the whole reference and every ready movement
(idle, walk, run, sneak, march, limp, crawl, jump, kicks, punches, slash,
throw, wave, bow, cheer, sports, dances, cartwheel, flips, climbing, falls,
a dog's gaits, a bird, a snake, an insect...).

- `motion_write {"name": "my-kick", "source": "..."}` plays the source,
  saves it as a clip of a rig (default the built-in "human", a person
  with elbows, knees, wrists and ankles) and says what it looks like: a
  verdict, what real movement it resembles, each problem with its fix
  (feet that slide, limbs past their limits, off balance, falling at the
  wrong speed, stiff parts), facts (speeds, jump height, turns, steps),
  a timeline in words and stick figures in text. Change the lines it names
  and write again until it says good. The source stays in
  `assets/motions/<rig>/<name>.kata`, so a wolf's `walk` and the player's
  are two files; `base wolf/walk` starts from the wolf's.
- The easy start: `base front_kick` as the first line starts from a ready
  movement; then change its `speed`, `mirror` it, or add beats. Alone, it
  puts the ready movement on the rig as it is: "human" and the
  other built-in people come with idle, walk, run, sprint, jump and fall
  only.
- Say what it is for with `meant kick`: it is then checked against real
  kicks (how fast, how high, how it stands).
- Play it: `game.rig(id, "human")` then `game.play(id, "my-kick")`
  (`game.clips(id)` lists a rig's clips with their seconds). To
  strike, cast or drink on the run, play it on part of the body only:
  `game.play(id, "slash", {over = "torso", once = true})`; the legs go on
  walking, running or jumping by themselves, and it fades out at its end.
  `speed = 0.5` plays it half as fast, `from = 0.3` begins inside it, and
  `game.play_speed(id, 0)` holds what a script plays (hit-stop, a wind-up
  as long as the spell) until `game.play_speed(id, 1)`; play_observe says
  "held at 0.3 s" and play_view shows that pose.
  A clip knows nothing of where the bowl or the foe really is:
  `game.reach(id, "paw_fr", mug)` after `game.play` bends the limb so that
  it lands on the mug on the clip's event `hit` (or says how many metres
  it falls short), `game.look_at(id, "head", who)` turns the head and
  follows, `game.feet(id, true)` puts the feet on stairs and slopes. All
  three show in play_view and are named by play_observe.
  Looks while it moves: `game.set_model(id, "cat_fight")` draws it in
  another body with the same part names (a second `model_write`) without
  the pose jumping, `{parts = {"eyes", "mouth"}}` takes only a face from
  a model, `game.bend(id, "jaw", {turn = {0, 0, -20}})` blends one part,
  `game.smear(id, {by = 1.6})` stretches for a picture or two and
  `game.drawn(id, 12)` holds each drawing, as in hand-drawn films. All in
  the scripting reference (script_api) and shown by play_view.
  A move made from a loop (`base run`) that should play one time only
  says `once`. A
  clip named idle, walk, run, sprint, jump or fall is played for
  characters by itself, and in water swim, tread_water, swim_under,
  swim_down and swim_up. A looping walk or run written in Kata knows its
  `speed` (m/s): the engine plays it faster or slower with the character
  so that the feet do not slide, and goes over to `run` at about twice
  the walk's speed. Set `speed` on a clip you make by hand to get the
  same (`motion_look` then judges its feet as in the game: going ahead at
  that speed). Feet that creep a little while they stand are held still in
  the clip.
- Moments in a movement: `event 0.5 hit hand_r` in the source (a part of
  the body or a held thing after the name is optional), or a stretch
  `event 0.3-0.48 trail sword`. Scripts hear of them on the tick they
  happen: `game.on("clip_event", function(id, name, part, clip) ... end)`.
  Deal the damage there, so that it always lands with the picture.
- Start from a real one: `motion_design {"words": "sneaks along quietly",
  "loop_seconds": [0.8, 2], "save_as": "sneak"}` finds the movement among
  1,777 recordings of people and the 354 ready moves (sports, work,
  kitchen, care, crafts, games, music, dances, fights), and saves it as Kata for the standard
  person: `base cmu/139_32`, to which you add your own beats (keep the
  real legs and breathing, change what the hands do). `from` says whose
  recording it is: all may be used in any product; those with ids
  `100style/...` must be named in the credits. Say what the body does. `found` lists the
  others with how well each fits; take one with `"take": "cmu/139_32"`,
  a part of it with `from` and `to`. Name the deed and the
  thing ("pushes a car", "slices an onion"): both count, and words like
  make, use, put or get count hardly at all. If nothing fits it says so
  and names the nearest: write that one with `motion_write`. Of movements that fit
  the words alike, the first is the one a judge that watched people in
  hundreds of thousands of real film clips takes for it by the movement
  alone.
- Does it move like a person? `seen.real` in every report compares the
  movement with real people in videos: `score` 50 is the middle of real
  recordings, under 10 something looks off, and `stretches` says when
  (limbs that do not bend, arms out of step, even glides between poses,
  jumps). Drawn fights are exaggerated on purpose and score low.
- Write only the poses that matter and add the line `life 1`: a net that
  learned from recorded people adds what they do between and beside the
  poses, and keeps hands and standing feet where you put them. Real
  movements written as key poses fall from 60 to 5 of 100 in `seen.real`;
  this brings most of it back. `life 0.5` adds half.
- Anime fights: write `style anime` and read "Drawn fights" in
  `motion_language`. Poses held long and snapped between, `freeze` for the
  stop on a hit, `tempo` for slow motion; the eyes then check that every
  blow is announced, fast, held and big instead of comparing it with real
  people. Ready ones (all start and end in `fight_stance`, so they chain):
  strikes, dashes, launchers, air moves, sword cuts, beams, power-ups,
  blocks, and what the one who is hit does (`hit_head`, `knockback`,
  `skid_stop`, `launched`, `air_hit_down`, `wall_hit`, `get_up_flip`).
- Every built-in person ("player", "person_blue"..., the library's
  knight, villagers, wizard) has the same joints: elbows, wrists, knees,
  ankles and a back that bends. A rig file a project copied earlier
  keeps its six stiff parts and its clips. Delete
  `assets/rigs/player.toml` (its own clips go with it, so save them
  first) or add the library character again to get the joints.
- Two or more fighters: `motion_together {"fighters": [{"name": "a",
  "source": ...}, {"name": "b", "source": ..., "at": [1.6, 0], "face": 180}],
  "shared": "freeze 0.42 0.1", "save_as": "clash"}`. `hand_r on=b.head`
  puts a fist on the other's body; the answer says for each blow whether
  it lands or by how much it misses, who stands in whom, and saves the
  clips `clash-a` and `clash-b`. In the game, put the two where they
  start and play both clips on one tick.
- A sword, staff or torch in the hand: `hold sword hand_r length=0.75
  blade`, then in the poses `sword to=front+up edge=down` (or a direction
  `to=1,0.2,0`, or `aim=` at a place). The engine works out wrist, forearm
  and elbow; `grip hand_l sword at=-0.15` puts the other hand on it too.
  The report's `held` says where it points, how fast the tip goes and if
  the edge leads, and `play_it` has the `game.attach` line that puts your
  model in the hand exactly so (name the thing like your prefab); look
  at it with `rig_preview` and `carry`. Ready ones: `sword_cut`, `sword_slash`,
  `sword_thrust`, `staff_strike`.
- Another rig: `"rig": "player"`. Parts are matched by name; joints a rig
  does not have are folded into the ones it has, and the answer lists
  what was left out. A dog's movements fit any animal with the same part
  names (`arm_l`, `elbow_l`, `hand_l` are its front leg), from a cat to a
  horse: paws, belly and tail stay over the floor.
- `motion_look` gives the same report for anything that moves: a
  movement, a draft `source`, a clip of any rig (`{"rig": "player",
  "clip": "walk", "meant": "walk"}`, also ones made with `clip_save`), or
  a BVH motion capture file in the project.
- `motion_match {"file": "refs/walk.bvh", "loop_seconds": [0.8, 1.5],
  "onto_height": 1.75, "save_as": "walk"}` writes a real recording as
  Kata and says how close it is (0-100 over twelve measures; 97 and up is
  under 2 mm). `within_mm: 30` gives a short sketch to edit. A take starts
  at the origin facing forward; `keep_place: true` leaves it where it
  stood in its scene (two people recorded together).
- `motion_from_video {"file": "refs/dance.json", "onto_height": 1.75,
  "save_as": "dance"}` starts a movement from a flat video. The file holds
  where the person's joints are in each picture, as any pose program
  writes them (`coco`, `openpose`, `mediapipe`) or as you marked them;
  `motion_language`, "From a flat video", shows it. The engine finds the
  third dimension, keeps standing feet still and says in `unsure` where it
  had to guess how far away a joint is: look at the video there and add
  `hints` (`{"t": 2.0, "joint": "hand_r", "nearer_than": "chest"}`). It
  does not find the joints in the video itself. A program that does, tried
  with this (Python; `pip install mediapipe`, and the model from
  `storage.googleapis.com/mediapipe-models/pose_landmarker/pose_landmarker_heavy/float16/latest/pose_landmarker_heavy.task`):

      import sys, json, cv2, mediapipe as mp
      from mediapipe.tasks.python import vision, BaseOptions
      find = vision.PoseLandmarker.create_from_options(vision.PoseLandmarkerOptions(
          base_options=BaseOptions(model_asset_path="pose_landmarker_heavy.task"),
          running_mode=vision.RunningMode.VIDEO))
      video = cv2.VideoCapture(sys.argv[1]); fps = video.get(cv2.CAP_PROP_FPS)
      frames = []
      while (got := video.read())[0]:
          h, w = got[1].shape[:2]
          image = mp.Image(image_format=mp.ImageFormat.SRGB, data=cv2.cvtColor(got[1], cv2.COLOR_BGR2RGB))
          body = find.detect_for_video(image, int(len(frames) * 1000 / fps)).pose_landmarks
          frames.append([[p.x * w, p.y * h, p.visibility] for p in body[0]] if body else None)
      json.dump({"size": [w, h], "fps": fps, "joints": "mediapipe", "frames": frames}, open(sys.argv[2], "w"))
- `motion_compare {"a": {"file": "refs/kick.bvh"}, "b": {"name":
  "my-kick"}}` measures how alike two movements are.
- `motion_source` gives the Kata of a movement; `motion_delete` removes
  one of the project's.
- What a person thinks of it: `review_open` with the rig and clip (below).

## Let people judge: reviews of sounds and animations

Your own checks (`sound_listen`, `rig_preview`) find mistakes; only a
person can say that a sword sounds like a crystal glass or a kick has no
weight. A review puts a set of sounds and animations on one page. The
person plays each one, scores it from 1 to 10, picks tags and writes a
note, and you read the answers as data.

1. Make the things and fix what your own checks find.
2. `review_open {"name": "combat", "items": [...]}`. Each item says what
   it is `meant` to be ("sword hitting a wooden shield"): without that
   people cannot judge. `show` holds what to play:
   - `{"sound": "clang"}`, a file in the project (`{"file":
     "refs/kick.webm"}`: wav, ogg, mp4, webm, gif, png, jpg) or a Hum
     `{"source": "..."}`;
   - `{"rig": "player", "clip": "kick", "sound": "thud", "sound_at_s":
     0.42}`: the figure moves in 3D, the person turns it and slows it
     down, and the sound lands with the hit;
   - 2 to 4 of them, each with a `label`: the person also picks the best.
   `original` (a real recording or movement) plays next to a copy on the
   same clock, and the page also asks if the copy is the same, close,
   different or better. Use it only for a copy of that very thing, not for
   another of its kind. 10 to 20 items is a comfortable sitting. Offer
   your own words with `problem_tags` and `praise_tags`, ask your own
   `question`, or set another `scale` (3 to 10).
3. Give the person the `url`. It works at the computer the engine runs
   on; `open_browser: true` opens it there, `phone: true` adds an address
   for a phone on the same Wi-Fi. A person somewhere else gets the page
   as one file (`page_file`), presses "Copy my answers" and pastes them
   to you: `review_rate {"name": "combat", "pasted": "..."}`. If they
   just tell you what they think, record it with `review_rate` and
   `answers`; never record a guess of your own. A person can also open
   the newest review without you: `cubiq review <project>`. Do that too
   after `cubiq tool review_open`, whose own address ends with the call.
4. `review_read {"name": "combat", "wait_s": 50}`: a summary, then the
   items, bad first, each with the score, the rating it stands for (of 10:
   8 and up good, 5 to 7 okay, below that bad), tags, note, picked version
   and `do_next` (what each tag usually means and what to change). The note
   says more than the tags. `ears_wrong` marks sounds where the engine's
   ears and the person disagree: the person is right. `changed_since`
   means you changed the thing after it was judged.
5. Fix the bad and okay ones and call `review_open` with the same name
   and ids: the next round shows the person what they said last time, and
   `before` lets you see whether it got better.

The score is for the version they picked. How close it is to an original
is a separate answer, `next_to_original`: a move can be different and
still a 10.

`review_list` shows every review and the people's taste over all rounds:
what they praise, what they turn down and their notes. Read it before you
make new sounds or moves. Answers live in the project under `reviews/`
(commit them; packaged games leave them out).

## Assets from words: sound effects, music and models

When nothing in the library fits and there is no pack, make the asset
from a few words. Each tool saves into the project, and answers with the
exact settings it used and a description in numbers and text, because you
cannot hear and may not see. Same words and seed give the same asset;
another `seed` gives a variation. `model_kinds` lists what each knows.

- `sound_design {"name": "pickup", "words": "short high retro coin"}`:
  a sound effect (coin, powerup, jump, land, hit, explosion, laser, blip,
  door, magic, alarm, step, splash, win, lose; changed by high, low,
  short, long, soft, loud, bright, dark, metallic, wobbly, echo, rising,
  falling, retro, smooth). To change one thing, pass the returned
  `params` back with that field changed (`"overwrite": true`). Scripts
  play it with `game.sound("pickup", pos)`.
- `music_compose {"name": "theme", "words": "calm village"}`: a looping
  tune (add `"seconds": 45` for another length, 4 to 60; moods happy, calm, heroic, sad, tense, spooky, action,
  mystery; fast, slow, soft, loud, retro, smooth, no drums, drums only,
  short, long, "in D"). The answer lists the key, tempo, chords per bar
  and melody notes, and `play_it` is the Luau that loops it for every
  player. Different places can have different tunes: one per mood.
- `model_design {"name": "pine1", "words": "big snowy pine"}`: a prefab
  (tree, pine, palm, bush, cactus, mushroom, rock, crystal, house, tower,
  well, crate, barrel, chest, lamp, fence, creature, coin; tiny, small,
  big, huge; tall, squat; snowy, golden, stone, mossy, brick, wooden,
  red, blue, orange, dark, sandy, glowing; "red roof" colours that part).
  `spec.materials` sets any part to any material, including the
  project's own (`material_define`). The answer has the shapes: change
  one and build it with `prefab_from_shapes`. Look with `prefab_preview`
  before placing it; make a few seeds for a forest that is not all one
  tree.

## A smooth, dressed person in the game

- `person_save {"name": "ronin", "person": {...}}` saves
  `assets/people/ronin.json`: `body` (words as
  after `person` in Clay: `model_language {"example": "person"}`), `skin`, `eyes`,
  `hair_colour`, `lips`, `brows`, `stubble`, `hair` and `wear`, a list of
  clothes from the skin outward (also `plate` with `on`, `helmet`, `gloves`,
  and a `print`), `hand_l` and `hand_r` (`"fist"`, `"point thumb=0"`).
  `person_file` shows the saved ones.
  Muscles show from `athletic` (or `muscle=0.6`) up and most on `strong`
  men with little fat; `hair` `bob` and `long` are parted in the middle and
  hang, the others are short or tied. Look at a face with
  `rig_preview {"part": "head", "zoom": 4}`.
- `things` are stiff objects made of Clay text (`{"on": "pole_r", "clay":
  "..."}`): a hat on `head`, a sword or a pole on a rig part whose parent is
  a hand. The fist closes round what it holds, along the way the thing
  points at rest, and the second hand joins it when the clip brings it
  near. Give a pole's track `pos` keys and it slides through the hand.
- Put `"smooth": "ronin"` in a rig with `rig_save`. Every entity with that
  rig is then drawn as this person instead of the rig's voxel parts (a
  smooth Clay model is named `"clay/NAME"` there instead), moved
  by the same clips. Scripts change nothing: `game.rig`, `game.play` and
  `game.attach` work as before.
- The parts stay as the simple figure underneath: hits, carried things and
  what AI players sense go by them. Name them as Kata's joints, with
  pivots close to the person's, so both bodies stay together.
- Several rigs may share one person, for example one rig per fighting
  style.

## Models you can write: Clay, the 3D model language

You make 3D models as text and see them as words and pictures. A request
such as "a demon with 6 wings and 3 arms" becomes a few lines that say
exactly that, and the engine counts whether it is so.

- `model_language` is the whole language: read it once before writing.
  Named parts with joints, plain shapes that blend, cut and paint each
  other, 20 art styles, ready-made bodies, wings, horns, hands, weapons,
  trees. `{"example": "dragon"}` gives a whole model's text to learn from.
- `model_write {"name": "demon", "source": "..."}` builds the text and
  saves it (`assets/clay/demon.clay`), a prefab `demon` with its own
  materials, and a rig `demon` when it has joints. It answers with a
  picture from four sides and a `report`. Always write
  `meant wing=6 arm=3` for everything the request counts, and fix every
  `WRONG` line first; then `floating`, `hidden`, `clash` and `thin`;
  then look at the picture for taste.
- Do not stop at the first good picture. After each `model_look` write down
  the three worst things a strict judge would say (puffy, plain back, stiff,
  toy-like, blotchy) and fix those, five rounds or more for a model that
  people see close by; if the idea or the silhouette is weak, begin again.
  This is worth more than any single feature: the same 15 descriptions,
  written with two rounds and then again with five to seven and the small
  parts below, went from about 1 to about 8 wins against good models made by
  people. `rivets hatch vent latch pull knob lamp_round panel key_band glyph`
  are small parts for that; `pickup_truck`, `helicopter` and `robot_soldier`
  among the examples show the detail that is needed.
- Write a model as often as you like: a new version recolours the
  materials only the old one used, shares shades that other models already
  have, and removes the parts, colours and model files left over. Whatever
  a world (also undone or deleted), script or other model still uses keeps
  its look. Take a colour you set by hand on such a material as lost when
  the model is written again, unless you gave it a description of your own.
- `model_look {"name": "demon", "part": "head"}` looks closer without
  saving; `"fine": true` shows pores, veins and scratches up close (a
  realistic model needs several rounds: see `demon_real` and `man` in the examples,
  and `raise` and `dent` in the language); `"style": "stone"` tries
  another style; `"file":
  "assets/import/fox.glb"` studies a model file the same way.
- A realistic human is never sculpted: the line
  `person woman athletic age=30 height=1.68` starts from one real human
  base, with a face, hands and Kata's joints as parts to dress.
  `model_language {"example": "person"}` lists its words (about 190 changes
  such as `nose_width`, `lips`, `hand_size`), `ranger` is a whole text. A
  body real adults do not have is refused, with the measure that is off.
  Armour that fits (`wear plate chest`), printed cloth, fists and things
  held in them (`part staff in hand_r`), `pose sit`, smiles and busts are
  words too: see "Real people" in the language. Nobody has to stand like a
  doll: `pose relaxed` (or walk heroic ready strike lunge crouch kneel cheer folded on_hip ride), `reach hand_r
  at=...`, `aim hand_r at=...` for a held sword or gun and `grab sword with
  hand_l` for the second hand.
- A real animal is never sculpted either: the line
  `animal tiger height=0.95 pose=walk` puts one in with its coat, eyes and
  joints as parts (over 50 kinds: cats, dogs, horses, cattle, deer, bears,
  birds, reptiles, frogs, crabs, fish, sharks, whales, a sea turtle, an
  octopus). Numbers bend it (`leg neck bulk head ear tail`...),
  so one kind makes many, toys too; `pose=sit`, `run` and `upright` (a
  statue) are words, `turn_tail=50` or `turn_jaw=-20` turns a joint further,
  `coat=black` changes the fur, `collar=NAME` puts a collar on.
  `model_language {"example": "animal"}` lists kinds, poses and numbers, and
  shows how to write a kind of your own.
- Everyday things, weapons, furniture, statues and rocks start from real ones:
  the line `real sofa_02 height=0.8 color=#6a2f22` puts one of about 2,100
  free scans and models (furniture, tools, weapons, cars, trains, ships) in, smooth with its picture or in voxels. It is a
  shape like any other: resize it, recolour it (`keep=0.5` leaves half its own
  colours), take one `piece=` of it, cut, paint and build on it.
  `model_language {"example": "real"}` lists them all, and
  `{"example": "real old wooden chair"}` finds the nearest to some words. Look
  there before you write an object from shapes.
- Seeds, roe, beads or stones are packed into a shape without touching:
  `room pulp apart=0.008` with shapes and `end`, then `ball ... over=pulp`.
- More people in one model, such as a statue group or two who hold hands,
  stand in blocks `figure NAME at=... ` ... `end`, each with a `person`,
  clothes, parts and a pose. They stand still; people who move are models
  of their own.
- Also in the language: `text "FIRST AID"` for letters, `wrap=0.03` to bend a
  label (text, plates, lines, a whole `def`) around a bottle, `loft` for blades and
  hulls, `surface=wood`, `planks`, `marble`, `knit`, `wicker`, `feathers`, `bark`,
  `driftwood`, `rock`, `layers`, `husk` and `rings` (a root), `stone` for
  broken rocks that are never alike (`use rock_pile` for a heap), a layer of
  wear over everything (`weather old amount=0.4`, `weather rust amount=0.5
  only=steel`: one line with nothing but an amount looks best,
  also dirt, stains, edges, scratches, fade, drips, moss, dust), and a
  colour with `clear=0.7` for glass, water and wings (see-through voxels in
  the game). `line` and `seam` lay thin trim and panel gaps on the skin,
  `inlay` sets panes, lamps and badges into it, `along=` stands copies on a
  curve and `path NAME helix` winds one (stairs, springs).
  `part car1 is=car kind=saloon paint=red` is a whole car (sports saloon
  wagon van offroad, every measure can be changed), `is=sports_car`
  a finer coupe, `use modern_gun kind=rifle sight=scope suppressor=1`,
  `use bolt_rifle`, `use lever_rifle` and `use office_chair kind=task` finished
  modern things with settings; so are `use roadster`, `use armoured_vehicle
  kind=battle_tank|carrier|scout`, `part m is=robot kind=heavy|trooper|worker
  pose=guard`, `use tree_frog`, `use ornate_armour` with `wing_plates` and
  `stepped_plinth` (a gilded winged warrior) and `use totem_block` (carved
  stone, with `carved_head`, `carved_figure`, `headdress`), and what they are
  made of (`tank_track`, `ram`, `hose`, `robot_hand`). `camo=woodland` goes on
  any shape, part, piece or colour; `carve=0.003 fill=#1a120a` on a `line` or
  `inlay` engraves it; `cut ... depth=0.02` makes a recess with a flat floor;
  `strands=3` or `plait` make a tube a rope; `weather antique` gives old gold
  and armour dark hollows and bright edges. `scroll` and `vine` are
  ironwork and gold ornament, `inlay use NAME` lays a drawing of yours onto a
  bent skin, `line ... taper=0.05 forks=5` draws cracks and lightning,
  `open=0.004` makes a tube a pipe and `surface=corrugated` sheet metal. Chrome is
  `metal=1 rough=0.05`, car paint `rough=0.1`. The report names shapes that
  are `buried` and strokes that touch nothing (`misses`).
- Dress a person in the same text: `skin #c99474 freckles=0.5`,
  `eyes #4f6b3c`, `hair ponytail #5a2f1a length=0.3`, and a `wear` line for
  each piece in the order it is put on (`wear trousers #4a4438`,
  `wear top #35503a neck=high`, `wear skirt ...`; also dress, heels, flats,
  sandals, hood, vest, backpack, cape, and `seams=` on a tight suit; cloth
  takes `camo=woodland`, stripes, spots). `use tack` saddles an `animal horse`. Make-up, partings, fringes and
  waves are words there too. Armour, hats and swords
  are ordinary shapes in parts on the joints. With `output smooth`,
  `model_write` saves who it is as `assets/people/<name>.json` and the
  rig's `smooth` names it; the text stays the source, so change the text,
  not that file. As voxels it wears the same clothes in cubes.
  A bent knee or shoulder shows cloth, not skin, and a shirt and trousers
  meet in one line that stays put in every movement. A person saved by
  engine 0.16 or older gets that when `model_write` saves its text again.
- Voxels or smooth is the game's choice, made once: `project_look`
  `{"look": "voxels"}` (the usual: everything, characters too, people
  `blocky`), `"blocky"` or `"lifelike"` (voxels too, saying how people are
  drawn: see next),
  `"smooth_characters"` (people and creatures smooth, things voxels) or
  `"smooth"` (things too). The world is always voxels. It also changes the
  models there are. A line in one model's text goes before it.
- A `person` in voxels is `blocky` unless you say `lifelike` (a real body
  cut into small cubes). `blocky` is the style of the built-in and library
  people too: plain boxes, about five and a half heads tall, a simple face
  that reads from far away, flat colours, clothes that end in one
  straight line, in cubes of 1.6 cm. Say it for the game with `project_look`,
  or in one text with `output voxels blocky` or `output voxels lifelike`. The
  text is the same for both: `person` (height, build, `smile`, `open`),
  `skin`, `eyes`, `hair` and `wear` say who it is. Hats, swords and armour on
  the joints (your own shapes or `use knight_armour`) are fitted to it, and
  what of the body or its clothes would stick out through a plate is taken
  away; `lifelike` lets cloth through. `blocky` ignores `detail`. Joints have the same
  names, so `motion_write` and scripts work as they are. After a change
  between the two write a character's movements again, for its arms and legs
  have other lengths. A person saved by engine 0.16 or older stays lifelike
  until its text is saved again. Smooth models are the realistic ones.
- Voxels are tidied: paint, holes and copies too close together lose some,
  small paint and strings get whole voxels, shades run together, lone specks
  go, eyes and brows stay. So let what matters be a voxel wide or more and
  stand two apart; letters need `height` of 4 voxels to be read, 7 to look
  good. `output voxels clean=0.5` tidies less, `clean=0` not at all, and
  `colours=12` allows only so many colours.
- `output smooth` in the text also saves the model as one smooth skin that
  bends at its joints (`assets/clay/ranger.glb`, with coarser copies);
  `output voxels` keeps to voxels. The text is the same for
  both. The game then draws it smooth: `model_write` puts
  `"smooth": "clay/ranger"` in the rig, and every entity with that rig, in
  play, `rig_preview` and `play_view`, is the smooth model moved by the
  same clips. Scripts change nothing. The rig's voxel parts stay
  underneath for hits and carried things; take `smooth` out with
  `rig_save` to see them again. A thing without joints (a sword, a cup)
  is drawn smooth wherever an entity shows or carries it; stamped into the
  world it is voxels. Use it for what moves and is seen up close, not for
  hundreds of props: at most 256 smooth figures are drawn at once.
  They show small marks of use by themselves (grit, dirt in corners, rubbed
  edges, more on dull colours than on polish); `style plain patina=0` makes a
  thing spotless, `patina=1.5` older.
  Pictures on smooth models are sized by what they are (people 2048 dots,
  things up to 2.5 m 1024, larger ones 2048); `output smooth size=512
  faces=6000` chooses smaller (a 2048 picture costs about 60 MB while
  drawn, 1024 a quarter). The files keep weights and picture places in
  small numbers and the colour as a JPEG when that is smaller.
  A model too big for its detail says its size in voxels and what to
  change.
- Trees, grass, petals, crowds: `branches` grows a tree, and one line with
  `copies=2000 over=twigs` or `over=8,0,8 round land` strews things over
  twigs or ground (see `{"example": "cherry"}`).
- `model_typical {"what": "office chair"}` says what real ones measure
  (height against width, how full, where the mass sits, usual colours), from
  about 390 kinds in several hundred thousand real models. Ask before you
  write; `meant kind=office_chair` in the text then checks yours.
- `model_picture {"file": "refs/art.png"}` reads a picture: colours ready
  to paste, how it is drawn, how wide the thing is at each height, its
  outline in letters. Then write the model, and
  `model_compare {"name": "demon", "file": "refs/art.png"}` says where the
  outline and colours are off. Against a `.glb` it gives twelve measures
  of form and colour. A score is a guide, not the goal: a hand-written
  model that looks right at a glance measures 45 to 65 against an
  original model.
- `model_match {"file": "assets/import/fox.glb", "save_as": "fox"}` turns
  an existing model into Clay almost exactly (it mostly traces the
  surface), to pose, restyle or add to it. Check the file's licence.
- `model_source` gives a model's text back; `model_export` writes a GLB
  for other programs.
- Place it: `edit` with a `stamp` of the prefab, or an entity with the rig
  (`rig_preview`, `clip_` tools). Stamped into the world a model has the
  world's 6.25 cm voxels; an entity shows its own, much finer ones, so make
  static props with fine detail entities.
- Voxel size: leave it to the engine unless you need otherwise. A rig up
  to 4 m tall gets 8 mm voxels, and 4 mm on heads and hands and what sits
  on them (parts named `head`, `hand`), which is what eyes, teeth and
  fingers need; a prefab without joints gets 1.6 cm. `detail` (1, 2, 4, 8,
  16 voxels along a world voxel) and `close_detail` (heads and hands) in
  `model_write` change that: `"detail": 2` for a chunky look, `"detail": 8`
  for a prop held close to the camera. The engine draws coarser copies of
  a model at a distance by itself, so fine characters cost little in a
  crowd; what they use is memory: a person is about 4 MB of the 128 MB for
  models, however many copies stand around. When that is full, models are
  drawn coarser, and the log says so.
  Its joints: `hips spine chest neck head`, `arm elbow hand`, `leg knee
  foot` with `_l`/`_r`; further limbs `arm3`, `wing1_r`.

For a quick plain prop from a few words, `model_design` is enough.

## Surface textures: Grain

A material is a colour; a texture gives its surface detail finer than a
voxel, with relief that catches the light. The built-in materials have
one already. The world, stamped models and moving characters all show them.

- `texture_list` shows what there is: turf, rock, bark, brick, planks,
  stone_blocks, roof_tiles, skin, leather, fur, scales, cloth, worn_metal
  and more. Look at one with `texture_look {"name": "bark"}`.
- `material_texture {"materials": ["demon_*"], "texture": "leather",
  "round": 1}` gives it to materials; the name may end in `*`,
  `"!demon_7"` leaves one out (a sword among skin; `material_list` marks
  a model's metal and glowing colours), and
  built-in materials (`rock`, `brick`) can change too. `size` is metres
  per tile, `relief` how strong it looks (0 to 4), `"texture": "none"`
  takes it off. `material_define` takes the same as `surface`.
- `round` is how light falls: 1 follows the shape (bodies, rocks, hills),
  0 keeps every cube sharp (walls, furniture, a blocky style). Models made
  with Clay are round from the start, and colours with `surface=skin`,
  `leather`, `fur`, `bark`, `horn`, `cloth` or `worn` get a texture too. The outline stays made of voxels.
- `texture_language` is the whole language and `texture_source` the text
  of any texture. `texture_write {"name": "old_brick", "source": "..."}`
  saves yours and answers with a picture and a report; read its notes and
  write again. `picture file=...` in the text uses a photo or painting
  from the project (check its licence).
- Judge it in place: `render_view` from 2 to 3 m and again from 20 m.
  Detail smaller than a pixel fades out on its own.
- The person's quality preset sets how sharp textures are and whether
  the world is rounded too (always on moving things); a game never
  needs them to be playable.

## Prefabs: build once, place many

- Build a thing once (a house, tree, lamp post, wall segment), then
  `prefab_from_region` with a box around it. Start the box at the ground
  surface (use `ground_height`) so the ground under it is not copied.
- Small things (a coin, a heart, a crate, a lamp, a simple tree) are
  quicker with `prefab_from_shapes`: its `parts` are a list, each a
  `shape` (box, sphere, cylinder, capsule; `"kind"` as in the edit tool)
  with a `material`, or `carve: true` to cut a hole; later shapes win. No world
  needed. A tree: a bark cylinder 0.25 m wide and 2 m tall, then a
  leaves sphere of radius 1.2 m centred at y 2.5. Up to 64 shapes and
  16 m a side. `detail: 2` (3.1 cm voxels, up to 4 m), `4` (1.6 cm, 2 m), `8`
  (8 mm, 1 m) or `16` (4 mm, 0.5 m) makes finer rig parts, held things and
  props; stamping into the world still uses 6.25 cm.
- `prefab_import_vox` brings in MagicaVoxel `.vox` files placed inside the
  project (for example `assets/import/`), whole scenes included. One .vox voxel is one 6.25 cm
  engine voxel, so a 32-voxel-tall .vox model is 2 m tall. Its colours
  become exact project materials named after the prefab (`tree_0`,
  `tree_1`, ...), reused when a colour already exists; pass
  `exact_colours: false` to snap to the nearest built-in instead.
- `prefab_import_mesh` brings in ordinary 3D models (.gltf, .glb, .obj)
  from the same place. Give `size_m` (longest side in metres, e.g. 3 for a
  small tree); leave it out only when the file is already in metres. Use
  `up: "z"` for Blender files exported without axis conversion, and
  `solid: false` for open shells such as a house you want to walk into.
  For a character or prop used as an entity pass `detail: 4` (1.6 cm
  voxels) or `8` (8 mm); the default 1 is the world's own 6.25 cm.
  Textures and colours are reduced to at most `max_colours` (default 16)
  exact project materials, like .vox imports.
- To build or change one model on its own, use the workshop:
  `workshop_open {"prefab": "chair"}` opens a world of its own with a build
  box on a concrete floor (an existing prefab is placed in it). Build with
  `edit` inside the box, look with `render_view`, use `workshop_mirror` to
  copy one half onto the other for symmetric things, then `workshop_save`.
  Small detailed props (tools, weapons, furniture) can use `detail: 2` or
  `4` (3.1 or 1.6 cm voxels), faces and hands `8` or `16` (8 or 4 mm): the
  workshop shows them that many times bigger, so a 0.5 m chair at detail 2 is built 1 m tall. `world_open` goes back
  to the level.
- `prefab_preview` shows a prefab from four sides without touching a world,
  in its finest voxels; `zoom` and `look_at` show one bit of it large.
- Place copies with the `edit` tool's `stamp` op:
  `{"op": "stamp", "prefab": "house", "at": [x, ground_y, z], "rotation": 90}`.
  `at` is the bottom centre; rotation is 0, 90, 180 or 270; `mirror`
  flips it; `carve_air: true` also clears the world where the prefab is
  empty (to cut a doorway into a hill, say). Stamps batch, undo and replay
  like any edit, and a placed copy never changes if the prefab is later
  replaced or deleted.

## Voxels from your own program

Some things are easier to compute than to describe with shapes: an island
from a height formula, a cave system, a castle generated wall by wall.
Write a program (Python with NumPy, or anything that writes `.npy` files)
that fills an array of material numbers, save it inside the project and
hand it over with `voxels_import`:

```python
import numpy as np
a = np.zeros((256, 128, 256), np.uint8)   # x, y (up), z: 16 x 8 x 16 m
a[:, :40] = 2                              # 2.5 m of rock
a[:, 40:44] = 3                            # grass on it
a[100:120, 10:40, :] = 1                   # a tunnel through it
np.save("assets/import/piece.npy", a)
```

`voxels_import {"path": "assets/import/piece.npy", "materials": ["keep",
"air", "rock", "grass"], "at": [0, 0, 0]}` puts it in the open world with
its low corner at `at`: number 0 leaves the world alone ("keep"), 1
empties it ("air"). One undo step, up to 134 million voxels a file; build
bigger worlds from several files side by side. Water is a material here
like any other. With `"prefab": "statue"` instead of `at` the array
becomes a prefab, with `"detail": 4` one of 1.6 cm voxels (up to 16: 4 mm)
for props, held things and rig parts. Give rock nobody can see one plain
material: grain a metre deep makes a world ten times larger to store and
send. Delete the `.npy` files afterwards: the world keeps
its own copy.

## Making it a game

- Entities are the things in a level that are not voxels:
  `entity_place {"kind": "spawn", "pos": [x, ground_y, z], "yaw": 90}`
  where players appear (place several for multiplayer). A player starts
  looking the way the spawn faces: `yaw` in degrees (0 = +x, 90 = +z), or
  `"props": {"look_at": [x, y, z]}` to face a place (it wins over `yaw`).
  Point spawns at the course or the action, not at a wall. A spawn
  point that is blocked (in a tree trunk, against a rock) puts the
  player on free ground next to it, within 3 m, before lifting them on
  top of whatever buries it. `"trigger"` boxes that notice
  players walking in, `"prop"` with a `model` (a prefab drawn as its own
  object), `"platform"` (a solid box of `size` that players stand on and
  ride when scripts move it; riding is smooth when it moves in straight
  lines at a steady speed, as `kit/platform` does), or any kind of your own (`coin`, `door`)
  for scripts.
- Game rules are Luau scripts in `scripts/`. Read `script_reference`
  first. `script_write` saves one and checks it; repeat until
  there are none, then `script_check` checks them all. Problems come as
  `lines` like `scripts/main.luau:2:8: error[unknown-function] game.hdu
  does not exist; did you mean game.hud?` and as fields (line, col, stable
  code, hint, the source line with a caret); names of entities, triggers,
  cutscenes, effects, sounds and rigs in strings are checked against the
  world and project. `script_check {"name", "source"}` tries a fix without
  saving it. Runtime errors in play (`play_events` log, `play_expect
  no_errors`) name the line, the event being handled with its arguments
  and the game-script trace. A script that
  `return`s a table of methods is a behaviour: name it in an entity's
  `script` field and its `enter(self, who)` runs when a player walks into
  that trigger, `tick(self, dt)` every tick. Scripts without a return use
  `game.on("join", fn)` and timers. All worlds of a project share its
  scripts, and every script starts in every world unless its first
  comment lines say otherwise: begin a script that is one world's game
  with `-- world: <world name>` (several: `-- world: a, b`) and a
  behaviour only entities use with `-- world: none` (the templates'
  scripts have that). Entities' own scripts and `require` always work. Scripts are deterministic (no clock;
  use `game.time()` and `game.random()`), so a multiplayer game runs the
  same for everyone.
- Physics: when a dig leaves a piece of the world with nothing holding it
  up, the piece breaks off and falls as a `debris` entity (scripts get a
  `break` event; `game.impulse` shoves debris). Doors, ropes, cars and
  ragdolls: see "Joints, vehicles and ragdolls". A big piece falls up to
  half a second after the cut: step 15 ticks before you look for it.
  Check a build with
  `world_loose_pieces` around it: floating parts show up there. Pieces
  over 128 cubic metres stay put and the game log says so;
  `game.set_fall_limit(m3)` changes that. What blows can break, and what
  never does: see "Breaking things". See "Games that change their
  world" for mining and building games.
- Animation: characters are rigs, rigid voxel parts (each a prefab) on
  pivots, with keyframed clips. Every player uses the built-in "player"
  rig, which plays idle, walk, run, jump, fall and swimming by itself. Start a new
  character with `rig_get` on "player", change parts (make finer models in
  the model workshop), `rig_save` it, and add clips with `motion_write`
  (Kata, above; it says what the movement looks like) or key by key with
  `clip_save`. "human" is a built-in person with elbows and knees.
  Always look with `rig_preview` (a clip frame by frame) before using it;
  `zoom` with `part` shows one part large, and giants are drawn in the
  finest voxels that fit.
  Give an entity a rig (`rig` field) and scripts play clips with
  `game.play(id, "wave")`.
- Sound: the engine has its own sounds for materials (footsteps on
  stone, wood, metal, grass...; digging, building, pieces breaking off,
  landings, hurt, coin): real recordings (CC0, several takes each, played
  in turn); only beep, goal, whoosh and sounds on water are made from
  numbers. It muffles them behind walls and echoes them in caves. Scripts
  add sounds with `game.sound(name, pos)`; `sound_list` shows the names,
  `sound_import` adds WAV and OGG files; the starter library has 28 more;
  `sound_design` and `music_compose` make new ones from words, and
  `sound_write` from Hum, the sound language (above). You cannot hear,
  so check with `sound_listen` (a verdict in words), numbers and
  pictures: `sound_preview` (one sound), `audio_probe` (is this place
  echoing, is that source behind a wall) and `audio_scene` (a moment of a
  game mixed for a listener: balance shows left/right).
  A project sound with a built-in's name replaces it everywhere, also
  the footsteps, jumps and landings players hear by themselves: `step`
  for every surface, `step_grass` for one (stone, dirt, grass, sand,
  snow, wood, metal, glass, water). More takes, `step_grass_1` to
  `step_grass_9`, play in turn; any project sound can have them. A
  silent WAV switches a sound off.
  `sound_design` sounds are synthetic unless the game has a sound
  library: for a natural world, add one (`sound_library`) and build from
  real recordings with takes.

## Game kit: ready-made behaviours and templates

- Start a game from a template, then make it your own. `template_list`
  shows them (coin hunt, race, arena survival with a blaster or sword,
  parkour, an RPG village with quests); `template_apply
  {"template": "coin_hunt", "world": "level-1"}` builds a whole working
  game in one call: a world (or an existing one, at `options.center`),
  spawn points, entities, a short game script, a game screen and an intro
  cutscene, standing on the real ground. Then `play_start` and
  `play_step` to see it run before you change anything.
- Customise in this order, smallest change first: (1) entity props
  (`entity_update`): the entity named after the template holds the game's
  settings, and every coin, door or spawner has props of its own;
  (2) add, move or remove entities; (3) the template's script
  (`script_read`, `script_write`): the rules of the game, about a page of
  Luau; (4) the world itself with the editing tools, the screen
  (`screen_get`) and the cutscene.
- The behaviours are built into the engine: `kit_list` documents each one
  (what it does, its props, functions and events), `kit_get` shows its
  source. Use one by setting an entity's `script` to its name, like
  `"kit/pickup"`: a coin is `entity_place {"kind": "coin", "pos": [x, y +
  0.5, z], "model": "kit_coin", "script": "kit/pickup", "props":
  {"value": 5}}`. No script file is needed for that.
- Behaviours: `kit/health` (hit points, death, respawn), `kit/pickup`
  (coins, keys, hearts), `kit/door` (opens by trigger, key or coming
  close), `kit/checkpoint`, `kit/killzone` (lava, or everything below a
  height), `kit/platform` (moving platforms players ride; the entity's
  kind must be `"platform"`, which makes it solid), `kit/spawner`,
  `kit/enemy` (chases and hurts players; beaten with a weapon or by
  jumping on it), `kit/weapon` and `kit/npc` (see "Combat and NPCs"),
  `kit/talker` and `kit/quests` (see "Quests and inventory"),
  `kit/race` (start, gates, finish, clock), `kit/score` (points, teams, a
  winning score), `kit/round` (waiting, countdown, playing, ended).
- Your own scripts work with the kit instead of replacing it:
  `local kit = require("kit/core")` then `kit.on("pickup", function(player,
  id, info) ... end)`, `kit.on("death", ...)`, `kit.on("round_start",
  ...)`; `require("kit/score").add(player, 5)`; `kit.show(player, "keys",
  2, "Keys")` puts a value on the HUD. Write a behaviour from scratch only
  for something the kit does not have.
- Entities with kit behaviours that have no model are invisible: give
  coins, flags and platforms a `model` (templates add small prefabs named
  `kit_coin`, `kit_heart`, `kit_flag`, `kit_platform`...; make better ones
  in the model workshop and keep the names, or set another `model`).
- Always finish with a playtest: `play_state` counts script errors
  (`play_events` shows them) and gives each bot's `screen_values` (score,
  health, time, message...) and each entity's props, so a bot walking
  into a pickup or a kill zone shows the behaviour working.

## Game controllers (gamepads)

Every game can be played with an Xbox, PlayStation or Switch controller,
on Mac, Windows and Linux, with no script: the left stick walks, the right
one looks, A jumps, RT attacks, X interacts, Start is the menu key, and in
menus, conversations and the pause screen the D-pad or left stick moves,
A clicks and B goes back. Four things are yours to do:

1. **Give the game's own controls a button.** `game.set_keys{controls =
   {reload = "R"}}` makes a control for the keyboard only; add
   `game.set_pad{controls = {reload = "RS"}}`.
2. **Write hints with `game.prompt(p, "interact")`**, never "Press E": it
   says "E", "X" or "Square", whichever that player holds. Refresh them in
   the `"device"` event (player, device).
3. **Change what does not fit** with `game.set_pad` (any button, which
   stick, `look_speed`, `invert_y`, `dead_zone`, `run_toggle`). Buttons go
   by their Xbox names everywhere. A settings menu can call it per player.
4. **Check it**: `play_pad` lists every control with its button and names
   `problems` (a control without a button, a button with two jobs);
   `game_check` repeats them in its `notes`. Then play with one: `play_step`
   `{"bot": "ana", "pad": {"left": [0, 1], "hold": ["A"]}}` walks forward
   and jumps, `{"pad": {"right": [1, 0]}}` turns right, `{"pad": {"press":
   ["Down", "Down", "A"]}}` picks the third button of a menu. The bot's
   `pad_focus` in every answer says where it stands on a menu or in a
   conversation. Saved play tests take `pad` too, and so does
   `cubiq play --replay` (in the real window).

Menus: Glass screens start on the thing marked `first`; element screens on
the first button that is not `close`. B clicks the button called `close`
(or goes back a page), so give every menu one. Text inputs need a keyboard:
offer a choice instead where you can. A mouse pointer game
(`game.set_pointer{free = true}`) gets no pointer from a controller; its
buttons act at the middle of the view.

## Combat and NPCs

- Players have three action buttons: **primary** (attack or use: left
  mouse, or F in the editor), **secondary** (right mouse) and
  **interact** (E), plus the **number keys** (`"key1"` to `"key9"`,
  `"key0"`: hotbar slots, abilities) and the **mouse wheel**
  (`"scroll_up"`, `"scroll_down"`), `"drop"` (Q) and, in games that
  take it with `game.set_keys{own_menu = true}`, `"menu"` (Esc; the menu
  can stop the world with `game.pause(true)` right after `game.ui(p,
  "menu")`, until its close button or Esc again calls `game.pause(false)`;
  presses and screens still get through while paused; `play_state` shows
  `paused`), all
  reaching scripts as the
  `"action"` event. They do nothing by themselves: the game's scripts
  decide. The quick way is the kit, with no script at all. Bots press
  any of them with `play_step` `"act"`. Games that turn digging off
  (`game.set_digging(false)`) also drop "Shift+click build" from the
  controls line players see when the game starts.
- A weapon for everyone: `entity_place {"kind": "rules", "name":
  "sword", "pos": [0, 0, 0], "script": "kit/weapon", "props": {"mode":
  "melee", "damage": 15, "range": 2.4, "cooldown": 0.4}}`. A gun:
  `"mode": "ranged"` with `speed` (of the projectile, m/s; 0 hits at
  once), `gravity` (9.8 for arrows and grenades), `explode` (metres: it
  blows a hole into the world and loose pieces fall), `model` (a prefab
  drawn as the projectile), `effect` and `sound`. On an entity of any
  other kind with a `model`, the weapon lies in the level until a player
  walks up and takes it.
- Things to fight: `kit/enemy` (a simple chaser, good in crowds from a
  `kit/spawner`) and `kit/npc`, a character with states: it stands or
  walks a `patrol` (a list of points), chases a player it sees (`sight`,
  `needs_sight`), attacks from close or shoots (`attack`: "melee",
  "ranged" or "none"; `damage`, `range`, `cooldown`), flees under
  `flee_below` of its health, and returns home when it loses the player
  or goes past its `leash`. `"hostile": false` makes a peaceful
  villager that runs when hurt. Give both `"rig": "player"` (or your
  own rig) so they are drawn. `kit_list` has every prop.
- Their attacks are seen coming: each stops, faces its target and plays
  its `attack_clip` ("attack", or "shoot" for a ranged npc, if the rig
  has it), and the blow lands at the clip's "hit" or "launch" event, or
  after `windup` seconds (without a clip, 0.3 s). A player who steps out
  of reach meanwhile is missed, and a stunned (`busy_until`) or beaten
  attacker never strikes. `"npc_windup"` and `"enemy_windup"` (kit
  events) are the moment for a sound or a flash; `windup = 0` hits at
  once, as before.
- All damage goes through one place, `game.damage(target, amount,
  source)`, and `kit/health` applies it: players and entities with an
  `hp` prop lose health, everything else ignores it. So a kit weapon
  hurts an npc you wrote yourself, and your own trap hurts kit enemies.
- Writing it by hand (see `script_reference`, "Combat"):
  `game.on("action", function(player, which, aim, eye) ... end)`, then
  `game.hit_scan(eye, aim, range, player)` for an instant shot,
  `game.hit_sphere(center, radius, player)` for a swing, or
  `game.shoot{from = eye, dir = aim, speed = 40, owner = player, damage =
  10}` for a projectile; `"projectile_hit"` tells what it hit. A
  behaviour with an `interact(self, player)` method hears the E key when
  the player is within 3 m: levers, chests, people to talk to.
- Clicks also dig unless the game says otherwise: call
  `game.set_digging(false)` in a game with weapons (the arena template
  does).
- Test a fight with bots: `play_step` with `{"bot": "ana", "act":
  "primary", "aim_at": [x, y + 1, z]}` presses the button once, aiming
  at that point (an enemy's `pos` from `play_state`, a metre up). A
  weapon's cooldown is game time: run about 12 to 15 ticks per shot.
  `play_aim` shows what the bot would hit before it fires (a wall in the
  way, or too far for a swing). `play_state` shows each entity's `hp`,
  an npc's `state`, a player's `weapon`; `play_expect` knows the events
  "action" (`trigger`: the button) and "projectile_hit" (`bot`: who shot).
- Up to 256 projectiles fly at once and each is sent to players once, so
  fast-firing weapons are fine for 64 players; explosions are world
  edits sent to everyone, so keep `explode` for rockets and grenades,
  not for every bullet.

## Procedural graphs: rules instead of hand placement

- For anything that follows a rule (terraces on a hill, rock on every
  cliff, a forest thinning out uphill, a sunken road with grass verges),
  write a graph with `graph_save` instead of hundreds of edits. Nodes are
  numbers over the ground; outputs `raise`, `paint` and `scatter` use them.
- Tune it with `graph_preview` (a map per node) and run it with the edit
  tool: `{"op": "graph", "graph": "name", "min": [x, z], "max": [x, z]}`.
  Areas up to 512 m a side in one call (a whole town's hills: a minute or
  more), up to 200 nodes. One
  undo step. Another `seed` gives another layout.

## Places in generated worlds: villages, roads, rivers, dungeons

An endless world needs more than land. Give the generator rules, and it
puts rivers, villages, roads with bridges and dungeons everywhere, for
ever. They are part of the land: they use **none of the world's edits**
(a script that builds villages with `game.box` and `game.stamp` runs out
of the 200,000 a world holds about a kilometre out), every player's
computer makes the same ones, and they are there before anyone arrives.

- `places_set {"places": {...}}` gives the open world its rules, in
  worlds of the generators `layered`, `blocks` and `flat`. The same text
  goes into `world_create` as `params.places` (`params.land.places` for
  `blocks`). Later edits lie on top and stay when the rules change.
- `places_check` says what came out and what to change: counts, prefabs
  that found no room, sites without a road, steep roads, blocked doors.
  Run it again far out: `{"at": [8000, -5000]}`.
- `places_find {"at": [x, z], "kind": "village"}` finds the nearest;
  `"detail": true` lists its buildings with their doors, or its rooms.
  `"river"`, `"lake"` and `"road"` work as kinds too.
- `places_map` draws the area with characters; `render_map` as a picture.

Buildings are the project's own prefabs, so bring them first
(`library_add`, `prefab_write`, `model_design`). A trading land:

```json
{"rivers": {"spacing_m": 500, "width_m": [6, 16]},
 "roads": {"material": "dirt", "width_m": 3.5, "max_grade": 0.15},
 "sites": [
  {"kind": "village", "spacing_m": 300, "radius_m": 28,
   "at": [[0, 0]], "square": "lib_stone", "square_m": 7, "path": "dirt",
   "names": [["Ash", "Oak", "Mill"], ["ford", "wick", "ton"]],
   "pieces": [
    {"prefabs": ["well"], "area": "centre"},
    {"prefabs": ["market_stall"], "area": "square", "tag": "shop"},
    {"prefabs": ["cottage"], "count": [4, 7], "tag": "home"}],
   "styles": [
    {"name": "mining village", "biomes": ["snow"],
     "pieces": [{"prefabs": ["crate"], "count": 3, "area": "square"}]},
    {"name": "farming village", "biomes": ["meadow"],
     "pieces": [{"prefabs": ["haystack"], "count": [2, 4], "area": "edge"}]}]},
  {"kind": "harbour", "spacing_m": 600, "water": "beside", "radius_m": 20,
   "pieces": [{"prefabs": ["cottage"], "count": 3}]},
  {"kind": "dungeon", "spacing_m": 700, "radius_m": 8,
   "dungeon": {"rooms": [6, 10], "floors": 2, "wall": "rock",
    "pieces": [
     {"prefabs": ["barrel", "crate"], "count": [0, 2], "spot": "corner"},
     {"prefabs": ["chest"], "rooms": "last", "tag": "treasure"}]}}]}
```

Good to know:

- Everything has a default; `"rivers": {}` and `"roads": {}` are enough.
  The schema with every field is in `generator_list` (`layered`,
  `places`).
- `spacing_m` is the side of a square with at most one site; `chance`
  leaves some out. Sites pick the flattest spot of their square, keep
  clear of water (`"water": "beside"` wants the bank) and of the kinds
  listed before them. `at` puts one exactly there too (with
  `"chance": 0` only there); players start at the first.
- `area` says where a piece stands: `centre`, `square`, `ring` (round the
  square, the default), `edge`, `anywhere`, `waterside`. Its `front`
  (`"+x"` in the library's prefabs; `"+z"` and so on for your own) is
  turned to the middle, or `"faces": "out"` / `"any"`.
- Rivers run downhill, join, and end in lakes; they never cross. Roads go
  round hills, cross water on bridges (`bridge`, `rails`) and lie level
  in a site. `"network": "many"` adds more ways round.
- A dungeon has stairs down from the site's middle, a first and a last
  room (farthest from the way in), `loops`, `floors` and glowing panels
  (`"dark": true` for none).
- `scatter` rules of the layered generator take the project's prefabs
  too: `"shape": {"kind": "prefab", "prefabs": ["tree_oak"]}`. Nothing is
  scattered on roads, squares or water.
- Changing the rules or the seed moves the places, so settle them before
  building by hand at one. A prefab saved again with other voxels shows
  in the land once the world is opened again (`world_open`).

The generator makes the land; the game brings it to life. Scripts ask
`game.places(x, z, {kind = "village"})`, `game.place(id)` and
`game.roads(x, z, within)` (see `script_reference`), and spawn people,
animals and loot as players come near.

## Roads, walls and rivers (splines)

- The `spline` op lays something along a smooth curve through the points
  you give, in one undo step: `{"op": "spline", "kind": "road", "points":
  [[0, 0, 0], [20, 0, 5], [40, 0, 30]], "width": 6}`. The curve passes
  through every point; three or four points make a gentle bend. With
  `follow_ground` (the default) the y of each point is ignored and the
  result sits on the ground.
- Kinds: `road` (6 m, asphalt) and `path` (2 m, sand) level the ground
  across the curve and smooth it along: bumps are cut through, dips are
  filled with dirt (gaps deeper than 2 m are bridged with a slab), and a
  shoulder each side blends back into the land. `wall` (0.5 m thick, 3 m
  high, concrete) and `fence` (posts every `post_spacing` m with two
  rails, 1.2 m high, bark) stand on the ground. `trench` (2 m wide, 1.5 m
  `depth`) and `river` (5 m wide) carve a bed with sloped sides.
- `material` is the surface, wall, rails, trench lining or water;
  `edge_material` is a strip along a road's edges, a wall's top course,
  a fence's posts or a river's bed. `closed: true` joins the last point
  to the first (a ring wall, a race track).
- Rivers are filled with the built-in `water` (see *Water* below), a
  little below their banks; characters swim in them. The water is still
  voxels and does not flow: it looks right running level or downhill, so
  route rivers along low ground.
- `follow_ground: false` uses the points' own heights: bridges, ramps, a
  wall with a level top.
- Look before building with `spline_preview` (same fields under
  `"spline"`, nothing changes): a top-down map plus the length, the
  steepest slope (roads over about 15% get a warning), the deepest cut
  and the area changed. Trees and buildings under the curve count as
  ground, so clear the way or go round. One spline is at most 256 m long
  and 64 points; chain several for more, sharing end points.

## Water

- `water` is a built-in material, and the only kind of voxel that is
  **liquid**: it is drawn, but nothing collides with it. Characters,
  debris, shots, lines of sight and paths pass through it, and ground
  queries see through it: `ground_height` gives the bed and adds `water`
  (the surface height) where the ground is under water; `voxel_get`
  says `"liquid": true, "solid": false`. `scatter` plants nothing under
  water, `texture` never repaints it, and it never holds up or becomes
  loose debris.
- Pour it with the `edit` tool's `fill_water` op: `{"op": "fill_water",
  "at": [10, -1, 10], "level": -0.25}`. It floods from `at` (any point
  over the hollow) through air, sideways and down, up to `level`, and
  stops at solid voxels, the way water settles. One op, one undo step.
  Pillars and islands stay dry; caves joined to the hollow below the
  level fill too.
- The flood must stay inside a box: `size` [x, z] metres centred on `at`
  (default 32 x 32, at most 64 x 64) and `depth` below the level (default
  8, at most 32). If the water would run out of the box (a low bank, an
  open side, a shaft) **nothing is placed** and the error says where and
  what to change: lower `level`, raise the bank (a `fill` or `sculpt` op
  earlier in the same batch works), or widen the box.
- Always dry-run first: `water_preview {"fill": {...}}` (the same fields,
  nothing changes) reports `fits`, the voxels and cubic metres of water,
  the surface area, the deepest point and, for a leak, the point and
  side. Typical order: `ground_height` at the hollow and on its banks,
  pick `level` a little under the lowest bank, `water_preview`, then
  `edit`.
- No hollow yet? Make one first: a `carve` box or sphere, a `sculpt`
  "lower" stroke, or a `spline` of kind `river` (which fills itself).
  Lakes wider than 64 m: fill them in parts, each closed by a bank or a
  thin underwater wall. The terrain generators have no sea level option.
- Swimming: in water at least 0.7 m deep a character floats with its
  head out, moves at 2.6 m/s (run: 3.6), and holding jump (Space) swims
  up. **Diving**: swimming forward while looking down at least 30 degrees
  goes under, and from then on the swimmer goes where the player looks,
  up and down; holding `dive` (C, or a click of a controller's right
  stick) goes straight down at 3 m/s. Letting go drifts slowly back up
  (0.6 m/s), so there is time to look around. In games that hold the
  camera at an angle of their own (`game.set_camera` with `pitch` or
  `look_at`) only the dive button dives. Swimming into a bank up to about 0.2 m above the water climbs out;
  holding jump as well manages banks up to about 0.9 m. Shallower water
  is waded through, slower the deeper it is. Every
  number is the game's to change: `game.set_movement{swim = 4, swim_up =
  4, dive = 5, rise = 0, dive_angle = 20, buoyancy = 1.4}`; `dive = 0`
  turns diving off, and `game.set_keys{dive = "X"}` moves the key. There
  is no drowning by itself: count the seconds `game.motion(p).under_water`
  is true and use `game.damage` (example in the scripting guide).
- Characters swim by themselves to look at: front crawl at the surface
  (clip `swim`), `tread_water` in one place, and breaststroke under water
  (`swim_under`, heading down `swim_down`, up `swim_up`). A saved rig with
  the joints of "human" or "player" and none of these clips borrows them.
  Write your own with `motion_write` (rig, one of these names; the hips
  stay about 1 m above the feet, the surface is about 1.3 m above them):
  a rig with any of them uses only its own. `rig_save` with `"swims":
  false` switches swimming off for a rig: it falls, as in the air.
- Bots dive too: `play_step` `{"bot": "ana", "toward": [12, -6, 3]}` with
  a point in water swims down to it, `"dive": true` holds the button, and
  `move` with a `pitch` below -30 swims down at that angle. Answers say
  `under_water` while its eyes are under. Walking
  characters (`game.walk_to`) keep out of water deeper than 0.7 m and
  path round it.
- Scripts: `game.in_water(id)`, and the events `"enter_water"` and
  `"leave_water"` (who) for players, walking characters and debris.
  Falling in makes a splash on its own. Debris sinks, except bark and
  leaves, which float; `game.set_density(id, 0.5)` changes that.
- Other liquids: `material_define` with `"liquid": true` (lava: add
  `emission`; a swamp: a dark green), then `fill_water` with
  `"material": "lava"`. They behave exactly like water; hurting the
  player in lava is a script (`game.in_water` cannot tell liquids apart,
  use `game.voxel(pos)`).
- One sees **into** water: a pond shows its bed and what swims in it, a
  few metres down it fades to the water's colour, and a camera under
  water sees everything through it. How far is the material's
  `transparency` (water 0.75: the share of light left after one metre;
  a swamp 0.2, a mountain spring 0.95). A liquid without it (lava) is
  solid to the eye.
- Limits to know: water **does not flow**: dig a hole in a bank and the
  water stays where it is.
  Refill after changing the land (`undo` the old fill or `fill_water`
  again: it only adds what is missing). The `fill`, `paint` and
  `replace` ops accept `water` too, for exact shapes such as a pool or a
  fountain bowl; `carve` removes it.
- Test it with bots: `play_step` with `jump` swims up, bot states show
  `in_water`, and `play_expect` knows the events `enter_water` and
  `leave_water`.

## Particles and effects

- An effect is a short burst of small voxel particles (dust when digging,
  debris when a piece breaks, sparks, smoke, splashes). Built-ins:
  `dust`, `debris`, `sparks`, `smoke`, `splash`; list them with
  `effect_list`. Make your own with `effect_save` (stored in
  `assets/effects/<name>.toml`); the material `"surface"` means "the
  material of what was hit".
- Check an effect with `effect_preview`: a strip of moments over a 1 m
  checker floor, with particle counts (`night: true` for glows).
- Scripts fire one with `game.effect(name, pos, dir?, material?)`; every
  player near it sees it. Digging, building and breaking fire dust and
  debris on their own.
- These are small cubes. Impact stars, auras, sword trails, beams and
  flashes of the whole picture are drawn in Flare, next.

## Drawn effects: Flare, the effects language

Flare draws effects in two looks. Drawn: the crisp shapes of anime and
fighting games, an impact star with its shockwave, a burning aura, the trail
of a blade, a beam between two fighters, speed lines, a flash or a shake of
the whole picture. Lifelike (`look real` in the text): fire, smoke, steam,
lightning, explosions, fireworks, sparks, splashes, waterfalls, snow, rain,
lava, aurora, bubbles, as a camera sees them. An effect is a short text; every player's window works it out by
itself, so it is sharp at any size and costs the server one message.

- **When**: a hit must be felt, power must be seen, a blade must leave a
  trail. For dust, sparks and rubble that fall like things use
  `effect_save` above; for a lamp `game.light`.
- **On a weapon**: `game.flare("blade_fire", p, {part = "sword"})` sets the
  weapon that `p` holds (attached or by `game.hold`) alight from guard to
  tip. For ice, lightning or poison of your own give the lines
  `within=blade` (`from=`/`reach=` choose the share of the blade) and
  `follow=0.9`, so they drag behind a swing. One spot at the middle of a
  blade looks wrong.
- **From words**: `flare_design {"words": "a small blue campfire with thick
  black smoke", "save": "ghost_fire", "picture": true}` makes one. It reads
  what the thing is, colours, size (`huge`, `3 metres tall`), amount
  (`thick`, `a few`), pace, length (`for 2 seconds`), what comes `with` it and
  what is left out (`without sparks`). The answer has the short Flare text,
  what was `understood`, what was `ignored`, and `others` the words may mean:
  look at the picture, change the text, send it back with `flare_write`.
  Nature is lifelike and fights are drawn unless the words (`anime`,
  `realistic`) or `look` say otherwise. Give one look to a whole game.
  Large lifelike clouds, fires and falls cost the most: on weak machines
  the engine draws them a little softer to hold the frame rate.
- `flare_language` has the whole language and the ready effects and sets.
  Read it before writing one; `flare_source` shows how a ready one is
  written, and is the best start for your own.
- `flare_write {name, source, picture: true}` checks and saves it as
  `assets/flares/<name>.flare`, says in words what happens when and what to
  fix, and draws it at six moments on a grey person 1.75 m tall. A mistake
  comes back with its line and what to write instead; nothing is saved.
  `use dust_ring` puts another effect of the project inside it.
- `flare_look` shows any effect in about a second, without a game:
  `times` you choose, `night`, `from` the front, `target` for a beam,
  `colors`, `scale`. The grey person swings a blade, so a trail shows on
  its right hand; `rig` and `clip: "punch"` with `part: "hand_r"` show it
  on your own character. With `set: true` it draws every event of a set, a
  row each (`event: "heavy_hit"` for one alone). `flare_list` and
  `flare_delete` do what they say.
- **Like one in a video**: `flare_compare {"file": "refs/blast.mp4",
  "start": 1.2, "end": 2.4, "name": "my_blast"}` says how close yours comes
  to an effect in a clip, filmed or drawn: a score 0 to 100, its parts
  `colour`, `shape`, `timing`, `motion` and `look`, and `differences` in
  words that name what to change ("the clip's effect lasts 0.42 s, yours
  0.9 s: too long; `pace=2.14`"). Look at the picture's middle row first: it
  is what was taken for the effect. If people who move, subtitles or a
  second effect are in it, give `area` (shares of the picture), and if a
  part of the effect is missing, `behind_at` (a second at which the place is
  empty) or `behind` (its colour). Then change the text, send it again as
  `source`, and stop when the score does. 90 and up is the same effect; wild
  things such as fire are as good as they get at about 75, since no two
  seconds of a real fire are alike. `against` takes a second clip in place
  of an effect: one of `play_record` compares what players see. Videos need
  ffmpeg on the machine; a .gif or a folder of pictures does not.
- **Where it stays**: on a `part` it goes along with it; a loop on an
  entity goes along with its feet; a short effect stays where it began.
  `on=ground` lies on the floor below.
- **From one body's part to another's**: `game.flare("beam", cat, {part =
  "head", offset = {x = 0.12, y = -0.03, z = 0}, target = wasp, target_part =
  "sting"})` stays on both while both move. `dir = "part"` faces it where
  the part looks or points, whatever the body does. In the text itself:
  `to=target.sting`, `on=target.head`, `dir=front`.
- **A big hit without the room**: a line `at 0 backdrop of=burst` (`lines`,
  `embers`, `brush`, `plain`) paints a picture in the world's place. World,
  furniture, particles and everybody else are gone while it lasts and come
  back after it; the entity it is on, its `target` and `with = {ids}` stay
  (nobody named: every entity with a rig). Ready ones: `backdrop_burst`,
  `backdrop_lines`, `backdrop_embers`. While it covers everything the world
  is not drawn at all.
- In a script `game.flare(name, where, opts)` starts one at a place or on an
  entity and returns its id; `game.flare_stop(id)` ends a loop. See "Drawn
  effects: flares" in `voxel://scripting`.
- A **set** says which effects the named moments of a character's movements
  start (`flare_write {set: true}`, saved as `<name>.set`). The moments are
  the `event`s of Kata texts and the `events` of clips. With
  `game.flare_set(id, "fighter")` every punch of that character shows its
  hit at the right moment, with no code at the moment itself. Say the part
  in the movement (`event 0.68 hit hand_r`, `event 0.5-0.72 trail sword`):
  then it sits on the fist or along the blade. A hit without one lands
  before the chest. An effect of a stretch ends with it, also when the
  movement breaks off.

A whole example, a fighter with an aura and a beam. First see what is
there and what the engine's own look like:

1. `flare_list {}`, then `flare_look {"name": "<one of them>", "night": true}`.
2. `flare_source {"name": "<one of them>"}`, change it, and
   `flare_write {"name": "power_up", "source": "...", "picture": true}`; the
   same for `beam` and a set `fighter`.
3. The script (`script_write`):

```lua
game.on("join", function(p)
    game.flare_set(p, "fighter", {color = "#40a0ff"})
end)
game.on("action", function(p, which)
    if which ~= "secondary" then return end
    local foe = game.find("goblin")
    local aura = game.flare("power_up", p, {color = "#40a0ff"})
    game.after(1.2, function()
        game.flare_stop(aura)
        if foe then game.flare("beam", p, {part = "hand_r", target = foe}) end
    end)
end)
```

4. `play_start`, then `play_step {"ticks": 60, "inputs": [{"bot": "ana",
   "act": "secondary"}]}`: `flares` in the answer says what started and
   stopped, when, where and which bots saw it; `play_observe` says it in
   words; `play_view` and `play_record` draw it as a player's window does.
   Keep it true with `play_expect {"expect": [{"expect": "effect", "effect":
   "beam", "by_tick": 60}]}`, which knows both kinds of effects.

Good practice: one clear shape per moment, large for two frames and gone
within half a second; loops (auras) quiet, hits loud; one colour family per
fighter through `colors`, not a copy of the effect for each.

## AI characters and navigation

- Non-player characters walk with the same moves as players. In a game
  script: `game.walk_to(id, pos)`, `game.follow(id, player, 2)`,
  `game.stop(id)`, `game.path(a, b)` and `game.can_see(a, b)`; the
  `"arrive"`, `"stuck"` and `"no_way"` events say how it went. Give them
  `rig = "player"` to animate.
- Paths use each character's own body: its size, step and jump from
  `game.set_movement(settings, id)` (`jump = 1.5` climbs 1 m blocks).
  `game.path(a, b, {body = id})` searches as that character.
- Many characters: pass `{later = true}` to `walk_to`/`follow` and the
  search runs in the background over the next ticks, sharing
  `game.set_path_budget(squares)` (2000 a tick) among all of them, so no
  tick is slow. `{whole = true}`: go only if the way goes all the way.
  `walk_to` answers `true` (all the way), `false` (no way all the way:
  it goes as near as it can) or `nil` (nowhere to stand there).
- Roads and places not to walk: `game.nav_area("road_1", {min = a, max =
  b}, {cost = 0.5, tag = "road"})` makes a metre there cost half, so
  people take the road when it is less than twice as long;
  `{closed = true, tag = "site"}` keeps every path out. Walkers heed all
  areas unless `walk_to`/`follow`/`path` give `areas = {...}` or
  `ignore_areas = {"road"}`. No game-side path finder is needed.
- `game.clock()` is a stopwatch in ms for scripts to time their own work.
- Check a level before writing the AI: `nav_map` (where a character can
  stand, with an optional path drawn), `nav_path` (the corners of a
  path, and whether it reaches) and `nav_sight` (what blocks a line of
  sight). In play sessions, `play_expect` can wait for the `"arrived"`,
  `"stuck"` or `"no_way"` events.
- A path that does not reach usually means a gap, a ledge higher than
  the character jumps (0.85 m by default), a
  drop over 3 m, a doorway narrower than about 0.6 m or lower than
  1.8 m, or water deeper than 0.7 m in the way (walkers do not swim:
  give them a bridge or a ford).

## Cutscenes

- A cutscene is a camera move through keys ({t, pos, look_at, fov, cut,
  hold}) with captions, saved with `cutscene_save`. Point every key's
  `look_at` at the subject; 3 to 5 seconds between keys feels calm.
- Check it with `cutscene_preview` (frames with bars and captions, as
  players see them), fix framing, save again.
- A script plays it: `game.cutscene(player, name)` (nil = everyone).
  Players' characters stand still while they watch.

## Films: a scene, its actors and its sound as one file

A cutscene moves the camera through a game's world. A film is made for the
picture alone: one JSON file with models written in Clay, actors moved by
Kata, cloth, falling petals, light, camera and a sound. An actor is worked
out anew for every picture, so skin and cloth bend; this is too slow for
play and not usable in a game.

- Write the file into the project, for example `films/duel.json`. File
  names in it count from its own folder.
- `film_look {"file": "films/duel.json", "times": [0, 1.5, 3]}` shows
  moments of it. Fix what looks wrong, look again.
- `cubiq film films/duel.json --video duel.mp4` draws all of it (the
  video needs ffmpeg). `--from 40 --to 80 --step 10` draws a few pictures
  only, `--size 416,416` small ones, `--join` makes the video from
  pictures that are there already, so that several runs can share the work.

```json
{"seconds": 2, "fps": 24, "width": 960, "height": 540,
 "light": {"time": 0, "ambient": 4, "bloom": 0.3},
 "camera": {"fov": 45, "keys": [{"t": 0, "pos": [4, 1, 0], "look_at": [0, 1, 0]},
                                {"t": 2, "pos": [5, 1, 1], "look_at": [0, 1, 0]}]},
 "models": {"lamp": {"clay": "lamp.clay", "voxel": 0.02, "glow": 1.5},
            "petal": {"clay": "petal.clay", "voxel": 0.004}},
 "props": [{"model": "lamp", "pos": [-2, 0, 1], "yaw": 30}],
 "actors": [{"clay": "hero.clay", "motion": "bow.kata", "voxel": 0.01,
             "finer": {"head": 0.004},
             "cloth": [{"kind": "skirt", "bone": "hips", "colour": "#98242e", "length": 0.8,
                        "top": [0.125, 0.15], "hem": [0.3, 0.5], "pleats": 16, "pleat_depth": 0.03, "pleat_line": 0.3},
                       {"kind": "sleeve", "bone": "arm_r", "colour": "#e9e7e4", "length": 0.55,
                        "top": [0.05, 0.05], "hem": [0.06, 0.4]}]}],
 "falling": [{"model": "petal", "count": 40, "min": [-3, 0, -3], "max": [3, 4, 3],
              "velocity": [0.2, -0.45, 0.3], "to": 2}],
 "sound": "bow.wav"}
```

An actor's Clay body needs joints named as Kata's (`body human` has them)
and about the height of the Kata body. `props` may have `from` (seconds)
and `with_camera` (a moon that keeps its place in the picture). `blur`
[{from, to, samples: 6, shutter: 0.7}] draws fast moments with motion
blur. `held` puts a model in a hand; `aim` [{t, up, front}] says where it
points when the hand's own turn is not enough. A second skirt with an
`arc` ([30, 330]: open in front) lies over the first.

`flares` draws effects written in Flare, `assets/flares` of the project or
`<name>.flare` beside the film:

```json
"flares": [{"name": "power_up", "actor": 0, "at": 0.2, "until": 1.6},
           {"name": "beam", "actor": 0, "part": "hand_r", "target": 1, "at": 1.6},
           {"name": "impact", "pos": [2, 1.2, 0], "at": 1.9, "scale": 1.5, "colors": {"main": "#40a0ff"}},
           {"set": "fighter", "actor": 0}]
```

`actor` and an actor as `target` count from 0; `target` may be a place too.
`offset`, `target_part` and `with` (actors) are as in `game.flare`; `aims:
true` is its `dir = "part"`.
`until` ends a loop. A `set` starts its effects at the `event`s of the
actor's Kata text. Their lamps light the scene and their shake moves the
camera; in pictures with motion blur they stay sharp (`film_look` with
`blur: true` shows such a picture, slower).

### Finding clipping in a scene

`play_clipping` checks the running game for parts that go into other
models, the scene-wide form of Kata's `through_body`: a hand in a bowl, a
paw in the table, a sword through a wall prop. The game runs on for
`seconds` (0: only now) and every `step` (default 0.1 s) each entity is
posed as players see it (its clip, game.reach, game.look_at, game.feet,
its drawn bodies), every part of a rig on its own and things as their
prefab. Closed models count as full inside; open ones (a bowl) only where
they have walls.

- The answer lists each part in a model of another entity by more than
  `least` (default 1 cm): `part`, `into`, `from_s`..`to_s`, `depth` at its
  deepest, `deepest_at_s` and `at` (where). An empty list: nothing clips.
- `pairs` [["man.hand_r", "bowl"]] gives their distance at each look and
  the nearest (negative: in each other); an entity's name stands for all
  its parts, `#12` for an entity without a name.
- `only` checks these entities against each other; `ignore` leaves out
  what is worn or held on purpose ("man.sword", "cape").
- Bodies are their rig's voxel parts (8 mm), which a smooth skin sits on.

```json
{"seconds": 3, "pairs": [["man.hand_r", "bowl"]], "ignore": ["man.spoon"]}
```

### Filming a game being played

`play_film` films the running MCP play session (`play_start`) to a video
with the game's own figures, look, Flare effects, particles and sound, as
a trailer or a cutscene for a store page. The game runs on for `seconds`
while each picture is drawn at its own moment (between ticks too), so
the film is smooth at any `fps`.

- Stage the scene in the game's script first (game.play, game.walk_to,
  game.flare, game.set_look, game.time_scale), or start it with
  play_step's inputs; `inputs` here are held the whole film.
- The camera: a fixed `camera`, `keys` flown smoothly as cutscenes take
  them (t counts from the film's start), or a `bot`'s eyes.
- It writes `.voxel/films/NAME/frame_00001.png...`, `sound.wav` (every
  sound the game played, heard from the camera's first place) and, with
  ffmpeg, `video.mp4`. The answer shows the middle picture. Defaults:
  24 pictures a second at 1920 x 1080, 6 frames a picture; 120 seconds
  at most a call.
- Look at a few moments with `play_view` first: on a computer without a
  graphics card a 1080p picture takes about a second.

```json
{"seconds": 8, "keys": [{"t": 0, "pos": [6, 2, 6], "look_at": [0, 1, 0], "fov": 40},
                        {"t": 8, "pos": [-6, 3, 6], "look_at": [0, 1, 0]}],
 "name": "trailer"}
```

## Game screens written in Glass

Glass is the language for screens that should look and feel finished: HUDs,
title and pause menus, inventories, shops, dialogue, settings, maps of
skills. You say what is on the screen and what matters most; Glass lays it
out for every window, and brings the letters (30 fonts), icons (1,205),
looks, pages, focus, keys and motion.

1. `glass_language {}` once: the reference, how to make a good screen, the
   ready looks and the ready screens.
2. Start from what is nearest: `glass_save {"name": "hud", "from":
   "adventure_hud", "look": "parchment"}`, or `glass_get` its text, change it
   and save that. A look of the game's own is a text too (`look rust from
   ember` and a few lines), so all its screens change together.
3. `glass_save` answers with notes: put every `bad` one right. Then
   `glass_preview {"name": "hud"}` shows it over the world as players see it
   (`"pages": ["*"]` for all its pages, `"look"` to try another).
4. Scripts use it like any screen: `game.ui(p, "hud")`, `game.ui_set(p,
   "health", 50)`. The screen turns its own pages, tabs and switches; scripts
   hear "ui_click" (p, id, screen, button, shift) for buttons and "ui_input"
   (p, id, text, screen) for sliders, switches, choices and typing.
5. Play it: `play_view {"bot": "ana", "screens": true}` shows it with the
   game's real values. Bots click with `"click": "resume"`, and set sliders,
   switches and fields with `"type_in": {"music": "40"}`. Only what shows
   now can be clicked: turn the page first, as players must.

```
glass pause "Go on, change settings, leave."
look ember
menu
preview place="Old mill"

page main
  panel at=center w=560
    heading "Paused"
    small "{place}"
    button resume "Resume" icon=play .primary first key="Esc"
    button "Leave" icon=sign-out .danger go=leave
page leave
  panel at=center w=600
    heading "Leave the game?"
    row gap=12
      button "Stay" go=back first grow=1
      button leave "Leave" .danger grow=1
```

In the window, menus take the mouse, the arrow keys with Enter, and Esc (the
thing with `key="Esc"`, a button called `close`, or back a page). HUDs leave
the mouse to the game.

The engine's own screens are Glass too: the bag and quests (I), and the
conversation box. They take the look `assets/ui/game.look` when there is one,
else the look of your HUD, so choosing a look for the HUD dresses them as well.

A HUD leaves the mouse to the game, except while a button marked `first`
shows (`button again "Play again" first if=ended`).

**Canvases** are pictures a script paints cell by cell for one player: a map
that fills in as they explore, a minimap, a graph, a banner. The screen shows
one with `canvas NAME` (sized like a `picture`: `canvas map w=320 h=320`).
The script makes it with `game.canvas(p, "map", {w = 256, h = 256, fill =
"#10141c"})` (up to 1024 cells a side, 16 a player; `smooth = true` blends
between cells, else each cell is a crisp square) and paints with
`game.paint(p, "map", {x, y, "#3a7d44", x2, y2, "#c9b27a", ...})` (cells in
threes, colours as text or 0xRRGGBB). Only the cells that changed are sent,
so painting one cell a tick costs a few bytes; a whole 256 x 256 map goes in
one state. `game.canvas(p, "map", nil)` removes it. Use it instead of a long
`each=` list: lists show only their first 200 entries, and the screen
checker says so. `play_view` with `screens: true` draws a bot's canvases;
`glass_preview` shows a grey checker where a canvas goes.

A screen for players answers three questions at a glance: what is happening
to me, what can I do, and what is the best thing to do now. One thing stands
out per screen; the rest is quiet.

## Game screens as lists of elements

The older way, for simple HUDs or when every box must sit at an exact
place. Both ways can be mixed in one game.

- A screen is a list of elements (text, panel, bar, button, slot) pinned to an
  anchor (top_left ... bottom_right, center), saved with `screen_save`.
  Sizes are pixels of a 1920x1080 screen and scale with the height.
  Text sits in the middle of its box; `"align": "left"` or `"right"`
  lines up a HUD's corners.
  `screen_save`'s description has a full HUD + pause menu example.
- Text shows values with `{name}`; bars fill from `value` / `max`;
  `show_if` hides an element until a value is set (use it for menus that
  come and go). List panels before what sits on them. With
  `game.set_pointer{world_clicks = true}` panels keep their clicks
  (`catch_clicks: false` lets clicks through an element).
- A **slot** shows an item: the picture of a prefab with a count, a wear
  bar and a tooltip. Hotbars, inventories, chests and crafting are slots
  with `click: true` and a script (`script_reference`, "Item slots"). A
  16 x 16 x 1 voxel prefab (`prefab_import_vox`) is a pixel-art icon and
  the thing held in the hand at once.
- Put example values in `preview` and check with `screen_preview`: it
  draws the screen over the world and warns about elements off the
  screen, overlapping buttons, text too long for its box and values
  that are used but not given. Pass `aspects: [[1080,1080],[2560,1080]]`
  to check square and very wide screens too, and `plain: true` to leave
  the world out: done at once, also without a graphics card
  (`glass_preview` has it as well).
- Scripts: `game.ui(player, name)` shows it, `game.ui_set(player, key,
  value)` sets values (nil removes), and `game.on("ui_click", function(p,
  button, screen) ... end)` hears button clicks. Up to 1024 values per
  player (`game.set_limits{screen_values = n}` raises it; saved values:
  4096, `saved_values = n`).
- Inputs: an element of kind `input` is a field players type into (a
  name, an amount, an address, a search): `text` is its starting text
  (`"{name}"` works), `hint` shows while it is empty, `max` is how many
  letters it takes (default 100). Scripts hear `game.on("ui_input",
  function(p, id, text, screen) ... end)` on Enter or when the field is
  left after a change; the game's keys rest while it has the focus, and
  a screen with an input frees the mouse. Bots: `play_state` lists each
  bot's `inputs`, and `play_step` `{"bot": "ana", "type_in": {"name":
  "Ana"}}` types and presses Enter.
- Slots draw a sunk edge; `"frame": false` draws them flat.
- Fonts: screens draw with Ubuntu Light, then a symbol font (arrows
  ← → ↑ ↓ ⬅ ➡, marks ✓ ✔ ★ ● ◆ ▲ ▼ ◀ ▶, box drawing, maths). A game's own
  fonts (`assets/fonts/*.ttf` or `.otf`, tried by file name) come first,
  so a game can have its own lettering; they travel to every player.
  `screen_save` and `screen_preview` warn about letters no font has
  (they show as empty boxes in the window), checking texts, hints and
  preview values. `screen_preview` and `play_view` with
  `screens` draw text with the same fonts.
- Text breaks at a new line (also written as the two characters `\n`)
  and wraps to the width of its element, in the window and in pictures
  alike. `screen_preview` warns when the wrapped lines are higher than
  the box, or when one word is wider than it and is cut in two.
- Icons: an element of kind `icon` draws an item's picture (a prefab or
  library prop by name) in its box: `"text": "pickaxe"`, or
  `"text": "{slot1}"` for a hotbar slot a script fills with
  `game.ui_set(p, "slot1", "torch")`. `screen_preview` draws them and
  warns about names that are not items.
- Colours can follow values: `"color": "{health_colour}"` (and
  `background`) takes a "#RRGGBB(AA)" a script sets, so a bar turns red
  when health is low or a selected slot lights up.
- Test menus with bots: `play_state` lists each bot's `buttons` (the
  ones shown now, with their text) and `play_step` `{"bot": "ana",
  "click": "resume"}` clicks one, so scripts get "ui_click" exactly as
  from a mouse.

## Dialogue and player data

- A dialogue is a conversation: nodes (what someone says) joined by
  choices (what the player answers), saved with `dialogue_save`. Its
  description has a full example. Each choice has a `goto` (a node id or
  "end"), and optionally `if` (offered only while a saved value is set or
  an item is held; "!key" for the opposite) and `set` (values saved to
  the player when picked). Nodes that scripts open the talk at
  (`game.talk(player, name, node)`) go in `starts`.
- Run `dialogue_check` after every change: it lists every problem
  (gotos that point nowhere, unreachable nodes, empty text) and writes
  every path out as a text tree. Read the tree as the player would.
- A script starts it: `game.talk(player, name)`, usually from a trigger's
  `enter`. The player's character stands still while they talk. The
  `"choice"` and `"talk_end"` events tell scripts what was picked.
- Players see it in the engine's conversation box: the ready Glass screen
  `dialogue`, in the look of your game's screens. Change it with
  `glass_save {"name": "dialogue", "from": "dialogue"}`: its values are
  `who`, `line` and `answers`, and a click on `answer.1` picks the first.
  `play_view {"bot": "ana", "screens": true}` shows it.
- Player data is what the game remembers about each player: values
  (`game.data` / `game.set_data`) and items (`game.give`, `game.take`,
  `game.count`, `game.items`). It is saved by player name and is back
  the next time they join, so use it for progress and inventory (quests
  keep their state there too, see "Quests and inventory").
  Dialogue text shows it with `{key}`.
- Test it with bots: `play_start`, walk a bot into the trigger, then
  `play_state` shows the bot's `dialogue` (text and answers) and `items`;
  `play_step` with `{"bot": "ana", "choose": 1}` picks an answer.
  `play_expect` knows the events "dialogue_choice" and "dialogue_end"
  (`trigger` is the dialogue's name). Each `play_start` begins with empty
  player data.

## Characters that answer in their own words (on a budget)

Dialogue trees are exact; for open talk, a character can answer what a
player types with a language model, within a budget the game sets.

1. `npc_ai_get` shows an example `npc_ai.toml`; change it and
   `npc_ai_save` it. Each persona has `who` (who they are, how they
   talk), `facts` (what they know about the game), `rules` (word ->
   line, free and instant), `fallback` lines and `memory` (exchanges
   remembered per player). The budget: `calls_per_minute`,
   `calls_per_player_per_minute`, `max_calls` per game,
   `max_output_tokens`, `max_reply_chars`. `provider = "rules"` never
   calls a model; `"claude"` asks Claude (`model`, default
   claude-opus-5-5 at effort low) on the game server with the server's
   ANTHROPIC_API_KEY, which players never see.
2. In a script: `game.on("chat", function(player, text) ... end)` and
   `game.ask(persona, player, text, function(reply, info) game.tell(player,
   reply) end)`. The answer is a rule, else the model while the budget
   allows, else a fallback line: the callback always runs; `info.source`
   says which ("rules", "ai", "fallback") and `info.reason` why.
3. `npc_ai_test {"persona": "baker", "text": "where are the coins?"}`
   shows the rule or fallback answer and the system prompt;
   `"live": true` spends one real call to hear the voice (needs
   credentials where the MCP server runs).

Play sessions, `game_check`, playtests and the gym never call the
model: there characters answer with rules and fallback lines, so tests
are free and repeatable. Write rules for anything a test depends on.

## Quests and inventory

- A quest is a task for players: a title, steps done in order and
  rewards, saved with `quest_save` (its description has a full example)
  as `assets/quests/<name>.toml`. Each step has one goal: `talk_to` (a
  dialogue), `collect` (hold N of an item), `reach` (come near a named
  entity or trigger, or a point), `defeat` (beat N entities of a kind or
  name) or `flag` (a saved value is set, or a script calls
  `game.quest_progress`). Rewards are items, saved values and score.
- No script is needed. The engine runs quests in every game that has
  quest files (`kit/quests`): it watches the goals, tells the player
  when a step is done and gives the rewards. Progress is saved player
  data, so it survives leaving and server restarts.
- Start a quest from a dialogue choice: `"set": {"quest_<name>":
  "active"}`. Dialogue `if` reads quest state from the same saved data:
  `"!quest_<name>"` (never started: offer the quest), `"quest_<name>_<step
  id>"` (the step with that `id` is the current one: "I have the herbs"),
  `"quest_<name>_done"` (finished). Also there: `quest_<name>` ("active"
  or "done"), `quest_<name>_step` (the step number) and
  `quest_<name>_count`. `quest_check` lists every key of a quest. From a
  script: `game.quest_start(player, name)`, `game.quest_state`,
  `game.quest_progress`, and the events `"quest_start"`, `"quest_step"`,
  `"quest_done"`.
- The pieces around a quest are entities, no scripts: someone to talk to
  is an entity with `script: "kit/talker"` and `props: {"dialogue":
  "healer"}` (give it `rig: "player"`; players press E near it); an item
  to find is `script: "kit/pickup"` with `props: {"item": "herb",
  "value": 0}` and a `model`; something to defeat is `kit/npc` or
  `kit/enemy` with a `kind` like `"wolf"`; a place to reach is any named
  entity or a `"trigger"`.
- Run `quest_check` after every change: problems name their field
  (`steps[1].target`), and warnings say what does not fit the project (a
  dialogue that does not exist, a target no entity has, an item nothing
  gives). Have the world open so it can look at the entities.
- Players press I for the inventory screen: their items and active
  quests with the current step ("Find 3 herbs (1/3)"). It is the ready
  Glass screen `bag` in your game's look; `glass_save {"name":
  "inventory", "from": "bag"}` makes it yours to change. Its values: `bag`,
  `log`, `done` (lists for `each=`), and as plain text `items`, `quests` (
  one entry per line), `item_1`... `item_12`, `quest_1`... `quest_6`,
  `item_count`, `quest_count`, `quests_done`, `no_items`, `no_quests`, `inventory_key`,
  plus everything the game set with `game.ui_set`. For a quest line on
  the HUD use the value `quest` (`"{quest}"` with `show_if: "quest"`).
- Test with bots: `play_state` gives each bot's `items` and `quests`
  (name, title, step, steps, text, have, need, done), the same data the
  inventory screen shows. Walk a bot to the quest giver, `play_step` with
  `"act": "interact"`, answer with `"choose"`, do the steps, and check
  `quests[0].done` and the reward in `items`.
- The `village` template is a complete example: three villagers with
  dialogues, a fetch quest, a sword and a wolf quest. `template_apply
  {"template": "village", "world": "home"}`, then read its quests
  (`quest_get`), dialogues (`dialogue_get`) and script.

## Describe a world and write whole levels as scenes

Two tools let you read and write a level as a document instead of one
call at a time.

**Read: `world_summary`.** One call, one bounded JSON answer:

- `terrain` (the natural ground in words), `edited` (the box around
  everything built), `ground` (lowest and highest ground in the area).
- `grid`: the area as cells of 32 m (16 m at `detail: 2`), each with
  `ground` [min, max], the most common `surface` material, and how many
  `edits`, `prefabs` and `entities` are in it. Busy cells are where the
  level is. Cells grow (64 m, 128 m...) when the area is large; pass
  `box: {"min": [x, z], "max": [x, z]}` to look closer at one part.
- `prefabs_placed` (name, count, first positions), `entities` by kind
  (spawns and triggers first) with name, pos, model, script and props.
- `assets`: scripts, screens, dialogues, cutscenes, effects, scenes,
  prefabs, graphs and materials of the project, by name.
- `lighting`, `pins` (open owner notes), `journal` (size, can undo).
- `problems`: script errors (the same as `script_check`), entities
  inside the ground or hanging in the air, spawns players would drop
  from, models that no longer exist, a world with no spawn. Fix these
  first.
- Lists are capped and say how many they left out (`more`); `detail: 0`
  gives totals only. Roads, rivers, sculpting and textures are plain
  voxels once applied: they show in the grid and in pictures, not as
  objects. Ground probes are a few per cell, so thin walls can be missed:
  use `render_map`, `region_stats` and `ground_height` for exact answers.

**Write: scenes.** A scene is a level as one JSON document: optional
`world` settings and a list of `steps` applied in order. A step is a flat
object with an `op`, that op's fields, and an optional `id`.

- Voxel steps are exactly the `edit` tool's ops, with the same fields:
  `fill`, `carve`, `paint`, `replace`, `texture`, `scatter`, `sculpt`,
  `graph`, `spline`, `stamp`. Anything you can put in an `edit` batch
  you can put in a scene, unchanged.
- Scene steps: `entity` (the fields of `entity_place`), `spawn` and
  `trigger` (an entity of that kind), `lighting` (the fields of
  `lighting_set`), `material` (the fields of `material_define`; put it
  before the steps that use the material), and `require` (lists of
  `scripts`, `screens`, `dialogues`, `cutscenes`, `effects`, `prefabs`,
  `graphs`, `materials` the level needs: checked before anything is
  built, so a missing asset is an error up front, not a broken game).
- Units are metres, y up, the same as everywhere. Defaults are each op's
  own: rotation 0, yaw 0 (facing +x), trigger size [2, 2, 2], world
  `flat` at height 0 with seed 1.
- `"on_ground": true` on `stamp`, `entity`, `spawn` and `trigger` makes
  the y of `at` / `pos` a height above the ground found there when the
  step runs: 0 stands on it, 0.5 hovers half a metre. Use it on hills,
  and after steps that change the ground. `scatter` and `spline` follow
  the ground by themselves.
- Give steps an `id` (`hut-walls`, `start`): errors and results name it,
  and `scene_apply` can run a few steps with `only: ["hut-walls", 4]`.

A complete small scene:

```json
{
  "description": "A plastered hut at the end of a path, a spawn, a goal and two coins",
  "world": {"generator": "flat", "params": {"height": 0}},
  "steps": [
    {"id": "plaster", "op": "material", "name": "plaster", "color": "#e8dcc0", "roughness": 0.9},
    {"id": "hut-walls", "op": "fill", "shape": {"kind": "box", "min": [-3, 0, 8], "max": [3, 3, 14]}, "material": "plaster"},
    {"id": "hut-room", "op": "carve", "shape": {"kind": "box", "min": [-2.5, 0, 8.5], "max": [2.5, 2.5, 13.5]}},
    {"id": "hut-door", "op": "carve", "shape": {"kind": "box", "min": [-0.5, 0, 7.9], "max": [0.5, 2.1, 8.6]}},
    {"id": "hut-window", "op": "fill", "shape": {"kind": "box", "min": [2.5, 1, 10], "max": [3, 2, 12]}, "material": "window"},
    {"id": "hut-roof", "op": "fill", "shape": {"kind": "box", "min": [-3.5, 3, 7.5], "max": [3.5, 3.4, 14.5]}, "material": "roof"},
    {"id": "path", "op": "spline", "kind": "path", "points": [[0, 0, -12], [2, 0, -2], [0, 0, 7]]},
    {"id": "lawn", "op": "texture", "shape": {"kind": "box", "min": [-16, -1, -16], "max": [16, 0.1, 16]},
     "materials": [{"material": "grass", "weight": 3}, {"material": "undergrowth"}], "pattern": "patches", "scale": 3,
     "depth": 0.3, "only": ["grass"]},
    {"id": "evening", "op": "lighting", "time": 18, "fog_m": 400},
    {"id": "start", "op": "spawn", "pos": [0, 0, -12], "yaw": 90, "on_ground": true},
    {"id": "home", "op": "trigger", "name": "home", "pos": [0, 0, 11], "size": [5, 2.5, 5]},
    {"id": "coin-1", "op": "entity", "kind": "coin", "name": "coin_1", "pos": [2, 0.5, -2], "on_ground": true,
     "script": "kit/pickup", "props": {"value": 1}},
    {"id": "coin-2", "op": "entity", "kind": "coin", "name": "coin_2", "pos": [0, 0.5, 11], "on_ground": true,
     "script": "kit/pickup", "props": {"value": 5}}
  ]
}
```

(Give the coins a `model` once the project has a prefab for them; without
one they work but cannot be seen.)

The loop:

1. `scene_check {"scene": {...}}` (or `{"name": "garden"}` for a saved
   one) changes nothing and lists every problem at once, each with the
   step's index and id, the field (`steps[3].shape.radius`) and a hint.
   Fix them all, check again.
2. `scene_apply {"scene": {...}, "world": "garden"}` builds it. `world`
   is created from the scene's `world` settings when it does not exist,
   opened when it does; leave it out to build in the open world. The
   answer says what each step made: the journal entry of voxel steps,
   the id and final position of entities.
3. Look (`render_views`, `render_map`), then `world_summary` to see the
   result as data and catch `problems`.
4. `scene_save {"name": "garden", "scene": {...}}` keeps it in the
   project as `assets/scenes/garden.json` (`scene_list`, `scene_get`,
   `scene_delete`). A `.toml` file with the same fields, written by
   hand, is read too.

Good to know:

- Voxel steps go through `edit`: consecutive ones are one batch and one
  journal entry labelled `scene <name>`, so `undo` takes them back (once
  per entry in the answer's `journal_entries`). Entities and light are
  not in the journal, as always: `entity_delete` the `entity_ids`.
- A scene with errors changes nothing. If a step still fails while
  running (an `on_ground` step over a hole), the steps before it are
  undone and the error names the step. Materials a scene defined and a
  world it created stay.
- Applying a scene twice repeats its voxel edits and is refused when its
  named entities already exist. To change part of a level, undo and
  apply again, or apply only the changed steps with `only`.
- `scene_export` writes the open world as a scene: generator settings,
  materials, every fill, carve, paint and replace, every placed prefab
  (scattered ones too), lighting and entities. Applying it to a new
  world name rebuilds the level, so you can copy a level, or read one
  as JSON, change numbers and build it again. Sculpted, textured, graph
  and spline ground is stored as raw voxels and is left out
  (`skipped_ops` and `notes` say how much): keep the scene you built
  from if you want those steps again.
- A scene holds at most 5000 steps. For bigger levels use several scenes
  (ground, buildings, gameplay) applied one after another to the same
  world.

## Pins: pointing at things

Pins are how the owner and you point at things for each other. A pin is a
numbered note stuck to a place in a world (a point, optionally a selected
box or a level entity), saved with the camera its author was looking
through, a reply thread, tags and optionally a picture. They live in the
world's folder (`worlds/<w>/pins.toml`, pictures `worlds/<w>/pins/<id>.png`),
are not world edits (no undo, no journal) and every editor sees them: the
owner places them with the Pin tool (key P) and reads them, with your
replies, in the editor's **Pins** tab; clicking one flies the camera to it.

When the owner says "I left notes", "look at my pins" or "fix what I
marked" (and at the start of every session):

1. `pin_list {}`: the open pins of the open world. `lines` has one line
   each (`#id status [x y z] author: "text" (replies; picture; tags)`);
   `pins` has each in full: exact position, the material it sits on,
   materials and entities nearby, the box or entity it is about, the
   thread, and `edits_since` (how much the world changed after the note).
   Filters: `status` (open, done, all), `tag`, `near` + `radius`;
   `brief: true` for lines only; `all_worlds: true` for every world.
2. `pin_show {}`: one picture with every open pin drawn as `#id`
   (selection boxes in yellow). `pin_view {"id": 4}` gives two pictures:
   the author's own view when placing it and a close-up. Look before
   changing anything: "this" and "here" mean what the pin marks in that
   view. `render_view` with `show_pins: true` marks pins on any picture.
3. Do the work, look again (`pin_view`, `render_view` from the pin's
   `camera`).
4. `pin_resolve {"id": 4, "reply": "what you did"}`: marks it done and adds
   your reply to its thread. One or two plain sentences: the owner is not
   a game developer, so no jargon and no coordinates unless they help.
   Not sure what they meant? `pin_reply {"id": 4, "text": "your question"}`
   adds to the thread and leaves it open. Do not guess at big changes.

You can leave pins too: after a change worth reviewing, or to ask
something, `pin_add {"text": "...", "pos": [x, y, z], "tags": ["question"],
"capture": true}` pins it with a picture (the editor viewport when one is
connected, else a render from the pin's camera; pass a `camera` that frames
it well). `pin_update` changes text, tags, status (reopen), place or
camera; `pin_get` reads one in full. `pin_show {"live": true}` moves the
owner's editor camera to the pins. Prefer resolving over `pin_delete`: done
pins are the record of what changed and why.

## Seeing what you built

- `render_view`: a picture from any camera ({position, look_at} is
  easiest). Add `markers` to label world points on it. The picture comes
  back inline and is saved in the project's `.voxel/renders`.
- `render_views`: four or eight views around a target in one contact
  sheet. The fastest way to check something from every side.
- `render_map`: top-down map with a coordinate grid and scale bar, for
  layouts, paths and spacing, without the world's fog. Up to 2000 m
  across; put together from up to 16 pictures, so roads show on maps of
  a few hundred metres. For narrow paths ask for a smaller size.
- `pixel_pick`: what is at a pixel of a picture (pass the camera and size
  you rendered with). Turns "the gap on the left" into coordinates.
- `image_compare`: difference between two saved pictures.
- `viewport_capture`, `viewport_camera_get/set`: the editor window the
  person is looking at, when the editor is connected.
- `camera_bookmark_save/list`: named cameras per world, shared with the
  editor. Pass a bookmark's `camera` straight to any render tool.

Look at pictures often. Coordinates and checks tell you what is there;
pictures tell you whether it looks right.

## Showing the person your work

The owner is not a programmer and mostly reads on a phone. Coordinates
and JSON mean nothing to them; pictures, films and plain sentences do.
**At the end of every session, make a report and give them the file.**

- While you work, keep the pictures that show progress: `render_view`,
  `render_map`, `edit_preview` (before and after), `play_record` and
  `render_path` (GIF films). Their results give the saved file's path.
  Note the world's journal number (`world_info`, or an edit's `seq`) when
  you start.
- `report_make {title, summary, sections, include}` writes ONE HTML file,
  `.voxel/reports/<name>.html`, with every picture inside it: it opens
  offline in any browser, reads well on a phone, and follows the phone's
  light or dark mode. GIF films play right in the page.
  - `summary`: two to five plain sentences: what you did, what changed for
    the player, and what they should look at or decide.
  - `sections`: `[{heading, text, images, table}]`. `text` is plain words
    (a blank line starts a paragraph, "- " lines become bullets);
    `images` are project paths from render and record results; `table`
    is rows, the first one the header (true/false and "pass"/"fail" show
    as ticks and crosses).
  - `include`: sections the engine writes for you: `overview` (the
    project), `world_describe` (what is in the open world),
    `changes_since: <seq>` (every change since you started),
    `pins: true` (their notes, open and done, with your replies),
    `game_check: true` (bots play it; pass or fail per check) and
    `map: true` (top-down picture; needs a GPU, skipped with a note
    when headless).
- Pictures are scaled to 1000 px wide, films over 4 MB are replaced by
  their first frame, and the file stays under 15 MB (biggest pictures are
  shrunk or left out first, with a note). Check `notes` in the result.
- Then hand the file over: give its `full_path`, attach it, or send it
  however your setup shares files. `report_list` lists earlier reports,
  newest first.

Example:

```json
{"title": "Castle: the drawbridge works",
 "summary": "The drawbridge now opens when a player steps on the plate. I also fixed the gap players fell through.",
 "sections": [{"heading": "The bridge opening", "text": "Recorded with two bot players.", "images": [".voxel/captures/1712-play.gif"]}],
 "include": {"changes_since": 120, "pins": true, "game_check": true}}
```

## Seeing motion and change

A single picture cannot show movement or what an edit did. These tools
return one contact sheet (every frame in a labelled grid, so you see the
whole sequence in one image) and save an animated GIF in
`.voxel/captures` for the person: give them `gif_path`, it plays on a
phone. Frames are small (320 x 200 by default, up to 48); each frame's
`changed` says how much of it differs from the one before (0 everywhere
means nothing visible moved).

- `play_record`: `play_step` while filming. Same `ticks`, `inputs` and
  `until`, plus `camera`: `{"mode": "follow", "bot": "ana"}` (default,
  behind the bot), `{"mode": "bot", ...}` (its eyes), `{"mode": "fixed",
  "camera": {...}}` or `{"mode": "orbit", "target": [...], "distance":
  20}`. Characters are not drawn by the renderer: entities are labelled
  marks, bot paths coloured lines, and events are written on the frame
  where they happened. Use it to see whether a bot walked the route, where
  it got stuck, when a trigger fired. A fixed camera over the whole area
  is usually the clearest; each still-camera picture is rendered once.
- `render_path`: a moving camera with no game running: `keys` [{t, pos,
  look_at}] flown smoothly, an `orbit` (loops seamlessly), or a saved
  `cutscene` by name. Use it to show a place off, or to check a
  cutscene's motion as a GIF (`cutscene_preview` gives fewer, larger
  stills with captions).
- `edit_preview`: before, after and difference side by side for edit ops
  (as `edit` takes them), with the share of pixels changed. The edit is
  undone afterwards unless `keep: true`, so try ideas freely and show the
  person the picture before committing. Without a camera it frames what
  the edit touches.
- `viewport_record`: films the person's editor viewport every
  `interval_ms` (when the editor is connected). Use it when they say
  "look at this" about something that moves.

Which to use: a still result, `render_view`; an edit you are unsure of,
`edit_preview`; anything that moves in the game, `play_record`; a camera
move or a showcase for the person, `render_path`.

## Testing your work

- `world_check`: state facts and get pass/fail per fact. Kinds: `voxel`
  (solid, empty or a material at a point), `region` (how full a box is,
  materials it must or must not contain), `ray` (hits or clear line of
  sight), `ground` (height and material), `standable` (a 1.8 m character
  fits on that spot). Label each check, such as "door is open".
- `test_save`: keep checks (and golden image names) as a named test in
  the project, so they can be rerun forever. `test_run` runs all of them
  and lists each failure in one line.
- `golden_check`: visual regression. The first call stores the picture;
  later calls fail if more than 0.1% of pixels changed. Renders are
  deterministic on one machine. Use `update: true` after an intended
  change.
- `perf_probe`: frame time of a view as the game draws it, against a
  budget (default 16.7 ms = 60 fps) and optionally a saved baseline.
  Numbers from a software GPU are not meaningful; say so if you report them.
  It measures at full sharpness. In play the engine traces fewer pixels
  (down to 0.6 of the height) whenever the GPU would miss 60 fps, so a view
  up to about 1.4 times the budget still plays smoothly, a little
  softer.
- How many voxel bodies fit: on an M1 at 1280 x 800, detailed bodies two
  metres tall (6 to 7 cm voxels) add about 2 ms to a frame for 256 of them,
  2.5 ms for 1,700 and 3 ms for 3,400, plus 0.3, 2 and 3 ms on the CPU. So
  plan with up to about 1,500 in view. Every part of a jointed body counts
  as one object, so a body of 12 parts counts 12 times. The nearest 8,192
  objects are drawn. A crowd close together costs least, because near
  bodies hide those behind. `cubiq bench-objects --clay body.clay --tall 2`
  measures your own model.

A good loop: build one feature, `world_check` it, look at it with
`render_views`, then save the checks with `test_save`. Run `test_run`
after every larger change.

## Engine benchmarks and self test

- `selftest_run` checks the GPU renders correctly on this machine (seconds).
- `steady_run` shows whether this computer holds 60 fps in the engine's
  scenes while walking, looking round, riding, digging, among people and
  with effects: the share of pictures on time, how sharp they were, and what
  each late one waited for. About 4 minutes, no window.
- `bench_run` runs the engine benchmark as a background job (a window
  opens; about 5 minutes, `quick` about 1). Ask the person first: it needs
  the machine plugged in and left alone while it runs.
- Poll with `job_status` and `wait_s: 60` until the state is not
  `running`; the result lists PASS/FAIL checks and GPU frame times.
- `bench_compare` compares the two newest results and flags segments that
  got slower than the tolerance (default 10%).

## Playtesting with bots

- `play_start` runs the real game server on the open world with bot
  players (real clients, in memory). Nothing moves until `play_step`.
  Its `log` holds what the scripts wrote while loading and in the first
  tick, errors included ("ERROR ..."): read it before stepping.
- `play_step` runs ticks (30 per second). Steer bots with `move` [x, z]
  or `toward` a point (a straight line that stops at walls; `go_to` of
  `play_turn` and `play_do` walks a path round them), plus
  `jump`, `run`, a one-time `action` (dig/build), `act` (press an
  action button: attack, use, interact), `chat` or `choose` (an answer
  in a conversation), `click` (a screen button), `hold_primary` /
  `hold_secondary` (keep a mouse button down for the whole step, as when
  mining), `pad` (a game controller in its hands, see "Game controllers"),
  and `aim` / `aim_at` without `act` to only look somewhere.
  End early
  with `until` (a trigger entered, everyone arrived, a message).
- `play_state`, `play_events` and `play_view` (through a bot's eyes;
  beams, rings, labels and rising text are drawn on it, effects' particles
  and models carried with `game.attach` are drawn as players see them,
  the bot's own first-person arm and held model (`game.hold`) are drawn
  as in the game window, and what it holds is also written in the lower
  right; `screens: true` draws the bot's game screen, HUD or menu, over
  the picture; its notes say when figures did not fit the renderer's
  model pool and were left out; from a `camera`, `back: 0.5` draws the
  moment half a tick earlier, for films with 60 pictures a second;
  `width` and `height` go up to 2048, `frames` (1 to 64, default 16)
  is how many frames a picture is built up over (fewer is faster), and
  `inline: false` only saves the file)
  show what happened, including sounds bots heard, effects and
  cutscenes they saw, and
  where script characters are walking; `play_expect` checks it (events,
  positions, HUD, messages, props, clips, sounds, effects, cutscenes,
  errors).
  `near`, `far` and event checks take a bot or a named entity, so
  `{"expect": "event", "event": "arrived", "bot": "guard"}` tests AI.
- Same inputs give the same result, so save scripts as play tests with
  `play_test_save` and rerun them all with `play_test_run` after every
  change to a level or its scripts.
- Test shortcuts, for test games only: `{"bot": "ana", "cheat":
  {"give": {"pickaxe": 1}, "take": {"dirt": 5}, "teleport": [x, y, z],
  "data": {"level": 3}, "props": {"health": 10}, "time_of_day": 20}}`
  sets a bot up in one step instead of playing there. No game script is
  needed; saved play tests repeat them.
- Places that survive changes to the land: `teleport` and `aim_at` (in
  play_step, play tests, play_turn's `do` and play_aim) also take
  `{"x": 40, "z": 26, "above_ground": 0}` (the ground there, plus
  metres) or `{"entity": "sign", "offset": [0, 1, 0]}` (an entity by
  name, or the nearest of that kind, plus an offset). Prefer them in
  saved play tests: when the land is reshaped or a thing moves, the test
  still stands on the ground and aims at the thing, so only real
  failures fail.
- `sound_report {}` checks every sound's loudness, harshness (hiss,
  screech), clipping and clicks, and ones much louder than the rest;
  run it during a playtest and it also counts how often each sound
  played, so a sound that plays many times a minute shows up.
- Playing never changes the project; `play_stop` ends the game.
- `play_restart` closes the game and opens it again with the same bots,
  as a player quitting and coming back: what the game saves (players'
  data, and the world's changes when `save_world` is on) is kept, the
  rest starts over. Its `log` says how many saved changes came back.
- Saved values (`game.set_data`) may be text up to 64 KB or tables; values
  that belong to the world, not a player, use `game.set_world_data`
  (kept across `play_restart` and server restarts).
- `game.away(player)` tells scripts how long a returning player was
  gone (nil: new). Test it with `play_restart {"away": 10800}` (three
  hours; default 0) or `play_start {"away": 10800}` (every bot joins as a
  returning player).
- Real time: `game.now()` (UTC seconds) and `game.date()` (year, month,
  day, hour, minute, weekday 1 Monday to 7 Sunday, ISO `week`,
  `week_start`, `day_start`) for weekly resets, daily quests, events on a
  date. Test them without waiting: `play_start {"now":
  "2026-12-27T23:59:00Z"}` (also `now` in a saved play test) sets the
  clock, which then runs on with the ticks, so the test plays the same
  every time; `play_step {"ticks": 30, "clock": 604800}` moves it a week
  on first. `play_restart` keeps it going (plus `away`).

- Many models: a world may place thousands. Only those in use (land being
  built near a player, a picture, a collision) are unpacked, up to 128 MB
  for the whole program; the rest stay in their files. The environment
  variable `CUBIQ_MODEL_MB` sets another amount, for example 32 for many
  agents testing side by side on one machine.

## How many players does it hold?

- `play_load_test` fills the real game server, with the game's scripts,
  with fake players and measures it:
  `{"players": [32, 64, 128], "digs_per_s": 0.5}`. They walk about at
  random, press attack (`presses_per_s`, default 1) and dig. Each number
  of players gets a fresh game; the running test game is left alone.
- `summary` says in words how many players keep up. Per number of
  players: `tick_avg_ms`, `tick_p95_ms` and `tick_max_ms` (a tick has
  33.3 ms; `keeps_up` is true when 95% of ticks take at most 20),
  `down_kb_per_s_per_player` (sent to each player) and `upload_mbit_per_s` (the upload the server's connection
  needs). Script errors are listed too.
- The times are this machine's: run it on the computer that will be the
  server (`cubiq tool play_load_test '{...}'` works there without an MCP
  client), with a release build. It measures the server's work, not the
  internet between players.
- Bad connections: `cubiq serve` the game, then
  `cubiq bots 127.0.0.1:7800 --key <key> --count 16 --loss 5 --delay 50
  --jitter 20` plays it with 5% of the packets lost, 50 ms delay each way
  and up to 20 ms more. It prints the ping, how often a player's own
  movement was corrected and the longest wait for news.
- Who joins from another computer first fetches the game's assets they
  lack, and is in the game when all are there. A player who has the game
  installed, or was in this one before, lacks few or none; a join that
  broke goes on from where it was. `cubiq bots` fetches everything, like
  somebody who has nothing, and says when the world arrived;
  `--have <folder of the game>` makes the bots players who installed it.
- Connections are encrypted and use UDP: a server on the internet needs
  its UDP port (7800 by default) open. Keep the random join key: a short
  one can be guessed.
- Too slow? `play_profile` shows which script takes the time. Otherwise
  fewer moving entities near each other, or fewer digs.
- A game takes 64 players unless its scripts say otherwise:
  `game.set_limits{players = 128}` (up to 256), or
  `cubiq serve <project> --max-players 128` when the scripts leave it.
- Update the server and its players together: a player whose engine
  speaks another protocol version is refused with a message saying so.

## Playing with friends

Players need only the game (`cubiq play` or a packaged app), not the
editor. Every way in uses an address, and a key unless the host chose
none.

- **From the game's own menu** (best for players): a button that calls
  `game.play_together(p)` opens a ready-made screen to host, or to type a
  friend's address and key. Leave it out for a game made for one player.
  The screen lists the games on the same network: one click joins.
  For a menu all your own: `game.host()` returns `{address, port, key}` to
  show (`game.host{key = ""}`: no key; `listed = false`: not in others'
  lists; `name`), `game.nearby()` lists hosted games of the same game on
  the network (`{name, host, players, locked, same_version, address}`;
  call it every second or two while the menu shows), `game.join(p,
  address, key, {name = "Ana"})` sends a player to another game,
  `"join_failed"` (player, trouble, reason, address) says why that did
  not work, and `game.leave(p)` brings them home (`script_reference` has
  the details).
  ```lua
  game.on("ui_click", function(p, button)
      if button == "friends" then game.play_together(p) end
  end)
  ```
- **From the command line**: `cubiq play GAME --host` (prints the address
  and key; `--port`, `--key` to choose them) and `cubiq play GAME --join
  ADDRESS --key KEY --name Ana`. A packaged game's own program takes the
  same: `"My Game.app/Contents/MacOS/MyGame" --join ADDRESS --key KEY`.
- **A server that is always on**: `cubiq serve GAME`, where GAME is the
  project or a packaged game (the `.app` or the Windows folder), so the
  server does not need the project's source; or `MyGame serve`. It takes
  `--port`, `--key` and `--max-players`.
- Two players cannot have the same name, and what a game saves for a player
  goes by name: without `--name` or one typed in the screen, a player gets
  a made-up name in friends' games that stays theirs.
- On one network the address shown works as it is. Over the internet,
  friends use the host's public address and the host's router must forward
  the UDP port; there is no relay that does this for them.
- Hosted games announce themselves on UDP port 7799 by broadcast, which
  reaches the same Wi-Fi or cable, not the internet; a firewall may ask
  the player once to allow it.
- In test games (`play_start`) `game.host()` gives a practice invite that
  nobody can join with, and the log says when a player would go to another
  game, so menus can be tested. `play_start` `nearby` (a list of `{name,
  host, players, locked, version, address}`) is what `game.nearby()` finds
  there, to test a game's own list. To try the real thing on one machine, run
  `cubiq serve` and `cubiq play --join 127.0.0.1:7800 --key KEY`; `--replay`
  steps can click and `"type"` into the screen.

## Games that change their world (mining, building)

Games where players dig, build and shape the world need three things:

1. **Keep the changes.** `world_settings {"save_world": true}` makes
   the game save every change to the world (players' digging and
   building, scripts' `game.edits`, pieces that broke off) when it closes
   and put them back when it opens; `world_info` shows `save_world`. The
   changes are kept with the game (its `saves/worlds/` folder), not in a
   player's data, and the world as you built it does not change:
   improve the level later and the saved changes go on top. Do not pack
   world changes into `game.set_data`. `world_settings
   {"clear_saved": true}` forgets the changes saved by games played from
   the editor and `cubiq serve`.
2. **Change many blocks at once.** `game.edits{...}` makes up to 1000
   box or ball changes in one call (1000 blocks: a few milliseconds);
   single `game.box` calls are fine for a few blocks a tick. No need to
   queue changes over many ticks.
3. **Let scripts shape the player.** `game.set_movement{jump = 2.5,
   walk = 6, run = 9, gravity = 20, step = 0.6}` (metres, m/s; only the
   ones given change; also `height`, `width`, `eye_height`, `scale` for
   giants and tiny players, `air_accel`, `drag`, `max_fall` for leaps)
   and `game.movement()`; players' own prediction learns it too.
   Flying, gliding, wind, jetpacks and ropes are `game.set_motion(p,
   {mode = "fly"})`, `{mode = "glide"}`, `{velocity = {x = 3}}`, `{accel =
   {y = 30}}` and `{tether = {point = pos, length = 8}}`: a steady force
   both sides run, so the view is never corrected (no `game.launch`
   every tick). `game.motion(p)` reads speed, velocity, `on_ground`,
   `touching_wall` and the walking direction. Keys of the game's own:
   `game.set_keys{controls = {reload = "R"}}` and the `"control"`
   event (player, name, down). `game.set_camera{view = "third"}` shows
   players their own figure (left out while a wall pulls the camera
   into its head, `hide_within`); `fov` and `tilt` change the view; `pitch`,
   `yaw`, `at` and `look_at` fix the camera (a strategy view from
   above); `ease` (seconds) moves it there smoothly. `walls = "ignore"`
   keeps the camera at its distance when a roof or wall stands between it
   and the player (a view from above over houses); the default `"pull"`
   brings it in front of the wall. `game.shake(player,
   strength, seconds)` shakes the view for a hard hit (drawn by the
   window; play_view stays still, `game.camera(player).shake` tells). `game.set_pointer{free = true, events = true, world_clicks =
   true}` keeps the mouse free, sends the `"pointer"` event (moves,
   presses, drags, releases with screen and world position, Shift, Ctrl,
   Alt and held controls) and lets clicks reach the world with a screen
   open; panels keep their clicks. Bots: play_step `pointer` {phase,
   button, at, screen, start, shift}; play_view looks through the game's
   camera. `game.held(player, "primary")` is true while a player
   holds the left mouse button ("secondary", "jump", "run" too): mine a
   block after holding it for a while.
   A second argument changes one player or walking character only
   (speed spells, slowed or rooted enemies), and `game.launch(id,
   velocity)` throws one (charges, leaps, knock backs).
4. **Stay inside the time.** A script step that takes over 50 ms is
   cut short with a warning and the game goes on; three in 10 seconds
   stop the script. In long loops, check `game.time_left()` and finish
   next tick, or hand the loop to `game.job(text, count, step, done)`,
   which does that and shows players a progress bar. Long work of any
   shape goes in `game.work(fn, {ms = 5})`: it pauses where its share of
   the tick runs out and goes on next tick.

Test it the way a player would: `play_start`, make the changes with
`play_step` (a bot digging with `action`, or pressing a key your script
answers), then `play_restart` and check they are still there
(`play_observe`, `play_expect`, or a `join` handler that logs
`game.voxel(pos)`).

## Breaking things

What breaks is decided by numbers you set, not by the engine. Every
material has a strength and every blow a power; a blow breaks what is at
most as strong as it is and only chips what is a little stronger. Usual strengths: leaves 0.5, dirt, sand and glass
1, wood 3, brick 4, concrete 6, rock 8, metal 9, the rest 5. Explosions and
digging have power 10.
- The world: `breaking_get` lists the rules and every material's strength,
  `breaking_set` replaces the rules (`{"materials": {"brick_red": 6,
  "gold": "never"}, "keep": [{"name": "castle gate", "min": [0,0,0],
  "max": [4,6,2]}]}`), saved with the world as `breaking.toml`.
  `break_test` tries a blow without changing anything and says what would
  break and what holds: check that the rocket opens the wall and that the
  vault stays shut.
- Objects (entities with a model): give them a `breaks` property,
  `{"breaks": {"strength": 3, "style": "wood", "pieces": 14}}`, or `true`
  for all defaults. `"strength": "never"` makes a solid object that
  nothing breaks; without `breaks` blows pass an object by. Other fields:
  `drop` (breaks when it lands this
  fast), `hangs` (a lamp on a wall), `loose` (starts loose).
- Players tell the two apart: what breaks throws debris, what is cracked
  gives dust, what holds gives sparks and a thud. `cues` in the rules
  sets other effects and sounds, `""` for none.
- Characters never break: players and every figure with a rig, voxel or
  smooth, take damage (`game.damage`) instead. As both are voxels, sparks
  and labels tell players which is which.
- Scripts strike with `game.strike{pos, radius, power, dir}`, change the
  rules with `game.set_breaking` and hear `"broken"`; `game.shoot` with
  `explode` strikes with power 10. See "Breaking things" in the script
  reference.
- Whole buildings, a street or a city: `game.collapse{min, max}` takes a
  building down for the price of its hole; see "Taking a city apart".
- To see it: start a game with `play_start`, strike from a script or as a
  player, and look with `play_view`. `play_observe` says which things near
  you can break, how far they are cracked, and "you broke the barrel".

## Joints, vehicles and ragdolls

Things can have weight, hang on hinges and ropes, drive and go limp. Do
not move doors, bridges or cars by hand each tick: give them a body and
let physics do it, then they push, tip over and stop at walls by
themselves.
- In a level, by properties of an entity (`entity_place`, `entity_update`):
  a door is `{"body": {"mass": 40}, "joints": {"kind": "hinge", "at":
  [-0.5, 0, 0], "limits": [0, 100]}}`, a car `{"vehicle": {"top_speed":
  15}}`. Joint places are metres from the entity's foot in its own frame (x
  forward, y up, z right); `"with": "name"` joins it to another entity.
- In scripts: `game.set_body`, `game.joint` (hinge, ball, fixed, slider,
  rope, spring; with motors), `game.push`, `game.set_vehicle`,
  `game.sit`, `game.drive`, `game.limp`. See "Physics: bodies, joints,
  vehicles, limp figures" in the script reference. Every number has a
  usual value and can be changed.
- `physics_test` tries it without a game: it puts `things` into a copy of
  the world, runs `script`, and tells where each went, whether it tipped
  over, how hard it hit and how far each joint turned. Read `errors`
  first: a wrong field in `body` or `joints` is told there. `hardest_pull`
  of a joint is what to choose its `strength` by.
- A car from words: `model_write` with a part for each wheel, called
  `wheel_fl`, `wheel_fr`, `wheel_rl`, `wheel_rr` (their round side facing
  z), and the front towards +x; then the property `"vehicle": true`. An
  arrow floating over it goes into `"body": {"without": ["arrow"]}`.
  It tips over too easily: lower `roll` or `grip`, or `body.centre`
  lower. It slides: raise `grip`. It drives through people: handle
  `"run_into"`.
- Riding animals: `game.sit(player, horse)` on a creature that walks
  (`game.walk_to`, `game.set_movement`) needs no body: the rider's keys
  walk it with its own walk, run, step and jump (`game.set_movement(settings, id)`), and the engine's walking
  does steps, slopes, falls and water. After `game.stand` it walks by
  itself again. `game.move` on someone who sits stands them up there.
- Bots drive: seat one with `game.sit` (a script on `interact` does), then
  `play_step` with `toward` drives there, turns round when it must and
  stops; `move` drives that way of the world. `play_observe` says "drives
  van", "hinge 'lid' at 45 degrees", "lies limp"; `play_state` has the
  same under `physics`. Events for `play_expect`: `impact`, `run_into`,
  `joint_broke`, `got_up`.
- `examples/demos/contraptions` has one of each: a door, a drawbridge, a
  crane, a seesaw, a van to drive, a raft and people to knock down.

## Taking a city apart

Many buildings within a few seconds: use `game.collapse` for all of them,
not explosions. Blows and loose pieces are simulated one by one, which
is right for a few and far too slow for fifty houses.
- Keep a list of boxes, one for each building, from the ground up with a
  little room around it. `collapse_test {"min": [0,0,0], "max": [7,10,8]}`
  says what of it falls, what stays, how long it takes and how high the
  rubble lies. If it lists grass or dirt, raise `min` y. Towers over
  16,384 cubic metres take several boxes side by side.
- Start all in one tick (up to 64, the rest in the next), each with its own `delay`, growing with the
  distance from the blast, and `toward` pointing away from it: a wave runs
  through the town.
  ```lua
  local function blast(at, houses)
    for _, h in ipairs(houses) do
      local dx = (h.min[1] + h.max[1]) / 2 - at[1]
      local dz = (h.min[3] + h.max[3]) / 2 - at[3]
      local d = math.sqrt(dx * dx + dz * dz)
      game.collapse{name = h.name, min = h.min, max = h.max,
        delay = d / 25, toward = {dx, 0, dz}}
    end
  end
  ```
- The game's part happens in `"collapse"`: `down` false is the moment it
  gives way (shake the view, clear out the furniture and the lamps
  inside), `down` true the landing (damage who is near, score, loot).
- Far away needs nothing from you: each player's machine draws fewer
  and coarser pieces the further a building is.
- `rubble` 0.35 is a heap one can climb; 0 leaves an empty plot. Rubble
  is ordinary voxels: it can be dug, and is saved with the world. A
  save made while buildings wait for their `delay` does not know that
  they were to fall.
- For the one house next to the player add a `game.strike` or two before
  it goes: a few real pieces to bump into beside the many that are only
  drawn.
- Look at it with `play_step` to the middle of the fall and `play_view`;
  `cubiq bench-collapse --houses 50 --seconds 5` times it on a machine.

## Time travel: rewind a game and find when something happened

Every running game records its steps (the bots' inputs and the ticks
they ran), and the game logic is deterministic, so the engine can play
any game again, tick for tick.

- `play_history {}`: the steps so far, with the tick each started.
- `play_rewind {"tick": 300}`: back to tick 300; the game goes on from
  there with play_step, so you can try something else at the same moment.
  What came after is dropped.
- `play_find {"expect": [...]}`: the first tick where every expectation
  passes (play_expect's kinds, plus `{"expect": "gone", "entity":
  "coin3"}` or `"#12"` by id for something that disappeared), and what
  happened in that tick: `changes` (entities that appeared, went, or
  changed props or script, with their scripts), `events`, script `log`
  lines (errors come with a traceback) and `messages`. `stay: true` leaves
  the game at that tick so play_state and play_view show the moment.
  Debug like this: "the door never opened" -> play_find {"expect":
  [{"expect": "prop", "entity": "door", "prop": "open", "equals": true}]};
  not found -> the condition never held; found -> read the changes.
- Replays use the scripts on disk now. Changed a script? play_rewind to
  just before the bug and step again: the same moment with the fix.

## Games as training environments: cubiq gym

Other AIs (reinforcement learners, search, evolution) learn by playing a
game thousands of times. `cubiq gym <project>` runs a project's worlds as
environments over JSON lines on stdin and stdout: `make` (world, bots,
reward), `reset`, `step` (play_step's inputs), `step_all` (several
environments at once, one thread each), `close`. Games run as fast as
the machine allows (hundreds of times real time on one core).

- Observation: the tick, each bot (position, velocity, on ground, HUD,
  screen values, items, score) and the 24 nearest entities to the first
  bot within 60 m.
- Reward (`gym_info` shows the defaults): `win` (game_check's win
  condition) and `win_reward` 10, `trigger_reward` 1 (first entry per
  trigger and bot), `score_prop` "score" with `score_reward` 1 per point,
  `death_reward` -1, `tick_reward` 0, `max_ticks` 9000. `done` at the win,
  `truncated` at max_ticks.
- `gym_episode {"reward": {...}, "steps": [...]}` plays one whole episode
  from a list of steps in a fresh game and returns the reward per step:
  a quick way to see what a scripted run earns, or to check that a
  reward is reachable before handing the game to a learner.
- `examples/gym/cubiq_gym.py` is a Python client (no packages needed).
- playtest_report plays its three skills side by side the same way.
## What real players do: telemetry

`cubiq serve` records what players do to `telemetry/` in the project:
joins and leaves, a position every 2 s, respawns, triggers entered,
dialogue answers, chat lines (counted, never their text) and the game's
`game.track` milestones. Players are salted hashes of their names; the
salt stays on the server. `--no-telemetry` turns it off.

- Mark the milestones that matter: `game.track("coin", player)`,
  `game.track("boss_down", player)`, `game.track("win", player)`. The
  kit already tracks pickup, checkpoint, death, killzone, race_start,
  race_finish, quest_start, quest_done and win.
- `telemetry_report {}`: plays and how long they last, the funnel of
  milestones (share of plays reaching each, median time, how many go on
  from the step before), where players quit, die and stand idle, a heat
  map (8 m cells, top-down) and findings with fixes, worst first.
- Compare with bots: `play_start {"telemetry": true, ...}` records a
  bot game the same way (source "bots"); `telemetry_report {"source":
  "all"}` puts players and bots side by side per step. Players much
  slower than bots at a step means the game is harder than its tests
  think: fix that step, then `playtest_report` again.

## Several agents on one game: team board and claims

Several agents can build one game at the same time. Start one shared
server, `cubiq mcp --project <folder> --http 127.0.0.1:7878`, and point
every agent at `http://127.0.0.1:7878/mcp` (the editor's MCP address
works the same way). Each connection has its own name and its own play
session; the project, worlds and journal are shared. The board is kept in
the project at `team/board.json`, so it outlives the agents.

- `team_join {"name": "builder-1", "role": "builder"}` first: the name goes
  on your edits (undo only reverses your own), tasks, claims and messages.
  Use a name no other agent uses.
- A lead splits the game with `task_add`: one area (`min`/`max`) or set of
  scripts (`files`) per task, `depends_on` for order ("door script" after
  "castle"). Tasks that do not overlap can run at the same time.
- Workers loop: `team_board` (tasks, who does what, live claims, messages
  to you, and `next`), `task_claim {}` (takes the next ready task and
  claims its area and scripts, default 60 minutes; claim it again to
  extend), do the work, `task_update {"id": 3, "status": "done", "note":
  "..."}` (ends its claims), repeat. `blocked` with a note when stuck;
  `open` gives a task back.
- While a claim lasts, other agents' edits, entity changes and script
  writes inside it are refused with error code `conflict`, naming the
  owner, the purpose and the minutes left. Work elsewhere, ask with
  `team_post {"text": "...", "to": "builder-1"}`, or wait. Claims end on
  their own, so a stopped agent never locks a place for good;
  `region_release {"id": 4, "force": true}` clears one sooner.
- `region_claim` claims a box or scripts without a task (a quick fix, a
  test area); `region_release` ends your own claim early.
- Testers: `play_start` on your own connection does not disturb the
  others' games; post bugs to the owner of the task (`team_post`) or add a
  task for them.

## Playing a game as an AI (no graphics)

Cubiq is made for AI first: any game made with it can be played by an AI
from text alone. Use this to play the game yourself (is it fun, is it
fair, can a newcomer find the goal?), to drive an AI opponent or
companion, or to let another AI play it.

- `play_start {"bots": ["ana"]}`, then `play_observe {"bot": "ana"}`:
  what that player perceives, written for reading. One observation:
  - `YOU`: position, the compass direction faced, standing on what
    material, speed, health, zones it is inside.
  - `SCREEN`, `TALK` (who speaks and the numbered answers), `ITEMS`,
    `QUEST` lines: what a player reads on the screen.
  - `SINCE`: what changed since this player last looked: items got or
    lost, health lost, screen values that changed, quest steps, things
    that are gone or appeared, zones entered, shots that hit, messages,
    sounds heard (with their direction) and effects seen. "nothing new"
    when nothing happened.
  - `NEAR`: the nearest things, each with a letter (`A`, `B`...) that
    stays the same from look to look, distance, direction as a clock
    face from where the player faces (12 ahead, 3 right, 6 behind, 9
    left) and as a compass (N is -z, E is +x), height above the
    player's feet, `hidden` when a wall is in between, `IN REACH`
    (within 2.5 m: talk, melee, pick up), hp, how it moves ("coming
    closer 2.1 m/s") and, for the nearest few, a path: its length,
    jumps and gaps on it and the first point to head for.
  - `FARTHER`: everything else counted by kind, with the nearest's
    direction.
  - `YOU CAN`: what can be done right now (answer, touch, walk to).
  - `MAP`: the ground around the player in characters, north up, the
    player `@` in the middle: `.` floor at its level, `+` a step up it
    walks, `^` a ledge to jump up, `#` a wall or too high, `-` lower
    ground it can walk down to, `v` a drop over 3 m or no floor, `~`
    water, `x` deadly (kill zones), `=` a platform, letters the things
    listed in NEAR. Only the characters that appear are explained.
  `format: "json"` gives the same as data (`"both"`: both); `map`,
  `cell`, `radius`, `things` and `paths` set how much is shown.
- `play_turn`: act, then observe, in one call: the loop of an AI player.
  `{"bot": "ana", "go_to": "B", "ticks": 120, "do": {"run": true}}`
  walks a path to thing B around walls, jumping where the path needs
  it, and ends the turn on arrival. `do` takes everything a play_step
  input takes (`move`, `toward`, `jump`, `act`, `chat`, `choose`...);
  `act_on: "C"` aims `do.act` (default "primary") at C's middle:
  `{"bot": "ana", "act_on": "C", "do": {"act": "interact"}}` talks to
  C, `{"bot": "ana", "do": {"choose": 2}}` answers. `ticks` defaults to
  15 (half a second); the game waits between turns, so take your time.
  `others` steers other bots in the same turn, `until` ends it early.
- Letters are kept per player: a thing keeps its letter while it is
  listed, and something that comes back in the same place (a coin
  respawned at the start of a round) keeps the old letter without a
  "gone" and "appeared". A letter can also be given as a thing's name
  or `#id`, or a point `[x, y, z]`.
- Watch for `TURN ENDED`: the reason a turn stopped early ("arrived", a
  trigger, a message).
- Play by intent to spend fewer calls: `play_intent {"bot": "ana",
  "intent": {"do": "pick_up", "target": "B"}}` does the whole job and
  answers once, with `outcome` (`done`, `failed` with why, `interrupted`
  when the bot is hurt, someone talks to it or a cutscene starts, or
  `out_of_time`; call again to go on) and the observation. Intents:
  `go_to`, `pick_up` (walks into it, presses interact, until it is gone
  or items change), `talk_to` (until a conversation opens), `use`
  (interact once: a lever, a door), `attack` (until beaten; `ranged:
  true` shoots from where it stands, `act` picks the key), `flee`
  {`from`, `distance`}, `follow` {`target`, `distance`}, `explore`
  {`toward`?} (walks to ground not walked yet) and `wait` {`until`?}.
  `seconds` is the budget (default 20 game seconds); `stop_if_hurt:
  false` keeps going when hit. Mix intents and turns freely: intents for
  errands, play_turn for fine control (jumps, aiming, answers).
- The player remembers the game: `play_memory {"bot": "ana"}` lists
  every thing it has seen with where and how long ago it last saw it
  (also out of view, and `GONE` once picked up or beaten), how much
  ground it has walked and which directions nearby it has not, its notes
  and how its last intents went. Observations add `REMEMBER` lines for
  the nearest remembered things out of view and `NOTE` lines.
  `play_memory {"bot": "ana", "note": {"plan": "key first, then the
  door"}}` writes a note (null deletes one): keep your plan, codes and
  clues there instead of in your own context.
- Programs that do not speak MCP: `cubiq ai-play <project>` runs the
  game in a terminal as a stream. It writes the observation (ending in
  a line `---`, or one JSON object per line with `--format json`), then
  reads one line per turn: a play_turn as JSON without `bot`
  (`{"go_to": "B", "ticks": 120}`), a play_intent (`{"intent": {"do":
  "explore"}}`), an empty line to wait, `quit` to stop. A bad line answers `ERROR <field>: <message>` and runs nothing.
  `--bots ana,ben` adds players (the stream is the first one's); no
  window or GPU is needed.
- What makes a game easy for an AI to play is the same as for a person:
  give things kinds and names that say what they are ("key_red",
  "exit_door"), put goals on the screen (`game.hud`, screen values), say
  what happened in messages, and keep quests' step texts short and
  concrete. Try your game with `play_turn` from the player's side before
  handing it over.

## Giving the game to players

- When the game plays well (`script_check` clean, a play test passing),
  `game_package {}` makes a folder the owner can hand to anyone: the
  engine program, a copy of the project, a start script (`play.command`
  on macOS, double-clickable; `play.sh` on Linux) and a `README.txt` with
  the controls. It goes to `packages/<project>` in the projects folder,
  or to `out`; `world` picks where players start. Tell the owner the
  folder and the start script from the answer.
- A package runs on the operating system and processor type it was made
  on, and it is a snapshot: after changing the game, call `game_package`
  again (the same folder is updated).
- `cubiq package` (the Mac app and Windows folder) ships each sound written
  in Hum as its source alone, when its WAV is just what the source
  renders: a game with hundreds of Hum sounds stays small. The game makes
  the WAVs on its first start. Sounds imported from files ship as WAV.
- `game.info()` gives scripts the game's `name`, `id` and `version` as
  `cubiq package` was given them (`--name`, `--id`, `--version` or
  `package.toml`), the `engine` version and `packaged`; from source it
  reads `package.toml`. Show the build in the main menu with it instead
  of writing the number into a script.
- The owner plays the project itself, without packaging, with the command
  line `cubiq play <project folder>`: the game only, no editor. You cannot
  open that window for them; give them the command. Test with `play_start`.
- The real game window, with no one at the keyboard (an agent on the
  owner's machine runs these as commands): `cubiq play <folder> --replay
  steps.json` plays a timed list of controls (`[{"t": 0, "walk": [1,
  0]}, {"t": 2, "look_at": [4, 1, 0], "press": ["primary"]}]`; also
  `run`, `jump` (a tap), `hold_jump`, `hold` (left button) and
  `hold_secondary` (right button), which last until a later step changes
  them, `controls` ({"reload": true} holds a game-made control), `look`,
  `track` (a kind), `say`; the mouse: `pointer` [x, y] moves a drawn
  pointer to that place of the view, 0 to 1 from the left and top, and
  keeps it there; `click` "button_id" clicks that button or slot of the
  game screen; `click_at` [x, y] clicks there (the world, or a panel);
  `right` and `shift` change those clicks; `mouse_down` / `mouse_up`
  "left" press and let go at the pointer, for drags; `pad` holds a game
  controller (`{"hold": ["RT"], "left": [0, 1], "right": [0, 0]}`) until a
  later step changes it, instead of walking and pressing with the fields
  above) and quits at its
  end, once every `--shots` picture is taken. A `click` on an element
  the screen does not show is printed and makes the exit code 1. A replay file that cannot be read stops with an
  error (exit code 2) before the window opens. `--shots 2,5,8` saves
  pictures at those seconds after the game is ready (to `--capture`'s
  name with -1, -2...; default shot-1.png) and quits; if the game closes
  before a picture is taken it says how many are missing and exits 1; `--mute` keeps the speakers off; `--background` opens the window
  without taking the focus; `--record DIR` keeps PNG frames
  (`--record-fps`, 15), `sound.wav` and, with ffmpeg installed,
  `video.mp4`. Together: `cubiq play game --replay demo.json --mute
  --background --record out` makes a demo video. It records
  in real time: when the machine draws slower than the frame rate, frames
  repeat, and the last lines printed warn about it. A frame that stands
  still longer than a quarter of a second (a big game bringing in its
  models) counts as a quarter of a second for the replay, `--shots`
  and the recording, so none of them loses time to it. `sound.wav` is
  written as the recording goes, so a recording stopped with Ctrl+C or
  a crash keeps its sound; `--record-size 1280x720` sets the window's
  size in pixels (and so the pictures'); a missing ffmpeg is said at
  the start, with the command that makes the video later.
- Games keep their copy of the project in `.voxel/play/` (the editor's
  `server`, MCP plays in `game-0`, `game-1`...): a later start writes
  only the files that changed, so a project of thousands of models
  starts quickly from its second start. `cubiq play` and Play in the
  editor do not copy models and prefabs at all: they read the
  project's own, so change those between games, not during one. The
  folder can be deleted at any time no game runs.
- Setting up on a new machine (`scripts/install-from-source.sh`, `cubiq doctor`,
  `cubiq mcp-config`, `cubiq new`) is described in the repository's
  README.md and AGENTS.md.

## Is the game OK? game_check

- `game_check` answers "does this game work?" with no human playing. It
  plays the open world (or `world`) headlessly to the end with bot
  players (default 2) and returns `passed`, a plain-English `summary`,
  `checks` [{name, passed, level, detail}] (failures first), `goals`,
  `win`, `perf`, `players`, `errors` and `suggestions`.
- Goals: pass `goals` (trigger or entity names), or it finds them:
  entities named or of a kind like goal, finish, exit, win, flag, coin,
  star, gem, treasure, chest, trophy, portal, checkpoint; failing that,
  every trigger that isn't a hazard (lava, kill, spike, ...). Per goal it
  reports the path from every spawn (reachable, length, jumps, where a
  blocked path ends), then really drives the bots there through the game
  server, following the path, jumping ledges and gaps (at the speed that
  lands each jump) and re-planning when stuck or sent back to a
  checkpoint. Where only a moving platform (kind `"platform"`, `move` or
  `points`) leads on, the bots ride it: they walk to a firm place next to
  one stop, wait for it to arrive, jump on, stand in its middle and jump
  off at the next stop. Each goal says whether it was reached (tick, seconds) or where the closest player
  got stuck (`stuck_at`, `closest_m`). Default 90 game seconds a goal
  (`time_limit_s`).
- Large worlds: one check takes at most `max_minutes` of real time
  (default 5). When they are up it stops where it is and still reports
  everything it saw; goals it had no time for are marked `out_of_time`
  and `finished in time` is a warning. Goals the check found by itself
  and never tried do not fail it; goals you named do. So for a large game
  name the few `goals` and the `win` that matter, or give it more time,
  and keep that with `remember: true`.
- Winning: `win` is what the scripts show when the game is won:
  `{"hud_contains": "you win"}`, `{"message_contains": "level complete"}`
  or `{"prop": "score", "at_least": 10}` (`equals` instead of
  `at_least`; `entity` to read the prop off a named entity).
- Fighting: when the game has enemies (anything with an `hp` prop that
  is not a player and not `hostile: false`, or a `kit/spawner`) and the
  bots hold a weapon (`kit/weapon`), the bots fight after the goals:
  each aims at the nearest enemy, attacks when it is in range and walks
  closer when out of range or when its shots do not hurt it, until the
  `win` shows or `time_limit_s` (at least 60 s) is up. `fight` in the
  answer says how many attacks, enemies beaten and bot deaths. So arena
  and wave games are checked with `{"win": {"hud_contains": "you win"}}`
  and no goals.
- Also checked: nothing fell out of the world (fell_out events, players
  40 m under the lowest spawn); script and server errors, grouped, with
  script:line (`scripts/main.luau:3`); entity counts that run away
  (over 5000, or growing fast) and piles of debris; server tick time p50 /
  p95 / max against the 33 ms budget (warning over 8 ms at p95, measured
  on this machine; a debug build is several times slower); bandwidth per
  player (counted from the messages, the same everywhere); multiplayer
  sync (prediction corrections). `render_perf: true` also times
  rendering from the first spawn when a GPU renderer is attached.
- Everything but the timings is the same on every run of the same world.
  `save_as: "name"` saves the run as a play test (the bots' inputs, plus
  checks that each trigger goal is entered, the win shows and there are
  no errors), replays it in a fresh game and says whether it passed.
- `game_check_all` runs game_check on every world (goals found
  automatically) and every saved play test, as one PASS/FAIL table with
  the first problem of each. Run it after changing scripts, materials or
  prefabs that many levels share.
- Quests: when the world has quests and someone to talk to
  (`kit/talker` with a `dialogue`), the first bot plays them before the
  fight: it talks to the quest giver, picks the dialogue answers that
  start or move a quest along, then walks, picks up and fights for each
  step until the quest is done. `quests` in the answer says how many
  were started and finished, and where a bot got stuck. A quest that
  does not finish is a warning; the `win` still decides PASS.
- Races: goals named in order (start, gate_1, gate_2, ..., finish, or a
  `kit/race` course) are driven in that order, not nearest first.
- Remember the settings: `remember: true` saves this call's `goals`,
  `win`, `time_limit_s` and `max_minutes` to `tests/checks/<world>.json`. A later
  `game_check` with no goals and no win uses them, and so do
  `game_check_all` and `cubiq check`. `template_apply` writes them for
  you. Save them once the game passes, so every later check (and the
  nightly bot farm) knows what winning looks like.
- From a terminal: `cubiq check <project>` runs game_check_all and
  prints the table; exit code 0 = all passed, 1 = something failed.
  `--max-minutes N` is the real time per world, `--json FILE` writes the
  full result.
- Fix the first suggestion, run game_check again, repeat until PASS.
- `skill`: "expert" (default), "casual" or "novice" bots; see
  `playtest_report` below for what each does.


## The design file: know when the game is done

Write what the game must be before building it, as data the engine can
check: `design.toml` in the project folder.

- `design_get {}`: the design, or (no design yet, `exists: false`) an
  example to start from.
- `design_save {"design": {...}}`: title, pitch, genre, core_loop, win,
  lose, win_condition (what bots look for, like {"hud_contains":
  "wins"}), players [min, max], and one `level` per world:
  - `world`, `about`, `generator` ("flat", "terrain"...),
  - `has`: counts the world must hold, each one of `kind` (entity kind),
    `script` (entities with that script) or `prefab` (stamps of it),
    with `min` and/or `max` and a `why`,
  - `time_of_day` [from, to] hours, `playable` (default true: bots must
    win it),
  - `pacing`: win_min_s / win_max_s (a casual player's time to win),
    first_goal_max_s, longest_wait_max_s, novices_win, overall_min
    (playtest_report's overall score).
  Plus `assets` (scripts, screens, cutscenes, dialogues, quests, sounds,
  effects, prefabs that must exist by name) and raw `check`s (the agent
  benchmark's format: a tool call and what its answer must say).
- `design_check {}`: every line against the project: done/total, each
  line with what was found and `how` to fix it, and `next`, the first
  thing to do. `{"play": false}` skips game_check and playtest_report for
  a quick look (a second or two). It reads the saved project with a
  second, read-only server, so it never disturbs a running game.
- The loop: design_save, build, design_check, fix `next`, repeat until
  `complete: true`. Change the design when the person changes their mind,
  not to make a check pass.

## Before you call a game finished

First play it once from the first screen to the ending, in one go, the way
a person would: through its own screens and keys, without `play_eval`
gifts, teleports or jumps to a later part. Testing it in pieces misses
what breaks between the pieces. Then:

- `play_press` on every screen (`{"open": {"act": "interact"}}` at a
  shop, `{"open": {"act": "menu"}}` for the menu): it reads two seconds
  before each press, as people do, and lists buttons that fail, do
  nothing or only make a sound. Look at each of those: many are fine (the
  page is already open), one may be a shop that no longer sells. A bot that clicks in the same moment a screen opens does not
  notice a button that goes dead a second later.
- No line starting with ERROR in `play_events` after all of it.
- Use each field of a table for one thing. A game where `s.at` was the
  village in one script and "here" or "away" in another lost its whole
  market.

A game can pass every check and still be thin. These are the things that
people who judged games made with the engine marked down most; they are
about games in general, not about tools. Play the game from start to end
with bots (`play_step`, `play_eval` to jump to a late moment) and ask:

- Does the middle bring something new? A second half that repeats the
  first with bigger numbers is the most common weakness: add a new enemy,
  rule, place or tool about every third of the way.
- Does danger grow faster than the player does? Try the last wave or room
  with what a good player has by then. If nothing can go wrong, raise it.
- Is there one best choice? Play once with only the strongest weapon,
  tower or route. If that wins easily, give the others a job it cannot do.
- Is there always something worth buying? Work out what a player has
  earned near the end and what is left to spend it on.
- Can everything be reached and used? Walk a bot to every chest, door and
  item (`nav_path`, `game_check`).
- Does the player always know what to do and why something failed? Every
  refused action says why on the screen, and a day, level or puzzle that
  can no longer be won ends or offers a restart by itself.
- Do messages wait for each other? Look at the screen in the busiest
  moment (`play_view`, `glass_preview`): nothing covers anything else, no
  text is cut, and numbers and plurals are right ("1 coin").
- Is the light right? Look at every room and time of day with
  `render_views`: neither washed out white nor too dark to read.
- Does it end well? Winning and losing each say so, sum up what the
  player did and offer another go.

## Is it fun? playtest_report

game_check says whether a game works; `playtest_report` says whether it
plays well. Run it once game_check passes.

- It plays the world three times with one bot each: `expert` (runs, the
  best line, exact jumps), `casual` (walks) and `novice` (walks, stops to
  look around every few seconds, misjudges the speed of some gap jumps).
  `skills` picks fewer. `game_check {"skill": "novice"}` plays one.
- Per skill: seconds to win, seconds to the first goal, the longest
  stretch with nothing reached, deaths (fight deaths, falls caught by a
  kill zone or checkpoint, falling out), where it got stuck.
- `difficulty_curve`: per goal, novice time over expert time. Rising
  means the game gets harder as it goes (usually good); `curve_shape`
  says rising, flat, falling or spiky.
- `scores` out of 100: completable (share of skills that win), pacing
  (a quick first goal, no long waits, not too short or long), challenge
  (novices clearly slower or dying a little, but still winning) and
  overall.
- `problems`, most important first, each with a `fix`: nothing_to_do,
  unwinnable, too_hard_for_novices, slow_start (first goal over 20 s),
  dull_stretch (over 30 s with nothing reached), too_short (under 30 s),
  too_long (over 15 min), no_challenge, deaths, win_unclear,
  script_errors, quests_unfinished. `pin: true` pins each one that has a
  place (tag "playtest") so the person sees them in the editor.
- Aim for an overall score of 80 or more. Bots fight the same at every
  skill, so in fighting games the curve says less: look at deaths.

## The agent benchmark: how good is an AI at making games here?

A fixed set of game-making tasks with automatic scores, so the engine's
makers (and you) can see whether a change to the tools or this guide
helps agents or hurts them.

- `agent_bench_list {}`: the tasks, easiest first. Each has a brief (what
  a person asks for, word for word) and a starting project (empty, or a
  template with something broken on purpose). What is checked is not
  listed: the brief is all a maker gets, as with a real request.
- `agent_bench_score {"task": "coin-hunt"}` scores the open project
  against a task: points per check, with what each check found, and
  `passed` when every check passes. Changes nothing. When the server
  keeps a call log it adds the effort: calls, failed calls, bytes sent
  and read (about four bytes per model token) and minutes.
- The call log: start the server with the environment variable
  `CUBIQ_CALL_LOG=<file>` and every tool call adds one JSON line (tool,
  arguments, ok, error, bytes, milliseconds).
- From a terminal: `cubiq agent-bench list`, `cubiq agent-bench setup
  <task> <folder>` (the starting project), `cubiq agent-bench score <task>
  <folder> --log calls.jsonl`, `cubiq agent-bench prompt <task>` (the
  exact prompt a live agent gets).
- `cubiq agent-bench replay` replays every task's reference solution in a
  fresh project and fails unless each scores full marks (and unless the
  starting project scores less). CI runs it on every change.
  `scripts/agent-bench.sh` gives every brief to a live agent (Claude
  Code), scores the games and writes `report.md`; the "Agent benchmark"
  workflow runs it weekly when the repository has an `ANTHROPIC_API_KEY`
  secret.
- A new task is a folder in `crates/voxel-mcp/agent-bench/<id>/` with
  `task.toml` (brief, start, checks) and `solution.jsonl` (one
  `{"tool": ..., "args": ...}` per line), listed in `agentbench.rs`. A
  check is a tool call plus a JSON pointer into its answer and a test:
  `eq`, `one_of`, `gte`, `lte`, `contains`, `ok = false`; `count_where =
  ["kind", "coin"]` counts matching items of a list, `count_like =
  ["name", ["road", "gravel"]]` those whose text has one of the words, `sum = "count"` adds a field.
