use std::path::{Path, PathBuf};

use or_core::*;
use proptest::prelude::*;
use tempfile::TempDir;

use super::*;
use crate::{DB_FILE, Error, SyncReader};

// ---- fixtures ----

const EVENT: &str = "e1";

fn saved(competitor: &str, paid: i64) -> LocalEvent {
    LocalEvent::RegistrationSaved {
        event_id: EVENT.into(),
        competitor_id: competitor.into(),
        course_id: None,
        competition_group_id: "k1".into(),
        price_cents: 1200,
        paid_cents: paid,
        payment_method: PaymentMethod::Cash,
        paying_group_id: None,
        voucher_id: None,
    }
}

fn cancelled(competitor: &str) -> LocalEvent {
    LocalEvent::RegistrationCancelled { event_id: EVENT.into(), competitor_id: competitor.into() }
}

fn added(competitor: &str) -> LocalEvent {
    LocalEvent::CompetitorAdded { competitor_id: competitor.into(), birth_year: Some(2012), gender: Some(Gender::Female), reserved: true }
}

/// A registration as the portal sends it.
fn downloaded(event: &str, competitor: &str, paid: i64, cancelled: bool) -> Change {
    Change::Put(Row::Registration(Registration {
        event_id: event.into(),
        competitor_id: competitor.into(),
        course_id: Some("c1".into()),
        competition_group_id: "k1".into(),
        price_cents: 1200,
        paid_cents: paid,
        payment_method: PaymentMethod::Other,
        paying_group_id: Some("g1".into()),
        voucher_id: Some("v1".into()),
        cancelled,
        changed_at_ms: 77,
        seq: 0,
    }))
}

fn person(id: &str, last: &str) -> Change {
    Change::Put(Row::Competitor(Competitor {
        last_name: last.into(),
        first_name: "Mari".into(),
        si_cards: vec!["8123456".into()],
        provisional: false,
        ..Competitor::bare(id.into())
    }))
}

fn event(id: &str) -> Change {
    Change::Put(Row::Event(Event { id: id.into(), name: format!("Neljapäevak {id}"), date: "2026-12-19".parse().unwrap() }))
}

/// A store with a model kept in step the way the UI does it: by applying the
/// changes the store hands out.
struct Desk {
    dir: TempDir,
    store: Store,
    model: Model,
}

impl Desk {
    fn new() -> Desk {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let (model, _) = store.load().unwrap();
        Desk { dir, store, model }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn append(&mut self, events: Vec<LocalEvent>) {
        let (changes, journal) = self.store.append(1000, events).unwrap();
        journal.unwrap();
        self.model.apply(changes);
    }

    /// One whole page. Returns what applied.
    fn page(&mut self, lane: Lane, changes: Vec<Change>, cursor: u64, lane_done: bool) -> Vec<Change> {
        let applied = self.store.apply_chunk(lane, changes, Some((cursor, lane_done))).unwrap();
        self.model.apply(applied.clone());
        applied
    }

    /// Closes the store and opens the directory again. The model is kept.
    fn reopen(self) -> Desk {
        let Desk { dir, store, model } = self;
        drop(store);
        let store = Store::open(dir.path()).unwrap();
        Desk { dir, store, model }
    }

    fn loaded(&self) -> Model {
        self.store.load().unwrap().0
    }

    fn log(&self) -> Vec<Envelope> {
        SyncReader::open(self.dir.path()).unwrap().events_after(0, 1_000_000).unwrap()
    }

    fn state(&self) -> crate::SyncState {
        SyncReader::open(self.dir.path()).unwrap().state().unwrap()
    }

    fn registration(&self, competitor: &str) -> Option<Registration> {
        self.loaded().registration(competitor).cloned()
    }
}

/// A desk with EVENT downloaded and selected.
fn desk_at_event() -> Desk {
    let mut desk = Desk::new();
    desk.store.reset_feeds("epoch-1").unwrap();
    desk.page(Lane::Core, vec![event(EVENT)], 1, true);
    desk.store.set_setting(Setting::SelectedEvent(Some(EVENT.into()))).unwrap();
    desk.model.select_event(Some(EVENT.into()));
    desk
}

fn journal_lines(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join(JOURNAL_FILE)).unwrap().lines().map(str::to_owned).collect()
}

fn remove_database(dir: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.join(format!("{DB_FILE}{suffix}")));
    }
}

// ---- durability ----

#[test]
fn every_connection_is_durable() {
    let desk = Desk::new();
    let pragma = |name: &str| desk.store.conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get::<_, String>(0)).unwrap();
    let number = |name: &str| desk.store.conn.query_row(&format!("PRAGMA {name}"), [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(pragma("journal_mode"), "wal");
    assert_eq!(number("synchronous"), 2); // FULL
    assert_eq!(number("foreign_keys"), 1);
    assert_eq!(number("busy_timeout"), 5000);
}

#[test]
fn a_confirmed_save_survives_a_crash() {
    let mut desk = desk_at_event();
    desk.append(vec![added("9001"), saved("9001", 500)]);
    desk.append(vec![saved("9002", 700)]);

    // What a power cut leaves: the files as they are now, no clean close.
    let crashed = tempfile::tempdir().unwrap();
    for name in [DB_FILE.to_owned(), format!("{DB_FILE}-wal"), JOURNAL_FILE.to_owned()] {
        std::fs::copy(desk.path(&name), crashed.path().join(&name)).unwrap();
    }
    let after = Store::open(crashed.path()).unwrap();
    assert_eq!(after.load().unwrap().0, desk.model);
    let log = SyncReader::open(crashed.path()).unwrap().events_after(0, 100).unwrap();
    assert_eq!(log, desk.log());
    assert_eq!(log.iter().map(|event| event.seq).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(journal_lines(crashed.path()).len(), 3);
}

#[test]
fn seq_has_no_gaps_and_ids_are_unique() {
    let mut desk = desk_at_event();
    for n in 0..5 {
        desk.append(vec![saved(&n.to_string(), 100), cancelled(&n.to_string())]);
    }
    desk.append(vec![]);
    let log = desk.log();
    assert_eq!(log.iter().map(|event| event.seq).collect::<Vec<_>>(), (1..=10).collect::<Vec<u64>>());
    let ids: std::collections::HashSet<&str> = log.iter().map(|event| event.id.as_str()).collect();
    assert_eq!(ids.len(), 10);
    // The journal holds the same envelopes, byte for byte what is uploaded.
    let journal: Vec<Envelope> = journal_lines(desk.dir.path()).iter().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(journal, log);
    assert_eq!(desk.state().head_seq, 10);
}

#[test]
fn the_log_is_append_only() {
    let mut desk = desk_at_event();
    desk.append(vec![saved("1", 100)]);
    for sql in ["UPDATE event_log SET json = '{}'", "UPDATE event_log SET seq = 9", "DELETE FROM event_log"] {
        let error = desk.store.conn.execute(sql, []).unwrap_err();
        assert!(error.to_string().contains("append-only"), "{sql}: {error}");
    }
    assert_eq!(desk.log().len(), 1);
}

// ---- journal ----

#[test]
fn the_journal_restores_a_lost_database() {
    let mut desk = desk_at_event();
    desk.append(vec![added("9001"), saved("9001", 500)]);
    desk.append(vec![saved("9002", 700), cancelled("9002")]);
    desk.store.set_acked(4).unwrap();
    let before = (desk.log(), desk.state().stream_id);

    remove_database(desk.dir.path());
    let desk = desk.reopen();
    let log = desk.log();
    assert_eq!(log, before.0, "same ids, same order, same seqs");
    let state = desk.state();
    assert_ne!(state.stream_id, before.1, "a new database is a new stream");
    assert_eq!((state.acked_seq, state.head_seq, state.pending()), (0, 4, 4));

    // The local work is back in the tables; the rest comes with the next download.
    let model = desk.loaded();
    assert!(model.competitor("9001").unwrap().provisional);
    assert_eq!(model.effective("9001"), (Some(Gender::Female), Some(Birth::Year(2012))));
    let rebuilt: Model = {
        let mut model = Model::default();
        for event in &log {
            model.apply(project(&event.event, event.seq, event.at_ms));
        }
        model
    };
    assert_eq!(model, rebuilt);
}

#[test]
fn the_journal_restores_commits_the_disk_lost() {
    let mut desk = desk_at_event();
    desk.append(vec![saved("1", 100)]);
    // A copy of the database from before the next saves: the disk "forgot" them.
    let Desk { dir, store, model } = desk;
    drop(store);
    let old = std::fs::read(dir.path().join(DB_FILE)).unwrap();
    let mut desk = Desk { store: Store::open(dir.path()).unwrap(), dir, model };
    desk.append(vec![saved("2", 200), saved("3", 300)]);
    let before = desk.log();

    let Desk { dir, store, model } = desk;
    drop(store);
    remove_database(dir.path());
    std::fs::write(dir.path().join(DB_FILE), old).unwrap();
    let desk = Desk { store: Store::open(dir.path()).unwrap(), dir, model };
    assert_eq!(desk.log(), before);
    assert_eq!(desk.loaded(), desk.model);
}

#[test]
fn a_torn_last_journal_line_is_dropped() {
    let mut desk = desk_at_event();
    desk.append(vec![saved("1", 100)]);
    desk.append(vec![saved("2", 200)]);
    let journal = std::fs::read(desk.path(JOURNAL_FILE)).unwrap();
    let first_line = journal.iter().position(|byte| *byte == b'\n').unwrap() + 1;

    // Cut inside the last line at every byte.
    for cut in first_line..journal.len() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(JOURNAL_FILE), &journal[..cut]).unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let reader = SyncReader::open(dir.path()).unwrap();
        assert_eq!(reader.events_after(0, 10).unwrap().len(), 1, "cut at {cut}");
        // The next save is not glued to the torn rest.
        store.append(5, vec![saved("3", 300)]).unwrap().1.unwrap();
        let lines = journal_lines(dir.path());
        assert_eq!(lines.len(), 2, "cut at {cut}");
        assert!(lines.iter().all(|line| serde_json::from_str::<Envelope>(line).is_ok()), "cut at {cut}");
    }

    // A whole last line that is not an event is dropped too; one in the middle is skipped.
    let dir = tempfile::tempdir().unwrap();
    let mut damaged = b"not json\n".to_vec();
    damaged.extend_from_slice(&journal);
    damaged.extend_from_slice(b"{\"id\":\"x\"}\n");
    std::fs::write(dir.path().join(JOURNAL_FILE), &damaged).unwrap();
    Store::open(dir.path()).unwrap();
    assert_eq!(SyncReader::open(dir.path()).unwrap().events_after(0, 10).unwrap().len(), 2);
    assert_eq!(journal_lines(dir.path()).len(), 3);
}

#[test]
fn a_journal_that_fell_behind_is_refilled() {
    let mut desk = desk_at_event();
    desk.append(vec![saved("1", 100), saved("2", 200)]);
    let lines = journal_lines(desk.dir.path());
    std::fs::write(desk.path(JOURNAL_FILE), format!("{}\n", lines[0])).unwrap();
    let desk = desk.reopen();
    assert_eq!(journal_lines(desk.dir.path()), lines);

    std::fs::remove_file(desk.path(JOURNAL_FILE)).unwrap();
    let desk = desk.reopen();
    assert_eq!(journal_lines(desk.dir.path()), lines);
}

#[test]
fn a_save_the_journal_refused_is_journaled_with_the_next_one() {
    let mut desk = desk_at_event();
    desk.append(vec![saved("1", 100)]);
    // A handle that cannot write stands in for a locked file or a full disk.
    let read_only = std::fs::File::open(desk.path(JOURNAL_FILE)).unwrap();
    let writable = std::mem::replace(desk.store.journal_file(), read_only);
    let (changes, journaled) = desk.store.append(1000, vec![saved("2", 200)]).unwrap();
    assert!(journaled.is_err());
    assert!(!changes.is_empty());
    assert_eq!(desk.state().head_seq, 2);
    assert_eq!(journal_lines(desk.dir.path()).len(), 1);

    *desk.store.journal_file() = writable;
    desk.append(vec![saved("3", 300)]);
    let journal: Vec<Envelope> = journal_lines(desk.dir.path()).iter().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(journal, desk.log());
    assert_eq!(journal.len(), 3);
}

// ---- damaged or foreign database ----

#[test]
fn a_damaged_database_is_quarantined_and_rebuilt() {
    // Garbage instead of a header, and a sound header over garbage pages.
    for damage in [|bytes: &mut Vec<u8>| bytes[..64].fill(0xAB), |bytes: &mut Vec<u8>| bytes[4096..].fill(0xAB)] {
        let mut desk = desk_at_event();
        desk.page(Lane::Directory, vec![person("1", "Tamm")], 5, true);
        desk.append(vec![added("9001"), saved("9001", 500)]);
        let before = (desk.log(), desk.state().stream_id);

        let Desk { dir, store, .. } = desk;
        drop(store);
        let mut bytes = std::fs::read(dir.path().join(DB_FILE)).unwrap();
        damage(&mut bytes);
        std::fs::write(dir.path().join(DB_FILE), &bytes).unwrap();

        let store = Store::open(dir.path()).unwrap();
        let quarantined: Vec<_> = std::fs::read_dir(dir.path().join("quarantine")).unwrap().collect();
        assert_eq!(quarantined.len(), 1);
        let kept = quarantined[0].as_ref().unwrap().path().join(DB_FILE);
        assert_eq!(std::fs::read(kept).unwrap(), bytes);

        let reader = SyncReader::open(dir.path()).unwrap();
        assert_eq!(reader.events_after(0, 10).unwrap(), before.0);
        let state = reader.state().unwrap();
        assert_ne!(state.stream_id, before.1);
        assert_eq!((state.acked_seq, state.cursor(Lane::Directory), state.epoch), (0, 0, None));
        // Local work is back; the downloaded directory is not, until the next sync.
        let model = store.load().unwrap().0;
        assert!(model.competitor("9001").is_some() && model.competitor("1").is_none());
    }
}

#[test]
fn a_database_from_a_newer_app_is_refused_untouched() {
    let mut desk = desk_at_event();
    desk.append(vec![saved("1", 100)]);
    let Desk { dir, store, .. } = desk;
    store.conn.pragma_update(None, "user_version", 99).unwrap();
    drop(store);
    let file = dir.path().join(DB_FILE);
    let before = std::fs::read(&file).unwrap();

    assert!(matches!(Store::open(dir.path()), Err(Error::TooNew { found: 99, .. })));
    assert_eq!(std::fs::read(&file).unwrap(), before);
    assert!(!dir.path().join("quarantine").exists());
}

#[test]
fn a_migration_step_backs_up_first_and_is_all_or_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let v1 = schema::MIGRATIONS[0];
    let mut conn = rusqlite::Connection::open(dir.path().join(DB_FILE)).unwrap();
    schema::migrate(&mut conn, dir.path(), &[v1]).unwrap();
    assert!(!dir.path().join("backup").exists(), "nothing to back up in a new database");
    conn.execute("INSERT INTO setting (key, value) VALUES ('device_name', 'Tahvel 1')", []).unwrap();
    let version = |conn: &rusqlite::Connection| conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)).unwrap();

    // A step that fails leaves the database as it was.
    let broken = "CREATE TABLE half (x INTEGER) STRICT; CREATE TABLE half (x INTEGER) STRICT;";
    assert!(schema::migrate(&mut conn, dir.path(), &[v1, broken]).is_err());
    assert_eq!(version(&conn), 1);
    assert!(conn.prepare("SELECT x FROM half").is_err());

    schema::migrate(&mut conn, dir.path(), &[v1, "CREATE TABLE extra (x INTEGER) STRICT;"]).unwrap();
    assert_eq!(version(&conn), 2);
    let backup = rusqlite::Connection::open(dir.path().join("backup").join("tablet.v1.sqlite")).unwrap();
    assert_eq!(version(&backup), 1);
    let name: String = backup.query_row("SELECT value FROM setting WHERE key = 'device_name'", [], |row| row.get(0)).unwrap();
    assert_eq!(name, "Tahvel 1");
    // Running again does nothing.
    schema::migrate(&mut conn, dir.path(), &[v1, "CREATE TABLE extra (x INTEGER) STRICT;"]).unwrap();
}

// ---- downloads ----

#[test]
fn echo_guard_a_stale_download_does_not_undo_local_work() {
    let mut desk = desk_at_event();
    desk.append(vec![saved("1", 500)]); // seq 1, not uploaded

    // The portal's row is older than our save: skipped, and not passed to the model.
    assert!(desk.page(Lane::Registrations, vec![downloaded(EVENT, "1", 111, false)], 10, false).is_empty());
    assert_eq!(desk.registration("1").unwrap().paid_cents, 500);
    assert_eq!(desk.state().cursor(Lane::Registrations), 10, "the cursor still moves");
    let removal = Change::Del(Key::Registration { event_id: EVENT.into(), competitor_id: "1".into() });
    assert!(desk.page(Lane::Registrations, vec![removal], 11, false).is_empty());

    // Uploaded: now the portal's row is at least as new.
    desk.store.set_acked(1).unwrap();
    assert_eq!(desk.page(Lane::Registrations, vec![downloaded(EVENT, "1", 111, false)], 12, false).len(), 1);
    let registration = desk.registration("1").unwrap();
    assert_eq!((registration.paid_cents, registration.seq), (111, 0));

    // The cancel case: a row from before the cancel must not bring it back.
    desk.append(vec![cancelled("1")]); // seq 2
    assert!(desk.page(Lane::Registrations, vec![downloaded(EVENT, "1", 111, false)], 13, false).is_empty());
    assert!(desk.registration("1").is_none());
    assert!(desk.model.registration("1").is_none());
    desk.store.set_acked(2).unwrap();
    desk.page(Lane::Registrations, vec![downloaded(EVENT, "1", 111, true)], 14, false);
    assert!(desk.registration("1").is_none());
    // The portal may bring it back later (another device saved it again).
    desk.page(Lane::Registrations, vec![downloaded(EVENT, "1", 222, false)], 15, false);
    assert_eq!(desk.registration("1").unwrap().paid_cents, 222);

    // The acknowledgement can go down (portal restored): the guard is back.
    desk.append(vec![saved("1", 900)]); // seq 3
    desk.store.set_acked(3).unwrap();
    desk.store.set_acked(2).unwrap();
    assert!(desk.page(Lane::Registrations, vec![downloaded(EVENT, "1", 111, false)], 16, false).is_empty());
    // And never above what the tablet has.
    desk.store.set_acked(50).unwrap();
    assert_eq!(desk.state().acked_seq, 3);
    assert_eq!(desk.loaded(), desk.model);
}

#[test]
fn echo_guard_covers_corrections_members_and_codes_but_not_competitors() {
    let mut desk = desk_at_event();
    desk.append(vec![
        added("9001"), // bare competitor, two corrections, reserved code claimed
        LocalEvent::GroupMemberAdded { payment_group_id: "g1".into(), competitor_id: "9001".into() },
    ]);
    let stale = vec![
        Change::Del(Key::Correction { competitor_id: "9001".into(), field: CorrectionField::Gender }),
        Change::Put(Row::Correction(Correction { competitor_id: "9001".into(), field: CorrectionField::Birth, value: "1999".into() })),
        Change::Del(Key::GroupMember { payment_group_id: "g1".into(), competitor_id: "9001".into() }),
        Change::Put(Row::ReservedCode(ReservedCode { code: "9001".into(), claimed: false })),
    ];
    assert!(desk.page(Lane::Core, stale.clone(), 20, false).is_empty());
    assert_eq!(desk.loaded().effective("9001"), (Some(Gender::Female), Some(Birth::Year(2012))));
    assert!(desk.loaded().free_codes().is_empty());

    // The register's own row for the competitor always wins.
    assert_eq!(desk.page(Lane::Directory, vec![person("9001", "Uus")], 21, false).len(), 1);
    assert_eq!(desk.loaded().competitor("9001").unwrap().last_name, "Uus");

    desk.store.set_acked(2).unwrap();
    assert_eq!(desk.page(Lane::Core, stale, 22, false).len(), 4);
    assert_eq!(desk.loaded().effective("9001"), (None, Some(Birth::Year(1999))));
    assert_eq!(desk.loaded(), desk.model);
}

#[test]
fn a_page_applied_twice_equals_once() {
    let page = || {
        vec![
            event("e2"),
            person("1", "Tamm"),
            person("2", "Kask"),
            downloaded(EVENT, "1", 650, false),
            Change::Put(Row::Voucher(Voucher { id: "v1".into(), payment_group_id: "g1".into(), competitor_id: "1".into() })),
            Change::Del(Key::Competitor("2".into())),
            Change::Del(Key::Event("missing".into())),
        ]
    };
    let mut desk = desk_at_event();
    let first = desk.page(Lane::Core, page(), 30, true);
    assert_eq!(first.len(), 6, "removing what is not there is not a change");
    let once = desk.loaded();
    desk.page(Lane::Core, page(), 30, true);
    assert_eq!(desk.loaded(), once);
    assert_eq!(desk.model, once);
    assert_eq!(desk.state().cursor(Lane::Core), 30);
}

#[test]
fn reset_keeps_the_rows_and_sweeps_what_does_not_come_back() {
    let mut desk = desk_at_event();
    desk.page(Lane::Core, vec![event(EVENT), event("e2")], 5, true);
    desk.page(Lane::Registrations, vec![downloaded(EVENT, "1", 100, false), downloaded(EVENT, "2", 200, false)], 7, true);
    desk.page(Lane::Directory, vec![person("1", "Tamm"), person("2", "Kask"), person("3", "Saar")], 9, true);
    desk.append(vec![added("9001"), saved("9001", 500)]); // not uploaded
    desk.append(vec![saved("2", 250)]);
    desk.store.set_acked(0).unwrap();
    let log = desk.log();

    desk.store.reset_feeds("epoch-2").unwrap();
    let state = desk.state();
    assert_eq!((state.epoch.as_deref(), state.cursors), (Some("epoch-2"), [0, 0, 0]));
    assert!(!desk.store.epoch_is("epoch-1"));
    // Nothing is emptied: the app stays usable while everything downloads again.
    assert_eq!(desk.loaded(), desk.model);
    assert_eq!(desk.model.competitor_count(), 4);

    // Core comes back without e2.
    let gone = desk.page(Lane::Core, vec![event(EVENT)], 3, true);
    assert_eq!(gone[1..], [Change::Del(Key::Event("e2".into()))]);

    // The directory comes back in two pages: nothing is swept before the last.
    assert_eq!(desk.page(Lane::Directory, vec![person("1", "Tamm")], 4, false).len(), 1);
    assert_eq!(desk.model.competitor_count(), 4);
    let gone = desk.page(Lane::Directory, vec![person("2", "Kask")], 5, true);
    // "3" did not come back. "9001" did not either, but its event is not uploaded.
    assert_eq!(gone[1..], [Change::Del(Key::Competitor("3".into()))]);
    assert!(desk.model.competitor("9001").is_some());

    // Registrations: only "1" comes back. "2" and "9001" were saved here and are not uploaded.
    let gone = desk.page(Lane::Registrations, vec![downloaded(EVENT, "1", 100, false)], 6, true);
    assert_eq!(gone.len(), 1);
    assert_eq!(desk.model.registrations().len(), 3);

    // A lane is swept once per reset.
    desk.store.set_acked(3).unwrap();
    assert!(desk.page(Lane::Registrations, vec![], 6, true).is_empty());
    assert_eq!(desk.model.registrations().len(), 3);

    assert_eq!(desk.log(), log, "a download never touches the log");
    assert_eq!(desk.loaded(), desk.model);

    // After the next reset the uploaded rows are swept like any other.
    desk.store.reset_feeds("epoch-3").unwrap();
    let gone = desk.page(Lane::Registrations, vec![downloaded(EVENT, "9001", 500, false)], 2, true);
    assert_eq!(gone.len(), 3);
    assert_eq!(desk.model.registrations().len(), 1);
    assert_eq!(desk.loaded(), desk.model);
}

#[test]
fn settings_are_kept() {
    let mut desk = Desk::new();
    let settings = desk.store.settings().unwrap();
    assert_eq!((settings.text_scale_percent, settings.keyboard, settings.selected_event_id), (100, KeyboardMode::App, None));
    for setting in [
        Setting::PortalUrl("https://portal.example".into()),
        Setting::DeviceToken("ord_abc".into()),
        Setting::DeviceName("Tahvel 1".into()),
        Setting::TextScalePercent(150),
        Setting::SelectedEvent(Some("e7".into())),
        Setting::Keyboard(KeyboardMode::System),
    ] {
        desk.store.set_setting(setting).unwrap();
    }
    let desk = desk.reopen();
    let expected = Settings {
        portal_url: "https://portal.example".into(),
        device_token: "ord_abc".into(),
        device_name: "Tahvel 1".into(),
        text_scale_percent: 150,
        selected_event_id: Some("e7".into()),
        keyboard: KeyboardMode::System,
    };
    assert_eq!(desk.store.settings().unwrap(), expected);
    let state = desk.state();
    assert_eq!((state.portal_url.as_str(), state.device_token.as_str()), ("https://portal.example", "ord_abc"));

    let mut desk = desk;
    desk.store.set_setting(Setting::SelectedEvent(None)).unwrap();
    desk.store.set_setting(Setting::Keyboard(KeyboardMode::App)).unwrap();
    let settings = desk.store.settings().unwrap();
    assert_eq!((settings.selected_event_id, settings.keyboard), (None, KeyboardMode::App));
}

// ---- the store thread ----

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::{Page, StoreEvent, StoreHandle, spawn};

fn start(dir: &Path) -> (StoreHandle, JoinHandle<()>, Receiver<StoreEvent>) {
    let (events, inbox) = mpsc::channel();
    let (handle, thread) = spawn(dir.to_owned(), move |event| events.send(event).unwrap());
    (handle, thread, inbox)
}

fn next(inbox: &Receiver<StoreEvent>) -> StoreEvent {
    inbox.recv_timeout(Duration::from_secs(20)).expect("the store thread answers")
}

fn page(lane: Lane, changes: Vec<Change>, next_cursor: u64, epoch: &str) -> Page {
    Page { lane, changes, next_cursor, epoch: epoch.into(), lane_done: true }
}

#[test]
fn thread_loads_saves_syncs_and_shuts_down() {
    let dir = tempfile::tempdir().unwrap();
    let (store, thread, inbox) = start(dir.path());
    let StoreEvent::Loaded { mut model, settings } = next(&inbox) else { panic!("Loaded comes first") };
    assert_eq!((model.competitor_count(), settings.selected_event_id), (0, None));

    // First contact: the portal's epoch is stored before anything is downloaded.
    store.reset_feeds("epoch-1".into());
    store.set_setting(Setting::SelectedEvent(Some(EVENT.into())));
    let StoreEvent::SettingsChanged(settings) = next(&inbox) else { panic!("SettingsChanged") };
    assert_eq!(settings.selected_event_id.as_deref(), Some(EVENT));
    model.select_event(settings.selected_event_id);

    store.append(7, 1234, vec![saved("1", 500)]);
    let StoreEvent::Saved { token: 7, changes } = next(&inbox) else { panic!("Saved") };
    model.apply(changes);

    // Vector 33: the upload is acknowledged, a page brings the event, a competitor and a registration.
    let reader = SyncReader::open(dir.path()).unwrap();
    assert_eq!(reader.state().unwrap().pending(), 1);
    assert_eq!(reader.events_after(0, 50).unwrap()[0].at_ms, 1234);
    store.acked(1);
    store.apply_page(page(Lane::Core, vec![event(EVENT)], 40, "epoch-1"));
    store.apply_page(page(Lane::Directory, vec![person("2", "Kask")], 41, "epoch-1"));
    store.apply_page(page(Lane::Registrations, vec![downloaded(EVENT, "2", 650, false)], 42, "epoch-1"));
    // A page fetched before a reset must not land after it.
    store.apply_page(page(Lane::Directory, vec![person("3", "Vana")], 99, "epoch-0"));
    store.flush();
    while let Ok(StoreEvent::Changes(changes)) = inbox.try_recv() {
        model.apply(changes);
    }
    let state = reader.state().unwrap();
    assert_eq!((state.pending(), state.cursors, state.epoch.as_deref()), (0, [40, 42, 41], Some("epoch-1")));
    assert_eq!(model.competitor("2").unwrap().last_name, "Kask");
    assert!(model.competitor("3").is_none());
    let recent: Vec<&str> = model.registrations().iter().map(|registration| registration.competitor_id.as_str()).collect();
    assert_eq!(recent, ["1", "2"]);

    store.new_stream();
    store.flush();
    let forked = reader.state().unwrap();
    assert_ne!(forked.stream_id, state.stream_id);
    assert_eq!((forked.acked_seq, forked.head_seq), (0, 1));

    // Shutdown drains what was sent before it.
    store.append(8, 1300, vec![saved("2", 700)]);
    store.shutdown();
    thread.join().unwrap();
    let StoreEvent::Saved { token: 8, changes } = next(&inbox) else { panic!("the queued save is done first") };
    model.apply(changes);

    let (_store, _thread, inbox) = start(dir.path());
    let StoreEvent::Loaded { model: loaded, .. } = next(&inbox) else { panic!("Loaded") };
    assert_eq!(*loaded, *model);
}

#[test]
fn thread_serves_a_save_between_the_parts_of_a_page() {
    let dir = tempfile::tempdir().unwrap();
    let (events, inbox) = mpsc::channel();
    let handle: Arc<OnceLock<StoreHandle>> = Arc::default();
    let saved_once = AtomicBool::new(false);
    let sink_handle = handle.clone();
    // Staff tap Save while the first part of a big page is being written.
    let (store, thread) = spawn(dir.path().to_owned(), move |event| {
        if matches!(event, StoreEvent::Changes(_)) && !saved_once.swap(true, Ordering::SeqCst) {
            sink_handle.get().unwrap().append(1, 1, vec![saved("5", 500)]);
        }
        events.send(event).unwrap();
    });
    handle.set(store.clone()).ok().unwrap();

    store.reset_feeds("epoch-1".into());
    let people = (0..1200).map(|n| person(&n.to_string(), "Kask")).collect();
    store.apply_page(page(Lane::Directory, people, 9, "epoch-1"));
    store.shutdown();
    thread.join().unwrap();

    let order: Vec<String> = inbox
        .try_iter()
        .map(|event| match event {
            StoreEvent::Loaded { .. } => "loaded".into(),
            StoreEvent::Changes(changes) => format!("changes {}", changes.len()),
            StoreEvent::Saved { .. } => "saved".into(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(order, ["loaded", "changes 500", "saved", "changes 500", "changes 200"]);
    assert_eq!(SyncReader::open(dir.path()).unwrap().state().unwrap().cursor(Lane::Directory), 9);
}

#[test]
fn thread_reports_a_database_it_must_not_open() {
    let dir = tempfile::tempdir().unwrap();
    let conn = rusqlite::Connection::open(dir.path().join(DB_FILE)).unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    drop(conn);
    let (store, thread, inbox) = start(dir.path());
    let StoreEvent::Fatal(message) = next(&inbox) else { panic!("Fatal") };
    assert!(message.contains("newer version"), "{message}");
    thread.join().unwrap();
    // Commands to a stopped thread are dropped, not a panic or a hang.
    store.append(1, 1, vec![]);
    store.flush();
}

// ---- the key property: the model the UI holds equals the database ----

const PEOPLE: [&str; 4] = ["1", "2", "3", "9001"];
const EVENTS: [&str; 2] = ["e1", "e2"];
const GROUPS: [&str; 2] = ["g1", "g2"];
const VOUCHERS: [&str; 3] = ["v1", "v2", "v3"];

fn pick(pool: &'static [&'static str]) -> impl Strategy<Value = String> {
    proptest::sample::select(pool).prop_map(str::to_owned)
}

fn maybe(pool: &'static [&'static str]) -> impl Strategy<Value = Option<String>> {
    proptest::option::of(pick(pool))
}

fn gender() -> impl Strategy<Value = Option<Gender>> {
    proptest::option::of(proptest::sample::select(Gender::ALL))
}

fn local_event() -> impl Strategy<Value = LocalEvent> {
    let method = proptest::sample::select(PaymentMethod::ALL);
    prop_oneof![
        4 => (pick(&EVENTS), pick(&PEOPLE), maybe(&["c1", "c2"]), 0i64..2000, method, maybe(&GROUPS), maybe(&VOUCHERS)).prop_map(
            |(event_id, competitor_id, course_id, paid_cents, payment_method, paying_group_id, voucher_id)| {
                LocalEvent::RegistrationSaved {
                    event_id,
                    competitor_id,
                    course_id,
                    competition_group_id: "k1".into(),
                    price_cents: 1200,
                    paid_cents,
                    payment_method,
                    paying_group_id,
                    voucher_id,
                }
            }
        ),
        2 => (pick(&EVENTS), pick(&PEOPLE))
            .prop_map(|(event_id, competitor_id)| LocalEvent::RegistrationCancelled { event_id, competitor_id }),
        1 => (pick(&PEOPLE), proptest::option::of(1950i16..2020), gender(), any::<bool>()).prop_map(
            |(competitor_id, birth_year, gender, reserved)| LocalEvent::CompetitorAdded { competitor_id, birth_year, gender, reserved }
        ),
        1 => (pick(&PEOPLE), gender(), proptest::option::of(1950i16..2020)).prop_map(|(competitor_id, gender, year)| {
            LocalEvent::CompetitorCorrected { competitor_id, gender, birth: year.map(Birth::Year) }
        }),
        1 => (pick(&GROUPS), pick(&PEOPLE))
            .prop_map(|(payment_group_id, competitor_id)| LocalEvent::GroupMemberAdded { payment_group_id, competitor_id }),
    ]
}

/// A downloaded row of any collection.
fn row() -> impl Strategy<Value = Row> {
    let price = proptest::option::of(0i64..1500);
    let registration = (pick(&EVENTS), pick(&PEOPLE), maybe(&["c1"]), 0i64..2000, maybe(&GROUPS), maybe(&VOUCHERS), any::<bool>(), 0i64..50)
        .prop_map(|(event_id, competitor_id, course_id, paid_cents, paying_group_id, voucher_id, cancelled, changed_at_ms)| {
            Row::Registration(Registration {
                event_id,
                competitor_id,
                course_id,
                competition_group_id: "k1".into(),
                price_cents: 1200,
                paid_cents,
                payment_method: PaymentMethod::Other,
                paying_group_id,
                voucher_id,
                cancelled,
                changed_at_ms,
                seq: 0,
            })
        });
    let competitor = (pick(&PEOPLE), "[A-ZÕÄŠ][a-zõäöü]{0,5}", gender(), proptest::option::of("(19[5-9][0-9])(-0[1-9]-1[0-9])?"), any::<bool>())
        .prop_map(|(id, last_name, gender, birth, provisional)| {
            Row::Competitor(Competitor {
                last_name,
                first_name: "Mari-Liis".into(),
                gender,
                birth: birth.map(|birth| birth.parse().unwrap()),
                club: "OK Ilves".into(),
                si_cards: vec!["8123456".into()],
                provisional,
                ..Competitor::bare(id)
            })
        });
    let payment_group = (pick(&GROUPS), proptest::option::of(any::<[u8; 3]>()), price.clone(), -2i32..3, any::<bool>(), any::<bool>())
        .prop_map(|(id, color, price_override_cents, sort_order, auto_from_registrations, uses_vouchers)| {
            Row::PaymentGroup(PaymentGroup {
                name: format!("Grupp {id}"),
                id,
                color: color.map(Color),
                price_override_cents,
                sort_order,
                auto_from_registrations,
                uses_vouchers,
            })
        });
    prop_oneof![
        4 => registration,
        3 => competitor,
        2 => payment_group,
        2 => (pick(&GROUPS), pick(&PEOPLE), price)
            .prop_map(|(payment_group_id, competitor_id, price_override_cents)| Row::GroupMember(Member { payment_group_id, competitor_id, price_override_cents })),
        2 => (pick(&VOUCHERS), pick(&GROUPS), pick(&PEOPLE))
            .prop_map(|(id, payment_group_id, competitor_id)| Row::Voucher(Voucher { id, payment_group_id, competitor_id })),
        2 => (pick(&EVENTS), "2026-1[0-2]-1[0-9]")
            .prop_map(|(id, date)| Row::Event(Event { name: format!("Võistlus {id}"), id, date: date.parse().unwrap() })),
        1 => (pick(&["c1", "c2"]), pick(&EVENTS), proptest::option::of(0u32..9000), -2i32..3)
            .prop_map(|(id, event_id, length_m, sort_order)| Row::Course(Course { name: format!("Rada {id}"), id, event_id, length_m, points: None, sort_order })),
        1 => (gender(), proptest::option::of(1950i16..2020)).prop_map(|(gender, min_birth_year)| {
            Row::CompetitionGroup(CompetitionGroup { id: "k1".into(), name: "N21".into(), gender, min_birth_year, max_birth_year: None, price_cents: 1200 })
        }),
        1 => (pick(&PEOPLE), any::<bool>())
            .prop_map(|(competitor_id, waterproof_map)| Row::MapPreference(MapPreference { competitor_id, course_name: "Rada c1".into(), waterproof_map })),
        1 => (pick(&PEOPLE), any::<bool>()).prop_map(|(code, claimed)| Row::ReservedCode(ReservedCode { code, claimed })),
        1 => (pick(&["p1", "p2"]), 0i32..3).prop_map(|(id, sort_order)| {
            let doc = serde_json::json!({ "type": "doc", "content": [{ "type": "text", "text": "Täiskasvanu 12 €", "attrs": { "level": sort_order } }] });
            Row::InfoPage(InfoPage { title: format!("Leht {id}"), id, sort_order, doc })
        }),
        1 => (pick(&PEOPLE), proptest::sample::select(CorrectionField::ALL), pick(&["male", "female", "1987", "1987-04-12", "?"]))
            .prop_map(|(competitor_id, field, value)| Row::Correction(Correction { competitor_id, field, value })),
    ]
}

fn change() -> impl Strategy<Value = Change> {
    (row(), 0..4).prop_map(|(row, kind)| if kind == 0 { Change::Del(row.key()) } else { Change::Put(row) })
}

#[derive(Debug, Clone)]
enum Op {
    Append(Vec<LocalEvent>),
    Page { lane: Lane, changes: Vec<Change>, lane_done: bool },
    Acked(u64),
    NewStream,
    ResetFeeds,
    Select(Option<String>),
    Reopen,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => proptest::collection::vec(local_event(), 1..4).prop_map(Op::Append),
        5 => (proptest::sample::select(&Lane::ALL[..]), proptest::collection::vec(change(), 0..8), any::<bool>())
            .prop_map(|(lane, changes, lane_done)| Op::Page { lane, changes, lane_done }),
        2 => (0u64..12).prop_map(Op::Acked),
        1 => Just(Op::NewStream),
        1 => Just(Op::ResetFeeds),
        1 => maybe(&EVENTS).prop_map(Op::Select),
        1 => Just(Op::Reopen),
    ]
}

/// What the screens show, by code instead of by slot: lists, tints, recent.
fn screens(model: &Model) -> impl PartialEq + std::fmt::Debug {
    let ids = |list: &[CompetitorIdx]| -> Vec<(String, Option<Color>)> {
        list.iter().map(|idx| model.row(*idx).unwrap()).map(|row| (row.competitor.id.clone(), row.tint)).collect()
    };
    let groups: Vec<_> = model.payment_groups().map(|group| (group.id.clone(), ids(model.list(Filter::Group(&group.id))))).collect();
    let found = model.search("ma", Filter::All).map(|hits| ids(&hits.ids));
    (ids(model.list(Filter::All)), groups, found, model.registrations().to_vec(), model.totals(), model.courses().to_vec())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn the_model_after_any_changes_equals_one_loaded_fresh(ops in proptest::collection::vec(op(), 1..30)) {
        let mut desk = Desk::new();
        let mut epoch = 0;
        for op in ops {
            match op {
                Op::Append(events) => desk.append(events),
                Op::Page { lane, changes, lane_done } => {
                    desk.page(lane, changes, 1, lane_done);
                }
                Op::Acked(seq) => desk.store.set_acked(seq).unwrap(),
                Op::NewStream => desk.store.new_stream().unwrap(),
                Op::ResetFeeds => {
                    epoch += 1;
                    desk.store.reset_feeds(&epoch.to_string()).unwrap();
                }
                Op::Select(event_id) => {
                    desk.store.set_setting(Setting::SelectedEvent(event_id.clone())).unwrap();
                    desk.model.select_event(event_id);
                }
                Op::Reopen => desk = desk.reopen(),
            }
            let loaded = desk.loaded();
            prop_assert_eq!(&desk.model, &loaded);
            prop_assert_eq!(screens(&desk.model), screens(&loaded));
        }
        // The log: no gaps, and the journal agrees with it.
        let log = desk.log();
        prop_assert!(log.iter().map(|event| event.seq).eq(1..=log.len() as u64));
        prop_assert_eq!(journal_lines(desk.dir.path()).len(), log.len());
    }
}
