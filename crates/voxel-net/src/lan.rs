//! Finding games on the same network: a hosted game says so on the local
//! network about once a second ([`Announcer`]), and games that look
//! ([`seen`]) list it (`game.nearby`, the "Play together" screen).
//!
//! It is a UDP broadcast on [`BEACON_PORT`]: it reaches computers on the
//! same Wi-Fi or cable, not the internet.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The UDP port hosted games announce themselves on.
pub const BEACON_PORT: u16 = 7799;
/// How often a hosted game says it is there.
pub const BEACON_EVERY: Duration = Duration::from_secs(1);
/// A game not heard for this long is gone from the list.
pub const FORGET_AFTER: Duration = Duration::from_secs(4);
/// Largest announcement read.
const MAX_BEACON: usize = 1024;

/// What a hosted game says about itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beacon {
    /// Always "cubiq": tells these apart from anything else on the port.
    pub cubiq: String,
    /// Which game it is (the project's name): only the same game lists it.
    pub game: String,
    /// What the list calls it (`game.host{name = ...}`; usually the host's
    /// name).
    pub name: String,
    /// The host player's name.
    pub host: String,
    pub players: u32,
    /// Joining needs a key.
    pub locked: bool,
    /// The network protocol ([`crate::VERSION`]): another one cannot join.
    pub version: u32,
    /// The UDP port to join on.
    pub port: u16,
}

/// A game found on the network (`game.nearby`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Nearby {
    pub name: String,
    pub host: String,
    pub players: u32,
    pub locked: bool,
    /// Its network protocol: joining works only when it is [`crate::VERSION`].
    pub version: u32,
    /// What `game.join` takes: "192.168.1.20:7800".
    pub address: String,
    /// The game (project name).
    #[serde(skip)]
    pub game: String,
}

/// Says a hosted game is there until dropped.
pub struct Announcer {
    beacon: Arc<Mutex<Beacon>>,
    stop: Arc<AtomicBool>,
}

impl Announcer {
    /// Start announcing on `port` ([`BEACON_PORT`] in games).
    pub fn start(beacon: Beacon, port: u16) -> Result<Self, String> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?;
        socket.set_broadcast(true).map_err(|e| e.to_string())?;
        let beacon = Arc::new(Mutex::new(beacon));
        let stop = Arc::new(AtomicBool::new(false));
        let (b, s) = (beacon.clone(), stop.clone());
        std::thread::Builder::new()
            .name("lan-announce".into())
            .spawn(move || {
                // Everyone on the network, and this computer itself (a
                // second copy of the game here, and tests).
                let to = [
                    SocketAddr::from((Ipv4Addr::BROADCAST, port)),
                    SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
                ];
                while !s.load(Ordering::Relaxed) {
                    if let Ok(bytes) = serde_json::to_vec(&*b.lock().unwrap()) {
                        for a in to {
                            // A network without broadcast still has the rest.
                            let _ = socket.send_to(&bytes, a);
                        }
                    }
                    let end = Instant::now() + BEACON_EVERY;
                    while Instant::now() < end && !s.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { beacon, stop })
    }

    /// What it says from now on.
    pub fn set(&self, beacon: Beacon) {
        *self.beacon.lock().unwrap() = beacon;
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

type Heard = Arc<Mutex<HashMap<SocketAddr, (Beacon, Instant)>>>;

/// One listener for each port, shared by every game in this program.
fn listeners() -> &'static Mutex<HashMap<u16, Result<Heard, String>>> {
    static L: OnceLock<Mutex<HashMap<u16, Result<Heard, String>>>> = OnceLock::new();
    L.get_or_init(Default::default)
}

/// A socket on `port` that other programs on this computer may share.
fn shared_socket(port: u16) -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(all(unix, not(any(target_os = "solaris", target_os = "illumos"))))]
    s.set_reuse_port(true)?;
    s.set_broadcast(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    Ok(s.into())
}

fn listen(port: u16) -> Result<Heard, String> {
    let socket = shared_socket(port).map_err(|e| format!("cannot look for games on UDP port {port}: {e}"))?;
    let heard: Heard = Default::default();
    let h = heard.clone();
    std::thread::Builder::new()
        .name("lan-listen".into())
        .spawn(move || {
            let mut buf = [0u8; MAX_BEACON];
            while let Ok((n, from)) = socket.recv_from(&mut buf) {
                let Ok(b) = serde_json::from_slice::<Beacon>(&buf[..n]) else {
                    continue;
                };
                if b.cubiq != "cubiq" {
                    continue;
                }
                let at = SocketAddr::new(from.ip(), b.port);
                let mut m = h.lock().unwrap();
                m.retain(|_, (_, t)| t.elapsed() < FORGET_AFTER);
                m.insert(at, (b, Instant::now()));
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(heard)
}

/// The games heard on `port` lately, of every game; the first call starts
/// listening, so the list fills within about a second. `skip`: the
/// caller's own game (its port), left out.
pub fn seen(port: u16, skip: Option<u16>) -> Result<Vec<Nearby>, String> {
    let heard = listeners().lock().unwrap().entry(port).or_insert_with(|| listen(port)).clone()?;
    let own = crate::host::own_address();
    let mut by_place: HashMap<SocketAddr, Nearby> = HashMap::new();
    for (at, (b, t)) in heard.lock().unwrap().iter() {
        if t.elapsed() >= FORGET_AFTER {
            continue;
        }
        let here = at.ip().is_loopback() || at.ip() == own;
        if here && skip == Some(b.port) {
            continue;
        }
        // This computer is heard on its address and on 127.0.0.1: once.
        let ip = if here { own } else { at.ip() };
        by_place.insert(SocketAddr::new(ip, b.port), nearby(b, ip));
    }
    let mut v: Vec<Nearby> = by_place.into_values().collect();
    v.sort_by(|a, b| a.name.cmp(&b.name).then(a.address.cmp(&b.address)));
    Ok(v)
}

fn nearby(b: &Beacon, ip: IpAddr) -> Nearby {
    Nearby {
        name: b.name.clone(),
        host: b.host.clone(),
        players: b.players,
        locked: b.locked,
        version: b.version,
        address: SocketAddr::new(ip, b.port).to_string(),
        game: b.game.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hosted_game_is_heard_and_forgotten() {
        let port = 47_000 + (std::process::id() % 2000) as u16;
        // Listening first, as a game that looks does.
        assert_eq!(seen(port, None).unwrap(), Vec::new());
        let b = Beacon {
            cubiq: "cubiq".into(),
            game: "farm".into(),
            name: "Ana's farm".into(),
            host: "Ana".into(),
            players: 1,
            locked: false,
            version: crate::VERSION,
            port: 7800,
        };
        let a = Announcer::start(b.clone(), port).unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        let mut got = Vec::new();
        while got.is_empty() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
            got = seen(port, None).unwrap();
        }
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(
            (got[0].name.as_str(), got[0].players, got[0].game.as_str()),
            ("Ana's farm", 1, "farm")
        );
        assert!(got[0].address.ends_with(":7800"), "{}", got[0].address);
        // Its own game is not in its list.
        assert_eq!(seen(port, Some(7800)).unwrap(), Vec::new());
        a.set(Beacon { players: 2, ..b });
        std::thread::sleep(BEACON_EVERY + Duration::from_millis(300));
        assert_eq!(seen(port, None).unwrap()[0].players, 2);
        drop(a);
        std::thread::sleep(FORGET_AFTER + Duration::from_millis(500));
        assert_eq!(seen(port, None).unwrap(), Vec::new());
    }
}
