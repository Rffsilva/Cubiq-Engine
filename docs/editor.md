# The editor

`cubiq edit <project>` opens a project (creating it if the folder is new)
in a window with the world in the middle and panels around it.

```sh
cubiq edit ~/games/my-game                       # open or create
cubiq edit ~/games/my-game --generator layered   # new project: hills, biomes, trees
cubiq edit ~/games/my-game --mcp-port 7781       # also let an AI agent drive it
```

To play a project as a player would, with no editor around it, use
`cubiq play ~/games/my-game` (Esc quits). `cubiq new <folder> --template
coin_hunt` makes a project that is a working game from the start.

With `--mcp-port`, the editor serves the same MCP tools as `cubiq mcp`
over HTTP at `http://127.0.0.1:<port>/mcp`, on the same open project. What
an agent changes shows up in the window at once, and `viewport_capture`
gives the agent a screenshot of the window. Every button in the editor runs
a command an agent can run too, so there is nothing only a person can do.

![The editor with the Library tab and a hut prefab being stamped](images/editor-library.png)

## Moving around

Right-drag to look, WASD to move, E or Space up, Q or Ctrl down, Shift for
speed. Keys 1 to 4 pick a speed (6, 20, 60, 250 m/s). F1 hides the panels.
(On Linux and Windows Ctrl is the shortcut key, as in Ctrl+Z, so only Q
goes down there.)

## Build tab: tools

| Tool | Key | What it does |
|---|---|---|
| Brush | B | Click to carve, fill, paint or pattern-paint a sphere, or pour water. `[` and `]` change the radius. |
| Select | V | Click two corners to select a box; fill, carve, paint, replace, pattern-paint or scatter over it. Delete carves it. |
| Sculpt | G | Drag across the ground to raise, lower, flatten, smooth or erode it. One drag is one undo step. |
| Stamp | T | Click to place the prefab picked in the Library. R turns it 90 degrees. |
| Pin | P | Click on anything and type what should change there, for your AI agent (see *Pins* below). |

**Pattern painting.** Real ground is never one colour. The brush's
*Pattern* mode (and the selection's *Pattern* button) mixes the tool
material with a second one: *Patches* (moss on stone), *Speckle*
(gravel), *Layers* (rock strata), *Height* (bottom to top) or *Slope*
(first material on flat ground, second on steep sides). *Skin* paints only
the outer metres; 0 paints all the way through.

**Water.** The brush's *Water* mode pours water into a hollow: set the
*depth* and click the lowest point of a pit, a pond bed or a dry river.
Water floods outwards from there up to that depth above the click and
stops at the banks, like filling a bath. If it would spill over a low
bank (the search covers 16 m each way from the click) nothing is filled
and the message says where: raise the bank or use less depth. Click a
water surface to raise it. One click is one undo step.

Water is a built-in material that characters swim in: they float with
their head out, Space swims up, and swimming into a low bank climbs out.
Nothing collides with it, so debris sinks through it and shots pass. One
sees into it, less the deeper it is. It **does not flow** (dig through a bank and the water stays put; pour again after
changing the land). Agents use the `fill_water` op of the `edit` tool
and `water_preview` to count the water and check for leaks first.

**Scatter.** Pick a prefab in the Library (a tree, a rock), select a box
over the area and press *Scatter*: copies land on the ground at the
density you set, skipping cliffs, each turned at random. The whole scatter
is one undo step. Agents do the same with the `scatter` op and can mix
several prefabs, limit it to some ground materials or heights.

Cmd+Z undoes your own last change (an agent's changes have their own undo),
Shift+Cmd+Z or Cmd+Y redoes.

## Look tab: lighting and materials

![The Look tab at dusk](images/editor-lighting.png)

**Lighting** belongs to the world and is saved with it
(`worlds/<world>/lighting.toml`), so every player sees the same sky.

- *Time of day* off keeps the classic fixed afternoon sun. Turn it on and
  the *hour* slider moves the sun: warm low light at dawn and dusk, a dim
  blue moon at night. Dawn, Morning, Noon, Dusk and Night jump there.
- *Sunrise direction* turns where the sun comes up; *noon sun height* is
  how high it climbs (low for long shadows all day).
- *Sky light* is the soft light from the whole sky: more of it lightens
  shadows. *Bounced light* is sunlight reflected off the ground onto
  ceilings, overhangs and the undersides of things.
- *Fog distance* small makes thick fog; *exposure* brightens the picture;
  *glow* sets how bright glowing materials are.
- *Colours* overrides the sun, sky, horizon (and fog) and ground colours.

Sliders show their effect at once and save when you let go.

**Materials.** Pick a material to edit it, or *New material*. Built-in
materials can't change: opening one starts a copy (`my_rock`). Settings:
colour, *roughness* (below 0.5 a material shines and reflects the sky),
*metal* (highlights take its colour: gold, copper, steel), *glow* (lamps,
lava, screens; shows at night), *speckle* (per-voxel brightness
differences: 0 looks like plastic, 0.2 like stone) and *Liquid* (characters
swim in it and nothing collides with it, like the built-in `water`: use it
for lava or a swamp) and *Transparency* (0 solid, 1 clear: glass, ice, water). Saving a material that is
already used recolours it everywhere.

Agents use `lighting_get`, `lighting_set`, `lighting_preview` (one camera
at several hours) and `material_define`, `material_preview`.

## Graphs tab: procedural rules

A graph is a small recipe of rules over the ground, written as JSON and
saved in `assets/graphs/<name>.json`. *Nodes* compute a number at every
point: `noise`, `height`, `slope`, `distance` to a path, and maths
(`add`, `mul`, `remap`, `threshold`, `blend`, `terrace`...). *Outputs* use
them, in order: `raise` moves the ground up or down, `paint` paints its
skin where a mask is on, `scatter` places prefabs with the mask as the
chance. *New* starts from an example (change `CHANGE_ME` to one of your
prefabs). Select a box with the Select tool and press *Run on selection*:
the whole result is one undo step, and it is stored in the journal, so
every player sees the same thing. Change *seed* for another layout from
the same rules.

Agents use `graph_save`, `graph_preview` (maps of the nodes, to tune them
before running) and the edit tool's `graph` op.

## Effects: particles

The *Effects* bottom tab lists the particle effects: the built-in `dust`,
`debris`, `sparks`, `smoke` and `splash`, and your own in
`assets/effects/<name>.toml`. Pick one to edit its numbers as text (how
many particles, how fast, how far they spread, gravity, size, which
materials). *Show here* plays it in front of the camera (tick *repeat*
to loop it while you tune), *Save* stores it for the whole project.
While you play, digging and building throw dust of the material you
touched and pieces that break off throw debris; scripts fire any effect
with `game.effect(name, pos)`, and every player near it sees it.

Agents use `effect_save`, `effect_preview` (a strip of moments) and the
other `effect_*` tools.

## AI paths: where characters can walk

![The AI paths tab: a path round a cliff edge](images/editor-ai-paths.png)

Game characters that scripts send walking (`game.walk_to`,
`game.follow`) find their own way round walls, up steps and over hills.
The *AI paths* bottom tab shows what they will do. Point the middle of
the view at the ground and press *Start here*, then at another place and
*Goal here*, then *Find path*: yellow dots show the path (orange where
the character must jump), and the text says whether it reaches the goal.
*Show walkable here* puts blue dots on every square around that point a
character fits on, so blocked doorways and too-steep slopes stand out.
Nothing is saved.

Agents use `nav_map`, `nav_path` and `nav_sight`.

## Cutscenes: camera moves for games

![Playing a cutscene in the viewport](images/editor-cutscene.png)

The *Cutscenes* bottom tab makes the camera moves games show at the
start of a level or when something happens. *New* starts one looking
where the camera looks. Fly the camera to each shot you want and press
*Add key* (each key is 3 seconds after the last; change the times in the
text). *Play* shows it in the viewport with its black bars and captions;
the slider shows any single moment. The text is the file itself: `fov`
zooms (smaller is closer), `cut = true` jumps to a key instead of
flying, `hold = true` stays on a key until the next one, and
`[[captions]]` put text on screen. *Save* stores it for the project.

Scripts play it for players with `game.cutscene(player, name)`; agents
use `cutscene_save` and `cutscene_preview`.

## Screens: HUDs and menus

![Editing a pause menu over the viewport](images/editor-screens.png)

The *Screens* bottom tab makes what players see on top of the game: a
HUD (health bar, score, timer, messages) or a menu (buttons). *New*
starts with a health bar, a score and a message line. Tick *Preview on
viewport* to see the screen over the world with its example values.
Click an element there to pick it (yellow outline) and drag it to move
it; the small fields above the text change the picked element's id,
anchor (the corner, edge or centre it is pinned to), size, font, text,
bar value and *show if*. *Add text*, *Add bar*, *Add panel* and *Add
button* put a new element in the middle. *Save* stores it for the
project.

Sizes are pixels of a 1920 x 1080 screen. On other screens everything
grows or shrinks with the height and stays pinned to its anchor, so a
top-right score stays top right on a wide or a square window. Text can
show values with `{name}`: `"Score: {score}"`. The text below is the
file itself; its `[preview]` holds the example values.

Scripts show a screen with `game.ui(player, "hud")`, change values with
`game.ui_set(player, "score", 10)` and hear button clicks with the
`"ui_click"` event. In *Play*, the player's screen is drawn over the
game and clicking its buttons works. Agents use `screen_save` and
`screen_preview`.

## Splines: roads, walls, fences and rivers

![A road and a fence built along the same curve](images/editor-splines.png)

Long things that follow the land are laid along a smooth curve instead
of built block by block. Open the *Splines* bottom tab, point the middle
of the view at the ground where the road should start and press *Add
point here*; move along the route and add more points (red posts mark
them, the first is green). Yellow dots show the curve through them and
blue dots its edges. *Undo last point* takes one back, *Clear* starts
again.

Pick a *Kind* and press *Build*:

- **Road** and **Path** level the ground under them: bumps are cut
  through, dips filled with dirt, and the edges blend back into the land.
  *Edge strip* paints a kerb along both sides.
- **Wall** is a solid band (set how thick and how high; *Top course* is
  the material of its top), **Fence** is posts joined by two rails (set
  how far apart the posts are). Both stand on the ground and leave it
  alone.
- **Trench** digs a ditch with sloped sides. **River** digs a wider bed
  and fills it with water a little below its banks; characters swim in
  it. (Pick another material under *Water* for lava; make it *Liquid* in
  the *Look* tab or it will be walked on.)

*follow the ground* keeps the result on the land; turn it off and the
curve runs between the heights of the points you picked, for bridges and
ramps. *loop* joins the last point back to the first (a wall round a
yard). One Build is one undo step (`Ctrl+Z`), and the points stay, so you
can change a setting and build again. One spline is up to 256 m long;
build longer routes in parts.

Agents use the `spline` op of the `edit` tool, and `spline_preview` to
see a map, the length and the steepest slope before building.

## Dialogue: conversations and saved player data

![A conversation in Play, with the Dialogue tab and Try it below](images/editor-dialogue.png)

The *Dialogue* bottom tab makes conversations: someone says something,
the player picks an answer, and the answer leads somewhere. *New* starts
with a short example. The text is the file itself
(`assets/dialogue/<name>.toml`):

```toml
start = "halt"

[[nodes]]
id = "halt"
speaker = "Guard"
text = "Halt, {name}! The gate is closed."

[[nodes.choices]]
text = "I have a pass."
goto = "pass"
if = "pass"

[[nodes.choices]]
text = "Who are you?"
goto = "who"
if = "!met_guard"
set = { met_guard = true }

[[nodes.choices]]
text = "Never mind."
```

Each `[[nodes]]` block is one thing someone says; the `[[nodes.choices]]`
blocks under it are the answers (at most 9). `goto` names the node an
answer leads to; leave it out, or write `"end"`, to finish. `if` offers
an answer only while the player has that saved value or item (`"!name"`:
only while they do not), and `set` saves values when the answer is
picked. `{name}` in a text is the player's name, and `{coin}` shows a
saved value or how many of that item they hold.

*Check* lists everything that is wrong: an answer that leads to a node
that does not exist, a node no answer leads to, empty text. *Try it*
opens the conversation beside the text so you can click through it as a
player, without saving or starting the game; *Have / not have* pretends
the player has a value or item, to see which answers appear. *Save*
stores the dialogue for the project.

A script starts a conversation with `game.talk(player, "guard")`,
usually when the player walks into a trigger. In *Play* it shows as a
box at the bottom of the view: click an answer or press its number
(1 to 9). The character stands still while talking.

What `set` saves is the player's data: named values and items the game
keeps for each player name, also after the game is closed and started
again. Scripts read and change it with `game.data`, `game.set_data`,
`game.give`, `game.take` and `game.count`; the items a player holds are
on the inventory screen (the I key while playing). Games played from the editor
remember this between plays too; *Forget play-test saves* in the
Dialogue tab starts the next play fresh. Agents use `dialogue_save` and
`dialogue_check`, and answer for a bot with `choose` in `play_step`.

## Quests and the inventory screen

A quest is a task the game gives a player: a title, steps done in order
(talk to someone, collect a number of items, reach a place, defeat a
number of enemies, or anything a script decides) and rewards (items,
points). Quests are files, `assets/quests/<name>.toml`; your AI agent
writes them with the `quest_save` tool and checks them with
`quest_check`. There is no editor tab for quests yet.

Quests need no script. A dialogue choice starts one (its *set* writes
`quest_<name> = "active"`), the game watches the steps, tells the player
when one is done and hands out the rewards. Everything is saved with the
player's name, like their items.

While playing, press **I** to open the inventory and quest log: the
items you hold on the left, your active quests with the current step on
the right ("Find 3 herbs (1/3)"). Press I again to close it. The screen
is built into the engine; a screen named `inventory` in the *Screens*
tab replaces it with your own design (its values are listed in the
scripting reference under "Quests and inventory").

## Pins: telling your AI agent what to change

![Pins in the world and the Pins tab with an agent's answer](images/editor-pins.png)

You do not have to describe a place in words. Point at it:

1. Press **P** (or pick *Pin* in the Build tab).
2. Click on the thing you mean: a wall, a patch of ground, an entity's
   marker.
3. Type what should change ("make this wall taller", "more trees
   here") and press *Save pin* (Cmd/Ctrl+Enter). Esc cancels. The box
   opens beside the dot you placed (left of it or above it near the
   edges of the view), so you always see what you are pinning.

The pin appears in the world as a numbered orange dot. It is saved with
the exact spot and with the view you had when you clicked, so the agent
sees what you saw.

To point at a whole area, select a box first (Select tool, V, click two
corners) and press **Pin selection**. The box is saved with the note.

The **Pins** tab at the bottom lists the notes, newest first:

- Click a pin's number to fly back to the view it was written from.
- When the agent has dealt with a pin it marks it done and writes a
  short answer, shown in the *answer* column. The tab's name shows how
  many pins are open and how many answers are new.
- *Done* closes a pin yourself, *Reopen* puts it back on the list ("not
  right yet"), *Delete* removes it. *Show done* lists finished pins.
- The agent can leave pins for you too, usually questions. Those are
  blue; yours are orange; finished ones are green.

Hold the mouse over a dot in the world to read its note. Pins are kept
per world in `worlds/<world>/pins.toml`.

Agents use `pin_list` (what is open, and what is around each pin),
`pin_view` (pictures from your view and a close-up, with the pin
marked), `pin_resolve` (answer and close) and `pin_add`. Tell your agent
"check my pins" if it does not do so by itself. While you are joined to
someone else's editor, only the host can add or change pins.

## Library tab

- **Prefabs**: things to place many times (a house, a tree, a lamp post).
  Click one to pick it for the Stamp tool. A purple box shows where it will
  go and a red line which way it faces. "x" deletes a prefab; copies already
  placed stay as they are.
- **Save the selection as a prefab**: select a box with the Select tool,
  name it and save. "Trim" shrinks it to the solid voxels.
- **Import a model**: put `.vox` (MagicaVoxel), `.gltf`, `.glb` or `.obj`
  files in the project's `assets/import/` folder; they appear in the list.
  For 3D models, set the longest side in metres (a small tree is about 3),
  tick "Z is up" for Blender files exported without axis conversion, and
  untick "Solid" for open shells you want to walk into. Colours become the
  nearest built-in material.
- **Camera bookmarks**: save the current view under a name and jump back to
  it. Agents see the same bookmarks.

## Worlds tab

Open another world of the project, or design a new one: pick a generator,
move the sliders and watch a live preview, then "Create world".

## Building together

One editor shares its world; others join it over the network.

```sh
# On the host (the computer with the project):
cubiq edit ~/games/my-game --share 0.0.0.0:7790
#   prints: ... --key 0c00d2e1a267
# On another computer:
cubiq edit ~/joined/my-game --join 192.168.1.20:7790 --key 0c00d2e1a267 --author sam
```

The joiner gets a copy of the world in the folder it names and sees every
change as it happens. Its tools send their changes to the host, which runs
them under the joiner's name, so each person's Cmd+Z undoes only their own
work. Switching worlds, imports and bookmarks are done on the host. AI agents
connect to the host's MCP server; a joined editor's MCP server can look and
take screenshots but not change the world.

Use it on a trusted network (home, office, or a VPN): the key keeps out
accidental connections, and the traffic is not encrypted. This is the first
step of multiplayer: the same change log will later carry the game itself.

![A joined editor showing the host's world](images/editor-joined.png)

## Bottom panel

- **Profiler**: frame time graph, GPU pass timings, memory, streaming and
  debug views.
- **History**: every change in the journal, with checkpoints.
- **Scripts**: game scripts (see below).
- **Animation**: rigs and their clips (see below).
- **Screens**: HUDs and menus (see above).
- **Splines**: roads, walls, fences and rivers along a curve (see above).
- **Dialogue**: conversations with choices (see above).
- **Pins**: your notes for the AI agent and its answers (see above).
- **Log**: what happened, errors in red.

## Model workshop: building props and objects

Big things (houses, bridges) are built in the level and saved with
*Save selection*. Small things (a chair, a lamp, a crate, a sword) are
easier to build on their own, in a **workshop**: a little world with a
concrete floor and a blue build box.

- Library tab, *Build a new model*: pick a name, a box size and a voxel
  size, then *Open workshop*. To change an existing prefab, press *Edit*
  next to it.
- Build inside the blue box with the usual tools. The *Model* panel at the
  top of the Build tab has **symmetry** (every brush or box edit is
  repeated on the other side, left/right and/or front/back) and **mirror
  half** (copy one finished side onto the other).
- *Save model* stores everything in the box as the prefab. Copies already
  placed in levels keep the old version. *Back to ...* returns to the
  level you came from.
- **Finer voxels**: 3.1 cm or 1.6 cm instead of the world's 6.25 cm, for
  detailed props. The workshop shows such a model 2x or 4x bigger so you
  can work on it. The prefab keeps the fine voxels for moving objects and
  a world-size copy for stamping into levels; the Stamp tool's preview
  shows the fine version.

Agents do the same with `workshop_open`, `workshop_mirror`,
`workshop_save` and `workshop_info` (plus the normal `edit` tool), and the
editor follows along when an agent opens a workshop.

![A chair built by an agent in the workshop](images/editor-workshop.png)

## Moving objects (engine groundwork)

The renderer can now draw voxel objects that move and rotate freely,
separate from the world grid: crates, rocks, debris and later players,
vehicles and the pieces that break off in destruction. Objects can use
finer voxels than the world, down to 4 mm. The renderer keeps coarser
copies of every model and draws each object from the coarsest one whose
voxels still fit in a pixel, so fine models stay cheap at a distance. The Stamp
tool's preview already uses this: the prefab you are about to place is
drawn as a real object, with shading and shadows.

To check that objects are cheap enough on your Mac, run:

    cargo run --release -p voxel-app -- bench-objects

It renders a scene with 0, 64, 256, 1024 and 4096 spinning objects and
prints how much each count adds to the frame time. The target is
**GO** when 256 objects add at most 15% GPU time and 1 ms CPU time.
Results are saved to `bench-results/objects-<time>.json`; add
`--image objects.png` to also save a picture. To measure characters
instead of crates, name a Clay text and how fine to make it:
`--clay samurai.clay --detail 8 --range 2 30` (`--tall 2` makes each
copy two metres tall); `--always-full` turns the
coarser copies off, to see what they save.

## Entities: spawn points, triggers and props

Press **N** (or pick the Entity tool) to place things that are not
voxels: **spawn** points where players appear, **trigger** boxes that
notice players walking in, and **props** that show a saved prefab as a
moving object. Click in the world to place, click a gizmo to select
it, press **Move** and click where it should go, and edit name, model and size in the side panel. Entities are saved in
`worlds/<world>/entities.toml`, sync to people building together, and
agents can drive them with the MCP tools `entity_list`, `entity_place`,
`entity_update` and `entity_delete`.

![Play mode with 16 bots](images/editor-play-bots.png)

## Scripts: making it a game

![A trigger script showing GOAL on the player's screen](images/editor-scripts.png)

Game rules are small [Luau](https://luau.org) scripts in the project's
`scripts/` folder. Open the **Scripts** tab at the bottom: pick a
script, or type a name and press **New** for a template. **Save**
(Ctrl+S) checks the script and lists problems with their line. Tick
**Show reference** for everything scripts can do (the same text agents
get from the `script_reference` MCP tool).

There are two kinds of script:

- A **behaviour** returns a table of methods. Put its name in an
  entity's *script* field (Entity tool, side panel) and its
  `enter(self, who)` runs when a player walks into that trigger,
  `tick(self, dt)` runs every tick, and so on.
- Any other script runs once when the game starts and reacts to events
  with `game.on("join", function(player, name) ... end)` and timers
  (`game.after`, `game.every`).

Scripts run on the game server only, never on players' computers. They
cannot touch files or the clock, so the same game plays out the same way
for everyone. A script stuck in an endless loop is stopped after 50 ms
and the game goes on; errors appear in the **Log** tab with the script
and line. Saving a script while you play reloads all scripts at once,
in the editor and in `cubiq serve`.

## Game kit: ready-made behaviours and whole games

You rarely need to write a script from nothing. The engine has a kit of
tested behaviours built in: health, pickups (coins, keys, hearts), doors,
checkpoints, spawners, enemies, races with a clock, scores and teams,
kill zones, moving platforms and rounds. To use one, select an entity
with the Entity tool and type its name in the *script* field, for
example `kit/pickup`; the entity's props (like `value` or `respawn`) tune
it. Nothing is copied into the project. The scripting reference (Scripts
tab, **Show reference**) lists them under *Game kit*, and the top of each
behaviour's source documents its props. What you type in the *name* and
*script* fields is saved when you leave the field (Tab, Enter or a click
somewhere else).

![The parkour template: a moving platform with kit/platform in its script field](images/editor-kit.png)

Entities of kind **platform** are solid boxes: players stand on them, and
`kit/platform` moves them between points with the players on top.

**Fighting.** `kit/weapon` gives players something to attack with on the
left mouse button (or F): a sword that hits what is right in front, or a
gun whose shots fly, drop, and can blow holes into the world. Put it on
an entity of kind *rules* and every player starts with it; put it on
anything else and it lies there until a player picks it up. `kit/enemy`
is a simple chaser; `kit/npc` is a character that stands guard or walks
a patrol, comes after players it sees, strikes or shoots, runs away when
badly hurt and walks back home afterwards. All of them share one health
system (`kit/health`), so any weapon hurts any of them.

**Templates** go one step further: an AI agent connected to the editor
can build a whole small game in one call with the MCP tool
`template_apply`: *coin hunt*, *race*, *arena survival* (waves of
enemies you shoot with a blaster), *parkour* or *village* (a small
role-playing game: villagers to talk to, a quest to fetch herbs, a sword
from the smith and wolves to drive off). A template makes or opens a world and adds spawn
points, entities, a short game script, a game screen and an intro
cutscene, standing on the real ground. Press **Play** to try it, then
change it like anything else: move the entities, edit their props, edit
the script. The tools `kit_list`, `kit_get` and `template_list` show
what is available.

![Playing the arena survival template: its own screen with the wave, score and health](images/editor-kit-play.png)

## Playing and multiplayer

Open the **Play** menu:

- **Play here** runs the game on your computer. You start at a spawn
  point, looking the way it faces (its *yaw* in the Entities tab; agents
  can also give it a `look_at` prop), wherever the editor camera was
  looking. **Esc** stops and puts your camera back. Play runs on a copy,
  so the level you are editing never changes. The keys while you play:

  | key | what it does |
  |---|---|
  | W A S D | walk |
  | Shift | run |
  | Space | jump; in water, swim up |
  | right mouse, dragged | look around |
  | left click, or F | attack or use (the *primary action*): swing or fire the weapon the game gave you, aimed at the mouse pointer |
  | right click | the *secondary action*, for games that use it |
  | E | interact with what is next to you (within 3 m) |
  | I | open or close your items and quests (the inventory screen) |
  | Shift + left click | build a block |
  | 1 to 9 | pick an answer in a conversation |

  A left click also digs where you point, in games that allow digging.
  Games with weapons usually switch digging off (the arena template
  does), so a click only attacks there.

  The help line and the network numbers at the top left show only while
  the game has no screen (HUD) of its own.
- **Host** does the same and lets friends join on the given port. The
  menu shows the key they need.
- **Join** connects to someone else's game with its address and key.

Players without the editor host and join too: `cubiq play <project>
--host`, `cubiq play <project> --join <address> --key <key>`, or from the
game's own menu (`game.play_together`).

For a game server without the editor:

    cargo run --release -p voxel-app -- serve <project> --world arena --port 7800

It copies the project to `<project>/.voxel/serve/server` and prints the
key. To load-test it with fake players that walk around randomly:

    cargo run --release -p voxel-app -- bots 127.0.0.1:7800 --key <key> --count 32 --seconds 60

The server runs the game 30 times a second and sends each player only
what is near them (160 m), 15 times a second. Your own player moves at
once on your screen and is corrected if the server disagrees. Messages
are small and hold only what changed: with 48 bots walking about, each
player is sent about 4 KB/s. `play_load_test` measures how many players a
game holds, and `serve --max-players` sets the limit (64 by default, up
to 256).

Connections are encrypted (QUIC, over UDP: open that UDP port in the
server's firewall or router). Player and server prove to each other that
they know the join key without sending it, so keep the long random key for
games over the internet. A lost packet delays nothing but itself: movement
goes on, and others are drawn a little further in the past while the
connection is bad. To try a game on a bad connection, give the bots one:

    cubiq bots 127.0.0.1:7800 --key <key> --count 32 --loss 5 --delay 50 --jitter 20

Before they are in the game, players fetch the assets (models, sounds and so
on) that they lack: next to nothing for somebody who has the game installed or
was in it before (`bots --have <folder of the game>`), all of them for the
rest. What arrived stays when the connection breaks. While a player waits in
their own game, "Joining..." shows how far it is.

Limits for now: voxel edits are sent to every player, not just
those nearby. Digging shows after a round trip to the server.

## Physics and destruction

![A slab breaking off when its pillar is dug through](images/play-debris.png)

While you play, the world reacts to digging. When a dig leaves a piece
with nothing holding it up (a slab on a pillar you cut through, the
end of a bridge), the piece breaks off and falls as a solid object. It
tumbles, bounces a little, lands on the ground or on other pieces, and
comes to rest. Players bump into fallen pieces and can stand on them.

How it works, briefly: after each change the server looks about 3 m
around it for voxels that no longer connect to the rest of the world.
Pieces up to about 2 cubic metres can come loose; bigger structures are
treated as held up (that keeps every check fast at 6.25 cm voxels).
The server decides what breaks and where pieces land, so every player
sees the same thing. A game keeps at most 200 pieces; the oldest resting
ones disappear first.

Scripts get a `break` event and can shove pieces with `game.impulse`.
Agents can ask what would fall with the MCP tool `world_loose_pieces`.

Not yet: different weight, friction and strength per material (all
pieces are stone-like for now), a collapse replay, and walking into a
falling piece can make your own player jump back a little, because your
computer only learns about it from the server.

## Animation: rigs and clips

![The Animation tab playing a wave on the built-in person](images/editor-animation.png)

Characters move like action figures: a **rig** is a set of rigid voxel
parts (head, trunk, upper arms, forearms, hands, thighs, shins, feet),
each a prefab hanging from a pivot (neck, shoulders, elbows, knees). A **clip** turns parts over time with keys:
"at 0.4 s the left leg is 28 degrees forward". Between keys the motion
eases in and out, and switching clips blends over 0.2 s.

Every player uses the built-in rig "player", a simple person with the
clips idle, walk, run, sprint, jump and fall. They play by themselves from how
the character moves, on every player's screen. Other entities get a rig
in the entity panel (Rig) or from a script (`game.spawn{..., rig =
"player"}`), and scripts play any clip with `game.play(id, "wave")`;
everyone sees it start at the same moment. So that characters do not
all look alike, the engine also has "person_green", "person_dark", "person_orange" and "person_blue" are the same body in other clothes, and "beast_grey" is a grey figure for animals and monsters.

![Players and script characters walking and waving in a game](images/play-animation.png)

The **Animation** tab: pick a rig, a clip and a part. Play or scrub the
time slider; change key turns (degrees: z swings a part forward and
back, x sideways, y turns it), add a key at the current time, change a
clip's length and whether it loops. **Show in world** stands the figure
where the camera looks. **Copy** saves the rig under a new name; Save
writes `assets/rigs/<name>.toml` (saving a rig called "player" restyles
every player). Parts are prefabs, so you model them in the model
workshop (finer voxels look best) and point the parts at them; agents do
all of this with `rig_get`, `rig_save`, `clip_save` and check it with
`rig_preview`.

Not yet: bending (parts are rigid by design), sounds on clip events
(Phase E3), and editing pivots in the tab (use the rig file or MCP).

## Sound

While you play, the world makes sound: footsteps on the material under
each character's feet (stone clicks, wood knocks, grass rustles, metal
rings), jumps and landings, digging and building, pieces breaking off
and crashing down. Sounds come from where they happen: they get quieter
with distance, come from the left or right, are muffled when voxels
stand in between, and echo in caves and halls (the editor listens to the
voxels around you a few times a second, so a tunnel you just dug starts
to echo).

The built-in sounds are made by the engine from numbers, so every
material sounds right with no sound files. Scripts play sounds with
`game.sound(name, pos)` (and `game.sound_to(player, name)` for one
player); your own sounds are WAV files in `assets/sounds` (import them
with the MCP tool `sound_import`). View > Mute sound and the volume
slider control it.

Agents cannot hear, so the MCP tools describe sound in numbers and
pictures: `sound_preview` (a waveform and spectrogram of one sound),
`audio_probe` (how enclosed a place is and how muffled each source is)
and `audio_scene` (a moment of a game mixed for a listener, with left and
right loudness), each also saved as a WAV you can play.

Sound output is built for macOS and Windows; on Linux the game runs silent. Not yet:
music, looping ambient sounds (wind, water), and per-material settings
for project materials.
