# Clay: Cubiq's 3D model language

Clay is how you make and understand 3D models without a 3D program. You
write a model as named parts built from a few plain shapes, in an art
style. The engine builds it, draws it, counts its parts, says what is
wrong, and copies existing models into the same language.

`//` starts a comment. One statement per line; `;` puts two on a line, a
`\` at the end carries on to the next line.

## Places and sizes

Places are `forward,up,right` in metres: `0.2,1.5,0` is 0.2 in front of
the middle, 1.5 up. A model faces forward and stands on height 0. Sizes
are full sizes in the same order: `size=0.3,0.5,0.4` is 0.3 deep, 0.5
tall, 0.4 wide. Any number may be a sum: `at=0,h*0.5,w/2` (no spaces;
`+ - * / % ^ ( )`, `sin cos tan` and back `asin acos atan atan(rise,run)` in
degrees, `sqrt abs min max mix floor round odd`, `rnd(i)` (by chance from 0 to 1, always the
same for the same number), and `pick(i,0.1,0.3,0.2)`
takes one of a list by number, from 0). `let h = 1.8` names a number.

## A small example

    model mushroom "a red toadstool"
    style painted
    color cap #b3261e to=#d8503a along=up
    color stem #e8dcc0
    lathe 0.09,0 0.07,0.15 0.06,0.4 smooth color=stem
    part cap at=0,0.36,0
      ball at=0,0.02,0 size=0.6,0.36,0.6 color=cap
      cut box at=0,-0.2,0 size=1,0.4,1 color=stem
      paint ball at=0.2*cos(i*72),0.13,0.2*sin(i*72) size=0.09 copies=5 color=stem

## Shapes

| shape | for example |
|---|---|
| `ball` | `size=` (one number or three) or `r=` |
| `box` | `size=` `round=` edges; `top=0.5` a smaller top, `top=1,0` a ridge |
| `cyl` | `r=0.2 height=1`, `r=0.2,0` a cone, or two places: `cyl 0,0,0 0,1,0 r=0.1`; `round=` |
| `tube` | a smooth line through places: `tube 0,0,0 0.1,0.3,0 0,0.6,0 r=0.08,0.05,0.01`; `r` runs from start to end; `0.1x0.03` is wide and thin: the first is half the width and runs along `wide=` (`wide=up`, else right), the second half the thickness; `straight` `closed` `flat` (square ends); `round=0.05` bends the corners of a `straight` one like a pipe; `open=0.004` see below; `strands=3` or `plait` make it a rope, see below |
| `lathe` | an outline `radius,height` turned round the up axis: cups, vases, bells; `smooth`; trace the inside too for a hollow one; `oval=0.6` makes it narrower to the sides |
| `plate` | a flat outline (points, `ellipse=` or `rect=`, see `loft`) with `thick=`: `plane=side` points are forward,up; `front` right,up; `top` forward,right; `smooth` `bevel=` `curve=` (bulge) |
| `ring` | `r=` `thick=0.05` (or `0.05,0.1`: across, tall); `arc=180` leaves a part of it, half to each side of the front (`turn=0,0,90` brings its middle to the right); two sizes make an oval: `r=0.3,0.2` is forward,right |
| `hull` | the tightest solid around 4 or more places: blades, roofs, rocks, anything with flat sides; `round=` |
| `stone` | a broken rock that fills its `size=`; every `seed=` and every copy is another one: `stone size=1,0.8,1.2 seed=3 base`; `blocky=0.6` (1 nearly a box, 0 broken any way), `chips=7` corners knocked off, `steps=2` lower blocks that hang on it, `round=` |
| `loft` | a form through a row of outlines, see below: propeller blades, boat hulls, gun stocks, caps |
| `fin` | a thin skin with rays between two edges, see below: fins, sails, bats' wings, fans, awnings |
| `line` `seam` | a thin line on the skin through places, see below |
| `text` | letters: `text "FIRST AID" height=0.1`, see below |

A shape is centred on `at=`. `box` and `cyl` with the word `base` stand on
it instead. `aim=1,1,0` or `aim=front+up` turns a shape's up side that way;
`turn=bend,lean,twist` turns in degrees (forward, right, to the right). It
leans first, then bends, then twists, each about the forward, up and right
of the part, not of the turned shape. `aim` goes the shortest way: after
`aim=right` or `aim=left` the front still looks forward; after
`aim=front` the top looks forward and the front looks down (`back`: up).
With both, `turn` comes first, then `aim`.
`color=` picks the colour (else the colour used before in that part).

How shapes meet in a part:

- `blend=0.05`: runs smoothly into what is there, over 5 cm. This is what
  makes flesh, clay and cloth instead of stuck-together balls.
- `cut ball ...` takes away, `keep box ...` leaves only what is inside.
- `cut box ... depth=0.02` makes a recess: however deep the shape goes, the
  floor lies 2 cm under the skin and follows it, flat on a flat side, bent on
  a round one; `color=` paints the floor and walls. Panels, windows, niches,
  screens, drawers. (Let the shape meet one side only: it goes in from every
  side it covers.)
- `paint ball ... color=red` colours without changing the form: eyes'
  irises, bellies, spots, stripes of clothing. `blend=` softens its edge.
  `only=NAME` keeps it to one colour or to one part (with what melts into
  it): `paint box ... color=white only=fur` leaves the nose as it is. It goes
  with `line` and `inlay` too.
  On a `plate` with `curve=`, a `paint plate` (or `cut plate`) with the same
  `plane=` and `curve=` lies along the bend.
- `raise tube ...` and `dent tube ...` work the skin that is there, like a
  finger in clay: veins, wrinkles, scars, folds, the line between two
  muscles. `r=` is how wide the stroke is, `by=` how high or deep. The
  stroke slides onto the nearest skin by itself, so rough places will do.
  A `ball` raises a lump or dents a hollow. This is what tells a face from
  a mask: press in the fold beside the nose, the lines of a frown.
- `line`, `seam` and `inlay` lie on the skin: see below.
- `hollow=0.02` leaves a wall that thick.
- `open=0.004` on a `tube` or `cyl` makes it a pipe: open at both ends, with
  a wall that thick; `inside=NAME` colours the bore. Exhausts, barrels, hoses.
- `sides=6` on a ball, cyl or tube gives it that many flat sides, with a
  corner at every place of the tube: clean low-poly forms. A flat side, not
  a corner, looks forward: the corners lie at `30+i*60` degrees for
  `sides=6`, in general at `(i+0.5)*360/sides`. So a bolt on each corner is
  `at=r*cos(30+i*60),0,r*sin(30+i*60) copies=6`, and `turn=0,0,30` brings a
  corner to the front.

Ropes, cables and plaits are tubes of strands:

    tube 0,1,0 0.3,0.6,0 0.6,1,0 r=0.02 strands=3 color=hemp
    tube braid r=0.03x0.015 plait color=leather
    tube wire r=0.01 strands=7 lay=0.08 color=steel

- `strands=3` (2 to 12) turn round each other inside `r`; from 5 on there is
  one in the middle too. `lay=` is how many metres they take for one turn
  (3.5 times the thickness when left out), below 0 they turn the other way.
- `plait` lays three over and under each other, as hair and straps are; give
  `r` as wide x thin. `lay=` is there how long the pattern is.
- They go along any places, a `path` or a `closed` ring. Each strand is a
  shape of its own, so for a rope finer than a dot of the picture take a plain
  tube.

`loft` runs through outlines you give one by one. First comes a place of
three numbers, then the points of the outline there, two numbers each,
around that place; then the next place with its points, and so on:

    loft 0,0,0 -0.05,0 0,0.02 0.05,0 0,-0.02 0,0.3,0 0,0.7,0 \
      size=0.6,1.3,0 twist=70,25,10 smooth color=wood

- A place without points has the outline before it. So one outline with
  `size=` and `twist=` (degrees), one number for each place, makes a blade.
  `size` 0 at an end makes a point there.
- `plane=` says how the outlines lie, as for `plate`: `top` forward,right,
  `front` right,up, `side` forward,up. Left out, it is square to the way
  from the first place to the last. The example goes up, so its points are
  forward,right.
- `smooth` rounds the outlines. From place to place it bends softly;
  `straight` goes without a bend, `taut` like pulled sheet metal: a curve that
  never swings out beyond the outlines (car bodies, hulls). Point 1 runs to point 1, so give the
  outlines the same number of points, from the same corner on.
- An outline may be a word in place of points: `ellipse=0.3,0.2` (full
  sizes, in the order of `plane`), `rect=0.3,0.2,0.03` (the last rounds the
  corners). `loft 0,0,0 rect=0.3,0.3 0,1,0 ellipse=0.1,0.1` goes from
  square to round.
- `round=0.05` rounds the corners, or one number for each point you write:
  `round=0.3,0.02,0.1`. The flat stretches between them stay flat.
- `mirror`: write half of each outline, from one point on the middle to
  another; the rest is its twin. The middle is where right is 0, with
  `plane=side` where up is 0.
- `follow` turns each outline to stand square to the way through the
  places, for horns, spouts and trunks. Keep it narrower than the bend.
- An open boat is a loft with a smaller `cut loft` in it.

### Fins, sails and wings: thin skins

    fin 0.1,0,0 0,0.01,0 -0.1,0,0 to 0.08,0.05,0 0,0.07,0 -0.13,0.02,0 \
      rays=12 ray=0.003,0.001 spines=0.12 wave=0.002 color=skin ray_color=bone
    fin 0,0,0 to 0,0.3,0.1 0,0.2,0.3 0,-0.1,0.3 rays=tips notch=0.25 sag=-0.02,0,0
    fin 0,2,-1 0,2,1 to 0,0,-1.1 0,0,1.1 belly=0.4,0,0 color=canvas

- Before `to`: the places it is held at (one, as a fish's tail or a bat's
  wrist, or a line of them, as a yard or a back). After it: the free edge,
  beginning on the same side. Both run softly through their places
  (`straight`: with corners).
- `rays=9` spreads that many evenly, `rays=tips` runs one to each place of
  the edge. `ray=` how thick (root, tip), `ray_color=`; without `rays=` it
  is a plain sheet. `thick=0.004,0.002` is the skin at the root and the edge.
- `notch=0.2` draws the edge in between two rays, `spines=0.1` lets the rays
  stand out beyond the skin, `torn=0.5` tears the edge: shares of a ray.
- `belly=0.4,0,0` is how far and which way the middle of it all bellies,
  `sag=` the same between each two rays, `arch=` the middle of each ray;
  `bow=0.05` bends rays sideways in the skin (below 0: the other way), and
  `wave=0.003` ripples the edge, in metres.
- The kit's `wing_bat` and `wing_real` are made of it.
- With more than one `to` it is a sheet through all these lines, soft both
  ways: draped cloth, a sail, a flag. Give each line the same number of
  places, and put the folds into the places. Of the words above it takes only
  `thick=` and `straight`:

      fin 0,1,-0.5 0,1,0 0,1,0.5 to 0.3,1,-0.5 0.3,1,0 0.3,1,0.5 to \
        0.36,0.4,-0.5 0.3,0.4,0 0.36,0.4,0.5 thick=0.008 color=canvas

### Lines, seams and inlays: thin things on the skin

    line 0.3,0.6,0.5 0,0.65,0.5 -0.4,0.6,0.5 width=0.012 color=chrome by=0.004
    seam 0.1,0.3,0.5 0.1,0.7,0.5 width=0.008
    inlay plate 0,0.8 0.4,0.8 0.3,1.1 0,1.1 plane=side at=0,0,0.5 color=glass by=0.004
    inlay ball at=0.9,0.5,0.3 size=0.2,0.14,0.2 color=lamp by=0.01

- `line` goes softly through its places (`straight`: with corners;
  `closed`: back to the start) and slides onto the nearest skin of its
  part, so places a little off it will do (up to a seventh of the model). `width=` is its
  full width; it does not break into dashes at any size. (On a thin sheet
  put the places on the side they should be seen from.) With `color=` it is painted, `by=0.004` raises it, `by=-0.004`
  presses it in. Trim, panel gaps, stitches, pinstripes, mouths, cracks.
- `width=0.004,0.012,0.004` changes along the line. `taper=0.05` runs both
  ends out to a point over 5 cm, `taper=0,0.05` only the last one: cracks,
  scratches, veins, lightning, brush strokes. `forks=5` grows that many side
  branches, `fork=0.4,40` says how long (a share of the line) and how far
  they turn off in degrees, `seed=` picks others.
- Where lines of one depth cross they are pressed in once, not twice.
- `seam` is a pressed line that needs no colour: nearly half as deep as it
  is wide, and dark inside.
- `inlay SHAPE ...` sets a pane, a lamp, a badge or a sticker into the skin
  so that it follows the curve: the shape says only where its edge is. `by=`
  is how far it stands out, or lies deeper when below 0. A `plate` finds
  the skin by itself on the side it is nearest to. Glass laid on a solid
  body is dark and shines, as a car's window does.
- `inlay use NAME ...` lays a whole drawing onto a bent skin: a `def` or kit
  piece of flat shapes (`plate`, `tube`, `ball`, `text`...), an emblem, a
  vine, a word. Draw it as seen from the front (right,up), and put `at=` on
  the skin where its middle belongs. It looks forward; `turn=0,0,90` lays it
  on the right side, `0,0,180` on the back, `turn=-90,0,0` on top.
  `by=0.003` raises it, below 0 presses it in; `plain` leaves the colour as
  it was; `deep=` is how far in and out it looks for the skin (else 0.4 of
  its size): more on a strong bend, less on something thin,
  or it shows on the far side too (a picture on a laptop's lid).

      def star
        plate 0,0.05 0.012,0.016 0.048,0.016 0.019,-0.006 0.03,-0.04 0,-0.02 \
          -0.03,-0.04 -0.019,-0.006 -0.048,0.016 -0.012,0.016 plane=front thick=0.01 color=gold
      end
      ball size=0.6 at=0,0.3,0 color=red
      inlay use star at=0.3,0.3,0 by=0.004
- Engraving: `carve=0.003 fill=#1a120a` on a `line`, an `inlay` or an `inlay
  use` cuts it that many metres into the skin, straight or bent, and lays one
  dark colour in the groove, whatever colours the drawing has. (`carve=0.003`
  is `by=-0.003`; without `fill=` the groove keeps its colour.) Drawings that
  are ready: `vine`, `scroll`, `key_band`, `glyph`, `text` and your own `def`.

      cyl r=0.12 height=0.3 color=gold
      inlay use vine height=0.24 wide=0.14 at=0.12,0,0 carve=0.002 fill=#1a120a
      inlay text "ANNO 1650" height=0.02 at=0.12,0.12,0 carve=0.001 fill=#1a120a
      line 0.12,0.13,0 0,0.13,0.12 -0.12,0.13,0 0,0.13,-0.12 closed width=0.003 carve=0.001 fill=#1a120a
- Write them after the shapes they lie on. All three take `pair`, `copies`
  and `along`.

### Ways: things in a row along a curve

    path rail helix r=0.8 height=2.8 turns=1.5 at=0,1,0
    tube rail r=0.02 color=steel
    box size=0.25,0.04,0.7 along=rail copies=16 level color=oak
    cyl r=0.03,0 height=0.1 base copies=20 along=0.5,1,0 0,1.3,0 -0.8,0.9,0

- `along=` stands the `copies` evenly on a curve, from its start to its
  end, turned with it: their front looks along the curve and their up as
  near to up as it can (`up=right` chooses another way). `level` keeps
  them upright, for steps and posts. `at`, `turn`, `grow` and the like then
  count from the place on the curve. Spikes, belly plates, links, rivets.
- `path NAME` and places names a curve; the name stands for those places in
  `along`, `tube`, `line`, `seam` and `loft`. Also `straight`, `closed`.
- `path NAME spiral r=0.02,0.3 turns=4` lies flat, from the middle out: a rope,
  a snail, a hot plate.
- `path NAME helix r=0.3 height=2 turns=4` winds up from `at=`: stairs,
  springs, cables. `r=0.3,0.1` narrows, `from=90` starts on the right (0 is
  the front), `left` winds the other way.

`text "GATE {i+1}"` writes A to Z, 0 to 9, spaces and
`. , : ; ! ? ' - _ + = / \ ( ) < > * # % & $`; small letters come out as
capitals, and what is between braces is worked out. `height=0.1` of a letter, `thick=` how
deep (sink half of it into the wall), `bold=0.18` (width of a stroke, as a
share of the height), `space=0.15` between letters, `width=0.5` makes all
of it that wide, `bevel=`. `at=` is the middle of it. `face=` is the side it
is read from: front (if you say nothing) back right left up down. It never
comes out as mirror writing, on `pair` neither. `paint text "7" ...
thick=0.1` paints it on what is there, `cut text` carves it. In voxels a
letter needs 4 of them to be read (about `height=0.065`), 7 to look its best
(`height=0.12`).

`pixels` draws a picture of squares, each row from the top, a letter for each
colour and `.` for nothing: pixel art, signs, faces, patterns.

    pixels ".rr.rr. rrrrrrr .rrrrr. ..rrr.. ...r..." r=red size=0.03 at=0,0.5,0

`size=` is one square, `thick=` how deep they are (else one square), `plane=`
front (right,up), side (forward,up) or top; `at=` its middle. Rows are set apart
by spaces and may go on in further quotes. `paint pixels ... thick=0.02` paints
it on what is there, `cut pixels` cuts it out. Slices one behind the other make
a whole figure. For a thing in cubes take the voxel's size for `size=`.

Many at once: `copies=5 step=0,0.1,0` (also `spin=0,10,0` more turn each,
`grow=0.9` smaller each), `ring=8` around the part's middle (`axis=front`),
`pair` a mirrored one on the other side. `i` is 0, 1, 2... in each copy
(0 when there is one): `r=0.05-0.01*i`. `n` is the same counted from 1, on
parts and pieces with copies; so `pick(i,...)` starts with the first.

Strewn about, for leaves, petals, grass, stones, rivets, crowds (up to 5000
copies of a shape, a kit piece or a part):

    plate ... copies=800 over=4,0,4 round land vary=0.3 wild=20
    use leaf_twig copies=2000 over=twigs

`over=` is the room they fill around `at` (forward,up,right); `round` keeps
them in a ball or disc of that size, `shell` puts them on its outside,
growing outward. `land` lets each fall straight down onto what is there
already: write grass before the trees, or it lies on their leaves too.
`land=ground` falls only on the part `ground` (and goes through all else),
`land=floor` to height 0. `vary=0.3` makes them up to 30% larger or smaller, `wild=20` tilts
them up to 20 degrees (`bend,lean,twist` for each; they always face any
way round), `seed=` strews them anew (on `use` and `part` of a piece that
has a `seed` of its own, it goes to the piece). Thousands of one shape cost little,
as it is worked out once.

Packed into a shape without touching (seeds, corn, roe, beads, stones in a
jar): a `room` of shapes that are not seen, then things `over=` its name.

    part fruit
      room pulp apart=0.0085
        ball size=0.08
        cut box size=0.004,0.1,0.1
      end
      ball size=0.0075,0.0095,0.0075 over=pulp aim=px,py,pz vary=0.1 color=pick(i,red,dark)

`apart=` is how far their middles are from each other at least, `edge=` how
far from the walls (left out, half of it; 0 lets them sit in a cut face),
`seed=` packs anew. As many are made as fit, or `copies=` of them. `px py pz`
is the place of each: `aim=px,py,pz` turns its top away from the middle.

`branches height=5 crown=6,3,6 r=0.27 color=bark` grows a tree: trunk, roots,
boughs and twigs that fill an egg of size `crown` under the top. `twigs=130`
how many, `gnarl=0` straight to `1` an old olive, `droop=0.5` hanging (below
0 reaching up), `lean=0.5,0,0` moves the crown, `sides=5` low-poly, `seed=`.
After it `over=twigs` puts things on its thin ends, growing outward. It is
also good for antlers, coral, roots and lightning.

## Parts: names, joints, counts

    part chest on spine at=0,0.3,0
    part wing on chest at=-0.1,0.2,0.1 pair copies=3 step=0,-0.15,0
    part tip on wing at=0,0.5,0.4

A part's place is its joint: everything in it, and every part on it, turns
there. Lines after `part` belong to it, in its own frame (its `at`, `turn`
and `aim` are already done). `pair` makes `_r` and `_l`; `copies=3` makes
`wing1 wing2 wing3`; a part put `on wing` goes on every one of them. So
three pairs is six wings: wing1_r wing1_l ... wing3_l. `n` is a part's
number, `side` is 1 right, -1 left. A line that makes copies refuses a
`let` of your own named `n`, `i` or `side`: call it something else.

Good to know: without `on` a part stands on the model itself, whatever is
indented under it (indenting is only for the eye, and the report notes a part
that looks as if it lacks its `on`; the body made by `body`
is the exception: say `on chest`). Shapes before any `part` go in a part
called `main`. `scale=0.8` makes a part and all on it smaller, `detail=2`
works it out twice as fine (small faces, jewels). `care=2` gives a part
and all on it more of the fine detail when pictures are baked (heads, hands). A name with an index
before the side reads `arm2_r`; the parts of an extra arm `arm3` are
`elbow3` and `hand3`. On a left part (`_l`) "right" points outward too, so
one `pair` line serves both sides; `pair` once more on such a part makes
four of them (the report notes it). Positive `turn` bends forward, leans to
the right and twists to the right.

Parts may touch or sink into each other: each stays whole under the other,
so nothing is missing when they move apart. `melt=0.05` lets a part flow into
its parent without a seam (shoulders, necks). `to NAME` goes back to add more
to a part; `bare NAME` removes its shapes but keeps the joint; `drop NAME`
removes it.

`meant wing=6 arm=3 leg=2` says what must be there; the engine counts. Parts
of one name that hang on each other (`tail tail2 tail3`, the links of a
chain) are one tail in three pieces: `meant tail=1` and `meant tail=3` are
both right.

`meant kind=office_chair` says it should measure like a real one. The report
then says where it is taller, thinner or bulkier than four of five real ones,
at which height, too. Ask first what real ones measure: the tool
`model_typical`, or `clay typical office chair` (about 390 kinds, each from at
least 150 real models). Leave it out for things that are meant to be odd.

`pose arm swing=30 spread=20` shows it posed, in Kata's words (`bend lean
twist swing spread`), without changing the model at rest. A `person` also
stands in whole poses and reaches for places: see "How somebody stands".

## Real people, and smooth or voxels

    output smooth
    person woman athletic age=30 height=1.68

`person` starts a model with a real human body, face and hands, in words
(on its own line; `{"example": "person"}` lists the
words, `ranger` is a whole text). Its joints are parts to put clothes,
armour and horns on. Use it for every realistic human; build other bodies,
creatures and stylised figures from shapes and the kit.

    animal tiger height=0.95 pose=walk
    animal horse leg=0.6 head=1.4 eye=3 collar=#8e2420

`animal` does the same for animals: a real body of a cat, dog, horse, cow,
deer, bear, bird, reptile or fish with its coat, proportions you change by
numbers, and poses (stand walk run sit lie upright ...). Its joints are parts.
Use it for every animal, a toy or a statue too; `{"example": "animal"}`
lists kinds, poses and settings.

    real sofa_02 height=0.8
    real wooden_axe_02 at=0.1,1,0.3 color=#7a2f22 keep=0.5

`real` puts a real thing in, shape and picture: one of about 2,100 free scans
and models of furniture, tools, weapons, vessels, statues, clothes, machines,
cars, trains, ships, spacecraft, buildings, food, rocks, shells, bones and plants. It is a shape like `box`, so cut
it, paint it, recolour it, build on it. For any still object look there before
you write one: `{"example": "real"}` has the guide and every name,
`{"example": "real old wooden chair"}` the best fits for some words.

`output` says how the model is shown; without it the game's look decides
(tool `project_look`; voxels unless it was changed). `voxels`: cubes like the
world's. `smooth`: one skin with fine pictures on it that bends at
the joints, for people and other things that move and are seen up close.
`voxels blocky` (the usual) draws a `person` in plain boxes with a simple face, flat
colours and clean clothes that armour fits over, `voxels lifelike` as a real
body cut into small cubes; without either word the game decides.
The rest of the text is the same for all. In a smooth model parts that
`melt` bend softly where they meet, others turn stiffly; `cling` on a part
makes it bend with a `person`'s body under it, as cloth does. Arms that hang
against the body are worked out held away from it, so they do not stick.

Voxels are tidied, as someone who builds with blocks would do it: paint, holes
and copies closer together than voxels can show lose every second one (or
more); small paint and holes get whole voxels, the same on both sides;
strings, blades and rails stay whole and one voxel thick; what is finer than
half a voxel goes, but a badge, a lamp or a sill that stands proud shows;
close shades of a colour run together and lone specks go; a person's eyes and
brows get voxels of their own. A letter less than 7 voxels high is drawn five
squares high where there is room for it, else each word is a bar.
`output voxels clean=0.5` does less of it to colours, `clean=0` leaves
every voxel as it falls (1 is the default). `output voxels colours=12` (2 to
128) allows only so many colours in all. So put into a voxel model what
is a voxel wide or more, and let small things stand two voxels apart.

A smooth model's picture is as fine as the thing needs: people and
creatures get 2048 dots across it, things up to 2.5 m 1024 and larger ones
2048. Sides that look down or stand against others get fewer dots. `output smooth size=1024 faces=12000` chooses for itself (size
256, 512, 1024, 2048 or 4096; faces 500 to 100000 in the finest copy). Each
step down needs a quarter of the memory: a picture of 2048 costs about
60 MB while drawn, so a room of 60 props wants 1024 or less.

### Skin, eyes, hair and clothes of a person

    skin #c99474 lips=#a8505a brows=0.6 freckles=0.5 blush=0.3 liner=0.5
    eyes #4f6b3c
    hair ponytail #5a2f1a length=0.3 fringe=0.4
    wear shoes #3b2819 legs=0.8 stuff=leather
    wear trousers #4a4438 legs=0.95
    wear top #35503a arms=0.9 neck=high loose=0.012
    wear skirt #35503a length=knee flare=0.15 folds=12
    wear belt #5a3b26 low=0.05 loose=0.03 stuff=leather

They are cut and grown on the real body, bend with it, and need a `person`
line. Colours are `#rrggbb` or the name of a `color` above.

- `skin`: a colour, then `lips= shadow= brow_color=` (colours; `shadow` is
  on the upper lids) and from 0 to 1 `brows` (how strong), `lashes`, `liner`
  (a dark line round the eyes), `blush`, `stubble`, `freckles`. Nothing of it
  must be said: lips, brows and lashes suit the face as it is. How soft the
  face itself is, chin, jaw, nose and brow, is a word of `person`: `soft=0`
  to 1; a woman has 1 and a man 0 when nothing is said.
- `hair`: none crop swept bob long ponytail bun topknot curly afro braids
  dreads, made of locks that part and fall as real ones;
  `length` in metres of what hangs, or of an afro how far it stands out;
  `parting` left middle right; `fringe` 0 none to 1 down to the brows; `wave`
  0 straight to 1 big waves.
  `beard=` moustache goatee full, with `beard_length` (metres at the chin)
  and `beard_color`: `hair afro #1c1410 beard=goatee`.
- `wear` one line for each piece, in the order they are put on, each over
  the last: top jacket coat dress skirt trousers jumpsuit overalls belt socks
  shoes boots trainers heels flats sandals sleeves gloves hood plate helmet vest
  backpack cape. All take `stuff`
  (cloth silk leather metal), `trim` (a second colour), `loose` (metres off the
  skin), `creases` (0 to 1: folds at elbow, knee, waist and
  ankle, deeper where the pose bends them; 0 is flat). `low`: metres a top goes below the hip joints
  (0.1 the hips, 0.45 the knees), or how high a belt is. A top listed before
  the trousers is tucked in.
  `arms` and `legs` say how far down it reaches, 1 = wrist or ankle; `neck`
  of a top is round vee crossed high collar lapels hood.
- `cut` of legs and sleeves: tight (follows the body), straight, wide, or a
  number: how wide it ends beside its start. Trousers, jackets, coats and
  jumpsuits are straight when nothing is said, a top is tight.
- Printed cloth: `stripes=#colour`, `chevron=#colour` or `check=#colour`,
  with `every` (metres from line to line, 0.06), `amount` (how much of the
  cloth the lines take, 0.5) and, for stripes, `run=up` (they go round when
  nothing is said). The name of a `color` with stripes, spots or patches
  does the same.
- Camouflage: `camo=woodland`, `jungle`, `desert`, `urban` or `snow`, or up to
  four colours of your own over the piece's colour, `camo=#4a5a33,#3a2c1e`.
  `pixels=0.012` makes it digital: squares that large, in metres.
  `spots=#colour` and `flowers=#colour` are prints too. `every` is how large
  the pattern is. Collars, pockets and helmets with `face=combat` take it.
- `pockets` of trousers: 2 in front, 4 with two behind, 6 with two on the
  thighs.
- What has sleeves also takes `front` (plain buttons zip open), `gap`
  (metres an open front stands open), `pockets` (1 or 2 on the chest, 4 with
  the hips), `cuffs` (their height; a shirt has them) and `buttons` (colour
  of buttons or zip). A jacket (to the hips) and a coat (to the knees) have
  lapels and are open unless you say otherwise.

      wear top #f0ece0 neck=collar front=buttons pockets=2
      wear coat #6a4a30 front=open gap=0.15
      wear jumpsuit #e8701a front=zip
- `dress` (a top with a skirt in one) and `skirt` lie on the body down to the
  hips and hang from there, clear of the legs in every pose. `length` is short
  knee calf ankle, or metres from the waist down; `flare` how many metres
  further the hem stands out than the hips (0 to 0.6, 0.1 when nothing is
  said); `folds` how many go round it (0 to 40); `ragged` how far the hem is
  torn (0 to 1). A dress has no sleeves unless you say `arms`, and any `neck`.
- `heels`, `flats` and `sandals` (a sole and straps) leave the foot free.
  `high` is how high the heel is, in metres up to 0.12, for heels (0.07 when
  nothing is said), sandals and boots. The person stands on it: the foot is
  bent and everything above is higher.
- A tight suit gets drawn seams with `seams=#colour` and panels down its
  sides with `panels=#colour`: a top, trousers or a jumpsuit. Seams are too
  fine for voxels, panels are not.
- `wear hood #colour` is over the head, open round the face and down to the
  shoulders; hair under it is hidden. (`neck=hood` is a hood that lies on the
  back.)

      wear dress #7a2438 neck=vee arms=0.5 length=calf flare=0.2 folds=12
      wear heels #201418 high=0.08
      wear jumpsuit #1d1f24 cut=tight neck=high front=plain loose=0.004 stuff=leather seams=#9aa2ad panels=#3a3f4a
      wear hood #2f3a40
- `sleeves` hang under the arms: `length` (metres past the wrist), `top` (how
  thick) and `hem` (how far under the arm), both at the elbow and the wrist,
  `joints` (starts of the names of rig parts that swing them). A skirt that
  is given such a shape itself is a stiff bell: `up` (metres of the waist over
  the hips), `length`, `top` and `hem` (half its depth, half its width),
  `arc=from,to` (degrees it goes round, 0 = front), `pleats`, `pleat_depth`,
  `joints`.
- Armour is cut from the body as clothes are, but stiff, and lies over all
  that is worn before it: `wear plate PLACES #colour`, with any of chest
  shoulders forearms thighs shins, and `loose` (metres off the skin),
  `edge` (thickness at the rim), `trim`, `rough`, `metal`. `wear helmet
  #colour face=nasal`: `face` is open, nasal (a bar over the nose), cheeks or
  closed (a slit for the eyes). `wear gloves #colour` take `cuffs` (metres up
  the arm). List them after the clothes.
- A soldier's things fit any body: `wear vest #colour pouches=3` (0 to 4 in
  front), `wear belt ... pouches=4`, `wear backpack #colour size=1 roll=#colour`
  (a rolled mat on top), `wear helmet ... face=combat` (a cloth cover, a rim
  and a chin strap; no hair comes through). Boots, shoes and trainers have
  soles, seams, tongue and laces.
- `wear cape #colour length=1.1 folds=8 flare=0.1`: from the neck over the
  shoulders, `length` metres down, with a clasp.
- `part hat on head`, below it `use beret color=#5e2230` or `use cap back=1`: hats
  that fit any person's head, with short hair or `hair none`; `hair=0.03` leaves
  room for thicker hair.

      wear trousers #6b6d45 camo=woodland pockets=6
      wear vest #55573a pouches=3
      wear helmet #6b6d45 camo=woodland face=combat

      wear plate chest shoulders #a8b0ba trim=#c09040
      wear helmet #a8b0ba face=nasal
- No `wear` line: everyday clothes. `wear none`: a plain suit. Hips, and a
  woman's chest, are never bare.
- A whole suit of armour, helmet included, is one line after the person, fits
  every body and bends in every pose:

      person man strong height=1.85
      use knight_armour steel=#8f979f trim=#b08d3e plume=#8e1f24
      use space_armour plates=#dfe3e8 dark=#23262c light=#39c8ff visor=#12161d bulk=1.2
      use samurai_armour color=#23252b lace=#a3241f mask=1 horns=1
      use roman_armour cloth=#9c2a22 crest=#b3241c

  (one of them). `helmet=0` leaves the head free: then write `hair` after it.
  `pack=0` takes off the space suit's back, `tassets=0` the knight's thigh
  plates. The suit brings its own cloth, gloves and shoes: a `wear` line after it
  replaces that piece. Its parts are `main_helm`, `main_cuirass` and so on; add
  your own on the same joints (`part badge on chest ...`), a cape (`wear cape`),
  a weapon in the hand. For a robot soldier, a dark knight or a guard change
  colours first. `limb_plate` makes one plate round a limb.
- The body's own numbers size such things: `upper fore thigh shin` + `_long`,
  and in three places down each of them (at 0.2, 0.5 and 0.85 of it) how far
  it reaches from its joint: `shin2_front shin2_back shin2_out shin2_in`; also
  `chest_wide`, `waist_up waist_front waist_back waist_wide`, `hip_front
  hip_back hip_wide`, `foot_front foot_back foot_out foot_in foot_down`.
- Other armour and hats are shapes like any other, in a part on
  the joint they move with (`part pad on arm`), 2 to 6 cm outside the cloth.
  `cling` after such a part lays it on the cloth, whatever is worn: badges,
  buckles, pads. `paint` and `inlay` on a joint that has cloth over it colour
  the cloth (`to chest`, then `paint text "7" ...`); on a head they colour the
  skin, never a hat.

      part badge on chest cling at=0.16,0.08,-0.09
        cyl r=0.03 height=0.01 turn=90,0,0 color=gold

With `output smooth` the game draws skin, cloth and strands of hair; the
voxel version wears the same in cubes. `raise` and `dent` lines on the body
shape the skin, not the cloth over it.

### Hands, held things, sitting, faces and busts

    hand_r point thumb=0
    part staff in hand_r
      cyl r=0.016 height=1.7 color=wood
    hold mug in hand_l at=0,-0.05,0.055
    pose sit seat=0.45

- `hand_l`, `hand_r` or `hands` and a shape: rest fist grip point open flat
  thumb (up). `thumb= index= middle= ring= little=` close one finger, 0
  straight to 1. Hands nobody speaks of are at `rest`.
- `part NAME in hand_r` puts a part where the hand closes, and the fingers
  close round it as far as it is thick there (to 12 cm); it goes with the
  arm in every pose. Build it round its own 0,0,0, standing up: up is the
  thumb's side. `at` and `turn` move it in the hand. `hold NAME in hand_r`
  does so with a part made above it. One thing for each hand; for the second
  hand on the same thing see `grab` below.
- `pose sit seat=0.45`: thighs on a seat that high (metres), feet on the
  floor, hands on the thighs unless the arms have a pose. Put the seat's
  shape under the person at 0,0,0.
- After `person`, `smile`, `frown`, `laugh` or `shout` set the face, or
  `smile=-1..1` and `mouth_open=0..1`. Left out, a calm face.
- `person woman bust`: head, neck and shoulders with a flat closed end that
  stands on 0,0,0, dressed by the same lines. `bust=1.1` puts the end that
  high. In a `figure` it stands on a plinth: `figure b at=0,1.1,0`; `style
  stone` makes a statue of it.

### How somebody stands

    pose ready
    reach hand_r at=0.36,1.12,0.06 up=0.5,1,0 elbow=down+right
    grab sword with hand_l at=0,-0.16,0
    pose head twist=12

- `pose WORD`: relaxed (weight on one leg), walk (in the middle of a step),
  heroic (legs wide, chest out), ready (to fight), strike (a long step, one
  hand raised to hit), lunge (a long step, low), crouch, kneel (on one knee),
  cheer (both arms up), folded (arms folded), on_hip (a
  hand on the hip; both without `side`), ride (astride, reins in the hands). `side=left` or `right` is the leg
  that bears the weight or is in front, or the hand. Feet stay on the floor.
  A rider: `animal horse height=1.5 pose=walk`, `use tack height=1.5
  blanket=#8e2a2a` (saddle, stirrups, bridle, reins), then `figure man
  at=-0.3,0.6,0` with a `person` 1.8 tall and `pose ride`.
  Words may be combined: `pose relaxed`, then `pose on_hip side=left`.
  Somebody who only stands looks like a doll: heroes, statues and fighters
  want `heroic`, `strike` or `ready`, with the head turned a little.
- They only turn joints. A line of your own for a joint (`pose head
  twist=12`) wins over the word, wherever it stands; one for the hips or a
  leg turns off what the word does to both legs.
- `reach hand_r at=forward,up,right`: the palm comes to that place in the
  model. `up=` is where the thumb's side points, and with it a held blade
  (`up=front+up`, or three numbers).
- `aim hand_r at=...`: what the hand holds points at that place, with its
  top (a sword) or, `with=front`, with its front (a gun). `from=0.3,1.15,0.08`
  says where the hand itself is: a rifle held low across the body is `aim hand_r
  at=1,0.7,-1.4 with=front from=0.22,1.1,0.1`, then `grab rifle with hand_l at=0.3,0.07,0`.
- `grab NAME with hand_l at=0,-0.16,0`: the hand closes round a part, at a
  place counted from that part: the second hand on a sword, a gun or a cup.
  `down` turns the thumb's side down.
- All three take `elbow=` (where the elbow points: `down+left`), one of them
  for each hand, and are worked out after the pose. When an arm is too short
  the report says by how much.

### More than one person

`person` is the model itself: one, who can move. Others stand in blocks:

    figure girl at=0,0,-0.4 turn=0,0,30
      person woman age=25
      hair long #5a2f1a length=0.3
      wear skirt #b8433f length=0.5
      pose arm_r swing=50
      part apple on hand_r
        ball size=0.08 at=0,-0.09,0 color=red
    end

In a `figure` you write what you would write for one person alone: person,
skin, hair, wear, parts on the joints, poses. It takes `at`, `turn`, `on
PART`, `copies`, `step` and the like of a part, and the colours of the
text. The whole of it is one part of the model: it stands still as posed. For
people who walk about by themselves make a model of each. At most 24;
`output` and `meant` stay outside (`meant girl=1` counts the figure).

## Colours

    color skin #a8352a to=#6b1d20 along=down rough=0.55
    color steel #b9bec6 rough=0.3 metal=0.85
    color lava #ff7a1a glow=1
    color hide #5a6b3a surface=scales size=0.06 depth=0.006
    color cat #d9893b stripes=#5a3216 every=0.12 amount=0.35

`to` and `along` (up down front back out tip) fade over the part.
`surface`: rough rock layers scales fur bark driftwood husk rings planks
bricks corrugated hammered cloth wood marble knit wicker feathers, with `size` of one bump and `depth`. `size` is in
metres on the finished model: `scale=` does not change it. Leave `size` and
`depth` out and they suit the piece: a small foot gets a finer grain than a
floor. A pattern too fine for faces or voxels fades out there.

- `fur`: a short coat of fine locks that lie along the body, away from the
  nose and down the legs (that needs a part named `head`; else it hangs down,
  or `run=front`: to the back). Where two colours of fur meet the hairs
  mingle. `size` is the width of a lock, `length=0.03` how long, `lie=0.95`
  how flat (0 upright), `sheen=0.5` how much light runs over it (0 to 1; left
  out, dark coats get some, so that their form shows). For a ruff, a bushy tail or cheeks paint a colour of
  longer hair there:

      color coat #ad6c38 surface=fur
      color ruff #f5ecdf surface=fur length=0.05 lie=0.8
      paint ball at=0.1,0,0 size=0.2 blend=0.02 color=ruff

  Styles with little `detail`, voxels and the game's smooth pictures show
  the coat without single locks.
- `scales`: rows of round scales, each over the next, that point away from
  the head: fish, snakes, dragons. `size` is the width of one.

- `wood`: grain that runs along the piece, with rings on its ends; smooth
  models show its fibres and pores too. For furniture, handles, stocks. It is flat until `depth=0.002` lets the grain
  stand out, as on old boards.
- Grown and broken things, in shape and colour: `bark` (plates with deep
  cracks along the piece), `driftwood` (dead grey wood, split, with knots),
  `rock` (broken faces that meet in edges), `layers` (stone in beds),
  `husk` (dry plant skin: fibres and wrinkles) and `rings` (creases and
  pale scars across a root, such as a carrot). `size` is one plate, crack
  or bed, `depth` how deep, `lines=` the colour in the cracks.
- `planks`: boards side by side along the piece, whole ones that fit its
  width; staves around a cyl. Their ends meet only on something much longer
  than a board is wide. For one board use `wood`.
- `corrugated`: waves of bent sheet metal, `size` from one to the next,
  `run=` the way they go. A thin `plate` bends as a whole, so both sides show
  it: roofs, sheds, containers.
- `marble`: soft clouds and thin veins. `knit`: rows of stitches.
  `wicker`: canes woven round upright stakes, `size` from stake to stake:
  baskets (a `lathe`), chairs, hampers.
- `feathers`: rows that lie over each other and hang down; with
  `run=front` they point to the back. `size` is the width of one.
- For wood, planks, marble and knit `size` is the width of one board, one ring, the way
  between veins, or one stitch. Leave it out and it suits the piece.
  `lines=#5a5a66` is the colour of grain, veins or gaps, `run=up` (or front,
  right) the way they run when the longest side is not it.

### Camouflage on anything

    box size=2,0.8,1 color=paint camo=woodland
    part hull camo=desert camo_size=0.6 camo_only=paint
    use crate camo=#4a5a33,#3a2c1e
    color body #707a50 camo=digital

`camo=` goes on a shape, a `part` (with all that hangs on it), a `use` line or
a `color`: `woodland`, `jungle`, `desert`, `urban`, `snow`, `digital`, or 1 to 5
colours of your own that lie over the shape's colour. Patches of all sizes with
torn edges, painted in the space of the part, so that they run on from shape to
shape and go with it when it moves; voxels show them too.

- `camo_size=` how long a large patch is, in metres (left out, a seventh of the
  model), `camo_amount=0.65` how much of it is patches, `camo_ragged=0.5` how
  torn the edges are (0 to 1), `camo_pixels=0.03` squares that large in place
  of torn edges, `camo_seed=` another pattern.
- With a name the first colour comes with it, but a `color=` on the same line
  (or the colour of the `color` line) stays under the patches.
- On a part or a piece glass, lamps, bare metal and black things (tyres,
  holes) stay as they are; `camo_only=paint,trim` names the colours that take
  it, `camo_not=` those that do not. `camo=none` on a shape keeps it plain.
- For a kit piece with a paint colour give it a camouflaged one: `part car
  is=pickup paint=body`.

(Clothes of a person have `camo=` with words of their own: `every`, `pixels`.)

What `rough` and `metal` make of it, in pictures and in the game's files:

| | `rough` | `metal` |
|---|---|---|
| mirror, chrome | 0.05 | 1 |
| polished gold, brass | 0.15 | 1 |
| steel, a blade | 0.3 | 1 |
| car paint, glazed pottery | 0.1 | 0 |
| plastic | 0.4 | 0 |
| skin, wood, stone, cloth | 0.6 to 0.95 | 0 |

A mirror shows the sky and the ground around it, so give chrome a light
colour (`#e8eaee`) and round forms; a flat side shows one plain tone. In a
smooth model's pictures polished metal (`rough` below 0.45) has some of that
painted in: sky, a dark band, warm ground and two lights that every hammered
dent catches, so that copper is not clay where there is nothing to mirror:
`mirror=0.5` on its `color` line, 0 none to 1 strong. `patina=0` leaves it out too.

`color=red,white` on `copies` goes through the list copy by copy.
`color=pick(i,red,white,blue)` takes one by number: 0 is the first, and
after the last it starts again. (`i` counts copies from 0, `n` from 1: with
`n` it would start at white.)

`clear=0.7` lets that much light through: 0 is solid, clear glass is 0.75 to
0.85, a green bottle 0.4, wine 0.25, a wing 0.5, water 0.6. It shows in
pictures, in the files `clay glb` and `clay smooth` write, in smooth models in
the game, and as see-through voxels. Make a bottle hollow (`cut` or a `lathe`
that traces the inside; walls 2 to 5% of its width) and put what is in it in a
part of its own, a little smaller than the hollow.
In a smooth model's pictures polished glass (`rough` below 0.2) is denser and
deeper in colour where it is thick, and mirrors tall bright windows:
`mirror=0.5` on its `color` line sets how strongly, 0 leaves it plain. Dull
glass, gauze and wings (`rough` 0.35 and more) stay even.

In a game, bark, fur, hammered, cloth and the six below also give the
voxels a matching surface texture.
Six more are finer than any face or voxel: `pores` (a person's skin), `skin`
(a beast's: thick, creased, blotched),
`leather` (a net of veins, for wings too; its folds show without pictures), `horn` (growth rings), `hair`
(strands, down the part) and `worn` (scratched, dented, rusty metal). Seen
from afar and in voxels they give a natural mottle; `model_look` with
`"fine": true` shows them up close. `spots stripes patches` with `every` and
`amount`. Pick 3 to 5 main colours: one large and quiet, one second, one
small and strong.

### Wear: rust, dirt, scratches, moss

    weather old amount=0.4
    weather rust amount=0.6 only=steel
    weather edges amount=0.5 color=#8a8d90 only=paint
    weather drips amount=0.5 not=glass

Real things are never clean. A `weather` line lays wear over the finished
colours of the whole model. It feels the real form: where it is hollow,
where edges are, what looks up, what hangs under a ledge. `amount` goes from
0 (new) to 1 (ruined); 0.3 is used, 0.6 is old. Lines lie over each other in
their order. `only=` and `not=` name colours or parts, with commas.

- `rust`: gathers in corners and low places. In a picture it comes in stages: a
  brown film and specks (`amount=0.3`), a ragged coat (0.5), dark scale and runs
  below it (0.7). One line is enough, with nothing but `amount`; `size=` is its
  finest grain (left out, 0.6% of the model), and patches are about ten times
  that. `color=` is the coat, `to=` the scale.
- `dirt`: grime in hollows. `stains`: blotches anywhere.
- `edges`: paint rubbed off in a thin, broken line along sharp edges, with
  small chips beside it; 0.3 to 0.5 is a used thing. `size=0.003` is how wide
  the line is (left out, 4 mm on a thing of 1 m), `chips=1` how many chips (0
  to 3), `color=` what is under the paint: left out, the grey of a primer, or
  brighter metal on metal. For wood: `color=` a paler wood.
- `antique`: old metal, and only metal: dark in hollows, corners and engraved
  lines, bright on edges and ridges, in its own colour. Gold, bronze, silver,
  armour. `color=` is the dark, `to=` the bright one.
- `scratches`: thin bright lines. `fade`: bleached by the sun from above.
- `drips`: streaks down from ledges, holes and rims.
- `moss`: green cushions on top and in hollows. `dust`: a film on what looks
  up; `color=#ffffff strength=1` makes it snow.
- `old`: fade, dirt, edges and scratches together.

Metal that a person wears (`wear plate`, `wear helmet`) wears too; skin and
cloth stay clean. In a `figure` write `weather` lines of its own (`only=` names
colours there), or name the figure outside: `weather antique only=guard`.

All of it can change: `color` and `to` (the thin rim and the thick middle),
`size` of its grain and `reach` out of corners in metres, `depth` (metres it
stands out, below 0 it eats in), `pits` (how ragged), `soft` (its rim),
`strength` (how much it covers), `rough`, `metal`, `seed` (another chance).
What draws it: `hollows edges up patches grain`, each about -1 to 2. So
`weather rust hollows=0 up=1.5` rusts from the top.

### Labels: things bent around a bottle

    def label
      paint plate rect=0.09,0.05 plane=front thick=0.002 color=cream
      paint text "TOMATO" height=0.014 at=0,0.01,0 color=red
      use barcode at=0,-0.012,-0.03 wide=0.02 height=0.012
    end
    part can
      cyl r=0.035 height=0.1 base color=tin
      use label at=0,0.05,0 wrap=0.035
    part box at=0,0,0.2
      box size=0.06,0.12,0.1 base color=white
      use label at=0.03,0.06,0

`wrap=0.035` bends a shape or a whole piece around the up axis of its part,
at that radius. Draw it flat, looking to the front: up stays up, right is the
way around, forward 0 is the skin. Without `wrap` the same piece prints a
flat side of a carton (`turn=0,0,90` for the right side). Paint goes through
to the skin, so a bottle may swell or narrow. It works for lines, text and
raised shapes too: grip ribs, embossed words, a picture made of plates. From
the kit: `barcode` and `small_print` (rows of words too small to read).

## Styles

`style NAME` makes the whole model in that manner, and may be changed:
`style painted heads=5 outline=1`. The same text works in every style.
Bodies from the kit take their proportions from it (`heads`, `hands`,
`feet`, `limbs`, `eyes`, `bold`). In your own shapes use `style_heads`,
`style_bold` and the others as numbers.

STYLES_TABLE

Settings: STYLE_KEYS

Smooth models get small marks of use in their pictures: grit and stains on
dull surfaces (`rough=0.6` and up), dirt in narrow corners, scratches on
metal, edges rubbed pale. Paint and polish (`rough` below 0.3), pale cloth,
fur, skin and what shines stay clean, so give each colour the `rough` it has.
`patina=` says how much: 0.8 with no style, 1 in `realistic`, none in cartoon
styles. A new, spotless thing: `style plain patina=0`; an old one:
`style realistic patina=1.5`, and `weather` lines for rust and moss.

A style word changes proportions, colour and light. It does not redesign.
For a style people know at once, design again for it: low-poly from `hull`,
`plate` and `sides=5`; a cartoon as one round body with a huge head; real
as an animal with goat legs, cords and veins; blocks from `box` alone; a
statue in the pose a sculptor would pick. The examples `demon_real`,
`demon_low`, `demon_bible`, `demon_toon`, `demon_stone` and `demon_block`
are one idea ("six wings, three arms") designed six times.

## The kit

`body NAME ...` starts a model with a whole body; `part NAME is=PIECE ...`
puts a piece with its own joints on a part; `use PIECE ...` adds a piece's
shapes to the part you are in.

KIT_TABLE

`part NAME is=car kind=saloon` is a whole car on its wheels, with lamps, glass,
seams, mirrors and plates: kind sports, saloon, wagon, van or offroad. Any
number left at 0 is the kind's own: `length width height wheelbase`, `wheel`
(radius), `ground` (free room below), `waist` (height of the belt line),
`nose` and `tail` (how long the bonnet and the boot are), `screen` and `back`
(how far the front and rear windows lean back, in metres), `doors` (2 or 4),
`spokes`. `paint trim glass metal brake` are colours
of yours; `wing=1 rack=1 spare=1` add a spoiler, roof rails and a spare wheel;
`mirror=0 plates=0` leave those off, `plate="AB 12"` writes your own.
`car_wheel` is one wheel for any other vehicle.

Things that are asked for often and are not among the real ones are pieces
too. Each is a finished thing, sharp up close and plain enough for voxels; give it
colours, then add or `drop` parts:

- `part car is=sports_car paint=#5a2a9a`: a front-engined coupe (`roof=0` is open,
  with seats, wheel and screen), finer than
  `kind=sports` (a low wedge with its engine behind). `wing=0` none, `1` a lip, `2`
  a racing wing; `vents=0`, `stripe=white` two stripes over it all, `spokes`,
  `plate`.
- `part truck is=pickup paint=#2f5f8a`: a pickup; `bars=0` leaves the hoop off, a
  load goes on its part `truck_bed`.
- `use modern_gun kind=rifle` (or `smg`, `marksman`): `sight=dot|scope|none`,
  `stock=slide|solid|wire|none`, `suppressor=1 foregrip=1 light=1 bipod=1`,
  `irons=0`, `mag=0`; `guard` and `barrel` are lengths; colours `body furniture
  metal`.
- `use bolt_rifle` (wooden stock and scope; `scope=0 mag=0 sling=1 bipod=1
  brake=1 stock=#50553f`) and `use lever_rifle` (`frame=` colours its receiver).
  `gun_scope` and `suppressor` are pieces for other guns. In
  all guns the joint is where the hand closes, the muzzle looks forward: `part
  rifle in hand_r` with `use modern_gun`.
- `use office_chair kind=executive` (padded; `task` has a net back, `gaming`
  is a racing seat with `accent=`): `seat` is its height, `arms=0 head=0` leave
  those off, `base=` colours the star foot. `caster` is one double wheel.
- `use roadster color=#b81f1c`: a small open two-seater of about 1990 with a
  finished cabin: `top=down|up|hard lamps=flush|up wheels=5|7 seats=#9a7347
  plate="CLAY 90"`.
- `use armoured_vehicle kind=battle_tank` (or `carrier`, `scout`): quiet plain
  paint; `camo=1` with `camo1= camo2=`, `mud`, `wear`, `skirts`, `stow`, `tubes`,
  `mark=231`, `traverse` and `raise` for the gun. Its parts are pieces for your
  own vehicles: `tank_track side_skirt smoke_tubes periscope tow_cable tow_hook
  tool_rack stowage`.
- `part machine is=robot kind=heavy` (or `trooper`, `worker`): `pose=stand|stride|guard`,
  `pack=1 helmet=1 eyes=2 mark="07" color second accent light wear`. Put
  `weather dirt amount=0.2` after it. For your own machines: `ram` (hydraulic
  cylinder), `hose`, `robot_joint`, `robot_hand`.
- `use tree_frog color=#c8641e legs=#e8b13a mark=#7a2f10 eye=#f0d9a0`: slim, with
  big eyes and toe pads; `pose=sit|perch|climb|leap pattern=mottle|spots|stripes|plain`.
- A gilded warrior: `use ornate_armour` after a `person` (`color trim gem cloth
  helmet=0|1|2 skirt shoulders`), `wing_plates` on its chest (`part wings on
  chest at=chest_back-0.03,chest_up*0.6,0`), `stepped_plinth` under it.
- Carved stone: `totem_block` (`heads figure crown pose hands`), or its
  `carved_head`, `carved_figure`, `headdress`, `carved_panel`, `carved_band` one
  by one; all four sides are carved. `paint1 paint2 paint3` are rests of paint.

`body human` also sets numbers to place things with: `head_size`,
`body_unit`, `arm_thick`, `chest_up chest_front chest_back` (on the chest
part), `shoulder`, `hip_side`, `leg_long`. Its head's joint is at the chin:
the top of the head is `head_size` up, the eyes at half.

Your own pieces: `def NAME a=1 b=0.5` ... `end`, used like a kit piece.
`for i 1..6` ... `end` and `if a>1` ... `else` ... `end` work in a piece and
anywhere else. A piece may
`cut`, `keep`, `paint`, `raise`, `dent`, `line` and `inlay` too. In a piece
with shapes that works on those above it and never on what is around the
piece. `refuse "kind={kind} is not one of a b"` stops with your own message
at the line that used the piece: put it in an `if`. In a part with `copies`,
`i` counts them from 0, also in a `let` and in what `use` is given.
What stands before its first shape, or in a piece without any, works
on the part that uses it: a badge, a row of stitches, a scar.

For clothes and armour: put them in a part of their own on the joint they
move with, and size them from `head_size`, `body_unit` and `arm_thick`, not
in metres, so that they still fit when the style changes the body. Do not
write `heads=` on a body unless the character needs it: the style sets it.
For a low-poly look, `style lowpoly` with `hull`, `plate` and `cyl` gives
cleaner faces than many small `ball`s.

## Reading the report

`WRONG count`: `meant` and the model differ. `floating`: a part touches
nothing, or some shapes in it do not (it names their line). `hidden`:
nobody can see it. `thin`: finer than the smallest faces, it breaks up; a
note says which lines are only too fine for voxels.
`buried`: a shape lies wholly inside others and cannot be seen (eyes, lamps
sunk too deep): move it out or make it an `inlay`. `misses`: a `cut`, `dent`,
`raise`, `paint`, `line` or `inlay` touches nothing.
`torn`: a `cut` goes on through a second wall, or comes out on the far side.
`under cloth`: clothes cut through a plate, a pad or a badge on somebody's
body, or hide it; it says how deep. Write a skirt or coat after the plates
it should hang over.
`clash`: it runs through a part it does not hang on. `flat colours`: all
colours are as light as each other. `balance`: it would fall over. The
letter pictures show which part is where.

## From words or a picture to a model

0. Is it, or a piece of it, a thing there is a `real` one of? Ask for it by
   words first (`{"example": "real ..."}`), start from the nearest and change
   what differs. Write the rest around it.
1. Say the outline first: what are the two or three biggest masses, how
   tall against wide, where does the weight stand? Get these right before
   any detail: people know a thing by its outline.
2. Count: heads, arms, legs, wings, horns, windows, wheels. Write `meant`.
3. Pick the style from the picture: proportions, flat or shaded colour,
   sharp or soft edges, how much small detail.
4. Build big to small: body, then limbs, then face and hands, then trim.
   Things that touch in life must touch here; sink them in a little.
5. Break the evenness: lean, curve, vary size. Straight tubes and perfect
   balls look like a toy unless the style is one.
6. For `style realistic`, do not stop there. Start from `person` for a human
   (example `ranger`; `head_real` for one voxel head), `tree_real` for a tree (example
   `cherry`), `body titan` and `head_fiend` for a monster, `wing_angel` for
   feathers (example `demon_bible`), or lay muscles as tubes that swell in
   the middle and blend over a few centimetres. Hair, feathers and flames
   are many thin tubes, each a little different (`rnd`), over a dark mass
   that fills the gaps; two shades of them look like far more. Cloth over a
   body is a part of its own, or it sinks in. A statue is the same body in
   one stone colour with `surface=pores size=0.007` and small `patches`
   (example `demon_stone`). Then `dent` the folds and `raise` the veins, give
   every colour its fine surface, and `paint` with a wide `blend` to darken
   hands, back and eye hollows: living things are never one colour. Put it
   in a pose with weight in it. Expect several rounds, looking at the head
   on its own each time.
7. What makes a thing look like a toy: everything rounded and blown up, large
   plain sides, the same thickness everywhere, an empty back. What makes it
   look made: hard edges with a small `round` (one or two hundredths of the
   part), forms that change from one plane to the next (`hull`, `loft`), and
   detail in three sizes: a few big forms, a dozen middle ones (panels,
   handles, mouldings), many small ones (bolts, seams, carving), on the back
   too. The kit has small parts that face front and go on any side with
   `at` and `turn`: `rivets hatch vent latch pull knob lamp_round panel`, and
   carving: `key_band`, `glyph seed=3`.
8. Look at the picture from three sides, read the report, fix, look again.
