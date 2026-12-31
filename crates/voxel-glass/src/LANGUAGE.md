# Glass: game screens as text

A screen is one text: what is on it, how it is laid out, how it moves and
where a click goes. A look says how every kind of thing is drawn, so the same
screen can be dark fantasy, cyberpunk or a comic by changing one line. Sizes
are pixels of a screen 1080 high; the screen is scaled to any window.

```
glass pause "A pause menu"
look ember
menu
preview place="Flooded crypt"

veil
page main
  panel at=center w=560 enter=grow,0.18
    heading "Paused"
    small "{place}"
    rule
    button resume "Resume" icon=play .primary first key="Esc"
    button "Leave game" icon=sign-out .danger go=leave
page leave
  panel at=center w=640
    heading "Leave the game?"
    row gap=12
      button "Stay" go=back first grow=1
      button leave "Leave" .danger grow=1
```

## Lines

- The first line is `glass NAME "what it is"`. Then, in any order:
  `look NAME`; `hud` (over the game, the player keeps playing) or `menu`
  (takes the pointer and the keys; arrow keys move the focus, Enter clicks);
  a `hud` takes them too while a button marked `first` shows ("Play again"
  when a round is over);
  `margin 48` (room at the edges); `color NAME #rrggbb` (a new colour, or
  another value for one of the look's, for example `color accent #39e6ff`);
  `style ...` (see below); `preview name=value ...` (example values for
  pictures, never used in a game; lists and tables are JSON).
- Every other line is a thing: `KIND [ID] ["TEXT"] [ICON or NAME] [.CLASS ...]
  [name=value ...] [first count click]`. What is indented under it is inside
  it. `//` starts a comment.
- `page NAME` starts a page: one page shows at a time, things before the
  first page always show.

## Kinds

| Kind | What it is |
|---|---|
| `col` `row` | things under or beside each other: `gap`, `across` (start, middle, end, fill), `along` (start, middle, end, apart) |
| `grid` | rows of `cols=4` |
| `stack` | things over each other |
| `panel` `card` `plate` | boxes with a ground: a window, a part of one, a small strip for a HUD |
| `veil` | darkens the whole screen behind a menu |
| `shape` | a plain shape for decoration |
| `text` `title` `heading` `label` `number` `small` `quote` | text in the look's styles |
| `bar` `ring` | `value=health max=max_health`; `pieces=10` cuts it up; `back=yes` fills from the right; what was just lost stays a moment (`ghost`) |
| `button` `tab` | click it; may hold other things instead of text |
| `toggle` `slider` `choice` | change a value: `value=music min=0 max=100 step=5`, `options="Low\|High"` |
| `input` | the player types: `hint="Name" letters=20` |
| `slot` | an item: `value=NAME` holds `{"icon":"sword","count":3,"color":"#b98cff","cooldown":0.4,"cooldown_until":T,"cooldown_for":S,"left":0.8,"dim":true,"on":true,"tip":"Title\nmore"}` |
| `icon` | `icon heart`: one of 1,205 icons |
| `picture` | an item, prefab or picture of the game by name |
| `canvas` | `canvas map`: a picture a script paints cell by cell for this player (`game.canvas`, `game.paint`): maps that fill in, minimaps, graphs; better than a long `each=` list, which shows only 200 |
| `key` `rule` `space` | a key cap, a dividing line, room |

## Values

- `"{health}"` puts a value in a text. `{gold:,}` 12,400; `{gain:+}` +5;
  `{share:%}` 0.4 as 40%; `{x:0.0}` one decimal; `{n:00}` two digits;
  `{t:clock}` 1:05; `{n:short}` 12.4K; `{n:roman}` XII. `{it.name}` reads a
  table. `count` makes a number run to its new value.
- `<gold>40</>` gives some words a colour of the look, or `<#ff5e6e>`: "Deals
  <bad>12</> damage". One or two a text, for what must not be missed.
- `if=gold>=10&!dead`, `on=...` (picked out), `off=...` (cannot be used).
  Compare with `= != < > <= >=`; join with `&` and `|`.
- `each=items` repeats a thing for every entry: inside, `{it.name}` and
  `{i}` (from 1); `as=quest` renames `it`. Copies have ids `item.1`, `item.2`.
  A script sends the list as a table: `game.ui_set(p, "items", {{name = "Salt",
  price = 4}, {name = "Wool", price = 9}})`; the first 200 entries show.
- `set=tab:stats` sets a value on this screen only when clicked; a `tab`
  whose `set` holds is `on`, and a row of tabs starts on its first. `go=PAGE` and `go=back` change the page. A click
  is told to the game as well, by id; one written without an id goes by its
  words: "New game" is `new_game`. Two things may share an id when they never
  show together: on different pages, or each under its own `if`
  (`button play "Continue" if=saved` and `button play "Play" if=!saved`).

## Where and how large

- A thing right on the screen or in a `stack` is pinned: `at=top_left top
  top_right left center right bottom_left bottom bottom_right`, moved by `x=`
  and `y=`. Anything with `at` inside a box is pinned to that box. In a row,
  column or grid `x=` and `y=` nudge one thing and leave the others alone.
  Both also take a value: `icon skull each=near at=center x={it.x} y={it.y}`
  puts marks on a map, `x={mark}` a line on a bar.
- `w` and `h`: units, `50%` or `full`; `min_w max_w min_h`; each also takes a
  value: `bar value=life max=max_life w={life_width}`, `h={it.share}%`. `grow=1` takes
  the room that is left; `pad=20` or `pad=ACROSS,DOWN` or four sides.
- `follow` hangs a thing on the pointer, over all others: it takes no room
  and clicks go through it. `slot held value=held w=74 h=74 follow` is the
  stack a player carries: it shows only while `held` holds an item, and with
  a controller it hangs on what has the focus.

## Motion

- `enter=fade rise fall left right grow pop drop wipe unfold type`, with
  seconds: `enter=rise,0.3`; `leave=` the same; `delay=0.2`; `stagger=0.05`
  on a box brings its children in one after another.
- `loop=pulse blink bob spin shake sway`; `react=health,shake` (or `punch`,
  `flash`) when a value changes.

## Look

`style KIND name=value ...`, `style .CLASS ...`, `style KIND.CLASS ...`, each
also for a state: `style button:focus ...` (`on`, `focus`, `press`, `off`).
The same settings can stand on a thing itself. Text and slots that stand right
on the world, not on a panel, also have the class `open`.

| Setting | Meaning |
|---|---|
| `fill=` `color=` | a paint: `#101820`, `accent`, `accent/40` (40% there), `a>b` (fading down), `a>b@0.3>c`, with `:right :diag :90 :round`; `{it.color}` from a value |
| `font size track lead upper text` | letters: font, height, spacing (0.1), line height, capitals, side |
| `readable=no` | letters keep their exact colour; without it a colour that does not read on its box gets darker or lighter, just enough |
| `outline=4,black` `drop=0,3,8,black/60` `halo=12,accent/50` | round the letters: line, shadow, glow |
| `corner=round,12` | or `cut,14` `notch,10` `point,16`, only some: `cut,20,tr,bl`; `pill ellipse diamond square` |
| `line=2,edge>clear` `double=1,6,gold` `inner=20,black/40` | edge, second edge, light from the edge inwards |
| `shadow=0,12,30,black/50` `glow=16,accent/40` | shadow (soft 0 is hard), light around |
| `stripe=left,6,accent` `brackets=20,3,white` `studs=10,gold,corners` | a band on a side, corner marks, small diamonds |
| `pattern=scan,4,black/20` | `stripes dots grid scan noise hexes paper halftone shine brush checks rays` |
| `lean=-12` `turn=-4` `rough=6` | slanted, turned, torn edges |
| `frost=0.6` `opacity=0.5` `scale=1.05` `shift=0,4` `ease=0.12` | glass, see-through, size and place, seconds between states |
| `shadow=none` | `none` takes a setting of the look away again |
| `full ghost pieces piece_gap thick` | bars and rings |
| `icon_size icon_color` | icons |

Fonts (`font=`), and a game's own by file name (`assets/fonts/NAME.ttf`):
plain `barlow barlow-bold condensed condensed-bold condensed-slant alegreya`;
technical `rajdhani rajdhani-bold chakra chakra-bold orbitron tech-mono`;
loud `bebas anton oswald teko russo bangers lilita fredoka`; old `cinzel
marcellus garamond uncial almendra kreon`; pixels `pixelify silkscreen
press-start vt323`.

Classes every look knows: `.primary` (one per screen), `.quiet`, `.danger`,
`.good .bad .gold .accent .faint`, `.health .mana .stamina .shield .xp` for
bars. Colours every look has: `ink faint deep pane edge accent accent2 gold
good bad health mana stamina shield xp`.

A look of your own: `look NAME from ember "what it is like"`, then `color` and
`style` lines.

## What makes a screen good

1. One thing is the most important: the largest or the brightest. Give one
   button `.primary` and make it `first`.
2. A HUD leaves the middle free. Put what is looked at together in one
   corner, and show things only when they matter (`if=breath<100`).
3. Say it in few words. A button is a verb: "Equip", not "OK".
4. Never only by colour: add an icon, a word or a number.
5. Text of 20 units or more; 24 for what must be read in a fight.
6. Everything can be reached with the arrow keys, and Esc goes back.
7. Movement is short (0.1 to 0.3 s) and says something: a hit shakes the bar.
8. Ask twice before something is lost, and offer the safe answer first.
9. Leave room: text gets a third longer in other languages.
10. Keep one look. Change its colours rather than styling each thing.

`glass_save` and `glass_preview` tell which of these a screen breaks.
