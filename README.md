# Voxel engine

A GPU ray-traced voxel engine prototype in Rust + wgpu, aimed at open worlds
at 16x Minecraft detail (6.25 cm voxels). The minimum spec is a base M1
MacBook Air (8 GB); an M4 MacBook is the high-settings target.

The work follows the approved prototype plan, phases P0 to P6. **This is P0:
scaffold and calibration.** It measures how many traversal steps per
millisecond the GPU sustains, which every later frame-time budget depends on.

## Run it

One-time setup on a Mac:

```sh
xcode-select --install
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
git clone https://github.com/Rffsilva/Voxel-engine-.git
```

Then:

```sh
cd Voxel-engine-
./scripts/bench.sh           # self test, then the P0 benchmark with the m1 preset
./scripts/bench.sh all       # m1 and m4 presets
cargo run --release          # interactive viewer, fullscreen
cargo run --release -- --windowed --preset m4
```

The benchmark takes under a minute: about 10 s of calibration, a 3 s
warm-up, then 20 s of scripted camera motion (a 180 deg/s spin, then a 20 m/s ride).
Don't touch the keyboard or trackpad while it runs. It prints PASS/FAIL lines and
writes `bench-results/<date>-<machine>-<preset>-<commit>.json`.

Viewer controls: click for mouse look, WASD + Space/Ctrl to move, Shift x4,
1/2/3 = 6/20/60 m/s, F1 toggles the HUD, F2 cycles shaded / normals / step heat
map, Esc releases the mouse or quits.

## What P0 contains

| Crate | Owns |
|---|---|
| `voxel-core` | Coordinates (integer chunk + float offset), level math, 512/64-bit masks, settings presets (`m1`, `m4`, `reference`) |
| `voxel-gen` | `ChunkSource` trait (generators arrive in P1-P2) |
| `voxel-stream` | `GpuSink` trait (streaming arrives in P4) |
| `voxel-trace-cpu` | CPU reference for the GPU kernels |
| `voxel-render` | wgpu device, GPU timers, WGSL shaders, the calibration, test-image and present passes |
| `voxel-app` | Window, fly camera, HUD, `bench`, `selftest`, `screenshot` |

- **Calibration** (`calibrate.wgsl`): every pixel walks exactly N DDA steps through a
  1024^3 bit volume (128 MB), reading one mask word and testing one bit per step.
  It runs at 1280 x 800 for N = 64, 128, 256 and 384, and a line fit gives steps per ms
  with the fixed dispatch cost removed. It reports coherent rays (camera rays, like
  primary visibility) and incoherent rays (hashed origins and directions, like
  shadow or bounce rays).
- **Test image** (`scene.wgsl`): the same volume from the fly camera, traced to the
  first hit at the preset's internal resolution and scaled to the display (bilinear for now;
  the temporal upscaler is P5).
- **GPU timers**: per-pass timestamp queries, shown in the HUD and recorded by the benchmark.
- **HUD**: a built-in bitmap font drawn in the present pass. The plan named egui,
  but egui-wgpu 0.38 supports only wgpu 30 and the plan pins wgpu 31.

## M1 and M4 numbers are estimated from an M5

The only test machine is an M5 MacBook Air. The benchmark scales its
measurements to the targets (M1 Air with a 7-core GPU, and a base M4 with a 10-core GPU)
by both the FP32 throughput ratio and the memory bandwidth ratio. Its checks
use the more pessimistic of the two. For M5 to M1 that is the bandwidth ratio,
about 0.45x. Results files label these numbers `estimated`. The spec table is in
`crates/voxel-app/src/estimate.rs`.

## Verified without a Mac

- Unit tests for coordinates, masks, presets, estimates and statistics.
- Every WGSL module is parsed, validated and translated to Metal Shading Language
  by naga, the translator wgpu uses on macOS (`crates/voxel-render/tests/shaders.rs`).
- `voxel selftest` on lavapipe (software Vulkan): the GPU-built volume matches the CPU
  build word for word, and the calibration checksums match the CPU reference.
- `cargo check` and clippy for `aarch64-apple-darwin`.
- CI runs all of the above on Linux, and builds and runs the self test on a macOS runner.

None of this measures Metal performance. Only a run on a Mac can.
