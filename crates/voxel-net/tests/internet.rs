//! Games over a bad or hostile connection: packets lost, late and out of
//! order, and somebody sitting in between.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DVec3;
use serde_json::{Value, json};
use voxel_api::{Session, SessionConfig};
use voxel_net::badnet::{BadNet, Weather};
use voxel_net::client::{ClientCore, Controls, GameClient};
use voxel_net::core::ServerCore;
use voxel_net::fetch::Progress;
use voxel_net::proto::Action;
use voxel_net::server::{GameServer, ServerConfig};
use voxel_net::{files, quic, wire};

fn server(root: &Path) -> GameServer {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let (world, files) = s.snapshot_files().unwrap();
    let core = ServerCore::new(&root.join("server"), &world, files, "test").unwrap();
    GameServer::start(
        core,
        ServerConfig {
            bind: "127.0.0.1:0".into(),
            key: Some("secret".into()),
        },
    )
    .unwrap()
}

#[test]
fn a_game_goes_on_over_a_bad_connection() {
    let d = tempfile::tempdir().unwrap();
    let srv = server(d.path());
    let bad = BadNet::start(
        srv.addr,
        Weather {
            loss: 0.1,
            delay_ms: 40.0,
            jitter_ms: 30.0,
        },
    )
    .unwrap();
    let addr = bad.addr.to_string();
    let mut a = GameClient::connect(&addr, "ana", "secret", &d.path().join("ca")).unwrap();
    let mut b = GameClient::connect(&addr, "ben", "secret", &d.path().join("cb")).unwrap();
    let t0 = Instant::now();
    let mut last = 0.0;
    let mut dug = None;
    // Ana walks, digs a hole, and stands still for the last seconds.
    let (mut ready_at, mut jumps, mut before) = (None, 0, None::<DVec3>);
    loop {
        let now = t0.elapsed().as_secs_f64();
        assert!(now < 40.0, "ready: {} {}", a.core.ready, b.core.ready);
        let ready = a.core.ready && b.core.ready && a.core.hud.is_none();
        if ready && ready_at.is_none() {
            ready_at = Some(now);
        }
        let playing = ready_at.map_or(0.0, |r| now - r);
        let walk = playing > 0.5 && playing < 5.0;
        let frame = now - last;
        let dir_xz = if walk { [1.0, 0.0] } else { [0.0, 0.0] };
        a.core.update(
            frame,
            Controls {
                dir_xz,
                ..Default::default()
            },
        );
        b.core.update(frame, Controls::default());
        last = now;
        let errors: Vec<String> = a.poll(now).into_iter().chain(b.poll(now)).collect();
        assert!(errors.is_empty(), "{errors:?}");
        if walk && dug.is_none() {
            let at = a.core.feet() + DVec3::new(0.0, 0.0, 1.5);
            a.core.act(Action::Dig {
                at: at.to_array(),
                radius: 0.4,
            });
            dug = Some(at);
        }
        // Ben sees Ana walk without jumps.
        if let Some(v) = b.core.view(now).iter().find(|e| e.id == a.core.entity) {
            let p = DVec3::from_array(v.pos);
            if playing > 1.5 && before.is_some_and(|q| p.distance(q) > 0.8 + 8.0 * frame) {
                jumps += 1;
            }
            before = Some(p);
        }
        if playing > 8.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
    assert_eq!(jumps, 0);
    // Everyone agrees in the end: where Ana is, and the hole.
    let (seen, own) = (before.unwrap(), a.core.predicted.pos());
    assert!(own.x > 10.0, "{own}");
    assert!(seen.distance(own) < 0.01, "ben sees {seen}, ana is at {own}");
    let hole = dug.unwrap() - DVec3::Y * 0.2;
    for c in [&a, &b] {
        assert_eq!(c.core.session.voxel_get(&[hole.to_array()]).unwrap()[0].material_name, "air");
        // The connection stalls for a moment at worst, not for a round trip
        // per lost packet.
        assert!(c.core.stats.longest_gap_ms < 2000.0, "{}", c.core.stats.longest_gap_ms);
    }
}

/// Take one player, show their hello to `f`, and answer with what it says.
fn in_between(f: impl AsyncFnOnce(Value) -> Value + Send + 'static) -> SocketAddr {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let e = quinn::Endpoint::server(quic::server_config().unwrap(), "127.0.0.1:0".parse().unwrap()).unwrap();
            tx.send(e.local_addr().unwrap()).unwrap();
            let conn = e.accept().await.unwrap().await.unwrap();
            let (mut w, mut r) = conn.accept_bi().await.unwrap();
            let (h, _) = quic::read_frame(&mut r, 9999, 0).await.unwrap();
            assert!(!String::from_utf8_lossy(&h).contains("secret"), "the key itself is never sent");
            let answer = f(serde_json::from_slice(&h).unwrap()).await;
            w.write_all(&wire::encode(&answer, &[]).unwrap()).await.unwrap();
            conn.closed().await;
        });
    });
    rx.recv().unwrap()
}

fn refusal(addr: SocketAddr, dir: &Path) -> String {
    let mut c = GameClient::connect(&addr.to_string(), "ana", "secret", dir).unwrap();
    let t0 = Instant::now();
    loop {
        let now = t0.elapsed().as_secs_f64();
        if let Some(e) = c.poll(now).into_iter().next() {
            assert!(c.lost() && !c.core.ready);
            return e;
        }
        assert!(now < 10.0, "no answer");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_server_without_the_key_is_not_trusted() {
    let d = tempfile::tempdir().unwrap();
    let addr = in_between(async |_| json!({"proof": "00".repeat(32)}));
    let e = refusal(addr, &d.path().join("c"));
    assert!(e.contains("does not know the join key"), "{e}");
}

/// Somebody in between passes the player's proof on to the real server:
/// it proves nothing on another connection.
#[test]
fn a_proof_cannot_be_passed_on() {
    let d = tempfile::tempdir().unwrap();
    let srv = server(d.path());
    let real = srv.addr;
    let addr = in_between(async move |hello| {
        let mut e = quinn::Endpoint::client("127.0.0.1:0".parse().unwrap()).unwrap();
        e.set_default_client_config(quic::client_config().unwrap());
        let conn = e.connect(real, "cubiq").unwrap().await.unwrap();
        let (mut w, mut r) = conn.open_bi().await.unwrap();
        w.write_all(&wire::encode(&hello, &[]).unwrap()).await.unwrap();
        let (h, _) = quic::read_frame(&mut r, 9999, 0).await.unwrap();
        serde_json::from_slice(&h).unwrap()
    });
    let e = refusal(addr, &d.path().join("c"));
    assert!(e.contains("wrong key"), "{e}");
}

/// A server whose game has `mb` MB of sounds, and the game's folder.
fn large(root: &Path, mb: usize) -> (GameServer, PathBuf) {
    let mut s = Session::new(SessionConfig {
        projects_root: Some(root.to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    let sounds = root.join("g/assets/sounds");
    std::fs::create_dir_all(&sounds).unwrap();
    let mut x = 1u64;
    for n in 0..mb * 4 {
        let noise = std::iter::repeat_with(|| {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (x >> 56) as u8
        });
        std::fs::write(sounds.join(format!("n{n}.ogg")), noise.take(256 << 10).collect::<Vec<u8>>()).unwrap();
    }
    let (world, files) = s.snapshot_files().unwrap();
    let core = ServerCore::new(&root.join("server"), &world, files, "test").unwrap();
    let cfg = ServerConfig {
        bind: "127.0.0.1:0".into(),
        key: Some("secret".into()),
    };
    (GameServer::start(core, cfg).unwrap(), root.join("g"))
}

/// Join and wait for the world; the client and the bytes it fetched.
fn enter(addr: &str, dir: &Path, others: Vec<PathBuf>) -> (GameClient, u64) {
    let progress = Arc::new(Progress::default());
    let mut c = GameClient::connect_with(addr, "ana", "secret", dir, others, progress.clone()).unwrap();
    let t0 = Instant::now();
    while !c.core.ready {
        let errors = c.poll(t0.elapsed().as_secs_f64());
        assert!(errors.is_empty() && !c.lost(), "{errors:?}");
        assert!(t0.elapsed().as_secs() < 60, "no world: {:?}", progress.bytes());
        std::thread::sleep(Duration::from_millis(5));
    }
    let (got, total) = progress.bytes();
    assert_eq!(got, total);
    (c, got)
}

/// Cubiq-Engine issue #273: who has the game's files is not sent them.
#[test]
fn only_missing_files_travel() {
    let d = tempfile::tempdir().unwrap();
    let (srv, game) = large(d.path(), 3);
    let addr = srv.addr.to_string();
    let copy = d.path().join("ca");
    let (a, fetched) = enter(&addr, &copy, vec![]);
    assert!(fetched >= 3 << 20, "{fetched}");
    let same = |f: &str| std::fs::read(copy.join(f)).unwrap() == std::fs::read(game.join(f)).unwrap();
    assert!(same("assets/sounds/n0.ogg") && same("assets/sounds/n11.ogg"));
    assert!(!files::got_dir(&copy).exists(), "nothing is kept twice");
    let gone = |mut c: GameClient| {
        c.close();
        drop(c);
        let t0 = Instant::now();
        while !srv.stats.lock().unwrap().players.is_empty() || t0.elapsed().as_millis() < 1200 {
            assert!(t0.elapsed().as_secs() < 20);
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    gone(a);
    // Again, with one file spoiled meanwhile.
    std::fs::write(copy.join("assets/sounds/n3.ogg"), b"spoiled").unwrap();
    let (a, fetched) = enter(&addr, &copy, vec![]);
    assert_eq!(fetched, 256 << 10);
    assert!(same("assets/sounds/n3.ogg"));
    assert!(a.core.stats.bytes_in < 1 << 20, "{}", a.core.stats.bytes_in);
    gone(a);
    // Never here, but the game is installed.
    let (a, fetched) = enter(&addr, &d.path().join("cb"), vec![game.clone()]);
    assert_eq!(fetched, 0);
    assert!(d.path().join("cb/assets/sounds/n5.ogg").exists());
    assert!(a.core.stats.bytes_in < 1 << 20, "{}", a.core.stats.bytes_in);
}

/// The files come over a bad connection, and what came before it broke
/// is not fetched again.
#[test]
fn fetching_goes_on_after_a_break() {
    let d = tempfile::tempdir().unwrap();
    let (srv, _) = large(d.path(), 3);
    let bad = BadNet::start(
        srv.addr,
        Weather {
            loss: 0.01,
            delay_ms: 10.0,
            jitter_ms: 5.0,
        },
    )
    .unwrap();
    let (addr, dir) = (bad.addr.to_string(), d.path().join("ca"));
    let progress = Arc::new(Progress::default());
    let mut a = GameClient::connect_with(&addr, "ana", "secret", &dir, vec![], progress.clone()).unwrap();
    let t0 = Instant::now();
    while progress.bytes().0 < 1 << 20 {
        assert!(a.poll(0.0).is_empty() && t0.elapsed().as_secs() < 60);
        assert!(
            !a.core.ready && srv.stats.lock().unwrap().players.is_empty(),
            "in the game only with all files"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    a.close();
    drop(a);
    std::thread::sleep(Duration::from_millis(500));
    let (_a, fetched) = enter(&addr, &dir, vec![]);
    assert!((1 << 20..=2 << 20).contains(&fetched), "{fetched}");
}

/// A file the snapshot only names was lost: the player asks for all.
#[test]
fn a_lost_file_is_sent_after_all() {
    let d = tempfile::tempdir().unwrap();
    let mut s = Session::new(SessionConfig {
        projects_root: Some(d.path().to_path_buf()),
    });
    s.project_create("g", None, "").unwrap();
    s.world_create("lvl", "flat", &json!({"height": 0}), 1, "", true).unwrap();
    std::fs::create_dir_all(d.path().join("g/assets/sounds")).unwrap();
    std::fs::write(d.path().join("g/assets/sounds/a.ogg"), b"la la").unwrap();
    let (world, project) = s.snapshot_files().unwrap();
    let mut core = ServerCore::new(&d.path().join("server"), &world, project, "test").unwrap();
    let has = [("assets/sounds/a.ogg".to_string(), files::hash(b"la la"))].into();
    core.connect_with(1, voxel_net::VERSION, "ana", true, Some(has)).unwrap();
    let mut a = ClientCore::new(&d.path().join("ca"), "ana");
    let mut problems = Vec::new();
    for _ in 0..3 {
        core.tick();
        for o in core.take_outgoing() {
            problems.extend(a.receive(o.msg, o.blob, 0.0).err());
        }
        for m in a.take_out() {
            core.handle(1, m);
        }
    }
    assert!(
        a.ready && problems[0].contains("no longer here: assets/sounds/a.ogg"),
        "{problems:?}"
    );
    assert_eq!(std::fs::read(d.path().join("ca/assets/sounds/a.ogg")).unwrap(), b"la la");
}
