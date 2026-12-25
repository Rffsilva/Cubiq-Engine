# Real animals in Clay

    model statue "a tiger on its hind legs on a plinth"
    output smooth
    color stone #6d7178 surface=marble rough=0.3
    animal tiger tall=1.5 pose=upright at=0,0.15,0
    part plinth
      cyl r=0.4 height=0.15 base color=stone

`animal KIND` puts a real animal's body into the model: a true shape with
fur, eyes, nose and hooves, whose joints are parts. It is never sculpted.
Use it for every animal, natural, toy or carved, and change it with words.
One animal in a model; more stand in blocks of their own:
`figure calf at=1,0,0` / `animal cow height=0.7` / `end`.

- Size, one of: `height=` metres from the ground to the back over the
  forelegs, `tall=` to the top of all of it as it is posed, `long=` from tail
  to nose. Left out, that of a real one.
- `pose=stand walk run sit ...` (not every kind can do all of them), `at=` `turn=` as for a part.
- `coat=NAME` takes a `color` of yours for its fur, or without one a tone:
  black brown chestnut golden cream white grey blue. `marks=0` leaves out the
  stripes and patches, `collar=NAME` puts on a collar (the part `collar`).
- The proportions below: 1 is as this kind has it. So `horse leg=0.6
  head=1.4 eye=3` is a toy, `turtle neck=4 bulk=1,0.5` has a long neck and a
  flat shell.
- `look=` turns the eyes: 0 ahead, 90 to the sides. `pupil=1.1,0.3` how tall
  and how wide.

## Kinds

ALL_KINDS

What is not here is made from the nearest: `animal wolf leg=1.1 ear=1.4`.
A kind of your own, with colours and marks:

    def hyena like=wolf leg=1.05 neck=1.15 bulk=1.05,0.95
      color coat #a08a62 surface=fur length=0.01 lie=0.97 spots=#3a2c20 every=0.05 amount=0.3
      on tail3
        paint ball at=0.05,0.08,0 size=0.12 color=dark
    end
    animal hyena

First its colours, then `on JOINT ...` with shapes on that joint. Their
places are those of the body at rest, one unit long from tail to nose, feet
at 0; of a leg, the right one's. After a line `marks` come those that
`marks=0` leaves out. `like=` names a kind, `base=` a body: ALL_BASES.

## Poses

ALL_POSES

A pose a kind has no joints for is refused, with those it can do. After it
`turn_JOINT=up,right,roll` turns any joint further, in degrees, and the skin
bends with it (`_r` or `_l` for one side):

    animal german_shepherd turn_tail=50 turn_tail2=25,20 turn_jaw=-20
    animal labrador coat=black pose=sit turn_head=10,25 collar=#8a5a30

Up and right are where the joint's end goes, so `turn_jaw=-20` opens a mouth.
`pose head bend=-20` turns whole parts later, for moves.

## Proportions

ALL_SETTINGS

## Joints and colours

Trunk `hips spine chest neck` (`neck2` on long ones) `head nose eye ear`,
`tail tail2 tail3`; forelegs `arm elbow hand fingers`, hind legs `leg knee
foot toe`, both `_r` and `_l`; `jaw` on dogs, wolves, pigs and crocodiles only, the
mouths of the others are closed and cannot open. Others have joints of
their own: `flipper flipper2 paddle` a sea turtle, `fin` sharks, whales and
fish, `claw claw2 walker` to `walker4` a crab, `front side flank rear` (each
with a second, `front2`) and `mantle` an octopus, `haunch shin arm hand` a
frog. Fins are parts named `fins`; their skin and rays have the colours
`fin` and `ray`; a sea turtle's `shell` has `shell` and `plate`. Put things on them
(`part saddle on spine at=0,0.2,0`), or paint them after `to head` in metres.

A `color` of yours with one of these names replaces the kind's: `coat light
dark mane horn nose hoof eye pupil lid`, and those of its marks (`patch
stripe shell`).

Numbers to size things with: `animal_long animal_back animal_tall`, and
`neck_wide neck_deep`, half the neck.
