# Game scripts (Luau)

Scripts make a level into a game: score points, open doors, count laps,
spawn things, show text on players' screens. They are files in the
project's `scripts/` folder, named `scripts/<name>.luau`, written in
[Luau](https://luau.org) (Lua with optional types). The game server runs
them; players never get the scripts.

Every script file runs once when the game starts. A script can:

- register handlers with `game.on(...)`, `game.after(...)`, `game.every(...)`;
- `return` a table of methods: that makes it a **behaviour** that entities
  use by naming the script in their `script` field. Each such entity gets
  its own `self` table (`self.id`, `self.name`, `self.kind`, plus anything
  you store on it) and these methods are called when they apply:
  `init(self)`, `tick(self, dt)`, `enter(self, who)` and `exit(self, who)`
  (trigger entities: a character walked in or out), `arrive(self)`,
  `stuck(self)` and `no_way(self)` (walking characters), `enter_water(self)` and
  `leave_water(self)` (it went into or came out of water), `removed(self)`,
  `interact(self, player)` (a player pressed the interact key, E, within
  3 m of it: a lever, a shopkeeper) and `damaged(self, amount, source)`
  (something hit it, see `game.damage`).

```lua
-- scripts/coin.luau: put on trigger entities with kind "trigger"
local Coin = {}

function Coin.enter(self, who)
    local points = (game.prop(who, "points") or 0) + (game.prop(self.id, "value") or 1)
    game.set_prop(who, "points", points)
    game.hud(who, "Coins: " .. points)
    game.sound("coin", game.entity(self.id).pos)
    game.remove(self.id)
end

return Coin
```

```lua
-- scripts/main.luau: a script with no entity
game.on("join", function(player, name)
    game.broadcast(name .. " joined")
    game.hud(player, "Find the coins!")
end)

game.every(60, function()
    game.broadcast("Another minute has passed")
end)
```

## Rules

- Scripts are **deterministic**: there is no wall clock and no `os`
  library. Use `game.time()` (seconds of game time) and `game.random()`
  (`math.random` is the same generator). The same inputs give the same
  game on every machine, which multiplayer needs.
- Positions are tables `{x = 1, y = 2, z = 3}`; functions also accept
  `{1, 2, 3}` and Luau vectors. Metres; y is up.
- Entities, including players, are numbers (their id). Players are
  entities of kind `"player"`.
- Each script has its own globals. Share code with `require("name")`,
  which returns what `scripts/name.luau` returned.
- Limits: 50 ms of script time per game tick in total (time in which
  the computer paused the game, or stood still itself for a moment as
  rented ones do, does not count; the tick that starts the
  scripts has 1 second, to build the level) and 64 MB of memory. A call that runs longer is cut short (what it changed before
  stays), a warning names the script and the line it was at, and the
  game goes on: the script still runs next tick. A script that runs out
  of time 3 times within 10 seconds rests for 2 seconds and then runs
  again (a heavy moment, a slow computer); one that has to rest 3 times
  within 30 seconds never gets through a tick (an endless loop) and is
  stopped until the scripts reload. The `"overrun"` event (script, at,
  rest) tells the game each time: `at` is the file and line the script
  was at (also inside a `pcall`), `rest` the seconds it now rests (0:
  none, -1: stopped for good), so the game can save or do less. Reading
  a rig or prefab the first time does not count as script time;
  `game.preload{rigs = {...}, prefabs = {...}}` reads them now (say, the
  tick a loading screen goes up) instead of when the first figure needs
  them, returns how many it read, and fails naming the missing ones. `game.time_left()` says how many milliseconds of
  this tick's script time are left: check it in long loops and finish
  the work next tick (`game.after(0, fn)`). `game.job(text, count,
  step, done?)` does that for you: it calls `step(i)` for i = 1 to
  `count`, as many each tick as the time allows, shows players a
  progress bar with `text` meanwhile, then calls `done()`.
  `game.work(fn, opts?)` is for long work of any shape (nested loops,
  searches, sorting, laying out a dungeon): it runs `fn` as a coroutine
  with a share of each tick, `opts.ms` milliseconds (default 5, 0.1 to
  50). When the share, or the tick's script time, is used up it pauses
  wherever it is and goes on next tick, its locals and loops intact, so
  it is never cut off and nothing has to be done twice. World changes and
  `game.*` calls work in it as anywhere. Returns an id: `game.working(id)`
  is true until `fn` returns, `game.stop_work(id)` ends it (true when it
  was running). Several run one after another in the order they began;
  an error in one is logged like any other and ends it. It cannot pause
  inside a `table.sort` comparison or a metamethod, so keep those short.
  Combine it with `game.busy` for a progress bar. For work
  spread over ticks your own way, `game.busy(text, done)` shows (or
  moves on) a progress bar, `done` 0 to 1 or nil when not known, and
  `game.not_busy(text?)` takes it away (nil: all). Without one a long
  job looks to players like a frozen game; bots see it in `play_state`
  (`busy`) and `play_observe` (`game busy: ...`). `game.clock()` is a
  stopwatch in milliseconds (wall time, fractions included): take it
  before and after some work to see what the work costs. It differs from
  run to run, so measure with it but never let the game depend on it
  (use `game.time()` for that). Errors name the script and
  line and do not stop other scripts.
  Time spent inside world lookups (`game.voxel`, `game.ground`,
  `game.raycast`) and path searches does not count: the first look at
  a part of the world that has not loaded yet can take far longer
  while the engine generates it, so spawning things on the ground as
  a game starts is fine.
- Saving a script while the game runs reloads all scripts (players and
  entities stay; script state starts fresh and `join` runs again for
  everyone already playing).
- **Which scripts run in a world.** A project's scripts are shared by all
  its worlds. When a game starts, every script in `scripts/` is run once
  (that is how `scripts/main.luau` above gets its `game.on` handlers),
  unless its first comment lines say which worlds it is for:

  ```lua
  -- The arena's rules.
  -- world: arena
  ```

  `-- world: arena, lobby` names several; `-- world: none` means "never
  by itself". A script with such a line does not start in other worlds,
  so one world's rules do not run in another. Two things always work
  whatever the line says: a script named in an entity's `script` field
  runs for that entity, and `require("name")` loads it. Scripts without
  the line start in every world. Rule of thumb: put `-- world: <name>` at
  the top of every script that sets up one world's game, and
  `-- world: none` on behaviours that only entities use. The game's log
  lists the scripts it did not start; `script_check` warns about a line
  naming a world that does not exist.

## Events: `game.on(event, fn)`

| event | arguments | when |
|---|---|---|
| `"join"` | player, name | a player joined (also for players already in the game when scripts load) |
| `"leave"` | player, name | a player left |
| `"enter"` | trigger, who, trigger_name | a character walked into a trigger box |
| `"exit"` | trigger, who, trigger_name | a character left a trigger box |
| `"tick"` | dt | every game tick (30 per second; dt = 1/30) |
| `"overrun"` | script, at, rest | a script ran out of time last tick: its name, the line it was at, seconds it rests (0 none, -1 for good) |
| `"break"` | piece, voxels | digging cut a piece loose; it is now a falling entity of kind `"debris"` |
| `"broken"` | b | an object with a `breaks` property broke (see "Breaking things"): `b = {id, name, pos, by, pieces, gone}`; `by` is who struck it (may be nil), `pieces` how many parts came off, `gone` is true when nothing of it still stands (else `id` is what is left) |
| `"collapse"` | b | a building of `game.collapse` gave way, and again when it lies on the ground: `b = {id, name, min, max, by, down}`, `down` false then true |
| `"joint_broke"` | j | a joint with a `strength` was pulled apart: `j = {id, name, a, b, pos}` |
| `"impact"` | id, speed | a physics body or a limp figure hit something hard, `speed` m/s (3 and more; a figure that tumbles: told at most twice a second unless it is hit harder) |
| `"run_into"` | who, by, speed | a moving body (a car, a boulder) ran into a player or a figure with feet (rig parts named foot, paw or hoof; others are scenery until they walk), `speed` m/s faster than it: take health, `game.limp` it |
| `"got_up"` | who | a limp figure stands again |
| `"arrive"` | who | a character sent with `game.walk_to` got there (followers: came close) |
| `"stuck"` | who | a walking character could not get further and stopped |
| `"no_way"` | who | no way leads all the way to where a character was sent (`walk_to`, `follow`): it walks as close as it can, or stays put with `whole = true` |
| `"enter_water"` | who | a character (player or walking character) or a physics body (debris) went into water or another liquid: at least a quarter of it is under, about knee deep for a person |
| `"leave_water"` | who | it came out again (not sent for something removed while in the water) |
| `"chat"` | player, text | a player typed a chat line (everyone sees it too); with `game.ask` characters can answer |
| `"join_failed"` | player, trouble, reason, address | going to another game (`game.join`, the Play together screen) did not work; `trouble`: `"key"` (wrong or missing key), `"version"` (another engine version), `"full"`, `"name"` (taken or not allowed), `"no_answer"` (nobody there, or the world did not arrive) or `"other"`; `reason`: the words. Comes only in the game window (test games never join) |
| `"ui_input"` | player, id, text, screen | a player finished typing into an input of their screen (Enter, or they left the field after a change); `text` is at most the input's `max` letters, without line breaks |
| `"ui_click"` | player, id, screen, button, shift | a player clicked a button or clickable slot of the game screen they are shown (`id` is the element's id); `button` is `"left"` or `"right"`, `shift` is true with Shift held |
| `"choice"` | player, dialogue, node, index | a player picked an answer in a conversation: `node` is the node it belongs to, `index` its place in that node's choices counted from 1 (0: the "Continue" of a node without choices) |
| `"talk_end"` | player, dialogue | a player's conversation ended (they reached an "end", or `game.end_talk`) |
| `"control"` | player, name, down | a control the game made with `game.set_keys{controls = {reload = "R"}}` went down (`down` true) or up (false) |
| `"device"` | player, device | a player took up a controller (`"xbox"`, `"playstation"` or `"switch"`: the names on its buttons) or went back to the keyboard and mouse (`"keys"`); refresh hints made with `game.prompt` here |
| `"action"` | player, which, aim, eye | a player pressed an action button: `which` is `"primary"` (attack or use: left mouse, F), `"secondary"` (right mouse), `"interact"` (E), a number key `"key1"` to `"key9"` or `"key0"` (hotbar slots, abilities; not while a conversation or the inventory is open), `"drop"` (Q), `"menu"` (Esc, only with `game.set_keys{own_menu = true}`), `"inventory"` (I, only after `game.set_inventory(player, false)`), or the mouse wheel `"scroll_up"` / `"scroll_down"` (one per step); `aim` is the direction they aim in (length 1), `eye` where the aim starts: their eyes, or the camera for a click through a free pointer (`game.set_pointer`). At most 10 presses per button and player each second get through |
| `"damage"` | target, amount, source | `game.damage` was called: something takes damage (`source` may be nil). A handler that returns `true` says the target died of it. `kit/health` listens here |
| `"projectile_hit"` | hit | a projectile from `game.shoot` hit something and is gone: `hit = {id, owner, target, pos, normal, damage, explode}`; `target` is the entity it hit, nil for the voxels |
| `"clip_event"` | id, name, part, clip | a clip played with `game.play` reached one of its events, on the tick it happens: `name` is the event ("hit"), `part` the rig part it is on (nil without one). Deal the damage of a blow here, not after a guessed time. A held clip (`game.play_speed(id, 0)`) holds its events |
| `"quest_start"` | player, quest | a player started a quest (a script, a dialogue choice or `kit/quests` started it) |
| `"quest_step"` | player, quest, step | a player finished step number `step` of a quest (the last one too, just before `"quest_done"`) |
| `"quest_done"` | player, quest | a player finished a quest; its rewards are already theirs |

## Functions

### Time and chance
- `game.time()`: seconds of game time since the game started.
- `game.tick()`: the tick number.
- `game.after(seconds, fn)`: call `fn()` once later; returns a timer id.
- `game.every(seconds, fn)`: call `fn()` repeatedly; returns a timer id.
- `game.cancel(id)`: stop a timer.
- `game.random()`: a number in [0, 1); `game.random(n)`: an integer 1..n;
  `game.random(a, b)`: an integer a..b.
- `game.time_scale(scale, {except, only, at, radius, fade, name})`:
  slow motion. Time runs `scale` times as fast (0.25 is four times
  slower, 0 stands still, at most 4) for every entity, sound and effect,
  except the entity ids in `except` (one id or a list); with `only`,
  just for those; with `at` (a position or an entity id) and `radius`
  (metres), just in that ball. `fade` (seconds, up to 60) eases there
  from what showed. Each `name` (default `"main"`) is one slow: setting
  it again replaces it, several multiply where they meet, and
  `game.time_scale(1, {name = ...})` ends one. What slows: physics
  bodies, projectiles (and their life), walking NPCs, players' movement
  (jumps go as high, only slower), clips (`game.play`, `clip_speed` stays
  the speed you gave), the `dt` of the entity's own `tick(self, dt)`,
  sounds (lower and slower) and particles and flares. Timers,
  `game.time()` and `game.tick()` keep the real clock.
  `game.time_scale()` (or with `{name = ...}`) gives that slow's scale
  now.
- `game.time_scale_of(id)`: how fast time runs for an entity now (1:
  as usual).
- `game.time_scales()`: every slow: `{name, scale, now, except, only, at,
  radius, fading}` (`fading`: seconds of fade left).

### Messages
- `game.log(...)` (and `print(...)`): a line in the server console.
- `game.broadcast(text)`: a message to everyone.
- `game.tell(player, text)`: a message to one player.
- `game.hud(player, text)`: text shown on that player's screen
  (`nil` clears it). The game kit's behaviours show their values
  (health, score, messages) on a line of their own under it, so your
  text and theirs never replace each other.

### Sound
- `game.sound(name, pos, volume, material, group?)`: play a sound at a place
  for the players near it (within 80 m). `pos = nil` plays it for
  everyone, not placed. `volume` defaults to 1; `material` (like "bark"
  or "rock") changes how built-in sounds sound. Built-in sounds: step,
  land, jump, dig, build, break, impact, coin, beep, goal, hurt, whoosh;
  project sounds are `assets/sounds/<name>.wav`.
  A project sound with a built-in's name replaces it everywhere, also
  the footsteps, jumps and landings players hear by themselves: `step`
  for every surface, `step_grass` for one (stone, dirt, grass, sand,
  snow, wood, metal, glass, water). More takes, `step_grass_1` to
  `step_grass_9`, play in turn; any project sound can have them. A
  silent WAV switches a sound off.
- `game.sound_to(player, name, volume, group?)`: a sound only that
  player hears (interface sounds).
- `game.set_volume(player, levels)`: how loud that player hears the game
  (`player = nil`: every player), for a volume setting in your menu.
  `levels`: `master` (everything) and any group: `effects` (sounds that
  name no group, and the engine's digs, breaks and falls), `music`,
  `steps` (the engine's own footsteps, jumps and landings, which
  `effects` turns down too) or a group your sounds name. Each is 0
  (silent) to 1 (as made), up to 4; only the levels given change.
  `game.set_volume(p, {master = 0.8, music = 0.6, effects = 1})`. It works
  on that player's own machine, so their own steps are never late. A
  sound names its group as `game.sound`'s fifth argument
  (`game.sound("theme", nil, 1, nil, "music")`), `game.sound_to`'s fourth,
  or `game.loop`'s `group` option.
- `game.volume(player)`: that player's levels: `{master, effects, music,
  steps, ...}` (each group the game set too). Bots see them in
  `play_state` (`volume`, left out while all are 1).
- `game.loop(slot, name, opts?)`: keep a sound playing over and over in a
  named slot ("weather", "place", "music"): rain, birds by day, crickets
  by night, a cave's drip, boss music. Putting another sound in the slot
  crossfades to it; `name = nil` fades it out. `opts`: `volume` (0 to 4,
  default 1), `pitch` (0.1 to 4, default 1; 2 is an octave up and twice as
  fast: an engine that follows the speed is
  `game.loop("engine", "motor", {at = van, pitch = 0.6 + speed / 15})` every
  few ticks), `fade` (seconds a change takes, 0 to 60, default 1), `at`
  (a position: heard near it, within 80 m; or an entity id: it follows
  the entity, a waterfall or a boss's hum), `player` (only that player
  hears it) and `group` (its volume group, `"music"` for music; see
  `game.set_volume`). Write the sound as a seamless loop (Hum's `loop`). At most 32
  slots everyone hears, and 32 more of each player's own (counted apart,
  so every player can have their own ambience); a silent slot makes way
  for a new one, and a player's own slots go when they leave. Calling it again with the same sound and settings changes
  nothing, so it is safe to call every tick.
- `game.loop_to(player, slot, name, opts?)`: the same for one player. It
  stands in for everyone's slot of that name: a player who walks into a
  cave gets `game.loop_to(p, "place", "cave_drip")` while everyone else
  keeps hearing the birds, and `game.loop_to(p, "weather", nil)` silences
  the rain for them alone.
- `game.end_loop(slot, player?)`: forget a slot (one player's own: they
  hear everyone's slot again). True if it was there.
- `game.loops(player?)`: the slots (what that player hears, or all of
  them): `{slot, name, volume, pitch, fade, pos?, entity?, player?,
  group?}`.
  Bots see the slots in `play_state` (`loops`) and `play_observe`
  (`hearing weather: rain ...`), and each change in `play_step`'s
  `sounds` with its `slot`.

Players hear the world without scripts too: footsteps on the material
underfoot, digging, building, landing, pieces breaking off and falling.
Walls muffle sounds behind them and caves echo.

### Labels, damage numbers, beams and rings
Drawn over the world for players (and listed for bots in `play_state`
`marks` and `play_observe`). Where (`at`, `from`, `to`) is an entity id
(it follows the entity) or a position. Options (a table, all optional):
`color` ("#rrggbb" or "#rrggbbaa"), `size` (text height or line width,
pixels of a 1080-high screen), `seconds` (how long it shows; 0 = until
removed), `height` (metres above the entity's feet; default over its
head), `player` (only this player sees it). Each returns an id for
`game.unmark(id)`. At most 256 marks everybody sees, and 256 more for
each player that only they see (`player`), unless `game.set_limits{marks
= n, player_marks = n}` says otherwise (up to 4096 each). When full, the
mark that ends by itself soonest (a damage number) makes way; when none
does, the call gives `nil` and the log warns, and the script goes on.
- `game.label(id, text, opts?)`: a name tag over an entity that follows
  it (one per entity; `game.label(id, nil)` removes it). Shown up to 48 m.
- `game.float_text(at, text, opts?)`: text that rises and fades: damage
  numbers, "+5 gold". `seconds` (default 1), `rise` (m/s, default 1).
  kit/health shows damage numbers by itself with the "rules" prop
  `damage_numbers = true`.
- `game.beam(from, to, opts?)`: a glowing line (lightning, a tether, a
  laser), default 0.3 s; between entities it follows both. From an
  entity it starts at its middle; `from_hand = true` starts it at the
  hand (lower right of a player's view, ahead of the body) and `side =
  metres` moves the start to the right (negative: left) of where the
  entity faces; both turn with it.
- `game.ring(at, radius, opts?)`: a circle on the ground (an area
  attack, a pick-up zone, a warning); `to_radius` makes it grow or shrink
  over its `seconds` (default 1). Bots read each mark with its colour in
  words and exactly (`ring at [...] radius 3.0 red #ff2020 for 1.0 s`),
  so a red warning ring and a green heal ring tell them apart.
- `game.light(at, radius?, opts?)`: a lamp that lights the world and
  everything in it within `radius` metres (default 8): a lantern on the
  player's belt, a torch, a fireball, a muzzle flash. On an entity it
  moves with it, `height` above its feet (default its chest), `side` and
  `ahead` metres to its right and in front of it. `color` (default warm
  "#ffc080"), `strength` (1 = as bright close by as a glowing surface; 0
  to 50), `flicker` (0 to 1, a flame is about 0.4), `seconds` (default 0:
  until `game.unmark(id)` or the entity is gone; with a time it fades out
  over it, and `to_radius` shrinks or grows it), `player` (only they see
  it). It casts no shadows, so its light passes walls: keep `radius`
  small near them. A picture shows the 16 nearest; glowing materials do
  not count and light their surroundings by themselves, but only while
  they stand still in the world.
- `game.unmark(id)`: remove a mark (or a following effect) now.
- `game.follow_effect(name, id, opts?)`: a particle effect shown again
  and again where an entity is (a burning enemy, a magic aura): `every`
  seconds (default 0.2), for `seconds` (default 2; 0 = until removed),
  `height` above its feet (0.5). Ends when the entity is gone.
- `game.marks()`: every mark now, one line each.

### Effects
- `game.effect(name, pos, dir, material)`: show a particle effect at
  `pos` ({x, y, z}) to the players near it. `dir` (optional) is which way
  it points; `material` (optional) is what "surface" means in it (dust of
  sand). Built in: dust, debris, sparks, smoke, splash; project effects
  are `assets/effects/<name>.toml`. Example:
  `game.effect("sparks", e.pos, {x = 0, y = 1, z = 0})`.

These are small cubes: dust, rubble, embers. Drawn effects (impact stars,
auras, sword trails, beams, flashes of the whole picture) are flares:

### Drawn effects: flares
Written as text in Flare (`flare_write`, `flare_language`;
`flare_list` has the ready ones), saved as `assets/flares/<name>.flare`.
The server only says when one starts and stops; every player's window
draws it, so even a storm of them costs no traffic.
- `game.flare(name, where, opts?)`: start one and return its id. `where`
  is a position, or an entity's id: a looping effect then goes along with
  it, a short one stays where it began unless it hangs on a `part` or
  its lines say `on=body`. Options: `target` (a position or an entity's id: beams and
  dashes go there), `part` (`"hand_r"`, `"foot_l"`, `"sword"` or the name
  of a thing it carries: the effect hangs on that part of its rig), `offset`
  ({x, y, z} metres from the middle of the part, in its own frame: forward,
  up, right; a mouth is some way before the middle of a `head`),
  `target_part` (it goes to this part of the target entity and stays on
  it), `dir` ({x, y, z}, the way it faces; default the entity's; `"part"`:
  where the `part` looks or points, whatever the body does), `with`
  ({ids}: who stays, besides the entity and the target, while a
  `backdrop` hides the world), `scale` (1), `color
  = "#rrggbb"` (its main colour) or `colors = {main = "#ff8020", rim =
  "#fff0c0"}` (names the effect gives its colours), `seconds` (a looping
  effect stops after them; without it, it runs until stopped), `player`
  (only they see it). Short effects reach players within 120 m.
- `game.flare_stop(id)`: a looping effect fades out. False when it is not
  running any more.
- `game.flare_set(id, set, opts?)`: from now on the moments of this
  entity's movements (`hit`, `step`: the `events` of its clips) start the
  effects that `assets/flares/<set>.set` names for them, with no script at
  the moment itself; `nil` takes it off. `colors` as above: the same moves
  in another colour for every fighter.

When the entity dies or is removed its looping effects fade out where it
was, and short ones play to their end, so a killing blow still flashes.
Players who join later see the loops that run.
```lua
local aura = game.flare("aura", me, {color = "#ffd040"})
game.after(3, function() game.flare_stop(aura) end)
game.flare("beam", me, {part = "hand_r", target = enemy})
-- From a cat's mouth to a wasp's sting, on both while both move.
game.flare("beam", cat, {part = "head", offset = {x = 0.12, y = -0.03, z = 0},
    target = wasp, target_part = "sting"})
-- The room is gone for the blow: only these two stay.
game.flare("backdrop_burst", cat, {target = wasp})
game.flare_set(me, "fighter", {colors = {main = "#40a0ff"}})
```

Digging, building, landings and pieces breaking off show dust and debris
by themselves.

### Cutscenes
- `game.cutscene(player, name)`: play `assets/cutscenes/<name>.toml` for
  one player, or everyone with `player = nil`. Their camera flies the
  cutscene's path with its bars and captions, the same moment on every
  screen, and their character stands still. Returns its length in
  seconds, so `game.after(game.cutscene(p, "intro"), start_round)` runs
  something when it ends.
- `game.stop_cutscene(player)`: end it early (`nil`: everyone's).

### Screens
Game screens (HUDs and menus) are made in the editor's *Screens* tab or
with `screen_save`, and saved as `assets/ui/<name>.toml`. Each player
sees at most one screen at a time.
- `game.ui(player, name)`: show screen `name` to one player, or everyone
  with `player = nil`. `game.ui(player, nil)` hides it. The player's
  values stay when the screen changes.
- `game.ui_set(player, key, value)`: set a value the screen shows, for
  one player or everyone (`nil`). Text shows it with `{key}` (`"Score:
  {score}"`), bars fill from it, and elements with `show_if = "key"`
  appear only while it is set and not `0`, `""`, `false` or an empty
  list. Values are numbers, text, true/false or tables of these (up to
  16 KB each); `nil` removes one. Only changes are sent,
  so setting the same value every tick costs nothing. Up to 1024 values
  per player by default (`game.set_limits{screen_values = n}`).
- Lists: a Glass screen repeats a thing for every entry of a list with
  `each=items`: `game.ui_set(p, "goods", {{name = "Salt", price = 4},
  {name = "Wool", price = 9}})` fills `each=goods` with `{it.name}` and
  `{it.price}`. A table with fields, `game.ui_set(p, "hero", {name =
  "Ada", hp = 12})`, is shown with `{hero.name}`. Set the whole list
  again when an entry changes.
- Clicks with a free pointer (`game.set_pointer{world_clicks = true}`):
  panels, buttons, slots, bars and icons keep clicks on the screen; text
  only on a background. An element's `catch_clicks = false` lets them
  through to the world (a see-through frame), `true` keeps them.
- Canvases: `game.canvas(player, name, {w = 256, h = 256, fill =
  "#10141c", smooth = false})` makes a picture of w x h cells (1 to 1024
  a side, at most 16 a player; making it again starts it afresh) that a
  Glass screen shows with `canvas name`. `game.paint(player, name,
  {x, y, colour, x, y, colour, ...})` sets cells, counted from 0 at the
  top left; a colour is `"#rrggbb"`, `"#rrggbbaa"` or `0xrrggbb`. It
  returns how many cells were inside. Only the cells that changed go to
  the player, so a map that fills in as they walk costs a few bytes a
  tick. `game.canvas(player, name, nil)` removes it (true if there was
  one). Sharp canvases draw each cell as a crisp square; `smooth = true`
  blends between them.
- An `icon` element draws an item's picture (a prefab or library prop):
  its `text` is the item's name, or `"{slot1}"` to show whatever item a
  script sets with `game.ui_set(p, "slot1", "torch")` (nil: empty).
- `color` and `background` can be `"{key}"` too: a script sets
  `game.ui_set(p, "hp_colour", "#D83A3A")` and the bar changes colour.
- **Item slots**: an element of kind `slot` shows the picture of a
  prefab. Its value is the prefab's name or a table: `game.ui_set(p,
  "s1", {icon = "pick", count = 12, left = 0.4, tip = "Iron pick\nFast
  on stone", on = true, dim = false})`. `left` is a wear bar (0 to 1),
  `tip` shows beside the mouse, `on` is a bright frame, `dim` greys it
  out. With `click = true` in the screen, players click it. A cooldown
  sweep darkens it like a clock hand: `cooldown = 0.4` (the share still
  cooling, 0 to 1), or once `cooldown_until = game.time() + 3,
  cooldown_for = 3` and the player's screen runs the sweep and the
  seconds left by itself.
- When a player clicks a button or a clickable slot, the `"ui_click"`
  event runs with the player, its id, the screen's name, `"left"` or
  `"right"`, and whether Shift was held. While a screen has buttons or
  clickable slots the mouse points and the character stands still; Esc
  clicks the button with the id `close`, if there is one.
- An element of kind `input` is a field players type into; `"ui_input"`
  runs with the player, its id, the text and the screen's name. Set its
  starting text through a value (`text = "{name}"`, then
  `game.ui_set(p, "name", "Ana")`).
- An inventory is slots, a table per player in your script, and a slot
  with `follow = true` for the stack on the mouse.

```lua
game.on("join", function(p)
    game.ui(p, "hud")
    game.ui_set(p, "health", 100)
    game.ui_set(p, "paused", true)   -- shows the pause menu's buttons
end)
game.on("ui_click", function(p, button, screen)
    if button == "resume" then game.ui_set(p, "paused", nil) end
end)
```

### Dialogue
Conversations are made in the editor's *Dialogue* tab or with
`dialogue_save`, and saved as `assets/dialogue/<name>.toml`. A dialogue
is a set of nodes (what someone says) joined by choices (what the player
may answer). While a player is in one they see a box with the speaker,
the text and the answers, and their character stands still.
- `game.talk(player, name, start?)`: start dialogue `name` for a player,
  at its start or at the node `start`. It replaces a conversation they
  are already in. Fails when the dialogue does not exist or has problems
  (`dialogue_check` lists them).
- `game.end_talk(player)`: close the player's conversation. Returns
  whether they were in one.
- Choices do most of the work by themselves: `goto` leads to the next
  node (or `"end"`), `set` writes the player's saved data (below), and
  `if` offers a choice only while a saved value is set (or the player
  holds that item); `if = "!key"` is the opposite. A node's text shows
  saved values and item counts with `{key}`, and `{name}` is the
  player's name.
- `"choice"` runs after each answer and `"talk_end"` when the
  conversation is over; use them for what a dialogue file cannot do
  (give an item, open a door).

```lua
-- scripts/guard.luau, on a trigger around the guard
local Guard = {}
function Guard.enter(self, who)
    if game.entity(who).is_player then game.talk(who, "guard") end
end
return Guard
```
```lua
game.on("choice", function(p, dialogue, node, index)
    if dialogue == "guard" and node == "bribe" and index == 1 then
        if game.take(p, "coin", 5) then game.set_data(p, "gate_open", true) end
    end
end)
game.on("talk_end", function(p, dialogue)
    if dialogue == "guard" and game.data(p, "gate_open") then game.tell(p, "The gate opens.") end
end)
```

### Telemetry: `game.track`
- `game.track(name, player, value)`: mark a milestone ("coin",
  "boss_down", "win") for telemetry and tests; `player` (may be nil) is
  who it is about, `value` defaults to 1. Real servers record it (with
  joins, leaves, positions, respawns and triggers) for the
  telemetry_report tool, and play sessions show it as a "track" event.
  The game kit already tracks pickup, checkpoint, death, killzone,
  race_start, race_finish, quest_start, quest_done and win.

### Characters that answer in their own words: `game.ask`
- `game.ask(persona, player, text, fn(reply, info))`: ask a talking
  character from `npc_ai.toml` (personas: who they are, what they know,
  rule replies, fallback lines; and a budget). `player` may be nil. The
  answer comes on a later tick: a matching rule first (free), else the
  language model on the game server while the budget allows, else a
  fallback line, so `fn` always runs. `info.source` is "rules", "ai" or
  "fallback" (`info.reason` says why), with `tokens_in`, `tokens_out`,
  `wait_s`. Tests, playtests and bots never call the model.

```lua
game.on("chat", function(player, text)
  if text:sub(1, 1) ~= "@" then return end
  game.ask("baker", player, text:sub(2), function(reply)
    game.tell(player, "Mira: " .. reply)
  end)
end)
```

### Player data and items
What the game remembers about each player: named values (progress,
choices they made) and items (an inventory of counts). Both are saved
by player name in the server's game folder
(`saves/players/<name>.json`), every 10 seconds and when the player
leaves, and are back when a player with that name joins again, also
after the server restarts. Entity props (`game.set_prop`) are not saved;
use these for anything that must last.
- `game.data(player, key)`: a saved value, or `nil` when it was never
  set.
- `game.set_data(player, key, value)`: save a number, true/false, text
  (up to 64 KB) or a table of those (lists and named fields, nested up
  to 8 deep: a map, a talent tree, a town); `nil` removes it. A player
  holds at most 4096 values and 1 MB of them by default (each value
  counts its key and its text as JSON; `game.set_limits{saved_values,
  saved_bytes}`); keys are at most 64 characters. A value that does not
  fit is an error and changes nothing, so check `pcall` where a value
  grows with play. A change that makes a player's values smaller always
  works, even over the limit, so a value can be shortened as well as
  removed.
- `game.world_data(key)` and `game.set_world_data(key, value)`: the same
  for values that belong to the world, not to a player (a town anyone
  may visit, a boss that was beaten, a market's prices). Saved in the
  game's `saves/world_values.json` beside the players' values, there
  before anybody joins and after the server restarts; up to 65536 values
  and 8 MB by default (`game.set_limits{world_values, world_bytes}`).
  `game.world_data_keys(prefix?)`: their keys, those starting with
  `prefix` when given (`"town_"`). Kept by `play_restart` too; `play_start`
  starts without them.
- `game.set_limits{players = n, saved_values = n, screen_values = n}`:
  how many players may be in the game at once (64 unless changed, up to
  256; lowering it sends nobody away), and how many saved values (up to
  65536) and screen values (`game.ui_set`, up to 16384) each player may
  hold; also `saved_bytes` (bytes of saved values per player, up to 64 MB;
  raising `saved_values` without `saved_bytes` in the same call raises the
  bytes to 320 a value, so 16384 values get 5 MB),
  `world_values` (up to 1048576) and `world_bytes` (up to 64 MB) for
  `game.set_world_data`; `marks` and `player_marks` (marks everybody
  sees, and each player's own, up to 4096 each, default 256); `game.limits()` reads them all. The tool `play_load_test` says how
  many players the game holds.
- `game.away(player)`: real seconds since this player was last in the
  game (by the computer's clock, from when their file was last written:
  as they left, and at least once a minute while they play), or `nil` for
  a new player. Never negative, also when the clock was set back. Use it
  for "while you were gone" rewards: crops that grew, energy that came
  back. Play tests set it: `play_start` and `play_restart` take `away`.
- `game.info()`: what the game is: `{name, id, version, engine,
  packaged}`. In a packaged game, the name, id and version `cubiq
  package` was given (flags or `package.toml`) and `packaged = true`;
  from source, what `package.toml` says (name defaults to the project
  folder's, `id` and `version` may be nil) and `packaged = false`.
  `engine` is the Cubiq version running it. For a menu's "version 0.30.0
  beta" line, and to tell players of two builds apart.
- `game.now()`: the real time, seconds since 1970 in UTC, with
  fractions; the same all through one tick. Use it for weekly resets,
  daily quests, events on a date. It is not the game's own time
  (`game.time`) and goes on while the game is paused. Play tests set it:
  `play_start` takes `now` (seconds, or text like
  `"2026-12-27T23:59:00Z"`), and from then it runs on with the ticks, so
  a test plays the same every time; `play_step` takes `clock` to move it
  on by that many seconds (a day, a week) in one step.
- `game.date(t?)`: the calendar of `t` (seconds as `game.now` gives, or
  text like `"2026-12-27T23:59:00Z"`; default now), in UTC: `{year,
  month, day, hour, minute, second, weekday (1 Monday to 7 Sunday),
  yearday, week, week_year (ISO weeks: Monday first, week 1 holds the
  year's first Thursday), week_start, day_start (seconds of that week's
  Monday 00:00 and of that day's 00:00: compare with a saved one to see a
  new week or day), time}`. A weekly reset:
  `local w = game.date().week_start; if game.world_data("week") ~= w then
  game.set_world_data("week", w) ... end`. For local time add the
  player's offset yourself; the engine keeps to UTC so every player sees
  the same reset.
- `game.give(player, item, count?)`: give `count` (default 1) of an
  item. Returns how many they have now. A player holds at most 64
  different items.
- `game.take(player, item, count?)`: take `count` (default 1). Returns
  `false`, and takes nothing, when they have fewer.
- `game.count(player, item)`: how many they have (0 when none).
- `game.items(player)`: everything they hold, as `{item = count}`.
- Dialogue choices read and write the same values (`set`, `if`), and
  the player's client is told its items whenever they change.
- Playing from the editor keeps this data between plays, like a real
  game would; delete the `saves` folder of the play copy
  (`.voxel/play/server/saves`) to start fresh. `play_start` (MCP) always
  starts fresh.

```lua
game.on("join", function(p, name)
    local visits = (game.data(p, "visits") or 0) + 1
    game.set_data(p, "visits", visits)
    if visits == 1 then game.give(p, "coin", 10) end
    game.tell(p, "Visit " .. visits .. ", coins: " .. game.count(p, "coin"))
end)
```

### Quests and inventory
A quest is a file `assets/quests/<name>.toml` (made with `quest_save`):
a title, steps done in order, and rewards. Each step has one goal:

| goal | target | done when |
|---|---|---|
| `"talk_to"` | a dialogue's name | the player has had that conversation |
| `"collect"` | an item's name, with `count` | the player holds that many (`take = true` takes them then) |
| `"reach"` | an entity's or trigger's name, or `at = [x, y, z]` | the player is within `radius` metres (default 3), or walked into the trigger |
| `"defeat"` | an entity kind or name, with `count` | the player beat that many (anything with `kit/health`: `kit/npc`, `kit/enemy`) |
| `"flag"` | a saved data key | that value is set (a script's `game.set_data`, a dialogue choice's `set`), or a script calls `game.quest_progress` |

```toml
# assets/quests/herbs.toml
title = "Herbs for the healer"
description = "The healer needs three herbs from the meadow."

[[steps]]
id = "gather"
text = "Find 3 herbs"
goal = "collect"
target = "herb"
count = 3

[[steps]]
id = "return"
text = "Bring the herbs to the healer"
goal = "flag"
target = "herbs_given"

[rewards]
items = { coin = 10 }
score = 5
```

The game runs quests by itself: `kit/quests` loads in every game that
has quest files, watches the goals and gives the rewards. Scripts only
start quests and listen:
- `game.quest_start(player, name)`: start a quest for a player. Returns
  `false` when they already started or finished it.
- `game.quest_state(player, name)`: `"none"`, `"active"` or `"done"`, and
  for an active quest also the step number, how far that step is and out
  of how many: `local state, step, have, need = game.quest_state(p, "herbs")`.
- `game.quest_progress(player, name, amount?)`: count the player's
  current step up by `amount` (default 1) from a script, for goals the
  engine cannot see ("ring the bell"); a step that reaches its count is
  done. Returns the state afterwards.
- `game.quest_info(name)`: the quest file as a table (`title`, `steps`,
  `rewards`; each step also has `line`, its text in the quest log, and
  `need`), or `nil`. `game.quest_list()`: the names of the game's quests.
- Events `"quest_start"`, `"quest_step"` and `"quest_done"` (above).
- `require("kit/quests")` has more: `quests.list(player)`,
  `quests.reset(player, name)`, settings for the messages and sounds.

Progress is saved player data, so it lasts like everything else there,
and **dialogue choices start and check quests with their `set` and
`if`**, without any script. For a quest named `herbs`:

| key | value |
|---|---|
| `quest_herbs` | not set: never started; `"active"`; `"done"`. A choice with `set = { quest_herbs = "active" }` starts the quest. `if = "!quest_herbs"`: only while it was never started |
| `quest_herbs_done` | `true` once it is finished (`if = "quest_herbs_done"`) |
| `quest_herbs_<step id>` | `true` while the step with that `id` is the current one (`if = "quest_herbs_return"`: the player is back with the herbs) |
| `quest_herbs_step` | while active: the step number, counted from 1 |
| `quest_herbs_count` | while active: how far the current step is |

So a healer who gives the quest and takes the herbs is two choices:
`{text = "Can I help?", if = "!quest_herbs", set = {quest_herbs = "active"}}`
and `{text = "Here are your herbs.", if = "quest_herbs_return", set =
{herbs_given = true}}`. Put the dialogue on a character with `script =
"kit/talker"` and `props = {dialogue = "healer"}`: players talk to it
with the interact key (E).

**The inventory screen.** Players open it with I: their items and their
active quests with the current step ("Find 3 herbs (1/3)"). It is the
engine's ready Glass screen `bag` in your game's look (`assets/ui/game.look`,
else the look of your HUD). To change it, save your own screen named
`inventory` (`glass_save {"name": "inventory", "from": "bag"}`). The engine
fills in these values, on top of the values your game set with
`game.ui_set`: `bag` (a list of `{icon, item, name, count}`, ready for
slots), `log` (active quests: `{title, about, text, have, need, part}`),
`done` (finished quests: `{title, about}`), and as plain text
`items` (one item per line), `quests` (each active quest: its title,
then its step), `item_1`... `item_12` and `quest_1`... `quest_6` (single
lines), `item_count`, `quest_count`, `quests_done`, `no_items` and
`no_quests`, `inventory_key` (the key or button that closes it). Items come from `game.give` (and `kit/pickup` with an
`item` prop). `kit/quests` also sets the screen value `quest` (the
player's first active quest and its step) for a line on the HUD.

### Movement and held buttons
- `game.set_movement{jump = 2.5, walk = 6, run = 9, gravity = 20, step =
  0.6}`: how every player moves: jump height (metres, 0 to 20), walk
  and run speed (m/s), gravity (m/s², 1 to 100) and the highest step
  they walk up (metres, 0 to 2). Only the fields given change; players' own
  movement prediction is told, so there is no stutter.
- `game.set_movement(settings, id)`: the same for one player or walking
  character only: a speed potion, a slowed or rooted enemy (`walk = 0,
  run = 0, jump = 0`), light gravity to glide. Each call replaces that
  one's earlier changes; `game.set_movement(nil, id)` ends them. For
  slows, stuns and hastes that must add up, use `game.movement_effect`.
- `game.movement_effect(id, name, {speed = 0.5, jump = 1}, seconds?)`:
  a named change to how one player or walking character moves that adds
  up with its others: `speed` and `jump` are times the usual (0.5 halves,
  0 stops), `stun = true` stops walking, running and jumping. Effects
  multiply: a slow of 0.5 and a frost of 0.5 make 0.25, and a stun stops
  it whatever else it has. The same name again replaces that effect (a
  slow that is refreshed), so give each source its own name. It ends by
  itself after `seconds` (leave it out: until ended).
  `game.end_movement_effect(id, name?)` ends one (nil: all); `game.movement(id)`
  shows the speeds with every effect applied and `effects` (name:
  `{speed, jump, seconds_left}`). Bots see them in `play_state` (`body`)
  and `play_observe`.
- More settings, for everyone or one: `height`, `width` and
  `eye_height` (metres: a giant sees from higher up and a tiny player
  fits small gaps; with only `height` the eyes keep their share),
  `scale` (one entity only: its box and eyes grow with it and it is
  drawn that size; `{scale = 2}` is a giant), `air_accel` (how fast
  steering changes the speed off the ground, m/s², default 14; 0 keeps a
  leap's speed), `drag` (slowing off the ground, per second, default 0)
  and `max_fall` (fastest fall, m/s, default 50).
- In water: `swim` (m/s, default 2.6, run adds 40%; it follows `walk`
  unless given), `swim_up` (jump held, default 3), `dive` (dive button
  held, default 3; 0: no diving at all, also not by looking down),
  `dive_angle` (how far down a swimmer at the surface must look to go
  under, degrees, default 30), `rise` (how fast a body fully under drifts
  up by itself, m/s, default 0.6; 0 stays at its depth) and `buoyancy`
  (lift, times gravity, default 1.4: below 1 it sinks, so lead boots are
  `game.set_movement({buoyancy = 0.7}, p)`).
- `game.movement(id?)`: those values now (of one character), as a table.
- `game.set_motion(id, settings)`: a steady push or another way to move
  that lasts, instead of `game.launch` every tick. The player's own
  machine runs it too, so the view stays smooth. Settings: `velocity`
  ({x, y, z} m/s: carried along on top of its own walking, like wind, a
  current or a conveyor), `accel` ({x, y, z} m/s²: a push that builds up
  speed, a jetpack), `gravity` (times the usual: 0 floats, 0.3 drifts
  down), `drag` (slowing, per second), `seconds` (then it ends by itself),
  and `mode`: `"walk"` (default), `"fly"` (no gravity, moves where it
  looks, jump rises; `speed` m/s, default the walk or run speed) or
  `"glide"` (falls at most `sink` m/s, default 2, and steers). `tether =
  {point = {x, y, z}, length = 6}` holds the chest within `length` of a
  point: a rope or grappling hook that swings. Each call replaces the
  last; `game.set_motion(id, nil)` ends it. Flying fast stays smooth on
  a slow network too: when a player's input comes late, the ticks run
  meanwhile (on their last input, up to 6) stand in for it, so their
  own window is not put back. Example, a grapple:
  `game.set_motion(p, {tether = {point = hit, length = 8}, drag = 0.1})`.
- `game.motion(id)`: how it moves now: `velocity` ({x, y, z} m/s),
  `speed`, `ground_speed`, `on_ground`, `touching_wall` (moving into a
  wall last tick), `in_water`, `under_water` (the eyes too), `walking` ({x, z}: the direction a
  player's controls ask for, length up to 1), `running`, `jumping`, `diving`,
  `mode`, `tether` (its point) and `seconds_left`. nil if it is gone.
- `game.launch(id, velocity)`: throw a player or walking character with
  a velocity in m/s (up to 60): a charge, a leap, a knock back. It flies
  until it lands, so give `y` at least 3 to clear the ground. Smooth
  for the player (unlike `game.move` in small steps). Works on
  anything that could walk, also before it ever did; false for physics
  bodies, triggers and ids that are gone.
- `game.held(player, button)`: true while the player holds `"primary"`
  (left mouse), `"secondary"` (right mouse), `"jump"`, `"run"`, `"dive"` or a
  control the game made (`game.set_keys{controls = ...}`) down.
  For mining: count ticks in a `"tick"` handler while it is held, then
  break the block. The `"action"` event still fires once per press.

### Entities
- `game.players()`: list of player entity ids.
- `game.entity(id)`: a table `{id, kind, name, pos, yaw, model, size,
  script, rig, clip, clip_time, clip_speed, is_player, props}` or `nil`
  if it is gone. `clip` is the clip a script put on it, `clip_time` the
  second of it that shows now, `clip_speed` 0 while it is held.
- `game.find(name)`: the id of the entity with that name, or `nil`.
- `game.entities(kind)`: ids of all entities of a kind (all if `nil`).
- `game.near(pos, radius, kind)`: ids within `radius` metres, nearest
  first (`kind` optional).
- `game.spawn{kind = "coin", name = "", pos = {...}, yaw = 0, model =
  "prefab name", size = {x, y, z}, script = "coin", rig = "player",
  props = {...}}`: make an entity; returns its id. `kind` and `pos` are
  required; "player" is not allowed. `model` must be a saved prefab
  (`scale = 0.25` draws it smaller, `hover = true` bobbing and turning,
  for things to pick up);
  `rig` a rig (it is then drawn from the rig's parts and can animate).
  A `script` behaviour starts (its `init` runs) as soon as the handler,
  timer or method that spawned it returns, before any other script code,
  so a timer that runs next already sees it (`enemy.count()` counts
  enemies a spawner just made). Inside the same function it has not
  started yet.
- `game.remove(id)`: remove an entity (not players).
- `game.hide(id, seconds?)`: stop drawing an entity (a player too) for
  `seconds`, or until `game.show(id)`: invisibility, a hiding place, a
  character off stage in a cutscene. It still moves, collides and can be
  hit; scripts still find it. Other players' windows and bots' pictures
  leave it out, bots' `play_observe` does not list it and `play_state`
  marks it `hidden`. `game.hidden(id)`: false, true (until shown) or the
  seconds left (so enemy scripts can ignore hidden players).
  `game.hide(id, seconds, {untouchable = true})` also lets attacks pass
  through it while hidden (`game.hit_scan`, `game.hit_sphere`,
  projectiles): a boss that burrows keeps its id, props and health.
- `game.attach(id, part, model, how?)`: carry a prefab on one part of the
  entity's rig, seen by every player and in bots' pictures: a weapon in
  the hand, a helmet on the head, armour on the chest. `part` is a part
  of its rig. The built-in people (`player`, `human`, the library's
  knight and villagers) have `head`, `torso`, `belly`, `hips`, and for
  each side `arm_l elbow_l hand_l leg_l knee_l foot_l` (`_r`; `human`
  has `chest` and `spine` for `torso` and `belly`). What you put on an
  `arm` or `leg` is measured from the middle of the whole limb and goes
  with the piece it reaches: a sword at the end of `arm_r` follows the
  hand when the elbow bends. An entity without a rig has one part,
  `"body"` (its feet, facing its way). `how` is `{scale, offset, turn}`:
  `scale` times the model's size (0.05 to 10, on top of the entity's
  own), `offset` metres from the part's centre in the part's own turn
  (x forward, y up, z to the side; at most 2), `turn` degrees `{yaw,
  pitch, roll}` on top of the part's. One model per part: attaching
  again replaces it. It moves with the part's animation and grows with
  the entity's scale. For the player rig's right hand:
  `game.attach(p, "arm_r", "sword", {offset = {0, -0.3, 0}, turn = {0, -90, 0}})`.
  `game.hold` is only what the player sees in their own first-person
  hand, so call both to arm a player. `how` may also have `colors`, as
  on `game.set_model`: a dyed cloak, a team's shield.
- `game.detach(id, part?)`: take off what one part carries (all parts
  when `part` is left out); true if something was taken off.
- `game.attached(id)`: `{part = model, ...}`.
- `game.move(id, pos, yaw)`: move or teleport an entity (players too;
  `yaw` optional, degrees). One that sits (`game.sit`) gets up and goes
  there; who sits on it goes with it.
- `game.impulse(id, push, at?)`: shove a physics body (debris, things with
  `game.set_body`, limp figures) once: `push` is a change of momentum in
  kg·m/s; returns the body's mass in kg (so
  `game.impulse(id, {x = 0, y = 5 * mass, z = 0})` adds 5 m/s upward).
  `at` is the point of the world that is hit, so that it turns too.
- `game.in_water(id)`: true if the entity is in water or another liquid.
  Players, walking characters and debris: at least a quarter under (the
  same test as the `"enter_water"` event). Anything else: there is liquid
  at its `pos`. False for an id that does not exist.
- `game.set_density(id, density)`: how a physics body (debris) behaves
  in liquid, as a multiple of water: below 1 it floats (0.5 rides half
  out of the water), above 1 it sinks. Debris starts at 2.4 (stone),
  except pieces of bark or leaves, which start at 0.6 and float.
  Characters always float.
- `game.clips(id)` (or `game.clips("rig name")`): the clips a rig has,
  name -> seconds (`for name, secs in pairs(game.clips(id))`); empty for
  an entity without a rig.
- `game.play(id, clip, options)`: play an animation clip of the entity's
  rig ("wave", "attack"); everyone sees it start at the same moment. Clips
  that do not loop hold their last pose. `game.play(id, nil)` goes back
  to the automatic clips (characters: idle, walk, run, jump, fall).
  Options, all optional:
  - `over = "torso"`: only on that part of the rig and all that hangs from
    it, while the rest goes on walking, running or jumping by itself:
    `game.play(id, "slash", {over = "torso", once = true})` swings a sword
    on the run. "torso" is everything above the hips, whatever the rig
    calls its parts; "arm_r" is one arm; `over = true` is the parts the
    clip has keys for.
  - `once = true`: end by itself after one time through (also a looping
    clip), instead of a timer that calls `game.play(id, nil)`.
  - `fade = 0.1`: seconds to come in and to go (0.1 with `over`, else 0.2).
    From one clip over a part to the next over the same part it goes
    straight from the one to the other: the clip below never shows through.
    With `once` it goes by the clip's own time, so at `speed = 2` it goes
    twice as fast.
  - `speed = 0.5`: half as fast (0 to 20; 0: held). To make a wind-up last
    as long as a spell of 2 seconds: `speed = length / 2`, where `length`
    is the clip's (`rig_get` says it).
  - `from = 0.3`: begin this many seconds into the clip. With `speed = 0`
    it stands still in that pose.
- `game.play_speed(id, speed)`: change the speed of the clip a script put
  on, from the pose it shows now. 0 holds it, 1 (or nothing) goes on as it
  was made; a clip played `once` ends that much later. Returns `false` if
  no script's clip is on (the automatic walk, run and idle are not
  changed; with `over` the rest of the body goes on moving). A hard hit
  that stops both fighters for a moment:

  ```lua
  local function hit_stop(ids, seconds)
      for _, id in ipairs(ids) do game.play_speed(id, 0) end
      game.after(seconds, function()
          for _, id in ipairs(ids) do
              if game.entity(id) then game.play_speed(id, 1) end
          end
      end)
  end
  hit_stop({me, foe}, 0.1)
  game.shake(me, 1, 0.25)
  ```
- `game.reach(id, part, target, options)`: bend a limb while a clip plays
  so that its end arrives at the thing that is really there: a paw on the
  mug, a hand on the rail. For people, animals, any rig with jointed
  limbs. `target` is a place, an entity (its surface, seen from the
  shoulder), or `{entity = foe, part = "head"}`; add `offset = {x, y, z}`
  to name the very point (metres from the entity's `pos` or the middle of
  the part, in its own turn). A thing that moves is followed. Returns
  `true, 0` when the limb gets there at the hit and `false, metres` when
  it is out of reach (it then stretches towards it): step nearer first.

  ```lua
  game.play(cat, "swat", {once = true})
  local ok, short = game.reach(cat, "paw_fr", mug)
  ```

  Call it after `game.play`: its seconds are those of that clip, it is
  held and slowed with it and ends with it. Without a clip they count
  from now. Options, all optional:
  - `from`, `hit`, `to`: when it leaves the clip, is there, and lets go.
    Without them the clip's event `hit` says when it is there (and it lets
    go just after); without such an event it is there after 0.15 s and
    stays until `game.reach(id, part, nil)`.
  - `back = 0.2`: seconds to return to the clip. `weight = 1`: 0.5 goes
    half the way.
  - `point = {x, y, z}`: the point of the part that arrives, metres from
    its joint (else the tip of the fingers, the sole of a paw).
  - `limb = "arm_r"`: the highest part that moves (else found by itself).
    A leg made of one piece cannot get shorter; give it a joint.
- `game.look_at(id, part, target, options)`: turn a head (`part = nil`:
  "head") to a place, an entity (its head, if it has one) or a part, and
  follow it; the neck takes its share. `turn = 70` and `tilt = 45` are the
  most it turns to a side and up or down, degrees; `fade = 0.3` the
  seconds it takes; `weight = 1`. `game.look_at(id, part, nil)` looks
  ahead again.
- `game.feet(id, true, {step = 0.35})`: its feet stand on the ground that
  is under each of them: stairs, slopes, rubble up to `step` metres high,
  with the knees bent to match. `game.feet(id, false)` ends it. For legs
  with a knee; off by default. Movement, collisions and `pos` stay as they
  are: this and the two above change only the pose, the same on every
  player's screen.
- `game.set_model(id, name)`: draw it in another body, on the next tick,
  also in the middle of a leap: its clips, the clip's time, what it
  carries, reaches for and is hit on stay as they are. A body is a rig
  whose parts have the same names: write the calm cat and the fighting cat
  with `model_write` as two models (`cat`, `cat_fight`) with the same
  `part` lines. Parts the body has besides hang along; parts it lacks are
  not drawn. `game.set_model(id, nil)`: its own body and face again. For
  an entity without a rig it changes its prefab.
- `game.set_model(id, name, {parts = {"eyes", "mouth"}})`: only these
  parts from that model, over whatever body it has: a face. Give eyes,
  brows and mouth a part each, and write each look as a small model with
  the same names (`part head at=...`, `part eyes on head at=...`). With
  `nil` for the name these parts are its own again. A body and its faces
  are all voxels or all smooth. Not for a dressed `person`, whose body
  changes only as a whole.
- `game.set_model(id, name, {colors = {skin = "#8d5a3b", hair = "#c9a227"}})`:
  draw it in other colours, for this entity only: skin tones, hair
  colours, dyed clothes, team colours, a rarer monster. The names are the
  ones its model gives its colours (Clay's `color skin #c98b6b`, and a
  dressed `person`'s `skin`, `hair` and clothes), and the new colour
  keeps the model's shading and texture: a darker shade stays as much
  darker. No materials are added to the project. Colours it is not
  given stay its own; `colors = {}` gives back all its own. A model saved
  with an older engine names its colours once it is written again with
  `model_write`. Not for smooth models.
- `game.set_colors(id, {skin = "#8d5a3b"})`: the same without changing
  its body; `nil` gives back its own. `game.colors(id)`: the colours it
  is drawn in instead (a table of name and "#rrggbb"; `nil`: no such
  entity). `game.color_names(model)`: the colours a model names, with the
  colour each is written in.
- `game.bend(id, part, {turn = {0, 0, 20}, shift = {0, 0.01, 0}, size =
  {1, 0.1, 1}, fade = 0.1})`: turn (degrees, as a clip's keys), shift
  (metres) and size one part, with all that hangs from it, on top of its
  clip, and blend to that in `fade` seconds: a brow that sinks, a jaw that
  opens, eyes that close (`size` y near 0), an ear that shrinks to nothing
  (`size = 0`). It stays until the next call; `game.bend(id, part)` goes
  back to normal. A dressed `person` shows `turn` and `shift` only on
  joints of its body, and no `size`.
- `game.smear(id, {by = 1.6, part = "paw_fr", along = {x, y, z}, seconds =
  0.07})`: squash or stretch for a picture or two. `by` times as long
  along the way it goes (a part: the way it swings; or say `along`, a
  direction in the world) and thinner across, so it stays as big. Below 1
  it is squashed: `game.smear(id, {by = 0.7, along = {0, 1, 0}})` on
  landing. Without `part` the whole figure.
- `game.drawn(id, 12)`: held drawings: the figure changes its pose 12
  times a second (or 8, or 24) whatever clips play, with all of the above,
  while the camera and its place in the world go on smoothly.
  `game.drawn(id, nil)`: a new pose for every picture. Clip events and
  hits keep their own time.
- `game.rig(id, name)`: give an entity a rig (`nil` removes it). Players
  start with the built-in rig "player". "human" is a person with elbows,
  knees, wrists and ankles, made for movements written with
  `motion_write` (add a ready one, such as kick, punch, backflip or
  dance, with the source `base kick`). Built in as well, so a crowd
  does not look like one person: "person_green", "person_dark", "person_orange" and "person_blue" are the same body in other clothes, and "beast_grey" is a grey figure for animals and monsters.
- `game.prop(id, key)`: read a custom property.
- `game.set_prop(id, key, value)`: store a custom property (numbers,
  strings, booleans, tables).

### AI: walking characters
Any entity that is not a player can walk the world like a player does
(gravity, steps, jumps onto ledges up to about 0.85 m by default, falls
up to 3 m), along a path the server finds round walls and over hills.
Path searches use each character's own body: its width, height, step
and jump as set with `game.set_movement(settings, id)` (give it
`jump = 1.5` and its paths go up 1 m blocks). Give it `rig = "player"`
(or your own rig) and it animates as it walks.
- `game.walk_to(id, pos, opts)`: send it walking to `pos`. Returns `true`
  if the way goes all the way there, `false` if there is no way all the
  way (it walks to the nearest place it can reach and `"no_way"` runs),
  `nil` if there is nowhere to stand near `pos`. `opts` (optional):
  `{run = true, jump = false, max_drop = 1, max_nodes = 20000,
  later = true, whole = true}`. `later = true` finds the way in the
  background over the next ticks, so the tick is never slow however long
  the search: it returns `true` at once (or `nil`), `game.walking(id)` is
  true while it searches, it sets off once the way is found, and
  `"no_way"` runs if the way does not go all the way. `whole = true`: go
  only if the way goes all the way; otherwise stay put (`"no_way"` still
  runs). When it arrives, `arrive(self)` and the `"arrive"` event run;
  if it is blocked for about 3 seconds it stops and `"stuck"` runs.
- `game.follow(id, target, distance, opts)`: keep walking after another
  entity (a player), stopping `distance` metres from it (default 2). The
  path is found again as the target moves. `"arrive"` runs each time it
  catches up. Same `opts` as `walk_to` (`later = true` for the first
  search; later ones run as it walks).
- `game.stop(id)`: stop walking, following or searching.
- `game.walking(id)`: true while it is walking, following or searching.
- `game.path(from, to, opts)`: the path without walking it:
  `{points = {{x, y, z, jump}...}, length, complete}`, or `nil`.
  `opts.body = id` searches as that character would walk (its size,
  step and jump); otherwise as the game's default body.
- `game.nav_area(name, {min, max}, {cost = 0.6, closed = false, tag =
  "road"})`: a box the searches treat apart. `cost` is what a metre in
  it costs against 1 elsewhere (0.5: a way twice as long on it is as
  good; up to 100 for mud to keep out of), `closed = true`: nobody's path
  goes in (a building site; one who stands in it may walk out). Searches
  never run scripts: they look the areas up. The same name again moves
  or changes it; `game.nav_area(name, nil)` removes it;
  `game.nav_areas()` lists them by name. Up to 4096. Every walker heeds
  every area unless its `walk_to`, `follow` or `path` options say
  `areas = {"site", ...}` (only these, by name or tag) or `ignore_areas
  = {"road"}` (all but these): raiders that don't care for roads give
  `ignore_areas = {"road"}`. The choice holds for that walk and the
  searches it makes later (following, `later = true`). Where areas
  overlap the cheapest counts, and closed wins. Paths that keep to a
  road are not straightened across the grass.
- `game.set_path_budget(squares)`: how many squares all background
  searches (`later = true`) together may look at in one tick (default
  2000; share it out among them). `game.path_budget()` reads it.
- `game.can_see(a, b)`: true if nothing solid is between them; one sees
  through glass (materials with transparency 0.25 or more) and water. `a` and
  `b` are entity ids (their eyes) or positions.

At most 8 searches that run at once (`walk_to`, `follow`, `path` without
`later`) per tick; background ones have no such limit. A search looks at
up to 6000 squares of 0.5 m by default (`max_nodes` up to 40000). Long
searches that run at once make the tick slow: use `later = true` for
many characters (kit/npc and kit/enemy do). A guard that chases players it can see:

```lua
local Guard = {}
function Guard.init(self) game.every(0.5, function() Guard.look(self) end) end
function Guard.look(self)
    for _, p in game.players() do
        if game.can_see(self.id, p) and not self.chasing then
            self.chasing = p
            game.follow(self.id, p, 1.5, {run = true})
        end
    end
end
function Guard.arrive(self) if self.chasing then game.broadcast("Caught!") end end
return Guard
```

### Combat: actions, hits, damage, projectiles
Players press action buttons (the `"action"` event); scripts decide what
they do. The usual chain: an action arrives, the script asks what the
attack touches (`game.hit_scan` for a shot, `game.hit_sphere` for a
swing) or launches a projectile (`game.shoot`), and what is hit takes
`game.damage`. `kit/weapon` and `kit/npc` do all of this from entity
props; write it yourself only for something they cannot do.
- `game.hit_scan(from, dir, range, ignore)`: the first thing a straight
  line from `from` in direction `dir` meets within `range` metres
  (default 50, up to 300): `{id, point, normal, distance, material}` or
  `nil`. `id` is the entity hit; for the voxels (a wall, the ground) `id`
  is nil and `material` names what was hit. `ignore` (optional) is an
  entity id or a list of ids the line passes through: give the attacker,
  or the line stops in their own body.
- `game.hit_sphere(center, radius, ignore, through_walls)`: the ids of
  the entities within `radius` metres of `center` (up to 64), nearest
  first. Ones behind a wall are left out unless `through_walls` is true.
- What can be hit: characters (players, anything that walks or has a
  rig), physics bodies, and entities with a `size` or a `model`. Spawn
  points, triggers and projectiles are never hit.
- `game.damage(target, amount, source)`: tell the game that `target`
  takes `amount` damage from `source` (an entity id, optional). It runs
  the target's own `damaged(self, amount, source)` method and every
  `"damage"` handler, and returns `true` if one of them says the target
  died. With `kit/health` loaded (any kit behaviour that hurts loads it)
  players and entities with an `hp` prop lose health; nothing else
  happens to entities without health. All damage in a game goes through
  here: weapons, projectiles, enemies, kill zones.
- `game.shoot{from = pos, dir = {x, y, z}, speed = 30, gravity = 0,
  life = 3, owner = id, damage = 0, radius = 0.1, explode = 0,
  effect = "sparks", sound = "impact", model = "prefab", name = ""}`:
  launch a projectile; returns its entity id (kind `"projectile"`), or
  `nil` when 256 are already flying. Only `from` and `dir` are required.
  It flies at `speed` m/s (up to 300), drops by `gravity` m/s² (9.8 for
  an arrow), and ends after `life` seconds (up to 30). It hits the
  voxels and any entity that can be hit except its `owner`; `radius`
  makes it fatter against entities. When it hits, the `"projectile_hit"`
  event runs, `effect` and `sound` play there, and with `damage` above 0
  what it hit takes `game.damage(target, damage, owner)`. With `explode`
  (metres, up to 4) it also strikes the world and its objects there with
  power 10 (see "Breaking things": what is stronger holds), chunks fly
  out, pieces left without support break off and fall like after any dig,
  everything in the blast takes the damage, and it also goes off when its
  life runs out (a grenade). Projectiles are cheap: players are sent a
  projectile once, when it is launched, and draw its flight themselves.
- `game.set_digging(on)`: may players dig and build with their clicks
  (true when the game starts)? Games with weapons usually turn it off.

### Breaking things
Every material has a strength, every blow a power. A blow breaks what
is at most as strong as its power, and chips what is a little stronger
(half as strong a blow makes half as wide a hole): leaves 0.5, dirt, sand and glass 1,
wood 3, brick 4, concrete 6, rock 8, metal 9, anything else 5.
Explosions and players' digging have power 10. A world sets its own
numbers, `"never"` and places that never break (the tool `breaking_set`,
or here).
- `game.strike{pos = pos, radius = 0.5, power = 10, dir = nil, push = 4,
  chunks = 8, world = true, objects = true, by = nil}`: a blow, such as a
  hammer or a cannonball. Within `radius` metres (up to 6) it breaks out
  voxels weaker than its power, fewer towards the edge; up to `chunks`
  (0 to 24) of what comes out flies off as `"debris"`, the rest is dust.
  Pieces fly along `dir` (away from `pos` when left out) at about `push`
  m/s. `world = false` spares the world, `objects = false` the objects.
  Returns `{broken = {brick_red = 900}, held = {concrete = 40}, objects =
  {ids that broke}, cracked = {[id] = 0.6}, pieces = {ids}}`. `held`
  names what was too strong or in a kept place. Counts as a voxel edit.
- `game.strike_check{...}`: the same for the world without doing it:
  `{broken, held}`.
- `game.set_breaking{materials = {brick_red = 6, gold = "never"}, keep =
  {{name = "vault", min = {x, y, z}, max = {x, y, z}}}}`: replace what can
  be broken in this game; materials left out keep their usual strength;
  `nil` goes back to the usual strengths and no kept places.
  `cues = {held = {effect = "sparks", sound = "clang"}, cracked = {...},
  broken = {...}}` sets what players see and hear of a blow: by default
  what breaks throws debris, what cracks gives dust, and what holds gives
  sparks, so it is clear what is worth hitting; `""` is none.
  `game.breaking()` reads it.
- Objects: an entity with a `model` breaks when it has a `breaks`
  property, in the level (`entity_place` props) or from a script
  (`game.set_prop(id, "breaks", {strength = 3})`; `true` for all
  defaults, `nil` to stop). It is then solid and stands still. Fields,
  all optional:
  - `strength` (3): the power it takes. Weaker blows add up: how far it
    is cracked is its `cracked` prop, 0 to 1. `"never"`: nothing breaks it.
  - `style`: `"stone"` (lumps), `"wood"` (long splinters) or `"glass"`
    (many shards); from its material when left out.
  - `pieces`: about how many, 2 to 64; by its size when left out.
  - `drop`: once loose, it breaks when it lands at this many m/s or more.
  - `hangs = true`: stays up with nothing under it (a lamp on a wall).
    Everything else falls when the ground under it goes.
  - `loose = true`: starts loose, so blows and pushes move it.
- It breaks where it is hit: small pieces there fly off, what is no
  longer joined to its foot falls, and the rest stays standing as the
  same entity, to be hit again. Figures with a rig (people, creatures)
  never break. Use `"broken"` for the score, the loot
  or the alarm. Pieces are `"debris"` with the object's name; at most
  200 loose bodies exist, the oldest go first.
- `game.collapse{min = {0, 0, 0}, max = {7, 10, 8}}`: a whole building
  comes down: it breaks into big pieces, dust rolls out, and rubble stays.
  Made for many at once (a street, a city): the pieces are only drawn, not
  simulated, so fifty houses in five seconds hardly cost the game a thing.
  Everything solid in the box falls, so start it at the ground (`min` y)
  and leave a little room around the walls; at most 16,384 cubic metres,
  larger ones in several boxes, each from the ground up. Returns `{id,
  falls, down}`: its entity, and in how many seconds it gives way (0.4 or
  more: players get its pieces ready) and lies on the ground. Fields, all
  optional:
  - `name`, `by`: told to `"collapse"` handlers.
  - `delay` (0): seconds until it gives way, at most 600. Give the houses
    of a street each their own, all in one tick if you like (64 a tick).
  - `toward`: the way it topples, `{x, y, z}` (y does not count, and
    longer than 1 is as 1); away from the blast. Without it, it goes straight down.
  - `pieces` (24): into about how many it breaks, 1 to 64; fewer are drawn
    from afar.
  - `rubble` (0.35): the share of it that stays as a heap, 0 to 1.
  - `dust` (1): how much, 0 to 3, of `dust_material` ("concrete").
  - `power` (10): what is stronger, and kept places, stay standing.
  - `sound` ("break"), `land_sound` ("impact"): `""` for none.

  What leaned on it (a bridge, a sign) falls as debris. Furniture is not
  in the voxels: remove or break the entities inside on `"collapse"`.
  People never break; who is in the way is put on top of the rubble, so
  deal the damage yourself. Counts as a voxel edit; at most 256 at once.
- `game.collapse_check{...}`: the same without doing it: `{falls =
  {brick_red = 90000}, held = {rock = 200}, rubble_m = 0.6, seconds = 2}`.
  It reads the building at once: the game stands still for some 50 ms for
  a house (not counted as your script's time), so use it while building
  the game; the tool `collapse_test` does the same.

```lua
game.on("action", function(player, which, aim, eye)
  if which ~= "primary" then return end
  local hit = game.hit_scan(eye, aim, 3, player)
  if hit then
    local s = game.strike{pos = hit.point, radius = 0.5, power = 5, dir = aim, by = player}
    if next(s.broken) == nil and #s.objects == 0 then game.sound("impact", hit.point) end
  end
end)
```

### Physics: bodies, joints, vehicles, limp figures

Metres, kilograms, newtons, seconds, degrees. A thing's own frame is x
forward (the way it faces), y up, z to its right, from the middle of its
underside (its foot). Try things out with the tool `physics_test`.

**Bodies.** A thing with a body falls, slides, tips over, floats, is
pushed by people and by other bodies.
- `game.set_body(id, how?)`: give a thing with a model or a rig a body in
  its own shape, or change the one it has; returns its mass. `how` may
  have `mass`, `density` (times water: below 1 it floats), `friction` (0
  ice, 0.7 usual, 1.5 rubber), `bounce` (0 to 1), `gravity` (times the
  usual; 0 hovers, below 0 rises), `drag` (slowing by the air, a second),
  `fixed` (nothing moves it: a post that others hang on), `centre` (its
  centre of mass from its foot, {x, y, z}; low is hard to tip over) and
  `without` (parts of its rig that bump into nothing).
  `game.set_body(id, false)` takes it away. In a level: the property
  `body`, `true` or the same table. Players and walking characters have
  none. At most 500 bodies; ones that lie still cost nothing. The
  properties `body`, `vehicle` and `joints` are read by the physics only
  when they are `true` or a table: a game's own text or number under
  those names (`game.set_prop(p, "body", "player")`) is left alone.
- `game.body(id)`: `{mass, velocity, speed, spin, yaw, lean, up, centre,
  resting, fixed, wet}` or nil. `lean` is 0 upright, 180 upside down;
  `spin` degrees a second about x, y and z; `wet` the share under water.
- The `pos` of a thing with a model and a body is the middle of its box
  (`game.entity(id).pos`); that of a figure with a rig stays its foot.
- `game.push(id, name, {force = {x, y, z}, torque, at, own, seconds})`: a
  steady push in newtons (weight: 14 for each kilogram) until
  `game.push(id, name)` ends it: a rocket, wind, a magnet. `at` is a
  place on it in its own frame, `own = true` turns `force` with it.
- `game.set_velocity(id, velocity?, spin?)`: m/s and degrees a second.
- `game.set_physics{gravity = 14, steps = 8, max_speed = 100, person = 75,
  push = 500}`: for the whole game: the pull downwards for bodies (m/s²),
  steps a tick (more: stiffer, slower), what a person weighs on a raft
  and how hard one pushes by walking (newtons; 0: not at all). Returns
  the settings now.

**Joints** hold a body to another one or to the world.
- `game.joint{kind = "hinge", a = door, b = frame, at = {x, y, z}}`: returns
  its number. Places are in the world, as things stand now. Without `b`
  it is held to the world. What has no body yet gets one; `b` is then
  `fixed`. Joined things pass through each other unless `collide = true`.
  - `"hinge"`: turns about `axis` (default up: a door). `limits = {least,
    most}` degrees from now, `motor`, `friction` (newton metres).
  - `"ball"`: turns every way: a trailer, a chain, a lamp. `swing` and
    `twist` are the most degrees, `axis` the way it hangs at rest.
  - `"fixed"`: makes two things one.
  - `"slider"`: slides along `axis`: a lift, a piston. `limits` in metres.
  - `"rope"`: from `at` on `a` to `to` on `b` or in the world, at most
    `length` apart (default: as now). A motor winds it in. Drawn
    `thick` (0.05; 0 hides it), `made_of` a material.
  - `"spring"`: the same with `stiffness` (swings a second, 2) and
    `damping` (0.2), pulls and pushes.
  - `motor = {speed = 90, to = 90, force}`: hinges in degrees, sliders and
    ropes in metres (a second). Without `to` it goes on for ever.
  - `strength`: newtons it holds before it breaks (event
    `"joint_broke"`); left out it never does. `name`: to find it again.
- `game.set_joint(joint, {motor = {to = 0, speed = 60}})`: change `motor`,
  `limits`, `length`, `strength`, `friction`, `stiffness` or `damping`;
  `false` takes one away.
- `game.joint_info(joint)`: `{id, name, kind, a, b, speed, pull, at, to}`
  and `angle` (hinge, ball), `place` (slider) or `length`, `apart` and
  `taut` (rope, spring); nil when it is gone. `pull` is in newtons.
- `game.joints(id?)`: numbers of all joints, or those on one thing.
  `game.remove_joint(joint)`: true if there was one.
- In a level: the property `joints`, one or a list, with `with = "name"`
  for the other thing (none: the world) and places from its foot in its
  own frame: `{kind = "hinge", at = {-0.5, 0, 0}, limits = {0, 100}}`.

```lua
-- A drawbridge on two chains: E lets it down and pulls it up.
local bridge = game.find("bridge")  -- lies flat, 4 m long, facing +x
local p = game.entity(bridge).pos
local hinge = game.joint{kind = "hinge", a = bridge, axis = {0, 0, 1},
  at = {p.x - 2, p.y, p.z}, limits = {0, 85}, motor = {speed = 40, to = 85}}
local up = true
game.on("action", function(player, which)
  if which == "interact" then
    up = not up
    game.set_joint(hinge, {motor = {speed = 40, to = up and 85 or 0}})
  end
end)
```

**Vehicles** are bodies on wheels that spring, grip, steer and slide. They
bump into trees, lean in bends, tip over when they are high and narrow, and
run people over.
- `game.set_vehicle(id, how?)`: make a thing one. Parts of its rig with
  "wheel" in the name become its wheels, those in front steer. `how`:
  `kind` ("car" or "boat"), `accel` (7 m/s²), `top_speed` (18 m/s),
  `reverse_speed` (6), `brake` (14), `coast` (1.2: slowing by itself),
  `grip` (1; ice 0.3, racing 2), `steer` (35 degrees), `roll` (0.35: how
  much bends tip it, 0 never, 1 like a real one), `springs` (1.7 swings a
  second), `damping` (0.45), `travel` (0.2 m the wheels go up and down),
  `balance` (0 to 1: holds itself up; 1 for wheels in one line, as
  bicycles), `turn` (60: degrees a second a boat turns), `body` (as for
  `game.set_body`) and `wheels`, a list of `{at = {forward, up, right},
  radius, width, steer, drive, part = "rig part", model = "prefab"}`; with
  `part` or `model` the rest may be left out. Called again it changes only
  what it is given. `game.set_vehicle(id, false)`: a mere body again. In
  a level: the property `vehicle`, `true` or the same table.
- `game.sit(who, vehicle, how?)`: seat a player or a figure. The first
  drives with their movement keys, jump is the handbrake; the camera turns
  with the vehicle. `how`: `at` (feet, from the foot of the vehicle;
  default a part with "seat" in its name, else the middle), `yaw`, `drive`
  (false: a passenger), `toward` (true: the keys name a direction of the
  world, for cameras from above) and `eye` (1.2 m above the feet). Works on
  any body: a swing, a raft. Play a clip that sits with `game.play`.
  **Riding**: `vehicle` may also be a creature that walks (it has walked
  with `game.walk_to`, or has `game.set_movement`): a horse, a camel. It
  needs no body. Its rider's keys walk it the way they point, with its own
  movement (`game.set_movement(settings, id)`: walk, run, step, jump), and it turns that
  way; jump makes it jump. The rider sits on a part with "seat" in its
  name, else three quarters of its height up; `toward` is true unless
  given. Riding stops what it was walking to; once the rider gets off
  (`game.stand`, beside it) it walks by itself again when told to.
- `game.stand(who, pos?)`: get out beside it, where there is room; returns
  where. `game.seat(who)`: `{on, at, yaw, drive}` or nil.
- `game.drive(vehicle, {throttle = 1, steer = -0.5, brake = 0, handbrake =
  false})`: drive by script; it goes on until the next call.
  `game.drive(vehicle)` parks it with the brakes on. With `to = {x, y, z}`
  it steers there by itself, turns round in three goes and stops within
  `near` (2.5 m); call it every tick, it returns true once it is there.
  `max_speed` holds it back. It does not see walls: give it points along
  the road.
- `game.vehicle(id)`: `{speed, steer, lean, wheels, on_ground, sliding, wet,
  driver, riders, settings}` or nil.

```lua
-- E gets in and out; whoever is hit falls down.
game.on("action", function(player, which)
  if which ~= "interact" then return end
  if game.seat(player) then return game.stand(player) end
  local car = game.near(game.entity(player).pos, 4, "car")[1]
  if car then game.sit(player, car, {at = {0.4, 0.5, -0.4}}) end
end)
game.on("run_into", function(who, by, speed)
  game.limp(who, {push = game.body(by).velocity, seconds = 3})
end)
```

**Limp figures** (ragdolls). A figure with a rig, player or not, drops the
way its limbs let it. It never comes apart, and gets up from where it lies.
- `game.limp(id, how?)`: `push` (m/s it is thrown with), `at` (where in the
  world it was hit), `seconds` (gets up by itself after that, once it lies
  still; left out: stays down), `rise` (0.6 seconds to get up), `mass`,
  `stiff` (1; 0 like wet rope, 5 half awake) and `joints`, how far they
  bend by part: `{knee = {bend = -140}, arm = {swing = 115, twist = 60}}`.
  Called again on one that lies there, it is thrown again.
- `game.limp(id, false)`: get up now; true if there was room.
- `game.limp_info(id)`: `{seconds, resting, speed, mass, limbs, pos}` or
  nil. Its `game.entity(id).pos` is under its trunk. While limp it cannot
  walk, and people walk through it; vehicles do not.

### First person: hands, held buttons and blocks
For games seen through the player's eyes (the packaged game, `cubiq
play`), and everything a block game needs:
- `game.hold(player, model, arm?, how?)`: what the player sees in their hand:
  a prefab, `""` for the bare arm, `nil` for nothing (the start). Flat
  prefabs (16 x 16 x 1 voxels) are held like tools, others like a small
  block. `arm` is a prefab for the arm itself (its long side along z).
  Changing it plays a short draw. The arm swings by itself when the
  player clicks and while they hold the left button. `how` sizes and
  places this item: `{scale = 1.5, offset = {x = 0, y = 0.05, z = 0},
  turn = {x = 0, y = 20, z = 0}}`: `scale` times its usual size (0.05 to
  10), `offset` metres right (x), up (y) and forward (z) from its usual
  place, `turn` degrees of yaw (x), pitch (y) and roll (z). Give it with
  each `game.hold` (a sword bigger than a torch). `play_view` through a
  bot's eyes draws the hand the same way, swing included.
  Three more in `how`: `swing` is how it moves when the player clicks: a
  kind (`swing = "slash"`), a table as for `game.swing`, or `false`: only
  when a script asks. `rig = "fp_arms"` draws a rig in front of the eyes
  instead of one prefab: arms, a bow, a gun with a bolt that moves. Its
  origin is the eye and it faces +x, so its parts sit where they are to be
  seen (hands about 0.5 ahead, 0.3 down, 0.2 to the side). It plays
  `clip` (default `"idle"`), holds `model` in `part` (default
  `"hand_r"`), and `scale`, `offset` and `turn` go for the whole of it.
- `game.swing(player, how?)`: swing the arm once from a script. `how` is a
  kind or a table: `{seconds = 0.5, kind = "slash"}`. Kinds: `"chop"` (the
  usual, 0.28 seconds), `"slash"` (right to left), `"backhand"` (left to
  right), `"stab"`, `"overhead"`, `"raise"` (up and held: a spell, a
  torch), `"block"`, `"recoil"`. Or a way of your own: `keys = {{t = 0.3,
  offset = {x = 0.1, y = 0.2, z = 0}, turn = {x = -40, y = 20, z = 0}}, ...}`:
  `t` is a share of the swing (0 to 1, it begins and ends at rest),
  `offset` metres right, up and forward, `turn` degrees round the grip:
  yaw (positive to the left), pitch (positive tips up and back) and roll.
  With a rig in the hand: `clip = "reload"` plays that clip, as long as
  it is or in `seconds`. One with a `how` begins at once; a plain
  `game.swing(p)` moves as the thing in the hand usually does.
- **Seeing the player's own body.** `game.set_camera({body = true}, p)`:
  first person shows the character's own figure, the one others see, but
  for its head, in the clips it plays and with what `game.attach` gave it.
  Weapons swing, hit and glow then as in third person, from one set of
  clips; `game.hold` is not drawn. Clips over the upper body
  (`game.play(p, "slash", {over = "torso", once = true})`) bring the hands
  into view. `body` can be a table: `back` (metres the neck stands behind
  the camera, 0.2), `side` (to the right, 0), `up` (0), `arms` (metres
  the arms are set ahead at the shoulders, 0.1), `follow` (degrees the
  arms turn up and down with the view at most, 70; hanging arms stay),
  `lean` (how much of a clip's lean the trunk keeps, 0 to 1, default 0, so
  a run does not fill the view with the chest), `hide` (parts left out
  with all that hangs from them, `{"head", "neck"}`), `turning` (parts that turn
  with the view, the arms), `clips` (`{slash = "slash_low"}`: another
  clip for this view). A clip called like another with `_first` at the
  end (`slash_first`) takes its place in this view by itself; sounds,
  events and hits still go by the clip that was played.
- Effects in first person (`game.flare` with `part = "hand_r"`, a set of
  effects, their light) hang on what is seen: the thing in the hand
  through its swing, the rig in front of the eyes, or the own body.
  `"hand_r"` is the grip, the name of the held model its middle and blade.
- `game.aim(player, how?)`: `dir, eye, at`: where they look now (length
  1), where their eyes are, and `at`, the point under the middle of their
  screen (nil: nothing within `reach`). `at` comes from their real camera,
  so in third person (`game.set_camera{view = "third", side = 0.7}`) it is
  what the crosshair is on, not what is straight ahead of the eyes. `how`:
  `{screen = true}` gives the camera's own line instead, `dir, camera,
  at`: where the camera looks and where it is, after walls pulled it in,
  so `game.hit_scan(camera, dir, 20, {player})` hits what is under the
  crosshair. To shoot from the eyes at the crosshair, aim from `eye` at
  `at`. `reach` (100 metres, counted from the eyes) is how far `at` is
  looked for. In first person all three ways are the same line.
- `game.block_cursor(player, size, reach?)`: outline the block they look
  at, on a grid of `size` metres, within `reach` metres (5) of their eyes.
  `size = nil` turns it off. It points through water, like
  `game.hit_scan`, and goes by the middle of the screen in third person
  too: the outlined block is `game.aim`'s `at`. Mine it with
  `game.aim(p, {reach = 5})`.
- `game.block_progress(player, done)`: cracks on that block, 0 to 1.
- `game.set_inventory(player, on)`: with `false`, the I key is an
  `"inventory"` action for your own screen instead of opening the
  engine's inventory.
- `game.set_keys(settings, player?)`: which keys do what. Every control
  has a default and any can change: `forward` (W), `back` (S), `left`
  (A), `right` (D), `jump` (Space), `run` (Shift), `dive` (C, unless
  the game uses C for something else: swim down), `primary` (F and
  the left mouse button), `secondary` (right mouse button), `interact`
  (E), `drop` (Q), `inventory` (I), `menu` (Esc), `key1` to `key9` and
  `key0` (1 to 0). Give a key name, a list of them, or `false` for no
  key: `game.set_keys({jump = {"Space", "W"}, forward = "Up", drop =
  false}, p)`. Names: letters, digits, F1 to F12, Space, Enter, Tab,
  Escape, Backspace, Delete, Insert, Home, End, PageUp, PageDown, Up,
  Down, Left, Right, Comma, Period, Minus, Plus, Equals, Semicolon,
  Slash, Backslash, OpenBracket, CloseBracket, Backtick, Quote, Shift,
  Ctrl, Alt (these three only held), MouseLeft, MouseRight, MouseMiddle.
  `own_menu = true`: the menu key no longer pauses or quits; it is the
  `"menu"` action, for your own pause screen (close the game with
  `game.quit(p)`). `controls = {reload = "R", dash = {"Q", "MouseMiddle"}}`
  makes controls of the game's own (names of lowercase letters, digits
  and `_`, up to 64): pressing and letting go reach the `"control"`
  event, and `game.held(p, "reload")` is true while one is held. Each
  call replaces that player's earlier keys; `game.set_keys(nil, p)`
  gives back the defaults. Set it in `"join"`.
- `game.keys(player)`: the keys now, a table control -> list of names
  (the game's own under `controls`).
- `game.set_pad(settings, player?)`: controllers (gamepads). They work in
  every game without a line of script: the left stick walks, the right
  one looks, and each control has a button: `jump` (A), `run` (LS, a
  click of the left stick), `dive` (RS, unless the game uses it),
  `primary` (RT), `secondary` (LT), `interact`
  (X), `drop` (B), `inventory` (Y), `menu` (Start), `scroll_up` and
  `scroll_down` (LB, RB), `key1` to `key4` (Up, Right, Down, Left on the
  D-pad); `key5` to `key0`, `forward`, `back`, `left` and `right` have
  none. A control switched off in `game.set_keys` has no button either.
  In menus and conversations: `menu_up`, `menu_down`, `menu_left`,
  `menu_right` (D-pad and left stick), `menu_select` (A), `menu_other`
  (X: a right click, for slots), `menu_back` (B: the button called
  `close`, or back a page), and `menu_quit` (Y, on the engine's own pause
  screen). Change any: a button, a list or `false`:
  `game.set_pad({jump = "B", drop = false, key5 = {"RS", "Back"}}, p)`.
  Buttons go by their Xbox names whatever the controller: A, B, X, Y, LB,
  RB, LT, RT, LS, RS, Back, Start, Up, Down, Left, Right, and the sticks
  used as buttons LeftStickUp, LeftStickDown, LeftStickLeft,
  LeftStickRight, RightStickUp... ("cross", "square", "l1", "options" are
  understood too). **Controls of the game's own need a button from you**:
  `controls = {reload = "RS", dash = "B"}` beside the keys they have in
  `game.set_keys`; `play_pad` and `game_check` tell which have none. Settings:
  `walk` and `look` (`"left"`, `"right"` or `"off"`: which stick),
  `look_speed` and `look_speed_y` (degrees a second, 200 and 130),
  `look_curve` (2; 1 is even, more is finer near the middle),
  `invert_y` (false), `dead_zone` (0.15), `press_at` (how far a trigger
  goes to count, 0.4), `run_toggle` (true: one press runs until the stick
  is let go) and `on` (false: no controllers in this game). Each call
  replaces that player's earlier settings; `game.set_pad(nil, p)` gives
  back the defaults. Set it in `"join"`.
- `game.pad(player)`: all of it now, a table control -> list of buttons
  (the game's own under `controls`) with the settings.
- `game.device(player)`: what they play with: `"keys"`, `"xbox"`,
  `"playstation"` or `"switch"` (event `"device"` when it changes).
- `game.prompt(player, control)`: what to call it when telling this player:
  `"E"` or `"left mouse button"` with a keyboard, `"X"` or `"Square"` with
  a controller. Use it in every hint instead of writing the key:
  `game.ui_set(p, "hint", game.prompt(p, "interact") .. ": open")`.
- `game.set_camera(settings, player?)`: where the player's camera is.
  `view = "third"` puts it behind the character so the player sees
  their own figure (`distance` metres behind, default 4, pulled in
  before walls; `height` above the eyes, 0.4; `side` to the right, 0,
  for over the shoulder; when a wall behind pulls the camera nearer to
  the eyes than `hide_within` metres, about 0.65, the figure is not
  drawn, so the view is never from inside its head; 0: always drawn);
  `view = "first"` (default) at the eyes.
  `fov` (degrees across the screen, 10 to 170; nil: the player's own)
  and `tilt` (degrees round the view direction: leaning, a hit, a
  drunk sway). `pitch` (-90 to 90, negative looks down) and `yaw`
  (degrees, 0 = +x, 90 = +z) fix which way the camera looks: the mouse
  no longer turns it (a strategy or town view). `at = {x, y, z}` keeps
  the camera at that place instead of with the character; `look_at =
  {x, y, z}` points it at a place. A view from above that moves with the
  player: `{view = "third", distance = 20, pitch = -60, yaw = 90}`
  (walking keys move along the ground, relative to the camera; with
  `game.set_motion{mode = "fly"}` the character can be the invisible
  camera rig). `walls = "ignore"` keeps a third-person camera where it
  is when a roof, a lamp or a tree crown stands between it and the
  player (for views from above; the default `"pull"` brings it in front
  of the wall, as a shooter's camera wants). `ease` (seconds, 0 to 10): the window moves the camera
  from where it was to the new settings (place, look, `fov`, `tilt`)
  over that time, smoothly; without it a change takes one tick, so it
  never jumps. A camera the script moves itself: call it every tick with
  the new `at` (and `look_at`), without `ease` or with `ease = 0`; the
  window draws the camera between the places it heard, as it draws other
  entities, so it glides at the frame rate. The window draws the character and camera between
  ticks, so walking is as smooth as the frame rate, and a third-person
  camera a wall pulled in lets out again over about half a second. Each
  call replaces the last; `game.set_camera(nil, p)` gives back the usual
  camera.
  `body = true` (or a table) shows the player's own body in first person,
  see "First person: hands, held buttons and blocks".
- `game.camera(player)`: those settings now, and `shake` (`{strength,
  seconds, rate}`, `seconds` still to go) while the view shakes.
- `game.shake(player, strength, seconds, options)`: shake a player's view
  (`nil`: everyone's), for a hard hit, a landing, a blast. The window
  draws it at its own frame rate and it dies down over `seconds` (0 to
  60). `strength` 1 is a hard hit: the view moves up to about 10 cm and
  tilts up to 1.5 degrees; 0.3 is a light one, up to 20. Shakes add up; of
  two in the same tick the harder one counts; strength 0 ends them. It
  goes on top of `game.set_camera`, does not change where the player aims
  and does not push the camera through walls. `{rate = 14}`: shakes a
  second (4 for a slow sway or an earthquake).
- `game.set_pointer(settings, player?)`: what the mouse pointer does.
  `free = true`: it stays free (shown) instead of turning the view, as
  in a strategy game. `events = true`: the game hears it, in the
  `"pointer"` event (below). `world_clicks = true`: clicks on the world
  reach the game as actions (`"action"`, aimed through the pointer, its
  `eye` the camera) even while a screen with buttons is open; clicks on
  the screen's panels, buttons and slots stay on the screen (an
  element's `catch_clicks` changes that). The walking keys and the
  game's own controls (`game.held`, the `"control"` event) keep working
  with a free pointer, also while a screen of a `world_clicks` game is
  open; a conversation, the inventory, or a screen with buttons in a
  game without `world_clicks` holds them. `nil` gives back the default.
- `game.pointer(player)`: what the pointer last did (as the event's
  table), or `nil`.
- `"pointer"` event (player, at), only with `events = true`: `at.phase`
  is `"move"`, `"press"`, `"drag"` (moved with a button held) or
  `"release"`; `at.button` `"left"`, `"right"` or `"middle"`; `at.x`,
  `at.y` where on the screen (0 to 1 from the left and from the top);
  `at.start` where a drag started (`{x, y}`, for box select); `at.from`
  and `at.dir` the ray through the pointer; `at.point`, `at.normal`,
  `at.distance`, `at.material` what it points at in the world (none
  over the sky); `at.buttons` the buttons held (`at.buttons.left`);
  `at.shift`, `at.ctrl`, `at.alt`; `at.held` the game's own controls
  held (`at.held.rotate`); `at.over` the id of the screen element under
  it and `at.on_screen` true when that element catches clicks. Moves and
  drags come at most once a tick.
- `game.quit(player?)`: close the game window of a player (in the
  editor: stop the test).
- `game.host(opts?)`: let friends into the running game: from now on it
  listens on a UDP port and others can join; nobody in it is disturbed.
  Returns `{address, port, key}` to show or hand on, or `nil` and the
  reason. `opts`: `port` (default 7800, or any free one when that is
  taken), `key` (default: a new random one; keep it, short keys can be
  guessed; `""`: no key, anyone on the network may join), `listed`
  (default true: other copies of the same game on the local network find
  it with `game.nearby()`; false: only those given the address) and `name`
  (what their list calls it; default the host player's name). Called again
  it returns the same invite (the name and `listed` change). `game.hosting()`: the
  invite while the game is open to others, else `nil`.
  `game.stop_hosting()` closes it: friends who came in that way leave
  (true; false when it was not open, or is a `cubiq serve` server, which
  always is). The address is the one on the local network: friends
  elsewhere need the public address, and the router must forward the port.
- `game.nearby()`: hosted games of this same game on the local network
  (the same Wi-Fi or cable), not this one: a list of `{name, host,
  players, locked, version, same_version, address}`; `locked`: it needs a
  key; `same_version` false: another engine version, which cannot be
  joined. Hand `address` to `game.join`. The first call starts looking, so
  the list fills within about a second: call it again now and then (every
  second or two) while a menu shows it. Games announce themselves about
  once a second on UDP port 7799 while hosted; one that stops is gone
  after about 4 seconds. On error (no network) an empty list and the
  reason. In test games it lists what `play_start` `nearby` gives.
- `game.join(player, address, key, opts?)`: send a player from this game to
  another one, such as a friend's. They stay here until the other world
  has arrived, so a wrong address or key only shows them a message, and
  scripts hear `"join_failed"`. `opts`: `name` (1 to 32 characters), the
  name to join with, instead of the one the player chose last.
  `address` is `"192.168.1.20:7800"` (without a port: 7800) and may hold
  the key too, after a space. `game.leave(player?)`: back to their own
  game (nothing happens when they are in it); they also go back when the
  host leaves. Their own game starts again from what it saved.
- `game.play_together(player?, opts?)`: open the ready-made screen for both:
  a key field (empty: anyone may join) and a button that hosts and shows
  address and key with a Copy button; the games found on this network,
  each with a Join button (it asks for the key first when the game needs
  one); and fields to type or paste a friend's; in a friend's game, the way back.
  Game screens have no text fields, so use it for typing an address. Esc
  closes it. `opts`: `host = false` or `join = false` leaves out that
  part; `words = {title = "Zusammen spielen", join = "Los"}` changes its
  texts (`title`, `host`, `hosting`, `network`, `copy`, `stop`,
  `join_title`, `name`, `nearby`, `nobody`, `players`, `locked`,
  `password`, `other_version`, `address`, `key`, `join`, `joining`,
  `joined`, `leave`, `close`).
- `game.pause(on, opts?)`: stop the world behind the game's own menu:
  while paused there is no simulation, physics, walking, kit behaviour,
  `'tick'` handler, timer (`game.after`, `game.every`) or clock
  (`game.time`, time of day), and players stand still; their clicks
  (`"ui_click"`), `"action"`s, chat and controls still reach the scripts,
  so the menu's close button, or Esc again (`"menu"`), can call
  `game.pause(false)`. Screens and values set while paused, or in the
  same handler that pauses (`game.ui(p, "menu")` then `game.pause(true)`),
  reach the player at once. Returns true,
  or false (and does nothing) when more than one player is in the game,
  so one player's menu does not stop the others; `{all = true}` pauses
  for everyone anyway. `game.paused()`: true while paused.

A town game seen from above, with a free pointer, a building preview
under it and box select:
```lua
game.on("join", function(p)
  game.set_camera({view = "third", distance = 25, pitch = -65, yaw = 90}, p)
  game.set_pointer({free = true, events = true, world_clicks = true}, p)
  game.set_lighting({ambient = 0.5}, p)   -- readable at night, for them
end)
game.on("pointer", function(p, at)
  if at.point then game.ring(at.point, 1.5, {player = p, seconds = 0.2}) end
  if at.phase == "release" and at.start and at.button == "left" then
    -- box select between at.start and {x = at.x, y = at.y} (screen 0..1)
  end
end)
```

Give `player = nil` for everyone; set these in a `"join"` handler. Hold
to mine, for a world of whole blocks (the `blocks` generator):
```lua
game.set_digging(false)
game.set_fall_limit(0)
game.set_movement{jump = 1.28}
game.on("join", function(p) game.hold(p, "pick") game.block_cursor(p, 1, 5) end)
local mining = {}
game.on("tick", function(dt)
    for _, p in game.players() do
        local dir, eye = game.aim(p)
        local hit = dir and game.held(p, "primary") and game.hit_scan(eye, dir, 5, p)
        local key, lo
        if hit and not hit.id then
            local function block(a) return math.floor(hit.point[a] - hit.normal[a] * 0.03) end
            lo = {x = block("x"), y = block("y"), z = block("z")}
            key = lo.x .. "," .. lo.y .. "," .. lo.z
        end
        local m = mining[p]
        if not m or m.key ~= key then m = {key = key, t = 0} mining[p] = m end
        if key then
            m.t += dt
            if m.t >= 0.6 then
                game.box(lo, {x = lo.x + 1, y = lo.y + 1, z = lo.z + 1}, nil)
                m.t = 0
            end
        end
        game.block_progress(p, m.t / 0.6)
    end
end)
```

A blaster for everyone, written by hand:

```lua
game.set_digging(false)
game.on("action", function(player, which, aim, eye)
    if which == "primary" then
        game.shoot{from = eye, dir = aim, speed = 40, owner = player,
                   damage = 10, effect = "sparks"}
    end
end)
game.on("projectile_hit", function(hit)
    if hit.target and game.entity(hit.target).kind == "target" then
        game.broadcast("Bullseye!")
    end
end)
```

### Voxels
- `game.voxel(pos)`: the material name at a point, or `nil` for air
  (`"water"` in water).
- `game.biome(x, z)`: the name of the biome at (x, z) (`"desert"`,
  `"forest"`...) in worlds made by the `layered` and `blocks`
  generators, or `nil` in worlds without biomes. Use it to pick which
  animals, enemies, music or weather a place gets.
- `game.places(x, z, {kind, style, within, limit, detail})`: the
  villages, dungeons and other sites that the world generator made,
  nearest first (`places_set` gives a world its rules; without any the
  list is empty). `kind` is one of the rules' kinds, or `"river"`,
  `"lake"`, `"road"`; `within` metres (2000 if left out), `limit` 5. Each
  has `id`, `kind`, `name`, `style`, `biome`, `pos`, `distance_m`, `radius_m`, `roads` (`{id, name,
  length_m, leaves}`, `leaves` being `"north"`...) and `water` (the
  middle of the river beside it). With `detail` also `pieces` (`{tag,
  prefab, pos, turn, door, yaw, size}`; `door` is the ground before its
  front, `yaw` the way out from there), and for dungeons `way_in` and `rooms` (`{role, floor, pos,
  size, links, steps}`, `role` `"first"`, `"last"`, `"room"` or
  `"stairs"`).
- `game.place(id)`: one of them by its `id`, with detail, or `nil`. Ids
  stay the same for ever: keep them with `game.set_data`.
- `game.roads(x, z, within)`: the roads that pass within so many metres
  (200 if left out): `{from, to, length_m, steepest, points, bridges}`.
  `points` lie about 4 m apart on the road, for carts and travellers.

People move in as players come near, and out again behind them:

```lua
local living = {}  -- place id -> ids of who lives there
game.every(1, function()
    local near = {}
    for _, p in game.players() do
        local at = game.entity(p).pos
        for _, v in game.places(at.x, at.z, {kind = "village", within = 150}) do
            near[v.id] = true
            if not living[v.id] then
                living[v.id] = {}
                for _, q in game.place(v.id).pieces do
                    if q.tag == "shop" then
                        table.insert(living[v.id], game.spawn({
                            kind = "npc", name = "trader of " .. v.name,
                            pos = q.door, yaw = q.yaw,
                        }))
                    end
                end
            end
        end
    end
    for id, who in living do
        if not near[id] then
            for _, e in who do game.remove(e) end
            living[id] = nil
        end
    end
end)
```
- `game.ground(x, z)`: the height of the ground at (x, z), or `nil`.
  Under water this is the bed, not the surface. Under a tree it is the
  ground the tree stands on, not its leaves (to spawn animals on the
  ground, not in the treetops). Places asked before are answered from
  memory until the world changes, and one tall building only makes the
  places under it dearer, so there is no need for a height map of your
  own.
- `game.grounds(min, max, step?)`: the ground over a whole area in one
  call: places from `min` to `max` (`{x, z}`; `y` is not used) every
  `step` metres (default 1, at most 65536 places). Returns `{x, z, step,
  w, h, heights}`: `heights` row by row, `heights[j * w + i + 1]` is the
  ground at `x + i * step, z + j * step`, `false` where there is none.
  For a building site, a map, a path's slope.
- `game.raycast(from, dir, max)`: `{point, normal, distance, material}`
  of the first voxel along a ray, or `nil`. This one stops at water too
  (`material` is `"water"`); `game.hit_scan`, `game.can_see` and
  projectiles pass through water.
- `game.dig(pos, radius)`: remove a ball of voxels.
- `game.fill(pos, radius, material)`: fill a ball with a material.
- `game.box(min, max, material)`: fill a box; `material = nil` empties it.
- `game.stamp(prefab, pos, turn?)`: put a copy of a prefab in the world,
  the middle of its bottom at `pos`, turned 0, 90, 180 or 270 degrees.
  One edit, however detailed the prefab is.
- `game.edits(list)`: up to 1000 changes in one call, applied together
  (one undo step, one message to players): each is a box
  `{min = {x, y, z}, max = {x, y, z}, material = "rock"}` or a ball
  `{pos = {x, y, z}, radius = 0.5, material = "rock"}`; leave `material`
  out to empty it. All are checked first: if one is wrong, the error
  names it (`change 5 of 40`) and nothing changes. Returns how many were
  made. Use it whenever a game changes more than a few blocks at once
  (a building placed, an explosion, a world loading its saved state):
  1000 blocks take a few milliseconds.

Scripts may make 64 voxel edit calls per tick (`game.edits` counts as
one). Voxel changes made by scripts are sent to every player like any
edit. When a dig (by a player or a script) leaves a piece of the world
with nothing holding it up, the piece breaks off and falls as a
`"debris"` entity, and the `"break"` event fires; a tall tree or pole cut
near its foot counts too, up to 32 m above the cut. A small piece falls
at once; a big one (a building cut at its foot) falls about half a second
later at most, so that the game does not stop while it is worked out, and
always the same number of ticks later. If something new holds it up by
then, it stays. Pieces bigger than
128 cubic metres stay where they are, and the game log says so ("may be
hanging in the air"); `game.set_fall_limit(cubic_metres)` changes the
limit (0 to 1024; 0: nothing falls).

When the world's `save_world` setting is on (the `world_settings` tool),
the game keeps every change to the world, by players and scripts, when
it closes and puts them back when it opens again: the game does not
have to keep them itself.

### Time of day and lighting
- `game.set_time_of_day(hour, day_minutes)`: set the hour, 0 to 24 (6
  sunrise, 12 noon, 18 sunset, 0 midnight with moonlight), for every
  player. With `day_minutes` the hour then moves on by itself: a whole
  day of 24 hours takes that many real minutes (a day-night cycle);
  `nil` or 0 stops the clock. Call it once, not every tick.
- `game.time_of_day()`: the hour now (0 to 24), or `nil` while the
  world has the classic fixed light and no script set an hour.
- `game.set_lighting(settings)`: change any of the world's lighting
  settings for everyone while the game runs, with the same names as
  the lighting_set tool: `sun_strength`, `sun_colour`, `sky_colour`,
  `horizon_colour`, `ambient`, `fog_m`, `fog_height`, `wind`, `exposure`,
  `glow`, `bloom`, `saturation`, `contrast`, `warmth`, `vignette`,
  `figure_light = "toon"` (smooth figures and the voxel world drawn in two flat tones with a
  line; `toon_shadow`, `outline_colour`, `outline_width`)...
  Settings left out stay as they are (a running day-night cycle goes
  on). `game.set_lighting(nil)` goes back to the world's own lighting.
  The world's lighting file is not changed.
- `game.set_look(name, opts?)`: switch to a named look (`look_save`, saved
  in `assets/looks/`) in one tick: its lighting settings over the world's
  own, so nothing of the last look is left. `opts`: `player` (that player
  only), `fade` (seconds to blend, default 0: a hard cut).
  `game.set_look(nil)` goes back to the world's own lighting.
  `game.look(player?)` is the look's name, or nil.
- One player only: give a player id last, `game.set_lighting(settings,
  player)`, `game.set_time_of_day(hour, day_minutes, player)` and
  `game.time_of_day(player)`. That player sees their own lighting over
  the game's (a bright view from above at night, a dark cave for one
  player); `game.set_lighting(nil, player)` gives them the game's again.

```lua
-- A day lasts 20 minutes; the game starts at dawn.
game.set_time_of_day(6, 20)
-- A storm: thick fog and a grey sky; later, clear again.
game.set_lighting{fog_m = 60, sky_colour = "#5a6070", sun_strength = 0.4}
game.after(60, function() game.set_lighting{fog_m = 600, sky_colour = "#6fa8e8", sun_strength = 1} end)
-- The town seen from above stays readable at night for this player.
game.on("join", function(p) game.set_lighting({ambient = 0.6, exposure = 1.3}, p) end)
-- Night falls: enemies come out.
game.every(5, function()
  local h = game.time_of_day()
  if h and (h > 20 or h < 5) then --[[ spawn night enemies ]] end
end)
```

### Water

Water (and any project material made with `liquid = true`) is voxels
that nothing collides with. Characters in it float and swim (Space swims
up; swimming forward looking down, or holding `dive`, C, goes under), debris sinks or floats by its density, and walking characters path
round water deeper than 0.7 m. `game.in_water(id)`, `game.set_density`
and the `"enter_water"` / `"leave_water"` events are described above.
Water does not flow. One sees into it (its material's `transparency`),
and `game.can_see` looks through it. A pool that hurts:

```lua
game.every(0.5, function()
    for _, p in game.players() do
        local e = game.entity(p)
        if game.in_water(p) and game.voxel({x = e.pos.x, y = e.pos.y + 0.1, z = e.pos.z}) == "lava" then
            game.damage(p, 10)
        end
    end
end)
```

Air for divers, 20 seconds of it:

```lua
local air = {}
game.every(0.5, function()
    for _, p in game.players() do
        local m = game.motion(p)
        local left = (air[p] or 20) + (m and m.under_water and -0.5 or 5)
        air[p] = math.clamp(left, 0, 20)
        if air[p] == 0 then game.damage(p, 5) end
    end
end)
```

## Errors

Checking (`script_check`, and `script_write` for the script it saves)
finds problems without running anything. Each has `script`, `line`,
`col`, `severity`, a stable `code`, a plain `message`, a `hint` and a
`snippet` (the line with a caret), and reads as one line:

```text
scripts/main.luau:2:8: error[unknown-function] game.hdu does not exist; did you mean game.hud?
```

| code | what |
|---|---|
| `syntax` | the script does not parse; a missing `end` points at the block that lacks it (by indentation) |
| `unknown-function`, `colon-call` | a `game.*` function that does not exist (with did-you-mean), or `game:f()` |
| `arg-count`, `arg-type`, `missing-field` | too few or too many arguments, a literal of the wrong type, `game.spawn` without `kind`/`pos` |
| `unknown-event` | `game.on` with an event that does not exist |
| `global-in-function` | a name assigned inside a function but never declared (did you mean `local`?) |
| `unknown-entity`, `unknown-trigger` | `game.find("x")` or a trigger name compared in an `enter`/`exit` handler that nothing in the world (or spawned by a script) has |
| `unknown-cutscene`, `unknown-effect`, `unknown-sound`, `unknown-rig`, `unknown-prefab`, `unknown-script` | a name the project does not have |
| `missing-script` | an entity names a script that does not exist |

Errors while the game runs go to the log with the script and line, the
message in plain words, what was being handled with its arguments, the
source line, a hint and the game-script lines that led there. The same
error several times in a tick is one line with a count:

```text
scripts/main.luau:3: attempt to index nil with 'name' (2 times this tick)
  while handling 'enter' for trigger 'goal' with (12 (trigger 'goal'), 1000000 (player 'ana'), "goal")
  line 3: game.hud(who, e.name)
  hint: something is nil where a table was expected (reading 'name'); ...
  traceback (game scripts, innermost first):
    scripts/main.luau:3 in function 'award'
    scripts/main.luau:6 in a function
```

## Game kit

Ready-made behaviours are built into the engine: use them before writing
your own. Put one on an entity with `script = "kit/pickup"` and tune it
with the entity's props, or use its functions from your script with
`local pickup = require("kit/pickup")`. Nothing needs copying into the
project. (A project file `scripts/kit/pickup.luau` replaces the built-in
one, if you ever need to change how a behaviour works.)

- `kit/core`: shared helpers: kit events, values on the HUD, players.
- `kit/health`: hit points for players and entities: damage, healing,
  death, and respawn at the last checkpoint.
- `kit/score`: points for players and teams, a leader, a winning score.
- `kit/pickup`: a coin, key or heart players collect by touching it:
  points, an item, health; sound and effect; can come back after a while.
- `kit/door`: blocks that open by a trigger, a key item, or coming close.
- `kit/checkpoint`: where a player comes back after dying or falling.
- `kit/killzone`: lava, spikes, or "everything below this height".
- `kit/platform`: a solid platform that travels between points and
  carries the players standing on it.
- `kit/spawner`: makes entities every few seconds up to a limit.
- `kit/enemy`: walks after players it can see, hurts them on touch, and
  is beaten with a weapon or by jumping on its head.
- `kit/weapon`: what players attack with on the attack button: a melee
  swing, a shot, or an explosive; props set damage, range, cooldown,
  projectile speed, effect and sound.
- `kit/npc`: a character that stands guard or patrols between points,
  chases and attacks (melee or ranged) players it sees, flees when badly
  hurt and goes back home.
- `kit/talker`: someone players talk to: pressing interact (E) near it
  starts a dialogue.
- `kit/quests`: quests with steps and rewards, kept in saved player data
  (see "Quests and inventory").
- `kit/race`: start line, gates and finish with a clock, laps, best times.
- `kit/round`: waiting, countdown, playing, ended, and again.

Each behaviour's props, functions and events are documented at the top of
its source (the `kit_list` and `kit_get` tools show them). Behaviours
report what happens as kit events, which any script can listen to:

```lua
local kit = require("kit/core")
local score = require("kit/score")

-- Coins are entities with script = "kit/pickup"; this adds a bonus.
kit.on("pickup", function(player, id, info)
    if info.name == "big_coin" then
        score.add(player, 10)
        kit.message(player, "Bonus!", 2)
    end
end)
kit.on("death", function(who, by)
    if kit.is_player(who) then game.broadcast(kit.name(who) .. " is out") end
end)
```

Values the kit shows (`score`, `health`, `time`, `message`...) go to the
player's game screen under those names when there is one
(`kit.screen("hud")`); without a screen they show as a line of text.

Entities of kind `"platform"` are solid boxes (their `size`): characters
stand on them and are carried along when a script moves them with
`game.move`. Everything else about an entity stays as it is: it does not
block anything unless its kind is `"platform"`.

Whole games built from these (coin hunt, race, arena survival, parkour,
an RPG village with quests)
are stamped into a project with the `template_apply` tool; each writes a
short script of its own that you can read and change.
