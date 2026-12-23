//! The "village" template: a small RPG village with three villagers to
//! talk to, a fetch quest, a sword and wolves to drive off.

use serde_json::json;

use super::{AUTHOR, Build, Rng, model};
use crate::error::{ApiError, ApiResult};
use crate::ops::EditOp;
use crate::session::dialogue::{Choice, Dialogue, END, Node};
use crate::session::quests::{Goal, Quest, Rewards, Step};
use crate::spline::{SplineKind, SplineRun};

/// Voxels per metre in prefabs.
const V: f64 = 16.0;

/// A house 4.5 m deep, 4 m wide and 3.5 m tall: hollow, with a door in
/// its -x wall, a window opposite and a gabled roof.
fn house(wall: u16, roof: u16, floor: u16, glass: u16) -> voxel_gen::VoxelModel {
    model([72, 56, 64], move |x, y, z| {
        let ridge = 40 + (32 - (2 * z - 63).abs() / 2) / 2;
        if y >= 40 {
            // The roof, and the gable walls under it.
            let under = y < ridge - 4;
            return if y < ridge && !(under && (4..68).contains(&x)) {
                Some(if under { wall } else { roof })
            } else {
                None
            };
        }
        if y < 2 {
            return Some(floor);
        }
        let outer = !(4..68).contains(&x) || !(4..60).contains(&z);
        if !outer {
            return None;
        }
        let door = x < 4 && (25..39).contains(&z) && y < 34;
        let window = x >= 68 && (22..42).contains(&z) && (18..32).contains(&y);
        if door {
            None
        } else if window {
            Some(glass)
        } else {
            Some(wall)
        }
    })
}

/// A round well 1.5 m across with two posts and a little roof.
fn well(stone: u16, wood: u16, roof: u16, water: u16) -> voxel_gen::VoxelModel {
    model([24, 30, 24], move |x, y, z| {
        let (dx, dz) = (x as f64 - 11.5, z as f64 - 11.5);
        let r = (dx * dx + dz * dz).sqrt();
        if y < 12 {
            return if (8.0..=12.0).contains(&r) {
                Some(stone)
            } else if r < 8.0 && y < 7 {
                Some(water)
            } else {
                None
            };
        }
        if y < 26 {
            return ((11..13).contains(&z) && !(2..22).contains(&x)).then_some(wood);
        }
        ((6..18).contains(&z)).then_some(roof)
    })
}

/// A herb: a stalk with leaves, 40 cm tall.
fn herb(stalk: u16, leaf: u16) -> voxel_gen::VoxelModel {
    model([6, 7, 6], move |x, y, z| {
        let centre = (2..4).contains(&x) && (2..4).contains(&z);
        if centre {
            Some(stalk)
        } else if (y == 2 || y == 5) && ((2..4).contains(&x) || (2..4).contains(&z)) {
            Some(leaf)
        } else {
            None
        }
    })
}

fn choice(text: &str, goto: &str) -> Choice {
    Choice {
        text: text.into(),
        goto: goto.into(),
        ..Default::default()
    }
}

fn when(cond: &str, c: Choice) -> Choice {
    Choice {
        r#if: Some(cond.into()),
        ..c
    }
}

fn sets(pairs: &[(&str, serde_json::Value)], c: Choice) -> Choice {
    Choice {
        set: pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
        ..c
    }
}

fn node(id: &str, speaker: &str, text: &str, choices: Vec<Choice>) -> Node {
    Node {
        id: id.into(),
        speaker: speaker.into(),
        text: text.into(),
        choices,
    }
}

fn elder(herbs: usize) -> Dialogue {
    let who = "Elder Mara";
    Dialogue {
        description: "the village elder: gives the herb quest and takes the herbs".into(),
        start: "hello".into(),
        starts: Vec::new(),
        nodes: vec![
            node(
                "hello",
                who,
                "Welcome to our village, {name}.",
                vec![
                    when("!quest_village_herbs", choice("Can I help with anything?", "ask")),
                    when(
                        "quest_village_herbs_return",
                        sets(&[("village_herbs_given", json!(true))], choice("I have the herbs.", "thanks")),
                    ),
                    when("quest_village_herbs_gather", choice("Where do the herbs grow?", "where")),
                    when("quest_village_herbs_done", choice("How is the healer?", "after")),
                    choice("Goodbye.", END),
                ],
            ),
            node(
                "ask",
                who,
                &format!("Our healer is out of herbs. {herbs} grow in the meadow west of the well. Would you fetch them for us?"),
                vec![
                    sets(&[("quest_village_herbs", json!("active"))], choice("I will.", END)),
                    choice("Not now.", END),
                ],
            ),
            node(
                "where",
                who,
                "In the meadow west of the well: look for green shoots, and walk into them to pick them.",
                vec![],
            ),
            node("thanks", who, "Thank you, {name}! Take these coins for your trouble.", vec![]),
            node("after", who, "Busy again, thanks to you.", vec![]),
        ],
    }
}

fn smith() -> Dialogue {
    let who = "Smith Bram";
    Dialogue {
        description: "the smith: hands out a sword and the wolf quest".into(),
        start: "hello".into(),
        starts: Vec::new(),
        nodes: vec![
            node(
                "hello",
                who,
                "Mind the sparks, {name}.",
                vec![
                    when("!village_sword", choice("Do you have a weapon for me?", "sword")),
                    when("quest_village_wolves_report", choice("The wolves are gone.", "proud")),
                    when("quest_village_wolves_hunt", choice("Any advice?", "advice")),
                    choice("Goodbye.", END),
                ],
            ),
            node(
                "sword",
                who,
                "Take this sword. Wolves prowl the hills east of the village: drive them off, then come back to me.",
                vec![sets(
                    &[("village_sword", json!(true)), ("quest_village_wolves", json!("active"))],
                    choice("Thank you.", END),
                )],
            ),
            node(
                "advice",
                who,
                "Swing with the left mouse button or F, and keep close: a sword does not reach far.",
                vec![],
            ),
            node("proud", who, "Then the road is safe again. You have earned this.", vec![]),
        ],
    }
}

fn traveller() -> Dialogue {
    let who = "Traveller Pip";
    Dialogue {
        description: "a traveller who gives hints".into(),
        start: "hello".into(),
        starts: Vec::new(),
        nodes: vec![
            node(
                "hello",
                who,
                "New here? I know my way around.",
                vec![
                    choice("What can I do here?", "what"),
                    when("quest_village_herbs_gather", choice("Where are the herbs?", "herbs")),
                    when("quest_village_wolves_hunt", choice("Where are the wolves?", "wolves")),
                    choice("How do I see what I carry?", "inventory"),
                    choice("Goodbye.", END),
                ],
            ),
            node(
                "what",
                who,
                "Elder Mara by the well needs help, and Smith Bram has a sword to spare. Walk up to them and press E.",
                vec![choice("Thanks.", "hello")],
            ),
            node(
                "herbs",
                who,
                "In the meadow west of the well, the way you came in. Walk into one to pick it.",
                vec![choice("Thanks.", "hello")],
            ),
            node(
                "wolves",
                who,
                "Follow the sandy path east out of the village. Do not go without a sword.",
                vec![choice("Thanks.", "hello")],
            ),
            node(
                "inventory",
                who,
                "Press I: your items are on the left, your quests on the right.",
                vec![choice("Thanks.", "hello")],
            ),
        ],
    }
}

fn save_dialogue(b: &mut Build, name: &str, d: Dialogue) -> ApiResult<()> {
    if let Some((f, m)) = d.problems().into_iter().next() {
        return Err(ApiError::internal(format!("template dialogue {name}: {f}: {m}")));
    }
    b.s.dialogue_save(name, &d)?;
    b.out.dialogues.push(name.into());
    Ok(())
}

fn save_quest(b: &mut Build, name: &str, q: Quest) -> ApiResult<()> {
    b.s.quest_save(name, &q)?;
    b.out.quests.push(name.into());
    Ok(())
}

pub(super) fn village(b: &mut Build, rng: &mut Rng, c: [f64; 2], herbs: usize, wolves: usize, intro: bool) -> ApiResult<()> {
    let y = b.base(c, 54.0, 30.0)?;
    let at = |dx: f64, dz: f64| (c[0] + dx, c[1] + dz);
    let (brick, wood, roof, rock) = (
        b.material("brick_red")?,
        b.material("bark")?,
        b.material("roof")?,
        b.material("rock")?,
    );
    let (floor, glass, leaf, stalk) = (
        b.material("concrete")?,
        b.material("window")?,
        b.material("leaves")?,
        b.material("undergrowth")?,
    );
    b.prefab(
        "village_house",
        "a small brick house with a door, a window and a gabled roof, 4.5 x 4 m",
        house(brick, roof, floor, glass),
    )?;
    b.prefab(
        "village_hut",
        "a small wooden hut with a door, a window and a gabled roof, 4.5 x 4 m",
        house(wood, roof, floor, glass),
    )?;
    b.prefab(
        "village_well",
        "a round stone well with a little roof, 1.5 m across",
        well(rock, wood, roof, glass),
    )?;
    b.prefab("village_herb", "a herb, 40 cm tall (quest pickups)", herb(stalk, leaf))?;

    // The voxels first: a path through the village and out east to the
    // wolves, then the houses and the well on the ground as it then is.
    let path = SplineRun {
        points: [(-24.0, 3.5), (-8.0, 3.5), (8.0, 3.5), (24.0, 2.0), (36.0, 0.0)]
            .iter()
            .map(|p| [c[0] + p.0, y, c[1] + p.1])
            .collect(),
        kind: SplineKind::Path,
        ..Default::default()
    };
    b.s.edit(AUTHOR, &[EditOp::Spline(path)], Some("template village: path"))?;
    b.out.voxel_edits += 1;
    let mut ops = Vec::new();
    // (prefab, offset, turn): the doors face the square.
    for (prefab, dx, dz, rotation) in [
        ("village_house", 10.0, -9.0, 270),
        ("village_hut", 11.0, 11.0, 90),
        ("village_house", -5.0, -12.0, 270),
    ] {
        let (x, z) = at(dx, dz);
        let h = b.ground(x, z)?.unwrap_or(y);
        let h = (h * V).round() / V;
        // Ground under the house, for slopes.
        ops.push(EditOp::Fill {
            shape: crate::ops::ShapeSpec::Box {
                min: [x - 2.25, h - 2.0, z - 2.25],
                max: [x + 2.25, h, z + 2.25],
            },
            material: "rock".into(),
        });
        ops.push(EditOp::Stamp {
            prefab: prefab.into(),
            at: [x, h, z],
            rotation,
            mirror: false,
            carve_air: true,
            anchor: Default::default(),
        });
    }
    let well_h = b.ground(c[0], c[1])?.unwrap_or(y);
    ops.push(EditOp::Stamp {
        prefab: "village_well".into(),
        at: [c[0], (well_h * V).round() / V, c[1]],
        rotation: 0,
        mirror: false,
        carve_air: false,
        anchor: Default::default(),
    });
    b.out.voxel_edits += ops.len();
    b.s.edit(AUTHOR, &ops, Some("template village: houses and well"))?;

    let start = at(-7.0, 0.0);
    let start_h = b.ground(start.0, start.1)?.unwrap_or(y);
    b.spawns([start.0, start_h, start.1], 4)?;

    // The villagers stand facing the well.
    // Each villager has their own clothes (a built-in look).
    for (name, dialogue, title, rig, dx, dz) in [
        ("elder", "village_elder", "Elder Mara", "person_green", 2.5, -2.5),
        ("smith", "village_smith", "Smith Bram", "person_dark", 7.0, 7.5),
        ("traveller", "village_traveller", "Traveller Pip", "person_orange", -3.0, -4.0),
    ] {
        let (x, z) = at(dx, dz);
        let h = b.ground(x, z)?.unwrap_or(y);
        let yaw = (-dz).atan2(-dx).to_degrees().round();
        b.place(json!({
            "kind": "villager", "name": name, "pos": [x, h, z], "yaw": yaw, "rig": rig,
            "script": "kit/talker",
            "props": {"dialogue": dialogue, "hint": format!("E: talk to {title}")},
        }))?;
    }

    // Herbs in the meadow west of the well.
    let mut placed = 0;
    let mut tries = 0;
    while placed < herbs && tries < herbs * 40 {
        tries += 1;
        let a = std::f64::consts::PI + rng.range(-0.8, 0.8);
        let r = rng.range(13.0, 23.0);
        let (x, z) = at(a.cos() * r, a.sin() * r);
        let Some(h) = b.ground(x, z)? else { continue };
        placed += 1;
        b.place(json!({
            "kind": "herb", "pos": [x, h + 0.3, z], "yaw": rng.range(0.0, 360.0).round(),
            "model": "village_herb", "script": "kit/pickup",
            "props": {"item": "herb", "value": 0, "spin": 45, "message": "You picked a herb."},
        }))?;
    }
    if placed < herbs {
        return Err(
            ApiError::precondition(format!("there is no ground west of the centre for the {herbs} herbs"))
                .with_hint("move options.center onto land, or use a generator with ground"),
        );
    }

    // Wolves in the hills to the east, far enough not to see the village.
    for i in 0..wolves {
        let (x, z) = at(42.0 + (i / 2) as f64 * 4.0, if i % 2 == 0 { -5.0 } else { 5.0 });
        let h = b.ground(x, z)?.unwrap_or(y);
        b.place(json!({
            "kind": "wolf", "pos": [x, h, z], "yaw": 180, "rig": "beast_grey", "script": "kit/npc",
            "props": {"hostile": true, "sight": 10, "leash": 24, "damage": 8, "max_hp": 30, "cooldown": 1.2,
                      "flee_below": 0, "points": 5},
        }))?;
    }

    b.place(json!({
        "kind": "rules", "name": "village_health", "pos": [c[0], y, c[1]], "script": "kit/health",
        "props": {"max_hp": 100, "respawn_time": 3, "regen": 1},
    }))?;
    b.place(json!({
        "kind": "rules", "name": "village", "pos": [c[0], y, c[1]], "script": "village",
        "props": {"intro": intro, "sword_damage": 15, "sword_range": 2.4, "herbs": herbs},
    }))?;

    save_dialogue(b, "village_elder", elder(herbs))?;
    save_dialogue(b, "village_smith", smith())?;
    save_dialogue(b, "village_traveller", traveller())?;
    let step = |id: &str, text: &str, goal: Goal, target: &str, count: usize| Step {
        id: id.into(),
        text: text.into(),
        goal,
        target: target.into(),
        count: count as u32,
        ..Default::default()
    };
    save_quest(
        b,
        "village_herbs",
        Quest {
            title: "Herbs for the healer".into(),
            description: "Elder Mara asked for herbs from the meadow west of the well.".into(),
            steps: vec![
                step(
                    "gather",
                    &format!("Pick {herbs} herb{} in the west meadow", if herbs == 1 { "" } else { "s" }),
                    Goal::Collect,
                    "herb",
                    herbs,
                ),
                step("return", "Bring the herbs to Elder Mara", Goal::Flag, "village_herbs_given", 1),
            ],
            rewards: Rewards {
                items: [("coin".to_string(), 10)].into(),
                data: Default::default(),
                score: 10.0,
            },
        },
    )?;
    save_quest(
        b,
        "village_wolves",
        Quest {
            title: "Wolves on the road".into(),
            description: "Smith Bram gave you a sword to drive off the wolves east of the village.".into(),
            steps: vec![
                step("hunt", "Drive off the wolves east of the village", Goal::Defeat, "wolf", wolves),
                step("report", "Tell Smith Bram", Goal::TalkTo, "village_smith", 1),
            ],
            rewards: Rewards {
                items: [("coin".to_string(), 20)].into(),
                data: [("village_hero".to_string(), json!(true))].into(),
                score: 20.0,
            },
        },
    )?;

    b.hud(
        "village_hud",
        "village: health, score, a hint line, the current quest and messages",
        &["health", "score", "info", "quest"],
    )?;
    b.intro(
        "village_intro",
        "Welcome to the village. Talk to the villagers: they need your help.",
        [start.0, start_h, start.1],
        [c[0], well_h + 1.0, c[1]],
        22.0,
    )
}
