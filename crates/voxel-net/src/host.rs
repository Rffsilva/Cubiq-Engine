//! Letting friends into a running game (`game.host`, `cubiq play --host`)
//! and going to someone else's (`game.join`).

use std::net::{IpAddr, UdpSocket};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a friend needs to join: hand both on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invite {
    /// This computer's address on its network and the port:
    /// "192.168.1.20:7800". Friends elsewhere on the internet need the
    /// router's public address instead, with the UDP port forwarded.
    pub address: String,
    pub port: u16,
    pub key: String,
}

impl Invite {
    pub fn new(port: u16, key: String) -> Self {
        Self {
            address: std::net::SocketAddr::new(own_address(), port).to_string(),
            port,
            key,
        }
    }

    /// Address and key in one line, to copy and paste.
    pub fn line(&self) -> String {
        format!("{} {}", self.address, self.key)
    }
}

/// Whoever runs the game's network: opens it to others and closes it.
pub trait Host: Send {
    /// Let others in from now on, on this UDP port (None: the usual one,
    /// or any free one when that is taken) with this key (None: a new
    /// random one). Already open: the invite there is.
    fn open(&mut self, port: Option<u16>, key: Option<String>) -> Result<Invite, String>;

    /// What others join with, while the game is open to them.
    fn invite(&self) -> Option<Invite>;

    /// Stop letting others in; those who came in that way leave. False
    /// when it was not open, or is a server that is always open.
    fn close(&mut self) -> bool;

    /// Say on the local network that this game is open to others, from
    /// now on and about once a second; None: stop saying it.
    fn announce(&mut self, _beacon: Option<crate::lan::Beacon>) {}

    /// Open games heard on the local network lately, of every game, not
    /// this one. The first call starts listening.
    fn nearby(&mut self) -> Result<Vec<crate::lan::Nearby>, String> {
        Ok(Vec::new())
    }
}

/// Hosting for games without a network (test games): gives out an invite,
/// so that a game's menu can be tried, but nobody can join with it.
#[derive(Default)]
pub struct Practice {
    /// The practice invite, once the game asked for one.
    pub invite: Option<Invite>,
    /// What the game would say on the network now.
    pub beacon: Option<crate::lan::Beacon>,
    /// Games a test pretends are on the network (`game.nearby`).
    pub nearby: Vec<crate::lan::Nearby>,
}

impl Host for Practice {
    fn open(&mut self, port: Option<u16>, key: Option<String>) -> Result<Invite, String> {
        let port = port.unwrap_or(crate::DEFAULT_PORT);
        Ok(self
            .invite
            .get_or_insert_with(|| Invite {
                address: format!("127.0.0.1:{port}"),
                port,
                key: key.unwrap_or_else(|| "practice".into()),
            })
            .clone())
    }

    fn invite(&self) -> Option<Invite> {
        self.invite.clone()
    }

    fn close(&mut self) -> bool {
        self.invite.take().is_some()
    }

    fn announce(&mut self, beacon: Option<crate::lan::Beacon>) {
        self.beacon = beacon;
    }

    fn nearby(&mut self) -> Result<Vec<crate::lan::Nearby>, String> {
        Ok(self.nearby.clone())
    }
}

/// This computer's address on the network it reaches others through.
/// Connecting a UDP socket sends nothing: it only picks the way out.
pub(crate) fn own_address() -> IpAddr {
    let out = || {
        let s = UdpSocket::bind("0.0.0.0:0").ok()?;
        s.connect("192.0.2.1:9").ok()?;
        Some(s.local_addr().ok()?.ip()).filter(|a| !a.is_unspecified())
    };
    out().unwrap_or(IpAddr::from([127, 0, 0, 1]))
}

/// What a person typed or pasted: an address (the usual port when it has
/// none) and, in the same line, maybe the key ([`Invite::line`]).
pub fn read_address(text: &str) -> (String, Option<String>) {
    let mut words = text.split_whitespace();
    let address = words.next().unwrap_or_default();
    let has_port = match address.rsplit_once(':') {
        // An IPv6 address has more colons; with a port it is "[...]:port".
        Some((host, port)) => port.parse::<u16>().is_ok() && (!host.contains(':') || host.ends_with(']')),
        None => false,
    };
    let address = match address {
        "" => String::new(),
        a if has_port => a.to_string(),
        a if a.contains(':') && !a.starts_with('[') => format!("[{a}]:{}", crate::DEFAULT_PORT),
        a => format!("{a}:{}", crate::DEFAULT_PORT),
    };
    (address, words.next().map(str::to_string))
}

/// Where a script sent a player (`game.join`, `game.leave`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Travel {
    /// Counts the times.
    pub count: u32,
    /// The game to join: address and key. None: back to their own game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<(String, String)>,
    /// The name to join with (`game.join` `{name}`); None: the player's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// What kind of trouble stopped a join, for `join_failed`: "key" (wrong
/// or missing key), "version" (another engine version), "full", "name"
/// (the name is taken or not allowed), "no_answer" (nobody there, or the
/// world did not arrive) or "other".
pub fn join_trouble(why: &str) -> &'static str {
    let w = why.to_lowercase();
    if w.contains("key") {
        "key"
    } else if w.contains("protocol") || w.contains("version") {
        "version"
    } else if w.contains("full") {
        "full"
    } else if w.contains("name") {
        "name"
    } else if [
        "timed out",
        "timeout",
        "no answer",
        "did not arrive",
        "lost",
        "unreachable",
        "refused",
        "idle",
    ]
    .iter()
    .any(|t| w.contains(t))
    {
        "no_answer"
    } else {
        "other"
    }
}

impl Travel {
    pub fn is_default(&self) -> bool {
        self.count == 0
    }
}

/// The built-in "Play together" screen (`game.play_together`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Together {
    /// Counts the times a script opened it.
    pub count: u32,
    /// Leave out the part for hosting.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_host: bool,
    /// Leave out the part for joining.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_join: bool,
    /// The game's own words for the ones on the screen ([`WORDS`]).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub words: std::collections::BTreeMap<String, String>,
}

impl Together {
    pub fn is_default(&self) -> bool {
        self.count == 0
    }

    /// The text for one of [`WORDS`].
    pub fn word<'a>(&'a self, name: &'a str) -> &'a str {
        match self.words.get(name) {
            Some(w) => w,
            None => WORDS.iter().find(|w| w.0 == name).map_or(name, |w| w.1),
        }
    }
}

/// Every text of the "Play together" screen: its name and what it says
/// unless the game changes it.
pub const WORDS: &[(&str, &str)] = &[
    ("title", "Play together"),
    ("host", "Let friends join me"),
    ("hosting", "Friends can join. Send them this:"),
    (
        "network",
        "On the internet they need your public address, and your router must forward this UDP port.",
    ),
    ("copy", "Copy"),
    ("stop", "Stop letting friends in"),
    ("join_title", "Join a friend"),
    ("name", "Your name"),
    ("nearby", "Games on this network"),
    ("nobody", "No games found on this network yet."),
    ("players", "players"),
    ("locked", "needs a key"),
    ("password", "Key (leave empty to let anyone in)"),
    ("other_version", "another version"),
    ("address", "Address"),
    ("key", "Key"),
    ("join", "Join"),
    ("joining", "Joining..."),
    ("joined", "You are in a friend's game."),
    ("leave", "Back to my own game"),
    ("close", "Close"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_of_join_trouble() {
        assert_eq!(join_trouble("wrong key"), "key");
        assert_eq!(
            join_trouble("it does not know the join key: this is not the server the key is for"),
            "key"
        );
        assert_eq!(
            join_trouble("this server speaks protocol 34, the client 33: install ..."),
            "version"
        );
        assert_eq!(join_trouble("the server is full (8 players)"), "full");
        assert_eq!(join_trouble("the name 'ana' is taken"), "name");
        assert_eq!(join_trouble("10.0.0.9:7800: the world did not arrive"), "no_answer");
        assert_eq!(join_trouble("timed out"), "no_answer");
        assert_eq!(join_trouble("something odd"), "other");
    }

    #[test]
    fn addresses_people_type() {
        let r = |t: &str| read_address(t);
        assert_eq!(r(" 192.168.1.20:7801 abc "), ("192.168.1.20:7801".into(), Some("abc".into())));
        assert_eq!(r("192.168.1.20"), ("192.168.1.20:7800".into(), None));
        assert_eq!(r("play.example.com"), ("play.example.com:7800".into(), None));
        assert_eq!(r("fe80::1"), ("[fe80::1]:7800".into(), None));
        assert_eq!(r("[fe80::1]:9"), ("[fe80::1]:9".into(), None));
        assert_eq!(r("[fe80::1]"), ("[fe80::1]:7800".into(), None));
        assert_eq!(r("  "), (String::new(), None));
        let i = Invite::new(7800, "k".into());
        assert_eq!(r(&i.line()), (i.address, Some("k".into())));
    }
}
