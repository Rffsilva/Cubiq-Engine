# Flare: Cubiq's effects language

Flare is how you make what flies, flashes, burns and flows: hits, sword
arcs, auras, beams, shockwaves, lightning, impact frames, and fire, smoke,
water, snow or lava. You write a few lines of text; the engine draws them
with hard, clean edges, like a drawn film, or, with `look real`, as a
camera sees them. The tool `flare_design` writes a first text from plain
words ("a small blue campfire with thick black smoke"), and `flare_compare`
says how close a text comes to an effect in a video, and what to change.

    flare heavy_hit "a heavy punch lands"
    color main #ffb020
    at 0 star size=1.5>3:out life=0.14
    at 0 ring size=0.4>5:out life=0.35 width=0.5>0.08 face=dir
    at 0 spark count=24 speed=6..16 life=0.2..0.4
    at 0 impact life=0.084
    at 0 shake amount=0.03>0 life=0.35
    at 0 light size=8 amount=3>0 life=0.25

`//` starts a comment. One statement per line, in any order.

## The head of an effect

- `flare name "what it is"`
- `color main #3aa0ff`: names a colour. `main` is what everything is
  drawn in unless it says otherwise; `core` (the hot middle) and `edge`
  (the rim) follow from it unless you name them. A game may replace any
  named colour when it plays the effect, so one effect serves everyone.
- `loop 0.8`: repeats every 0.8 s until it is stopped (auras, charging).
  Leave it out for effects that play once.
- `seconds 1.2`: ends it early. Leave it out: it lasts until the last line is done.
- `drawn 24`: drawings a second, as in a drawn film; 12 ("on twos") looks
  more hand made. Leave it out and the effect moves smoothly, new in every
  picture; stepped effects judder beside smooth figures.

- `look real`: every line lifelike: melting edges, light and shade, no flat
  bands, no outline. Without it (`look drawn`) things look drawn. One line
  alone: the word `real` on it. `slash`, `trail`, `crack`, `lines` and what
  happens to the picture are drawings in both.

## Lines

`at TIME KIND key=value ...`. The time is seconds after the start:
`at 0.1`, or a stretch `at 0-0.6`. In a stretch, `rate=40` starts 40
things a second and `every=0.12` starts `count` things each 0.12 s;
without either, one thing lasts as long as the stretch.
`at 0.1 use dust_ring scale=1.5` puts another effect inside this one; its
colours of the same name become yours. `on=` and `pos=1.5,0,0` put it elsewhere.
More on a `use` line: `count=1.5` times as many things, `pace=0.5` half as fast,
`fade=0.6` fainter, `look=real`, `without=smoke,spark` leaves those lines out,
`main=#40a0ff` gives it a colour of its own, `colors=own` lets it keep all of its
own. A looping effect inside a loop goes round with it; inside one that ends,
give a stretch: `at 0-2 use campfire`.

### Things drawn in the world

| kind | what it is | good to know |
|---|---|---|
| `glow` | soft light, no edge | put it behind things; keep it small, crisp beats blurry |
| `disc` | flat disc in bands | blast balls that get `eaten` |
| `ring` | brushed ring | shockwaves: `face=ground`, `face=dir`, or to the eye |
| `star` | uneven spikes | the moment of a hit: 2 or 3 drawings long. `points`, `width` |
| `flame` | licking tongue | stands on its root, `stretch` its height. `rate` with `within=body` makes an aura |
| `smoke` | drawn lobes with shade | dust, explosions. Few and big, not many and small; `points=4` lobes for a puff at a foot |
| `spark` | tapering line | flies head first; `stretch` its length |
| `slash` | sword crescent | `arc=150 size=1.6 tilt=30` (`size` is its radius; `face=ground` lies level, `spin` turns it), or follows a blade's past with `on=sword` (`on=here` when it is started on the blade; `long` seconds of it) |
| `trail` | smooth ribbon | follows `on=hand_r`; `long` seconds of it |
| `beam` | core, body, rim | `to=target` or `dir=` with `long=` metres; `reach=0>1` shoots out. `open=4`: four times as broad at its far end (a whirlwind, a blast); `face=ground` lies on the floor (a trench) |
| `bolt` | forked lightning | same; bends anew 12 times a second. `jag`, `points` forks |
| `shard` | splinter with a lit side | debris; falls, `lands` makes it stop on the ground |
| `orb` | ball of energy with swirls | `flow` how fast it turns, `twist` |
| `crack` | cracks from a middle | lies on the ground |
| `lines` | lines to an empty middle | in the world, round a thing; for the screen use `focus` |
| `gleam` | glint with four points | a blade, an eye, a promise |
| `spray` | water torn to foam and drops | flies the way of `dir` from its root; `cells` how fine. Lifelike in both looks, as the next four |
| `bubble` | soap bubble | `size=0.1..0.3`, `rise=0.2` |
| `curtain` | sheet of falling water; with `soft=1` hanging light | stands on its root, `stretch` its height; `cells` strands, `rough` how torn; `soft=1` is an aurora |
| `crust` | dark plates over a glow | lava, coals; lies flat. `cells` plates, `width` seams, `rough` how much is still open |
| `pool` | water surface with rings | lies flat. `cells` rings, `rough` waves, `twist=2` arms make a whirlpool |
| `figure` | the whole body as energy | `ago=0.1` an afterimage; `size=4 of=flame` a giant that moves as the fighter does |
| `light` | lamp on the world | `size` its radius, `amount` its strength |

### Things that happen to the picture

`amount` is how strong, over its life; `near=40` metres is how far away
it can still be noticed.

- `flash`: a colour over everything. `amount=0.8>0 life=0.1`.
- `impact`: an impact frame, two flat tones for one to three drawings.
  `ink=#000000 paper=#ffffff`; swap them for a second one. What is brighter
  than the picture's middle becomes paper (`cut=0.45` sets it yourself:
  `cut=0` all paper, `cut=1` all ink). `bodies=ink` or `bodies=paper` (or a colour) gives every
  fighter that one tone, so the silhouettes always read; `keep=effects` leaves effects in colour:
  `impact bodies=ink cut=0 paper=#e02818 keep=effects`.
- `dim`: the world loses colour and darkens, effects do not; `keep=body` spares the fighters.
- `backdrop`: a painted picture in the world's place. Room, furniture and
  everybody else are gone while it lasts; those the effect is about stay
  (the one it is on, its `target`, and `with` where it is started; with
  nobody named, every figure), and so do effects.
  `of=burst` (rays from the place), `lines` (speed lines, they race against
  `dir`), `embers` (fire and rising sparks), `brush` (dry strokes) or
  `plain`. `color` its ground, `core` its light, `edge` its dark. It cuts
  in hard; `reach=0>1@0.1` opens it from the place, `eaten=0>0@0.9>1` tears
  it away, `fade` fades it. `points` how many rays or lines, `hole` the
  calm middle, `rough` how wild, `flow` how fast.
- `focus`: manga lines rushing to the place; `hole` the empty middle.
- `blur`: smears away from the place. `amount=0.12>0`.
- `split`: red and blue come apart. `amount=0.012>0`.
- `shake`: moves the camera. 0.01 a tap, 0.03 a heavy hit, 0.08 the end of the world.

## Values

- `size=1.5`; `size=2..5` a different one for each thing.
- `size=0.5>3>0`: over the life of the thing, stops spread evenly;
  `0.5>3@0.1>0` says when (a share of the life).
- An easing at the end shapes every step: `:out` fast then settling (most
  hits), `:in`, `:both`, `:snap` nearly at once, `:pop` overshoots, `:hold` jumps.
- `size=1.2h` counts in heights of the body it is on, so that it fits a
  child and a giant. Everything else is metres, seconds and degrees.
- `pos=0>10,0,0`: the place moves during the stretch (things start along the way: a ground that splits, a wall of fire), or during
  the life of one lasting thing.
- Colours: `#rrggbb`, `#rrggbbaa` with opacity, a name, `white`, `black`,
  `clear`; they change over a life as numbers do: `color=white>main>edge`.

## Where

- `on=`: the place it is on. Nothing: `here`, where the effect was started
  (a hit stays there; on a part it goes along). `on=body` the feet of the
  one it is on, `on=ground` the floor under it, `on=hand_r` any part or held thing, `on=target`,
  `on=target.head` a part of the target (so does `to=target.sting`).
- `pos=forward,up,right` from there: `pos=0,0.55h,0` is the belly.
- `follow` / `follow=no`: goes along with that place or stays behind. A
  single still thing goes along, things that fly or come in numbers do not.
  `follow=0.7` goes along but drags behind a swing (not behind a walk).
  A `trail` or `slash` with `follow` draws the swing alone, without the walk.
- `area=1.5` starts them anywhere in a ball that big, `within=shell` on
  its skin, `floor` on a level disc, `rim` on its edge, `body` all over the limbs,
  `blade` along the whole sword, hand or foot it is on, without gaps;
  `from=0.25 reach=1` which share of it (0 the grip, 1 the tip). A `beam`
  or `bolt` with it runs from one end to the other: a glowing sheath.
- `behind=0.4`: further from the eye, so an aura stands behind the body; negative in front.
- `top`: over everything, even walls.

## How it moves

- `dir=`: `out` from the middle, `in` to it (arrives when its life ends),
  `up`, `down`, `ahead` (where the game aims it, else the way the body faces), `forward`
  (the way the place points or strikes), `front` (where the part itself looks: a
  head where its face does, a hand or a blade where it points), `back`, `target`, `any`, or three numbers `forward,up,right`.
  `spread=30` degrees off it.
- `speed=6..14` m/s, `drag=4` how soon it slows, `rise=-14` pull (negative
  falls), `orbit=300` degrees a second round the place, `lands`.
- `turn=20` degrees in the picture, `turn=any`, `spin=200` degrees a second.

## How it looks

- `size` is its breadth, `stretch` its length over that. `face=eye` (usual),
  `ground`, `dir` (a hoop across `dir`), `stand` (upright along `dir`).
- `core`, `color`, `edge`: middle, main, rim.
- `eaten=0>0>1`: noise eats it away with sharp edges; this is how drawn
  effects vanish, and the usual end. `fade=1>0` thins it instead.
- `rough` how wild the outline, `outline=0.04` a dark drawn line round it,
  `soft` 0 crisp to 1 glow, `add` 0 paint to 1 light, `warp=0.3` bends the
  picture behind it (with `color=clear` heat and shockwaves without colour).
- `width`, `points`, `cells`, `twist`: parts of the shape. `boil=12` draws
  it anew 12 times a second, `flow` how fast its inside moves.
- `count`, `life=0.2..0.5`, `seed`.
- Beams and arcs: `from=0>1` and `reach=0>1` say which share shows.

## Sets: what a fighter's movements look like

A Kata movement says when things happen (`event 0.5 hit hand_r`,
`event 0.3-0.48 trail sword`). A set says what they look like:

    set blue_fighter "cool and fast"
    color main #3aa0ff
    on hit: impact_light
    on heavy_hit: impact_heavy dust_ring
    on trail: slash_trail
    on aura: aura_flame

A moment starts its effects at that part; a stretch keeps them going
until it ends, so give it looping ones. A blow faces the way the fist or
blade flies. In a loop, give lasting lines a stretch (`at 0-0.8 light ..`):
without one they live their usual moment each round.

## What makes it look real (`look real`)

1. Many soft things, not one hard one: a fire is 5 to 20 `flame`s of
   different sizes, a plume 20 to 40 `smoke`s that start small and grow.
2. Air moves things: `drag`, a little `rise`, `rough=0.6..1`, long lives.
3. Smoke, `spray` and `shard` take their shade from `core` (lit), `color` and
   `edge` (in shadow): name all three, close to each other and greyish.
4. What burns has a `light` line; its `core` is pale, its `edge` dark red.
5. Weather needs depth: soft grey smoke behind, big near flakes, small far ones.
6. Take your time. Measured on real videos, smoke and dust keep their shape for
   0.4 to 1.2 s, water 0.4 to 0.8 s, fire and explosions about 0.4 s, only
   electric arcs change within 0.15 s. Smoke that boils looks small and fake:
   `flow=0.4..0.6`, slow `speed`, `life=4..6`. Fire's brightness goes up and
   down by a tenth about twice a second, never evenly.
7. Start from the ready one: `campfire`, `smoke_plume`, `lightning`, `splash`,
   `waterfall`, `snowfall`, `aurora`, `lava_flow`, `nebula`... (`flare_list`).

## What makes it look like anime

1. One idea a beat. A hit is: gather (0.2 s, things rush `in`), a held
   moment (impact frame, star), then the release (ring, sparks, dust), each
   later and slower than the one before.
2. Big and brief. A star is 2 to 3 drawings long (0.08 to 0.14 s) and
   larger than the fist by far.
3. Start at full size. `:out` and `:snap`, never a slow swell.
4. Three flat colours: white-hot core, one pure colour, a darker, bluer
   or redder rim. No grey glow over everything.
5. Vanish by being eaten, not by fading.
6. Leave something behind: dust, cracks, falling shards, smoke for a second.
7. The fight must stay readable: effects stay behind the bodies or off to
   the side of the face, and there is a rest between blows.
8. No more than three bright flashes of the whole picture in a second: more can
   hurt people with epilepsy. The report warns.
