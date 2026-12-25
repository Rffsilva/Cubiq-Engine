//! Movements that come with the language: use them as they are, start from
//! one with `base NAME`, or read them to see how a move is written.
//!
//! Those whose text is long tracks were copied by the matcher from the CMU motion capture database
//! (mocap.cs.cmu.edu, made with funding from NSF EIA-0196217): free to use
//! in products, but not to be sold as motion data. The others say
//! "written by hand"; some of those start from a recording (`base cmu/...`).

/// Name, what it is, source.
pub const MOVES: &[(&str, &str, &str)] = &[
    (
        "idle",
        "Standing, shifting the weight a little; a loop",
        include_str!("moves/idle.kata"),
    ),
    ("walk", "A relaxed walk at 1.3 m/s; a loop", include_str!("moves/walk.kata")),
    ("run", "A run at 3.2 m/s; a loop", include_str!("moves/run.kata")),
    ("walk_back", "Walking backward; a loop", include_str!("moves/walk_back.kata")),
    (
        "sidestep",
        "Stepping to the right, facing forward; a loop",
        include_str!("moves/sidestep.kata"),
    ),
    ("sneak", "Sneaking with exaggerated steps; a loop", include_str!("moves/sneak.kata")),
    ("march", "Marching with high knees; a loop", include_str!("moves/march.kata")),
    ("limp", "Walking with a hurt leg; a loop", include_str!("moves/limp.kata")),
    ("crawl", "Crawling on hands and knees; a loop", include_str!("moves/crawl.kata")),
    ("jump", "A high jump on the spot", include_str!("moves/jump.kata")),
    ("long_jump", "A jump forward", include_str!("moves/long_jump.kata")),
    (
        "cheer",
        "Both fists up with a small jump. Written by hand",
        include_str!("moves/cheer.kata"),
    ),
    (
        "fall",
        "In the air, coming down: legs tread, arms out for balance. Written by hand; a loop",
        include_str!("moves/fall.kata"),
    ),
    (
        "fall_down",
        "Trips: the feet are pulled away, a fall on the back",
        include_str!("moves/fall_down.kata"),
    ),
    (
        "kick",
        "A front kick with the right foot, from a stance",
        include_str!("moves/kick.kata"),
    ),
    (
        "front_kick",
        "A right front kick from a guard, written by hand",
        include_str!("moves/front_kick.kata"),
    ),
    (
        "roundhouse",
        "A karate roundhouse kick to the head (mawashi geri)",
        include_str!("moves/roundhouse.kata"),
    ),
    ("jump_kick", "A jumping, spinning kick", include_str!("moves/jump_kick.kata")),
    (
        "ball_kick",
        "A run-up and a kick of a ball on the ground",
        include_str!("moves/ball_kick.kata"),
    ),
    (
        "punch",
        "A boxing combination: two punches, left and right",
        include_str!("moves/punch.kata"),
    ),
    ("punches", "A flurry of punches", include_str!("moves/punches.kata")),
    ("slash", "Sword swings with the right hand", include_str!("moves/slash.kata")),
    ("throw", "A baseball pitch", include_str!("moves/throw.kata")),
    ("wave", "A small wave with the right hand", include_str!("moves/wave.kata")),
    ("bow", "A bow from the waist. Written by hand", include_str!("moves/bow.kata")),
    (
        "pick_up",
        "Bending to pick something up from the floor",
        include_str!("moves/pick_up.kata"),
    ),
    ("dance", "Salsa steps with a turn", include_str!("moves/dance.kata")),
    (
        "charleston",
        "Charleston steps, a swing dance",
        include_str!("moves/charleston.kata"),
    ),
    ("jumping_jacks", "Jumping jacks; a loop", include_str!("moves/jumping_jacks.kata")),
    ("cartwheel", "A cartwheel to the right", include_str!("moves/cartwheel.kata")),
    ("backflip", "A standing backflip", include_str!("moves/backflip.kata")),
    (
        "back_somersault",
        "A standing backflip, written by hand: read it to see how a flip is made",
        include_str!("moves/back_somersault.kata"),
    ),
    ("front_flip", "A front flip", include_str!("moves/front_flip.kata")),
    (
        "axe_kick",
        "A right axe kick, the straight leg swung up high and dropped heel first",
        include_str!("moves/axe_kick.kata"),
    ),
    (
        "block_counter",
        "Karate rising block with the left arm (age uke) stepping in, then a right reverse punch",
        include_str!("moves/block_counter.kata"),
    ),
    (
        "jab_cross_hook",
        "A boxer's jab, cross and left hook, stepping in and out",
        include_str!("moves/jab_cross_hook.kata"),
    ),
    (
        "knee_strike",
        "Both hands reach up, take hold and pull down while the right knee drives up into them",
        include_str!("moves/knee_strike.kata"),
    ),
    (
        "low_sweep",
        "A kung fu front sweep (qian sao tui), low on the bent left leg while the straight right leg circles once along the floor",
        include_str!("moves/low_sweep.kata"),
    ),
    (
        "side_kick",
        "A right side kick (yoko geri) to the front",
        include_str!("moves/side_kick.kata"),
    ),
    (
        "spinning_back_kick",
        "A spinning back kick with the right foot, turning right all the way round",
        include_str!("moves/spinning_back_kick.kata"),
    ),
    (
        "sword_cut",
        "A two-handed sword cut from overhead with a step forward (kendo shomen)",
        include_str!("moves/sword_cut.kata"),
    ),
    (
        "sword_slash",
        "A one-handed sword slash from the right across to the left, stepping in",
        include_str!("moves/sword_slash.kata"),
    ),
    (
        "sword_thrust",
        "A lunge with the sword point first, one-handed",
        include_str!("moves/sword_thrust.kata"),
    ),
    (
        "staff_strike",
        "A long staff in both hands comes over from the back and strikes down in front",
        include_str!("moves/staff_strike.kata"),
    ),
    (
        "tai_chi_mane",
        "Tai chi opening (arms float up, open, press down), then hold the ball, step out and part the wild horse's mane to the left",
        include_str!("moves/tai_chi_mane.kata"),
    ),
    (
        "uppercut",
        "A right uppercut: the hand drops out beside the hip, then legs, hips and arm rise together",
        include_str!("moves/uppercut.kata"),
    ),
    (
        "bat_swing",
        "A right-handed baseball swing (home plate in front, the pitcher to the left)",
        include_str!("moves/bat_swing.kata"),
    ),
    (
        "breaststroke",
        "One cycle lying prone as in the water (glide, pull, breathe, frog kick); a loop",
        include_str!("moves/breaststroke.kata"),
    ),
    (
        "dribble",
        "Walking forward while bouncing a basketball with the right hand, one bounce to a stride; a loop",
        include_str!("moves/dribble.kata"),
    ),
    (
        "golf_swing",
        "Drives a golf ball: a right-handed full golf swing (the ball in front, the target to the left)",
        include_str!("moves/golf_swing.kata"),
    ),
    (
        "jump_shot",
        "A gather step into a right-handed basketball jump shot",
        include_str!("moves/jump_shot.kata"),
    ),
    (
        "pitch",
        "A baseball pitch, right-handed, with a leg lift and a stride, thrown forward",
        include_str!("moves/pitch.kata"),
    ),
    (
        "soccer_kick",
        "A short curved run-up and a right instep kick of a ball on the ground",
        include_str!("moves/soccer_kick.kata"),
    ),
    (
        "sprint",
        "A fast run at 5 m/s, one stride (two steps); a loop",
        include_str!("moves/sprint.kata"),
    ),
    (
        "squat",
        "One deep bodyweight squat, hands loose in front for balance",
        include_str!("moves/squat.kata"),
    ),
    (
        "back_handspring",
        "Gymnastics tumbling, a back handspring: sit back, throw the arms, jump back onto the hands, snap the feet down",
        include_str!("moves/back_handspring.kata"),
    ),
    (
        "forward_roll",
        "Squat, hands down, push off, tuck the chin, roll over the back and stand up",
        include_str!("moves/forward_roll.kata"),
    ),
    (
        "front_tuck",
        "A standing front somersault in a tuck",
        include_str!("moves/front_tuck.kata"),
    ),
    (
        "full_twist_jump",
        "Jump up and turn once round to the right with a straight body",
        include_str!("moves/full_twist_jump.kata"),
    ),
    (
        "handstand",
        "Step in, kick up to a handstand, hold it, come down one foot after the other",
        include_str!("moves/handstand.kata"),
    ),
    (
        "jump_over",
        "Run up, jump over a knee-high thing with both knees pulled up, land and run on",
        include_str!("moves/jump_over.kata"),
    ),
    (
        "scale",
        "Stand on the left leg, tip forward with the right leg up behind and the arms out, hold, come back",
        include_str!("moves/scale.kata"),
    ),
    (
        "split_leap",
        "Ballet: a running step, then a big leap in a split off the left foot, and run out",
        include_str!("moves/split_leap.kata"),
    ),
    (
        "tuck_jump",
        "Jump straight up, pull the knees to the chest, land softly",
        include_str!("moves/tuck_jump.kata"),
    ),
    (
        "salsa",
        "The basic step on the spot, left forward and right back, eight counts",
        include_str!("moves/salsa.kata"),
    ),
    (
        "moonwalk",
        "Gliding backward, one foot flat and sliding, the other up on its toes",
        include_str!("moves/moonwalk.kata"),
    ),
    (
        "pirouette",
        "Ballet pirouette: a double turn to the right on the left leg from fourth position",
        include_str!("moves/pirouette.kata"),
    ),
    (
        "twist",
        "The sixties twist, both feet grinding on the balls while hips and shoulders turn against each other",
        include_str!("moves/twist.kata"),
    ),
    (
        "egyptian",
        "Walking like an Egyptian, body side on, one flat hand ahead and one behind",
        include_str!("moves/egyptian.kata"),
    ),
    (
        "toprock",
        "The breaker's Indian step, a foot crosses in front as the arms fly open, then a bounce home, both sides",
        include_str!("moves/toprock.kata"),
    ),
    (
        "indian",
        "A Bharatanatyam adavu, half sitting with the knees out, stamps, a raised foot, and the heel and arm stretched to one side and then the other",
        include_str!("moves/indian.kata"),
    ),
    (
        "macarena",
        "Arms out, palms over, hands to shoulders, head, hips and seat, then the hips roll",
        include_str!("moves/macarena.kata"),
    ),
    (
        "chicken_dance",
        "Four beaks, four wing flaps, four tail wiggles going down, four claps",
        include_str!("moves/chicken_dance.kata"),
    ),
    (
        "chop",
        "Swings a two-handed axe or a sledgehammer, splits wood, down through the middle; a loop",
        include_str!("moves/chop.kata"),
    ),
    (
        "climb_ladder",
        "Up a ladder with rungs 0.3 m apart, hand and foot of a side together; a loop",
        include_str!("moves/climb_ladder.kata"),
    ),
    (
        "death_fall",
        "Hit in the belly, the knees give way, down on them, then flat on the face",
        include_str!("moves/death_fall.kata"),
    ),
    (
        "drink",
        "Lifts a flask in the right hand, takes a sip with the head back, lowers it",
        include_str!("moves/drink.kata"),
    ),
    (
        "old_walk",
        "An old person's walk, bent forward, short quick shuffles at 0.4 m/s; a loop",
        include_str!("moves/old_walk.kata"),
    ),
    (
        "push_box",
        "Pushes a heavy box, furniture, a cart or a car: leans low into it and drives it along at 0.5 m/s; a loop",
        include_str!("moves/push_box.kata"),
    ),
    (
        "sad_walk",
        "A slow, heavy walk with the head hanging and the arms loose, 0.7 m/s; a loop",
        include_str!("moves/sad_walk.kata"),
    ),
    (
        "sit_stand",
        "Sits down on a chair (seat 0.45 m), rests a moment, stands up",
        include_str!("moves/sit_stand.kata"),
    ),
    (
        "dog_walk",
        "A dog walks, hind foot then the front foot of the same side; a loop",
        include_str!("moves/dog_walk.kata"),
    ),
    (
        "dog_trot",
        "A dog trots, diagonal feet together with a moment in the air; a loop",
        include_str!("moves/dog_trot.kata"),
    ),
    (
        "dog_gallop",
        "A dog gallops, back bending and stretching, in the air twice each stride; a loop",
        include_str!("moves/dog_gallop.kata"),
    ),
    (
        "dog_sit",
        "A dog sits down from standing and waits, tail wagging",
        include_str!("moves/dog_sit.kata"),
    ),
    (
        "dog_jump",
        "A dog leaps forward from standing over something low and lands front feet first",
        include_str!("moves/dog_jump.kata"),
    ),
    (
        "bird_fly",
        "A gull-sized bird flaps along in level flight, the wing tips a quarter beat behind the shoulders; a loop",
        include_str!("moves/bird_fly.kata"),
    ),
    (
        "snake_slither",
        "A 1.4 m snake slithers; one wave runs from head to tail and the body follows its own track; a loop",
        include_str!("moves/snake_slither.kata"),
    ),
    (
        "insect_walk",
        "A six-legged giant ant in a tripod walk: front and back legs of one side step with the middle leg of the other; a loop",
        include_str!("moves/insect_walk.kata"),
    ),
    (
        "fight_stance",
        "A drawn fighter's low stance, bobbing on the balls of the feet; a loop",
        include_str!("moves/fight_stance.kata"),
    ),
    (
        "heavy_punch",
        "Anime: coils far back, lunges and drives one straight punch to full stretch",
        include_str!("moves/heavy_punch.kata"),
    ),
    (
        "punch_barrage",
        "Anime: eight alternating punches in 0.8 s from a planted stance; a loop",
        include_str!("moves/punch_barrage.kata"),
    ),
    (
        "light_combo",
        "Anime: jab, cross and a spinning backfist",
        include_str!("moves/light_combo.kata"),
    ),
    (
        "rising_kick",
        "Anime launcher: drops low, then kicks straight up past the head",
        include_str!("moves/rising_kick.kata"),
    ),
    (
        "spin_heel_kick",
        "Anime: a full turn into a heel kick at head height",
        include_str!("moves/spin_heel_kick.kata"),
    ),
    (
        "elbow_dash",
        "Anime: crosses 2.5 m in a blink and drives the elbow in",
        include_str!("moves/elbow_dash.kata"),
    ),
    (
        "dash_in",
        "Anime: a burst 4 m forward, level with the ground, then a braking skid",
        include_str!("moves/dash_in.kata"),
    ),
    (
        "side_step",
        "Anime: a vanishing dodge 1.2 m to the right",
        include_str!("moves/side_step.kata"),
    ),
    (
        "back_flip_away",
        "Anime: springs 3 m back over the hands into the stance",
        include_str!("moves/back_flip_away.kata"),
    ),
    (
        "speed_run",
        "Anime: runs at 8.8 m/s far forward with the arms stretched back; a loop",
        include_str!("moves/speed_run.kata"),
    ),
    (
        "guard_block",
        "Anime: forearms crossed before the face, driven back by the blow",
        include_str!("moves/guard_block.kata"),
    ),
    (
        "air_slam",
        "Anime, from 3 m up: arches back, hammers both fists down, lands crouched",
        include_str!("moves/air_slam.kata"),
    ),
    (
        "air_combo",
        "Anime, floating at 3 m: punch, rising knee, spinning kick",
        include_str!("moves/air_combo.kata"),
    ),
    (
        "dive_kick",
        "Anime: leaps, hangs, then drops forward behind one stretched leg",
        include_str!("moves/dive_kick.kata"),
    ),
    (
        "hero_landing",
        "Anime: falls from 4 m onto one knee and one fist, holds, rises",
        include_str!("moves/hero_landing.kata"),
    ),
    (
        "fly_idle",
        "Anime: hovers 1 m up with one knee raised; a loop",
        include_str!("moves/fly_idle.kata"),
    ),
    (
        "fly_forward",
        "Anime: flies flat with one fist ahead, 12 m/s; a loop",
        include_str!("moves/fly_forward.kata"),
    ),
    (
        "beam_charge",
        "Anime: sinks into a side stance, both hands cupped at the hip around a growing light",
        include_str!("moves/beam_charge.kata"),
    ),
    (
        "beam_charge_loop",
        "Anime: the held end of beam_charge, trembling; a loop",
        include_str!("moves/beam_charge_loop.kata"),
    ),
    (
        "beam_fire",
        "Anime, from beam_charge: both palms thrust forward, braced against the recoil",
        include_str!("moves/beam_fire.kata"),
    ),
    (
        "ball_throw",
        "Anime: gathers a ball of energy over the head and hurls it",
        include_str!("moves/ball_throw.kata"),
    ),
    (
        "palm_blast",
        "Anime: a short push with one palm at close range",
        include_str!("moves/palm_blast.kata"),
    ),
    (
        "hand_signs",
        "Anime: feet together, five crisp shapes with both hands, the last one held",
        include_str!("moves/hand_signs.kata"),
    ),
    (
        "power_up",
        "Anime: fists at the sides, heaving and trembling as the power rises; a loop",
        include_str!("moves/power_up.kata"),
    ),
    (
        "power_burst",
        "Anime: gathers small with crossed arms, then bursts open",
        include_str!("moves/power_burst.kata"),
    ),
    (
        "hit_head",
        "Anime, being hit: the head snaps back, half a step back",
        include_str!("moves/hit_head.kata"),
    ),
    (
        "hit_belly",
        "Anime, being hit: folds over the blow, feet off the floor, then recovers",
        include_str!("moves/hit_belly.kata"),
    ),
    (
        "knockback",
        "Anime, being hit: blown 4.8 m back in a flat flight, lands on hands and feet",
        include_str!("moves/knockback.kata"),
    ),
    (
        "skid_stop",
        "Anime, after knockback: slides 3 m back low with one hand dragging, looks up, rises",
        include_str!("moves/skid_stop.kata"),
    ),
    (
        "launched",
        "Anime, being hit: flung 3 m up, turning, ends falling limp in the air",
        include_str!("moves/launched.kata"),
    ),
    (
        "air_hit_down",
        "Anime, after launched: driven down onto the back, bounces, lies",
        include_str!("moves/air_hit_down.kata"),
    ),
    (
        "wall_hit",
        "Anime, being hit: thrown into a wall, flat against it, slides down to sit",
        include_str!("moves/wall_hit.kata"),
    ),
    (
        "get_up_flip",
        "Anime, after air_hit_down: springs from the back to the feet",
        include_str!("moves/get_up_flip.kata"),
    ),
    (
        "kneel_worn",
        "Anime: on one knee, a fist on the floor, breathing hard; a loop",
        include_str!("moves/kneel_worn.kata"),
    ),
    (
        "sword_stance",
        "Anime: low, the sword in both hands beside the hip; a loop",
        include_str!("moves/sword_stance.kata"),
    ),
    (
        "quick_draw",
        "Anime, from sheathe: dead still, then one drawn cut while flying 3 m past the enemy",
        include_str!("moves/quick_draw.kata"),
    ),
    (
        "sword_cross",
        "Anime: two crossing diagonal cuts on two steps",
        include_str!("moves/sword_cross.kata"),
    ),
    (
        "sword_spin",
        "Anime: a full low turn with the blade level",
        include_str!("moves/sword_spin.kata"),
    ),
    (
        "sword_overhead",
        "Anime: leaps, hangs with the sword far behind, splits straight down",
        include_str!("moves/sword_overhead.kata"),
    ),
    (
        "sword_thrust_dash",
        "Anime: coils, then shoots 2.5 m forward behind the point",
        include_str!("moves/sword_thrust_dash.kata"),
    ),
    (
        "sword_block",
        "Anime: the blade flat across the brow stops a blow, the knees give",
        include_str!("moves/sword_block.kata"),
    ),
    (
        "sword_clash",
        "Anime: pushing blade against blade, straining; a loop",
        include_str!("moves/sword_clash.kata"),
    ),
    (
        "sheathe",
        "Anime: turns the sword and slides it home at the hip, the last bit with a snap",
        include_str!("moves/sheathe.kata"),
    ),
    // Everyday things, sports and dances no recording covers.
    (
        "aerobics",
        "Aerobics: steps to the side with a knee lift and punches up; a loop. Written by hand",
        include_str!("moves/aerobics.kata"),
    ),
    (
        "aim_rifle",
        "Shoulders a rifle or paintball gun, aims and fires three shots. Written by hand",
        include_str!("moves/aim_rifle.kata"),
    ),
    (
        "axe_throw",
        "Throws an axe or knife overhand: steps in and snaps the arm forward. Written by hand",
        include_str!("moves/axe_throw.kata"),
    ),
    (
        "badminton",
        "A badminton smash: turns side on, jumps off, whips the racket over. Written by hand",
        include_str!("moves/badminton.kata"),
    ),
    (
        "belly_dance",
        "Belly dancing: circles and shakes the hips, arms floating like snakes; a loop. Written by hand",
        include_str!("moves/belly_dance.kata"),
    ),
    (
        "bounce_trampoline",
        "Bounces on a trampoline, arms circling up; a loop. Written by hand",
        include_str!("moves/bounce_trampoline.kata"),
    ),
    (
        "bowl",
        "Bowls a ball down a lane: steps, swings the arm back, slides and lets go low. Written by hand",
        include_str!("moves/bowl.kata"),
    ),
    (
        "break_board",
        "Breaks a board with a karate chop straight down. Written by hand",
        include_str!("moves/break_board.kata"),
    ),
    (
        "burpee",
        "A burpee: down, plank, back in, jump up with the arms high; a loop. Written by hand",
        include_str!("moves/burpee.kata"),
    ),
    (
        "canoe",
        "Kneels in a canoe and paddles, first on the left, then on the right; a loop. Written by hand",
        include_str!("moves/canoe.kata"),
    ),
    (
        "capoeira",
        "Capoeira, the ginga: swings low from side to side, one leg back, arm before the face; a loop. Written by hand",
        include_str!("moves/capoeira.kata"),
    ),
    (
        "check_watch",
        "Lifts the left wrist, looks at the watch, lets it sink. Written by hand",
        include_str!("moves/check_watch.kata"),
    ),
    (
        "cheerleading",
        "Cheerleading moves with sharp arms: high V, low V, T, a high kick and a clap. Written by hand",
        include_str!("moves/cheerleading.kata"),
    ),
    (
        "clap",
        "Claps the hands, applauding. Written by hand",
        include_str!("moves/clap.kata"),
    ),
    (
        "climb_rock",
        "Climbs a rock wall or a tree hand over hand, a leg pushing under each reach. Written by hand",
        include_str!("moves/climb_rock.kata"),
    ),
    (
        "climb_rope",
        "Climbs a rope hand over hand, the feet clamping it. Written by hand",
        include_str!("moves/climb_rope.kata"),
    ),
    (
        "cook",
        "Cooks at a stove: shakes the pan, tosses, turns the food. Written by hand",
        include_str!("moves/cook.kata"),
    ),
    (
        "cough",
        "Coughs three times into the fist, bending over. Written by hand",
        include_str!("moves/cough.kata"),
    ),
    (
        "crutches",
        "Walks on crutches, one foot held off the floor: crutches forward, then a swing through; a loop. Written by hand",
        include_str!("moves/crutches.kata"),
    ),
    (
        "direct_traffic",
        "Directs traffic: stops one side with a flat hand, waves the other through. Written by hand",
        include_str!("moves/direct_traffic.kata"),
    ),
    (
        "discus",
        "Throws a discus: winds back, turns once and a half, lets it fly. Written by hand",
        include_str!("moves/discus.kata"),
    ),
    (
        "drop_kick",
        "A flying drop kick: leaps and strikes with both feet, lands on the back. Written by hand",
        include_str!("moves/drop_kick.kata"),
    ),
    (
        "dunk",
        "Runs up, leaps and dunks a basketball with one hand. Written by hand",
        include_str!("moves/dunk.kata"),
    ),
    (
        "eat_table",
        "Sits at a table eating with a spoon; a loop. Written by hand",
        include_str!("moves/eat_table.kata"),
    ),
    (
        "facepalm",
        "Facepalm: drops the forehead into the hand and shakes the head. Written by hand",
        include_str!("moves/facepalm.kata"),
    ),
    (
        "fall_off_chair",
        "Sits, tips over backwards with the chair and falls on the back, arms flying. Written by hand",
        include_str!("moves/fall_off_chair.kata"),
    ),
    (
        "finger_snap",
        "Snaps the fingers to the beat, swaying. Written by hand",
        include_str!("moves/finger_snap.kata"),
    ),
    (
        "fishing",
        "Casts a fishing rod overhead and reels in. Written by hand",
        include_str!("moves/fishing.kata"),
    ),
    (
        "fist_pump",
        "Pumps a fist: yes! Pulls the elbow down hard, a knee coming up. Written by hand",
        include_str!("moves/fist_pump.kata"),
    ),
    (
        "float",
        "Floats without gravity, weightless, turning slowly, limbs drifting; a loop. Written by hand",
        include_str!("moves/float.kata"),
    ),
    (
        "fly_kite",
        "Flies a kite: looks up at it, holds the line and tugs, steps back. Written by hand",
        include_str!("moves/fly_kite.kata"),
    ),
    (
        "fold_clothes",
        "Folds a shirt on a table: over from each side, then in half. Written by hand",
        include_str!("moves/fold_clothes.kata"),
    ),
    (
        "gangnam",
        "The gangnam style horse dance: gallops on the spot, wrists crossed, then the lasso; a loop. Written by hand",
        include_str!("moves/gangnam.kata"),
    ),
    (
        "golf_putt",
        "Putts a golf ball: stands over it, swings the arms like a pendulum, watches it roll. Written by hand",
        include_str!("moves/golf_putt.kata"),
    ),
    (
        "guitar",
        "Plays the guitar standing: left hand on the neck, right hand strums. Written by hand",
        include_str!("moves/guitar.kata"),
    ),
    (
        "headbang",
        "Bangs the head to loud music, the whole back going with it, one fist up. Written by hand",
        include_str!("moves/headbang.kata"),
    ),
    (
        "headbutt",
        "Grabs hold and gives a headbutt. Written by hand",
        include_str!("moves/headbutt.kata"),
    ),
    (
        "headstand",
        "Kicks up into a headstand, holds it, comes down. Written by hand",
        include_str!("moves/headstand.kata"),
    ),
    (
        "hip_hop",
        "Hip hop dance: bounces low, shoulders and arms hitting the beat, a slide and a turn of the chest; a loop. Written by hand",
        include_str!("moves/hip_hop.kata"),
    ),
    (
        "hug",
        "Opens the arms, steps in and hugs someone, pats the back. Written by hand",
        include_str!("moves/hug.kata"),
    ),
    (
        "hula_hoop",
        "Keeps a hula hoop going round the hips; a loop. Written by hand",
        include_str!("moves/hula_hoop.kata"),
    ),
    (
        "ice_skate",
        "Ice skating: skates on ice in long gliding strokes, arms swinging across; a loop on the spot, move it at 3.6 m/s. Written by hand",
        include_str!("moves/ice_skate.kata"),
    ),
    (
        "iron",
        "Irons a shirt on a board, long strokes, moves the cloth with the other hand. Written by hand",
        include_str!("moves/iron.kata"),
    ),
    (
        "javelin",
        "Throws a spear: runs up with it by the ear, plants the foot, throws over the shoulder. Written by hand",
        include_str!("moves/javelin.kata"),
    ),
    (
        "juggle",
        "Juggles balls, the hands in turn scooping and tossing; a loop. Written by hand",
        include_str!("moves/juggle.kata"),
    ),
    (
        "keepy_up",
        "Juggles a football with the feet, keepy-uppy; a loop. Written by hand",
        include_str!("moves/keepy_up.kata"),
    ),
    (
        "lay_bricks",
        "Lays bricks: spreads mortar with a trowel, sets a brick and taps it down. Written by hand",
        include_str!("moves/lay_bricks.kata"),
    ),
    (
        "light_fire",
        "Kneels at a campfire, lights it and blows on the flame. Written by hand",
        include_str!("moves/light_fire.kata"),
    ),
    (
        "line_dance",
        "Country line dancing: grapevine to the right, then to the left, thumbs in the belt, a touch and a kick. Written by hand",
        include_str!("moves/line_dance.kata"),
    ),
    (
        "make_bed",
        "Makes a bed: bends over, pulls the sheet straight and smooths it. Written by hand",
        include_str!("moves/make_bed.kata"),
    ),
    (
        "massage",
        "Gives a massage: both hands knead someone's back in turn. Written by hand",
        include_str!("moves/massage.kata"),
    ),
    (
        "mountain_climbers",
        "Mountain climbers: hands on the floor, knees run to the chest in turn; a loop. Written by hand",
        include_str!("moves/mountain_climbers.kata"),
    ),
    (
        "open_door",
        "Opens a door: takes the handle, pushes it open and walks through. Written by hand",
        include_str!("moves/open_door.kata"),
    ),
    (
        "open_window",
        "Opens a window: grips the lower edge and pushes it up, breathes in. Written by hand",
        include_str!("moves/open_window.kata"),
    ),
    (
        "pick_apples",
        "Reaches up to pick apples from a tree and puts them in a bag on the hip. Written by hand",
        include_str!("moves/pick_apples.kata"),
    ),
    (
        "propose",
        "Kneels on one knee and proposes marriage, holding out a ring. Written by hand",
        include_str!("moves/propose.kata"),
    ),
    (
        "pull_rope",
        "Pulls a rope hand over hand, leaning back, as in a tug of war; a loop. Written by hand",
        include_str!("moves/pull_rope.kata"),
    ),
    (
        "pull_ups",
        "Pull-ups on a high bar: from hanging to the chin over the bar; a loop. Written by hand",
        include_str!("moves/pull_ups.kata"),
    ),
    (
        "push_ups",
        "Push-ups on the floor, straight as a board; a loop. Written by hand",
        include_str!("moves/push_ups.kata"),
    ),
    (
        "read_book",
        "Stands reading a book held in both hands, turns a page. Written by hand",
        include_str!("moves/read_book.kata"),
    ),
    (
        "ride_bicycle",
        "Rides a bicycle, pedalling, hands on the handlebar; a loop. Written by hand",
        include_str!("moves/ride_bicycle.kata"),
    ),
    (
        "ride_horse",
        "Rides a horse at a trot, reins in the hands; a loop. Written by hand",
        include_str!("moves/ride_horse.kata"),
    ),
    (
        "rock_paper_scissors",
        "Plays rock paper scissors: the fist beats three times on the palm, then shows. Written by hand",
        include_str!("moves/rock_paper_scissors.kata"),
    ),
    (
        "salute",
        "A soldier's salute: the right hand snaps to the brow, holds, drops. Written by hand",
        include_str!("moves/salute.kata"),
    ),
    (
        "shake_head",
        "Shakes the head: no. Written by hand",
        include_str!("moves/shake_head.kata"),
    ),
    (
        "shot_put",
        "Puts the shot: low glide back to front, the arm pushes it out from the neck. Written by hand",
        include_str!("moves/shot_put.kata"),
    ),
    (
        "shout",
        "Shouts with the hands around the mouth, body leaning into it. Written by hand",
        include_str!("moves/shout.kata"),
    ),
    (
        "sign_language",
        "Speaks sign language, the hands shaping words before the chest and face. Written by hand",
        include_str!("moves/sign_language.kata"),
    ),
    (
        "sing",
        "Sings into a microphone, the free hand reaching out with the words. Written by hand",
        include_str!("moves/sing.kata"),
    ),
    (
        "sit_ups",
        "Sit-ups on the floor with the hands at the temples; a loop. Written by hand",
        include_str!("moves/sit_ups.kata"),
    ),
    (
        "skateboard",
        "Rides a skateboard: pushes with the back foot, then stands sideways and rolls. Written by hand",
        include_str!("moves/skateboard.kata"),
    ),
    (
        "ski",
        "Skis down a slope in short turns, knees together, poles in the hands; a loop. Written by hand",
        include_str!("moves/ski.kata"),
    ),
    (
        "skim_stone",
        "Skims a flat stone over water: low sidearm throw. Written by hand",
        include_str!("moves/skim_stone.kata"),
    ),
    (
        "skip_rope",
        "Skips a rope, small quick jumps, the wrists turning it; a loop. Written by hand",
        include_str!("moves/skip_rope.kata"),
    ),
    (
        "skydive",
        "Skydiving, face down, belly to earth, arms and legs spread; a loop. Written by hand",
        include_str!("moves/skydive.kata"),
    ),
    (
        "slap",
        "Slaps someone across the face with the open right hand. Written by hand",
        include_str!("moves/slap.kata"),
    ),
    (
        "sleep",
        "Asleep on the back, breathing slowly, stirs once; a loop. Written by hand",
        include_str!("moves/sleep.kata"),
    ),
    (
        "smash_down",
        "Lifts something overhead in both hands and smashes it on the ground. Written by hand",
        include_str!("moves/smash_down.kata"),
    ),
    (
        "sneeze",
        "Draws breath in, head back, sneezes hard into the elbow. Written by hand",
        include_str!("moves/sneeze.kata"),
    ),
    (
        "speech",
        "Gives a speech, open hands beating out the points, turning to the crowd. Written by hand",
        include_str!("moves/speech.kata"),
    ),
    (
        "staff_spin",
        "Spins a staff or swings a poi in circles, in figures of eight; a loop. Written by hand",
        include_str!("moves/staff_spin.kata"),
    ),
    (
        "stilts",
        "Walks on stilts: stiff straight legs, short steps, arms out for balance; a loop. Written by hand",
        include_str!("moves/stilts.kata"),
    ),
    (
        "stir",
        "Stirs a pot with a long spoon, the other hand on the handle. Written by hand",
        include_str!("moves/stir.kata"),
    ),
    (
        "stroke_cat",
        "Squats down and strokes a cat along its back. Written by hand",
        include_str!("moves/stroke_cat.kata"),
    ),
    (
        "surf",
        "Surfing: rides a surfboard sideways, low, arms out for balance; a loop. Written by hand",
        include_str!("moves/surf.kata"),
    ),
    (
        "table_tennis",
        "Table tennis rally: quick forehand and backhand strokes on springy legs; a loop. Written by hand",
        include_str!("moves/table_tennis.kata"),
    ),
    (
        "tackle",
        "Runs in low and tackles someone round the waist to the ground. Written by hand",
        include_str!("moves/tackle.kata"),
    ),
    (
        "take_photo",
        "Lifts a camera to the eyes, takes photos, looks at the picture. Written by hand",
        include_str!("moves/take_photo.kata"),
    ),
    (
        "tango",
        "Tango: long low steps in a close hold, then a sharp turn of the head. Written by hand",
        include_str!("moves/tango.kata"),
    ),
    (
        "tap_dance",
        "Tap dancing: quick heels and toes, loose arms; a loop. Written by hand",
        include_str!("moves/tap_dance.kata"),
    ),
    (
        "tennis_forehand",
        "A tennis forehand: turn, step in, swing low to high over the shoulder. Written by hand",
        include_str!("moves/tennis_forehand.kata"),
    ),
    (
        "tennis_serve",
        "A tennis serve: tosses, bends back, reaches high and hits down. Written by hand",
        include_str!("moves/tennis_serve.kata"),
    ),
    (
        "tie_shoes",
        "Goes down on one knee and ties a shoelace. Written by hand",
        include_str!("moves/tie_shoes.kata"),
    ),
    (
        "trumpet",
        "Plays the trumpet, both hands before the mouth, swaying. Written by hand",
        include_str!("moves/trumpet.kata"),
    ),
    (
        "type_keyboard",
        "Sits typing on a keyboard, looking at the screen; a loop. Written by hand",
        include_str!("moves/type_keyboard.kata"),
    ),
    (
        "volleyball",
        "A volleyball spike: run-up, jump with both arms, hits the ball down. Written by hand",
        include_str!("moves/volleyball.kata"),
    ),
    (
        "wade",
        "Wades through deep snow or water, lifting the knees high and pushing forward, arms out; a loop. Written by hand",
        include_str!("moves/wade.kata"),
    ),
    (
        "walk_the_dog",
        "Walks a dog on a leash, the arm drawn forward by it. Written by hand",
        include_str!("moves/walk_the_dog.kata"),
    ),
    (
        "wash_hands",
        "Washes the hands at a sink, rubbing them round each other; a loop. Written by hand",
        include_str!("moves/wash_hands.kata"),
    ),
    (
        "wave_arms",
        "Waves both arms overhead, crossing them to get attention, a signal for help; a loop. Written by hand",
        include_str!("moves/wave_arms.kata"),
    ),
    (
        "wrestle",
        "Wrestles standing, locked arm in arm with the opponent, pushing and circling; a loop. Written by hand",
        include_str!("moves/wrestle.kata"),
    ),
    (
        "write_desk",
        "Sits at a desk writing by hand, line after line; a loop. Written by hand",
        include_str!("moves/write_desk.kata"),
    ),
];

pub fn source(name: &str) -> Option<&'static str> {
    MOVES.iter().find(|m| m.0 == name).map(|m| m.2)
}
