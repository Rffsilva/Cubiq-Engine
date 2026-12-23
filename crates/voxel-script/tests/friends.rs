//! Hosting and joining from a game's own menu, over real connections.

use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::json;
use voxel_api::{Session, SessionConfig};
use voxel_net::client::{Controls, GameClient};
use voxel_net::core::{LogLine, ServerCore};
use voxel_net::server::{GameServer, ServerConfig};
use voxel_script::{Script, ScriptRules};

fn core(dir: &Path, main: &str) -> ServerCore {
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    let mut s = Session::new(SessionConfig { projects_root: Some(src) });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    s.entity_place(&serde_json::from_value(json!({"kind": "spawn", "pos": [0, 0, 0]})).unwrap())
        .unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&dir.join("game"), &world, files, "test").unwrap();
    let list = vec![Script {
        name: "main".into(),
        source: main.into(),
    }];
    core.rules = Some(Box::new(ScriptRules::new(list).unwrap().with_tick_budget(Duration::from_secs(10))));
    core
}

struct Table {
    server: GameServer,
    clients: Vec<GameClient>,
    log: Vec<String>,
    t0: Instant,
}

impl Table {
    /// Run the clients until `done`; false after 20 seconds.
    fn until(&mut self, mut done: impl FnMut(&mut Vec<GameClient>, &[String]) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            let now = self.t0.elapsed().as_secs_f64();
            for c in &mut self.clients {
                c.core.update(0.01, Controls::default());
                c.poll(now);
            }
            for l in self.server.log.try_iter() {
                match l {
                    LogLine::Info(t) => self.log.push(t),
                    LogLine::Error(t) => panic!("{t}"),
                }
            }
            if done(&mut self.clients, &self.log) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// The last thing a script logged after `word`.
    fn said(&self, word: &str) -> Option<String> {
        let l = self.log.iter().rev().find_map(|l| l.split_once(&format!("] {word} ")))?;
        Some(l.1.to_string())
    }
}

/// A game for one player opens to a friend while it runs, the friend
/// comes in with the address and key, both see each other, and closing it
/// sends the friend away but not the host.
#[test]
fn a_running_game_lets_a_friend_in() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("chat", function(p, text)
    if text == "host" then
        local i, why = game.host()
        local again = game.host{port = 1}
        game.log("invite", i.port, i.key, i.address, again.key == i.key, why)
    elseif text == "stop" then
        game.log("stopped", game.stop_hosting(), game.stop_hosting(), game.hosting())
    end
end)
"#;
    let server = GameServer::start(
        core(dir.path(), main),
        ServerConfig {
            bind: "127.0.0.1:0".into(),
            key: None,
        },
    )
    .unwrap();
    let own = GameClient::connect(&server.addr.to_string(), "ann", "", &dir.path().join("ann")).unwrap();
    let mut t = Table {
        server,
        clients: vec![own],
        log: Vec::new(),
        t0: Instant::now(),
    };
    assert!(t.until(|c, _| c[0].core.ready));
    t.clients[0].core.chat("host");
    assert!(t.until(|_, l| l.iter().any(|l| l.contains("] invite "))), "{:?}", t.log);
    let said = t.said("invite").unwrap();
    let w: Vec<&str> = said.split(' ').collect();
    assert!(w[2].ends_with(&format!(":{}", w[0])) && w[1].len() == 20, "{said}");
    assert_eq!(&w[3..], ["true", "nil"], "{said}");
    let address = format!("127.0.0.1:{}", w[0]);

    // Without the key: refused.
    let bad = GameClient::connect(&address, "eve", "guess", &dir.path().join("eve")).unwrap();
    t.clients.push(bad);
    assert!(t.until(|c, _| c[1].lost()));
    assert!(!t.clients[1].core.ready);
    t.clients.pop();

    let friend = GameClient::connect(&address, "ben", w[1], &dir.path().join("ben")).unwrap();
    t.clients.push(friend);
    let now = t.t0;
    assert!(t.until(|c, _| {
        let now = now.elapsed().as_secs_f64();
        c.iter()
            .all(|c| c.core.ready && c.core.view(now).iter().any(|e| e.player.is_some() && e.id != c.core.entity))
    }));

    t.clients[0].core.chat("stop");
    assert!(t.until(|c, l| c[1].lost() && l.iter().any(|l| l.contains("] stopped "))));
    assert_eq!(t.said("stopped").unwrap(), "true false nil");
    assert!(!t.clients[0].lost());
}

/// A script sends a player to another game, home again, and opens the
/// built-in screen; what it asks for reaches that player's program.
#[test]
fn scripts_send_players_to_other_games() {
    let dir = tempfile::tempdir().unwrap();
    let main = r#"
game.on("join", function(p)
    game.log(pcall(game.join, 999, "1.2.3.4"))
    game.log(pcall(game.play_together, p, {words = {titel = "x"}}))
    game.log(pcall(game.play_together, p, {host = false, join = false}))
    game.play_together(p, {host = false, words = {title = "Freunde"}})
    game.join(p, "10.0.0.5 secret")
    local i, why = game.host()
    game.log(i, why, game.hosting())
end)
"#;
    let mut core = core(dir.path(), main);
    core.connect(1, voxel_net::VERSION, "ann", true).unwrap();
    core.tick();
    core.tick();
    let log: Vec<String> = core
        .log
        .drain(..)
        .map(|l| match l {
            LogLine::Info(t) => t,
            LogLine::Error(t) => panic!("{t}"),
        })
        .collect();
    let all = log.join("\n");
    for want in [
        "999 is not a player",
        "no word 'titel'",
        "nothing to show",
        "nil this game has no network nil",
    ] {
        assert!(all.contains(want), "{want}: {all}");
    }
    assert!(!all.contains("secret"), "the key stays out of the log: {all}");
    let f = &core.clients[&1].first_person;
    assert_eq!(f.travel.to, Some(("10.0.0.5:7800".into(), "secret".into())));
    assert_eq!((f.together.count, f.together.no_host, f.together.no_join), (1, true, false));
    assert_eq!(f.together.word("title"), "Freunde");
    assert_eq!(f.together.word("join"), "Join");
}
