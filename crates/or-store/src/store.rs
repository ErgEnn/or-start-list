//! The store itself: everything that writes. Lives on the store thread.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::Path;

use or_core::{Change, Envelope, LocalEvent, Model, Row, project};
use rusqlite::{Connection, TransactionBehavior};

use crate::journal::Journal;
use crate::rows::{self, Stamp};
use crate::{JOURNAL_FILE, Lane, Result, schema};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyboardMode {
    /// The keyboard the app draws itself.
    #[default]
    App,
    /// The Windows touch keyboard.
    System,
}

/// The device's settings, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Empty until the tablet is paired.
    pub portal_url: String,
    pub device_token: String,
    pub device_name: String,
    /// 100 is the normal size.
    pub text_scale_percent: u32,
    pub selected_event_id: Option<String>,
    pub keyboard: KeyboardMode,
}

/// One setting to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    PortalUrl(String),
    DeviceToken(String),
    DeviceName(String),
    TextScalePercent(u32),
    SelectedEvent(Option<String>),
    Keyboard(KeyboardMode),
}

impl Setting {
    /// The stored key and value; no value removes the key.
    fn pair(self) -> (&'static str, Option<String>) {
        match self {
            Setting::PortalUrl(url) => ("portal_url", Some(url)),
            Setting::DeviceToken(token) => ("device_token", Some(token)),
            Setting::DeviceName(name) => ("device_name", Some(name)),
            Setting::TextScalePercent(percent) => ("text_scale_percent", Some(percent.to_string())),
            Setting::SelectedEvent(event_id) => ("selected_event_id", event_id),
            Setting::Keyboard(KeyboardMode::App) => ("keyboard", None),
            Setting::Keyboard(KeyboardMode::System) => ("keyboard", Some("system".into())),
        }
    }
}

pub(crate) struct Store {
    conn: Connection,
    journal: Journal,
    // Copies of what the database holds; this is the only writer.
    head: u64,
    acked: u64,
    generation: i64,
    epoch: Option<String>,
    /// Lines of committed events the journal refused; tried again with the next save.
    unjournaled: Vec<String>,
}

impl Store {
    /// Opens the data directory and makes the database and the journal agree.
    pub(crate) fn open(dir: &Path) -> Result<Store> {
        fs::create_dir_all(dir)?;
        let conn = schema::open(dir)?;
        let (journal, journaled) = Journal::open(&dir.join(JOURNAL_FILE))?;
        let (acked, generation, epoch) =
            conn.query_row("SELECT acked_seq, generation, epoch FROM sync_state", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        let head = conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM event_log", [], |row| row.get(0))?;
        let mut store = Store { conn, journal, head, acked, generation, epoch, unjournaled: Vec::new() };
        store.reconcile(journaled)?;
        Ok(store)
    }

    /// Copies events that only one of the two places holds to the other, by id.
    // shortcut: reads the whole journal and every event id at each start, a few
    // megabytes per year of events. Keep a checkpoint (journal offset and seq)
    // if start-up ever gets slow.
    fn reconcile(&mut self, journaled: Vec<Envelope>) -> Result<()> {
        let mut in_database: HashSet<String> = HashSet::new();
        {
            let mut statement = self.conn.prepare("SELECT id FROM event_log")?;
            for id in statement.query_map([], |row| row.get(0))? {
                in_database.insert(id?);
            }
        }
        let in_journal: HashSet<String> = journaled.iter().map(|event| event.id.clone()).collect();

        // The database is behind: the disk lost commits it had confirmed, or the
        // database is new after a quarantine. The events get the next free seqs,
        // in journal order; in the first case those are the seqs they had.
        let lost: Vec<_> = journaled
            .into_iter()
            .filter(|event| in_database.insert(event.id.clone()))
            .map(|event| (event.id, event.at_ms, event.event))
            .collect();
        if !lost.is_empty() {
            log::warn!("restoring {} events from the journal", lost.len());
            self.record(lost)?;
        }

        // The journal is behind: an append to it failed after the commit.
        let mut missing = Vec::new();
        {
            let mut statement = self.conn.prepare("SELECT id, json FROM event_log ORDER BY seq")?;
            for line in statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))? {
                let (id, json) = line?;
                if !in_journal.contains(&id) {
                    missing.push(json);
                }
            }
        }
        if !missing.is_empty() {
            log::warn!("writing {} events the journal lacks", missing.len());
            self.journal.append(&missing)?;
        }
        Ok(())
    }

    /// Appends events (id, time, event) to the log and applies them to the
    /// tables, in one transaction. Returns their journal lines and the changes.
    fn record(&mut self, events: Vec<(String, i64, LocalEvent)>) -> Result<(Vec<String>, Vec<Change>)> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Highest + 1, inside the transaction: no gaps, never reused.
        let mut seq: u64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) FROM event_log", [], |row| row.get(0))?;
        let mut lines = Vec::new();
        let mut changes = Vec::new();
        for (id, at_ms, event) in events {
            seq += 1;
            let envelope = Envelope { id, seq, at_ms, event };
            let line = serde_json::to_string(&envelope)?;
            tx.execute("INSERT INTO event_log (seq, id, json) VALUES (?1, ?2, ?3)", (seq as i64, &envelope.id, &line))?;
            let stamp = Stamp { seq, generation: self.generation, guard: None };
            for change in project(&envelope.event, seq, at_ms) {
                rows::write(&tx, &change, &stamp)?;
                changes.push(change);
            }
            lines.push(line);
        }
        tx.commit()?;
        self.head = seq;
        Ok((lines, changes))
    }

    /// A save. `Err`: nothing was saved. Otherwise the events are committed in
    /// the database, and the inner result says whether they also reached the
    /// journal, the second copy.
    pub(crate) fn append(&mut self, at_ms: i64, events: Vec<LocalEvent>) -> Result<(Vec<Change>, io::Result<()>)> {
        let events = events.into_iter().map(|event| (schema::new_id(), at_ms, event)).collect();
        let (lines, changes) = self.record(events)?;
        // What the journal refused before goes first, so it stays in seq order.
        self.unjournaled.extend(lines);
        let journaled = self.journal.append(&self.unjournaled);
        if journaled.is_ok() {
            self.unjournaled.clear();
        }
        Ok((changes, journaled))
    }

    #[cfg(test)]
    pub(crate) fn journal_file(&mut self) -> &mut fs::File {
        self.journal.file_mut()
    }

    pub(crate) fn epoch_is(&self, epoch: &str) -> bool {
        self.epoch.as_deref() == Some(epoch)
    }

    /// Writes part of a downloaded page in one transaction. `finish` comes with
    /// the last part: the lane's new cursor, and whether the lane is now
    /// complete. Returns the changes that applied.
    ///
    /// Echo guard: a row a local event wrote is replaced only once that event is
    /// acknowledged. Until then the portal's row is older than ours.
    pub(crate) fn apply_chunk(&mut self, lane: Lane, changes: Vec<Change>, finish: Option<(u64, bool)>) -> Result<Vec<Change>> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let stamp = Stamp { seq: 0, generation: self.generation, guard: Some(self.acked) };
        let mut applied = Vec::with_capacity(changes.len());
        for mut change in changes {
            // A downloaded row was not written by a local event, whatever the sender left there.
            if let Change::Put(Row::Registration(registration)) = &mut change {
                registration.seq = 0;
            }
            if rows::write(&tx, &change, &stamp)? {
                applied.push(change);
            }
        }
        if let Some((cursor, lane_done)) = finish {
            tx.execute("UPDATE lane SET cursor = ?2 WHERE name = ?1", (lane.as_str(), cursor as i64))?;
            let swept: i64 =
                tx.query_row("SELECT swept_generation FROM lane WHERE name = ?1", [lane.as_str()], |row| row.get(0))?;
            if lane_done && swept < self.generation {
                applied.extend(rows::sweep(&tx, lane, self.generation, self.acked)?);
                tx.execute("UPDATE lane SET swept_generation = ?2 WHERE name = ?1", (lane.as_str(), self.generation))?;
            }
        }
        tx.commit()?;
        Ok(applied)
    }

    /// The portal's position, as it reported it. It may be lower than before
    /// (the portal was restored from a backup); never above what we have.
    pub(crate) fn set_acked(&mut self, seq: u64) -> Result<()> {
        let acked = seq.min(self.head);
        self.conn.execute("UPDATE sync_state SET acked_seq = ?1", [acked as i64])?;
        self.acked = acked;
        Ok(())
    }

    /// After `stream_forked`: the whole log is uploaded again under a new name.
    pub(crate) fn new_stream(&mut self) -> Result<()> {
        self.conn.execute("UPDATE sync_state SET stream_id = ?1, acked_seq = 0", [schema::new_id()])?;
        self.acked = 0;
        Ok(())
    }

    /// The portal's data was reset (new epoch), or staff asked for a full
    /// refresh: download every lane again from 0. Existing rows stay usable;
    /// the new generation marks what comes back, and when a lane completes the
    /// rest of it is swept (`apply_chunk`).
    pub(crate) fn reset_feeds(&mut self, epoch: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE sync_state SET epoch = ?1, generation = generation + 1", [epoch])?;
        tx.execute("UPDATE lane SET cursor = 0", [])?;
        tx.commit()?;
        self.generation += 1;
        self.epoch = Some(epoch.to_owned());
        Ok(())
    }

    pub(crate) fn set_setting(&mut self, setting: Setting) -> Result<Settings> {
        match setting.pair() {
            (key, Some(value)) => self.conn.execute(
                "INSERT INTO setting (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                (key, value),
            )?,
            (key, None) => self.conn.execute("DELETE FROM setting WHERE key = ?1", [key])?,
        };
        self.settings()
    }

    pub(crate) fn settings(&self) -> Result<Settings> {
        let mut values: HashMap<String, String> = HashMap::new();
        let mut statement = self.conn.prepare("SELECT key, value FROM setting")?;
        for pair in statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
            let (key, value) = pair?;
            values.insert(key, value);
        }
        let mut take = |key: &str| values.remove(key);
        Ok(Settings {
            portal_url: take("portal_url").unwrap_or_default(),
            device_token: take("device_token").unwrap_or_default(),
            device_name: take("device_name").unwrap_or_default(),
            text_scale_percent: take("text_scale_percent").and_then(|percent| percent.parse().ok()).unwrap_or(100),
            selected_event_id: take("selected_event_id"),
            keyboard: if take("keyboard").as_deref() == Some("system") { KeyboardMode::System } else { KeyboardMode::App },
        })
    }

    /// Builds the model from the tables. The one load path.
    pub(crate) fn load(&self) -> Result<(Model, Settings)> {
        let settings = self.settings()?;
        let mut model = Model::default();
        model.select_event(settings.selected_event_id.clone());
        model.apply(rows::load(&self.conn)?);
        Ok((model, settings))
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
