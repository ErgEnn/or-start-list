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
    Birth, Change, CompetitionGroup, Competitor, Course, Envelope, Gender, LocalEvent,
    MapPreference, Member, PaymentGroup, PaymentMethod, Registration, ReservedCode, Row, Voucher,
};
use or_store::{KeyboardMode, Lane, Page, Setting, StoreEvent, StoreHandle, SyncReader};
use or_sync::{Link, SyncEvent, SyncStatus};
use or_tablet::app::{App, Msg, Phase, Screen};
use or_tablet::keyboard::{self, KeyAction, KeyLayout};
use or_tablet::layout::{self, LayoutInput};
use or_tablet::{strings, theme};

use super::{LANDSCAPE, PORTRAIT, gpu, touch};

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
        si_cards: if id == MARI {
            vec!["8001234".into()]
        } else {
            Vec::new()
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
        for (at, length) in [2100, 3400, 4800, 6200, 8900].into_iter().enumerate() {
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
    fn new(size: Vec2, render: bool, events: &[(&str, &str, &str)]) -> Desk {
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
        // What the first sync after pairing does.
        desk.store.reset_feeds("epoch-1".into());
        for (lane, changes) in [
            (Lane::Core, core_rows(events)),
            (Lane::Directory, directory()),
            (Lane::Registrations, registrations()),
        ] {
            desk.store.apply_page(Page {
                lane,
                changes,
                next_cursor: 1,
                epoch: "epoch-1".into(),
                lane_done: true,
            });
        }
        desk.store.flush();
        // Everything the store sent is in the inbox by now; this goes in behind it.
        let seeded = SyncStatus {
            link: Link::Offline,
            pending: 0,
            last_ok_ms: None,
            last_error: Some("seeded".into()),
            download: None,
            blocker: None,
        };
        desk.to_app
            .send(Msg::Sync(SyncEvent::Status(seeded)))
            .unwrap();
        desk.wait("the downloaded rows", |app| {
            app.sync_status
                .as_ref()
                .is_some_and(|status| status.last_error.is_some())
        });
        assert_eq!(
            (&desk.app().phase, desk.app().model.competitor_count()),
            (&Phase::Ready, 341)
        );
        desk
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
            query_empty: true,
            recents_expanded: true,
            sheet_height: None,
        });
        let keys = keyboard::key_rects(regions.keyboard.expect("keyboard"), KeyLayout::Search);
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
    desk.tap("K");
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
    desk.tap("S");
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
    desk.tap("T");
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
    desk.tap("T");
    desk.tap("Tamm Jüri");
    assert!(
        desk.has(&strings::vouchers_left(1)),
        "two vouchers, one left after this save"
    );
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
    desk.tap("T");
    desk.tap("Tamm Jüri");
    assert!(desk.has(&strings::vouchers_left(0)));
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
    desk.tap(strings::PAYMENT_OTHER);
    desk.scroll_and_tap("Kool 21");
    assert!(desk.has(strings::NO_VOUCHER));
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
    desk.tap("K");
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
    desk.tap("K");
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
    desk.tap("T");
    desk.tap("Tamm Mari");
    desk.tap("5");
    desk.save();
    desk.stop();

    let (h, store, to_app, fail_next_save, thread) = start(desk.dir.path(), LANDSCAPE, false);
    (
        desk.h,
        desk.store,
        desk.to_app,
        desk.fail_next_save,
        desk.thread,
    ) = (h, store, to_app, fail_next_save, Some(thread));
    desk.wait("the load", |app| app.phase == Phase::Ready);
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
    let status = |link, pending, last_ok_ms| {
        Msg::Sync(SyncEvent::Status(SyncStatus {
            link,
            pending,
            last_ok_ms,
            last_error: None,
            download: None,
            blocker: None,
        }))
    };
    desk.to_app.send(status(Link::Offline, 2, None)).unwrap();
    desk.steps(2);
    assert!(desk.has(&format!(
        "{} · {}",
        strings::SYNC_OFFLINE,
        strings::pending_count(2)
    )));
    desk.to_app
        .send(status(Link::Online, 0, Some(NOW_MS - 60_000)))
        .unwrap();
    desk.steps(2);
    assert!(desk.has("14:31"));
}

// ---------------------------------------------------------------------------
// Screenshots: look at them in target/ui/shots/app_*.png

fn synced(desk: &mut Desk) {
    let status = SyncStatus {
        link: Link::Online,
        pending: 0,
        last_ok_ms: Some(NOW_MS),
        last_error: None,
        download: None,
        blocker: None,
    };
    desk.to_app
        .send(Msg::Sync(SyncEvent::Status(status)))
        .unwrap();
    desk.steps(2);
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
    desk.tap("K");
    desk.tap("Kask Peeter");
    shot(&mut desk.h, &format!("app_wrong_date_{suffix}.png"));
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
    desk.tap("T");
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
