//! Buildings that come down (`game.collapse`) in a window: their pieces are
//! cut on other threads, uploaded a few each frame, and drawn where
//! `voxel_api::collapse` says they are, with the dust.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use glam::{DVec3, IVec3};
use voxel_api::collapse::{self, Collapse, Detail};
use voxel_gen::VoxelModel;
use voxel_render::objects::{ReadyModel, close_boxes};
use voxel_render::{ObjectInstance, ObjectsGpu};

/// Time a frame may spend on uploading pieces.
const PER_FRAME: Duration = Duration::from_millis(2);
/// Bytes of pieces a frame may upload; one piece may go over it.
const BYTES: u64 = 1 << 20;
/// Most boxes a piece is drawn as.
const BOXES: usize = 5;
/// Pieces are shown this long before the building gives way, seconds: the
/// change of the world does not wait for the clock pictures are drawn by.
const EARLY: f64 = 0.15;
/// Past this share of the pool for models, new buildings are cut coarser.
const FULL: f64 = 0.6;
/// Most buildings drawn at once in the finest detail, and in the one after
/// it: in a falling street nobody looks at each, and pieces and dust before
/// each other are what costs a picture its time.
const FINE: [usize; 2] = [5, 12];
/// Models of pieces; a building's entity id and the piece follow.
const IDS: u64 = 0xFD00_0000_0000_0000;

/// A building as a game knows it now.
pub struct Building {
    /// Its entity.
    pub id: u32,
    /// Bottom centre, metres.
    pub foot: DVec3,
    pub model: Arc<VoxelModel>,
    pub how: Collapse,
}

struct Piece {
    /// Its boxes, not uploaded yet.
    ready: Vec<ReadyModel>,
    /// Middle of each box, metres from the middle of the piece.
    boxes: Vec<DVec3>,
    middle: DVec3,
    size: DVec3,
    voxel: f64,
}

type Cut = Vec<Piece>;

struct Ruin {
    how: Collapse,
    foot: DVec3,
    detail: Detail,
    cutting: Option<Receiver<Cut>>,
    pieces: Cut,
}

type Job = (Arc<VoxelModel>, Collapse, Detail, Sender<Cut>);

/// The buildings a window draws coming down.
#[derive(Default)]
pub struct Ruins {
    list: BTreeMap<u32, Ruin>,
    jobs: Option<Sender<Job>>,
    puffs: Vec<collapse::Puff>,
}

fn cut((model, how, detail, done): Job) {
    let pieces = collapse::chunks(&model, &how, detail)
        .into_iter()
        .map(|c| {
            let whole = c.size.as_dvec3();
            let (mut ready, mut boxes) = (Vec::new(), Vec::new());
            for (lo, size, voxels) in close_boxes(c.size, &c.voxels, BOXES) {
                if let Ok(m) = ReadyModel::new(size, &voxels) {
                    ready.push(m);
                    boxes.push((lo.as_dvec3() + (size.as_dvec3() - whole) * 0.5) * c.voxel);
                }
            }
            Piece {
                ready,
                boxes,
                middle: c.middle,
                size: whole * c.voxel,
                voxel: c.voxel,
            }
        })
        .collect();
    let _ = done.send(pieces);
}

fn piece_id(entity: u32, i: usize, part: usize) -> u64 {
    IDS | (entity as u64) << 16 | (i as u64) << 8 | part as u64
}

impl Ruins {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Whether this building is known already ([`Self::show`] then needs it
    /// no more).
    pub fn knows(&self, id: u32) -> bool {
        self.list.contains_key(&id)
    }

    /// Start on a building seen for the first time.
    pub fn add(&mut self, objects: &ObjectsGpu, eye: DVec3, b: Building) {
        if self.knows(b.id) {
            return;
        }
        let size = DVec3::from_array(b.how.whole).max_element();
        let (used, all) = objects.pool_bytes();
        let coarser = Detail::from(used as f64 > all as f64 * FULL);
        let mut detail = (collapse::detail_at(b.foot.distance(eye), size) + coarser).min(2);
        while let Some(most) = FINE.get(detail as usize)
            && self.list.values().filter(|r| r.detail == detail).count() >= *most
        {
            detail += 1;
        }
        let jobs = self.jobs.get_or_insert_with(|| {
            let (tx, rx) = channel::<Job>();
            let rx = Arc::new(std::sync::Mutex::new(rx));
            for _ in 0..2 {
                let rx = rx.clone();
                std::thread::spawn(move || {
                    loop {
                        let next = rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                        let Ok(job) = next else { return };
                        cut(job);
                    }
                });
            }
            tx
        });
        let (tx, rx) = channel();
        let _ = jobs.send((b.model, b.how.clone(), detail, tx));
        self.list.insert(
            b.id,
            Ruin {
                how: b.how,
                foot: b.foot,
                detail,
                cutting: Some(rx),
                pieces: Vec::new(),
            },
        );
    }

    /// Forget those whose entity is gone.
    pub fn keep(&mut self, objects: &mut ObjectsGpu, here: impl Fn(u32) -> bool) {
        self.list.retain(|id, r| {
            let stays = here(*id);
            if !stays {
                for (i, p) in r.pieces.iter().enumerate() {
                    (0..p.boxes.len()).for_each(|k| objects.remove_model(piece_id(*id, i, k)));
                }
            }
            stays
        });
    }

    /// Upload what is ready, and what to draw at game time `t`, seconds.
    /// `cube` answers the model of a cube of a material.
    pub fn show(
        &mut self,
        objects: &mut ObjectsGpu,
        queue: &wgpu::Queue,
        t: f64,
        mut cube: impl FnMut(&mut ObjectsGpu, &str) -> Option<u64>,
    ) -> Vec<ObjectInstance> {
        let mut out = Vec::new();
        let due = Instant::now() + PER_FRAME;
        let mut bytes = 0;
        let mut new = Vec::new();
        for (id, r) in &mut self.list {
            if let Some(rx) = &r.cutting
                && let Ok(p) = rx.try_recv()
            {
                r.pieces = p;
                r.cutting = None;
            }
            let age = t - r.how.start as f64 * voxel_sim::DT;
            for (i, p) in r.pieces.iter_mut().enumerate() {
                if !p.ready.is_empty() && bytes < BYTES && Instant::now() < due {
                    bytes += p.ready.iter().map(ReadyModel::bytes).sum::<u64>();
                    new.extend(p.ready.drain(..).enumerate().map(|(k, m)| (piece_id(*id, i, k), m)));
                }
                if !p.ready.is_empty() || age < -EARLY {
                    continue;
                }
                if let Some((at, turn)) = collapse::piece_at(&r.how, i, p.middle, p.size, age) {
                    out.extend(p.boxes.iter().enumerate().map(|(k, middle)| ObjectInstance {
                        model: piece_id(*id, i, k),
                        position: r.foot + at + turn * *middle,
                        rotation: turn,
                        voxel_size: p.voxel,
                        warp: glam::DMat3::IDENTITY,
                        colours: None,
                    }));
                }
            }
            self.puffs.clear();
            collapse::dust_at(&r.how, r.detail, age, &mut self.puffs);
            if !self.puffs.is_empty()
                && let Some(model) = cube(objects, &r.how.dust_material)
            {
                out.extend(self.puffs.iter().map(|p| ObjectInstance {
                    model,
                    position: r.foot + p.pos,
                    rotation: p.turn,
                    voxel_size: p.size,
                    warp: glam::DMat3::IDENTITY,
                    colours: None,
                }));
            }
        }
        // Without room a piece is missing: dust hides it.
        if !new.is_empty()
            && let Err(e) = objects.put_all_ready(queue, new)
        {
            log::warn!("pieces of a building: {e}");
        }
        out
    }
}

/// The renderer's id of a one-voxel model of a material, as particles use.
pub fn cube_id(material: u16) -> u64 {
    0xFE00_0000_0000_0000u64 | material as u64
}

/// Make sure the one-voxel model of a material is there.
pub fn cube(objects: &mut ObjectsGpu, queue: &wgpu::Queue, material: u16) -> Option<u64> {
    let id = cube_id(material);
    if !objects.has_model(id) {
        objects.set_model(queue, id, IVec3::ONE, &[material]).ok()?;
    }
    Some(id)
}
