# Performance

The authoring ops and the game server are timed by two benchmarks that are
ignored in a normal test run. Run them in release:

```
cargo test --release -p voxel-api --test perf -- --ignored --nocapture
cargo test --release -p voxel-script --test perf -- --ignored --nocapture --test-threads 1
```

`PERF_ONLY=texture` (or `spline`, `scatter`, `graph`, `describe`, `nav`,
`template`) runs one part of the first. `VOXEL_THREADS=1` keeps bakes on
one thread.

## Before and after

Release build, 4-core Linux box. "Before" is commit 4f8e7b0.

| op | before | after |
|---|---:|---:|
| spline preview, 146 m road | 15 025 ms | 152 ms |
| spline build, 146 m road | 11 187 ms | 357 ms |
| spline preview + build, mountains | 45 239 ms | 880 ms |
| texture 32x32x16 m, patches | 18 387 ms | 509 ms |
| texture 32x32x16 m, slope (skin 0.5 m) | 24 326 ms | 515 ms |
| scatter 64x64 m (437 bushes) | 11 388 ms | 105 ms |
| graph run 64x64 m (raise, paint, scatter) | 71 522 ms | 933 ms |
| world_describe detail 2, edited world | 2 921 ms | 598 ms |
| world_describe detail 2, bare mountains | 504 ms | 52 ms |
| nav 72 m, gentle: first search / again | 441 / 32 ms | 103 / 13 ms |
| nav 72 m, mountains: first search / again | 2 110 / 462 ms | 508 / 194 ms |
| template_apply (each of the four) | 8 to 13 ms | 6 to 8 ms |
| server start, 64 bots + 100 entities | 1 237 ms | 136 ms |
| server tick, 64 bots + 100 entities, average | 7.74 ms | 0.67 ms |
| server tick, worst of 18 s | 16.04 ms | 1.57 ms |
| path search for a bot (14 m) | 14.7 ms | 2.2 ms |
| 300k Luau loop turns in a game script | 22.7 ms | 2.8 ms |
| script time budget overhead over plain Luau | +414 % | +8 % |

## What changed

- World queries (`Sampler`): the brick read last is kept at hand, bricks
  are found with a cheap integer hash, and whole 64-voxel sectors of air
  are skipped after one question to the generator.
- Terrain: height maps are worked out a row at a time (the noise hashes
  once per lattice cell), one height map serves a whole column of chunks,
  and height bounds of bricks are remembered.
- Bakes (spline, texture, raise, ground grids): tiles are worked out on
  several threads and stored in order. Blocks are copied a brick row at a
  time instead of a voxel at a time.
- Server: collision tests a brick of solid bits at a time and skips
  platforms and bodies that are nowhere near.
- Scripts: the time budget looks at the clock once in 256 interrupts.

## Same results

None of this changes what an op writes. The tests named `same_results_*`
in `crates/voxel-api/tests/perf.rs` and `crates/voxel-script/tests/perf.rs`
run in every normal test run. They hash everything each op stores (and
where every entity ends up after 240 server ticks) and compare with hashes
taken from the code before the speed-up. The number of cores changes how
long a bake takes and nothing else: results are handed back in tile order,
and a tile never reads another tile's output. No clock or random number
goes into any result.

To take the hashes from another commit, copy the two test files into a
checkout of it and run them with `PERF_PRINT=1`.
