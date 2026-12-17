# Voxel engine: guide for agents

You are driving a voxel game engine. A **project** is a folder holding one
game. A project has **worlds** (levels, maps). A world is a **generator**
(flat ground, procedural terrain, nothing) plus a journal of **edits**.

## Scale and coordinates

- Metres, right-handed, **y is up**. Ground is usually near y = 0.
- One voxel is **0.0625 m** (6.25 cm, 16 voxels per metre). A person is
  about 1.8 m tall: 29 voxels. A door is about 1 m by 2.1 m.
- Shapes smaller than half a voxel are refused; a feature thinner than one
  voxel will not show.
- Worlds are effectively unlimited; coordinates are accepted to +-100 km.

## Workflow

1. `project_create` (or `project_open`), then `world_create` with the
   `flat` generator for hand-built levels or `terrain` for open landscapes.
2. Look before you build: `ground_height`, `raycast`, `region_stats`.
3. Build with `edit`: a batch of up to 1000 ops (`fill`, `carve`, `paint`,
   `replace`) with shapes (`box`, `sphere`, `cylinder`, `capsule`). A batch
   is applied whole or not at all and undone as one step, so group the
   parts of one feature (a house, a bridge) into one batch with a `label`.
4. Check the result with queries; `undo` and `redo` step through your own
   edits. Before a risky change, `history_checkpoint`; `history_revert_to`
   goes back to it.

## Good practice

- Later ops win where they overlap: fill a box, then carve the rooms, then
  carve doors and windows.
- `paint` only recolours existing solid voxels: good for paths, roads, moss.
- Prefer several medium shapes over thousands of tiny ones.
- Every change is saved immediately; there is no save step.
- Calls you send at the same time may run in any order. Wait for a call's
  result before sending one that depends on it.
- Errors carry a `code`, the `field` at fault and a `hint`: read them and
  correct the call rather than retrying it unchanged.
