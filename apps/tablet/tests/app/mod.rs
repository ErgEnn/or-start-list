//! The real app on a real store thread in a temp directory, driven through
//! the screen. Nothing here touches the network or the real data directory.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use egui::{Event, Pos2, Rect, TouchPhase, Vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use or_core::{
    Birth, Change, CompetitionGroup, Competitor, Course, Envelope, Gender, InfoPage, LocalEvent,
    MapPreference, Member, PaymentGroup, PaymentMethod, Registration, ReservedCode, Row, Voucher,
};
use or_si::SiEvent;
use or_store::{KeyboardMode, Lane, Page, Setting, StoreEvent, StoreHandle, SyncReader};
use or_sync::{Blocker, Download, Link, Paired, SyncEvent, SyncStatus};
use or_tablet::app::{App, Msg, Phase, Screen};
use or_tablet::keyboard::{self, KeyAction, KeyLayout};
use or_tablet::layout::{self, LayoutInput};
use or_tablet::setup::Step;
use or_tablet::{strings, theme};

use super::{LANDSCAPE, PORTRAIT, gpu, sample_info_page, touch};

/// A picture of the screen at rest: scrolling and fades have finished.
fn shot(h: &mut Harness<'_, App>, name: &str) {
    h.run_steps(4);
    super::shot(h, name);
}

/// 19.12.2026 14:32 in Estonia.
const NOW_MS: i64 = 1_797_683_520_000;

fn clock() -> i64 {
    NOW_MS
}

const TODAY: &str = "ev-today";
const PAST: &str = "ev-past";
const NEXT: &str = "ev-next";
const TU: &str = "pg-tu";
const SCHOOL: &str = "pg-school";

// The named people of the scenario.
/// In the plain group TÜ, which pays all but 2,00.
const MARI: &str = "10234";
/// Holds two vouchers of the voucher group Kool 21, which pays everything.
const JYRI: &str = "10977";
/// Has a map preference for course 3. In no group, so only search finds her.
const YLLE: &str = "8442";
/// Registered today on course 2, paid 8,00 in cash.
const PEETER: &str = "41002";
/// The register knows neither gender nor birth date.
const KARL: &str = "3310";
/// `Elavhõbe-Termomeeter Peeter Eeter`, in TÜ: the longest name the list has to show.
const LONG: &str = "30303";
const LONG_NAME: &str = "Elavhõbe-Termomeeter Peeter Eeter";

const SURNAMES: [&str; 28] = [
    "Aas",
    "Aavik",
    "Allik",
    "Eller",
    "Hein",
    "Ilves",
    "Jõgi",
    "Kangur",
    "Kivi",
    "Kruus",
    "Laas",
    "Lill",
    "Mets",
    "Nõmm",
    "Ots",
    "Paju",
    "Raud",
    "Saar",
    "Tamme",
    "Tammik",
    "Vaher",
    "Väli",
    "Õun",
    "Ääremaa",
    "Ööbik",
    "Ülesoo",
    "Šmidt",
    "Žukov",
];
const FIRST_NAMES: [&str; 12] = [
    "Aino", "Andres", "Eha", "Enn", "Kadri", "Kalev", "Liisa", "Mart", "Õie", "Priit", "Triin",
    "Urmas",
];

/// The `n`th of 336 made-up people: `(EOL code, "Last First")`. Every third is
/// in TÜ, some competed at the past event, a few are registered today.
fn bulk(n: usize) -> (String, String) {
    let name = format!(
        "{} {}",
        SURNAMES[n / FIRST_NAMES.len()],
        FIRST_NAMES[n % FIRST_NAMES.len()]
    );
    ((20_000 + n).to_string(), name)
}

/// Tamm Jüri and Õunapuu Ülle both have this SI card.
const SHARED_CARD: u32 = 7007;

/// `Lill Andres`: in no group, never registered.
const NOBODY: usize = 133;

fn person(
    id: &str,
    last: &str,
    first: &str,
    gender: Option<Gender>,
    birth: Option<&str>,
    club: &str,
) -> Change {
    Change::Put(Row::Competitor(Competitor {
        last_name: last.into(),
        first_name: first.into(),
        gender,
        birth: birth.map(|birth| birth.parse().unwrap()),
        club: club.into(),
        si_cards: match id {
            MARI => vec!["8001234".into()],
            // A card the two of them share.
            JYRI | YLLE => vec![SHARED_CARD.to_string()],
            _ => Vec::new(),
        },
        provisional: false,
        ..Competitor::bare(id.into())
    }))
}

fn registration(event: &str, competitor: &str, course: Option<&str>, minutes_ago: i64) -> Change {
    Change::Put(Row::Registration(Registration {
        event_id: event.into(),
        competitor_id: competitor.into(),
        course_id: course.map(str::to_owned),
        competition_group_id: "cg-open".into(),
        price_cents: 800,
        paid_cents: 800,
        payment_method: PaymentMethod::Cash,
        paying_group_id: None,
        voucher_id: None,
        cancelled: false,
        changed_at_ms: NOW_MS - minutes_ago * 60_000,
        seq: 0,
    }))
}

fn core_rows(events: &[(&str, &str, &str)]) -> Vec<Change> {
    let mut rows = Vec::new();
    for (id, name, date) in events {
        rows.push(Row::Event(or_core::Event {
            id: (*id).into(),
            name: (*name).into(),
            date: date.parse().unwrap(),
        }));
        for (at, length) in [2100, 3400, 4800, 6200, 7500, 8900].into_iter().enumerate() {
            rows.push(Row::Course(Course {
                id: format!("{id}-c{}", at + 1),
                event_id: (*id).into(),
                name: (at + 1).to_string(),
                length_m: Some(length),
                points: None,
                sort_order: at as i32,
            }));
        }
    }
    let class = |id: &str, name: &str, gender, min, max, price| {
        Row::CompetitionGroup(CompetitionGroup {
            id: id.into(),
            name: name.into(),
            gender,
            min_birth_year: min,
            max_birth_year: max,
            price_cents: price,
        })
    };
    rows.extend([
        class("cg-m21", "M21", Some(Gender::Male), None, None, 800),
        class("cg-n21", "N21", Some(Gender::Female), None, None, 800),
        class("cg-m40", "M40", Some(Gender::Male), None, Some(1986), 800),
        class("cg-n35", "N35", Some(Gender::Female), None, Some(1991), 800),
        class("cg-mn14", "MN14", None, Some(2012), None, 400),
        class("cg-open", "Vaba", None, None, None, 800),
    ]);
    let group = |id: &str, name: &str, color: Option<&str>, price, order, auto, vouchers| {
        Row::PaymentGroup(PaymentGroup {
            id: id.into(),
            name: name.into(),
            color: color.map(|color| color.parse().unwrap()),
            price_override_cents: price,
            sort_order: order,
            auto_from_registrations: auto,
            uses_vouchers: vouchers,
        })
    };
    rows.extend([
        group(TU, "TÜ", Some("#2563EB"), Some(200), 30, false, false),
        group(SCHOOL, "Kool 21", Some("#EA580C"), Some(0), 20, false, true),
        group("pg-auto", "Varem käinud", None, None, 10, true, false),
    ]);
    let member = |competitor: &str| {
        Row::GroupMember(Member {
            payment_group_id: TU.into(),
            competitor_id: competitor.into(),
            price_override_cents: None,
        })
    };
    rows.push(member(MARI));
    rows.push(member(LONG));
    rows.extend((0..336).filter(|n| n % 3 == 0).map(|n| member(&bulk(n).0)));
    for voucher in ["v1", "v2"] {
        rows.push(Row::Voucher(Voucher {
            id: voucher.into(),
            payment_group_id: SCHOOL.into(),
            competitor_id: JYRI.into(),
        }));
    }
    rows.push(Row::MapPreference(MapPreference {
        competitor_id: YLLE.into(),
        course_name: "3".into(),
        waterproof_map: true,
    }));
    for (code, claimed) in [
        ("90000", true),
        ("90001", false),
        ("90002", false),
        ("90003", false),
    ] {
        rows.push(Row::ReservedCode(ReservedCode {
            code: code.into(),
            claimed,
        }));
    }
    rows.into_iter().map(Change::Put).collect()
}

fn directory() -> Vec<Change> {
    let mut people = vec![
        person(
            MARI,
            "Tamm",
            "Mari",
            Some(Gender::Female),
            Some("1987-03-15"),
            "OK Võru",
        ),
        person(
            JYRI,
            "Tamm",
            "Jüri",
            Some(Gender::Male),
            Some("1961"),
            "Tartu OK",
        ),
        person(
            YLLE,
            "Õunapuu",
            "Ülle",
            Some(Gender::Female),
            Some("1975-06-01"),
            "OK Ilves",
        ),
        person(
            PEETER,
            "Kask",
            "Peeter",
            Some(Gender::Male),
            Some("1990-11-30"),
            "SK 100",
        ),
        person(KARL, "Sepp", "Karl", None, None, ""),
        person(
            LONG,
            "Elavhõbe-Termomeeter",
            "Peeter Eeter",
            Some(Gender::Male),
            Some("1980"),
            "JOKA",
        ),
    ];
    for n in 0..336 {
        let (id, name) = bulk(n);
        let (last, first) = name.split_once(' ').unwrap();
        let gender = if n % 2 == 0 {
            Gender::Female
        } else {
            Gender::Male
        };
        let birth = (1950 + n * 7 % 55).to_string();
        people.push(person(
            &id,
            last,
            first,
            Some(gender),
            Some(&birth),
            ["OK Võru", "Tartu OK", "JOKA", ""][n % 4],
        ));
    }
    people
}

fn registrations() -> Vec<Change> {
    let mut rows = vec![
        registration(TODAY, PEETER, Some("ev-today-c2"), 12),
        registration(PAST, KARL, None, 10_000),
    ];
    for n in 0..336 {
        if n % 7 == 1 {
            rows.push(registration(PAST, &bulk(n).0, Some("ev-past-c1"), 10_000));
        }
        if n % 29 == 2 {
            rows.push(registration(
                TODAY,
                &bulk(n).0,
                Some("ev-today-c1"),
                15 + n as i64,
            ));
        }
    }
    rows
}

const THREE_EVENTS: [(&str, &str, &str); 3] = [
    (TODAY, "Neljapäevak 12", "2026-12-19"),
    (PAST, "Neljapäevak 11", "2026-12-12"),
    (NEXT, "Neljapäevak 13", "2026-12-26"),
];

/// The app at the registration desk: a store thread on a temp directory, the
/// app fed from it, and the window.
struct Desk {
    h: Harness<'static, App>,
    store: StoreHandle,
    to_app: Sender<Msg>,
    /// The next save is reported as failed (the app must then act as if nothing was saved).
    fail_next_save: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    size: Vec2,
    // Dropped last: the store thread has stopped by then.
    dir: tempfile::TempDir,
}

fn start(
    dir: &Path,
    size: Vec2,
    render: bool,
) -> (
    Harness<'static, App>,
    StoreHandle,
    Sender<Msg>,
    Arc<AtomicBool>,
    JoinHandle<()>,
) {
    let (to_app, inbox) = mpsc::channel();
    let fail_next_save = Arc::new(AtomicBool::new(false));
    let (sink, fail) = (to_app.clone(), fail_next_save.clone());
    let (store, thread) = or_store::spawn(dir.to_owned(), move |event| match event {
        StoreEvent::Saved { token, changes } if fail.swap(false, Ordering::SeqCst) => {
            drop(changes);
            let _ = sink.send(Msg::Store(StoreEvent::SaveFailed {
                token,
                error: "disk full".into(),
            }));
        }
        event => {
            let _ = sink.send(Msg::Store(event));
        }
    });
    let mut builder = Harness::builder()
        .with_size(size)
        .with_context_setup(theme::apply);
    if render {
        builder = builder.wgpu();
    }
    let h = builder.build_ui_state(
        |ui, app: &mut App| {
            // The harness insets its ui by 8 px; the app gets the whole window, as under eframe.
            let window = ui.ctx().content_rect();
            let mut full = ui.new_child(egui::UiBuilder::new().max_rect(window));
            full.set_clip_rect(window);
            app.ui(&mut full);
        },
        App::new(inbox, store.clone(), clock),
    );
    (h, store, to_app, fail_next_save, thread)
}

impl Desk {
    /// The first run: an empty data directory, nothing paired.
    fn first_run(size: Vec2, render: bool) -> Desk {
        let dir = tempfile::tempdir().unwrap();
        let (h, store, to_app, fail_next_save, thread) = start(dir.path(), size, render);
        let mut desk = Desk {
            h,
            store,
            to_app,
            fail_next_save,
            thread: Some(thread),
            size,
            dir,
        };
        desk.wait("the load", |app| app.phase == Phase::Ready);
        desk
    }

    /// What the first sync after pairing does: everything arrives.
    fn download(&mut self, events: &[(&str, &str, &str)]) {
        self.store.reset_feeds("epoch-1".into());
        for (lane, changes) in [
            (Lane::Core, core_rows(events)),
            (Lane::Directory, directory()),
            (Lane::Registrations, registrations()),
        ] {
            self.store.apply_page(Page {
                lane,
                changes,
                next_cursor: 1,
                epoch: "epoch-1".into(),
                lane_done: true,
            });
        }
        self.store.flush();
        // Everything the store sent is in the inbox by now; this goes in behind it.
        self.status(SyncStatus {
            last_error: Some("seeded".into()),
            ..status(Link::Offline)
        });
        self.wait("the downloaded rows", |app| {
            app.sync_status
                .as_ref()
                .is_some_and(|status| status.last_error.is_some())
        });
        assert_eq!(self.app().model.competitor_count(), 342);
    }

    /// The desk with its data downloaded, at the main screen (or the event list).
    fn new(size: Vec2, render: bool, events: &[(&str, &str, &str)]) -> Desk {
        let mut desk = Desk::first_run(size, render);
        desk.download(events);
        // The first run opened the pairing screen; the data came without it.
        desk.tap(strings::CONTINUE_OFFLINE);
        desk
    }

    /// What the sync thread reports.
    fn status(&mut self, status: SyncStatus) {
        self.to_app
            .send(Msg::Sync(SyncEvent::Status(status)))
            .unwrap();
        self.steps(2);
    }

    fn send(&mut self, message: Msg) {
        self.to_app.send(message).unwrap();
        self.steps(2);
    }

    /// Stops the app and starts it again on the same data directory.
    fn restart(&mut self) {
        self.stop();
        let (h, store, to_app, fail_next_save, thread) = start(self.dir.path(), self.size, false);
        (
            self.h,
            self.store,
            self.to_app,
            self.fail_next_save,
            self.thread,
        ) = (h, store, to_app, fail_next_save, Some(thread));
        self.wait("the load", |app| app.phase == Phase::Ready);
    }

    fn landscape() -> Desk {
        Desk::new(LANDSCAPE, false, &THREE_EVENTS)
    }

    fn app(&self) -> &App {
        self.h.state()
    }

    fn steps(&mut self, count: usize) {
        for _ in 0..count {
            self.h.step();
        }
    }

    /// Runs frames until `done`; the store thread answers in its own time.
    fn wait(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let started = Instant::now();
        loop {
            self.h.step();
            if done(self.h.state()) {
                // One more frame, so the screen shows the new state.
                return self.h.step();
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "timed out waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn tap(&mut self, label: &str) {
        self.h.get_by_label(label).click();
        self.steps(2);
    }

    /// Taps something in the panel's body that may be scrolled out of sight.
    fn scroll_and_tap(&mut self, label: &str) {
        self.h.get_by_label(label).scroll_to_me();
        self.steps(3);
        self.tap(label);
    }

    /// Scrolls the list with the wheel until the row `label` is on screen,
    /// and a little further so the whole row is.
    fn scroll_to(&mut self, label: &str) {
        self.h.event(Event::PointerMoved(egui::pos2(300.0, 400.0)));
        let wheel = |desk: &mut Desk, by: f32| {
            desk.h.event(Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -by),
                phase: TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            // The scroll is animated over a few frames.
            desk.steps(8);
        };
        for _ in 0..600 {
            if self.has(label) {
                return wheel(self, 120.0);
            }
            wheel(self, 300.0);
        }
        panic!("{label} is not in the list");
    }

    fn tap_at(&mut self, pos: Pos2) {
        self.h.event(touch(1, TouchPhase::Start, pos));
        self.h.event(touch(1, TouchPhase::End, pos));
        self.steps(2);
    }

    fn has(&self, label: &str) -> bool {
        self.h.query_all_by_label(label).next().is_some()
    }

    /// Types on the in-app keyboard, which must be open.
    fn type_on_keyboard(&mut self, text: &str) {
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        let regions = layout::regions(&LayoutInput {
            screen,
            keyboard_open: true,
            recents_expanded: true,
            row_height: layout::row_height(self.app().text_scale()),
            banner: 0.0,
        });
        let keys = keyboard::key_rects(regions.keyboard.expect("keyboard"), self.key_layout());
        self.type_on(&keys, text);
    }

    /// Landscape has the number pad beside the letters.
    fn key_layout(&self) -> KeyLayout {
        if layout::is_landscape(self.size) {
            KeyLayout::SearchWide
        } else {
            KeyLayout::Search
        }
    }

    /// Gives today's event `count` courses, named `1` to `count`.
    fn courses(&mut self, count: usize) {
        let course = |n: usize| {
            Change::Put(Row::Course(Course {
                id: format!("{TODAY}-c{n}"),
                event_id: TODAY.into(),
                name: n.to_string(),
                length_m: Some(1500 + 400 * n as u32),
                points: None,
                sort_order: n as i32,
            }))
        };
        self.store.apply_page(Page {
            lane: Lane::Core,
            changes: (7..=count).map(course).collect(),
            next_cursor: 2,
            epoch: "epoch-1".into(),
            lane_done: true,
        });
        self.wait("the courses", |app| app.model.courses().len() == count);
    }

    /// No label on the screen speaks of vouchers.
    fn says_nothing_of_vouchers(&self) -> bool {
        ["autšer", "AUTŠER"]
            .iter()
            .all(|word| self.h.query_all_by_label_contains(word).next().is_none())
    }

    /// Types on the pairing screen's keyboard.
    fn type_on_setup(&mut self, text: &str) {
        let screen = Rect::from_min_size(Pos2::ZERO, self.size);
        let keys = keyboard::key_rects(layout::setup_keyboard(screen), KeyLayout::Setup);
        self.type_on(&keys, text);
    }

    fn type_on(&mut self, keys: &[(Rect, KeyAction)], text: &str) {
        for letter in text.chars() {
            let key = keys
                .iter()
                .find(|(_, key)| *key == KeyAction::Char(letter))
                .expect("key")
                .0;
            self.tap_at(key.center());
        }
    }

    /// Types on the panel's number pad, which must be up.
    fn type_on_pad(&mut self, text: &str) {
        for digit in text.chars() {
            let pad = self
                .app()
                .panel
                .as_ref()
                .and_then(|panel| panel.pad_rect)
                .expect("the pad is up");
            let keys = keyboard::key_rects(pad, KeyLayout::Numpad);
            let key = keys
                .iter()
                .find(|(_, key)| *key == KeyAction::Char(digit))
                .expect("key")
                .0;
            self.tap_at(key.center());
        }
    }

    /// A hardware keyboard.
    fn type_on_hardware(&mut self, text: &str) {
        self.h.event(Event::Text(text.to_owned()));
        self.steps(2);
    }

    fn search(&mut self, text: &str) {
        self.tap(strings::SEARCH_PLACEHOLDER);
        self.type_on_keyboard(text);
    }

    fn save(&mut self) {
        let label = self.save_label();
        self.tap(&label);
        self.wait("the save", |app| app.panel.is_none());
    }

    fn save_label(&self) -> String {
        let node = self.h.get_by_label_contains(strings::SAVE);
        node.accesskit_node()
            .label()
            .expect("the Save button has a label")
    }

    fn registration(&self, competitor: &str) -> Option<&Registration> {
        self.app().model.registration(competitor)
    }

    /// The store's event log, as the sync thread reads it.
    fn log(&self) -> Vec<LocalEvent> {
        self.store.flush();
        let reader = SyncReader::open(self.dir.path()).unwrap();
        reader
            .events_after(0, 1000)
            .unwrap()
            .into_iter()
            .map(|envelope: Envelope| envelope.event)
            .collect()
    }

    fn stop(&mut self) {
        self.store.shutdown();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A sync report with nothing waiting and nothing wrong.
fn status(link: Link) -> SyncStatus {
    SyncStatus {
        link,
        pending: 0,
        last_ok_ms: None,
        last_error: None,
        download: None,
        blocker: None,
    }
}

fn course_of(registration: Option<&Registration>) -> Option<&str> {
    registration?.course_id.as_deref()
}

// ---------------------------------------------------------------------------
// Start and events

#[test]
fn todays_event_opens_by_itself() {
    let desk = Desk::landscape();
    assert_eq!(desk.app().screen, Screen::Main);
    assert_eq!(desk.app().model.selected_event().unwrap().id, TODAY);
    assert!(desk.has("Neljapäevak 12 · 19.12.2026"));
    // The default list: everyone in a group or registered today, and nobody else.
    assert!(desk.has("Aas Aino"));
    assert!(!desk.has("Õunapuu Ülle"));
    // The list is virtualised: over a hundred people in it, a screenful of row widgets.
    let rows = desk.h.query_all_by_role(egui::Role::Button).count();
    assert!((11..80).contains(&rows), "{rows} buttons on screen");
}

#[test]
fn two_events_today_ask_which() {
    let events = [
        (TODAY, "Neljapäevak 12", "2026-12-19"),
        ("ev-b", "Sprint", "2026-12-19"),
        (PAST, "Neljapäevak 11", "2026-12-12"),
    ];
    let mut desk = Desk::new(LANDSCAPE, false, &events);
    assert_eq!(desk.app().screen, Screen::Events);
    assert!(desk.app().model.selected_event().is_none());
    desk.tap("Sprint");
    assert_eq!(desk.app().screen, Screen::Main);
    assert_eq!(desk.app().model.selected_event().unwrap().id, "ev-b");
    desk.wait("the saved choice", |app| {
        app.settings.selected_event_id.as_deref() == Some("ev-b")
    });
}

#[test]
fn an_event_that_is_not_today_asks_once_then_the_header_stays_amber() {
    let mut desk = Desk::landscape();
    desk.tap("Neljapäevak 12 · 19.12.2026");
    assert_eq!(desk.app().screen, Screen::Events);
    desk.tap("Neljapäevak 11");
    let question = strings::wrong_date_confirm("12.12.2026");
    assert!(desk.has(&question), "the question is asked in place");
    assert_eq!(
        desk.app().model.selected_event().unwrap().id,
        TODAY,
        "nothing opened yet"
    );
    desk.tap(strings::OPEN_ANYWAY);
    assert_eq!(desk.app().screen, Screen::Main);
    let event = desk.app().model.selected_event().unwrap();
    assert_eq!(event.id, PAST);
    assert_ne!(
        event.date,
        desk.app().today,
        "which is what turns the header amber"
    );
    assert!(desk.has("Neljapäevak 11 · 12.12.2026"));

    // Saving does not ask again.
    desk.scroll_to("Kask Peeter");
    desk.tap("Kask Peeter");
    desk.tap("1");
    desk.save();
    assert_eq!(course_of(desk.registration(PEETER)), Some("ev-past-c1"));

    // One tap goes back to today's event.
    desk.tap(&strings::open_today_event("Neljapäevak 12"));
    assert_eq!(desk.app().model.selected_event().unwrap().id, TODAY);
    assert!(!desk.has(&strings::open_today_event("Neljapäevak 12")));
}

// ---------------------------------------------------------------------------
// Search

#[test]
fn typing_searches_and_clearing_returns_to_the_list_where_it_was() {
    let mut desk = Desk::landscape();
    // Scroll the default list away from its top first.
    desk.scroll_to("Saar Aino");
    assert!(desk.has("Saar Aino") && !desk.has("Aas Aino"));

    desk.search("TAM");
    assert_eq!(desk.app().query.text, "TAM");
    assert!(desk.app().keyboard_open);
    for found in ["Tamm Mari", "Tamm Jüri", "Tamme Eha"] {
        assert!(desk.has(found), "{found}");
    }
    assert!(!desk.has("Saar Aino"), "only matches are listed");

    // The whole directory is searched, not only the default list.
    desk.tap(strings::CLEAR_SEARCH);
    desk.search("ÕUNAP");
    assert!(desk.has("Õunapuu Ülle"));

    // ✕: the default list is back on the next frame, where it was.
    desk.h.get_by_label(strings::CLEAR_SEARCH).click();
    desk.h.step();
    assert!(desk.app().query.text.is_empty() && !desk.app().keyboard_open);
    assert!(desk.has("Saar Aino") && !desk.has("Aas Aino") && !desk.has("Õunapuu Ülle"));
}

#[test]
fn the_filter_chips_narrow_the_list_to_one_group() {
    let mut desk = Desk::landscape();
    assert!(desk.has("Aas Aino") && desk.has("Aas Andres"));
    desk.tap("TÜ");
    assert_eq!(desk.app().filter.as_deref(), Some(TU));
    assert!(
        desk.has("Aas Aino") && !desk.has("Aas Andres"),
        "members only"
    );
    desk.tap("Kool 21");
    assert!(desk.has("Tamm Jüri") && !desk.has("Aas Aino"));
    desk.tap(strings::ALL);
    assert!(desk.has("Aas Andres"));
}

#[test]
fn a_search_stays_inside_the_chosen_group() {
    for size in [LANDSCAPE, PORTRAIT] {
        let mut desk = Desk::new(size, false, &THREE_EVENTS);
        desk.search("TAM");
        assert!(desk.has("Tamm Mari") && desk.has("Tamm Jüri") && desk.has("Tamme Eha"));
        // The chips are still there while typing; one narrows the results.
        desk.tap("Kool 21");
        assert_eq!(desk.app().filter.as_deref(), Some(SCHOOL));
        assert_eq!(desk.app().query.text, "TAM");
        assert!(desk.app().keyboard_open, "typing goes on");
        assert!(desk.has("Tamm Jüri") && !desk.has("Tamm Mari") && !desk.has("Tamme Eha"));
        // Typing on searches the same group.
        desk.type_on_keyboard("M");
        assert!(desk.has("Tamm Jüri") && !desk.has("Tamm Mari"));

        // Someone outside the group is not found in it; one tap searches everyone.
        desk.tap(strings::CLEAR_SEARCH);
        assert_eq!(
            desk.app().filter.as_deref(),
            Some(SCHOOL),
            "the group stays"
        );
        desk.search("TAMM M");
        assert!(!desk.has("Tamm Mari") && !desk.has("Tamm Jüri"));
        desk.tap(strings::SEARCH_EVERYONE);
        assert_eq!(desk.app().filter, None);
        assert!(desk.has("Tamm Mari"));
    }
}

#[test]
fn the_list_ends_at_the_keyboard_and_the_si_button_is_clear_of_the_clear_button() {
    for size in [LANDSCAPE, PORTRAIT] {
        let mut desk = Desk::new(size, false, &THREE_EVENTS);
        desk.search("A");
        let regions = layout::regions(&LayoutInput {
            screen: Rect::from_min_size(Pos2::ZERO, size),
            keyboard_open: true,
            recents_expanded: true,
            row_height: layout::row_height(desk.app().text_scale()),
            banner: 0.0,
        });
        let keyboard = regions.keyboard.unwrap();
        assert_eq!(keyboard.width(), size.x, "the keyboard has the full width");
        // Every row on screen is whole: none runs under the keys or the strip.
        let rows: Vec<Rect> = (desk.h.query_all_by_role(egui::Role::Button))
            .map(|node| node.rect())
            .filter(|rect| rect.width() == size.x && rect.intersect(regions.list).height() > 0.5)
            .collect();
        assert!(rows.len() >= 5, "{} rows", rows.len());
        for row in rows {
            assert!(
                regions.list.contains_rect(row),
                "{row:?} in {:?}",
                regions.list
            );
        }

        let si = desk
            .h
            .get_by_label(&format!("{} –", strings::SI_READER))
            .rect();
        let new = desk.h.get_by_label(strings::NEW_SHORT).rect();
        let clear = desk.h.get_by_label(strings::CLEAR_SEARCH).rect();
        assert_eq!(si.size(), new.size(), "as big as + Uus");
        assert!(si.left() - clear.right() >= 24.0, "{clear:?} {si:?}");
    }
}

#[test]
fn the_list_ends_on_a_whole_row_above_the_recents_also_under_the_banner() {
    for size in [LANDSCAPE, PORTRAIT] {
        for banner in [false, true] {
            let mut desk = Desk::new(size, false, &THREE_EVENTS);
            if banner {
                // Another event than today's is open: the banner offers today's.
                desk.tap("Neljapäevak 12 · 19.12.2026");
                desk.tap("Neljapäevak 11");
                desk.tap(strings::OPEN_ANYWAY);
                assert!(desk.has(&strings::open_today_event("Neljapäevak 12")));
            }
            let strip = strings::recent_registrations(desk.app().model.registrations().len());
            // The strip with its four lines, as one line, and the keyboard up.
            for step in ["expanded", "collapsed", "keyboard"] {
                match step {
                    "collapsed" => desk.tap(&strip),
                    "keyboard" => desk.tap(strings::SEARCH_PLACEHOLDER),
                    _ => {}
                }
                desk.steps(2);
                let case = format!("{size:?} banner {banner} {step}");
                // What the list ends at: the strip, or in landscape the keys.
                let below = if step == "keyboard" && size == LANDSCAPE {
                    let regions = layout::regions(&LayoutInput {
                        screen: Rect::from_min_size(Pos2::ZERO, size),
                        keyboard_open: true,
                        recents_expanded: true,
                        row_height: layout::row_height(desk.app().text_scale()),
                        banner: if banner { layout::BANNER } else { 0.0 },
                    });
                    regions.keyboard.unwrap().top()
                } else {
                    desk.h.get_by_label(&strip).rect().top()
                };
                // The rows: full-width buttons above that line.
                let rows: Vec<Rect> = (desk.h.query_all_by_role(egui::Role::Button))
                    .map(|node| node.rect())
                    .filter(|rect| rect.width() == size.x && rect.top() < below - 0.5)
                    .collect();
                assert!(rows.len() >= 3, "{case}: {} rows", rows.len());
                let last = rows.iter().map(|row| row.bottom()).fold(0.0, f32::max);
                assert!(
                    (last - below).abs() < 0.5,
                    "{case}: the last row ends at {last}, the list at {below}"
                );
            }
        }
    }
}

#[test]
fn the_registered_mark_follows_the_first_name_in_one_column() {
    for size in [LANDSCAPE, PORTRAIT] {
        let mut desk = Desk::new(size, false, &THREE_EVENTS);
        let marks = |desk: &Desk| -> Vec<Rect> {
            (desk.h.query_all_by_label_contains("Registreeritud: "))
                .map(|node| node.rect())
                .collect()
        };
        let mut seen = marks(&desk);
        assert!(!seen.is_empty(), "a registered row is on the first screen");
        desk.scroll_to(LONG_NAME);
        seen.extend(marks(&desk));
        desk.scroll_to("Tamm Mari");
        seen.extend(marks(&desk));
        desk.search("KASK P");
        seen.extend(marks(&desk));
        assert!(seen.len() >= 3, "{} marks", seen.len());
        let x = seen[0].left();
        for mark in &seen {
            assert_eq!(mark.left(), x, "one column, in {size:?}");
            assert!(mark.right() <= size.x - 12.0, "{mark:?} in {size:?}");
        }
        // Next to the names, not across the screen from them.
        if size == LANDSCAPE {
            assert!(x < 0.65 * size.x, "the mark is at {x}");
        }
    }
}

#[test]
fn registering_takes_the_whole_screen_and_leaving_returns_to_the_list_as_it_was() {
    for size in [LANDSCAPE, PORTRAIT] {
        let mut desk = Desk::new(size, false, &THREE_EVENTS);
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        // A filter and a scroll position to come back to.
        desk.tap("TÜ");
        desk.scroll_to("Tamm Mari");
        assert!(!desk.has("Aas Aino"));
        desk.tap("Tamm Mari");
        for gone in [
            strings::SEARCH_PLACEHOLDER,
            strings::ALL,
            "Tamm Mari",
            "Aas Aino",
        ] {
            assert!(!desk.has(gone), "{gone} is not on the registration screen");
        }
        // Every field is there without scrolling, and nothing says "more below".
        for label in [
            "1",
            "5",
            strings::COURSE_UNDECIDED,
            "N35",
            strings::PAYMENT_CASH,
            strings::PAYMENT_STEBBY,
            strings::FIX_DATA,
            &format!("{} 2,00 €", strings::TO_PAY),
            strings::CANCEL,
            &desk.save_label(),
        ] {
            let rect = desk.h.get_by_label(label).rect();
            assert!(screen.contains_rect(rect), "{label} at {rect:?}");
        }
        assert!(!desk.has(strings::MORE_BELOW));
        desk.tap(strings::BACK);
        assert!(desk.app().panel.is_none());
        assert_eq!(desk.app().filter.as_deref(), Some(TU));
        assert!(desk.has("Tamm Mari") && !desk.has("Aas Aino"));

        // And the search with its text, still being typed.
        desk.tap(strings::ALL);
        desk.search("TAM");
        desk.tap("Tamm Jüri");
        assert!(!desk.has("Tamme Eha"));
        desk.tap(strings::CANCEL);
        assert_eq!(desk.app().query.text, "TAM");
        assert!(desk.app().keyboard_open && desk.has("Tamme Eha"));
    }
}

#[test]
fn every_registration_field_is_on_screen_without_scrolling() {
    for size in [LANDSCAPE, PORTRAIT] {
        let mut desk = Desk::new(size, false, &THREE_EVENTS);
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        let on_screen = |desk: &Desk, labels: &[&str]| {
            for label in labels {
                let rect = desk.h.get_by_label(label).rect();
                assert!(
                    screen.contains_rect(rect) && rect.area() > 0.0,
                    "{label} at {rect:?} in {size:?}"
                );
            }
            assert!(!desk.has(strings::MORE_BELOW), "nothing is below the fold");
        };
        let fields = [
            // Courses, competition groups, payment methods, the payment groups.
            "1",
            "5",
            strings::COURSE_UNDECIDED,
            "M40",
            "Vaba",
            strings::PAYMENT_CASH,
            strings::PAYMENT_TRANSFER,
            strings::PAYMENT_DEBT,
            strings::PAYMENT_OTHER,
            strings::PAYMENT_STEBBY,
            strings::NO_PAYMENT_GROUP,
            "TÜ",
            "Kool 21",
            strings::FIX_DATA,
            strings::CANCEL,
        ];
        // New: a voucher pays for Tamm Jüri.
        desk.search("TAMM J");
        desk.tap("Tamm Jüri");
        on_screen(&desk, &fields);
        on_screen(
            &desk,
            &[&format!("{} 0,00 €", strings::TO_PAY), &desk.save_label()],
        );
        desk.tap("4");
        desk.save();

        // Editing: the same, and the way to remove the registration.
        desk.tap("Tamm Jüri");
        on_screen(&desk, &fields[..13]);
        on_screen(&desk, &[strings::REMOVE_REGISTRATION, strings::FIX_DATA]);
        // The number pad takes its room from the empty part, not from the fields.
        desk.tap(&format!("{} 0,00 €", strings::TO_PAY));
        assert!(desk.app().panel.as_ref().unwrap().pad_rect.is_some());
        on_screen(&desk, &fields[..13]);
        on_screen(&desk, &[strings::REMOVE_REGISTRATION]);
    }
}

#[test]
fn fields_that_do_not_fit_say_that_there_are_more_below() {
    // A new competitor in portrait, the number pad up for the birth year:
    // the payment method is below the fold.
    let mut desk = Desk::new(PORTRAIT, false, &THREE_EVENTS);
    desk.tap(strings::NEW_SHORT);
    desk.tap("90002");
    desk.tap(strings::MALE);
    let pad = desk.app().panel.as_ref().unwrap().pad_rect.unwrap();
    let below =
        |desk: &Desk| desk.h.get_by_label(strings::PAYMENT_STEBBY).rect().bottom() > pad.top();
    assert!(below(&desk) && desk.has(strings::MORE_BELOW));
    // The cue scrolls there, and goes away at the end.
    for _ in 0..6 {
        if !desk.has(strings::MORE_BELOW) {
            break;
        }
        desk.tap(strings::MORE_BELOW);
        desk.steps(8);
    }
    assert!(!below(&desk) && !desk.has(strings::MORE_BELOW));

    // Landscape shows the same form whole.
    let mut desk = Desk::landscape();
    desk.tap(strings::NEW_SHORT);
    desk.tap("90002");
    desk.tap(strings::MALE);
    assert!(!desk.has(strings::MORE_BELOW));
    let screen = Rect::from_min_size(Pos2::ZERO, LANDSCAPE);
    for label in [strings::BIRTH_YEAR, "5", "M21", strings::PAYMENT_STEBBY] {
        let rect = desk.h.get_by_label(label).rect();
        assert!(screen.contains_rect(rect), "{label} at {rect:?}");
    }
}

#[test]
fn a_hardware_keyboard_types_into_the_search_without_the_in_app_keyboard() {
    let mut desk = Desk::landscape();
    desk.type_on_hardware("tamm m");
    assert_eq!(desk.app().query.text, "tamm m");
    assert!(!desk.app().keyboard_open);
    assert!(desk.has("Tamm Mari") && !desk.has("Tamm Jüri"));
    desk.h.key_press(egui::Key::Enter);
    desk.steps(3);
    assert_eq!(
        desk.app().panel.as_ref().unwrap().draft.competitor_id(),
        MARI,
        "Enter opens the first result"
    );
    desk.h.key_press(egui::Key::Escape);
    desk.steps(3);
    assert!(desk.app().panel.is_none());
    desk.h.key_press(egui::Key::Escape);
    desk.steps(3);
    assert!(desk.app().query.text.is_empty());
}

#[test]
fn the_system_keyboard_setting_keeps_the_in_app_keyboard_away() {
    let mut desk = Desk::landscape();
    desk.store
        .set_setting(Setting::Keyboard(KeyboardMode::System));
    desk.wait("the setting", |app| {
        app.settings.keyboard == KeyboardMode::System
    });
    desk.tap(strings::SEARCH_PLACEHOLDER);
    assert!(desk.app().keyboard_open, "the field is active");
    // No keyboard took room from the list: its last rows are still there.
    assert!(
        desk.has(strings::ALL),
        "browse mode stays until something is typed"
    );
}

// ---------------------------------------------------------------------------
// Registering

#[test]
fn registering_someone_found_by_search() {
    let mut desk = Desk::landscape();
    let (id, name) = bulk(NOBODY);
    desk.search("LILL");
    desk.tap(&name);
    assert!(
        desk.app().panel.is_some() && !desk.app().keyboard_open,
        "the panel opens, the keyboard goes"
    );

    // Save without a course says what is missing and saves nothing.
    desk.tap(&strings::save_with_amount(&strings::eur(800)));
    desk.steps(3);
    assert!(desk.app().panel.is_some() && desk.registration(&id).is_none());

    desk.tap("3");
    desk.save();
    let saved = desk.registration(&id).expect("registered");
    assert_eq!(
        (
            saved.course_id.as_deref(),
            saved.paid_cents,
            saved.payment_method
        ),
        (Some("ev-today-c3"), 800, PaymentMethod::Cash)
    );
    assert!(saved.seq > 0, "written by a local event");
    // The row has its pill (drawn from this), recents and totals moved.
    let row = desk
        .app()
        .model
        .row(desk.app().model.idx_of(&id).unwrap())
        .unwrap();
    assert_eq!(row.course_name, Some("3"));
    assert_eq!(
        desk.app().model.registrations()[0].competitor_id,
        id,
        "newest first"
    );
    assert!(desk.has(&format!("{name} · 3")), "the recents line");
    assert_eq!(
        desk.app().model.totals()[0],
        1600,
        "this one and Kask Peeter"
    );
    assert_eq!(
        desk.app().toast.as_ref().unwrap().message,
        strings::toast_saved(&name, "3", &strings::eur(800))
    );
    // The search text stays, selected.
    assert_eq!(
        (desk.app().query.text.as_str(), desk.app().query.stale),
        ("LILL", true)
    );
    assert!(
        desk.has(&name),
        "the result list is still there for the rest of the family"
    );

    let log = desk.log();
    assert!(
        matches!(log.last(), Some(LocalEvent::RegistrationSaved { competitor_id, course_id: Some(course), paid_cents: 800, .. })
            if *competitor_id == id && course == "ev-today-c3"),
        "{log:?}"
    );
}

#[test]
fn a_group_member_pays_the_group_price_and_the_amount_can_be_typed() {
    let mut desk = Desk::landscape();
    desk.scroll_to("Tamm Mari");
    desk.tap("Tamm Mari");
    // Covered by TÜ: "Muu" is preselected and 2,00 is left to pay.
    assert_eq!(
        desk.save_label(),
        strings::save_with_amount(&strings::eur(200))
    );
    desk.tap("2");

    // Another amount, on the number pad.
    desk.tap(&format!("{} 2,00 €", strings::TO_PAY));
    desk.type_on_pad("3,5");
    assert_eq!(
        desk.save_label(),
        strings::save_with_amount(&strings::eur(350))
    );
    desk.tap(&strings::reset_amount(&strings::eur(200)));
    assert_eq!(
        desk.save_label(),
        strings::save_with_amount(&strings::eur(200))
    );
    desk.tap(&format!("{} 2,00 €", strings::TO_PAY));
    desk.type_on_pad("1");
    desk.save();

    let saved = desk.registration(MARI).unwrap();
    assert_eq!(
        (saved.paid_cents, saved.price_cents, saved.payment_method),
        (100, 800, PaymentMethod::Other)
    );
    assert_eq!(saved.paying_group_id.as_deref(), Some(TU));
}

#[test]
fn a_voucher_pays_and_is_gone_for_the_next_event() {
    let mut desk = Desk::landscape();
    desk.scroll_to("Tamm Jüri");
    desk.tap("Tamm Jüri");
    assert!(desk.says_nothing_of_vouchers());
    assert_eq!(
        desk.save_label(),
        strings::save_with_amount(&strings::eur(0))
    );
    desk.tap("4");
    desk.save();
    let saved = desk.registration(JYRI).unwrap();
    assert_eq!(
        (
            saved.paid_cents,
            saved.paying_group_id.as_deref(),
            saved.voucher_id.as_deref()
        ),
        (0, Some(SCHOOL), Some("v1"))
    );

    // At the next event the spent voucher is not offered again.
    desk.tap("Neljapäevak 12 · 19.12.2026");
    desk.tap("Neljapäevak 13");
    desk.tap(strings::OPEN_ANYWAY);
    desk.scroll_to("Tamm Jüri");
    desk.tap("Tamm Jüri");
    assert!(desk.says_nothing_of_vouchers());
    desk.tap("1");
    desk.save();
    assert_eq!(
        desk.registration(JYRI).unwrap().voucher_id.as_deref(),
        Some("v2")
    );

    // With none left the group no longer covers him: full price, in cash.
    desk.tap("Neljapäevak 13 · 26.12.2026");
    desk.tap("Neljapäevak 11");
    desk.tap(strings::OPEN_ANYWAY);
    desk.search("TAMM J");
    desk.tap("Tamm Jüri");
    assert_eq!(
        desk.save_label(),
        strings::save_with_amount(&strings::eur(800))
    );
    // Picked by hand it is recorded as paid by the group without a voucher.
    desk.tap("1");
    desk.scroll_and_tap("Kool 21");
    assert!(desk.says_nothing_of_vouchers());
    desk.save();
    let saved = desk.registration(JYRI).unwrap();
    assert_eq!(
        (
            saved.paying_group_id.as_deref(),
            saved.voucher_id.as_deref(),
            saved.paid_cents
        ),
        (Some(SCHOOL), None, 0)
    );
}

#[test]
fn a_payment_group_is_assigned_on_the_spot() {
    for size in [LANDSCAPE, PORTRAIT] {
        let mut desk = Desk::new(size, false, &THREE_EVENTS);
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        // Mari is in TÜ; she says the school pays today. Every group is there to pick.
        desk.search("TAMM M");
        desk.tap("Tamm Mari");
        for label in [strings::NO_PAYMENT_GROUP, "TÜ", "Kool 21"] {
            let rect = desk.h.get_by_label(label).rect();
            assert!(screen.contains_rect(rect), "{label} at {rect:?}");
        }
        assert!(!desk.has("Varem käinud"), "an automatic group never pays");
        assert_eq!(
            desk.save_label(),
            strings::save_with_amount(&strings::eur(200))
        );
        desk.tap("2");
        desk.tap("Kool 21");
        assert_eq!(
            desk.save_label(),
            strings::save_with_amount(&strings::eur(0))
        );
        assert!(desk.says_nothing_of_vouchers());
        desk.save();
        let saved = desk.registration(MARI).unwrap();
        assert_eq!(
            (
                saved.paying_group_id.as_deref(),
                saved.payment_method,
                saved.paid_cents,
                saved.voucher_id.as_deref()
            ),
            (Some(SCHOOL), PaymentMethod::Other, 0, None)
        );

        // In no group at all, paying cash: one tap on TÜ makes it "Muu" at the group's price.
        let (id, name) = bulk(NOBODY);
        desk.search("LILL AN");
        desk.tap(&name);
        desk.tap("1");
        desk.tap("TÜ");
        assert!(desk.has(strings::ADD_TO_GROUP_HINT));
        desk.save();
        let saved = desk.registration(&id).unwrap();
        assert_eq!(
            (
                saved.paying_group_id.as_deref(),
                saved.payment_method,
                saved.paid_cents
            ),
            (Some(TU), PaymentMethod::Other, 200)
        );
        assert!(desk.log().iter().any(|event| matches!(event,
            LocalEvent::GroupMemberAdded { payment_group_id, competitor_id }
                if payment_group_id == TU && *competitor_id == id)));

        // And back to no group: cash, the full price.
        desk.tap(&name);
        desk.tap(strings::NO_PAYMENT_GROUP);
        assert_eq!(
            desk.save_label(),
            strings::save_with_amount(&strings::eur(800))
        );
        desk.save();
        let saved = desk.registration(&id).unwrap();
        assert_eq!(
            (saved.paying_group_id.as_deref(), saved.payment_method),
            (None, PaymentMethod::Cash)
        );
    }
}

#[test]
fn nothing_on_the_tablet_speaks_of_vouchers() {
    // Not a label, and not a text that is only painted: the strings are gone.
    let strings = include_str!("../../src/strings.rs").to_lowercase();
    assert!(!strings.contains("vautš") && !strings.contains("voucher"));
}

#[test]
fn twelve_and_twenty_courses_fit_the_screen() {
    for size in [LANDSCAPE, PORTRAIT] {
        for count in [12, 20] {
            let mut desk = Desk::new(size, false, &THREE_EVENTS);
            desk.courses(count);
            desk.search("TAMM M");
            desk.tap("Tamm Mari");
            desk.steps(4);
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            let mut buttons: Vec<Rect> = Vec::new();
            let labels = (1..=count).map(|n| n.to_string());
            for label in labels.chain([strings::COURSE_UNDECIDED.to_owned()]) {
                let rect = desk.h.get_by_label(&label).rect();
                assert!(
                    screen.contains_rect(rect),
                    "{count} courses in {size:?}: {label} at {rect:?}"
                );
                assert!(
                    rect.height() >= 56.0 && rect.width() >= 56.0,
                    "{count} courses in {size:?}: {label} is {:?}",
                    rect.size()
                );
                assert!(
                    buttons.iter().all(|other| !other.intersects(rect)),
                    "{label} overlaps"
                );
                buttons.push(rect);
            }
            // No button is alone on the last row.
            let last = buttons.iter().map(|rect| rect.top()).fold(0.0, f32::max);
            let on_last = buttons.iter().filter(|rect| rect.top() == last).count();
            assert!(on_last > 1, "{count} courses in {size:?}: a lone last button");
            assert!(
                !desk.has(strings::MORE_BELOW),
                "{count} courses in {size:?} need no scrolling"
            );
            // The rest of the form is still there, and the last course can be taken.
            for label in ["Vaba", strings::PAYMENT_CASH, "TÜ"] {
                assert!(screen.contains_rect(desk.h.get_by_label(label).rect()));
            }
            desk.tap(&count.to_string());
            desk.save();
            assert_eq!(
                course_of(desk.registration(MARI)),
                Some(format!("{TODAY}-c{count}").as_str())
            );
        }
    }
}

#[test]
fn the_search_reads_s_and_z_as_their_carons_and_forgives_a_typing_error() {
    let mut desk = Desk::new(PORTRAIT, false, &THREE_EVENTS);
    // There are no Š and Ž keys: S and Z find them.
    desk.search("SMIDT A");
    assert!(desk.has("Šmidt Aino") && desk.has("Šmidt Andres"));
    desk.tap(strings::CLEAR_SEARCH);
    desk.search("ZUKOV E");
    assert!(desk.has("Žukov Eha") && desk.has("Žukov Enn"));
    desk.tap(strings::CLEAR_SEARCH);
    // One letter off, and nothing else to show: the nearest names.
    desk.search("TERMOMETER");
    assert!(desk.has(LONG_NAME));
}

#[test]
fn the_landscape_keyboard_has_a_number_pad() {
    let mut desk = Desk::landscape();
    desk.search("10234");
    assert_eq!(desk.app().query.text, "10234");
    assert!(desk.has("Tamm Mari"));
    // The pad's own backspace: the last of the two on the keyboard.
    let regions = layout::regions(&LayoutInput {
        screen: Rect::from_min_size(Pos2::ZERO, LANDSCAPE),
        keyboard_open: true,
        recents_expanded: true,
        row_height: layout::row_height(desk.app().text_scale()),
        banner: 0.0,
    });
    let keys = keyboard::key_rects(regions.keyboard.unwrap(), KeyLayout::SearchWide);
    let backspaces: Vec<Rect> = (keys.iter())
        .filter(|(_, key)| *key == KeyAction::Backspace)
        .map(|(rect, _)| *rect)
        .collect();
    let digit = |c: char| {
        keys.iter()
            .find(|(_, key)| *key == KeyAction::Char(c))
            .unwrap()
            .0
    };
    assert!(backspaces[1].left() > digit('0').right() && backspaces[1].top() > digit('9').top());
    desk.tap_at(backspaces[1].center());
    assert_eq!(desk.app().query.text, "1023");
    // Letters and digits in one go, without a digit row above the letters.
    desk.tap(strings::CLEAR_SEARCH);
    desk.search("TAMM");
    desk.type_on_keyboard("-");
    assert_eq!(desk.app().query.text, "TAMM-");
    assert!(
        digit('1').left()
            > keys
                .iter()
                .find(|(_, key)| *key == KeyAction::Char('Õ'))
                .unwrap()
                .0
                .right()
    );
}

#[test]
fn the_longest_name_has_a_row_like_any_other() {
    for size in [LANDSCAPE, PORTRAIT] {
        let mut desk = Desk::new(size, false, &THREE_EVENTS);
        desk.scroll_to(LONG_NAME);
        let long = desk.h.get_by_label(LONG_NAME).rect();
        let other = desk.h.get_by_label("Eller Aino").rect();
        assert_eq!(long.size(), other.size());
        desk.tap(LONG_NAME);
        assert_eq!(open_competitor(&desk), Some(LONG));
    }
}

#[test]
fn stebby_collects_nothing() {
    let mut desk = Desk::landscape();
    let (id, name) = bulk(NOBODY);
    desk.search("LILL AN");
    desk.tap(&name);
    desk.tap("1");
    desk.tap(strings::PAYMENT_STEBBY);
    assert_eq!(
        desk.save_label(),
        strings::save_with_amount(&strings::eur(0))
    );
    desk.save();
    let saved = desk.registration(&id).unwrap();
    assert_eq!(
        (saved.paid_cents, saved.price_cents, saved.payment_method),
        (0, 800, PaymentMethod::Stebby)
    );
}

#[test]
fn a_map_preference_locks_the_course() {
    let mut desk = Desk::landscape();
    desk.search("ÕUNAP");
    desk.tap("Õunapuu Ülle");
    assert!(desk.has(strings::COURSE_LOCKED));
    // Another course cannot be chosen...
    desk.tap("1");
    // ...but the competition group still can.
    desk.tap("N21");
    desk.save();
    let saved = desk.registration(YLLE).unwrap();
    assert_eq!(
        (
            saved.course_id.as_deref(),
            saved.competition_group_id.as_str()
        ),
        (Some("ev-today-c3"), "cg-n21")
    );
}

// ---------------------------------------------------------------------------
// Undo, change, remove

#[test]
fn undo_cancels_a_new_registration_and_restores_a_changed_one() {
    let mut desk = Desk::landscape();
    let (id, name) = bulk(NOBODY);
    desk.search("LILL AN");
    desk.tap(&name);
    desk.tap("1");
    desk.save();
    assert!(desk.registration(&id).is_some());
    desk.tap(strings::UNDO);
    desk.wait("the undo", |app| {
        app.model.registration(&bulk(NOBODY).0).is_none()
    });
    assert!(desk.app().toast.is_none());
    assert!(
        matches!(desk.log().last(), Some(LocalEvent::RegistrationCancelled { competitor_id, .. }) if *competitor_id == id)
    );

    // A change: Kask Peeter from course 2 to 4, and back.
    desk.tap(strings::CLEAR_SEARCH);
    desk.scroll_to("Kask Peeter");
    desk.tap("Kask Peeter");
    assert!(
        desk.has(strings::REMOVE_REGISTRATION),
        "an existing registration can be removed"
    );
    desk.tap("4");
    desk.save();
    assert_eq!(course_of(desk.registration(PEETER)), Some("ev-today-c4"));
    desk.tap(strings::UNDO);
    desk.wait("the undo", |app| {
        course_of(app.model.registration(PEETER)) == Some("ev-today-c2")
    });
    assert_eq!(desk.registration(PEETER).unwrap().paid_cents, 800);
}

#[test]
fn removing_a_registration_and_taking_that_back() {
    let mut desk = Desk::landscape();
    desk.scroll_to("Kask Peeter");
    desk.tap("Kask Peeter");
    desk.scroll_and_tap(strings::REMOVE_REGISTRATION);
    desk.wait("the removal", |app| app.panel.is_none());
    assert!(desk.registration(PEETER).is_none());
    assert_eq!(
        desk.app().toast.as_ref().unwrap().message,
        strings::toast_removed("Kask Peeter")
    );
    assert!(
        matches!(desk.log().last(), Some(LocalEvent::RegistrationCancelled { competitor_id, .. }) if competitor_id == PEETER)
    );

    desk.tap(strings::UNDO);
    desk.wait("the undo", |app| app.model.registration(PEETER).is_some());
    assert_eq!(course_of(desk.registration(PEETER)), Some("ev-today-c2"));
}

// ---------------------------------------------------------------------------
// New competitor, corrections

#[test]
fn a_new_competitor_takes_a_reserved_code() {
    let mut desk = Desk::landscape();
    desk.tap(strings::NEW_SHORT);
    assert!(
        desk.has("90001") && !desk.has("90000"),
        "only unclaimed codes are offered"
    );
    // Nothing chosen yet: Save says a code is needed.
    let label = desk.save_label();
    desk.tap(&label);
    assert!(desk.app().panel.is_some());

    desk.tap("90001");
    desk.tap(strings::FEMALE);
    // The birth-year pad opened by itself; four digits close it.
    desk.type_on_pad("2013");
    assert!(desk.app().panel.as_ref().unwrap().pad_rect.is_none());
    desk.tap("1");
    // A girl born in 2013 lands in MN14, which costs 4,00.
    assert_eq!(
        desk.save_label(),
        strings::save_with_amount(&strings::eur(400))
    );
    desk.save();

    let model = &desk.app().model;
    assert!(model.competitor("90001").is_some());
    assert_eq!(
        model.effective("90001"),
        (Some(Gender::Female), Some(Birth::Year(2013)))
    );
    assert_eq!(
        model.registration("90001").unwrap().competition_group_id,
        "cg-mn14"
    );
    assert!(!model.free_codes().contains(&"90001"));
    let log = desk.log();
    let [.., added, saved] = log.as_slice() else {
        panic!("{log:?}")
    };
    assert_eq!(
        *added,
        LocalEvent::CompetitorAdded {
            competitor_id: "90001".into(),
            birth_year: Some(2013),
            gender: Some(Gender::Female),
            reserved: true
        }
    );
    assert!(
        matches!(saved, LocalEvent::RegistrationSaved { competitor_id, .. } if competitor_id == "90001")
    );
}

#[test]
fn a_typed_code_that_is_taken_opens_that_person() {
    let mut desk = Desk::landscape();
    // A search by number that finds nobody offers to add that code.
    desk.type_on_hardware("77001");
    desk.tap(&strings::add_with_code("77001"));
    assert_eq!(
        desk.app().panel.as_ref().unwrap().draft.competitor_id(),
        "77001"
    );

    desk.tap(strings::MANUAL_EOL);
    for _ in 0..5 {
        desk.h.key_press(egui::Key::Backspace);
    }
    desk.steps(12);
    desk.type_on_pad(MARI);
    assert!(desk.has(strings::OPEN_COMPETITOR));
    desk.tap(strings::OPEN_COMPETITOR);
    let panel = desk.app().panel.as_ref().unwrap();
    assert_eq!(panel.draft.competitor_id(), MARI);
    assert!(!panel.draft.view(&desk.app().model).is_new);
}

#[test]
fn missing_data_is_corrected_in_the_panel() {
    let mut desk = Desk::landscape();
    desk.search("SEPP");
    desk.tap("Sepp Karl");
    // Nothing is known about him: the correction block is open from the start.
    desk.tap(strings::MALE);
    desk.tap(strings::DOB);
    desk.type_on_pad("31021980");
    assert!(
        desk.app().panel.as_ref().unwrap().pad_rect.is_some(),
        "31 February is not a date"
    );
    for _ in 0..8 {
        desk.h.key_press(egui::Key::Backspace);
    }
    desk.steps(18);
    desk.type_on_pad("15031980");
    assert!(desk.app().panel.as_ref().unwrap().pad_rect.is_none());
    desk.tap("5");
    desk.save();

    let born = Birth::Date("1980-03-15".parse().unwrap());
    assert_eq!(
        desk.app().model.effective(KARL),
        (Some(Gender::Male), Some(born))
    );
    assert_eq!(
        desk.registration(KARL).unwrap().competition_group_id,
        "cg-m40"
    );
    let log = desk.log();
    let [.., corrected, _saved] = log.as_slice() else {
        panic!("{log:?}")
    };
    assert_eq!(
        *corrected,
        LocalEvent::CompetitorCorrected {
            competitor_id: KARL.into(),
            gender: Some(Gender::Male),
            birth: Some(born)
        }
    );
}

// ---------------------------------------------------------------------------
// Failure, restart, sync

#[test]
fn a_failed_save_keeps_the_panel_open_and_says_not_saved() {
    let mut desk = Desk::landscape();
    let (id, name) = bulk(NOBODY);
    desk.search("LILL AN");
    desk.tap(&name);
    desk.tap("2");
    desk.fail_next_save.store(true, Ordering::SeqCst);
    let label = desk.save_label();
    desk.tap(&label);
    desk.wait("the failure", |app| {
        app.panel
            .as_ref()
            .is_some_and(|panel| panel.failed.is_some())
    });
    let panel = desk.app().panel.as_ref().unwrap();
    assert_eq!(
        (panel.saving, panel.failed.as_deref()),
        (None, Some("disk full"))
    );
    assert!(desk.app().toast.is_none(), "nothing claims it was saved");

    // Trying again works.
    desk.save();
    assert_eq!(course_of(desk.registration(&id)), Some("ev-today-c2"));
    assert!(desk.app().toast.is_some());
}

#[test]
fn a_restart_finds_everything_that_was_saved() {
    let mut desk = Desk::landscape();
    desk.scroll_to("Tamm Mari");
    desk.tap("Tamm Mari");
    desk.tap("5");
    desk.save();
    desk.restart();
    assert_eq!(
        desk.app().screen,
        Screen::Main,
        "today's event opens by itself again"
    );
    assert_eq!(course_of(desk.registration(MARI)), Some("ev-today-c5"));
    assert!(desk.has("Tamm Mari · 5"));
}

#[test]
fn the_sync_chip_follows_the_sync_thread() {
    let mut desk = Desk::landscape();
    assert!(
        desk.has(strings::SYNC_OFFLINE),
        "nothing heard from sync yet"
    );
    desk.status(SyncStatus {
        pending: 2,
        ..status(Link::Offline)
    });
    assert!(desk.has(&format!(
        "{} · {}",
        strings::SYNC_OFFLINE,
        strings::pending_count(2)
    )));
    desk.status(SyncStatus {
        last_ok_ms: Some(NOW_MS - 60_000),
        ..status(Link::Online)
    });
    assert!(desk.has("14:31"));
}

// ---------------------------------------------------------------------------
// Screenshots: look at them in target/ui/shots/app_*.png

fn synced(desk: &mut Desk) {
    desk.status(SyncStatus {
        last_ok_ms: Some(NOW_MS),
        ..status(Link::Online)
    });
}

fn shots(size: Vec2, suffix: &str) {
    let mut desk = Desk::new(size, true, &THREE_EVENTS);
    synced(&mut desk);
    shot(&mut desk.h, &format!("app_main_{suffix}.png"));

    desk.search("TAM");
    shot(&mut desk.h, &format!("app_search_{suffix}.png"));

    // A voucher payer, "Muu" preselected.
    desk.tap("Tamm Jüri");
    desk.tap("4");
    shot(&mut desk.h, &format!("app_panel_{suffix}.png"));
    desk.save();
    shot(&mut desk.h, &format!("app_saved_{suffix}.png"));

    // An existing registration, the amount being typed.
    desk.tap("Tamm Jüri");
    desk.tap(&format!("{} 0,00 €", strings::TO_PAY));
    desk.type_on_pad("2,5");
    shot(&mut desk.h, &format!("app_panel_edit_{suffix}.png"));
    desk.tap(strings::CANCEL);

    desk.tap(strings::CLEAR_SEARCH);
    desk.tap(strings::NEW_SHORT);
    desk.tap("90002");
    desk.tap(strings::MALE);
    shot(&mut desk.h, &format!("app_new_{suffix}.png"));
    desk.tap(strings::CANCEL);

    // Missing data: the correction block is open.
    desk.search("SEPP");
    desk.tap("Sepp Karl");
    shot(&mut desk.h, &format!("app_fix_{suffix}.png"));
    desk.tap(strings::CANCEL);
    desk.tap(strings::CLEAR_SEARCH);

    desk.tap("Neljapäevak 12 · 19.12.2026");
    desk.tap("Neljapäevak 11");
    shot(&mut desk.h, &format!("app_events_{suffix}.png"));
    desk.tap(strings::OPEN_ANYWAY);
    shot(&mut desk.h, &format!("app_banner_{suffix}.png"));
    desk.tap(strings::SEARCH_PLACEHOLDER);
    shot(&mut desk.h, &format!("app_banner_keyboard_{suffix}.png"));
    desk.h.key_press(egui::Key::Escape);
    desk.steps(2);
    desk.scroll_to("Kask Peeter");
    desk.tap("Kask Peeter");
    shot(&mut desk.h, &format!("app_wrong_date_{suffix}.png"));
}

/// The third feedback round: many courses, a payment group picked on the
/// spot, the waterproof map, the longest name.
fn shots_round_3(size: Vec2, suffix: &str) {
    let mut desk = Desk::new(size, true, &THREE_EVENTS);
    synced(&mut desk);
    desk.scroll_to(LONG_NAME);
    shot(&mut desk.h, &format!("app_long_name_{suffix}.png"));
    desk.search("SMI");
    shot(&mut desk.h, &format!("app_search_caron_{suffix}.png"));
    desk.tap(strings::CLEAR_SEARCH);

    // The waterproof map.
    desk.search("ÕUNAP");
    desk.tap("Õunapuu Ülle");
    shot(&mut desk.h, &format!("app_waterproof_{suffix}.png"));
    desk.save();
    desk.tap(strings::CLEAR_SEARCH);

    // An edit, with another payment group picked on the spot.
    desk.search("TAMM M");
    desk.tap("Tamm Mari");
    desk.tap("2");
    desk.save();
    desk.tap("Tamm Mari");
    desk.tap("Kool 21");
    shot(&mut desk.h, &format!("app_group_on_the_spot_{suffix}.png"));
    desk.tap(strings::CANCEL);
    desk.tap(strings::CLEAR_SEARCH);

    desk.search("TAMM J");
    for count in [12, 20] {
        desk.courses(count);
        desk.tap("Tamm Jüri");
        shot(&mut desk.h, &format!("app_courses_{count}_{suffix}.png"));
        desk.tap(strings::CANCEL);
    }
}

#[test]
fn shots_app_round_3() {
    let _gpu = gpu();
    shots_round_3(LANDSCAPE, "landscape");
    shots_round_3(PORTRAIT, "portrait");
    // The largest text in portrait: the longest name wraps, every row grows with it.
    let mut desk = Desk::new(PORTRAIT, true, &THREE_EVENTS);
    desk.store.set_setting(Setting::TextScalePercent(167));
    desk.wait("the setting", |app| app.settings.text_scale_percent == 167);
    desk.scroll_to(LONG_NAME);
    shot(&mut desk.h, "app_long_name_scale_2_5_portrait.png");
}

#[test]
fn shots_app_landscape() {
    let _gpu = gpu();
    shots(LANDSCAPE, "landscape");
}

#[test]
fn shots_app_portrait() {
    let _gpu = gpu();
    shots(PORTRAIT, "portrait");
}

#[test]
fn shots_app_text_scales() {
    let _gpu = gpu();
    // The setting is a percentage of the normal 1.5: the kit's 1.0, 2.0 and 2.5.
    for (percent, scale) in [(67, "1_0"), (133, "2_0"), (167, "2_5")] {
        for (size, suffix) in [(LANDSCAPE, "landscape"), (PORTRAIT, "portrait")] {
            let mut desk = Desk::new(size, true, &THREE_EVENTS);
            synced(&mut desk);
            desk.store.set_setting(Setting::TextScalePercent(percent));
            desk.wait("the setting", |app| {
                app.settings.text_scale_percent == percent
            });
            shot(&mut desk.h, &format!("app_scale_{scale}_main_{suffix}.png"));
            desk.search("TAM");
            shot(
                &mut desk.h,
                &format!("app_scale_{scale}_search_{suffix}.png"),
            );
            desk.tap("Tamm Mari");
            shot(
                &mut desk.h,
                &format!("app_scale_{scale}_panel_{suffix}.png"),
            );
        }
    }
}

#[test]
fn shots_app_states() {
    let _gpu = gpu();
    // No events at all, and the failed save.
    let mut desk = Desk::new(LANDSCAPE, true, &[]);
    shot(&mut desk.h, "app_no_events_landscape.png");
    drop(desk);

    let mut desk = Desk::new(LANDSCAPE, true, &THREE_EVENTS);
    desk.scroll_to("Tamm Mari");
    desk.tap("Tamm Mari");
    desk.tap("2");
    desk.fail_next_save.store(true, Ordering::SeqCst);
    let label = desk.save_label();
    desk.tap(&label);
    desk.wait("the failure", |app| {
        app.panel
            .as_ref()
            .is_some_and(|panel| panel.failed.is_some())
    });
    shot(&mut desk.h, "app_not_saved_landscape.png");
    desk.tap(strings::CANCEL);

    // A map preference: the course is locked.
    desk.search("ÕUNAP");
    desk.tap("Õunapuu Ülle");
    shot(&mut desk.h, "app_locked_course_landscape.png");
    desk.tap(strings::CANCEL);
    desk.tap(strings::CLEAR_SEARCH);

    // In no group, "Muu": the paying group is picked by hand; Save without a course.
    desk.search("LILL AN");
    desk.tap(&bulk(NOBODY).1);
    desk.tap(strings::PAYMENT_OTHER);
    desk.scroll_and_tap("Kool 21");
    let label = desk.save_label();
    desk.tap(&label);
    shot(&mut desk.h, "app_pick_payer_landscape.png");
    desk.tap(strings::CANCEL);
    desk.tap(strings::CLEAR_SEARCH);

    // Nobody has this code: offer to add them. Then a code that is taken.
    desk.search("77001");
    shot(&mut desk.h, "app_not_found_landscape.png");
    desk.tap(&strings::add_with_code("77001"));
    desk.tap(strings::MANUAL_EOL);
    for _ in 0..5 {
        desk.h.key_press(egui::Key::Backspace);
    }
    desk.steps(12);
    desk.type_on_pad(MARI);
    shot(&mut desk.h, "app_code_taken_landscape.png");

    // The store thread gave up: nothing else is offered.
    desk.h
        .state_mut()
        .on_store(StoreEvent::Fatal("database is newer than this app".into()));
    desk.steps(2);
    assert!(matches!(desk.app().phase, Phase::Stopped(_)));
    assert!(desk.has(strings::CLOSE) && !desk.has(strings::SEARCH_PLACEHOLDER));
    shot(&mut desk.h, "app_fatal_landscape.png");
}

#[test]
fn nothing_is_shown_before_the_store_has_loaded() {
    let dir = tempfile::tempdir().unwrap();
    // A store whose answers never arrive.
    let (store, thread) = or_store::spawn(dir.path().to_owned(), |_| {});
    let (_to_app, inbox) = mpsc::channel();
    let mut h = Harness::builder()
        .with_size(LANDSCAPE)
        .with_context_setup(theme::apply)
        .build_ui_state(
            |ui, app: &mut App| app.ui(ui),
            App::new(inbox, store.clone(), clock),
        );
    h.run_steps(3);
    assert_eq!(h.state().phase, Phase::Loading);
    assert!(h.query_by_label(strings::SEARCH_PLACEHOLDER).is_none());
    drop(h);
    store.shutdown();
    thread.join().unwrap();
}

// ---------------------------------------------------------------------------
// First run and pairing

fn paired(result: Result<&str, &str>) -> Msg {
    Msg::Sync(SyncEvent::Paired(
        result
            .map(|name| Paired {
                device_name: name.into(),
            })
            .map_err(str::to_owned),
    ))
}

fn downloading(lane: Lane, remaining: u64) -> SyncStatus {
    SyncStatus {
        download: Some(Download { lane, remaining }),
        ..status(Link::Syncing)
    }
}

#[test]
fn the_first_run_pairs_and_downloads_before_the_desk_opens() {
    let mut desk = Desk::first_run(LANDSCAPE, false);
    assert_eq!(desk.app().screen, Screen::Setup);
    assert!(desk.has(strings::SETUP_INTRO) && !desk.has(strings::SEARCH_PLACEHOLDER));

    // Nothing typed: nothing is asked of the portal.
    desk.tap(strings::CONNECT);
    assert!(desk.has(strings::SETUP_INCOMPLETE));

    // An address is written in lower case. Plain http is warned about, not refused.
    desk.type_on_setup("HTTP://PORTAAL.EE");
    assert_eq!(desk.app().setup.url, "http://portaal.ee");
    assert!(desk.has(strings::NOT_ENCRYPTED));
    desk.tap(strings::PAIRING_CODE);
    desk.type_on_setup("K7QM-2XPD");
    assert_eq!(desk.app().setup.code, "K7QM-2XPD");

    desk.tap(strings::CONNECT);
    assert_eq!(desk.app().setup.step, Step::Connecting);
    assert!(desk.has(strings::CONNECTING));
    // While the portal is asked, the keys change nothing.
    desk.type_on_setup("X");
    assert_eq!(desk.app().setup.code, "K7QM-2XPD");

    desk.send(paired(Err("wrong or expired code")));
    let failed = |reason: &str| format!("{} {reason}", strings::CONNECT_FAILED);
    assert!(desk.has(&failed("Vale või aegunud ühenduskood.")));
    let setup = &desk.app().setup;
    assert_eq!(
        (setup.url.as_str(), setup.code.as_str()),
        ("http://portaal.ee", "K7QM-2XPD"),
        "the fields stay filled"
    );
    // A reason the app has no words for is shown as the sync thread gave it.
    desk.tap(strings::CONNECT);
    desk.send(paired(Err("teapot")));
    assert!(desk.has(&failed("teapot")));

    desk.tap(strings::CONNECT);
    desk.send(paired(Ok("Tahvel 2")));
    assert!(desk.has(&strings::paired_as("Tahvel 2")) && desk.has(strings::DOWNLOADING));
    desk.status(downloading(Lane::Core, 40));
    assert!(desk.has(&strings::downloading(strings::LANE_CORE, 40)));
    desk.status(downloading(Lane::Directory, 20_000));
    assert!(desk.has(&strings::downloading_directory(0, 20_000)));

    // A request fails half way: said, with a way to try again; the rows so far are kept.
    desk.download(&THREE_EVENTS);
    assert_eq!(desk.app().screen, Screen::Setup);
    assert!(desk.has(&format!("{} seeded", strings::DOWNLOAD_FAILED)) && desk.has(strings::RETRY));
    desk.status(downloading(Lane::Directory, 9_658));
    assert!(desk.has(&strings::downloading_directory(342, 10_000)));

    // Everything is here: the desk opens on today's event.
    desk.status(status(Link::Online));
    assert_eq!(desk.app().screen, Screen::Main);
    assert_eq!(desk.app().model.selected_event().unwrap().id, TODAY);
    assert!(desk.has("Aas Aino"));
}

#[test]
fn the_first_run_can_be_left_and_pairing_found_again() {
    let mut desk = Desk::first_run(LANDSCAPE, false);
    desk.tap(strings::CONTINUE_OFFLINE);
    // Nothing to register for yet: the empty event list offers the pairing.
    assert_eq!(desk.app().screen, Screen::Events);
    assert!(desk.has(strings::PAIR) && !desk.has(strings::FORCE_SYNC));
    desk.tap(strings::PAIR);
    assert_eq!(desk.app().screen, Screen::Setup);
    desk.tap(strings::CONTINUE_OFFLINE);
    // And so do the settings.
    desk.tap(strings::SETTINGS);
    assert_eq!(desk.app().screen, Screen::Settings);
    desk.status(SyncStatus {
        blocker: Some(Blocker::NotPaired),
        ..status(Link::Offline)
    });
    assert!(desk.has(strings::NOT_PAIRED) && desk.has(strings::NOT_PAIRED_ADVICE));
    desk.scroll_and_tap(strings::REPAIR);
    assert_eq!(desk.app().screen, Screen::Setup);
}

#[test]
fn pairing_again_from_settings_keeps_what_the_tablet_holds() {
    let mut desk = Desk::landscape();
    desk.store
        .set_setting(Setting::PortalUrl("https://portaal.ee".into()));
    desk.wait("the setting", |app| !app.settings.portal_url.is_empty());
    desk.scroll_to("Tamm Mari");
    desk.tap("Tamm Mari");
    desk.tap("5");
    desk.save();
    let log = desk.log();
    assert!(!log.is_empty());

    desk.tap(strings::SETTINGS);
    assert!(desk.has(&format!("{}: https://portaal.ee", strings::PORTAL_ADDRESS)));
    desk.scroll_and_tap(strings::REPAIR);
    assert_eq!(desk.app().screen, Screen::Setup);
    assert!(desk.has(strings::SETUP_REPAIR_INTRO) && !desk.has(strings::CONTINUE_OFFLINE));
    // The address is known: the keys go to the code.
    desk.type_on_setup("AB12CD34");
    let setup = &desk.app().setup;
    assert_eq!(
        (setup.url.as_str(), setup.code.as_str()),
        ("https://portaal.ee", "AB12CD34")
    );
    // `Tagasi` leaves without pairing.
    desk.tap(strings::BACK);
    assert_eq!(desk.app().screen, Screen::Settings);

    desk.scroll_and_tap(strings::REPAIR);
    desk.type_on_setup("AB12CD34");
    desk.tap(strings::CONNECT);
    desk.send(paired(Ok("Tahvel 2")));
    desk.status(status(Link::Online));
    assert_eq!(desk.app().screen, Screen::Settings, "back where it began");
    desk.tap(strings::BACK);
    assert_eq!(desk.app().screen, Screen::Main);
    assert_eq!(course_of(desk.registration(MARI)), Some("ev-today-c5"));
    assert_eq!(desk.log(), log, "the event log is as it was");
}

// ---------------------------------------------------------------------------
// Sync status and settings

#[test]
fn a_tablet_the_portal_refuses_says_so_and_goes_on_registering() {
    let mut desk = Desk::landscape();
    desk.status(SyncStatus {
        pending: 3,
        last_error: Some("device revoked".into()),
        blocker: Some(Blocker::NeedsPairing),
        ..status(Link::Offline)
    });
    let chip = format!(
        "{} · {}",
        strings::CHIP_PAIR_AGAIN,
        strings::pending_count(3)
    );
    assert!(desk.has(&chip));
    desk.scroll_to("Tamm Mari");
    desk.tap("Tamm Mari");
    desk.tap("5");
    desk.save();
    assert_eq!(course_of(desk.registration(MARI)), Some("ev-today-c5"));

    // The chip opens the sync status: what is wrong and what to do, in words.
    desk.tap(&chip);
    assert_eq!(desk.app().screen, Screen::Settings);
    for line in [
        strings::DEVICE_REJECTED.to_owned(),
        strings::DEVICE_REJECTED_ADVICE.to_owned(),
        strings::pending_changes(3),
        strings::last_sync(strings::NEVER),
        strings::last_error("device revoked"),
    ] {
        assert!(desk.has(&line), "{line}");
    }
    desk.tap(strings::BACK);

    desk.status(SyncStatus {
        last_ok_ms: Some(NOW_MS - 26 * 3_600_000),
        last_error: Some("no network".into()),
        blocker: Some(Blocker::NeedsUpdate),
        ..status(Link::Offline)
    });
    desk.tap(strings::CHIP_UPDATE);
    for line in [
        strings::NEEDS_UPDATE.to_owned(),
        strings::NEEDS_UPDATE_ADVICE.to_owned(),
        strings::last_sync("18.12 12:32"),
        strings::last_error("Võrguühendus puudub."),
    ] {
        assert!(desk.has(&line), "{line}");
    }

    // A download in progress is told here too.
    desk.status(downloading(Lane::Registrations, 120));
    assert!(desk.has(strings::SYNC_RUNNING));
    assert!(desk.has(&strings::downloading(strings::LANE_REGISTRATIONS, 120)));

    // "Laadi kõik uuesti" asks first.
    desk.tap(strings::REFRESH_ALL);
    assert!(desk.has(strings::REFRESH_CONFIRM));
    desk.tap(strings::CANCEL);
    assert!(!desk.has(strings::REFRESH_CONFIRM));
    desk.tap(strings::REFRESH_ALL);
    desk.tap(strings::REFRESH_YES);
    assert!(!desk.has(strings::REFRESH_CONFIRM));
}

#[test]
fn a_backup_file_that_cannot_be_written_is_marked_and_explained() {
    let mut desk = Desk::landscape();
    desk.send(Msg::Store(StoreEvent::JournalFailed("disk full".into())));
    let chip = format!(
        "{} · {}",
        strings::SYNC_OFFLINE,
        strings::CHIP_BACKUP_FAILED
    );
    assert!(desk.has(&chip));
    desk.tap(&chip);
    for line in [
        strings::BACKUP_FAILED,
        strings::BACKUP_FAILED_ADVICE,
        "disk full",
    ] {
        assert!(desk.has(line), "{line}");
    }
}

#[test]
fn the_text_size_changes_at_once_and_survives_a_restart() {
    let mut desk = Desk::landscape();
    desk.tap(strings::SETTINGS);
    assert!(desk.has(&strings::percent(100)));
    desk.scroll_and_tap(strings::TEXT_LARGER);
    assert_eq!(desk.app().settings.text_scale_percent, 117);
    assert!(desk.has(&strings::percent(117)));
    for _ in 0..5 {
        desk.tap(strings::TEXT_SMALLER);
    }
    assert_eq!(
        desk.app().settings.text_scale_percent,
        67,
        "the smallest step is the end"
    );
    desk.tap(strings::TEXT_LARGER);
    assert_eq!(desk.app().settings.text_scale_percent, 83);

    desk.restart();
    assert_eq!(desk.app().settings.text_scale_percent, 83);
    assert_eq!(desk.app().screen, Screen::Main);
}

#[test]
fn choosing_the_hardware_keyboard_puts_the_in_app_keyboard_away() {
    let mut desk = Desk::landscape();
    desk.tap(strings::SETTINGS);
    desk.scroll_and_tap(strings::KEYBOARD_NONE);
    assert_eq!(desk.app().settings.keyboard, KeyboardMode::System);
    desk.tap(strings::BACK);

    desk.tap(strings::SEARCH_PLACEHOLDER);
    assert!(desk.app().keyboard_open, "the field is active");
    desk.type_on_hardware("tam");
    assert!(desk.has("Tamm Mari"));
    // Where the keys were, there are none.
    desk.type_on_keyboard("X");
    assert_eq!(desk.app().query.text, "tam");

    // Nor on the pairing screen; and the choice is kept.
    desk.restart();
    assert_eq!(desk.app().settings.keyboard, KeyboardMode::System);
    desk.tap(strings::SETTINGS);
    desk.scroll_and_tap(strings::REPAIR);
    desk.type_on_setup("X");
    desk.type_on_hardware("ab12");
    assert_eq!(desk.app().setup.url, "ab12");

    // Back to the in-app keyboard: its keys type again.
    desk.tap(strings::BACK);
    desk.scroll_and_tap(strings::KEYBOARD_APP);
    desk.scroll_and_tap(strings::REPAIR);
    desk.type_on_setup("X");
    assert_eq!(desk.app().setup.url, "x");
}

// ---------------------------------------------------------------------------
// Info pages, all registrations

/// Things the portal's editor does not write today: none of it may panic.
fn odd_info_page() -> serde_json::Value {
    let doc = r##"{ "type": "doc", "content": [
        { "type": "heading", "attrs": { "level": 9, "textAlign": "left" }, "content": [{ "type": "text", "text": "Tase 9" }] },
        { "type": "heading", "attrs": { "level": "kaks" }, "content": [{ "type": "text", "text": "Tase tekstina" }] },
        { "type": "heading" },
        { "type": "orderedList", "attrs": { "start": 18446744073709551615 }, "content": [
            { "type": "listItem", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "viimane number" }] }] },
            { "type": "listItem", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "ja üks veel" }] }] }
        ] },
        { "type": "orderedList", "attrs": { "start": -3 }, "content": [
            { "type": "listItem", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "negatiivne algus" }] }] }
        ] },
        { "type": "orderedList", "attrs": { "start": 9 }, "content": [
            { "type": "listItem", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "üheksa" }] }] },
            { "type": "listItem", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "kümme" }] }] },
            { "type": "paragraph" },
            5
        ] },
        { "type": "bulletList" },
        { "type": "bulletList", "content": [
            { "type": "listItem" },
            { "type": "listItem", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "pärast tühja" }] }] }
        ] },
        { "type": "listItem", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "nimekirjata punkt" }] }] },
        { "type": "table", "content": [{ "type": "tableRow", "content": [
            { "type": "tableCell", "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": "tundmatu tabeli lahter" }] }] }
        ] }] },
        { "type": "image", "attrs": { "src": "kaart.png" } },
        { "type": 7 }, "paljas tekst", null, 42, [], {},
        { "type": "paragraph", "content": "pole massiiv" },
        { "type": "paragraph", "attrs": null, "content": [
            { "type": "text" },
            { "type": "text", "text": 5 },
            { "type": "text", "text": "märgid tekstina ", "marks": "bold" },
            { "type": "text", "text": "kõik korraga", "marks": [
                null, 3, { "type": "sparkle" }, { "type": "link" }, { "type": "link", "attrs": { "href": 7 } },
                { "type": "highlight", "attrs": { "color": null } }, { "type": "highlight" },
                { "type": "highlight", "attrs": { "color": "#FFE066" } }, { "type": "highlight", "attrs": { "color": "mingi" } },
                { "type": "bold" }, { "type": "italic" }, { "type": "strike" }, { "type": "underline" }
            ] },
            { "type": "emoji", "attrs": { "name": "tundmatu" } },
            { "type": "hardBreak" }, { "type": "hardBreak" }
        ] },
        { "type": "paragraph", "attrs": { "textAlign": "justify" }, "content": [] },
        { "type": "paragraph", "attrs": { "textAlign": 3 }, "content": [{ "type": "text", "text": "joondus numbrina" }] },
        { "type": "blockquote" },
        { "type": "blockquote", "content": [{ "type": "blockquote", "content": [
            { "type": "paragraph", "content": [{ "type": "text", "text": "tsitaat tsitaadis" }] }
        ] }] },
        { "type": "horizontalRule", "content": [{ "type": "text", "text": "joone sees" }] }
    ] }"##;
    serde_json::from_str(doc).unwrap()
}

fn info_pages(desk: &mut Desk) {
    let page = |id: &str, title: &str, sort_order, doc| {
        Change::Put(Row::InfoPage(InfoPage {
            id: id.into(),
            title: title.into(),
            sort_order,
            doc,
        }))
    };
    desk.store.apply_page(Page {
        lane: Lane::Core,
        changes: vec![
            page("ip-odd", "Veider leht", 2, odd_info_page()),
            page("ip-guide", "Juhend", 1, sample_info_page()),
            page("ip-empty", "Tühi", 3, serde_json::Value::Null),
        ],
        next_cursor: 2,
        epoch: "epoch-1".into(),
        lane_done: true,
    });
    desk.wait("the info pages", |app| app.model.info_pages().len() == 3);
}

#[test]
fn info_pages_render_whatever_the_document_holds() {
    let mut desk = Desk::landscape();
    assert!(
        !desk.has(strings::INFO_PAGES),
        "no pages, no button for them"
    );
    info_pages(&mut desk);
    desk.tap(strings::INFO_PAGES);
    assert_eq!(desk.app().screen, Screen::Info);
    // In the portal's order, the first one open.
    let titles: Vec<_> = desk
        .app()
        .model
        .info_pages()
        .iter()
        .map(|page| page.title.as_str())
        .collect();
    assert_eq!(titles, ["Juhend", "Veider leht", "Tühi"]);
    for title in ["Veider leht", "Tühi", "Juhend"] {
        desk.tap(title);
        desk.steps(3);
    }

    // A page deleted in the portal while it is open: the one left is shown.
    desk.tap("Tühi");
    desk.store.apply_page(Page {
        lane: Lane::Core,
        changes: vec![Change::Del(or_core::Key::InfoPage("ip-empty".into()))],
        next_cursor: 3,
        epoch: "epoch-1".into(),
        lane_done: true,
    });
    desk.wait("the deletion", |app| app.model.info_pages().len() == 2);
    desk.steps(2);
    desk.tap(strings::BACK);
    assert_eq!(desk.app().screen, Screen::Main);
}

fn open_competitor(desk: &Desk) -> Option<&str> {
    let panel = desk.app().panel.as_ref()?;
    Some(panel.draft.competitor_id())
}

#[test]
fn the_table_of_all_registrations_lists_totals_and_opens_a_person() {
    let mut desk = Desk::landscape();
    // A voucher pays for Jüri: a second payment method beside cash.
    desk.search("TAMM J");
    desk.tap("Tamm Jüri");
    desk.tap("4");
    desk.save();
    desk.tap(strings::CLEAR_SEARCH);

    desk.tap(strings::SEE_ALL);
    assert_eq!(desk.app().screen, Screen::Registrations);
    let rows = desk.app().model.registrations();
    let paid = |rows: &[Registration]| rows.iter().map(|row| row.paid_cents).sum::<i64>();
    assert_eq!(
        (rows.len(), paid(rows), rows[0].competitor_id.as_str()),
        (14, 13 * 800, JYRI),
        "today's, newest first"
    );
    assert_eq!(
        paid(&rows[..4]),
        desk.app().model.totals()[2],
        "the same rows the recents add up"
    );
    let total = strings::registrations_total(14, &strings::eur(paid(rows)));
    let methods = format!(
        "{}     {}",
        strings::method_total(strings::PAYMENT_CASH, 13, &strings::eur(13 * 800)),
        strings::method_total(strings::PAYMENT_OTHER, 1, &strings::eur(0)),
    );
    assert!(desk.has(&total), "{total}");
    assert!(desk.has(&methods), "{methods}");

    // Only the rows in view are built.
    let oldest = bulk(321).1;
    assert_eq!(rows[13].competitor_id, bulk(321).0);
    assert!(desk.has("Tamm Jüri") && desk.has("Kask Peeter") && !desk.has(&oldest));

    desk.tap("Kask Peeter");
    assert_eq!(desk.app().screen, Screen::Main);
    assert_eq!(open_competitor(&desk), Some(PEETER));

    // A cancelled registration leaves the table.
    desk.tap(strings::CANCEL);
    desk.tap(strings::SEE_ALL);
    desk.tap(strings::BACK);
    assert_eq!(desk.app().screen, Screen::Main);
}

// ---------------------------------------------------------------------------
// SI reader

fn toast(desk: &Desk) -> Option<&str> {
    desk.app()
        .toast
        .as_ref()
        .map(|toast| toast.message.as_str())
}

#[test]
fn an_si_card_opens_its_owner_and_waits_while_someone_is_being_registered() {
    let mut desk = Desk::landscape();
    let chip = |card: &str| format!("{} {card}", strings::SI_READER);
    assert!(desk.has(&chip("–")), "no reader yet");
    desk.send(Msg::Si(SiEvent::Connected {
        port: "COM3".into(),
    }));
    assert!(desk.has(strings::SI_READER));
    desk.tap(strings::SI_READER);
    assert_eq!(toast(&desk), Some("SI lugeja ühendatud (COM3)"));

    desk.send(Msg::Si(SiEvent::Card(8_001_234)));
    assert_eq!(open_competitor(&desk), Some(MARI));
    assert!(!desk.app().si_waiting, "nothing waits on the chip");
    desk.send(Msg::Si(SiEvent::CardRemoved));
    assert_eq!(open_competitor(&desk), Some(MARI));

    // While someone is being registered a card changes nothing on that
    // screen and says nothing: it waits on the SI button of the main screen.
    desk.tap(strings::CANCEL);
    desk.scroll_to("Kask Peeter");
    for touched in [false, true] {
        desk.tap("Kask Peeter");
        if touched {
            desk.tap("3");
        }
        desk.h.state_mut().toast = None;
        desk.send(Msg::Si(SiEvent::Card(8_001_234)));
        assert_eq!(open_competitor(&desk), Some(PEETER), "touched: {touched}");
        assert_eq!(toast(&desk), None, "nothing over the registration");
        assert!(desk.app().si_waiting && !desk.has(&chip("8001234")));
        if touched {
            desk.save();
            assert_eq!(
                course_of(desk.registration(PEETER)),
                Some("ev-today-c3"),
                "the choice was still there"
            );
        } else {
            desk.tap(strings::BACK);
        }
        // Back at the list the button holds the card; a tap opens its owner.
        desk.tap(&chip("8001234"));
        assert_eq!(open_competitor(&desk), Some(MARI));
        assert!(!desk.app().si_waiting);
        // Her own card, read again: nothing is left waiting for later.
        desk.send(Msg::Si(SiEvent::Card(8_001_234)));
        assert!(!desk.app().si_waiting);
        desk.tap(strings::CANCEL);
    }

    // Nobody has this card: the number goes to the search, and no toast
    // covers the list.
    desk.h.state_mut().toast = None;
    desk.send(Msg::Si(SiEvent::Card(555)));
    assert_eq!(open_competitor(&desk), None);
    assert_eq!(desk.app().query.text, "555");
    assert_eq!(toast(&desk), None);
    assert!(
        !desk.has(&strings::add_with_code("555")),
        "a card number is not a code to add someone under"
    );
    // A card two people have: both are listed, whatever group was chosen,
    // for a fresh read and for a tap on the button after a registration.
    desk.tap(strings::CLEAR_SEARCH);
    desk.tap("TÜ");
    desk.send(Msg::Si(SiEvent::Card(SHARED_CARD)));
    let shared = |desk: &Desk| {
        assert_eq!(open_competitor(desk), None);
        assert_eq!(desk.app().query.text, SHARED_CARD.to_string());
        assert_eq!(desk.app().filter, None, "everyone is searched");
        assert!(desk.has("Tamm Jüri") && desk.has("Õunapuu Ülle"));
    };
    shared(&desk);
    assert_eq!(toast(&desk), None, "the list says it");
    desk.tap(strings::CLEAR_SEARCH);
    desk.tap("Kool 21");
    desk.tap("Tamm Jüri");
    desk.send(Msg::Si(SiEvent::Card(SHARED_CARD)));
    assert_eq!(open_competitor(&desk), Some(JYRI));
    desk.tap(strings::CANCEL);
    desk.h.state_mut().toast = None;
    desk.tap(&chip(&SHARED_CARD.to_string()));
    shared(&desk);
    assert_eq!(toast(&desk), None);

    // A card that only starts like someone's is not theirs.
    desk.send(Msg::Si(SiEvent::Card(800_123)));
    assert_eq!(
        (open_competitor(&desk), desk.app().query.text.as_str()),
        (None, "800123")
    );

    // A card read while another screen is up waits for the desk.
    desk.tap(strings::SETTINGS);
    desk.send(Msg::Si(SiEvent::Card(8_001_234)));
    assert_eq!(
        (desk.app().screen, open_competitor(&desk)),
        (Screen::Settings, None)
    );
    desk.tap(strings::BACK);
    desk.tap(&chip("8001234"));
    assert_eq!(open_competitor(&desk), Some(MARI));

    // The chip is on the main screen, not on the registration screen.
    desk.tap(strings::CANCEL);
    desk.send(Msg::Si(SiEvent::Disconnected));
    assert!(desk.has(&chip("–")));
}

// ---------------------------------------------------------------------------
// Birth correction by year

#[test]
fn a_birth_year_alone_corrects_the_data() {
    let mut desk = Desk::landscape();
    let pad_up = |desk: &Desk| desk.app().panel.as_ref().unwrap().pad_rect.is_some();
    desk.search("SEPP");
    desk.tap("Sepp Karl");
    desk.tap(strings::MALE);
    desk.tap(strings::DOB);
    // No month 80: these four digits can only be a year.
    desk.type_on_pad("1980");
    assert!(!pad_up(&desk));
    desk.tap("5");
    desk.save();
    let born = Birth::Year(1980);
    assert_eq!(
        desk.app().model.effective(KARL),
        (Some(Gender::Male), Some(born))
    );
    assert_eq!(
        desk.registration(KARL).unwrap().competition_group_id,
        "cg-m40"
    );
    let log = desk.log();
    let [.., corrected, _saved] = log.as_slice() else {
        panic!("{log:?}")
    };
    assert_eq!(
        *corrected,
        LocalEvent::CompetitorCorrected {
            competitor_id: KARL.into(),
            gender: Some(Gender::Male),
            birth: Some(born)
        }
    );

    // 2005 may be the year or the start of 20.05.…: the pad waits, and Save
    // takes the four digits as the year.
    desk.tap("Sepp Karl");
    desk.tap(strings::FIX_DATA);
    desk.tap(strings::DOB);
    desk.type_on_pad("2005");
    assert!(pad_up(&desk));
    desk.save();
    assert_eq!(
        desk.app().model.effective(KARL),
        (Some(Gender::Male), Some(Birth::Year(2005)))
    );

    // And typing on makes it the date.
    desk.tap("Sepp Karl");
    desk.tap(strings::FIX_DATA);
    desk.tap(strings::DOB);
    desk.type_on_pad("20051987");
    assert!(!pad_up(&desk));
    desk.save();
    let born = Birth::Date("1987-05-20".parse().unwrap());
    assert_eq!(desk.app().model.effective(KARL).1, Some(born));
}

// ---------------------------------------------------------------------------
// Screenshots of the secondary screens

fn shots_screens(size: Vec2, suffix: &str) {
    let name = |screen: &str| format!("app_{screen}_{suffix}.png");

    // The first run: pairing, a failed try, the first download.
    let mut desk = Desk::first_run(size, true);
    shot(&mut desk.h, &name("setup"));
    desk.type_on_setup("HTTP://PORTAAL.NELJAPAEVAK.EE");
    desk.tap(strings::PAIRING_CODE);
    desk.type_on_setup("K7QM-2XPD");
    desk.tap(strings::CONNECT);
    shot(&mut desk.h, &name("setup_connecting"));
    desk.send(paired(Err("wrong or expired code")));
    shot(&mut desk.h, &name("setup_failed"));
    desk.tap(strings::CONNECT);
    desk.send(paired(Ok("Tahvel 2")));
    desk.status(downloading(Lane::Core, 40));
    shot(&mut desk.h, &name("setup_download_core"));
    desk.download(&THREE_EVENTS);
    desk.status(downloading(Lane::Directory, 1_159));
    shot(&mut desk.h, &name("setup_download"));
    desk.status(SyncStatus {
        last_error: Some("timeout: global".into()),
        ..status(Link::Offline)
    });
    shot(&mut desk.h, &name("setup_download_failed"));
    desk.status(SyncStatus {
        last_ok_ms: Some(NOW_MS),
        ..status(Link::Online)
    });
    assert_eq!(desk.app().screen, Screen::Main);

    // What pairing stores, as the settings show it.
    for setting in [
        Setting::PortalUrl("https://portaal.neljapaevak.ee".into()),
        Setting::DeviceName("Tahvel 2".into()),
    ] {
        desk.store.set_setting(setting);
    }
    desk.wait("the settings", |app| !app.settings.device_name.is_empty());
    desk.send(Msg::Si(SiEvent::Connected {
        port: "COM3".into(),
    }));
    info_pages(&mut desk);

    // All registrations, with more than one payment method.
    desk.scroll_to("Tamm Mari");
    desk.tap("Tamm Mari");
    desk.tap("5");
    desk.save();
    desk.search("TAMM J");
    desk.tap("Tamm Jüri");
    desk.tap("4");
    desk.save();
    desk.tap(strings::CLEAR_SEARCH);
    if !desk.has(strings::SEE_ALL) {
        // Portrait: the recents strip is folded to one line.
        desk.tap_at(Pos2::new(size.x / 2.0, size.y - 20.0));
    }
    desk.tap(strings::SEE_ALL);
    assert_eq!(desk.app().screen, Screen::Registrations);
    shot(&mut desk.h, &name("registrations"));
    desk.tap(strings::BACK);

    // A card read during a registration waits on the SI button of the list.
    desk.search("KASK");
    desk.tap("Kask Peeter");
    desk.tap("3");
    desk.h.state_mut().toast = None;
    desk.send(Msg::Si(SiEvent::Card(8_001_234)));
    desk.tap(strings::CANCEL);
    shot(&mut desk.h, &name("si_waiting"));
    desk.tap(strings::CLEAR_SEARCH);
    desk.send(Msg::Si(SiEvent::Card(555)));
    shot(&mut desk.h, &name("si_unknown"));
    desk.tap(strings::CLEAR_SEARCH);

    // A year alone in the correction block.
    desk.search("SEPP");
    desk.tap("Sepp Karl");
    desk.tap(strings::DOB);
    desk.type_on_pad("2005");
    shot(&mut desk.h, &name("fix_year"));
    desk.tap(strings::CANCEL);
    desk.tap(strings::CLEAR_SEARCH);

    desk.tap(strings::INFO_PAGES);
    shot(&mut desk.h, &name("info"));
    desk.tap("Veider leht");
    shot(&mut desk.h, &name("info_odd"));
    desk.tap(strings::BACK);

    // Settings: all is well; then the portal refuses the tablet and the backup file fails.
    desk.tap(strings::SETTINGS);
    shot(&mut desk.h, &name("settings"));
    desk.scroll_and_tap(strings::REFRESH_ALL);
    shot(&mut desk.h, &name("settings_confirm"));
    desk.tap(strings::CANCEL);
    desk.h.get_by_label(strings::REPAIR).scroll_to_me();
    shot(&mut desk.h, &name("settings_device"));
    desk.scroll_and_tap(strings::REPAIR);
    shot(&mut desk.h, &name("setup_again"));
    desk.tap(strings::BACK);
    desk.tap(strings::BACK);
    desk.status(SyncStatus {
        pending: 3,
        last_ok_ms: Some(NOW_MS - 26 * 3_600_000),
        last_error: Some("device revoked".into()),
        blocker: Some(Blocker::NeedsPairing),
        ..status(Link::Offline)
    });
    desk.send(Msg::Store(StoreEvent::JournalFailed(
        "journal.jsonl: No space left on device (os error 28)".into(),
    )));
    shot(&mut desk.h, &name("main_refused"));
    desk.tap(&format!(
        "{} · {} · {}",
        strings::CHIP_PAIR_AGAIN,
        strings::pending_count(3),
        strings::CHIP_BACKUP_FAILED
    ));
    shot(&mut desk.h, &name("settings_refused"));

    // The largest text.
    for _ in 0..4 {
        desk.scroll_and_tap(strings::TEXT_LARGER);
    }
    assert_eq!(desk.app().settings.text_scale_percent, 167);
    shot(&mut desk.h, &name("settings_scale_2_5_text"));
    desk.h.get_by_label(strings::DEVICE_REJECTED).scroll_to_me();
    shot(&mut desk.h, &name("settings_scale_2_5"));
    desk.h.get_by_label(strings::REPAIR).scroll_to_me();
    shot(&mut desk.h, &name("settings_scale_2_5_device"));
    desk.tap(strings::BACK);
    desk.tap(strings::SEE_ALL);
    shot(&mut desk.h, &name("registrations_scale_2_5"));
    desk.tap(strings::BACK);
    desk.tap(strings::INFO_PAGES);
    shot(&mut desk.h, &name("info_scale_2_5"));
}

#[test]
fn shots_app_screens_landscape() {
    let _gpu = gpu();
    shots_screens(LANDSCAPE, "landscape");
}

#[test]
fn shots_app_screens_portrait() {
    let _gpu = gpu();
    shots_screens(PORTRAIT, "portrait");
}
