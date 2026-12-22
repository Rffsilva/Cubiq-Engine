//! Games over a bad or hostile connection: packets lost, late and out of
//! order, and somebody sitting in between.

use std::net::SocketAddr;
use std::path::Path;
use std::time::{Duration, Instant};

use glam::DVec3;
use serde_json::{Value, json};
use voxel_api::{Session, SessionConfig};
use voxel_net::badnet::{BadNet, Weather};
use voxel_net::client::{Controls, GameClient};
use voxel_net::core::ServerCore;
use voxel_net::proto::Action;
use voxel_net::server::{GameServer, ServerConfig};
use voxel_net::{quic, wire};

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
