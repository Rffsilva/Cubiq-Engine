//! Frames: `[u32 header length][header][u32 blob length][blob]`,
//! little-endian. The header is JSON, or one of the frequent messages in
//! the compact format (see [`crate::compact`]). The blob carries file contents and model voxels.

use std::io::{Read, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;

pub const MAX_HEADER: u32 = 64 << 20;
pub const MAX_BLOB: u32 = 600 << 20;

/// Encode a frame (for counting bytes, or writing later).
pub fn encode<T: Serialize>(m: &T, blob: &[u8]) -> std::io::Result<Vec<u8>> {
    Ok(frame(&serde_json::to_vec(m).map_err(std::io::Error::other)?, blob))
}

/// A frame around a finished header.
pub fn frame(h: &[u8], blob: &[u8]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + h.len() + blob.len());
    buf.extend((h.len() as u32).to_le_bytes());
    buf.extend(h);
    buf.extend((blob.len() as u32).to_le_bytes());
    buf.extend(blob);
    buf
}

/// Write one frame; returns the bytes written.
pub fn write<T: Serialize>(w: &mut impl Write, m: &T, blob: &[u8]) -> std::io::Result<usize> {
    let buf = encode(m, blob)?;
    w.write_all(&buf)?;
    w.flush()?;
    Ok(buf.len())
}

/// Read one JSON frame; returns the message, its blob and the bytes read.
pub fn read<T: DeserializeOwned>(r: &mut impl Read) -> std::io::Result<(T, Vec<u8>, usize)> {
    let (h, b) = read_frame(r)?;
    let m = serde_json::from_slice(&h).map_err(std::io::Error::other)?;
    let n = 8 + h.len() + b.len();
    Ok((m, b, n))
}

/// Read one frame: its header and its blob.
pub fn read_frame(r: &mut impl Read) -> std::io::Result<(Vec<u8>, Vec<u8>)> {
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
    Ok((h, b))
}

#[cfg(test)]
mod tests {
    #[test]
    fn round_trip() {
        let buf = super::encode(&serde_json::json!({"a": 1}), b"xyz").unwrap();
        let (m, b, n): (serde_json::Value, _, _) = super::read(&mut &buf[..]).unwrap();
        assert_eq!(m["a"], 1);
        assert_eq!(b, b"xyz");
        assert_eq!(n, buf.len());
    }
}
