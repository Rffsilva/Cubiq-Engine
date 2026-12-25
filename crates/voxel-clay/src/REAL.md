# Real things

    real sofa_02 at=0,0,0 height=0.8
    real antique_katana at=0,1,0 turn=0,0,90
    real treasure_chest long=0.9 color=#3a5a8c keep=0.4

`real NAME` puts a real thing in, with its own shape and picture: scans and
fine models that are free for everybody (CC0). It is a shape like `box`: it goes
into parts, copies, `pair` and `def`, and other shapes cut, blend, paint and
stand on it. A real thing looks better than anything written from shapes, so
look here first for every everyday object, weapon, tool, piece of furniture,
statue, vessel, shell, rock, vehicle, train, spacecraft or old machine. `{"example": "real old wooden
chair"}` gives the twelve that fit some words best, with their sizes.

About half are simple models of few flat faces in clean colours, made for games:
`lowpoly_...` (cars, trains, ships, buildings, food, furniture, nature),
`cube_...`, `blocky_person_...`, `cute_...`, `toy_...`. Take those for a low
poly, toy or cartoon look, or as the body of something you build on; for a
lifelike look take a scan. Three of each family come first in a search; words
like `lowpoly train carriage` show the others. Sizes of the simple ones are
rough, so give yours.

It stands on 0, its middle at `at`, its front forward (+x). Its size is the real
one; `height=`, `long=` (forward) or `wide=` (sideways) gives another and keeps
the proportions, two or three of them stretch it.

- `color=NAME` or a colour: the thing in that colour, with its own light and
  dark. `keep=0.4` lets that much of its own colours through (1 without a
  `color`).
- `color1=green color2=black`: new colours for its main ones only. The search
  by words tells them in this order (`colours #6b4a2c 70%, #2b2b2e 25%`: wood
  and metal), so a brown rifle gets a green stock and stays black elsewhere.
- `piece=2`: only one loose piece of it, the largest is 1. Some names hold two
  or more things side by side (`fire_hydrant`, `brass_goblets`): take the one
  you need. A wrong number says how many there are.
- Change it as you would any shape: `cut` a hole, `paint` a band or letters,
  `weather rust`, put a `part` on it, lay `line` and `inlay`, stand it on a
  plinth of your own. `style` changes its colours as those of the rest.
- Not quite the thing asked for? Take the nearest and change it: a chair in
  another colour with a cushion, a sword with a new guard, a ship with your own
  sails, a boat's hull under your own cabin. Write from shapes only what has no
  near one.
- Thin blades, hoses and legs stay whole in voxels by themselves: no hidden cores
  are needed. Cuts are clean, also in thin things.
- What it cannot do: bend at joints of its own. Living people and animals are
  `person` and `animal`; the animals here are for scenes that stand still.

ALL_THINGS
