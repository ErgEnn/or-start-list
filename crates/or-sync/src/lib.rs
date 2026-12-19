//! Sync with the portal: wire types, HTTP client, the sync thread.
//!
//! The thread owns the HTTP client and a read-only view of the database. It
//! never holds anything the UI waits for: [`SyncHandle`] only sends commands,
//! and results come back through the sink given to [`spawn`].

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

use or_store::{Lane, StoreHandle, SyncReader};

use crate::engine::Engine;
use crate::plan::Step;
use crate::portal::{HttpPortal, Portal, Timeouts};

mod engine;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod http_tests;
mod plan;
mod portal;
#[cfg(test)]
mod tests;
mod wire;

/// What the status bar shows. Sent through the sink whenever it changes.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncStatus {
    pub link: Link,
    /// Local events not yet acknowledged by the portal.
    pub pending: u64,
    /// The last successful exchange, tablet clock.
    pub last_ok_ms: Option<i64>,
    /// A short reason while the link is `Offline` or blocked.
    pub last_error: Option<String>,
    /// Set while a lane is being downloaded.
    pub download: Option<Download>,
    pub blocker: Option<Blocker>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Link {
    Offline,
    Syncing,
    Online,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Download {
    pub lane: Lane,
    pub remaining: u64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Blocker {
    /// No portal address or token yet.
    NotPaired,
    /// The portal rejected the token.
    NeedsPairing,
    NeedsUpdate,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Paired {
    pub device_name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SyncEvent {
    Status(SyncStatus),
    Paired(Result<Paired, String>),
}

enum Command {
    Poke,
    SyncNow,
    Pair { portal_url: String, code: String },
    RefreshAll,
}

/// Dropping it stops the sync thread promptly; nothing here waits for the network.
pub struct SyncHandle {
    commands: Sender<Command>,
    stop: Arc<AtomicBool>,
}

impl Drop for SyncHandle {
    fn drop(&mut self) {
        // Commands still queued are not carried out. A request in flight ends
        // by its own timeouts; nobody waits for it.
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl SyncHandle {
    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// A local save happened.
    pub fn poke(&self) {
        self.send(Command::Poke);
    }

    /// The "sync now" button.
    pub fn sync_now(&self) {
        self.send(Command::SyncNow);
    }

    /// The result arrives as [`SyncEvent::Paired`].
    pub fn pair(&self, portal_url: String, code: String) {
        self.send(Command::Pair { portal_url, code });
    }

    /// Downloads everything again.
    pub fn refresh_all(&self) {
        self.send(Command::RefreshAll);
    }
}

/// Starts the sync thread. It syncs at once if the tablet is paired, then
/// after each [`SyncHandle::poke`] and every 30 seconds.
pub fn spawn(data_dir: PathBuf, store: StoreHandle, sink: impl Fn(SyncEvent) + Send + 'static) -> SyncHandle {
    spawn_with(data_dir, store, sink, HttpPortal::new(Timeouts::PROTOCOL))
}

fn spawn_with(
    data_dir: PathBuf,
    store: StoreHandle,
    sink: impl Fn(SyncEvent) + Send + 'static,
    portal: impl Portal + Send + 'static,
) -> SyncHandle {
    let (commands, inbox) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    thread::Builder::new()
        .name("sync".into())
        .spawn(move || {
            // The database exists once the store thread serves commands.
            store.flush();
            let reader = match SyncReader::open(&data_dir) {
                Ok(reader) => reader,
                Err(error) => return log::error!("sync: cannot open the database: {error}"),
            };
            let start = Instant::now();
            let now = move || start.elapsed().as_millis() as u64;
            run(Engine::new(portal, store, reader, Box::new(sink), Box::new(now)), inbox, &stopped);
        })
        .expect("the sync thread starts");
    SyncHandle { commands, stop }
}

fn run(mut engine: Engine<impl Portal>, inbox: Receiver<Command>, stopped: &AtomicBool) {
    loop {
        if stopped.load(Ordering::Relaxed) {
            return;
        }
        // Commands first, each of them at most one request.
        match inbox.try_recv() {
            Ok(command) => {
                engine.handle(command);
                continue;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => return,
        }
        let Step::Wait(until) = engine.step() else { continue };
        let command = match until {
            Some(until) => match inbox.recv_timeout(Duration::from_millis(until.saturating_sub(engine.now()))) {
                Ok(command) => command,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match inbox.recv() {
                Ok(command) => command,
                Err(_) => return,
            },
        };
        if !stopped.load(Ordering::Relaxed) {
            engine.handle(command);
        }
    }
}
