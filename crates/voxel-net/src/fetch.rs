//! The game's files for somebody who joins from another computer, before
//! they are in the game: the server says which files there are, the player
//! which of them they lack, and only those travel. A player who has the game
//! installed, or was here before, has nearly all of them. What did arrive
//! stays when the connection breaks, so the next try goes on from there.
//!
//! On the stream: the server's [`Offer`], the player's [`Want`], the bytes
//! of the wanted files one after the other, the player's [`Fetched`]. Then
//! the player joins, and the first snapshot names the files they hold
//! instead of sending them. A server on the player's own computer offers nothing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use quinn::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use voxel_api::session::replica::MAX_SNAPSHOT_BYTES;

use crate::files::{self, Hash};
use crate::{quic, wire};

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Longest wait for a player to look through the files they have.
const LOOKING: Duration = Duration::from_secs(120);
/// A player who takes nothing for this long is gone.
const STALLED: Duration = Duration::from_secs(30);
/// Bytes handed to the connection at a time.
const PIECE: usize = 64 << 10;

/// The files a game has: path, length and hash.
#[derive(Serialize, Deserialize)]
struct Offer {
    offer: Vec<(String, u64, String)>,
}

/// The ones to send, by their place in the offer, in rising order.
#[derive(Serialize, Deserialize)]
struct Want {
    want: Vec<u32>,
}

/// Everything arrived and is what was offered.
#[derive(Serialize, Deserialize)]
struct Fetched {
    fetched: bool,
}

/// Is this frame an offer (and not yet a message of the game)?
pub fn is_offer(header: &[u8]) -> bool {
    header.starts_with(b"{\"offer\":")
}

/// The assets of a running game, ready to be offered.
pub struct Assets(Vec<(String, Vec<u8>, Hash)>);

impl Assets {
    /// The files of a snapshot that a game does not change while it runs.
    pub fn of(files: Vec<(String, Vec<u8>)>) -> Self {
        let files: Vec<_> = files.into_iter().filter(|f| files::is_asset(&f.0)).collect();
        let hashes = voxel_api::par::map(files.len(), |i| files::hash(&files[i].1));
        Self(files.into_iter().zip(hashes).map(|((p, b), h)| (p, b, h)).collect())
    }
}

/// How far the files are, for whoever waits for them.
#[derive(Debug, Default)]
pub struct Progress {
    got: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    /// Bytes that arrived and bytes to fetch (0 until that is known).
    pub fn bytes(&self) -> (u64, u64) {
        (self.got.load(Ordering::Relaxed), self.total.load(Ordering::Relaxed))
    }
}

/// The server's part. Returns the files the player holds afterwards.
pub async fn give(w: &mut SendStream, r: &mut RecvStream, assets: &Assets, sent: &AtomicU64) -> Result<HashMap<String, Hash>, Error> {
    let offer = Offer {
        offer: assets
            .0
            .iter()
            .map(|(p, b, h)| (p.clone(), b.len() as u64, files::hex(h)))
            .collect(),
    };
    let head = wire::encode(&offer, &[])?;
    sent.fetch_add(head.len() as u64, Ordering::Relaxed);
    w.write_all(&head).await?;
    // At most ten digits and a comma for each.
    let most = 64 + 11 * assets.0.len() as u32;
    let (h, _) = tokio::time::timeout(LOOKING, quic::read_frame(r, most, 0)).await??;
    let Want { want } = serde_json::from_slice(&h)?;
    if !want.is_sorted_by(|a, b| a < b) || want.last().is_some_and(|i| *i as usize >= assets.0.len()) {
        return Err("asked for files that were not offered".into());
    }
    for i in want {
        for piece in assets.0[i as usize].1.chunks(PIECE) {
            tokio::time::timeout(STALLED, w.write_all(piece)).await??;
            sent.fetch_add(piece.len() as u64, Ordering::Relaxed);
        }
    }
    let (h, _) = tokio::time::timeout(LOOKING, quic::read_frame(r, 64, 0)).await??;
    serde_json::from_slice::<Fetched>(&h)?;
    Ok(assets.0.iter().map(|(p, _, h)| (p.clone(), *h)).collect())
}

/// The player's part, after `header` came: fetch what neither the copy in
/// `dir` nor one of the `others` (other copies of the game) holds.
pub async fn take(
    header: &[u8],
    w: &mut SendStream,
    r: &mut RecvStream,
    dir: &Path,
    others: &[PathBuf],
    progress: &Progress,
    bytes_in: &AtomicU64,
) -> Result<(), Error> {
    let Offer { offer } = serde_json::from_slice(header)?;
    let mut files = Vec::with_capacity(offer.len());
    for (path, len, hash) in offer {
        if !files::allowed_path(&path) {
            return Err(format!("the server offers a file outside the project layout: {path}").into());
        }
        files.push((path, len, files::unhex(&hash).ok_or("the server offers a file with a broken hash")?));
    }
    let all = files.iter().try_fold(0u64, |sum, f| sum.checked_add(f.1));
    if all.is_none_or(|n| n > MAX_SNAPSHOT_BYTES) {
        return Err("the server offers more than a game may hold".into());
    }
    files::check_copy(dir)?;
    // Reading and hashing takes a moment: not on the thread that keeps the
    // connection alive.
    let files = Arc::new(files);
    let (dir2, others, files2) = (dir.to_path_buf(), others.to_vec(), files.clone());
    let want = tokio::task::spawn_blocking(move || {
        let held = files::Held::new(&dir2, &others);
        let has = voxel_api::par::map(files2.len(), |i| {
            let (p, len, h) = &files2[i];
            held.has(p, *len, h)
        });
        (0u32..).zip(has).filter(|(_, has)| !has).map(|(i, _)| i).collect::<Vec<_>>()
    })
    .await?;
    let total = want.iter().map(|i| files[*i as usize].1).sum();
    progress.total.store(total, Ordering::Relaxed);
    w.write_all(&wire::encode(&Want { want: want.clone() }, &[])?).await?;
    let got = files::got_dir(dir);
    if !want.is_empty() {
        std::fs::create_dir_all(&got).map_err(|e| format!("{}: {e}", got.display()))?;
    }
    for i in want {
        let (path, len, hash) = &files[i as usize];
        let mut b = vec![0u8; *len as usize];
        for piece in b.chunks_mut(PIECE) {
            r.read_exact(piece).await?;
            progress.got.fetch_add(piece.len() as u64, Ordering::Relaxed);
            bytes_in.fetch_add(piece.len() as u64, Ordering::Relaxed);
        }
        if files::hash(&b) != *hash {
            return Err(format!("{path} arrived damaged").into());
        }
        // Under a name of its own first: half a file is never taken for one.
        let to = got.join(files::hex(hash));
        let part = to.with_extension("part");
        std::fs::write(&part, &b)
            .and_then(|()| std::fs::rename(&part, &to))
            .map_err(|e| format!("{}: {e}", to.display()))?;
    }
    w.write_all(&wire::encode(&Fetched { fetched: true }, &[])?).await?;
    Ok(())
}
