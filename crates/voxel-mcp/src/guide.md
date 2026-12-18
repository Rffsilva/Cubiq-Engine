# Voxel engine: guide for agents

You are driving a voxel game engine. A **project** is a folder holding one
game. A project has **worlds** (levels, maps). A world is a **generator**
(flat ground, procedural terrain, nothing) plus a journal of **edits**.

## Start here

1. `project_overview {}`: the whole project in one call: worlds (size,
   last change, entities, checkpoints), assets by kind, saved tests,
   open notes, warnings and `next` calls. No project open? It lists them.
2. `world_describe {}`: the open world in one call (see "Understanding a
   world fast"), then `world_text_map` and `render_view`.
3. `tool_help {"task": "what you want to do"}`: the few tools that matter
   for a job, out of ~150, with the guide section that explains them.
4. `recipe {}`: step-by-step workflows (`build_level`, `fix_notes`,
   `playtest`, `make_game`), also offered as MCP prompts.
5. Build, then prove it (`world_check`, `test_save`, `play_test_save`),
   then tell the person (`note_add` with `capture: true`).
6. End the session with `report_make`: one page that shows the person
   what you did (see "Showing the person your work").

## Finding tools

- `tool_help {}` is the index: tool groups (start, inspect, author,
  assets, render, test, play, script, nav, audio, effects, cutscenes,
  lighting, notes, jobs), one line each with their tool names.
- `tool_help {"group": "notes"}`: one line per tool in a group.
- `tool_help {"task": "pin a comment"}`: plain words in, the most
  relevant tools, guide sections and recipes out.
- `tool_help {"tool": "edit"}`: the full description, every input
  (type, required, meaning) and an example call to start from.
- The index is built from the live tool list, so it is always current.

## Scale and coordinates

- Metres, right-handed, **y is up**. Ground is usually near y = 0.
- One voxel is **0.0625 m** (6.25 cm, 16 voxels per metre). A person is
  about 1.8 m tall: 29 voxels. A door is about 1 m by 2.1 m.
- Shapes smaller than half a voxel are refused; a feature thinner than one
  voxel will not show.
- Worlds are effectively unlimited; coordinates are accepted to +-100 km.

## Workflow

0. In a project that already exists, call `pin_list` first: the owner's
   notes say what to work on (see "Owner feedback pins").
1. `project_create` (or `project_open`), then `world_create` with the
   `flat` generator for hand-built levels or `terrain` for open landscapes.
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

Name experiments clearly (`level-1-moat-try`, not `test2`), write a note
on each checkpoint, and tell the person which checkpoint or snapshot to
go back to if they do not like the result.

## Materials and colours

- `material_list` shows the built-in materials (grass, dirt, rock, bark,
  ...) and the project's own.
- `material_define` makes a project material with an exact colour:
  `{"name": "lava", "color": "#ff5a1f", "emission": 0.8}`. Use the name in
  any op. Defining an existing name changes it, and every voxel using it
  recolours in every world of the project: handy for team colours or
  trying a palette.
- Give materials meaningful names (`roof_tile`, `team_red`), not colours,
  so a later recolour still reads right.
- Materials can shine (`roughness` under 0.5), be `metal` (gold, copper,
  steel), glow (`emission`, also lights up at night) and have per-voxel
  `variation` (0 plastic, 0.2 stone, higher gravel). Always look with
  `material_preview` (a ball and a block per material) before using one.
- Light belongs to each world. `lighting_set {"time": 17.5}` gives a warm
  dusk with long shadows, `{"time": 0}` a moonlit night, `{}` the classic
  afternoon. Also: `fog_m` (small = thick fog), `ambient` (sky light,
  lighter shadows), `bounce` (light reflected off the ground under
  overhangs), `exposure`, `glow`, and colour overrides. Compare times
  with `lighting_preview` from one camera before choosing.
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

## Prefabs: build once, place many

- Build a thing once (a house, tree, lamp post, wall segment), then
  `prefab_from_region` with a box around it. Start the box at the ground
  surface (use `ground_height`) so the ground under it is not copied.
- `prefab_import_vox` brings in MagicaVoxel `.vox` files placed inside the
  project (for example `assets/import/`). One .vox voxel is one 6.25 cm
  engine voxel, so a 32-voxel-tall .vox model is 2 m tall. Its colours
  become exact project materials named after the prefab (`tree_0`,
  `tree_1`, ...), reused when a colour already exists; pass
  `exact_colours: false` to snap to the nearest built-in instead.
- `prefab_import_mesh` brings in ordinary 3D models (.gltf, .glb, .obj)
  from the same place. Give `size_m` (longest side in metres, e.g. 3 for a
  small tree); leave it out only when the file is already in metres. Use
  `up: "z"` for Blender files exported without axis conversion, and
  `solid: false` for open shells such as a house you want to walk into.
  Textures and colours are reduced to at most `max_colours` (default 16)
  exact project materials, like .vox imports.
- To build or change one model on its own, use the workshop:
  `workshop_open {"prefab": "chair"}` opens a world of its own with a build
  box on a concrete floor (an existing prefab is placed in it). Build with
  `edit` inside the box, look with `render_view`, use `workshop_mirror` to
  copy one half onto the other for symmetric things, then `workshop_save`.
  Small detailed props (tools, weapons, furniture) can use `detail: 2` or
  `4` (3.125 or 1.5625 cm voxels): the workshop shows them 2x or 4x bigger,
  so a 0.5 m chair at detail 2 is built 1 m tall. `world_open` goes back
  to the level.
- `prefab_preview` shows a prefab from four sides without touching a world.
- Place copies with the `edit` tool's `stamp` op:
  `{"op": "stamp", "prefab": "house", "at": [x, ground_y, z], "rotation": 90}`.
  `at` is the bottom centre; rotation is 0, 90, 180 or 270; `mirror`
  flips it; `carve_air: true` also clears the world where the prefab is
  empty (to cut a doorway into a hill, say). Stamps batch, undo and replay
  like any edit, and a placed copy never changes if the prefab is later
  replaced or deleted.

## Making it a game

- Entities are the things in a level that are not voxels:
  `entity_place {"kind": "spawn", "pos": [x, ground_y, z]}` where players
  appear (place several for multiplayer), `"trigger"` boxes that notice
  players walking in, `"prop"` with a `model` (a prefab drawn as its own
  object), `"platform"` (a solid box of `size` that players stand on and
  ride when scripts move it), or any kind of your own (`coin`, `door`)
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
  `game.on("join", fn)` and timers. Scripts are deterministic (no clock;
  use `game.time()` and `game.random()`), so a multiplayer game runs the
  same for everyone.
- Physics: when a dig leaves a piece of the world with nothing holding it
  up, the piece breaks off and falls as a `debris` entity (scripts get a
  `break` event; `game.impulse` shoves debris). Check a build with
  `world_loose_pieces` around it: floating parts show up there.
- Animation: characters are rigs, rigid voxel parts (each a prefab) on
  pivots, with keyframed clips. Every player uses the built-in "player"
  rig, which plays idle, walk, run, jump and fall by itself. Start a new
  character with `rig_get` on "player", change parts (make finer models in
  the model workshop), `rig_save` it, and add clips with `clip_save`.
  Always look with `rig_preview` (a clip frame by frame) before using it.
  Give an entity a rig (`rig` field) and scripts play clips with
  `game.play(id, "wave")`.
- Sound: the engine makes its own sounds from materials (footsteps on
  stone, wood, metal, grass...; digging, building, pieces breaking off,
  landings), muffles them behind walls and echoes them in caves. Scripts
  add sounds with `game.sound(name, pos)`; `sound_list` shows the names,
  `sound_import` adds WAV files. You cannot hear, so check with numbers
  and pictures: `sound_preview` (one sound), `audio_probe` (is this place
  echoing, is that source behind a wall) and `audio_scene` (a moment of a
  game mixed for a listener: balance shows left/right).

## Game kit: ready-made behaviours and templates

- Start a game from a template, then make it your own. `template_list`
  shows them (coin hunt, race, arena survival, parkour); `template_apply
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
  `kit/enemy` (chases and hurts players; beaten by jumping on it),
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

## Procedural graphs: rules instead of hand placement

- For anything that follows a rule (terraces on a hill, rock on every
  cliff, a forest thinning out uphill, a sunken road with grass verges),
  write a graph with `graph_save` instead of hundreds of edits. Nodes are
  numbers over the ground; outputs `raise`, `paint` and `scatter` use them.
- Tune it with `graph_preview` (a map per node) and run it with the edit
  tool: `{"op": "graph", "graph": "name", "min": [x, z], "max": [x, z]}`.
  Areas up to 128 m a side (raise up to 64 m); tile bigger areas. One
  undo step. Another `seed` gives another layout.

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
- Rivers are filled with the project material named `water`; there is no
  built-in one, so make it first with `material_define` (a blue, smooth
  material), or the bed stays dry. The water is still voxels: it looks
  right running level or downhill, so route rivers along low ground.
- `follow_ground: false` uses the points' own heights: bridges, ramps, a
  wall with a level top.
- Look before building with `spline_preview` (same fields under
  `"spline"`, nothing changes): a top-down map plus the length, the
  steepest slope (roads over about 15% get a warning), the deepest cut
  and the area changed. Trees and buildings under the curve count as
  ground, so clear the way or go round. One spline is at most 256 m long
  and 64 points; chain several for more, sharing end points.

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

## AI characters and navigation

- Non-player characters walk with the same moves as players. In a game
  script: `game.walk_to(id, pos)`, `game.follow(id, player, 2)`,
  `game.stop(id)`, `game.path(a, b)` and `game.can_see(a, b)`; the
  `"arrive"` and `"stuck"` events say how it went. Give them
  `rig = "player"` to animate.
- Check a level before writing the AI: `nav_map` (where a character can
  stand, with an optional path drawn), `nav_path` (the corners of a
  path, and whether it reaches) and `nav_sight` (what blocks a line of
  sight). In play sessions, `play_expect` can wait for the `"arrived"` or
  `"stuck"` events.
- A path that does not reach usually means a gap, a ledge over 0.85 m, a
  drop over 3 m, or a doorway narrower than about 0.6 m or lower than
  1.8 m.

## Cutscenes

- A cutscene is a camera move through keys ({t, pos, look_at, fov, cut,
  hold}) with captions, saved with `cutscene_save`. Point every key's
  `look_at` at the subject; 3 to 5 seconds between keys feels calm.
- Check it with `cutscene_preview` (frames with bars and captions, as
  players see them), fix framing, save again.
- A script plays it: `game.cutscene(player, name)` (nil = everyone).
  Players' characters stand still while they watch.

## Game screens (HUD and menus)

- A screen is a list of elements (text, panel, bar, button) pinned to an
  anchor (top_left ... bottom_right, center), saved with `screen_save`.
  Sizes are pixels of a 1920x1080 screen and scale with the height.
  `screen_save`'s description has a full HUD + pause menu example.
- Text shows values with `{name}`; bars fill from `value` / `max`;
  `show_if` hides an element until a value is set (use it for menus that
  come and go). List panels before what sits on them.
- Put example values in `preview` and check with `screen_preview`: it
  draws the screen over the world and warns about elements off the
  screen, overlapping buttons, text too wide for its box and values
  that are used but not given. Pass `aspects: [[1080,1080],[2560,1080]]`
  to check square and very wide screens too.
- Scripts: `game.ui(player, name)` shows it, `game.ui_set(player, key,
  value)` sets values (nil removes), and `game.on("ui_click", function(p,
  button, screen) ... end)` hears button clicks.

## Dialogue and player data

- A dialogue is a conversation: nodes (what someone says) joined by
  choices (what the player answers), saved with `dialogue_save`. Its
  description has a full example. Each choice has a `goto` (a node id or
  "end"), and optionally `if` (offered only while a saved value is set or
  an item is held; "!key" for the opposite) and `set` (values saved to
  the player when picked).
- Run `dialogue_check` after every change: it lists every problem
  (gotos that point nowhere, unreachable nodes, empty text) and writes
  every path out as a text tree. Read the tree as the player would.
- A script starts it: `game.talk(player, name)`, usually from a trigger's
  `enter`. The player's character stands still while they talk. The
  `"choice"` and `"talk_end"` events tell scripts what was picked.
- Player data is what the game remembers about each player: values
  (`game.data` / `game.set_data`) and items (`game.give`, `game.take`,
  `game.count`, `game.items`). It is saved by player name and is back
  the next time they join, so use it for progress, quests and inventory.
  Dialogue text shows it with `{key}`.
- Test it with bots: `play_start`, walk a bot into the trigger, then
  `play_state` shows the bot's `dialogue` (text and answers) and `items`;
  `play_step` with `{"bot": "ana", "choose": 1}` picks an answer.
  `play_expect` knows the events "dialogue_choice" and "dialogue_end"
  (`trigger` is the dialogue's name). Each `play_start` begins with empty
  player data.

## Owner feedback pins

The owner directs the work by pointing: in the editor they click a spot
(or select a box, or click an entity) and type a note such as "make this
wall taller". Each note is a numbered pin saved with the camera they were
looking through.

- **Call `pin_list` at the start of every session**, and again whenever
  the owner says they left notes. It lists the open pins with the exact
  position, the material the pin sits on, materials and entities nearby,
  the selection box or entity it is about, and `edits_since` (how much
  the world changed after the note was written).
- `pin_view {id}` returns two pictures: the owner's own view when they
  placed the pin, and a close-up, with the pin marked. Look at it before
  changing anything: "this" and "here" in the note mean what the pin
  marks in that view.
- Do the work, check it (render from the pin's `camera` again), then
  `pin_resolve {id, reply}` with one or two plain sentences: what you
  changed, or why you did not. The owner reads the reply in the editor.
  The owner is not a game developer: no jargon, no coordinates unless
  they help.
- Not sure what the note means? `pin_resolve {id, reply, done: false}`
  writes a question back and leaves the pin open. Do not guess at big
  changes.
- `pin_add {pos, text, camera}` leaves your own note for the owner at a
  place: a question, or something they should look at. Give a `camera`
  that frames it well; clicking the pin flies the owner there.

## Seeing what you built

- `render_view`: a picture from any camera ({position, look_at} is
  easiest). Add `markers` to label world points on it. The picture comes
  back inline and is saved in the project's `.voxel/renders`.
- `render_views`: four or eight views around a target in one contact
  sheet. The fastest way to check something from every side.
- `render_map`: top-down map with a coordinate grid and scale bar, for
  layouts, paths and spacing.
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

## Notes: pointing at things

Notes are pins with a comment, on a point (`pos`), a box (`area`), a level
entity (`entity`) or nowhere in particular. They are how the person and you
point at things for each other. They live in the project's `notes/` folder
(one TOML file each, picture `notes/<id>.png`), are not world edits (no
undo, no journal) and every editor sees them.

When the person says "I left notes", "look at my pins" or "fix what I
marked":

1. `note_list` (open notes of the open world, one line each: id, place,
   author, text, replies).
2. `note_show` for a picture with every note drawn as `#id` (areas outlined
   in yellow); `note_show {"ids": [4]}` uses the note's saved camera, the
   view the person had when writing it. `note_get` gives the full note, its
   camera and picture path. `render_view` with `show_notes: true` marks
   notes on any picture.
3. Fix it, look again (`render_view`, `note_show`).
4. `note_resolve {"id": 4, "reply": "what you did"}`. The person reads the
   reply in the notes panel. If unsure what they meant, `note_reply` with
   a question and leave it open.

You can leave notes too: after a change worth reviewing, or to ask
something, `note_add {"text": "...", "pos": [x, y, z], "capture": true}`
pins it with a picture (the editor viewport when connected, else a render
looking at the place). Tag them (`"tags": ["question"]`) so they can be
filtered with `note_list {"tag": "question"}`. `note_show {"live": true}`
moves the person's editor camera to the notes. Prefer resolving over
`note_delete`: done notes are the record of what changed and why.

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

A good loop: build one feature, `world_check` it, look at it with
`render_views`, then save the checks with `test_save`. Run `test_run`
after every larger change.

## Engine benchmarks and self test

- `selftest_run` checks the GPU renders correctly on this machine (seconds).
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
- `play_step` runs ticks (30 per second). Steer bots with `move` [x, z]
  or `toward` a point (straight line; walls are not avoided), plus
  `jump`, `run`, a one-time `action` (dig/build), `chat` or `choose`
  (an answer in a conversation). End early
  with `until` (a trigger entered, everyone arrived, a message).
- `play_state`, `play_events` and `play_view` (through a bot's eyes)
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
- Playing never changes the project; `play_stop` ends the game.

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
  server, following the path, jumping and re-planning when stuck, and
  says whether it was reached (tick, seconds) or where the closest player
  got stuck (`stuck_at`, `closest_m`). Default 90 game seconds a goal
  (`time_limit_s`).
- Winning: `win` is what the scripts show when the game is won:
  `{"hud_contains": "you win"}`, `{"message_contains": "level complete"}`
  or `{"prop": "score", "at_least": 10}` (`equals` instead of
  `at_least`; `entity` to read the prop off a named entity).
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
- Fix the first suggestion, run game_check again, repeat until PASS.

