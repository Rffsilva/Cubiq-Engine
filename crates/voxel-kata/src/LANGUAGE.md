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
- `hand_r by=0.5,0.35,0.1`: like `at`, but the height counts from the
  hips: for bodies in the air or lying, where the floor is far.
- With `at` or `on`, `foot_l point=30` lifts the heel 30 degrees off the
  ball of the foot, and a `twist` on the arm or leg steers the elbow or
  knee.
- `arm_r to=front+up`: point a bone (front, back, up, down, out, in,
  left, right, joined with `+`, or `to=1,0.4,0`: forward,up,right). It
  counts from the bone it hangs on, so an arm `to=front` on a chest that
  bends forward points down to the floor: write `front+up` there, or put
  the hand `at=` a place.
- `elbow_r roll=60`: roll the forearm about its own length, + palm down,
  - palm up (a bent elbow at 0 has the thumb up). It comes after `bend`
  and does not disturb it; `twist` turns both into one slanted turn.

## Things in the hand: swords, staffs, torches

    hold sword hand_r length=0.75 butt=0.2 blade   // before the poses
    grip hand_l sword at=-0.15                     // the other hand holds it too
    pose high: hand_r at=0.2,1.7,0.1; sword to=back+up edge=up
    pose cut: hand_r at=0.6,1.15,0; sword to=1,0.05,0 edge=down

`hold NAME HAND` puts a thing in the hand: `length` metres from the fist to
the tip, `butt` from the fist to the other end, `blade` when it cuts (the
edge is then checked), `angle` degrees between it and the straight fingers
(75; 90 is square across, 35-55 a loose grip for a thrust or a long
sword), `reverse` when it comes out at the little finger (a dagger held
to stab down). Then the thing itself is posed, and the engine works out the
wrist, the forearm and, for a hand put `at` a place, the elbow:

- `sword to=front+up` or `sword to=1,0.6,-0.2` (forward,up,right): where
  it points, the way the hips face. `to_on=` is the same counted from the
  way the body faced at the start, like `on=`: a point kept on a target.
- `sword aim=1.5,1.4,0` (`aim_on=`): point it at a place.
- `edge=down`: which way the edge faces, as near as the direction allows.
  A cut goes edge first: `edge=` the way the tip travels.
- `sword to=free`: let it go with the hand again. So does turning the hand
  or rolling the forearm yourself.

It points there at each beat. Between two beats that point it nearly the
same way it stays on the line between them; a big swing goes the way the
arm takes it, so give it a beat in the middle when it must pass somewhere.
On a `base` it is pointed at every moment: `base walk`, `hold torch
hand_r`, `at 0: torch to=up` walks with a torch upright.
`track sword 0:1,0,0 0.3:0,1,0.2` sets exact directions over time (counted
from the start, like `to_on`), for example read from a video.

`grip HAND THING at=-0.15` holds it with another hand, `at` metres from
the first hand towards the tip (- towards the butt); it takes `angle`,
`reverse` and a span. That hand needs no pose of its own. In the report,
`held` says where the thing points and how fast its tip goes, and there
are problems for a thing that goes through the body or the floor, a wrist
bent too far (`beyond_joint`), a hand that cannot reach (`lost_grip`) and
a blade that hits with its flat (`edge_off`).

`motion_write` answers with the `game.attach` line that puts a model in
the rig's hand exactly so. Name the thing like your prefab (`hold sword`
with a prefab `sword`) and the line fits that model: which end is its tip,
where its edge is, how long it is. Check it with `rig_preview` and `carry`.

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
- `snap`: slow start, then fast, and stops dead: strikes, claps. In less
  than 0.14 s it gets more even, so that the swing can still be seen.
- `out`: leaves fast and eases in: recoils, being hit.
- `linear`: even speed. `overshoot`: goes past and comes back.
- `cut`: jumps there.

A held pose ends with `stop`: with `flow` it already drifts toward the
next beat.

## What makes it look alive

    lag 0.03                 // each joint a little later than the one before
    life 1                   // add what real people do between the poses (0 to 1)
    plant foot_l 0-0.5       // the foot stays exactly where it stands at 0
    air 0.72-1.30            // off the floor, falling as things fall
    grip hand_l hand_r 0.2-1.1   // the left hand keeps its hold on what the right one swings
    wave chest bend=2 every=3          // breathing, on top of everything
    wave head twist=3 every=4 phase=0.25 on=0-2
    event 0.50 hit           // a moment scripts, sounds and effects can use
    event 0.50 hit hand_r    // on a part of the body, or on a held thing
    event 0.30-0.48 trail sword  // a stretch of time: a trail, a charge
    freeze 0.52 0.08         // the whole body stands still for 0.08 s there
    tempo 0.9-1.3 0.4        // that stretch plays at 0.4 of its speed
    step 12                  // 12 drawn poses a second, held in between
    style anime              // a drawn fight: judged as one (below)

A foot that two beats in a row put on the same spot stays there in
between by itself, and so does a hand put `on` one place; `plant` is for
feet moved by angles. A planted foot rolls up onto its ball when the body
moves on over it.

`life` is what a writer leaves out. A small net learned from twelve hours
of recorded people, each put down as a few key poses, what they really did
between those poses and with the rest of the body: the shoulders and the
free arm that answer, the head that settles, weight that shifts, limbs
that do not all arrive at once. Write the poses that matter, then
`life 1`. Hands a beat puts somewhere are still there on that beat, and
standing feet stay. A move written in every detail needs less of it
(`life 0.5`); a recording has its own. People only.

A `wave` without `on=` swings a whole number of times through a loop, so
that the loop closes: `every` is taken as the nearest that fits.

`air` starts and ends on a beat. In between the middle of the body's
weight falls as things fall and travels at one speed, whatever the limbs
do (a tuck lifts the hips to it). A body upside down with its hands on the
floor stands on them: leave `up` out. Give the poses at both ends
straight legs with the toes down, and a crouch before and after.

A jump's height comes from its time: 0.3 s is 0.11 m, 0.4 s 0.20 m,
0.5 s 0.31 m, 0.6 s 0.44 m, 0.8 s 0.78 m.

Several `grip` lines for one hand with different spans let it take hold,
let go and take hold again.

`freeze` and `tempo` change when things play, not the times you write:
beats, waves and events after them keep their numbers. An event on a part
also gives the game the part's place, and two points along it (the fist
and the tip of a sword) for a ribbon to follow. Event names are free;
the ready moves use hit, heavy_hit, launch, block, trail, dash, land, jump,
skid, charge, aura, power_up, fire, wall_hit, draw and sheathe.

## The whole movement

    loop            // walks, idles: closes itself from the last beat to the first
    once            // plays through and stops, though it starts from a loop (`base run`)
    in_place        // take the travel out (the game moves the character)
    mirror          // swap left and right
    speed 1.2       // a fifth faster
    length 1.5      // else the last beat's time
    meant kick      // what it is for: checked (below)

`base NAME [from=S to=S]` starts from another movement (a built-in one or
one of the project's, `base wolf/walk` for that of rig wolf): beats and tracks then change only the bones they
name. Its events come along; an `event` of your own with the same name
takes their place. `base walk` + `at 0: arm_r to=up` walks with an arm raised. With a
`body` line before it, the movement is put on that body: `body dog
height=0.24` then `base dog_walk` walks with a cat's short steps, and
metres in your own lines are the cat's.

`base cmu/70_09 from=1 to=4` starts from one of 1,777 real recordings that
come with the language (ids `cmu/`, `100style/` for 100 ways to walk, run
and stand, `parkour/`, `openloong/`); `motion_design` finds them by words. This is how
most things are best made: keep the real legs, hips and breathing and
write only what the hands or the head do. A man playing the guitar is
someone standing about, with two hands put on a guitar:

    base cmu/111_28 to=6
    pose neck: hand_l at=0.32,1.22,-0.42; hand_r at=0.24,1.02,0.10
    at 0 neck
    at 0.25 neck: hand_r at=0.24,0.96,0.12
    at 0.5 neck

## Exact movement: recordings written as Kata

    path 0:0,0.02 0.25:0.31,-0.05,0.02         // hips: TIME:fwd,up,right
    track elbow_r 0:35 0.57:34.5 1.38:54.3/stop   // TIME:first,second,third
    track hips 0:4,-1,0,90                     // hips: a fourth number, the turn
    bone tail parent=hips at=-0.1,0,0 tip=-0.3,0,0   // any skeleton
    body custom                                 // only your own bones

A track moves one bone along its own keys, over what the poses say, and
always takes the shortest way round between keys (keep them under 180
degrees apart). A forearm's fourth number is its roll. `motion_match` writes these lines from a recording (a
BVH file) and says how close the copy is.

## From a flat video

`motion_from_video` takes where a person's joints are in each picture and
gives back the whole movement in space, as Kata. It needs a JSON file in
the project:

    {"size": [1280, 720], "fps": 30, "height": 1.75, "joints": "coco",
     "frames": [[[612, 140, 0.98], [620, 131, 0.95], ...], ...]}

- `size`: the picture's width and height; places are pixels, x right, y
  down, and a third number, 0-1, says how sure it is.
- `joints`: `coco` (17, also YOLO and MoveNet), `openpose` (25) or
  `mediapipe` (33) for the order those programs write, or your own list of
  names. A frame may also be an object, with only what you see:
  `{"t": 0.4, "right_wrist": [610, 300], "left_knee": [580, 520]}`. Names:
  Kata's bones, or left_/right_ shoulder elbow wrist hip knee ankle heel
  big_toe ear eye, nose, head_top, mid_shoulder, mid_hip. A joint that is
  hidden is left out or null: do not guess it.
- `height`: the person's, metres (default 1.75); it sets all sizes.
- `fov`: the camera's view up and down, degrees (default 45; a phone held
  sideways about 40, upright about 65, a film lens 25).
- `camera`: `{"pos": [0, 1.4, 0], "yaw_deg": 0, "pitch_deg": -5}`, or
  `{"keys": [{"t": 0, "pos": ...}, ...]}` for one that moves. At yaw 0 it
  looks along +x; right and up are +; with `pos` the floor is at y 0 (or
  give `floor`). Left out: one that stands still, its tilt is found. A
  camera that moves must be given, or the person seems to move instead.
- `hints`: `[{"t": 2.0, "to": 2.4, "joint": "hand_r", "nearer_than":
  "chest", "by": 0.25}]` (or `farther_than`), for what you see in the
  pictures and flat joints do not say.

The engine does not look at the video: a pose program finds the joints, or
you mark them yourself on a few pictures a second (ten marks a second are
enough for calm movement, 25 for a kick). One person, one shot without a
cut, up to 60 s.

A flat picture does not say how far away anything is. The engine knows how
people move from real recordings, and tells you where that was not enough
(`unsure`: joint, from, to, how many cm): look at the video there, and
send `hints`. Measured on 162 recordings of people it never learned from,
filmed by made-up cameras with the errors pose programs make: joints are
5.6 cm from the truth in the middle, under 10 cm in 97 of 100 takes, and
about the same when the camera's tilt is not given. The farther joints of
crossed arms are the hardest. Fingers and the turn of the wrist are not
found.

## Like a real person

The report on a human movement has `real`: a small net that has watched
real people in videos and motion capture, and the same movements spoiled,
looks at yours from eight sides. `score` says how many of 100 real
recordings look less real; `stretches` gives it for every half second. What brings it
down: elbows and knees that stay as they are while the limb swings, poses
joined by even glides, arms that do not answer the legs, a chest and hips
that turn as one, everything starting and stopping on the same picture.
Start from a recording (`motion_design`) when there is one, and change it
with `base`; give one written from nothing `life 1`. A movement drawn on purpose (`style anime`) need not score.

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
- `problems`: `beyond_joint`, `through_body`, `lost_grip`, `out_of_reach`, `skips` (a part jumps between two pictures), `edge_off`, `too_fast`, `in_the_floor`,
  `jolt` (the whole body changes speed at once), `floating` (does not fall at the speed of gravity), `hovering`,
  `sliding_feet`, `off_balance`, `shaking`, `pop`, `dead_parts` (parts
  that never move), `robotic` (everything peaks at once), `loop_seam`,
  `doesnt_fit`. The limits come from recordings of real people. Under
  `style anime` also `soft_hit`, `no_windup`, `no_hold`, `small_pose`.
- `facts`: length, travel, top speeds, turns, somersaults, airtime, jump
  height, steps, share of time on one foot, repeats a second.
- `heights`: hips, hands and feet over the floor at the end of every
  stretch: a standing foot is at 0.
- `timeline`: stretch by stretch, what moves where and how fast, and how
  the body stands at the end.
- `held`: what is in the hands: where it points, its tip, how it cuts.
- `figures`: the key moments as text, from the side and the front: `O`
  head, `*` what it holds, `#` trunk, `l`/`r` left and right limbs, `L`/`R` hands, `=` floor.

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
- A thing held in two hands: `hold` it, put that hand at a place, `grip`
  it with the other.

## Drawn fights: `style anime`

Drawn fights are not fast copies of real ones. They are a few strong
poses, held long, with almost nothing between them:

    // A drawn straight: coiled far back, held, across in a blink, frozen.
    body human height=1.75
    style anime
    pose ready: hips turn=35 bend=6; spine bend=10 twist=-8; chest bend=6 twist=-8; head twist=-16 bend=-10; hand_l at=0.48,1.26,-0.26; hand_r at=0.16,1.05,0.16; foot_l at=0.40,0,-0.24; foot_r at=-0.42,0,0.20
    pose coil: hips turn=60 bend=4; spine bend=4 twist=18; chest twist=24; head twist=-70; arm_r swing=-50 spread=40; elbow_r bend=115; arm_l swing=70; elbow_l bend=40; foot_l at=0.34,0,-0.10; foot_r at=-0.46,0,0.14
    pose blow: hips turn=-38 bend=16; spine bend=10 twist=-16; chest twist=-20; head twist=58 bend=-14; hand_r at=0.85,1.3,0.1; arm_l swing=-50 spread=30; elbow_l bend=110; foot_l at=0.55,0,0.10; foot_r at=-0.75,0.04,-0.10
    at 0 ready: hips up=-0.20
    at 0.16 coil snap: hips up=-0.26 fwd=-0.10
    at 0.34 coil stop: hips up=-0.28 fwd=-0.12
    at 0.40 blow snap: hips up=-0.30 fwd=0.45
    at 0.60 blow stop: hips up=-0.31 fwd=0.48
    at 0.85 ready stop: hips up=-0.20 fwd=0.40
    event 0.34-0.42 trail hand_r
    event 0.40 heavy_hit hand_r

- `style anime` drops what only holds for real people (gravity, top
  speed, balance, hard stops) and checks each `hit`, `heavy_hit` and
  `launch` event as a drawn blow: is it announced (`no_windup`), does it
  cross fast enough (`soft_hit`), is the pose held when it lands
  (`no_hold`), is the shape big enough to read (`small_pose`)? A `dash` or
  `skid` event says that the feet are meant to slide.
- Wind up big and hold it for 0.1-0.25 s; cross in 0.05-0.08 s (three pictures at 60 a second); hold the
  hit for 0.1-0.2 s with the hips creeping 2-4 cm; then come back softly.
- One line through the whole body: a C when coiled, straight or the
  opposite C when it lands. The back leg in line with the trunk, limbs
  away from the body, the head on the enemy.
- `freeze` at the hit gives both fighters the same stop; a game can do it
  from the `clip_event` with `game.play_speed` instead. `tempo` slows the
  top of a leap.
- Start and end attacks in one shared stance so that they chain. The
  ready anime moves all use the stance above (`fight_stance`).
- `edge_off` and `sliding_feet` stay quiet when nothing cuts and when a
  `dash` or `skid` says the feet slide. Call a blade that passes through
  without a stop `cut`: it is not judged as a blow.
- `step 12` gives the look of drawings held for two pictures each. Leave
  it out for smooth movement between the held poses.
- Loops: make the last beat lead back into the first; do not repeat the
  first pose at the end unless you want it held.

## Two fighters

`motion_together` plays two to six movements on one clock, each from its
own place (`at`, metres; `face`, degrees to the right: 180 looks back), and
says which blows land and who goes through whom. A hand or foot may be put
on another's body by name:

    at 0.40 blow snap: hand_r on=b.head              // the fist reaches the skin
    at 0.40 blow snap: hand_r on=b.chest+0,0.1,0     // exactly there: + forward,up,right in the scene
    pose lock: sword aim_on=b.neck@1.2               // in a pose, say when (seconds of this text)

- `b.sword` is the tip of what b holds, `b.sword*0.5` halfway from its fist
  (a parry). The answer has each text with the
  numbers worked out, so a fighter can be played alone.
- A reaction starts on the second of the blow, and the body moves away
  from it. Give the freezes to both (`shared: "freeze 0.42 0.1"`) a
  hair after the hit, 0.02-0.03 s, so that the one who is hit is already
  bent in the still picture.
- Times are written as if nothing froze: "0.42" is the same moment in every text with
  the same `shared` lines.
- In a turned pose (`face` 180) `fwd` still goes the way that fighter
  looks: b's `fwd=-1` moves it away from a.
