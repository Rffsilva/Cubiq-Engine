//! The game server: takes players (see [`crate::quic`]) and ticks [`ServerCore`] in real
//! time, 30 times a second.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};

use crate::core::{ClientId, LogLine, ServerCore};
use crate::host::{Host, Invite};
use crate::proto::{ClientMsg, ServerMsg};
use crate::{compact, fast, fetch, quic, wire};

/// A client whose outgoing queue has grown past this is dropped when it
/// takes nothing for [`STUCK`] (it stopped reading): one that is slow but
/// gets on, with a large world on the way, is not.
const MAX_BACKLOG: usize = 600;
const STUCK: Duration = Duration::from_secs(10);
/// Past this it is dropped in any case: it will not catch up.
const HOPELESS: usize = 6000;
/// Largest hello, and largest message from a player, bytes.
const MAX_HELLO: u32 = 4 << 10;
const MAX_FROM_CLIENT: u32 = 1 << 20;
/// Threads that write and encrypt messages.
const NET_THREADS: usize = 3;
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
    stop_net: Option<tokio::sync::oneshot::Sender<()>>,
    /// See [`ServerCore::game_id`].
    pub game_id: String,
}

/// A message on its way to a client, encoded by the thread that writes to
/// it (so the game's tick does not wait for that).
type Out = (ServerMsg, Vec<u8>);

/// Where the game puts messages for one player.
struct OutTx {
    tx: tokio::sync::mpsc::UnboundedSender<Out>,
    /// Messages not sent yet.
    waiting: Arc<AtomicUsize>,
    /// Bytes the connection took.
    taken: Arc<AtomicU64>,
    /// How many that were when they last grew, and when.
    seen: (u64, Instant),
}

impl OutTx {
    fn send(&self, o: Out) {
        self.waiting.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(o);
    }

    /// The player no longer reads what is sent.
    fn stuck(&mut self) -> bool {
        let taken = self.taken.load(Ordering::Relaxed);
        let waiting = self.waiting.load(Ordering::Relaxed);
        if taken != self.seen.0 || waiting <= MAX_BACKLOG {
            self.seen = (taken, Instant::now());
        }
        waiting > HOPELESS || self.seen.1.elapsed() > STUCK
    }
}

enum In {
    Join {
        id: ClientId,
        version: u32,
        name: String,
        key_ok: bool,
        /// The assets they fetched (see [`crate::fetch`]).
        has: Option<HashMap<String, crate::files::Hash>>,
        out: OutTx,
    },
    Msg(ClientId, ClientMsg, usize),
    Gone(ClientId),
    With(Box<dyn FnOnce(&mut ServerCore) + Send>),
}

impl GameServer {
    /// Start serving `core`.
    pub fn start(mut core: ServerCore, cfg: ServerConfig) -> Result<Self, String> {
        let game_id = core.game_id.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Mutex::new(ServerStats::default()));
        let (in_tx, in_rx) = unbounded::<In>();
        let control = in_tx.clone();
        let (log_tx, log) = unbounded();
        let mut threads = Vec::new();
        let sent = Arc::new(AtomicU64::new(0));
        let next_id = Arc::new(AtomicU64::new(1));

        // The network: its own threads, taking players and serving them.
        let bind: SocketAddr = cfg.bind.parse().map_err(|e| format!("cannot listen on {}: {e}", cfg.bind))?;
        let (stop_net, stopped) = tokio::sync::oneshot::channel();
        let (up, started) = crossbeam_channel::bounded(1);
        let net = Net {
            game: in_tx,
            key: cfg.key.clone(),
            sent: sent.clone(),
            next_id,
        };
        let own_net = net.clone();
        let friends = Arc::new(Mutex::new(None));
        let endpoint_for_friends = friends.clone();
        threads.push(
            std::thread::Builder::new()
                .name("game-net".into())
                .spawn(move || {
                    let start = || {
                        let rt = tokio::runtime::Builder::new_multi_thread()
                            .worker_threads(NET_THREADS)
                            .thread_name("game-net")
                            .enable_all()
                            .build()?;
                        let endpoint = listen(rt.handle(), bind)?;
                        let addr = endpoint.local_addr()?;
                        Ok::<_, Error>((rt, endpoint, addr))
                    };
                    match start() {
                        Ok((rt, endpoint, addr)) => {
                            let _ = up.send(Ok((addr, rt.handle().clone())));
                            rt.block_on(async {
                                tokio::select! { _ = accept(&endpoint, &net) => {}, _ = stopped => {} }
                                shut(&endpoint).await;
                                let hosted = friends.lock().unwrap().take();
                                if let Some(e) = hosted {
                                    shut(&e).await;
                                }
                            });
                            rt.shutdown_background();
                        }
                        Err(e) => {
                            let _ = up.send(Err(format!("cannot listen on {bind}: {e}")));
                        }
                    }
                })
                .map_err(|e| e.to_string())?,
        );
        let (addr, rt) = started.recv().map_err(|e| e.to_string())??;
        // A server others already reach has its invite; one for this
        // computer only can be opened to them later.
        let always = cfg.key.clone().filter(|_| !addr.ip().is_loopback());
        core.host = Some(Box::new(Door {
            rt,
            net: own_net,
            always: always.map(|k| Invite::new(addr.port(), k)),
            endpoint: endpoint_for_friends,
            invite: None,
            announcer: None,
        }));

        // Tick.
        {
            let (stop, stats) = (stop.clone(), stats.clone());
            threads.push(
                std::thread::Builder::new()
                    .name("game-tick".into())
                    .spawn(move || {
                        let dt = Duration::from_secs_f64(voxel_sim::DT);
                        let mut next = Instant::now();
                        let mut outs: HashMap<ClientId, OutTx> = HashMap::new();
                        let (mut win_start, mut bin, mut ticks, mut tick_sum) = (Instant::now(), 0u64, 0u32, 0.0);
                        while !stop.load(Ordering::Relaxed) {
                            for m in in_rx.try_iter() {
                                match m {
                                    In::Join {
                                        id,
                                        version,
                                        name,
                                        key_ok,
                                        has,
                                        out,
                                    } => {
                                        outs.insert(id, out);
                                        if let Err(reason) = core.connect_with(id, version, &name, key_ok, has) {
                                            outs[&id].send((ServerMsg::Refused { reason: reason.clone() }, Vec::new()));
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
                                let Some(tx) = outs.get_mut(&o.to) else { continue };
                                if tx.stuck() {
                                    outs.remove(&o.to);
                                    core.disconnect(o.to);
                                    continue;
                                }
                                tx.send((o.msg, o.blob));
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
            stop_net: Some(stop_net),
            game_id,
        })
    }

    /// Run `f` on the server's core between ticks: swap the game rules
    /// (script reload), inspect or change the game.
    pub fn with_core(&self, f: impl FnOnce(&mut ServerCore) + Send + 'static) {
        let _ = self.control.send(In::With(Box::new(f)));
    }

    /// Ask the game something and wait for the answer (at most a tick,
    /// unless the game is stuck).
    fn ask<R: Send + 'static>(&self, f: impl FnOnce(&mut ServerCore) -> R + Send + 'static) -> Option<R> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.with_core(move |core| {
            let _ = tx.send(f(core));
        });
        rx.recv_timeout(Duration::from_secs(5)).ok()
    }

    /// Let others into the running game (see [`Host::open`]).
    pub fn host(&self, port: Option<u16>, key: Option<String>) -> Result<Invite, String> {
        self.ask(move |core| core.host.as_mut().map(|h| h.open(port, key)))
            .flatten()
            .unwrap_or_else(|| Err("the game does not answer".into()))
    }

    /// Open games of the same game on the local network (see
    /// [`ServerCore::nearby`]) without waiting for the game: `own_port` is
    /// this game's, when it is hosted, left out.
    pub fn nearby(&self, own_port: Option<u16>) -> Result<Vec<crate::lan::Nearby>, String> {
        let mut v = crate::lan::seen(crate::lan::BEACON_PORT, own_port)?;
        v.retain(|n| n.game == self.game_id);
        Ok(v)
    }

    /// Joining another game failed: the game's scripts hear it
    /// (`join_failed`, see [`ServerCore::join_failed`]).
    pub fn join_failed(&self, address: String, why: String) {
        self.with_core(move |core| core.join_failed(&address, &why));
    }

    /// How others join, while they can.
    pub fn invite(&self) -> Option<Invite> {
        self.ask(|core| core.host.as_ref().and_then(|h| h.invite())).flatten()
    }

    /// Close the game to others again (see [`Host::close`]).
    pub fn stop_hosting(&self) -> bool {
        self.ask(|core| core.host.as_mut().is_some_and(|h| h.close())).unwrap_or(false)
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(s) = self.stop_net.take() {
            let _ = s.send(());
        }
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

type Error = Box<dyn std::error::Error + Send + Sync>;

/// What the connections share.
#[derive(Clone)]
struct Net {
    game: Sender<In>,
    key: Option<String>,
    /// Bytes sent.
    sent: Arc<AtomicU64>,
    /// The next player's id, over all endpoints of the game.
    next_id: Arc<AtomicU64>,
}

impl Net {
    fn tell(&self, m: In) -> Result<(), Error> {
        self.game.send(m).map_err(|_| "the game ended".into())
    }
}

fn listen(rt: &tokio::runtime::Handle, bind: SocketAddr) -> Result<quinn::Endpoint, Error> {
    let _in = rt.enter();
    Ok(quinn::Endpoint::server(quic::server_config()?, bind)?)
}

/// Take players until the endpoint closes.
async fn accept(endpoint: &quinn::Endpoint, net: &Net) {
    while let Some(c) = endpoint.accept().await {
        let net = net.clone();
        let id: ClientId = net.next_id.fetch_add(1, Ordering::Relaxed);
        tokio::spawn(async move {
            if let Ok(conn) = c.await {
                if let Err(e) = serve_conn(id, &conn, &net).await {
                    log::info!("connection {id} ended: {e}");
                }
                let _ = net.game.send(In::Gone(id));
                conn.close(0u8.into(), b"");
            }
        });
    }
}

/// Close an endpoint and tell its players.
async fn shut(endpoint: &quinn::Endpoint) {
    endpoint.close(0u8.into(), b"the server stopped");
    let _ = tokio::time::timeout(Duration::from_millis(500), endpoint.wait_idle()).await;
}

/// The way in for others: a second endpoint of the same game, open while
/// it is hosted (`game.host`).
struct Door {
    rt: tokio::runtime::Handle,
    net: Net,
    /// The invite of a server that is open to others all the time.
    always: Option<Invite>,
    /// Shared with the network thread, which closes it with the game.
    endpoint: Arc<Mutex<Option<quinn::Endpoint>>>,
    invite: Option<Invite>,
    /// Says on the local network that the game is open.
    announcer: Option<crate::lan::Announcer>,
}

impl Host for Door {
    fn open(&mut self, port: Option<u16>, key: Option<String>) -> Result<Invite, String> {
        if let Some(i) = self.invite() {
            return Ok(i);
        }
        let any = |port: u16| SocketAddr::from(([0, 0, 0, 0], port));
        let endpoint = match port {
            Some(p) => listen(&self.rt, any(p)).map_err(|e| format!("cannot listen on port {p}: {e}"))?,
            None => listen(&self.rt, any(crate::DEFAULT_PORT))
                .or_else(|_| listen(&self.rt, any(0)))
                .map_err(|e| format!("cannot listen on any port: {e}"))?,
        };
        let port = endpoint.local_addr().map_err(|e| e.to_string())?.port();
        let key = key.unwrap_or_else(crate::new_key);
        let net = Net {
            key: Some(key.clone()),
            ..self.net.clone()
        };
        let taking = endpoint.clone();
        self.rt.spawn(async move { accept(&taking, &net).await });
        let invite = Invite::new(port, key);
        *self.endpoint.lock().unwrap() = Some(endpoint);
        self.invite = Some(invite.clone());
        Ok(invite)
    }

    fn invite(&self) -> Option<Invite> {
        self.always.clone().or_else(|| self.invite.clone())
    }

    fn close(&mut self) -> bool {
        self.invite = None;
        let Some(endpoint) = self.endpoint.lock().unwrap().take() else {
            return false;
        };
        endpoint.close(0u8.into(), b"the host closed the game to others");
        true
    }

    fn announce(&mut self, beacon: Option<crate::lan::Beacon>) {
        match (beacon, &self.announcer) {
            (None, _) => self.announcer = None,
            (Some(b), Some(a)) => a.set(b),
            (Some(b), None) => match crate::lan::Announcer::start(b, crate::lan::BEACON_PORT) {
                Ok(a) => self.announcer = Some(a),
                Err(e) => log::warn!("cannot announce the game on the network: {e}"),
            },
        }
    }

    fn nearby(&mut self) -> Result<Vec<crate::lan::Nearby>, String> {
        crate::lan::seen(crate::lan::BEACON_PORT, self.invite().map(|i| i.port))
    }
}

async fn serve_conn(id: ClientId, conn: &quinn::Connection, net: &Net) -> Result<(), Error> {
    let hello = async {
        let (w, mut r) = conn.accept_bi().await?;
        let (h, _) = quic::read_frame(&mut r, MAX_HELLO, 0).await?;
        Ok::<_, Error>((w, r, serde_json::from_slice::<ClientMsg>(&h)?))
    };
    let (mut w, mut r, hello) = tokio::time::timeout(Duration::from_secs(5), hello).await??;
    let ClientMsg::Hello { version, name, key: proof } = hello else {
        return Err("no hello".into());
    };
    let key_ok = net.key.as_ref().is_none_or(|k| quic::proves(conn, k, quic::End::Player, &proof));
    if key_ok {
        // The player's turn to check that this is the right server.
        let p = quic::proof(conn, net.key.as_deref().unwrap_or_default(), quic::End::Server)?;
        w.write_all(&wire::encode(&serde_json::json!({ "proof": p }), &[])?).await?;
    }
    let mut has = None;
    if key_ok {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let who = name.clone();
        net.tell(In::With(Box::new(move |core| {
            let _ = tx.send(core.assets_for(version, &who));
        })))?;
        if let Some(assets) = rx.await? {
            has = Some(fetch::give(&mut w, &mut r, &assets, &net.sent).await?);
        }
    }
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Out>();
    let waiting = Arc::new(AtomicUsize::new(0));
    let taken = Arc::new(AtomicU64::new(0));
    let out = OutTx {
        tx,
        waiting: waiting.clone(),
        taken: taken.clone(),
        seen: (0, Instant::now()),
    };
    net.tell(In::Join {
        id,
        version,
        name,
        key_ok,
        has,
        out,
    })?;
    let fast = Mutex::new(fast::Sender::default());
    let write = send_all(conn, w, rx, &fast, &waiting, &taken, &net.sent);
    let read = async {
        loop {
            let (h, _) = quic::read_frame(&mut r, MAX_FROM_CLIENT, 0).await?;
            let n = 8 + h.len();
            net.tell(In::Msg(id, serde_json::from_slice(&h)?, n))?;
        }
    };
    let inputs = async {
        loop {
            let b = conn.read_datagram().await?;
            // Nonsense in a datagram is ignored: it says nothing about
            // the next one.
            let Ok((acks, inputs)) = fast::decode_inputs(&b) else { continue };
            fast.lock().unwrap().got(acks);
            let mut n = b.len();
            for i in inputs {
                // The game skips the ones it already had.
                net.tell(In::Msg(id, ClientMsg::Input(i), std::mem::take(&mut n)))?;
            }
        }
    };
    tokio::select! { e = write => e, e = read => e, e = inputs => e }
}

/// Send a player everything the game has for them, until it has no more:
/// movement at once in datagrams, the rest in order over the stream.
async fn send_all(
    conn: &quinn::Connection,
    mut w: quinn::SendStream,
    mut rx: tokio::sync::mpsc::UnboundedReceiver<Out>,
    fast: &Mutex<fast::Sender>,
    waiting: &AtomicUsize,
    taken: &AtomicU64,
    sent: &AtomicU64,
) -> Result<(), Error> {
    let (tx, mut slow) = tokio::sync::mpsc::unbounded_channel::<Out>();
    let split = async {
        while let Some((m, blob)) = rx.recv().await {
            let m = match m {
                ServerMsg::State(s) => {
                    let max = conn.max_datagram_size().unwrap_or(1100);
                    let (datagrams, rest) = fast.lock().unwrap().split(s, max);
                    for d in datagrams {
                        sent.fetch_add(d.len() as u64, Ordering::Relaxed);
                        // One that cannot go is as good as lost.
                        let _ = conn.send_datagram(d.into());
                    }
                    match rest {
                        Some(s) => ServerMsg::State(s),
                        None => {
                            waiting.fetch_sub(1, Ordering::Relaxed);
                            continue;
                        }
                    }
                }
                m => m,
            };
            tx.send((m, blob))?;
        }
        drop(tx);
        Ok::<_, Error>(())
    };
    let write = async {
        let mut encoder = compact::Encoder::default();
        while let Some(first) = slow.recv().await {
            // Whatever else is waiting goes in the same write.
            let (mut b, mut count) = (Vec::new(), 0);
            let mut next = Some(first);
            while let Some((m, blob)) = next {
                b.extend(encoder.encode(m, &blob)?);
                count += 1;
                next = if b.len() < WRITE_TOGETHER { slow.try_recv().ok() } else { None };
            }
            sent.fetch_add(b.len() as u64, Ordering::Relaxed);
            for piece in b.chunks(WRITE_TOGETHER) {
                w.write_all(piece).await?;
                taken.fetch_add(piece.len() as u64, Ordering::Relaxed);
            }
            waiting.fetch_sub(count, Ordering::Relaxed);
        }
        // The last words (why a player is refused) should arrive.
        w.finish()?;
        let _ = tokio::time::timeout(Duration::from_secs(2), w.stopped()).await;
        Ok::<_, Error>(())
    };
    tokio::try_join!(split, write)?;
    Ok(())
}
