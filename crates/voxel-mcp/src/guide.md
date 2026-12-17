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
