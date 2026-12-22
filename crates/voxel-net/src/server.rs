//! The TCP game server: accepts players and ticks [`ServerCore`] in real
//! time, 30 times a second.

use std::collections::HashMap;
use std::io::BufReader;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::compact;
use crate::core::{ClientId, LogLine, ServerCore};
use crate::proto::{ClientMsg, ServerMsg};

/// A client whose outgoing queue grows past this is dropped (it stopped
/// reading).
const MAX_BACKLOG: usize = 600;
/// Waiting messages go out in one write up to about this many bytes.
const WRITE_TOGETHER: usize = 64 << 10;

#[derive(Clone, Debug, Default)]
pub struct ServerStats {
    pub tick: u64,
    pub players: Vec<String>,
    /// Average of the last second.
    pub tick_ms: f64,
    pub bytes_in_per_s: f64,
    pub bytes_out_per_s: f64,
}

pub struct ServerConfig {
    /// Address to listen on: "127.0.0.1:0" for single player on this
    /// machine, "0.0.0.0:7800" to let others join.
    pub bind: String,
    /// Players must give this key; None lets anyone in (local play).
    pub key: Option<String>,
}

pub struct GameServer {
    pub addr: SocketAddr,
    pub key: Option<String>,
    pub stats: Arc<Mutex<ServerStats>>,
    pub log: Receiver<LogLine>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    control: Sender<In>,
}

/// A message on its way to a client, encoded by the thread that writes to
/// it (so the game's tick does not wait for that).
type Out = (ServerMsg, Vec<u8>);

enum In {
    Join {
        id: ClientId,
        version: u32,
        name: String,
        key: String,
        out: Sender<Out>,
    },
    Msg(ClientId, ClientMsg, usize),
    Gone(ClientId),
    With(Box<dyn FnOnce(&mut ServerCore) + Send>),
}

impl GameServer {
    /// Start serving `core`.
    pub fn start(mut core: ServerCore, cfg: ServerConfig) -> Result<Self, String> {
        let listener = TcpListener::bind(&cfg.bind).map_err(|e| format!("cannot listen on {}: {e}", cfg.bind))?;
        let addr = listener.local_addr().map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Mutex::new(ServerStats::default()));
        let (in_tx, in_rx) = unbounded::<In>();
        let control = in_tx.clone();
        let (log_tx, log) = unbounded();
        let mut threads = Vec::new();
        let sent = Arc::new(AtomicU64::new(0));

        // Accept: read the hello, then a reader and a writer per client.
        {
            let (stop, sent) = (stop.clone(), sent.clone());
            threads.push(
                std::thread::Builder::new()
                    .name("game-accept".into())
                    .spawn(move || {
                        let mut next_id: ClientId = 1;
                        while !stop.load(Ordering::Relaxed) {
                            match listener.accept() {
                                Ok((s, _)) => {
                                    let id = next_id;
                                    next_id += 1;
                                    let (in_tx, sent) = (in_tx.clone(), sent.clone());
                                    let _ = std::thread::Builder::new()
                                        .name("game-conn".into())
                                        .spawn(move || serve_conn(id, s, in_tx, sent));
                                }
                                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                    std::thread::sleep(Duration::from_millis(30));
                                }
                                Err(_) => std::thread::sleep(Duration::from_millis(100)),
                            }
                        }
                    })
                    .map_err(|e| e.to_string())?,
            );
        }

        // Tick.
        {
            let (stop, stats, key) = (stop.clone(), stats.clone(), cfg.key.clone());
            threads.push(
                std::thread::Builder::new()
                    .name("game-tick".into())
                    .spawn(move || {
                        let dt = Duration::from_secs_f64(voxel_sim::DT);
                        let mut next = Instant::now();
                        let mut outs: HashMap<ClientId, Sender<Out>> = HashMap::new();
                        let (mut win_start, mut bin, mut ticks, mut tick_sum) = (Instant::now(), 0u64, 0u32, 0.0);
                        while !stop.load(Ordering::Relaxed) {
                            for m in in_rx.try_iter() {
                                match m {
                                    In::Join {
                                        id,
                                        version,
                                        name,
                                        key: k,
                                        out,
                                    } => {
                                        let ok = key.as_ref().is_none_or(|want| *want == k);
                                        outs.insert(id, out);
                                        if let Err(reason) = core.connect(id, version, &name, ok) {
                                            let _ = outs[&id].send((ServerMsg::Refused { reason: reason.clone() }, Vec::new()));
                                            outs.remove(&id);
                                            let _ = log_tx.send(LogLine::Info(format!("refused {name}: {reason}")));
                                        }
                                    }
                                    In::Msg(id, m, n) => {
                                        bin += n as u64;
                                        core.handle(id, m);
                                    }
                                    In::With(f) => f(&mut core),
                                    In::Gone(id) => {
                                        outs.remove(&id);
                                        core.disconnect(id);
                                    }
                                }
                            }
                            core.tick();
                            for o in core.take_outgoing() {
                                let Some(tx) = outs.get(&o.to) else { continue };
                                if tx.len() > MAX_BACKLOG {
                                    outs.remove(&o.to);
                                    core.disconnect(o.to);
                                    continue;
                                }
                                let _ = tx.send((o.msg, o.blob));
                            }
                            for l in core.log.drain(..) {
                                let _ = log_tx.send(l);
                            }
                            ticks += 1;
                            tick_sum += core.tick_ms;
                            let el = win_start.elapsed().as_secs_f64();
                            if el >= 1.0 {
                                let mut s = stats.lock().unwrap();
                                s.tick = core.sim.tick;
                                s.players = core.clients.values().map(|c| c.name.clone()).collect();
                                s.tick_ms = tick_sum / ticks as f64;
                                s.bytes_in_per_s = bin as f64 / el;
                                s.bytes_out_per_s = sent.swap(0, Ordering::Relaxed) as f64 / el;
                                (win_start, bin, ticks, tick_sum) = (Instant::now(), 0, 0, 0.0);
                            }
                            next += dt;
                            let now = Instant::now();
                            if next > now {
                                std::thread::sleep(next - now);
                            } else if now - next > Duration::from_millis(250) {
                                // Far behind (a stall): skip ahead instead of racing.
                                next = now;
                            }
                        }
                    })
                    .map_err(|e| e.to_string())?,
            );
        }
        Ok(Self {
            addr,
            key: cfg.key,
            stats,
            log,
            stop,
            threads,
            control,
        })
    }

    /// Run `f` on the server's core between ticks: swap the game rules
    /// (script reload), inspect or change the game.
    pub fn with_core(&self, f: impl FnOnce(&mut ServerCore) + Send + 'static) {
        let _ = self.control.send(In::With(Box::new(f)));
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

impl Drop for GameServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn serve_conn(id: ClientId, s: TcpStream, in_tx: Sender<In>, sent: Arc<AtomicU64>) {
    s.set_nonblocking(false).ok();
    s.set_nodelay(true).ok();
    s.set_read_timeout(Some(Duration::from_secs(5))).ok();
    let mut r = BufReader::new(match s.try_clone() {
        Ok(c) => c,
        Err(_) => return,
    });
    let Ok((ClientMsg::Hello { version, name, key }, _)) = compact::read_client(&mut r) else {
        return;
    };
    s.set_read_timeout(None).ok();
    let (out_tx, out_rx) = unbounded::<Out>();
    let mut w = match s.try_clone() {
        Ok(c) => c,
        Err(_) => return,
    };
    let _ = std::thread::Builder::new().name("game-write".into()).spawn(move || {
        use std::io::Write;
        let mut encoder = compact::Encoder::default();
        while let Ok(first) = out_rx.recv() {
            // Whatever else is waiting goes in the same write.
            let mut b = Vec::new();
            let mut next = Some(first);
            while let Some((m, blob)) = next {
                match encoder.encode(m, &blob) {
                    Ok(f) => b.extend(f),
                    Err(e) => log::error!("a message could not be written: {e}"),
                }
                next = if b.len() < WRITE_TOGETHER { out_rx.try_recv().ok() } else { None };
            }
            sent.fetch_add(b.len() as u64, Ordering::Relaxed);
            if w.write_all(&b).and_then(|_| w.flush()).is_err() {
                break;
            }
        }
        let _ = w.shutdown(std::net::Shutdown::Both);
    });
    if in_tx
        .send(In::Join {
            id,
            version,
            name,
            key,
            out: out_tx,
        })
        .is_err()
    {
        return;
    }
    while let Ok((m, n)) = compact::read_client(&mut r) {
        if in_tx.send(In::Msg(id, m, n)).is_err() {
            break;
        }
    }
    let _ = in_tx.send(In::Gone(id));
}
