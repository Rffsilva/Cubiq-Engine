//! Multiplayer runtime: one authoritative server, clients that predict.
//!
//! Single player is the same thing with the server inside the game, so
//! there is one code path. The server runs the simulation ([`voxel_sim`])
//! at a fixed rate on its own copy of the project; players' digging and
//! building are ordinary `voxel-api` edits, and the server's journal
//! carries them to every client, exactly as in shared editing.
//!
//! * [`core::ServerCore`]: the server without sockets or clocks, stepped by
//!   whoever owns it (the TCP server, or a headless test).
//! * [`server`]: the TCP server around it, ticking in real time.
//! * [`client::GameClient`]: connects, keeps a replica of the world,
//!   predicts its own player and interpolates everyone else.
//!
//! Transport is TCP with length-prefixed frames (see [`wire`]): the
//! frequent messages in a compact binary form that sends only changes (see
//! [`compact`]), the rest as JSON. Over a connection that loses packets a
//! game will want UDP with its own reliability, behind the same messages.

pub mod client;
pub mod compact;
pub mod core;
pub mod files;
pub mod keys;
pub mod marks;
pub mod platforms;
pub mod players;
pub mod proto;
pub mod quests;
pub mod server;
pub mod telemetry;
pub mod wire;
pub mod worldsave;

/// Network protocol version; both sides must match.
pub const VERSION: u32 = 17;
/// Default game port.
pub const DEFAULT_PORT: u16 = 7800;
/// Entities farther than this from a player are not sent to them, metres.
pub const AREA_RADIUS: f64 = 160.0;
/// Ticks between entity updates to each client (15 per second).
pub const STATE_EVERY: u64 = 2;
/// Most players in one server, unless the game or `cubiq serve
/// --max-players` says otherwise (see [`core::Limits::players`]).
pub const MAX_PLAYERS: usize = 64;
/// The most players a server may be set to take.
pub const MAX_PLAYERS_CEILING: usize = 256;
/// Most presses of one action button (attack, use, interact) a player
/// may send per second; faster ones are dropped.
pub const ACTIONS_PER_SECOND: u64 = 10;
/// How far a player can dig or build, metres from the eyes.
pub const REACH: f64 = 8.0;

/// A random join key: 12 hex characters.
pub fn new_key() -> String {
    let mut b = [0u8; 6];
    if getrandom::fill(&mut b).is_err() {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        b.copy_from_slice(&t.to_le_bytes()[..6]);
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}
