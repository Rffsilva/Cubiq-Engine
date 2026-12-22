//! The compact wire format: the frequent messages in a few bytes instead
//! of JSON text, sending only what changed since the last one.
//!
//! Both ends of a connection keep the same small memory of what was sent
//! ([`Encoder`] and [`Decoder`]), which works because the transport is
//! reliable and in order. A moved entity costs about 7 bytes instead of
//! 45: its place is sent in whole millimetres from where it was. Everything
//! else goes through [`Values`], a generic encoding of the same JSON shape
//! the plain format has, against the last value sent in the same place, so
//! fields added to the messages later need no work here.
//!
//! Rare messages (joining, the world's files, clicks) stay JSON: in a frame
//! (see [`crate::wire`]) a compact header starts with one of the bytes
//! below, a JSON one with `{`. The hello and a refusal are always JSON, so
//! that ends of different versions still understand why they cannot play
//! together. A change of this format needs a new [`crate::VERSION`].
//!
//! Decoding gives exactly the message JSON would have given (the
//! places of other entities are already rounded to millimetres, a player's
//! own state is sent bit for bit).

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Map, Value};
use voxel_sim::{CharacterState, Input};

use crate::proto::{ClientMsg, EntityView, ServerMsg, State};
use crate::wire;

const STATE: u8 = 1;
const INPUT: u8 = 2;
const VALUE: u8 = 3;

/// Strings remembered per connection, and the longest one worth it.
const STRINGS: usize = 4096;
const STRING_MAX: usize = 64;
/// Kinds of entities whose last one is remembered.
const KINDS: usize = 256;
/// Deepest nesting read (as serde_json).
const DEPTH: u32 = 128;

type Read<T> = std::io::Result<T>;

fn bad(what: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, format!("compact message: {what}"))
}

// ---------------------------------------------------------------------------
// Numbers

fn put(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

/// Signed numbers, small ones of either sign short.
fn put_i(out: &mut Vec<u8>, v: i64) {
    put(out, ((v << 1) ^ (v >> 63)) as u64);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Read<&'a [u8]> {
        if n > self.0.len() {
            return Err(bad("cut short"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }

    fn u8(&mut self) -> Read<u8> {
        Ok(self.bytes(1)?[0])
    }

    fn u(&mut self) -> Read<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u64) << (7 * i);
            if b < 0x80 {
                return Ok(v);
            }
        }
        Err(bad("number too long"))
    }

    fn i(&mut self) -> Read<i64> {
        let v = self.u()?;
        Ok((v >> 1) as i64 ^ -((v & 1) as i64))
    }

    fn id(&mut self) -> Read<u32> {
        u32::try_from(self.u()?).map_err(|_| bad("id out of range"))
    }

    fn f64(&mut self) -> Read<f64> {
        let b = self.bytes(8)?;
        Ok(f64::from_le_bytes(b.try_into().map_err(|_| bad("cut short"))?))
    }
}

// ---------------------------------------------------------------------------
// Values: JSON shapes against the last value in the same place

const T_NULL: u8 = 0;
const T_FALSE: u8 = 1;
const T_TRUE: u8 = 2;
const T_INT: u8 = 3;
const T_U64: u8 = 4;
/// A fraction with up to three decimals, as thousandths.
const T_MILLI: u8 = 5;
const T_F32: u8 = 6;
const T_F64: u8 = 7;
/// A string in full (remembered when short).
const T_STR: u8 = 8;
/// A string remembered, by its place.
const T_KNOWN: u8 = 9;
/// The start of the last string here, then a new rest.
const T_STR_REST: u8 = 10;
/// The same as the last value here.
const T_SAME: u8 = 11;
/// Names dropped from the last object here, then names changed or added.
const T_OBJECT: u8 = 12;
/// Each item against the last list's item at its place, or past its end
/// against the item before it.
const T_LIST: u8 = 13;
/// This byte and up: the first remembered strings in one byte.
const T_KNOWN_0: u8 = 32;
const KNOWN_SHORT: usize = 256 - T_KNOWN_0 as usize;

/// The strings a connection has sent. When full, the oldest place is used
/// again.
#[derive(Default)]
struct Sent {
    places: HashMap<String, usize>,
    strings: Vec<String>,
    next: usize,
}

#[derive(Default)]
struct Values {
    sent: Sent,
}

/// The place in the last list that item `i` is written against.
fn list_basis<'v>(basis: &'v [Value], done: &'v [Value], i: usize) -> Option<&'v Value> {
    basis.get(i).or_else(|| done.get(i.checked_sub(1)?))
}

impl Values {
    fn remember(&mut self, s: &str) {
        if s.len() > STRING_MAX {
            return;
        }
        let t = &mut self.sent;
        if t.strings.len() < STRINGS {
            t.places.insert(s.into(), t.strings.len());
            t.strings.push(s.into());
            return;
        }
        let at = t.next;
        t.next = (at + 1) % STRINGS;
        t.places.remove(&t.strings[at]);
        t.places.insert(s.into(), at);
        t.strings[at] = s.into();
    }

    fn put_str(&mut self, out: &mut Vec<u8>, s: &str, last: Option<&str>) {
        if let Some(i) = self.sent.places.get(s) {
            if *i < KNOWN_SHORT {
                out.push(T_KNOWN_0 + *i as u8);
            } else {
                out.push(T_KNOWN);
                put(out, *i as u64);
            }
            return;
        }
        // Times and counters: most of the text is as before.
        if let Some(l) = last {
            let mut n = s.bytes().zip(l.bytes()).take_while(|(a, b)| a == b).count();
            while !s.is_char_boundary(n) {
                n -= 1;
            }
            if n >= 8 {
                out.push(T_STR_REST);
                put(out, n as u64);
                put(out, (s.len() - n) as u64);
                out.extend(&s.as_bytes()[n..]);
                return;
            }
        }
        out.push(T_STR);
        put(out, s.len() as u64);
        out.extend(s.as_bytes());
        self.remember(s);
    }

    fn get_str(&mut self, tag: u8, r: &mut Reader, last: Option<&str>) -> Read<String> {
        let text = |r: &mut Reader| -> Read<String> {
            let n = r.u()? as usize;
            Ok(std::str::from_utf8(r.bytes(n)?).map_err(|_| bad("text is not UTF-8"))?.into())
        };
        let known = |i: usize| self.sent.strings.get(i).cloned().ok_or_else(|| bad("unknown text"));
        match tag {
            T_KNOWN_0.. => known((tag - T_KNOWN_0) as usize),
            T_KNOWN => known(r.u()? as usize),
            T_STR => {
                let s = text(r)?;
                self.remember(&s);
                Ok(s)
            }
            T_STR_REST => {
                let n = r.u()? as usize;
                let start = last.and_then(|l| l.get(..n)).ok_or_else(|| bad("text without its start"))?;
                Ok(format!("{start}{}", text(r)?))
            }
            _ => Err(bad("text expected")),
        }
    }

    fn write(&mut self, out: &mut Vec<u8>, v: &Value, last: Option<&Value>) {
        if last == Some(v) {
            out.push(T_SAME);
            return;
        }
        match v {
            Value::Null => out.push(T_NULL),
            Value::Bool(b) => out.push(if *b { T_TRUE } else { T_FALSE }),
            Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    out.push(T_INT);
                    put_i(out, i);
                } else if let Some(u) = n.as_u64() {
                    out.push(T_U64);
                    put(out, u);
                } else {
                    let f = n.as_f64().unwrap_or(0.0);
                    let m = (f * 1000.0).round();
                    if m.abs() < 1e12 && (m / 1000.0).to_bits() == f.to_bits() {
                        out.push(T_MILLI);
                        put_i(out, m as i64);
                    } else if (f as f32 as f64).to_bits() == f.to_bits() {
                        out.push(T_F32);
                        out.extend((f as f32).to_le_bytes());
                    } else {
                        out.push(T_F64);
                        out.extend(f.to_le_bytes());
                    }
                }
            }
            Value::String(s) => self.put_str(out, s, last.and_then(Value::as_str)),
            Value::Array(a) => {
                let basis = last.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
                out.push(T_LIST);
                put(out, a.len() as u64);
                for (i, x) in a.iter().enumerate() {
                    self.write(out, x, list_basis(basis, a, i));
                }
            }
            Value::Object(o) => {
                let none = Map::new();
                let basis = last.and_then(Value::as_object).unwrap_or(&none);
                out.push(T_OBJECT);
                let dropped: Vec<&String> = basis.keys().filter(|k| !o.contains_key(*k)).collect();
                put(out, dropped.len() as u64);
                for k in dropped {
                    self.put_str(out, k, None);
                }
                let changed: Vec<(&String, &Value)> = o.iter().filter(|(k, x)| basis.get(*k) != Some(x)).collect();
                put(out, changed.len() as u64);
                for (k, x) in changed {
                    self.put_str(out, k, None);
                    self.write(out, x, basis.get(k));
                }
            }
        }
    }

    fn read(&mut self, r: &mut Reader, last: Option<&Value>, depth: u32) -> Read<Value> {
        if depth > DEPTH {
            return Err(bad("nested too deeply"));
        }
        let float = |f: f64| {
            serde_json::Number::from_f64(f)
                .map(Value::Number)
                .ok_or_else(|| bad("not a number"))
        };
        Ok(match r.u8()? {
            T_NULL => Value::Null,
            T_FALSE => Value::Bool(false),
            T_TRUE => Value::Bool(true),
            T_INT => r.i()?.into(),
            T_U64 => r.u()?.into(),
            T_MILLI => float(r.i()? as f64 / 1000.0)?,
            T_F32 => {
                let b = r.bytes(4)?;
                float(f32::from_le_bytes(b.try_into().map_err(|_| bad("cut short"))?) as f64)?
            }
            T_F64 => float(r.f64()?)?,
            T_SAME => last.cloned().ok_or_else(|| bad("nothing to repeat"))?,
            T_LIST => {
                let basis = last.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
                let n = r.u()?;
                let mut a = Vec::new();
                for i in 0..n {
                    let x = self.read(r, list_basis(basis, &a, i as usize), depth + 1)?;
                    a.push(x);
                }
                Value::Array(a)
            }
            T_OBJECT => {
                let mut o = last.and_then(Value::as_object).cloned().unwrap_or_default();
                for _ in 0..r.u()? {
                    let tag = r.u8()?;
                    let k = self.get_str(tag, r, None)?;
                    o.remove(&k);
                }
                for _ in 0..r.u()? {
                    let tag = r.u8()?;
                    let k = self.get_str(tag, r, None)?;
                    let x = self.read(r, o.get(&k), depth + 1)?;
                    o.insert(k, x);
                }
                Value::Object(o)
            }
            tag => Value::String(self.get_str(tag, r, last.and_then(Value::as_str))?),
        })
    }
}

// ---------------------------------------------------------------------------
// States

/// An entity's place as sent: millimetres and tenths of a degree, as
/// [`EntityView::rounded`] leaves them.
type Place = [i64; 5];

const PLACE_SCALE: [f64; 5] = [1000.0, 1000.0, 1000.0, 10.0, 10.0];
const TURN_SCALE: f64 = 10000.0;

fn place(v: [f64; 5]) -> Place {
    std::array::from_fn(|k| (v[k] * PLACE_SCALE[k]).round() as i64)
}

fn place_of(e: &EntityView) -> Place {
    place([e.pos[0], e.pos[1], e.pos[2], e.yaw, e.pitch])
}

const HAS_YOU: u8 = 1;
const HAS_ENTITIES: u8 = 2;
const HAS_MOVES: u8 = 4;
const HAS_TURNS: u8 = 8;
const HAS_GONE: u8 = 16;
const HAS_PLATFORMS: u8 = 32;
const HAS_REST: u8 = 64;

/// What both ends remember of the messages so far.
#[derive(Default)]
struct Memory {
    values: Values,
    tick: u64,
    ack: u32,
    you: CharacterState,
    places: HashMap<u32, Place>,
    /// The last new entity of each kind: the next one is much like it.
    kinds: HashMap<String, Value>,
    /// The last value of each other part of the state.
    parts: HashMap<String, Value>,
    /// The last world edit.
    entry: Option<Value>,
}

/// The parts of a state with their own encoding.
const OWN_PARTS: [&str; 4] = ["tick", "ack", "you", "entities"];

impl Memory {
    fn remember_kind(&mut self, v: Value) {
        if let Some(k) = v.get("kind").and_then(Value::as_str)
            && (self.kinds.len() < KINDS || self.kinds.contains_key(k))
        {
            self.kinds.insert(k.to_string(), v);
        }
    }

    fn write_state(&mut self, out: &mut Vec<u8>, mut s: State) -> serde_json::Result<()> {
        let (you, entities) = (s.you.take(), std::mem::take(&mut s.entities));
        let (moves, turns) = (std::mem::take(&mut s.moves), std::mem::take(&mut s.turns));
        let (gone, platforms) = (std::mem::take(&mut s.gone), std::mem::take(&mut s.platforms));
        out.push(STATE);
        put_i(out, s.tick.wrapping_sub(self.tick) as i64);
        put_i(out, s.ack as i64 - self.ack as i64);
        (self.tick, self.ack) = (s.tick, s.ack);
        let rest = match serde_json::to_value(&s)? {
            Value::Object(mut o) => {
                o.retain(|k, _| !OWN_PARTS.contains(&k.as_str()));
                o
            }
            _ => Map::new(),
        };
        let flag = |on: bool, f: u8| if on { f } else { 0 };
        out.push(
            flag(you.is_some(), HAS_YOU)
                | flag(!entities.is_empty(), HAS_ENTITIES)
                | flag(!moves.is_empty(), HAS_MOVES)
                | flag(!turns.is_empty(), HAS_TURNS)
                | flag(!gone.is_empty(), HAS_GONE)
                | flag(!platforms.is_empty(), HAS_PLATFORMS)
                | flag(!rest.is_empty(), HAS_REST),
        );
        if let Some(you) = you {
            // All fields by name: a new one must be added here to build.
            let CharacterState { pos, vel, on_ground, wall } = you;
            let (new, old) = ([pos, vel].concat(), [self.you.pos, self.you.vel].concat());
            let at = out.len();
            out.push(on_ground as u8 | (wall as u8) << 1);
            for k in 0..6 {
                if new[k].to_bits() != old[k].to_bits() {
                    out[at] |= 4 << k;
                    out.extend(new[k].to_le_bytes());
                }
            }
            self.you = you;
        }
        if !gone.is_empty() {
            put(out, gone.len() as u64);
            for id in gone {
                put(out, id as u64);
                self.places.remove(&id);
            }
        }
        if !entities.is_empty() {
            put(out, entities.len() as u64);
            for e in entities {
                let v = serde_json::to_value(&e)?;
                self.values.put_str(out, &e.kind, None);
                self.values.write(out, &v, self.kinds.get(&e.kind));
                self.places.insert(e.id, place_of(&e));
                self.remember_kind(v);
            }
        }
        if !moves.is_empty() {
            put(out, moves.len() as u64);
            let mut last = 0i64;
            for m in moves {
                let id = m[0] as u32;
                put_i(out, id as i64 - last);
                last = id as i64;
                let (new, old) = (
                    place([m[1], m[2], m[3], m[4], m[5]]),
                    self.places.get(&id).copied().unwrap_or_default(),
                );
                let at = out.len();
                out.push(0);
                for k in 0..5 {
                    if new[k] != old[k] {
                        out[at] |= 1 << k;
                        put_i(out, new[k].wrapping_sub(old[k]));
                    }
                }
                self.places.insert(id, new);
            }
        }
        if !turns.is_empty() {
            put(out, turns.len() as u64);
            for t in turns {
                put(out, t[0] as u32 as u64);
                for c in &t[1..] {
                    put_i(out, (c * TURN_SCALE).round() as i64);
                }
            }
        }
        if !platforms.is_empty() {
            put(out, platforms.len() as u64);
            for p in platforms {
                put(out, p[0] as u32 as u64);
                // Standing still or moving along one axis is common.
                let at = out.len();
                out.push(0);
                for (k, c) in p[1..].iter().enumerate() {
                    if c.to_bits() != 0 {
                        out[at] |= 1 << k;
                        out.extend(c.to_le_bytes());
                    }
                }
            }
        }
        if !rest.is_empty() {
            put(out, rest.len() as u64);
            for (k, v) in rest {
                self.values.put_str(out, &k, None);
                self.values.write(out, &v, self.parts.get(&k));
                self.parts.insert(k, v);
            }
        }
        Ok(())
    }

    fn read_state(&mut self, r: &mut Reader) -> Read<State> {
        let json = |e: serde_json::Error| bad(&e.to_string());
        self.tick = self.tick.wrapping_add(r.i()? as u64);
        self.ack = u32::try_from((self.ack as i64).wrapping_add(r.i()?)).map_err(|_| bad("input number out of range"))?;
        let has = r.u8()?;
        let mut you = None;
        if has & HAS_YOU != 0 {
            let f = r.u8()?;
            (self.you.on_ground, self.you.wall) = (f & 1 != 0, f & 2 != 0);
            for k in 0..6 {
                if f & (4 << k) != 0 {
                    let c = if k < 3 { &mut self.you.pos[k] } else { &mut self.you.vel[k - 3] };
                    *c = r.f64()?;
                }
            }
            you = Some(self.you);
        }
        let mut gone = Vec::new();
        if has & HAS_GONE != 0 {
            for _ in 0..r.u()? {
                let id = r.id()?;
                self.places.remove(&id);
                gone.push(id);
            }
        }
        let mut entities = Vec::new();
        if has & HAS_ENTITIES != 0 {
            for _ in 0..r.u()? {
                let tag = r.u8()?;
                let kind = self.values.get_str(tag, r, None)?;
                let v = self.values.read(r, self.kinds.get(&kind), 0)?;
                let e = EntityView::deserialize(&v).map_err(json)?;
                self.places.insert(e.id, place_of(&e));
                self.remember_kind(v);
                entities.push(e);
            }
        }
        let mut moves = Vec::new();
        if has & HAS_MOVES != 0 {
            let mut id = 0i64;
            for _ in 0..r.u()? {
                id = id.wrapping_add(r.i()?);
                let key = u32::try_from(id).map_err(|_| bad("id out of range"))?;
                let p = self.places.entry(key).or_default();
                let f = r.u8()?;
                for (k, c) in p.iter_mut().enumerate() {
                    if f & (1 << k) != 0 {
                        *c = c.wrapping_add(r.i()?);
                    }
                }
                let at = |k: usize| p[k] as f64 / PLACE_SCALE[k];
                moves.push([key as f64, at(0), at(1), at(2), at(3), at(4)]);
            }
        }
        let mut turns = Vec::new();
        if has & HAS_TURNS != 0 {
            for _ in 0..r.u()? {
                let mut t = [r.id()? as f64, 0.0, 0.0, 0.0, 0.0];
                for c in &mut t[1..] {
                    *c = r.i()? as f64 / TURN_SCALE;
                }
                turns.push(t);
            }
        }
        let mut platforms = Vec::new();
        if has & HAS_PLATFORMS != 0 {
            for _ in 0..r.u()? {
                let mut p = [0.0; 7];
                p[0] = r.id()? as f64;
                let f = r.u8()?;
                for (k, c) in p[1..].iter_mut().enumerate() {
                    if f & (1 << k) != 0 {
                        *c = r.f64()?;
                    }
                }
                platforms.push(p);
            }
        }
        let mut o = Map::new();
        o.insert("tick".into(), self.tick.into());
        o.insert("ack".into(), self.ack.into());
        o.insert("you".into(), Value::Null);
        o.insert("entities".into(), Value::Array(Vec::new()));
        if has & HAS_REST != 0 {
            for _ in 0..r.u()? {
                let tag = r.u8()?;
                let k = self.values.get_str(tag, r, None)?;
                let v = self.values.read(r, self.parts.get(&k), 0)?;
                self.parts.insert(k.clone(), v.clone());
                o.insert(k, v);
            }
        }
        let mut s = State::deserialize(Value::Object(o)).map_err(json)?;
        (s.you, s.entities, s.moves, s.turns, s.gone, s.platforms) = (you, entities, moves, turns, gone, platforms);
        Ok(s)
    }

    /// The last edit in an `Entries` message, to write the next against.
    fn basis(&self) -> Option<Value> {
        let e = self.entry.clone()?;
        let mut o = Map::new();
        o.insert("entries".into(), Value::Array(vec![e]));
        Some(Value::Object(o))
    }

    fn remember_entry(&mut self, v: &Value) {
        if let Some(e) = v.get("entries").and_then(Value::as_array).and_then(|a| a.last()) {
            self.entry = Some(e.clone());
        }
    }
}

// ---------------------------------------------------------------------------
// Connections

/// Writes the frames of one connection, server to client.
#[derive(Default)]
pub struct Encoder {
    memory: Memory,
}

impl Encoder {
    /// The next message as a whole frame. Messages must be sent in the
    /// order they are encoded, all of them.
    pub fn encode(&mut self, m: ServerMsg, blob: &[u8]) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        match m {
            ServerMsg::State(s) => {
                self.memory.write_state(&mut out, s).map_err(std::io::Error::other)?;
            }
            m @ (ServerMsg::Entries { .. } | ServerMsg::Message { .. } | ServerMsg::Pong { .. }) => {
                out.push(VALUE);
                let v = serde_json::to_value(&m).map_err(std::io::Error::other)?;
                let basis = self.memory.basis();
                self.memory.values.write(&mut out, &v, basis.as_ref());
                self.memory.remember_entry(&v);
            }
            m => return wire::encode(&m, blob),
        }
        Ok(wire::frame(&out, blob))
    }
}

/// Reads the messages of one connection, server to client.
#[derive(Default)]
pub struct Decoder {
    memory: Memory,
}

impl Decoder {
    /// The message in a frame's header, compact or JSON.
    pub fn decode(&mut self, header: &[u8]) -> std::io::Result<ServerMsg> {
        let mut r = Reader(header.get(1..).unwrap_or_default());
        match header.first() {
            Some(&STATE) => Ok(ServerMsg::State(self.memory.read_state(&mut r)?)),
            Some(&VALUE) => {
                let basis = self.memory.basis();
                let v = self.memory.values.read(&mut r, basis.as_ref(), 0)?;
                self.memory.remember_entry(&v);
                ServerMsg::deserialize(v).map_err(std::io::Error::other)
            }
            _ => serde_json::from_slice(header).map_err(std::io::Error::other),
        }
    }

    /// Read the next frame; returns the message, its blob and the bytes
    /// read.
    pub fn read(&mut self, r: &mut impl std::io::Read) -> std::io::Result<(ServerMsg, Vec<u8>, usize)> {
        let (h, b) = wire::read_frame(r)?;
        let n = 8 + h.len() + b.len();
        Ok((self.decode(&h)?, b, n))
    }
}

/// A client's message as a frame.
pub fn encode_client(m: &ClientMsg) -> std::io::Result<Vec<u8>> {
    let ClientMsg::Input(i) = m else {
        return wire::encode(m, &[]);
    };
    let Input {
        seq,
        move_x,
        move_z,
        yaw,
        pitch,
        buttons,
    } = *i;
    let mut out = vec![INPUT, buttons];
    put(&mut out, seq as u64);
    put_i(&mut out, move_x as i64);
    put_i(&mut out, move_z as i64);
    put(&mut out, yaw as u64);
    put_i(&mut out, pitch as i64);
    Ok(wire::frame(&out, &[]))
}

/// Read a client's next message, compact or JSON, and the bytes read.
pub fn read_client(r: &mut impl std::io::Read) -> std::io::Result<(ClientMsg, usize)> {
    let (h, b) = wire::read_frame(r)?;
    let n = 8 + h.len() + b.len();
    Ok((decode_client(&h)?, n))
}

fn decode_client(h: &[u8]) -> std::io::Result<ClientMsg> {
    if h.first() != Some(&INPUT) {
        return serde_json::from_slice(h).map_err(std::io::Error::other);
    }
    let mut r = Reader(&h[1..]);
    let range = |_| bad("input out of range");
    let buttons = r.u8()?;
    Ok(ClientMsg::Input(Input {
        seq: r.id()?,
        move_x: r.i()?.try_into().map_err(range)?,
        move_z: r.i()?.try_into().map_err(range)?,
        yaw: r.u()?.try_into().map_err(range)?,
        pitch: r.i()?.try_into().map_err(range)?,
        buttons,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{EffectCue, Flight, SoundCue, UiState};
    use serde_json::json;

    /// Bytes of `m` as a JSON frame, to compare.
    fn plain_size(m: &ServerMsg) -> usize {
        wire::encode(m, &[]).unwrap().len()
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 24
        }
        fn f(&mut self, scale: f64) -> f64 {
            ((self.next() % 2_000_001) as f64 / 1e6 - 1.0) * scale
        }
    }

    fn view(id: u32, kind: &str, r: &mut Rng) -> EntityView {
        let mut v: EntityView =
            serde_json::from_value(json!({"id": id, "kind": kind, "pos": [r.f(500.0), r.f(50.0), r.f(500.0)], "yaw": r.f(180.0)})).unwrap();
        v.name = format!("{kind} {id}");
        v.scale = Some(1.25);
        if kind == "arrow" {
            v.flight = Some(Flight {
                v: [r.f(30.0), r.f(30.0), r.f(30.0)],
                g: 9.8,
                t: r.next(),
            });
        }
        v.rounded()
    }

    fn state(tick: u64) -> State {
        serde_json::from_value(json!({"tick": tick, "ack": 0, "you": null, "entities": []})).unwrap()
    }

    fn round_trip(e: &mut Encoder, d: &mut Decoder, m: ServerMsg, blob: &[u8]) -> usize {
        let want = serde_json::to_value(&m).unwrap();
        let f = e.encode(m, blob).unwrap();
        let (got, b, n) = d.read(&mut &f[..]).unwrap();
        assert_eq!(serde_json::to_value(&got).unwrap(), want);
        assert_eq!((b.as_slice(), n), (blob, f.len()));
        n
    }

    /// A long game: every message comes out as it went in.
    #[test]
    fn a_game_round_trips() {
        let mut r = Rng(7);
        let (mut e, mut d) = (Encoder::default(), Decoder::default());
        let mut alive: Vec<EntityView> = Vec::new();
        let mut ui = UiState::default();
        for t in 0..600u64 {
            let mut s = state(t * 2);
            s.ack = t as u32;
            let mut you = CharacterState::at(glam::DVec3::new(r.f(9.0), 0.1 + 0.2, r.f(1e-9)));
            you.vel = [r.f(1.0), 0.0, -0.0];
            you.on_ground = t % 3 == 0;
            you.wall = t % 5 == 0;
            s.you = (t % 50 != 49).then_some(you);
            if alive.len() > 30 {
                s.gone.push(alive.remove(r.next() as usize % 30).id);
            }
            for v in &mut alive {
                if r.next().is_multiple_of(2) {
                    v.pos[0] += r.f(0.3);
                    v.yaw = r.f(180.0);
                    *v = v.clone().rounded();
                    s.moves.push(v.moved());
                }
                if r.next().is_multiple_of(9) {
                    s.turns.push([v.id as f64, 0.1234, -0.5, 1.0, -1.0]);
                }
            }
            for k in 0..r.next() % 3 {
                let kind = ["player", "arrow", "slime"][r.next() as usize % 3];
                let v = view((t * 3 + k + 1) as u32, kind, &mut r);
                s.entities.push(v.clone());
                alive.push(v);
            }
            if t % 7 == 0 {
                s.platforms.push([5.0, r.f(9.0), 1.0, 0.0, r.f(0.1), 0.0, -0.0]);
                s.sounds.push(SoundCue {
                    name: "step".into(),
                    pos: Some([r.f(9.0), 1.0, 2.0]),
                    volume: 0.6,
                    material: (t % 2 == 0).then(|| "grass".into()),
                    by: Some(3),
                });
                s.effects.push(EffectCue {
                    name: "dust".into(),
                    pos: [r.f(9.0); 3],
                    dir: None,
                    material: None,
                });
            }
            s.hud = (t % 100 > 20).then(|| format!("Time left for you: {}", t / 30));
            if t % 11 == 0 {
                ui.screen = Some("hud é".into());
                ui.values
                    .insert(format!("k{}", r.next() % 40), json!({"n": r.next(), "deep": [1, 2.5, null, "x"]}));
                ui.values.remove(&format!("k{}", r.next() % 40));
                s.ui = Some(ui.clone());
            }
            s.digging = (t == 5).then_some(false);
            round_trip(&mut e, &mut d, ServerMsg::State(s), &[]);
            if t % 13 == 0 {
                let text = format!("message {t}");
                round_trip(&mut e, &mut d, ServerMsg::Message { text, from: "ana".into() }, &[]);
                let m = ServerMsg::Pong {
                    t: r.f(100.0),
                    server_tick_ms: 0.1,
                };
                round_trip(&mut e, &mut d, m, &[]);
                round_trip(&mut e, &mut d, ServerMsg::Model { hash: "ab".into() }, b"blob");
            }
        }
    }

    /// World edits: the second dig of a player costs little.
    #[test]
    fn digs_are_small() {
        let (mut e, mut d) = (Encoder::default(), Decoder::default());
        let entry = |seq: u64| {
            json!({"seq": seq, "time": format!("2026-12-22T10:00:{:02}Z", seq % 60), "author": "ana",
                "record": {"type": "edit", "ops": [{"op": "carve", "shape": {"kind": "sphere", "center": [seq as f64 * 0.37, 1.5, 2.25], "radius": 0.5}}]}})
        };
        let mut last = (0, 0);
        for k in 0..20u64 {
            let m = json!({"msg": "entries", "entries": [entry(2 * k + 1), entry(2 * k + 2)]});
            let m: ServerMsg = serde_json::from_value(m).unwrap();
            last = (plain_size(&m), round_trip(&mut e, &mut d, m, &[]));
        }
        assert!(last.1 * 4 < last.0, "plain {} compact {}", last.0, last.1);
    }

    /// Many strings: the table starts over on both ends alike.
    #[test]
    fn the_string_table_wraps() {
        let (mut e, mut d) = (Encoder::default(), Decoder::default());
        for i in 0..STRINGS * 3 {
            let (text, from) = (format!("{}", i % (STRINGS + 7)), "ana".into());
            round_trip(&mut e, &mut d, ServerMsg::Message { text, from }, &[]);
        }
    }

    #[test]
    fn moves_are_small() {
        let mut r = Rng(1);
        let (mut e, mut d) = (Encoder::default(), Decoder::default());
        let mut all: Vec<EntityView> = (1..=64).map(|i| view(i, "player", &mut r)).collect();
        let mut s = state(2);
        s.entities = all.clone();
        round_trip(&mut e, &mut d, ServerMsg::State(s), &[]);
        let mut s = state(4);
        for v in &mut all {
            v.pos[0] += 0.271;
            v.pos[2] -= 0.133;
            *v = v.clone().rounded();
            s.moves.push(v.moved());
        }
        let m = ServerMsg::State(s);
        let plain = plain_size(&m);
        let n = round_trip(&mut e, &mut d, m, &[]);
        assert!(n < 64 * 7 && n * 5 < plain, "plain {plain} compact {n}");
    }

    #[test]
    fn inputs_round_trip() {
        let i = Input::new(70000, [-0.7, 0.7], 359.99, -89.5, true, true).holding(true, false);
        let f = encode_client(&ClientMsg::Input(i)).unwrap();
        let (m, n) = read_client(&mut &f[..]).unwrap();
        assert!(matches!(m, ClientMsg::Input(j) if j == i));
        assert_eq!(n, f.len());
        assert!(n < 25, "{n} bytes");
    }

    /// Broken bytes are errors, never a crash.
    #[test]
    fn nonsense_is_refused() {
        let mut r = Rng(3);
        let mut s = state(2);
        s.entities = vec![view(1, "arrow", &mut r), view(2, "player", &mut r)];
        s.moves = vec![[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]];
        s.hud = Some("hello".into());
        let f = Encoder::default().encode(ServerMsg::State(s), &[]).unwrap();
        let h = &f[4..f.len() - 4];
        for n in 0..h.len() {
            assert!(Decoder::default().decode(&h[..n]).is_err(), "cut at {n}");
        }
        for _ in 0..20000 {
            let mut b = h.to_vec();
            for _ in 0..1 + r.next() % 4 {
                let at = r.next() as usize % b.len();
                b[at] = r.next() as u8;
            }
            let _ = Decoder::default().decode(&b);
            b[0] = INPUT;
            let _ = decode_client(&b);
            b[0] = VALUE;
            let _ = Decoder::default().decode(&b);
        }
    }
}
