//! A bad internet connection on this machine: passes UDP packets on to a
//! server, but loses some and delays the rest unevenly, so they also
//! arrive in the wrong order. For testing games (`cubiq bots --loss`).

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default)]
pub struct Weather {
    /// Part of the packets lost, each way, 0 to 1.
    pub loss: f64,
    /// Every packet takes this long, each way, milliseconds...
    pub delay_ms: f64,
    /// ...and up to this much longer.
    pub jitter_ms: f64,
}

pub struct BadNet {
    /// Connect here instead of to the server.
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl BadNet {
    pub fn start(server: SocketAddr, w: Weather) -> std::io::Result<Self> {
        let front = UdpSocket::bind("127.0.0.1:0")?;
        front.set_nonblocking(true)?;
        let addr = front.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("bad-net".into())
            .spawn(move || run(&front, server, w, &s2))?;
        Ok(Self {
            addr,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for BadNet {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// When it goes on, its number, the player it is from or for, whether it
/// goes to the server, and what it holds.
type Packet = (Instant, u64, SocketAddr, bool, Vec<u8>);

fn run(front: &UdpSocket, server: SocketAddr, w: Weather, stop: &AtomicBool) {
    let mut backs: HashMap<SocketAddr, UdpSocket> = HashMap::new();
    let mut air: BinaryHeap<Reverse<Packet>> = BinaryHeap::new();
    let (mut seed, mut count) = (0x9E37_79B9_7F4A_7C15u64, 0u64);
    let mut random = move || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut buf = vec![0; 65536];
    while !stop.load(Ordering::Relaxed) {
        let mut idle = true;
        let mut take = |player: SocketAddr, up: bool, b: &[u8]| {
            count += 1;
            if random() >= w.loss {
                let ms = w.delay_ms + random() * w.jitter_ms;
                let at = Instant::now() + Duration::from_secs_f64(ms / 1000.0);
                air.push(Reverse((at, count, player, up, b.to_vec())));
            }
        };
        while let Ok((n, from)) = front.recv_from(&mut buf) {
            idle = false;
            if let std::collections::hash_map::Entry::Vacant(e) = backs.entry(from) {
                let local = if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
                let Ok(s) = UdpSocket::bind(local) else { continue };
                if s.set_nonblocking(true).is_err() {
                    continue;
                }
                e.insert(s);
            }
            take(from, true, &buf[..n]);
        }
        for (player, s) in &backs {
            while let Ok((n, _)) = s.recv_from(&mut buf) {
                idle = false;
                take(*player, false, &buf[..n]);
            }
        }
        while air.peek().is_some_and(|p| p.0.0 <= Instant::now()) {
            if let Some(Reverse((_, _, player, up, b))) = air.pop() {
                let _ = if up {
                    backs[&player].send_to(&b, server)
                } else {
                    front.send_to(&b, player)
                };
            }
        }
        if idle {
            std::thread::sleep(Duration::from_micros(500));
        }
    }
}
