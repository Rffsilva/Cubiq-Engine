# The editor

`voxel edit <project>` opens a project (creating it if the folder is new)
in a window with the world in the middle and panels around it.

```sh
voxel edit ~/games/my-game                       # open or create
voxel edit ~/games/my-game --generator layered   # new project: hills, biomes, trees
voxel edit ~/games/my-game --mcp-port 7781       # also let an AI agent drive it
```

With `--mcp-port`, the editor serves the same MCP tools as `voxel mcp`
over HTTP at `http://127.0.0.1:<port>/mcp`, on the same open project. What
an agent changes shows up in the window at once, and `viewport_capture`
gives the agent a screenshot of the window. Every button in the editor runs
a command an agent can run too, so there is nothing only a person can do.

![The editor with the Library tab and a hut prefab being stamped](images/editor-library.png)

## Moving around

Right-drag to look, WASD to move, E or Space up, Q or Ctrl down, Shift for
speed. Keys 1 to 4 pick a speed (6, 20, 60, 250 m/s). F1 hides the panels.

## Build tab: tools

| Tool | Key | What it does |
|---|---|---|
| Brush | B | Click to carve, fill or paint a sphere. `[` and `]` change the radius. |
| Select | V | Click two corners to select a box; fill, carve, paint or replace it. Delete carves it. |
| Sculpt | G | Drag across the ground to raise, lower, flatten, smooth or erode it. One drag is one undo step. |
| Stamp | T | Click to place the prefab picked in the Library. R turns it 90 degrees. |

Cmd+Z undoes your own last change (an agent's changes have their own undo),
Shift+Cmd+Z or Cmd+Y redoes.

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
voxel edit ~/games/my-game --share 0.0.0.0:7790
#   prints: ... --key 0c00d2e1a267
# On another computer:
voxel edit ~/joined/my-game --join 192.168.1.20:7790 --key 0c00d2e1a267 --author sam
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
finer voxels than the world (the benchmark uses 3.125 cm). The Stamp
tool's preview already uses this: the prefab you are about to place is
drawn as a real object, with shading and shadows.

To check that objects are cheap enough on your Mac, run:

    cargo run --release -p voxel-app -- bench-objects

It renders a scene with 0, 64, 256, 1024 and 4096 spinning objects and
prints how much each count adds to the frame time. The target is
**GO** when 256 objects add at most 15% GPU time and 1 ms CPU time.
Results are saved to `bench-results/objects-<time>.json`; add
`--image objects.png` to also save a picture.
