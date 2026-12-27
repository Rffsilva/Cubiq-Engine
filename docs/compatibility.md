# Older games on newer engines

A game made with one version of Cubiq has to keep working on the next: it
opens, its scripts run, players' saves are still there. This page says how
that is checked and what to do when you want to change something games use.
It is for whoever changes the engine.

## The promise

**From version 1.0, every 1.x version keeps working games working**:
projects open, scripts run and players' saves are still there, without
changing anything in the game.

It covers project and save files, the `game.*` functions, events and kit
that scripts use, and the built-in things games name (materials, sounds,
effects, library items, movements, looks, textures, generators).

It does not cover:

- the MCP tools agents build games with: agents read their list fresh each
  time. A tool still only changes for a reason, written in
  `compat/allowed.toml`;
- exactly how a game looks, sounds and moves, which may get better;
- players of different versions in one game, and opening a game with an
  engine older than the one that last changed it.

Before 1.0 there is no promise yet, but the same checks run, and a break
needs a written reason. Use the time to clean up what 1.x would have to
keep. A game that players already have carries its own copy of the engine:
an update reaches it only when its maker packages it again.

## What is checked, and when

| Check | What it catches | Runs |
|---|---|---|
| The contract: `compat/contract.json` | something games use is gone or stricter | with the tests, on every pull request |
| Kept games: `compat/games/` | old projects or saves that no longer open, or lost something | with the tests, on every pull request |
| Old games: `scripts/old-games.sh` | games that open but no longer play the same | every night, and before a release is published |

**The contract** lists every field of the project and save files (what it
takes, whether it is needed, what it is when left out), every `game.*`
function and its arguments, script events, the kit, all built-in names
(materials with their saved numbers, sounds, effects, library items,
movements, textures, looks, world generators) and every MCP tool with its
arguments. A change that takes something away fails with a line for each:

```
script function game.sound: its argument 'pos' could be left out and is now needed
file worlds/*/entities.toml: entity[].yaw is gone
material 'rock': its number was 3 and is 4, so saved worlds show something else
```

Adding is always fine. The list is the last release's: what was added since
can still change until it ships. See it with `cubiq contract`, and check
with
`cubiq contract --against compat/contract.json --allowed compat/allowed.toml`.

**Kept games** are real projects and saves, written by the real old
programs. `scripts/keep-game.sh` makes one. They are never edited.

**Old games**: every release makes its starter games, bots play them with
the new engine, and then play the studio's games. A game that fails is
played with its old engine too, so a fault of the game's own does not count.

## Changing something games use

1. **Keep the old way working.** Read the old field or name and turn it
   into the new one (`#[serde(alias = "...")]`, a function that calls the
   new one). Give a new field or argument a default that behaves as before.
2. **A file has to look different on disk?** Raise its format number and
   add a migration in `voxel-project` (`load_versioned`): the original is
   kept beside it as `<file>.v<N>.bak`. For a save (`saves/worlds`), read
   every older format: a save that cannot be read is moved aside and the
   player starts over. First keep a game with the last release:
   `scripts/keep-game.sh path/to/the/last/cubiq [project]`.
3. **It has to break?** Add the line to `compat/allowed.toml` with the
   reason and what games should do instead, and say so in the release's
   notes.

## What is not checked

- Fields inside the tables scripts pass (`game.spawn{...}`, `opts`): the
  contract knows the function and that it takes a table, not every field.
  Only games that use a field catch a change to it.
- How things look and sound, and small differences in physics.
- What MCP tools answer.
- An old engine with a newer game, and players of different versions in one
  game: both need the same version.
