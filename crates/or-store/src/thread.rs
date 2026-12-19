//! The store thread: the only writer. Everything else talks to it through
//! [`StoreHandle`] and hears back through the sink given to [`spawn`].

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

use or_core::{Change, LocalEvent, Model};

use crate::store::{Setting, Settings, Store};
use crate::Lane;

/// A download is written, and reported, in parts of at most this many rows.
const CHUNK: usize = 500;

/// What the store thread reports. The sink receives these on the store thread:
/// it should only pass them on (wrap, send to the UI's channel, wake the UI).
#[derive(Debug)]
pub enum StoreEvent {
    /// Once, at start: the model built from the database.
    Loaded { model: Box<Model>, settings: Settings },
    /// The save is committed in the database. Apply the changes to the model.
    Saved { token: u64, changes: Vec<Change> },
    /// Nothing was saved.
    SaveFailed { token: u64, error: String },
    /// Follows a `Saved` whose events did not reach the journal, the second
    /// copy. They are written with the next save, or at the next start.
    JournalFailed(String),
    /// Rows changed by a download; at most 500 per message.
    Changes(Vec<Change>),
    SettingsChanged(Settings),
    /// The data directory cannot be used (for example it was written by a newer
    /// app). The thread has stopped.
    Fatal(String),
}

/// One page of a download (protocol.md 5.1), ready to store.
#[derive(Debug)]
pub struct Page {
    pub lane: Lane,
    /// `Change::Put(row)` for a row, `Change::Del(row.key())` for one sent with `del: true`.
    pub changes: Vec<Change>,
    /// The response's `next`.
    pub next_cursor: u64,
    /// The response's `epoch`. A page from another epoch than the stored one is dropped.
    pub epoch: String,
    /// The response said `more: false`.
    pub lane_done: bool,
}

enum Command {
    Append { token: u64, at_ms: i64, events: Vec<LocalEvent> },
    SetSetting(Setting),
    Acked(u64),
    ApplyPage(Page),
    NewStream,
    ResetFeeds(String),
    Flush(Sender<()>),
    Shutdown,
}

#[derive(Clone)]
pub struct StoreHandle {
    commands: Sender<Command>,
}

impl StoreHandle {
    fn send(&self, command: Command) {
        // The thread is gone only after Shutdown or a fatal error; nothing to do then.
        let _ = self.commands.send(command);
    }

    /// Saves events. The store gives each an id and a seq, commits them and
    /// answers `Saved` or `SaveFailed` with the same token.
    pub fn append(&self, token: u64, at_ms: i64, events: Vec<LocalEvent>) {
        self.send(Command::Append { token, at_ms, events });
    }

    /// Answers `SettingsChanged`.
    pub fn set_setting(&self, setting: Setting) {
        self.send(Command::SetSetting(setting));
    }

    /// The `ackedSeq` of an upload response, as given (it may go down).
    pub fn acked(&self, seq: u64) {
        self.send(Command::Acked(seq));
    }

    /// Stores a downloaded page and its cursor. Saves are served between its parts.
    pub fn apply_page(&self, page: Page) {
        self.send(Command::ApplyPage(page));
    }

    /// After `409 stream_forked`: a new stream id, nothing acknowledged.
    pub fn new_stream(&self) {
        self.send(Command::NewStream);
    }

    /// A response carried another `epoch` than the stored one (also the very
    /// first time), or staff asked to download everything again: stores the
    /// epoch and sets all cursors to 0.
    pub fn reset_feeds(&self, epoch: String) {
        self.send(Command::ResetFeeds(epoch));
    }

    /// Waits until everything sent before this call is done. For the sync
    /// thread, before it reads the state again. Never call it from the sink.
    pub fn flush(&self) {
        let (done, wait) = mpsc::channel();
        self.send(Command::Flush(done));
        let _ = wait.recv();
    }

    /// Finishes what is queued, then stops the thread. Join it to wait.
    pub fn shutdown(&self) {
        self.send(Command::Shutdown);
    }
}

/// Starts the store thread on a data directory. It opens (or creates, or
/// repairs) the database, reports `Loaded`, then serves commands.
pub fn spawn(data_dir: PathBuf, sink: impl Fn(StoreEvent) + Send + 'static) -> (StoreHandle, JoinHandle<()>) {
    let (commands, inbox) = mpsc::channel();
    let thread = thread::Builder::new()
        .name("store".into())
        .spawn(move || run(data_dir, inbox, sink))
        .expect("the store thread starts");
    (StoreHandle { commands }, thread)
}

fn run(data_dir: PathBuf, inbox: Receiver<Command>, sink: impl Fn(StoreEvent)) {
    let mut store = match Store::open(&data_dir) {
        Ok(store) => store,
        Err(error) => return sink(StoreEvent::Fatal(error.to_string())),
    };
    match store.load() {
        Ok((model, settings)) => sink(StoreEvent::Loaded { model: Box::new(model), settings }),
        Err(error) => return sink(StoreEvent::Fatal(error.to_string())),
    }

    // Commands that arrived while a page was being written, in order.
    let mut waiting: VecDeque<Command> = VecDeque::new();
    loop {
        let command = match waiting.pop_front() {
            Some(command) => command,
            None => match inbox.recv() {
                Ok(command) => command,
                Err(_) => break,
            },
        };
        let done = match command {
            Command::Append { token, at_ms, events } => {
                append(&mut store, &sink, token, at_ms, events);
                Ok(())
            }
            Command::ApplyPage(page) => apply_page(&mut store, &sink, page, &inbox, &mut waiting),
            Command::SetSetting(setting) => store.set_setting(setting).map(|settings| sink(StoreEvent::SettingsChanged(settings))),
            Command::Acked(seq) => store.set_acked(seq),
            Command::NewStream => store.new_stream(),
            Command::ResetFeeds(epoch) => store.reset_feeds(&epoch),
            Command::Flush(done) => {
                let _ = done.send(());
                Ok(())
            }
            Command::Shutdown => break,
        };
        // Nothing was written; the sync thread reads the state again and retries.
        if let Err(error) = done {
            log::error!("store: {error}");
        }
    }
}

fn append(store: &mut Store, sink: &impl Fn(StoreEvent), token: u64, at_ms: i64, events: Vec<LocalEvent>) {
    match store.append(at_ms, events) {
        Ok((changes, journaled)) => {
            sink(StoreEvent::Saved { token, changes });
            if let Err(error) = journaled {
                log::error!("journal: {error}");
                sink(StoreEvent::JournalFailed(error.to_string()));
            }
        }
        Err(error) => sink(StoreEvent::SaveFailed { token, error: error.to_string() }),
    }
}

fn apply_page(
    store: &mut Store,
    sink: &impl Fn(StoreEvent),
    page: Page,
    inbox: &Receiver<Command>,
    waiting: &mut VecDeque<Command>,
) -> crate::Result<()> {
    if !store.epoch_is(&page.epoch) {
        log::warn!("store: dropping a {} page of another epoch", page.lane.as_str());
        return Ok(());
    }
    let mut rest = page.changes;
    loop {
        let later = rest.split_off(rest.len().min(CHUNK));
        let last = later.is_empty();
        let applied = store.apply_chunk(page.lane, rest, last.then_some((page.next_cursor, page.lane_done)))?;
        // A sweep can remove more than one part's worth.
        for part in applied.chunks(CHUNK) {
            sink(StoreEvent::Changes(part.to_vec()));
        }
        if last {
            return Ok(());
        }
        rest = later;
        // A save must not wait for the whole page: serve the ones that came in.
        while let Ok(command) = inbox.try_recv() {
            match command {
                Command::Append { token, at_ms, events } => append(store, sink, token, at_ms, events),
                other => waiting.push_back(other),
            }
        }
    }
}
