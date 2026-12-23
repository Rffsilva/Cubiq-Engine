# Grain: surface textures as text

A material has a colour. A texture gives its surface detail finer than a
voxel: bricks, bark, hide, cloth, with relief that catches the light. You
write a texture as lines of text; the engine draws it once and repeats it
without a seam over every voxel of the material, in the world and on
moving things.

    texture old_brick "weathered red brick"
    size 1.92                  // metres one tile covers before it repeats
    base #9a4a36               // colour of the material it is made for
    bricks cell=0.24x0.08 gap=0.011 height=0.008 low=#a89a8a vary=0.28
    noise cell=0.05 octaves=5 height=0.0035 low=0.78 high=1.2

Each line after `size` lays one pattern over the ones before it. A pattern
is 0 to 1 at every place: 0 in gaps and hollows, 1 where it stands out.

## Header

- `texture name "about"`: the name, and what it shows.
- `size 1`: metres per tile, 0.05 to 16. Needed. Big for walls and ground
  (1 to 2), small for skin and cloth (0.25 to 0.5).
- `base #rrggbb`: only needed when a tint below is written as a colour.
- `shade 0.4`: how much hollows darken, 0 to 1.
- `level off`: normally the average colour is kept equal to the
  material's, so a texture never changes it from afar. `off` keeps your
  tints exactly.

## Patterns

- `noise`, `ridges` (sharp crests, for cracks and wrinkles): `octaves` 1
  to 8, more is finer. An uneven `cell=0.5x0.012` gives streaks.
- `cells`: pebbles, hide, cracked mud. `gap` 0 to 1 is how wide the
  joints are.
- `dots`: round bumps, or pits with a negative height. `fill` is their
  size in the cell.
- `bricks` and `planks`: `cell` is one brick with its joint, `gap` and
  `bevel` in metres, `shift` how far each row moves (0.5 half a brick).
- `scales`: rounded plates in rows, each over the next (roofs, reptiles).
- `waves`: straight ripples; bend them with `warp`.
- `strokes`: blades, hairs, leaves, scratches. `length`, `width` in
  metres, `angle` in degrees (0 to the right, 90 up, -90 down), `spread`
  how far they stray from it (180 every way), `cover` how often the
  surface is covered (0.1 a few scratches, 4 thick fur).
- `weave`: over and under threads.
- `picture file=assets/import/oak.jpg`: a photo or painting (no spaces in the path). Its colours
  become tints, its light places stand out by `height`. Use pictures that
  repeat, and only ones you may ship (CC0).
- `flat`: everywhere 1. With `in=high` or `in=low` it colours only the
  raised or the low places (moss, dust, wear).

## What every pattern takes

- `cell=0.1` or `cell=0.24x0.08`: metres across and up. Sizes are rounded
  so that a whole number fits the tile.
- `height=0.005`: metres the pattern stands out where it is 1; negative
  digs in. Real values look best: brick 0.008, bark 0.02, skin 0.001.
- `low=`, `high=`: tint where the pattern is 0 and 1. 1 is the
  material's colour, 0.5 half as bright, `1.1,1,0.9` per channel, or
  `#rrggbb` against `base`.
- `vary=0.2`: each brick, cell or stroke a bit lighter or darker.
- `rough=0.2`: rougher (or with a minus smoother) where it is 1.
- `amount=0.5`: how strongly the line counts.
- `contrast=4`: pushes the pattern to 0 or 1. Thin cracks: `ridges
  contrast=6 height=-0.01 high=0.6`.
- `in=low`, `in=high`: only in the hollows, or only on the raised parts,
  of what the lines above made.
- `warp=0.05 warp_cell=0.2`: bends the pattern by metres.
- `seed=7`: another roll of the dice.

## Making a good one

1. Big shapes first (bricks, slabs, cells), then grain, then stains.
2. Keep tints between 0.6 and 1.3; strong light and dark flickers.
3. Read the report: `relief_mm`, `feature_mm` (how wide one feature is),
   `dark` and `light`, and every note. Then look at the picture.
4. Give it to a material: `material_texture`. Curved things (bodies,
   rocks, hills) also want `round` 1; walls and furniture `round` 0.
