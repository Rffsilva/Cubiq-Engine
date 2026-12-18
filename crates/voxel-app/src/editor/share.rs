//! Shared editing: two or more editors on one world over the network.
//!
//! The host (`cubiq edit <project> --share 0.0.0.0:7790`) owns the
//! project and runs every command. A joiner (`cubiq edit <folder> --join
//! host:7790 --key KEY --author sam`) receives a copy of the project files,
//! then every new journal entry, and keeps a read-only replica it renders
//! locally. The joiner's tools send their commands to the host, which runs
//! them under the joiner's name, so undo stays per person.
//!
//! This is the roadmap's Gate 1 test of the multiplayer promise: the
//! journal is the network protocol. It is meant for a trusted network
//! (home or office LAN, or a VPN); the join key keeps out accidental
//! connections, not attackers, and traffic is not encrypted.
//!
//! Wire format: frames of `[u32 header length][JSON header][u32 blob
//! length][blob]`, little endian. Blobs carry file and model bytes.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use serde::{Deserialize, Serialize};
use voxel_api::ops::Record;
use voxel_api::session::entities::{EntityPlace, EntityUpdate};
use voxel_api::session::replica::check_author_name;
use voxel_api::{ApiResult, Cancel, EditOp, Event, Session, SessionHandle, Vec3m};
use voxel_project::journal::Entry;

const VERSION: u32 = 1;
const MAX_HEADER: u32 = 64 << 20;
const MAX_BLOB: u32 = 600 << 20;
/// Written into a joiner's folder; only such folders are overwritten.
pub const MARKER: &str = ".voxel/replica-of.txt";

/// Log lines for the editor: (is an error, text).
pub type LogTx = Sender<(bool, String)>;

/// A change a joiner asks the host to make.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Cmd {
    Edit { ops: Vec<EditOp>, label: String },
    Undo,
    Redo,
    Checkpoint { name: String },
    PrefabFromRegion { name: String, min: Vec3m, max: Vec3m, trim: bool },
    PrefabDelete { name: String },
    EntityPlace(EntityPlace),
    EntityUpdate(Box<EntityUpdate>),
    EntityDelete { id: u32 },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
enum Msg {
    Hello {
        version: u32,
        author: String,
        key: String,
    },
    Welcome {
        host_author: String,
        project: String,
    },
    Refused {
        reason: String,
    },
    /// Files follow in the blob, in order.
    Snapshot {
        world: String,
        files: Vec<(String, u64)>,
    },
    /// A model blob (`.vxm`) the next entries need.
    Model {
        hash: String,
    },
    Entries {
        entries: Vec<Entry<Record>>,
    },
    Command {
        id: u64,
        cmd: Cmd,
    },
    Reply {
        id: u64,
        ok: bool,
        text: String,
    },
    /// The joiner's copy went wrong: send a fresh snapshot.
    Resync,
    /// The world's entities.toml follows in the blob.
    Entities,
}

fn write_msg(w: &mut impl Write, m: &Msg, blob: &[u8]) -> std::io::Result<()> {
    let h = serde_json::to_vec(m).map_err(std::io::Error::other)?;
    let mut buf = Vec::with_capacity(8 + h.len());
    buf.extend((h.len() as u32).to_le_bytes());
    buf.extend(&h);
    buf.extend((blob.len() as u32).to_le_bytes());
    w.write_all(&buf)?;
    w.write_all(blob)?;
    w.flush()
}

fn read_msg(r: &mut impl Read) -> std::io::Result<(Msg, Vec<u8>)> {
    let mut n = [0u8; 4];
    r.read_exact(&mut n)?;
    let hl = u32::from_le_bytes(n);
    if hl > MAX_HEADER {
        return Err(std::io::Error::other("message header too large"));
    }
    let mut h = vec![0; hl as usize];
    r.read_exact(&mut h)?;
    r.read_exact(&mut n)?;
    let bl = u32::from_le_bytes(n);
    if bl > MAX_BLOB {
        return Err(std::io::Error::other("message body too large"));
    }
    let mut b = vec![0; bl as usize];
    r.read_exact(&mut b)?;
    let m = serde_json::from_slice(&h).map_err(std::io::Error::other)?;
    Ok((m, b))
}

/// A random join key: 12 hex characters.
pub fn new_key() -> String {
    let mut b = [0u8; 6];
    if getrandom::fill(&mut b).is_err() {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        b.copy_from_slice(&blake3::hash(format!("{t:?}{}", std::process::id()).as_bytes()).as_bytes()[..6]);
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Run a joiner's command on the host session.
fn run_cmd(s: &mut Session, author: &str, cmd: Cmd) -> ApiResult<String> {
    match cmd {
        Cmd::Edit { ops, label } => s.edit(author, &ops, Some(&label)).map(|r| format!("edit #{}: {}", r.seq, label)),
        Cmd::Undo => s.undo(author).map(|r| format!("undo #{}", r.target)),
        Cmd::Redo => s.redo(author).map(|r| format!("redo #{}", r.target)),
        Cmd::Checkpoint { name } => s.checkpoint(author, &name).map(|c| format!("checkpoint {}", c.name)),
        Cmd::PrefabFromRegion { name, min, max, trim } => s
            .prefab_from_region(&name, min, max, &format!("made by {author}"), trim, false, &Cancel::default())
            .map(|p| format!("saved prefab {}", p.name)),
        Cmd::PrefabDelete { name } => s.prefab_delete(&name).map(|_| format!("deleted prefab {name}")),
        Cmd::EntityPlace(e) => s.entity_place(&e).map(|e| format!("placed {} #{}", e.kind, e.id)),
        Cmd::EntityUpdate(e) => s.entity_update(&e).map(|e| format!("changed {} #{}", e.kind, e.id)),
        Cmd::EntityDelete { id } => s.entity_delete(id).map(|_| format!("deleted entity #{id}")),
    }
}

// ------------------------------------------------------------------ host

struct Peer {
    author: String,
    out: TcpStream,
    /// Last journal entry this joiner has.
    seq: u64,
    /// Model blobs it has.
    models: HashSet<String>,
    alive: bool,
}

pub struct Host {
    pub addr: SocketAddr,
    pub key: String,
    peers: Arc<Mutex<Vec<Peer>>>,
    stop: Arc<AtomicBool>,
}

impl Host {
    pub fn joined(&self) -> Vec<String> {
        self.peers
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.alive)
            .map(|p| p.author.clone())
            .collect()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        for p in self.peers.lock().unwrap().iter() {
            let _ = p.out.shutdown(std::net::Shutdown::Both);
        }
        // Wake the accept loop.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
    }
}

/// Send a snapshot of the host's open world, and the models in it.
fn send_snapshot(handle: &SessionHandle, p: &mut Peer) -> Result<(), String> {
    let (world, files, seq) = handle
        .call(|s| {
            let (w, f) = s.snapshot_files()?;
            Ok((w, f, s.journal_seq()?))
        })
        .map_err(|e| e.to_string())?;
    let mut blob = Vec::new();
    let mut list = Vec::new();
    p.models.clear();
    for (path, bytes) in files {
        if let Some(h) = path.strip_prefix("assets/models/").and_then(|f| f.strip_suffix(".vxm")) {
            p.models.insert(h.to_string());
        }
        list.push((path, bytes.len() as u64));
        blob.extend(bytes);
    }
    write_msg(&mut p.out, &Msg::Snapshot { world, files: list }, &blob).map_err(|e| e.to_string())?;
    p.seq = seq;
    Ok(())
}

/// Bring one joiner up to date.
fn update_peer(handle: &SessionHandle, p: &mut Peer, resync: bool, entities: bool) -> Result<(), String> {
    let seq = p.seq;
    let tail = handle.call(move |s| s.journal_since(seq)).map_err(|e| e.to_string())?;
    if resync || tail.reset {
        return send_snapshot(handle, p);
    }
    if entities {
        let bytes = handle.call(|s| s.entities_bytes()).map_err(|e| e.to_string())?;
        write_msg(&mut p.out, &Msg::Entities, &bytes).map_err(|e| e.to_string())?;
    }
    if tail.entries.is_empty() {
        return Ok(());
    }
    let mut need = Vec::new();
    for e in &tail.entries {
        if let Record::Edit { ops, .. } = &e.record {
            for op in ops {
                if let voxel_api::ops::StoredOp::Stamp { model, .. } = op
                    && !p.models.contains(model)
                    && !need.contains(model)
                {
                    need.push(model.clone());
                }
            }
        }
    }
    for h in need {
        let h2 = h.clone();
        let bytes = handle.call(move |s| s.model_blob(&h2)).map_err(|e| e.to_string())?;
        write_msg(&mut p.out, &Msg::Model { hash: h.clone() }, &bytes).map_err(|e| e.to_string())?;
        p.models.insert(h);
    }
    let last = tail.entries.last().map(|e| e.seq).unwrap_or(seq);
    write_msg(&mut p.out, &Msg::Entries { entries: tail.entries }, &[]).map_err(|e| e.to_string())?;
    p.seq = last;
    Ok(())
}

/// Start sharing the session's open world on `addr`.
pub fn host(addr: &str, handle: SessionHandle, host_author: String, log: Sender<(bool, String)>) -> Result<Host, String> {
    let listener = TcpListener::bind(addr).map_err(|e| format!("cannot share on {addr}: {e}"))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let key = new_key();
    let peers: Arc<Mutex<Vec<Peer>>> = Arc::default();
    let stop = Arc::new(AtomicBool::new(false));
    let resync_all = Arc::new(AtomicBool::new(false));

    // Pump: session events (and a timer, for checkpoints) push new entries.
    let (tx, events) = unbounded();
    handle
        .call(move |s| {
            s.subscribe(tx);
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    {
        let (handle, peers, stop, log, resync_all) = (handle.clone(), peers.clone(), stop.clone(), log.clone(), resync_all.clone());
        std::thread::Builder::new()
            .name("share-pump".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let mut resync = resync_all.swap(false, Ordering::Relaxed);
                    let mut entities = false;
                    match events.recv_timeout(Duration::from_millis(500)) {
                        Ok(e) => {
                            for e in std::iter::once(e).chain(events.try_iter()) {
                                resync |= is_reload(&e);
                                entities |= matches!(e, Event::EntitiesChanged { .. });
                            }
                        }
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                        Err(_) => break,
                    }
                    let mut ps = peers.lock().unwrap();
                    for p in ps.iter_mut().filter(|p| p.alive) {
                        if let Err(e) = update_peer(&handle, p, resync, entities) {
                            p.alive = false;
                            let _ = p.out.shutdown(std::net::Shutdown::Both);
                            let _ = log.send((true, format!("{} dropped: {e}", p.author)));
                        }
                    }
                    ps.retain(|p| p.alive);
                }
            })
            .map_err(|e| e.to_string())?;
    }

    // Accept loop: handshake, snapshot, then a reader thread per joiner.
    {
        let (handle, peers, stop, key, log) = (handle.clone(), peers.clone(), stop.clone(), key.clone(), log.clone());
        std::thread::Builder::new()
            .name("share-accept".into())
            .spawn(move || {
                for conn in listener.incoming() {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = conn else { continue };
                    let (handle, peers, key, log, host_author, resync_all) = (
                        handle.clone(),
                        peers.clone(),
                        key.clone(),
                        log.clone(),
                        host_author.clone(),
                        resync_all.clone(),
                    );
                    let _ = std::thread::Builder::new().name("share-peer".into()).spawn(move || {
                        let who = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
                        if let Err(e) = serve_peer(stream, &handle, &peers, &key, &host_author, &log, &resync_all) {
                            let _ = log.send((true, format!("join from {who} failed: {e}")));
                        }
                    });
                }
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(Host { addr, key, peers, stop })
}

fn is_reload(e: &Event) -> bool {
    matches!(
        e,
        Event::WorldOpened { .. } | Event::MaterialsChanged | Event::ProjectOpened { .. } | Event::ProjectClosed
    )
}

fn serve_peer(
    mut stream: TcpStream,
    handle: &SessionHandle,
    peers: &Arc<Mutex<Vec<Peer>>>,
    key: &str,
    host_author: &str,
    log: &Sender<(bool, String)>,
    resync_all: &AtomicBool,
) -> Result<(), String> {
    stream.set_nodelay(true).ok();
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(30))).ok();
    let (hello, _) = read_msg(&mut stream).map_err(|e| e.to_string())?;
    let Msg::Hello { version, author, key: k } = hello else {
        return Err("expected hello".into());
    };
    let refuse = |stream: &mut TcpStream, reason: String| {
        let _ = write_msg(stream, &Msg::Refused { reason: reason.clone() }, &[]);
        Err(reason)
    };
    if version != VERSION {
        return refuse(
            &mut stream,
            format!("this host speaks version {VERSION}, the joiner {version}; update both"),
        );
    }
    if k != key {
        return refuse(&mut stream, "wrong join key".into());
    }
    if let Err(e) = check_author_name(&author) {
        return refuse(&mut stream, e.to_string());
    }
    {
        let ps = peers.lock().unwrap();
        if author == host_author || author == "agent" || ps.iter().any(|p| p.alive && p.author == author) {
            drop(ps);
            return refuse(&mut stream, format!("the name '{author}' is taken; pass another --author"));
        }
    }
    let project = handle.call(|s| s.project_info()).map_err(|e| e.to_string())?.name;
    write_msg(
        &mut stream,
        &Msg::Welcome {
            host_author: host_author.to_string(),
            project,
        },
        &[],
    )
    .map_err(|e| e.to_string())?;
    let mut reader = stream.try_clone().map_err(|e| e.to_string())?;
    reader.set_read_timeout(None).ok();
    let mut peer = Peer {
        author: author.clone(),
        out: stream,
        seq: 0,
        models: HashSet::new(),
        alive: true,
    };
    {
        // Under the lock, so the pump cannot send entries before the
        // snapshot they follow.
        let mut ps = peers.lock().unwrap();
        send_snapshot(handle, &mut peer)?;
        ps.push(peer);
    }
    let _ = log.send((false, format!("{author} joined")));
    while let Ok((m, _)) = read_msg(&mut reader) {
        match m {
            Msg::Command { id, cmd } => {
                let a = author.clone();
                let r = handle.call(move |s| run_cmd(s, &a, cmd));
                let (ok, text) = match r {
                    Ok(t) => (true, t),
                    Err(e) => (false, e.to_string()),
                };
                let mut ps = peers.lock().unwrap();
                if let Some(p) = ps.iter_mut().find(|p| p.author == author && p.alive) {
                    let _ = write_msg(&mut p.out, &Msg::Reply { id, ok, text }, &[]);
                }
            }
            Msg::Resync => resync_all.store(true, Ordering::Relaxed),
            _ => {}
        }
    }
    let mut ps = peers.lock().unwrap();
    for p in ps.iter_mut().filter(|p| p.author == author) {
        p.alive = false;
    }
    let _ = log.send((false, format!("{author} left")));
    Ok(())
}

// ---------------------------------------------------------------- joiner

/// Where a snapshot file may go in the joiner's folder.
fn allowed_path(p: &str) -> bool {
    let ok_prefix = ["voxel.project.toml", "materials.toml", "cameras.toml"].contains(&p)
        || ["worlds/", "assets/models/", "assets/prefabs/"].iter().any(|d| p.starts_with(d));
    ok_prefix && !p.contains('\\') && !p.contains(':') && Path::new(p).components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Replace the joiner's folder contents with a snapshot.
fn write_snapshot(dir: &Path, host: &str, files: &[(String, u64)], blob: &[u8]) -> Result<(), String> {
    let total: u64 = files.iter().map(|f| f.1).sum();
    if total != blob.len() as u64 {
        return Err("snapshot size mismatch".into());
    }
    if let Some((bad, _)) = files.iter().find(|f| !allowed_path(&f.0)) {
        return Err(format!("the host sent a file outside the project layout: {bad}"));
    }
    if dir.join("voxel.project.toml").exists() && !dir.join(MARKER).exists() {
        return Err(format!(
            "{} holds a project that is not a shared copy; join into a new or empty folder",
            dir.display()
        ));
    }
    for d in ["worlds", "assets/models", "assets/prefabs"] {
        let _ = std::fs::remove_dir_all(dir.join(d));
    }
    let mut at = 0usize;
    for (path, len) in files {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&p, &blob[at..at + *len as usize]).map_err(|e| format!("{}: {e}", p.display()))?;
        at += *len as usize;
    }
    let m = dir.join(MARKER);
    std::fs::create_dir_all(m.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(m, format!("{host}\n")).map_err(|e| e.to_string())?;
    Ok(())
}

/// A connection to a host, before the editor opens the copy.
#[derive(Debug)]
pub struct Joining {
    stream: TcpStream,
    pub host: String,
    pub host_author: String,
    pub world: String,
}

/// Connect, say hello, and write the first snapshot into `dir`.
pub fn join(addr: &str, key: &str, author: &str, dir: &Path) -> Result<Joining, String> {
    let sa = addr
        .to_socket_addrs()
        .map_err(|e| format!("{addr}: {e}"))?
        .next()
        .ok_or_else(|| format!("{addr}: no address"))?;
    let mut stream = TcpStream::connect_timeout(&sa, Duration::from_secs(10)).map_err(|e| format!("cannot reach {addr}: {e}"))?;
    stream.set_nodelay(true).ok();
    write_msg(
        &mut stream,
        &Msg::Hello {
            version: VERSION,
            author: author.into(),
            key: key.into(),
        },
        &[],
    )
    .map_err(|e| e.to_string())?;
    let (m, _) = read_msg(&mut stream).map_err(|e| e.to_string())?;
    let host_author = match m {
        Msg::Welcome { host_author, .. } => host_author,
        Msg::Refused { reason } => return Err(format!("the host refused: {reason}")),
        _ => return Err("unexpected reply from the host".into()),
    };
    let (m, blob) = read_msg(&mut stream).map_err(|e| e.to_string())?;
    let Msg::Snapshot { world, files } = m else {
        return Err("expected the world from the host".into());
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    write_snapshot(dir, addr, &files, &blob)?;
    Ok(Joining {
        stream,
        host: addr.to_string(),
        host_author,
        world,
    })
}

/// A live link to the host.
pub struct Joined {
    pub host: String,
    out: Mutex<TcpStream>,
    next_id: AtomicU64,
    /// Set when the connection drops.
    pub lost: Arc<AtomicBool>,
}

impl Joined {
    /// Ask the host to run a command; its reply arrives in the log.
    pub fn send(&self, cmd: Cmd) -> Result<(), String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        write_msg(&mut *self.out.lock().unwrap(), &Msg::Command { id, cmd }, &[]).map_err(|e| e.to_string())
    }
}

/// Keep the replica in step: apply entries and snapshots as they come.
/// The session must already have the copy open (see [`join`]).
pub fn follow(j: Joining, handle: SessionHandle, dir: PathBuf, log: Sender<(bool, String)>) -> Result<Joined, String> {
    let host = j.host.clone();
    let h = host.clone();
    handle
        .call(move |s| {
            s.set_replica(Some(h));
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    let mut reader = j.stream.try_clone().map_err(|e| e.to_string())?;
    let out = Mutex::new(j.stream);
    let lost = Arc::new(AtomicBool::new(false));
    let resync_out = out.lock().unwrap().try_clone().map_err(|e| e.to_string())?;
    {
        let (lost, host) = (lost.clone(), host.clone());
        std::thread::Builder::new()
            .name("share-follow".into())
            .spawn(move || {
                let mut resync_out = resync_out;
                loop {
                    let (m, blob) = match read_msg(&mut reader) {
                        Ok(m) => m,
                        Err(e) => {
                            let _ = log.send((true, format!("lost the connection to {host}: {e}")));
                            break;
                        }
                    };
                    let r: Result<(), String> = match m {
                        Msg::Model { hash } => handle.call(move |s| s.store_model_blob(&hash, &blob)).map_err(|e| e.to_string()),
                        Msg::Entries { entries } => handle.call(move |s| s.apply_remote(&entries)).map_err(|e| e.to_string()),
                        Msg::Entities => handle.call(move |s| s.entities_receive(&blob)).map_err(|e| e.to_string()),
                        Msg::Snapshot { world, files } => {
                            let (dir, host) = (dir.clone(), host.clone());
                            handle
                                .call(move |s| {
                                    s.close();
                                    write_snapshot(&dir, &host, &files, &blob).map_err(voxel_api::ApiError::internal)?;
                                    s.project_open(&dir.to_string_lossy())?;
                                    s.world_open(&world)?;
                                    s.set_replica(Some(host));
                                    Ok(())
                                })
                                .map_err(|e| e.to_string())
                                .map(|_| {
                                    let _ = log.send((false, "world reloaded from the host".into()));
                                })
                        }
                        Msg::Reply { ok, text, .. } => {
                            let _ = log.send((
                                !ok,
                                if ok {
                                    format!("host: {text}")
                                } else {
                                    format!("host refused: {text}")
                                },
                            ));
                            Ok(())
                        }
                        Msg::Refused { reason } => Err(reason),
                        _ => Ok(()),
                    };
                    if let Err(e) = r {
                        let _ = log.send((true, format!("sync problem, asking for a fresh copy: {e}")));
                        let _ = write_msg(&mut resync_out, &Msg::Resync, &[]);
                    }
                }
                lost.store(true, Ordering::Relaxed);
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(Joined {
        host,
        out,
        next_id: AtomicU64::new(1),
        lost,
    })
}

/// Log lines from the share threads, for the editor's log panel.
pub fn log_channel() -> (LogTx, Receiver<(bool, String)>) {
    unbounded()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_paths_stay_inside_the_project() {
        for ok in [
            "voxel.project.toml",
            "worlds/main/journal.jsonl",
            "assets/models/ab.vxm",
            "assets/prefabs/hut.toml",
        ] {
            assert!(allowed_path(ok), "{ok}");
        }
        for bad in [
            "../x",
            "/etc/passwd",
            "worlds/../../x",
            "assets/import/a.obj",
            "C:/x",
            "worlds\\x",
            ".voxel/replica-of.txt",
        ] {
            assert!(!allowed_path(bad), "{bad}");
        }
    }

    #[test]
    fn frames_round_trip() {
        let mut buf = Vec::new();
        write_msg(&mut buf, &Msg::Model { hash: "ab".into() }, b"xyz").unwrap();
        let (m, b) = read_msg(&mut &buf[..]).unwrap();
        assert!(matches!(m, Msg::Model { hash } if hash == "ab"));
        assert_eq!(b, b"xyz");
    }

    /// A host and a joiner over a real socket: the joiner's command runs
    /// on the host and comes back as a journal entry.
    #[test]
    fn host_and_joiner_share_a_world() {
        use serde_json::json;
        let d = tempfile::tempdir().unwrap();
        let host_thread = SessionHandle::spawn(Session::new(voxel_api::SessionConfig::default()));
        let hh = host_thread.handle.clone();
        let root = d.path().join("game").to_string_lossy().to_string();
        hh.call(move |s| {
            s.project_create(&root, None, "")?;
            s.world_create("w", "flat", &json!({"height": 0}), 1, "", true)?;
            Ok(())
        })
        .unwrap();
        let (ltx, lrx) = log_channel();
        let h = host("127.0.0.1:0", hh.clone(), "editor".into(), ltx.clone()).unwrap();
        let addr = h.addr.to_string();

        assert!(
            join(&addr, "nope", "sam", &d.path().join("x"))
                .unwrap_err()
                .contains("wrong join key")
        );
        assert!(join(&addr, &h.key, "editor", &d.path().join("x")).unwrap_err().contains("taken"));

        let dir = d.path().join("copy");
        let j = join(&addr, &h.key, "sam", &dir).unwrap();
        let jt = SessionHandle::spawn(Session::new(voxel_api::SessionConfig::default()));
        let jh = jt.handle.clone();
        let (p, w) = (dir.to_string_lossy().to_string(), j.world.clone());
        jh.call(move |s| {
            s.project_open(&p)?;
            s.world_open(&w)?;
            Ok(())
        })
        .unwrap();
        let link = follow(j, jh.clone(), dir.clone(), ltx).unwrap();
        let ops: Vec<EditOp> = serde_json::from_value(
            json!([{"op": "fill", "shape": {"kind": "box", "min": [0, 0, 0], "max": [1, 1, 1]}, "material": "rock"}]),
        )
        .unwrap();
        link.send(Cmd::Edit { ops, label: "box".into() }).unwrap();
        hh.call(|s| {
            let ops: Vec<EditOp> =
                serde_json::from_value(json!([{"op": "sculpt", "brush": "raise", "path": [[3, 0, 0]], "radius": 1, "strength": 0.5}]))
                    .unwrap();
            s.edit("editor", &ops, None).map(|_| ())
        })
        .unwrap();
        let probe = |hd: &SessionHandle| {
            hd.call(|s| {
                let pts: Vec<[f64; 3]> = (0..40).map(|i| [i as f64 * 0.1, 0.3, 0.2]).collect();
                Ok(s.voxel_get(&pts)?.into_iter().map(|v| v.material_name).collect::<Vec<_>>())
            })
            .unwrap()
        };
        let mut same = false;
        for _ in 0..100 {
            std::thread::sleep(Duration::from_millis(50));
            let seqs = (hh.call(|s| s.journal_seq()).unwrap(), jh.call(|s| s.journal_seq()).unwrap());
            if seqs.0 == 2 && seqs.1 == 2 {
                same = probe(&hh) == probe(&jh);
                break;
            }
        }
        assert!(same, "log: {:?}", lrx.try_iter().collect::<Vec<_>>());
        // The joiner's edit is the joiner's to undo.
        let author = hh.call(|s| s.history(10, 0)).unwrap();
        assert!(format!("{author:?}").contains("sam"));
        // Local edits on the copy are refused.
        assert!(jh.call(|s| s.undo("sam")).is_err());
        h.stop();
    }
}
