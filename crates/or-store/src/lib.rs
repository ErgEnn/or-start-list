//! Local storage for the tablet: the event log, mirrored portal data, the
//! journal file and the store thread that owns the only read-write connection.
//!
//! Files in the data directory: `tablet.sqlite` (+ `-wal`, `-shm`),
//! `journal.jsonl`, `backup/`, `quarantine/` and `app.lock`.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;

mod journal;
mod reader;
mod rows;
mod schema;
mod store;
mod thread;

pub use reader::{SyncReader, SyncState};
pub use store::{KeyboardMode, Setting, Settings};
pub use thread::{Page, StoreEvent, StoreHandle, spawn};

pub const DB_FILE: &str = "tablet.sqlite";
pub const JOURNAL_FILE: &str = "journal.jsonl";
pub const LOCK_FILE: &str = "app.lock";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("file: {0}")]
    Io(#[from] io::Error),
    #[error("data: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the data was written by a newer version of the app (schema {found}, this app knows {supported})")]
    TooNew { found: u32, supported: u32 },
}

pub type Result<T> = std::result::Result<T, Error>;

/// A download lane of protocol.md 5.1. Each has its own cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lane {
    Core,
    Registrations,
    Directory,
}

impl Lane {
    /// In download order.
    pub const ALL: [Lane; 3] = [Lane::Core, Lane::Registrations, Lane::Directory];

    /// The `lane` query parameter.
    pub fn as_str(self) -> &'static str {
        match self {
            Lane::Core => "core",
            Lane::Registrations => "registrations",
            Lane::Directory => "directory",
        }
    }
}

/// Takes the single-instance lock of a data directory. Keep the returned file
/// for as long as the app runs. `Ok(None)`: another instance holds it.
pub fn lock(data_dir: &Path) -> io::Result<Option<File>> {
    fs::create_dir_all(data_dir)?;
    let file = File::options().read(true).write(true).create(true).truncate(false).open(data_dir.join(LOCK_FILE))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_lock_is_held_by_one() {
        let dir = tempfile::tempdir().unwrap();
        let first = super::lock(dir.path()).unwrap();
        assert!(first.is_some());
        assert!(super::lock(dir.path()).unwrap().is_none());
        drop(first);
        assert!(super::lock(dir.path()).unwrap().is_some());
    }
}
