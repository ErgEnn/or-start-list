//! Opening the database: health check, quarantine, pragmas, migrations.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, ErrorCode, OpenFlags};

use crate::{DB_FILE, Error, Result};

/// One step per schema version; `PRAGMA user_version` counts the steps applied.
///
/// Only `setting`, `sync_state`, `lane` and `event_log` hold anything that
/// cannot be downloaded again. A later step may drop and recreate a mirrored
/// table if it also sets the lane cursors back to 0.
pub(crate) const MIGRATIONS: &[&str] = &[V1, V2];

/// Course points were never used.
const V2: &str = "ALTER TABLE course DROP COLUMN points;";

// Every mirrored table ends with:
//   seq         the local event that last wrote the row, 0 if it was downloaded
//   generation  the download generation that last wrote it (see `Store::reset_feeds`)
const V1: &str = "
CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;

CREATE TABLE sync_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  stream_id TEXT NOT NULL,
  acked_seq INTEGER NOT NULL DEFAULT 0,
  epoch TEXT,
  generation INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE lane (
  name TEXT PRIMARY KEY,
  cursor INTEGER NOT NULL DEFAULT 0,
  swept_generation INTEGER NOT NULL DEFAULT 0
) STRICT, WITHOUT ROWID;
INSERT INTO lane (name) VALUES ('core'), ('registrations'), ('directory');

CREATE TABLE event_log (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  json TEXT NOT NULL
) STRICT;
CREATE TRIGGER event_log_no_update BEFORE UPDATE ON event_log
  BEGIN SELECT RAISE(ABORT, 'event_log is append-only'); END;
CREATE TRIGGER event_log_no_delete BEFORE DELETE ON event_log
  BEGIN SELECT RAISE(ABORT, 'event_log is append-only'); END;

CREATE TABLE event (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, date TEXT NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE course (
  id TEXT PRIMARY KEY, event_id TEXT NOT NULL, name TEXT NOT NULL, length_m INTEGER, points INTEGER,
  sort_order INTEGER NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE competition_group (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, gender TEXT, min_birth_year INTEGER, max_birth_year INTEGER,
  price_cents INTEGER NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE payment_group (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, color TEXT, price_override_cents INTEGER, sort_order INTEGER NOT NULL,
  auto_from_registrations INTEGER NOT NULL, uses_vouchers INTEGER NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE payment_group_member (
  payment_group_id TEXT NOT NULL, competitor_id TEXT NOT NULL, price_override_cents INTEGER,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL,
  PRIMARY KEY (payment_group_id, competitor_id)
) STRICT, WITHOUT ROWID;
CREATE TABLE voucher (
  id TEXT PRIMARY KEY, payment_group_id TEXT NOT NULL, competitor_id TEXT NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE map_preference (
  competitor_id TEXT PRIMARY KEY, course_name TEXT NOT NULL, waterproof_map INTEGER NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE reserved_code (
  code TEXT PRIMARY KEY, claimed INTEGER NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE info_page (
  id TEXT PRIMARY KEY, title TEXT NOT NULL, sort_order INTEGER NOT NULL, doc TEXT NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TABLE correction (
  competitor_id TEXT NOT NULL, field TEXT NOT NULL, value TEXT NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL,
  PRIMARY KEY (competitor_id, field)
) STRICT, WITHOUT ROWID;
CREATE TABLE registration (
  event_id TEXT NOT NULL, competitor_id TEXT NOT NULL, course_id TEXT, competition_group_id TEXT NOT NULL,
  price_cents INTEGER NOT NULL, paid_cents INTEGER NOT NULL, payment_method TEXT NOT NULL,
  paying_group_id TEXT, voucher_id TEXT, cancelled INTEGER NOT NULL, changed_at_ms INTEGER NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL,
  PRIMARY KEY (event_id, competitor_id)
) STRICT, WITHOUT ROWID;
CREATE TABLE competitor (
  id TEXT PRIMARY KEY, first_name TEXT NOT NULL, last_name TEXT NOT NULL, gender TEXT, birth TEXT,
  club TEXT NOT NULL, si_cards TEXT NOT NULL, provisional INTEGER NOT NULL,
  seq INTEGER NOT NULL, generation INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
";

pub(crate) fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// Opens the database of a data directory, creating or upgrading it.
///
/// A damaged file is moved to `quarantine/<timestamp>/` and a fresh database
/// (with a new stream id) takes its place; the caller refills it from the
/// journal. A file from a newer app is refused before anything can write to it.
pub(crate) fn open(dir: &Path) -> Result<Connection> {
    let path = dir.join(DB_FILE);
    if path.exists() && !healthy(&path)? {
        quarantine(dir)?;
    }
    let mut conn = Connection::open(&path)?;
    configure(&conn)?;
    migrate(&mut conn, dir, MIGRATIONS)?;
    // The stream names one lifetime of this database: minted once, when the row is missing.
    conn.execute("INSERT OR IGNORE INTO sync_state (id, stream_id) VALUES (1, ?1)", [new_id()])?;
    Ok(conn)
}

/// The pragmas of every read-write connection. `synchronous` is per connection.
pub(crate) fn configure(conn: &Connection) -> rusqlite::Result<()> {
    conn.busy_timeout(Duration::from_secs(5))?;
    // FULL: a committed registration survives a power cut.
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = FULL;
         PRAGMA foreign_keys = ON;
         PRAGMA journal_size_limit = 16777216;",
    )
}

fn user_version(conn: &Connection) -> rusqlite::Result<u32> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
}

/// `Ok(false)`: the file is damaged. Read-only, so a file this app must not
/// touch (newer schema) is left byte for byte as it was.
fn healthy(path: &Path) -> Result<bool> {
    let supported = MIGRATIONS.len() as u32;
    let probe = || -> rusqlite::Result<(u32, bool)> {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let version = user_version(&conn)?;
        if version > supported {
            return Ok((version, true));
        }
        let verdict: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
        Ok((version, verdict == "ok"))
    };
    match probe() {
        Ok((found, _)) if found > supported => Err(Error::TooNew { found, supported }),
        Ok((_, sound)) => Ok(sound),
        Err(error) if matches!(error.sqlite_error_code(), Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)) => {
            Ok(false)
        }
        Err(error) => Err(error.into()),
    }
}

fn quarantine(dir: &Path) -> io::Result<()> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis());
    let target = dir.join("quarantine").join(stamp.to_string());
    log::error!("the database is damaged; moving it to {} and rebuilding from the journal", target.display());
    fs::create_dir_all(&target)?;
    for suffix in ["", "-wal", "-shm"] {
        let name = format!("{DB_FILE}{suffix}");
        match fs::rename(dir.join(&name), target.join(&name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Applies the steps the database has not seen. Each step runs in its own
/// transaction, after a copy of the data as it was has been put in `backup/`.
pub(crate) fn migrate(conn: &mut Connection, dir: &Path, steps: &[&str]) -> Result<()> {
    let mut version = user_version(conn)? as usize;
    if version > steps.len() {
        return Err(Error::TooNew { found: version as u32, supported: steps.len() as u32 });
    }
    while version < steps.len() {
        // A new database has nothing to back up.
        if version > 0 {
            let backup = dir.join("backup");
            fs::create_dir_all(&backup)?;
            let target = backup.join(format!("tablet.v{version}.sqlite"));
            // VACUUM INTO refuses to overwrite; a copy left by a failed attempt is stale anyway.
            let _ = fs::remove_file(&target);
            conn.execute("VACUUM INTO ?1", [target.to_string_lossy()])?;
        }
        let tx = conn.transaction()?;
        tx.execute_batch(steps[version])?;
        version += 1;
        tx.pragma_update(None, "user_version", version as u32)?;
        tx.commit()?;
    }
    Ok(())
}
