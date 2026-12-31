//! Multiplayer runtime: one authoritative server, clients that predict.
//!
//! Single player is the same thing with the server inside the game, so
//! there is one code path. The server runs the simulation ([`voxel_sim`])
//! at a fixed rate on its own copy of the project; players' digging and
//! building are ordinary `voxel-api` edits, and the server's journal
//! carries them to every client, exactly as in shared editing.
//!
//! * [`core::ServerCore`]: the server without sockets or clocks, stepped by
//!   whoever owns it (the network server, or a headless test).
//! * [`server`]: the network server around it, ticking in real time.
//! * [`client::GameClient`]: connects, keeps a replica of the world,
//!   predicts its own player and interpolates everyone else.
//!
//! The connection is QUIC (see [`quic`]): encrypted, over UDP. Where things
//! are goes in datagrams, so a lost packet holds nothing up (see [`fast`]);
//! everything else goes over one reliable stream of length-prefixed frames
//! (see [`wire`]), the frequent messages in a compact form that sends only
//! changes (see [`compact`]), the rest as JSON.

pub mod badnet;
pub mod bodies;
pub mod breaking;
pub mod calendar;
pub mod canvas;
pub mod client;
pub mod collapses;
pub mod compact;
pub mod core;
pub mod falling;
pub mod fast;
pub mod fetch;
pub mod files;
pub mod flares;
pub mod host;
pub mod keys;
pub mod lan;
pub mod limp;
pub mod loops;
pub mod marks;
pub mod pad;
pub mod padmenu;
pub mod platforms;
pub mod players;
pub mod proto;
pub mod quests;
pub mod quic;
pub mod server;
pub mod telemetry;
pub mod wire;
pub mod worldsave;

/// Network protocol version; both sides must match.
pub const VERSION: u32 = 37;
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

/// A random join key: 20 hex characters, too many to guess even for
/// somebody who recorded a connection.
pub fn new_key() -> String {
    let mut b = [0u8; 10];
    if getrandom::fill(&mut b).is_err() {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        b.copy_from_slice(&t.to_le_bytes()[..10]);
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}
