# A real person in Clay

    model guard "a guard with a helmet"
    output smooth
    person woman athletic age=30 height=1.68 nose_width=-0.3
    color steel #9aa2ad rough=0.35 metal=0.9
    part helmet on head at=0,crown_up,0
      ball at=-0.005,-0.055,0 size=0.225,0.15,0.18 color=steel

`person` stands for a whole body with a face, hands and joints. It is
never sculpted: it starts from one real human base that everybody shares.
After `man` or `woman` come any of:

- `slim` `athletic` `strong` `heavy` `young` `old`
- a face: `smile` `frown` `laugh` `shout`, or `smile=-1..1` and
  `mouth_open=0..1`; calm when nothing is said
- `soft=0..1`: small chin, jaw and nose, full lips, high brows. A woman has 1
  and a man 0 when nothing is said
- `heels=0..0.12` (metres): stands on raised heels; `wear heels` and other
  shoes with `high=` do it by themselves
- `bust`: only head, neck and shoulders, on a flat closed end
- `age=18..90`, `height=1.3..2.3` (metres), `muscle=0..1`, `weight=0..1`,
  `proportions=0..1` (0.5 is average), `female=0..1`
- `african=0..1 asian=0..1 european=0..1`: how much of the face and build
  comes from where; left out, an even mix
- any change below, -1 to 1 (0 leaves it). Stay within 0.6 for a face
  people believe, and change a few things rather than many.

The body is measured against real adults. One they do not have (hands,
head or limbs of a wrong size, folded skin) is refused with the measure
that is off; the word `unreal` lets it through when it is meant.

The colours `skin`, `suit` (it always wears one, to the neck and wrists)
and `eyes` are yours to set. `raise`, `dent` and `paint` after `to chest`
work the body itself: a scar, war paint. `paint` colours only the piece of
the body it stands under: after `to elbow_r` the right forearm. `cut`, `keep` and `blend` do not:
put those shapes in parts of their own. `bare hand_l` takes a piece off and
keeps its joint, `drop leg` takes off all below too (then add a hook, a
horse's body, a tail).

Parts it brings: hips spine chest neck head jaw, and with _l or _r: eye
collar arm arm_twist elbow elbow_twist hand, thumb thumb2 thumb3 (also
index, middle, ring, little), leg knee foot toe. They are Kata's joints, so
its movements fit. The head's joint is where the skull sits on the neck.

Numbers to place things with, metres from the part's joint: on the head
`chin_up` `crown_up` `eye_up` `eye_front` `eye_side`, `head_size` (chin to
crown); on the chest `chest_up` `chest_front` `chest_back`; `shoulder`
(middle to shoulder), `hip_side`, `leg_long`, `body_unit`, `arm_thick`.

`part shirt on chest cling` bends with the body under it, as cloth does;
without `cling` a part is stiff, as armour is. Cloth
that would lie in the body is moved out over the skin in faces, a later
part over an earlier one; for `output voxels` leave 1 to 2 cm yourself.
Give `surface=cloth` a small bump: `size=0.02 depth=0.0008`.

Everyday names: SHORT_NAMES.

Everything that can be changed, by place (`+` only goes from 0 to 1):

ALL_CHANGES
