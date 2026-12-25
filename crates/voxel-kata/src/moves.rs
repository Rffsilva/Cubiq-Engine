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
    (
        "long_jump",
        "A jump forward. Also: triple jump",
        include_str!("moves/long_jump.kata"),
    ),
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
        "A run-up and a kick of a ball on the ground. Also: kicking a field goal, playing kickball, shooting a goal, taking a penalty",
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
        "A right-handed baseball swing (home plate in front, the pitcher to the left). Also: playing rounders, playing softball",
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
        "A fast run at 5 m/s, one stride (two steps); a loop. Also: chasing, jaywalking, running on a treadmill",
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
        "Lifts a flask in the right hand, takes a sip with the head back, lowers it. Also: tasting wine, drinking shots, tasting beer",
        include_str!("moves/drink.kata"),
    ),
    (
        "old_walk",
        "An old person's walk, bent forward, short quick shuffles at 0.4 m/s; a loop",
        include_str!("moves/old_walk.kata"),
    ),
    (
        "push_box",
        "Pushes a heavy box, furniture, a cart or a car: leans low into it and drives it along at 0.5 m/s; a loop. Also: pushing a car, pushing a cart, pushing a wheelchair",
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
        "Shoulders a rifle or paintball gun, aims and fires three shots. Also: playing laser tag, playing paintball. Written by hand",
        include_str!("moves/aim_rifle.kata"),
    ),
    (
        "axe_throw",
        "Throws an axe or knife overhand: steps in and snaps the arm forward. Written by hand",
        include_str!("moves/axe_throw.kata"),
    ),
    (
        "badminton",
        "A badminton smash: turns side on, jumps off, whips the racket over. Also: playing squash or racquetball. Written by hand",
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
        "Kneels in a canoe and paddles, first on the left, then on the right; a loop. Also: docking a boat. Written by hand",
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
        "Claps the hands, applauding. Also: applauding. Written by hand",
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
        "Cooks at a stove: shakes the pan, tosses, turns the food. Also: barbequing, cooking sausages, poaching eggs, roasting marshmallows. Written by hand",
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
        "Sits at a table eating with a spoon; a loop. Also: dining, eating cake, eating spaghetti, eating nachos. Written by hand",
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
        "Casts a fishing rod overhead and reels in. Also: casting a fishing line. Written by hand",
        include_str!("moves/fishing.kata"),
    ),
    (
        "fist_pump",
        "Pumps a fist: yes! Pulls the elbow down hard, a knee coming up. Written by hand",
        include_str!("moves/fist_pump.kata"),
    ),
    (
        "float",
        "Floats without gravity, weightless, turning slowly, limbs drifting; a loop. Also: being in zero gravity. Written by hand",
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
        "Plays the guitar standing: left hand on the neck, right hand strums. Also: playing lute, playing ukulele, playing bass guitar, playing banjo. Written by hand",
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
        "Opens the arms, steps in and hugs someone, pats the back. Also: kissing, hugging a baby. Written by hand",
        include_str!("moves/hug.kata"),
    ),
    (
        "hula_hoop",
        "Keeps a hula hoop going round the hips; a loop. Written by hand",
        include_str!("moves/hula_hoop.kata"),
    ),
    (
        "ice_skate",
        "Ice skating: skates on ice in long gliding strokes, arms swinging across; a loop on the spot, move it at 3.6 m/s. Also: speed skating. Written by hand",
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
        "Kneels at a campfire, lights it and blows on the flame. Also: cooking on a campfire. Written by hand",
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
        "Reaches up to pick apples from a tree and puts them in a bag on the hip. Also: decorating the christmas tree. Written by hand",
        include_str!("moves/pick_apples.kata"),
    ),
    (
        "propose",
        "Kneels on one knee and proposes marriage, holding out a ring. Also: marriage proposal. Written by hand",
        include_str!("moves/propose.kata"),
    ),
    (
        "pull_rope",
        "Pulls a rope hand over hand, leaning back, as in a tug of war; a loop. Written by hand",
        include_str!("moves/pull_rope.kata"),
    ),
    (
        "pull_ups",
        "Pull-ups on a high bar: from hanging to the chin over the bar; a loop. Also: pull up. Written by hand",
        include_str!("moves/pull_ups.kata"),
    ),
    (
        "push_ups",
        "Push-ups on the floor, straight as a board; a loop. Also: push up. Written by hand",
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
        "Sings into a microphone, the free hand reaching out with the words. Also: karaoke, gospel singing in church, busking. Written by hand",
        include_str!("moves/sing.kata"),
    ),
    (
        "sit_ups",
        "Sit-ups on the floor with the hands at the temples; a loop. Also: situp. Written by hand",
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
        "Skims a flat stone over water: low sidearm throw. Also: skipping a stone, skipping stones. Written by hand",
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
        "Squats down and strokes a cat along its back. Also: petting an animal. Written by hand",
        include_str!("moves/stroke_cat.kata"),
    ),
    (
        "surf",
        "Surfing: rides a surfboard sideways, low, arms out for balance; a loop. Also: bodysurfing. Written by hand",
        include_str!("moves/surf.kata"),
    ),
    (
        "table_tennis",
        "Table tennis rally: quick forehand and backhand strokes on springy legs; a loop. Also: playing ping pong. Written by hand",
        include_str!("moves/table_tennis.kata"),
    ),
    (
        "tackle",
        "Runs in low and tackles someone round the waist to the ground. Written by hand",
        include_str!("moves/tackle.kata"),
    ),
    (
        "take_photo",
        "Lifts a camera to the eyes, takes photos, looks at the picture. Also: photobombing. Written by hand",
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
        "Goes down on one knee and ties a shoelace. Also: tying shoe laces. Written by hand",
        include_str!("moves/tie_shoes.kata"),
    ),
    (
        "trumpet",
        "Plays the trumpet, both hands before the mouth, swaying. Also: playing a horn. Written by hand",
        include_str!("moves/trumpet.kata"),
    ),
    (
        "type_keyboard",
        "Sits typing on a keyboard, looking at the screen; a loop. Also: using a computer, calculating, doing sudoku. Written by hand",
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
        "Walks a dog on a leash, the arm drawn forward by it. Also: herding cattle. Written by hand",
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
    (
        "deadlift",
        "Deadlift: grips a heavy barbell on the floor, stands up with it, sets it down; a loop. Also: deadlifting, weight lifting. Written by hand",
        include_str!("moves/deadlift.kata"),
    ),
    (
        "clean_and_jerk",
        "Clean and jerk: pulls the barbell to the shoulders, dips and drives it overhead. Also: olympic weight lifting. Written by hand",
        include_str!("moves/clean_and_jerk.kata"),
    ),
    (
        "snatch_lift",
        "Snatch: weight lifting, throws the barbell from the floor to overhead in one pull, caught in a deep squat. Written by hand",
        include_str!("moves/snatch_lift.kata"),
    ),
    (
        "bench_press",
        "Bench pressing: lies on the back on a bench and presses a barbell up from the chest; a loop. Written by hand",
        include_str!("moves/bench_press.kata"),
    ),
    (
        "rope_pushdown",
        "Rope pushdown at a cable machine: elbows at the sides, pushes the rope down to the thighs; a loop. Also: triceps. Written by hand",
        include_str!("moves/rope_pushdown.kata"),
    ),
    (
        "arm_curls",
        "Exercising the arms: curls dumbbells, one arm after the other; a loop. Also: exercising arm, biceps curl. Written by hand",
        include_str!("moves/arm_curls.kata"),
    ),
    (
        "battle_ropes",
        "Battle rope training: half squat, slams two heavy ropes up and down in waves; a loop. Written by hand",
        include_str!("moves/battle_ropes.kata"),
    ),
    (
        "ball_exercise",
        "Exercising with an exercise ball: lies back over a big gym ball, feet on the floor, and crunches up; a loop. Written by hand",
        include_str!("moves/ball_exercise.kata"),
    ),
    (
        "leg_stretch",
        "Stretching a leg: sits on the floor, one leg out, reaches for the toes. Also: hamstring stretch. Written by hand",
        include_str!("moves/leg_stretch.kata"),
    ),
    (
        "fence",
        "Fencing, the sport: en garde, small steps forward and back, a long lunge with the foil arm straight. Written by hand",
        include_str!("moves/fence.kata"),
    ),
    (
        "cliff_dive",
        "Dives off a cliff or a springboard into the water: arms up, leaps, folds and goes in head first. Also: diving, jumping into a pool. Written by hand",
        include_str!("moves/cliff_dive.kata"),
    ),
    (
        "rappel",
        "Abseiling down a rope: leans back from the wall, feet on it, pushes off and slides down. Also: rappelling. Written by hand",
        include_str!("moves/rappel.kata"),
    ),
    (
        "slackline",
        "Slacklining: balances on a slack rope, arms high to the sides, the hips swaying, one careful step. Written by hand",
        include_str!("moves/slackline.kata"),
    ),
    (
        "ice_climb",
        "Ice climbing: swings two ice axes into the wall in turn and kicks the toes in; a loop. Written by hand",
        include_str!("moves/ice_climb.kata"),
    ),
    (
        "roller_skate",
        "Roller skating: pushes out to the side with one skate and then the other, knees bent, arms swinging; a loop. Also: inline skating. Written by hand",
        include_str!("moves/roller_skate.kata"),
    ),
    (
        "longboard",
        "Longboarding: rides a long board sideways downhill, crouched, leaning into turns; a loop. Also: snowboarding, skateboarding downhill. Written by hand",
        include_str!("moves/longboard.kata"),
    ),
    (
        "ski_jump",
        "Ski jumping: crouched run down the ramp, springs up and flies leaning far forward, lands with one ski ahead. Written by hand",
        include_str!("moves/ski_jump.kata"),
    ),
    (
        "ski_cross",
        "Skiing crosscountry: long gliding strides on skis, one pole and then the other pushed far back; a loop. Also: nordic walking. Written by hand",
        include_str!("moves/ski_cross.kata"),
    ),
    (
        "ski_slalom",
        "Skiing slalom: fast short turns round the gates, the knees swinging from side to side; a loop. Also: ski ballet, skiing mono. Written by hand",
        include_str!("moves/ski_slalom.kata"),
    ),
    (
        "water_ski",
        "Water skiing behind a boat: leans back on the rope, arms straight, knees bent over the waves; a loop. Also: wakeboarding, kitesurfing, windsurfing, snowkiting. Written by hand",
        include_str!("moves/water_ski.kata"),
    ),
    (
        "jet_ski",
        "Jetskiing: rides a jet ski half standing, hands on the bars, bounced by the waves; a loop. Also: snowmobiling, quad biking. Written by hand",
        include_str!("moves/jet_ski.kata"),
    ),
    (
        "motorcycle",
        "Motorcycling: sits on a motorcycle, knees out, hands on the handlebar, leans into the bends; a loop. Also: riding a scooter. Written by hand",
        include_str!("moves/motorcycle.kata"),
    ),
    (
        "sled",
        "Rides a sled, a bobsled or a toboggan: sits low, legs ahead, leans into the bends; a loop. Also: tobogganing, bobsledding, luge, sled dog racing. Written by hand",
        include_str!("moves/sled.kata"),
    ),
    (
        "polo",
        "Playing polo: on a horse, reins in the left hand, swings a long mallet down past the horse; a loop. Also: a loop. Written by hand",
        include_str!("moves/polo.kata"),
    ),
    (
        "bull_ride",
        "Riding a mechanical bull or a bucking horse: one hand down on the rope, the other high, thrown forward and back; a loop. Also: rodeo. Written by hand",
        include_str!("moves/bull_ride.kata"),
    ),
    (
        "ride_camel",
        "Riding a camel or an elephant: sits high and wide, rocked slowly forward and back; a loop. Also: riding elephant. Written by hand",
        include_str!("moves/ride_camel.kata"),
    ),
    (
        "hockey",
        "Playing hockey on ice, field or road: low, the stick in both hands, dribbles the puck and shoots; a loop. Also: ice hockey, field hockey, road hockey, hurling. Written by hand",
        include_str!("moves/hockey.kata"),
    ),
    (
        "curling_stone",
        "Curling, the sport: lunges low from the hack and slides with the stone, lets it go. Written by hand",
        include_str!("moves/curling_stone.kata"),
    ),
    (
        "golf_chip",
        "Golf chipping: a short soft swing with a wedge from a narrow stance. Written by hand",
        include_str!("moves/golf_chip.kata"),
    ),
    (
        "disc_golf",
        "Disc golfing: a run-up with a cross step and a flat backhand throw of the disc, arm drawn across the chest. Also: throws a frisbee. Written by hand",
        include_str!("moves/disc_golf.kata"),
    ),
    (
        "billiards",
        "Playing billiards or pool: bends low over the table, slides the cue back and forth, strikes. Also: snooker. Written by hand",
        include_str!("moves/billiards.kata"),
    ),
    (
        "darts",
        "Playing darts: stands side on, aims at eye height and throws with the forearm, three darts. Written by hand",
        include_str!("moves/darts.kata"),
    ),
    (
        "cricket_bat",
        "Playing cricket: waits with the bat down, steps out and drives the ball along the ground. Written by hand",
        include_str!("moves/cricket_bat.kata"),
    ),
    (
        "shuffleboard",
        "Playing shuffleboard: steps forward and pushes the disc along the floor with a long cue. Also: croquet. Written by hand",
        include_str!("moves/shuffleboard.kata"),
    ),
    (
        "trapeze",
        "Swings on a trapeze: hangs by the hands, the body swinging forward and back with the legs; a loop. Also: trapezing, swinging on something. Written by hand",
        include_str!("moves/trapeze.kata"),
    ),
    (
        "crawl_swim",
        "Swimming front crawl: flat on the water, one arm over and then the other, legs kicking; a loop. Also: freestyle. Written by hand",
        include_str!("moves/crawl_swim.kata"),
    ),
    (
        "backstroke",
        "Swimming backstroke: on the back, the arms going over one after the other like a mill, legs kicking; a loop. Written by hand",
        include_str!("moves/backstroke.kata"),
    ),
    (
        "butterfly",
        "Swimming butterfly stroke: both arms thrown forward over the water together, the body waving, the legs whipping; a loop. Written by hand",
        include_str!("moves/butterfly.kata"),
    ),
    (
        "scuba",
        "Scuba diving: glides level under water, arms folded low, slow kicks of the fins; a loop. Also: snorkeling, swimming with dolphins or sharks. Written by hand",
        include_str!("moves/scuba.kata"),
    ),
    (
        "bungee",
        "Bungee jumping: falls forward off the platform with the arms out, head down, and bounces on the cord. Also: base jumping. Written by hand",
        include_str!("moves/bungee.kata"),
    ),
    (
        "paraglide",
        "Paragliding: hangs sitting in the harness, hands up on the lines, legs dangling; a loop. Also: parasailing, parachute, kitesurfing. Written by hand",
        include_str!("moves/paraglide.kata"),
    ),
    (
        "clarinet",
        "Playing the clarinet: both hands down the front of a pipe held to the mouth, swaying. Also: playing oboe, playing recorder, saxophone, didgeridoo. Written by hand",
        include_str!("moves/clarinet.kata"),
    ),
    (
        "flute",
        "Playing the flute: held out to the right side of the mouth, both elbows up, swaying. Also: playing piccolo. Written by hand",
        include_str!("moves/flute.kata"),
    ),
    (
        "trombone",
        "Playing the trombone: one hand at the mouthpiece, the other runs the slide far out and back. Written by hand",
        include_str!("moves/trombone.kata"),
    ),
    (
        "harmonica",
        "Playing the harmonica: both hands cupped at the mouth, sliding from side to side. Also: beatboxing, blowing a whistle, playing ocarina. Written by hand",
        include_str!("moves/harmonica.kata"),
    ),
    (
        "cello",
        "Playing the cello: sits with the cello between the knees, left hand on the neck, draws the bow across; a loop. Also: double bass. Written by hand",
        include_str!("moves/cello.kata"),
    ),
    (
        "harp",
        "Playing the harp: sits, both arms round the harp, the fingers plucking up and down the strings; a loop. Also: playing lyre. Written by hand",
        include_str!("moves/harp.kata"),
    ),
    (
        "accordion",
        "Playing the accordion: pulls the bellows open and squeezes them shut, swaying. Also: playing concertina. Written by hand",
        include_str!("moves/accordion.kata"),
    ),
    (
        "bagpipes",
        "Playing the bagpipes: the bag under the left arm, both hands on the pipe, standing straight, cheeks to the pipe. Also: bagpipe. Written by hand",
        include_str!("moves/bagpipes.kata"),
    ),
    (
        "cymbals",
        "Playing the cymbals: swings two cymbals together in front of the chest and opens them wide. Also: crash. Written by hand",
        include_str!("moves/cymbals.kata"),
    ),
    (
        "maracas",
        "Playing the maracas: shakes one in each hand by turns, hips swaying. Also: tambourine, shaker. Written by hand",
        include_str!("moves/maracas.kata"),
    ),
    (
        "gong",
        "Playing the gong: swings a soft mallet round into a big hanging gong and lets it ring. Written by hand",
        include_str!("moves/gong.kata"),
    ),
    (
        "xylophone",
        "Playing the xylophone: bends over the bars and strikes left and right with two mallets; a loop. Also: marimba, vibraphone. Written by hand",
        include_str!("moves/xylophone.kata"),
    ),
    (
        "cumbia",
        "Cumbia: small side steps with swaying hips, one foot back and together, arms bent, swinging; a loop. Also: latin dance. Written by hand",
        include_str!("moves/cumbia.kata"),
    ),
    (
        "jumpstyle",
        "Jumpstyle dancing: hops on the beat, kicking the legs forward and back in turn; a loop. Also: shuffle dance, hardstyle. Written by hand",
        include_str!("moves/jumpstyle.kata"),
    ),
    (
        "krump",
        "Krumping: stomps, chest pops and wild arm swings, low and angry; a loop. Also: street dance. Written by hand",
        include_str!("moves/krump.kata"),
    ),
    (
        "square_dance",
        "Square dancing: skips round with a partner, arm in arm, then turns back; a loop. Also: folk dance, barn dance. Written by hand",
        include_str!("moves/square_dance.kata"),
    ),
    (
        "zumba",
        "Zumba: wide steps from side to side with rolling hips, arms sweeping across and up; a loop. Also: dance fitness. Written by hand",
        include_str!("moves/zumba.kata"),
    ),
    (
        "mosh",
        "Mosh pit dancing: jumps and shoves with the shoulders, fists up; a loop. Also: pogo, silent disco, nightclub, crowd jumping. Written by hand",
        include_str!("moves/mosh.kata"),
    ),
    (
        "contort",
        "Contorting: bends far back into a bridge, hands and feet on the floor. Also: contortion, back bridge. Written by hand",
        include_str!("moves/contort.kata"),
    ),
    (
        "statue",
        "Pretending to be a statue: stands frozen in a pose, one arm out, blinks and sways a hair. Written by hand",
        include_str!("moves/statue.kata"),
    ),
    (
        "metal_detector",
        "Metal detecting: walks slowly, sweeps the detector from side to side over the ground; a loop. Also: blowing leaves, spraying, weeding. Written by hand",
        include_str!("moves/metal_detector.kata"),
    ),
    (
        "sand_floor",
        "Sanding the floor: bent over a machine, pushes it forward and draws it back, step by step; a loop. Also: polishing floor, using bagging machine. Written by hand",
        include_str!("moves/sand_floor.kata"),
    ),
    (
        "plaster_wall",
        "Plastering a wall: long sweeps of the trowel up and across the wall, load it again. Also: putting wallpaper on a wall, washing a wall, tagging graffiti. Written by hand",
        include_str!("moves/plaster_wall.kata"),
    ),
    (
        "wall_roller",
        "Rolls colour up and down a wall, both hands on the pole. Also: using a paint roller, painting a wall, washing a ceiling. Written by hand",
        include_str!("moves/wall_roller.kata"),
    ),
    (
        "sledgehammer",
        "Using a sledge hammer: swings it from behind over the head down onto the ground; a loop. Also: driving a stake, breaking stones, chiseling. Written by hand",
        include_str!("moves/sledgehammer.kata"),
    ),
    (
        "power_tool",
        "Using a power drill: leans in, both hands on the tool, holds it against the work and shakes. Also: drill, circular saw, jackhammer, welding, blasting sand. Written by hand",
        include_str!("moves/power_tool.kata"),
    ),
    (
        "shear_sheep",
        "Shearing sheep: bent double over the animal between the legs, long strokes with the clippers; a loop. Also: shearing, clipping a dog. Written by hand",
        include_str!("moves/shear_sheep.kata"),
    ),
    (
        "milk_cow",
        "Milking a cow or a goat: sits low on a stool and pulls with one hand after the other; a loop. Also: milking goat. Written by hand",
        include_str!("moves/milk_cow.kata"),
    ),
    (
        "trim_hedge",
        "Trimming shrubs with hedge shears: opens and shuts them over the bush, moving along. Also: trimming trees, gardening. Written by hand",
        include_str!("moves/trim_hedge.kata"),
    ),
    (
        "water_plants",
        "Watering plants: holds out the can, tips it, moves along the row. Also: pouring water, feeding animals. Written by hand",
        include_str!("moves/water_plants.kata"),
    ),
    (
        "clean_toilet",
        "Cleaning the toilet: bends low over the bowl and scrubs round inside with a brush; a loop. Also: scrubbing, sandblasting, brushing the floor. Written by hand",
        include_str!("moves/clean_toilet.kata"),
    ),
    (
        "lay_tiles",
        "Laying tiles on the floor: kneels, spreads, sets a tile and presses it down with both hands. Also: installing carpet, laying concrete, laying decking, sanding by hand. Written by hand",
        include_str!("moves/lay_tiles.kata"),
    ),
    (
        "build_sand",
        "Building a sandcastle: kneels on the beach, scoops sand together with both hands and pats it; a loop. Also: making a snowman, playing with trains, building lego, clam digging. Written by hand",
        include_str!("moves/build_sand.kata"),
    ),
    (
        "forage",
        "Mushroom foraging: walks bent over searching the ground, stoops and picks something up. Also: egg hunting, archaeological excavation, litter picking, geocaching. Written by hand",
        include_str!("moves/forage.kata"),
    ),
    (
        "unload_box",
        "Unloading a truck or packing: lifts a box from high, turns and sets it down low, again; a loop. Also: unloading truck, delivering mail, moving furniture, packing. Written by hand",
        include_str!("moves/unload_box.kata"),
    ),
    (
        "knead",
        "Kneading dough: leans on the table, pushes the dough away with the heels of both hands, folds it back. Also: shaping bread dough, clay pottery making, baking. Written by hand",
        include_str!("moves/knead.kata"),
    ),
    (
        "roll_dough",
        "Rolling pastry or pizza dough with a rolling pin: both hands roll away and back on the table. Also: making pizza, making sushi, baking cookies. Written by hand",
        include_str!("moves/roll_dough.kata"),
    ),
    (
        "slice_food",
        "Cutting food on a board: one hand holds it, the other slices with quick small strokes of a knife. Also: slicing onion, cutting apple, cutting cake, chopping vegetables, chopping meat, carving. Written by hand",
        include_str!("moves/slice_food.kata"),
    ),
    (
        "flip_pancake",
        "Flipping a pancake: shakes the pan, tosses the pancake up with a flick and catches it. Also: frying, scrambling eggs. Written by hand",
        include_str!("moves/flip_pancake.kata"),
    ),
    (
        "peel",
        "Peeling potatoes, apples or a banana: holds it in one hand, draws the peeler toward the body again and again. Also: peeling, sharpening knives, grating, carving pumpkin, whittling. Written by hand",
        include_str!("moves/peel.kata"),
    ),
    (
        "pour_drink",
        "Pouring a drink: takes the bottle, tips it over the glass held in the other hand, sets it down. Also: pouring beer, pouring wine, pouring milk, making tea, opening a bottle, bartending. Written by hand",
        include_str!("moves/pour_drink.kata"),
    ),
    (
        "wash_dishes",
        "Washing dishes at the sink: rubs a plate round with a sponge, rinses, puts it aside to the right. Also: scrubbing pots. Written by hand",
        include_str!("moves/wash_dishes.kata"),
    ),
    (
        "toss_salad",
        "Tossing salad: two spoons go in low from both sides, lift and let fall, round the bowl. Also: mixing, preparing salad, making slime, making a cake. Written by hand",
        include_str!("moves/toss_salad.kata"),
    ),
    (
        "put_on_makeup",
        "Putting on makeup at a mirror: leans in, dabs the face with small strokes round the eyes and cheeks. Also: putting on lipstick, foundation, mascara, eyeliner, filling eyebrows, curling eyelashes, applying cream, shaving the face. Written by hand",
        include_str!("moves/put_on_makeup.kata"),
    ),
    (
        "shave_legs",
        "Shaving or waxing legs: sits, one foot up on an edge, long strokes along the shin up to the knee; a loop. Also: waxing legs, painting toenails, washing feet, smelling feet. Written by hand",
        include_str!("moves/shave_legs.kata"),
    ),
    (
        "fix_hair",
        "Doing someone's hair: stands behind, both hands up at the other's head, combs, pulls and winds. Also: braiding hair, curling hair, dyeing hair, cutting hair, ironing hair, blowdrying hair, shaving head. Written by hand",
        include_str!("moves/fix_hair.kata"),
    ),
    (
        "tie_tie",
        "Tying a necktie: both hands at the throat, crosses the ends, loops round and pulls the knot up. Also: tying a bow tie, putting on a scarf. Written by hand",
        include_str!("moves/tie_tie.kata"),
    ),
    (
        "blow_nose",
        "Blowing the nose: brings a handkerchief up with both hands, blows, wipes, puts it away. Also: using an inhaler, gargling, sniffing. Written by hand",
        include_str!("moves/blow_nose.kata"),
    ),
    (
        "smoke",
        "Smoking a cigarette or pipe: lifts it to the mouth, draws, lowers it, breathes the smoke up and out. Also: smoking hookah. Written by hand",
        include_str!("moves/smoke.kata"),
    ),
    (
        "chew",
        "Eating with the hands: holds the food up with both hands, bites, chews, bites again; a loop. Also: eating burger, eating hotdog, eating watermelon, eating ice cream, eating chips, eating doughnuts, chewing gum, licking, eating carrots. Written by hand",
        include_str!("moves/chew.kata"),
    ),
    (
        "text_phone",
        "Texting on the phone: stands with the phone in both hands before the chest, thumbs going, head bent. Also: looking at phone, using a remote control, playing controller, playing a video game, using a calculator, playing rubiks cube. Written by hand",
        include_str!("moves/text_phone.kata"),
    ),
    (
        "phone_call",
        "Talking on the phone: one hand holds it to the ear, the other gestures, shifting from foot to foot. Also: talking on cell phone, answering the phone, listening with headphones. Written by hand",
        include_str!("moves/phone_call.kata"),
    ),
    (
        "board_game",
        "Playing a board game or cards at a table: sits thinking, reaches out, moves a piece, sits back; a loop. Also: playing chess, checkers, dominoes, monopoly, scrabble, mahjong, poker, blackjack, playing cards, doing a jigsaw puzzle, playing marbles. Written by hand",
        include_str!("moves/board_game.kata"),
    ),
    (
        "deal_cards",
        "Dealing cards: holds the pack in one hand and flicks cards out round the table; a loop. Also: shuffling cards, counting money, card stacking, stacking cups, stacking dice, folding napkins. Written by hand",
        include_str!("moves/deal_cards.kata"),
    ),
    (
        "sew",
        "Sewing by hand: sits, cloth in the left hand, draws the needle through and out to the side; a loop. Also: embroidering, needle felting, threading a needle, crocheting, knitting, making jewelry, fly tying. Written by hand",
        include_str!("moves/sew.kata"),
    ),
    (
        "craft_table",
        "Making something small at a table: sits bent over it, both hands busy close together; a loop. Also: wrapping a present, folding paper, making paper aeroplanes, scrapbooking, bookbinding, weaving a basket, assembling a computer, using a microscope, repairing, coloring in, calligraphy. Written by hand",
        include_str!("moves/craft_table.kata"),
    ),
    (
        "pottery",
        "Clay pottery making at a wheel: sits low, both hands steady round the turning clay, draws it up slowly; a loop. Written by hand",
        include_str!("moves/pottery.kata"),
    ),
    (
        "unwrap",
        "Opening a present: sits with it on the lap, tears the paper off with quick pulls, lifts it out. Also: unboxing, tearing paper, ripping paper, shredding paper. Written by hand",
        include_str!("moves/unwrap.kata"),
    ),
    (
        "inflate",
        "Inflating a balloon: holds it to the mouth with both hands, breathes in, blows, again. Also: inflating balloons, blowing bubble gum, blowing out candles, blowing glass. Written by hand",
        include_str!("moves/inflate.kata"),
    ),
    (
        "crack_neck",
        "Cracking the neck and knuckles: tips the head hard to one side with a hand, then the other, then presses the fists. Also: cracking neck, cracking knuckles, cracking back. Written by hand",
        include_str!("moves/crack_neck.kata"),
    ),
    (
        "weather_report",
        "Presenting the weather forecast: half turned to the map, one arm sweeps over it, then back to the viewers. Also: giving a talk, auctioning, news anchoring, testifying, acting in a play. Written by hand",
        include_str!("moves/weather_report.kata"),
    ),
    (
        "give_award",
        "Giving or receiving an award: steps up, shakes hands, takes the prize with the other hand, turns to the photo. Also: handing over. Written by hand",
        include_str!("moves/give_award.kata"),
    ),
    (
        "arrest",
        "Arresting someone: takes the other's arms from behind, folds them down to the back and cuffs them. Also: handcuffs. Written by hand",
        include_str!("moves/arrest.kata"),
    ),
    (
        "head_bump",
        "Headbutting: draws the head and chest back, whips the forehead forward into the other. Also: headbutt, heading a ball. Written by hand",
        include_str!("moves/head_bump.kata"),
    ),
    (
        "face_plant",
        "Faceplanting: trips while running and falls flat on the face, arms too late. Also: tripping over. Written by hand",
        include_str!("moves/face_plant.kata"),
    ),
    (
        "jump_sofa",
        "Jumping on a sofa or bouncy castle: bounces up and down with loose knees and flying arms; a loop. Also: jumping sofa, bouncing on a bouncy castle, splashing water. Written by hand",
        include_str!("moves/jump_sofa.kata"),
    ),
    (
        "kayak",
        "Kayaking: sits low with straight legs, dips the paddle left and right in turn, the chest turning; a loop. Also: canoeing or kayaking, rowing. Written by hand",
        include_str!("moves/kayak.kata"),
    ),
    (
        "steer_car",
        "Driving a car or a tractor: sits, both hands on the wheel, turns it left and right, looks aside; a loop. Also: driving tractor, steering car, riding snow blower, bulldozing, changing gear. Written by hand",
        include_str!("moves/steer_car.kata"),
    ),
    (
        "segway",
        "Riding a segway or a hoverboard: stands still and straight on it, leans a little to go, hands on the bar; a loop. Also: hoverboarding, using segway, riding escalator. Written by hand",
        include_str!("moves/segway.kata"),
    ),
    (
        "kick_scooter",
        "Riding a kick scooter: one foot on the board, the other pushes off the ground again and again; a loop. Also: riding scooter. Written by hand",
        include_str!("moves/kick_scooter.kata"),
    ),
    (
        "chest_pass",
        "A chest pass: catches a ball in both hands, steps in and pushes it out from the chest. Also: playing netball, passing a ball, dodgeball, playing keepaway, playing a ball game. Written by hand",
        include_str!("moves/chest_pass.kata"),
    ),
    (
        "seated_talk",
        "Sits in a chair and talks: leans in, one hand explains, nods, listens; a loop. Also: answering questions, attending a conference, being interviewed, acting in a play, listening, meeting, arguing at a table, testifying. Written by hand",
        include_str!("moves/seated_talk.kata"),
    ),
    (
        "unicycle",
        "Riding a unicycle: upright on one wheel, pedalling, arms out wide, the hips swaying for balance; a loop. Also: balancing on a wheel. Written by hand",
        include_str!("moves/unicycle.kata"),
    ),
    (
        "baby_crawl",
        "A baby crawls: on hands and knees, head up, short quick reaches, then sits back. Also: crawling baby, baby waking up, crawling child. Written by hand",
        include_str!("moves/baby_crawl.kata"),
    ),
    (
        "huddle",
        "A huddle: bent forward, arms round the shoulders of the others, bouncing, then a shout and up. Also: huddling, team talk, historical reenactment. Written by hand",
        include_str!("moves/huddle.kata"),
    ),
    (
        "throw_ball",
        "Throws a ball overarm: steps, elbow back and high, a whip of the arm past the ear. Also: throwing ball, throwing snowballs, throwing water balloon, passing American football. Written by hand",
        include_str!("moves/throw_ball.kata"),
    ),
    (
        "shop",
        "Shopping: walks along the shelves, stops, takes something down, looks at it, puts it in the basket on the arm. Also: visiting the zoo, browsing. Written by hand",
        include_str!("moves/shop.kata"),
    ),
    (
        "archery",
        "Archery: stands side on, nocks an arrow, draws the bow to the cheek, holds and lets go. Also: shooting an arrow, shooting a bow, drawing a bow, bow and arrow. Written by hand",
        include_str!("moves/archery.kata"),
    ),
];

pub fn source(name: &str) -> Option<&'static str> {
    MOVES.iter().find(|m| m.0 == name).map(|m| m.2)
}
