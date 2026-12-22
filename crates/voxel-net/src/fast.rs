//! Movement, sent so that a lost packet never holds up the next one.
//!
//! A game's state goes two ways. What must arrive (new entities, world
//! edits, text, sounds) goes over the reliable stream, where a lost packet
//! makes everything after it wait. Where things are now goes in datagrams:
//! each is complete by itself, and a lost one is simply followed by a
//! newer one.
//!
//! A place is written as the difference from the last place of that entity
//! the client said it has, and is sent again and again until the client
//! says it has the newest. The client says which datagrams it got with its
//! inputs, which carry the last few inputs too, so that a lost one is made
//! good by the next.
//!
//! [`Sender`] is the server's end of one connection, [`Receiver`] the
//! client's. Neither knows about sockets.

use std::collections::{BTreeMap, HashMap, VecDeque};

use voxel_sim::{CharacterState, Input};

use crate::compact::{Encoder, Read, Reader, bad, put, put_i};
use crate::proto::{CutsceneCue, EntityView, ServerMsg, State};

/// Where an entity is and how it is turned: millimetres, tenths of a
/// degree, and for tumbling things the ten-thousandths of a quaternion, as
/// [`EntityView::rounded`] leaves them.
pub type Place = [i64; 9];

const SCALE: [f64; 9] = [1000.0, 1000.0, 1000.0, 10.0, 10.0, 1e4, 1e4, 1e4, 1e4];
/// Datagrams remembered until the client says it has them.
const REMEMBER: usize = 128;
/// Inputs sent again in case the last datagrams were lost.
pub const INPUTS_AGAIN: usize = 8;

pub fn place_of(e: &EntityView) -> Place {
    let r = e.rot.unwrap_or_default();
    let v = [e.pos[0], e.pos[1], e.pos[2], e.yaw, e.pitch, r[0], r[1], r[2], r[3]];
    std::array::from_fn(|k| (v[k] * SCALE[k]).round() as i64)
}

/// Put an entity at `p`.
pub fn set_place(e: &mut EntityView, p: &Place) {
    let at = |k: usize| p[k] as f64 / SCALE[k];
    e.pos = [at(0), at(1), at(2)];
    (e.yaw, e.pitch) = (at(3), at(4));
    if e.rot.is_some() {
        e.rot = Some([at(5), at(6), at(7), at(8)]);
    }
}

/// What a datagram from the server says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fast {
    pub tick: u64,
    /// The newest input of this client the server has applied, and its
    /// character after that. A state too big for one datagram has them
    /// only in the first.
    pub you: Option<(u32, CharacterState)>,
    /// Newer places of entities.
    pub places: Vec<(u32, Place)>,
}

// ---------------------------------------------------------------------------
// Server's end

struct Sent {
    /// The tick the client was told of it.
    since: u64,
    now: Place,
    /// The newest datagram with it the client has (0: the message that
    /// told of it), and the place in that.
    had: (u64, Place),
    /// The newest datagram it was in.
    newest: u64,
}

/// A datagram the client has not confirmed: its number, tick and places.
type Waiting = (u64, u64, Vec<(u32, Place)>);

#[derive(Default)]
pub struct Sender {
    /// Datagrams so far; they count from 1.
    count: u64,
    entities: BTreeMap<u32, Sent>,
    waiting: VecDeque<Waiting>,
    hud: Option<String>,
    cutscene: Option<CutsceneCue>,
}

impl Sender {
    /// Split a state into datagrams of at most `max` bytes, and what must
    /// go over the stream, when there is any.
    pub fn split(&mut self, mut s: State, max: usize) -> (Vec<Vec<u8>>, Option<State>) {
        for id in &s.gone {
            self.entities.remove(id);
        }
        for e in &s.entities {
            let now = place_of(e);
            self.entities.entry(e.id).and_modify(|x| x.now = now).or_insert(Sent {
                since: s.tick,
                now,
                had: (0, now),
                newest: 0,
            });
        }
        for m in s.moves.drain(..) {
            if let Some(x) = self.entities.get_mut(&(m[0] as u32)) {
                for k in 0..5 {
                    x.now[k] = (m[k + 1] * SCALE[k]).round() as i64;
                }
            }
        }
        for t in s.turns.drain(..) {
            if let Some(x) = self.entities.get_mut(&(t[0] as u32)) {
                for k in 5..9 {
                    x.now[k] = (t[k - 4] * SCALE[k]).round() as i64;
                }
            }
        }
        let you = s.you.take().map(|y| (s.ack, y));
        let datagrams = self.datagrams(s.tick, you, max);
        (datagrams, self.rest(s))
    }

    /// The parts for the stream; None when there is nothing to say.
    fn rest(&mut self, s: State) -> Option<State> {
        // Text and cutscene are in every state; here only when they change
        // (and then in whatever goes).
        let changed = s.hud != self.hud || s.cutscene != self.cutscene;
        if changed {
            (self.hud, self.cutscene) = (s.hud.clone(), s.cutscene.clone());
        }
        let empty = State {
            hud: s.hud.clone(),
            cutscene: s.cutscene.clone(),
            ..State::at(s.tick)
        };
        let s = State { ack: 0, ..s };
        (changed || s != empty).then_some(s)
    }

    fn datagrams(&mut self, tick: u64, you: Option<(u32, CharacterState)>, max: usize) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut you = you.as_ref();
        let mut todo = self
            .entities
            .iter_mut()
            .filter(|(_, x)| x.now != x.had.1 || x.newest != x.had.0)
            .peekable();
        // One at least: its tick drives the client's clock.
        while out.is_empty() || todo.peek().is_some() {
            self.count += 1;
            let n = self.count;
            let mut b = Vec::with_capacity(max.min(1500));
            put(&mut b, n);
            put(&mut b, tick);
            put_you(&mut b, you.take());
            let mut places = Vec::new();
            let mut last = 0i64;
            while let Some((id, x)) = todo.peek_mut() {
                let mut e = Vec::with_capacity(16);
                put_i(&mut e, **id as i64 - last);
                if x.had.0 == 0 {
                    // From the place it was told of with, and when that
                    // was: it may have left and come back since.
                    put(&mut e, 0);
                    put(&mut e, tick - x.since);
                } else {
                    put(&mut e, n - x.had.0);
                }
                put(&mut e, (0..9).filter(|k| x.now[*k] != x.had.1[*k]).map(|k| 1 << k).sum());
                for (now, had) in x.now.iter().zip(&x.had.1) {
                    if now != had {
                        put_i(&mut e, now.wrapping_sub(*had));
                    }
                }
                if b.len() + e.len() > max && !places.is_empty() {
                    break;
                }
                b.extend(e);
                x.newest = n;
                places.push((**id, x.now));
                last = **id as i64;
                todo.next();
            }
            self.waiting.push_back((n, tick, places));
            out.push(b);
        }
        while self.waiting.len() > REMEMBER {
            self.waiting.pop_front();
        }
        out
    }

    /// The client has these datagrams.
    pub fn got(&mut self, acks: Acks) {
        let entities = &mut self.entities;
        self.waiting.retain(|(n, tick, places)| {
            if !acks.has(*n) {
                return true;
            }
            for (id, p) in places {
                // An entity that left and came back starts afresh.
                if let Some(x) = entities.get_mut(id)
                    && *tick >= x.since
                    && *n > x.had.0
                {
                    x.had = (*n, *p);
                }
            }
            false
        });
    }
}

fn put_you(b: &mut Vec<u8>, you: Option<&(u32, CharacterState)>) {
    let Some((ack, you)) = you else {
        b.push(0);
        return;
    };
    // All fields by name: a new one must be added here to build.
    let CharacterState { pos, vel, on_ground, wall } = you;
    // Which speeds are not zero: standing still is common.
    let mask: u8 = (0..3).filter(|k| vel[*k].to_bits() != 0).map(|k| 8 << k).sum();
    b.push(1 | (*on_ground as u8) << 1 | (*wall as u8) << 2 | mask);
    put(b, *ack as u64);
    for c in pos.iter().chain(vel.iter().filter(|c| c.to_bits() != 0)) {
        b.extend(c.to_le_bytes());
    }
}

fn get_you(r: &mut Reader) -> Read<Option<(u32, CharacterState)>> {
    let f = r.u8()?;
    if f & 1 == 0 {
        return Ok(None);
    }
    let ack = r.id()?;
    let mut you = CharacterState {
        on_ground: f & 2 != 0,
        wall: f & 4 != 0,
        ..Default::default()
    };
    for c in &mut you.pos {
        *c = r.f64()?;
    }
    for (k, c) in you.vel.iter_mut().enumerate() {
        if f & (8 << k) != 0 {
            *c = r.f64()?;
        }
    }
    Ok(Some((ack, you)))
}

// ---------------------------------------------------------------------------
// Client's end

/// Which datagrams arrived: the newest, and the 32 before it as bits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Acks {
    newest: u64,
    before: u32,
}

impl Acks {
    fn has(&self, n: u64) -> bool {
        match self.newest.checked_sub(n) {
            Some(0) => n != 0,
            Some(d) if d <= 32 => self.before & (1 << (d - 1)) != 0,
            _ => false,
        }
    }

    fn add(&mut self, n: u64) {
        if n > self.newest {
            let by = n - self.newest;
            let all = ((self.before as u64) << 1 | (self.newest != 0) as u64) as u128;
            self.before = if by <= 32 { (all << (by - 1)) as u32 } else { 0 };
            self.newest = n;
        } else if let Some(d @ 1..=32) = self.newest.checked_sub(n) {
            self.before |= 1 << (d - 1);
        }
    }
}

struct Got {
    since: u64,
    /// Places by datagram, oldest first (0: the message that told of it).
    places: VecDeque<(u64, Place)>,
}

#[derive(Default)]
pub struct Receiver {
    entities: HashMap<u32, Got>,
    acks: Acks,
    /// The first state came over the stream: datagrams make sense now.
    started: bool,
}

impl Receiver {
    /// A state came over the stream. Entities in it that moved since get
    /// their newest place.
    pub fn state(&mut self, s: &mut State) {
        self.started = true;
        for id in &s.gone {
            self.entities.remove(id);
        }
        for e in &mut s.entities {
            match self.entities.get(&e.id).and_then(|g| g.places.back()) {
                Some((_, p)) => set_place(e, p),
                None => {
                    let got = Got {
                        since: s.tick,
                        places: VecDeque::from([(0, place_of(e))]),
                    };
                    self.entities.insert(e.id, got);
                }
            }
        }
    }

    /// Read a datagram. None: it came before the game did.
    pub fn datagram(&mut self, b: &[u8]) -> Read<Option<Fast>> {
        if !self.started {
            return Ok(None);
        }
        let mut r = Reader::new(b);
        let n = r.u()?;
        let mut out = Fast {
            tick: r.u()?,
            you: get_you(&mut r)?,
            places: Vec::new(),
        };
        let (mut id, mut complete) = (0i64, true);
        while !r.is_empty() {
            id = id.wrapping_add(r.i()?);
            let age = r.u()?;
            let told = if age == 0 { Some(out.tick.wrapping_sub(r.u()?)) } else { None };
            let mask = r.u()?;
            let mut p = Place::default();
            for (k, c) in p.iter_mut().enumerate() {
                if mask & (1 << k) != 0 {
                    *c = r.i()?;
                }
            }
            let key = u32::try_from(id).map_err(|_| bad("id out of range"))?;
            let from = if age == 0 {
                0
            } else {
                n.checked_sub(age).ok_or_else(|| bad("age out of range"))?
            };
            let Some(g) = self.entities.get_mut(&key) else {
                // Not told of it yet: say nothing, and it comes again.
                complete = false;
                continue;
            };
            if out.tick < g.since {
                continue; // from before it left and came back
            }
            if told.is_some_and(|t| t != g.since) {
                complete = false; // it came back, and that is still on its way
                continue;
            }
            let Some((_, had)) = g.places.iter().find(|(m, _)| *m == from) else {
                complete = false;
                continue;
            };
            for (c, h) in p.iter_mut().zip(had) {
                *c = c.wrapping_add(*h);
            }
            // The server never goes back to an older one.
            while g.places.front().is_some_and(|(m, _)| *m < from) {
                g.places.pop_front();
            }
            let at = g.places.partition_point(|(m, _)| *m < n);
            if at == g.places.len() {
                out.places.push((key, p));
            }
            g.places.insert(at, (n, p));
            if g.places.len() > REMEMBER + 2 {
                g.places.remove(1);
            }
        }
        if complete {
            self.acks.add(n);
        }
        Ok(Some(out))
    }

    pub fn acks(&self) -> Acks {
        self.acks
    }
}

/// A datagram to the server: what arrived, and the newest inputs (their
/// numbers follow each other, oldest first).
pub fn encode_inputs(acks: Acks, inputs: &[Input]) -> Vec<u8> {
    let mut b = Vec::with_capacity(16 + inputs.len() * 10);
    put(&mut b, acks.newest);
    b.extend(acks.before.to_le_bytes());
    put(&mut b, inputs.first().map_or(0, |i| i.seq) as u64);
    for i in inputs {
        // All fields by name: a new one must be added here to build.
        let Input {
            seq: _,
            move_x,
            move_z,
            yaw,
            pitch,
            buttons,
        } = *i;
        b.push(buttons);
        put_i(&mut b, move_x as i64);
        put_i(&mut b, move_z as i64);
        put(&mut b, yaw as u64);
        put_i(&mut b, pitch as i64);
    }
    b
}

pub fn decode_inputs(b: &[u8]) -> Read<(Acks, Vec<Input>)> {
    let mut r = Reader::new(b);
    let range = |_| bad("input out of range");
    let acks = Acks {
        newest: r.u()?,
        before: u32::from_le_bytes(r.bytes(4)?.try_into().map_err(|_| bad("cut short"))?),
    };
    let mut seq = r.id()?;
    let mut inputs = Vec::new();
    while !r.is_empty() && inputs.len() < 2 * INPUTS_AGAIN {
        inputs.push(Input {
            buttons: r.u8()?,
            seq,
            move_x: r.i()?.try_into().map_err(range)?,
            move_z: r.i()?.try_into().map_err(range)?,
            yaw: r.u()?.try_into().map_err(range)?,
            pitch: r.i()?.try_into().map_err(range)?,
        });
        seq = seq.wrapping_add(1);
    }
    Ok((acks, inputs))
}

/// Counts the bytes a connection would send, without one: for tests of
/// games that run in memory.
#[derive(Default)]
pub struct Meter {
    fast: Sender,
    stream: Encoder,
    acks: Acks,
}

impl Meter {
    pub fn down(&mut self, m: ServerMsg, blob: &[u8]) -> std::io::Result<usize> {
        let mut n = 0;
        let m = match m {
            ServerMsg::State(s) => {
                let (datagrams, rest) = self.fast.split(s, 1200);
                n += datagrams.iter().map(Vec::len).sum::<usize>();
                for k in 0..datagrams.len() as u64 {
                    self.acks.add(self.fast.count - k);
                }
                self.fast.got(self.acks);
                match rest {
                    Some(s) => ServerMsg::State(s),
                    None => return Ok(n),
                }
            }
            m => m,
        };
        Ok(n + self.stream.encode(m, blob)?.len())
    }

    pub fn up(&self, m: &crate::proto::ClientMsg) -> std::io::Result<usize> {
        Ok(match m {
            crate::proto::ClientMsg::Input(i) => encode_inputs(self.acks, &[*i; 3]).len(),
            m => crate::wire::encode(m, &[])?.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            self.0 >> 24
        }
        fn one_in(&mut self, n: u64) -> bool {
            self.next().is_multiple_of(n)
        }
    }

    fn view(id: u32, r: &mut Rng) -> EntityView {
        let mut v: EntityView =
            serde_json::from_value(json!({"id": id, "kind": "slime", "pos": [r.next() % 90, 1.5, -3.25], "yaw": 12.5})).unwrap();
        v.rot = id.is_multiple_of(5).then_some([0.0, 0.0, 0.0, 1.0]);
        v
    }

    /// Lose a third of the datagrams both ways, mix up the rest and hold
    /// back the stream: once things stand still, the client has every
    /// entity exactly where the server has it.
    #[test]
    fn places_agree_after_losses() {
        for seed in 0..30 {
            let mut r = Rng(seed);
            let (mut server, mut client) = (Sender::default(), Receiver::default());
            let mut truth: BTreeMap<u32, EntityView> = BTreeMap::new();
            let mut left: Vec<EntityView> = Vec::new();
            let mut seen: HashMap<u32, EntityView> = HashMap::new();
            let (mut stream, mut air, mut back) = (VecDeque::new(), Vec::new(), Vec::new());
            let mut next_id = 1;
            for t in 1..700u64 {
                let calm = t > 600;
                let mut s = State::at(t * 2);
                s.you = Some(CharacterState::default());
                if !calm {
                    if truth.len() > 60 || (truth.len() > 5 && r.one_in(9)) {
                        let id = *truth.keys().nth(r.next() as usize % truth.len()).unwrap();
                        left.push(truth.remove(&id).unwrap());
                        s.gone.push(id);
                    }
                    if r.one_in(3) {
                        // Some come back, with the same id.
                        let e = if r.one_in(2) && !left.is_empty() {
                            left.remove(0)
                        } else {
                            view(next_id, &mut r)
                        };
                        next_id += 1;
                        if !s.gone.contains(&e.id) {
                            truth.insert(e.id, e);
                        } else {
                            left.push(e);
                        }
                    }
                    for e in truth.values_mut() {
                        // Often back to where it was.
                        if r.one_in(3) {
                            e.pos[0] = (r.next() % 3) as f64 * 0.5;
                            e.yaw = (r.next() % 4) as f64 * 90.0;
                            if e.rot.is_some() {
                                e.rot = Some([0.5, -0.5, 0.0, (r.next() % 2) as f64]);
                            }
                            s.moves.push(e.moved());
                            s.turns.extend(e.turned());
                        }
                    }
                }
                for e in truth.values() {
                    if !server.entities.contains_key(&e.id) || s.gone.contains(&e.id) || (!calm && r.one_in(40)) {
                        s.entities.push(e.clone());
                    }
                }
                let (datagrams, rest) = server.split(s, 200);
                assert!(datagrams.iter().all(|d| d.len() <= 200));
                air.extend(datagrams);
                stream.extend(rest);
                while !stream.is_empty() && (calm || r.one_in(3)) {
                    let mut s: State = stream.pop_front().unwrap();
                    client.state(&mut s);
                    for id in &s.gone {
                        seen.remove(id);
                    }
                    for e in s.entities {
                        seen.insert(e.id, e);
                    }
                }
                while air.len() > if calm { 0 } else { 6 } {
                    let d = air.swap_remove(r.next() as usize % air.len());
                    if r.one_in(3) {
                        continue;
                    }
                    if let Some(f) = client.datagram(&d).unwrap() {
                        for (id, p) in f.places {
                            set_place(seen.get_mut(&id).unwrap(), &p);
                        }
                    }
                }
                back.push(encode_inputs(client.acks(), &[]));
                while back.len() > 3 {
                    let b = back.swap_remove(r.next() as usize % back.len());
                    if !r.one_in(3) {
                        server.got(decode_inputs(&b).unwrap().0);
                    }
                }
            }
            assert_eq!(seen.len(), truth.len());
            for (id, e) in &truth {
                assert_eq!(&seen[id], e, "seed {seed}");
            }
            // And then nothing more is sent but the clock and the player.
            let mut s = State::at(5000);
            s.you = Some(CharacterState::default());
            let (d, rest) = server.split(s, 1200);
            assert!(rest.is_none() && d.len() == 1 && d[0].len() < 40, "{}", d[0].len());
        }
    }

    #[test]
    fn acks_count_what_arrived() {
        let mut a = Acks::default();
        for n in [1, 2, 4, 3, 40, 39, 7] {
            a.add(n);
        }
        let has: Vec<u64> = (0..50).filter(|n| a.has(*n)).collect();
        assert_eq!(has, [39, 40]);
        let mut a = Acks::default();
        for n in [1, 3, 33] {
            a.add(n);
        }
        assert_eq!((0..50).filter(|n| a.has(*n)).collect::<Vec<_>>(), [1, 3, 33]);
    }

    #[test]
    fn your_own_state_is_exact() {
        let (mut server, mut client) = (
            Sender::default(),
            Receiver {
                started: true,
                ..Default::default()
            },
        );
        let mut s = State::at(8);
        s.ack = 70;
        let you = CharacterState {
            pos: [0.1 + 0.2, 1e-9, -5.0],
            vel: [0.0, -9.81 / 30.0, -0.0],
            on_ground: true,
            wall: true,
        };
        s.you = Some(you);
        let (d, _) = server.split(s, 1200);
        let f = client.datagram(&d[0]).unwrap().unwrap();
        assert_eq!((f.tick, f.you), (8, Some((70, you))));
    }

    #[test]
    fn inputs_round_trip_and_nonsense_is_refused() {
        let i = |n| Input::new(n, [-0.7, 0.7], 359.99, -89.5, true, true).holding(true, false);
        let mut acks = Acks::default();
        acks.add(900);
        let all: Vec<Input> = (70000..70008).map(i).collect();
        let b = encode_inputs(acks, &all);
        assert_eq!(decode_inputs(&b).unwrap(), (acks, all));
        let mut r = Rng(5);
        let mut s = State::at(2);
        s.entities = (1..20).map(|i| view(i, &mut r)).collect();
        s.moves = vec![[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]];
        let (d, _) = Sender::default().split(s.clone(), 1200);
        for _ in 0..20000 {
            let mut c = Receiver::default();
            c.state(&mut s.clone());
            for from in [&d[0], &b] {
                let mut x = from.clone();
                let at = r.next() as usize % x.len();
                x[at] = r.next() as u8;
                x.truncate(1 + r.next() as usize % x.len());
                let _ = c.datagram(&x);
                let _ = decode_inputs(&x);
            }
        }
    }
}
