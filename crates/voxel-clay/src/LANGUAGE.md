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
`+ - * / % ^ ( )`, `sin cos tan` in degrees, `sqrt abs min max mix floor
round odd rnd`). `let h = 1.8` names a number.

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
| `tube` | a smooth line through places: `tube 0,0,0 0.1,0.3,0 0,0.6,0 r=0.08,0.05,0.01`; `r` runs from start to end; `0.1x0.03` is wide and thin (`wide=up` says which way the width runs, else right); `straight` `closed` `flat` (square ends) |
| `lathe` | an outline `radius,height` turned round the up axis: cups, vases, bells; `smooth`; trace the inside too for a hollow one |
| `plate` | a flat outline with `thick=`: `plane=side` points are forward,up; `front` right,up; `top` forward,right; `smooth` `bevel=` `curve=` (bulge) |
| `ring` | `r=` `thick=0.05` (or `0.05,0.1`: across, tall); `arc=180` |
| `hull` | the tightest solid around 4 or more places: blades, roofs, rocks, anything with flat sides; `round=` |

A shape is centred on `at=`. `box` and `cyl` with the word `base` stand on
it instead. `aim=1,1,0` or `aim=front+up` turns a shape's up side that way;
`turn=bend,lean,twist` turns in degrees (forward, right, to the right).
`color=` picks the colour (else the colour used before in that part).

How shapes meet in a part:

- `blend=0.05`: runs smoothly into what is there, over 5 cm. This is what
  makes flesh, clay and cloth instead of stuck-together balls.
- `cut ball ...` takes away, `keep box ...` leaves only what is inside.
- `paint ball ... color=red` colours without changing the form: eyes'
  irises, bellies, spots, stripes of clothing. `blend=` softens its edge.
  On a `plate` with `curve=`, a `paint plate` (or `cut plate`) with the same
  `plane=` and `curve=` lies along the bend.
- `raise tube ...` and `dent tube ...` work the skin that is there, like a
  finger in clay: veins, wrinkles, scars, folds, the line between two
  muscles. `r=` is how wide the stroke is, `by=` how high or deep. The
  stroke slides onto the nearest skin by itself, so rough places will do.
  A `ball` raises a lump or dents a hollow. This is what tells a face from
  a mask: press in the fold beside the nose, the lines of a frown.
- `hollow=0.02` leaves a wall that thick.
- `sides=6` on a ball, cyl or tube gives it that many flat sides, with a
  corner at every place of the tube: clean low-poly forms.

Many at once: `copies=5 step=0,0.1,0` (also `spin=0,10,0` more turn each,
`grow=0.9` smaller each), `ring=8` around the part's middle (`axis=front`),
`pair` a mirrored one on the other side. `i` is 0, 1, 2... in each copy:
`r=0.05-0.01*i`.

Strewn about, for leaves, petals, grass, stones, rivets, crowds (up to 5000
copies of a shape, a kit piece or a part):

    plate ... copies=800 over=4,0,4 round land vary=0.3 wild=20
    use leaf_twig copies=2000 over=twigs

`over=` is the room they fill around `at` (forward,up,right); `round` keeps
them in a ball or disc of that size, `shell` puts them on its outside,
growing outward. `land` lets each fall straight down onto what is there
already. `vary=0.3` makes them up to 30% larger or smaller, `wild=20` tilts
them up to 20 degrees (`bend,lean,twist` for each; they always face any
way round), `seed=` strews them anew. Thousands of one shape cost little,
as it is worked out once.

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
number, `side` is 1 right, -1 left.

Good to know: without `on` a part stands on the model itself, whatever is
indented under it (indenting is only for the eye; the body made by `body`
is the exception: say `on chest`). Shapes before any `part` go in a part
called `main`. `scale=0.8` makes a part and all on it smaller, `detail=2`
works it out twice as fine (small faces, jewels). `care=2` gives a part
and all on it more of the fine detail when pictures are baked (heads, hands). A name with an index
before the side reads `arm2_r`; the parts of an extra arm `arm3` are
`elbow3` and `hand3`. On a left part (`_l`) "right" points outward too, so
one `pair` line serves both sides. Positive `turn` bends forward, leans to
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

`pose arm swing=30 spread=20` shows it posed, in Kata's words (`bend lean
twist swing spread`), without changing the model at rest.

## Real people, and smooth or voxels

    output smooth
    person woman athletic age=30 height=1.68

`person` starts a model with a real human body, face and hands, in words
(at most one in a model, on its own line; `{"example": "person"}` lists the
words, `ranger` is a whole text). Its joints are parts to put clothes,
armour and horns on. Use it for every realistic human; build other bodies,
creatures and stylised figures from shapes and the kit.

`output` says how the model is shown; without it the game's look decides
(tool `project_look`; voxels unless it was changed). `voxels`: cubes like the
world's. `smooth`: one skin with fine pictures on it that bends at
the joints, for people and other things that move and are seen up close.
The rest of the text is the same for both. In a smooth model parts that
`melt` bend softly where they meet, others turn stiffly; `cling` on a part
makes it bend with a `person`'s body under it, as cloth does. Arms that hang
against the body are worked out held away from it, so they do not stick.

### Skin, eyes, hair and clothes of a person

    skin #c99474 lips=#a8505a brows=0.6 stubble=0 freckles=0.5
    eyes #4f6b3c
    hair ponytail #5a2f1a length=0.3
    wear shoes #3b2819 legs=0.8 stuff=leather
    wear trousers #4a4438 legs=0.95
    wear top #35503a arms=0.9 neck=high loose=0.012
    wear skirt #35503a up=0.09 length=0.42 top=0.135,0.165 hem=0.23,0.23 pleats=14
    wear belt #5a3b26 low=0.05 loose=0.03 stuff=leather

They are cut and grown on the real body, bend with it, and need a `person`
line. Colours are `#rrggbb` or the name of a `color` above.

- `hair`: none crop swept bob long ponytail bun topknot curly afro braids;
  `length` in metres of what hangs, or of an afro how far it stands out.
  `beard=` moustache goatee full, with `beard_length` (metres at the chin)
  and `beard_color`: `hair afro #1c1410 beard=goatee`.
- `wear` one line for each piece, in the order they are put on, each over
  the last: top jacket coat trousers jumpsuit overalls belt socks shoes
  boots trainers skirt sleeves. All take `stuff`
  (cloth silk leather), `trim` (a second colour), `loose` (metres off the
  skin), `creases` (0 to 1). `low`: metres a top goes below the hip joints
  (0.1 the hips, 0.45 the knees), or how high a belt is. A top listed before
  the trousers is tucked in.
  `arms` and `legs` say how far down it reaches, 1 = wrist or ankle; `neck`
  of a top is round vee crossed high collar lapels hood.
- `cut` of legs and sleeves: tight (follows the body), straight, wide, or a
  number: how wide it ends beside its start. Trousers, jackets, coats and
  jumpsuits are straight when nothing is said, a top is tight.
- What has sleeves also takes `front` (plain buttons zip open), `gap`
  (metres an open front stands open), `pockets` (1 or 2 on the chest, 4 with
  the hips), `cuffs` (their height; a shirt has them) and `buttons` (colour
  of buttons or zip). A jacket (to the hips) and a coat (to the knees) have
  lapels and are open unless you say otherwise.

      wear top #f0ece0 neck=collar front=buttons pockets=2
      wear coat #6a4a30 front=open gap=0.15
      wear jumpsuit #e8701a front=zip
- `skirt` and `sleeves` hang: `up` (metres of the waist over the hips),
  `length`, `top` and `hem` (half its depth, half its width), `arc=from,to`
  (degrees it goes round, 0 = front), `pleats`, `pleat_depth`, `joints`
  (starts of the names of rig parts that swing it). Of sleeves `top` is how
  thick and `hem` how far under the arm they are at the elbow and the wrist.
- No `wear` line: everyday clothes. `wear none`: a plain suit. Hips, and a
  woman's chest, are never bare.
- Armour, hats, swords and capes are shapes like any other, in a part on
  the joint they move with (`part pad on arm`), 2 to 6 cm outside the cloth.

With `output smooth` the game draws skin, cloth and strands of hair; the
voxel version wears the same in cubes. Paint and `dent` lines on the body
show only on a person without these lines.

## Colours

    color skin #a8352a to=#6b1d20 along=down rough=0.55
    color steel #b9bec6 rough=0.3 metal=0.85
    color lava #ff7a1a glow=1
    color hide #5a6b3a surface=scales size=0.06 depth=0.006
    color cat #d9893b stripes=#5a3216 every=0.12 amount=0.35

`to` and `along` (up down front back out tip) fade over the part.
`surface`: rough rock scales fur bark planks bricks hammered cloth, with
`size` of one bump and `depth`.
In a game, bark, fur, hammered and cloth, and all of these six, also give the
voxels a matching surface texture.
Six more are finer than any face or voxel: `pores` (a person's skin), `skin`
(a beast's: thick, creased, blotched),
`leather` (a net of veins, for wings too), `horn` (growth rings), `hair`
(strands, down the part) and `worn` (scratched, dented, rusty metal). Seen
from afar and in voxels they give a natural mottle; `model_look` with
`"fine": true` shows them up close. `spots stripes patches` with `every` and
`amount`. Pick 3 to 5 main colours: one large and quiet, one second, one
small and strong.

## Styles

`style NAME` makes the whole model in that manner, and may be changed:
`style painted heads=5 outline=1`. The same text works in every style.
Bodies from the kit take their proportions from it (`heads`, `hands`,
`feet`, `limbs`, `eyes`, `bold`). In your own shapes use `style_heads`,
`style_bold` and the others as numbers.

STYLES_TABLE

Settings: STYLE_KEYS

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

`body human` also sets numbers to place things with: `head_size`,
`body_unit`, `arm_thick`, `chest_up chest_front chest_back` (on the chest
part), `shoulder`, `hip_side`, `leg_long`. Its head's joint is at the chin:
the top of the head is `head_size` up, the eyes at half.

Your own pieces: `def NAME a=1 b=0.5` ... `end`, used like a kit piece.
Inside, `for i 1..6` ... `end` and `if a>1` ... `else` ... `end`. A piece may
`cut`, `keep`, `paint`, `raise` and `dent` too: that works on the piece's own
shapes and never on what is around it.

For clothes and armour: put them in a part of their own on the joint they
move with, and size them from `head_size`, `body_unit` and `arm_thick`, not
in metres, so that they still fit when the style changes the body. Do not
write `heads=` on a body unless the character needs it: the style sets it.
For a low-poly look, `style lowpoly` with `hull`, `plate` and `cyl` gives
cleaner faces than many small `ball`s.

## Reading the report

`WRONG count`: `meant` and the model differ. `floating`: a part touches
nothing. `hidden`: nobody can see it. `thin`: it will break up in voxels.
`clash`: it runs through a part it does not hang on. `flat colours`: all
colours are as light as each other. `balance`: it would fall over. The
letter pictures show which part is where.

## From words or a picture to a model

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
7. Look at the picture from three sides, read the report, fix, look again.
