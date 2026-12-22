# Kata: Cubiq's animation language

Kata is how you make and understand movement without watching it. You
write a movement as a few lines of text: poses in body words, and the
moments the body is in them. The engine plays it (the same text always
gives the same movement), puts it on a character, and *looks* at it for
you: what each stretch does in words ("right foot kicks forward and up to
head height, 7.8 m/s at 0.90 s, knee 118 to 68 degrees"), what it looks
like among thousands of real recordings, stick figures drawn in text,
and what is wrong with it, with the fix. Write, read, fix, write again.

`//` starts a comment. One statement per line.

## The body

A body faces forward. Places are `forward,up,right` in metres, turns are
degrees. At rest it stands straight with its arms hanging, and every
number is 0.

    body human height=1.8        // the default is a person of 1.75 m
    body dog height=0.55         // shoulder height

Bones (each is named after the joint it turns at): hips, spine, chest,
neck, head, and left and right `collar_l arm_l elbow_l hand_l leg_l
knee_l foot_l toe_l` (`_r` for right). A dog's front legs are arm,
elbow, hand; its back legs leg, knee, foot, toe; it has `tail tail2`.
Pairs move both sides: `arms`, `elbows`, `hands`, `legs`, `knees`,
`feet`.

Each bone has three numbers. The same number means the same thing on the
left and on the right:

| bones | first number | second | third |
|---|---|---|---|
| hips, spine, chest, neck, head | `bend` forward + | `lean` right + | `twist` right + |
| arms, legs, hands, collars | `swing` forward + | `spread` out to the side + | `twist` inward + |
| elbows, knees | `bend` folds + | `spread` | `twist` |
| feet | `point` toes down + | `spread` | `twist` |

Useful sizes: arms `swing=90` straight ahead, `swing=180` overhead,
`spread=90` out to the side; legs `swing=90` thigh level in front,
`swing=-20` behind; `elbows bend=140` and `knees bend=140` fully folded.
A bone turns with the one it hangs from: with the hips bent forward 30,
the arms hang 30 back unless you swing them.

The hips also have a place and a facing: `turn` (degrees, right +, may
pass 360: spins), `fwd`, `right`, `up` (metres from standing at the
start). Leave `up` out: the hips then sink or rise until the body stands
on the floor, so bending the knees crouches. Hips `bend=-360` over time
is a backflip, `lean=360` a cartwheel to the right.

## Poses

    pose guard: hips turn=25; spine bend=6; arms swing=35; elbows bend=105
    pose low = guard: knees bend=60; legs swing=50     // guard, changed
    pose other = mirror guard                          // left and right swapped

Settings are separated by `;`, in any order: angles come first, then the
places. A pose or beat that changes an arm's or leg's own angles (`leg_r
swing=`) takes that limb off the place it had; changing the hips or the
trunk does not. What a pose does not name is at rest.
`stand` is built in. A beat may mirror a pose too: `at 0.5 mirror guard`.

Instead of angles, say where:

- `hand_r at=0.5,1.3,0.1`, `foot_l at=0.2,0,-0.12`: put a hand or foot
  at a place: forward, up from the floor, right of the point under the
  hips, the way the hips face. The elbow or knee bends as needed; a foot
  at height 0 stands flat. This is the easy way to make a stance.
- `foot_l on=1.1,0,-0.12`: the same, counted from where the movement
  started instead of from the hips: a foot on the floor, a hand on a rung
  or on the ground in a cartwheel keeps one number while the body moves
  over it.
- With `at` or `on`, `foot_l point=30` lifts the heel 30 degrees off the
  ball of the foot, and a `twist` on the arm or leg steers the elbow or
  knee.
- `arm_r to=front+up`: point a bone (front, back, up, down, out, in,
  left, right, joined with `+`).

## Beats: when

    at 0 guard
    at 0.16 guard: hips fwd=0.06 up=-0.09      // the pose with changes
    at 0.50 strike snap: hips fwd=0.20
    at +0.07 same                              // 0.07 s later, held
    at 1.4 guard stop

A beat without a pose name (or `same`) keeps the pose above. Hips `fwd`,
`right` and `turn` carry on from the beat above when a pose does not set
them. The word at the end says how the body arrives:

- `flow` (default): passes through without stopping.
- `stop`: slows down and settles.
- `snap`: slow start, then fast, and stops dead: strikes, claps.
- `out`: leaves fast and eases in: recoils, being hit.
- `linear`: even speed. `overshoot`: goes past and comes back.
- `cut`: jumps there.

## What makes it look alive

    lag 0.03                 // each joint a little later than the one before
    plant foot_l 0-0.5       // the foot stays exactly where it stands at 0
    air 0.72-1.30            // off the floor, falling as things fall
    grip hand_l hand_r 0.2-1.1   // the left hand keeps its hold on what the right one swings
    wave chest bend=2 every=3          // breathing, on top of everything
    wave head twist=3 every=4 phase=0.25 on=0-2
    event 0.50 hit           // a moment scripts and sounds can use

A foot that two beats in a row put on the same spot stays there in
between by itself, and so does a hand put `on` one place; `plant` is for
feet moved by angles. A planted foot rolls up onto its ball when the body
moves on over it.

`air` starts and ends on a beat. In between the middle of the body's
weight falls as things fall and travels at one speed, whatever the limbs
do (a tuck lifts the hips to it). A body upside down with its hands on the
floor stands on them: leave `up` out. Give the poses at both ends
straight legs with the toes down, and a crouch before and after.

A jump's height comes from its time: 0.3 s is 0.11 m, 0.4 s 0.20 m,
0.5 s 0.31 m, 0.6 s 0.44 m, 0.8 s 0.78 m.

## The whole movement

    loop            // walks, idles: closes itself from the last beat to the first
    in_place        // take the travel out (the game moves the character)
    mirror          // swap left and right
    speed 1.2       // a fifth faster
    length 1.5      // else the last beat's time
    meant kick      // what it is for: checked (below)

`base NAME [from=S to=S]` starts from another movement (a built-in one or
one of the project's): beats and tracks then change only the bones they
name. `base walk` + `at 0: arm_r to=up` walks with an arm raised.

## Exact movement: recordings written as Kata

    path 0:0,0.02 0.25:0.31,-0.05,0.02         // hips: TIME:fwd,up,right
    track elbow_r 0:35 0.57:34.5 1.38:54.3/stop   // TIME:first,second,third
    track hips 0:4,-1,0,90                     // hips: a fourth number, the turn
    bone tail parent=hips at=-0.1,0,0 tip=-0.3,0,0   // any skeleton
    body custom                                 // only your own bones

A track moves one bone along its own keys, over what the poses say, and
always takes the shortest way round between keys (keep them under 180
degrees apart). `motion_match` writes these lines from a recording (a
BVH file) and says how close the copy is.

## Comparing two movements

`motion_compare` (and every `motion_match`) scores how alike two
movements are, 0-100, on twelve measures from motion research: position
(MPJPE, mm), pose (hips aligned), joint turns (degrees), hands and feet,
path, facing, speed (MPJVE), acceleration, smoothness (jerk), foot
contacts (F-measure), timing of the fastest moments (within 50 ms) and
length. Sizes are taken out, so a tall and a short body compare.
Unless it is a close copy, the second movement is first given the build of
the first and started where and when it fits best (`note` says so), so
the movement is measured and not the skeleton. `standing_still` is what a
body that does nothing would score: a copy is worth what it has above it.

What a score means, measured: 97-99 an exact copy (under 2 mm), 90-93 a
copy within 15 mm, 87-90 within 30 mm, 30-65 another person (or a
hand-written text) doing the same move, 15-30 a different move. Over
11,861 real movements (people and animals) the matcher's copies score
97.9 in the middle and 93 at worst. Of 47 moves written by hand from
nothing, 38 were nearer to a real take of that move than to any of the
46 other takes.

## Reading what the engine sees

- `verdict`: good (8+), okay (6-8) or bad, what it looks like, the
  biggest problem and its fix. Any "bad" problem caps it at 5.5.
- `scores`: body (joints people have), weight (feet, balance, falling),
  flow (moves that lead into each other), job (`meant`).
- `looks_like`: the nearest real movements by name, with how sure.
- `problems`: `beyond_joint`, `through_body`, `too_fast`, `in_the_floor`,
  `jolt` (the whole body changes speed at once), `floating` (does not fall at the speed of gravity), `hovering`,
  `sliding_feet`, `off_balance`, `shaking`, `pop`, `dead_parts` (parts
  that never move), `robotic` (everything peaks at once), `loop_seam`,
  `doesnt_fit`. The limits come from recordings of real people.
- `facts`: length, travel, top speeds, turns, somersaults, airtime, jump
  height, steps, share of time on one foot, repeats a second.
- `heights`: hips, hands and feet over the floor at the end of every
  stretch: a standing foot is at 0.
- `timeline`: stretch by stretch, what moves where and how fast, and how
  the body stands at the end.
- `figures`: the key moments as text, from the side and the front: `O`
  head, `#` trunk, `l`/`r` left and right limbs, `L`/`R` hands, `=` floor.

The names in `looks_like` are learned from recordings: backflip, climb,
crawl or roll on the floor, dance, front flip, jump, kick, punch, run,
sit, stand and gesture, stand and wait, stretch or yoga, sweep or wipe,
swim, walk, walk backward, walk sideways, and cartwheel and handstand by
counting. On people it had never seen the first name was right 72 times
in 100 and one of the first three 89 times. A new kind of move gets the
nearest of these; that is no mistake of yours.

On bodies that are not people only the floor, sliding, jolts, shaking,
pops and loops are checked; the verdict says so.

These checks advise, they stop nothing: a cartoon jump may hang in the
air and a robot may be robotic.

## Does it do its job? `meant`

`meant WORD` checks what that move needs, against real ones. A `WORD`
not in this table is fine and just not checked.

JOBS_TABLE

## Ready moves

`motion_source NAME` shows one, `base NAME` starts from it:

MOVES_LIST

## Writing movement that reads well

- Three beats make a strike: wind up (the other way, 0.15-0.3 s), hit
  (0.08-0.15 s, `snap`), recover (0.3-0.5 s). Hold the hit for 0.05 s so
  it reads.
- Power starts at the floor: hips turn first, then the chest, then the
  arm. Put the hips' beat a little earlier, or use `lag`.
- Nothing stops all at once; let the free arm balance the kicking leg.
- Weight: before a foot lifts, the hips move over the other foot
  (`hips right=` 0.05-0.1). Bend the knees before a jump and after it.
- Walks: a standing foot stays `on=` one spot, or its `at=` goes back as
  much as the hips go `fwd`. Lift swinging toes: `foot_r point=-10`. A run
  needs `air` between its steps.
- A travelling loop ends with its first pose again, `fwd=` one stride on.
  `fwd`, `right`, `turn`, and `up` in a climb, carry on round the loop.
- A trunk that leans sideways: `spine lean=`; `hips lean=` tips the legs
  with it.
- A thing held in two hands: put one hand at a place, `grip` the other.
- Loops: make the last beat lead back into the first; do not repeat the
  first pose at the end unless you want it held.
