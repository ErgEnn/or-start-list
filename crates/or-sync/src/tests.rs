//! The sync engine against the fake portal and a real store thread on a temp
//! directory. Time is a number the tests move, so nothing here waits, except
//! the two tests of the thread itself at the end.

use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use or_core::*;
use or_store::{Lane, Setting, Settings, StoreEvent, StoreHandle, SyncReader, SyncState};
use tempfile::TempDir;

use crate::engine::Engine;
use crate::fake::{Call, Data, FakePortal};
use crate::plan::Step;
use crate::portal::{Portal, PortalError};
use crate::wire::{ChangesResponse, Heads, PairRequest, PairResponse, PushRequest, PushResponse};
use crate::{Blocker, Command, Download, Link, Paired, SyncEvent, SyncStatus, spawn_with};

const EVENT: &str = "e1";
const PORTAL_URL: &str = "https://portal.test";

pub(crate) fn saved(competitor: &str, paid: i64) -> LocalEvent {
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

pub(crate) fn person(id: &str) -> Row {
    Row::Competitor(Competitor { last_name: format!("Tamm {id}"), provisional: false, ..Competitor::bare(id.into()) })
}

/// A registration as the portal holds it.
fn registration(competitor: &str, paid: i64) -> Row {
    Row::Registration(Registration {
        event_id: EVENT.into(),
        competitor_id: competitor.into(),
        course_id: None,
        competition_group_id: "k1".into(),
        price_cents: 1200,
        paid_cents: paid,
        payment_method: PaymentMethod::Cash,
        paying_group_id: None,
        voucher_id: None,
        cancelled: false,
        changed_at_ms: 1,
        seq: 0,
    })
}

fn course(id: &str) -> Row {
    Row::Course(Course { id: id.into(), event_id: EVENT.into(), name: id.into(), length_m: None, points: None, sort_order: 0 })
}

/// A desk: the store thread, the sync engine, and what the UI would hold.
pub(crate) struct Rig<P: Portal = FakePortal> {
    dir: TempDir,
    pub store: StoreHandle,
    store_thread: JoinHandle<()>,
    store_events: Receiver<StoreEvent>,
    sync_events: Receiver<SyncEvent>,
    pub engine: Engine<P>,
    pub clock: Arc<AtomicU64>,
    /// Kept in step the way the UI does it: by applying what the store hands out.
    model: Model,
    settings: Settings,
    saves: u64,
    statuses: Vec<SyncStatus>,
    pairings: Vec<Result<Paired, String>>,
}

impl<P: Portal> Rig<P> {
    pub(crate) fn open(dir: TempDir, portal: P, clock: Arc<AtomicU64>) -> Rig<P> {
        let (to_rig, store_events) = mpsc::channel();
        let (store, store_thread) = or_store::spawn(dir.path().into(), move |event| drop(to_rig.send(event)));
        let Ok(StoreEvent::Loaded { mut model, settings }) = store_events.recv() else { panic!("the store did not load") };
        model.select_event(Some(EVENT.into()));
        let (to_rig, sync_events) = mpsc::channel();
        let reader = SyncReader::open(dir.path()).unwrap();
        let now = clock.clone();
        let engine = Engine::new(
            portal,
            store.clone(),
            reader,
            Box::new(move |event| drop(to_rig.send(event))),
            Box::new(move || now.load(Ordering::Relaxed)),
        );
        Rig {
            dir,
            store,
            store_thread,
            store_events,
            sync_events,
            engine,
            clock,
            model: *model,
            settings,
            saves: 0,
            statuses: Vec::new(),
            pairings: Vec::new(),
        }
    }

    pub(crate) fn pair_by_hand(&self, portal_url: &str, token: &str) {
        self.store.set_setting(Setting::PortalUrl(portal_url.into()));
        self.store.set_setting(Setting::DeviceToken(token.into()));
    }

    /// Takes in everything the two threads have reported.
    fn pump(&mut self) {
        self.store.flush();
        for event in self.store_events.try_iter() {
            match event {
                StoreEvent::Saved { changes, .. } => {
                    self.saves += 1;
                    self.model.apply(changes);
                }
                StoreEvent::Changes(changes) => self.model.apply(changes),
                StoreEvent::SettingsChanged(settings) => self.settings = settings,
                other => panic!("{other:?}"),
            }
        }
        for event in self.sync_events.try_iter() {
            match event {
                SyncEvent::Status(status) => self.statuses.push(status),
                SyncEvent::Paired(result) => self.pairings.push(result),
            }
        }
    }

    /// A save at the desk, and the poke that follows it.
    pub(crate) fn save(&mut self, event: LocalEvent) {
        let before = self.saves;
        self.store.append(before, 1_797_664_443_000 + before as i64, vec![event]);
        self.engine.handle(Command::Poke);
        self.pump();
        assert_eq!(self.saves, before + 1, "the save is done");
    }

    pub(crate) fn step(&mut self) -> Step {
        let step = self.engine.step();
        self.pump();
        step
    }

    /// Steps, letting the clock jump over the waits, until `stop` says so.
    fn run_until(&mut self, mut stop: impl FnMut(&Step) -> bool) -> Vec<Step> {
        let mut steps = Vec::new();
        loop {
            assert!(steps.len() < 10_000, "sync does not settle");
            let step = self.step();
            if stop(&step) {
                return steps;
            }
            match step {
                Step::Wait(Some(until)) => drop(self.clock.fetch_max(until, Ordering::Relaxed)),
                Step::Wait(None) => panic!("sync waits for a command"),
                step => steps.push(step),
            }
        }
    }

    /// Lets `ms` pass. Returns the requests made.
    pub(crate) fn run(&mut self, ms: u64) -> Vec<Step> {
        let end = self.clock.load(Ordering::Relaxed) + ms;
        let steps = self.run_until(|step| matches!(step, Step::Wait(until) if until.is_none_or(|until| until > end)));
        self.clock.fetch_max(end, Ordering::Relaxed);
        steps
    }

    pub(crate) fn status(&mut self) -> SyncStatus {
        self.pump();
        self.statuses.last().cloned().expect("a status was sent")
    }

    fn reader(&self) -> SyncReader {
        self.store.flush();
        SyncReader::open(self.dir.path()).unwrap()
    }

    pub(crate) fn state(&self) -> SyncState {
        self.reader().state().unwrap()
    }

    /// The whole local event log.
    fn log(&self) -> Vec<Envelope> {
        self.reader().events_after(0, 100_000).unwrap()
    }

    /// The app is closed. Its data directory stays.
    fn close(self) -> TempDir {
        let Rig { dir, store, store_thread, engine, .. } = self;
        drop(engine);
        store.shutdown();
        store_thread.join().unwrap();
        dir
    }
}

/// A paired tablet and its portal, which has the event the desk works on.
fn paired() -> (Rig, FakePortal) {
    let portal = FakePortal::new();
    let event = Event { id: EVENT.into(), name: "Neljapäevak 51".into(), date: "2026-12-19".parse().unwrap() };
    portal.with(|server| server.data.put(Row::Event(event)));
    let rig = Rig::open(tempfile::tempdir().unwrap(), portal.clone(), portal.clock.clone());
    rig.pair_by_hand(PORTAL_URL, &portal.issue_token());
    (rig, portal)
}

fn uploads(portal: &FakePortal) -> Vec<PushRequest> {
    let upload = |call: &Call| if let Call::Upload(request) = call { Some(request.clone()) } else { None };
    portal.with(|server| server.calls.iter().filter_map(upload).collect())
}

/// `(since, limit)` of each page asked of a lane.
fn pulls(portal: &FakePortal, of: Lane) -> Vec<(u64, u32)> {
    portal.with(|server| {
        let asked = |call: &Call| match call {
            Call::Pull { lane, since, limit } if *lane == of => Some((*since, *limit)),
            _ => None,
        };
        server.calls.iter().filter_map(asked).collect()
    })
}

/// The lanes asked for from revision 0, in the order asked.
fn read_from_zero(calls: &[Call]) -> Vec<Lane> {
    let from_zero = |call: &Call| match call {
        Call::Pull { lane, since: 0, .. } => Some(*lane),
        _ => None,
    };
    calls.iter().filter_map(from_zero).collect()
}

fn competitor(event: &Envelope) -> &str {
    match &event.event {
        LocalEvent::RegistrationSaved { competitor_id, .. } => competitor_id,
        other => panic!("{other:?}"),
    }
}

fn competitors(events: &[Envelope]) -> Vec<&str> {
    events.iter().map(competitor).collect()
}

/// The tablet holds everything the portal has, and the portal everything the tablet has.
fn assert_in_sync(rig: &mut Rig, portal: &FakePortal) {
    let status = rig.status();
    assert_eq!((status.link, status.pending, status.blocker), (Link::Online, 0, None));
    assert_eq!((&status.last_error, &status.download), (&None, &None));
    assert!(status.last_ok_ms.is_some());
    let state = rig.state();
    assert_eq!(state.acked_seq, state.head_seq);
    portal.with(|server| {
        assert_eq!(state.epoch, Some(server.data.epoch()));
        assert_eq!(state.cursors, Lane::ALL.map(|lane| server.data.head(lane)));
    });
}

// ---- the scenarios ----

#[test]
fn fifty_saves_made_offline_are_stored_once_each_and_in_order() {
    let (mut rig, portal) = paired();
    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);

    portal.with(|server| server.offline = true);
    for n in 0..50 {
        rig.save(saved(&format!("{}", 1000 + n), 500));
        rig.run(1_000);
    }
    let status = rig.status();
    assert_eq!((status.link, status.pending, status.last_error.as_deref()), (Link::Offline, 50, Some("no network")));
    assert!(portal.with(|server| server.data.applied.is_empty()));
    assert_eq!(rig.model.registrations().len(), 50, "the desk works without the portal");

    portal.with(|server| server.offline = false);
    rig.run(61_000);
    assert_in_sync(&mut rig, &portal);
    let (log, stream_id) = (rig.log(), rig.state().stream_id);
    assert_eq!(log.iter().map(|event| event.seq).collect::<Vec<_>>(), (1..=50).collect::<Vec<_>>());
    portal.with(|server| {
        assert_eq!(server.data.streams.len(), 1);
        assert_eq!(server.data.streams[&stream_id], log);
        assert_eq!(server.data.applied, log);
    });
    // Each event travelled once.
    let sent: Vec<u64> = uploads(&portal).iter().flat_map(|request| request.events.iter().map(|event| event.seq)).collect();
    assert_eq!(sent, (1..=50).collect::<Vec<_>>());
    assert_eq!(rig.model.registrations().len(), 50);
}

#[test]
fn a_lost_response_is_asked_for_again_and_nothing_is_stored_twice() {
    let (mut rig, portal) = paired();
    rig.run(1_000);
    portal.with(|server| server.lose_response = true);
    for competitor in ["1", "2", "3"] {
        rig.save(saved(competitor, 500));
    }
    rig.run(1_000);
    // The portal has them. The tablet cannot know.
    assert_eq!(portal.with(|server| server.data.applied.len()), 3);
    let status = rig.status();
    assert_eq!((status.link, status.pending, status.last_error.as_deref()), (Link::Offline, 3, Some("timeout")));
    assert_eq!(rig.state().acked_seq, 0);

    rig.run(2_000);
    assert_in_sync(&mut rig, &portal);
    assert_eq!(rig.state().acked_seq, 3);
    portal.with(|server| {
        assert_eq!(server.data.applied.len(), 3);
        assert_eq!(server.data.streams.values().map(Vec::len).collect::<Vec<_>>(), [3]);
    });
    let with_events: Vec<PushRequest> = uploads(&portal).into_iter().filter(|request| !request.events.is_empty()).collect();
    assert_eq!(with_events.iter().map(|request| request.events.len()).collect::<Vec<_>>(), [3, 3]);
    // The heartbeat told the portal what went wrong, and how much was waiting.
    assert_eq!((with_events[1].last_error.as_deref(), with_events[1].pending, with_events[1].head_seq), (Some("timeout"), 3, 3));
}

#[test]
fn a_save_during_a_long_download_is_acknowledged_before_the_download_ends() {
    let (mut rig, portal) = paired();
    let store = rig.store.clone();
    let mut saved_once = false;
    portal.with(|server| {
        for n in 0..3_500 {
            server.data.put(person(&n.to_string()));
        }
        // A slow link: the pages stay at 1,000 rows, so the directory takes four.
        server.latency_ms = 5_000;
        // The save lands while the second of them is on its way.
        server.on_call = Some(Box::new(move |call| {
            if matches!(call, Call::Pull { lane: Lane::Directory, since, .. } if *since > 0) && !saved_once {
                saved_once = true;
                store.append(0, 0, vec![saved("7", 500)]);
                store.flush();
            }
        }));
    });
    rig.run_until(|_| pulls(&portal, Lane::Directory).len() == 2);
    rig.engine.handle(Command::Poke);

    assert!(matches!(rig.step(), Step::Upload { .. }));
    let state = rig.state();
    assert_eq!((state.acked_seq, state.head_seq), (1, 1));
    assert_eq!(portal.with(|server| competitors(&server.data.applied).len()), 1);
    // The directory is half way.
    assert!(state.cursor(Lane::Directory) < portal.with(|server| server.data.head(Lane::Directory)));
    let status = rig.status();
    assert_eq!((status.link, status.pending), (Link::Syncing, 0));
    assert_eq!(status.download, Some(Download { lane: Lane::Directory, remaining: 1_500 }));

    rig.run(60_000);
    assert_in_sync(&mut rig, &portal);
    assert_eq!(rig.model.competitor_count(), 3_500);
    assert_eq!(pulls(&portal, Lane::Directory).len(), 4);
}

#[test]
fn a_rejected_token_stops_sync_and_nothing_else() {
    let (mut rig, portal) = paired();
    rig.save(saved("1", 500));
    rig.run(1_000);
    portal.with(|server| server.token = None);
    rig.save(saved("2", 500));
    rig.run(1_000);
    let status = rig.status();
    assert_eq!((status.link, status.blocker, status.pending), (Link::Offline, Some(Blocker::NeedsPairing), 1));
    assert_eq!(status.last_error.as_deref(), Some("Unknown or revoked device token"));

    // The desk goes on, and nothing it has was touched.
    rig.save(saved("3", 500));
    assert_eq!(rig.status().pending, 2);
    assert_eq!(competitors(&rig.log()), ["1", "2", "3"]);
    assert_eq!(rig.model.registrations().len(), 3);
    let calls = portal.with(|server| server.calls.len());
    assert_eq!(rig.step(), Step::Wait(None));
    rig.clock.fetch_add(3_600_000, Ordering::Relaxed);
    assert_eq!(rig.step(), Step::Wait(None));
    assert_eq!(portal.with(|server| server.calls.len()), calls, "no request while blocked");

    // The button asks once.
    rig.engine.handle(Command::SyncNow);
    assert!(matches!(rig.step(), Step::Upload { .. }));
    assert_eq!(rig.step(), Step::Wait(None));
    assert_eq!(rig.status().blocker, Some(Blocker::NeedsPairing));

    // Paired again, everything arrives.
    portal.with(|server| server.codes.insert("K7QM2XPD".into(), "Tahvel 1".into()));
    rig.engine.handle(Command::Pair { portal_url: PORTAL_URL.into(), code: "K7QM-2XPD".into() });
    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);
    assert_eq!(portal.with(|server| competitors(&server.data.applied).join(" ")), "1 2 3");
}

#[test]
fn a_tablet_restored_from_an_old_copy_uploads_again_under_a_new_stream() {
    let (mut rig, portal) = paired();
    for competitor in ["1", "2", "3"] {
        rig.save(saved(competitor, 500));
    }
    rig.run(1_000);
    let first_stream = rig.state().stream_id;

    // The copy that will be put back later.
    let dir = rig.close();
    let copy = tempfile::tempdir().unwrap();
    for entry in fs::read_dir(dir.path()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            fs::copy(&path, copy.path().join(path.file_name().unwrap())).unwrap();
        }
    }

    // The desk works on, and the portal has it all.
    let mut rig = Rig::open(dir, portal.clone(), portal.clock.clone());
    for competitor in ["4a", "5a"] {
        rig.save(saved(competitor, 500));
    }
    rig.run(1_000);
    assert_eq!(portal.with(|server| server.data.streams[&first_stream].len()), 5);
    rig.close();

    // Then the tablet is put back to the copy, and used.
    let mut rig = Rig::open(copy, portal.clone(), portal.clock.clone());
    assert_eq!((rig.state().stream_id, rig.state().acked_seq), (first_stream.clone(), 3));
    for competitor in ["4b", "5b"] {
        rig.save(saved(competitor, 500));
    }
    rig.run(1_000);

    assert_in_sync(&mut rig, &portal);
    let (state, log) = (rig.state(), rig.log());
    assert_ne!(state.stream_id, first_stream);
    assert_eq!(competitors(&log), ["1", "2", "3", "4b", "5b"]);
    portal.with(|server| {
        assert_eq!(server.data.streams.len(), 2);
        assert_eq!(server.data.streams[&first_stream].len(), 5);
        assert_eq!(server.data.streams[&state.stream_id], log);
        // The union, and each event applied once.
        assert_eq!(competitors(&server.data.applied), ["1", "2", "3", "4a", "5a", "4b", "5b"]);
    });
    // The download brings back what the copy never had.
    assert_eq!(rig.model.registrations().len(), 7);
}

#[test]
fn a_portal_restored_from_a_backup_gets_the_events_again() {
    let (mut rig, portal) = paired();
    for n in 0..10 {
        rig.save(saved(&n.to_string(), 500));
    }
    rig.run(1_000);
    let backup = portal.with(|server| server.data.clone());
    for n in 10..20 {
        rig.save(saved(&n.to_string(), 500));
    }
    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);
    assert_eq!(rig.state().acked_seq, 20);

    portal.with(|server| server.data = backup);
    // The idle exchange brings the news: the acknowledgement goes down.
    rig.clock.fetch_add(30_000, Ordering::Relaxed);
    assert!(matches!(rig.step(), Step::Upload { .. }));
    assert_eq!(rig.state().acked_seq, 10);
    let status = rig.status();
    assert_eq!((status.link, status.pending), (Link::Syncing, 10));

    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);
    let log = rig.log();
    assert_eq!(uploads(&portal).last().unwrap().events, log[10..]);
    portal.with(|server| assert_eq!(server.data.applied, log));
    assert_eq!(rig.model.registrations().len(), 20);
}

#[test]
fn a_portal_restored_to_older_data_is_read_again_from_the_start() {
    let (mut rig, portal) = paired();
    let backup = portal.with(|server| server.data.clone());
    portal.with(|server| {
        server.data.put(course("c1"));
        server.data.put(course("c2"));
    });
    rig.run(1_000);
    assert_eq!(rig.model.courses().len(), 2);

    // The backup is from before the courses. An admin adds one of them again.
    portal.with(|server| {
        server.data = backup;
        server.data.put(course("c2"));
    });
    rig.run(31_000);
    // The tablet's cursor was above anything this portal has given out: it showed
    // the cursor, the portal answered with a new epoch, and the lanes were read from 0.
    assert_in_sync(&mut rig, &portal);
    assert_eq!(rig.state().epoch.as_deref(), Some("epoch-1"));
    assert_eq!(rig.model.courses().iter().map(|course| course.id.as_str()).collect::<Vec<_>>(), ["c2"]);
}

#[test]
fn a_new_epoch_reads_everything_again_and_sweeps_what_did_not_come_back() {
    let (mut rig, portal) = paired();
    let registration_of_1 = Key::Registration { event_id: EVENT.into(), competitor_id: "1".into() };
    portal.with(|server| {
        server.data.put(course("c1"));
        server.data.put(course("c2"));
        for id in ["1", "2", "3", "4", "5"] {
            server.data.put(person(id));
        }
        // Made at another desk.
        server.data.put(registration("1", 300));
    });
    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);
    assert_eq!((rig.model.courses().len(), rig.model.competitor_count(), rig.model.registrations().len()), (2, 5, 1));

    // Offline, the desk registers competitor 2. Meanwhile the portal's data is
    // reset: course c2, competitor 4 and the registration of 1 are not in it any more.
    portal.with(|server| server.offline = true);
    rig.save(saved("2", 500));
    rig.run(1_000);
    let store = rig.store.clone();
    let (mut during_upload, mut during_page) = (false, false);
    portal.with(|server| {
        server.offline = false;
        server.data.rows.remove(&Key::Course("c2".into())).unwrap();
        server.data.rows.remove(&Key::Competitor("4".into())).unwrap();
        server.data.rows.remove(&registration_of_1).unwrap();
        server.data.epoch += 1;
        // Two more saves at the worst moments: while the answer with the new epoch
        // is on its way, and while the registrations are being read again.
        server.on_call = Some(Box::new(move |call| {
            let event = match call {
                Call::Upload(_) if !during_upload => {
                    during_upload = true;
                    saved("3", 700)
                }
                Call::Pull { lane: Lane::Registrations, .. } if !during_page => {
                    during_page = true;
                    saved("5", 900)
                }
                _ => return,
            };
            store.append(0, 0, vec![event]);
            store.flush();
        }));
    });
    let before = portal.with(|server| server.calls.len());
    rig.run(61_000);

    assert_in_sync(&mut rig, &portal);
    assert_eq!(rig.state().epoch.as_deref(), Some("epoch-1"));
    // Every lane was read from 0 again.
    assert_eq!(portal.with(|server| read_from_zero(&server.calls[before..])), Lane::ALL);
    // Gone: what did not come back.
    assert_eq!(rig.model.courses().iter().map(|course| course.id.as_str()).collect::<Vec<_>>(), ["c1"]);
    assert!(rig.model.competitor("4").is_none());
    assert_eq!(rig.model.competitor_count(), 4);
    assert!(rig.model.registration("1").is_none());
    // Kept: the desk's own work, sent or not at the time.
    let paid = |competitor: &str| rig.model.registration(competitor).map(|registration| registration.paid_cents);
    assert_eq!((paid("2"), paid("3"), paid("5")), (Some(500), Some(700), Some(900)));
    assert_eq!(competitors(&rig.log()), ["2", "3", "5"]);
    assert_eq!(portal.with(|server| competitors(&server.data.applied).join(" ")), "2 3 5");
}

#[test]
fn a_2000_row_page_with_more_to_come() {
    let (mut rig, portal) = paired();
    portal.with(|server| {
        for n in 0..6_000 {
            server.data.put(person(&n.to_string()));
        }
        // Slow at first, so the page size stays at 1,000 …
        server.latency_ms = 5_000;
    });
    rig.run_until(|_| !pulls(&portal, Lane::Directory).is_empty());
    // … then fast: each page doubles the next.
    portal.with(|server| server.latency_ms = 0);
    rig.run(1_000);

    // The event has revision 1, the competitors 2 to 6,001.
    assert_eq!(pulls(&portal, Lane::Directory), [(0, 1000), (1_001, 1000), (2_001, 2000), (4_001, 4000)]);
    assert_in_sync(&mut rig, &portal);
    assert_eq!(rig.model.competitor_count(), 6_000);
    // What the progress bar was told after each page that had more to come.
    let downloads = rig.statuses.iter().filter_map(|status| status.download.as_ref());
    let mut remaining: Vec<u64> = downloads.map(|download| download.remaining).collect();
    remaining.dedup();
    assert_eq!(remaining, [5_000, 4_000, 2_000]);
}

#[test]
fn a_local_edit_is_not_undone_by_the_echo_of_the_save_before_it() {
    let (mut rig, portal) = paired();
    portal.with(|server| server.data.put(person("7")));
    rig.run(1_000);

    // The second save lands while the echo of the first is on its way.
    let store = rig.store.clone();
    let mut edited = false;
    portal.with(|server| {
        server.on_call = Some(Box::new(move |call| {
            if matches!(call, Call::Pull { lane: Lane::Registrations, .. }) && !edited {
                edited = true;
                store.append(0, 2, vec![saved("7", 900)]);
                store.flush();
            }
        }))
    });
    rig.save(saved("7", 500));
    rig.run_until(|step| matches!(step, Step::Pull { lane: Lane::Registrations, .. }));
    // The page said 500. The tablet says 900, not uploaded yet.
    let local = rig.model.registration("7").unwrap();
    assert_eq!((local.paid_cents, local.seq), (900, 2));
    assert_eq!(rig.status().pending, 1);

    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);
    // Now it is the portal's row, and it says the same.
    let local = rig.model.registration("7").unwrap();
    assert_eq!((local.paid_cents, local.seq), (900, 0));
    assert_eq!(rig.model.registrations().len(), 1);
}

#[test]
fn a_batch_the_portal_finds_too_large_is_halved_until_it_fits() {
    let (mut rig, portal) = paired();
    rig.run(1_000);
    portal.with(|server| server.max_batch = 20);
    for n in 0..60 {
        rig.save(saved(&n.to_string(), 500));
    }
    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);
    let sizes: Vec<usize> = uploads(&portal).iter().map(|request| request.events.len()).filter(|&size| size > 0).collect();
    // Refused with all 60, with 50 and with 25; 12 fit.
    assert_eq!(sizes[..4], [60, 50, 25, 12]);
    let log = rig.log();
    portal.with(|server| assert_eq!(server.data.applied, log));
}

#[test]
fn refreshing_downloads_everything_again() {
    let (mut rig, portal) = paired();
    portal.with(|server| server.data.put(person("1")));
    rig.run(1_000);
    let before = portal.with(|server| server.calls.len());
    rig.engine.handle(Command::RefreshAll);
    assert_eq!(rig.state().cursors, [0, 0, 0]);
    assert_eq!(rig.status().link, Link::Syncing);
    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);
    assert_eq!(portal.with(|server| read_from_zero(&server.calls[before..])), Lane::ALL);
    assert_eq!(rig.model.competitor_count(), 1);
}

// ---- pairing ----

#[test]
fn pairing_saves_the_token_and_sync_starts() {
    let portal = FakePortal::new();
    let mut rig = Rig::open(tempfile::tempdir().unwrap(), portal.clone(), portal.clock.clone());
    rig.save(saved("1", 500));
    assert_eq!(rig.step(), Step::Wait(None));
    let status = rig.status();
    assert_eq!((status.link, status.blocker, status.pending), (Link::Offline, Some(Blocker::NotPaired), 1));
    assert!(portal.with(|server| server.calls.is_empty()));

    portal.with(|server| server.codes.insert("K7QM2XPD".into(), "Tahvel 1".into()));
    rig.engine.handle(Command::Pair { portal_url: " portal.test/ ".into(), code: "k7qm-2xpd".into() });
    rig.pump();
    assert_eq!(rig.pairings, [Ok(Paired { device_name: "Tahvel 1".into() })]);
    assert_eq!((rig.settings.portal_url.as_str(), rig.settings.device_name.as_str()), (PORTAL_URL, "Tahvel 1"));
    assert_eq!(Some(rig.settings.device_token.clone()), portal.with(|server| server.token.clone()));

    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);
    assert_eq!(portal.with(|server| server.data.applied.len()), 1);
}

#[test]
fn a_failed_pairing_changes_nothing() {
    let portal = FakePortal::new();
    let mut rig = Rig::open(tempfile::tempdir().unwrap(), portal.clone(), portal.clock.clone());
    portal.with(|server| server.codes.insert("K7QM2XPD".into(), "Tahvel 1".into()));
    let pair = |rig: &mut Rig, code: &str| {
        rig.engine.handle(Command::Pair { portal_url: PORTAL_URL.into(), code: code.into() });
        rig.pump();
        rig.pairings.pop().unwrap()
    };

    assert_eq!(pair(&mut rig, "AAAA-AAAA"), Err("wrong or expired code".into()));
    portal.with(|server| server.offline = true);
    assert_eq!(pair(&mut rig, "K7QM-2XPD"), Err("no network".into()));
    portal.with(|server| server.offline = false);
    let state = rig.state();
    assert_eq!((state.portal_url.as_str(), state.device_token.as_str()), ("", ""));
    assert_eq!(rig.status().blocker, Some(Blocker::NotPaired));
    assert_eq!(rig.step(), Step::Wait(None));

    // The code never arrived, so it is still good. It works once.
    assert_eq!(pair(&mut rig, "K7QM-2XPD"), Ok(Paired { device_name: "Tahvel 1".into() }));
    let token = rig.state().device_token;
    assert_eq!(pair(&mut rig, "K7QM-2XPD"), Err("wrong or expired code".into()));
    assert_eq!(rig.state().device_token, token);
    assert_eq!(rig.status().blocker, None);
}

#[test]
fn pairing_with_another_portal_uploads_everything_without_alarming_it() {
    let (mut rig, portal) = paired();
    for competitor in ["1", "2", "3"] {
        rig.save(saved(competitor, 500));
    }
    rig.run(1_000);
    assert_in_sync(&mut rig, &portal);

    // Another portal: it has never seen this tablet's stream.
    portal.with(|server| {
        server.data = Data::default();
        server.data.epoch = 7;
        server.data.put(person("9"));
        server.codes.insert("K7QM2XPD".into(), "Tahvel 1".into());
        server.offline = true;
    });
    rig.save(saved("4", 500));
    portal.with(|server| server.offline = false);
    rig.engine.handle(Command::Pair { portal_url: PORTAL_URL.into(), code: "K7QM2XPD".into() });
    rig.run(1_000);

    assert_in_sync(&mut rig, &portal);
    portal.with(|server| {
        assert_eq!(competitors(&server.data.applied), ["1", "2", "3", "4"]);
        // It was not made to think it had lost data (protocol.md 4.3, the gap rule).
        assert_eq!(server.data.epoch, 7);
    });
    // The first portal's event is gone from the tablet, this one's competitor is there.
    assert_eq!((rig.model.events().len(), rig.model.competitor_count()), (0, 1));
}

// ---- a portal with a bug ----

/// Answers 200 to everything, takes no event, and has a page that never ends.
struct Broken;

impl Portal for Broken {
    fn pair(&self, _: &str, _: &PairRequest) -> Result<PairResponse, PortalError> {
        Err(PortalError::PairingInvalid)
    }

    fn upload(&self, _: &str, _: &str, _: &PushRequest) -> Result<PushResponse, PortalError> {
        let heads = Heads { core: 5, registrations: 0, directory: 0 };
        Ok(PushResponse { acked_seq: 0, server_time_ms: 0, epoch: "e".into(), heads })
    }

    fn pull(&self, _: &str, _: &str, _: Lane, since: u64, _: u32) -> Result<ChangesResponse, PortalError> {
        Ok(ChangesResponse { epoch: "e".into(), next: since, more: true, remaining: 1, rows: Vec::new() })
    }
}

#[test]
fn a_portal_that_gets_nowhere_is_not_asked_in_a_loop() {
    let mut rig = Rig::open(tempfile::tempdir().unwrap(), Broken, Arc::new(AtomicU64::new(0)));
    rig.pair_by_hand(PORTAL_URL, "ord_test");

    // A page that says "more" and brings nothing.
    let requests = rig.run(60_000);
    assert!(requests.len() < 20, "{requests:?}");
    let status = rig.status();
    assert_eq!((status.link, status.last_error.as_deref()), (Link::Offline, Some("the portal sent a page that leads nowhere")));

    // An acknowledgement that does not move.
    rig.save(saved("1", 500));
    let requests = rig.run(600_000);
    assert!(requests.len() < 30 && requests.iter().all(|step| matches!(step, Step::Upload { .. })), "{requests:?}");
    let status = rig.status();
    assert_eq!((status.link, status.pending), (Link::Offline, 1));
    assert_eq!(status.last_error.as_deref(), Some("the upload changed nothing"));
}

// ---- the thread, in real time ----

#[test]
fn the_thread_uploads_a_save_and_reports_each_change_of_status() {
    let portal = FakePortal::new();
    let dir = tempfile::tempdir().unwrap();
    let (store, _store_thread) = or_store::spawn(dir.path().into(), |_| {});
    store.set_setting(Setting::PortalUrl(PORTAL_URL.into()));
    store.set_setting(Setting::DeviceToken(portal.issue_token()));
    let (to_test, events) = mpsc::channel();
    let sync = spawn_with(dir.path().into(), store.clone(), move |event| drop(to_test.send(event)), portal.clone());
    let wait_for = |wanted: &dyn Fn(&SyncStatus) -> bool| loop {
        match events.recv_timeout(Duration::from_secs(20)).expect("a status in time") {
            SyncEvent::Status(status) if wanted(&status) => break status,
            _ => {}
        }
    };

    assert_eq!(wait_for(&|_| true).link, Link::Syncing);
    wait_for(&|status| status.link == Link::Online);
    store.append(0, 0, vec![saved("1", 500)]);
    sync.poke();
    wait_for(&|status| status.link == Link::Syncing && status.pending == 1);
    wait_for(&|status| status.link == Link::Online && status.pending == 0);
    assert_eq!(portal.with(|server| server.data.applied.len()), 1);
    // Nothing is sent while nothing changes.
    assert_eq!(events.recv_timeout(Duration::from_millis(300)), Err(RecvTimeoutError::Timeout));
}

#[test]
fn a_portal_that_does_not_answer_holds_up_nobody() {
    let portal = FakePortal::new();
    let dir = tempfile::tempdir().unwrap();
    let (to_test, store_events) = mpsc::channel();
    let (store, _store_thread) = or_store::spawn(dir.path().into(), move |event| drop(to_test.send(event)));
    store.set_setting(Setting::PortalUrl(PORTAL_URL.into()));
    store.set_setting(Setting::DeviceToken(portal.issue_token()));
    let (arrived, arrivals) = mpsc::channel();
    portal.with(|server| {
        server.on_call = Some(Box::new(move |_| {
            let _ = arrived.send(());
            thread::sleep(Duration::from_millis(1_500));
        }))
    });
    let (to_test, events) = mpsc::channel();
    let sync = spawn_with(dir.path().into(), store.clone(), move |event| drop(to_test.send(event)), portal.clone());
    arrivals.recv_timeout(Duration::from_secs(20)).expect("the first request");

    // The request is in flight. The desk saves, taps every button, and quits.
    let started = Instant::now();
    store.append(7, 0, vec![saved("1", 500)]);
    sync.poke();
    sync.sync_now();
    sync.refresh_all();
    sync.pair(PORTAL_URL.into(), "K7QM2XPD".into());
    let next = || store_events.recv_timeout(Duration::from_secs(20)).expect("the save in time");
    while !matches!(next(), StoreEvent::Saved { token: 7, .. }) {}
    drop(sync);
    assert!(started.elapsed() < Duration::from_millis(1_000), "took {:?}", started.elapsed());

    // The thread ends when the request does, without carrying out what was queued.
    loop {
        match events.recv_timeout(Duration::from_secs(20)) {
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => panic!("the sync thread did not stop"),
        }
    }
    assert_eq!(portal.with(|server| server.calls.len()), 1);
}
