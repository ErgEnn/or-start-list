//! The whole system through the app's own screens: pair with a real portal,
//! download, register a person, upload. Runs only when asked:
//!
//! ```text
//! OR_E2E_URL=http://127.0.0.1:3000 OR_E2E_PAIRING_CODE=XXXXXXXX \
//!   cargo test -p or-tablet --test portal_e2e -- --ignored --nocapture
//! ```
//!
//! The portal needs exactly one event dated today (Europe/Tallinn) with a
//! course, and an unregistered competitor among the first rows of the list.
//! The address is given in lower case. The test prints `registered <code>`.

use std::time::{Duration, Instant};

use egui::{Event, Pos2, Rect, TouchDeviceId, TouchId, TouchPhase, Vec2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use or_core::Filter;
use or_store::SyncReader;
use or_tablet::app::{App, Phase, Screen};
use or_tablet::keyboard::{self, KeyAction, KeyLayout};
use or_tablet::{layout, strings, theme};

const SIZE: Vec2 = vec2(1280.0, 800.0);

/// Runs frames until `done`; the other threads answer in their own time.
fn step_until(h: &mut Harness<'static, App>, what: &str, seconds: u64, done: impl Fn(&App) -> bool) {
    let started = Instant::now();
    loop {
        h.step();
        if done(h.state()) {
            return h.step();
        }
        assert!(started.elapsed() < Duration::from_secs(seconds), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn tap(h: &mut Harness<'static, App>, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn type_on_setup(h: &mut Harness<'static, App>, text: &str) {
    let keys = keyboard::key_rects(layout::setup_keyboard(Rect::from_min_size(Pos2::ZERO, SIZE)), KeyLayout::Setup);
    for letter in text.chars() {
        let key = keys.iter().find(|(_, key)| *key == KeyAction::Char(letter));
        let pos = key.unwrap_or_else(|| panic!("the keyboard has no {letter:?}")).0.center();
        for phase in [TouchPhase::Start, TouchPhase::End] {
            h.event(Event::Touch { device_id: TouchDeviceId(1), id: TouchId(1), phase, pos, force: None });
        }
        h.step();
        h.step();
    }
}

#[test]
#[ignore = "needs a running portal: OR_E2E_URL and OR_E2E_PAIRING_CODE"]
fn the_desk_pairs_registers_and_uploads() {
    let (Ok(url), Ok(code)) = (std::env::var("OR_E2E_URL"), std::env::var("OR_E2E_PAIRING_CODE")) else {
        println!("skipped: OR_E2E_URL and OR_E2E_PAIRING_CODE are not set");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    // The real wiring: store, sync and SI threads. Frames run in a loop here, so nothing needs waking.
    let mut h = Harness::builder().with_size(SIZE).with_context_setup(theme::apply).build_ui_state(
        |ui, app: &mut App| {
            let window = ui.ctx().content_rect();
            let mut full = ui.new_child(egui::UiBuilder::new().max_rect(window));
            full.set_clip_rect(window);
            app.ui(&mut full);
        },
        App::start(dir.path().to_owned(), || {}),
    );
    step_until(&mut h, "the first-run screen", 20, |app| app.phase == Phase::Ready && app.screen == Screen::Setup);

    type_on_setup(&mut h, &url.to_uppercase());
    tap(&mut h, strings::PAIRING_CODE);
    type_on_setup(&mut h, &code.to_uppercase());
    assert_eq!((h.state().setup.url.as_str(), h.state().setup.code.as_str()), (url.as_str(), code.to_uppercase().as_str()));
    tap(&mut h, strings::CONNECT);
    step_until(&mut h, "pairing and the first download", 120, |app| {
        app.screen == Screen::Main && app.model.selected_event().is_some()
    });

    let (id, name, course) = {
        let model = &h.state().model;
        let rows = model.list(Filter::All).iter().take(8).filter_map(|idx| model.row(*idx));
        // People added at a desk have no name yet; they sort first.
        let mut unregistered = rows.filter(|row| row.registration.is_none() && !row.competitor.last_name.is_empty());
        let row = unregistered.next().expect("someone unregistered among the first rows");
        let name = format!("{} {}", row.competitor.last_name, row.competitor.first_name);
        (row.competitor.id.clone(), name, model.courses()[0].name.clone())
    };
    tap(&mut h, &name);
    tap(&mut h, &course);
    let save = h.get_by_label_contains(strings::SAVE).accesskit_node().label().expect("the Save button has a label");
    tap(&mut h, &save);
    step_until(&mut h, "the save", 20, |app| app.panel.is_none() && app.model.registration(&id).is_some());

    // Uploaded: the portal has acknowledged everything in the local log.
    let reader = SyncReader::open(dir.path()).unwrap();
    step_until(&mut h, "the upload", 60, |_| {
        let state = reader.state().unwrap();
        state.head_seq > 0 && state.acked_seq == state.head_seq
    });
    println!("registered {id}");
}
