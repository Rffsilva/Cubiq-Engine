//! The session on its own thread.
//!
//! Callers send closures; the session thread runs them one at a time, so
//! commands from several clients are applied in one order (the shape an
//! authoritative multiplayer server needs) and a slow command never blocks
//! the caller's I/O. A panic inside a command is caught and reported as an
//! internal error; the session then reloads its world from the journal so
//! it never runs on half-changed state.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::thread::JoinHandle;

use crossbeam_channel::{Sender, bounded, unbounded};

use crate::error::{ApiError, ApiResult};
use crate::session::Session;

type Job = Box<dyn FnOnce(&mut Session) + Send>;

#[derive(Clone)]
pub struct SessionHandle {
    tx: Sender<Job>,
}

pub struct SessionThread {
    pub handle: SessionHandle,
    pub join: JoinHandle<()>,
}

impl SessionHandle {
    pub fn spawn(mut session: Session) -> SessionThread {
        let (tx, rx) = unbounded::<Job>();
        let join = std::thread::Builder::new()
            .name("voxel-session".into())
            .spawn(move || {
                for job in rx {
                    job(&mut session);
                }
                session.close();
            })
            .expect("spawn session thread");
        SessionThread {
            handle: SessionHandle { tx },
            join,
        }
    }

    /// Run `f` on the session thread and wait for its result.
    pub fn call<R: Send + 'static>(&self, f: impl FnOnce(&mut Session) -> ApiResult<R> + Send + 'static) -> ApiResult<R> {
        self.submit(f).wait()
    }

    /// Queue `f` now and return a ticket for its result. Commands run in
    /// the order they were submitted, so an async caller that submits
    /// before its first `await` keeps its requests in arrival order.
    pub fn submit<R: Send + 'static>(&self, f: impl FnOnce(&mut Session) -> ApiResult<R> + Send + 'static) -> Ticket<R> {
        let (rtx, rrx) = bounded(1);
        let job: Job = Box::new(move |s: &mut Session| {
            let r = match catch_unwind(AssertUnwindSafe(|| f(s))) {
                Ok(r) => r,
                Err(p) => {
                    let msg = p
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "unknown panic".into());
                    log::error!("command panicked: {msg}");
                    s.recover();
                    Err(ApiError::internal(format!("the engine hit a bug and recovered: {msg}")))
                }
            };
            let _ = rtx.send(r);
        });
        let sent = self.tx.send(job).is_ok();
        Ticket { rx: rrx, sent }
    }
}

/// A queued command's result.
pub struct Ticket<R> {
    rx: crossbeam_channel::Receiver<ApiResult<R>>,
    sent: bool,
}

impl<R> Ticket<R> {
    /// Block until the command has run.
    pub fn wait(self) -> ApiResult<R> {
        if !self.sent {
            return Err(ApiError::internal("the session thread has stopped"));
        }
        self.rx
            .recv()
            .map_err(|_| ApiError::internal("the session thread stopped while running the command"))?
    }
}
