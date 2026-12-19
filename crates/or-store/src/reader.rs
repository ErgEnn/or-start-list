//! What the sync thread reads, on its own read-only connection.

use std::path::Path;
use std::time::Duration;

use or_core::Envelope;
use rusqlite::{Connection, OpenFlags};

use crate::{DB_FILE, Lane, Result};

/// Where sync stands. One consistent snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncState {
    pub stream_id: String,
    /// The portal's stored position in this stream, as it last reported it.
    pub acked_seq: u64,
    /// The highest local seq; 0 when the log is empty.
    pub head_seq: u64,
    pub epoch: Option<String>,
    /// One per lane, in [`Lane::ALL`] order. Use [`SyncState::cursor`].
    pub cursors: [u64; 3],
    pub portal_url: String,
    pub device_token: String,
}

impl SyncState {
    pub fn cursor(&self, lane: Lane) -> u64 {
        self.cursors[lane as usize]
    }

    /// Events not uploaded yet.
    pub fn pending(&self) -> u64 {
        self.head_seq.saturating_sub(self.acked_seq)
    }
}

pub struct SyncReader {
    conn: Connection,
}

impl SyncReader {
    /// Open it after the store thread has reported `Loaded`: the database exists then.
    pub fn open(data_dir: &Path) -> Result<SyncReader> {
        let conn = Connection::open_with_flags(data_dir.join(DB_FILE), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        Ok(SyncReader { conn })
    }

    /// The state as committed. Commands still queued in the store thread are
    /// not in it yet: call `StoreHandle::flush` first when that matters.
    pub fn state(&self) -> Result<SyncState> {
        let state = self.conn.query_row(
            "SELECT stream_id, acked_seq, epoch,
               (SELECT COALESCE(MAX(seq), 0) FROM event_log),
               (SELECT cursor FROM lane WHERE name = 'core'),
               (SELECT cursor FROM lane WHERE name = 'registrations'),
               (SELECT cursor FROM lane WHERE name = 'directory'),
               COALESCE((SELECT value FROM setting WHERE key = 'portal_url'), ''),
               COALESCE((SELECT value FROM setting WHERE key = 'device_token'), '')
             FROM sync_state",
            [],
            |row| {
                Ok(SyncState {
                    stream_id: row.get(0)?,
                    acked_seq: row.get(1)?,
                    epoch: row.get(2)?,
                    head_seq: row.get(3)?,
                    cursors: [row.get(4)?, row.get(5)?, row.get(6)?],
                    portal_url: row.get(7)?,
                    device_token: row.get(8)?,
                })
            },
        )?;
        Ok(state)
    }

    /// The next events to upload: those above `seq`, in order, at most `limit`.
    pub fn events_after(&self, seq: u64, limit: usize) -> Result<Vec<Envelope>> {
        let mut statement = self.conn.prepare_cached("SELECT json FROM event_log WHERE seq > ?1 ORDER BY seq LIMIT ?2")?;
        let lines = statement.query_map((seq as i64, limit as i64), |row| row.get::<_, String>(0))?;
        let mut events = Vec::new();
        for line in lines {
            events.push(serde_json::from_str(&line?)?);
        }
        Ok(events)
    }
}
