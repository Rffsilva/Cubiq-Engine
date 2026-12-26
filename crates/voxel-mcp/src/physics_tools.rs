//! Physics questions over MCP: will this structure hold, and what can a
//! blow break?

use std::collections::BTreeMap;

use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::breaking::{Blow, Breaking, Damage, MAX_REACH_M, Strength, USUAL_POWER};
use voxel_api::collapse::{CollapseSpec, Taken};
use voxel_api::session::destruction::{Piece, PieceSearch};

use crate::contraption::{PhysicsReport, PhysicsTest, try_out};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct LoosePieces {
    /// Pieces near the box that nothing holds up. In a game, digging next
    /// to them makes them fall as debris.
    pub pieces: Vec<Piece>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct BreakingState {
    /// The world's own rules.
    pub breaking: Breaking,
    /// The strength every material has with them. A blow of at least this
    /// power breaks it.
    pub strengths: BTreeMap<String, Strength>,
}

fn usual_power() -> f64 {
    USUAL_POWER
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BreakTestArgs {
    /// Where the blow lands, metres.
    pub pos: [f64; 3],
    /// How far it reaches, metres (at most 6).
    pub radius: f64,
    /// Its power (default 10, that of explosions).
    #[serde(default = "usual_power")]
    pub power: f64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct BreakTest {
    #[serde(flatten)]
    pub damage: Damage,
    /// In words.
    pub summary: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CollapseTest {
    #[serde(flatten)]
    pub taken: Taken,
    /// In words.
    pub summary: String,
}

/// "900 brick_red, 40 glass", most first.
fn listed(m: &BTreeMap<String, usize>) -> String {
    let mut v: Vec<_> = m.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1));
    v.iter().map(|(n, c)| format!("{c} {n}")).collect::<Vec<_>>().join(", ")
}

fn in_words(a: &BreakTestArgs, d: &Damage) -> String {
    let mut t = match (d.broken.is_empty(), d.held.is_empty()) {
        (true, true) => return format!("nothing solid within {} m", a.radius.min(MAX_REACH_M)),
        (true, false) => format!("nothing breaks; these hold (voxels): {}", listed(&d.held)),
        (false, true) => format!("everything in reach breaks (voxels): {}", listed(&d.broken)),
        (false, false) => format!("breaks (voxels): {}; holds: {}", listed(&d.broken), listed(&d.held)),
    };
    t.push_str(". What then has nothing under it falls too.");
    t
}

#[tool_router(router = physics_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "Find pieces of the open world near a box that are not connected to the ground (floating, or cut loose by an edit). In a game, pieces that lose their support break off and fall as debris, so use this after building bridges, overhangs or towers, or after carving, to see what would fall. The search looks margin_m (default 3 m) around the box; bigger structures count as held up. Changes nothing.",
        annotations(read_only_hint = true)
    )]
    async fn world_loose_pieces(
        &self,
        ct: CancellationToken,
        Parameters(q): Parameters<PieceSearch>,
    ) -> Result<Json<LoosePieces>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(LoosePieces {
                pieces: s.find_pieces(&q)?,
            })
        })
        .await
    }

    #[tool(
        description = "What can be broken in the open world: the world's own rules (materials with a strength, places that never break) and the strength every material ends up with. A blow of at least a material's strength breaks it; explosions and players' digging have power 10. Objects (entities with a model) break when they have a `breaks` property, see the guide's 'Breaking things'.",
        annotations(read_only_hint = true)
    )]
    async fn breaking_get(&self, ct: CancellationToken) -> Result<Json<BreakingState>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, |s, _, _| {
            Ok(BreakingState {
                breaking: s.breaking()?,
                strengths: s.strength_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "Set what can be broken in the open world, replacing its rules (start from breaking_get). materials: strength by name, a number or \"never\", for example {\"brick_red\": 6, \"gold\": \"never\"}; ones left out keep their usual strength (leaves 0.5, dirt 1, wood 3, brick 4, concrete 6, rock 8, metals 9). keep: boxes in which nothing breaks, [{\"name\": \"castle gate\", \"min\": [0,0,0], \"max\": [4,6,2]}]. Games read the rules when they start; scripts change them with game.set_breaking. Check with break_test.",
        annotations(idempotent_hint = true)
    )]
    async fn breaking_set(&self, ct: CancellationToken, Parameters(a): Parameters<Breaking>) -> Result<Json<BreakingState>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            s.breaking_set(&a)?;
            Ok(BreakingState {
                breaking: s.breaking()?,
                strengths: s.strength_list()?,
            })
        })
        .await
    }

    #[tool(
        description = "Try a blow on the open world without changing it: how many voxels of each material would break, and what holds (stronger materials, kept places). Use it to see whether a rocket opens a wall, or that a vault stays shut.",
        annotations(read_only_hint = true)
    )]
    async fn break_test(&self, ct: CancellationToken, Parameters(a): Parameters<BreakTestArgs>) -> Result<Json<BreakTest>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let rules = s.strengths(&s.breaking()?)?;
            let blow = Blow {
                at: a.pos.into(),
                reach: a.radius,
                power: a.power,
                chunks: 0,
                seed: 0,
            };
            let damage = s.strike_preview(&blow, &rules)?;
            Ok(BreakTest {
                summary: in_words(&a, &damage),
                damage,
            })
        })
        .await
    }

    #[tool(
        description = "Try game.collapse on the open world without changing it: what of a building's box comes down, what stays (stronger than `power`, or in a kept place), how high the rubble lies and how many seconds the fall takes. Give a box from the ground up, a little larger than the building; ground inside the box falls too. Use it to check the boxes of a street before a game takes them down.",
        annotations(read_only_hint = true)
    )]
    async fn collapse_test(&self, ct: CancellationToken, Parameters(a): Parameters<CollapseSpec>) -> Result<Json<CollapseTest>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            let taken = s.collapse_preview(&a)?;
            let mut summary = match taken.falls.is_empty() {
                true => "nothing comes down".to_string(),
                false => format!(
                    "comes down (voxels): {}; it takes {:.1} s and leaves rubble {:.1} m high",
                    listed(&taken.falls),
                    taken.seconds,
                    taken.rubble_m
                ),
            };
            if !taken.held.is_empty() {
                summary.push_str(&format!("; stays: {}", listed(&taken.held)));
            }
            Ok(CollapseTest { taken, summary })
        })
        .await
    }

    #[tool(
        description = "Try things that physics moves in a copy of the open world, without a game around them, and read what happened: where each went, whether it tipped over, how hard it hit, how far each joint turned and how hard it was pulled. For doors, bridges, cranes, vehicles, seesaws, ragdolls. `things` are placed as entity_place does, with props `body` ({\"mass\": 40}), `joints` ([{\"kind\": \"hinge\", \"at\": [-0.5, 0, 0], \"limits\": [0, 90]}]) and `vehicle` ({\"top_speed\": 15}); `script` is Luau with all of `game` (game.joint, game.set_joint, game.push, game.drive, game.limp). Example: {\"things\": [{\"kind\": \"car\", \"name\": \"van\", \"rig\": \"van\", \"pos\": [0, 0, 0], \"props\": {\"vehicle\": true}}], \"script\": \"game.after(0.5, function() game.drive(game.find('van'), {throttle = 1, steer = 0.5}) end)\", \"seconds\": 6}. Changes nothing. See 'Joints, vehicles and ragdolls' in the guide.",
        annotations(read_only_hint = true)
    )]
    async fn physics_test(&self, ct: CancellationToken, Parameters(a): Parameters<PhysicsTest>) -> Result<Json<PhysicsReport>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, cancel, _| try_out(s, &a, cancel)).await
    }
}
