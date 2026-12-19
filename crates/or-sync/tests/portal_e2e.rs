//! The real client against a real portal: pair, upload, download.
//!
//! ```text
//! OR_E2E_URL=http://localhost:3000 OR_E2E_PAIRING_CODE=K7QM2XPD \
//!   cargo test -p or-sync --test portal_e2e -- --ignored --nocapture
//! ```
//!
//! A pairing code works once, so every run needs a new one. Without the two
//! variables the test does nothing.

use std::env;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use or_core::{Change, CorrectionField, Gender, LocalEvent, PaymentMethod, Row};
use or_store::{Lane, StoreEvent, SyncReader};
use or_sync::{Link, SyncEvent};

const PATIENCE: Duration = Duration::from_secs(120);
// The portal applies events without checking what they refer to.
const EVENT_ID: &str = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d";
const COMPETITION_GROUP_ID: &str = "2b3c4d5e-6f7a-4b8c-9d0e-1f2a3b4c5d6e";

#[test]
#[ignore = "needs a running portal: set OR_E2E_URL and OR_E2E_PAIRING_CODE"]
fn pair_upload_and_download() {
    let (Ok(url), Ok(code)) = (env::var("OR_E2E_URL"), env::var("OR_E2E_PAIRING_CODE")) else {
        eprintln!("skipped: OR_E2E_URL and OR_E2E_PAIRING_CODE are not set");
        return;
    };
    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    // An EOL code nobody has, different in every run.
    let competitor = format!("9{:07}", now_ms % 10_000_000);

    let dir = tempfile::tempdir().unwrap();
    let (to_test, store_events) = mpsc::channel();
    let (store, _store_thread) = or_store::spawn(dir.path().into(), move |event| drop(to_test.send(event)));
    // The desk works before it is paired: a new competitor, registered.
    store.append(
        1,
        now_ms,
        vec![
            LocalEvent::CompetitorAdded {
                competitor_id: competitor.clone(),
                birth_year: Some(2012),
                gender: Some(Gender::Female),
                reserved: false,
            },
            LocalEvent::RegistrationSaved {
                event_id: EVENT_ID.into(),
                competitor_id: competitor.clone(),
                course_id: None,
                competition_group_id: COMPETITION_GROUP_ID.into(),
                price_cents: 1200,
                paid_cents: 650,
                payment_method: PaymentMethod::Cash,
                paying_group_id: None,
                voucher_id: None,
            },
        ],
    );

    let (to_test, sync_events) = mpsc::channel();
    let sync = or_sync::spawn(dir.path().into(), store.clone(), move |event| drop(to_test.send(event)));
    sync.pair(url, code);

    // Paired, both events acknowledged, every lane read to its end.
    let deadline = Instant::now() + PATIENCE;
    let mut paired = None;
    let mut seen = Vec::new();
    loop {
        let event = sync_events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|_| panic!("sync did not settle in {PATIENCE:?}. paired: {paired:?}, statuses: {seen:#?}"));
        match event {
            SyncEvent::Paired(result) => paired = Some(result.expect("pairing")),
            SyncEvent::Status(status) => {
                let settled = paired.is_some() && status.link == Link::Online && status.pending == 0 && status.download.is_none();
                seen.push(status);
                if settled {
                    break;
                }
            }
        }
    }
    println!("paired as {:?}", paired.unwrap().device_name);

    store.flush();
    let state = SyncReader::open(dir.path()).unwrap().state().unwrap();
    assert_eq!((state.acked_seq, state.head_seq), (2, 2), "{state:?}");
    assert!(state.epoch.is_some(), "{state:?}");
    for lane in Lane::ALL {
        assert!(state.cursor(lane) > 0, "nothing came down the {} lane: {state:?}", lane.as_str());
    }

    // What the downloads wrote (a save reports its rows as `Saved`, not as `Changes`).
    let downloaded: Vec<Row> = store_events
        .try_iter()
        .filter_map(|event| if let StoreEvent::Changes(changes) = event { Some(changes) } else { None })
        .flatten()
        .filter_map(|change| if let Change::Put(row) = change { Some(row) } else { None })
        .collect();
    let registration = downloaded
        .iter()
        .find_map(|row| match row {
            Row::Registration(registration) if registration.competitor_id == competitor => Some(registration),
            _ => None,
        })
        .expect("the registration comes back in the registrations lane");
    assert_eq!((registration.event_id.as_str(), registration.competition_group_id.as_str()), (EVENT_ID, COMPETITION_GROUP_ID));
    assert_eq!((registration.price_cents, registration.paid_cents, registration.payment_method), (1200, 650, PaymentMethod::Cash));
    assert_eq!((registration.cancelled, registration.seq), (false, 0));
    // The directory lane brings the person, the core lane what the desk said about them (protocol.md 4.4).
    assert!(
        downloaded.iter().any(|row| matches!(row, Row::Competitor(person) if person.id == competitor && person.provisional)),
        "the new competitor comes back in the directory lane"
    );
    let birth_year = |row: &Row| match row {
        Row::Correction(correction) => {
            correction.competitor_id == competitor && correction.field == CorrectionField::Birth && correction.value == "2012"
        }
        _ => false,
    };
    assert!(downloaded.iter().any(birth_year), "the desk's birth year comes back in the core lane");
}
