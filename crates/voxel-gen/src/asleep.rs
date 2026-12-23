//! Models that rest in their files.
//!
//! A big world places thousands of models and a player sees a few of them.
//! A model with a file is unpacked when something asks for its voxels, and
//! put back to rest when others need the room: the ones used longest ago go
//! first. What is unpacked follows what is in use, not the size of the game.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};

use glam::IVec3;

use crate::edits::{ReadModel, Store};

/// Room for unpacked models, MB, unless `CUBIQ_MODEL_MB` says otherwise.
const ROOM_MB: usize = 128;

/// Bytes of unpacked models that stay in memory, for the whole program.
static ROOM: LazyLock<AtomicUsize> = LazyLock::new(|| {
    let mb = std::env::var("CUBIQ_MODEL_MB").ok().and_then(|v| v.trim().parse().ok());
    AtomicUsize::new(mb.unwrap_or(ROOM_MB).saturating_mul(1 << 20))
});
/// Bytes of unpacked models in memory that have a file.
static AWAKE: AtomicUsize = AtomicUsize::new(0);
/// Goes up whenever a model is unpacked: the time models are last used at.
static CLOCK: AtomicU64 = AtomicU64::new(1);
/// The unpacked models.
static LIST: Mutex<Vec<Weak<Resting>>> = Mutex::new(Vec::new());

/// How many bytes of unpacked models stay in memory before the ones used
/// longest ago are let go. Models in use stay whatever this says.
pub fn set_model_room(bytes: usize) {
    ROOM.store(bytes, Ordering::Relaxed);
    make_room();
}

/// Bytes of unpacked models in memory now, of those that have a file.
pub fn models_awake() -> usize {
    AWAKE.load(Ordering::Relaxed)
}

/// The voxels of a model that has a file.
pub(crate) struct Resting {
    /// Files with this model: projects share models, and one may go away.
    files: Mutex<Vec<PathBuf>>,
    size: IVec3,
    read: ReadModel,
    here: RwLock<Option<Arc<Store>>>,
    used: AtomicU64,
}

impl Resting {
    pub(crate) fn new(file: PathBuf, size: IVec3, read: ReadModel, here: Option<Store>) -> Arc<Self> {
        let r = Arc::new(Self {
            files: Mutex::new(vec![file]),
            size,
            read,
            here: RwLock::new(None),
            used: AtomicU64::new(0),
        });
        if let Some(s) = here {
            r.keep(&mut r.here.write().unwrap(), Arc::new(s));
            r.enlist();
        }
        r
    }

    pub(crate) fn add_file(&self, file: &Path) {
        let mut files = self.files.lock().unwrap();
        if !files.iter().any(|f| f == file) {
            // Games played on copies of a project come and go.
            if files.len() >= 8 {
                files.retain(|f| f.exists());
            }
            files.push(file.to_path_buf());
        }
    }

    fn keep(&self, here: &mut Option<Arc<Store>>, s: Arc<Store>) {
        AWAKE.fetch_add(s.bytes(), Ordering::Relaxed);
        self.used.store(CLOCK.fetch_add(1, Ordering::Relaxed), Ordering::Relaxed);
        *here = Some(s);
    }

    fn enlist(self: &Arc<Self>) {
        let mut list = LIST.lock().unwrap();
        // Now and then without those whose world was closed.
        if list.len() >= 1024 && list.len().is_power_of_two() {
            list.retain(|m| m.strong_count() > 0);
        }
        list.push(Arc::downgrade(self));
        drop(list);
        make_room();
    }

    /// The voxels, unpacked now if they are not in memory. None: no file of
    /// this model can be read any more.
    pub(crate) fn open(self: &Arc<Self>) -> Option<Arc<Store>> {
        if let Some(s) = &*self.here.read().unwrap() {
            self.used.store(CLOCK.load(Ordering::Relaxed), Ordering::Relaxed);
            return Some(s.clone());
        }
        let mut here = self.here.write().unwrap();
        // Another thread may have been quicker.
        if let Some(s) = &*here {
            return Some(s.clone());
        }
        let files = self.files.lock().unwrap().clone();
        let mut problem = String::new();
        for f in &files {
            let model = (self.read)(f).and_then(|m| {
                let same = m.size() == self.size;
                m.into_store().filter(|_| same).ok_or_else(|| "it holds another model".to_string())
            });
            match model {
                Ok(s) => {
                    let s = Arc::new(s);
                    self.keep(&mut here, s.clone());
                    // Not while holding this model: making room looks at all.
                    drop(here);
                    self.enlist();
                    return Some(s);
                }
                Err(e) => problem = format!("{}: {e}", f.display()),
            }
        }
        // Asked for again next time: the file may be back by then.
        log::error!("a placed model cannot be read, its place stays empty: {problem}");
        None
    }

    fn rest(here: &mut Option<Arc<Store>>) {
        if let Some(s) = here.take() {
            AWAKE.fetch_sub(s.bytes(), Ordering::Relaxed);
        }
    }
}

impl Drop for Resting {
    fn drop(&mut self) {
        Self::rest(self.here.get_mut().unwrap_or_else(|e| e.into_inner()));
    }
}

/// Lets go of the models used longest ago until a quarter of the room is
/// free, if there is too much.
fn make_room() {
    let room = ROOM.load(Ordering::Relaxed);
    if models_awake() <= room {
        return;
    }
    let mut list = LIST.lock().unwrap();
    let mut all: Vec<(u64, Arc<Resting>)> = list
        .drain(..)
        .filter_map(|m| m.upgrade())
        .map(|m| (m.used.load(Ordering::Relaxed), m))
        .collect();
    all.sort_by_key(|m| m.0);
    for (_, m) in all {
        let mut stays = true;
        if models_awake() > room / 4 * 3
            // One that is being unpacked or looked at is in use.
            && let Ok(mut here) = m.here.try_write()
        {
            Resting::rest(&mut here);
            stays = false;
        }
        if stays {
            list.push(Arc::downgrade(&m));
        }
    }
}
