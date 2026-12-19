# 05 — Failure modes and data safety

Nothing here was run. Findings about the current code come from reading it. Platform facts are cited in section 7.

## 0. What the current code gets wrong (do not repeat)

1. **No network timeout.** `apps/desktop/src-tauri/src/sync.rs:387` uses `reqwest::Client::new()`, which has no default timeout, and holds `sync_lock` across the request. A stalled connection stops all sync.
2. **Sequence numbers are reused.** `database.rs:1286-1312` deletes the pending outbox row on edit, then takes `MAX(local_seq)+1`. The server (`apps/portal/lib/sync.ts:43`) dedups on `(deviceId, localSeq)` with `DO NOTHING` and still acknowledges. After a lost acknowledgement plus an edit, or a reinstall with the same key, a new registration is silently dropped and marked synced.
3. **A sync response can delete desk data.** `sync.rs:220-333` runs `DELETE FROM registrations WHERE event_id NOT IN (SELECT event_id FROM events)`. An event missing from one response wipes its registrations on the tablet.
4. **One bad item blocks everything.** `device-cycle/route.ts` validates the whole request as one object, and upload shares a transaction with building the download.
5. **Money is recomputed.** `database.rs:1236` recomputes the price at save instead of using what the dialog showed. `sync.ts:37` passes money through floating-point euros.
6. No single-instance guard, and cancellations are hard deletes.

## 1. Ten invariants

1. **Durable before confirmed.** "Saved" appears only after the event is committed in SQLite (WAL, `synchronous=FULL`) and flushed to the journal file.
2. **Append-only.** No code path updates or deletes an `event_log` row or journal line. A sequence number is never reused.
3. **Only the log is precious.** Every other local table can be dropped and rebuilt. Projections equal a replay of the log.
4. **The server cannot remove local facts.** Downloads touch reference tables only. An acknowledgement only moves a cursor.
5. **Exactly-once effect.** Delivering any batches any number of times in any order equals one in-order delivery.
6. **An acknowledgement is the server's durable state.** The tablet takes it only from a validated response and re-reads it at every handshake. It may go backwards.
7. **No event blocks another.** The server stores the raw event before interpreting it. Upload never depends on download.
8. **The UI thread does no I/O.** No lock is held across a network call. Every network phase has a finite timeout.
9. **Complete offline.** Every desk operation finishes with zero network calls. One process per data folder.
10. **Money is integer cents, recorded as shown** when Save was tapped. Nothing recomputes it later.

## 2. Failure modes

Test tools named below:

- **Crash harness**: a child process saves in a loop and prints each confirmed `event_id`. The parent kills it at random and checks the files.
- **Failpoint**: a test-only hook that aborts the process between two named steps.
- **Fault server**: a `TcpListener` in the test that can stall, trickle, or return HTML.
- **Model test**: random sequences of deliver, duplicate, reorder, drop response and restore snapshot, checked against "server state equals a replay of all tablet logs".
- **Fake clock**: time is injected, never read directly.

### 2.1 Local durability

| # | Scenario | If unhandled | Countermeasure | Automated test | Pri |
|---|---|---|---|---|---|
| 1.1 | Power lost right after Save | Money taken, registration gone | WAL with `synchronous=FULL` (ACID; NORMAL "might roll back following a power loss"). Confirm after commit and journal flush | Crash harness, 500 kills: every confirmed id in DB and journal, `quick_check` ok, projection equals replay. Manual: 20 battery pulls on the tablet | MUST |
| 1.2 | Flash ignores flush | Last commits vanish, or DB corrupt, despite FULL | JSONL journal flushed per event. Start-up copies events missing on either side, by `event_id`. Upload at once when online | Drop the last N WAL frames or journal lines before restart: all confirmed events present | MUST |
| 1.3 | DB corrupt at start | App will not start; volunteer reinstalls | `quick_check` on a worker. On failure move the DB files to `quarantine\`, restore the newest good backup or start empty, import the journal | Flip random pages in a fixture DB: app starts with all journal events | MUST |
| 1.4 | Torn last journal line | Next append glued to garbage; two events unreadable | Line is `crc32 TAB json LF`. On open, truncate to the last LF. Skip bad-CRC lines | Cut the file at every byte of the last line, append, read back | MUST |
| 1.5 | Antivirus or indexer locks the file | Save fails after SQLite's own retries (about 1.4 s) | Writer retries 3 times, 200 ms apart. Data folder outside Documents and OneDrive. Defender exclusion | Helper holds the file for 0.5 s (save succeeds) and 10 s (explicit failure, no partial event) | SHOULD |
| 1.6 | Disk full | `SQLITE_FULL`, possibly swallowed | Full-screen "NOT SAVED, write it on paper". Free-space banner under 500 MB. Logs capped at 10 MB, no request bodies | Low `max_page_count`: save errors cleanly; raising it lets a retry succeed | MUST |
| 1.7 | Tablet dies or never gets online again | Unsynced events gone | "Export" writes CSV and the journal to a chosen folder. The event's CSV is also rewritten after each save. Portal accepts an uploaded journal through the same ingest | Export then import equals a normal sync; importing twice changes nothing | MUST export, SHOULD import |
| 1.8 | Hand-copied `data.sqlite` without `-wal`; uninstaller deletes app data | Backup misses commits; reinstall wipes data (Tauri's uninstaller offers this) | Backups only by `VACUUM INTO` temp name, then rename: daily, keep 5. Installer never touches the data folder | Backup during a write loop passes `integrity_check`. Install, write, uninstall, install: events present | MUST |

### 2.2 App lifecycle

| # | Scenario | If unhandled | Countermeasure | Automated test | Pri |
|---|---|---|---|---|---|
| 2.1 | Kill during save | Event without projection | Event row and projection in one `BEGIN IMMEDIATE` transaction; journal append after commit | Crash harness with a failpoint between every step | MUST |
| 2.2 | Kill while applying a sync page | Cursor ahead of data: competitors missing forever | Page rows and cursor in one transaction | Failpoint after N rows, restart: equals an uninterrupted run | MUST |
| 2.3 | Two instances (double tap on icon) | Two sync workers, diverging state | Exclusive lock on `app.lock`. Second instance focuses the first and exits. Seq assigned by SQLite | Start two processes: one survives | MUST |
| 2.4 | Windows Update reboot; critical-battery hibernate | Open dialog lost | No in-memory-only state except the open dialog. Provisioning: active hours, updates paused on event days | Covered by 1.1 | SHOULD |
| 2.5 | Migration fails halfway | App unusable with data inside | `event_log` layout frozen. Migrations only rebuild disposable tables, in one transaction, after a backup. Version in `user_version` | Fixture DB from every release: migrate, replay, compare | MUST |
| 2.6 | Older exe on newer data | Old code damages data | `user_version` too new: open read-only, show the version needed and Export. Reducers keep unknown event types | Bump `user_version`: files byte-identical afterwards | MUST |

### 2.3 Network

| # | Scenario | If unhandled | Countermeasure | Automated test | Pri |
|---|---|---|---|---|---|
| 3.1 | DNS blocks (Windows gives up after about 10 s) | Frozen UI if on the UI thread or under a shared lock; exit hangs | All network on one sync thread. `timeout_resolve` 5 s. Exit never joins that thread | Resolver sleeps 60 s: UI heartbeat gap under 100 ms, saves work, exit under 1 s | MUST |
| 3.2 | Captive portal or proxy answers 200 with HTML | Garbage read as "nothing pending" | `https_only`, no redirects. Accept only JSON with matching `proto` and the request's nonce; otherwise "offline", no state change | Fault server returns 200 HTML, 200 `{}`, 302: state unchanged | MUST |
| 3.3 | Half-open TCP; server never answers | Sync stuck forever (today) | Explicit timeout on every phase; ureq defaults to none | Fault server never answers, stalls after headers, sends 1 byte/s: each attempt ends in time | MUST |
| 3.4 | Slow link; large response never completes | Same page retried forever; uploads starve | Upload is its own small request and goes first. Downloads paged, cursor committed per page. Page size: start 1,000 rows, halve on timeout to 100, double when under 5 s to 5,000 | Fault server at 2 kB/s: a registration is acknowledged within 20 s during a directory download | MUST |
| 3.5 | Tablet clock wrong, TLS fails | Looks "offline" for weeks | Map rustls `NotValidYet`/`Expired` to "check the tablet's date and time" | Fault server with an expired certificate | SHOULD |
| 3.6 | Portal down, 5xx | Tight retry loop, battery drain | Back-off 5, 10, 20, 40, then 60 s. A save triggers one immediate attempt if the last failure is over 5 s old | Fake clock: assert the schedule | MUST |
| 3.7 | 401: key revoked | App blocks or wipes | Never touch local data. "Key rejected, N registrations safe on this tablet". Retry every 5 min | Fault server returns 401: log intact, saves work | MUST |

### 2.4 Protocol

| # | Scenario | If unhandled | Countermeasure | Automated test | Pri |
|---|---|---|---|---|---|
| 4.1 | Duplicate delivery, lost acknowledgement | Double registration, double money | `event_id` (UUID) is the server primary key, `ON CONFLICT DO NOTHING`. Response carries `ackedSeq`, the highest contiguously stored | Model test | MUST |
| 4.2 | Overlapping requests (timed-out request still running, retry arrives) | Gaps; later event applied first | One upload in flight. Server locks per stream and accepts an event only if its `prevSeq` equals `ackedSeq` | Concurrent overlapping POSTs | MUST |
| 4.3 | Server restored from old backup | Server lacks "synced" events; reference cursors past the server's head | Tablet never prunes events. Each round starts from the server's `ackedSeq`. Server `epoch` id rotated on restore; a new epoch or a cursor above head resets reference cursors | Snapshot Postgres, sync 20, restore, sync: 20 back | MUST |
| 4.4 | Tablet restored from old image, or reinstalled with old key | Seq reused; new events dropped as duplicates (today) | Handshake returns `ackedSeq` and the `event_id` stored there. If the tablet lacks it or the id differs, it starts a new stream (`streams(stream_id, first_seq)`) for everything unacknowledged | Copy the data folder, add events on both, sync in both orders: server holds the union | MUST |
| 4.5 | Poison event | Queue blocked forever (today) | Server checks only the envelope, stores raw JSON, acknowledges. Projection per event in a savepoint; failure sets `needs_attention` in the portal | Batch good, garbage, good: three acknowledged, one flagged | MUST |
| 4.6 | Version mismatch | Old tablet's data stranded | Upload envelope never breaks; unknown types stored raw. Download may answer 426; tablet shows "update the app" and keeps uploading | Recorded requests of every release replayed in CI | MUST |
| 4.7 | Server data deletes local facts (today) | A sync wipes desk data | `BEFORE UPDATE`/`DELETE` triggers on `event_log` raise. Registrations of an unknown event stay listed | Response with no events: log unchanged | MUST |
| 4.8 | Today's event never reached the tablet | Cannot register at all | Offline placeholder event "Unplanned, <date>"; portal parks its registrations for an admin to attach | Scenario with empty reference data | SHOULD (owner to confirm) |

### 2.5 Clocks and dates

| # | Scenario | If unhandled | Countermeasure | Automated test | Pri |
|---|---|---|---|---|---|
| 5.1 | Wrong clock | Wrong times and order | Order by seq only. Event stores `atUtc` and offset; server stores `receivedAt` and skew. Banner when skew exceeds 2 min or the clock is before the last event | Fake clock | SHOULD |
| 5.2 | Wrong Windows time zone; daylight saving | False "wrong date" prompts that people stop reading | "Today" computed in Europe/Tallinn from UTC with an embedded tz database. Timers use `Instant` | 23:59 and 00:01, 28 Mar and 31 Oct 2027, process TZ at UTC−8 | SHOULD |
| 5.3 | Midnight passes; app runs for days | Registrations land on yesterday's event | Recompute "today" each minute; on change show the event picker. Dialog captures `event_id` when opened. Keep the "not today" confirmation | Fake clock crossing midnight | MUST |

### 2.6 UI responsiveness

| # | Scenario | If unhandled | Countermeasure | Automated test | Pri |
|---|---|---|---|---|---|
| 6.1 | Save waits on a slow flush | Frozen screen, repeated taps | One writer thread owns the only write connection. UI shows "Saving…", Save disabled, and always shows the definite result. Target p99 150 ms | Writer delayed 5 s: frames keep rendering | MUST |
| 6.2 | Applying 50,000 rows occupies the writer | A save queues for minutes | Transactions of at most 500 rows; user commands first between chunks | Save during a 50,000-row apply completes under 300 ms | MUST |
| 6.3 | Index rebuild or list query on the UI thread | Stutter (today's worst complaint) | UI reads immutable in-memory snapshots that workers swap. First download shows "Directory 12,000 / 50,000"; search covers what has arrived; registering by EOL code works throughout | Frame-gap assertion during first download | MUST |

### 2.7 Human factors

| # | Scenario | If unhandled | Countermeasure | Automated test | Pri |
|---|---|---|---|---|---|
| 7.1 | Wrong event selected | A day's registrations misfiled | Auto-select the single event dated today. Coloured header. Portal action "move registrations to another event" | Move emits events, keeps history | SHOULD |
| 7.2 | Accidental cancellation | Gone without trace (today) | Cancel is an event with `refundCents`. Row stays in the recent list, struck through, with "Restore" | Cancel then restore: one active registration | MUST |
| 7.3 | Double tap on Save | Two registrations | `event_id` minted when the dialog opens; writer checks it before insert. One active registration per event and competitor | Same command twice: one event | MUST |
| 7.4 | Wrong person edited | Silent corruption | Name, birth year, EOL large in the header. After save, a 5 s bar "Mari Maasikas, course 2, 5,00 €" with Undo | Undo emits a compensating event | SHOULD |
| 7.5 | Unclear sync state; someone reinstalls | Unsynced events abandoned | Status in words: "Saved on tablet: 143. Not yet uploaded: 12 (since 14:02)". Reminder on exit. No "reset" control. Portal shows last upload time | Change the key with a backlog: events still upload | MUST |
| 7.6 | Live count trusted while the tablet is behind | Officials think everyone is out of the forest | `/live` shows "last upload HH:MM", amber after 5 min | Portal unit test | SHOULD |

### 2.8 Money

| # | Scenario | If unhandled | Countermeasure | Automated test | Pri |
|---|---|---|---|---|---|
| 8.1 | Floats, mixed units | Cent errors | `i64` cents, JSON integers, Postgres `integer`. Typed amounts ("5,5") parsed from text without floats | Round trip for 0 to 1,000,000; parser table | MUST |
| 8.2 | Sync changes prices while a dialog is open | Recorded amount differs from cash collected | Dialog holds an immutable pricing snapshot. Event records list price, due, paid, method, `payingGroupId` as shown. Server never recomputes, only reports differences | Change a price between open and save: event has the shown values | MUST |
| 8.3 | Compensation limit changes; editing today's registration | Group price vanishes on edit | "Used" count excludes the event being edited. Server never rejects; portal lists over-limit cases | Limit 1: register, reopen, group price still offered | MUST |
| 8.4 | Family totals include cancelled or replaced entries | Wrong sum asked | Totals over active registrations only. End-of-day totals by payment method, to check the cash box | Edit and cancel within the last four | MUST |

## 3. Recommended settings and patterns

### SQLite (rusqlite, bundled)

```sql
PRAGMA journal_mode = WAL;            -- persistent
PRAGMA synchronous = FULL;            -- per connection: set on every open, assert in a test
PRAGMA busy_timeout = 5000;
PRAGMA foreign_keys = ON;
PRAGMA journal_size_limit = 67108864;
PRAGMA quick_check;                   -- at start, on a worker

CREATE TABLE event_log(
  seq      INTEGER PRIMARY KEY AUTOINCREMENT,  -- never reused
  prev_seq INTEGER NOT NULL,                   -- chain link; AUTOINCREMENT may leave gaps
  event_id TEXT NOT NULL UNIQUE,               -- UUID, the idempotency key
  type TEXT NOT NULL, at_utc TEXT NOT NULL, utc_offset_min INTEGER NOT NULL,
  payload  TEXT NOT NULL                       -- JSON
) STRICT;
CREATE TRIGGER event_log_no_update BEFORE UPDATE ON event_log
  BEGIN SELECT RAISE(ABORT, 'append-only'); END;
CREATE TRIGGER event_log_no_delete BEFORE DELETE ON event_log
  BEGIN SELECT RAISE(ABORT, 'append-only'); END;
```

One writer thread with one write connection, one read-only connection for workers, none on the UI thread.

### Save sequence

1. Begin, insert event, update projection, commit.
2. Append the journal line and call `sync_data()`.
3. Reply "saved" to the UI, then wake the sync thread.

### Files

```
%LOCALAPPDATA%\ORStartList\
  app.lock
  data.sqlite (+ -wal, -shm)
  journal\events-<year>.jsonl
  backups\data-<yyyymmdd>.sqlite
  quarantine\<timestamp>\
  logs\app.log                          5 x 2 MB
%USERPROFILE%\Documents\ORStartList\<date> <event>.csv
```

`%LOCALAPPDATA%` is per Windows user, so the tablet needs one account.

### Single instance

Open `app.lock` for read and write and call `File::try_lock()` (Rust 1.89+, `LockFileEx`). On `WouldBlock`, focus the existing window and exit. Microsoft's `CreateMutex` page recommends a locked file for one instance per user.

### HTTP (ureq 3.x)

| Setting | Value |
|---|---|
| `https_only` / `max_redirects` | true / 0 |
| `timeout_resolve` | 5 s |
| `timeout_connect` (includes TLS) | 10 s |
| `timeout_send_body` | 10 s |
| `timeout_recv_response` | 20 s |
| `timeout_recv_body` | 30 s |
| `timeout_global` | 60 s |
| Body | `with_config().limit(8 MiB).read_json()` |

With `reqwest::blocking` instead: `timeout(60 s)` and `connect_timeout(10 s)`.

### Sync loop

- Upload first (at most 100 events per request), then one download page, repeat while there is work.
- Triggers: a local save, a 60 s idle poll, "Sync now".
- Failure delays 5, 10, 20, 40, then 60 s. After 401 or 426: 300 s.

### Server

`device_events(event_id uuid PRIMARY KEY, stream_id, seq, prev_seq, type, payload jsonb, received_at, projection_status, UNIQUE(stream_id, seq))`. Ingest under `pg_advisory_xact_lock(hashtext(stream_id))`, one savepoint per event.

## 4. The five risks most likely to bite in the field

1. **The tablet arrives unprepared**: no event for today, stale prices, or no directory, over a weak hotspot (4.8, 3.4, 6.3, 8.2). Add a "ready for the event" screen showing event, directory count and last sync.
2. **A backlog goes unnoticed, then someone "fixes" the tablet.** A wrong key, expired certificate or wrong clock all look like "offline"; later the tablet is reinstalled (7.5, 1.7, 1.8, 3.5). The stale live count (7.6) is the safety side of this.
3. **Windows interferes**: antivirus locks, a OneDrive-synced folder, an update reboot, a double launch (1.5, 2.3, 2.4). Cheap to prevent at provisioning, confusing in a field.
4. **Sudden power loss on consumer flash.** A cold battery cuts out with no hibernate. `synchronous=FULL` is necessary, but the drive may lie, so the journal and prompt upload carry the guarantee (1.1 to 1.4).
5. **Human error with money**: wrong event, wrong person, accidental cancel. What matters is history, one-tap Undo, and portal corrections (7.1 to 7.4, 8.4).

## 5. Needs an owner decision

- **Placeholder event (4.8).** Without it, a tablet that never received today's event cannot register anyone, which contradicts "works completely autonomously".
- **Automatic CSV in Documents (1.7).** It holds names and birth years, and Documents may sync to OneDrive. The alternative is to write it only on explicit export.

## 6. Not checked

- The sequence-reuse path in the current code was derived by reading, not reproduced.
- The tablet's storage type and whether it honours flush are unknown. Time 1,000 FULL commits on the device and do the battery-pull session.
- ureq's behaviour for `max_redirects(0)` and its default root-certificate source were not confirmed.

## 7. Sources

- SQLite pragmas (synchronous, quick_check): https://www.sqlite.org/pragma.html
- SQLite WAL: https://www.sqlite.org/wal.html
- SQLite, How To Corrupt (1.2, 1.4, 3.1): https://www.sqlite.org/howtocorrupt.html
- SQLite AUTOINCREMENT: https://www.sqlite.org/autoinc.html
- SQLite VACUUM INTO: https://www.sqlite.org/lang_vacuum.html
- SQLite Windows VFS (antivirus retries, `FlushFileBuffers`): https://raw.githubusercontent.com/sqlite/sqlite/master/src/os_win.c
- Zheng et al., FAST '13, SSDs under power fault (13 of 15 misbehaved): https://www.usenix.org/conference/fast13/understanding-robustness-ssds-under-power-fault
- ureq 3.6.0 timeouts (all default to none): https://docs.rs/ureq/latest/ureq/config/struct.ConfigBuilder.html
- ureq resolver (detached thread around `to_socket_addrs`): https://raw.githubusercontent.com/algesten/ureq/main/src/unversioned/resolver.rs
- ureq body limit: https://docs.rs/ureq/latest/ureq/struct.BodyWithConfig.html
- reqwest async ("Default is no timeout"): https://docs.rs/reqwest/latest/reqwest/struct.ClientBuilder.html
- reqwest blocking (30 s total, no connect timeout): https://docs.rs/reqwest/latest/reqwest/blocking/struct.ClientBuilder.html
- Windows DNS client timeouts: https://learn.microsoft.com/en-us/troubleshoot/windows-server/networking/dns-client-resolution-timeouts
- `CreateMutexW`: https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-createmutexw
- Rust `File` locking: https://doc.rust-lang.org/stable/std/fs/struct.File.html
- rustls `CertificateError`: https://docs.rs/rustls/latest/rustls/enum.CertificateError.html
- Tauri NSIS "Delete application data": https://v2.tauri.app/release/tauri-bundler/v2.2.3/
