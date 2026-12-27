# Engine internals: renderer, world format, benchmark

This page is about the ray tracer underneath the game engine: how it
works, the viewer and the benchmark. To install the engine and make games,
start with the [README](../README.md).

Cubiq: a GPU ray-traced voxel engine in Rust + wgpu, aimed at open worlds
at 16x Minecraft detail (6.25 cm voxels). The minimum spec is a base M1
MacBook Air (8 GB); an M4 MacBook is the high-settings target.

The work follows the approved prototype plan. **P0 to P7 are implemented:**
calibration, the brick world, stress scenes, the GPU ray tracer, clipmap
streaming and LOD, lighting and the temporal upscaler, the benchmark matrix
and world editing. What is not done yet is measuring it on a Mac: every
performance number below the "Verified without a Mac" line comes from a
software GPU and says nothing about Metal speed.

| Terrain | Forest | City | Lattice |
|---|---|---|---|
| ![terrain](images/terrain.png) | ![forest](images/forest.png) | ![city](images/city.png) | ![lattice](images/lattice.png) |

*Rendered headless on lavapipe (software Vulkan) in the cloud, M1 preset.*

## Run it

One-time setup on a Mac:

```sh
xcode-select --install
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
git clone https://github.com/Rffsilva/Cubiq-Engine.git
```

Then:

```sh
cd Cubiq-Engine
./scripts/bench.sh           # self test, then the benchmark with the m1 preset
./scripts/bench.sh all       # m1 and m4 presets
cargo run --release          # interactive viewer, fullscreen, terrain
cargo run --release -- --windowed --preset m4 --scene city
```

The benchmark runs every scene in turn: load from cold, 50 fixed poses, a
180 deg/s spin, walking at 6 m/s, riding at 20 m/s, flying at 60 m/s, 20
edits, and a 5 km teleport. That is about 4 to 5 minutes per preset. Add
`--soak-minutes 10` for the memory soak. Don't touch the keyboard or
trackpad while it runs. It prints per-segment numbers and PASS/FAIL lines,
and writes `bench-results/<date>-<machine>-<preset>-<commit>.json`.

### Viewer controls

| Key | Does |
|---|---|
| Click | Grab the mouse. Then left click carves, right click places |
| `[` `]` | Edit sphere radius |
| WASD, Space/E, Ctrl/Q, Shift | Move, up, down, x4 |
| 1 2 3 4 | 6, 20, 60, 250 m/s |
| Tab | Next scene (terrain, forest, city, lattice) |
| T / R | Teleport 5 km ahead / back to spawn |
| O / P | Turn the sun |
| F1 | HUD (frame and per-pass GPU times, streaming, pools, memory) |
| F2 | Debug view: shaded, normals, levels, step heat map, fallback, albedo, AO, shadow, distance |
| F3 to F7 | Beam prepass, shadows, temporal upscaler, AO, level cross-fade on/off |
| F9 | Bounced light (light cache) on/off |
| F8 | Lock or unlock dynamic resolution |
| Esc | Release the mouse, then quit |

## How it works

| Crate | Owns |
|---|---|
| `voxel-core` | Coordinates (integer chunk + float offset), byte formats, page allocator, materials, presets |
| `voxel-gen` | Terrain, forest, city and lattice fields; the chunk builder; sphere edits |
| `voxel-stream` | Clipmap levels, worker threads, priorities, upload budget, eviction, pool accounting |
| `voxel-trace-cpu` | CPU reference for every GPU kernel, used by tests and the self test |
| `voxel-render` | GPU pools, WGSL passes, temporal upscaler, dynamic resolution, GPU timers |
| `voxel-app` | Window, camera, HUD, editing, `bench`, `selftest`, `screenshot` |

- **World format.** A chunk is 256^3 voxels (16 m at level 0): a 64-bit mask
  of 64^3 sectors, a sector is a 512-bit mask of 8^3 bricks, a brick is a
  512-bit occupancy mask with one material reference. Empty and uniform
  children collapse at every level. Materials use a 2-bit or 4-bit palette,
  or 16 bits per voxel, chosen per brick (mostly 2-bit in practice).
- **Levels.** Seven clipmap levels, each twice as coarse, each a box of 6^3
  chunks on M1 (12^3 on M4) around the camera in a wrap-around table. Level 0
  covers +-48 m at 6.25 cm; level 6 covers +-3 km at 4 m. A coarse voxel is
  solid when at least a quarter of it is solid, so thin things fade instead of
  swelling.
- **Tracing.** One compute ray per pixel walks the hierarchy, skipping empty
  chunks, sectors and bricks whole. Rays change level when the pixel cone
  outgrows the voxel size or the ray leaves a level's box; a dithered band
  hides the seam. Missing data falls back to the next coarser level. An 8x8
  beam prepass finds where each tile's rays can start (about half the steps).
- **Frame.** Beam, primary hit, sun shadow ray, light cache update, shade
  (sun, bounced light times voxel AO, fog), temporal upscale to output resolution (reprojection,
  neighbourhood clamp, depth rejection), tonemap and HUD. Dynamic resolution
  holds the GPU budget; the M1 preset renders 800 lines and upscales.
- **Bounced light.** A world-space light cache (the hashed radiance cache
  idea of NVIDIA's SHaRC and AMD's GI-1.0): a hash table of cell faces,
  50 cm cells near the camera growing to 32 m far away on the clipmap
  grids. Each frame one pixel per 8x8 tile (4x4 on m4) traces a
  cosine-weighted ray; its hit is lit by the sun (a shadow ray), its glow
  and the cache itself, so light keeps bouncing over frames, and the
  sample lands in the pixel's cell. Glowing voxels are sampled directly:
  rays note them in a small emitter table and each update also aims one
  shadow ray at an emitter from it. Shading reads the cell instead of a
  constant ambient, with a jitter the temporal pass smooths out. About
  9 MB; `--gi 0` turns it off, F9 toggles it in the viewer, debug view
  9 shows it alone.
- **Surfaces** (`surface.wgsl`). A material can carry a texture and a
  roundness. Textures are Grain texts (crate `voxel-grain`), baked on the
  CPU into two texture arrays (tint with roughness, slope) the first time
  a material uses them; a voxel face needs one look-up of each, with the
  mip level from the pixel's cone. Rounded light takes the normal from
  the 5x5x5 voxels in front of the face, read as bit rows. `--textures 0`
  and `--round 0` cut them out of the shader; the profile variants
  `no-textures`, `no-round` and `flat` measure them. The m1 preset
  rounds only moving things (`--round 1`), because on an M1 the world's
  share costs more than the frame has left; m4 rounds the world too.
- **Streaming.** Worker threads generate chunks nearest the predicted camera
  first, finest level first on ties. The main thread uploads within a
  per-frame budget and writes a chunk's table entry last, so the GPU never
  sees half a chunk. When a pool fills, level 0 shrinks rather than holes
  appearing.
- **Editing.** Edits are spheres applied after the generator, so every level
  regenerates the edited chunks at its own resolution and the edit shows at
  all distances.

## M1 and M4 numbers are estimated from an M5

The only test machine is an M5 MacBook Air. The benchmark scales its
measurements to the targets (M1 Air with a 7-core GPU, and a base M4 with a
10-core GPU) by both the FP32 throughput ratio and the memory bandwidth
ratio, and its checks use the more pessimistic of the two. For M5 to M1 that
is the bandwidth ratio, about 0.45x. The benchmark runs at a fixed internal
resolution so GPU times scale cleanly. Results files label these numbers
`estimated`. The spec table is in `crates/voxel-app/src/estimate.rs`.

## Measuring on a real M1

GitHub's `macos-15` machines are Apple Silicon with a working GPU, behind a
virtual display adapter ("Apple Paravirtual device") that has no GPU timers.
`cubiq speed` measures by wall clock, so it works there and anywhere else:

```sh
cubiq speed                                # all scenes, m1 preset, about 5 minutes
cubiq speed --scenes city --variants       # also with one feature off at a time
cubiq speed --scenes terrain --effects campfire,smoke_plume:4   # also with effects before the camera
cubiq speed --out new.json                 # keep the numbers
cubiq speed-compare --before a.json,b.json --after c.json,d.json
```

It prints the frame time at three traced resolutions, frames a second with
frames queued as in play, the resolution that holds 60 fps, and the time per
pass (each pass submitted alone, less the cost of a submission). Times are
the fast end of the samples (10th percentile), because other work on a
shared machine can only make a frame slower.

`cubiq steady` answers the other question: does play hold 60 fps, without
hitches? It walks, looks round, rides, digs, meets people and plays effects
in every scene against an imagined 60 Hz screen, with automatic sharpness as
in play, and counts the pictures that came on time:

```sh
cubiq steady                               # all scenes and parts, about 4 minutes
cubiq steady --scenes terrain --parts ride,dig --late   # where each late picture lost its time
cubiq steady --no-dynres                   # at full sharpness, to see what automatic sharpness hides
cubiq steady --at-least 0.98               # fails when any part has fewer on time
```

Automatic sharpness (`Settings::dynamic_res`, on in play) traces fewer
pixels when the GPU needs more than `dynamic_target_ms` (15) for a frame. On
a Mac it follows the whole frame, from the moment Metal reports it done
(`frame_clock.rs`), because Apple's GPUs cannot time the drawing of figures,
effects and screens. Elsewhere it follows the sum of the timed passes.

Lifelike effects (smoke, fire, water with `look real`) have a cost limit per
frame, `Settings::effects_work`: 4 on m1, 12 on m4, about a millisecond on an
M1 for each 1. Beyond it they are drawn coarser, and
coarser still while a frame takes too long even at the lowest sharpness; only when a third of the
resolution is still too much are the farthest shapes left out. Drawn effects
keep their sharp edges. `--effects-work N` sets it for any command
(`cubiq speed --effects ... --effects-work 12` shows what it saves).

The workflow "Speed on an M1" (`.github/workflows/speed.yml`) runs it on
every pull request that touches the renderer, against the commit the branch
started from, in turns on the same machine, and puts the table in the run's
summary, then `cubiq steady` on the branch. "Run workflow" on the Actions tab
does the same for any branch, or only the `cubiq` commands given in `only`.
Differences under about 5% are noise. The machine is virtual and shared, and
has a fan: a fanless M1 Air also slows down when it gets hot.

## Verified without a Mac

- 58 unit and integration tests: formats, allocator, generators, streaming
  under load and when pools are full, and the CPU tracer against brute force
  and for holes between levels.
- Every WGSL module is parsed, validated and translated to Metal Shading
  Language by naga, the translator wgpu uses on macOS.
- `cubiq selftest` on lavapipe (software Vulkan): a streamed terrain is
  mirrored on the CPU and every GPU pixel matches the CPU reference tracer
  (100% of 36,000 pixels, with and without cross-fade), the beam prepass
  changes 0.03% of pixels while halving ray steps, and a carve through the
  pick readback moves the surface and still matches the CPU.
- Pool sizes per preset: at the spawn points, the busiest scene uses 70% of
  the brick pool, so the M1 world fits in about 400 MB of GPU memory.
- A headless benchmark smoke run of all four scenes on lavapipe.
- CI runs all of the above on Linux, and builds and runs the self test on a
  macOS runner.

None of this measures Metal performance. Only a run on a Mac can.
