# Built-in recordings

Real recordings that the engine's built-in sounds (`step`, `land`, `dig`...)
play by default. They come from two packs by Kenney (www.kenney.nl), both
released under CC0 1.0 (public domain, no credit needed):

- Impact Sounds (`footstep_*_00N`, `impact_*`), via
  https://github.com/Boyquotes/kenney-impact-sounds-for-godot
- RPG Audio (`footstep_N`, `cloth_N`, `handle_coins*`), via
  https://github.com/Boyquotes/kenney-rpg-audio-for-godot

The files are unchanged. `src/recorded.rs` says which sound and surface
plays which files. A game replaces any of them with its own recordings
(see `voxel-api/src/sounds.rs`).
